# macOS enrollment (development)

Protection can be turned on from the Overview once you have enrolled.
It locks the screen with the system Lock Screen shortcut, or runs as a
**dry run** that only logs lock requests if you choose that. See
[ADR 0010](adr/0010-live-pipeline.md) and [ADR 0011](adr/0011-macos-lock.md).
See [Mac profiles and migration](adr/0017-macos-calibration.md) for the distinction between local and distribution builds.

- **Verification.** `fs_platform::MacVerifier` uses LocalAuthentication
  with `LAPolicyDeviceOwnerAuthentication`. The system prompt offers Touch ID
  (or a paired Apple Watch) and always falls back to your login password.
  Each operation creates a new context with no reuse window, so every
  protected change prompts again. The other protected settings (profile,
  retention, clearing activity) use the same prompt on macOS.
- **Storage.** `fs_storage::MacVault` stores the encoded templates as a
  generic password item in the development build’s login keychain (service
  `dev.facesentinel.desktop`, account `face-templates`). The item is marked
  not to synchronize. Starting, saving and deleting an enrollment each
  require verification. A status check reads attributes only, never the secret.
- **Camera.** Direct AVFoundation capture (`fs-camera/src/native_mac.rs`).
  The video output is asked for 640×480 BGRA. Rows are copied by stride
  into packed RGB, and only the latest frame is kept. nokhwa's macOS
  backend was dropped: it copied padded buffers as if packed and labeled
  4:2:0 formats as YUYV, so every frame failed validation. The app
  asks for camera access on first use. `src-tauri/Info.plist` provides the
  usage text. The camera runs only during capture and stops before saving.
- **Preview.** While capturing, the enrollment screen shows a mirrored
  live preview with a face guide. Frames are downscaled to 320×240 and
  sent to the window through a Tauri channel at about 15 per second. They
  are drawn on a canvas and never stored. Nothing is shown outside capture.
  Each preview frame carries the detector's face boxes, drawn green for
  exactly one face and amber when more than one is in view. That detection
  is for display only. Enrollment runs its own checks on the frame.

## Set up the models

Put three files in `~/Library/Application Support/dev.facesentinel.desktop/models/`.
The dashboard shows the folder and lists any that are missing.

| File | Source |
|---|---|
| `face_detection_yunet_2023mar.onnx` | `sourceUrl` of `yunet` in [models/manifest.json](../models/manifest.json) |
| `face_recognition_sface_2021dec_int8.onnx` | `sourceUrl` of `sface-int8` |
| `libonnxruntime.dylib` | The ONNX Runtime CPU release for your architecture from Microsoft (tested with 1.23.2). Copy `lib/libonnxruntime.<version>.dylib` to this name. |

Mac enrollment and protection both require the liveness files.
Development builds use them when both are present.

