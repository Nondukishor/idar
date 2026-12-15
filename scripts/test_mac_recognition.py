"""Opt-in offline integration test using deterministic noise, no camera or owner records."""
import csv
import io
import os
from pathlib import Path
import random
import subprocess
import tempfile
import unittest


@unittest.skipUnless(os.getenv("FS_TEST_PAIRED") == "1", "requires staged models and FP32")
class PairedInference(unittest.TestCase):
    def test_noise_and_reuse(self):
        with tempfile.TemporaryDirectory() as folder:
            rng = random.Random(42)
            for i in range(14):
                Path(folder, f"{i:x}.rgb").write_bytes(rng.randbytes(112 * 112 * 3))
            trials = """calibration owner1 owner1 genuine normal front 0,1,2,3,4 5
calibration owner1 guest1 impostor normal left 0,1,2,3,4 6
heldout owner2 owner2 genuine normal front 7,8,9,a,b c
heldout owner2 guest2 impostor dim right 7,8,9,a,b d
"""
            def run():
                return subprocess.run([
                    "cargo", "run", "--locked", "-q", "-p", "fs-security",
                    "--features", "offline-evaluation", "--bin", "recognition_report",
                    "--", "0.363", "0.363", "--aligned", str(Path("target/bundle-models").resolve()),
                    "target/model-cache/sface-fp32.onnx", folder,
                ], input=trials, capture_output=True, text=True)
            result = run()
            self.assertEqual(result.returncode, 0, result.stderr[-500:])
            rows = list(csv.DictReader(io.StringIO(result.stdout)))
            self.assertEqual(len(rows), 16)
            self.assertEqual({r["model"] for r in rows}, {"int8", "fp32"})
            self.assertTrue(all(r["missing"] == "0" for r in rows))
            self.assertNotIn("owner1", result.stdout)
            Path(folder, "d.rgb").write_bytes(Path(folder, "0.rgb").read_bytes())
            result = run()
            self.assertNotEqual(result.returncode, 0)
            self.assertEqual(result.stdout, "")
            self.assertIn("line 4", result.stderr)


if __name__ == "__main__":
    unittest.main()
