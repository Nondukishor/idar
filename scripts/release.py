#!/usr/bin/env python3
"""Release tooling. Standard library only; no network access.

  python3 -I scripts/release.py notices    # SBOM and third-party notices
  python3 -I scripts/release.py preflight  # release blockers, non-zero on any

`notices` writes target/release-notices/{sbom.cdx.json,THIRD-PARTY-NOTICES.txt}
from `cargo metadata --locked` for the Windows target and from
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
TARGET = "x86_64-pc-windows-msvc"
# Keep in step with deny.toml [licenses].allow.
ALLOWED = {"MIT", "Apache-2.0", "Apache-2.0 WITH LLVM-exception", "BSD-2-Clause", "BSD-3-Clause",
           "ISC", "Zlib", "Unicode-3.0", "Unlicense", "0BSD", "CC0-1.0", "MIT-0", "MPL-2.0", "BSL-1.0"}
LICENSE_FILES = ("LICENSE", "LICENSE-MIT", "LICENSE-APACHE", "LICENSE.md", "LICENSE.txt",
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
    ids = [t for t in re.split(r"[\s()/]+|\bAND\b|\bOR\b", expression) if t and t not in ("AND", "OR")]
    return bool(ids) and all(i in ALLOWED for i in ids)


def license_texts(c):
    files = []
    if c["license_file"]:
        files.append(c["dir"] / c["license_file"])
    if c["dir"].is_dir():
        files += sorted(f for f in c["dir"].iterdir() if f.is_file() and f.name.upper().startswith(LICENSE_FILES))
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


def notices():
    components = cargo_components() + npm_components()
    models = json.loads((ROOT / "models" / "manifest.json").read_text())["models"]
    OUT.mkdir(parents=True, exist_ok=True)
    version = json.loads((ROOT / "src-tauri" / "tauri.conf.json").read_text())["version"]
    bom = {
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "serialNumber": f"urn:uuid:{uuid.uuid5(uuid.NAMESPACE_URL, 'facesentinel-' + version)}",
        "version": 1,
        "metadata": {"component": {"type": "application", "name": "FaceSentinel", "version": version}},
        "components": [
            {"type": "library", "name": c["name"], "version": c["version"], "purl": c["purl"],
             "licenses": [{"expression": c["license"]}] if c["license"] else []}
            for c in components
        ] + [
            {"type": "machine-learning-model", "name": m["id"], "version": m["version"],
             "hashes": [{"alg": "SHA-256", "content": m["sha256"]}],
             "externalReferences": [{"type": "distribution", "url": m["sourceUrl"]}],
             "licenses": [{"license": {"name": m["license"]}}]}
            for m in models
        ],
    }
    (OUT / "sbom.cdx.json").write_text(json.dumps(bom, indent=1) + "\n")
    missing, parts = [], ["FaceSentinel third-party notices", "=" * 32, ""]
    for m in models:
        parts += [f"Model {m['id']} {m['version']} ({m['license']})", f"  {m['sourceUrl']}", ""]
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


def preflight():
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
    model_dir = os.environ.get("FS_MODEL_DIR")
    if model_dir:
        for m in json.loads((ROOT / "models" / "manifest.json").read_text())["models"]:
            hits = [p for p in Path(model_dir).iterdir() if p.is_file() and hashlib.sha256(p.read_bytes()).hexdigest() == m["sha256"]]
            if not hits:
                blockers.append(f"Model {m['id']}: no file in FS_MODEL_DIR matches the pinned hash")
    else:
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
    if missing.is_file() and missing.read_text().strip():
        n = len(missing.read_text().split())
        blockers.append(f"{n} shipped components lack license text in notices (target/release-notices/missing-license-text.txt)")
    for name in ("FS_SIGN_THUMBPRINT", "FS_TIMESTAMP_URL"):
        if not os.environ.get(name):
            blockers.append(f"{name} not set: the Windows build will refuse to sign")
    gates = [
        "Live monitoring is not wired into the desktop shell (Phase 3 to 6 gates)",
        "Windows lock, session, authentication and shield checks are not yet run on hardware",
        "Recognition threshold and liveness bands are not calibrated on consented data",
    ]
    blockers += [f"Open gate: {g}" for g in gates]
    for b in blockers:
        print(f"BLOCKER  {b}")
    print(f"{len(blockers)} release blockers")
    return 1 if blockers else 0


if __name__ == "__main__":
    command = sys.argv[1] if len(sys.argv) > 1 else ""
    if command == "notices":
        notices()
    elif command == "preflight":
        sys.exit(preflight())
    else:
        sys.exit(__doc__)
