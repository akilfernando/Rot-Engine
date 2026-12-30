#!/usr/bin/env python3
"""Risk-based local checks. Use --full when the automatic scope is insufficient."""

import argparse
import csv
from dataclasses import dataclass
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time
from urllib.parse import unquote, urlsplit


@dataclass
class Plan:
    scope: str
    reason: str
    packages: tuple[str, ...] = ()


def git(root, *args):
    return subprocess.run(
        ["git", "-C", str(root), *args], check=True, capture_output=True
    ).stdout


def has_own_git(root):
    """Absent root metadata is an archive; never borrow an enclosing checkout."""
    try:
        (root / ".git").lstat()
    except FileNotFoundError:
        # Git remains an explicit prerequisite. Do not reinterpret executable,
        # permission or corrupt-own-metadata errors as source-archive mode.
        git(root, "--version")
        return False
    top = Path(git(root, "rev-parse", "--show-toplevel").decode().strip()).resolve()
    if top != root.resolve():
        raise RuntimeError("Git metadata does not belong to the source root")
    return True


def changed_files(root, base=None):
    """Return committed, index, worktree and untracked paths, plus a full reason."""
    if not has_own_git(root):
        if base is not None:
            raise RuntimeError("--base requires Git metadata owned by this source root")
        return set(), "source archive without Git metadata: verify the entire workspace"
    try:
        git(root, "rev-parse", "--verify", "HEAD^{commit}")
    except subprocess.CalledProcessError:
        # Only a symbolic HEAD whose branch does not exist is genuinely unborn.
        # Detached/corrupt HEADs, bad branch objects and other Git failures remain
        # errors rather than silently entering a successful fallback.
        branch = git(root, "symbolic-ref", "--quiet", "HEAD").decode().strip()
        if not branch.startswith("refs/heads/"):
            raise
        try:
            git(root, "show-ref", "--verify", "--quiet", branch)
        except subprocess.CalledProcessError as error:
            if error.returncode != 1:
                raise
        else:
            raise
        if base is not None:
            git(root, "rev-parse", "--verify", base + "^{commit}")
        return set(), "unborn HEAD: verify the entire workspace"
    ref = base if base is not None else "HEAD"
    # Invalid refs and disconnected histories are errors, never an empty change set.
    ancestor = git(root, "merge-base", ref, "HEAD").decode().strip()
    paths = set()
    for args in (
        ("diff", "--name-only", "--no-renames", "-z", ancestor, "HEAD"),
        ("diff", "--cached", "--name-only", "--no-renames", "-z", "HEAD"),
        ("diff", "--name-only", "--no-renames", "-z"),
        ("ls-files", "--others", "--exclude-standard", "-z"),
    ):
        paths.update(p.decode("utf-8", "surrogateescape") for p in git(root, *args).split(b"\0") if p)
    return paths, None


def markdown_files(root):
    """Use Git inventory, or source-only archive traversal without build output."""
    if has_own_git(root):
        return {p.decode("utf-8", "surrogateescape") for p in git(root, "ls-files", "--cached", "--others", "--exclude-standard", "-z").split(b"\0") if p and docs_path(p.decode("utf-8", "surrogateescape"))}

    def walk_error(error):
        raise error

    paths = set()
    for directory, children, files in os.walk(root, onerror=walk_error):
        # Do not invent a partial .gitignore parser for archives. Root target/
        # is generated; a source directory such as docs/target/ remains valid.
        children[:] = [name for name in children if name != ".git" and not (Path(directory) == root and name == "target")]
        paths.update((Path(directory) / name).relative_to(root).as_posix() for name in files if docs_path(name))
    return paths


def cargo_binary():
    cargo = shutil.which("cargo")
    if cargo:
        return cargo
    fallback = Path.home() / ".cargo/bin/cargo"
    if fallback.is_file():
        return str(fallback)
    raise RuntimeError("cargo not found; install Rust or source ~/.cargo/env")


