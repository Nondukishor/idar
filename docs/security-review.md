# Security review — Phase 7

Date: 2026-12-16. Scope: the workspace at the Phase 7 commits, reviewed
against plan sections 9 to 13. This is a self-review by the implementing
agent. It does not replace an independent review before release.

## Findings fixed in this phase

1. **Hung policy thread went undetected.** Nothing noticed a policy thread
   that blocked rather than exited, and a blocking `submit` from a
   supervisor would have hung with it. The watchdog now uses non-blocking
   `try_submit` and tracks real-time dispatch progress. It locks directly
   when the thread stops making progress or exits. Covered by
   `watchdog_locks_directly_when_policy_thread_hangs` and `…_panics`.
2. **Capture and inference stalls depended on samples arriving.** The
   policy's freshness watchdog only re-armed on samples. A loop that
   hung before producing anything relied on the policy deadline alone.
   Heartbeats now report these stalls as `CameraFailed` or `InferenceFailed`.
3. **Releases could ship unsigned.** Tauri signs only when configured, and
   otherwise produces an unsigned installer. The release overlay routes
   signing through a script that fails without a certificate, and CI
   rechecks the signatures.

## Mac follow-up on 2026-12-16

At `f8d6daa`, `src-tauri/src/monitor.rs` starts the policy worker and
supervisor, passes camera frames to the inference pipeline and calls the
native locker on watchdog fallback outside dry run. Pipeline, stalled
capture and watchdog panic/hang tests passed. This supersedes the missing
integration finding for Mac. It leaves real lock confirmation open.
The project now has proprietary terms. The MiniFASNet checkpoint remains
under review. Local cargo-deny and npm audits passed. See [the release
record](../PROGRESS.md) for the unsigned package findings.

## Findings at the time of Phase 7

| # | Severity | Finding | Required action |
|---|---|---|---|
| 1 | High | Live monitoring is not wired. The protections reviewed here exist as tested components only. | Wire them in, then repeat this review on the integrated path. |
| 2 | High | The Strict absence window (500 ms) plus detection latency exceeds the 500 ms p95 target. | Owner kept 500 ms on 2026-12-16. Revisit with calibration and Windows timings, and disclose the measured latency. |
| 3 | Medium | The watchdog fallback is a closure supplied by the shell. A fallback that does not call `LockWorkStation` would defeat it. | Review the integration code. Add a Windows test that the fallback reaches the native locker. |
| 4 | Medium | `Worker::submit` blocks when the queue (8) is full. A capture loop using it stalls behind a slow policy thread. Heartbeats would catch it, but late. | Use `try_submit` from capture and inference loops, and drop stale samples. |
| 5 | Medium | The MiniFASNet checkpoint license is unresolved, and there is no project LICENSE. | Legal review. Enforced by the preflight. |
| 6 | Low | Shield app selection is by executable path, which says nothing about signature or integrity (ADR 0007). | Consider Authenticode publisher matching. |
| 7 | Low | No RustSec advisory scan was run locally. Installing cargo-deny was not permitted in this session. `npm audit` reported 0 vulnerabilities. | Run the Dependency audit workflow and record its result. |
| 8 | Info | Same-user malware, administrators, debuggers and process termination can defeat user-space monitoring. | Keep this in the limitations text. Do not claim tamper resistance. |

## Areas checked without new findings

- **IPC surface.** One capability, `dashboard`, scoped to the main window,
  lists 14 explicit commands. There are no plugin defaults, shell, fs or
  http permissions. The CSP restricts sources to self and IPC, with
  `object-src`, `frame-src` and `base-uri` disabled. Sensitive commands
  call Windows verification in Rust before acting. Non-Windows builds refuse.
- **Network.** No HTTP client crate, no updater and no listener. The only
  network use is the WebView2 bootstrapper the installer downloads when
  WebView2 is missing (ADR 0008).
- **Unsafe code.** Limited to Windows FFI in `fs-platform` (lock, session,
  shield, verifier) and `fs-storage::vault` (DPAPI, atomic replace). No
  unsafe code in policy, engine or monitor. The FFI blocks were not
  re-audited line by line in this phase. Include them in the independent review.
- **Panics on external input.** Library code outside tests has no
  `unwrap` or `expect`. The only remaining `expect` is Tauri's top-level
  `run`. Poisoned mutexes are recovered, or mapped to the fail-closed store error.
- **Logging.** No `println!` or tracing in library paths. The activity log
  stores timestamps and reason codes. Shield paths are excluded from exports.
- **Storage.** Desktop settings and the DPAPI vault use atomic
  write-then-replace. Templates are DPAPI per-user, and enrollment changes
  require reauthentication.
- **Startup and uninstall.** The HKCU Run value is removed by the Tauri
  uninstaller template. App data deletion is explicit, through the
  uninstaller checkbox or `/DELETEAPPDATA`.