| File | Source |
|---|---|
| `minifasnet_v2_2.7_80x80.onnx` | `minifas.onnx` from the conversion in [phase 5](phase5.md#reproduce-the-conversion). |
| `liveness-bands.txt` | One line, `SPOOF_MAX LIVE_MIN`: the bands you validated with `pad_report` on a consented trial set. There is no default. |

### Release builds

A non-debug `tauri build` bundles these files in the app's resources, and
the app uses them instead of the folder above. Before Cargo runs,
`scripts/tauri.mjs` calls `scripts/fetch_models.py`, which downloads YuNet,
SFace and the ONNX Runtime 1.23.2 archive, converts MiniFASNet V2 from its
pinned checkpoint, and checks each against its SHA-256 pin. Downloads and
the conversion environment are cached in `target/model-cache`. Set
`FS_MODEL_DIR` to a folder of already verified files to skip downloads.

The checked-in bands and matching development profile are experimental.
For an evaluated build, supply the reviewed bands and profile together,
as described in [ADR 0017](adr/0017-macos-calibration.md). A release build
pins its staged runtime and verifies the models and bands before use.

## Enroll

```sh
npm --prefix frontend run desktop -- build --debug --bundles app --config '{"bundle":{"active":true}}'
open target/debug/bundle/macos/IDAR.app
```

Open **Setup**, record consent and choose **Verify with Touch ID or
password**. On the enrollment step choose **Verify and start**, verify,
and allow camera access. Face the camera in good light and turn your head
slightly. Seven samples are collected, at least 400 ms apart. Then
choose **Verify and save** and verify again. **Replace enrollment** and
**Delete enrollment** each require verification as well.

## Limitations

- Liveness is required. The local quality gates (detector score 0.9,
  face at least 96 px, sample agreement cosine 0.5, sharpness 15) are
  uncalibrated development values. A photo or video might enroll. The UI says so.
- Development builds are unsigned. After a rebuild, macOS may ask again for
  camera access, and may show a keychain prompt if the app later reads the
  item. Signing and the data-protection keychain need an Apple Developer identity.
- Same-user malware, administrators and a compromised OS are outside the
  boundary, as on Windows.
- Monitoring matches against the keychain templates with an uncalibrated
  0.363 cosine threshold. It runs liveness only when the model and bands
  are installed, and otherwise only in development mode: a release build
  refuses to arm without them, before asking for any permission.
  Enrollment checks liveness on each accepted sample.
- Locking needs Accessibility permission, and a rebuilt debug app may
  need it granted again.
- Launch at login uses SMAppService on macOS 13 and later. Verify migration
  of a previous LaunchAgent in Settings. Confirm any pending approval in Login Items.

## Live protection

1. Enroll as above, then open **Overview** and choose **Turn on
   protection**. Leave **Dry run** unticked for a real lock. If access is
   missing, IDAR requests permission and opens System Settings
   at Privacy & Security › Accessibility. Enable IDAR and return to the app.
   Choose **Continue** if access is active, **Quit & Reopen** to refresh
   permission or **Later** to dismiss. If protection is still off, choose
   **Turn on protection** again. An automatic launch will
   wait for **Try again** before opening Settings. The
   app checks the models, reads your enrollment from the keychain (macOS
   may ask to allow this for an unsigned build) and starts the camera.
2. The headline follows the policy: *Looking for you*, *Protection is
   on*, *Not sure it's you*. **Last verification** shows when you were last
   matched. The tray shows the same state.
3. Strict keeps capture continuous and requests a lock after 0.5 s
   of detected absence. Balanced stops capture for five seconds after
   each live owner match with no other face present. The dashboard and
   tray count down to the next check. Someone can use the Mac during
   this gap. Detection can take up to five extra seconds plus camera
   startup time, followed by the 1.5 s absence window. Monitoring stays
   continuous during uncertainty, meetings and active shielding.
   After a confirmed lock the camera stays off. Sign in as usual. IDAR
   starts the camera again and must recognise you within 10 seconds.
   Sleep and wake are handled the same way. In dry run, the dashboard
   instead shows *Would have locked* and **Resume monitoring** starts
   again. If the lock is not confirmed by macOS after three tries, the
   dashboard shows a protection fault.
4. **Turn off protection** asks for Touch ID or your password. So does
   quitting from the tray or with Cmd+Q while protection is on.

Protection is remembered. After quitting or restarting, IDAR
turns it back on when it opens, and must recognise you within 10 seconds.
Only **Turn off protection** forgets it. If it cannot start (for example
the enrollment is missing or a permission was revoked), the window opens
with the reason, **Try again** and **Turn off protection**. To start at
login, turn on **Settings › Launch at sign-in**; it starts hidden in the
menu bar. See [ADR 0012](adr/0012-remembered-protection.md).

Strict locks for a sustained additional face. Balanced can hide selected
apps when shielding is configured. Dry run simulates those actions.
See the [stability protocol](mac-stability.md) for native acceptance checks. **Lock now** in the header and tray locks immediately.