def metadata(root):
    result = subprocess.run(
        [cargo_binary(), "metadata", "--no-deps", "--format-version", "1", "--locked"],
        cwd=root, check=True, capture_output=True, text=True,
    )
    return json.loads(result.stdout)


def docs_path(path):
    # The follow-up list is a document too: a new row must not cost a full build.
    return Path(path).suffix.lower() == ".md" or Path(path).as_posix() in DOCS_TABLES


def ci_setup(paths, full_reason):
    # Only project docs qualify. Markdown elsewhere can contain vendored
    # license text used by the dependency inventory.
    if not full_reason and paths and all(
        path.startswith("docs/") and docs_path(path) for path in paths
    ):
        return "docs"
    return "rust"


def choose_plan(root, paths, full_reason=None, workspace=None):
    if full_reason:
        return Plan("full", full_reason)
    if not paths:
        return Plan("none", "no changes relative to base or in the working tree")
    if all(docs_path(p) for p in paths):
        return Plan("docs", "only documents changed")
    # Policy, build inputs and unrecognized files can affect the whole workspace.
    if any(not (p.startswith("crates/") and Path(p).suffix == ".rs" and Path(p).name != "build.rs") for p in paths if not docs_path(p)):
        return Plan("full", "shared build inputs, check policy, or unrecognized files changed")
    data = workspace if workspace is not None else metadata(root)
    members = set(data["workspace_members"])
    packages = [p for p in data["packages"] if p["id"] in members]
    roots = {p["name"]: Path(p["manifest_path"]).parent.relative_to(root).as_posix() for p in packages}
    affected = set()
    for path in paths:
        if docs_path(path):
            continue
        owners = [name for name, directory in roots.items() if path.startswith(directory + "/")]
        if not owners:
            return Plan("full", "changed source has no known workspace package")
        affected.update(owners)
    # Use manifest paths for local edges; dependency aliases need not match names.
    manifest_names = {str(Path(p["manifest_path"]).parent.resolve()): p["name"] for p in packages}
    reverse = {p["name"]: set() for p in packages}
    for package in packages:
        for dependency in package["dependencies"]:
            local = dependency.get("path")
            if local and str(Path(local).resolve()) in manifest_names:
                reverse[manifest_names[str(Path(local).resolve())]].add(package["name"])
    pending = list(affected)
    while pending:
        for dependent in reverse[pending.pop()]:
            if dependent not in affected:
                affected.add(dependent)
                pending.append(dependent)
    return Plan("packages", "changed packages and transitive workspace dependents", tuple(sorted(affected)))


# Inline and reference-style Markdown links. This intentionally does not fetch URLs
# or validate headings; link targets with spaces should use Markdown's <...> form.
LINK = re.compile(r"!?\[[^\]\n]*\]\(\s*(<[^>]+>|[^\s)]+)(?:\s+[^)]*)?\)|^\s*\[[^\]\n]+\]:\s*(<[^>]+>|\S+)", re.MULTILINE)
# Byte limits keep the pages every session reads cheap. Line counts were not
# enough: a status line can hold a thousand characters.
DOC_BYTE_LIMITS = {
    "docs/STATUS.md": 6_000,
    "docs/BACKLOG.md": 14_000,
    # The plan steers; per-job detail is in parity.csv and leftovers in follow-ups.csv.
    "docs/PARITY-PLAN.md": 20_000,
}
BRIEF_BYTE_LIMIT = 6_000

# Offscreen Vulkan probes in rot-render and rot-player. They need a GPU, so the ordinary gate
# and hosted CI skip them. Run in a debug build: overflow checks are on.
# The release timing gate and the manual Khronos sample gate are selected
# separately. A name filter here is a substring match.
GPU_PROBES = (
    "gpu_probe",
    "phase3b_interior_exit_gate_probe",
    "shader_rejection_preserves_renderable_pipeline",
    "gpu_skinning_probe",
    "particle_billboard_probe",
    "sprite_sheet_order_probe",
    "sprite_frame_pivot_probe",
    "tilemap_cells_probe",
    "texture_filter_setting_probe",
    "sun_shadow_gpu_retirement_lifecycle_probe",
    "sun_shadow_depth_readback_probe",
    "particle_sheet_probe",
    "particle_spin_probe",
    "particle_trail_probe",
    "post_effects_gpu_probe",
    "debug_lines_depth_gpu_probe",
    "render_sequence_probe",
)


