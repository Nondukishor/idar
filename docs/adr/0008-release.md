# 0008 — Adaptive scheduling, supervision and release packaging

Adaptive inference may only remove work while the owner is continuously
verified. It may never stretch the gap between full observations past half
of the policy freshness bound. Detection-only passes can report absence but
never owner presence, so a relaxed rate cannot extend trust. Any
unexpected face count escalates to a full pass on the next frame.

The watchdog sits outside the policy thread and treats three conditions as
failure: a stalled capture or inference heartbeat, an exited policy
thread, and a policy thread that stops finishing events. The first goes
through the policy as an ordinary failure event. The other two bypass
the policy, which can no longer be trusted to act, and request a native
lock directly. The supervisor never blocks on the policy queue. A process
kill, debugger or administrator still defeats all of this; see
[the security review](../security-review.md).

Releases are per-user NSIS installers. A per-user install needs no
elevation. Monitoring must run in the interactive session, and no
service is justified yet. Every bundled binary is signed through a
script that fails the build when signing is not configured. A build
cannot silently come out unsigned. `allowDowngrades` is false, so an old
signed installer cannot be replayed over a newer version without an
explicit uninstall.

No updater plugin is included. Automatic updates would add a network
service, which the plan says requires an explicit decision. Updates are
signed installers the user runs. The Tauri uninstaller already removes the
HKCU Run startup value and offers to delete the app data folders. A hook
tells the user where retained templates and logs remain when they decline.

The WebView2 install mode is left at the Tauri default, which downloads the
bootstrapper at install time if WebView2 is missing. Windows 11 includes
it. Offline installs on older systems need the offline installer mode at
about 127 MB more, which is a packaging decision for the owner.

Release notices and the SBOM cover only runtime dependencies for the
Windows target, not build or dev tools. The license allowlist includes
MPL-2.0 for five CSS parsing crates pulled in by Tauri. MPL-2.0 is
file-level copyleft and is satisfied by the notices and unmodified sources.
