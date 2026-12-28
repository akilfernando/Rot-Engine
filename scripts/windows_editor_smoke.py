#!/usr/bin/env python3
"""Check a private Windows editor ZIP on the hosted Windows desktop."""

from __future__ import annotations

import argparse
from contextlib import contextmanager
import csv
import hashlib
import json
import os
from pathlib import Path, PureWindowsPath
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import time
import zipfile

import editor_windows
import package_app
import package_editor


SCENES = ("button-counter", "button-counter-tally")
GAME_NOTICES = "THIRD_PARTY_NOTICES.txt"
GAME_FILES = {"LICENSE-APACHE", "LICENSE-MIT", GAME_NOTICES, "app.json", "application.exe",
              "scene.rotscene", "scenes-in-build.json", "scenes/1/app.json", "scenes/1/scene.rotscene"}
GAME_DIRECTORIES = {"assets", "scenes", "scenes/1", "scenes/1/assets"}
EXES = {name + ".exe" for name in package_editor.BINARIES}
KIT_FILES = EXES | set(package_editor.WINDOWS_DOCUMENTS) | {"SUPPLEMENTAL_NOTICES.txt"} | {
    f"{package_editor.SAMPLE_DESTINATION}/{name}" for name in package_editor.SAMPLE_FILES
}
ROOT_NAME = package_editor.ARCHIVE_ROOT
TICKS = 187
WINDOWS_UNAVAILABLE_MCP_COMMANDS = {
    "scene_save", "scene_persistence_inspect", "asset_import", "asset_refresh",
    "asset_texture_settings", "asset_import_scale", "terrain_create", "terrain_sculpt",
}


def check(condition: bool, message: str) -> None:
    if not condition:
        raise ValueError(message)


