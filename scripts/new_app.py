#!/usr/bin/env python3
"""Export an editable standalone application workspace, with no checkout dependency."""

from __future__ import annotations

import argparse
import ctypes
import errno
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import tomllib

from package_app import APPS, KIT_CRATES, ROOT, app_spec, cargo, file_manifest, notices, put, read_regular

CRATES = KIT_CRATES
ROOT_FILES = ("Cargo.lock", "rust-toolchain.toml", "LICENSE-MIT", "LICENSE-APACHE", "THIRD_PARTY_NOTICES.txt")
# Compiler inputs and compatibility fixtures outside the selected crate trees.
SHARED_INPUTS = ("examples/content/scene.wgsl", "examples/content/screen-color.wgsl")
# Include both embedded fixtures and files opened when the tests run. Keep
# explicit names even for sets of related files. A checkout can contain the
# creator's own work beside the shipped samples.
TEST_INPUTS = (
    "crates/rot-assets/tests/fixtures/audio/tone.flac",
    "crates/rot-assets/tests/fixtures/audio/tone.mp3",
    "crates/rot-assets/tests/fixtures/audio/tone.ogg",
    "crates/rot-render/fixtures/sdr/tony/tony_mc_mapface.dds",
    "crates/rot-render/fixtures/sdr/tony/LICENSE-MIT",
    "crates/rot-render/fixtures/sdr/tony/README.md",
    "docs/LUA-API.md",
    "examples/arrangement.scene.json",
    "examples/content/beacon-workshop/workshop.scene.json",
    "examples/content/chase-camera/Assets/look.lua",
    "examples/content/chase-camera/cart-course.scene.json",
    "examples/content/foliage/Assets/Bayberry.obj",
    "examples/content/foliage/foxglove-ridge.scene.json",
    "examples/content/guard-patrol/guard-patrol.scene.json",
    "examples/content/material-shader/Assets/Noise.png.rotmeta",
    "examples/content/material-shader/crates.scene.json",
    "examples/content/material-shader/dissolve.wgsl",
    "examples/content/material-shader/flow.wgsl",
    "examples/content/material-shader/painted-stripes.wgsl",
    "examples/content/material-shader/rim.wgsl",
    "examples/content/material-shader/ripples.wgsl",
    "examples/content/material-shader/stripes.wgsl",
    "examples/content/material-shader/sway.wgsl",
    "examples/content/material-shader/worn-paint.wgsl",
    "examples/content/scene.json",
    "examples/content/shutter-puzzle/Assets/Shutters.vscript",
    "examples/content/shutter-puzzle/shutter-puzzle.scene.json",
    "examples/content/signal-run/signal-run.scene.json",
    "examples/content/sprites/overlap.scene.json",
    "examples/content/timeline/lift-and-door.scene.json",
    # Kenney CC0 assets; the README's credits table records their provenance.
    "examples/rot-platformer/README.md",
    "examples/rot-platformer/Assets/Kenney/Textures/colormap.png",
    "examples/rot-platformer/Assets/Kenney/cloud.glb",
    "examples/rot-platformer/Assets/Kenney/cloud.glb.rotmeta",
    "examples/rot-platformer/level-1.scene.json",
    "examples/vertex-colors/EmissiveSign.gltf",
    "examples/vertex-colors/UnlitPaint.gltf",
    "examples/vertex-colors/VertexPaint.gltf",
    "crates/rot-assets/tests/fixtures/fbx/animated_arm.fbx",
    "crates/rot-assets/tests/fixtures/fbx/animated_arm.glb",
    "crates/rot-assets/tests/fixtures/fbx/skinned_arm.glb",
    "examples/content/material-instances/Assets/Materials/Painted Metal.material.json",
    "examples/content/material-instances/Assets/Materials/Painted Metal.material.json.rotmeta",
    "examples/content/material-instances/Assets/Materials/Blue Paint.material.json",
    "examples/content/material-instances/Assets/Materials/Blue Paint.material.json.rotmeta",
    "examples/rot-platformer/Assets/Coin.prefab",
    # Game UI samples whose saves the rot-scene Game UI tests compare.
    "examples/content/button-counter/counter.scene.json",
    "examples/content/canvas-design/arrange-hud.scene.json",
    "examples/content/localization/menu.scene.json",
    "examples/content/ui-input/name-entry.scene.json",
    "examples/content/ui-layout/menu.scene.json",
    "examples/content/ui-layout/prompt.scene.json",
    "examples/content/ui-scroll/save-list.scene.json",
    "examples/content/ui-slider/slider.scene.json",
    "examples/content/ui-toggle/options.scene.json",
    # The tests compare real Blender exports and their reference meshes.
    "crates/rot-assets/tests/fixtures/fbx/README.md",
    *(f"crates/rot-assets/tests/fixtures/fbx/{name}" for name in (
        "animated_arm_z_up_cm.fbx", "skinned_arm.fbx", "skinned_arm_z_up_cm.fbx",
        "hierarchy.fbx", "hierarchy.glb", "hierarchy_z_up_cm.fbx",
        "quads_concave.fbx", "quads_concave.glb", "textured_cube.fbx", "textured_cube.glb",
    )),
    "crates/rot-render/fixtures/sdr/night-market.scene.json",
    # The right-to-left text tests' cut-down fonts and their licence.
    *(f"crates/rot-app/test-data/{name}" for name in (
        "NotoSansArabic-Subset.ttf", "NotoSansHebrew-Subset.ttf", "OFL-Noto.txt", "README.txt",
    )),
    "docs/VISUAL-SCRIPT.md",
    "docs/guide/visual-scripts.md",
    "examples/content/button-counter/Assets/Counter.vscript",
    "examples/content/visual-script/Assets/Gate.vscript",
    "examples/content/visual-script/Assets/Spinner.vscript",
    # The chase camera's input actions are stored beside the scene.
    "examples/content/chase-camera/.rot-project.json",
    # Harbor Bell's Music EQ and Master compressor are stored beside the scene.
    "examples/content/harbor-bell/.rot-project.json",
    "examples/content/harbor-bell/README.md",
    "examples/content/harbor-bell/Music/Harbor.rotsong",
    "examples/content/harbor-bell/Assets/Harbor.wav",
    "examples/content/harbor-bell/Assets/Harbor.wav.rotmeta",
    "examples/content/auto-lod/README.md",
    "examples/content/auto-lod/Assets/Rock.glb",
    "examples/content/auto-lod/Assets/Rock.glb.rotmeta",
    "examples/content/modular-kit/README.md",
    *(f"examples/content/modular-kit/Assets/Kit/{part}.obj{suffix}" for part in (
        "Arch", "Barrel", "Beam", "Bench", "Crate", "Fence", "Floor", "Lamp", "Pillar",
        "Planter", "Railing", "Roof", "Stairs", "Wall", "Wall Door", "Wall Window",
    ) for suffix in ("", ".rotmeta")),
    "examples/content/navigation/Assets/patrol.lua",
    "examples/content/particle-collision/Assets/floor-hits.lua",
    "examples/content/terrain/Assets/Hills.terrain",
    "examples/rot-platformer/Assets/runner.glb",
    "examples/rot-platformer/Assets/runner.glb.rotmeta",
    "examples/rot-platformer/level-1.scene.play-check.json",
    "examples/rot-platformer/level-2.scene.json",
    "examples/rot-platformer/level-3.scene.json",
    "examples/rot-yard/gallery.scene.json",
    # Runtime lookups and the scene serialization comparisons use these saves.
    "examples/content/auto-lod/auto-lod.scene.json",
    "examples/content/belt-crossing/loading-bay.scene.json",
    "examples/content/bridge-delivery/loading-docks.scene.json",
    "examples/content/button-counter/tally.scene.json",
    "examples/content/graded-look/graded.scene.json",
    "examples/content/graded-look/turn.scene.json",
    "examples/content/harbor-bell/harbor-bell.scene.json",
    "examples/content/modular-kit/kit.scene.json",
    "examples/content/navigation/patrol.scene.json",
    "examples/content/navigation/sliding-gate.scene.json",
    "examples/content/navigation/slow-ground.scene.json",
    "examples/content/particle-collision/fountain.scene.json",
    "examples/content/platformer-2d/platformer.scene.json",
    "examples/content/runner-wave/run-and-wave.scene.json",
    "examples/content/terrain/hills.scene.json",
    "examples/content/visual-script/gate-and-fan.scene.json",
)
VENDOR_FILES = ("Cargo.toml", "Cargo.toml.orig", "build.rs", "README.md", "LICENSE.MIT", "LICENSE.APACHE", "ROT-PATCH.md")
# Rot's patched egui-winit: rot-app calls its Rot-only input/cursor API, so the
# registry crate a fresh lock would pick does not compile.
EGUI_WINIT_FILES = ("Cargo.toml", "README.md", "LICENSE-MIT", "LICENSE-APACHE", "ROT-PATCH.md")
PATCHES = {"wgpu-hal": "third_party/wgpu-hal", "egui-winit": "third_party/egui-winit"}
INCLUDE = re.compile(r'(?:\binclude_(?:str|bytes)!\(\s*|#\[path\s*=\s*)"([^"]+)"')
PACKAGING_FILES = ("scripts/package_app.py", "scripts/dependency_notices.py")
MLUA_FILES = ("Cargo.toml", "Cargo.toml.orig", "README.md", "README.upstream", "FAQ.upstream", "CHANGELOG.upstream", "LICENSE", "ROT-PATCH.md", "ROT-local.patch", ".cargo_vcs_info.json", "rustfmt.toml", "tarpaulin.toml", "typos.toml", "codecov.yml", ".gitignore")


