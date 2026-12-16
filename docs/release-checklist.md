# Release checklist

For the current macOS release use the [distribution checks](mac-distribution.md)
and [Milestone D](../plan.md#d-qualify-the-distribution-build). Local Mac
preflight uses the native architecture. The historical checklist below
covers the deferred Windows release.

## Deferred Windows checklist

Do not publish a release, or describe one as protective, until every item
is checked. `python3 -I scripts/release.py preflight` automates the items
marked (auto). It exits non-zero while any of them are open.

## Product gates

- [x] Live capture, inference, cadence, watchdog and policy are connected
      in the shell. The watchdog fallback calls the native locker directly.
- [ ] Phase 1 to 6 hardware gates pass on Windows: capture latency,
      lock and session notifications (console, RDP, sleep/resume,
      multiple sessions), reauthentication, DPAPI storage and shield coverage.
- [ ] Recognition threshold and liveness bands are calibrated on a
      consented, subject-disjoint set. Held-out FAR, FRR, APCER and BPCER
      are published with counts. (auto: listed as an open gate)
- [x] The owner has decided on the Strict absence window: keep 500 ms
      for now (2026-12-16). Revisit with calibration and Windows timings,
      and state the measured absence-to-lock latency in the limitations text.
- [ ] Performance is measured on documented reference hardware: p50, p95
      and p99 for capture-to-decision and decision-to-confirmed-lock, CPU,
      RSS, battery and false locks per hour.
- [ ] Recovery: a lockout always ends with the normal Windows sign-in.
      Startup can be disabled and the app uninstalled by a standard user
      without FaceSentinel running. Templates can be deleted after
      reauthentication. A corrupt template never disables protection silently.

## Legal and supply chain

- [x] A proprietary project LICENSE was chosen by the owner.
- [ ] (auto) MiniFASNet checkpoint redistribution rights are confirmed.
      The manifest license no longer says pending.
- [ ] (auto) Every shipped crate and npm package uses an allowed license.
- [ ] (auto) Notices include license text for every shipped component.
      Regenerate Windows notices when Windows work resumes.
- [ ] (auto) Model files to bundle match the manifest SHA-256 pins
      (`FS_MODEL_DIR`). The ONNX Runtime binary is pinned and hashed the same way.
- [ ] `cargo deny check` and `npm audit` pass in the Dependency audit
      workflow. Any advisory ignore has a written reason.
- [ ] Privacy policy, consent text, limitations and supported hardware
      are published with the release.

## Build and signing

- [ ] (auto) `FS_SIGN_THUMBPRINT` and `FS_TIMESTAMP_URL` are set and backed
      by a code-signing certificate the owner controls.
- [ ] The manual Windows release workflow succeeds, and its Authenticode
      check reports Valid for the installer and executable.
- [ ] (auto) Versions agree across Cargo.toml and tauri.conf.json.
- [ ] Installer SHA-256 recorded in the release notes.

## Install lifecycle (clean Windows VM, standard user)

- [ ] Fresh install, startup opt-in, update over the previous signed
      release, refused downgrade, rollback by uninstall then reinstall,
      uninstall keeping data, and uninstall deleting data. Steps are in
      [phase7.md](phase7.md#install-update-and-uninstall).
- [ ] No service, scheduled task, firewall rule or network listener is added.
