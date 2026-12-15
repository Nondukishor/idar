"""Generate synthetic BGR fixtures and OpenCV detections outside the repository."""
import hashlib
import json
from pathlib import Path
import sys

import cv2
import numpy as np

model, directory = map(Path, sys.argv[1:])
manifest = Path(__file__).resolve().parents[1] / "models/manifest.json"
meta = json.loads(manifest.read_text())["models"][0]
data = model.read_bytes()
if len(data) != meta["bytes"] or hashlib.sha256(data).hexdigest() != meta["sha256"]:
    raise ValueError("Unexpected YuNet artifact")

detector = cv2.FaceDetectorYN.create(str(model), "", (640, 640), .5, .3, 5000)
image = np.full((640, 640, 3), 150, np.uint8)
y, x = np.ogrid[:640, :640]


def oval(cx, cy, w, h, color):
    image[((x - cx) / w)**2 + ((y - cy) / h)**2 <= 1] = color


oval(320, 320, 140, 180, (130, 175, 220))
for center in (265, 375):
    oval(center, 290, 31, 16, 255)
    oval(center, 290, 13, 15, 20)
    oval(center, 254, 35, 6, 30)
oval(320, 346, 16, 10, (80, 110, 155))
oval(320, 397, 49, 11, (70, 70, 160))

directory.mkdir(parents=True, exist_ok=True)
for name, pixels in [
    ("single", image),
    ("grid", np.tile(image[::2, ::2], (2, 2, 1))),
    ("blank", np.zeros_like(image)),
]:
    _, faces = detector.detect(pixels)
    pixels.tofile(directory / (name + ".bgr"))
    rows = [] if faces is None else faces.tolist()
    (directory / (name + ".json")).write_text(json.dumps(rows))
    print(name, len(rows))
