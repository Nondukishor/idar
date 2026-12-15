"""Run consented macOS trials locally. No automatic promotion or enrollment access."""
import argparse
import csv
import hashlib
import io
import json
import math
import os
from pathlib import Path
import platform
import plistlib
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
HOME = Path.home() / "Library/Application Support/FaceSentinel-Evaluation"


def workspace():
    os.umask(0o077)
    for path in [HOME] + [HOME / name for name in ("profiles", "trials", "crops", "reports", "upgrade")]:
        path.mkdir(mode=0o700, exist_ok=True)
        info = path.lstat()
        if path.is_symlink() or not path.is_dir() or info.st_uid != os.getuid() or info.st_mode & 0o077:
            raise ValueError("Expected an owner-only directory in the evaluation workspace")


def read(name):
    path = HOME / name
    if path.is_symlink() or not path.is_file():
        raise ValueError(f"Missing or unsafe evaluation input {name}")
    return path.read_bytes()


def run(binary, args, trials):
    result = subprocess.run(
        ["cargo", "run", "--locked", "-q", "--release", "-p", "fs-security",
         "--features", "offline-evaluation", "--bin", binary, "--", *map(str, args)],
        input=trials, stdout=subprocess.PIPE, cwd=ROOT, check=True)
    rows = list(csv.DictReader(io.StringIO(result.stdout.decode("ascii"))))
    for row in rows:
        for key in ("total", "missing", "live", "spoof", "unavailable"):
            if key in row:
                row[key] = int(row[key])
        for key in ("decided_error", "nonresponse", "fail_closed_error"):
            row[key] = None if row[key] == "NA" else float(row[key])
    return rows


def evaluate(mode):
    candidate = json.loads(read("profiles/candidate.json"))
    if candidate.get("evaluation_sha256") is not None:
        raise ValueError("Freeze the candidate with evaluation_sha256 set to null")
    bands = read("profiles/liveness-bands.txt")
    for key, data in [("bands_sha256", bands), ("manifest_sha256", (ROOT / "models/manifest.json").read_bytes())]:
        if candidate[key] != hashlib.sha256(data).hexdigest():
            raise ValueError(f"Candidate mismatch for {key}")
    protocol = json.loads(read("profiles/protocol.json"))
    if protocol["consent_verified"] is not True or protocol["subjects_separated"] is not True:
        raise ValueError("Verify consent and subject separation before evaluation")
    fp32 = float(protocol["fp32_accept"])
    if not math.isfinite(fp32) or not 0 < fp32 <= 1:
        raise ValueError("Invalid FP32 threshold")
    trials = read("trials/calibration.txt")
    if mode == "heldout":
        heldout = read("trials/heldout.txt")
        if any(not row.startswith(b"heldout ") for row in heldout.splitlines()):
            raise ValueError("Unexpected split in heldout.txt")
        if any(not row.startswith(b"calibration ") for row in trials.splitlines()):
            raise ValueError("Unexpected split in calibration.txt")
        trials = trials.rstrip(b"\n") + b"\n" + heldout
    pad = read(f"trials/{mode}-pad.txt")
    if any(len(row.split()) != 4 for row in pad.splitlines()):
        raise ValueError("Each presentation requires lighting and pose")
    scores = run("recognition_report", [
        candidate["accept"], fp32, "--aligned" if mode == "heldout" else "--calibration-aligned",
        ROOT / "target/bundle-models", ROOT / "target/model-cache/sface-fp32.onnx", HOME / "crops"
    ], trials)
    presentations = run("pad_report", bands.decode("ascii").split(), pad)
    return {"schema": 1, "mode": mode, "candidate": candidate, "fp32_accept": fp32,
            "camera": protocol["camera"], "limitations": protocol["limitations"],
            "macos": platform.mac_ver()[0], "recognition": scores, "pad": presentations}


def check_upgrade(app, team):
    """Inspect a mounted candidate without launching it or opening Keychain."""
    if not re.fullmatch(r"[A-Z0-9]{10}", team):
        raise ValueError("Expected a ten-character Apple Team ID")
    app = app.resolve(strict=True)
    subprocess.run(["/usr/bin/codesign", "--verify", "--strict", "--deep", str(app)], check=True)
    details = subprocess.check_output(
        ["/usr/bin/codesign", "-dv", "--verbose=4", str(app)],
        stderr=subprocess.STDOUT, text=True).splitlines()
    if f"TeamIdentifier={team}" not in details or not any(
            line.startswith("Authority=Developer ID Application:") for line in details):
        raise ValueError("Developer ID or team mismatch")
    info = plistlib.loads((app / "Contents/Info.plist").read_bytes())
    identifier = json.loads((ROOT / "src-tauri/tauri.conf.json").read_bytes())["identifier"]
    if info.get("CFBundleIdentifier") != identifier or f"Identifier={identifier}" not in details:
        raise ValueError("Unexpected signed application identifier")
    resources = app / "Contents/Resources/models"
    for asset in ("libonnxruntime.dylib", "liveness-bands.txt", "face_detection_yunet_2023mar.onnx",
                  "face_recognition_sface_2021dec_int8.onnx", "minifasnet_v2_2.7_80x80.onnx"):
        staged = ROOT / "target/bundle-models" / asset
        if (resources / asset).read_bytes() != staged.read_bytes():
            raise ValueError(f"Signed bundle differs from staged {asset}")
    print("Signature, team, identifier and staged assets match. Interactive migration remains pending.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=["init", "calibration", "heldout", "check-upgrade"])
    parser.add_argument("--app", type=Path)
    parser.add_argument("--team")
    args = parser.parse_args()
    if sys.platform != "darwin":
        parser.error("Requires macOS")
    workspace()
    if args.mode == "check-upgrade":
        if not args.app or not args.team:
            parser.error("Supply --app and --team from the expected signing identity")
        check_upgrade(args.app, args.team)
        return
    if args.mode == "init":
        print(HOME)
        return
    body = json.dumps(evaluate(args.mode), indent=2, sort_keys=True, allow_nan=False).encode() + b"\n"
    digest = hashlib.sha256(body).hexdigest()
    output = HOME / "reports" / f"{args.mode}-{digest}.json"
    with output.open("xb") as stream:
        stream.write(body)
    print(output)


if __name__ == "__main__":
    try:
        main()
    except (KeyError, ValueError, TypeError, OSError, subprocess.CalledProcessError) as exc:
        sys.exit(f"Evaluation stopped. {exc}")
