# 0014 — Linux adapters for GNOME and Plasma

The owner asked on 2026-12-16 to start the Linux adapters for GNOME and
KDE Plasma, following the review in [docs/linux.md](../linux.md).

## What exists

| | Linux | Where |
|---|---|---|
| Lock | logind `Session.Lock()` on this process's graphical session (`LogindLocker`) | `crates/platform/src/linux.rs` |
| Lock confirmation, user switching | session `LockedHint` and `Active` through `PropertiesChanged`; hidden = inactive or locked | same, `observe` |
| Sleep and wake | manager `PrepareForSleep(true/false)` | same |
| Verification | polkit `CheckAuthorization` on action `dev.facesentinel.desktop.verify`, `auth_self`, user interaction allowed (`LinuxVerifier`) | same, plus `packaging/linux/` |
| Templates | Secret Service item in the default collection (`LinuxVault`) | `crates/storage/src/secret_service.rs` |

Pure logic (desktop check, `/proc/self/stat` start time, session state
changes) lives in `linux_support.rs` and is unit-tested on every host.

## Decisions

- **zbus 5.19.0 only.** It is already in the lockfile through Tauri, so no
  new package enters the build. No Secret Service or polkit crate: their
  async runtimes and crypto stacks were more than these few calls need.
- **Refuse unsupported desktops.** `XDG_CURRENT_DESKTOP` must name GNOME or
  KDE and the session must be `wayland` or `x11`. Elsewhere logind's lock
  may reach no locker and could never be confirmed.
- **Confirmation comes from logind, not from our request.** As on macOS and
  Windows, the policy waits for `Locked` and faults on timeout.
- **Fresh polkit prompt per operation.** `auth_self` keeps no earlier
  answer. No polkit, agent or installed action is an error, never a pass.
  The app never reads the password or calls PAM.
- **Plain Secret Service session.** The secret crosses the user's own
  session bus unencrypted; only same-user processes can observe it, and
  same-user malware is out of scope (plan §12). A locked collection is
  unlocked through the provider's prompt; dismissing it refuses. No
  default collection is an error, not a fallback file. Two matching items
  read as `Corrupt` rather than a guess.

## Not done

- Not run on Linux: everything is Clippy-checked for
  `x86_64-unknown-linux-gnu` from macOS and the pure parts are tested.
- V4L2 capture: enabling nokhwa's `input-v4l` needs Linux kernel headers to
  build its bindings, so it cannot be checked from macOS.
- App wiring in `src-tauri` (vault, lock, observe, autostart), which builds
  only on Linux (WebKitGTK). The deb and rpm bundles now install the polkit
  action (`src-tauri/tauri.linux.conf.json`); no package has been built.
