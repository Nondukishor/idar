# macOS enrollment (development)

Protection can be turned on from the Overview once you have enrolled.
Lock requests are a **dry run**: they are logged and nothing is locked.
See [ADR 0010](adr/0010-live-pipeline.md). This build adds:

- **Verification.** `fs_platform::MacVerifier` uses LocalAuthentication
  with `LAPolicyDeviceOwnerAuthentication`. The system prompt offers Touch ID
  (or a paired Apple Watch) and always falls back to your login password.
  Each operation creates a new context with no reuse window, so every
  protected change prompts again. The other protected settings (profile,
  retention, clearing activity) use the same prompt on macOS.
- **Storage.** `fs_storage::MacVault` stores the encoded templates as a
  generic password item in your login keychain (service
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

Every model is checked against its pinned size and SHA-256 before it is
used. The runtime library is native code that is not pinned yet, so only
use an official release.

## Enroll

```sh
npm --prefix frontend run desktop -- build --debug --bundles app --config '{"bundle":{"active":true}}'
open target/debug/bundle/macos/FaceSentinel.app
```

Open **Setup**, record consent and choose **Verify with Touch ID or
password**. On the enrollment step choose **Verify and start**, verify,
and allow camera access. Face the camera in good light and turn your head
slightly. Seven samples are collected, at least 400 ms apart. Then
choose **Verify and save** and verify again. **Replace enrollment** and
**Delete enrollment** each require verification as well.

## Limitations

- The liveness check is off and the quality gates (detector score 0.9,
  face at least 96 px, sample agreement cosine 0.5, sharpness 15) are
  uncalibrated development values. A photo or video might enroll. The UI says so.
- Development builds are unsigned. After a rebuild, macOS may ask again for
  camera access, and may show a keychain prompt if the app later reads the
  item. Signing and the data-protection keychain need an Apple Developer identity.
- Same-user malware, administrators and a compromised OS are outside the
  boundary, as on Windows.
- Monitoring matches against the keychain templates with an uncalibrated
  0.363 cosine threshold, and runs without liveness in development mode.
  A release build refuses to arm without a liveness model.
- There is no native lock, no session or sleep notification handling and
  no launch at login on macOS yet (plan Phase 8).

## Live protection (dry run)

1. Enroll as above, then open **Overview** and choose **Turn on
   protection**. The app checks the models, reads your enrollment from the
   keychain (macOS may ask to allow this for an unsigned build) and starts
   the camera.
2. The headline follows the policy: *Looking for you*, *Protection is
   on*, *Not sure it's you*. **Last verification** shows when you were last
   matched. The tray shows the same state.
3. Step away. After the absence window (0.5 s Strict, 1.5 s Balanced) the
   dashboard shows *Would have locked* with the reason, Activity records
   a dry-run lock, and the camera stops. Choose **Resume monitoring** to
   start again.
4. **Turn off protection** asks for Touch ID or your password. So does
   quitting from the tray or with Cmd+Q while protection is on.

Another face in view for a second also counts as a dry-run lock, because
no privacy shield exists on macOS.
