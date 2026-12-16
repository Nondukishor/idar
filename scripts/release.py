#!/usr/bin/env python3
"""Release tooling. Mac checks use the native architecture by default.

  python3 -I scripts/release.py notices    # SBOM and third-party notices
  python3 -I scripts/release.py preflight  # release blockers, non-zero on any

`notices` writes target/release-notices/{sbom.cdx.json,THIRD-PARTY-NOTICES.txt}
from `cargo metadata --locked` for the selected target and from
frontend/package-lock.json, covering only components that ship (no dev or
build dependencies). License texts are copied from each crate's source when
present; otherwise the SPDX expression is listed and flagged.
"""
import hashlib
import json
import os
import subprocess
import sys
import uuid
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "target" / "release-notices"
WINDOWS = "x86_64-pc-windows-msvc"
MACS = {"aarch64-apple-darwin", "x86_64-apple-darwin"}
TARGET = WINDOWS
LEGAL = ROOT / "packaging/macos/licenses"
APP_ID = "dev.facesentinel.desktop"
# Keep in step with deny.toml [licenses].allow.
ALLOWED = {"MIT", "Apache-2.0", "Apache-2.0 WITH LLVM-exception", "BSD-2-Clause", "BSD-3-Clause",
           "ISC", "Zlib", "Unicode-3.0", "Unlicense", "0BSD", "CC0-1.0", "MIT-0", "MPL-2.0", "BSL-1.0"}
LICENSE_FILES = ("LICENCE", "LICENSE", "LICENSE-MIT", "LICENSE-APACHE", "LICENSE.md", "LICENSE.txt",
                 "COPYING", "NOTICE", "LICENSE-MIT.md", "LICENSE-APACHE.md", "UNLICENSE")


def cargo_components():
    meta = json.loads(subprocess.run(
        ["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", TARGET],
        cwd=ROOT, check=True, capture_output=True, text=True).stdout)
    packages = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    root = next(p["id"] for p in meta["packages"] if p["name"] == "facesentinel")
    shipped, stack = set(), [root]
    while stack:
        pid = stack.pop()
        if pid in shipped:
            continue
        shipped.add(pid)
        for dep in nodes[pid]["deps"]:
            # Keep only normal (runtime) edges. Build scripts and tests do not ship.
            if any(k["kind"] is None for k in dep["dep_kinds"]):
                stack.append(dep["pkg"])
    out = []
    for pid in sorted(shipped, key=lambda i: (packages[i]["name"], packages[i]["version"])):
        p = packages[pid]
        if p["source"] is None:
            continue  # workspace member
        out.append({
            "ecosystem": "cargo",
            "name": p["name"],
            "version": p["version"],
            "license": p.get("license") or "",
            "license_file": p.get("license_file"),
            "dir": Path(p["manifest_path"]).parent,
            "purl": f"pkg:cargo/{p['name']}@{p['version']}",
        })
    return out


def npm_components():
    lock = json.loads((ROOT / "frontend" / "package-lock.json").read_text())
    out = []
    for path, p in sorted(lock.get("packages", {}).items()):
        if not path or p.get("dev") or p.get("devOptional"):
            continue
        name = path.rsplit("node_modules/", 1)[-1]
        d = ROOT / "frontend" / path
        out.append({
            "ecosystem": "npm",
            "name": name,
            "version": p.get("version", ""),
            "license": p.get("license") or "",
            "license_file": None,
            "dir": d,
            "purl": f"pkg:npm/{name.replace('@', '%40', 1) if name.startswith('@') else name}@{p.get('version', '')}",
        })
    return out


def license_ok(expression):
    """True when every SPDX identifier in the expression is allowed."""
    import re
    if "Apache-2.0 WITH LLVM-exception" in ALLOWED:
        expression = expression.replace("Apache-2.0 WITH LLVM-exception", "Apache-2.0")
    ids = [t for t in re.split(r"[\s()/]+|\bAND\b|\bOR\b", expression) if t and t not in ("AND", "OR")]
    return bool(ids) and all(i in ALLOWED for i in ids)