def copy_tree(root: Path, relative: str, stage: Path, extensions: set[str]) -> None:
    base = root / relative
    if base.is_symlink() or not base.is_dir():
        raise ValueError(f"missing/unsafe source directory: {relative}")
    for path in sorted(base.rglob("*")):
        if path.is_symlink():
            raise ValueError(f"symlink is not allowed in source tree: {path.relative_to(root)}")
        if path.is_file() and path.suffix in extensions and not any(
            part.startswith(".") or part in {"target", "node_modules", "__pycache__"}
            for part in path.relative_to(base).parts
        ):
            name = path.relative_to(root).as_posix()
            put(stage, name, read_regular(root, name))


def unresolved_includes(tree: Path) -> list[str]:
    """Compile-time file references in the tree's Rust sources that do not resolve inside it."""
    tree = tree.resolve()
    missing = []
    for source in sorted(tree.rglob("*.rs")):
        for match in INCLUDE.finditer(source.read_text(encoding="utf-8", errors="replace")):
            target = (source.parent / match.group(1)).resolve()
            if not target.is_relative_to(tree) or not target.is_file():
                missing.append(f"{source.relative_to(tree).as_posix()} -> {match.group(1)}")
    return missing


def publish_tree(stage: Path, output: Path) -> None:
    # Linux renameat2(RENAME_NOREPLACE): atomically expose the whole tree and never
    # replace any existing file, directory or dangling symlink, including races.
    libc = ctypes.CDLL(None, use_errno=True)
    rename = getattr(libc, "renameat2", None)
    if rename is None:
        raise ValueError("atomic source export requires Linux renameat2")
    rename.argtypes = [ctypes.c_int, ctypes.c_char_p, ctypes.c_int, ctypes.c_char_p, ctypes.c_uint]
    rename.restype = ctypes.c_int
    if rename(-100, os.fsencode(stage), -100, os.fsencode(output), 1) != 0:
        number = ctypes.get_errno()
        if number == errno.EEXIST:
            raise ValueError(f"refusing to overwrite {output}")
        raise OSError(number, os.strerror(number), str(output))


