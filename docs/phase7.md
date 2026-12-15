# Phase 7 — Optimization and release preparation

Automatic protection remains off. Phase 7 adds the scheduling and
supervision pieces a live pipeline needs, plus release tooling. Neither
is connected to a camera in the desktop shell yet.

## Adaptive inference

`fs_monitor::cadence::Cadence` decides per frame whether to skip, run
detection only, or run detection, identity and liveness together.

- Full passes run at 10 Hz (`Rates::DEFAULT.fast`) whenever the policy is
  Starting, Uncertain, Shielded, covered or in a meeting.
- After 2 seconds of continuous verification, full passes relax to 5 Hz.
  Detection still runs at 10 Hz between them.
- A detection-only pass that finds anything other than exactly one face
  forces a full pass on the next frame and restarts settling.
- Construction fails unless the relaxed interval is at most half the
  policy freshness bound. The other half is reserved for frame spacing
  and inference latency. `completed()` reports when a pass used that margin.
- Detection-only results never claim owner presence. A caller submits one
  only to report absence, which can start the deadline sooner.
- Identity and liveness stay bound to the same frame and track. The policy
  rejects reused liveness evidence, as before.

ONNX Runtime sessions remain capped at two intra-op threads.

## Watchdog

`fs_monitor::watchdog` adds heartbeats for the capture and inference
loops. A loop that has not beaten within the limit is reported once per
stall as `CameraFailed` or `InferenceFailed`, which the policy turns into
a lock request. `rearm()` resets it after an intentional capture stop.

The supervisor also watches the policy thread itself. It sends ticks with
non-blocking `try_submit`. If the thread has exited (including a panic)
or has not finished an event within the limit, it calls a fallback once
and exits. The shell must make that fallback a direct native lock
request. Choose a limit longer than the slowest expected lock call.

## Benchmark report

Command: `cargo run --release -p fs-monitor --example bench`

Run on 2026-12-16 on an Apple M4 Pro, macOS 27.2.1, rustc 1.100.1. All
inputs are synthetic and a counting locker replaces the native call.
This measures policy and thread overhead only: no capture, inference,
camera or OS lock latency is included.

| Measurement | p50 ms | p95 ms | p99 ms | max ms |
|---|---:|---:|---:|---:|
| Replacement to lock request (200 runs) | 0.020 | 0.036 | 0.059 | 0.072 |
| Strict absence to lock request (40 runs) | 501.380 | 502.710 | 503.915 | 503.915 |
| Balanced absence to lock request (20 runs) | 1503.703 | 1505.035 | 1505.037 | 1505.037 |

| Policy step, owner sample (100000 steps) | p50 µs | p95 µs | p99 µs | max µs |
|---|---:|---:|---:|---:|
| | 0.042 | 0.125 | 0.125 | 4.542 |

Absence latency is measured from capture of the first absent frame. It is
the configured window (500 ms Strict, 1500 ms Balanced) plus up to about
5 ms of timer overhead. **This misses the plan's aspirational target**
of p95 absence-to-lock-request at or below 500 ms in Strict. That target
also has to absorb detection latency. Meeting it means shortening the
Strict window. That is a security policy change. On 2026-12-16 the owner
decided to keep 500 ms for now and revisit it once calibration and Windows
timings exist. Until then the 500 ms target is not met. Release text must
report the measured latency rather than claim the target.

Adaptive cadence over a simulated 10 minute verified session at 15 FPS:

| Schedule | Full passes | Per second | Detection-only | Max full gap |
|---|---:|---:|---:|---:|
| Fixed 10 Hz | 4500 | 7.5 | 0 | 133 ms |
| Adaptive | 3005 | 5.0 | 2990 | 200 ms |

That is a third fewer identity and liveness passes while verified, at
the cost of up to 200 ms between full observations. Real CPU, RSS,
battery and false-lock rates depend on model timings that were not
measured. The trusted ONNX Runtime and model files are not present on
this machine. With `FS_RUNTIME` and `FS_MODEL` set, the same command
also times YuNet on a 640×480 frame.

Still to measure on documented Windows reference hardware:
capture-to-decision and decision-to-confirmed-lock separately, average
CPU, engine RSS, UI footprint, battery impact and false locks per hour.

## Release build

```sh
python3 -I scripts/release.py notices
python3 -I scripts/release.py preflight
npm --prefix frontend run desktop -- build --config src-tauri/tauri.release.conf.json
```

The overlay builds a per-user NSIS installer. Every binary is signed
through `scripts/sign-windows.ps1`, which stops the build when
`FS_SIGN_THUMBPRINT` or `FS_TIMESTAMP_URL` is missing, or when signtool
verification fails. `.github/workflows/release.yml` is manual. It rechecks
the Authenticode status of the installer and executable after the build.
The preflight currently reports nine blockers and exits non-zero. See
[the release checklist](release-checklist.md).

`notices` writes a CycloneDX 1.5 SBOM and third-party notices for the
249 crates (Windows target, runtime edges only) and 5 npm packages that
ship, plus the three models. Six crates have no license text in their
published source. They are listed in `missing-license-text.txt` and need
texts added by hand before release.

## Install, update and uninstall

These steps have not been run. They need a signed build on a clean
Windows virtual machine with a standard user account:

1. Install. Confirm the SmartScreen publisher, the per-user install path,
   the Start menu entry and that no service or scheduled task was added.
2. Enable startup in the dashboard. Confirm the HKCU Run value
   `FaceSentinel` exists.
3. Update. Run a newer signed installer over the existing install. Confirm
   that settings, the activity log and templates survive and the Run value is kept.
4. Downgrade. Run an older installer. It must refuse in silent and passive
   modes because `allowDowngrades` is false. For a rollback, uninstall
   while keeping data, then install the older build.
5. Uninstall, leaving "Delete the application data" clear. Confirm the Run
   value is removed and the notice names the retained data folder.
6. Uninstall with the box ticked, or `/DELETEAPPDATA`. Confirm
   `%LOCALAPPDATA%\dev.facesentinel.desktop` and `%APPDATA%\dev.facesentinel.desktop`
   are gone.

Recovery after a lockout is always the normal Windows sign-in.
FaceSentinel never blocks it. Before arming exists, document and test a
standard-user path to disable startup without the app: remove the Run
value, or uninstall from Settings.
