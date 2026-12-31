#!/usr/bin/env python3
"""Package the private Rot Engine editor, player and MCP adapter for x64 desktops.

On Windows, run in a trusted clean checkout with the pinned Rust toolchain,
MSVC and LLVM's llvm-readobj on PATH. Use a new archive path. In PowerShell

    python scripts/package_editor.py --target x86_64-pc-windows-msvc --source-revision (git rev-parse HEAD) --output ../rot-engine-windows-x64.zip

This builds all three programs from source. The manifest records their hashes
and the checkout revision. Verify the archive digest separately before sharing
a private trial. The Windows editor ZIP workflow exercises the extracted kit
on a hosted runner with software graphics. It never uploads the ZIP.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import stat
import subprocess
import sys
import tempfile
import tomllib
import zipfile

import editor_windows
import package_app


ARCHIVE_ROOT = "rot-engine"
# The shipped CLI usage strings distinguish the programs without running them.
PROGRAM_USAGE = {
    "rot-editor": b"Usage: rot-editor\n",
    "rot-player": b"Usage: rot-player [OPTIONS]",
    "rot-mcp": b"usage: rot-mcp [",
}
BINARIES = tuple(PROGRAM_USAGE)
INSPECTION_MARKERS = (b"EGUI_INSPECTION_APP_ID", b"egui_inspection plugin attached")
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
    "Tests/counter.lua",
)
DOCUMENTS = {
    "README.txt": "packaging/EDITOR-BINARY-README.txt",
    "LICENSE-MIT": "LICENSE-MIT",
    "LICENSE-APACHE": "LICENSE-APACHE",
    "THIRD_PARTY_NOTICES.txt": "THIRD_PARTY_NOTICES.txt",
    "LICENSE-SOURCES.json": "packaging/license-sources.json",
}
WINDOWS_DOCUMENTS = {
    **DOCUMENTS,
    "README.txt": "packaging/EDITOR-WINDOWS-README.txt",
    "WINDOWS-LICENSE-SOURCES.json": "packaging/windows-license-sources.json",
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


def selected_packages(meta: dict) -> tuple[dict, list[dict]]:
    active = package_app.active_packages(meta)
    selected = {(p["name"], p["version"]) for p in active}
    if selected != meta["selected_packages"] or len(active) != len(selected):
        raise ValueError("selected package versions must match locked sources")
    members = set(meta["workspace_members"])
    built_members = {p["name"]: p for p in active if p["id"] in members and p["name"] in BINARIES}
    if built_members.keys() != set(BINARIES):
        raise ValueError("build selection must include all three Rot packages")
    return built_members, [p for p in active if p["id"] not in members]


def stage_binaries(root: Path, release_dir: Path, stage: Path, *,
                   target: str = package_app.TARGET, tool: str | None = None,
                   receipts: dict | None = None, paths: dict | None = None) -> dict:
    package_app.reject_link_ancestors(release_dir)
    windows = target in editor_windows.TARGETS
    if windows and (receipts is None or tool is None or paths is None):
        raise ValueError("Windows binaries require verified Cargo build artifacts")
    if not windows:
        private_dirs = [root, release_dir, Path.home()]
        for key in ("CARGO_HOME", "RUSTUP_HOME"):
            if directory := os.environ.get(key):
                private_dirs.append(Path(directory))
        linux_prefixes = {os.fsencode(path.resolve()) for path in private_dirs} - {b"/"}
    requirements = {}
    for name in BINARIES:
        filename = name + (".exe" if windows else "")
        try:
            data = package_app.read_regular(release_dir, filename)
            if windows:
                receipt = receipts[name]
                if len(data) != receipt["bytes"] or hashlib.sha256(data).hexdigest() != receipt["sha256"]:
                    raise ValueError("executable bytes changed after the Cargo build")
            elif not os.access(release_dir / filename, os.X_OK):
                raise ValueError("binary must be executable")
            private_path = (editor_windows.contains_private_path(data, paths) if windows
                            else any(prefix in data for prefix in linux_prefixes))
            if private_path:
                raise ValueError(
                    "binary contains build paths; remap and strip debug info"
                )
            if PROGRAM_USAGE[name] not in data:
                raise ValueError("binary lacks the expected Rot program usage")
            if any(marker in data for marker in INSPECTION_MARKERS):
                raise ValueError("binary contains developer inspection support")
            package_app.put(stage, filename, data, executable=True)
            if windows:
                requirements[filename] = editor_windows.pe_requirements(stage / filename, target, tool)
            else:
                requirements[filename] = check_elf(stage / filename)
        except (OSError, ValueError, subprocess.CalledProcessError) as exc:
            raise ValueError(f"{filename}: {exc}") from exc
    return requirements


def publish_zip(stage: Path, output: Path, manifest: dict, manifest_bytes: bytes) -> None:
    files = {entry["path"]: entry for entry in manifest["files"]}
    files["manifest.json"] = {"bytes": len(manifest_bytes), "sha256": hashlib.sha256(manifest_bytes).hexdigest()}
    output = package_app.new_archive_path(output)
    with tempfile.TemporaryDirectory(prefix=".rot-package-", dir=output.parent) as temp:
        temporary = Path(temp) / "package.zip"
        with temporary.open("w+b") as stream:
            with zipfile.ZipFile(stream, "w", compression=zipfile.ZIP_DEFLATED) as archive:
                for name in sorted(files):
                    archive.write(stage / name, f"{ARCHIVE_ROOT}/{name}")
            stream.flush()
            os.fsync(stream.fileno())
            with zipfile.ZipFile(stream) as archive:
                members = archive.namelist()
                if len(members) != len(files) or set(members) != {f"{ARCHIVE_ROOT}/{name}" for name in files}:
                    raise ValueError("unexpected or missing Windows archive members")
                for name, entry in files.items():
                    member = archive.getinfo(f"{ARCHIVE_ROOT}/{name}")
                    with archive.open(member) as extracted:
                        digest = hashlib.file_digest(extracted, "sha256").hexdigest()
                    if member.file_size != entry["bytes"] or digest != entry["sha256"]:
                        raise ValueError(f"Windows archive member does not match its manifest: {name}")
        package_app.publish_file(temporary, output)


def verify_stage(stage: Path, names: set[str]) -> None:
    directories = {parent for name in names for parent in (stage / name).parents if parent.is_relative_to(stage)}
    actual = set()
    for path in stage.rglob("*"):
        mode = package_app.reject_link(path).st_mode
        if stat.S_ISDIR(mode) and path in directories:
            continue
        if not stat.S_ISREG(mode):
            raise ValueError(f"unexpected archive input: {path.relative_to(stage)}")
        actual.add(path.relative_to(stage).as_posix())
    if actual != names:
        raise ValueError("archive inputs differ from the declared payload")


def package(root: Path, release_dir: Path | None, output: Path, *,
            target: str = package_app.TARGET, source_revision: str | None = None,
            llvm_readobj: str | None = None) -> dict:
    windows = target in editor_windows.TARGETS
    if not windows and target != package_app.TARGET:
        raise ValueError(f"unsupported editor package target {target}")
    if platform.machine().lower() not in ("amd64", "x86_64"):
        raise ValueError("editor packaging requires an x64 host")
    if not windows and platform.system() != "Linux":
        raise ValueError("editor packaging requires Linux x86-64")
    if windows and (release_dir is not None or not output.name.endswith(".zip")):
        raise ValueError("Windows packaging builds its release binaries and requires a new .zip output")
    if not windows and (release_dir is None or source_revision or llvm_readobj):
        raise ValueError("Linux packaging requires --release-dir; Windows build options require a Windows target")
    output = package_app.new_archive_path(output)
    root = root.absolute()
    package_app.reject_link_ancestors(root)
    if windows:
        tool = editor_windows.pe_tool(llvm_readobj)
        identity = editor_windows.source_identity(root, source_revision)
    documents = WINDOWS_DOCUMENTS if windows else DOCUMENTS
    version = tomllib.loads(package_app.read_regular(root, "Cargo.toml").decode("utf-8"))["workspace"]["package"]["version"]
    with tempfile.TemporaryDirectory(prefix="rot-editor-") as temporary:
        stage = Path(temporary)
        payload = set(documents) | {"SUPPLEMENTAL_NOTICES.txt"}
        for name in SAMPLE_FILES:
            data = package_app.read_regular(root, f"{SAMPLE_SOURCE}/{name}")
            destination = f"{SAMPLE_DESTINATION}/{name}"
            package_app.put(stage, destination, data)
            payload.add(destination)
        if windows:
            meta = package_app.metadata(root, BINARIES, target, offline=False)
        else:
            meta = package_app.metadata(root, BINARIES)
        packages, active = selected_packages(meta)
        license_text, dependencies, indexes = package_app.notices(root, active, windows=windows)
        for name, source in documents.items():
            data = indexes[source] if source in indexes else package_app.read_regular(root, source)
            package_app.put(stage, name, data)
        package_app.put(stage, "SUPPLEMENTAL_NOTICES.txt", license_text)
        manifest = {
            "schema": 1,
            "application": "rot-editor",
            "version": version,
            "target": target,
            "kind": "private-editor-candidate",
            "dependencies": dependencies,
        }
        if windows:
            with editor_windows.private_build_cache(Path(meta["target_directory"])) as cache:
                paths = editor_windows.private_paths(root, cache)
                artifacts = editor_windows.build(root, cache, target, packages, paths)
                manifest["pe"] = stage_binaries(root, cache / target / "release", stage, target=target,
                                                tool=tool, receipts=artifacts, paths=paths)
            if identity != editor_windows.source_identity(root, identity["source_revision"]):
                raise ValueError("source revision or lock changed during the release build")
            manifest["build"] = {**identity, "target": target, "profile": "release", "artifacts": artifacts}
            payload.update(name + ".exe" for name in BINARIES)
        else:
            manifest["glibc_baseline"] = GLIBC_BASELINE
            manifest["elf"] = stage_binaries(root, release_dir.absolute(), stage)
            payload.update(BINARIES)
        verify_stage(stage, payload)
        manifest["files"] = package_app.file_manifest(stage)
        if windows:
            files = {entry["path"]: entry for entry in manifest["files"]}
            for name, artifact in artifacts.items():
                entry = files[name + ".exe"]
                if (entry["bytes"], entry["sha256"]) != (artifact["bytes"], artifact["sha256"]):
                    raise ValueError(f"{name}: staged bytes do not match the Cargo artifact")
        data = (json.dumps(manifest, indent=2) + "\n").encode()
        package_app.put(stage, "manifest.json", data)
        if windows:
            publish_zip(stage, output, manifest, data)
        else:
            package_app.publish_archive(stage, output, ARCHIVE_ROOT)
    return manifest


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target", choices=(package_app.TARGET, *editor_windows.TARGETS), default=package_app.TARGET)
    parser.add_argument(
        "--release-dir", type=Path,
        help="Linux directory containing all three release executables",
    )
    parser.add_argument(
        "--output", "--out", type=Path, required=True, help="new .tar.gz (Linux) or .zip (Windows) path"
    )
    parser.add_argument("--source-revision", help="require this exact Git HEAD for the Windows source build")
    parser.add_argument("--llvm-readobj", help="path to llvm-readobj for Windows PE inspection")
    args = parser.parse_args()
    try:
        manifest = package(package_app.ROOT, args.release_dir, args.output, target=args.target,
                           source_revision=args.source_revision, llvm_readobj=args.llvm_readobj)
    except (OSError, ValueError, subprocess.CalledProcessError, zipfile.BadZipFile) as exc:
        print(f"package editor: {exc}", file=sys.stderr)
        return 2
    print(
        f"created {args.output}: {len(manifest['files'])} payload files; "
        f"{len(manifest['dependencies'])} external dependency versions"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
