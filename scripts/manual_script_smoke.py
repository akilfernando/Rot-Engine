"""Make a Visual Script from the Assets menu in a private project. No agent or file picker."""
from contextlib import ExitStack
import argparse
import json
import os
from pathlib import Path
import shutil

from mcp_sessions_smoke import ROOT, WindowsEditor, wait_until, windows_profile
from ui_drive import Editor

NAME = "Spinner"
FILE = NAME + ".vscript"


def control(editor, label, *, left=False, top=False, right=False, role=None):
    def hit():
        matches = [n for n in editor.nodes() if n[2] == label and n[3]
                   and (role is None or n[1] == role)]
        if not matches:
            return None
        if left:
            return min(matches, key=lambda n: n[3][0])
        if right:
            return max(matches, key=lambda n: n[3][0])
        if top:
            return min(matches, key=lambda n: n[3][1])
        assert len(matches) == 1, (label, matches)
        return matches[0]
    try:
        return wait_until(hit)
    except AssertionError:
        print("Missing control", label, flush=True)
        raise


def center(node):
    x0, y0, x1, y1 = node[3]
    return f"{(x0 + x1) / 2},{(y0 + y1) / 2}"


def value_of(editor, label):
    """The number a named control holds, or None while it is absent or not a number."""
    for _, node in editor.tree()[2][0]:
        props = node[-1] if isinstance(node[-1], dict) else {}
        if props.get("label") == label and "value" in props:
            try:
                return float(props["value"])
            except (TypeError, ValueError):
                return None
    return None


def press(editor, label, **kwargs):
    pos = center(control(editor, label, **kwargs))
    editor.pointer("down", pos)
    editor.pointer("up", pos)


def check_attachment(scene, asset_id):
    objects = json.loads(scene.read_bytes())["scene"]["objects"]
    ground, = [obj for obj in objects if obj["id"] == "ground"]
    scripts = [c for c in ground["components"] if c["type"] == "script"]
    assert len(scripts) == 1 and scripts[0]["binding"]["source_id"] == asset_id, scripts


def open_scene(editor):
    if os.name != "nt":
        assert editor._window()["workspace"]["id"] == 2
        assert Path(f"/proc/{editor.pid}/exe").samefile(editor.binary)
        editor.resize(1280, 800)
    editor.wait_for("Hierarchy", 30)
    if "Not Now" in editor.labels():
        editor.click("Not Now")


def select_ground(editor):
    # In a compact layout, the Hierarchy and Inspector share a tab group.
    if "Ground" not in editor.labels():
        press(editor, "Hierarchy", role="button")
    press(editor, "Ground", left=True, role="button")
    if "Mesh Renderer" not in editor.labels():
        press(editor, "Inspector", role="button")
    editor.wait_for("Mesh Renderer")


def close_minimized(editor, scene, original):
    """Exercise the hosted Windows editor's own window while the scene is dirty."""
    import ctypes as c
    from ctypes import wintypes as w
    import subprocess
    import time

    if os.name != "nt" or os.getenv("GITHUB_ACTIONS") != "true":
        raise RuntimeError("The minimized-window check needs the Windows CI desktop.")
    process = editor.process
    window = int(subprocess.check_output(
        ["powershell.exe", "-NoLogo", "-NoProfile", "-NonInteractive", "-Command",
         f"(Get-Process -Id {process.pid} -ErrorAction Stop).MainWindowHandle.ToInt64()"],
        text=True, creationflags=subprocess.CREATE_NO_WINDOW, timeout=90).strip())
    user = c.WinDLL("user32", use_last_error=True)
    user.GetWindowThreadProcessId.argtypes = [w.HWND, c.POINTER(w.DWORD)]
    user.GetWindowThreadProcessId.restype = w.DWORD
    user.IsIconic.argtypes = [w.HWND]
    user.IsIconic.restype = w.BOOL
    user.PostMessageW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM]
    user.PostMessageW.restype = w.BOOL

    def check_owner():
        pid = w.DWORD()
        if (process.poll() is not None or not window
                or not user.GetWindowThreadProcessId(window, c.byref(pid))
                or pid.value != process.pid):
            raise RuntimeError("The test editor no longer owns the window.")

    def post(message, command=0):
        check_owner()
        if not user.PostMessageW(window, message, command, 0):
            raise c.WinError(c.get_last_error())

    def minimized():
        check_owner()
        return bool(user.IsIconic(window))

    wm_close, wm_syscommand = 0x0010, 0x0112
    sc_minimize, sc_restore = 0xF020, 0xF120
    post(wm_syscommand, sc_minimize)
    wait_until(minimized)
    for _ in range(2):
        post(wm_close)
        # Leave time for separate logic-only passes. Inspect the prompt after restore.
        time.sleep(0.5)
        assert minimized()
        assert scene.read_bytes() == original
    post(wm_syscommand, sc_restore)
    wait_until(lambda: not minimized())
    print("Posted two Close requests to the minimized Windows editor.", flush=True)