def digest(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def audit_archive(archive: Path, destination: Path, *, source_revision: str, target: str,
                  lock_sha256: str | None = None) -> tuple[Path, dict]:
    """Extract a verified candidate into a new destination and return the kit root."""
    check(target in editor_windows.TARGETS, "expected a supported Windows target")
    check(bool(re.fullmatch(r"[0-9a-f]{40}|[0-9a-f]{64}", source_revision)), "expected a full Git revision")
    check(len(KIT_FILES) == 20, "expected 20 declared kit payloads")
    destination = destination.absolute()
    package_app.reject_link_ancestors(destination)
    with zipfile.ZipFile(archive) as zipped:
        entries = zipped.infolist()
        names = {f"{ROOT_NAME}/{name}" for name in KIT_FILES | {"manifest.json"}}
        check(len(entries) == len(names) and {entry.filename for entry in entries} == names,
              "ZIP has missing, extra, duplicate or unsafe member names")
        for entry in entries:
            mode = stat.S_IFMT(entry.external_attr >> 16)
            special = entry.external_attr & (0x10 | stat.FILE_ATTRIBUTE_REPARSE_POINT)
            check(mode in (0, stat.S_IFREG) and not special, f"ZIP member is not a regular file: {entry.filename}")
        meta_name = f"{ROOT_NAME}/manifest.json"
        check(zipped.getinfo(meta_name).file_size <= 1024 * 1024, "oversized kit manifest")
        meta_bytes = zipped.read(meta_name)
        manifest = json.loads(meta_bytes)
        check(manifest["schema"] == 1 and manifest["application"] == "rot-editor"
              and manifest["kind"] == "private-editor-candidate" and manifest["target"] == target,
              "unexpected kit identity, schema or target")
        build = manifest["build"]
        check(build["source_revision"] == source_revision and build.get("target", target) == target
              and build["profile"] == "release", "unexpected build revision, target or profile")
        recorded_lock = build["cargo_lock_sha256"]
        check(bool(re.fullmatch(r"[0-9a-f]{64}", recorded_lock))
              and (lock_sha256 is None or lock_sha256 == recorded_lock), "unexpected Cargo.lock digest")
        rows = manifest["files"]
        files = {row["path"]: row for row in rows}
        check(set(files) == KIT_FILES and len(rows) == len(files), "manifest must describe every payload exactly once")
        check(set(build["artifacts"]) == set(package_editor.BINARIES) and set(manifest["pe"]) == EXES,
              "manifest does not describe the three packaged executables")
        for name, artifact in build["artifacts"].items():
            filename = name + ".exe"
            file = files[filename]
            check(artifact["executable"] == f"{target}/release/{filename}"
                  and artifact["source"] == f"crates/{name}/src/main.rs"
                  and artifact["package_id"].startswith(f"path:crates/{name}#")
                  and artifact["features"] == (["default"] if name == "rot-player" else [])
                  and artifact["profile"] == editor_windows.RELEASE_PROFILE
                  and (artifact["bytes"], artifact["sha256"]) == (file["bytes"], file["sha256"])
                  and manifest["pe"][filename]["machine"] == "AMD64"
                  and manifest["pe"][filename]["format"] == "PE32+", f"unexpected build receipt for {filename}")
        destination.mkdir()
        kit = destination / ROOT_NAME
        try:
            for name, file in sorted(files.items()):
                info = zipped.getinfo(f"{ROOT_NAME}/{name}")
                check(info.file_size == file["bytes"] > 0, f"size mismatch: {name}")
                path = kit / name
                path.parent.mkdir(parents=True, exist_ok=True)
                with zipped.open(info) as source, path.open("xb") as output:
                    shutil.copyfileobj(source, output)
                check(digest(path) == file["sha256"], f"digest mismatch: {name}")
            (kit / "manifest.json").write_bytes(meta_bytes)
        except BaseException:
            shutil.rmtree(destination)
            raise
    return kit, manifest


def mcp_projects(kit: Path, run) -> list[dict]:
    requests = [
        {"id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18",
         "clientInfo": {"name": "Windows Editor Package Smoke", "version": "1"}, "capabilities": {}}},
        {"method": "notifications/initialized"},
        {"id": 2, "method": "tools/list", "params": {}},
        {"id": 3, "method": "tools/call", "params": {"name": "rot_tools", "arguments": {"action": "list"}}},
        # Simulate a cached command name without granting access or supplying save guards.
        {"id": 4, "method": "tools/call", "params": {"name": "scene_save", "arguments": {}}},
        {"id": 5, "method": "tools/call", "params": {"name": "project_list", "arguments": {}}},
    ]
    stdin = "".join(json.dumps({"jsonrpc": "2.0", **request}) + "\n" for request in requests)
    result = run(kit / "rot-mcp.exe", stdin=stdin)
    replies = [json.loads(line) for line in result.stdout.splitlines()]
    check([reply.get("id") for reply in replies] == [1, 2, 3, 4, 5]
          and all(reply.get("jsonrpc") == "2.0" and "result" in reply for reply in replies),
          "unexpected MCP STDIO responses")
    init, listed, additional, save, projects = (reply["result"] for reply in replies)
    check(init["serverInfo"]["name"] == "rot-mcp" and init["protocolVersion"] == "2025-06-18",
          "the packaged adapter did not initialize")
    direct_names = {tool["name"] for tool in listed["tools"]}
    catalog = additional["structuredContent"]
    check(catalog["ok"] is True, "MCP additional command listing failed")
    additional_names = {tool["name"] for tool in catalog["result"]["tools"]}
    unavailable = WINDOWS_UNAVAILABLE_MCP_COMMANDS & (direct_names | additional_names)
    check(not unavailable, f"Windows MCP advertised unavailable commands: {', '.join(sorted(unavailable))}")
    check({"scene_inspect", "project_list", "scene_model_place"} <= direct_names
          and "creation_build_request" in additional_names, "Windows MCP omitted supported commands")
    reply = save["structuredContent"]
    error = reply.get("error", {})
    message = error.get("message", "")
    check(save["isError"] is True and reply["ok"] is False and error.get("code") == "unsupported_platform"
          and isinstance(message, str) and {"file", "save"} <= set(re.findall(r"\w+", message.lower())),
          "Windows MCP scene_save did not hand off to File > Save")
    reply = projects["structuredContent"]
    check(reply["ok"] is True and isinstance(reply["result"]["projects"], list), "MCP project discovery failed")
    return reply["result"]["projects"]


