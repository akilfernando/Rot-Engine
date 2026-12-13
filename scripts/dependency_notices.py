#!/usr/bin/env python3
"""Generate a locked Cargo dependency inventory and bundled source notices."""

from __future__ import annotations

import argparse
import difflib
import json
import re
from pathlib import Path
import shutil
import subprocess
import sys


ROOT = Path(__file__).resolve().parent.parent
INVENTORY = ROOT / "docs" / "DEPENDENCIES.md"
NOTICES = ROOT / "THIRD_PARTY_NOTICES.txt"


def cargo_metadata() -> dict:
    cargo = shutil.which("cargo")
    if not cargo and Path.home().joinpath(".cargo/bin/cargo").is_file():
        cargo = str(Path.home() / ".cargo/bin/cargo")
    if not cargo:
        raise RuntimeError("cargo was not found on PATH or ~/.cargo/bin")
    result = subprocess.run(
        [cargo, "metadata", "--locked", "--all-features", "--format-version", "1"],
        cwd=ROOT,
        check=True,
        capture_output=True,
        text=True,
    )
    return json.loads(result.stdout)


def external_packages(metadata: dict) -> list[dict]:
    members = set(metadata["workspace_members"])
    packages = []
    for original in metadata["packages"]:
        if original["id"] in members:
            continue
        package = dict(original)
        if not package.get("source"):
            try:
                relative = Path(package["manifest_path"]).resolve().parent.relative_to(ROOT.resolve())
            except ValueError as exc:
                raise RuntimeError(f"external path dependency {package['name']} must be inside the repository to publish its source/notices") from exc
            package["source"] = "vendored:" + relative.as_posix()
        packages.append(package)
    return sorted(packages, key=lambda p: (p["name"].casefold(), p["name"], p["version"], p["source"]))


def license_named(path: Path) -> bool:
    name = path.name.casefold()
    return path.suffix.casefold() != ".rs" and (
        name.startswith(("license", "licence", "copying", "notice"))
        or name.startswith(("ofl", "ufl"))
        or name in {"copyright", "patents", "unlicense", "attribution.md"}
        or (path.parent.name.casefold() == "licenses" and path.suffix == ".txt")
    )


# The pinned packages also carry separate credits in font files, protocol data
# and source headers. Preserve the upstream bytes and label each association.
FONT_NOTICES = {"fonts/Hack-Regular.txt", "fonts/egui-icons.txt",
                "fonts/emoji-icon-font-mit-license.txt"}
SOURCE_HEADERS = {
    "winit": {"src/keyboard.rs": (3, 70)},
    "cursor-icon": {"src/lib.rs": (34, 101)},
    "futures-channel": {"src/mpsc/queue.rs": (1, 26)},
    "harfrust": {"src/hb/unicode_emoji_table.rs": (1, 19)},
    "unicode-general-category": {"src/tables.rs": (1, 7)},
    "read-fonts": {"data/glyphlist.txt": (1, 37)},
    "parry3d-f64": {
        "src/transformation/vhacd/vhacd.rs": (5, 17),
        "src/transformation/voxelization/voxel_set.rs": (5, 17),
        "src/transformation/voxelization/voxelized_volume.rs": (5, 17),
    },
    "libm": {
        "src/math/cbrt.rs": (1, 5),
        "src/math/exp.rs": (1, 10), "src/math/k_tanf.rs": (1, 10),
        "src/math/log.rs": (1, 11), "src/math/log1p.rs": (1, 11),
        "src/math/exp2.rs": (3, 25), "src/math/exp2f.rs": (3, 25),
    },
}


