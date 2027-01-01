"""Linux editor archive allowlist, compatibility and relocation tests."""

import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import package_app
import package_editor


@unittest.skipUnless(
    platform.system() == "Linux"
    and platform.machine() == "x86_64"
    and shutil.which("readelf"),
    "Linux x86-64 ELF tooling required",
)
class EditorPackageTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.base = Path(temporary.name)
        self.root = self.base / "checkout"
        self.release = self.base / "build/release"
        self.output = self.base / "candidate.tar.gz"
        self.elf = Path(shutil.which("true")).read_bytes()
        for name, usage in package_editor.PROGRAM_USAGE.items():
            data = self.elf + usage
            package_app.put(self.release, name, data, executable=True)
        checkout = package_app.ROOT
        for name in package_editor.SAMPLE_FILES:
            path = f"{package_editor.SAMPLE_SOURCE}/{name}"
            package_app.put(self.root, path, (checkout / path).read_bytes())
        for path in package_editor.DOCUMENTS.values():
            package_app.put(self.root, path, b"fixture\n")
        package_app.put(self.root, "Cargo.toml", b'[workspace.package]\nversion = "1.0.0"\n')
        sources = "packaging/license-sources.json"
        package_app.put(self.root, sources, b'{"texts": []}')

        members = [*package_editor.BINARIES, "rot-render"]
        external = ["editor-dep", "player-dep", "mcp-dep"]
        packages = [
            {"id": name, "name": name, "version": "1"} for name in members
        ]
        for name in [*external, "unselected-windows-dep"]:
            directory = self.base / "registry" / name
            notice = f"Readable notice for {name}\n".encode()
            package_app.put(directory, "LICENSE-MIT", notice)
            packages.append({
                "id": name, "name": name, "version": "1", "source": "registry",
                "license": "MIT", "manifest_path": str(directory / "Cargo.toml"),
            })
        self.metadata = {
            "packages": packages,
            "workspace_members": members,
            "selected_packages": {(name, "1") for name in (*members, *external)},
        }

    def package(self):
        with patch.object(package_app, "metadata", return_value=self.metadata) as cargo:
            result = package_editor.package(
                self.root, self.release, self.output
            )
            cargo.assert_called_once_with(self.root, package_editor.BINARIES)
        return result

    def test_relocated_archive_carries_only_selected_files_and_notices(self):
        sample_dir = self.root / package_editor.SAMPLE_SOURCE
        package_app.put(sample_dir, "Assets/private.txt", b"PRIVATE FIXTURE")
        package_app.put(self.root, ".env", b"PRIVATE FIXTURE")
        package_app.put(self.release, "other", self.elf, executable=True)

        def supplement(name, data, associations, **details):
            path = f"licenses/{name}.txt"
            package_app.put(self.root, f"packaging/{path}", data)
            return {
                "path": path, "sha256": hashlib.sha256(data).hexdigest(),
                "source": f"https://example.invalid/{name}",
                "packages": [{"name": package, "version": version}
                             for package, version in associations],
                **details,
            }

        shared_data = b"Shared upstream notice\r\n"
        credit_data = b"Credit for an asset outside Cargo\r\n"
        shared = supplement(
            "shared", shared_data,
            [("editor-dep", "1"), ("editor-dep", "2"), ("unselected-windows-dep", "1")],
            component="Bundled asset", notes="Provenance for the shared text.",
        )
        inactive = supplement("other-version", b"Different version notice\n", [("editor-dep", "2")])
        credit = supplement("standalone", credit_data, [], component="Standalone asset")
        catalog = {"schema": 1, "notes": "Fixture provenance.", "texts": [shared, inactive, credit]}
        package_app.put(self.root, "packaging/license-sources.json", json.dumps(catalog).encode())

        manifest = self.package()
        executables = {"rot-editor", "rot-player", "rot-mcp"}
        self.assertEqual(set(manifest["elf"]), executables)
        self.assertEqual(manifest["glibc_baseline"], "2.39")

        sample = {
            ".rot-project.json", "README.md", "counter.scene.json",
            "tally.scene.json", "Assets/Counter.vscript",
            "Assets/Counter.vscript.rotmeta", "Assets/Tally.vscript",
            "Assets/Tally.vscript.rotmeta", "Assets/Marker.lua",
            "Assets/Marker.lua.rotmeta", "Tests/counter.lua",
        }
        expected = executables | {
            "manifest.json", "README.txt", "LICENSE-MIT", "LICENSE-APACHE",
            "THIRD_PARTY_NOTICES.txt", "LICENSE-SOURCES.json",
            "SUPPLEMENTAL_NOTICES.txt",
        }
        expected.update(f"examples/button-counter/{name}" for name in sample)
        with tarfile.open(self.output) as archive:
            self.assertTrue(all(e.isfile() for e in archive.getmembers()))
            names = sorted(f"rot-engine/{name}" for name in expected)
            self.assertEqual(archive.getnames(), names)
            archive.extractall(self.base / "extracted", filter="data")

        payload = self.base / "moved editor"
        (self.base / "extracted/rot-engine").rename(payload)
        extracted_manifest = json.loads((payload / "manifest.json").read_bytes())
        self.assertEqual(extracted_manifest, manifest)
        for item in manifest["files"]:
            data = (payload / item["path"]).read_bytes()
            checksum = hashlib.sha256(data).hexdigest()
            self.assertEqual(checksum, item["sha256"], item["path"])
            self.assertNotIn(str(self.base).encode(), data)
        for name in sorted(executables):
            subprocess.run(
                [str(payload / name)], cwd=self.base, env={"PATH": ""}, check=True
            )
        extracted_sample = payload / "examples/button-counter"
        for name in sample:
            data = (extracted_sample / name).read_bytes()
            self.assertEqual(data, (sample_dir / name).read_bytes())
        (extracted_sample / "Assets/Marker.lua").write_text("-- edited\n")
        names = [p["name"] for p in manifest["dependencies"]]
        self.assertEqual(names, ["editor-dep", "mcp-dep", "player-dep"])
        notices = (payload / "SUPPLEMENTAL_NOTICES.txt").read_bytes()
        for name in ("editor-dep", "mcp-dep", "player-dep"):
            self.assertIn(f"Readable notice for {name}".encode(), notices)
        self.assertIn(shared_data, notices)
        self.assertIn(credit_data, notices)
        selected = [{**shared, "packages": [{"name": "editor-dep", "version": "1"}]}, credit]
        with self.subTest(file="SUPPLEMENTAL_NOTICES.txt"):
            entries = [json.loads(line) for line in notices.splitlines() if line.startswith(b"{")]
            self.assertCountEqual(entries, selected)
            self.assertNotIn(b"Different version notice", notices)
        with self.subTest(file="LICENSE-SOURCES.json"):
            index = json.loads((payload / "LICENSE-SOURCES.json").read_bytes())
            self.assertCountEqual(index.pop("texts"), selected)
            self.assertEqual(index, {"schema": 1, "notes": catalog["notes"]})

    def test_missing_or_linked_input_never_publishes(self):
        sample = self.root / package_editor.SAMPLE_SOURCE
        for path in (self.release / "rot-player", sample / "Assets/Marker.lua"):
            with self.subTest(path=path):
                saved = path.with_suffix(".saved")
                path.rename(saved)
                with self.assertRaisesRegex(
                    (OSError, ValueError), "No such file"
                ):
                    self.package()
                self.assertFalse(self.output.exists())
                path.symlink_to(saved)
                with self.assertRaisesRegex(ValueError, "symlink"):
                    self.package()
                self.assertFalse(self.output.exists())
                path.unlink()
                saved.rename(path)

    def test_linux_release_parent_is_not_a_private_build_path(self):
        binary = self.release / "rot-mcp"
        with binary.open("ab") as stream:
            stream.write(b"\0/tmp/temporary-file\0" + os.fsencode(self.release.parent / "temporary-file"))
        # The caller may keep TMPDIR inside their home. Isolate this
        # regression from the separate check that forbids home paths.
        with patch.object(Path, "home", return_value=self.base / "isolated-home"):
            manifest = self.package()
        self.assertIn("rot-mcp", manifest["elf"])

    def test_collision_preserves_existing_archive_and_dangling_symlink(self):
        self.output.write_bytes(b"previous archive")
        with self.assertRaisesRegex(ValueError, "overwrite"):
            self.package()
        self.assertEqual(self.output.read_bytes(), b"previous archive")
        self.output.unlink()
        missing_target = self.base / "missing archive"
        self.output.symlink_to(missing_target)
        with self.assertRaisesRegex(ValueError, "overwrite"):
            self.package()
        self.assertEqual(self.output.readlink(), missing_target)
        self.assertFalse(missing_target.exists())
        self.assertFalse(list(self.base.glob(".rot-package-*")))

    def test_unsuitable_binaries_never_publish(self):
        binary = (self.release / "rot-mcp").read_bytes()
        player = (self.release / "rot-player").read_bytes()
        # e_machine is bytes 18–19 of the ELF header (183 is AArch64).
        arm_binary = binary[:18] + (183).to_bytes(2, "little") + binary[20:]
        loader = package_editor.LOADER.encode()
        other_loader = loader.replace(b"linux", b"wrong")
        self.assertIn(loader, binary)
        self.assertIn(b"libc.so.6\0", binary)
        unknown_lib = binary.replace(b"libc.so.6\0", b"libx.so.6\0")
        variants = (
            (binary, False, "executable"),
            (arm_binary, True, "x86_64 ELF"),
            (binary.replace(loader, other_loader), True, "interpreter"),
            (unknown_lib, True, "shared libraries"),
            (binary + str(self.root).encode(), True, "build paths"),
            (binary + b"egui_inspection plugin attached", True, "inspection support"),
            (player, True, "Rot program"),
            (self.elf, True, "Rot program"),
        )
        for binary, executable, error in variants:
            with self.subTest(error=error):
                package_app.put(
                    self.release, "rot-mcp", binary, executable=executable
                )
                with self.assertRaisesRegex(ValueError, f"rot-mcp: .*{error}"):
                    self.package()
                self.assertFalse(self.output.exists())

    def test_rejects_newer_and_private_glibc_versions(self):
        requirements = {
            "interpreter": package_editor.LOADER, "needed": ["libc.so.6"]
        }
        for tag in ("GLIBC_2.40", "GLIBC_PRIVATE"):
            with self.subTest(tag=tag):
                requirements["glibc_symbols"] = ["GLIBC_2.9", tag]
                with patch.object(
                    package_app, "elf_requirements", return_value=requirements
                ):
                    with self.assertRaisesRegex(ValueError, tag):
                        self.package()
                self.assertFalse(self.output.exists())


if __name__ == "__main__":
    unittest.main()
