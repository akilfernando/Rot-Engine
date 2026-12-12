#!/usr/bin/env python3
"""Package a matched Linux x86-64 release editor, player and MCP adapter."""

from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import platform
import re
import subprocess
import sys
import tempfile

import package_app


ARCHIVE_ROOT = "rot-engine"
# The shipped CLI usage strings distinguish the programs without running them.
PROGRAM_USAGE = {
    "rot-editor": b"Usage: rot-editor\n",
    "rot-player": b"Usage: rot-player [OPTIONS]",
    "rot-mcp": b"usage: rot-mcp [",
}
BINARIES = tuple(PROGRAM_USAGE)
LOADER = "/lib64/ld-linux-x86-64.so.2"
GLIBC_BASELINE = "2.39"
SYSTEM_LIBRARIES = {
    "ld-linux-x86-64.so.2", "libc.so.6", "libm.so.6", "libgcc_s.so.1",
    "libasound.so.2", "libudev.so.1",
}
SAMPLE_SOURCE = "examples/content/button-counter"
SAMPLE_DESTINATION = "examples/button-counter"
SAMPLE_FILES = (
    ".rot-project.json",
    "README.md",
    "counter.scene.json",
    "tally.scene.json",
    "Assets/Counter.vscript",
    "Assets/Counter.vscript.rotmeta",
    "Assets/Tally.vscript",
    "Assets/Tally.vscript.rotmeta",
    "Assets/Marker.lua",
    "Assets/Marker.lua.rotmeta",
)
DOCUMENTS = {
    "README.txt": "packaging/EDITOR-BINARY-README.txt",
    "LICENSE-MIT": "LICENSE-MIT",
    "LICENSE-APACHE": "LICENSE-APACHE",
    "THIRD_PARTY_NOTICES.txt": "THIRD_PARTY_NOTICES.txt",
    "LICENSE-SOURCES.json": "packaging/license-sources.json",
}


def check_elf(binary: Path) -> dict:
    requirements = package_app.elf_requirements(
        binary, include_glibc_tags=True
    )
    interpreter = requirements["interpreter"]
    if interpreter != LOADER:
        raise ValueError(f"expected interpreter {LOADER}, got {interpreter}")
    needed = set(requirements["needed"])
    if unexpected := needed - SYSTEM_LIBRARIES:
        names = ", ".join(sorted(unexpected))
        raise ValueError(f"unexpected shared libraries: {names}")
    if "libc.so.6" not in needed or not requirements["glibc_symbols"]:
        raise ValueError("missing dynamically versioned glibc dependency")
    baseline = tuple(map(int, GLIBC_BASELINE.split(".")))
    for symbol in requirements["glibc_symbols"]:
        # glibc 2.36 introduced packed relative relocations under this tag.
        if symbol == "GLIBC_ABI_DT_RELR":
            continue
        if not re.fullmatch(r"GLIBC_\d+(?:\.\d+)+", symbol):
            raise ValueError(f"unsupported glibc version tag {symbol}")
        version = tuple(map(int, symbol.removeprefix("GLIBC_").split(".")))
        if version > baseline:
            raise ValueError(
                f"requires {symbol} above the glibc {GLIBC_BASELINE} baseline"
            )
    return requirements


def selected_external_packages(root: Path) -> list[dict]:
    meta = package_app.metadata(root, BINARIES)
    active = package_app.active_packages(meta)
    selected = {(p["name"], p["version"]) for p in active}
    if selected != meta["selected_packages"] or len(active) != len(selected):
        raise ValueError("selected package versions must match locked sources")
    members = set(meta["workspace_members"])
    built_members = {p["name"] for p in active if p["id"] in members}
    if not set(BINARIES).issubset(built_members):
        raise ValueError("build selection must include all three Rot packages")
    return [p for p in active if p["id"] not in members]


def stage_binaries(root: Path, release_dir: Path, stage: Path) -> dict:
    if any(path.is_symlink() for path in (release_dir, *release_dir.parents)):
        raise ValueError(f"symlink in release directory: {release_dir}")
    private_dirs = [root, release_dir, Path.home()]
    for key in ("CARGO_HOME", "RUSTUP_HOME"):
        if directory := os.environ.get(key):
            private_dirs.append(Path(directory))
    resolved_dirs = {path.resolve() for path in private_dirs} - {Path("/")}
    prefixes = {os.fsencode(path) for path in resolved_dirs}
    elf = {}
    for name in BINARIES:
        try:
            data = package_app.read_regular(release_dir, name)
            if not os.access(release_dir / name, os.X_OK):
                raise ValueError("binary must be executable")
            if any(prefix in data for prefix in prefixes):
                raise ValueError(
                    "binary contains build paths; remap and strip debug info"
                )
            if PROGRAM_USAGE[name] not in data:
                raise ValueError("binary lacks the expected Rot program usage")
            package_app.put(stage, name, data, executable=True)
            elf[name] = check_elf(stage / name)
        except (OSError, ValueError, subprocess.CalledProcessError) as exc:
            raise ValueError(f"{name}: {exc}") from exc
    return elf


def package(root: Path, release_dir: Path, output: Path) -> dict:
    if platform.system() != "Linux" or platform.machine() != "x86_64":
        raise ValueError("editor packaging requires Linux x86-64")
    with tempfile.TemporaryDirectory(prefix="rot-editor-") as temporary:
        stage = Path(temporary)
        elf = stage_binaries(root, release_dir.absolute(), stage)
        for name in SAMPLE_FILES:
            data = package_app.read_regular(root, f"{SAMPLE_SOURCE}/{name}")
            package_app.put(stage, f"{SAMPLE_DESTINATION}/{name}", data)
        for name, source in DOCUMENTS.items():
            data = package_app.read_regular(root, source)
            package_app.put(stage, name, data)
        active = selected_external_packages(root)
        license_text, dependencies = package_app.notices(root, active)
        package_app.put(stage, "SUPPLEMENTAL_NOTICES.txt", license_text)
        manifest = {
            "schema": 1,
            "application": "rot-editor",
            "target": package_app.TARGET,
            "kind": "private-editor-candidate",
            "glibc_baseline": GLIBC_BASELINE,
            "elf": elf,
            "dependencies": dependencies,
            "files": package_app.file_manifest(stage),
        }
        data = (json.dumps(manifest, indent=2) + "\n").encode()
        package_app.put(stage, "manifest.json", data)
        package_app.publish_archive(stage, output, ARCHIVE_ROOT)
    return manifest


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--release-dir", type=Path, required=True,
        help="directory containing all three release executables",
    )
    parser.add_argument(
        "--output", type=Path, required=True, help="new .tar.gz path"
    )
    args = parser.parse_args()
    try:
        manifest = package(package_app.ROOT, args.release_dir, args.output)
    except (OSError, ValueError, subprocess.CalledProcessError) as exc:
        print(f"package editor: {exc}", file=sys.stderr)
        return 2
    print(
        f"created {args.output}: {len(manifest['files'])} payload files; "
        f"{len(manifest['dependencies'])} external dependency versions"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
