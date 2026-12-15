# Passive liveness development and evaluation

Live protection runs liveness inference when the owner installs the converted
model and calibrated bands (see [macOS setup](macos.md#set-up-the-models)).
Mac enrollment also requires both files. Local builds use experimental bands.
The Rust adapter implements one RGB model. It cannot establish camera trust,
guarantee resistance to replay or replace Windows sign-in. There is no default
production threshold. See [the design decision](adr/0006-liveness.md).

## Reproduce the conversion

The tested host was Apple Silicon with Python 3.9.6, PyTorch 2.8.0, ONNX
1.19.0, NumPy 2.0.2 and OpenCV 4.12.0.88. The conversion environment is
separate from the OpenCV 5 reference environment in earlier phases. Keep
all inputs and outputs outside the checkout. Do not use a third-party ONNX
conversion. The upstream [repository license](https://github.com/minivision-ai/Silent-Face-Anti-Spoofing/blob/b6d5f04ad78778917853b25c778acef6d5626d15/LICENSE)
is Apache 2.0. Checkpoint redistribution and training-data rights remain
unresolved. No weights are included in the app or repository.

The following explicit developer commands download the three inputs from
the pinned upstream revision. The converter and the app do not fetch them.
Run from the repository root using a POSIX shell.

```sh
work=$(mktemp -d)
base=https://raw.githubusercontent.com/minivision-ai/Silent-Face-Anti-Spoofing/b6d5f04ad78778917853b25c778acef6d5626d15
curl -fsSL "$base/src/model_lib/MiniFASNet.py" -o "$work/MiniFASNet.py"
curl -fsSL "$base/src/generate_patches.py" -o "$work/generate_patches.py"
curl -fsSL "$base/resources/anti_spoof_models/2.7_80x80_MiniFASNetV2.pth" -o "$work/weights.pth"
python3 -m venv "$work/env"
"$work/env/bin/python" -m pip install --only-binary=:all: -r scripts/minifas-requirements.txt
export FS_MINIFAS="$work/reference"
"$work/env/bin/python" -I scripts/convert_minifas.py "$work" "$FS_MINIFAS"
"$work/env/bin/python" -I scripts/convert_minifas.py "$work" "$work/repeat"
cmp "$FS_MINIFAS/minifas.onnx" "$work/repeat/minifas.onnx"
```

The script checks SHA-256 before executing each upstream Python file or
loading the checkpoint with weights_only enabled. It exports a fixed
opset-17 graph with the legacy TorchScript exporter. PyTorch warns of
deprecation. Any change of exporter requires revalidation. The script
checks the graph, byte count and hash against [the manifest](../models/manifest.json)
before writing to a new directory. A mismatch should be investigated before
changing pins. The ONNX output has 1,843,865 bytes and SHA-256
`08a61481ea5e2895b319a4b82914de95f0f3ddbcca6d5cd3f529b55a4c161cc2`.

Set FS_RUNTIME to the absolute path of a trusted native ONNX Runtime CPU
library (tested with 1.23.2). Then run the opt-in comparison.

```sh
cargo test --release -p fs-face-engine --lib pytorch_parity -- --ignored --nocapture
```

On December 16, 2026, three local conversions produced identical model
bytes. For four synthetic rectangles including boundary cases, all 76,800
channel values matched the upstream OpenCV crops. The maximum absolute
difference across 12 PyTorch and Rust class probabilities was 0.000000537.
These patterns have no genuine or spoof labels.

## Presentation attack evaluation

**Real APCER and BPCER are unmeasured.** No consented trial set was available.
Use separate people for calibration and held-out testing. Keep individual
scores and media outside the repository. Freeze the camera protocol, model
hash, thresholds and aggregation rule before evaluation. Compare genuine
attempts with printed photos, phone and tablet replay, and virtual camera
injection. Record lighting, distance, capture hardware and display or print
medium. Report virtual input separately because software injection differs
from a physical presentation.

The offline reporter reads whitespace-separated rows from stdin. Supply one
row per independent attempt, without headers or participant identifiers.
Use the live class probability from MiniFas::probabilities at index 1, or
the literal unavailable when capture or inference produced no score. Do not
count consecutive frames of a single replay as independent trials.

| Field | Allowed values |
|---|---|
| Trial | genuine, print, phone, tablet, virtual |
| Lighting | normal, dim, bright, backlit |
| Pose (optional) | front, left, right, up or down. Omitted poses group as unspecified. |
| Score | finite number from 0 to 1, or unavailable |

For an arithmetic smoke test only, use these fabricated scores and example cutoffs.

```sh
printf 'genuine normal 0.9\ngenuine normal unavailable\nprint bright 0.05\nphone dim 0.9\ntablet normal 0.5\nvirtual backlit 0.1\n' |
  cargo run --quiet -p fs-security --bin pad_report -- 0.2 0.8
```

For each trial type, lighting and pose group, the CSV shows counts and fractions.
Scores at or below the lower bound are spoof decisions. Scores at or above
the upper bound are live decisions. Intermediate scores count as unavailable.

- Decided APCER is the fraction of decided attacks classified live. Decided
  BPCER is the fraction of decided genuine presentations classified spoof.
  Groups with no decisions show NA.
- Nonresponse is the fraction of all attempts without a decision. Report it
  alongside both error rates to avoid hiding inconclusive results.
- Fail-closed error divides by all attempts and treats unavailable attempts as
  denied. This operational measure does not simulate the policy's time window.

Use the [NIST passive PAD evaluation](https://nvlpubs.nist.gov/nistpubs/ir/2023/NIST.IR.8491.pdf)
for evaluation context. The local report is a development tool. Publish
counts, error rates, uncertainty intervals and limitations on held-out trials
before considering activation. Verify actual Windows latency and tracking
under dropped frames, occlusion, additional faces and camera changes.