def export(root: Path, output: Path, normalize_lock: bool = True, app: str = "motion-lab") -> dict:
    spec = app_spec(app)
    output = output.absolute()
    output = output.parent.resolve(strict=True) / output.name
    if output.exists() or output.is_symlink():
        raise ValueError(f"refusing to overwrite {output}")
    # The checkout's ignored build directory is allowed so checks can stage a
    # kit beside their other temporary files; the source tree itself is not.
    if output.is_relative_to(root.resolve()) and not output.is_relative_to(root.resolve() / "target"):
        raise ValueError("export destination must be outside the checkout")
    notices(root, [])  # Validate supplemental source text hashes before publishing.
    with tempfile.TemporaryDirectory(prefix=".rot-source-", dir=output.parent) as temporary:
        stage = Path(temporary) / "payload"
        stage.mkdir()
        workspace = tomllib.loads(read_regular(root, "Cargo.toml").decode())
        members = ["crates/" + name for name in spec.crates] + [spec.sample]
        excluded = list(PATCHES.values()) + (["third_party/mlua"] if app == "motion-lab" else [])
        package = workspace["workspace"]["package"]
        # Deliberately synthesize only the inherited fields needed by this kit.
        lines = ["[workspace]", "members = " + json.dumps(members), 'resolver = "2"',
                 'exclude = ' + json.dumps(excluded), "", "[workspace.package]"]
        lines += [f"{key} = {json.dumps(package[key])}" for key in
                  ("version", "edition", "publish", "license", "repository")]
        lines += ["", "[workspace.lints.rust]", 'unsafe_code = "forbid"', "", "[patch.crates-io]"]
        lines += [f"{name} = {{ path = {json.dumps(path)} }}" for name, path in PATCHES.items()] + [""]
        put(stage, "Cargo.toml", "\n".join(lines).encode())
        for name in ROOT_FILES:
            put(stage, name, read_regular(root, name))
        for name in PACKAGING_FILES:
            put(stage, name, read_regular(root, name))
        put(stage, spec.binary_readme, read_regular(root, spec.binary_readme))
        for name in spec.crates:
            relative = "crates/" + name
            put(stage, relative + "/Cargo.toml", read_regular(root, relative + "/Cargo.toml"))
            copy_tree(root, relative + "/src", stage, {".rs", ".wgsl"})
            if name == "rot-render":
                for asset in ("rot-mushroom-128.png", "area-light-table.bin"):
                    asset = relative + "/assets/" + asset
                    put(stage, asset, read_regular(root, asset))
            if (root / relative / "templates").is_dir():
                copy_tree(root, relative + "/templates", stage, {".lua"})
            if (root / relative / "tests").is_dir():
                copy_tree(root, relative + "/tests", stage, {".rs", ".json", ".obj", ".wgsl"})
        sample = spec.sample
        put(stage, sample + "/Cargo.toml", read_regular(root, sample + "/Cargo.toml"))
        copy_tree(root, sample + "/src", stage, {".rs", ".wgsl"})
        if (root / sample / "tests").is_dir():
            copy_tree(root, sample + "/tests", stage, {".rs", ".json", ".obj", ".wgsl"})
        for name in SHARED_INPUTS + TEST_INPUTS:
            put(stage, name, read_regular(root, name))
        for name in spec.resources:
            relative = sample + "/resources/" + name
            put(stage, relative, read_regular(root, relative))
        for name in VENDOR_FILES:
            relative = "third_party/wgpu-hal/" + name
            put(stage, relative, read_regular(root, relative))
        copy_tree(root, "third_party/wgpu-hal/src", stage, {".rs", ".wgsl", ".h", ".mm", ".frag", ".vert"})
        copy_tree(root, "third_party/wgpu-hal/examples", stage, {".rs", ".wgsl", ".html"})
        for name in EGUI_WINIT_FILES:
            relative = "third_party/egui-winit/" + name
            put(stage, relative, read_regular(root, relative))
        copy_tree(root, "third_party/egui-winit/src", stage, {".rs"})
        if app == "motion-lab":
            for name in MLUA_FILES:
                relative = "third_party/mlua/" + name
                put(stage, relative, read_regular(root, relative))
            for directory in ("src", "docs", "tests", "examples", "benches"):
                copy_tree(root, "third_party/mlua/" + directory, stage,
                          {".rs", ".md", ".lua", ".luau", ".stderr", ".toml", ".json"})
        # Preserve the checked-in license supplements and provenance, not local cache paths.
        put(stage, "packaging/license-sources.json", read_regular(root, "packaging/license-sources.json"))
        sources = json.loads(read_regular(root, "packaging/license-sources.json"))
        for text in sources["texts"]:
            relative = "packaging/" + text["path"]
            put(stage, relative, read_regular(root, relative))
        put(stage, "README.md", read_regular(root, spec.source_readme))
        missing = unresolved_includes(stage)
        if missing:
            raise ValueError("exported sources reference files outside the kit: " + "; ".join(missing))
        if normalize_lock:
            # Remove irrelevant workspace-only lock entries without updating any
            # existing selected versions; offline means this exports cached deps.
            subprocess.run([cargo(), "metadata", "--offline", "--format-version", "1"],
                           cwd=stage, check=True, stdout=subprocess.DEVNULL)
        manifest = {"schema": 1, "kind": "editable-source-template", "application": spec.package, "files": file_manifest(stage)}
        put(stage, "source-manifest.json", (json.dumps(manifest, indent=2) + "\n").encode())
        publish_tree(stage, output)
    return manifest


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--app", choices=APPS, default="motion-lab", help="owned example to export (default motion-lab)")
    parser.add_argument("destination", type=Path, help="new directory outside the checkout")
    args = parser.parse_args()
    try:
        manifest = export(ROOT, args.destination, app=args.app)
    except (OSError, ValueError, subprocess.CalledProcessError) as exc:
        print(f"new app: {exc}", file=sys.stderr)
        return 2
    print(f"created {args.destination}: {len(manifest['files'])} source files")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
