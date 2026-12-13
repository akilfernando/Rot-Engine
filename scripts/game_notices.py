#!/usr/bin/env python3
"""Generate the player notices embedded by the editor for offline game exports."""
from __future__ import annotations

import argparse
from pathlib import Path
import re
import subprocess
import sys

import dependency_notices
import package_app

ROOT = Path(__file__).resolve().parent.parent
OUTPUT = ROOT / "packaging/GAME-NOTICES.txt"
TARGETS = ("x86_64-unknown-linux-gnu", "x86_64-pc-windows-gnu", "x86_64-pc-windows-msvc")
BUILDS = (("-p", "rot-player"), ("-p", "rot-player", "-p", "rot-editor", "-p", "rot-mcp"),
          ("--workspace",), ("--workspace", "--all-features"))


def player_tree(tree: str) -> set[tuple[str, str]]:
    """Include features unified by other programs, while excluding their own subtrees."""
    active = set()
    player = False
    for line in tree.splitlines():
        if not line.strip():
            continue
        match = re.match(r"^(\d+)>([\w-]+) v(\S+)", line)
        if not match:
            raise ValueError(f"unrecognized Cargo tree entry: {line}")
        depth, name, version = match.groups()
        if depth == "0":
            player = name == "rot-player"
        if player:
            active.add((name, version))
    if len(active) < 2:
        raise ValueError("expected rot-player and its dependencies in Cargo tree")
    return active


def selected_sources(metadata: dict, active: set[tuple[str, str]]) -> list[dict]:
    def selected(p):
        return (p["name"], p["version"]) in active

    matches = [(p["name"], p["version"]) for p in metadata["packages"] if selected(p)]
    if set(matches) != active or len(matches) != len(active):
        raise ValueError("player dependency missing from metadata or has ambiguous sources")
    return [p for p in dependency_notices.external_packages(metadata) if selected(p)]


def player_packages() -> list[dict]:
    metadata = dependency_notices.cargo_metadata()
    active = set()
    for target in TARGETS:
        for build in BUILDS:
            tree = subprocess.check_output(
                [package_app.cargo(), "tree", "--locked", "--offline", "--target", target,
                 "--no-dedupe", "--prefix", "depth", "--format", ">{p}", "--edges", "normal,build",
                 *build], cwd=ROOT, text=True,
            )
            active.update(player_tree(tree))
    return selected_sources(metadata, active)


def render(packages: list[dict], supplements) -> bytes:
    selected = {(p["name"], p["version"]) for p in packages}
    covered = set()
    groups: dict[bytes, list[tuple[str, str, str]]] = {}
    inventory = []
    for item, data in supplements:
        targets = {(p["name"], p["version"]) for p in item["packages"]} & selected
        if item["packages"] and not targets:
            continue
        if "component" not in item:
            covered.update(targets)
        notes = [item["path"], item["source"], f"SHA-256 {item['sha256']}"]
        notes += [item[k] for k in ("manifest", "component", "note", "notes") if k in item]
        names = ", ".join(f"{name} {version}" for name, version in sorted(targets))
        groups.setdefault(data, []).append((names or "Rot Engine", "", "\n    ".join(notes)))
    for package in packages:
        key = (package["name"], package["version"])
        files, missing_primary = dependency_notices.package_texts(package)
        if missing_primary and key not in covered:
            raise ValueError(f"no readable notices for {key[0]} {key[1]}")
        inventory.append(f"  {key[0]} {key[1]}  ({package.get('license') or 'see source'})")
        for relative, data in files:
            groups.setdefault(data, []).append((*key, relative))
    header = [
        "Rot Engine game player | Third-party notices", "",
        "The two Rot Engine licenses are in LICENSE-MIT and LICENSE-APACHE.",
        "These notices cover the locked player dependency inventory for Linux x86-64",
        "and Windows x64, including shared build features and inspection builds.",
        "Some components may be unused on this platform. Game content is separate.",
        "Cargo license expressions are listed as declared by each package.", "",
        "Dependencies", *sorted(inventory), "",
    ]
    return dependency_notices.notice_text(header, groups).encode("utf-8")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="verify committed bytes without writing")
    args = parser.parse_args()
    try:
        packages = player_packages()
        sources = package_app.supplemental_texts(ROOT, windows=True)
        expected = render(packages, sources)
        if args.check:
            if expected != OUTPUT.read_bytes():
                raise ValueError("stale packaging/GAME-NOTICES.txt, run python3 scripts/game_notices.py")
        else:
            OUTPUT.write_bytes(expected)
    except (OSError, ValueError, RuntimeError, subprocess.CalledProcessError) as exc:
        print(f"game notices: {exc}", file=sys.stderr)
        return 1
    print(f"Game notices: {len(packages)} player dependency versions, {len(expected)} bytes")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
