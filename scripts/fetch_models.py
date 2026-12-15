#!/usr/bin/env python3
"""Stage the model files a release bundle ships. Standard library only.

  python3 -I scripts/fetch_models.py <platform> <out-dir>

<platform> is macos-arm64, macos-x86_64 or windows-x64. scripts/tauri.mjs runs
this before every non-debug `tauri build` and bundles <out-dir> as
`models/` in the app's resources.

Every file is checked against a SHA-256 pin before it is staged:

- YuNet and SFace come from their manifest `sourceUrl`.
- MiniFASNet V2 is converted from the pinned upstream checkpoint with
  scripts/convert_minifas.py in a cached virtual environment, and must
  reproduce the manifest hash.
- ONNX Runtime comes from Microsoft's GitHub release archive pinned below.

A file in FS_MODEL_DIR whose hash matches a pin is used instead of a download.
Downloads and the conversion environment are cached in target/model-cache.

The liveness bands are a calibration result, not a download. They are read
from FS_LIVENESS_BANDS, or else models/liveness-bands.txt, and the build fails
without them.
"""
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tarfile
import tempfile
import urllib.request
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CACHE = ROOT / "target" / "model-cache"
MANIFEST = json.loads((ROOT / "models" / "manifest.json").read_text())["models"]

# Names the app looks for. Keep in step with src-tauri/src/enroll.rs.
DETECTOR = "face_detection_yunet_2023mar.onnx"
RECOGNIZER = "face_recognition_sface_2021dec_int8.onnx"
LIVENESS = "minifasnet_v2_2.7_80x80.onnx"
BANDS = "liveness-bands.txt"

ORT_VERSION = "1.23.2"
ORT_BASE = f"https://github.com/microsoft/onnxruntime/releases/download/v{ORT_VERSION}"
# archive, sha256, {member inside the archive: staged name}
ORT = {
    "macos-arm64": ("onnxruntime-osx-arm64-1.23.2.tgz",
                    "b4d513ab2b26f088c66891dbbc1408166708773d7cc4163de7bdca0e9bbb7856",
                    "lib/libonnxruntime.1.23.2.dylib", "libonnxruntime.dylib"),
    "macos-x86_64": ("onnxruntime-osx-x86_64-1.23.2.tgz",
                     "d10359e16347b57d9959f7e80a225a5b4a66ed7d7e007274a15cae86836485a6",
                     "lib/libonnxruntime.1.23.2.dylib", "libonnxruntime.dylib"),
    "windows-x64": ("onnxruntime-win-x64-1.23.2.zip",
                    "0b38df9af21834e41e73d602d90db5cb06dbd1ca618948b8f1d66d607ac9f3cd",
                    "lib/onnxruntime.dll", "onnxruntime.dll"),
}
ORT_NOTICES = {"LICENSE": "ONNXRUNTIME-LICENSE",
               "ThirdPartyNotices.txt": "ONNXRUNTIME-ThirdPartyNotices.txt"}

MINIFAS_BASE = ("https://raw.githubusercontent.com/minivision-ai/Silent-Face-Anti-Spoofing/"
                "b6d5f04ad78778917853b25c778acef6d5626d15")
# convert_minifas.py checks each of these against its own digest before use.
MINIFAS_INPUTS = {
    "MiniFASNet.py": f"{MINIFAS_BASE}/src/model_lib/MiniFASNet.py",
    "generate_patches.py": f"{MINIFAS_BASE}/src/generate_patches.py",
    "weights.pth": f"{MINIFAS_BASE}/resources/anti_spoof_models/2.7_80x80_MiniFASNetV2.pth",
}


def fail(message):
    sys.exit(f"fetch_models: {message}")


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def download(url, dest):
    dest.parent.mkdir(parents=True, exist_ok=True)
    print(f"download {url}")
    tmp = dest.with_suffix(dest.suffix + ".part")
    with urllib.request.urlopen(url, timeout=120) as r, open(tmp, "wb") as f:
        shutil.copyfileobj(r, f)
    tmp.replace(dest)


def from_model_dir(digest):
    d = os.environ.get("FS_MODEL_DIR")
    if not d or not Path(d).is_dir():
        return None
    return next((p for p in sorted(Path(d).iterdir()) if p.is_file() and sha256(p) == digest), None)