def create(editor, scene, *, native_close=False):
    open_scene(editor)
    tally = scene.parent / "tally.scene.json"
    original, second = scene.read_bytes(), tally.read_bytes()
    script = scene.parent / "Assets" / FILE
    sidecar = script.with_suffix(".vscript.rotmeta")
    assert not script.exists() and not sidecar.exists()

    press(editor, "Assets", top=True)
    editor.wait_for("Import…")
    editor.pointer("move", center(control(editor, "Create", right=True, role="button")))
    editor.wait_for("Visual Script…")
    editor.shot("manual-menu")
    press(editor, "Visual Script…")
    editor.wait_for("Create Visual Script")
    editor.shot("manual-name")
    print("Focus on opening", editor.focused(), flush=True)
    editor.text(NAME)
    editor.wait_for(NAME)
    editor.key("Enter")
    wait_until(lambda: script.is_file() and sidecar.is_file(), 30)
    editor.wait_for("Assets/" + FILE, 30)
    editor.wait_for("Visual Script · Ready")
    asset_id = json.loads(sidecar.read_bytes())["id"]
    speed, = json.loads(script.read_bytes())["variables"]
    assert speed == {"name": "speed", "value": 45}
    assert scene.read_bytes() == original and tally.read_bytes() == second
    editor.shot("manual-created")
    print("Created and selected", FILE, asset_id, flush=True)

    select_ground(editor)
    editor.click("Add Component")
    editor.wait_for("Script")
    editor.text("Script")
    wait_until(lambda: "Foliage" not in editor.labels())
    editor.shot("manual-choose")
    press(editor, "Script", right=True, role="button")
    # The new ID can sort below the visible rows on a short Windows desktop.
    # Use the script search, then select its unambiguous result.
    editor.wait_for("Choose Script")
    editor.text(NAME)
    editor.wait_for(NAME)
    wait_until(lambda: len([n for n in editor.nodes() if n[2] == FILE and n[1] == "button"]) > 1)
    editor.shot("manual-script-result")
    editor.key("Enter")
    editor.wait_for("speed")
    editor.shot("manual-attached")
    if native_close:
        close_minimized(editor, scene, original)
    else:
        press(editor, "File", top=True)
        press(editor, "Exit Ctrl+Q")
    editor.wait_for("Save and Close")
    editor.wait_for("Discard and Close")
    editor.shot("manual-close")
    editor.key("Escape")
    wait_until(lambda: "Save and Close" not in editor.labels())
    editor.wait_for("speed")
    assert scene.read_bytes() == original and tally.read_bytes() == second
    print("Canceled closing a dirty scene. Both files are unchanged.", flush=True)
    press(editor, "File", top=True)
    press(editor, "Save Ctrl+S")
    wait_until(lambda: scene.read_bytes() != original)
    check_attachment(scene, asset_id)
    assert tally.read_bytes() == second
    editor.click("Play")
    editor.wait_for("Stop", 30)
    editor.shot("manual-play")
    editor.click("Stop")
    editor.wait_for("Play", 30)
    return asset_id


