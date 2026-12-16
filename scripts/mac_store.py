"""Prepare a sandboxed Mac App Store package locally. Never upload or publish."""
import argparse
import datetime
import hashlib
import json
import os
from pathlib import Path
import plistlib
import re
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
import mac_package

ID = "dev.facesentinel.desktop"
BASE = ROOT / "src-tauri"
TARGET = ROOT / "target/mac-store"
APP_ID = "com.apple.application-identifier"
TEAM = "com.apple.developer.team-identifier"
GROUPS = "keychain-access-groups"


def entitlements():
    return plistlib.loads((BASE / "Store.entitlements").read_bytes())


def profile_entitlements(profile, team, fingerprint, now):
    allowed = profile["Entitlements"]
    if not re.fullmatch("[A-Z0-9]{10}", team) or team not in profile["TeamIdentifier"] or allowed.get(TEAM) != team:
        raise ValueError("Store profile belongs to a different team")
    if profile["ExpirationDate"] <= now or not set(profile["Platform"]).intersection({"OSX", "macOS"}):
        raise ValueError("Expired or non-Mac profile")
    if ("ProvisionedDevices" in profile or profile.get("ProvisionsAllDevices")
            or allowed.get("get-task-allow") or allowed.get("com.apple.security.get-task-allow")):
        raise ValueError("Choose a Mac App Store distribution profile")
    app_id = allowed[APP_ID]
    if not any(app_id == prefix + "." + ID for prefix in profile["ApplicationIdentifierPrefix"]):
        raise ValueError("Profile must match FaceSentinel's explicit App ID")
    groups = allowed.get(GROUPS, [])
    if app_id not in groups and app_id.split(".", 1)[0] + ".*" not in groups:
        raise ValueError("Missing profile authorization for the app Keychain group")
    # security find-identity uses the SHA-1 fingerprint to select a certificate.
    if not any(hashlib.sha1(cert).hexdigest().upper() == fingerprint for cert in profile["DeveloperCertificates"]):
        raise ValueError("Signing certificate is absent from the profile")
    return {**entitlements(), APP_ID: app_id, TEAM: team, GROUPS: [app_id]}


def identities(policy):
    lines = subprocess.check_output(["/usr/bin/security", "find-identity", "-v", "-p", policy], text=True)
    return re.findall(r'\d+\) ([A-F0-9]{40}) "([^"]+)"', lines)


def identity(kind, team, policy):
    matches = [(fp, name) for fp, name in identities(policy)
               if name.startswith(kind) and name.endswith(f"({team})")]
    if len(matches) != 1:
        raise ValueError(f"Expected one valid {kind} identity for the selected team")
    return matches[0]


def blockers():
    issues = []
    if not any(name.startswith("Apple Distribution:") for _, name in identities("codesigning")):
        issues.append("Apple Distribution identity and private key")
    if not any(name.startswith("3rd Party Mac Developer Installer:") for _, name in identities("basic")):
        issues.append("Mac Installer Distribution identity and private key")
    for key in ["FS_STORE_PROFILE", "FS_MAC_PROFILE", "FS_MAC_EVALUATION", "FS_LIVENESS_BANDS"]:
        if not Path(os.environ.get(key, "")).is_file():
            issues.append(f"{key} file")
    if not re.fullmatch("[A-Z0-9]{10}", os.getenv("APPLE_TEAM_ID", "")):
        issues.append("APPLE_TEAM_ID")
    if not re.fullmatch("[1-9][0-9]*", os.getenv("FS_STORE_BUILD_NUMBER", "")):
        issues.append("Positive FS_STORE_BUILD_NUMBER")
    for item in json.loads((ROOT / "models/manifest.json").read_text())["models"]:
        if "pending" in item["license"].lower():
            issues.append(f"{item['id']} redistribution review")
    return issues


