"""The terrain stamps in the repository are the ones the script draws."""

import subprocess
import sys
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[1] / "make_terrain_stamps.py"


class TerrainStampsTest(unittest.TestCase):
    def test_the_stamps_match_the_script(self):
        done = subprocess.run(
            [sys.executable, str(SCRIPT), "--check"], capture_output=True, text=True
        )
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)


if __name__ == "__main__":
    unittest.main()
