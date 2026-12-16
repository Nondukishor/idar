# IDAR (Is Desk Auth Risk) — Implementation Plan

**macOS first · 0.1.0 development build · Production release blocked**

[Active macOS checklist](#17-macos-production-checklist) · [Release audit](#release-preflight)

Finish and validate every planned macOS desktop feature before resuming Windows or Linux work. Preserve the existing ports. Their platform-specific tasks are deferred and do not gate a macOS release. Shared security, privacy and model requirements still apply.

## 1. Product objective
Build an offline desktop security application in Rust that continuously verifies the enrolled user's presence. When the owner leaves, is replaced, or the camera fails, request a native OS screen lock. When an additional face appears, optionally conceal configured sensitive applications. The app must never unlock the OS or bypass its authentication.

## 2. Agent instructions (Codex / Claude Code)
- Inspect the repository before editing; preserve existing work. If empty, scaffold the workspace below.
- Implement one phase at a time, with small reviewable commits. Do not claim completion without running relevant tests. Record commands, outcomes, blockers and next steps in `PROGRESS.md`.
- Maintain `plan.md` as the specification; record architectural deviations in `docs/adr/`. Ask before changing security policy or introducing network services.
- Use stable Rust, pin compatible dependencies and commit Cargo.lock and frontend lockfile. Verify current crate APIs against their documentation; do not invent APIs.
- Never commit biometric samples, credentials, real camera recordings or proprietary weights. Use synthetic fixtures and mocks in CI.
- Do not disable OS security controls, use undocumented unlock mechanisms, or silently enable camera access. No telemetry by default.
- At each phase run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, frontend lint/typecheck/tests where applicable. Run platform-specific checks on the target OS; report skipped tests honestly.

## 3. Scope and priorities
P0: enrollment with OS reauthentication, offline face detection and matching, native lock, camera failure handling, tray, startup opt-in, secure template storage, local event log, settings and recovery.
P1: passive liveness, additional-person detection, adaptive inference, privacy shield for selected windows, meeting mode with explicit time limit.
P2: Windows and Linux follow-up after macOS acceptance, monitor-specific protection, enterprise policy, hardware-backed liveness. Behavioral biometrics and SDK are deferred; no keystroke content collection.

## 4. Technology decisions
| Layer | Choice |
|---|---|
| Core | Rust stable, Cargo workspace |
| Desktop | Tauri 2, React, TypeScript, Vite |
| Camera | nokhwa; native adapter fallback if needed |
| ML | ort / ONNX Runtime CPU; evaluate tract only after parity tests |
| Images/tensors | image, ndarray, nalgebra; no mandatory OpenCV runtime |
| Concurrency | bounded channels, dedicated capture/inference workers; Tokio for orchestration where useful |
| Serialization/errors | serde, thiserror, tracing |
| Sensitive memory | zeroize where supported |
| Windows | windows crate; LockWorkStation, session notifications, DPAPI |
| macOS | AVFoundation, login keychain, Touch ID or password, session lock and confirmation |
| Linux later | V4L2/PipeWire, Secret Service, logind/desktop-specific lock integration |

### Model manifest
| Model | Role | Approximate size | Source |
|---|---|---:|---|
| YuNet | detection + 5 landmarks | 232 KB | https://github.com/opencv/opencv_zoo/tree/main/models/face_detection_yunet |
| SFace INT8 | 128-D identity embedding | 9.9 MB | https://github.com/opencv/opencv_zoo/tree/main/models/face_recognition_sface |
| MiniFASNet V2 | passive RGB liveness | 1.74 MB (variant dependent) | https://github.com/minivision-ai/Silent-Face-Anti-Spoofing |

Approximate total 12 MB excludes runtime and app. YuNet MIT and SFace Apache-2.0 are expected upstream licenses; independently verify exact weights, redistribution rights, training-data restrictions and notices for every artifact, including MiniFASNet and any ONNX conversion. No release until resolved. Prefer reproducible conversion from upstream weights rather than arbitrary third-party binaries.

Create `models/manifest.json` with model ID, upstream revision, source URL, SHA-256, byte count, license, input/output names/shapes, dtype, color order, normalization, crop/alignment, quantization and version. Pin and verify assets at build/package and load time. No silent model downloads or replacements. Inspect actual ONNX metadata and reference preprocessing; do not assume all variants share tensor contracts.

## 5. Workspace
```text
facesentinel/
  Cargo.toml
  Cargo.lock
  plan.md
  PROGRESS.md
  crates/
    camera/          # capture, device lifecycle, frame metadata
    face-engine/     # detector, alignment, embedding, liveness
    security/        # enrollment, matching, policy, state machine
    platform/        # native lock, session, secure storage, privacy adapters
    storage/         # config, template persistence, event retention
    monitor/         # worker orchestration, health checks
  src-tauri/         # commands, events, tray, lifecycle
  frontend/          # React + TypeScript UI
  models/            # manifest, verified assets or fetch instructions
  tests/fixtures/    # synthetic or licensed test assets
  docs/adr/
  scripts/
  .github/workflows/
```
Keep ML and policy independent of Tauri. UI must not be the authority for authentication or locking. Run monitoring in the logged-in interactive user session; Windows services in session 0 cannot directly use LockWorkStation for that desktop.

## 6. Core contracts
Define typed interfaces (names illustrative; adapt to real APIs):
```rust
trait FaceDetector { fn detect(&mut self, frame: &Frame) -> Result<Vec<Face>, EngineError>; }
trait FaceRecognizer { fn embed(&mut self, aligned: &FaceCrop) -> Result<Embedding, EngineError>; }
trait LivenessDetector { fn assess(&mut self, crop: &FaceCrop) -> Result<Liveness, EngineError>; }
trait ScreenLocker { fn request_lock(&self) -> Result<(), PlatformError>; }
trait TemplateStore { fn load(&self) -> Result<TemplateSet, StoreError>; fn save(&self, templates: &TemplateSet) -> Result<(), StoreError>; }
```
`Frame` includes monotonic capture time, dimensions, pixel format and sequence number. `Face` includes bounding box, confidence and landmarks. `Embedding` is finite, normalized, versioned, and never logged. Observations include owner match, quality, liveness status, additional face count, freshness and worker health. Use explicit errors, no panics on external input. Inject clock, camera, model and OS adapters for deterministic tests.

## 7. Enrollment and identity
1. Install signed app normally; perform biometric enrollment at first launch, not inside privileged installer. Explain camera use and obtain consent.
2. Require fresh OS-backed authentication through a supported platform mechanism before enrollment, replacement, deletion or disabling protection. Validate Touch ID and password fallback on macOS first. Never substitute an app checkbox or reusable success token. If unavailable, block protected changes and document the limitation.
3. Capture 5–10 quality samples with natural pose/light variation; require one face, adequate size/sharpness and liveness where enabled. Reject invalid or ambiguous samples. Keep raw frames in memory only.
4. Detect with YuNet, apply correct five-point similarity alignment for SFace (typically 112×112), run inference and L2-normalize embeddings. Validate exact preprocessing against upstream reference output.
5. Store a bounded set of embeddings or validated centroid with model version and enrollment metadata, encrypted via per-user OS-backed storage. Write atomically with restrictive permissions. No automatic template adaptation in MVP.
6. Compare normalized vectors using cosine similarity. Calibrate threshold for the exact quantized model on consented evaluation data; do not ship an arbitrary threshold as a proven security boundary. Use stricter acceptance for ambiguous/multiple matches; invalid embeddings fail closed.
7. Provide recovery through OS authentication; never permanently lock a user out of their OS. No custom OS login or auto-unlock.

## 8. Monitoring pipeline
```mermaid
flowchart TD
 A[Camera capture] --> B[Fresh frame and quality checks]
 B --> C[YuNet detection]
 C --> D[Alignment and SFace identity]
 C --> E[Additional face detection]
 D --> F[Liveness and freshness checks]
 E --> G[Security policy]
 F --> G
 G --> H[Continue monitoring]
 G --> I[Privacy shield]
 G --> J[Native OS lock]
```
Use bounded latest-frame queues (capacity 1–2), drop stale frames, never accumulate video. Load model sessions once. Cap inference threads to avoid CPU contention. Use monotonic time, not frame count, for security deadlines. Keep identity/liveness observations tied to the same tracked face; invalidate cached identity on track changes, occlusion, ambiguity or stale evidence. Never let an additional face inherit owner trust.

Initial tuning targets: camera 15 FPS, detection 10 Hz, recognition 5–10 Hz, liveness 2–5 Hz. Adaptive rates may reduce work only within validated freshness deadlines. Target owner absence lock request within 500 ms under benchmark conditions; actual OS lock latency is separate. Offer strict and balanced profiles (e.g. 0.5 s and 1.5 s), clearly communicate trade-offs. No guarantee of instant lock under all conditions.

## 9. Security state machine
States: Disabled, Enrolling, Starting, Verified, Uncertain, Shielded, LockRequested, Locked, Fault, Paused.
| Event | Action |
|---|---|
| Startup/resume with protection enabled | Require fresh verification within bounded startup deadline; lock on failure |
| Fresh owner match and valid required liveness | Verified; continue monitoring |
| No owner / poor quality / ambiguous identity | Uncertain; start or retain monotonic failure deadline; lock when expired |
| Confident unknown replacement or confirmed spoof | Request lock immediately |
| Additional face while owner verified | Shielded if enabled; otherwise follow configured policy |
| Camera disconnect, stale stream, model failure | Request lock; log reason; no silent downgrade |
| Lock request succeeds | Await OS session notification; stop camera only after confirmed lock |
| Lock request fails / confirmation times out | Bounded retries, visible critical fault, log; never claim locked |
| OS unlock | Reinitialize capture and require fresh owner verification |
| Explicit authorized timed pause | Visible countdown, auto-resume; no indefinite pause by default |

Serialize transitions through one policy worker. Lock requests idempotent; no timer reset from alternating failure reasons or stale matches. Watchdog detects capture/inference heartbeat failure; optional independent user-session supervisor in later phase. A killed process, administrator or compromised OS can defeat user-space monitoring; do not market as tamper-proof.

## 10. Adaptive Privacy Shield (P1)
Detect additional faces in webcam field of view; call this potential bystander detection, not proof of gaze or malicious intent. Do not identify or store bystander biometrics. Require a short configurable confirmation window; default to protecting configured apps or native lock in strict mode. Restore only after owner is freshly verified and bystander absence is stable.

On macOS, use the consented app list and the hide and restore rules in [ADR 0015](docs/adr/0015-macos-shield.md). Explain whole-app hiding and capture limitations before consent.

Deferred Windows MVP: enumerate supported top-level windows and match configured executable identity; prototype minimizing or opaque covering with explicit user consent. Do not inject into other processes. Track only windows changed by IDAR; avoid restoring windows the user closed or manually changed. Handle multiple monitors, DPI, virtual desktops, full-screen apps, window recreation and elevated windows. If coverage cannot be guaranteed, fall back to native lock under strict policy. Overlays/minimization are best-effort visual privacy, not access control, and may not protect screenshots, screen sharing, thumbnails or remote sessions. Test these limitations; do not claim otherwise.

Meeting mode: OS-authenticated opt-in, visible tray status, bounded expiration; may suppress bystander shielding but not owner-absence locking unless separately authorized and clearly disclosed.

## 11. Liveness and threat model
MiniFASNet is a passive RGB anti-spoofing signal, not hardware-backed Face ID. Evaluate print, phone/tablet replay, varied lighting and virtual camera input. Use model-specific crop scale, channel order and output interpretation; do not assume aligned recognition crop is appropriate. In strict mode unavailable/stale liveness causes lock after bounded deadline. In development mode explicitly label liveness unavailable; no silent fallback in release policy.

Threats: opportunistic desk access, unknown replacement, photo/replay, camera failure, stale frames, unauthorized settings changes, model tampering. Out of scope: administrator/kernel compromise, sophisticated injection/deepfakes, physical hardware attacks, guaranteed protection against all spoofing. Virtual camera heuristics are not proof of trusted capture. Prefer hardware depth/IR support in future.

## 12. Platform integration and storage
For macOS, use AVFoundation, LocalAuthentication, Keychain and the lock and session flow in [ADR 0011](docs/adr/0011-macos-lock.md). Verify session lock separately from shortcut submission. Never silently switch to dry run.

Deferred Windows integration: call `windows::Win32::System::Shutdown::LockWorkStation` from interactive session, check actual return and observe WTS session lock/unlock notifications. Validate behavior on local console, RDP, sleep/resume and multiple sessions. Use DPAPI per-user protection for templates; never hardcode keys. Treat same-user malware as outside the protection boundary. Opt-in startup after login; tray close hides UI, explicit quit requires authorization while armed. Do not install privileged service until a reviewed need exists.

Store versioned settings, encrypted templates, and bounded local event log under OS app data directory. Log timestamps, reason codes and state transitions only; no frames, embeddings, window titles or keystrokes. Default retention 30 days, configurable deletion/export. Corrupt/missing template while armed must not silently disable protection. Use atomic writes and schema migrations. No network permission by default; restrict Tauri capabilities, CSP and IPC commands; validate all input in Rust.

## 13. UI and IPC
Screens: onboarding/consent, enrollment wizard, dashboard, security settings, privacy app selection, activity history, diagnostics. Tray: current state, open dashboard, lock now, authenticated timed pause, authenticated quit. Show camera active, last verification freshness, protection status, failure reason and clear recovery guidance. Accessible keyboard navigation and screen reader labels; no live camera preview outside enrollment unless explicitly requested.

Suggested commands: `get_status`, `list_cameras`, `begin_enrollment`, `cancel_enrollment`, `commit_enrollment`, `get_settings`, `update_settings`, `arm`, `request_pause`, `lock_now`, `list_events`, `delete_events`, `reset_enrollment`. Sensitive commands require backend-enforced fresh OS authorization scoped to operation. Events: `status_changed`, `enrollment_progress`, `security_event`, `camera_health`. Never expose raw embeddings to frontend. Use typed DTOs and rate-limited events.

## 14. Implementation phases and acceptance gates

These are the original cross-platform milestones. Use section 17 for the active macOS work order and release decision. Windows and Linux entries below are backlog only.
- [x] **0 — Scaffold:** workspace, Tauri shell, CI, ADRs, model manifest schema, mocks. Gate: clean build and tests; no camera needed.
- [ ] **1 — Camera + detection:** device selection, bounded capture, YuNet inference and NMS/landmarks. Gate: reference parity on licensed fixtures; disconnect/stale-frame tests; capture latency measured.
- [ ] **2 — Recognition + enrollment:** alignment, SFace, similarity, quality gates, secure storage, OS reauth spike. Gate: reference embedding parity, genuine/impostor evaluation, encrypted roundtrip, unauthorized changes rejected. Do not enable real armed mode until OS auth and recovery work.
- [ ] **3 — Policy + native lock:** deterministic state machine, deadlines, native Windows lock, session notifications. Gate: mocked transition tests plus opt-in manual Windows tests; absence, replacement, disconnect, suspend/resume and lock failure covered. Never lock CI host.
- [ ] **4 — Desktop MVP:** dashboard, tray, settings, consent, startup, activity and recovery. Gate: end-to-end onboarding and lock demo; UI closure does not stop monitoring; protected settings require reauth.
- [ ] **5 — Liveness:** reproducible model conversion/verification, passive liveness, spoof evaluation. Gate: publish measured error rates and limitations; strict mode fails closed.
- [ ] **6 — Privacy shield:** multi-face policy, app selection, supported window concealment, timed meeting mode. Gate: additional-face scenarios, restoration and failure fallback tests across monitor layouts.
- [ ] **7 — Optimization/release:** adaptive inference, watchdog, signed installer, dependency/license audit, performance/security review. Gate: benchmark report, clean install/update/uninstall, recovery and release checklist.
- [ ] **8 — Cross-platform:** macOS then Linux adapters after platform feasibility review. Gate: native lock and secure storage verified separately per supported desktop environment; unsupported environments clearly reported.

### Status — 2026-12-16 (macOS Milestone B in progress)
A checked item records the work described. Hardware acceptance is tracked separately. See [progress](PROGRESS.md) and [design decisions](docs/adr/).

Only Phase 0 has passed its acceptance gate. Hosted CI remains pending. Phases 1–7 have implementations with outstanding Windows hardware, calibration and release checks. The owner completed one macOS enrollment. A full armed session on hardware remains unverified. The first Linux adapters passed cross-target Clippy and still need native testing.

Milestone B passed 98 Rust tests with four ignored, frontend lint and typecheck, three manifest tests and 29 dashboard tests. The read-only macOS app listing passed separately. Windows and Linux cross-target Clippy passed before Milestone A. Native runs on those platforms remain open.

- **Cross-cutting**
  - [ ] Push to a remote and get a green hosted CI run (Linux/macOS/Windows jobs, audit workflow).
  - [ ] Run `cargo deny` / RustSec locally or in CI (local install was denied).
  - [x] Live pipeline in the app: camera → YuNet → SFace → matcher → policy worker, adaptive cadence, watchdog (macOS, ADR 0010).
  - [x] Real lock in the live pipeline on macOS, confirmed by OS lock notifications (ADR 0011).
  - [x] IPC allowlist covers every command, with a test that keeps handlers, manifest and capability identical (ADR 0012).
  - [ ] Windows in-app enrollment and arming with `WindowsLocker` and WTS confirmation: code in place (ADR 0013), type-checked for Windows from macOS only; needs an owner run on Windows hardware.
  - [ ] Remove development-only shortcuts before any release: `allow_unavailable_liveness` (refused in release builds already), the uncalibrated 0.363/0.25 match thresholds and the experimental quality limits in `src-tauri/macos-development.json`.
- **1 — Camera + detection**
  - [ ] Windows hardware capture probe: latency, disconnect, permission denial, webcam busy.
  - [ ] Reference parity on licensed camera-like fixtures (only synthetic inputs so far).
- **2 — Recognition + enrollment**
  - [ ] Native Windows verification prompt, DPAPI encrypted roundtrip, ACLs and recovery.
  - [ ] Consented genuine/impostor evaluation, INT8 vs FP32 comparison, threshold calibration. Live and offline matching share best-of-set aggregation. Recompute any historical minimum-score results.
- **3 — Policy + native lock**
  - [ ] Opt-in manual Windows tests: real LockWorkStation, WTS notifications, RDP, multiple sessions, sleep/resume, lock failure.
  - [x] Critical fault surfaced in dashboard and tray and recorded in the event log (macOS).
  - [x] Authenticated timed pause with tray countdown (macOS and Windows): tray Pause protection › 5/10/15 minutes after Touch ID/password or Windows Hello; camera off while paused; countdown in tray; auto-resume or Resume now re-verifies; paused/resumed recorded. Not yet exercised by the owner on either OS.
  - [x] Event log records the policy's reason code with lock requested/failed, dry-run lock and fault entries (no frames, embeddings or titles); Activity shows it. Older entries without a reason still load. Transitions that do not act (Verified ↔ Uncertain) are still shown live only.
- **4 — Desktop MVP**
  - [ ] Visual review and native tray interaction (not done by the agent).
  - [ ] Windows checklist: authorization denials, startup opt-in/reversal, lock confirmation, recovery.
  - [x] Authenticated quit while armed, including Cmd+Q (macOS).
  - [ ] End-to-end onboarding → armed → lock demo run by the owner.
- **5 — Liveness**
  - [ ] Consented PAD corpus: measured APCER/BPCER/nonresponse by attack type, lighting, virtual camera; held-out calibration; publish limitations.
  - [ ] MiniFASNet checkpoint licensing review.
  - [x] Load the liveness model when arming (macOS and Windows): MiniFASNet plus owner-supplied `liveness-bands.txt`; release refuses to arm without both, before any permission prompt.
  - [x] The local macOS DMG contains MiniFASNet and a bands file.
  - [ ] Validate the bands on held-out data and resolve checkpoint distribution rights. Mac enrollment now requires liveness.
- **6 — Privacy shield**
  - [ ] Windows runtime matrix: actual visual coverage, mixed DPI, multi-monitor, virtual desktops, full-screen, recreated/elevated windows, screenshot/screen-share limitations.
  - [ ] Verify Windows meeting authentication, cancellation, early end and tray expiry. Meeting simulation is currently Windows-only.
  - [ ] Test macOS hiding with disposable apps across Spaces and full screen. Check already-hidden apps, manual reopening, quit and relaunch, restoration and screen-sharing exposure.
  - [x] macOS shield adapter: `MacShield` hides selected apps and restores only those it hid; a selected app visible during a cover is a failure, which locks ([ADR 0015](docs/adr/0015-macos-shield.md)). Settings lists and saves macOS apps. Hiding not yet exercised on hardware.
  - [x] Connected the macOS adapter to the live policy worker. The tray and dashboard reflect its meeting state.
  - [ ] Verify that Strict still requests a lock, Balanced restores only after stable owner verification, and meetings never disable owner-absence checks.
- **7 — Optimization/release**
  - [ ] Strict absence p95 is 502.7 ms vs 500 ms target; owner kept the 500 ms window, revisit after calibration. Now measurable on macOS to confirmed lock.
  - [ ] Real model timings, RSS, CPU, battery and false-locks/hour on reference hardware.
  - [ ] Signing certificate, signed NSIS installer, clean install/update/uninstall on a Windows VM.
  - [ ] Resolve the macOS and shared [release preflight findings](#release-preflight) and finalize the provisional identifier `dev.facesentinel.desktop`.
- **8 — Cross-platform** (macOS brought forward)
  - [x] macOS verification (Touch ID/password), login-keychain templates, AVFoundation capture, enrollment preview with face box. Owner completed one enrollment.
  - [x] Armed monitoring with real lock or explicit dry run; authenticated turn-off and quit.
  - [x] Session lock/unlock, user switching and sleep/wake notifications.
  - [x] Remembered protection across relaunch and launch at login (ADR 0012); restore failures are visible.
  - [ ] Owner-run session on real hardware: Accessibility prompt, lock confirmation, unlock and re-verification, sleep/wake, relaunch restore, login item, false-lock rate, absence-to-confirmed-lock latency.
  - [ ] macOS liveness and quality-threshold calibration.
  - [ ] Optional direct macOS release: Developer ID signing, notarization and signed runtime and migration validation. The build script already pins the ONNX Runtime archive.
  - [x] Rebuilt the local Apple Silicon DMG with the new icon and verified its checksum with `hdiutil verify`. The mounted image contained `FaceSentinel.app` and an `Applications` link. See [macOS packaging](#macos-packaging).
  - [x] Replaced the placeholder with a 1024×1024 SVG, desktop icons and a monochrome macOS menu bar icon. Verified the packaged ICNS against the source asset.
  - [x] Applied the new shield and visor design to the dashboard and browser favicon. The [editable SVG](frontend/public/facesentinel.svg) is the source for the desktop icon set.
  - [ ] Review the installed Dock and menu bar icons in light and dark modes, the Windows taskbar and tray, and Linux launchers. Check the enrollment face box and live dashboard on hardware.
  - [x] Linux feasibility review: [docs/linux.md](docs/linux.md) (GNOME/Plasma under logind with Secret Service and polkit; no shield on Wayland). Not run on Linux.
  - [x] Linux adapters, first pass for GNOME and Plasma ([ADR 0014](docs/adr/0014-linux-adapters.md)): logind lock with `LockedHint`/`Active` confirmation and sleep/wake, polkit `auth_self` verification with its action file, Secret Service template vault. zbus 5.19.0 only (already locked through Tauri). Clippy-checked for Linux from macOS; not run on Linux.
  - [x] Configured DEB and RPM packages to include the polkit action in `src-tauri/tauri.linux.conf.json`. The configuration passed schema checks.
  - [ ] Build and install both packages on Linux. Verify polkit authentication, cancellation and removal of the policy file on uninstall.
  - [ ] Linux V4L2 capture (needs a Linux build for nokhwa's bindings), app wiring in `src-tauri`, autostart, and an owner run on GNOME and Plasma.

## 15. Test and benchmark matrix
Unit: normalization, cosine, NMS, alignment, malformed tensors, NaN handling, policy transitions, monotonic deadlines, config migrations, retention.
Integration: mock camera/model/store/locker; stale/reordered frames, worker panic, disconnect, lock retry, corrupt model hash, corrupt template, multiple faces, owner returns during uncertainty, pause expiry, sleep/resume.
ML evaluation: consented subject-disjoint calibration/test sets; report false acceptance/rejection, ROC, lighting/pose/glasses variation, liveness APCER/BPCER by attack type. Compare INT8 vs FP32 before selecting threshold. Never use real biometric samples in public CI.
Manual OS: lock/unlock, camera permissions, webcam busy, virtual camera, multi-monitor, RDP, startup, standard user, installer and uninstall. Use explicit test mode for actual lock tests.
Performance: measure capture-to-decision and decision-to-confirmed-lock separately (p50/p95/p99), CPU, RSS, battery impact and false locks per hour. Record hardware, OS, model hash, resolution and sampling rates. Initial aspirational targets: p95 absence-to-lock-request <=500 ms in strict mode, background engine RSS <=100 MB, average CPU <=5% on documented reference hardware. Include UI/runtime footprint separately. Adjust targets only with evidence and document trade-offs.

## 16. Packaging and release
Bundle verified ONNX assets and required runtime, include third-party notices and SBOM. Use signed Windows installer and signed update artifacts; no unsigned automatic updates. Test model/runtime compatibility and rollback. Audit dependencies with cargo audit/deny and frontend equivalent. Provide privacy policy, consent, deletion, limitations and supported hardware. Uninstall removes startup registration and offers explicit template/event deletion. No production security claims before testing and review.

### Release preflight

The [macOS distribution procedure](docs/mac-distribution.md) covers the native
preflight, installed resources, signing, notarization and clean-account tests.
On 2026-12-16 the Apple Silicon DMG at `f8d6daa` passed checksum and synthetic
inference checks. Mounted preflight correctly blocked it on checkpoint
rights, missing reviewed calibration, development build metadata and
missing Apple signing credentials. The application failed strict signature
verification and Gatekeeper. The DMG had no stapled ticket.

| Shared requirement | Status |
| --- | --- |
| Project license | Proprietary, all rights reserved, per owner decision. |
| Notices | Mac inventory includes license text for all 269 shipped crates and five npm packages plus model and runtime notices. |
| MiniFASNet | Pinned source repository license included. Checkpoint redistribution remains under review. |
| Calibration | Held-out reports and a reviewed profile remain outstanding. |

Mac preflight excludes Windows hardware and signing checks. The desktop
pipeline and watchdog are wired and covered by synthetic tests. Native
acceptance remains open. Preserve the permanent Mac identifier
`dev.facesentinel.desktop` for upgrades.

### macOS packaging

Run these commands from the repository root on an Apple Silicon Mac with the Rust and Tauri build prerequisites, Node.js, npm and pnpm installed.

```sh
npm --prefix frontend ci
pnpm run tauri build -- --bundles dmg
hdiutil verify target/release/bundle/dmg/IDAR_0.1.0_aarch64.dmg
```

The first command installs the CLI pinned in the frontend lockfile. Repeat it when dependencies change. The root script forwards the bundle selection to Tauri. The macOS configuration keeps DMG packaging separate from the Windows NSIS release.

An earlier build succeeded with `CI=true pnpm run tauri build -- --bundles dmg` after macOS reported the temporary packaging volume was busy and it was ejected. The mounted app referenced `icon.icns`, which matched the repository asset byte for byte and included a 1024×1024 image.

For each direct DMG candidate, rebuild from the intended revision and use the generated version and architecture in the verification path. Check the mounted contents, Developer ID signature, notarization and installation on a clean Mac. Verify runtime and model loading before testing enrollment and protection. The local checksum confirms disk image integrity only.

## 17. macOS production checklist

**Release decision as of 2026-12-16 — blocked.** One enrollment and a verified local DMG are recorded. A complete armed session, production calibration and signed installation are still unverified. Milestone A is implemented with mock coverage. Complete native acceptance, consented evaluation, licensing and signed migration checks.

### A. Complete the macOS features

[Mac implementation and recovery notes](docs/adr/0016-macos-milestone-a.md)

- [x] **Live shield.** Balanced checks Keychain approval for selected apps and timing before attaching MacShield. Strict and empty selections keep the lock response. Dry runs simulate hiding.
- [x] **Meeting mode.** Added scoped verification, worker-owned expiry, menu bar and dashboard countdown and early end. Tests exercise owner absence, spoof and camera failure.
- [x] **Camera choice.** Settings lists Mac cameras. Enrollment and monitoring share a saved AVFoundation ID and refuse to switch silently. A sole camera is remembered automatically on first use.
- [x] **Enrollment and recovery.** Require live samples, discard canceled enrollment, serialize camera operations and explain missing, unreadable and inaccessible templates. Mock tests cover cancellation and authorization.
- [ ] **Native acceptance.** Verify actual prompts and Keychain persistence, camera selection and disconnection, enrollment and replacement, authenticated deletion and disarming, real hiding and restoration, and meeting expiry in an owner-run session. Keep the release blocked until the remaining checks below pass.

### B. Replace development settings with evaluated settings

[Mac profiles, evaluation protocol and migration](docs/adr/0017-macos-calibration.md)

- [x] Share best-of-set cosine scoring between offline evaluation and live matching. Load versioned recognition and quality limits for Mac enrollment and monitoring. The local profile retains experimental values.
- [x] Add paired INT8/FP32 score reporting with subject separation, lighting, pose and nonresponse. Extend presentation attack reporting with pose. Tested with synthetic inputs.
- [x] Bind the build to the manifest, bands and staged runtime. Reject altered models or bands, and reject a development profile in distribution mode.
- [x] Add authenticated migration to SMAppService and a distribution-only data protection Keychain path. Test registration pending, denial, interrupted migration, conflicts, remembered dry runs and visible restore errors with mocks.
- [x] Run both pinned SFace models on identical aligned inputs offline. Separate calibration from held-out evaluation, bind aggregate evidence to frozen settings and add a signed upgrade checker. [Mac evaluation workflow](docs/mac-evaluation.md). Verified with synthetic inputs only. The local DMG failed strict signature verification.
- [ ] Collect consented calibration and subject-disjoint held-out trials. Generate paired INT8/FP32 scores, measure FAR, FRR, APCER, BPCER and nonresponse by condition. Publish supported cameras, limitations and a reviewed profile with its evidence digest.
- [ ] Verify the signed Mac upgrade with real Keychain access and denied prompts, legacy startup preference, pending approval, relaunch, remembered protection and retry. Verify runtime integrity after signing.

### C. Prove stability on a real Mac

[Mac test protocol, measurement commands and results](docs/mac-stability.md)

- [x] Stop capture on macOS suspend, track open AVFoundation sessions and distinguish simulated actions in the tray. Exercise repeated sleep and wake, missing confirmation and unlock ordering with mocks.
- [x] Split synthetic lock timing into deadline delay and dispatch. Strict p95 was 503.419 ms and 503.205 ms on repeat. The 500 ms window remains unchanged and the target remains unmet.
- [x] Add a read-only Mac process sampler and offline trial report. Verify against synthetic inputs and the benchmark process.

- [ ] Run onboarding through dry run, then an explicitly authorized armed session. Test owner departure, replacement, spoof, camera busy or disconnected, stale inference, permission denial and revocation. Confirm the OS locks, faults are visible if confirmation fails, and unlock requires fresh verification. Test missed notifications as described in ADR 0011.
- [ ] Exercise sleep and wake, user switching, restart, launch at login, tray-only operation, pause and resume, meeting expiry, authorized quit and crash recovery. Check actual camera state against the dashboard and tray.
- [ ] Test hiding and restoration across Spaces and full screen with disposable apps. Include manual reopening, already hidden apps, quit and relaunch, screenshots and sharing. Check keyboard navigation, VoiceOver, permission guidance, activity export, retention and deletion.
- [ ] Record sustained CPU, memory, battery, false locks per hour and p50/p95/p99 request and confirmation latency on each supported Mac configuration. Compare with section 15. Compare native measurements with the synthetic deadline breakdown without shortening the owner-approved absence interval.

### D. Qualify the distribution build

The [Mac App Store](docs/mac-store.md) is the selected release channel.

- [x] Add sandboxed packaging, profile checks, local support and privacy pages, and inspect the unsigned installer payload.
- [ ] Obtain Store identities and matching profile, review privacy declarations and publish the pages with verified contact details.
- [ ] Validate signed sandbox behavior for lock, hiding, login, camera and Keychain upgrades. Resolve public API issues before TestFlight and App Review.

- [x] Add native preflight and separate Windows gates. Verify the integrated monitoring path in source and synthetic tests. Run local Mac CI steps, RustSec, license, source, duplicate dependency and npm audits. Record revision and evidence in [PROGRESS.md](PROGRESS.md).
- [x] Keep `dev.facesentinel.desktop` and proprietary release terms. Bundle target-specific notices, CycloneDX SBOM, privacy, removal and hardware limitations.
- [x] Implement nested runtime signing before digest pinning, package inspection and gated notarization tooling. Test synthetic inference on a mounted DMG and a detached temporary copy.
- [ ] Run hosted macOS CI on the approved revision. No remote is configured in this checkout.
- [ ] Resolve MiniFASNet checkpoint redistribution and complete the Milestone B reviewed calibration. Complete the Milestone C hardware matrix.
- [ ] Optional direct distribution only. Use Developer ID to sign and notarize the distribution package, staple and verify it. Confirm Gatekeeper and offline startup on a clean Mac without development files.
- [ ] Test signed clean install, upgrade, rollback and uninstall with login item and data deletion. Record the final signed hash, versions, hardware, results and defects using the [release protocol](docs/mac-distribution.md).

**Exit criterion.** Resume other platforms only when macOS features work end to end and the above checks have recorded passing evidence. Keep camera access, real locks and app hiding opt-in. Use synthetic fixtures in CI.

### Mac App Store billing

- [x] Add StoreKit 2 for IDAR Annual, localized pricing, purchase, restore and management. Check access before real protection starts. Keep setup and dry runs free.
- [ ] [Configure IDAR Annual](docs/mac-store.md#idar-annual) at US$5.00 per year, test signed transactions and publish updated disclosures before review.
