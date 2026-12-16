"""Read-only DMG inspection, or explicit signing and submission of a qualified candidate."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import plistlib
import subprocess
import sys
import tempfile
from contextlib import contextmanager

ROOT = Path(__file__).resolve().parents[1]
STAGED = ROOT / "target/bundle-models"
TRIPLE = "aarch64-apple-darwin" if platform.machine() == "arm64" else "x86_64-apple-darwin"
NOTICES = ROOT / "target/release-notices" / TRIPLE


def run(*command, **kwargs):
    subprocess.run(command, cwd=ROOT, check=True, **kwargs)


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


@contextmanager
def mount(dmg):
    run("/usr/bin/hdiutil", "verify", dmg)
    with tempfile.TemporaryDirectory() as folder:
        run("/usr/bin/hdiutil", "attach", "-readonly", "-nobrowse", "-mountpoint", folder, dmg)
        try:
            yield Path(folder) / "FaceSentinel.app"
        finally:
            run("/usr/bin/hdiutil", "detach", folder)


def compare(app):
    contents = app / "Contents"
    if app.is_symlink() or not app.is_dir():
        raise ValueError("Expected FaceSentinel.app on image")
    info = plistlib.loads((contents / "Info.plist").read_bytes())
    version = json.loads((ROOT / "src-tauri/tauri.conf.json").read_text())["version"]
    if info["CFBundleIdentifier"] != "dev.facesentinel.desktop" or info["CFBundleShortVersionString"] != version:
        raise ValueError("Unexpected bundle identifier or version")
    for source, name in [(STAGED, "models"), (NOTICES, "release")]:
        assets = contents / "Resources" / name
        files = {f.name for f in source.iterdir()} - {"missing-license-text.txt"}
        if not files or files != {f.name for f in assets.iterdir()}:
            raise ValueError(f"Unexpected {name} contents")
        for file in files:
            path = assets / file
            if path.is_symlink() or digest(path) != digest(source / file):
                raise ValueError(f"Packaged {file} differs from staged bytes")
    if (NOTICES / "missing-license-text.txt").read_text().strip():
        raise ValueError("Incomplete third-party notices")
    build = json.loads((NOTICES / "build.json").read_text())
    head = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
    if build["revision"] != head:
        raise ValueError("Rebuild from the current revision")
    run("cargo", "run", "--offline", "--locked", "--release", "-p", "fs-face-engine",
        "--example", "mac_bundle", "--", contents / "Resources/models", digest(STAGED / "libonnxruntime.dylib"))
    print(f"Verified packaged resources for {head}")


def qualify(app, before_submission=False):
    env = dict(os.environ, FS_MAC_APP=str(app))
    command = [sys.executable, "-I", "scripts/release.py", "preflight"]
    if before_submission:
        command.append("--before-submission")
    run(*command, env=env)
    dylib = app / "Contents/Resources/models/libonnxruntime.dylib"
    run("/usr/bin/codesign", "--verify", "--strict", dylib)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["inspect", "notarize", "verify"])
    parser.add_argument("dmg", type=Path)
    args = parser.parse_args()
    dmg = args.dmg.resolve(strict=True)
    if sys.platform != "darwin" or dmg.suffix != ".dmg":
        parser.error("Expected a native Mac disk image")
    if args.action == "notarize":
        identity = os.environ["APPLE_SIGNING_IDENTITY"]
        profile = os.environ["FS_NOTARY_PROFILE"]
        if not identity.startswith("Developer ID Application:") or not identity.endswith(f"({os.environ['APPLE_TEAM_ID']})"):
            parser.error("Use the same Developer ID team for the disk image")
        with mount(dmg) as app:
            compare(app)
            qualify(app, before_submission=True)
        run("/usr/bin/codesign", "--force", "--timestamp", "--sign", identity, dmg)
        response = NOTICES.parent / "notary-result.json"
        with response.open("w") as log:
            run("xcrun", "notarytool", "submit", dmg, "--keychain-profile", profile, "--wait",
                "--output-format", "json", stdout=log)
        result = json.loads(response.read_text())
        if result["status"] != "Accepted":
            raise ValueError("Notarization failed. Check notary-result.json")
        run("xcrun", "stapler", "staple", dmg)
    if args.action != "inspect":
        run("/usr/bin/codesign", "--verify", "--strict", dmg)
        run("xcrun", "stapler", "validate", dmg)
        run("/usr/sbin/spctl", "--assess", "--type", "open", "--context", "context:primary-signature", dmg)
    with mount(dmg) as app:
        compare(app)
        if args.action != "inspect":
            qualify(app)
    print(f"{args.action} SHA-256 {digest(dmg)}")


if __name__ == "__main__":
    try:
        main()
    except (KeyError, OSError, ValueError, subprocess.CalledProcessError) as error:
        sys.exit(f"Package check failed. {error}")
