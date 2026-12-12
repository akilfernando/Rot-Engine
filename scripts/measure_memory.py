#!/usr/bin/env python3
"""Cold and warm memory baselines for the editor and the built player (Linux).

    cargo build --release --locked -p rot-editor -p rot-player --features rot-editor/inspection
    python3 scripts/measure_memory.py --trials 5

What it measures (docs/budgets.csv holds these figures; the method is in docs/PERFORMANCE.md):

- Process scope. The editor or game process itself plus every descendant it
  starts. The test harness, the compositor and gamescope are not counted. The
  report lists how many descendants were seen; with none, the tree figure is
  the process figure.
- Peak RSS, the primary figure: the kernel's own high-water mark, `VmHWM` in
  /proc/PID/status, read at the end of the trial. It is not sampled, so a
  short spike between samples is still counted. With descendants, their
  `VmHWM` values are added, which can overstate a peak they did not share.
  The tree's `VmRSS` is also sampled every 0.1 s; the kernel batches its RSS
  counters, so a sample can exceed `VmHWM` by a few pages, and the peak is
  the larger of the two.
- PSS (Linux only): `Pss` from /proc/PID/smaps_rollup, read once at the end
  of the trial, after the settle time. Shared pages are divided among the
  processes that map them.
- Units. /proc reports KiB. Every figure is MiB (2^20 bytes), rounded to 0.1.
- A trial is: launch, wait until ready (editor: its label is visible; game:
  its process exists), then settle (10 s editor, 15 s game, sampling all the
  time), then read and close.
- Cold: a fresh private HOME, XDG config/cache/state/data directories and an
  empty driver shader cache (`__GL_SHADER_DISK_CACHE_PATH`,
  `MESA_SHADER_CACHE_DIR`), and for Basic 3D a fresh copy of the project. The
  OS page cache is left as found: it is never dropped. Warm: one unmeasured
  priming run, then trials that reuse its profile, shader cache and project.
  Cold and warm trials alternate so load drift affects both.

Windows never reach the user's desktop. The editor runs through
scripts/ui_drive.py on Hyprland workspace 2 without focus (an inspection
build is needed for that). Built games run in a private headless gamescope
with a private XDG_RUNTIME_DIR and no WAYLAND_DISPLAY or DISPLAY from this
session. Hidden or headless rendering is throttled, so no timing is reported.

Setup, not measured: a private hub creates an Empty and a Basic 3D project
through New Project, and `rot-editor --build` builds both. Everything goes
under target/tmp/memory and is deleted at the end unless --keep is given.
"""
import argparse
import json
import os
import platform
import shutil
import signal
import statistics
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import ui_drive  # noqa: E402

ROOT = Path(__file__).resolve().parents[1]
SAMPLE_SECONDS = 0.1
SCENARIOS = ("hub", "basic3d", "player-empty", "game-basic3d")
GAME_SIZE = ("1280", "720")


# --- parsing and summary (unit tested) ----------------------------------------
def kib_fields(text, names):
    """Values in KiB of the named `Key:   123 kB` lines in a /proc file."""
    values = {}
    for line in text.splitlines():
        key, _, rest = line.partition(":")
        if key in names:
            number, _, unit = rest.strip().partition(" ")
            if unit.strip() != "kB":
                raise ValueError(f"unexpected unit in {line!r}")
            values[key] = int(number)
    return values


def mib(kib):
    return round(kib / 1024, 1)


def reading(status_text, rollup_text):
    """One process's figures in MiB: peak RSS (VmHWM), current RSS and PSS."""
    status = kib_fields(status_text, ("VmHWM", "VmRSS"))
    rollup = kib_fields(rollup_text, ("Pss",)) if rollup_text is not None else {}
    return {"peak_rss_kib": status["VmHWM"], "rss_kib": status["VmRSS"], "pss_kib": rollup.get("Pss")}


def trial_result(readings, sampled_peak_kib, descendants):
    """Combine the process and its descendants into one trial's figures (MiB)."""
    pss = [r["pss_kib"] for r in readings]
    high_water = sum(r["peak_rss_kib"] for r in readings)
    return {
        # The kernel batches RSS counter updates, so VmHWM can trail a sample by a few pages.
        "peak_rss_mib": mib(max(high_water, sampled_peak_kib)),
        "high_water_rss_mib": mib(high_water),
        "pss_mib": mib(sum(pss)) if all(value is not None for value in pss) else None,
        "sampled_peak_rss_mib": mib(sampled_peak_kib),
        "descendants": descendants,
    }


