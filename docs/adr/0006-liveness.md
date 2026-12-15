# 0006  Bind passive liveness to its original frame and face

The existing recognition crop removes surrounding context. Enrollment now
passes the source frame and detected face to LivenessDetector, leaving each
model responsible for preprocessing. The pinned [upstream crop](https://github.com/minivision-ai/Silent-Face-Anti-Spoofing/blob/b6d5f04ad78778917853b25c778acef6d5626d15/src/generate_patches.py)
expands the rectangle by up to 2.7, shifts to fit, includes the end pixels
and resizes to 80 by 80. The adapter requires a valid in-frame source box.
It supplies BGR float32 NCHW pixels on the 0–255 scale. The three logits
are normalized with stable softmax. Class 1 is the live signal. The
[upstream demo](https://github.com/minivision-ai/Silent-Face-Anti-Spoofing/blob/b6d5f04ad78778917853b25c778acef6d5626d15/test.py)
ensembles models. We use the single V2 checkpoint specified in the plan and
make no claim to its ensemble's accuracy.

The inference producer must select the same track for recognition and
liveness. The policy checks sequence number, monotonic capture time and
track identifier before accepting a result. No cross-frame reuse is allowed.
Missing, inconclusive or mismatched evidence cannot renew owner trust.
Repeated failures share the original uncertainty deadline. A confirmed
spoof or inference failure requests a lock immediately in the policy.
The worker and desktop remain disconnected until earlier validation gates
are met. Runtime scheduling and track assignment still need live validation.
