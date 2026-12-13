"""Windows editor archive tests with synthetic Cargo messages and PE images."""

import hashlib
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch
import zipfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import editor_windows
import package_app
import package_editor


LLVM = shutil.which("llvm-readobj")


def pe_image(*dlls, machine=0x8664, characteristics=0x22, delayed=False):
    """Make a minimal PE32+ image for inspection. It has no runnable code."""
    image = bytearray(0x600)
    image[:2] = b"MZ"
    struct.pack_into("<I", image, 0x3C, 0x80)
    image[0x80:0x84] = b"PE\0\0"
    struct.pack_into("<HHIIIHH", image, 0x84, machine, 1, 0, 0, 0, 240, characteristics)
    optional = 0x98
    struct.pack_into("<H", image, optional, 0x20B)
    struct.pack_into("<IIQII", image, optional + 16, 0x1000, 0x1000, 0x140000000, 0x1000, 0x200)
    struct.pack_into("<II", image, optional + 56, 0x2000, 0x200)
    struct.pack_into("<H", image, optional + 68, 3)
    struct.pack_into("<I", image, optional + 108, 16)
    struct.pack_into("<II", image, optional + 120, 0x1000, 20 * (len(dlls) + 1))
    if delayed:
        struct.pack_into("<II", image, optional + 112 + 13 * 8, 0x1300, 32)
    section = optional + 240
    struct.pack_into("<8sIIIIIIHHI", image, section, b".rdata", 0x400, 0x1000, 0x400, 0x200,
                     0, 0, 0, 0, 0x40000040)
    for index, name in enumerate(dlls):
        record = 0x100 + index * 0x60
        table_rva = 0x1000 + record
        name_rva = table_rva + 0x20
        struct.pack_into("<IIIII", image, 0x200 + index * 20, table_rva, 0, 0, name_rva, table_rva)
        struct.pack_into("<QQ", image, 0x200 + record, (1 << 63) | 1, 0)
        encoded = name.encode("ascii") + b"\0"
        image[0x220 + record:0x220 + record + len(encoded)] = encoded
    return bytes(image)


class WindowsPackageTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.base = Path(temporary.name).resolve()
        self.root = self.base / "workspace"
        self.target_dir = self.base / "external cargo target"
        self.output = self.base / "private kit.zip"
        self.identity = {"source_revision": "a" * 40, "cargo_lock_sha256": "b" * 64}
        self.programs = {}
        for name in package_editor.BINARIES:
            crate = self.root / "crates" / name
            self.programs[name] = {
                "name": name, "version": "1.0.0", "id": f"path+{crate.as_uri()}#1.0.0",
                "manifest_path": str(crate / "Cargo.toml"),
                "features": {"default": [], "inspection": []} if name == "rot-player" else {},
                "targets": [{"name": name, "kind": ["bin"], "crate_types": ["bin"],
                             "src_path": str(crate / "src/main.rs")}],
            }
        for path in package_editor.WINDOWS_DOCUMENTS.values():
            package_app.put(self.root, path, b"fixture\n")
        for name in package_editor.SAMPLE_FILES:
            path = f"{package_editor.SAMPLE_SOURCE}/{name}"
            package_app.put(self.root, path, (package_app.ROOT / path).read_bytes())
        package_app.put(self.root, "Cargo.toml", b'[workspace.package]\nversion = "1.0.0"\n')
        package_app.put(self.root, "packaging/license-sources.json", b'{"texts": []}')
        supplement = b"Pinned Windows upstream license\n"
        package_app.put(self.root, "packaging/licenses/fixture.txt", supplement)
        package_app.put(self.root, "packaging/windows-license-sources.json", json.dumps({"texts": [{
            "path": "licenses/fixture.txt", "sha256": hashlib.sha256(supplement).hexdigest(),
            "source": "https://example.invalid/source", "packages": [{"name": "windows-dep", "version": "1"}],
        }]}).encode())
        dependencies = [{"name": name, "version": "1", "id": name, "source": "registry",
                         "manifest_path": str(self.base / "registry" / name / "Cargo.toml")}
                        for name in ("windows-dep", "linux-only")]
        self.meta = {
            "packages": [*self.programs.values(), *dependencies],
            "workspace_members": [p["id"] for p in self.programs.values()],
            "selected_packages": {(p["name"], p["version"]) for p in self.programs.values()} | {("windows-dep", "1")},
            "target_directory": str(self.target_dir),
        }

    def emit(self, cache, target):
        release = cache / target / "release"
        messages = []
        for name, package in self.programs.items():
            exe = release / (name + ".exe")
            package_app.put(release, exe.name, pe_image("KERNEL32.dll") + package_editor.PROGRAM_USAGE[name])
            messages.append({
                "reason": "compiler-artifact", "executable": str(exe), "filenames": [str(exe)],
                "package_id": package["id"], "manifest_path": package["manifest_path"],
                "target": package["targets"][0], "profile": editor_windows.RELEASE_PROFILE,
                "fresh": False, "features": ["default"] if name == "rot-player" else [],
            })
        messages.append({"reason": "build-finished", "success": True})
        return messages

    def build(self, root, cache, target, packages, paths):
        messages = self.emit(cache, target)
        return editor_windows.cargo_artifacts(root, cache, target, packages, "\n".join(map(json.dumps, messages)))

    def package(self, target=editor_windows.GNU, *, build=None, inspect=None):
        with (patch.object(editor_windows, "source_identity", return_value=self.identity),
              patch.object(editor_windows, "pe_tool", return_value=LLVM or "llvm-readobj"),
              patch.object(editor_windows, "build", side_effect=build or self.build),
              patch.object(editor_windows, "pe_requirements", side_effect=inspect or editor_windows.pe_requirements),
              patch.object(package_app, "metadata", return_value=self.meta) as metadata):
            manifest = package_editor.package(self.root, None, self.output, target=target)
        metadata.assert_called_once_with(self.root, package_editor.BINARIES, target, offline=False)
        return manifest

    @unittest.skipUnless(LLVM, "llvm-readobj required for native PE fixture inspection")
    def test_zip_relocation_manifests_and_target_specific_notices(self):
        source = "packaging/windows-license-sources.json"
        catalog = json.loads((package_app.ROOT / source).read_bytes())
        template = next(item for item in catalog["texts"]
                        if item["path"] == "licenses/windows-permissions-MIT-template.txt")
        path = f"packaging/{template['path']}"
        template_bytes = (package_app.ROOT / path).read_bytes()
        package_app.put(self.root, path, template_bytes)
        association, = template["packages"]
        dependency = next(p for p in self.meta["packages"] if p["name"] == "windows-dep")
        dependency.update(association, license="MIT")
        self.meta["selected_packages"].remove(("windows-dep", "1"))
        self.meta["selected_packages"].add((association["name"], association["version"]))
        mixed = {**template, "packages": [association, {"name": "linux-only", "version": "1"}]}
        package_app.put(self.root, source, json.dumps({**catalog, "texts": [mixed]}).encode())

        for target in editor_windows.TARGETS:
            with self.subTest(target=target):
                self.output = self.base / f"{target} private kit.zip"
                manifest = self.package(target)
                expected = {f"{package_editor.SAMPLE_DESTINATION}/{name}" for name in package_editor.SAMPLE_FILES}
                expected.update(package_editor.WINDOWS_DOCUMENTS)
                expected.update({"rot-editor.exe", "rot-player.exe", "rot-mcp.exe", "SUPPLEMENTAL_NOTICES.txt"})
                moved = self.base / target / "déplacé editor"
                with zipfile.ZipFile(self.output) as archive:
                    self.assertEqual(set(archive.namelist()), {"rot-engine/" + name for name in expected | {"manifest.json"}})
                    archive.extractall(moved)
                root = moved / "rot-engine"
                self.assertEqual(json.loads((root / "manifest.json").read_bytes()), manifest)
                self.assertEqual(set(manifest["pe"]), {"rot-editor.exe", "rot-player.exe", "rot-mcp.exe"})
                self.assertEqual(manifest["target"], target)
                self.assertEqual(manifest["version"], "1.0.0")
                self.assertEqual(manifest["build"]["source_revision"], self.identity["source_revision"])
                self.assertEqual(manifest["build"]["cargo_lock_sha256"], self.identity["cargo_lock_sha256"])
                for row in manifest["files"]:
                    data = (root / row["path"]).read_bytes()
                    self.assertEqual((len(data), hashlib.sha256(data).hexdigest()), (row["bytes"], row["sha256"]))
                art = manifest["build"]["artifacts"]["rot-player"]
                self.assertEqual(art["features"], ["default"])
                self.assertEqual(art["executable"], f"{target}/release/rot-player.exe")
                self.assertNotIn(str(self.base), json.dumps(manifest))
                self.assertEqual([p["name"] for p in manifest["dependencies"]], [association["name"]])
                notices = (root / "SUPPLEMENTAL_NOTICES.txt").read_bytes()
                self.assertIn(template_bytes, notices)
                self.assertIn(b"SPDX MIT template", notices)
                with self.subTest(file="SUPPLEMENTAL_NOTICES.txt"):
                    entries = [json.loads(line) for line in notices.splitlines() if line.startswith(b"{")]
                    self.assertEqual(entries, [template])
                with self.subTest(file="WINDOWS-LICENSE-SOURCES.json"):
                    index = json.loads((root / "WINDOWS-LICENSE-SOURCES.json").read_bytes())
                    self.assertEqual(index, {**catalog, "texts": [template]})

    @unittest.skipUnless(LLVM, "llvm-readobj required for native PE fixture inspection")
    def test_pe_validates_architecture_import_tables_and_static_msvc_crt(self):
        pe = self.base / "test.exe"
        ucrt = "api-ms-win-crt-runtime-l1-1-0.dll"
        pe.write_bytes(pe_image("KERNEL32.dll", ucrt))
        self.assertIn(ucrt, editor_windows.pe_requirements(pe, editor_windows.GNU, LLVM)["imports"])
        with self.assertRaisesRegex(ValueError, "dynamic CRT"):
            editor_windows.pe_requirements(pe, editor_windows.MSVC, LLVM)
        for data, error in (
            (pe_image("kernel32.dll", machine=0xAA64), "AMD64"),
            (pe_image("kernel32.dll", characteristics=0x2022), "AMD64"),
            (pe_image("kernel32.dll", delayed=True), "delay-loaded"),
            (pe_image("kernel32.dll", "libgcc_s_seh-1.dll"), "Windows DLL"),
            (pe_image("kernel32.dll", "api-ms-win-core-imposter-l1-1-0.dll"), "Windows DLL"),
            (pe_image("kernel32.dll", "VCRUNTIME140.dll"), "dynamic CRT"),
            (pe_image("ntdll.dll"), "missing or unreadable"),
        ):
            with self.subTest(error=error):
                pe.write_bytes(data)
                with self.assertRaisesRegex(ValueError, error):
                    editor_windows.pe_requirements(pe, editor_windows.GNU, LLVM)

    def test_cargo_receipts_reject_stale_wrong_and_missing_executables(self):
        target = editor_windows.GNU
        with editor_windows.private_build_cache(self.target_dir) as cache:
            def receipt(**changes):
                messages = self.emit(cache, target)
                messages[0].update(changes)
                return editor_windows.cargo_artifacts(self.root, cache, target, self.programs,
                                                       "\n".join(map(json.dumps, messages)))

            for changes, error in (
                ({"fresh": True}, "newly built"),
                ({"profile": {**editor_windows.RELEASE_PROFILE, "debug_assertions": True}}, "release"),
                ({"features": ["inspection"]}, "inspection"),
                ({"features": ["other"]}, "features"),
                ({"package_id": "fake"}, "unexpected or duplicate"),
                ({"executable": str(self.base / "rot-editor.exe")}, "executable path"),
                ({"executable": None}, "all three"),
            ):
                with self.subTest(changes=changes), self.assertRaisesRegex(ValueError, error):
                    receipt(**changes)

    def test_substitution_with_same_marker_and_private_paths_fail(self):
        for variant in ("substitute", "private path", "wrong role"):
            def mutated(root, cache, target, packages, paths):
                release = cache / target / "release"
                messages = self.emit(cache, target)
                exe = release / "rot-mcp.exe"
                data = exe.read_bytes()
                if variant == "private path":
                    exe.write_bytes(data + str(root).encode("utf-16-le"))
                if variant == "wrong role":
                    exe.write_bytes(data.replace(package_editor.PROGRAM_USAGE["rot-mcp"], b""))
                receipts = editor_windows.cargo_artifacts(root, cache, target, packages, "\n".join(map(json.dumps, messages)))
                if variant == "substitute":
                    exe.write_bytes(data[:-1] + b" " + data[-1:])
                return receipts

            with self.subTest(variant=variant):
                error = {"substitute": "bytes changed", "private path": "build paths", "wrong role": "Rot program"}[variant]
                with self.assertRaisesRegex(ValueError, error):
                    self.package(build=mutated, inspect=lambda *args: {})
                self.assertFalse(self.output.exists())

    def test_zip_rejects_undeclared_stage_files_and_late_competitor(self):
        verify = package_editor.verify_stage

        def add_unlisted(stage, names):
            package_app.put(stage, "extra.dll", b"not part of the kit")
            verify(stage, names)

        with patch.object(package_editor, "verify_stage", side_effect=add_unlisted):
            with self.assertRaisesRegex(ValueError, "declared payload"):
                self.package(inspect=lambda *args: {})
        self.assertFalse(self.output.exists())
        publish = os.rename if os.name == "nt" else os.link

        def compete(temporary, output):
            output.write_bytes(b"late competitor")
            publish(temporary, output)

        with patch.object(os, publish.__name__, side_effect=compete):
            with self.assertRaisesRegex(ValueError, "overwrite"):
                self.package(inspect=lambda *args: {})
        self.assertEqual(self.output.read_bytes(), b"late competitor")
        self.assertFalse(list(self.base.glob(".rot-package-*")))

    def test_unmarked_or_linked_caches_are_never_used(self):
        cache = self.target_dir / "rot-editor-package"
        cache.mkdir(parents=True)
        package_app.put(cache, "user-file", b"pre-existing")
        with editor_windows.private_build_cache(self.target_dir) as first:
            self.assertNotEqual(first, cache)
            self.assertFalse(list(first.iterdir()))
            package_app.put(first, "marker", b"one build only")
            with editor_windows.private_build_cache(self.target_dir) as concurrent:
                self.assertNotEqual(first, concurrent)
                self.assertFalse(list(concurrent.iterdir()))
            self.assertTrue((first / "marker").is_file())
        self.assertFalse(first.exists())
        self.assertFalse(concurrent.exists())
        with self.assertRaisesRegex(ValueError, "test failure"):
            with editor_windows.private_build_cache(self.target_dir) as failed:
                package_app.put(failed, "aborted", b"partial")
                raise ValueError("test failure")
        self.assertFalse(failed.exists())
        self.assertEqual((cache / "user-file").read_bytes(), b"pre-existing")
        if os.name != "nt":
            target = self.base / "link to cache"
            target.symlink_to(self.target_dir, target_is_directory=True)
            with self.assertRaisesRegex(ValueError, "symlink"):
                with editor_windows.private_build_cache(target):
                    self.fail("used a linked cache")
            self.output.symlink_to(self.base / "missing")
            with self.assertRaisesRegex(ValueError, "overwrite"):
                self.package()
            self.assertTrue(self.output.is_symlink())

    def test_parent_reparse_point_is_rejected(self):
        parent = self.output.parent
        real_lstat = Path.lstat

        def lstat(path, *args, **kwargs):
            if path == parent:
                return SimpleNamespace(st_mode=0o40777, st_file_attributes=0x400)
            return real_lstat(path, *args, **kwargs)

        with patch.object(Path, "lstat", lstat), self.assertRaisesRegex(ValueError, "reparse point"):
            package_app.new_archive_path(self.output)

    def test_private_paths_exclude_generic_cargo_target_parent(self):
        parent = Path(self.base.anchor) / "tmp"
        cache = parent / "rot-editor-package"
        paths = editor_windows.private_paths(self.root, cache)
        self.assertFalse(editor_windows.contains_private_path(os.fsencode(parent / "ordinary-file"), paths))
        self.assertTrue(editor_windows.contains_private_path(os.fsencode(cache / "build-file"), paths))

    def test_build_command_uses_release_flags_without_cleaning_other_targets(self):
        target = editor_windows.MSVC
        with (editor_windows.private_build_cache(self.target_dir) as cache,
              patch.object(package_app, "cargo", return_value="cargo"),
              patch.object(subprocess, "run") as run,
              patch.object(subprocess, "check_output") as check_output,
              patch.dict(os.environ, {"CARGO_ENCODED_RUSTFLAGS": "-Copt-level=0",
                                        "RUSTFLAGS": "-Cdebug-assertions=yes"})):
            check_output.side_effect = lambda *_, **__: "\n".join(map(json.dumps, self.emit(cache, target)))
            paths = editor_windows.private_paths(self.root, cache)
            editor_windows.build(self.root, cache, target, self.programs, paths)
            run.assert_not_called()
            args = check_output.call_args.args[0]
            self.assertEqual(args[:6], ["cargo", "build", "--locked", "--release", "--target", target])
            self.assertEqual(set(args[index + 1] for index, arg in enumerate(args) if arg == "-p"), set(self.programs))
            env = check_output.call_args.kwargs["env"]
            self.assertEqual(env["CARGO_BUILD_BUILD_DIR"], str(cache))
            self.assertNotIn("-Copt-level=0", env["CARGO_ENCODED_RUSTFLAGS"])
            self.assertNotIn("-Cdebug-assertions=yes", env["CARGO_ENCODED_RUSTFLAGS"])
            self.assertTrue(env["CARGO_ENCODED_RUSTFLAGS"].endswith("-Ctarget-feature=+crt-static"))
            self.assertEqual(args[args.index("--target-dir") + 1], str(cache))

    @unittest.skipUnless(shutil.which("git"), "Git required for source fixture")
    def test_source_identity_checks_pin_clean_checkout_and_filtered_lock_bytes(self):
        def git(*args):
            return subprocess.check_output(["git", *args], cwd=self.root)

        git("init", "-q")
        git("config", "core.autocrlf", "true")
        lock = self.root / "Cargo.lock"
        lock.write_bytes(b"version = 4\r\n")
        filename = "source with spaces.txt" if os.name == "nt" else "source with\nspaces.txt"
        source = self.root / filename
        source.write_bytes(b"reviewed source\r\n")
        git("add", "--", "Cargo.lock", filename)
        git("-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid", "-c", "commit.gpgsign=false",
            "commit", "-q", "-m", "Fixture")
        # Other package fixtures are outside this source check's tracked scope.
        (self.root / ".git/info/exclude").write_text("/*\n!Cargo.lock\n")
        revision = git("rev-parse", "HEAD").decode().strip()
        identity = editor_windows.source_identity(self.root, revision)
        self.assertEqual(identity["cargo_lock_sha256"], hashlib.sha256(lock.read_bytes()).hexdigest())
        with self.assertRaisesRegex(ValueError, "expected source revision"):
            editor_windows.source_identity(self.root, "f" * 40)
        lock.write_bytes(b"version = 3\r\n")
        with self.assertRaisesRegex(ValueError, "clean source"):
            editor_windows.source_identity(self.root, revision)
        lock.write_bytes(b"version = 4\r\n")
        for flag in ("assume-unchanged", "skip-worktree"):
            with self.subTest(flag=flag):
                git("update-index", f"--{flag}", "--", filename)
                source.write_bytes(b"hidden edit\r\n")
                self.assertEqual(git("status", "--porcelain"), b"")
                with self.assertRaisesRegex(ValueError, "assume-unchanged or skip-worktree") as error:
                    editor_windows.source_identity(self.root, revision)
                self.assertIn(repr(filename), str(error.exception))
                git("update-index", f"--no-{flag}", "--", filename)
                source.write_bytes(b"reviewed source\r\n")
        self.assertEqual(editor_windows.source_identity(self.root, revision), identity)


if __name__ == "__main__":
    unittest.main()