def pinned(name, digest, url=None, produce=None):
    """A cached path whose SHA-256 is `digest`, downloading or producing it if needed."""
    cached = CACHE / name
    if cached.is_file() and sha256(cached) == digest:
        return cached
    local = from_model_dir(digest)
    if local:
        print(f"use {local}")
        return local
    if url:
        download(url, cached)
    else:
        produce(cached)
    if sha256(cached) != digest:
        cached.unlink()
        fail(f"{name} does not match its pinned SHA-256")
    return cached


def model(model_id):
    return next(m for m in MANIFEST if m["id"] == model_id)


def convert_minifas(dest):
    work = CACHE / "minifas"
    for name, url in MINIFAS_INPUTS.items():
        if not (work / name).is_file():
            download(url, work / name)
    env = CACHE / "minifas-env"
    python = env / ("Scripts/python.exe" if os.name == "nt" else "bin/python")
    stamp = env / "requirements.sha256"
    reqs = ROOT / "scripts" / "minifas-requirements.txt"
    if not stamp.is_file() or stamp.read_text() != sha256(reqs):
        print("create the MiniFASNet conversion environment (PyTorch, ONNX)")
        shutil.rmtree(env, ignore_errors=True)
        subprocess.run([sys.executable, "-m", "venv", str(env)], check=True)
        subprocess.run([str(python), "-m", "pip", "install", "--quiet", "--only-binary=:all:",
                        "-r", str(reqs)], check=True)
        stamp.write_text(sha256(reqs))
    with tempfile.TemporaryDirectory(dir=CACHE) as tmp:
        out = Path(tmp) / "out"
        subprocess.run([str(python), "-I", str(ROOT / "scripts" / "convert_minifas.py"),
                        str(work), str(out)], check=True)
        shutil.copyfile(out / "minifas.onnx", dest)


def ort_files(platform):
    archive, digest, member, staged = ORT[platform]
    path = pinned(archive, digest, url=f"{ORT_BASE}/{archive}")
    prefix = archive.rsplit(".", 1)[0] + "/"
    wanted = {member: staged, **ORT_NOTICES}
    found = {}
    if archive.endswith(".zip"):
        with zipfile.ZipFile(path) as z:
            for inner, name in wanted.items():
                found[name] = z.read(prefix + inner)
    else:
        with tarfile.open(path) as t:
            for inner, name in wanted.items():
                f = t.extractfile("./" + prefix + inner)
                if f is None:
                    fail(f"{archive} has no regular file {inner}")
                found[name] = f.read()
    return found


def bands():
    path = Path(os.environ.get("FS_LIVENESS_BANDS") or ROOT / "models" / BANDS)
    if not path.is_file():
        fail(f"no liveness bands at {path}. Release builds need the SPOOF_MAX LIVE_MIN "
             "bands you validated with pad_report (see docs/phase5.md). There is no default. "
             "Put them in models/liveness-bands.txt or point FS_LIVENESS_BANDS at the file.")
    text = path.read_text()
    fields = text.split()
    try:
        spoof_max, live_min = map(float, fields)
    except ValueError:
        fail(f"{path} must hold exactly two numbers, SPOOF_MAX LIVE_MIN")
    if not (0 <= spoof_max < live_min <= 1):
        fail(f"{path}: expected 0 <= SPOOF_MAX < LIVE_MIN <= 1")
    return text


def main(platform, out):
    if platform not in ORT:
        fail(f"unknown platform {platform!r}; expected one of {', '.join(ORT)}")
    band_text = bands()  # Fail fast, before any download.
    CACHE.mkdir(parents=True, exist_ok=True)
    yunet, sface, minifas = model("yunet"), model("sface-int8"), model("minifasnet-v2")
    files = {
        DETECTOR: pinned(DETECTOR, yunet["sha256"], url=yunet["sourceUrl"]).read_bytes(),
        RECOGNIZER: pinned(RECOGNIZER, sface["sha256"], url=sface["sourceUrl"]).read_bytes(),
        LIVENESS: pinned(LIVENESS, minifas["sha256"], produce=convert_minifas).read_bytes(),
        BANDS: band_text.encode(),
        **ort_files(platform),
    }
    out = Path(out)
    shutil.rmtree(out, ignore_errors=True)
    out.mkdir(parents=True)
    for name, data in files.items():
        (out / name).write_bytes(data)
        print(f"staged {name} {hashlib.sha256(data).hexdigest()[:16]}")


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    main(*sys.argv[1:])