# Where text goes when a document is over its limit.
DOC_LIMIT_HINTS = {
    "docs/PARITY-PLAN.md": (
        "the plan holds Unity and Unreal parity only: jobs go in docs/parity.csv, "
        "creator and rollout text in docs/DIRECTION.md; see AGENTS.md"
    ),
}


def byte_limit(relative):
    if relative in DOC_BYTE_LIMITS:
        return DOC_BYTE_LIMITS[relative]
    if relative.startswith("docs/briefs/"):
        return BRIEF_BYTE_LIMIT
    return None


def validate_markdown(root, paths):
    errors = []
    for relative in sorted(paths):
        path = root / relative
        if not docs_path(relative) or not path.is_file():
            continue
        content = path.read_text(encoding="utf-8")
        lines = content.splitlines()
        for number, line in enumerate(lines, 1):
            if line.rstrip() != line:
                errors.append(f"{relative}:{number}: trailing whitespace")
        if content and not content.endswith("\n"):
            errors.append(f"{relative}: missing final newline")
        limit = byte_limit(relative)
        size = len(content.encode("utf-8"))
        if limit is not None and size > limit:
            hint = DOC_LIMIT_HINTS.get(relative, "put detail in the commit message")
            errors.append(f"{relative}: {size} bytes exceeds limit of {limit} ({hint})")
        # Fenced examples are not actual document links.
        prose = re.sub(r"(?ms)^\s*(`{3,}|~{3,})[^\n]*\n.*?^\s*\1\s*$", "", content)
        for match in LINK.finditer(prose):
            target = (match.group(1) or match.group(2)).strip("<>")
            parsed = urlsplit(target)
            if parsed.scheme or parsed.netloc or not parsed.path or parsed.path.startswith("/"):
                continue
            destination = path.parent / unquote(parsed.path)
            if not destination.exists():
                errors.append(f"{relative}: missing relative link target: {target}")
    if errors:
        raise RuntimeError("\n".join(errors))


FOLLOW_UPS = "docs/follow-ups.csv"
FOLLOW_UP_COLUMNS = ["area", "kind", "item", "from", "size", "status"]
FOLLOW_UP_KINDS = {"left out", "not verified", "flaw"}
FOLLOW_UP_SIZES = {"small", "package", "hardware", "user"}
FOLLOW_UP_STATUSES = {"open", "planned", "done", "dropped"}
FOLLOW_UP_ITEM_LIMIT = 200
SCORECARD_ROW = re.compile(r"^\| ([^|]+?) \| [0-4] \|", re.MULTILINE)


def scorecard_areas(root):
    plan = root / "docs/PARITY-PLAN.md"
    return set(SCORECARD_ROW.findall(plan.read_text(encoding="utf-8"))) if plan.is_file() else set()