def inspect_app(app, expected, number, team=None):
    contents = app / "Contents"
    info = plistlib.loads((contents / "Info.plist").read_bytes())
    if (info["CFBundleIdentifier"] != ID or info["CFBundleVersion"] != number
            or info["LSApplicationCategoryType"] != "public.app-category.utilities"
            or not info["NSCameraUsageDescription"].strip() or info["LSMinimumSystemVersion"] != "13.0"):
        raise ValueError("Unexpected application metadata")
    if (contents / "Resources/PrivacyInfo.xcprivacy").read_bytes() != (BASE / "PrivacyInfo.xcprivacy").read_bytes():
        raise ValueError("Privacy manifest mismatch")
    subprocess.run(["codesign", "--verify", "--deep", "--strict", app], check=True)
    signed = subprocess.check_output(["codesign", "-d", "--entitlements", "-", "--xml", app])
    if plistlib.loads(signed) != expected:
        raise ValueError("Signed entitlements differ from the approved set")
    if team:
        for item in (app, contents / "Resources/models/libonnxruntime.dylib"):
            lines = subprocess.check_output(["codesign", "-dvv", item], stderr=subprocess.STDOUT, text=True).splitlines()
            if f"TeamIdentifier={team}" not in lines or not any(s.startswith("Authority=Apple Distribution:") for s in lines):
                raise ValueError("Unexpected Store signature")
    mac_package.compare(app)


def build(preview):
    number = "1" if preview else os.environ["FS_STORE_BUILD_NUMBER"]
    destination = TARGET / ("preview" if preview else "distribution") / number
    destination.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, FS_MAC_STORE="1", FS_MAC_DISTRIBUTION="0" if preview else "1",
               FS_STORE_BUILD_NUMBER=number, CI="true")
    env.pop("APPLE_SIGNING_IDENTITY", None)
    team, signer, expected = None, "-", entitlements()
    if preview:
        for key in ("FS_MAC_PROFILE", "FS_MAC_EVALUATION", "FS_LIVENESS_BANDS"):
            env.pop(key, None)
    else:
        team = env["APPLE_TEAM_ID"]
        fp, signer = identity("Apple Distribution:", team, "codesigning")
        _, installer = identity("3rd Party Mac Developer Installer:", team, "basic")
        profile = Path(env["FS_STORE_PROFILE"]).resolve(strict=True)
        profile_bytes = profile.read_bytes()
        decoded = plistlib.loads(subprocess.check_output(["security", "cms", "-D"], input=profile_bytes))
        expected = profile_entitlements(decoded, team, fp, datetime.datetime.now(datetime.timezone.utc).replace(tzinfo=None))
        env["APPLE_SIGNING_IDENTITY"] = signer
        if subprocess.check_output(["git", "status", "--porcelain"], cwd=ROOT):
            raise ValueError("Commit changes before building the Store release")
    subprocess.run(["node", "scripts/tauri.mjs", "build", "--bundles", "app", "--no-sign"],
                   env=env, cwd=ROOT, check=True)
    app = ROOT / "target/release/bundle/macos/FaceSentinel.app"
    contents = app / "Contents"
    if not preview:
        (contents / "embedded.provisionprofile").write_bytes(profile_bytes)
    signing = destination / "FaceSentinel.entitlements"
    signing.write_bytes(plistlib.dumps(expected))
    cmd = ["codesign", "--force", "--sign", signer, "--entitlements", signing]
    if not preview:
        cmd += ["--options", "runtime", "--timestamp"]
    subprocess.run([*cmd, app], check=True)
    inspect_app(app, expected, number, team)
    pkg = destination / ("FaceSentinel-UNSIGNED-TEST.pkg" if preview else "FaceSentinel.pkg")
    command = ["productbuild", "--component", app, "/Applications"]
    if not preview:
        command += ["--sign", installer]
    subprocess.run([*command, pkg], check=True)
    if not preview:
        subprocess.run(["pkgutil", "--check-signature", pkg], check=True)
    with tempfile.TemporaryDirectory() as directory:
        expanded = Path(directory) / "expanded"
        subprocess.run(["pkgutil", "--expand-full", pkg, expanded], check=True)
        apps = list(expanded.rglob("FaceSentinel.app"))
        if len(apps) != 1:
            raise ValueError("Unexpected installer payload")
        inspect_app(apps[0], expected, number, team)
    print(f"{pkg}  SHA-256 {mac_package.digest(pkg)}")
    if preview:
        print("Unsigned packaging test only. Do not install, upload or distribute.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["check", "preview", "package"])
    args = parser.parse_args()
    if sys.platform != "darwin":
        parser.error("Requires macOS")
    if args.action != "preview":
        issues = blockers()
        for issue in issues:
            print("Missing:", issue)
        if issues:
            return 1
        if args.action == "check":
            print("Local inputs present. Signature and profile checks run during packaging.")
            return 0
    build(args.action == "preview")
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (KeyError, OSError, ValueError, plistlib.InvalidFileException, subprocess.CalledProcessError) as error:
        sys.exit(f"Store preparation stopped. {error}")
