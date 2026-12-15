# Desktop development guide

Launch from the repository root with Node 26, stable Rust and the Tauri 2 build prerequisites.

```sh
npm --prefix frontend ci
npm --prefix frontend run desktop -- dev
```

The dashboard starts with protection off. Closing its window hides it to the
tray or menu bar. Use Open FaceSentinel there to return. A second launch
requests focus for the same dashboard. Use Quit FaceSentinel to exit.

## What works in this build

- **Overview** shows protection, camera and verification status, the selected
  absence profile and recent events. Run simulation uses a virtual clock and
  a mock locker. It never opens a camera or calls the operating system lock.
- **Setup** records or withdraws local camera consent. Recording consent
  does not start capture or request OS camera permission. Windows users can
  test the OS verification prompt. Its result cannot authorize enrollment.
  Live enrollment stays blocked.
- **Settings** offers balanced (1.5 s) and strict (0.5 s) absence profiles
  for simulation. Changing profiles and toggling Windows launch at sign-in
  require fresh Windows verification. Startup is opt-in and opens the
  dashboard. Protection stays off. App selection awaits Phase 6.
- **Activity** shows the newest 256 entries at most. The default retention
  is 30 days. Timestamps and reason codes are kept with versioned settings
  in desktop.json under the Tauri local app data directory. Entries expire
  on opening, reading or updating the store. Clearing the log and changing
  retention require Windows verification. Export writes activity-export.json
  in the same directory and replaces the previous export. Clearing history
  leaves exported copies untouched.
- **Diagnostics** reports current capabilities and can rerun the simulation.
  **Recovery** explains OS sign-in and unavailable features. There is no
  app unlock, credential reset or biometric recovery bypass.

**Windows Lock now requests a real lock.** The dashboard asks for confirmation.
The tray action submits immediately. Save work and verify sign-in access before
testing either. The log distinguishes submission from rejection. A submitted
request does not prove the session locked. Use the [session observer](phase3.md)
to check confirmation separately.

## Remaining interactive checks

On a standard-user Windows test machine, check keyboard and screen reader
navigation, startup opt-in and opt-out, tray reopen, explicit quit and
second-instance behavior. Cancel each Windows prompt and confirm no protected
change takes place. Confirm one successful test cannot authorize a later
operation. Check persistence after restart and denied write access.
Exercise lock and unlock on a consenting test desktop outside CI.

Live camera and verification gates from Phases 1–3 remain open. Before
enabling armed mode, validate secure enrollment, recovery, policy worker
lifetime during window closure, session routing, authenticated pause and
quit, critical fault visibility and end-to-end lock timing.