def validate_follow_ups(root):
    """One leftover per row, so the list can grow without anyone reading all of it."""
    path = root / FOLLOW_UPS
    if not path.is_file():
        return {}
    areas = scorecard_areas(root)
    errors, open_by_area = [], {}
    with path.open(encoding="utf-8", newline="") as handle:
        rows = list(csv.reader(handle))
    if not rows or rows[0] != FOLLOW_UP_COLUMNS:
        raise RuntimeError(f"{FOLLOW_UPS}: the first row must be {','.join(FOLLOW_UP_COLUMNS)}")
    for number, row in enumerate(rows[1:], 2):
        where = f"{FOLLOW_UPS}:{number}"
        if len(row) != len(FOLLOW_UP_COLUMNS):
            errors.append(f"{where}: expected {len(FOLLOW_UP_COLUMNS)} columns, found {len(row)}")
            continue
        area, kind, item, _source, size, status = row
        if areas and area not in areas:
            errors.append(f"{where}: area {area!r} is not a scorecard row in docs/PARITY-PLAN.md")
        if kind not in FOLLOW_UP_KINDS:
            errors.append(f"{where}: kind {kind!r} is not one of {sorted(FOLLOW_UP_KINDS)}")
        if size not in FOLLOW_UP_SIZES:
            errors.append(f"{where}: size {size!r} is not one of {sorted(FOLLOW_UP_SIZES)}")
        if status not in FOLLOW_UP_STATUSES:
            errors.append(f"{where}: status {status!r} is not one of {sorted(FOLLOW_UP_STATUSES)}")
        if not item.strip() or item != item.strip() or len(item) > FOLLOW_UP_ITEM_LIMIT or "\n" in item:
            errors.append(f"{where}: item must be one trimmed line of 1 to {FOLLOW_UP_ITEM_LIMIT} characters")
        if status in ("open", "planned"):
            open_by_area[area] = open_by_area.get(area, 0) + 1
    if errors:
        raise RuntimeError("\n".join(errors))
    return open_by_area


PARITY = "docs/parity.csv"
PARITY_COLUMNS = ["area", "job", "unity", "unreal", "tier", "state", "note"]
PARITY_TIERS = {"common", "advanced"}
PARITY_STATES = {"done", "partial", "none"}
PARITY_JOB_LIMIT = 110
PARITY_NAME_LIMIT = 60
PARITY_COUNT = re.compile(r"^\| ([^|]+?) \| [0-4] \| ([^|]*?) \|", re.MULTILINE)
NOT_LISTED = "not listed yet"


def parity_count(done, partial, total):
    return f"{done} of {total} done, {partial} partial"


def validate_parity(root):
    """One Unity or Unreal job per row; the plan's count of common jobs must match."""
    path = root / PARITY
    if not path.is_file():
        return {}
    plan = root / "docs/PARITY-PLAN.md"
    claimed = dict(PARITY_COUNT.findall(plan.read_text(encoding="utf-8"))) if plan.is_file() else {}
    with path.open(encoding="utf-8", newline="") as handle:
        rows = list(csv.reader(handle))
    if not rows or rows[0] != PARITY_COLUMNS:
        raise RuntimeError(f"{PARITY}: the first row must be {','.join(PARITY_COLUMNS)}")
    errors, counts, seen = [], {}, set()
    for number, row in enumerate(rows[1:], 2):
        where = f"{PARITY}:{number}"
        if len(row) != len(PARITY_COLUMNS):
            errors.append(f"{where}: expected {len(PARITY_COLUMNS)} columns, found {len(row)}")
            continue
        area, job, unity, unreal, tier, state, note = row
        if claimed and area not in claimed:
            errors.append(f"{where}: area {area!r} is not a scorecard row in docs/PARITY-PLAN.md")
        if tier not in PARITY_TIERS:
            errors.append(f"{where}: tier {tier!r} is not one of {sorted(PARITY_TIERS)}")
        if state not in PARITY_STATES:
            errors.append(f"{where}: state {state!r} is not one of {sorted(PARITY_STATES)}")
        if not job or job != job.strip() or len(job) > PARITY_JOB_LIMIT:
            errors.append(f"{where}: job must be one trimmed line of 1 to {PARITY_JOB_LIMIT} characters")
        if (area, job) in seen:
            errors.append(f"{where}: {area} already lists this job")
        seen.add((area, job))
        for name, value, limit in (("unity", unity, PARITY_NAME_LIMIT), ("unreal", unreal, PARITY_NAME_LIMIT), ("note", note, PARITY_JOB_LIMIT)):
            if value != value.strip() or len(value) > limit or "\n" in value:
                errors.append(f"{where}: {name} must be one trimmed line of at most {limit} characters")
        if tier == "common":
            done, partial, total = counts.get(area, (0, 0, 0))
            counts[area] = (done + (state == "done"), partial + (state == "partial"), total + 1)
    for area, cell in sorted(claimed.items()):
        want = parity_count(*counts[area]) if area in counts else NOT_LISTED
        # A plan written before the list existed has no such column; only a wrong count is an error.
        if cell.strip() != want and (area in counts or re.fullmatch(r"\d+ of \d+ done, \d+ partial", cell.strip())):
            errors.append(f"docs/PARITY-PLAN.md: {area} should read {want!r} in its common-jobs column, not {cell.strip()!r}")
    if errors:
        raise RuntimeError("\n".join(errors))
    return counts


