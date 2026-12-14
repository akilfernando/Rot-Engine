#!/usr/bin/env python3
"""Create an atomic, relocatable Linux development archive of an owned example."""

from __future__ import annotations

import argparse
from dataclasses import dataclass
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import stat
import subprocess
import sys
import tarfile
import tempfile

import dependency_notices

ROOT = Path(__file__).resolve().parent.parent
TARGET = "x86_64-unknown-linux-gnu"
APP = "rot-motion-lab"
# Resource additions require deliberate review, never a recursive project copy.
RESOURCES = ("generic.scene.json",)


@dataclass(frozen=True)
class AppSpec:
    package: str
    sample: str
    crates: tuple[str, ...]
    resources: tuple[str, ...]
    source_readme: str
    binary_readme: str


KIT_CRATES = ("rot-app", "rot-assets", "rot-scene", "rot-render", "rot-support")
APPS = {
    "motion-lab": AppSpec(APP, "examples/motion-lab",
                          KIT_CRATES + ("rot-behavior",),
                          RESOURCES,
                          "packaging/MOTION-SOURCE-README.md", "packaging/MOTION-BINARY-README.txt"),
}


def app_spec(name: str) -> AppSpec:
    try:
        return APPS[name]
    except KeyError as exc:
        raise ValueError(f"unknown application {name!r}; choose {', '.join(APPS)}") from exc


def read_regular(root: Path, relative: str) -> bytes:
    relative_path = Path(relative)
    if relative_path.anchor or ".." in relative_path.parts:
        raise ValueError(f"unsafe payload path: {relative}")
    reject_link(root)
    cursor = root
    for part in relative_path.parts:
        cursor = cursor / part
        info = reject_link(cursor)
    if not relative_path.parts or not stat.S_ISREG(info.st_mode):
        raise ValueError(f"not a regular payload file: {relative}")
    return cursor.read_bytes()


def reject_link(path: Path) -> os.stat_result:
    info = path.lstat()
    if stat.S_ISLNK(info.st_mode) or (
        getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT
    ):
        raise ValueError(f"symlink or reparse point is not allowed: {path}")
    return info


def reject_link_ancestors(path: Path) -> None:
    for parent in reversed((path, *path.parents)):
        try:
            reject_link(parent)
        except FileNotFoundError:
            # The output or a build directory can be new.
            continue


def put(stage: Path, relative: str, data: bytes, executable: bool = False) -> None:
    path = stage / relative
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data)
    path.chmod(0o755 if executable else 0o644)


def cargo() -> str:
    found = shutil.which("cargo") or str(Path.home() / ".cargo/bin/cargo")
    if not Path(found).is_file():
        raise ValueError("cargo not found")
    return found


def metadata(root: Path, application: str | tuple[str, ...] = APP,
             target: str = TARGET, *, offline: bool = True) -> dict:
    mode = ["--offline"] if offline else []
    result = json.loads(subprocess.check_output(
        [cargo(), "metadata", "--locked", *mode, "--color", "never", "--format-version", "1",
         "--filter-platform", target], cwd=root, encoding="utf-8"))
    # Workspace metadata unifies features with unrelated editor/viewer members.
    # Cargo tree's selected package view avoids shipping those as app dependencies.
    applications = (application,) if isinstance(application, str) else application
    selected = [arg for name in applications for arg in ("-p", name)]
    tree = subprocess.check_output([cargo(), "tree", "--locked", *mode, "--color", "never", *selected,
                                    "--target", target, "--edges", "normal,build",
                                    "--prefix", "none", "--format", "{p}"], cwd=root, encoding="utf-8")
    result["selected_packages"] = {tuple(match) for match in
                                   re.findall(r"^([A-Za-z0-9_-]+) v([^\s]+)", tree, re.MULTILINE)}
    return result


def active_packages(meta: dict, application: str = APP) -> list[dict]:
    packages = {p["id"]: p for p in meta["packages"]}
    if "selected_packages" in meta:
        return sorted((p for p in packages.values() if (p["name"], p["version"]) in meta["selected_packages"]),
                      key=lambda p: (p["name"], p["version"]))
    roots = [p["id"] for p in meta["packages"] if p["name"] == application]
    if len(roots) != 1:
        raise ValueError(f"expected exactly one {application} package")
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    seen: set[str] = set()
    pending = roots[:]
    while pending:
        current = pending.pop()
        if current in seen:
            continue
        seen.add(current)
        for dep in nodes[current]["deps"]:
            if any(k["kind"] != "dev" for k in dep["dep_kinds"]):
                pending.append(dep["pkg"])
    return sorted((packages[k] for k in seen), key=lambda p: (p["name"], p["version"]))