def license_texts(c):
    files = []
    if c["license_file"]:
        files.append(c["dir"] / c["license_file"])
    if c["dir"].is_dir():
        files += sorted(f for f in c["dir"].iterdir() if f.is_file() and f.name.upper().startswith(LICENSE_FILES))
    if not files and TARGET in MACS and c["ecosystem"] == "cargo":
        name = c["name"]
        if (name, c["version"]) == ("alloc-stdlib", "0.3.0"):
            files = [LEGAL / "alloc-stdlib.txt"]
        elif (name, c["version"]) == ("selectors", "0.38.0"):
            files = [LEGAL / "MPL-2.0.txt"]
        elif name in ("objc2", "block2", "dispatch2") or name.startswith("objc2-"):
            files = [LEGAL / "objc2-upstream.md", LEGAL / "objc2-MIT.txt"]
    seen, texts = set(), []
    for f in files:
        try:
            t = f.read_text(errors="replace").strip()
        except OSError:
            continue
        h = hashlib.sha256(t.encode()).hexdigest()
        if h not in seen:
            seen.add(h)
            texts.append((f.name, t))
    return texts


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def model_path():
    return Path(os.environ.get("FS_MODEL_DIR", ROOT / "target/bundle-models"))


def notices():
    components = cargo_components() + npm_components()
    models = json.loads((ROOT / "models" / "manifest.json").read_text())["models"]
    OUT.mkdir(parents=True, exist_ok=True)
    version = json.loads((ROOT / "src-tauri" / "tauri.conf.json").read_text())["version"]
    bom = {
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "serialNumber": f"urn:uuid:{uuid.uuid5(uuid.NAMESPACE_URL, 'facesentinel-' + version + '-' + TARGET)}",
        "version": 1,
        "metadata": {"component": {"type": "application", "name": "FaceSentinel", "version": version}},
        "components": [
            {"type": "library", "name": c["name"], "version": c["version"], "purl": c["purl"],
             "licenses": [{"expression": c["license"].replace("/", " OR ")}] if c["license"] else []}
            for c in components
        ] + [
            {"type": "machine-learning-model", "name": m["id"], "version": m["version"],
             "hashes": [{"alg": "SHA-256", "content": m["sha256"]}],
             "externalReferences": [{"type": "distribution", "url": m["sourceUrl"]}],
             "licenses": [{"license": {"name": m["license"]}}]}
            for m in models
        ],
    }
    if TARGET in MACS:
        runtime = model_path() / "libonnxruntime.dylib"
        distribution = os.environ.get("FS_MAC_DISTRIBUTION") == "1"
        build = {"revision": revision(), "distribution": distribution,
                 "evaluation": sha(Path(os.environ["FS_MAC_EVALUATION"])) if distribution else None}
        (OUT / "build.json").write_text(json.dumps(build, indent=2) + "\n")
        bom["metadata"]["properties"] = [{"name": "facesentinel:target", "value": TARGET}]
        bom["components"].append({"type": "library", "name": "onnxruntime", "version": "1.23.2",
                                  "licenses": [{"expression": "MIT"}],
                                  "hashes": [{"alg": "SHA-256", "content": sha(runtime)}]})
    (OUT / "sbom.cdx.json").write_text(json.dumps(bom, indent=1) + "\n")
    missing, parts = [], ["FaceSentinel third-party notices", "=" * 32, ""]
    for m in models:
        parts += [f"Model {m['id']} {m['version']} ({m['license']})", f"  {m['sourceUrl']}", ""]
    if TARGET in MACS:
        for file in ("SOURCES.md", "yunet.txt", "sface.txt", "minifas-repository.txt"):
            parts += [file, (LEGAL / file).read_text()]
        for file in ("ONNXRUNTIME-LICENSE", "ONNXRUNTIME-ThirdPartyNotices.txt"):
            parts += [file, (model_path() / file).read_text()]
        for name, src in [("LICENSE", ROOT / "LICENSE"), ("PRIVACY.md", ROOT / "docs/mac-privacy.md")]:
            (OUT / name).write_bytes(src.read_bytes())
    for c in components:
        texts = license_texts(c)
        parts.append(f"{c['ecosystem']} {c['name']} {c['version']} ({c['license'] or 'UNKNOWN'})")
        if not texts:
            missing.append(f"{c['ecosystem']}:{c['name']}@{c['version']}")
            parts.append("  License text not found in package source; see the SPDX expression.")
        for name, text in texts:
            parts += [f"--- {name} ---", text]
        parts.append("")
    (OUT / "THIRD-PARTY-NOTICES.txt").write_text("\n".join(parts))
    (OUT / "missing-license-text.txt").write_text("\n".join(missing) + ("\n" if missing else ""))
    cargo = sum(c["ecosystem"] == "cargo" for c in components)
    print(f"{cargo} crates, {len(components) - cargo} npm packages, {len(models)} models")
    print(f"{len(missing)} components without a license text in their package source")
    print(f"wrote {OUT.relative_to(ROOT)}")
    if TARGET in MACS and missing:
        sys.exit("Incomplete Mac notices. Review missing-license-text.txt.")