BUDGETS = "docs/budgets.csv"
BUDGET_COLUMNS = ["what", "budget", "status", "measured"]
BUDGET_STATUSES = {"within", "over", "mixed", "no budget", "not measured"}
DOCS_TABLES = {FOLLOW_UPS, PARITY, BUDGETS}


def validate_budgets(root):
    """One performance budget per row with its latest measurement."""
    path = root / BUDGETS
    if not path.is_file():
        return {}
    with path.open(encoding="utf-8", newline="") as handle:
        rows = list(csv.reader(handle))
    if not rows or rows[0] != BUDGET_COLUMNS:
        raise RuntimeError(f"{BUDGETS}: the first row must be {','.join(BUDGET_COLUMNS)}")
    errors, by_status = [], {}
    for number, row in enumerate(rows[1:], 2):
        where = f"{BUDGETS}:{number}"
        if len(row) != len(BUDGET_COLUMNS):
            errors.append(f"{where}: expected {len(BUDGET_COLUMNS)} columns, found {len(row)}")
            continue
        what, budget, status, measured = row
        if status not in BUDGET_STATUSES:
            errors.append(f"{where}: status {status!r} is not one of {sorted(BUDGET_STATUSES)}")
        if not what.strip() or not budget.strip() or "\n" in what + budget + measured:
            errors.append(f"{where}: what and budget must be filled, one line each")
        by_status[status] = by_status.get(status, 0) + 1
    if errors:
        raise RuntimeError("\n".join(errors))
    return by_status


def commits_without_body(root, base):
    """Commits since BASE that change crates/ and say nothing about how they were checked."""
    ancestor = git(root, "merge-base", base, "HEAD").decode().strip()
    log = git(
        root, "log", "--no-merges", "--format=%h%x1f%s%x1f%b%x1e", f"{ancestor}..HEAD", "--", "crates",
    ).decode("utf-8", "replace")
    missing = []
    for record in log.split("\x1e"):
        if not record.strip():
            continue
        commit, subject, body = (record.strip("\n").split("\x1f") + ["", ""])[:3]
        if not body.strip():
            missing.append(f"{commit} {subject}")
    return missing


def gpu_command():
    return ["cargo", "test", "-p", "rot-render", "-p", "rot-player", "--locked", "--", "--ignored", "--test-threads=1", *GPU_PROBES]


def gpu_timing_command():
    return [
        "cargo", "test", "--release", "-p", "rot-render", "--lib", "--locked", "--",
        "phase3b_exit_probe::phase3b_interior_frame_budget", "--exact", "--ignored",
        "--nocapture", "--test-threads=1",
    ]