def supplemental_catalogs(root: Path, *, windows: bool, selected: set[tuple[str, str]] | None = None):
    """Keep the archive index and its readable notices on the same selection."""
    manifests = ["packaging/license-sources.json"]
    if windows:
        manifests.append("packaging/windows-license-sources.json")
    for manifest in manifests:
        catalog = json.loads(read_regular(root, manifest))
        texts = []
        for item in catalog["texts"]:
            data = read_regular(root / "packaging", item["path"])
            if hashlib.sha256(data).hexdigest() != item["sha256"] or not data.strip():
                raise ValueError(f"supplemental license checksum mismatch: {item['path']}")
            # Check every source, even when this target omits the dependency.
            # Entries without packages credit components outside Cargo.
            if selected is not None and item["packages"]:
                matches = [p for p in item["packages"] if (p["name"], p["version"]) in selected]
                if not matches:
                    continue
                item = {**item, "packages": matches}
            texts.append((item, data))
        catalog["texts"] = [item for item, _ in texts]
        yield manifest, catalog, texts


def supplemental_texts(root: Path, *, windows: bool = False):
    for _, _, texts in supplemental_catalogs(root, windows=windows):
        yield from texts


def notices(root: Path, packages: list[dict], *, windows: bool = False) -> tuple[bytes, list[dict], dict[str, bytes]]:
    active = {(p["name"], p["version"]) for p in packages}
    covered: set[tuple[str, str]] = set()
    indexes = {}
    parts = ["SUPPLEMENTAL UPSTREAM LICENSE AND NOTICE TEXTS\n\n"]
    for manifest, catalog, texts in supplemental_catalogs(root, windows=windows, selected=active):
        indexes[manifest] = (json.dumps(catalog, indent=2, ensure_ascii=False) + "\n").encode()
        for item, data in texts:
            if "component" not in item:
                covered.update((p["name"], p["version"]) for p in item["packages"])
            parts += [json.dumps(item, sort_keys=True) + "\n\n", data.decode("utf-8"), "\n\n"]
    inventory = []
    missing = []
    workspace = set(KIT_CRATES) | {"rot-behavior"} | {spec.package for spec in APPS.values()}
    for package in packages:
        if package["name"] in workspace and not package.get("source"):
            continue
        texts, missing_primary = dependency_notices.package_texts(package)
        if missing_primary and (package["name"], package["version"]) not in covered:
            missing.append(f"{package['name']} {package['version']}")
        # Include actual active source texts, even when full-workspace inventory is stale.
        for relative, data in texts:
            parts += [f"{package['name']} {package['version']}: {relative}\n\n", data.decode("utf-8"), "\n\n"]
        inventory.append({k: package.get(k) for k in ("name", "version", "license", "repository")})
    if missing:
        raise ValueError("active dependencies lack readable notices: " + ", ".join(missing))
    return "".join(parts).encode(), inventory, indexes


def elf_requirements(binary: Path, *, include_glibc_tags: bool = False) -> dict:
    def readelf(flag: str) -> str:
        return subprocess.check_output(["readelf", flag, str(binary)], text=True,
                                       env={**os.environ, "LC_ALL": "C"})

    header = readelf("-h")
    if "ELF64" not in header or "X86-64" not in header:
        raise ValueError("only Linux x86_64 ELF binaries are packaged")
    dynamic = readelf("-d")
    if re.search(r"\((?:RPATH|RUNPATH)\)", dynamic):
        raise ValueError("binary RPATH/RUNPATH needs explicit distribution review")
    program = readelf("-l")
    versions = readelf("--version-info")
    interpreter = re.search(r"Requesting program interpreter: ([^\]]+)", program)
    glibc_tag = r"\bGLIBC_[A-Za-z0-9_.]+" if include_glibc_tags else r"\bGLIBC_[0-9.]+"
    return {"needed": sorted(set(re.findall(r"Shared library: \[([^\]]+)\]", dynamic))),
            "interpreter": interpreter.group(1) if interpreter else None,
            "glibc_symbols": sorted(set(re.findall(glibc_tag, versions)))}


