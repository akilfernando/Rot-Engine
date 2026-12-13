"""The memory baseline picks the right /proc fields and reports them in MiB."""
from pathlib import Path
import sys
from types import SimpleNamespace
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import measure_memory

STATUS = """Name:\trot-editor
VmPeak:\t 9000000 kB
VmSize:\t 8000000 kB
VmHWM:\t  204800 kB
VmRSS:\t  153600 kB
RssAnon:\t  100000 kB
"""
ROLLUP = """5604a5a1b000-7ffd2f5ee000 ---p 00000000 00:00 0    [rollup]
Rss:              153600 kB
Pss:              102400 kB
Pss_Anon:          90000 kB
Shared_Clean:      40000 kB
"""


class MemoryParserTests(unittest.TestCase):
    def test_machine_reports_clean_and_modified_checkouts(self):
        for status, dirty in (("", False), (" M Cargo.toml\n M Cargo.lock\n", True)):
            with (
                self.subTest(status=status),
                patch.object(Path, "read_text", return_value="MemTotal: 1024 kB\n"),
                patch.object(measure_memory.subprocess, "check_output",
                             side_effect=["abcd1234\n", status, "GPU\nOther GPU\n", "gamescope\n"]),
            ):
                machine = measure_memory.machine(SimpleNamespace(editor="rot-editor"))
                self.assertEqual(machine["commit"], "abcd1234")
                self.assertIs(machine["dirty"], dirty)
                self.assertEqual(machine["gpu"], "GPU")

    def test_peak_is_high_water_mark_and_pss_is_rollup_pss_in_mib(self):
        result = measure_memory.reading(STATUS, ROLLUP)
        # VmHWM, not VmPeak (virtual) or VmRSS (instantaneous).
        self.assertEqual(result["peak_rss_kib"], 204800)
        self.assertEqual(result["rss_kib"], 153600)
        # Pss, not Rss or Pss_Anon.
        self.assertEqual(result["pss_kib"], 102400)
        trial = measure_memory.trial_result([result], sampled_peak_kib=153600, descendants=0)
        # /proc kB are KiB: 204800 KiB is 200 MiB (209.7 MB if read as decimal).
        self.assertEqual(trial["peak_rss_mib"], 200.0)
        self.assertEqual(trial["pss_mib"], 100.0)
        self.assertEqual(trial["sampled_peak_rss_mib"], 150.0)
        # A sample above a lagging high-water mark raises the peak.
        lagging = measure_memory.trial_result([result], sampled_peak_kib=206848, descendants=0)
        self.assertEqual((lagging["peak_rss_mib"], lagging["high_water_rss_mib"]), (202.0, 200.0))

    def test_descendants_are_added_and_missing_pss_is_not_zero(self):
        child = {"peak_rss_kib": 10240, "rss_kib": 5120, "pss_kib": None}
        trial = measure_memory.trial_result([measure_memory.reading(STATUS, ROLLUP), child], 158720, 1)
        self.assertEqual(trial["peak_rss_mib"], 210.0)
        self.assertIsNone(trial["pss_mib"])
        self.assertEqual(trial["descendants"], 1)

    def test_rejects_an_unexpected_unit(self):
        with self.assertRaises(ValueError):
            measure_memory.kib_fields("VmHWM:\t 200 MB\n", ("VmHWM",))

    def test_summary_is_median_and_range_and_table_labels_units(self):
        trials = [{"peak_rss_mib": value, "pss_mib": None} for value in (130.0, 120.5, 164.0, 125.0, 127.0)]
        summary = measure_memory.summarize(trials, "peak_rss_mib")
        self.assertEqual(summary, {"n": 5, "median": 127.0, "min": 120.5, "max": 164.0})
        self.assertIsNone(measure_memory.summarize(trials, "pss_mib"))
        state = {"peak_rss_mib": summary, "pss_mib": None}
        text = measure_memory.table({"scenarios": {"player-empty": {"cold": state, "warm": state}}})
        self.assertIn("Peak RSS MiB", text)
        self.assertIn("| player-empty | cold | 127.0 (120.5–164.0) | n/a | 5 |", text)


if __name__ == "__main__":
    unittest.main()
