# Recognition and enrollment development checks

The shell has no enrollment IPC, camera access or armed mode. The Rust
components are development prototypes. The Phase 1 hardware gate remains open.

## Reproduce synthetic parity

Follow [Phase 1](phase1.md) through reference generation. Keep the environment
variables and fixture directory. Set FS_SFACE to a local copy of the
sface-int8 entry in [the manifest](../models/manifest.json). The upstream
[LFS pointer](https://github.com/opencv/opencv_zoo/blob/48b10fa505aeb51fbd127fc60a5c660040e823b7/models/face_recognition_sface/face_recognition_sface_2021dec_int8.onnx)
pins the file. The [directory license](https://github.com/opencv/opencv_zoo/blob/48b10fa505aeb51fbd127fc60a5c660040e823b7/models/face_recognition_sface/LICENSE)
states Apache 2.0. Release rights, training data and notices remain under review.

```sh
export FS_SFACE
python3 scripts/sface_reference.py "$FS_SFACE" "$FS_FIXTURE"
cargo test --release -p fs-face-engine --test parity -- --ignored --nocapture
```

With OpenCV 5.1.0 the generator uses FaceRecognizerSF on the single and
grid drawings. The Rust test uses the same landmark coordinates to isolate
alignment and inference. It checks mean absolute RGB error below 0.02
on the 0–255 scale and normalized cosine agreement above 0.99.
These tolerances compare implementations only.

## Evaluation before a security decision

Use consented, subject-disjoint calibration and held-out groups outside the
checkout. Group enrollment samples separately from later probes. Include
lighting, pose and glasses changes. Compare FP32 and INT8 under identical
conditions. Record model digest, cohort sizes, sample rejection rates and
genuine and impostor counts. Never commit scores tied to individuals.

The offline Rust evaluation module scores each probe by the lowest cosine
across the enrolled set. This is an experimental aggregation. Evaluate both
classes across candidate thresholds, plot acceptance versus false acceptance
and record false rejection. Freeze choices before testing held-out users.
No calibrated acceptance, consistency or quality defaults are supplied.

## Windows gate

Run `cargo test -p fs-storage` on Windows as a standard user. The Windows-only
test writes a synthetic DPAPI record in a unique temporary directory, replaces
an existing file and checks decryption and corruption handling. Check the
resulting DACL and cross-user rejection separately in an isolated test profile.

The verifier prototype needs a live application window and a UI-thread caller.
No desktop command exposes it yet. In a Windows integration harness test each
prompt independently, including cancellation, unavailable credentials, retries,
window closure and replacement of an existing record. Verify an aborted
operation preserves the previous record. Confirm OS-backed recovery before
exposing deletion or disabling protection in the shell. A liveness adapter
must use its model-specific preprocessing when implemented in Phase 5.
