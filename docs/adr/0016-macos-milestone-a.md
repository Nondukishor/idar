# 0016 — Live protection controls on macOS

This supersedes the macOS simulation limitations in 0007 and 0015.

## App hiding and meetings

After explicit consent and fresh OS verification, the app writes the selected
bundle paths and timings to local settings and records the same approval in
a separate login Keychain item. A nonempty Balanced selection must match
that item to start. Existing simulation selections need verification again.
On a mismatch or an inaccessible item, the app explains how to save again
or clear the selection. A failure between the two writes can require the
same recovery. The comparison protects against settings edits alone.
It does not authenticate a binary replaced at the same path.

Strict or an empty selection retains lock behavior. Balanced uses MacShield.
A dry run uses a simulated shield and simulated automatic locks. Real hiding
affects whole apps, including windows on other Spaces. Apps may still be
visible in sharing, the Dock and the app switcher. Manual reopening while
shielded can trigger a lock. Only stable fresh owner verification restores
apps. Stopping protection while shielded can leave apps hidden. Open them
manually after returning.

A meeting requires a verified owner, a configured Balanced shield and fresh
operation-specific authentication. The existing policy worker owns its
deadline. The menu bar and dashboard display that deadline. Ending a meeting
requires no additional authorization. A meeting cannot extend itself, persist
through relaunch or suppress owner absence, spoof or camera failures.

## Capture and recovery

AVFoundation discovery lists built-in and external cameras. With multiple
cameras and no saved selection, choose one in Settings. A sole camera is
remembered at first use. Subsequent changes require Mac verification.
Both enrollment and monitoring resolve the saved unique ID. A missing camera
blocks startup instead of falling back to a different sensor. Device IDs
stay in local settings and are excluded from activity exports.

Mac enrollment requires MiniFASNet and the bands file before capture. Each
accepted sample must pass liveness. The login Keychain write requires a
second fresh prompt. Leaving enrollment discards unsaved samples. The Mac
serializes setup changes and arming so a pending prompt cannot race another
camera start. For a missing template, enroll. For an unreadable template,
replace it in Setup. For denied Keychain access, restore access before retrying.
The thresholds remain experimental.

## Native acceptance still pending

Use a consenting test account and disposable apps. Check canceled Touch ID
and password prompts at each operation, including replacement, deletion and
disarming. Verify that canceled operations leave prior enrollment intact.
Test disconnected and reordered USB cameras and camera permission denial.
Check the tray countdown, natural expiry, early end and loss of owner while
a meeting is running. Test the hide and restoration cases from ADR 0015
across Spaces. Real lock and camera tests require explicit opt-in.