def object_transform(scene: dict, object_id: str) -> dict:
    selected = [obj["transform"] for obj in scene["objects"] if obj["id"] == object_id]
    check(len(selected) == 1, f"expected one object with ID {object_id}")
    return selected[0]


def game_inventory(game: Path) -> dict[str, str]:
    files = {}
    for path in game.rglob("*"):
        name = path.relative_to(game).as_posix()
        mode = package_app.reject_link(path).st_mode
        if stat.S_ISDIR(mode) and name in GAME_DIRECTORIES:
            continue
        check(stat.S_ISREG(mode) and name in GAME_FILES, f"unexpected built game entry: {name}")
        files[name] = digest(path)
    check(set(files) == GAME_FILES, "unexpected built game payload")
    return files


def write_press_frames(path: Path, count: int) -> int:
    frames = [{} for _ in range(1 + 12 * count)]
    for frame in range(1, len(frames), 12):
        frames[frame] = {"press": {"type": "button", "held": True, "pressed": True, "released": False}}
        frames[frame + 1] = {"press": {"type": "button", "held": False, "pressed": False, "released": True}}
    path.write_text(json.dumps(frames), encoding="utf-8")
    return len(frames)


def verify_replay(result: subprocess.CompletedProcess, count: int, frames: int) -> None:
    report = json.loads(result.stdout)
    tally = count == 3
    expected = SCENES[1] if tally else SCENES[0]
    inputs = report["input"]
    check(report["mode"] == "creation" and report["scene_id"] == expected
          and inputs["origin"] == "programmatic" and inputs["ended"] == "ticks"
          and inputs["supplied_frames"] == frames and inputs["neutral_tail_ticks"] + frames == TICKS,
          f"{count} presses did not finish the replay in {expected}")
    scene = report["runtime_scene"]
    height = object_transform(scene, "marker")["translation"][1]
    scale = object_transform(scene, "tally" if tally else "counter")["scale"][0]
    check(height == 1.0 + 0.5 * count and scale == 0.5 + 0.25 * count,
          f"{count} presses produced an unexpected Marker height or count indicator scale")
    logs = result.stderr.splitlines()
    counter = [float(match[1]) for line in logs if (match := re.fullmatch(r"\[Script\]\[counter\] (\d+(?:\.\d+)?)", line))]
    check(counter == list(range(1, count + 1)), f"unexpected Counter log values for {count} presses")
    if tally:
        check("[Script][counter] Door open" in logs and "[Script][marker] Marker kept at 2.50 after 3 rises" in logs,
              "Tally did not log the carried Marker and Counter transition")
        values = [line.removeprefix("[Script][tally] ") for line in logs if line.startswith("[Script][tally] ")]
        check(len(values) == 2 and values[0] == "Presses carried over" and float(values[1]) == 3,
              "Tally did not log the carried count of three")
    else:
        check(not any(line.startswith("[Script][tally] ") for line in logs), "Tally ran after just two presses")