def summarize(trials, metric):
    values = [trial[metric] for trial in trials if trial.get(metric) is not None]
    if not values:
        return None
    return {"n": len(values), "median": round(statistics.median(values), 1),
            "min": min(values), "max": max(values)}


def table(report):
    """Markdown rows: scenario, state, peak RSS median (range), PSS median (range)."""
    rows = ["| Scenario | State | Peak RSS MiB, median (range) | PSS MiB at end, median (range) | n |",
            "| --- | --- | --- | --- | --- |"]
    for name, result in report["scenarios"].items():
        for state in ("cold", "warm"):
            peak, pss = result[state]["peak_rss_mib"], result[state]["pss_mib"]
            if not peak:
                continue
            pss_text = f"{pss['median']} ({pss['min']}–{pss['max']})" if pss else "n/a"
            rows.append(f"| {name} | {state} | {peak['median']} ({peak['min']}–{peak['max']}) | "
                        f"{pss_text} | {peak['n']} |")
    return "\n".join(rows)


# --- process tree -------------------------------------------------------------
def children(pid):
    found = []
    for task in Path(f"/proc/{pid}/task").glob("*"):
        try:
            found += [int(child) for child in (task / "children").read_text().split()]
        except OSError:
            pass
    return found


def descendants(pid):
    pending, seen = children(pid), []
    while pending:
        child = pending.pop()
        seen.append(child)
        pending += children(child)
    return seen


def read_text(path):
    try:
        return Path(path).read_text()
    except OSError:
        return None


class Sampler:
    def __init__(self, pid):
        self.pid, self.peak_kib, self.descendants = pid, 0, set()

    def sample(self):
        tree = [self.pid] + descendants(self.pid)
        self.descendants.update(tree[1:])
        total = 0
        for pid in tree:
            text = read_text(f"/proc/{pid}/status")
            if text:
                total += kib_fields(text, ("VmRSS",)).get("VmRSS", 0)
        self.peak_kib = max(self.peak_kib, total)

    def run_for(self, seconds):
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            self.sample()
            time.sleep(SAMPLE_SECONDS)

    def finish(self):
        self.sample()
        readings = []
        for pid in [self.pid] + descendants(self.pid):
            status = read_text(f"/proc/{pid}/status")
            if status is None:
                continue
            readings.append(reading(status, read_text(f"/proc/{pid}/smaps_rollup")))
        if not readings or not Path(f"/proc/{self.pid}").exists():
            raise SystemExit(f"process {self.pid} exited before it was measured")
        return trial_result(readings, self.peak_kib, len(self.descendants))


# --- private environment ------------------------------------------------------
def private_env(home):
    """Profile, caches and shader cache of one measured process, all under `home`."""
    home = Path(home)
    paths = {"HOME": home, "XDG_CONFIG_HOME": home / ".config", "XDG_CACHE_HOME": home / ".cache",
             "XDG_STATE_HOME": home / ".local/state", "XDG_DATA_HOME": home / ".local/share",
             "__GL_SHADER_DISK_CACHE_PATH": home / ".cache/nvidia",
             "MESA_SHADER_CACHE_DIR": home / ".cache/mesa"}
    for path in paths.values():
        path.mkdir(parents=True, exist_ok=True)
    env = {key: str(value) for key, value in paths.items()}
    env["__GL_SHADER_DISK_CACHE"] = "1"
    env["__GL_SHADER_DISK_CACHE_SKIP_CLEANUP"] = "1"
    return env


def editor(args, out, home, scene=None):
    """ui_drive's hidden-workspace editor with its private state in `home`."""
    env = private_env(home)
    # ui_drive keeps editor state in out/run by default; keep it in `home` so warm runs reuse it.
    env["ROT_EDITOR_STATE"] = str(Path(env["XDG_STATE_HOME"]) / "rot/editor.json")
    env["ROT_RECOVERY_DIR"] = str(Path(env["XDG_STATE_HOME"]) / "rot/recovery")
    (Path(out) / "run/pid").unlink(missing_ok=True)
    while ui_drive.desktop()["workspace"] == 2:  # the user is looking at the test workspace
        time.sleep(5)
    return ui_drive.Editor(args.editor, out, scene, 120, env, False, None, in_place=True)