def mac_checks(before_submission=False):
    import plistlib
    sys.path.insert(0, str(ROOT / "scripts"))
    from mac_evaluation import check_upgrade
    blockers = []
    config = json.loads((ROOT / "src-tauri/tauri.conf.json").read_text())
    if config["identifier"] != APP_ID:
        blockers.append("Permanent Mac application identifier changed")
    app = Path(os.environ["FS_MAC_APP"]) if os.environ.get("FS_MAC_APP") else None
    resources = app / "Contents/Resources" if app else None
    models = resources / "models" if app else model_path()
    manifest = json.loads((ROOT / "models/manifest.json").read_text())["models"]
    names = {"yunet": "face_detection_yunet_2023mar.onnx",
             "sface-int8": "face_recognition_sface_2021dec_int8.onnx",
             "minifasnet-v2": "minifasnet_v2_2.7_80x80.onnx"}
    for item in manifest:
        path = models / names[item["id"]]
        if not path.is_file() or sha(path) != item["sha256"]:
            blockers.append(f"Missing or altered {item['id']} model")
    try:
        bom = json.loads((OUT / "sbom.cdx.json").read_text())
        runtime = next(c for c in bom["components"] if c["name"] == "onnxruntime")
        if (bom["metadata"]["properties"] != [{"name": "facesentinel:target", "value": TARGET}]
                or bom["metadata"]["component"]["version"] != config["version"]
                or runtime["hashes"][0]["content"] != sha(models / "libonnxruntime.dylib")):
            blockers.append("SBOM target, version or runtime digest mismatch")
    except (OSError, ValueError, KeyError, TypeError, StopIteration, IndexError):
        blockers.append("Missing or invalid Mac SBOM or runtime")
    try:
        profile = json.loads(Path(os.environ["FS_MAC_PROFILE"]).read_text())
        report = Path(os.environ["FS_MAC_EVALUATION"])
        if (profile["evaluation_sha256"] != sha(report)
                or profile["revision"].startswith("development")
                or profile["manifest_sha256"] != sha(ROOT / "models/manifest.json")
                or profile["bands_sha256"] != sha(models / "liveness-bands.txt")
                or json.loads(report.read_text())["candidate"] != dict(profile, evaluation_sha256=None)):
            blockers.append("Mac evaluation or model settings mismatch")
    except (OSError, ValueError, KeyError, TypeError, AttributeError):
        blockers.append("Missing or invalid reviewed Mac profile and held-out evidence")
    if not app:
        blockers.append("Set FS_MAC_APP to the mounted distribution app for signature and resource checks")
    else:
        try:
            info = plistlib.loads((app / "Contents/Info.plist").read_bytes())
            if info["CFBundleShortVersionString"] != config["version"] or not info["NSCameraUsageDescription"]:
                blockers.append("Mac version or camera usage description mismatch")
            for name in ("LICENSE", "PRIVACY.md", "sbom.cdx.json", "THIRD-PARTY-NOTICES.txt", "build.json"):
                if sha(resources / "release" / name) != sha(OUT / name):
                    blockers.append(f"Packaged {name} differs from release inventory")
            build = json.loads((OUT / "build.json").read_text())
            if (not build["distribution"] or build["revision"] != revision()
                    or build["evaluation"] != sha(Path(os.environ["FS_MAC_EVALUATION"]))):
                blockers.append("Wrong revision, evidence or development package")
        except (OSError, ValueError, KeyError, TypeError, plistlib.InvalidFileException):
            blockers.append("Missing packaged release resources or distribution metadata")
        try:
            check_upgrade(app, os.environ.get("APPLE_TEAM_ID", ""))
            if not before_submission:
                subprocess.run(["/usr/sbin/spctl", "--assess", "--type", "execute", str(app)], check=True)
        except (OSError, ValueError, subprocess.CalledProcessError) as error:
            blockers.append(f"Mac signature or Gatekeeper check failed: {error}")
    return blockers


def revision():
    return subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()