def exercise_cli(kit: Path, manifest: dict, work: Path, run, *, game_notices_sha256: str) -> Path:
    """Build and replay using an injected CLI runner. Removes the disposable kit."""
    work = work.absolute()
    kit = kit.absolute()
    check(kit.name == ROOT_NAME and kit != work and kit.is_relative_to(work), "expected a disposable extracted kit")
    package_app.reject_link_ancestors(kit)
    scene = kit / package_editor.SAMPLE_DESTINATION / "counter.scene.json"
    for name, heading in (("rot-editor", "Rot Engine Editor"), ("rot-player", "Rot Engine Player")):
        check(heading in run(kit / f"{name}.exe", "--help").stdout, f"unexpected {name} program")
    check(mcp_projects(kit, run) == [], "the isolated adapter found an unrelated project")
    data = json.loads(scene.read_bytes())
    marker = object_transform(data["scene"], "marker")["translation"]
    check(marker == [-3.5, 0.5, 0.0], "unexpected authored Marker position")
    marker[1] = 1.0
    scene.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")
    edited = digest(scene)
    built = work / "First build Ω"
    args = ("--build", scene.parent, "--out", built, "--json")
    report = json.loads(run(kit / "rot-editor.exe", *args).stdout)
    check(report["format"] == "folder" and report["development"] is False and report["scenes"] == 2
          and report["files"] == len(GAME_FILES) and not report.get("warnings"), "unexpected game build report")
    catalog = json.loads((built / "scenes-in-build.json").read_bytes())
    check(catalog == {"version": 1, "scenes": [
        {"scene_id": SCENES[0], "file": "counter.scene.json", "manifest": "app.json"},
        {"scene_id": SCENES[1], "file": "tally.scene.json", "manifest": "scenes/1/app.json"},
    ]}, "unexpected game scene catalog")
    original = game_inventory(built)
    expected_player = manifest["build"]["artifacts"]["rot-player"]["sha256"]
    license_hashes = {item["path"]: item["sha256"] for item in manifest["files"]}
    check(original["application.exe"] == expected_player, "the built player differs from the packaged player")
    check(all(original[name] == license_hashes[name] for name in ("LICENSE-APACHE", "LICENSE-MIT"))
          and original[GAME_NOTICES] == game_notices_sha256, "the built game has incorrect notices or licenses")
    failure = json.loads(run(kit / "rot-editor.exe", *args, expect=4).stdout)["error"]
    check(failure["code"] == "destination_occupied" and failure["exit"] == 4
          and game_inventory(built) == original and not list(work.glob(".rot-build-*")),
          "building into an occupied destination did not preserve the first build")
    moved = work / "Other location 雪"
    check(not moved.exists() and not moved.is_symlink(), "relocation destination already exists")
    built.rename(moved)
    check(digest(scene) == edited, "building modified the edited source scene")
    shutil.rmtree(kit)
    check(not kit.exists() and not scene.exists() and not built.exists()
          and game_inventory(moved) == original, "the moved game or its source isolation failed verification")
    for count in (2, 3):
        inputs = work / f"Presses {count}.json"
        frames = write_press_frames(inputs, count)
        result = run(moved / "application.exe", "--headless", "--ticks", str(TICKS), "--input-frames", inputs)
        verify_replay(result, count, frames)
    print("Verified the relocated player, two scenes, two and three presses, Marker at 2.50, and game notices.", flush=True)
    return moved


def require_hosted_windows() -> None:
    if (os.name != "nt" or os.getenv("GITHUB_ACTIONS") != "true"
            or os.getenv("RUNNER_ENVIRONMENT") != "github-hosted"):
        raise ValueError("the native window smoke requires the hosted Windows GitHub Actions desktop")


def native_env(profile: Path, icd: Path) -> dict[str, str]:
    require_hosted_windows()
    system = Path(os.environ["SystemRoot"])
    system32 = system / "System32"
    home, local, roaming, temp = (profile / name for name in ("Home", "Local", "Roaming", "Temp"))
    for path in (home, local, roaming, temp):
        path.mkdir()
    account = subprocess.check_output([system32 / "whoami.exe", "/user", "/fo", "csv", "/nh"],
                                      text=True, timeout=15)
    sid = next(csv.reader(account.splitlines()))[-1]
    check(bool(re.fullmatch(r"S-1(?:-\d+)+", sid)), "could not establish the runner's user SID")
    subprocess.run([system32 / "icacls.exe", local, "/inheritance:r", "/grant:r", f"*{sid}:(OI)(CI)F"],
                   check=True, stdout=subprocess.DEVNULL, timeout=15)
    # Build an allowlisted child environment without inheriting the runner's credentials or tools.
    return {"SystemRoot": str(system), "WINDIR": str(system), "SystemDrive": system.drive,
            "ComSpec": str(system32 / "cmd.exe"), "PATH": os.pathsep.join(map(str, (system32, system))),
            "USERPROFILE": str(home), "HOME": str(home), "LOCALAPPDATA": str(local), "APPDATA": str(roaming),
            "TEMP": str(temp), "TMP": str(temp), "VK_DRIVER_FILES": str(icd),
            "ROT_EDITOR_STATE": str(local / "editor.json"), "ROT_RECOVERY_DIR": str(local / "Recovery"),
            "ROT_EDITOR_MUTE_AUDIO": "1"}