def wait_label(window, label, seconds=60):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if label in window.labels():
            return
        time.sleep(0.2)
    raise SystemExit(f"timed out waiting for {label!r}; visible: {sorted(set(window.labels()))[:40]}")


def measure_editor(args, out, home, scene, ready):
    with editor(args, out, home, scene) as window:
        sampler = Sampler(window.pid)
        deadline = time.monotonic() + 60
        while ready not in window.labels():
            sampler.sample()
            if time.monotonic() > deadline:
                raise SystemExit(f"timed out waiting for {ready!r}")
            time.sleep(SAMPLE_SECONDS)
        sampler.run_for(args.settle)
        result = sampler.finish()
        size = next((w["size"] for w in ui_drive.hypr("clients") if w["pid"] == window.pid), None)
        result["window"] = size
        return result


def game_env(home, runtime):
    env = {k: v for k, v in os.environ.items()
           if not k.startswith(("ROT_", "EGUI_", "MANGOHUD", "WAYLAND_", "HYPRLAND_", "XDG_"))
           and k not in ("DISPLAY", "XAUTHORITY")}
    env.update(private_env(home))
    env["XDG_RUNTIME_DIR"] = str(runtime)
    if os.path.exists(ui_drive.NVIDIA_ICD):
        env["VK_DRIVER_FILES"] = ui_drive.NVIDIA_ICD
    return env


def measure_game(args, application, home, log):
    """Run a built game in a private headless gamescope and measure the game process."""
    runtime = ROOT / "target/tmp/rt"
    # A Unix socket path holds at most 107 bytes; leave room for gamescope's suffixes.
    if len(str(runtime / "gamescope-0")) > 100:
        raise SystemExit(f"{runtime} is too long for a Wayland socket path")
    shutil.rmtree(runtime, ignore_errors=True)
    runtime.mkdir(mode=0o700, parents=True)
    width, height = GAME_SIZE
    argv = ["gamescope", "--backend", "headless", "-W", width, "-H", height, "-w", width, "-h", height,
            "--", str(application)]
    with open(log, "wb") as output:
        scope = subprocess.Popen(argv, env=game_env(home, runtime), cwd=application.parent,
                                 stdout=output, stderr=subprocess.STDOUT, start_new_session=True)
    try:
        deadline, game = time.monotonic() + 30, None
        while game is None and time.monotonic() < deadline:
            for pid in descendants(scope.pid):
                try:
                    if Path(f"/proc/{pid}/exe").resolve() == application.resolve():
                        game = pid
                except OSError:
                    pass
            time.sleep(0.02)
        if game is None:
            raise SystemExit(f"the game did not start under gamescope; see {log}")
        sampler = Sampler(game)
        sampler.run_for(args.game_settle)
        return sampler.finish()
    finally:
        os.killpg(scope.pid, signal.SIGTERM)
        try:
            scope.wait(timeout=10)
        except subprocess.TimeoutExpired:
            os.killpg(scope.pid, signal.SIGKILL)
            scope.wait()
        shutil.rmtree(runtime, ignore_errors=True)


# --- setup --------------------------------------------------------------------
def create_projects(args, work):
    """New Project in a private hub, as a creator would: Empty and Basic 3D."""
    home = work / "setup-home"
    (home / "Projects").mkdir(parents=True, exist_ok=True)
    projects = {}
    for name, template in (("MemEmpty", "Empty"), ("MemBasic3D", "Basic 3D")):
        with editor(args, work / f"setup-{name}", home) as window:
            wait_label(window, "New Project…")
            window.click("New Project…")
            wait_label(window, "Create Project")
            window.text(name)
            window.click(template)
            window.click("Create Project")
            wait_label(window, "Hierarchy")
        scene = home / "Projects" / name / "scene.json"
        if not scene.is_file():
            raise SystemExit(f"New Project did not create {scene}")
        projects[name] = scene.parent
    return projects


def build_game(args, project, destination):
    env = {**{k: v for k, v in os.environ.items() if not k.startswith("ROT_")},
           **private_env(destination.parent / f"{destination.name}-home")}
    subprocess.run([args.editor, "--build", str(project), "--out", str(destination), "--json"],
                   env=env, check=True, stdout=subprocess.DEVNULL)
    application = destination / "application"
    if not application.is_file():
        raise SystemExit(f"build has no application: {destination}")
    return application


