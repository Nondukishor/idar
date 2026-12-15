# Phase 6 — Privacy shield development checks

Automatic protection remains off. An additional detection indicates a
potential bystander. It says nothing about gaze or intent. The policy
receives a count and saves no bystander images or embeddings.

## Dashboard

On Windows open Settings and choose **List open apps**. Select up to 16
executable paths, review the consent and choose **Verify and save**.
Clearing the list also requires Windows verification. Selected paths
are stored in local desktop.json and excluded from activity exports.
The picker reads no window titles. A path applies to all matching windows.

**Simulate saved settings** runs synthetic owner and additional-face
observations. It never changes windows, captures frames or locks Windows.
Strict and an empty selection simulate a lock. Balanced with selected
apps simulates covering after 300 ms by default and lifting covers after
1 second of stable fresh owner verification alone. Timing is configurable.
A timer tick cannot authorize restoration.

In Balanced with a saved selection, start a meeting simulation with
Windows verification. Check the tray menu and countdown, end early,
then try natural expiry with one minute selected. The maximum is one
hour. The timer is memory-only. Profile and shield edits require ending
the meeting. Owner loss, spoof, replacement and health checks remain
active in policy tests. The dashboard runs no continuous checks.

## Manual Windows acceptance checks still required

Use only disposable test content in an isolated interactive Windows
session. The following separate diagnostic lists executable paths in
the terminal. Avoid recording or sharing the output.

```sh
cargo run -p fs-platform --example shield_probe -- --preview
```

Choose a test app and type COVER to allow opaque panels for 15 seconds.
The probe exercises the adapter independently of policy, uses no camera
and cannot request a lock. Check the visual result yourself. A successful
return does not prove coverage.

- Open two windows of the same executable and one unrelated app. Check
  focus, overlap and all visible rectangles on monitors to the left,
  right and above the primary display at mixed scaling. Move and resize
  across boundaries, disconnect a display and change scale.
- Close, minimize and recreate test windows. Confirm panels follow the
  new windows, disappear for hidden ones and never reopen or reposition
  a target. Verify that only panels are destroyed at expiry.
- Try full-screen, elevated, cloaked and other virtual desktop windows.
  Unsupported windows can be omitted or cause a failure. Check desktop
  switching and pinned windows explicitly. Inaccessible processes can
  be missed entirely. Record gaps and failure reports.
- Compare local display, task switcher thumbnails, screenshots, window
  sharing and remote sessions with synthetic data. Assume each capture
  path can expose content. Panels poll roughly every 50 ms and may lag
  or obscure other apps. They provide no access control.
- Use mock tests for lock fallback. Do not infer an actual session lock
  from a policy request. Verify Windows authentication cancellation,
  app restart and tray expiry before considering the gate passed.

The Windows adapter uses [EnumWindows](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-enumwindows)
and [IsWindowOnCurrentVirtualDesktop](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nf-shobjidl_core-ivirtualdesktopmanager-iswindowoncurrentvirtualdesktop).
See [the design decision](adr/0007-privacy-shield.md).
