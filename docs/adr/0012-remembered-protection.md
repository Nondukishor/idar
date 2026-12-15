# 0012 — Remember protection and launch at login on macOS

The owner asked on 2026-12-16 for protection to survive a relaunch and
for FaceSentinel to start at login.

## Remembered protection

`desktop.json` gains `protection: { dryRun } | null`. Turning protection
on sets it. It is cleared only by **Turn off protection**, which needs
fresh Touch ID or password verification, or by withdrawing camera
consent. Quitting (also verified) keeps it, so the next launch restores
it. The store refuses a remembered value without consent, both when
writing and when loading.

At launch, remembered protection is turned on through the same path as
the button: models, keychain templates, camera and, in real mode,
Accessibility permission are checked again. The policy then needs a
fresh owner match within its 10 s start-up window, or it locks (plan §9:
startup with protection enabled).

If restoring fails (missing models or enrollment, keychain refused,
camera or Accessibility permission revoked), protection does not start.
The failure is recorded as a protection fault, the tray says *Protection
didn't start*, and the window opens with **Try again** and **Turn off
protection**. The app does not lock in that case: with no working
pipeline it could not verify the owner, and locking at every login would
risk a lock loop. This is a visible failure, not a silent downgrade.

The flag is in a user-writable file. Same-user malware could clear it,
which is outside the protection boundary, as for the rest of the app.

## Launch at login

`tauri-plugin-autostart` is now also used on macOS, with a per-user
LaunchAgent in `~/Library/LaunchAgents`, because SMAppService needs a
signed bundle. Changing it needs verification, as on Windows. The login
item passes `--autostart`, which starts the app with its window hidden;
the tray shows the state. macOS may show a "background item added"
notice. The LaunchAgent points at the executable path, so moving or
rebuilding the app to another location needs the setting toggled again.

## Command allowlist fix

`build.rs` declares an app manifest, so Tauri refuses commands not listed
there and in `capabilities/main.json`. The `arm`, `disarm` and
`resume_monitoring` commands from ADR 0010 were missing, so the
protection buttons would have been refused in the real app; mocked UI
tests could not see it. They are now listed, and a test fails if the
handler list, the manifest and the capability ever differ.