def copy_driver_fixture(loader: Path, icd: Path, destination: Path) -> tuple[Path, Path]:
    check(loader.name.casefold() == "vulkan-1.dll" and icd.name.casefold() == "vk_swiftshader_icd.json"
          and loader.parent == icd.parent, "expected the hosted Chrome Vulkan loader and SwiftShader ICD")
    data = json.loads(icd.read_bytes())
    library = PureWindowsPath(data["ICD"]["library_path"])
    check(library.parts == ("vk_swiftshader.dll",), "unexpected SwiftShader library in the hosted ICD")
    destination.mkdir()
    fixture_loader = destination / loader.name
    fixture_icd = destination / icd.name
    shutil.copyfile(loader, fixture_loader)
    shutil.copyfile(icd.parent / library.name, destination / library.name)
    shutil.copyfile(icd, fixture_icd)
    return fixture_loader, fixture_icd


@contextmanager
def adjacent_loader(loader: Path, program: Path):
    temporary = program.with_name("vulkan-1.dll")
    destination = temporary.open("xb")
    try:
        with destination, loader.open("rb") as source:
            shutil.copyfileobj(source, destination)
        yield
    finally:
        temporary.unlink()


def native_runner(cwd: Path, env: dict[str, str]):
    require_hosted_windows()

    def run(program: Path, *args, expect=0, stdin=None):
        stdio = {"stdin": subprocess.DEVNULL} if stdin is None else {"input": stdin}
        result = subprocess.run([program, *args], cwd=cwd, env=env, capture_output=True,
                                encoding="utf-8", errors="replace", timeout=120, **stdio)
        check(result.returncode == expect,
              f"{program.name} exited {result.returncode}, expected {expect}\n{result.stderr[-2500:]}")
        return result
    return run


