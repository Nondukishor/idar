"""Add OpenCV SFace references for the synthetic YuNet fixtures."""
import hashlib
import json
from pathlib import Path
import sys

import cv2
import numpy as np

model, directory = map(Path, sys.argv[1:])
manifest = Path(__file__).resolve().parents[1] / "models/manifest.json"
meta = next(m for m in json.loads(manifest.read_text())["models"] if m["id"] == "sface-int8")
data = model.read_bytes()
if len(data) != meta["bytes"] or hashlib.sha256(data).hexdigest() != meta["sha256"]:
    raise ValueError("Unexpected SFace artifact")

recognizer = cv2.FaceRecognizerSF.create(str(model), "")
for name in ("single", "grid"):
    image = np.fromfile(directory / (name + ".bgr"), np.uint8).reshape(640, 640, 3)
    for index, row in enumerate(json.loads((directory / (name + ".json")).read_text())):
        crop = recognizer.alignCrop(image, np.array([row], dtype=np.float32))
        feature = recognizer.feature(crop).reshape(128)
        prefix = directory / f"{name}-{index}"
        crop[:, :, ::-1].tofile(prefix.with_suffix(".rgb"))
        prefix.with_suffix(".json").write_text(json.dumps(feature.tolist()))
