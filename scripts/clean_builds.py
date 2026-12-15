#!/usr/bin/env python3
"""Remove build output that no build has touched for a while.

    python3 scripts/clean_builds.py                 # show what would go
    python3 scripts/clean_builds.py --apply         # remove it
    python3 scripts/clean_builds.py --days 3 --apply

Looks at the `target/` folder of this checkout and of each git worktree
inside it (`.claude/worktrees/*`). Worktrees elsewhere are left alone.

In each build profile (`target/debug`, `target/release`, ...) it removes:
- incremental data older than `--days`;
- compiled files, build-script output and fingerprints older than `--days`
  when the same crate has a newer build beside them;
- everything, when nothing in the profile was built for `--days`.
Cargo rebuilds anything it still needs. In `target/tmp` and `target/ui` it
removes fixtures and screenshots older than `--days`.

While it cleans a profile it holds cargo's own lock on that profile, so a
build that starts meanwhile waits; a profile that is building now is
skipped. Source files, worktrees and branches are never removed:
`scripts/tidy.py` lists merged worktrees and branches. This script is safe
to run from a daily timer.
"""

import argparse
import fcntl
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

# Folders cargo fills with one entry per built unit, named <crate>-<hash>.
UNIT_PARTS = ("deps", "build", ".fingerprint", "examples")
UNIT = re.compile(r"^(?:lib)?(?P<name>.+)-(?P<hash>[0-9a-f]{16})(?P<ext>\..*)?$")
SCRATCH = ("tmp", "ui")
LOCK = ".cargo-lock"


def newest_mtime(path):
    """The newest modification time anywhere under path (path itself if a file)."""
    try:
        newest = path.lstat().st_mtime
    except FileNotFoundError:
        return 0.0
    if path.is_dir() and not path.is_symlink():
        for root, dirs, files in os.walk(path):
            for name in dirs + files:
                try:
                    newest = max(newest, os.lstat(os.path.join(root, name)).st_mtime)
                except FileNotFoundError:
                    pass
    return newest


def size_of(path):
    """Bytes the files under path occupy before compression, counting hard links once."""
    if path.is_symlink() or path.is_file():
        stat = path.lstat()
        return stat.st_size if stat.st_nlink == 1 or path.is_symlink() else stat.st_size // stat.st_nlink
    total = 0
    for root, _dirs, files in os.walk(path):
        for name in files:
            try:
                stat = os.lstat(os.path.join(root, name))
            except FileNotFoundError:
                continue
            total += stat.st_size // max(stat.st_nlink, 1)
    return total


def remove(path):
    if path.is_dir() and not path.is_symlink():
        shutil.rmtree(path, ignore_errors=True)
    else:
        path.unlink(missing_ok=True)


def profiles(target):
    """Every folder under target that cargo locks: target/debug, target/<triple>/release, ..."""
    found = []
    for lock in target.glob(LOCK):
        found.append(lock.parent)
    for lock in target.glob(f"*/{LOCK}"):
        found.append(lock.parent)
    for lock in target.glob(f"*/*/{LOCK}"):
        found.append(lock.parent)
    return sorted(set(found))


def unit_key(name):
    """('naga', '.rlib') for 'libnaga-dc62d53fc7a88425.rlib'; None when not a cargo unit."""
    match = UNIT.match(name)
    return (match["name"], match["ext"] or "") if match else None


def superseded(folder, cutoff):
    """Old entries for which the same crate has a newer build in the same folder.

    Cargo leaves a file's time alone while it is current and this disk keeps
    no read times, so age alone cannot tell a current dependency from a
    replaced one. A newer sibling can.
    """
    groups = {}
    for entry in folder.iterdir():
        key = unit_key(entry.name)
        if key is not None:
            groups.setdefault(key, []).append((newest_mtime(entry), entry))
    stale = []
    for builds in groups.values():
        builds.sort()
        stale += [entry for mtime, entry in builds[:-1] if mtime < cutoff]
    return stale