def package_texts(package: dict) -> tuple[list[tuple[str, bytes]], list[str]]:
    manifest = Path(package["manifest_path"])
    base = manifest.parent
    found: dict[str, Path] = {}
    headers = SOURCE_HEADERS.get(package["name"], {})
    extras = FONT_NOTICES if package["name"] == "epaint_default_fonts" else set()
    selected = headers.keys() | extras
    wayland = package["name"].startswith("wayland-")
    declared = package.get("license_file")
    declared_relative = None
    if declared:
        license_path = (base / declared).resolve()
        try:
            license_path.relative_to(base.resolve())
        except ValueError:
            license_path = None
        if license_path and license_path.is_file():
            declared_relative = license_path.relative_to(base.resolve()).as_posix()
            found[declared_relative] = license_path

    if base.is_dir():
        for path in base.rglob("*"):
            rel = path.relative_to(base)
            relative = rel.as_posix()
            protocol = wayland and path.suffix == ".xml"
            if not (license_named(path) or protocol or relative in selected):
                continue
            if {"target", ".git"}.intersection(rel.parts) or not path.is_file():
                continue
            resolved = path.resolve()
            if resolved.is_relative_to(base.resolve()):
                found.setdefault(relative, resolved)

    texts: list[tuple[str, bytes]] = []
    primary = False
    for relative, path in sorted(found.items()):
        try:
            data = path.read_bytes()
            data.decode("utf-8")
        except (OSError, UnicodeDecodeError):
            continue
        if relative in headers:
            start, end = headers[relative]
            lines = data.splitlines(keepends=True)
            if len(lines) < end:
                raise ValueError(f"truncated notice in {package['name']}: {relative}")
            data = b"".join(lines[start - 1:end])
            relative += f" (lines {start}-{end})"
        elif wayland and path.suffix == ".xml":
            # The scanner generates Rust bindings from this upstream description.
            # Retain the protocol-specific copyright block, not the XML payload.
            data = b"\n".join(re.findall(rb"<copyright>(.*?)</copyright>", data, re.DOTALL))
            relative += " (copyright)"
        elif data.strip():
            root_license = "/" not in relative and relative.casefold().startswith(
                ("license", "licence", "copying", "unlicense", "ofl", "ufl"))
            if root_license or relative.startswith("LICENSES/") or relative == declared_relative:
                primary = True
        if data.strip():
            texts.append((relative, data))
    # A credit for part of a dependency cannot stand in for the package license.
    missing = []
    if not primary:
        missing.append(f"{package['name']} {package['version']}")
    return texts, missing


def outputs(metadata: dict) -> tuple[str, str, dict]:
    packages = external_packages(metadata)
    missing: list[str] = []
    content_groups: dict[bytes, list[tuple[str, str, str]]] = {}
    for package in packages:
        texts, package_missing = package_texts(package)
        for relative, data in texts:
            content_groups.setdefault(data, []).append((package["name"], package["version"], relative))
        missing.extend(package_missing)
    # Fonts committed to the repository and embedded in a binary (Inter and
    # JetBrains Mono in the editor) carry their license beside the font file.
    bundled = sorted(ROOT.glob("crates/*/assets/fonts/OFL-*.txt"))
    for path in bundled:
        relative = path.relative_to(ROOT).as_posix()
        content_groups.setdefault(path.read_bytes(), []).append(("bundled font", "(repository)", relative))

    lines = [
        "# Third-party dependency inventory",
        "",
        "Generated from `cargo metadata --locked --all-features --format-version 1` by `scripts/dependency_notices.py`.",
        "This inventory covers every external package in the locked workspace resolution, including optional and target-specific packages; it is not a list of what one particular binary includes.",
        "Cargo's declared SPDX license expression is metadata supplied by each package. Its presence is not an independent license review or certification.",
        "Project source licensing does not change the licenses of dependencies.",
        "",
        f"External locked package versions: **{len(packages)}**. Packages with no discovered package-level license text: **{len(missing)}**.",
        "",
        "| Package | Version | Cargo source | Declared license expression | Upstream repository |",
        "| --- | --- | --- | --- | --- |",
    ]
    for p in packages:
        vals = [p["name"], p["version"], p.get("source") or "", p.get("license") or "(not declared)", p.get("repository") or "(not declared)"]
        vals = [v.replace("|", "\\|").replace("\n", " ") for v in vals]
        repo = f"[{vals[4]}]({vals[4]})" if p.get("repository") else vals[4]
        lines.append(f"| {vals[0]} | {vals[1]} | `{vals[2]}` | `{vals[3]}` | {repo} |")
    lines.extend(["", "## Source text coverage", "", "Readable UTF-8 license, notice, copying, or font-license files found in package source trees are reproduced in [`THIRD_PARTY_NOTICES.txt`](../THIRD_PARTY_NOTICES.txt). Selected source headers and Wayland protocol credits are also included. Identical texts are bundled once, with all package/path associations listed. Binary and non-UTF-8 candidates are omitted.", ""])
    font_packages = [p for p in packages if p["name"] == "epaint_default_fonts"]
    if font_packages:
        font = font_packages[0]
        lines.extend(["## Notable declared license expressions", "", f"`{font['name']} {font['version']}` declares `{font.get('license')}`. The bundle includes the OFL and Ubuntu licenses, the Hack credits and the emoji icon license and subset description. This records package metadata and source files, not a determination of which terms apply to a particular distribution or font use.", ""])
    if bundled:
        lines.extend(["## Bundled fonts", "", "These font files are committed to the repository and embedded in the binaries that use them. Each is licensed under the SIL Open Font License 1.1; the license text sits beside the font and is reproduced in the notices bundle.", ""])
        lines.extend(f"- `{path.relative_to(ROOT).as_posix()}`" for path in bundled)
        lines.append("")
    if missing:
        lines.append("The following packages lack a readable package-level license file in their Cargo source. The [common](../packaging/license-sources.json) and [Windows](../packaging/windows-license-sources.json) manifests supply additional texts for distribution. Use `python3 scripts/game_notices.py --check` to check the player inventory.")
        lines.append("")
        lines.extend(f"- `{item}`" for item in missing)
    else:
        lines.append("A readable matching source text was found for every package.")
    lines.extend(["", "Regenerate after dependency or lockfile changes with `python3 scripts/dependency_notices.py`. Use `--check` to verify committed output without changing files. The generator runs locked Cargo metadata by default; `--metadata PATH` accepts a saved Cargo metadata JSON document for offline/reproducible regeneration.", ""])

    notice_lines = [
        "THIRD-PARTY LICENSE AND NOTICE TEXTS",
        "",
        "Original UTF-8 text files from resolved external Cargo packages. Contents are preserved byte-for-byte within each section; only section headers are added. Identical contents appear once, with all known package and relative-path associations listed.",
        "",
        "Declared Cargo license expressions are recorded separately in docs/DEPENDENCIES.md and are not a substitute for reviewing these texts and applicable obligations.",
        "",
    ]
    stats = {"packages": len(packages), "missing": missing, "text_groups": len(content_groups), "associations": sum(len(set(v)) for v in content_groups.values())}
    return "\n".join(lines), notice_text(notice_lines, content_groups), stats


