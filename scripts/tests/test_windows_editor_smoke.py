"""Exercise the smoke's archive and replay assertions without opening a window."""

import hashlib
import json
from pathlib import Path
import stat
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch
import zipfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import editor_windows
import package_app
import package_editor
import windows_editor_smoke as smoke


class SmokeFixtures(unittest.TestCase):
    def test_native_windows_must_be_github_hosted(self):
        with (patch.object(smoke.os, "name", "nt"),
              patch.dict(smoke.os.environ, {"GITHUB_ACTIONS": "true"}, clear=True)):
            with self.assertRaisesRegex(ValueError, "hosted"):
                smoke.require_hosted_windows()
            smoke.os.environ["RUNNER_ENVIRONMENT"] = "self-hosted"
            with self.assertRaisesRegex(ValueError, "hosted"):
                smoke.require_hosted_windows()
            smoke.os.environ["RUNNER_ENVIRONMENT"] = "github-hosted"
            smoke.require_hosted_windows()

    def setUp(self):
        scratch = package_app.ROOT / "target/tmp"
        scratch.mkdir(parents=True, exist_ok=True)
        temporary = tempfile.TemporaryDirectory(prefix="windows-editor-smoke-test-", dir=scratch)
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.archive = self.root / "kit.zip"
        self.destination = self.root / "Création 雪"
        self.revision = "a" * 40
        self.lock_sha256 = "b" * 64
        self.payload = {path: f"fixture {path}".encode() for path in smoke.KIT_FILES}
        self.files = {path: {"path": path, "bytes": len(data), "sha256": hashlib.sha256(data).hexdigest()}
                      for path, data in self.payload.items()}

    def write_zip(self, *, contents=None, change_receipt=None, link=None):
        target = editor_windows.MSVC
        artifacts = {}
        for name in package_editor.BINARIES:
            filename = name + ".exe"
            artifacts[name] = {"package_id": f"path:crates/{name}#0.1.0", "source": f"crates/{name}/src/main.rs",
                               "executable": f"{target}/release/{filename}", "profile": editor_windows.RELEASE_PROFILE,
                               "features": ["default"] if name == "rot-player" else [], **self.files[filename]}
        if change_receipt:
            artifacts["rot-player"].update(change_receipt)
        manifest = {"schema": 1, "application": "rot-editor", "kind": "private-editor-candidate", "target": target,
                    "files": list(self.files.values()), "pe": {name: {"machine": "AMD64", "format": "PE32+"}
                                                               for name in smoke.EXES},
                    "build": {"source_revision": self.revision, "cargo_lock_sha256": self.lock_sha256,
                              "profile": "release", "target": target, "artifacts": artifacts}}
        with zipfile.ZipFile(self.archive, "w") as zipped:
            for path, data in (contents or self.payload).items():
                entry = zipfile.ZipInfo(f"rot-engine/{path}")
                entry.external_attr = ((stat.S_IFLNK if path == link else stat.S_IFREG) | 0o644) << 16
                zipped.writestr(entry, data)
            zipped.writestr("rot-engine/manifest.json", json.dumps(manifest))

    def audit(self):
        return smoke.audit_archive(self.archive, self.destination, source_revision=self.revision,
                                   target=editor_windows.MSVC, lock_sha256=self.lock_sha256)

    def test_audits_whole_kit_and_preserves_zip(self):
        self.write_zip()
        original = smoke.digest(self.archive)
        kit, manifest = self.audit()
        self.assertEqual(len(manifest["files"]), 20)
        self.assertEqual({p.relative_to(kit).as_posix() for p in kit.rglob("*") if p.is_file()},
                         smoke.KIT_FILES | {"manifest.json"})
        self.assertEqual(smoke.digest(self.archive), original)

    def test_rejects_extra_or_linked_entries_and_substituted_artifacts(self):
        bad_archives = (
            ({"contents": {**self.payload, "../driver.dll": b"unexpected"}}, "member names"),
            ({"link": "rot-editor.exe"}, "not a regular file"),
            ({"contents": {**self.payload, "rot-player.exe": b"x" * len(self.payload["rot-player.exe"])}}, "digest"),
            ({"change_receipt": {"features": ["inspection"]}}, "build receipt"),
        )
        for options, error in bad_archives:
            with self.subTest(options=options):
                self.write_zip(**options)
                with self.assertRaisesRegex(ValueError, error):
                    self.audit()
                self.assertFalse(self.destination.exists())

    def test_three_press_replay_requires_value_scene_logs_and_transform(self):
        count = 3
        frames = smoke.write_press_frames(self.root / "presses.json", count)
        self.assertEqual(frames, 37)
        report = {"mode": "creation", "scene_id": "button-counter-tally",
                  "input": {"origin": "programmatic", "ended": "ticks", "supplied_frames": frames,
                            "neutral_tail_ticks": smoke.TICKS - frames},
                  "runtime_scene": {"objects": [{"id": "marker", "transform": {"translation": [-3.5, 2.5, 0]}},
                                               {"id": "tally", "transform": {"scale": [1.25, 0.5, 0.5]}}]}}
        logs = "\n".join(["[Script][counter] 1", "[Script][counter] 2", "[Script][counter] 3",
                          "[Script][counter] Door open", "[Script][tally] Presses carried over",
                          "[Script][tally] 3", "[Script][marker] Marker kept at 2.50"])
        smoke.verify_replay(subprocess.CompletedProcess([], 0, json.dumps(report), logs), count, frames)
        with self.assertRaisesRegex(ValueError, "carried count"):
            smoke.verify_replay(subprocess.CompletedProcess([], 0, json.dumps(report), logs.replace("[tally] 3", "[tally] 2")),
                                count, frames)
        report["runtime_scene"]["objects"][0]["transform"]["translation"][1] = 2
        with self.assertRaisesRegex(ValueError, "Marker height"):
            smoke.verify_replay(subprocess.CompletedProcess([], 0, json.dumps(report), logs), count, frames)

    def test_game_inventory_keeps_empty_asset_directories(self):
        game = self.root / "game"
        for name in smoke.GAME_FILES:
            package_app.put(game, name, name.encode())
        for directory in ("assets", "scenes/1/assets"):
            (game / directory).mkdir()
        self.assertEqual(set(smoke.game_inventory(game)), smoke.GAME_FILES)
        package_app.put(game, "assets/stray.dll", b"unshipped driver")
        with self.assertRaisesRegex(ValueError, "unexpected built game entry"):
            smoke.game_inventory(game)


if __name__ == "__main__":
    unittest.main()
