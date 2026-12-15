# 0015 — macOS privacy shield hides apps

ADR 0007 covers selected windows on Windows with opaque windows that
FaceSentinel owns. macOS had no shield adapter (plan §14, Phase 6).

## Decision

`MacShield` (`crates/platform/src/shield/macos.rs`) hides the selected
apps with `NSRunningApplication.hide`, the same as the app's own Hide
command, and needs no extra permission. Apps are identified by bundle
path, chosen in Settings from `running_apps` (regular Dock apps other
than FaceSentinel).

Rules, in `shield/hide.rs` and unit-tested on every host:

- Restore only apps FaceSentinel hid, and only while they are still
  hidden. An app the user showed again or quit is left alone; one the
  user hid before the cover is never touched.
- While covered, a selected app that is visible 750 ms after the cover
  began counts as a failure. That includes an app launched during the
  cover and one the user showed again. Shield failures request a lock
  (ADR 0007), so the shield fails closed.
- A refused hide request is an error at once.

## Why hide instead of covering windows

Covering windows on macOS needs AppKit panels on the main thread that
follow every window's position across Spaces and full-screen apps, plus
Screen Recording or Accessibility permission to learn window bounds.
Hiding needs neither and cannot lag a moving window. The trade-off is
that the user does not see their app under a cover: it disappears and
comes back.

## Limits

Visual privacy only, as on Windows. Hidden apps still show in the Dock
and the app switcher, may appear in screen sharing that captures them,
and can show themselves. The shield is not connected to live protection
on either platform yet (ADR 0007): with protection on, an additional
face still requests a lock. Settings can now list and save macOS apps;
the meeting simulation stays Windows-only. Hiding was not exercised by
the agent; only the read-only app listing ran on a real Mac.