def native_editor(kit: Path, cwd: Path, env: dict[str, str], loader: Path, run) -> None:
    require_hosted_windows()
    import ctypes as c
    from ctypes import wintypes as w

    user = c.WinDLL("user32", use_last_error=True)
    callback = c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
    user.EnumWindows.argtypes, user.EnumWindows.restype = [callback, w.LPARAM], w.BOOL
    user.IsWindowVisible.argtypes, user.IsWindowVisible.restype = [w.HWND], w.BOOL
    user.GetWindow.argtypes, user.GetWindow.restype = [w.HWND, w.UINT], w.HWND
    user.GetWindowTextLengthW.argtypes, user.GetWindowTextLengthW.restype = [w.HWND], c.c_int
    user.GetWindowThreadProcessId.argtypes = [w.HWND, c.POINTER(w.DWORD)]
    user.GetWindowThreadProcessId.restype = w.DWORD
    user.PostMessageW.argtypes, user.PostMessageW.restype = [w.HWND, w.UINT, w.WPARAM, w.LPARAM], w.BOOL

    def owner(hwnd):
        pid = w.DWORD()
        return pid.value if user.GetWindowThreadProcessId(hwnd, c.byref(pid)) else 0

    program = kit / "rot-editor.exe"
    scene = kit / package_editor.SAMPLE_DESTINATION / "counter.scene.json"
    authored = digest(scene)
    check(mcp_projects(kit, run) == [], "the fresh profile already has discoverable editors")
    log_path = cwd / "editor.log"
    with adjacent_loader(loader, program), log_path.open("wb") as log:
        process = subprocess.Popen([program, "--scene", scene], cwd=cwd, env=env,
                                   stdin=subprocess.DEVNULL, stdout=log, stderr=subprocess.STDOUT)
        try:
            windows = []

            @callback
            def remember(hwnd, _):
                if (owner(hwnd) == process.pid and user.IsWindowVisible(hwnd)
                        and user.GetWindowTextLengthW(hwnd) and not user.GetWindow(hwnd, 4)):  # GW_OWNER
                    windows.append(hwnd)
                return True

            deadline = time.monotonic() + 90
            projects = []
            while process.poll() is None and time.monotonic() < deadline:
                windows.clear()
                user.EnumWindows(remember, 0)
                if windows:
                    projects = mcp_projects(kit, run)
                    if projects:
                        break
                time.sleep(0.25)
            check(process.poll() is None and len(projects) == 1 and len(windows) == 1,
                  "the release editor did not expose one visible window and one discoverable project")
            project = projects[0]
            check(project["id"] == str(process.pid) and project["connected"] is False
                  and Path(project["project"]).samefile(scene.parent) and Path(project["scene"]).samefile(scene),
                  "the adapter did not discover the exact extracted project in the launched editor")
            hwnd = windows[0]
            check(process.poll() is None and owner(hwnd) == process.pid, "the editor no longer owns its window")
            if not user.PostMessageW(hwnd, 0x0010, 0, 0):  # WM_CLOSE, sent only to the verified editor window.
                raise c.WinError(c.get_last_error())
            check(process.wait(timeout=30) == 0, "the release editor did not close cleanly")
        except Exception as exc:
            tail = log_path.read_bytes()[-2500:].decode("utf-8", errors="replace")
            raise ValueError(f"{exc}\n{tail}") from exc
        finally:
            if process.poll() is None:
                process.kill()
                process.wait(timeout=10)
    check(digest(scene) == authored, "opening and closing the editor changed the scene")
    print("Verified a visible editor window, exact MCP project discovery without connecting, and graceful close.", flush=True)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("--source-revision", required=True)
    parser.add_argument("--target", choices=(editor_windows.MSVC,), required=True)
    parser.add_argument("--loader", type=Path, required=True)
    parser.add_argument("--icd", type=Path, required=True)
    args = parser.parse_args()
    try:
        require_hosted_windows()
        archive = args.archive.resolve(strict=True)
        original = digest(archive)
        with (tempfile.TemporaryDirectory(prefix="Rot Création 雪 ", dir=os.environ["RUNNER_TEMP"]) as scratch,
              tempfile.TemporaryDirectory(prefix="rot-editor-smoke-", dir=os.environ["LOCALAPPDATA"]) as profile):
            work = Path(scratch).absolute()
            cwd = work / "Unrelated directory"
            cwd.mkdir()
            kit, manifest = audit_archive(archive, work / "Extracted kit", source_revision=args.source_revision,
                                          target=args.target, lock_sha256=digest(package_app.ROOT / "Cargo.lock"))
            print("Verified 20 ZIP payloads, three release executables, and the source and lock identities.", flush=True)
            loader, icd = copy_driver_fixture(args.loader.absolute(), args.icd.absolute(), work / "Private driver")
            env = native_env(Path(profile).absolute(), icd)
            run = native_runner(cwd, env)
            native_editor(kit, cwd, env, loader, run)
            moved = exercise_cli(kit, manifest, work, run,
                                 game_notices_sha256=digest(package_app.ROOT / "packaging" / "GAME-NOTICES.txt"))
            player = moved / "application.exe"
            before = game_inventory(moved)
            with adjacent_loader(loader, player):
                result = run(player, "--frames", "48")
            logs = list(Path(env["APPDATA"]).rglob("player.log"))
            check("[Log]" in result.stderr and any("Game: " in path.read_text(encoding="utf-8") for path in logs),
                  "the bounded window did not write its startup log in the disposable profile")
            check(game_inventory(moved) == before, "the native smoke changed the moved game")
            print("The moved player ran for a bounded window with the private SwiftShader fixture.", flush=True)
        check(digest(archive) == original, "the input ZIP changed during the smoke")
    except (KeyError, OSError, TypeError, ValueError, subprocess.SubprocessError, zipfile.BadZipFile) as exc:
        print(f"Windows editor smoke: {exc}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