def preflight(before_submission=False):
    blockers = []
    cargo = (ROOT / "Cargo.toml").read_text()
    ws = next(l.split("=", 1)[1].strip().strip('"') for l in cargo.splitlines() if l.startswith("version"))
    tauri = json.loads((ROOT / "src-tauri" / "tauri.conf.json").read_text())["version"]
    if ws != tauri:
        blockers.append(f"Version mismatch: Cargo workspace {ws}, tauri.conf.json {tauri}")
    if not any((ROOT / n).exists() for n in ("LICENSE", "LICENSE.md", "LICENSE.txt")):
        blockers.append("No project LICENSE. The owner must choose release terms.")
    for m in json.loads((ROOT / "models" / "manifest.json").read_text())["models"]:
        if "pending" in m["license"].lower():
            blockers.append(f"Model {m['id']}: {m['license']}")
        if len(m.get("sha256", "")) != 64:
            blockers.append(f"Model {m['id']}: missing SHA-256 pin")
    model_dir = os.environ.get("FS_MODEL_DIR") if TARGET == WINDOWS else None
    if TARGET in MACS:
        blockers.extend(mac_checks(before_submission))
    elif model_dir and not Path(model_dir).is_dir():
        blockers.append("Invalid model directory")
        model_dir = None
    if model_dir:
        for m in json.loads((ROOT / "models" / "manifest.json").read_text())["models"]:
            hits = [p for p in Path(model_dir).iterdir() if p.is_file() and hashlib.sha256(p.read_bytes()).hexdigest() == m["sha256"]]
            if not hits:
                blockers.append(f"Model {m['id']}: no file in FS_MODEL_DIR matches the pinned hash")
    elif TARGET == WINDOWS:
        blockers.append("FS_MODEL_DIR not set: bundled model files were not verified against the manifest")
    for f in ("sbom.cdx.json", "THIRD-PARTY-NOTICES.txt"):
        if not (OUT / f).is_file():
            blockers.append(f"Missing target/release-notices/{f}; run `scripts/release.py notices`")
    try:
        shipped = cargo_components() + npm_components()
    except (OSError, subprocess.CalledProcessError) as e:
        shipped = []
        blockers.append(f"Could not resolve shipped dependencies: {e}")
    for c in shipped:
        if not license_ok(c["license"]):
            blockers.append(f"License not allowed or unknown: {c['ecosystem']}:{c['name']}@{c['version']} ({c['license'] or 'none'})")
    missing = OUT / "missing-license-text.txt"
    if not missing.is_file():
        blockers.append("Missing notice coverage manifest")
    elif missing.read_text().strip():
        n = len(missing.read_text().split())
        blockers.append(f"{n} shipped components lack license text in notices (target/release-notices/missing-license-text.txt)")
    if TARGET == WINDOWS:
        for name in ("FS_SIGN_THUMBPRINT", "FS_TIMESTAMP_URL"):
            if not os.environ.get(name):
                blockers.append(f"{name} not set: the Windows build will refuse to sign")
        blockers.extend(["Windows hardware acceptance pending", "Windows calibration pending"])
    if TARGET in MACS and shipped:
        try:
            bom = json.loads((OUT / "sbom.cdx.json").read_text())
            if {c["purl"] for c in shipped} != {c["purl"] for c in bom["components"] if "purl" in c}:
                blockers.append("SBOM differs from the current dependency graph")
        except (OSError, ValueError, TypeError, KeyError):
            blockers.append("Cannot compare dependency inventory")
    for b in blockers:
        print(f"BLOCKER  {b}")
    print(f"{len(blockers)} release blockers")
    return 1 if blockers else 0


if __name__ == "__main__":
    import argparse
    import platform
    parser = argparse.ArgumentParser()
    parser.add_argument("command", choices=["notices", "preflight"])
    native = "aarch64-apple-darwin" if platform.machine() == "arm64" else "x86_64-apple-darwin"
    parser.add_argument("--target", choices=sorted(MACS | {WINDOWS}),
                        default=native if sys.platform == "darwin" else WINDOWS)
    parser.add_argument("--before-submission", action="store_true", help="Defer Gatekeeper until after notarization")
    args = parser.parse_args()
    TARGET = args.target
    if TARGET in MACS:
        OUT = OUT / TARGET
    command = args.command
    if command == "notices":
        notices()
    elif command == "preflight":
        sys.exit(preflight(args.before_submission))
    else:
        sys.exit(__doc__)
