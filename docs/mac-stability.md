# macOS stability evidence

## Policy timing on 2026-12-16

Apple M4 Pro, macOS 27.2.1, release benchmark, synthetic observations at
15 FPS and a counting locker. Run with `cargo run --locked --release -p fs-monitor --example bench`.
The first failing capture timestamp is shared by the sample and the benchmark.
The policy step timestamp is taken on the worker immediately before dispatch.
Each Strict run includes 40 independent trials.

| Strict timing in ms | p50 | p95 | p99 |
|---|---:|---:|---:|
| First absent sample to request | 501.334 | 503.419 | 503.777 |
| Deadline to policy step | 1.332 | 3.416 | 3.775 |
| Policy step to counting locker | 0.002 | 0.003 | 0.003 |
| First absent sample to request, repeat with process sampling | 501.627 | 503.205 | 504.162 |
| Deadline to policy step, repeat | 1.626 | 3.203 | 4.160 |
| Policy step to counting locker, repeat | 0.002 | 0.004 | 0.017 |

Both runs exceed the 500 ms p95 goal, as did the [previous benchmark](phase7.md).
Most of the excess occurs between the deadline and the next worker step.
The test cannot separate timer wakeup from scheduling and queue delay. The
500 ms window stays intact. No busy wait was added. These runs exclude
camera sampling delay, inference, the native shortcut and OS confirmation.

## Owner-run acceptance

Use a disposable account and test apps. Record the build, chip, OS, camera,
resolution, frame rate, profile revision and manifest hash. Keep test data
local and omit images, templates, names and device identifiers. For every
row record expected and observed behavior, pass or fail and any recovery.
Mark unobserved cases pending. Stop on any unexplained loss of protection.

| Exercise | Required observation |
|---|---|
| [Enroll](macos.md) and start with Dry run checked | Compare native camera indicator, dashboard and tray. Simulated departure, replacement and spoof must never lock the Mac or hide apps. Resume must verify again. |
| Camera denied, revoked, busy, disconnected and stalled inference | Check setup guidance, fail-closed behavior during monitoring, retry and recovery. Test failures separately with a controlled fixture. |
| Armed session, only with explicit owner approval and a tested sign-in method | Save work first. Repeat departure, replacement and spoof. Independently verify the actual lock, then sign in and check fresh verification. A posted shortcut alone cannot confirm a lock. |
| [Missed notifications](adr/0011-macos-lock.md) on a test build | Withhold confirmation and verify three attempts and a visible fault. Withhold unlock and verify Resume starts fresh verification. Record user switches separately from locks. |
| Sleep, wake, user switching, pause expiry, manual resume and meeting expiry | Check capture stops on suspend, pause or lock. Allow an outstanding native read to finish. Verify trust resets after wake or unlock and bystander handling returns after meetings. |
| Tray only, authorized quit, restart, login and crash recovery | Cancel verification first. Confirm protection remains on. After authorized exit or a controlled crash, relaunch and check remembered mode, visible startup errors and recovery. |
| Balanced with disposable protected apps | Check Spaces, full screen, already hidden windows, manual reopening, quit and relaunch, screenshots and sharing. Record any visible exposure and restoration errors. |
| Accessibility and local records | Navigate using keyboard and VoiceOver. Check prompts, denied access, export contents, retention, deletion and canceled deletion using disposable data. |

## Measurements

With FaceSentinel already running, get its PID from Activity Monitor.
Run separately during tray-only and dashboard use, on battery and AC.

```sh
python3 -I scripts/mac_stability.py sample PID --seconds 3600 --interval 10
```

The sampler reads only process start time, cumulative CPU time, RSS, system
battery state and hardware/OS metadata. It aborts on process loss or changed
start time. CPU is relative to one core. RSS includes the main app UI and
excludes separate WebKit processes. Record those separately in Activity
Monitor. Compare CPU to 5% and isolate engine memory before judging the
100 MB engine target. Battery points reflect the whole system. Repeat with
monitoring off under comparable load. Mixed or charging samples yield null.

For independently timed trials use one CSV per configuration and scenario.
Use monotonic timestamps from a test trace. Measure from first absent
capture to first request and then from that request to actual lock
notification, including retries. Do not infer millisecond timings from
rounded activity timestamps. Leave a missing confirmation blank and use
a comma alone for a missing request. Example synthetic data follows.

```csv
absence_to_request_ms,request_to_confirmation_ms
503,90
507,
,
```

```sh
python3 -I scripts/mac_stability.py report trials.csv --monitored-seconds 7200 --false-locks 1
python3 -IB -m unittest discover -s scripts -p test_mac_stability.py
```

Report nearest-rank percentiles alongside missing counts. Supply actual
owner-present monitored time and independently classified false locks.
Exclude intentional test locks, paused time and dry runs. This offline
report does not collect event timestamps or infer false locks automatically.
