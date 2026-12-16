# FaceSentinel for Mac

## Privacy and controls

Camera use requires consent in Setup and macOS camera access. Enrollment
and monitoring process frames locally. FaceSentinel does not save or upload
the frames. Enrollment stores face templates in Keychain. The distribution
configuration uses the data protection Keychain. Local builds use the login
Keychain. Treat templates as sensitive biometric data.

Settings and recent activity are local to your account. Activity contains
event times and reasons. Settings can include the selected camera and apps
to hide. The activity log holds at most 256 entries and uses the retention
period selected in Settings. Exports are separate files that persist until
you remove them. No cloud account is required.

Dry run simulates automatic locks and hiding. Check Diagnostics for the
active mode. Real locking uses Accessibility access and the system lock
shortcut. Unlock through macOS. Camera failures can trigger a lock.
Closing the dashboard leaves monitoring running in the menu bar.
On Mac, Balanced switches off the camera for five seconds after a live
match with you alone. The next check can take five seconds plus camera
startup time. The 1.5 second absence timer starts on detection.
Use Strict for continuous capture. Meetings, uncertainty and active
shielding keep the camera running in Balanced mode.

## Removal

1. Turn off protection and verify with macOS. Disable Launch at sign-in
   in Settings. Confirm removal under System Settings → General → Login
   Items. Clear selected shield apps and save before uninstalling.
2. In Setup choose Delete enrollment and verify. Check that enrollment
   is gone, then withdraw camera consent. In Settings clear activity.
   If deletion fails, keep the app installed to retry. Removing an app
   alone can leave its Keychain items behind. After an interrupted upgrade
   verify both the old and new enrollment stores before removing either app.
3. Quit from the menu bar. Remove FaceSentinel from Applications. For
   complete local settings removal delete only your FaceSentinel folder
   at ~/Library/Application Support/dev.facesentinel.desktop (inside the
   app container’s Data directory for sandboxed builds), including
   activity-export.json. Delete any other export copies and remove the
   app's Camera and Accessibility grants in Privacy & Security.
4. Offline evaluation data, if collected separately, lives outside the app
   in ~/Library/Application Support/FaceSentinel-Evaluation. Follow the
   agreed retention plan for those files and any backup copies.

## Hardware and limitations

The local test configuration is Apple M4 Pro on macOS 27.2.1. Login item
registration uses macOS 13 or later. The camera pipeline requests 640×480
video. No camera, Mac family or OS release has completed production
qualification. Intel and external cameras remain unqualified.

Recognition and liveness can make mistakes. Shadows, head position,
photos, video replays and virtual inputs can affect results. App hiding
cannot prevent screenshots or screen sharing. An administrator or malicious
software in your account can interfere with protection. Keep macOS password
and automatic lock settings enabled. Strict mode waits 500 ms for absence.
Synthetic request p95 reached 503.4 ms before camera and OS delays.
