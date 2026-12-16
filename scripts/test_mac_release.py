"""Release tooling tests use temporary fixtures and never submit anything."""
import json
import os
from pathlib import Path
import plistlib
import tempfile
import unittest
from unittest.mock import patch

import mac_package
import release


class MacReleaseTests(unittest.TestCase):
    def test_selectors_fallback_requires_matching_license(self):
        with tempfile.TemporaryDirectory() as folder, patch.object(release, "TARGET", "aarch64-apple-darwin"):
            crate = dict(name="selectors", version="0.41.0", ecosystem="cargo",
                         license="MPL-2.0", license_file=None, dir=Path(folder))
            self.assertEqual(release.license_texts(crate), [
                ("MPL-2.0.txt", (release.LEGAL / "MPL-2.0.txt").read_text().strip())
            ])
            crate["license"] = "MIT"
            self.assertEqual(release.license_texts(crate), [])

    def test_license_expressions(self):
        self.assertTrue(release.license_ok("Apache-2.0 WITH LLVM-exception OR MIT"))
        self.assertFalse(release.license_ok("MIT OR Unknown"))
        self.assertFalse(release.license_ok("Apache-2.0 WITH Unknown"))
        self.assertFalse(release.license_ok(""))

    def test_mac_checks_fail_closed_without_windows_requirements(self):
        with tempfile.TemporaryDirectory() as folder, patch.dict(os.environ, {}, clear=True), \
                patch.object(release, "OUT", Path(folder)):
            os.environ["FS_MODEL_DIR"] = folder
            findings = release.mac_checks()
            self.assertEqual(sum("altered" in text for text in findings), 3)
            self.assertTrue(any("SBOM" in text for text in findings))
            self.assertTrue(any("evidence" in text for text in findings))
            self.assertTrue(any("FS_MAC_APP" in text for text in findings))
            self.assertFalse(any("Windows" in text for text in findings))

    def test_changed_bundle_cannot_reach_inference(self):
        with tempfile.TemporaryDirectory() as folder, patch.object(mac_package, "run") as run:
            root = Path(folder)
            app = root / "IDAR.app"
            model = app / "Contents/Resources/models/libonnxruntime.dylib"
            model.parent.mkdir(parents=True)
            config = json.loads((release.ROOT / "src-tauri/tauri.conf.json").read_text())
            (app / "Contents/Info.plist").write_bytes(plistlib.dumps({
                "CFBundleIdentifier": release.APP_ID, "CFBundleShortVersionString": config["version"]
            }))
            model.write_bytes(b"modified")
            stage = root / "models"
            stage.mkdir()
            (stage / model.name).write_bytes(b"original")
            with patch.object(mac_package, "STAGED", stage), self.assertRaisesRegex(ValueError, "differs"):
                mac_package.compare(app)
            run.assert_not_called()

    def test_notice_fallback_is_scoped(self):
        with tempfile.TemporaryDirectory() as folder, patch.object(release, "TARGET", "aarch64-apple-darwin"):
            item = dict(name="alloc-stdlib", version="0.3.0", ecosystem="cargo",
                        license_file=None, dir=Path(folder))
            self.assertIn("Dropbox", release.license_texts(item)[0][1])
            self.assertEqual(release.license_texts(dict(item, version="9.0.0")), [])
            self.assertEqual(release.license_texts(dict(item, ecosystem="npm")), [])
