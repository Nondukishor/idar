# Phase 0 — 2026-12-15

Implemented the six Rust libraries, mock contracts and integration tests,
Tauri 2 shell, React UI, locked dependencies, schema, ADR and CI.
The existing folder is the workspace root. No model assets or live adapters.

## Passed locally on Apple Silicon macOS

- `cargo fmt --all -- --check`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test --workspace` (3 tests covering vectors, mock session and lock failure)
- From frontend, `npm run lint`, `npm test` (2 schema tests), `npm run build` (includes typecheck)
- `npm --prefix frontend run desktop -- build --debug --no-bundle` produced target/debug/facesentinel.

Registry access resolved an offline dependency issue. Installed rustfmt and
Clippy. The Tauri CLI required macOS file watching outside the sandbox.
Corrected the hook working directory and verified the rebuild.

## Pending

Windows and clean hosted CI runs remain unverified. No GUI smoke test,
camera access or OS lock test performed. The identifier dev.facesentinel.desktop
is provisional. Git uses a per-commit local Codex identity because none was configured.

Next in Phase 1, define device selection and a bounded latest-frame queue.
Test stale, reordered and disconnected streams with synthetic frames before
consented hardware testing. Verify YuNet provenance and preprocessing before inference.

# Phase 1 — 2026-12-15 — in progress

Added an opt-in Windows capture probe, latest-frame worker, timeout and
ordering checks, YuNet CPU inference, five landmarks, NMS, artifact verification
and synthetic parity tooling. See [diagnostics](docs/phase1.md) and
[ADR 0002](docs/adr/0002-detector.md). The desktop shell is unchanged.

## Verification

- Passed `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`
  and `cargo test --workspace`. Also passed Clippy and tests with all features.
  Eight Rust tests passed by default. The opt-in parity test passed separately.
- Passed `npm run lint`, `npm test` (two tests) and `npm run build` including typecheck in frontend.
- Installed Rust's Windows MSVC target. Native mozjpeg compilation failed during
  cross-checking. Switched MJPEG decoding to image and passed
  `cargo check -p fs-face-engine --features native --example camera_probe --target x86_64-pc-windows-msvc`.
- Fetched YuNet to temporary storage and verified 232589 bytes and SHA-256
  `8f2383e4dd3cfbb4553ea8718107fc0423210dc964f9f4280604804ed2552fa4`
  against the pinned Zoo LFS pointer. Inspected all tensor metadata.
  Ran `scripts/yunet_reference.py` and
  `cargo test --release -p fs-face-engine --test parity -- --ignored --nocapture`.
  OpenCV 5.1.0 and ONNX Runtime 1.23.2 agreed on blank, single and four-face
  synthetic inputs within 0.1 pixel and 0.001 confidence.
- Apple M4 Pro, macOS 27.2.1, 640x640 synthetic single-face BGR, 50 warm
  release runs including preprocessing and NMS yielded p50 8.16 ms, p95
  8.59 ms and p99 8.76 ms. This excludes camera capture.

## Remaining gate

No physical camera or OS locking was activated. Windows linking, hardware
capture latency, disconnect and permission behavior still need native testing.
Next run the finite probe on a consenting Windows test system. Expand reference
coverage to licensed camera-like fixtures before treating detection as validated.
No hosted CI run, release license clearance, runtime packaging or armed mode.

# Phase 2 — 2026-12-15 — in progress

Added five-point RGB alignment, SFace INT8 inference, versioned cosine,
quality and consistency checks, offline error-rate calculations, Windows
verification and a DPAPI vault. See [checks](docs/phase2.md) and
[ADR 0003](docs/adr/0003-enrollment.md). The shell remains disabled.

## Checks

- Verified the temporary SFace file against OpenCV Zoo SHA-256
  `2b0e941e6f16cc048c20aee0c8e31f569118f65d702914540f7bfdc14048d78a`
  and size 9896933. Inspected float32 data [1,3,112,112] and fc1 [1,128].
- Initial parity exposed concurrent runtime initialization and alignment
  rounding errors. Shared the runtime and used full-precision bilinear sampling.
  Ran scripts/sface_reference.py and
  `cargo test --release -p fs-face-engine --test parity -- --ignored --nocapture`.
  Both parity tests passed. Five synthetic SFace crops gave cosine
  0.9972985–0.99908006 and maximum mean absolute pixel error 0.000293
  with OpenCV 5.1.0 and ORT 1.23.2 on Apple Silicon.
- Passed `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo test --workspace` (15 passed, two parity tests run separately)
  and all-feature checks. Windows MSVC cross-target Clippy passed for the
  four changed Rust libraries and their tests.
- Frontend lint, two manifest tests and production build including typecheck passed.

## Open gates

Native Windows verification prompts, encrypted roundtrip, ACLs, recovery and
Phase 1 hardware tests remain unverified. Mock denials and synthetic metrics
passed locally. No real identity data, threshold calibration or FP32 comparison.
Next run native Windows tests and the consented evaluation described above.
The minimum similarity aggregation is experimental. No camera, OS lock,
arming or user enrollment was activated. No weights committed.

# Phase 3 — 2026-12-15 — in progress

Implemented deterministic policy, serialized worker, freshness watchdog,
shared capture clock, bounded transition history, authenticated pause path,
Windows LockWorkStation adapter and WTS and power message handling.
See [verification](docs/phase3.md) and [policy decisions](docs/adr/0004-policy.md).
The desktop application remains disabled.

## Passed on macOS

- `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`
  and `cargo test --workspace`. All-feature locked variants also passed.
  30 Rust tests passed, including 12 new policy and three worker tests.
- `cargo test --release -p fs-face-engine --test parity -- --ignored`
  passed both reference comparisons using existing temporary synthetic fixtures.
- `cargo clippy -p fs-platform -p fs-monitor -p fs-camera -p fs-security --all-targets --all-features --target x86_64-pc-windows-msvc --locked -- -D warnings`
  checked Windows-specific code, examples and tests without executing them.
- Frontend lint, two tests and production build with TypeScript passed.

## Remaining gate

No native lock, session registration, camera or authentication prompt was
run. Next run the Windows observer and opt-in one-shot diagnostic, including
RDP, multiple sessions and sleep/resume. Hosted CI remains unverified.
Phase 1 hardware checks and Phase 2 OS verification, storage, recovery
and calibration remain open. The worker consumes backend observations and
emits lifecycle callbacks. No live inference routing, user-facing critical
alert, tray countdown or durable event log is connected.

# Phase 4 — 2026-12-16 — in progress

Added the dashboard, consent and OS verification flow, profile and Windows
startup controls, tray and single-instance handling, local activity management,
diagnostics, recovery guidance and policy simulation. See [desktop guide](docs/phase4.md)
and [decision record](docs/adr/0005-desktop.md). The shell now exposes an
explicit manual Windows lock action. Automatic protection is disabled.

## Verification

- Passed `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`
  and `cargo test --workspace`, plus the locked all-feature variants. 34 Rust
  tests passed. The two opt-in model parity checks were skipped this phase.
- The Windows build initially lacked llvm-rc on PATH. With Homebrew LLVM on
  PATH, `cargo clippy --workspace --all-targets --all-features --locked --target x86_64-pc-windows-msvc -- -D warnings`
  passed. This is cross-target checking only.
- `npm --prefix frontend ci`, lint, typecheck, tests and Vite build passed.
  Two manifest checks and five isolated React tests passed with mocked IPC.
- Matched the JS API to Tauri 2.12.5 after a CLI mismatch. Built a debug
  executable and a local macOS debug bundle with
  `npm --prefix frontend run desktop -- build --debug --bundles app --config '{"bundle":{"active":true}}'`.
  Launching the development binary created the local settings file and an
  app-opened entry. The test process was stopped. No consent, startup,
  camera, Windows authentication or lock action was performed.

## Remaining gate

Computer Use was not approved for FaceSentinel and the browser preview
was declined. No visual review or native tray interaction was completed.
Next validate the desktop checklist on Windows, including authorization
denials, startup reversal, lock confirmation and recovery. Live enrollment,
monitoring, authenticated armed quit and pause, and the end-to-end demo
remain gated by earlier checks. No hosted CI run or release packaging.

# Phase 5 — 2026-12-16 — in progress

Added single-model MiniFASNet V2 inference, pinned offline conversion,
original-frame enrollment checks, track-bound liveness evidence, explicit
unavailability in Diagnostics and the pad_report utility. See [reproduction
and evaluation](docs/phase5.md) and [ADR 0006](docs/adr/0006-liveness.md).

## Checks on Apple Silicon

- Verified the upstream Git blobs and SHA-256 pins. Ran
  `scripts/convert_minifas.py` three times with the pinned environment.
  Outputs matched byte for byte. A modified checkpoint was rejected before
  output. The pinned legacy PyTorch exporter emits a deprecation warning.
- `cargo test --release -p fs-face-engine -- --ignored --nocapture` passed
  all three reference checks. Four MiniFASNet crops matched OpenCV exactly.
  Maximum PyTorch probability difference was below 0.00000054.
- Passed `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`
  and `cargo test --workspace` (41 passed). Locked all-feature checks also
  passed. The first all-feature test overlapped a Vite rebuild and lost
  generated assets. Rerunning sequentially after the frontend build passed.
- Windows MSVC all-target, all-feature workspace Clippy passed with Homebrew
  LLVM on PATH. Frontend lint, typecheck, build, three manifest tests and
  six UI tests passed. The Tauri debug build without bundling passed.
- Exercised `cargo run -p fs-security --bin pad_report` with fabricated
  scores for genuine, print, phone, tablet and virtual trials only.

## Remaining gate

No consented evaluation corpus was supplied. Real APCER, BPCER, nonresponse,
lighting and virtual camera results remain unmeasured. Next calibrate on a
separate cohort and publish held-out results with counts and limitations.
No production thresholds, live tracking, camera use, enrollment, actual OS
lock or arming were enabled. Prior Windows gates and checkpoint licensing
review remain open. No model weights or biometric data were committed.

# Phase 6 — 2026-12-16

Implemented count-based potential bystander handling, configurable
confirmation and stable restoration, authenticated app selection,
Windows cover adapter, failure fallback and time-limited meeting policy.
The unarmed dashboard has a simulation timer and tray menu indication.
See [Phase 6 checks](docs/phase6.md) and [ADR 0007](docs/adr/0007-privacy-shield.md).

## Passed locally on Apple Silicon macOS

- `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`
  and `cargo test --workspace`. Also repeated Clippy and tests with
  `--all-features --locked`. Both test runs passed 51 tests. Three optional
  local model parity tests were ignored in each run.
- `cargo clippy --workspace --all-targets --all-features --locked --target x86_64-pc-windows-msvc -- -D warnings`
  with Homebrew LLVM on PATH. This cross-check includes the preview.
- In frontend, `npm run lint`, `npm test` (3 manifest and 8 dashboard
  tests) and `npm run build` including typecheck passed.
  `npm --prefix frontend run desktop -- build --debug --no-bundle` passed.

## Remaining gate

Mock layouts, worker failure and policy scenarios passed. Windows runtime
verification, mixed DPI, virtual desktops, actual visual coverage and
capture limitations remain untested. Next run the isolated preview matrix
and verify authentication and tray expiry on Windows. Prior live monitoring
gates remain open. No camera, native lock or real window preview was run.

# Phase 7 — 2026-12-16 — in progress

Added adaptive inference scheduling, a heartbeat and policy-thread
watchdog with a direct lock fallback, a synthetic benchmark, a signed
per-user NSIS release overlay, SBOM and notices generation, a license
allowlist, a release preflight and dependency audit workflows. See
[benchmark and lifecycle](docs/phase7.md), [ADR 0008](docs/adr/0008-release.md),
[security review](docs/security-review.md) and [release checklist](docs/release-checklist.md).

## Passed on Apple Silicon macOS

- `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`
  and `cargo test --workspace` (59 passed, 3 optional model checks ignored).
  The locked all-feature Clippy and test variants also passed. New tests cover
  cadence bounds, watchdog stalls, a panicking policy thread and a hung one.
  The worker tests passed six repeated runs.
- `cargo clippy --workspace --all-targets --all-features --locked --target x86_64-pc-windows-msvc -- -D warnings`
  with Homebrew LLVM on PATH.
- Frontend lint, 3 manifest and 8 UI tests, and the build passed. `npm audit` found 0 vulnerabilities.
- `tauri build --debug --no-bundle --config src-tauri/tauri.release.conf.json`
  accepted the release overlay against the Tauri schema.
- `cargo run --release -p fs-monitor --example bench`: replacement to lock
  request p95 0.036 ms. Strict absence p95 502.7 ms, which is the 500 ms
  window plus timer overhead and misses the 500 ms target. Adaptive cadence
  cuts full passes from 7.5/s to 5.0/s while verified.
- `scripts/release.py notices` covered 249 crates, 5 npm packages and 3 models.
  `preflight` reports 9 blockers and exits 1, as intended.

## Not run

Installing cargo-deny locally was denied, so no RustSec scan was run.
The audit workflow is untested. No signing certificate was used, no NSIS
installer was built, and no Windows install, update or uninstall was
run. No model timings were taken: the trusted runtime and model files are
not on this machine. The cadence and watchdog are not wired into the
shell. The owner chose to keep the 500 ms Strict window for now. It will be
revisited with calibration data. Next: wire the live pipeline with the
watchdog fallback, then run the release checklist on a clean Windows VM.

# macOS enrollment — 2026-12-16 — in progress

Added Touch ID or password verification (LocalAuthentication), login
keychain template storage, AVFoundation capture and an enrollment flow
in the dashboard. Protected settings now also verify on macOS. See
[macOS guide](docs/macos.md) and [ADR 0009](docs/adr/0009-macos-enrollment.md).

## Checks on Apple Silicon macOS

- `cargo fmt --all -- --check`, workspace Clippy (default and locked
  all-features) and `cargo test --workspace --all-features` (59 passed,
  3 ignored). Windows MSVC cross-Clippy passed with the non-macOS stubs.
- Frontend lint, typecheck, 3 manifest and 10 UI tests passed, including
  new macOS enrollment and missing-model tests with mocked IPC.
- A debug `FaceSentinel.app` was built. Its Info.plist carries the camera usage text.

## Not run

No Touch ID or password prompt, camera capture, model inference or
keychain write was performed by the agent. The owner needs to run the
flow in docs/macos.md. AVFoundation frame conversion through nokhwa is
unverified on real hardware. Liveness is off and quality values are
uncalibrated.

## Camera fix — 2026-12-16

The owner's first enrollment ended with "The camera stopped responding."
nokhwa 0.10's AVFoundation backend copies whole padded pixel buffers,
maps 4:2:0 formats to YUYV and reads with no timeout. Replaced it on
macOS with direct AVFoundation capture: 640×480 BGRA output, stride-aware
copy, a 3 second frame timeout and specific error messages. Windows still
uses nokhwa with Media Foundation. Workspace tests (60 passed, 3 ignored),
both Clippy targets, 10 UI tests and the debug app build passed. Live
capture on the owner's Mac has not been rerun yet.

## Enrollment preview — 2026-12-16

The owner completed an enrollment on their Mac and asked to see the camera
while scanning. Capture now streams a downscaled, mirrored preview with a
face guide to the enrollment screen only. 61 Rust tests (3 ignored),
both Clippy targets and 11 UI tests passed. The debug app was rebuilt.
The preview was not viewed by the agent.

## Face box — 2026-12-16

Preview frames now include YuNet face boxes, drawn green for one face and
amber for several. 61 Rust tests (3 ignored), both Clippy targets and
12 UI tests passed. The debug app was rebuilt. Not viewed by the agent.

# Live pipeline — 2026-12-16 — in progress

Wired camera, YuNet, SFace, owner matching, the policy worker, adaptive
cadence and the watchdog into the app on macOS. The owner chose a dry-run
lock, development-mode liveness and a 0.363 development threshold. See
[ADR 0010](docs/adr/0010-live-pipeline.md) and [macOS guide](docs/macos.md).

## Checks on Apple Silicon macOS

- `cargo fmt --all -- --check`, workspace Clippy (default and locked
  all-features) and `cargo test --workspace --all-features --locked`
  (70 passed, 3 ignored). New tests cover the liveness development flag,
  the matcher, engine observations and track changes, and two timed runs
  of the live loop against a real worker: owner verified then absence
  gives one lock request within 1.5 s, and a camera loss is reported.
- Windows MSVC cross-target all-feature Clippy passed with Homebrew LLVM.
- Frontend lint, typecheck, 3 manifest and 15 UI tests and the build passed.
  The debug `FaceSentinel.app` was rebuilt.

## Not run

The agent did not turn on protection, open the camera or read the
keychain. The owner needs to run the dry-run steps in docs/macos.md.
No real lock is requested anywhere in the pipeline. Session and sleep
notifications, persisted arming and Windows arming remain open.

## Real macOS lock — 2026-12-16

Protection now locks the Mac by posting Control-Command-Q through Core
Graphics, after Accessibility permission. Locks count only once macOS
reports them, through the screen lock notifications. Unlock, user
switching, sleep and wake reset or suspend the policy. The watchdog locks
directly if the policy thread fails. Dry run remains an explicit option,
and Lock now works on macOS too. See [ADR 0011](docs/adr/0011-macos-lock.md).

Formatting, both Clippy targets, Windows cross-Clippy, 70 Rust tests
(3 ignored), frontend lint, typecheck, 3 manifest and 16 UI tests and the
debug app build passed. No new Rust test covers the Core Graphics or
notification calls: they need a logged-in GUI session.

Not run: the agent posted no keystroke, locked nothing and enabled no
permission. A launch smoke test was skipped because the owner's own
FaceSentinel instance was running and the single-instance guard handed
off to it. The owner needs to run the steps in docs/macos.md.

## Remembered protection and launch at login — 2026-12-16

Protection, with its lock mode, is remembered in the settings file and
turned back on at launch; only an authenticated turn-off or withdrawn
consent forgets it. A failed restore is recorded, shown in the tray and
opens the window with Try again and Turn off. Launch at login now works
on macOS through a LaunchAgent and starts hidden. See
[ADR 0012](docs/adr/0012-remembered-protection.md).

Fixed: `arm`, `disarm` and `resume_monitoring` were missing from the
command manifest and capability, so Tauri would have refused them in the
real app. A new test keeps the three lists identical; removing one
permission was confirmed to fail it.

Checks: formatting, both Clippy targets, Windows cross-Clippy, 72 Rust
tests (3 ignored), frontend lint, typecheck, 3 manifest and 18 UI tests,
and the debug app build passed. The new build was launched with
`--autostart` for 8 seconds: it started hidden, registered the session
observers and stayed up; protection was not remembered, so nothing armed.

Not run by the agent: turning protection on, a relaunch with protection
remembered, toggling the login item, or logging out and in.

## Lock reasons in the event log and Linux review — 2026-12-16

Lock requested, lock failed, dry-run lock and protection fault entries now
store the policy's reason code (for example `ownerMissing`), and Activity
shows it under the entry. The stored code is a separate storage type so
the file format does not follow policy changes; entries without a reason
still load. The working tree also holds earlier uncommitted work: loading MiniFASNet and the
owner's `liveness-bands.txt` when arming, and bundling models in release
builds through `scripts/fetch_models.py`.

Wrote the Linux feasibility review, [docs/linux.md](docs/linux.md). No
Linux adapter was written and nothing ran on Linux.

Checks on Apple Silicon macOS: formatting, Clippy (default and locked
all-features), Windows cross-target Clippy, 76 Rust tests (3 ignored),
frontend lint, typecheck and 20 UI tests passed. The reason line in
Activity was not viewed by the agent.

Still open and not doable by the agent here: Windows hardware runs,
consented biometric and spoof data, calibration, signing credentials,
a git remote for hosted CI, and owner-run sessions on macOS.

## Linux adapters, first pass — 2026-12-16

Started the GNOME and Plasma adapters ([ADR 0014](docs/adr/0014-linux-adapters.md)):
`LogindLocker` and `observe` (logind lock, `LockedHint`/`Active`
confirmation, sleep and wake), `LinuxVerifier` (polkit `auth_self`, with
`packaging/linux/dev.facesentinel.desktop.policy`) and `LinuxVault`
(Secret Service). The only new dependency edge is zbus 5.19.0, already
in the lockfile through Tauri.

Checks on Apple Silicon macOS: formatting, Clippy (default and locked
all-features), Windows cross-target Clippy, Linux cross-target Clippy for
fs-platform, fs-storage, fs-security and fs-monitor, 79 Rust tests
(3 ignored; 3 new for the Linux parsing and session logic). The policy
XML passes `xmllint`.

Not done: nothing ran on Linux. V4L2 capture was tried and reverted:
nokhwa's V4L2 bindings need Linux kernel headers to build. The app
(`src-tauri`) is not wired for Linux yet; it builds only on Linux.

## macOS privacy shield and Linux packaging — 2026-12-16

Added `MacShield` ([ADR 0015](docs/adr/0015-macos-shield.md)): hides the
selected apps, restores only those it hid and still hidden, and reports a
failure (which locks) if a selected app is visible during a cover.
Settings now lists and saves macOS apps; meeting simulation stays
Windows-only. The shield is still not connected to live protection on
either platform.

The deb and rpm bundles now install the polkit action through
`src-tauri/tauri.linux.conf.json`; keys checked against the Tauri config
schema. No Linux package was built.

Checks on Apple Silicon macOS: formatting, Clippy (default and locked
all-features), Windows and Linux cross-target Clippy, 83 Rust tests
(4 new for the hide rules; 4 ignored, including a new read-only test
that listed this Mac's running apps and passed), frontend lint,
typecheck and 21 UI tests (1 new).

Not done by the agent: hiding a real app, the app icon (a design
decision; no SVG renderer here), and every item that needs Windows or
Linux hardware, consented data, credentials or a remote.

## macOS Milestone A — 2026-12-16

Implemented live app hiding, authenticated worker-owned meetings, camera
selection by AVFoundation ID and enrollment liveness. Existing Balanced
app selections require reapproval in Settings. See [ADR 0016](docs/adr/0016-macos-milestone-a.md)
for setup and recovery. The previous note about missing app icons was
superseded by the SVG and platform assets in ce46154.

On Apple Silicon macOS, passed `cargo fmt --all -- --check`,
`cargo clippy --workspace --all-targets -- -D warnings` and
`cargo test --workspace --locked`. Repeated Clippy and tests with
`--all-features --locked`. Both runs passed 91 tests. Four optional
checks were ignored in each run (three reference model comparisons and
the read-only Mac app listing). Frontend lint, 3 manifest tests, 27 UI
tests, typecheck and production frontend build passed with
`npm --prefix frontend run lint`, `npm --prefix frontend test` and
`npm --prefix frontend run build`.

`CI=true pnpm run tauri build -- --bundles dmg` produced the 21.71 MiB
Apple Silicon development image for code through 9a86634.
`hdiutil verify` passed. SHA-256
`0f6aab3babe3652b27cfa960f7f8598fe92970084abd07cba82b86391e14cec0`.

No live camera, Keychain or authentication prompts, app hiding or real
locks were exercised. Next run the native Milestone A acceptance checklist
in plan.md on a consenting test account. Calibration, stability testing,
licensing, distribution signing and notarization remain open. No Windows
or Linux validation was run in this macOS-only milestone.

## macOS Milestone B in progress — 2026-12-16

See [ADR 0017](docs/adr/0017-macos-calibration.md) for the profile format,
data protocol, Keychain migration and login item behavior. Live and offline
matching now use the same best-cosine score. The paired recognition reporter
and pose-aware PAD reporter ran on synthetic fixtures only.

On Apple Silicon macOS, passed `cargo fmt --all -- --check`,
`cargo clippy --workspace --all-targets --locked -- -D warnings` and
`cargo test --workspace --locked`. Both default and all-feature runs passed
98 Rust tests with four optional checks ignored (three model reference
comparisons and interactive app listing). Frontend lint, build with
typecheck, three manifest tests and 29 dashboard tests passed via npm.

Negative `cargo check -p facesentinel --locked` builds rejected a synthetic
altered detector, changed bands and distribution mode with the development
profile. `CI=true pnpm run tauri build -- --bundles dmg` created the
21.72 MiB ad-hoc development image. `hdiutil verify` passed and all mounted
model resources matched the staged files byte for byte. DMG SHA-256
`e1e742c4666cf529eb6b738c336a7f3cb87b7182faef2d56b553a36c416ff915`.

No consented subject corpus or reviewed production profile was supplied.
There is no real accuracy result or production threshold change. Signed
Keychain migration, SMAppService registration and login restore require
native acceptance. No camera, OS lock, real Keychain or login setting was
used in these checks. Other platforms remain deferred.

## 2026-12-16 — macOS Milestone C in progress

- Suspend now requests capture shutdown. The dashboard follows open
  AVFoundation sessions through native teardown, including enrollment.
  The tray distinguishes simulated actions. Worker tests cover 32 sleep
  cycles, duplicate notifications and wake while a lock is pending.
- [Benchmark and native checklist](docs/mac-stability.md). Strict p95
  reached 503.419 and 503.205 ms. Nearly all excess preceded dispatch.
  The 500 ms window is unchanged. The sampler smoke test observed the
  synthetic benchmark for 45 seconds and collected 16 samples. This
  provides no sustained app resource or real lock evidence.
- All-feature workspace tests passed (102 passed, 4 ignored), Clippy
  with warnings denied, formatting and three Python tests passed.
  Built the Apple Silicon development DMG and verified its checksum.
- Live camera, lock, login, crash, app hiding and accessibility checks
  remain pending. No owner session was armed or OS settings changed.

## 2026-12-16 — Milestone B offline Mac evaluation

- Added owner-only evaluation directories outside the repository, isolated
  calibration and held-out runs, and paired INT8/FP32 aligned-crop inference.
  Both pinned models ran on synthetic noise. The aggregate report excludes
  identifiers. Distribution checks now compare the frozen profile and
  require decided recognition and PAD groups in a matching held-out report.
- Verified 105 Rust tests with all features (4 ignored), 104 with defaults
  (4 ignored), formatting, Clippy and 5 Python tests. The synthetic runs
  establish no real accuracy or supported camera claim.
- The installed app and both local DMGs contained ad-hoc builds. Strict
  signature verification failed. The account had no valid signing identity.
  The new upgrade checker rejected the mounted app before launch. No native
  migration was attempted. A valid signed upgrade and consented trials are
  still needed. Development settings and warnings remain active.

## macOS dashboard copy

Removed the development labels from the sidebar and live status. The
version, lock mode, liveness and uncalibrated threshold remain visible.
Frontend lint, tests, type checking, DMG build and checksum passed.

The dashboard now shows lock mode and liveness. Diagnostics retains the
match threshold and calibration status. Regression tests, lint, type
checking and the Apple Silicon DMG build and checksum passed.

Removed the dashboard mode and liveness banner. Diagnostics retains both
values. Frontend tests, lint, type check and DMG verification passed.

## 2026-12-16 — Milestone D macOS qualification, distribution blocked

- Tested revision `f8d6daaa2852eda0cb87a22405251b4801219ec6`,
  FaceSentinel 0.1.0, Apple M4 Pro arm64, macOS 27.2.1 (26B131).
  The owner selected proprietary terms and retained `dev.facesentinel.desktop`.
- Local artifact `target/release/bundle/dmg/FaceSentinel_0.1.0_aarch64.dmg`
  SHA-256 `251271f322b5907ad64dc2a75f603d925025f1923ec94ad856f51f1795f616a5`.
  This is the local test image only. No distribution artifact was issued.
- Ran npm clean install, lint, 3 manifest and 30 UI tests, type checking,
  Vite, Rust formatting, Clippy with warnings denied, all-feature workspace
  tests (105 passed, 4 ignored), debug shell build, 9 Python tests including
  paired synthetic inference, and the release DMG build. All passed.
  The ignored tests require optional reference fixtures or an interactive
  process list. No Git remote is configured, so hosted CI remains pending.
- Local cargo-deny 0.22.3 passed advisories, licenses, bans and sources
  with 25 duplicate dependency warnings and 2 unused license allowances.
  npm audit reported zero vulnerabilities. npm ci warned about fsevents
  install-script approval. No dependency exceptions were added.
- Verified the live monitoring integration in src-tauri/src/monitor.rs
  and the synthetic pipeline and watchdog tests. No real session was armed.
- Mac SBOM covers 269 crates, five npm packages, three models and
  ONNX Runtime 1.23.2. All package notices have text. The packaged release
  files include privacy, deletion, hardware limitations and the license.
  MiniFASNet repository attribution does not resolve checkpoint approval.
- hdiutil checksum passed. Compared the read-only image with staged files,
  ran all three models on synthetic pixels via Cargo offline, copied the
  app into a temporary Applications directory, ejected the image, repeated
  inference and removed the temporary copy. The installed app was untouched.
- Mounted preflight exited 1 with four findings. Checkpoint rights and
  reviewed calibration remain open. Build metadata identified a development
  build. No Apple team or valid signing identity was present. The app had
  an ad-hoc linker signature without sealed resources. Strict codesign and
  Gatekeeper each exited 1. Stapler validation exited 65 with no ticket.
  No submission was made to Apple. Signing and notarization automation
  remains untested with credentials.
- Next evidence required at the actual distribution revision includes
  signed migration, clean offline startup, install, update, rollback and
  removal with verified login item and data deletion on a clean Mac.
  Follow [the distribution checklist](docs/mac-distribution.md). Local
  copy tests cannot establish these results.

## Mac Accessibility follow-up

The installed linker-signed copy failed strict bundle verification.
Local packaging now signs the full bundle ad hoc using the application
identifier. The local build retains its previous non-hardened loader
policy because a hardened ad-hoc probe could not load the pinned runtime.
Developer ID signing remains separate. Manual and automatic locking
recheck permission after the prompt. Diagnostics reports the native
post-event check and refreshes on focus. No real lock was requested.

## macOS Balanced camera breaks and Accessibility navigation

Balanced now stops capture after a fresh, live, solo owner match and
schedules another check five seconds later. The tray and dashboard show
the next check. The 1.5 s absence interval starts on detection. Strict
remains continuous. Meetings, shielding and uncertainty retain active
checks. Explicit protection and manual lock requests open Accessibility
when permission is missing. Login restore and dry runs avoid navigation.

All-feature workspace tests passed (110 passed, 4 ignored), including
a five-second worker and watchdog test. The 32 dashboard tests, three
manifest tests, Clippy, lint and type checks passed. Physical camera
restart cost, battery impact and a fresh-user permission flow still
need device acceptance. No real camera, lock or permission was changed.

## 2026-12-16 · Mac App Store preparation

Added a sandboxed Store packaging path and local privacy and support pages.
The unsigned installer passed payload extraction, signature and entitlement
checks and synthetic three-model inference. Rust formatting and Clippy passed,
110 Rust tests passed and four were ignored. All 33 dashboard, three manifest
and 12 Mac Python tests passed. Frontend lint and production build passed.
No install, live monitoring, signed Store test or upload was performed.
See docs/mac-store.md for outstanding credentials, evidence and review.

## 2026-12-16 · IDAR rename

Renamed the app to IDAR (Is Desk Auth Risk). Retained dev.facesentinel.desktop,
the existing storage keys and evaluation directory. The offline pages reference
https://idar.isauthrisk.com/privacy.html and https://idar.isauthrisk.com/support.html.
DNS did not resolve during preparation. Hosting and public verification remain open.

## 2026-12-16 · Accessibility restart prompt

An interactive Mac lock permission request now offers Quit & Reopen.
The popup rechecks access on focus and can be dismissed. The native restart
command requires idle protection and enrollment. Automatic startup remains
silent. Dashboard and native command tests passed. Live TCC testing remains open.

## 2026-12-16 · IDAR Annual

Added Store-only native StoreKit 2 integration and a free setup and dry-run path.
The requested US price is $5.00 per year with automatic renewal. Apple supplies
localized prices. The Store-native test suite and mocked dashboard tests passed.
No App Store Connect product was created and no purchase or submission occurred.
Signed sandbox testing, paid agreements and release prerequisites remain open.
