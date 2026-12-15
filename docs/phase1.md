# Phase 1 development checks

The desktop application remains inert. These diagnostics are separate from the
shell and cannot request a lock. Neither utility fetches models.

## Local reference comparison

Use the exact upstream artifact at `sourceUrl` in [the manifest](../models/manifest.json).
Keep it outside the checkout. The revision's [LFS pointer](https://github.com/opencv/opencv_zoo/blob/48b10fa505aeb51fbd127fc60a5c660040e823b7/models/face_detection_yunet/face_detection_yunet_2023mar.onnx)
pins the size and SHA-256. The [upstream license](https://github.com/opencv/opencv_zoo/blob/48b10fa505aeb51fbd127fc60a5c660040e823b7/models/face_detection_yunet/LICENSE)
states MIT. Redistribution, training data and runtime notices still require review.
No model or runtime is packaged.

Set FS_MODEL to the file and FS_RUNTIME to an absolute path to a trusted native
ONNX Runtime CPU library for your architecture. The library executes native code.
Tested with version 1.23.2. For the reference generator use Python with NumPy and
opencv-python-headless (tested with OpenCV 5.1.0). From the repository root in a POSIX shell run

```sh
export FS_MODEL FS_RUNTIME
export FS_FIXTURE="$(mktemp -d)"
python3 scripts/yunet_reference.py "$FS_MODEL" "$FS_FIXTURE"
cargo test --release -p fs-face-engine --test parity -- opencv_parity --ignored --nocapture
```

The generator writes only synthetic pixels and reference arrays to FS_FIXTURE.
The test compares detection count, all four box values, five landmark pairs
and confidence with OpenCV. Score 0.5 is specific to these drawings. NMS uses
IoU 0.3 and top 5000. These numbers carry no identity or security guarantee.
The model consumes a 640 by 640 tensor. Non-square frames are scaled to fit
and padded at the bottom or right. Coordinates are mapped back to source pixels.

## Windows live probe

Only run with consent from everyone in view. In PowerShell set the two paths above
as environment variables. List devices first and replace 0 with the desired ID.

```powershell
cargo run --release -p fs-face-engine --features native --example camera_probe -- --list
cargo run --release -p fs-face-engine --features native --example camera_probe -- --allow-camera 0 "$env:FS_RUNTIME" "$env:FS_MODEL"
```

The second command opens that device using Media Foundation and requests MJPEG
640 by 480 near 15 FPS. Unsupported formats may fail to open. It samples 100
frames at up to 10 Hz with a diagnostic score cutoff of 0.9 and a 250 ms age
limit. Press Ctrl+C to stop early. Only aggregate counts and timings are printed.
The timestamps start when the driver delivers a buffer, before JPEG decoding.
Sensor exposure, driver buffering and hardware latency are excluded.

Record Windows version, CPU, camera, negotiated format, model digest and
p50/p95/p99 values. Repeat with a busy device, denied permission and unplugging
during capture. Confirm each fault ends the probe and the camera light goes out.
A stalled native read can delay thread shutdown until the driver returns.
