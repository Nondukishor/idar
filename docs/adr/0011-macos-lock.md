# 0011 — Real screen lock on macOS

The owner asked for a real lock on macOS on 2026-12-16. This supersedes
the dry-run-only part of [ADR 0010](0010-live-pipeline.md). Dry run stays
available as an explicit choice when turning protection on.

## Lock

macOS has no documented API that locks the session immediately.
`SACLockScreenImmediate` (login.framework) is private, and the plan
forbids undocumented mechanisms. FaceSentinel instead posts the system's
own Lock Screen shortcut, Control-Command-Q, with `CGEventCreateKeyboardEvent`
and `CGEventPost` at the HID tap. These are documented Core Graphics
calls. Posting events needs the user's permission under Privacy &
Security › Accessibility. The app checks it with
`CGPreflightPostEventAccess` and asks with `CGRequestPostEventAccess`.
Without it, protection does not turn on in real mode; nothing falls back
to dry run silently.

A posted shortcut is not proof of a lock. The user may have remapped it,
or another app may hold secure input. The policy treats the request as
pending until the OS reports a lock, retries up to three times three
seconds apart, and then shows a critical fault. It never reports locked
on its own.

If the policy thread dies or hangs, the watchdog posts the shortcut
directly, as ADR 0008 requires.

## Confirmation and session events

Observed on the main thread for the life of the process:

| Notification | Event |
|---|---|
| `com.apple.screenIsLocked` (distributed) | Locked |
| `com.apple.screenIsUnlocked` (distributed) | Unlocked |
| `NSWorkspaceSessionDidResignActiveNotification` | Locked (user switched away) |
| `NSWorkspaceSessionDidBecomeActiveNotification` | Unlocked |
| `NSWorkspaceWillSleepNotification` | Suspend |
| `NSWorkspaceDidWakeNotification` | Resume |

The two distributed notifications are widely used but not documented by
Apple. They are only observed. If they stop being posted, locks are no
longer confirmed and the policy faults visibly, which is fail-closed.
Events are forwarded to the controller's queue and never block the main
thread.

After any unlock, the policy restarts capture and requires a fresh owner
match within the start-up window. The dashboard's Resume action also
stands in for a missed unlock notification. It only restarts
verification and never relaxes it.

## Limits

- Debug builds are ad-hoc signed. macOS ties the Accessibility grant to
  the code signature, so a rebuild may need the permission granted again.
- Same-user malware, administrators and a compromised OS can still
  defeat or block the shortcut.
