import fcntl
import io
import os
import sys
import tempfile
import time
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
import clean_builds  # noqa: E402

OLD = time.time() - 30 * 86400


def touch(path, mtime=None):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(b"x" * 64)
    if mtime is not None:
        os.utime(path, (mtime, mtime))
    return path


def age_folder(path, mtime):
    for root, dirs, files in os.walk(path):
        for name in dirs + files:
            os.utime(os.path.join(root, name), (mtime, mtime))
    os.utime(path, (mtime, mtime))


class CleanBuildsTests(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.repo = Path(self.dir.name) / "repo"
        self.target = self.repo / "target"
        self.profile = self.target / "debug"
        touch(self.profile / ".cargo-lock")

    def tearDown(self):
        self.dir.cleanup()

    def run_clean(self, *args):
        out = io.StringIO()
        code = clean_builds.main(["--repo", str(self.repo), *args], out=out)
        self.assertEqual(code, 0)
        return out.getvalue()

    def test_preview_removes_nothing(self):
        old = touch(self.profile / "deps" / "libold-0000000000000009.rlib", OLD)
        report = self.run_clean()
        self.assertTrue(old.exists())
        self.assertIn("Would remove", report)

    def test_removes_replaced_builds_and_keeps_current_ones(self):
        replaced = touch(self.profile / "deps" / "libnaga-0000000000000001.rlib", OLD)
        newer = touch(self.profile / "deps" / "libnaga-0000000000000002.rlib")
        current = touch(self.profile / "deps" / "libserde-0000000000000003.rlib", OLD)
        replaced_print = self.profile / ".fingerprint" / "naga-0000000000000001"
        touch(replaced_print / "lib-naga")
        age_folder(replaced_print, OLD)
        touch(self.profile / ".fingerprint" / "naga-0000000000000002" / "lib-naga")
        old_session = self.profile / "incremental" / "crate-old"
        touch(old_session / "s-1" / "query-cache.bin")
        age_folder(old_session, OLD)
        mixed = self.profile / "incremental" / "crate-mixed"
        touch(mixed / "s-1" / "query-cache.bin")
        age_folder(mixed, OLD)
        touch(mixed / "s-2" / "query-cache.bin")
        binary = touch(self.profile / "rot-editor", OLD)
        old_fixture = self.target / "tmp" / "fixture"
        touch(old_fixture / "scene.json")
        age_folder(old_fixture, OLD)
        new_shot = touch(self.target / "ui" / "P5B-1" / "shot.png")
        source = touch(self.repo / "crates" / "lib.rs", OLD)

        self.run_clean("--apply")

        self.assertFalse(replaced.exists())
        self.assertFalse(replaced_print.exists())
        self.assertFalse(old_session.exists())
        self.assertFalse(old_fixture.exists())
        self.assertTrue(newer.exists())
        self.assertTrue(current.exists(), "an old build with no newer sibling is still current")
        self.assertTrue(binary.exists())
        self.assertTrue(mixed.exists(), "a folder with any recent file is kept whole")
        self.assertTrue(new_shot.exists())
        self.assertTrue(source.exists())
        self.assertTrue((self.profile / ".cargo-lock").exists())

    def test_clears_a_profile_nothing_has_built_in(self):
        dep = touch(self.profile / "deps" / "libserde-0000000000000003.rlib", OLD)
        binary = touch(self.profile / "rot-editor", OLD)
        os.utime(self.profile / "deps", (OLD, OLD))
        self.run_clean("--apply")
        self.assertFalse(dep.exists())
        self.assertFalse(binary.exists())
        self.assertTrue((self.profile / ".cargo-lock").exists())

    def test_skips_a_profile_that_cargo_has_locked(self):
        old = touch(self.profile / "deps" / "libold-0000000000000009.rlib", OLD)
        fd = os.open(self.profile / ".cargo-lock", os.O_RDWR)
        try:
            fcntl.flock(fd, fcntl.LOCK_EX)
            report = self.run_clean("--apply")
        finally:
            fcntl.flock(fd, fcntl.LOCK_UN)
            os.close(fd)
        self.assertTrue(old.exists())
        self.assertIn("building now, skipped", report)

    def test_finds_cross_compiled_profiles(self):
        cross = self.target / "x86_64-pc-windows-gnu" / "debug"
        touch(cross / ".cargo-lock")
        old = touch(cross / "deps" / "libold-0000000000000009.rlib", OLD)
        os.utime(cross / "deps", (OLD, OLD))
        self.run_clean("--apply")
        self.assertFalse(old.exists())

    def test_refuses_an_age_under_a_day(self):
        with self.assertRaises(SystemExit):
            clean_builds.main(["--repo", str(self.repo), "--days", "0.5"], out=io.StringIO())


if __name__ == "__main__":
    unittest.main()