def stale_in_profile(profile, cutoff):
    idle = all(newest_mtime(entry) < cutoff for entry in profile.iterdir() if entry.name != LOCK)
    if idle:
        # Nothing built here for the whole period: all of it goes.
        return [entry for entry in profile.iterdir() if entry.name != LOCK]
    stale = []
    incremental = profile / "incremental"
    if incremental.is_dir():
        stale += [entry for entry in incremental.iterdir() if newest_mtime(entry) < cutoff]
    for part in UNIT_PARTS:
        folder = profile / part
        if folder.is_dir():
            stale += superseded(folder, cutoff)
    return stale


def stale_scratch(target, cutoff):
    stale = []
    for name in SCRATCH:
        folder = target / name
        if folder.is_dir():
            stale += [entry for entry in folder.iterdir() if newest_mtime(entry) < cutoff]
    return stale


class ProfileLock:
    """Cargo's lock on a profile folder, taken without waiting."""

    def __init__(self, profile):
        self.path = profile / LOCK
        self.fd = None

    def __enter__(self):
        self.fd = os.open(self.path, os.O_RDWR | os.O_CREAT, 0o644)
        try:
            fcntl.flock(self.fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            os.close(self.fd)
            self.fd = None
        return self.fd is not None

    def __exit__(self, *_):
        if self.fd is not None:
            fcntl.flock(self.fd, fcntl.LOCK_UN)
            os.close(self.fd)


def clean_target(target, cutoff, apply, out):
    """Returns the bytes removed (or that would be) under one target folder."""
    freed = 0
    for profile in profiles(target):
        with ProfileLock(profile) as held:
            if not held:
                print(f"  {profile.relative_to(target.parent)}: building now, skipped", file=out)
                continue
            stale = stale_in_profile(profile, cutoff)
            bytes_ = sum(size_of(entry) for entry in stale)
            if apply:
                for entry in stale:
                    remove(entry)
            if stale:
                print(f"  {profile.relative_to(target.parent)}: {len(stale)} items, {gib(bytes_)}", file=out)
            freed += bytes_
    stale = stale_scratch(target, cutoff)
    if stale:
        bytes_ = sum(size_of(entry) for entry in stale)
        if apply:
            for entry in stale:
                remove(entry)
        print(f"  target/tmp and target/ui: {len(stale)} items, {gib(bytes_)}", file=out)
        freed += bytes_
    return freed


def git(repo, *args):
    result = subprocess.run(["git", "-C", str(repo), *args], capture_output=True, text=True)
    return result.returncode, result.stdout


def worktrees(repo):
    """Worktree paths of repo that lie inside repo, the checkout itself first."""
    code, text = git(repo, "worktree", "list", "--porcelain")
    if code != 0:
        return [repo]
    found = []
    for line in text.splitlines():
        if line.startswith("worktree "):
            path = Path(line[len("worktree "):])
            if path == repo or repo in path.parents:
                found.append(path)
    return found or [repo]


def gib(bytes_):
    return f"{bytes_ / 2**30:.1f} GiB"


def main(argv=None, out=sys.stdout):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--apply", action="store_true", help="remove the files (default: only list them)")
    parser.add_argument("--days", type=float, default=7, help="age in days before output counts as unused (default 7)")
    parser.add_argument("--repo", type=Path, default=Path(__file__).resolve().parent.parent,
                        help="the Rot checkout (default: the one holding this script)")
    args = parser.parse_args(argv)
    if args.days < 1:
        parser.error("--days must be at least 1")
    repo = args.repo.resolve()
    cutoff = time.time() - args.days * 86400
    print(f"{'Removing' if args.apply else 'Would remove'} build output untouched for {args.days:g} days", file=out)
    total = 0
    for tree in worktrees(repo):
        target = tree / "target"
        if not target.is_dir():
            continue
        print(f"{tree}:", file=out)
        total += clean_target(target, cutoff, args.apply, out)
    print(f"{'Removed' if args.apply else 'Would remove'} {gib(total)} before compression", file=out)
    return 0


if __name__ == "__main__":
    sys.exit(main())