def commands(plan):
    if plan.scope in ("none", "docs"):
        return []
    selection = ["--workspace"] if plan.scope == "full" else [arg for name in plan.packages for arg in ("-p", name)]
    checks = []
    if plan.scope == "full":
        checks.append([sys.executable, "-m", "unittest", "discover", "-s", "scripts/tests", "-v"])
    # The virtual workspace has no default-members restriction. Normal fmt
    # covers its members; --all also traverses excluded vendored path dependencies.
    format_selection = [] if plan.scope == "full" else selection
    return checks + [
        ["cargo", "fmt", *format_selection, "--", "--check"],
        ["cargo", "clippy", *selection, "--all-targets", "--locked", "--", "-D", "warnings"],
        ["cargo", "test", *selection, "--locked"],
    ]


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--base", help="compare from merge-base with REF (default: HEAD)")
    parser.add_argument("--full", action="store_true", help="run all workspace checks")
    parser.add_argument("--dry-run", action="store_true", help="print checks without executing them")
    parser.add_argument("--ci-setup", action="store_true", help="print docs or rust setup scope without invoking Cargo")
    gpu_modes = parser.add_mutually_exclusive_group()
    gpu_modes.add_argument("--gpu", action="store_true", help="run only the offscreen Vulkan correctness probes in rot-render")
    gpu_modes.add_argument("--gpu-timing", action="store_true", help="run only the release Gallery frame budget on a quiet reference GPU")
    args = parser.parse_args(argv)
    root = Path(__file__).resolve().parent.parent
    started = time.monotonic()
    try:
        if args.gpu or args.gpu_timing:
            command = gpu_timing_command() if args.gpu_timing else gpu_command()
            print("Check: " + " ".join(command), flush=True)
            if not args.dry_run:
                subprocess.run([cargo_binary(), *command[1:]], cwd=root, check=True)
            print(f"{'Planned' if args.dry_run else 'Passed'} in {time.monotonic() - started:.2f}s", flush=True)
            return 0
        paths, reason = changed_files(root, args.base)
        full_reason = "explicit --full" if args.full else reason
        if args.ci_setup:
            print(ci_setup(paths, full_reason))
            return 0
        plan = choose_plan(root, paths, full_reason)
        print(f"Plan: {plan.scope}: {plan.reason}", flush=True)
        if plan.packages:
            print("Packages: " + ", ".join(plan.packages), flush=True)
        if plan.scope != "none":
            print("Check: Markdown whitespace, relative links and page sizes", flush=True)
            if not args.dry_run:
                validate_markdown(root, markdown_files(root))
                open_follow_ups = validate_follow_ups(root)
                if open_follow_ups:
                    print(
                        f"Check: {sum(open_follow_ups.values())} open follow-ups in {len(open_follow_ups)} areas",
                        flush=True,
                    )
                jobs = validate_parity(root)
                if jobs:
                    done = sum(count[0] for count in jobs.values())
                    total = sum(count[2] for count in jobs.values())
                    print(f"Check: {done} of {total} common jobs done in {len(jobs)} listed areas", flush=True)
                budgets = validate_budgets(root)
                if budgets:
                    print("Check: budgets " + ", ".join(f"{n} {k}" for k, n in sorted(budgets.items())), flush=True)
        # Hosted runs see commits that are already on the trunk and cannot be amended.
        if args.base and not os.environ.get("CI"):
            print("Check: commits that change crates/ have a message body", flush=True)
            missing = commits_without_body(root, args.base)
            if missing and not args.dry_run:
                raise RuntimeError(
                    "write what changed and how it was checked in the body of:\n  " + "\n  ".join(missing)
                )
        for command in commands(plan):
            print("Check: " + " ".join(command), flush=True)
            if not args.dry_run:
                begin = time.monotonic()
                executable = cargo_binary() if command[0] == "cargo" else command[0]
                subprocess.run([executable, *command[1:]], cwd=root, check=True)
                print(f"Passed in {time.monotonic() - begin:.2f}s", flush=True)
        outcome = "No checks selected" if plan.scope == "none" else ("Planned" if args.dry_run else "Passed")
        print(f"{outcome} in {time.monotonic() - started:.2f}s", flush=True)
        return 0
    except (subprocess.CalledProcessError, OSError, ValueError, RuntimeError) as error:
        print(f"Check failed: {error}", file=sys.stderr)
        if isinstance(error, subprocess.CalledProcessError) and error.stderr:
            detail = error.stderr.decode(errors="replace") if isinstance(error.stderr, bytes) else error.stderr
            print(detail.rstrip(), file=sys.stderr)
        print(f"Failed after {time.monotonic() - started:.2f}s", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
