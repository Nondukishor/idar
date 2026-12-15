import unittest
from unittest.mock import patch

import mac_stability as mac


class StabilityTests(unittest.TestCase):
    def test_report_keeps_misses_and_pairs_confirmations(self):
        result = mac.report([["501", "50"], ["510", ""], ["", ""], ["505", "20"]], 7200, 1)
        self.assertEqual(result["missing_requests"], 1)
        self.assertEqual(result["unconfirmed_requests"], 1)
        self.assertEqual(result["absence_to_request_ms"]["n"], 3)
        self.assertEqual(result["request_to_confirmation_ms"]["n"], 2)
        self.assertEqual(result["absence_to_confirmation_ms"]["p95"], 551)
        self.assertEqual(result["false_locks_per_hour"], 0.5)

    def test_missing_evidence_is_not_zero_latency(self):
        self.assertEqual(mac.report([], 60, 0)["absence_to_request_ms"], {"n": 0})
        for row in [["nan", ""], ["", "10"], ["-1", ""], ["5", "inf"], ["1"]]:
            with self.assertRaises(ValueError):
                mac.report([row], 1, 0)
        for seconds, count in [(0, 0), (float("inf"), 0), (60, -1)]:
            with self.assertRaises(ValueError):
                mac.report([], seconds, count)

    def test_sample_handles_power_change_and_rejects_pid_reuse(self):
        with patch.object(mac, "process", side_effect=[
            ("a", 1, 1024), ("a", 1.5, 3072), ("a", 1, 1024), ("b", 2, 2048)
        ]), patch.object(mac, "battery", side_effect=[80, None, 80]), \
                patch.object(mac, "command", return_value="test"), \
                patch.object(mac.time, "sleep"), \
                patch.object(mac.time, "monotonic", side_effect=[0, 0, 10, 0, 0, 10]):
            result = mac.sample(1, 10, 1)
            self.assertEqual(result["process_cpu_percent_one_core"], 5)
            self.assertEqual(result["peak_sampled_rss_mib"], 3)
            self.assertIsNone(result["system_battery_points_used"])
            with self.assertRaises(ValueError):
                mac.sample(1, 10, 1)


if __name__ == "__main__":
    unittest.main()
