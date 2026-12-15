# Linux feasibility review

Status: review 2026-12-16; adapters started, see
[ADR 0014](adr/0014-linux-adapters.md). Nothing here was run on Linux; every point below needs checking on each desktop before it is
claimed as supported (plan §14, Phase 8 gate).

## Summary

Linux is feasible for a narrow, explicitly listed set of desktops: GNOME and
KDE Plasma sessions under systemd-logind, with a Secret Service provider.
Everything else should be reported as unsupported at arming time, not run
in a degraded mode. The privacy shield cannot work on Wayland and should
fall back to locking.

## Per concern

| Concern | Mechanism | Feasibility | Gaps and fail-closed rule |
|---|---|---|---|
| Camera | V4L2 through nokhwa's native backend; xdg-desktop-portal Camera (PipeWire) only if sandboxed | Good for V4L2 on a normal install | A Flatpak build would need the portal path; webcam-busy and permission errors differ per driver and need probing |
| Lock request | systemd-logind `Session.Lock()` on D-Bus (what `loginctl lock-session` calls) | Good where a screen locker listens for logind's `Lock` signal (GNOME Shell, Plasma) | logind only emits a signal. With no listening locker nothing locks, so the request must be confirmed or treated as failed |
| Lock confirmation | logind session `LockedHint` property changes; desktop screensaver `ActiveChanged` as a second signal | Good on GNOME and Plasma, which set `LockedHint` | Desktops that never set `LockedHint` cannot confirm a lock: refuse to arm there |
| Session and sleep | logind `Lock`/`Unlock` signals, `PrepareForSleep(bool)` on the manager | Good under systemd-logind | Non-systemd systems (elogind, none) are unsupported until tested |
| Reauthentication | polkit `CheckAuthorization` for an app action with `auth_self` (not `auth_self_keep`), with user interaction allowed | Feasible; gives a fresh OS prompt per protected change | Needs a `.policy` file installed under `/usr/share/polkit-1/actions` by the package. No polkit agent running means no prompt: block protected changes. Never read the password in-app or call PAM directly |
| Template storage | Secret Service API (gnome-keyring, KWallet 5.97+, KeePassXC) | Good on GNOME and Plasma | A locked or missing collection must block enrollment and arming, never fall back to a plain file |
| Launch at login | XDG autostart entry in `~/.config/autostart` | Good | None known |
| Tray and countdown | Tauri tray through libayatana-appindicator | Partial | Stock GNOME shows no tray icons without an extension, so the pause countdown and controls also need to live in the window |
| Privacy shield | X11: EWMH minimize of other clients' windows. Wayland: no protocol lets a client hide other clients' windows | X11 only, best effort | On Wayland the shield is unavailable: an additional face locks, as on macOS today |
| Models and runtime | ONNX Runtime publishes Linux x64 and aarch64 builds | Good | Pin and hash the runtime in `scripts/fetch_models.py` as for macOS and Windows |
| Packaging | Tauri deb, rpm and AppImage bundles | Good for deb/rpm | AppImage cannot install the polkit policy; ship deb/rpm first |

## Proposed first scope

1. Supported: GNOME 46+ and Plasma 6 on Wayland and X11, systemd-logind,
   Secret Service, deb/rpm packages.
2. At arming, check in this order and refuse with a clear reason before any
   camera prompt: logind session found, polkit action installed and agent
   reachable, Secret Service collection unlocked, `LockedHint` observable.
3. Adapters to write, each behind the existing traits: `ScreenLocker` and
   session notifications (logind over D-Bus), `TemplateStore` (Secret
   Service), the verification prompt (polkit), autostart, camera (nokhwa
   V4L2 first).
4. Shield: none on Wayland; consider an X11 adapter only after the others
   pass their tests.

## Open questions for the owner

- Which distributions and desktops to test first, and on what hardware.
- Whether a D-Bus crate (zbus) and a Secret Service crate may be added;
  each needs a license and RustSec check before it goes in.
- Whether Flatpak distribution is wanted, which changes the camera and
  polkit design.
