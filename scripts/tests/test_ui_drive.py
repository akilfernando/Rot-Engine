import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import threading
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import ui_drive


class EditorEnvironmentTests(unittest.TestCase):
    def test_a_driven_editor_always_starts_with_mute_audio_on(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            binary = folder / "test-editor"
            binary.write_bytes(b"")
            editor = ui_drive.Editor(binary, folder / "artifacts", env={"ROT_EDITOR_MUTE_AUDIO": ""})
            editor.port = 1
            env = editor.launch_env()
            self.assertEqual(env["ROT_EDITOR_MUTE_AUDIO"], "1")
            self.assertEqual(env["ROT_EDITOR_HEADLESS_PLAYERS"], "1")
            self.assertEqual(env["ROT_EDITOR_STATE"], str(editor.run / "state/editor.json"))


@unittest.skipUnless(sys.platform.startswith("linux"), "uses Linux process executable identity")
class CaptureTests(unittest.TestCase):
    def test_labels_outside_the_windows_code_page_are_saved(self):
        # Windows' default encoding cannot hold every label the editor shows.
        editor = ui_drive.Editor.__new__(ui_drive.Editor)
        editor.nodes = lambda: [(1, "button", "Assets \u2192 Lights", None, [])]
        write_text = Path.write_text

        def windows_default(path, text, encoding=None, **options):
            return write_text(path, text, encoding=encoding or "cp1252", **options)

        with tempfile.TemporaryDirectory() as folder:
            editor.out = Path(folder)
            with mock.patch.object(Path, "write_text", windows_default):
                editor.dump_labels("failure")
            saved = json.loads((editor.out / "failure-labels.json").read_text(encoding="utf-8"))
        self.assertEqual(saved[0]["label"], "Assets \u2192 Lights")


class EditorCleanupTests(unittest.TestCase):
    def test_cleanup_after_executable_replacement_only_stops_original(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            binary = folder / "test-editor"
            shutil.copy2(shutil.which("sleep"), binary)
            editor = ui_drive.Editor(binary, folder / "artifacts")
            with subprocess.Popen([binary, "30"]) as original:
                waiter = threading.Thread(target=original.wait)
                waiter.start()
                try:
                    replacement = folder / "replacement"
                    shutil.copy2(binary, replacement)
                    os.replace(replacement, binary)
                    with subprocess.Popen([binary, "30"]) as other:
                        try:
                            editor.pid = other.pid
                            editor.cleanup()
                            self.assertIsNone(other.poll())
                            editor.pid = original.pid
                            editor.cleanup()
                            waiter.join(timeout=3)
                            self.assertEqual(original.returncode, -15)
                        finally:
                            other.kill()
                finally:
                    original.kill()
                    waiter.join()