def interrupted_input(editor_path, out, env, driver):
    """Restart a disposable editor after a real checkpoint. Never ask it to save."""
    project = out / "Interrupted Counter"
    shutil.copytree(ROOT / "examples/content/button-counter", project)
    scene = project / "counter.scene.json"
    original = scene.read_bytes()
    recovery = out / "Draft Checkpoints"
    env = dict(env, ROT_RECOVERY_DIR=str(recovery))

    def checkpoint():
        for path in recovery.glob("**/checkpoint.json"):
            try:
                snapshot = json.loads(path.read_bytes())["snapshot"]
            except (FileNotFoundError, PermissionError):
                continue  # A newer checkpoint replaced this one.
            field = snapshot.get("field")
            if field and field["text"] == "7.234":
                return field
        return None

    with driver(editor_path, out / "Typing", scene, in_place=True, env=env, lease=180) as editor:
        open_scene(editor)
        if "Marker" not in editor.labels():
            press(editor, "Hierarchy", role="button")
        press(editor, "Marker", left=True, role="button")
        if "Position" not in editor.labels():
            press(editor, "Inspector", role="button")
        # The field is named for its row and axis; the number is its value.
        press(editor, "Position Y", role="spinButton")
        editor.key("ctrl+A")
        editor.text("1.25")
        editor.key("Enter")
        wait_until(lambda: value_of(editor, "Position Y") == 1.25, seconds=30)
        press(editor, "Position Y", role="spinButton")
        editor.key("ctrl+A")
        editor.text("7.234")
        # Still being typed: the field is a text input showing the text so far.
        editor.wait_for("7.234", 30)
        field = wait_until(checkpoint, seconds=30)
        assert field["target_id"] == "marker" and field["field"] == "Position Y", field
        assert field["original"] == "1.25" and field["check"] == "valid", field
        assert scene.read_bytes() == original
        editor.shot("draft")
    # Closing the inspection driver stops its own process without running File > Exit.
    with driver(editor_path, out / "Recover", scene, in_place=True, env=env, lease=180) as editor:
        editor.wait_for("Typing in Progress (Not Applied)", 30)
        editor.wait_for("Marker › Transform › Position Y", 30)
        editor.wait_for("7.234", 30)
        editor.wait_for("Value before typing: 1.25", 30)
        editor.shot("checkpoint")
        editor.click("Recover as New Scene")

        def recovered():
            # The file shows up before the editor has finished writing it, and
            # Windows refuses a read while the editor still holds it open.
            saved = next(project.glob("*Recovered*.json"), None)
            if saved is None:
                return None
            try:
                return json.loads(saved.read_bytes())["scene"]
            except (PermissionError, ValueError):
                return None

        restored = wait_until(recovered, seconds=30)
        marker, = [obj for obj in restored["objects"] if obj["id"] == "marker"]
        assert marker["transform"]["translation"][1] == 1.25
    assert scene.read_bytes() == original
    print("Recovered Marker Y at 1.25 with 7.234 listed separately and original unchanged", flush=True)


def exercise(editor_path, out, *, native_close=False):
    out.mkdir(parents=True)
    project = out / "Button Counter"
    shutil.copytree(ROOT / "examples/content/button-counter", project)
    scene = project / "counter.scene.json"
    with ExitStack() as stack:
        if os.name == "nt":
            driver, env = WindowsEditor, windows_profile(stack)
            env["ROT_EDITOR_MUTE_AUDIO"] = "1"
        else:
            driver = Editor
            private = out / "private"
            for subdir in ("runtime", "bin", "home", "config", "cache", "data", "state"):
                (private / subdir).mkdir(parents=True, mode=0o700)
            display = Path(os.environ["XDG_RUNTIME_DIR"]) / os.environ["WAYLAND_DISPLAY"]
            env = {"WAYLAND_DISPLAY": str(display), "XDG_RUNTIME_DIR": str(private / "runtime"),
                   "HOME": str(private / "home"), "PATH": str(private / "bin"),
                   "DBUS_SESSION_BUS_ADDRESS": "unix:path=" + str(private / "no-bus"),
                   "XDG_DATA_HOME": str(private / "data"), "XDG_STATE_HOME": str(private / "state"),
                   "XDG_CONFIG_HOME": str(private / "config"), "XDG_CACHE_HOME": str(private / "cache")}
            if drivers := os.environ.get("VK_DRIVER_FILES"):
                env["VK_DRIVER_FILES"] = drivers
        with driver(editor_path, out / "Editor", scene, in_place=True, env=env, lease=180) as editor:
            try:
                asset_id = create(editor, scene, native_close=native_close)
            except BaseException:
                # The editor's own output names a crash that the driver only sees as a dropped socket.
                log = editor.run / "editor.log"
                if log.exists():
                    print("--- editor.log, last 80 lines ---", flush=True)
                    print("\n".join(log.read_text(errors="replace").splitlines()[-80:]), flush=True)
                editor.dump_labels("failure")
                editor.shot("failure")
                raise
        with driver(editor_path, out / "Reopen", scene, in_place=True, env=env, lease=100) as editor:
            open_scene(editor)
            select_ground(editor)
            editor.wait_for("speed", 30)
            editor.wait_for(FILE, 30)
            check_attachment(scene, asset_id)
            editor.shot("manual-reopen")
        print("Manual Visual Script creation, attachment and reopen passed", flush=True)
        if native_close:
            interrupted_input(editor_path, out, env, driver)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("editor", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("--native-close", action="store_true", help="Windows CI only")
    args = parser.parse_args()
    exercise(args.editor.resolve(strict=True), args.out.absolute(), native_close=args.native_close)
