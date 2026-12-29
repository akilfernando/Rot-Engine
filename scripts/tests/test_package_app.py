"""Distribution boundary tests: portable payloads, isolation and failure atomicity."""

import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
import tomllib
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import new_app
import package_app


class DistributionTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.base = Path(self.temporary.name)
        self.root = self.base / "checkout"
        self.root.mkdir()
        put = lambda name, text: package_app.put(self.root, name, text.encode())
        put("Cargo.toml", '[workspace]\nmembers = []\n[workspace.package]\nversion = "0.1.0"\nedition = "2021"\npublish = false\nlicense = "MIT OR Apache-2.0"\nrepository = "https://example.invalid/source"\n')
        for name in new_app.ROOT_FILES:
            put(name, "fixture\n")
        for name in new_app.PACKAGING_FILES:
            put(name, "fixture package tooling\n")
        for name in package_app.app_spec("motion-lab").crates:
            put(f"crates/{name}/Cargo.toml", f'[package]\nname = "{name}"\nversion.workspace = true\n')
            put(f"crates/{name}/src/lib.rs", "pub fn run() {}\n")
        put("crates/rot-behavior/templates/follower.lua", "return {}\n")
        put("crates/rot-render/assets/rot-mushroom-128.png", "icon fixture\n")
        put("crates/rot-render/assets/area-light-table.bin", "table fixture\n")
        put("crates/rot-scene/tests/fixtures/legacy-v1.scene.json", "{}\n")
        put("examples/motion-lab/Cargo.toml", '[package]\nname = "rot-motion-lab"\nversion.workspace = true\n[dependencies]\nrot-app = {path = "../../crates/rot-app"}\n')
        put("examples/motion-lab/src/main.rs", "fn main() {}\n")
        for name in new_app.SHARED_INPUTS:
            put(name, "// shared shader fixture\n")
        put("examples/motion-lab/resources/generic.scene.json", "{}\n")
        for name in new_app.VENDOR_FILES:
            put("third_party/wgpu-hal/" + name, "fixture\n")
        put("third_party/wgpu-hal/src/lib.rs", "pub fn patched() {}\n")
        put("third_party/wgpu-hal/src/gles/shaders/clear.frag", "void main() {}\n")
        put("third_party/wgpu-hal/examples/a.rs", "fn main() {}\n")
        for name in new_app.EGUI_WINIT_FILES:
            put("third_party/egui-winit/" + name, "fixture\n")
        put("third_party/egui-winit/src/rot_input.rs", "pub fn rot_modifier_events() {}\n")
        for name in new_app.TEST_INPUTS:
            put(name, "test input fixture\n")
        for name in new_app.MLUA_FILES:
            if name != "Cargo.lock":
                put("third_party/mlua/" + name, "pinned upstream fixture\n")
        for directory in ("src", "docs", "tests", "examples", "benches"):
            put(f"third_party/mlua/{directory}/fixture.rs", "// pinned fixture\n")
        put("packaging/MOTION-SOURCE-README.md", "Motion source\n")
        put("packaging/MOTION-BINARY-README.txt", "Motion binary\n")
        put("packaging/licenses/example.txt", "readable license\n")
        put("packaging/license-sources.json", json.dumps({"texts": [{"path": "licenses/example.txt", "sha256": hashlib.sha256(b"readable license\n").hexdigest(), "source": "https://example.invalid/license", "packages": []}]}))
        self.app = {"id": "motion-lab", "name": package_app.APP, "version": "0.1.0", "source": None}
        self.meta = {"packages": [self.app], "resolve": {"nodes": [{"id": "motion-lab", "deps": []}]}}

    def test_source_allowlist_relocation_and_no_overwrite(self):
        """A new creator tree carries relative engine paths, never local private/cache files."""
        for relative in (".env", "crates/rot-app/src/credentials.env", "crates/rot-app/src/target/leaked.rs",
                         "examples/motion-lab/resources/private.json", "crates/rot-editor/src/lib.rs",
                         "crates/rot-support/private.env", "examples/content/private.wgsl"):
            package_app.put(self.root, relative, b"SECRET")
        destination = self.base / "my-app"
        manifest = new_app.export(self.root, destination, normalize_lock=False)
        moved = self.base / "relocated-app"
        destination.rename(moved)
        cargo = tomllib.loads((moved / "Cargo.toml").read_text())
        self.assertEqual(len(cargo["workspace"]["members"]), 7)
        self.assertIn("crates/rot-behavior", cargo["workspace"]["members"])
        self.assertIn("crates/rot-support", cargo["workspace"]["members"])
        self.assertIn("third_party/mlua", cargo["workspace"]["exclude"])
        self.assertTrue((moved / cargo["patch"]["crates-io"]["wgpu-hal"]["path"] / "src/lib.rs").is_file())
        # rot-app calls Rot-only egui-winit API; the kit must patch it like the checkout does.
        self.assertTrue((moved / cargo["patch"]["crates-io"]["egui-winit"]["path"] / "src/rot_input.rs").is_file())
        self.assertIn("third_party/egui-winit", cargo["workspace"]["exclude"])
        for name in new_app.TEST_INPUTS:
            self.assertTrue((moved / name).is_file(), name)
        self.assertTrue((moved / "third_party/wgpu-hal/src/gles/shaders/clear.frag").is_file())
        self.assertTrue((moved / "third_party/mlua/ROT-PATCH.md").is_file())
        self.assertFalse((moved / "third_party/mlua/Cargo.lock").exists())
        sample = moved / "examples/motion-lab"
        path = tomllib.loads((sample / "Cargo.toml").read_text())["dependencies"]["rot-app"]["path"]
        self.assertTrue((sample / path / "src/lib.rs").is_file())
        self.assertEqual((moved / "crates/rot-render/assets/rot-mushroom-128.png").read_bytes(), b"icon fixture\n")
        self.assertTrue((moved / "crates/rot-scene/tests/fixtures/legacy-v1.scene.json").is_file())
        self.assertTrue((moved / "crates/rot-behavior/templates/follower.lua").is_file())
        for name in new_app.PACKAGING_FILES:
            self.assertTrue((moved / name).is_file())
        for file in manifest["files"]:
            data = (moved / file["path"]).read_bytes()
            self.assertNotIn(b"SECRET", data)
            self.assertNotIn(str(self.root).encode(), data)
        with self.assertRaisesRegex(ValueError, "overwrite"):
            new_app.export(self.root, moved, normalize_lock=False)
        linked = self.base / "points-into-checkout"
        linked.symlink_to(self.root, target_is_directory=True)
        with self.assertRaisesRegex(ValueError, "outside the checkout"):
            new_app.export(self.root, linked / "wrong-location", normalize_lock=False)

    def test_real_source_exports_preserve_shared_compiler_and_test_inputs(self):
        """Real motion-lab export retains out-of-crate inputs after relocation."""
        root = Path(__file__).resolve().parents[2]
        required = (
            "crates/rot-support/src/strict_json.rs", "examples/content/scene.wgsl",
            "examples/content/screen-color.wgsl",
            "crates/rot-scene/tests/fixtures/legacy-v1.scene.json",
            "crates/rot-scene/src/assembly_prototype.rs",
            # Default tests open these at run time, after Cargo has finished.
            "examples/content/button-counter/tally.scene.json",
            "examples/content/chase-camera/.rot-project.json",
            "examples/content/harbor-bell/.rot-project.json",
            "examples/content/harbor-bell/Music/Harbor.rotsong",
            "examples/content/harbor-bell/Assets/Harbor.wav",
            "examples/content/modular-kit/Assets/Kit/Wall Door.obj.rotmeta",
            "examples/content/terrain/Assets/Hills.terrain",
            "examples/content/visual-script/gate-and-fan.scene.json",
            "examples/rot-platformer/Assets/runner.glb",
            "examples/rot-yard/gallery.scene.json",
            "crates/rot-assets/tests/fixtures/fbx/textured_cube.fbx",
            "crates/rot-render/fixtures/sdr/night-market.scene.json",
            "docs/VISUAL-SCRIPT.md",
        )
        destination = self.base / "motion-lab"
        manifest = new_app.export(root, destination, normalize_lock=False, app="motion-lab")
        moved = self.base / "motion-lab-relocated"
        destination.rename(moved)
        files = {entry["path"]: entry for entry in manifest["files"]}
        self.assertFalse(set(required) - files.keys())
        for name in required:
            original = (root / name).read_bytes()
            self.assertEqual((moved / name).read_bytes(), original)
            self.assertEqual(files[name]["sha256"], hashlib.sha256(original).hexdigest())
            self.assertEqual(files[name]["bytes"], len(original))

    def test_runtime_samples_exclude_neighbors_and_fail_closed_on_missing_or_linked_inputs(self):
        sample = "examples/content/modular-kit/Assets/Kit/"
        extra = sample + "Private.obj"
        package_app.put(self.root, extra, b"unlisted model")
        kit = self.base / "kit"
        new_app.export(self.root, kit, normalize_lock=False)
        self.assertFalse((kit / extra).exists())
        required = self.root / sample / "Wall Door.obj"
        self.assertTrue(required.is_file())
        required.unlink()
        output = self.base / "another-kit"
        with self.assertRaises(FileNotFoundError):
            new_app.export(self.root, output, normalize_lock=False)
        self.assertFalse(output.exists())
        required.symlink_to(self.root / extra)
        with self.assertRaisesRegex(ValueError, "symlink"):
            new_app.export(self.root, output, normalize_lock=False)
        self.assertFalse(output.exists())
        self.assertFalse(list(self.base.glob(".rot-source-*")))

    def test_include_outside_the_kit_refuses_export(self):
        """A compile-time include the allowlist does not carry fails the export before publication."""
        package_app.put(self.root, "crates/rot-scene/src/lib.rs",
                        b'const A: &[u8] = include_bytes!(\n    "../../../examples/unlisted.bin"\n);\n')
        package_app.put(self.root, "examples/unlisted.bin", b"fixture")
        destination = self.base / "my-app"
        with self.assertRaisesRegex(ValueError, r"crates/rot-scene/src/lib.rs -> \.\./\.\./\.\./examples/unlisted.bin"):
            new_app.export(self.root, destination, normalize_lock=False)
        self.assertFalse(destination.exists())

    @unittest.skipUnless(shutil.which("cargo"), "cargo required")
    def test_real_normalized_export_resolves_every_path_inside_the_kit(self):
        """The shipped lock-normalized kit resolves patched crates and fixtures inside itself after relocation."""
        root = Path(__file__).resolve().parents[2]
        checkout = tomllib.loads((root / "Cargo.toml").read_text())
        self.assertEqual(set(new_app.PATCHES), set(checkout["patch"]["crates-io"]))
        # Make sure the registry cache holds the checkout's locked packages, so the
        # export's offline normalization below cannot fail for a cold cache.
        subprocess.run([package_app.cargo(), "metadata", "--locked", "--format-version", "1"],
                       cwd=root, check=True, stdout=subprocess.DEVNULL)
        scratch = root / "target/tmp"
        scratch.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(prefix="new-app-test-", dir=scratch) as temporary:
            base = Path(temporary)
            new_app.export(root, base / "exported")
            kit = base / "relocated"
            (base / "exported").rename(kit)
            self.assertEqual(new_app.unresolved_includes(kit), [])
            meta = json.loads(subprocess.check_output(
                [package_app.cargo(), "metadata", "--offline", "--locked", "--format-version", "1"],
                cwd=kit, text=True))
            local = {p["name"]: Path(p["manifest_path"]) for p in meta["packages"] if p["source"] is None}
            for path in local.values():
                self.assertTrue(path.is_relative_to(kit.resolve()), path)
            self.assertEqual(local["egui-winit"], kit.resolve() / "third_party/egui-winit/Cargo.toml")
            self.assertEqual(local["wgpu-hal"], kit.resolve() / "third_party/wgpu-hal/Cargo.toml")
            lock = tomllib.loads((kit / "Cargo.lock").read_text())
            locked = [p for p in lock["package"] if p["name"] == "egui-winit"]
            self.assertEqual(len(locked), 1)
            self.assertNotIn("source", locked[0])

    def test_export_missing_file_and_symlink_fail_without_partial_destination(self):
        """Incomplete or symlinked sources cannot escape or expose a partial source project."""
        destination = self.base / "my-app"
        resource = self.root / "examples/motion-lab/resources/generic.scene.json"
        resource.unlink()
        with self.assertRaises(OSError):
            new_app.export(self.root, destination, normalize_lock=False)
        self.assertFalse(destination.exists())
        resource.symlink_to(self.root / "LICENSE-MIT")
        with self.assertRaisesRegex(ValueError, "symlink"):
            new_app.export(self.root, destination, normalize_lock=False)
        self.assertFalse(destination.exists())
        self.assertFalse(list(self.base.glob(".rot-source-*")))

    @unittest.skipUnless(sys.platform == "linux" and shutil.which("readelf"), "Linux ELF tooling required")
    def test_real_elf_archive_relocation_safe_members_and_no_overwrite(self):
        """Archive extraction preserves a real executable, safe relative names and payload checksums."""
        binary = Path(shutil.which("true")).resolve()
        output = self.base / "motion.tar.gz"
        with patch.object(package_app, "metadata", return_value=self.meta):
            manifest = package_app.package(self.root, binary, output)
        original = output.read_bytes()
        with tarfile.open(output) as archive:
            for member in archive.getmembers():
                self.assertTrue(member.isfile())
                self.assertFalse(Path(member.name).is_absolute())
                self.assertNotIn("..", Path(member.name).parts)
            archive.extractall(self.base / "relocated", filter="data")
        payload = self.base / "relocated/rot-motion-lab"
        for file in manifest["files"]:
            self.assertEqual(hashlib.sha256((payload / file["path"]).read_bytes()).hexdigest(), file["sha256"])
        subprocess.run([str(payload / "rot-motion-lab")], cwd=self.base, check=True)
        with patch.object(package_app, "metadata", return_value=self.meta):
            with self.assertRaisesRegex(ValueError, "overwrite"):
                package_app.package(self.root, binary, output)
        self.assertEqual(output.read_bytes(), original)

    def test_missing_notices_or_corrupted_supplements_are_blocking(self):
        """Declared SPDX metadata cannot silently replace readable redistribution notices."""
        depdir = self.base / "dependency"
        depdir.mkdir()
        missing = {"name": "external", "version": "1", "license": "MIT", "source": "registry", "manifest_path": str(depdir / "Cargo.toml")}
        with self.assertRaisesRegex(ValueError, "lack readable notices: external 1"):
            package_app.notices(self.root, [missing])
        source = self.root / "packaging/license-sources.json"
        catalog = json.loads(source.read_bytes())
        item = catalog["texts"][0]
        item["packages"] = [{"name": "external", "version": "1"}]
        item["component"] = "Bundled asset"
        source.write_text(json.dumps(catalog))
        with self.assertRaisesRegex(ValueError, "lack readable notices: external 1"):
            package_app.notices(self.root, [missing])
        (self.root / "packaging/licenses/example.txt").write_text("modified")
        with self.assertRaisesRegex(ValueError, "checksum mismatch"):
            package_app.notices(self.root, [])
        with self.assertRaisesRegex(ValueError, "checksum mismatch"):
            new_app.export(self.root, self.base / "corrupt-source", normalize_lock=False)
        self.assertFalse((self.base / "corrupt-source").exists())

    def test_normal_build_closure_excludes_dev_only_dependencies(self):
        """Notice selection follows production/build edges, with dev-only crates excluded."""
        def dependency(package, kind):
            return {"pkg": package, "dep_kinds": [{"kind": kind}]}
        meta = {"packages": [self.app] + [{"id": n, "name": n, "version": "1"} for n in ("normal", "build", "dev")],
                "resolve": {"nodes": [{"id": "motion-lab", "deps": [dependency("normal", None), dependency("build", "build"), dependency("dev", "dev")]}] +
                            [{"id": n, "deps": []} for n in ("normal", "build", "dev")]}}
        self.assertEqual([p["name"] for p in package_app.active_packages(meta)], ["build", "normal", "rot-motion-lab"])


if __name__ == "__main__":
    unittest.main()
