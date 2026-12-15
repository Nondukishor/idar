# Phase 3 verification

## Safe automated checks

The policy suite uses synthetic timestamps. The worker suite uses mock
capture callbacks and a simulated locker. Neither invokes LockWorkStation.

```sh
cargo test -p fs-security --test policy
cargo test -p fs-monitor --test worker
cargo test -p fs-platform
```

The platform message decoder test runs only on Windows. The desktop shell
does not start the worker. There is no armed mode, unlock command or
live biometric decision path.

## Manual Windows diagnostic

Use an interactive standard-user session on a test machine where you can
sign back in. Save open work first. Keep this diagnostic out of CI.

The observer registers a hidden top-level window for up to 120 seconds.
It does not request a lock.

```powershell
cargo run -p fs-platform --example session_probe -- --observe
```

Manually lock with Win+L and sign back in. Expect Locked followed by
Unlocked. In separate runs observe sleep and resume, then repeat on RDP
and with a second signed-in session. Check that another session's lock
does not produce a local lock confirmation.

**The following command can lock the current Windows session.** Use it
only for the separate one-shot native lock test.

```powershell
cargo run -p fs-platform --example session_probe -- --request-lock
```

The probe requires a terminal, refuses CI and waits for a typed LOCK.
It registers before submitting one request. A successful submission
alone never counts as confirmation. Sign back in through Windows within
the observation window. Check for both notifications and record elapsed
times, OS build and console or RDP context. Probe times include message
pumping. They do not measure camera latency. A timeout, failed registration
or failed submission leaves the test unresolved. Retry behavior is covered
with mocks only.

Before app integration verify the remaining camera, Windows verifier,
encrypted storage and recovery gates. Exercise worker startup, session
routing, permission denial, disconnect, suspend and critical fault display
together on Windows before enabling protection.
