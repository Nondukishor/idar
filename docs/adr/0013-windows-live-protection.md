# 0013 — Live protection, enrollment and timed pause on Windows

The owner asked on 2026-12-16 for the timed pause on Windows. Windows had
no live protection to pause, so it was built first, reusing the macOS
pipeline (ADR 0010, 0011, 0012).

## One pipeline, small per-OS shims

`src-tauri/src/enroll.rs` and `monitor.rs` now run on macOS and Windows.
Everything that differs lives in `src-tauri/src/platform.rs`: the
template vault, the native lock call, the lock-readiness check, the
camera id type and wording that names system settings. Other platforms
keep the "unavailable" stubs.

| | macOS | Windows |
|---|---|---|
| Templates | login keychain (`MacVault`) | DPAPI file `templates.dpapi` in the per-user app data folder (`WindowsVault`) |
| Verification | Touch ID / password | Windows Hello / PIN, started on the main window's UI thread |
| Lock | Lock Screen shortcut, needs Accessibility | `LockWorkStation` |
| Lock confirmation | distributed notifications | WTS session notifications |
| Lock readiness | Accessibility granted | session observer running |

## Verification without a window: `Authorizer`

The vault and the policy worker must verify the owner for a specific
operation, but on Windows the Hello prompt has to start on the thread
that owns its parent window. `fs_platform::Authorizer` is a shared
`Fn(Operation) -> Future`; the app's implementation (`crate::authorizer`)
runs the same `authorize` path as the commands, so the UI-thread rule is
kept in one place. Every call prompts afresh.

`WindowsVault` now takes an `Authorizer` instead of a `WindowsVerifier`
and owns itself like `MacVault`, so a candidate enrollment can be held
between capture and save. `Worker::request_pause` and `request_meeting`
take an `Authorizer` on every platform, which also lets tests drive them
with a fake.

## Session events

`fs_platform::observe_windows_session` creates a hidden top-level window
on its own thread (a message-only window would miss power broadcasts),
registers it for WTS notifications and handles messages in its window
procedure, because sent messages such as `WM_POWERBROADCAST` are
delivered inside `GetMessageW`. Lock and unlock of this session, suspend
and resume reach the policy as on macOS.

If the observer cannot start, real-lock protection refuses to turn on: a
lock could never be confirmed and would end in a fault. Dry run still
works.

## Timed pause

Shared with macOS: tray **Pause protection** › 5, 10 or 15 minutes, the
camera is off while paused, the countdown is in the tray status line and
tooltip (macOS also shows it beside the menu bar icon), and protection
resumes and re-verifies on time or with **Resume protection** /
**Resume now**. On Windows the window is shown before the Hello prompt so
the dialog has a visible owner.

## Not verified

Type-checked and linted for `x86_64-pc-windows-msvc` from macOS only. It
has not run on Windows: camera capture through Media Foundation, the
Hello prompt from a tray action, DPAPI save/load in the app, WTS
confirmation, sleep/resume and the onnxruntime DLL all need an owner run
on real hardware.