def machine(args):
    def run(*argv):
        try:
            output = subprocess.check_output(argv, text=True, stderr=subprocess.STDOUT)
            return output.strip().partition("\n")[0]  # A clean git status prints nothing.
        except (OSError, subprocess.CalledProcessError):
            return None
    cpu = next((line.split(":", 1)[1].strip() for line in Path("/proc/cpuinfo").read_text().splitlines()
                if line.startswith("model name")), None)
    memory = kib_fields(Path("/proc/meminfo").read_text(), ("MemTotal",))["MemTotal"]
    return {"commit": run("git", "-C", str(ROOT), "rev-parse", "--short=8", "HEAD"),
            "dirty": bool(run("git", "-C", str(ROOT), "status", "--porcelain", "--untracked-files=no")),
            "kernel": platform.release(), "cpu": cpu, "memory_mib": mib(memory),
            "gpu": run("nvidia-smi", "--query-gpu=name,driver_version", "--format=csv,noheader"),
            "gamescope": run("gamescope", "--version"), "editor": args.editor,
            "build": "release, rot-editor with the inspection feature"}


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--editor", default=str(ROOT / "target/release/rot-editor"))
    parser.add_argument("--out", default=str(ROOT / "target/tmp/memory"))
    parser.add_argument("--trials", type=int, default=5, help="cold and warm trials per scenario")
    parser.add_argument("--settle", type=float, default=10, help="editor seconds after ready")
    parser.add_argument("--game-settle", type=float, default=15, help="game seconds after start")
    parser.add_argument("--only", nargs="*", choices=SCENARIOS, default=list(SCENARIOS))
    parser.add_argument("--keep", action="store_true", help="keep target/tmp/memory")
    args = parser.parse_args()
    work = Path(args.out).absolute()
    shutil.rmtree(work, ignore_errors=True)
    work.mkdir(parents=True)
    before = ui_drive.desktop()
    report = {"machine": machine(args), "sample_seconds": SAMPLE_SECONDS, "settle_seconds": args.settle,
              "game_settle_seconds": args.game_settle, "game_size": "x".join(GAME_SIZE), "scenarios": {}}
    projects = create_projects(args, work)
    games = {}
    if "player-empty" in args.only:
        games["player-empty"] = build_game(args, projects["MemEmpty"], work / "build-empty")
    if "game-basic3d" in args.only:
        games["game-basic3d"] = build_game(args, projects["MemBasic3D"], work / "build-basic3d")

    def run(name, state, home, index):
        out = work / name / f"{state}-{index}"
        if name == "hub":
            return measure_editor(args, out, home, None, "New Project…")
        if name == "basic3d":
            project = home / "project"
            if not project.exists():
                shutil.copytree(projects["MemBasic3D"], project)
            return measure_editor(args, out, home, project / "scene.json", "Cube")
        out.mkdir(parents=True, exist_ok=True)
        return measure_game(args, games[name], home, out / "game.log")

    for name in args.only:
        trials = {"cold": [], "warm": []}
        warm_home = work / name / "warm-home"
        run(name, "prime", warm_home, 0)
        for index in range(args.trials):
            trials["cold"].append(run(name, "cold", work / name / f"cold-home-{index}", index))
            trials["warm"].append(run(name, "warm", warm_home, index))
            print(f"{name} {index}: cold {trials['cold'][-1]['peak_rss_mib']} "
                  f"warm {trials['warm'][-1]['peak_rss_mib']} MiB", file=sys.stderr, flush=True)
        report["scenarios"][name] = {
            state: {"trials": runs, **{metric: summarize(runs, metric) for metric in
                                      ("peak_rss_mib", "high_water_rss_mib", "pss_mib", "sampled_peak_rss_mib")}}
            for state, runs in trials.items()}
    if ui_drive.desktop() != before:
        print("warning: the active workspace or window changed during the run", file=sys.stderr)
    if not args.keep:
        shutil.rmtree(work, ignore_errors=True)
    print(json.dumps(report, indent=1))
    print(table(report), file=sys.stderr)


if __name__ == "__main__":
    main()