def file_manifest(stage: Path) -> list[dict]:
    return [{"path": p.relative_to(stage).as_posix(), "bytes": p.stat().st_size,
             "sha256": hashlib.sha256(p.read_bytes()).hexdigest()}
            for p in sorted(stage.rglob("*")) if p.is_file()]


def new_archive_path(output: Path) -> Path:
    output = output.absolute()
    reject_link_ancestors(output.parent)
    try:
        output.lstat()
    except FileNotFoundError:
        return output
    raise ValueError(f"refusing to overwrite {output}")


def publish_file(temporary: Path, output: Path) -> None:
    new_archive_path(output)
    try:
        if os.name == "nt":
            # Windows rename fails when the destination exists and works on FAT.
            temporary.rename(output)
        else:
            os.link(temporary, output)
    except FileExistsError as exc:
        raise ValueError(f"refusing to overwrite {output}") from exc


def publish_archive(stage: Path, output: Path, application: str = APP) -> None:
    output = new_archive_path(output)
    with tempfile.TemporaryDirectory(prefix=".rot-package-", dir=output.parent) as temp:
        temporary = Path(temp) / "package.tar.gz"
        with temporary.open("wb") as stream:
            with tarfile.open(fileobj=stream, mode="w:gz", format=tarfile.PAX_FORMAT) as archive:
                for path in sorted(stage.rglob("*")):
                    if not path.is_file() or path.is_symlink():
                        continue
                    info = archive.gettarinfo(str(path), arcname=application + "/" + path.relative_to(stage).as_posix())
                    info.uid = info.gid = info.mtime = 0
                    info.uname = info.gname = ""
                    with path.open("rb") as payload:
                        archive.addfile(info, payload)
            stream.flush()
            os.fsync(stream.fileno())
        publish_file(temporary, output)


def package(root: Path, binary: Path, output: Path, app: str = "motion-lab") -> dict:
    spec = app_spec(app)
    if platform.system() != "Linux" or platform.machine() != "x86_64":
        raise ValueError("development packaging is currently Linux x86_64 only")
    if not os.access(binary, os.X_OK) or binary.is_symlink():
        raise ValueError("binary must be a regular executable, not a symlink")
    binary_data = read_regular(binary.parent, binary.name)
    if any(prefix in binary_data for prefix in (os.fsencode(root.resolve()), os.fsencode(Path.home()))):
        raise ValueError("binary contains checkout/home paths; rebuild release with --remap-path-prefix and no debuginfo")
    requirements = elf_requirements(binary)
    active = active_packages(metadata(root, spec.package), spec.package)
    license_text, dependencies, indexes = notices(root, active)
    with tempfile.TemporaryDirectory(prefix="rot-payload-") as temporary:
        stage = Path(temporary)
        put(stage, spec.package, binary_data, executable=True)
        for name in spec.resources:
            put(stage, "resources/" + name, read_regular(root / spec.sample / "resources", name))
        for name in ("LICENSE-MIT", "LICENSE-APACHE", "THIRD_PARTY_NOTICES.txt"):
            put(stage, name, read_regular(root, name))
        put(stage, "SUPPLEMENTAL_NOTICES.txt", license_text)
        put(stage, "LICENSE-SOURCES.json", indexes["packaging/license-sources.json"])
        put(stage, "README.txt", read_regular(root, spec.binary_readme))
        manifest = {"schema": 1, "application": spec.package, "target": TARGET,
                    "kind": "development-package", "elf": requirements,
                    "dependencies": dependencies, "files": file_manifest(stage)}
        put(stage, "manifest.json", (json.dumps(manifest, indent=2) + "\n").encode())
        publish_archive(stage, output, spec.package)
    return manifest


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--app", choices=APPS, default="motion-lab", help="owned example to package (default motion-lab)")
    parser.add_argument("--binary", type=Path, help="built executable; defaults to the selected app release path")
    parser.add_argument("--output", type=Path, required=True, help="new .tar.gz path; never overwritten")
    args = parser.parse_args()
    try:
        spec = app_spec(args.app)
        manifest = package(ROOT, args.binary or ROOT / "target/release" / spec.package, args.output, args.app)
    except (OSError, ValueError, subprocess.CalledProcessError) as exc:
        print(f"package app: {exc}", file=sys.stderr)
        return 2
    print(f"created {args.output}: {len(manifest['files'])} payload files; {len(manifest['dependencies'])} external dependency versions")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