def notice_text(notice_lines: list[str], content_groups: dict[bytes, list[tuple[str, str, str]]]) -> str:
    notice_parts = ["\n".join(notice_lines)]
    for content in sorted(content_groups, key=lambda b: (min(content_groups[b]), b)):
        associations = sorted(set(content_groups[content]))
        section = ["=" * 78, "Associated package source files:"]
        for name, version, relative in associations:
            label = f"{name} {version}" if version else name
            section.append(f"  {label}: {relative}")
        section.extend(["=" * 78, ""])
        notice_parts.append("\n".join(section) + "\n")
        notice_parts.append(content.decode("utf-8"))
        if not content.endswith(b"\n"):
            notice_parts.append("\n")
        notice_parts.append("\n")
    return "".join(notice_parts)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--metadata", type=Path, help="read saved Cargo metadata JSON instead of invoking Cargo")
    parser.add_argument("--check", action="store_true", help="fail if generated files differ; do not write")
    args = parser.parse_args()
    try:
        metadata = json.loads(args.metadata.read_text(encoding="utf-8")) if args.metadata else cargo_metadata()
        inventory, notices, stats = outputs(metadata)
    except (OSError, ValueError, RuntimeError, subprocess.CalledProcessError) as exc:
        print(f"dependency notices: {exc}", file=sys.stderr)
        return 2

    expected = {INVENTORY: inventory, NOTICES: notices}
    mismatches = []
    for path, text in expected.items():
        if args.check:
            current = path.read_bytes().decode("utf-8") if path.exists() else ""
            if current != text:
                mismatches.append((path, current, text))
        else:
            path.write_text(text, encoding="utf-8", newline="\n")
    if mismatches:
        for path, current, expected_text in mismatches:
            print(f"--- {path.relative_to(ROOT)} (current)\n+++ {path.relative_to(ROOT)} (generated)")
            sys.stdout.writelines(difflib.unified_diff(current.splitlines(True), expected_text.splitlines(True)))
        return 1
    print(f"dependency notices: {stats['packages']} package versions; {stats['text_groups']} unique texts / {stats['associations']} package-path associations; {len(stats['missing'])} without package-level license files")
    if stats["missing"]:
        print("missing: " + ", ".join(stats["missing"]))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
