"""Exercise approvals, handoffs and guarded writes through real editor and rot-mcp processes."""
import argparse
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager, ExitStack
import csv
from hashlib import sha256
import json
from math import isclose
import os
from pathlib import Path
import shutil
import socket
from statistics import median
from struct import pack, unpack
import subprocess
import tempfile
import time
from unicodedata import category

import agent_provider_fixture as agent_fixture
from mcp_smoke import Adapter
from ui_drive import Editor, MODS

ROOT = Path(__file__).resolve().parents[1]
NORTH = "North Layout Assistant"
SOUTH = "South Layout Assistant"
DECLINED = "Declined Layout Assistant"
PROGRESS_ID = "platformer-progress-lua"
PROGRESS_SOURCE = "Assets/Scripts/progress.lua"
COUNTER_ID = "asset-b7c3e1a95d2f4a6c8e0b1d3f"
COUNTER_SOURCE = "Assets/Counter.vscript"
COUNTER_REVIEW = "Review Visual Script Change"
COUNTER_APPLY = "Apply Visual Script Change"
SCENE_OPEN_ASSISTANT = "Scene Open Assistant"


class WindowsEditor(Editor):
    def __enter__(self):
        self.run.mkdir(parents=True)
        with socket.socket() as reservation:
            reservation.bind(("127.0.0.1", 0))
            address = reservation.getsockname()
        editor_state = self.extra_env.get("ROT_EDITOR_STATE")
        if editor_state is None:
            state_dir = Path(self.extra_env["LOCALAPPDATA"]) / "Editor State"
            state_dir.mkdir(exist_ok=True)
            editor_state = str(state_dir / "editor.json")
        env = {
            **os.environ,
            **self.extra_env,
            "EGUI_INSPECTION": f"{address[0]}:{address[1]}",
            "ROT_EDITOR_STATE": editor_state,
            "ROT_RECOVERY_DIR": self.extra_env.get("ROT_RECOVERY_DIR", str(self.run / "recovery")),
        }
        self.log = (self.run / "editor.log").open("wb")
        self.process = subprocess.Popen([str(self.binary), "--scene", str(self.scene)],
                                        cwd=self.scene.parent, env=env,
                                        stdout=self.log, stderr=subprocess.STDOUT)
        try:
            until = time.monotonic() + 90
            while self.sock is None:
                assert self.process.poll() is None and time.monotonic() < until, self.log.name
                try:
                    self.sock = socket.create_connection(address, timeout=1)
                except OSError:
                    time.sleep(.15)
            self.sock.settimeout(30)
            assert self._exact(8) == b"eins\0\0\0\1"
            return self
        except BaseException:
            self.cleanup()
            # A startup crash shows only as an exited process; print the editor's own output.
            log = self.run / "editor.log"
            if log.exists():
                print("--- editor.log, last 80 lines ---", flush=True)
                print("\n".join(log.read_text(errors="replace").splitlines()[-80:]), flush=True)
            raise

    def cleanup(self):
        if self.sock:
            self.sock.close()
            self.sock = None
        if self.process.poll() is None:
            self.process.terminate()
            self.process.wait(timeout=10)
        self.log.close()


def windows_profile(stack):
    profile = Path(stack.enter_context(tempfile.TemporaryDirectory(
        prefix="rot-session-check-", dir=os.environ["LOCALAPPDATA"]
    )))
    names = {"APPDATA": "Roaming", "LOCALAPPDATA": "Local", "TEMP": "Temp", "TMP": "Temp"}
    env = {name: str(profile / folder) for name, folder in names.items()}
    for path in set(env.values()):
        Path(path).mkdir()
    who = subprocess.check_output(["whoami", "/user", "/fo", "csv", "/nh"], text=True)
    sid = next(csv.reader(who.splitlines()))[-1]
    assert sid.startswith("S-1-"), sid
    subprocess.run(["icacls", env["LOCALAPPDATA"], "/inheritance:r",
                    "/grant:r", f"*{sid}:(OI)(CI)F"], check=True)
    return env


def call(client, operation, args=None):
    return client.call(operation, args)["structuredContent"]


def call_extra(client, operation, args):
    return call(client, "rot_tools", {"action": "call", "name": operation, "arguments": args})


def success(reply):
    assert reply.get("ok") is True, reply
    return reply["result"]


def expect_error(reply, code=None):
    assert reply.get("ok") is False and "result" not in reply, reply
    if code is not None:
        assert reply.get("error", {}).get("code") == code, reply


def snapshot(client):
    return success(call(client, "scene_inspect"))


def guards(state):
    return {"expected_session_token": state["session_token"], "expected_revision": state["revision"]}


def selection(state):
    return state["active_object_id"], state["selected_count"], set(state["selected_object_ids"])


def current_object(client, object_id):
    page = snapshot(client)
    while True:
        obj = next((item for item in page["objects"] if item["id"] == object_id), None)
        if obj is not None:
            return obj
        follow = page["next_offset"]
        assert follow is not None, object_id
        page = success(call(client, "scene_inspect", {"offset": follow}))


def wait_until(fn, seconds=15):
    until = time.monotonic() + seconds
    while time.monotonic() < until:
        value = fn()
        if value:
            return value
        time.sleep(.15)
    raise AssertionError("Timed out waiting for the editor's response")


def menu(editor, category, prefix):
    # A pane title or heading can share a menu item's text, and the tree's
    # order is not fixed. Click only an item that appeared with the menu.
    before = {node[0] for node in editor.nodes()}
    editor.click(category)

    def item():
        nodes = editor.nodes()
        for node in nodes:
            if node[0] not in before and node[2].startswith(prefix):
                same = [other[0] for other in nodes if other[2] == node[2]]
                return node[2], same.index(node[0]) + 1
        return None

    label, nth = wait_until(item)
    editor.click(label, nth=nth)


def approval(editor, client, button, initial=None, *, capture=None):
    expect_error(initial if initial is not None else call(client, "scene_inspect"), "approval_required")

    def available():
        labels = editor.labels()
        if button in labels:
            return True
        if "Review Request…" in labels:
            editor.click("Review Request…")
        return False

    wait_until(available)
    time.sleep(.75)
    if capture is not None:
        editor.shot(capture)
    editor.click(button)
    if button == "Deny":
        expect_error(call(client, "scene_inspect"))
    else:
        wait_until(lambda: call(client, "scene_inspect").get("ok") is True)


def launch_client(stack, binary, editor, env, name, *, cwd=None):
    if os.name == "nt":
        client = Adapter.__new__(Adapter)
        client.next_id = 0
        process_env = {key: value for key, value in os.environ.items() if not key.startswith("ROT_")}
        client.process = subprocess.Popen([str(binary)], cwd=cwd or editor.scene.parent,
                                          env={**process_env, **env}, stdin=subprocess.PIPE,
                                          stdout=subprocess.PIPE, text=True, encoding="utf-8")
    else:
        client = Adapter(binary, editor.scene.parent, editor.run / "config")
    stack.callback(client.close)
    init = client.request("initialize", {"protocolVersion": "2025-06-18", "capabilities": {},
                                        "clientInfo": {"name": name, "version": "1"}})
    assert "result" in init, init
    client.notify("notifications/initialized")
    return client


def edit(client, object_id, transform, observed):
    return call(client, "scene_transform", {"object_id": object_id, "transform": transform,
                                            **guards(observed)})


def moved(transform, dx):
    return {**transform, "translation": [transform["translation"][0] + dx,
                                         *transform["translation"][1:]]}


def connection_panel(editor):
    if "Recent Activity" not in editor.labels():
        menu(editor, "Window", "AI Connection…")
    editor.wait_for("Recent Activity")


def row_button(editor, name, button):
    def rows(label):
        return [node for node in editor.nodes() if node[2] == label and node[3] is not None]

    until = time.monotonic() + 8
    while not rows(button):
        assert time.monotonic() < until, editor.labels()
        _, _, _, (x0, _, x1, y1), _ = rows("Recent Activity")[0]
        editor.events([{"PointerMoved": {"x": (x0+x1)/2, "y": y1+105}},
                       {"MouseWheel": {"unit": "Point", "delta": {"x": 0, "y": -170},
                                       "modifiers": MODS}}])
        time.sleep(.22)
    near = max(node[3][1] for node in rows(name))
    candidates = rows(button)
    nth = min(range(len(candidates)), key=lambda index: abs(candidates[index][3][1]-near))
    editor.click(button, nth=nth+1)


def request_object_handoff(client, object_id, observed):
    assert object_id not in selection(observed)[2], observed
    result = success(call_extra(client, "scene_object_reveal_request", {
        "object_id": object_id, **guards(observed),
    }))
    assert result["status"] == "awaiting_creator" and result["object_id"] == object_id, result
    assert guards(result) == guards(observed), result
    return result


def exercise_asset_handoff(editor, client):
    def inspect_asset():
        reply = call_extra(client, "asset_entry_inspect", {"asset_id": PROGRESS_ID})
        if reply.get("error", {}).get("code") != "assets_loading":
            return success(reply)
        return None

    # Give premature activation of Assets and premature selection in Inspector
    # separate visible checks. The offer itself also displays the exact source.
    editor.click("Console")
    editor.wait_for("Clear on Play")
    editor.wait_for("Inspector")
    assert PROGRESS_SOURCE not in editor.labels()
    connection_panel(editor)
    asset = wait_until(inspect_asset)
    assert asset["asset"]["id"] == PROGRESS_ID and asset["asset"]["source"] == PROGRESS_SOURCE, asset
    observed = snapshot(client)
    assert guards(asset) == guards(observed), asset
    result = success(call_extra(client, "asset_reveal_request", {
        "asset_id": PROGRESS_ID, "expected_asset_revision": asset["asset_revision"], **guards(asset),
    }))
    assert result["status"] == "awaiting_creator", result
    assert result["asset_id"] == PROGRESS_ID and result["source"] == PROGRESS_SOURCE, result
    assert guards(result) == guards(observed), result
    editor.wait_for("Show in Assets")
    menu(editor, "Window", "AI Connection…")
    wait_until(lambda: "Recent Activity" not in editor.labels())
    editor.wait_for("Clear on Play")
    assert PROGRESS_SOURCE not in editor.labels()
    assert selection(snapshot(client)) == selection(observed)

    connection_panel(editor)
    editor.wait_for("Show in Assets")
    editor.click("Show in Assets")
    wait_until(lambda: "Recent Activity" not in editor.labels())
    editor.wait_for("Inspector")
    editor.wait_for(PROGRESS_SOURCE)
    assert "Clear on Play" not in editor.labels()
    editor.shot("approved-asset-handoff")


def exercise_scene_open(editor, client, provider_directory, authored):
    source = editor.scene
    target = source.with_name("tally.scene.json")
    project = source.parent
    generated = {".rot", ".rot-cache", ".rot-assets.json", ".rot-assets.lock"}
    panel_labels = {"Recent Activity", "Connection Settings"}
    open_request = "Open Requested Scene"
    docked_prefix = f"{open_request} · "
    docked_request = f"{docked_prefix}{source.name}"
    dismiss_request = "Dismiss Scene Request"
    picker = "Project Scenes"

    def editor_at(scene):
        projects = success(call(client, "project_list"))["projects"]
        scene = scene.resolve()
        for row in projects:
            if row["scene"]:
                reported = Path(row["scene"]).resolve()
                # Windows discovery can retain a verbatim prefix after resolving.
                if reported == scene or reported.samefile(scene):
                    return row
        return None

    initial = wait_until(lambda: editor_at(source), seconds=25)
    editor_choice = {"project": initial["id"]}
    approval(editor, client, "Allow Once", call(client, "project_connect", editor_choice))

    def list_scenes(observed, opened):
        listed = success(call_extra(client, "project_scene_list", {}))
        assert guards(listed) == guards(observed), listed
        assert listed["scene_count"] == 2 and listed["next_offset"] is None, listed
        assert {row["file"]: (row["open"], row["startup"], row["build_position"])
                for row in listed["scenes"]} == {
                    source.name: (opened == source, True, 1),
                    target.name: (opened == target, False, 2),
                }, listed
        return listed

    def open_args(listed):
        return {"file": target.name, "expected_listing": listed["listing"], **guards(listed)}

    def verify_files():
        actual = {path: path.read_bytes() for path in project.rglob("*")
                  if path.is_file() and path.relative_to(project).parts[0] not in generated
                  and not path.name.endswith(".rot-lock")}
        assert actual.keys() == authored.keys(), (actual.keys() - authored.keys(), authored.keys() - actual.keys())
        for path, content in authored.items():
            assert actual[path] == content, path

    def verify_source(before):
        after = snapshot(client)
        assert after["scene_id"] == before["scene_id"] == "button-counter", after
        assert after["dirty"] == before["dirty"] and guards(after) == guards(before), after
        verify_files()

    def close_connection():
        labels = panel_labels.intersection(editor.labels())
        if labels:
            row_button(editor, labels.pop(), "Close")
        wait_until(lambda: panel_labels.isdisjoint(editor.labels()))

    def stage(before, *, check_agent=False):
        listed = list_scenes(before, source)
        reply = success(call_extra(client, "project_scene_open_request", open_args(listed)))
        assert reply == {"status": "awaiting_creator", "file": target.name,
                         "review": "AI Connection", "session_token": before["session_token"],
                         "revision": before["revision"]}, reply
        if check_agent:
            close_connection()
            show_scene_agent(editor, source.name)
            labels = editor.labels()
            assert not any(label.startswith(docked_prefix) for label in labels), labels
            assert (panel_labels | {open_request, dismiss_request, picker}).isdisjoint(labels), labels
        connection_panel(editor)
        editor.wait_for(f"Scene requested by {SCENE_OPEN_ASSISTANT}")
        editor.wait_for(target.name)
        editor.wait_for(open_request)
        editor.wait_for(dismiss_request)
        assert picker not in editor.labels()
        verify_source(before)

    def wait_for_review_end():
        def closed():
            labels = editor.labels()
            return ({open_request, dismiss_request, picker, "Unsaved changes"}.isdisjoint(labels)
                    and not any(label.startswith(docked_prefix) for label in labels))
        wait_until(closed)

    clean = snapshot(client)
    assert clean["dirty"] is False, clean
    parked = target.with_suffix(".parked")
    # A change to the visible inventory invalidates a previously listed target.
    listed = list_scenes(clean, source)
    target.rename(parked)
    try:
        expect_error(call_extra(client, "project_scene_open_request", open_args(listed)),
                     "listing_changed")
    finally:
        parked.rename(target)
    verify_source(clean)

    stage(clean, check_agent=True)
    editor.shot("requested-scene-review")
    editor.click(dismiss_request)
    wait_for_review_end()
    verify_source(clean)

    stage(clean)
    success(call(client, "project_disconnect"))
    expect_error(call(client, "scene_inspect"), "project_disconnected")
    wait_until(lambda: any(label.endswith("scene request was withdrawn.") for label in editor.labels()))
    wait_for_review_end()
    assert editor_at(source)["id"] == initial["id"]
    verify_files()
    approval(editor, client, "Allow Once", call(client, "project_connect", editor_choice))
    bound = success(call(client, "project_connect", editor_choice))
    old_binding = bound["connection"]
    verify_source(clean)

    original = current_object(client, "marker")["transform"]
    moved_marker = moved(original, .25)
    success(edit(client, "marker", moved_marker, bound))
    dirty = snapshot(client)
    assert dirty["dirty"] is True, dirty
    stage(dirty)
    editor.click(open_request)
    editor.wait_for("Unsaved changes")
    editor.wait_for("Save and Open")
    editor.shot("requested-scene-unsaved")
    editor.click("Cancel")
    wait_for_review_end()
    verify_source(dirty)
    assert current_object(client, "marker")["transform"] == moved_marker
    success(call(client, "scene_undo", guards(dirty)))
    clean = snapshot(client)
    assert clean["dirty"] is False, clean
    assert current_object(client, "marker")["transform"] == original

    # The name and bytes still match the listing, but the saved file is different.
    stage(clean)
    parked.write_bytes(authored[target])
    os.replace(parked, target)
    editor.click(open_request)
    editor.wait_for(f"{target.name} changed. Refresh Project Scenes and choose it again.")
    editor.wait_for("Close")
    editor.key("Escape")
    wait_for_review_end()
    verify_source(clean)

    stage(clean)
    editor.click(open_request)
    opened = wait_until(lambda: editor_at(target), seconds=35)
    assert opened["id"] == initial["id"] and opened["connected"] is False, opened
    retired = call(client, "scene_inspect")
    if retired.get("error", {}).get("code") == "bridge_unavailable":
        retired = call(client, "scene_inspect")
    expect_error(retired, "connection_changed")
    verify_files()

    approval(editor, client, "Allow Once", call(client, "project_connect", editor_choice))
    after = success(call(client, "project_connect", editor_choice))
    assert after["scene_id"] == "button-counter-tally" and after["dirty"] is False, after
    assert after["session_token"] != clean["session_token"], after
    assert after["connection"] != old_binding, after
    expect_error(call(client, "scene_inspect", {"connection": old_binding}), "connection_changed")
    assert current_object(client, "tally")["id"] == "tally"
    list_scenes(after, target)
    verify_files()
    editor.shot("requested-scene-opened")
    print("Saved-scene listing, Dismiss, disconnect, Cancel, stale target and fresh approval passed.",
          flush=True)

    close_connection()
    editor.call({"Resize": {"width": 1280, "height": 800}})
    time.sleep(.5)
    tally = current_object(client, "tally")
    editor.wait_for(tally["name"])
    editor.click(tally["name"])
    field = wait_until(lambda: next(
        (node_id for node_id, node in editor.tree()[2][0] if node[0] == "textInput"
         and isinstance(node[-1], dict) and node[-1].get("value") == tally["name"]),
        None,
    ))
    editor.events([{"AccessKitActionRequest": {
        "action": "focus", "targetTree": bytes(16), "targetNode": field, "data": None,
    }}])
    wait_until(lambda: editor.tree()[2][3] == field)
    editor.key("Ctrl+A")
    editor.text("Tally Draft")
    editor.key("Enter")
    dirty_tally = snapshot(client)
    assert dirty_tally["dirty"] and current_object(client, "tally")["name"] == "Tally Draft"
    verify_files()

    editor.call({"Resize": {"width": 1024, "height": 560}})
    time.sleep(.5)
    show_scene_agent(editor, target.name)
    offers = provider_directory / "scene-open-offers.txt"
    approval_prompt = "Allow Codex in Agent to edit this project?"

    def offer_count():
        return len(offers.read_text(encoding="utf-8").splitlines()) if offers.exists() else 0

    def stage_docked(previous, observed, filename):
        action = f"{docked_prefix}{filename}"
        absent = panel_labels | {open_request, action, picker}
        set_agent_draft(editor, agent_fixture.OPEN_COUNTER_PROMPT)
        assert read_agent_draft(editor) == agent_fixture.OPEN_COUNTER_PROMPT
        assert offer_count() == previous and absent.isdisjoint(editor.labels())
        editor.click("Send")
        editor.wait_for(approval_prompt, seconds=25)
        editor.wait_for("Allow Once")
        assert offer_count() == previous and (absent | {"Allow Always"}).isdisjoint(editor.labels())
        verify_files()
        time.sleep(.75)
        editor.click("Allow Once")
        editor.wait_for(f"{agent_fixture.OPEN_COUNTER_REPLY} Request {previous + 1}.", seconds=25)
        editor.wait_for("Send")
        editor.wait_for(action)
        assert offer_count() == previous + 1 and read_agent_draft(editor) == ""
        assert (panel_labels | {open_request, picker}).isdisjoint(editor.labels())
        assert guards(snapshot(client)) == guards(observed)
        verify_files()
        return action

    long_scene = project / ("long-counter-" * 11 + "unique-k7.scene.json")
    long_copy = json.loads(authored[source])
    long_copy["scene"]["id"] = "button-counter-long-name"
    long_bytes = json.dumps(long_copy, indent=2).encode("utf-8")
    with long_scene.open("xb") as file:
        file.write(long_bytes)
    authored = {**authored, long_scene: long_bytes}
    requested_file = provider_directory / "scene-open-target.txt"
    try:
        requested_file.write_text(long_scene.name, encoding="utf-8")
        action = stage_docked(0, dirty_tally, long_scene.name)
        open_compact_agent_review(editor, action, "requested-scene-docked-entry", focus_hint=long_scene.name)
        editor.wait_for("Unsaved changes")
        editor.wait_for("Save and Open")
        assert panel_labels.isdisjoint(editor.labels())
        editor.shot("requested-scene-docked-unsaved")
        editor.click("Cancel")
        wait_for_review_end()
        cancelled = snapshot(client)
        assert cancelled["dirty"] and guards(cancelled) == guards(dirty_tally), cancelled
        assert current_object(client, "tally")["name"] == "Tally Draft"
        assert editor_at(target)["id"] == initial["id"]
        verify_files()
        editor.shot("requested-scene-docked-cancelled")
    finally:
        requested_file.unlink(missing_ok=True)
        long_scene.unlink()
        authored.pop(long_scene)
    verify_files()

    success(call(client, "scene_undo", guards(cancelled)))
    clean_tally = snapshot(client)
    assert not clean_tally["dirty"] and current_object(client, "tally")["name"] == tally["name"]
    editor.call({"Resize": {"width": 1280, "height": 800}})
    time.sleep(.5)
    show_scene_agent(editor, target.name)
    stage_docked(1, clean_tally, source.name)
    editor.shot("requested-scene-docked-review")
    editor.click(docked_request)
    reopened = wait_until(lambda: editor_at(source), seconds=35)
    assert reopened["id"] == initial["id"] and reopened["connected"] is False, reopened
    retired = call(client, "scene_inspect")
    if retired.get("error", {}).get("code") == "bridge_unavailable":
        retired = call(client, "scene_inspect")
    expect_error(retired, "connection_changed")
    verify_files()

    show_scene_agent(editor, source.name)
    assert docked_request not in editor.labels()
    set_agent_draft(editor, agent_fixture.CONFIRM_COUNTER_PROMPT)
    editor.click("Send")
    editor.wait_for(approval_prompt, seconds=25)
    editor.wait_for("Allow Once")
    assert "Allow Always" not in editor.labels() and agent_fixture.CONFIRM_COUNTER_REPLY not in editor.labels()
    editor.shot("requested-scene-docked-fresh-approval")
    time.sleep(.75)
    editor.click("Allow Once")
    editor.wait_for(agent_fixture.CONFIRM_COUNTER_REPLY, seconds=25)
    editor.wait_for("Send")
    approval(editor, client, "Allow Once", call(client, "project_connect", editor_choice))
    counter = success(call(client, "project_connect", editor_choice))
    assert counter["scene_id"] == "button-counter" and not counter["dirty"], counter
    assert counter["session_token"] != clean_tally["session_token"] and counter["connection"] != after["connection"]
    assert current_object(client, "marker")["transform"] == original
    list_scenes(counter, source)
    verify_files()
    editor.shot("requested-scene-docked-opened")
    print("Docked Counter review passed compact keyboard access, dirty Cancel, exact saved scene "
          "and fresh Counter approval, with the complete authored file set unchanged.", flush=True)


def inspect_counter_graph(client):
    def inspect():
        reply = call_extra(client, "visual_script_source_inspect", {"asset_id": COUNTER_ID})
        if reply.get("error", {}).get("code") == "assets_unavailable":
            return None
        result = success(reply)
        assert result["asset_id"] == COUNTER_ID and result["next_offset"] is None, result
        return result

    return wait_until(inspect, seconds=25)


def exercise_visual_script_write(editor, client):
    approval(editor, client, "Allow Once")
    graph = editor.scene.parent / COUNTER_SOURCE
    sidecar = graph.with_suffix(".vscript.rotmeta")
    original = graph.read_bytes()
    preserved = {path: path.read_bytes() for path in (editor.scene, sidecar)}
    assert json.loads(preserved[sidecar])["id"] == COUNTER_ID

    before = inspect_counter_graph(client)
    original_digest = sha256(original).hexdigest()
    assert before["text"].encode("utf-8") == original, before
    assert before["source_digest"] == original_digest, before
    threshold = b'"right": 3'
    assert original.count(threshold) == 1
    start = original.index(threshold) + len(threshold) - 1
    expected = original[:start] + b"4" + original[start + 1:]
    expected_digest = sha256(expected).hexdigest()

    def replace(state, digest, digit):
        return call_extra(client, "visual_script_source_replace", {
            "asset_id": COUNTER_ID, "expected_asset_revision": state["asset_revision"],
            "expected_source_digest": digest, "start": start, "end": start + 1,
            "text": digit, **guards(state),
        })

    written = success(replace(before, original_digest, "4"))
    assert written["asset_id"] == COUNTER_ID and written["source_digest"] == expected_digest, written
    assert guards(written) == guards(before), written
    assert graph.read_bytes() == expected
    assert {path: path.read_bytes() for path in preserved} == preserved

    accepted = inspect_counter_graph(client)
    assert accepted["asset_revision"] == written["asset_revision"], accepted
    assert accepted["source_digest"] == expected_digest, accepted
    assert accepted["text"].encode("utf-8") == expected, accepted
    assert guards(accepted) == guards(before), accepted
    expect_error(replace(accepted, original_digest, "5"), "source_changed")
    after_refusal = inspect_counter_graph(client)
    assert after_refusal["source_digest"] == expected_digest, after_refusal
    assert after_refusal["text"].encode("utf-8") == expected, after_refusal
    assert guards(after_refusal) == guards(before), after_refusal
    assert graph.read_bytes() == expected
    assert {path: path.read_bytes() for path in preserved} == preserved

    connection_panel(editor)
    offer = success(call_extra(client, "asset_reveal_request", {
        "asset_id": COUNTER_ID, "expected_asset_revision": after_refusal["asset_revision"],
        **guards(after_refusal),
    }))
    assert offer["status"] == "awaiting_creator" and offer["asset_id"] == COUNTER_ID, offer
    assert offer["source"] == COUNTER_SOURCE and guards(offer) == guards(before), offer
    editor.wait_for("Show in Assets")
    editor.click("Show in Assets")
    wait_until(lambda: "Recent Activity" not in editor.labels())
    editor.wait_for(COUNTER_SOURCE)
    editor.wait_for("Edit Visual Script…")
    editor.click("Edit Visual Script…")
    editor.wait_for("Add Variable")
    editor.shot("accepted-counter-graph")
    assert graph.read_bytes() == expected
    assert {path: path.read_bytes() for path in preserved} == preserved
    print("Exact Visual Script replacement, native graph open, and stale digest refusal passed.", flush=True)


def verify_counter_play(client, document):
    def operate(action, **args):
        queued = success(call(client, f"behavior_runtime_{action}", {**document, **args}))

        def completed():
            result = success(call(client, "behavior_runtime_inspect", {"operation_id": queued["operation_id"]}))
            receipt = result["operation"]
            if receipt is None or receipt["state"] in {"pending", "unverified"} or result["busy"]:
                return None
            assert receipt["state"] == "completed" and result["diagnostic"] is None, result
            return result

        return wait_until(completed, seconds=15)

    state = operate("reset")
    assert state["ready"] and not state["playing"] and state["tick"] == "0", state

    def step(frame):
        nonlocal state
        previous = state
        inputs = previous["input"]
        assert inputs["status"] == "available" and not inputs["claimed"], previous
        state = operate("step", expected_run_id=previous["run_id"], expected_tick=previous["tick"],
                        expected_map_identity=inputs["map_identity"], expected_input_epoch=inputs["epoch"],
                        input_frame=frame)
        assert int(state["tick"]) == int(previous["tick"]) + 1 and not state["playing"], state
        assert state["runtime_scene_id"] == "button-counter", state
        assert state["last_committed_input"]["origin"] == "programmatic", state

    step({})
    for presses in range(1, 5):
        step({"press": {"type": "button", "held": True, "pressed": True, "released": False}})
        step({"press": {"type": "button", "held": False, "pressed": False, "released": True}})
        if presses >= 3:
            for _ in range(45):
                step({})
            door = next(row for row in state["objects"] if row["id"] == "door")
            expected = (1.5, 1.0 if presses == 3 else 3.5, 0.0)
            actual = door["transform"]["translation"]
            assert all(isclose(a, b, abs_tol=0.0001) for a, b in zip(actual, expected, strict=True)), door

    stopped = operate("stop", expected_run_id=state["run_id"])
    assert not stopped["visible"], stopped


def exercise_visual_script_review(editor, client):
    approval(editor, client, "Allow Once")
    graph = editor.scene.parent / COUNTER_SOURCE
    sidecar = graph.with_suffix(".vscript.rotmeta")
    original = graph.read_bytes()
    preserved = {path: path.read_bytes() for path in (editor.scene, sidecar)}
    assert json.loads(preserved[sidecar])["id"] == COUNTER_ID
    threshold = b'"right": 3'
    assert original.count(threshold) == 1
    start = original.index(threshold) + len(threshold) - 1

    def expect_bytes(source):
        assert graph.read_bytes() == source
        assert {path: path.read_bytes() for path in preserved} == preserved

    def stage(source, *, check_agent=False):
        observed = inspect_counter_graph(client)
        assert observed["text"].encode("utf-8") == source, observed
        assert observed["source_digest"] == sha256(source).hexdigest(), observed
        assert source[start:start + 1] == b"3"
        offer = success(call_extra(client, "visual_script_source_propose", {
            "asset_id": COUNTER_ID, "expected_asset_revision": observed["asset_revision"],
            "expected_source_digest": observed["source_digest"], "start": start, "end": start + 1,
            "text": "4", **guards(observed),
        }))
        assert offer["status"] == "awaiting_review" and offer["asset_id"] == COUNTER_ID, offer
        assert offer["source"] == COUNTER_SOURCE and offer["proposal_id"], offer
        assert offer["review"] == f"AI Connection → {COUNTER_REVIEW}", offer
        assert guards(offer) == guards(observed), offer

        if check_agent:
            connection_labels = {"Recent Activity", "Connection Settings"}
            if connection_labels.intersection(editor.labels()):
                menu(editor, "Window", "AI Connection…")
            show_scene_agent(editor, editor.scene.name)
            labels = editor.labels()
            assert (connection_labels | {COUNTER_REVIEW, COUNTER_APPLY}).isdisjoint(labels), labels
        connection_panel(editor)
        editor.wait_for(COUNTER_REVIEW)
        editor.click(COUNTER_REVIEW)
        editor.wait_for(COUNTER_APPLY)
        labels = editor.labels()
        assert COUNTER_SOURCE in labels, labels
        assert any(line.startswith("-") and '"right": 3' in line for line in labels), labels
        assert any(line.startswith("+") and '"right": 4' in line for line in labels), labels
        expect_bytes(source)
        return observed

    def wait_for_withdrawal():
        def absent():
            labels = editor.labels()
            return COUNTER_REVIEW not in labels and COUNTER_APPLY not in labels
        wait_until(absent)

    stage(original, check_agent=True)
    editor.click("Discard")
    wait_for_withdrawal()
    expect_bytes(original)

    observed = stage(original)
    # Model a save by an external editor after review opens. The message edit
    # leaves inputs and graph behavior identical for the later Play checks.
    assert original.count(b'"Door open"') == 1
    manual = original.replace(b'"Door open"', b'"Door opened"')
    graph.write_bytes(manual)

    def accepted_manual_edit():
        reply = call_extra(client, "asset_entry_inspect", {"asset_id": COUNTER_ID})
        if reply.get("error", {}).get("code") == "assets_loading":
            return None
        result = success(reply)
        entry = result["asset"]
        assert entry["id"] == COUNTER_ID and entry["source"] == COUNTER_SOURCE, entry
        return (entry["status"] == "ready" and entry["hash"] == sha256(manual).hexdigest()
                and result["asset_revision"] != observed["asset_revision"])

    wait_until(accepted_manual_edit, seconds=25)
    editor.click(COUNTER_APPLY)
    editor.wait_for("The accepted Visual Script source changed. Inspect it again before proposing an edit.")
    expect_bytes(manual)
    editor.shot("counter-review-conflict")
    editor.click("Discard")
    wait_for_withdrawal()

    stage(manual)
    success(call(client, "project_disconnect"))
    expect_error(call(client, "scene_inspect"), "project_disconnected")
    wait_for_withdrawal()
    expect_bytes(manual)

    target = {"project": str(editor.scene.parent)}
    approval(editor, client, "Allow Once", call(client, "project_connect", target))
    observed = stage(manual)
    editor.shot("counter-review-before-apply")
    editor.click(COUNTER_APPLY)
    editor.wait_for("Visual Script change imported.", seconds=35)
    expected = manual[:start] + b"4" + manual[start + 1:]
    expect_bytes(expected)
    result = inspect_counter_graph(client)
    assert result["text"].encode("utf-8") == expected, result
    assert result["source_digest"] == sha256(expected).hexdigest(), result
    assert result["asset_revision"] != observed["asset_revision"], result
    assert guards(result) == guards(observed), result
    editor.shot("counter-review-imported")

    verify_counter_play(client, guards(result))
    expect_bytes(expected)
    assert guards(snapshot(client)) == guards(result)
    print("Visual Script review, discard, conflict, withdrawal, exact Apply, and three/four-press Play passed.",
          flush=True)


def measure(pair, original):
    samples = []
    for index in range(210):
        client, object_id = pair[index % 2]
        observed = snapshot(client)
        transform = moved(original[object_id], .5 + (index % 3) * .125)
        start = time.perf_counter_ns()
        reply = edit(client, object_id, transform, observed)
        elapsed = (time.perf_counter_ns() - start) / 1e6
        success(reply)
        assert int(snapshot(client)["revision"]) == int(observed["revision"]) + 1
        if index >= 10:
            samples.append(elapsed)
    p95 = sorted(samples)[int((len(samples)-1)*.95)]
    print(f"scene_transform p50={median(samples):.3f} ms, p95={p95:.3f} ms ({len(samples)} writes)", flush=True)
    assert p95 <= 30, p95
    return samples


def exercise(editor, first, second, rejected, timing, out):
    approval(editor, first, "Allow Always")
    editor.wait_for(f"{NORTH} connected")
    approval(editor, second, "Allow Always")
    approval(editor, rejected, "Deny")
    connection_panel(editor)
    editor.wait_for(NORTH)
    editor.wait_for(SOUTH)
    editor.shot("two-approved-apps")

    ids = ("coin-01", "coin-02")
    ports = (first, second)
    original = {object_id: current_object(first, object_id)["transform"] for object_id in ids}
    changes = [moved(original[object_id], .25) for object_id in ids]
    observed = snapshot(first)
    assert guards(snapshot(second)) == guards(observed)
    with ThreadPoolExecutor(max_workers=2) as pool:
        requests = [pool.submit(edit, client, oid, transform, observed)
                    for client, oid, transform in zip(ports, ids, changes, strict=True)]
        replies = [item.result(timeout=25) for item in requests]
    assert sum(reply.get("ok") is True for reply in replies) == 1, replies
    loser = next(index for index, reply in enumerate(replies) if not reply.get("ok"))
    expect_error(replies[loser], "stale_revision")
    assert int(snapshot(first)["revision"]) == int(observed["revision"]) + 1
    assert current_object(first, ids[loser])["transform"] == original[ids[loser]]

    count = snapshot(first)["object_count"]
    menu(editor, "Edit", "Duplicate")
    assert snapshot(second)["object_count"] == count + 1
    menu(editor, "Edit", "Undo")
    assert snapshot(second)["object_count"] == count
    success(edit(ports[loser], ids[loser], changes[loser], snapshot(ports[loser])))
    for client in ports:
        for object_id, transform in zip(ids, changes, strict=True):
            assert current_object(client, object_id)["transform"] == transform
    menu(editor, "Edit", "Undo")
    for client in ports:
        assert current_object(client, ids[loser])["transform"] == original[ids[loser]]
    connection_panel(editor)
    editor.click("Recent Activity")
    editor.wait_for("Connection Settings")
    editor.wait_for(NORTH)
    editor.wait_for(SOUTH)
    editor.wait_for("Undone")
    editor.shot("attributed-edits")
    editor.click("Connection Settings")
    print("Two approved adapters, refusal, stale guards, and shared manual history passed.", flush=True)

    if timing:
        samples = measure(tuple(zip(ports, ids, strict=True)), original)
        (out / "latency.json").write_text(json.dumps(samples) + "\n")

    revision = snapshot(second)["revision"]
    progress = editor.scene.parent / PROGRESS_SOURCE
    authored = {path: path.read_bytes() for path in (
        editor.scene, progress, progress.with_suffix(".lua.rotmeta"),
    )}
    # Close connection settings to make the asset selection check independent
    # of the label in the offer itself.
    menu(editor, "Window", "AI Connection…")
    wait_until(lambda: "Recent Activity" not in editor.labels())
    exercise_asset_handoff(editor, second)

    connection_panel(editor)
    observed = snapshot(second)
    coin_id = next(object_id for object_id in ids if object_id not in selection(observed)[2])
    request_object_handoff(first, coin_id, observed)
    editor.wait_for("Show in Hierarchy")
    assert selection(snapshot(second)) == selection(observed)
    success(call(first, "project_disconnect"))
    expect_error(call(first, "scene_inspect"), "project_disconnected")
    editor.wait_for(f"{NORTH} disconnected")
    editor.wait_for("The object request was withdrawn.")
    assert "Show in Hierarchy" not in editor.labels()
    assert selection(snapshot(second)) == selection(observed)

    target = {"project": str(editor.scene.parent)}
    approval(editor, first, "Allow Always", call(first, "project_connect", target))
    connection_panel(editor)
    sibling_state = snapshot(second)
    assert selection(sibling_state) == selection(observed)
    request_object_handoff(second, coin_id, sibling_state)
    editor.wait_for("Show in Hierarchy")
    assert selection(snapshot(second)) == selection(observed)
    row_button(editor, NORTH, "Disconnect")
    wait_until(lambda: not call(first, "scene_inspect").get("ok"))
    editor.wait_for("Show in Hierarchy")
    assert selection(snapshot(second)) == selection(observed)
    editor.click("Show in Hierarchy")
    wait_until(lambda: "Recent Activity" not in editor.labels())
    state = snapshot(second)
    assert selection(state) == (coin_id, 1, {coin_id}), state
    assert state["revision"] == revision, state
    assert {path: path.read_bytes() for path in authored} == authored
    editor.shot("approved-object-handoff")
    print("Creator-reviewed asset and object handoffs and disconnect isolation passed.", flush=True)

    approval(editor, first, "Allow Always", call(first, "project_connect", target))

    shot = first.call("viewport_screenshot")
    assert any(item.get("type") == "image" for item in shot.get("content", ())), shot["structuredContent"]
    capture_id = success(shot["structuredContent"])["capture_id"]
    foreign = call_extra(second, "viewport_capture_inspect", {"capture_id": capture_id})
    expect_error(foreign, "capture_not_owned")
    expect_error(call(second, "viewport_screenshot"), "capture_busy")

    connection_panel(editor)
    row_button(editor, NORTH, "Revoke")
    wait_until(lambda: not call(first, "scene_inspect").get("ok"))
    state = snapshot(second)
    # Prove surviving authority is usable for a fresh mutation, not a cached receipt.
    transform = moved(original[ids[1]], 2.0)
    success(edit(second, ids[1], transform, state))
    assert current_object(second, ids[1])["transform"] == transform
    expect_error(call(rejected, "scene_inspect"))
    editor.shot("protected-sibling")
    print("External arrival and departure toasts, explicit disconnect, editor disconnect, isolated "
          "capture, and independent revocation passed.", flush=True)


def agent_composer(editor):
    return next((node for node in editor.nodes()
                 if node[1] == "multilineTextInput" and "Shift+Enter" in node[2]
                 and node[3] is not None), None)


def click_checkbox(editor, label):
    def find():
        return next((node[3] for node in editor.nodes()
                     if node[1] == "checkBox" and node[2] == label and node[3]), None)
    x0, y0, x1, y1 = wait_until(find)
    center = f"{(x0+x1)/2},{(y0+y1)/2}"
    editor.pointer("down", center)
    editor.pointer("up", center)


def open_agent(editor):
    editor.click("Window")
    click_checkbox(editor, "Agent")
    return wait_until(lambda: agent_composer(editor))


def set_agent_draft(editor, prompt):
    field, _, _, _, _ = wait_until(lambda: agent_composer(editor))
    for action, data in (("focus", None), ("setValue", {"value": prompt})):
        editor.events([{"AccessKitActionRequest": {
            "action": action, "targetTree": bytes(16), "targetNode": field, "data": data,
        }}])


def read_agent_draft(editor):
    field, _, _, _, _ = wait_until(lambda: agent_composer(editor))
    return dict(editor.tree()[2][0])[field][-1].get("value", "")


def assert_no_docked_transport_toast(editor):
    toast = {"Codex in Agent connected", "Codex in Agent disconnected"}.intersection(editor.labels())
    assert not toast, f"Docked Agent displayed a transport toast: {sorted(toast)}"


def open_compact_agent_review(editor, review, capture, *, focus_hint=None):
    composer = wait_until(lambda: agent_composer(editor))
    button = wait_until(lambda: next(
        (node for node in editor.nodes() if node[1] == "button" and node[2] == review
         and node[3] and node[4] & 1),
        None,
    ))
    with editor.shot(capture).open("rb") as png:
        header = png.read(24)
    assert header[:16] == b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR", header
    width, height = unpack(">II", header[16:24])
    assert (width, height) == (1024, 560), (width, height)
    for left, top, right, bottom in (composer[3], button[3]):
        assert 0 <= left < right <= width and 0 <= top < bottom <= height, (
            left, top, right, bottom,
        )
    bx0, by0, bx1, by1 = button[3]
    cx0, cy0, cx1, cy1 = composer[3]
    assert bx1 <= cx0 or cx1 <= bx0 or by1 <= cy0 or cy1 <= by0, (button[3], composer[3])
    set_agent_draft(editor, "")
    wait_until(lambda: (editor.focused() or [None])[0] == "multilineTextInput")
    for _ in range(12):
        editor.key("Shift+Tab")
        if editor.focused() == ["button", review]:
            break
    assert editor.focused() == ["button", review], editor.focused()
    if focus_hint is not None:
        left, top, right, bottom = wait_until(lambda: next(
            (bounds for _, role, label, bounds, _ in editor.nodes()
             if role == "label" and label == focus_hint and bounds),
            None,
        ))
        assert 0 <= left < right <= width and 0 <= top < bottom <= height, (
            focus_hint, (left, top, right, bottom),
        )
        assert editor.focused() == ["button", review], editor.focused()
        editor.shot(f"{capture}-focus")
    editor.key("Enter")


def exercise_agent_goal(editor, verifier, provider_directory):
    def allow():
        editor.wait_for("Allow Once", seconds=25)
        time.sleep(.75)
        editor.click("Allow Once")

    approval(editor, verifier, "Allow Once")
    before = snapshot(verifier)
    open_agent(editor)
    set_agent_draft(editor, agent_fixture.GOAL_PROMPT)
    editor.key("Enter")
    allow()
    editor.wait_for("Game brief", seconds=25)
    editor.wait_for("Start")
    editor.click("Start")
    allow()
    allow()
    editor.wait_for(agent_fixture.GOAL_DONE, seconds=35)
    editor.wait_for("AI · Done")
    assert guards(snapshot(verifier)) == guards(before)
    assert (provider_directory / "launches.txt").read_text().splitlines() == ["started"] * 3
    editor.click("AI · Done")
    editor.wait_for("All agreed checks passed.")
    editor.shot("goal-compact")
    if os.name == "nt" or editor.foreground:
        editor.call({"Resize": {"width": 1920, "height": 1080}})
    else:
        editor.resize(1920, 1080)
    editor.wait_for("Agent goal")
    editor.shot("goal-full")
    editor.key("Escape")
    editor.wait_for("AI · Done")
    wait_until(lambda: "Agent goal" not in editor.labels())
    state = success(call(verifier, "behavior_runtime_inspect"))
    success(call(verifier, "behavior_runtime_stop", {**guards(before), "expected_run_id": state["run_id"]}))
    wait_until(lambda: not success(call(verifier, "behavior_runtime_inspect"))["busy"])
    success(call(verifier, "scene_rename", {**guards(before), "object_id": "marker", "name": "Changed"}))
    editor.wait_for("AI · Paused")
    editor.click("AI · Paused")
    editor.wait_for("Previous evidence")
    editor.wait_for("Resume")
    assert "All agreed checks passed." not in editor.labels()
    assert (provider_directory / "launches.txt").read_text().splitlines() == ["started"] * 3


def exercise_agent_brief(editor, verifier, provider_directory):
    def allow():
        editor.wait_for("Allow Once", seconds=25)
        time.sleep(.75)
        editor.click("Allow Once")

    def focus_notes():
        field = next(n[0] for n in editor.nodes()
                     if n[1] == "multilineTextInput" and n[2] == "Other scope details…")
        editor.events([{"AccessKitActionRequest": {
            "action": "focus", "targetTree": bytes(16), "targetNode": field, "data": None,
        }}])
        return field

    def ask():
        set_agent_draft(editor, agent_fixture.BRIEF_PROMPT)
        editor.key("Enter")
        allow()
        editor.wait_for("Game brief", seconds=25)
        editor.wait_for("Start")
        assert guards(snapshot(verifier)) == guards(before)

    approval(editor, verifier, "Allow Once")
    before = snapshot(verifier)
    original = current_object(verifier, "marker")["transform"]
    open_agent(editor)
    ask()
    editor.shot("brief-compact")
    focus_notes()
    editor.key("Tab")
    assert editor.focused() is not None
    focus_notes()
    editor.key("Escape")
    assert read_agent_draft(editor) == agent_fixture.BRIEF_PROMPT
    ask()
    if os.name == "nt" or editor.foreground:
        editor.call({"Resize": {"width": 1920, "height": 1080}})
    else:
        editor.resize(1920, 1080)
    editor.click("Full game")
    editor.wait_for("Milestone 3")
    editor.shot("brief-full")
    field = focus_notes()
    editor.events([{"AccessKitActionRequest": {
        "action": "setValue", "targetTree": bytes(16), "targetNode": field,
        "data": {"value": "No campaign"},
    }}])
    editor.click("Start")
    allow()
    editor.wait_for(agent_fixture.BRIEF_DONE, seconds=25)
    editor.wait_for("Send")
    assert current_object(verifier, "marker")["transform"] == moved(original, .25)
    assert int(snapshot(verifier)["revision"]) == int(before["revision"]) + 1
    assert (provider_directory / "launches.txt").read_text().splitlines() == ["started"] * 3
    editor.shot("brief-executed")


def exercise_agent_dock(editor, verifier, provider_directory, sample):
    changed_files = {
        relative: path.read_bytes()
        for path in sample.rglob("*")
        if path.is_file()
        and not {".rot", ".rot-cache"}.intersection((relative := path.relative_to(sample)).parts)
    }

    def verify_files():
        for relative, content in changed_files.items():
            assert (editor.scene.parent / relative).read_bytes() == content, relative

    def draft():
        field, _, _, _, _ = wait_until(lambda: agent_composer(editor))
        return dict(editor.tree()[2][0])[field][-1].get("value", "")

    def enter(prompt):
        set_agent_draft(editor, prompt)
        editor.key("Enter")

    def waiting_for_approval():
        editor.wait_for("Allow Codex in Agent to edit this project?", seconds=25)
        editor.wait_for("Allow Once")
        assert "Allow Always" not in editor.labels()

    def allow_once():
        # Approval buttons settle after the prompt first appears.
        time.sleep(.75)
        editor.click("Allow Once")

    def agent_stop():
        candidates = [node for node in editor.nodes() if node[2] == "Stop"]
        buttons = [(index, node[3][1]) for index, node in enumerate(candidates, start=1)
                   if node[1] == "button" and node[3] is not None and node[4] & 1]
        return max(buttons, key=lambda button: button[1])[0] if buttons else None

    verify_files()
    approval(editor, verifier, "Allow Once")
    editor.call({"Resize": {"width": 1024, "height": 560}})
    time.sleep(.5)
    if "Marker" not in editor.labels():
        editor.click("Hierarchy")
    editor.wait_for("Marker")
    editor.click("Marker")
    base = snapshot(verifier)
    assert base["scene_id"] == "button-counter" and not base["dirty"], base
    assert base["active_object_id"] == "marker", base
    original = current_object(verifier, "marker")["transform"]

    open_agent(editor)
    click_checkbox(editor, "Attach selection · Marker")
    editor.wait_for("Send")
    compact = wait_until(lambda: agent_composer(editor))[3]
    enter(agent_fixture.FIRST_PROMPT)
    waiting_for_approval()
    assert guards(snapshot(verifier)) == guards(base)
    editor.shot("agent-docked-approval")
    allow_once()
    editor.wait_for(agent_fixture.FIRST_REPLY, seconds=25)
    assert_no_docked_transport_toast(editor)
    assert agent_stop() is not None, "reply must appear while the first turn is still running"
    assert current_object(verifier, "marker")["transform"] == moved(original, .25)
    assert int(snapshot(verifier)["revision"]) == int(base["revision"]) + 1
    editor.shot("agent-docked-streaming")
    # Capture with a separate approved app while the docked turn is active.
    agent_fixture.capture_game(verifier)
    external_capture_finished = time.monotonic()
    assert agent_stop() is not None
    (provider_directory / "reply-seen").touch()
    editor.wait_for("Send")
    assert_no_docked_transport_toast(editor)
    editor.wait_for(agent_fixture.FIRST_REPLY)
    assert draft() == ""
    editor.shot("agent-docked-result")

    menu(editor, "Edit", "Undo ")
    restored = snapshot(verifier)
    assert not restored["dirty"], restored
    assert int(restored["revision"]) == int(base["revision"]) + 2
    assert current_object(verifier, "marker")["transform"] == original
    verify_files()

    # Expand the pane through the app-scoped shortcut. The composer must
    # widen and grow from its compact single-row height.
    editor.call({"Resize": {"width": 1280, "height": 800}})
    time.sleep(.5)
    # The responsive layouts keep their own panel visibility.
    x0, y0, x1, y1 = (agent_composer(editor) or open_agent(editor))[3]
    docked_width = x1 - x0
    editor.pointer("move", f"{(x0+x1)/2},{(y0+y1)/2}")
    editor.key("shift+Space")

    def expanded():
        node = agent_composer(editor)
        if node is None:
            return None
        left, top, right, bottom = node[3]
        if right - left > docked_width and bottom - top > compact[3] - compact[1] + 4:
            return node
        return None

    wait_until(expanded)
    thumbnail = "Open Game Capture"
    editor.wait_for(agent_fixture.FIRST_REPLY)
    assert thumbnail not in editor.labels(), "the verifier's Game image appeared in Agent"
    enter(agent_fixture.STOP_PROMPT)
    waiting_for_approval()
    editor.click("Stop", nth=wait_until(agent_stop))
    editor.wait_for("Stopped")
    wait_until(lambda: "Allow Once" not in editor.labels())
    editor.wait_for("Send")
    assert_no_docked_transport_toast(editor)
    editor.shot("agent-docked-stopped")
    assert guards(snapshot(verifier)) == guards(restored)
    assert current_object(verifier, "marker")["transform"] == original

    # A finished capture remains owned for five seconds after it starts.
    time.sleep(max(0, external_capture_finished + 5 - time.monotonic()))
    enter(agent_fixture.FINAL_PROMPT)
    waiting_for_approval()
    assert guards(snapshot(verifier)) == guards(restored)
    allow_once()
    editor.wait_for(agent_fixture.FINAL_REPLY, seconds=25)
    editor.wait_for("Send")
    assert_no_docked_transport_toast(editor)
    assert current_object(verifier, "marker")["transform"] == moved(original, .5)
    assert int(snapshot(verifier)["revision"]) == int(restored["revision"]) + 1
    editor.wait_for(thumbnail)
    editor.wait_for("Captured Game frame")
    assert editor.labels().count(thumbnail) == 1
    (editor.out / "agent-game-mcp.png").write_bytes((provider_directory / "game.png").read_bytes())
    editor.shot("agent-maximized-reply")
    editor.click(thumbnail)
    editor.wait_for("Game Capture")
    wait_until(lambda: editor.focused() == ["button", "Close"])
    editor.shot("agent-game-preview")
    editor.key("Escape")
    wait_until(lambda: "Game Capture" not in editor.labels())
    wait_until(lambda: editor.focused() == ["button", thumbnail])
    editor.key("Enter")
    editor.wait_for("Game Capture")
    editor.key("Escape")
    wait_until(lambda: "Game Capture" not in editor.labels())

    x0, y0, x1, y1 = wait_until(expanded)[3]
    editor.pointer("move", f"{(x0+x1)/2},{(y0+y1)/2}")
    editor.key("shift+Space")
    editor.call({"Resize": {"width": 1024, "height": 560}})
    editor.wait_for(thumbnail)
    editor.shot("agent-compact-game-reply")
    editor.click(thumbnail)
    editor.wait_for("Game Capture")
    wait_until(lambda: editor.focused() == ["button", "Close"])
    editor.shot("agent-compact-game-preview")
    editor.key("Escape")
    wait_until(lambda: "Game Capture" not in editor.labels())
    wait_until(lambda: editor.focused() == ["button", thumbnail])
    assert int(snapshot(verifier)["revision"]) == int(restored["revision"]) + 1
    verify_files()
    print("Agent Enter, streamed guarded edit, native Undo, Stop, and fresh Allow Once passed "
          "without docked connection toasts.",
          flush=True)
    print("Agent Game image, Escape, keyboard reopening, and separate app isolation passed.",
          flush=True)

    def project_scene_is_open(filename):
        return any(row["scene"] and Path(row["scene"]).name == filename
                   for row in success(call(verifier, "project_list"))["projects"])

    def show_conversation(filename):
        if agent_composer(editor) is None:
            if any(role == "button" and label == "Agent" and bounds
                   for _, role, label, bounds, _ in editor.nodes()):
                editor.click("Agent")
            else:
                open_agent(editor)
        editor.wait_for(f"Scene · {filename}")
        x0, y0, x1, y1 = wait_until(lambda: agent_composer(editor))[3]
        if x1 - x0 < 950:
            editor.pointer("move", f"{(x0+x1)/2},{(y0+y1)/2}")
            editor.key("shift+Space")
        wait_until(lambda: (node := agent_composer(editor)) and node[3][2] - node[3][0] > 950)

    def switch_scene(filename):
        menu(editor, "File", "Open Scene…")
        editor.wait_for("Project Scenes")
        label = wait_until(lambda: next((label for label in editor.labels()
                                        if label.startswith(filename)), None))
        editor.click(label)
        if "Project Scenes" in editor.labels():
            editor.wait_for("Open")
            editor.click("Open")
        wait_until(lambda: "Project Scenes" not in editor.labels()
                   and project_scene_is_open(filename), seconds=35)
        show_conversation(filename)

    # Stop at the original saved revision without saving the earlier marker edit.
    menu(editor, "Edit", "Undo ")
    before = snapshot(verifier)
    assert not before["dirty"] and selection(before) == ("marker", 1, {"marker"}), before
    hierarchy_action, asset_action = "Show in Hierarchy", "Show in Assets"
    panel_labels = {"Recent Activity", "Connection Settings"}
    editor.wait_for("Send")
    assert panel_labels.isdisjoint(editor.labels())

    receipt = request_object_handoff(verifier, "door", before)
    assert receipt["review"] == "Choose Show in Hierarchy in AI Connection.", receipt
    assert {hierarchy_action, "Dismiss"}.isdisjoint(editor.labels())
    connection_panel(editor)
    editor.wait_for(hierarchy_action)
    editor.wait_for("Dismiss")
    editor.shot("agent-external-handoff-in-connection")
    assert selection(snapshot(verifier)) == selection(before)
    editor.click("Dismiss")
    wait_until(lambda: hierarchy_action not in editor.labels())
    assert selection(snapshot(verifier)) == selection(before)
    menu(editor, "Window", "AI Connection…")
    wait_until(lambda: panel_labels.isdisjoint(editor.labels()))

    def complete_reveal_turn(prompt, reply, action):
        enter(prompt)
        waiting_for_approval()
        allow_once()
        editor.wait_for(reply, seconds=25)
        editor.wait_for("Send")
        assert draft() == ""
        editor.wait_for(action)
        assert panel_labels.isdisjoint(editor.labels())

    complete_reveal_turn(agent_fixture.REVEAL_OBJECT_PROMPT, agent_fixture.REVEAL_OBJECT_REPLY,
                         hierarchy_action)
    assert selection(snapshot(verifier)) == selection(before)
    open_compact_agent_review(editor, hierarchy_action, "agent-handoff-hierarchy", focus_hint="Door")
    wait_until(lambda: selection(snapshot(verifier)) == ("door", 1, {"door"}))
    editor.shot("agent-handoff-hierarchy-selected")

    show_asset_browser(editor)
    decoy = Path(COUNTER_SOURCE).name
    wait_until(lambda: asset_tile(editor, decoy))
    editor.click(decoy)
    if COUNTER_SOURCE not in editor.labels():
        editor.click("Inspector")
    editor.wait_for(COUNTER_SOURCE)
    show_scene_agent(editor, editor.scene.name)
    complete_reveal_turn(agent_fixture.REVEAL_ASSET_PROMPT, agent_fixture.REVEAL_ASSET_REPLY,
                         asset_action)
    editor.wait_for(COUNTER_SOURCE)
    assert "Thumbnail Size" not in editor.labels()
    editor.shot("agent-handoff-asset")
    editor.click(asset_action)
    editor.wait_for("Thumbnail Size")
    editor.wait_for(agent_fixture.REVEAL_ASSET_SOURCE)
    wait_until(lambda: asset_action not in editor.labels())
    assert COUNTER_SOURCE not in editor.labels()
    editor.shot("agent-handoff-asset-selected")
    after = snapshot(verifier)
    assert guards(after) == guards(before) and not after["dirty"], after
    verify_files()
    print("External handoff stayed in AI Connection and Dismiss preserved selection. "
          "Completed Agent handoffs revealed the exact object and asset on creator action.", flush=True)

    editor.call({"Resize": {"width": 1280, "height": 800}})
    counter, tally = "counter.scene.json", "tally.scene.json"
    counter_draft = "Unsent Counter request."
    show_conversation(editor.scene.name)
    set_agent_draft(editor, counter_draft)
    assert draft() == counter_draft

    switch_scene(tally)
    retired = call(verifier, "scene_inspect")
    if retired.get("error", {}).get("code") == "bridge_unavailable":
        retired = call(verifier, "scene_inspect")
    expect_error(retired, "connection_changed")
    assert draft() == ""
    assert not {agent_fixture.FINAL_REPLY, thumbnail}.intersection(editor.labels())
    set_agent_draft(editor, agent_fixture.TALLY_PROMPT)
    assert draft() == agent_fixture.TALLY_PROMPT
    editor.shot("agent-tally-own-draft")

    switch_scene(counter)
    assert draft() == counter_draft
    editor.wait_for(agent_fixture.FINAL_REPLY)
    editor.wait_for(thumbnail)
    editor.shot("agent-counter-restored")
    editor.click(thumbnail)
    editor.wait_for("Game Capture")
    editor.shot("agent-counter-restored-game")
    editor.key("Escape")
    wait_until(lambda: editor.focused() == ["button", thumbnail])
    switch_scene(tally)
    assert draft() == agent_fixture.TALLY_PROMPT
    assert not {agent_fixture.FINAL_REPLY, thumbnail}.intersection(editor.labels())

    with socket.socket() as observer:
        observer.bind(("127.0.0.1", 0))
        observer.listen(1)
        observer.settimeout(10)
        (provider_directory / "tally-turn-port").write_text(
            str(observer.getsockname()[1]), encoding="utf-8")
        enter(agent_fixture.TALLY_PROMPT)
        waiting_for_approval()
        allow_once()
        editor.wait_for(agent_fixture.TALLY_PARTIAL, seconds=25)
        assert agent_stop() is not None
        assert thumbnail not in editor.labels()
        connected, _ = observer.accept()
        with connected:
            connected.settimeout(10)
            assert connected.recv(1) == b"1"
            switch_scene(counter)
            try:
                assert connected.recv(1) == b""
            except ConnectionResetError:
                pass

    assert draft() == counter_draft
    assert agent_fixture.TALLY_PARTIAL not in editor.labels()
    enter(agent_fixture.RESUME_PROMPT)
    waiting_for_approval()
    editor.shot("agent-counter-fresh-approval")
    allow_once()
    editor.wait_for(agent_fixture.RESUME_REPLY, seconds=25)
    editor.wait_for("Send")
    editor.wait_for(thumbnail)
    set_agent_draft(editor, counter_draft)
    assert draft() == counter_draft

    switch_scene(tally)
    editor.wait_for(agent_fixture.TALLY_PROMPT)
    editor.wait_for("Stopped")
    assert draft() == ""
    assert not {thumbnail, agent_fixture.TALLY_PARTIAL, agent_fixture.FINAL_REPLY,
                agent_fixture.RESUME_REPLY}.intersection(editor.labels())
    editor.shot("agent-tally-stopped")

    # Changing the closed file preserves its scene ID but invalidates the
    # saved-revision key. Restore the fixture even if the check fails.
    counter_path = editor.scene.parent / counter
    original_bytes = counter_path.read_bytes()
    try:
        counter_path.write_bytes(original_bytes + b"\n")
        switch_scene(counter)
        assert draft() == ""
        assert not {thumbnail, agent_fixture.FINAL_REPLY,
                    agent_fixture.RESUME_REPLY}.intersection(editor.labels())
        switch_scene(tally)
    finally:
        counter_path.write_bytes(original_bytes)
    verify_files()
    print("Agent keeps saved scene drafts and completed Game replies, retires in-flight turns, "
          "requires fresh approval, and clears changed revisions.", flush=True)

    project_root = editor.scene.parent
    proposed_file = f"{agent_fixture.PROPOSED_SCENE}.scene.json"
    landing = project_root / agent_fixture.LANDING_FILE
    original_scenes = {path.name for path in project_root.glob("*.scene.json")}
    review = "Review New Scene Request"
    dismiss = "Dismiss Scene Request"
    panel_labels = {"Recent Activity", "Connection Settings"}
    offers = provider_directory / "scene-create-offers.txt"

    def assert_no_new_scene():
        assert {path.name for path in project_root.glob("*.scene.json")} == original_scenes
        assert project_scene_is_open(tally)
        assert guards(snapshot(verifier)) == guards(tally_before)
        verify_files()

    def proposal_count():
        return len(offers.read_text(encoding="utf-8").splitlines()) if offers.exists() else 0

    def submit_proposal(previous, *, compact=False):
        no_review = panel_labels | {review, "Scene Name"}
        assert proposal_count() == previous and no_review.isdisjoint(editor.labels())
        enter(agent_fixture.CREATE_PROMPT)
        waiting_for_approval()
        assert proposal_count() == previous and no_review.isdisjoint(editor.labels())
        assert_no_new_scene()
        allow_once()
        editor.wait_for(f"{agent_fixture.CREATE_REPLY} Proposal {previous + 1}.", seconds=25)
        editor.wait_for("Send")
        assert draft() == "" and proposal_count() == previous + 1
        editor.wait_for(review)
        assert (panel_labels | {"Scene Name"}).isdisjoint(editor.labels())
        assert_no_new_scene()
        if compact:
            open_compact_agent_review(editor, review, "agent-new-scene-proposed")
        else:
            editor.click(review)
        editor.wait_for("Scene Name")
        editor.wait_for(f"Scene File  {proposed_file}")
        assert panel_labels.isdisjoint(editor.labels())
        assert_no_new_scene()

    def rename_scene(current_name, name):
        def current_field():
            return next((node_id for node_id, node in editor.tree()[2][0]
                         if node[0] == "textInput" and isinstance(node[-1], dict)
                         and node[-1].get("value") == current_name), None)

        field = wait_until(current_field)
        editor.events([{"AccessKitActionRequest": {
            "action": "focus", "targetTree": bytes(16), "targetNode": field, "data": None,
        }}])
        wait_until(lambda: editor.tree()[2][3] == field)
        editor.key("ctrl+A")
        editor.text(name)
        editor.wait_for(f"Scene File  {name}.scene.json")

    projects = success(call(verifier, "project_list"))["projects"]
    current, = (row for row in projects if row["scene"] and Path(row["scene"]).name == tally)
    target = {"project": current["id"]}
    approval(editor, verifier, "Allow Once", call(verifier, "project_connect", target))
    tally_before = snapshot(verifier)
    assert tally_before["scene_id"] == "button-counter-tally" and not tally_before["dirty"]

    editor.call({"Resize": {"width": 1024, "height": 560}})
    time.sleep(.5)
    show_scene_agent(editor, tally)
    submit_proposal(0, compact=True)
    editor.shot("agent-new-scene-cancel")
    editor.click("Cancel")
    wait_until(lambda: {"Scene Name", review}.isdisjoint(editor.labels()))
    assert_no_new_scene()

    show_asset_browser(editor)
    external = success(call_extra(verifier, "project_scene_create_request", {
        "name": "External Room", **guards(tally_before),
    }))
    assert external == {
        "status": "awaiting_creator", "file": "External Room.scene.json",
        "name": "External Room", "review": "AI Connection",
        "session_token": tally_before["session_token"], "revision": tally_before["revision"],
    }, external
    show_scene_agent(editor, tally)
    labels = editor.labels()
    assert (panel_labels | {review, dismiss, "Scene Name", external["file"]}).isdisjoint(labels), labels
    connection_panel(editor)
    editor.wait_for("New scene requested by Agent Dock Verifier")
    editor.wait_for(external["file"])
    editor.wait_for(review)
    editor.wait_for(dismiss)
    editor.shot("agent-new-scene-external-offer")
    editor.click(dismiss)
    wait_until(lambda: {review, dismiss, "Scene Name", external["file"]}.isdisjoint(editor.labels()))
    row_button(editor, "Recent Activity", "Close")
    wait_until(lambda: panel_labels.isdisjoint(editor.labels()))
    assert_no_new_scene()

    editor.call({"Resize": {"width": 1280, "height": 800}})
    time.sleep(.5)
    show_conversation(tally)
    submit_proposal(1)
    rename_scene(agent_fixture.PROPOSED_SCENE, "tally")
    editor.key("Enter")
    editor.wait_for("That scene filename already exists. Choose another name.")
    assert_no_new_scene()
    editor.shot("agent-new-scene-occupied")

    rename_scene("tally", "Landing")
    editor.shot("agent-new-scene-landing-review")
    editor.key("Enter")
    wait_until(lambda: landing.is_file() and project_scene_is_open(landing.name), seconds=35)
    assert {path.name for path in project_root.glob("*.scene.json")} == original_scenes | {landing.name}
    saved = json.loads(landing.read_text(encoding="utf-8"))
    assert saved["format"] == "rot-scene" and saved["format_version"] == 23
    assert saved["scene"]["id"] != tally_before["scene_id"]
    components = {component["type"]: component for item in saved["scene"]["objects"]
                  for component in item["components"]}
    assert components["camera"]["enabled"]
    assert components["light"]["enabled"] and components["light"]["kind"]["type"] == "directional"
    retired = call(verifier, "scene_inspect")
    if retired.get("error", {}).get("code") == "bridge_unavailable":
        retired = call(verifier, "scene_inspect")
    expect_error(retired, "connection_changed")

    (provider_directory / "landing-scene-id").write_text(saved["scene"]["id"], encoding="utf-8")
    show_conversation(landing.name)
    enter(agent_fixture.LANDING_PROMPT)
    waiting_for_approval()
    editor.shot("agent-new-scene-fresh-approval")
    allow_once()
    editor.wait_for(agent_fixture.LANDING_REPLY, seconds=25)
    editor.wait_for("Send")
    verify_files()
    print("Agent New Scene review verified Cancel, external Dismiss, occupied filename refusal, "
          "and the creator-named Landing with fresh approval.", flush=True)


def exercise_agent_build(editor, verifier, provider_directory, sample):
    project = editor.scene.parent
    destination = editor.out.parent / "Reviewed Counter"
    relocated = editor.out.parent / "Relocated Counter"
    generated = {".rot", ".rot-cache", ".rot-assets.json", ".rot-assets.lock"}

    def authored_files(root):
        return {path.relative_to(root): path.read_bytes()
                for path in root.rglob("*")
                if path.is_file() and path.relative_to(root).parts[0] not in generated
                and not path.name.endswith(".rot-lock")}

    original = authored_files(sample)
    title = "Build Application"
    review = "Review Build Request"
    dismiss = "Dismiss Build Request"
    panel_labels = {"Recent Activity", "Connection Settings"}
    approval_prompt = "Allow Codex in Agent to edit this project?"
    offer_file = provider_directory / "build-request-id"
    launches = provider_directory / "launches.txt"
    inspect_request = "creation_build_request_inspect"

    def verify_source():
        actual = authored_files(project)
        assert actual.keys() == original.keys(), (actual.keys() - original.keys(), original.keys() - actual.keys())
        for path, content in original.items():
            assert actual[path] == content, path

    def build_state():
        return success(call_extra(verifier, "creation_export_inspect", {}))

    def receipt(request_id):
        result = success(call_extra(verifier, inspect_request, {"request_id": request_id}))
        assert result["request_id"] == request_id, result
        return result

    def launch_count():
        return len(launches.read_text(encoding="utf-8").splitlines()) if launches.exists() else 0

    def request_build(previous=None):
        count = launch_count()
        assert (int(offer_file.read_text(encoding="utf-8")) if offer_file.is_file() else None) == previous
        set_agent_draft(editor, agent_fixture.BUILD_PROMPT)
        assert read_agent_draft(editor) == agent_fixture.BUILD_PROMPT
        assert launch_count() == count and (panel_labels | {review, title}).isdisjoint(editor.labels())
        editor.key("Enter")
        editor.wait_for(approval_prompt, seconds=25)
        editor.wait_for("Allow Once")
        assert (panel_labels | {review, title, "Allow Always"}).isdisjoint(editor.labels())
        assert (int(offer_file.read_text(encoding="utf-8")) if offer_file.is_file() else None) == previous
        assert not destination.exists()
        verify_source()
        time.sleep(.75)
        editor.click("Allow Once")
        editor.wait_for("Send", seconds=25)
        request_id = int(offer_file.read_text(encoding="utf-8"))
        assert request_id != previous and launch_count() == count + 1
        editor.wait_for(f"{agent_fixture.BUILD_REPLY} Request {request_id}.")
        assert read_agent_draft(editor) == ""
        pending = receipt(request_id)
        assert pending["state"] == "awaiting_review" and not pending["published"], pending
        state = build_state()
        assert state["build"]["state"] == "idle", state
        assert state["request_readiness"]["reason"]["code"] == "build_request_busy", state
        assert title not in editor.labels() and not destination.exists()
        verify_source()
        return request_id

    def open_review(request_id, *, compact=False):
        assert panel_labels.isdisjoint(editor.labels())
        editor.wait_for(review)
        if compact:
            open_compact_agent_review(editor, review, "agent-build-entry")
        else:
            editor.click(review)
        editor.wait_for(title)
        editor.wait_for("Build requested by Codex in Agent")
        editor.wait_for("Startup Scene  counter.scene.json")
        editor.wait_for("Build Folder")
        wait_until(lambda: "Preparing startup scene…" not in editor.labels(), seconds=25)
        assert "Build and Run" not in editor.labels()
        assert panel_labels.isdisjoint(editor.labels())
        result = receipt(request_id)
        assert result["state"] == "reviewing" and not result["published"], result
        assert not destination.exists()

    approval(editor, verifier, "Allow Once")
    editor.call({"Resize": {"width": 1280, "height": 800}})
    time.sleep(.5)
    base = snapshot(verifier)
    assert base["scene_id"] == "button-counter" and not base["dirty"], base
    marker = current_object(verifier, "marker")["transform"]
    success(edit(verifier, "marker", moved(marker, .25), base))
    readiness = build_state()["request_readiness"]
    assert readiness["state"] == "blocked" and readiness["reason"]["code"] == "scene_unsaved", readiness
    menu(editor, "Edit", "Undo ")
    assert not snapshot(verifier)["dirty"]
    assert current_object(verifier, "marker")["transform"] == marker
    wait_until(lambda: build_state()["request_readiness"]["state"] == "available", seconds=25)
    editor.call({"Resize": {"width": 1024, "height": 560}})
    time.sleep(.5)
    show_scene_agent(editor, editor.scene.name)

    abandoned = request_build()
    open_review(abandoned, compact=True)
    editor.shot("agent-build-cancel-review")
    editor.key("Escape")
    wait_until(lambda: title not in editor.labels() and review not in editor.labels())
    cancelled = receipt(abandoned)
    assert cancelled["state"] == "cancelled" and not cancelled["published"], cancelled
    assert not destination.exists()
    verify_source()

    editor.call({"Resize": {"width": 1280, "height": 800}})
    time.sleep(.5)
    show_asset_browser(editor)
    state = snapshot(verifier)
    assets = success(call(verifier, "asset_inspect"))
    external = success(call_extra(verifier, "creation_build_request", {
        **guards(state), "expected_asset_revision": assets["asset_revision"],
    }))
    external_id = external["request_id"]
    assert external["state"] == "awaiting_review" and external["review"] == f"AI Connection → {review}", external
    assert external_id != abandoned
    assert receipt(external_id)["state"] == "awaiting_review"
    show_scene_agent(editor, editor.scene.name)
    assert agent_composer(editor) is not None
    assert (panel_labels | {review, dismiss, title}).isdisjoint(editor.labels())
    connection_panel(editor)
    editor.wait_for("Build requested by Agent Build Verifier")
    editor.wait_for(review)
    editor.wait_for(dismiss)
    editor.shot("agent-build-external-offer")
    editor.click(dismiss)
    wait_until(lambda: {review, dismiss, title}.isdisjoint(editor.labels()))
    discarded = receipt(external_id)
    assert discarded["state"] == "cancelled" and not discarded["published"], discarded
    row_button(editor, "Recent Activity", "Close")
    wait_until(lambda: panel_labels.isdisjoint(editor.labels()))
    assert not destination.exists()
    verify_source()

    request_id = request_build(abandoned)
    assert request_id != external_id
    open_review(request_id)
    assert editor.focused() and editor.focused()[0] == "textInput", editor.focused()
    editor.key("ctrl+A")
    editor.text(str(destination))
    tree = editor.tree()[2]
    field = dict(tree[0])[tree[3]][-1]
    assert field.get("value") == str(destination), field
    assert not destination.exists()
    editor.shot("agent-build-review")
    editor.click("Build")

    def completed():
        result = receipt(request_id)
        assert result["state"] in ("running", "completed"), result
        return result if result["state"] == "completed" else None

    result = wait_until(completed, seconds=90)
    assert result["published"] is True and result["output_format"] == "folder", result
    reported = Path(result["destination"])
    assert reported.samefile(destination), (reported, destination)
    wrong_id = next(candidate for candidate in range(1, 5) if candidate not in (abandoned, external_id, request_id))
    expect_error(call_extra(verifier, inspect_request, {"request_id": wrong_id}), "unknown_build_request")

    def click_button(label, *, near_right=False):
        bounds = wait_until(lambda: next(
            (node[3] for node in editor.nodes() if node[1] == "button" and node[2] == label
             and node[3] and node[4] & 1), None))
        x0, y0, x1, y1 = bounds
        assert x1 - x0 > 8 and y1 > y0 and min(x0, y0) >= 0, (label, bounds)
        point = f"{x1 - 3 if near_right else (x0 + x1) / 2},{(y0 + y1) / 2}"
        editor.pointer("move", point)
        editor.pointer("down", point)
        editor.pointer("up", point)

    # An accessibility action can reach Send even through a floating result.
    # A real pointer at its right edge must reach only our local test provider.
    details = "Build Details"
    dismiss_result = "Dismiss Build Result"
    open_folder = "Open Build Folder"
    editor.wait_for(details)
    editor.wait_for(dismiss_result)
    assert open_folder not in editor.labels()
    editor.shot("agent-build-completed")
    assert Path(editor.extra_env[agent_fixture.FIXTURE_DIRECTORY]) == provider_directory
    count = launch_count()
    set_agent_draft(editor, agent_fixture.BUILD_CHECK_PROMPT)
    assert read_agent_draft(editor) == agent_fixture.BUILD_CHECK_PROMPT
    click_button("Send", near_right=True)
    editor.wait_for(approval_prompt, seconds=25)
    editor.wait_for("Allow Once")
    time.sleep(.75)  # The approval prompt ignores input during its first half-second.
    assert agent_fixture.BUILD_CHECK_REPLY not in editor.labels()
    editor.click("Allow Once")
    editor.wait_for(agent_fixture.BUILD_CHECK_REPLY, seconds=30)
    assert launch_count() == count + 1 and not read_agent_draft(editor)
    assert receipt(request_id) == result
    editor.shot("agent-build-followup")

    click_button(details)
    editor.wait_for(open_folder)
    editor.shot("agent-build-details")
    editor.key("Escape")
    wait_until(lambda: open_folder not in editor.labels() and editor.focused() == ["button", details])
    editor.key("Enter")
    editor.wait_for(open_folder)
    editor.key("Escape")
    wait_until(lambda: open_folder not in editor.labels() and editor.focused() == ["button", details])
    click_button(dismiss_result)
    wait_until(lambda: details not in editor.labels() and dismiss_result not in editor.labels())
    assert launch_count() == count + 1 and receipt(request_id) == result
    print("The pointer reached Send beside the result. The fixture verified the finished build. "
          "Build Details opened, returned focus and was dismissed.", flush=True)
    verify_source()

    destination.rename(relocated)
    application = relocated / ("application.exe" if os.name == "nt" else "application")
    descriptor = relocated / "app.json"
    assert application.is_file() and descriptor.is_file()
    for name, source in (("LICENSE-MIT", "LICENSE-MIT"), ("LICENSE-APACHE", "LICENSE-APACHE"),
                         ("THIRD_PARTY_NOTICES.txt", "packaging/GAME-NOTICES.txt")):
        notice = relocated / name
        assert not notice.is_symlink() and notice.read_bytes() == (ROOT / source).read_bytes(), name
    run = subprocess.run(
        [str(application), "--creation", str(descriptor), "--headless", "--ticks", "2"],
        cwd=relocated.parent, env={**os.environ, **editor.extra_env},
        check=True, capture_output=True, text=True, encoding="utf-8", timeout=30,
    )
    player = json.loads(run.stdout)
    assert player["scene_id"] == base["scene_id"] and player["tick"] == "2", player
    assert player["initialized"] is True and player["input"]["ended"] == "ticks", player
    verify_source()
    print("Agent Build verified dirty readiness, stale guards, Cancel, external Dismiss, exact "
          "publication and a relocated two-tick Counter run.", flush=True)


def seed_agent_fault(fixture):
    source = fixture / agent_fixture.FAULT_SOURCE
    original = source.read_bytes()
    callback = b"        -- The Tally scene has no Press action, so host.button fails there."
    assert original.count(callback) == 1
    line = original[:original.index(callback)].count(b"\n") + 1
    # Let Play accept the authored frame, then fault on its first update.
    statement = f'        error("{agent_fixture.FAULT_MARKER}: " .. string.rep("x", 650))'
    changed = original.replace(callback, statement.encode("ascii") + b"\n" + callback)
    source.write_bytes(changed)
    sidecar = json.loads(source.with_suffix(".lua.rotmeta").read_text(encoding="utf-8"))
    return {
        "line": line,
        "source": {"source": agent_fixture.FAULT_SOURCE, "asset_id": sidecar["id"],
                   "accepted_hash": sha256(changed).hexdigest()},
    }


def select_agent_fault(editor, marker, location):
    if "Clear on Play" not in editor.labels():
        x0, y0, x1, y1 = wait_until(lambda: next(
            (bounds for _, role, label, bounds, _ in editor.nodes()
             if role == "button" and bounds and
             (label == "Console" or label.startswith("Console ("))), None))
        # An error can change the tab label between finding it and clicking it.
        point = f"{(x0 + x1) / 2},{(y0 + y1) / 2}"
        editor.pointer("down", point)
        editor.pointer("up", point)
        editor.wait_for("Clear on Play")
    row = wait_until(lambda: next(
        (label for _, role, label, bounds, _ in editor.nodes()
         if role == "button" and bounds and "[Script]" in label and marker in label), None),
        seconds=30,
    )
    editor.click(row)
    editor.wait_for(location)
    editor.wait_for("Draft in Agent")


def exercise_agent_fault(editor, provider_directory, fixture, fault):
    prompt = agent_fixture.FAULT_PROMPT
    marker = agent_fixture.FAULT_MARKER
    location = f"{agent_fixture.FAULT_SOURCE}:{fault['line']}"
    caption = f"Lua fault · {location}"
    remove = "Remove Lua Fault"
    launches = provider_directory / "launches.txt"
    approval_prompt = "Allow Codex in Agent to edit this project?"

    def no_turn():
        assert not launches.exists(), "Draft in Agent launched a provider before Send"
        assert approval_prompt not in editor.labels() and "Allow Once" not in editor.labels()

    def draft_fault():
        editor.click("Draft in Agent")
        editor.wait_for(caption)
        editor.wait_for(remove)

    editor.call({"Resize": {"width": 1280, "height": 800}})
    agent_composer(editor) or open_agent(editor)
    set_agent_draft(editor, "Keep these existing words.")
    editor.click("Play")
    select_agent_fault(editor, marker, location)
    editor.shot("agent-fault-selected-console")
    message = wait_until(lambda: next(
        (label for _, role, label, _, _ in editor.nodes()
         if role == "multilineTextInput" and marker in label), None))
    assert location in message and len(message) > 512, message
    # The Console caps the reference at 512 characters, including the ellipsis.
    fault["message"] = "".join(char for char in message[:511] + "…"
                               if category(char) != "Cc" or char in "\n\t")
    (provider_directory / "expected-fault.json").write_text(
        json.dumps(fault, ensure_ascii=True), encoding="utf-8")
    draft_fault()
    assert read_agent_draft(editor) == "Keep these existing words."
    no_turn()
    editor.shot("agent-fault-attached-draft")
    set_agent_draft(editor, prompt)
    editor.click(remove)
    wait_until(lambda: caption not in editor.labels())
    assert read_agent_draft(editor) == prompt
    no_turn()
    editor.shot("agent-fault-removed-draft")

    select_agent_fault(editor, marker, location)
    draft_fault()
    assert read_agent_draft(editor) == prompt
    no_turn()
    editor.click("Send")
    editor.wait_for(approval_prompt, seconds=25)
    editor.wait_for("Allow Once")
    assert "Allow Always" not in editor.labels()
    assert agent_fixture.FAULT_REPLY not in editor.labels()
    editor.shot("agent-fault-allow-once")
    time.sleep(.75)
    editor.click("Allow Once")
    editor.wait_for(agent_fixture.FAULT_REPLY, seconds=25)
    editor.wait_for("Send")
    assert launches.read_text(encoding="utf-8").splitlines() == ["started"]
    editor.shot("agent-fault-readback")

    select_agent_fault(editor, marker, location)
    draft_fault()
    set_agent_draft(editor, "Keep this in Counter.")
    source = fixture / agent_fixture.FAULT_SOURCE
    captured_bytes = source.read_bytes()
    stale = "The attached Lua fault is out of date. Remove it or attach a current fault."
    try:
        source.write_bytes(captured_bytes + b"\n-- Changed after the Console fault.\n")
        editor.wait_for(stale, seconds=25)
        editor.click("Send")
        editor.wait_for(stale)
        assert read_agent_draft(editor) == "Keep this in Counter."
        assert launches.read_text(encoding="utf-8").splitlines() == ["started"]
        assert approval_prompt not in editor.labels()
        editor.shot("agent-fault-stale-source")
    finally:
        source.write_bytes(captured_bytes)

    # Retire the unsent attachment by opening a sibling through the editor.
    if "Stop" in editor.labels():
        editor.click("Stop")
    open_tally_in_agent(editor)
    assert read_agent_draft(editor) == "" and caption not in editor.labels() and remove not in editor.labels()
    assert launches.read_text(encoding="utf-8").splitlines() == ["started"]
    editor.shot("agent-fault-sibling")
    print("Console Lua draft, exact bounded reference, Allow Once runtime read, stale source refusal, "
          "and sibling isolation passed.",
          flush=True)


def open_tally_in_agent(editor):
    open_scene_in_agent(editor, "tally.scene.json")


def show_scene_agent(editor, filename):
    if agent_composer(editor) is None:
        if any(role == "button" and label == "Agent" and bounds
               for _, role, label, bounds, _ in editor.nodes()):
            editor.click("Agent")
        else:
            open_agent(editor)
    editor.wait_for(f"Scene · {filename}", seconds=25)


def open_scene_in_agent(editor, filename):
    menu(editor, "File", "Open Scene…")
    editor.wait_for("Project Scenes")
    row = wait_until(lambda: next(
        (label for label in editor.labels() if label.startswith(filename)), None))
    editor.click(row)
    if "Project Scenes" in editor.labels():
        editor.wait_for("Open")
        editor.click("Open")
    wait_until(lambda: "Project Scenes" not in editor.labels())
    show_scene_agent(editor, filename)


def seed_imported_attachment(fixture):
    imports = []
    for name, asset_id, text in (
        ("AgentProbe.lua", "asset-a661073d5d2d64f7ebe45dac", b"-- Expected click target\nreturn {}\n"),
        ("AgentProbes.lua", "asset-a2b21ce5b3209d3d41624086", b"-- Similarly named decoy\nreturn {}\n"),
    ):
        relative = f"Assets/{name}"
        source = fixture / relative
        source.write_bytes(text)
        source.with_suffix(".lua.rotmeta").write_text(json.dumps({"id": asset_id}), encoding="utf-8")
        imports.append({"id": asset_id, "source": relative, "kind": "script", "status": "ready",
                        "hash": sha256(text).hexdigest()})
    return imports


def asset_tile(editor, name):
    return next((node for node in editor.nodes()
                 if node[1] == "button" and node[2] == name and node[3]), None)


def show_asset_browser(editor):
    if "Thumbnail Size" not in editor.labels():
        tab = next((bounds for _, _, label, bounds, _ in editor.nodes()
                    if label == "Assets" and bounds and bounds[1] > 100), None)
        if tab is None:
            menu(editor, "Window", "Assets")
        else:
            x0, y0, x1, y1 = tab
            center = f"{(x0 + x1) / 2},{(y0 + y1) / 2}"
            # egui counts a press and its release as a click only within 0.8 s,
            # and a hosted machine that draws in software can take longer.
            for attempt in range(1, 4):
                editor.pointer("down", center)
                editor.pointer("up", center)
                deadline = time.monotonic() + 5
                while time.monotonic() < deadline and "Thumbnail Size" not in editor.labels():
                    time.sleep(.1)
                if "Thumbnail Size" in editor.labels():
                    break
                print(f"The Assets tab did not open on click {attempt}.", flush=True)
    editor.wait_for("Thumbnail Size")


def open_asset_context(editor, name):
    show_asset_browser(editor)
    x0, y0, x1, y1 = wait_until(lambda: asset_tile(editor, name))[3]
    position = {"x": (x0 + x1) / 2, "y": (y0 + y1) / 2}
    for pressed in (True, False):
        editor.events([{"PointerMoved": position}, {"PointerButton": {
            "pos": position, "button": "Secondary", "pressed": pressed, "modifiers": MODS,
        }}])


def attach_asset_to_agent(editor, name):
    open_asset_context(editor, name)
    control = wait_until(lambda: next((label for _, role, label, _, actions in editor.nodes()
                                        if role == "button" and label.startswith("Attach to Agent")
                                        and actions & 1), None))
    editor.click(control)
    editor.wait_for(f"Asset · {name}")
    editor.wait_for("Remove Asset Attachment")


def refuse_changed_attachment(editor, source, stale_draft, launch_count, capture):
    if os.name != "nt":
        return None
    attach_asset_to_agent(editor, source.name)
    set_agent_draft(editor, stale_draft)
    assert read_agent_draft(editor) == stale_draft
    original = source.read_bytes()
    approval_prompt = "Allow Codex in Agent to edit this project?"
    reasons = (
        "The attached asset changed. Remove it or attach the current asset.",
        "Attached asset unavailable",
    )

    def refusal():
        labels = editor.labels()
        assert launch_count() == 1 and approval_prompt not in labels
        return next((reason for reason in reasons if reason in labels), None)

    try:
        # Change the pinned bytes without changing the valid asset or its sidecar ID.
        source.write_bytes(original + b"\n")
        editor.key("Enter")
        reason = wait_until(refusal, seconds=25)
        editor.wait_for("Send")
        assert read_agent_draft(editor) == stale_draft
        assert launch_count() == 1 and approval_prompt not in editor.labels()
        editor.shot(capture)
        return reason
    finally:
        source.write_bytes(original)


def exercise_agent_imported_asset(editor, provider_directory, fixture, imports):
    target, decoy = (Path(entry["source"]).name for entry in imports)
    prompt = agent_fixture.IMPORTED_ASSET_PROMPT
    remove = "Remove Asset Attachment"
    approval_prompt = "Allow Codex in Agent to edit this project?"
    launches = provider_directory / "launches.txt"
    (provider_directory / "expected-imported-asset.json").write_text(json.dumps(imports[0]), encoding="utf-8")

    def launch_count():
        return len(launches.read_text(encoding="utf-8").splitlines()) if launches.exists() else 0

    editor.call({"Resize": {"width": 1280, "height": 800}})
    agent_composer(editor) or open_agent(editor)
    set_agent_draft(editor, prompt)
    assert read_agent_draft(editor) == prompt
    show_asset_browser(editor)
    wait_until(lambda: asset_tile(editor, target) and asset_tile(editor, decoy))
    editor.click(decoy)
    editor.wait_for(imports[1]["source"])
    attach_asset_to_agent(editor, target)
    assert read_agent_draft(editor) == prompt and launch_count() == 0
    editor.shot("imported-asset-clicked")
    editor.click(remove)
    wait_until(lambda: remove not in editor.labels())
    assert read_agent_draft(editor) == prompt and launch_count() == 0
    editor.shot("imported-asset-removed")

    attach_asset_to_agent(editor, decoy)
    attach_asset_to_agent(editor, target)
    assert f"Asset · {decoy}" not in editor.labels()
    assert read_agent_draft(editor) == prompt and launch_count() == 0
    assert approval_prompt not in editor.labels()
    editor.click("Send")
    editor.wait_for(approval_prompt, seconds=25)
    editor.wait_for("Allow Once")
    assert "Allow Always" not in editor.labels() and agent_fixture.IMPORTED_ASSET_REPLY not in editor.labels()
    editor.shot("imported-asset-allow-once")
    time.sleep(.75)
    editor.click("Allow Once")
    editor.wait_for(agent_fixture.IMPORTED_ASSET_REPLY, seconds=25)
    editor.wait_for("Send")
    assert launch_count() == 1
    editor.shot("imported-asset-readback")

    attach_asset_to_agent(editor, target)
    stale_draft = "Keep this stale attachment in Counter."
    set_agent_draft(editor, stale_draft)
    assert read_agent_draft(editor) == stale_draft
    if os.name == "nt":
        source = fixture / imports[0]["source"]
        original = source.read_bytes()
        reasons = {
            "Attached asset unavailable",
            "The attached asset changed. Remove it or attach the current asset.",
        }
        try:
            source.unlink()
            # Attempt Send without waiting for the asset watcher to refresh.
            editor.key("Enter")
            wait_until(lambda: reasons.intersection(editor.labels()), seconds=25)
            assert read_agent_draft(editor) == stale_draft
            assert launch_count() == 1 and approval_prompt not in editor.labels()
            editor.shot("imported-asset-stale")
        finally:
            source.write_bytes(original)

    open_tally_in_agent(editor)
    assert read_agent_draft(editor) == "" and remove not in editor.labels()
    assert not any(label.startswith("Asset · ") for label in editor.labels())
    assert launch_count() == 1
    editor.shot("imported-asset-sibling")
    print("Imported asset attachment verified the clicked ID, preserved the draft, used Allow Once, "
          "and stayed out of the sibling scene.", flush=True)
    if os.name == "nt":
        print("Windows refused the missing source before provider launch.", flush=True)


def seed_agent_materials(fixture):
    scene_file = fixture / "counter.scene.json"
    document = json.loads(scene_file.read_text(encoding="utf-8"))
    scene = document["scene"]
    expected = {}
    for role, name, roughness, component_id in (
        ("target", "Agent Copper", .25, "ground-mesh"),
        ("decoy", "Agent Copper Patina", .75, "marker-mesh"),
    ):
        asset_id = f"material-agent-copper-{role}"
        relative = f"Assets/{name}.material.json"
        source = fixture / relative
        material = {
            "name": name, "tint": [.75, .5, .25], "filter": "linear", "address": "repeat",
            "response": {"type": "dielectric", "roughness": roughness},
        }
        content = json.dumps({
            "format": "rot-material", "format_version": 1, "material": material,
        }).encode("utf-8")
        source.write_bytes(content)
        source.with_name(source.name + ".rotmeta").write_text(
            json.dumps({"id": asset_id}), encoding="utf-8",
        )
        scene.setdefault("materials", {})[asset_id] = material
        renderer, = (component for obj in scene["objects"] for component in obj["components"]
                     if component["id"] == component_id)
        renderer["material"] = asset_id
        expected[role] = {"id": asset_id, "name": name, "source": relative, "kind": "material",
                          "source_hash": sha256(content).hexdigest(), "roughness": roughness}
    scene_file.write_text(json.dumps(document, indent=2) + "\n", encoding="utf-8")
    return expected


def exercise_agent_material(editor, provider_directory, fixture, expected):
    target, decoy = (Path(expected[role]["source"]).name for role in ("target", "decoy"))
    prompt = agent_fixture.MATERIAL_PROMPT
    remove = "Remove Asset Attachment"
    approval_prompt = "Allow Codex in Agent to edit this project?"
    launches = provider_directory / "launches.txt"
    readback = provider_directory / "material-readback.json"
    (provider_directory / "expected-material.json").write_text(json.dumps(expected), encoding="utf-8")

    def launch_count():
        return len(launches.read_text(encoding="utf-8").splitlines()) if launches.exists() else 0

    def assert_draft():
        assert read_agent_draft(editor) == prompt
        assert launch_count() == 0 and approval_prompt not in editor.labels()

    editor.call({"Resize": {"width": 1280, "height": 800}})
    agent_composer(editor) or open_agent(editor)
    set_agent_draft(editor, prompt)
    show_asset_browser(editor)
    wait_until(lambda: asset_tile(editor, target) and asset_tile(editor, decoy))
    editor.click(decoy)
    editor.wait_for(expected["decoy"]["source"])
    attach_asset_to_agent(editor, target)
    assert_draft()
    editor.shot("material-attached")
    editor.click(remove)
    wait_until(lambda: remove not in editor.labels() and f"Asset · {target}" not in editor.labels())
    assert_draft()
    editor.shot("material-removed")
    attach_asset_to_agent(editor, target)
    assert_draft()
    editor.click("Send")
    editor.wait_for(approval_prompt, seconds=25)
    editor.wait_for("Allow Once")
    assert "Allow Always" not in editor.labels() and not readback.exists()
    assert agent_fixture.MATERIAL_REPLY not in editor.labels()
    editor.shot("material-allow-once")
    time.sleep(.75)
    editor.click("Allow Once")
    editor.wait_for(agent_fixture.MATERIAL_REPLY, seconds=25)
    editor.wait_for("Send")
    assert launch_count() == 1
    result = json.loads(readback.read_text(encoding="utf-8"))
    editor.shot("material-readback")

    stale = refuse_changed_attachment(editor, fixture / expected["target"]["source"],
                                      "Read the attached material after its source changes.",
                                      launch_count, "material-stale")
    print("Native material attachment passed remove, reattach, Allow Once and stock MCP readback.", flush=True)
    if stale is not None:
        print(f"Windows refused the changed source before provider launch. {stale}", flush=True)
    return {"expected": expected, "readback": result, "provider_launches": launch_count(),
            "approval": "Allow Once", "stale_source_refusal": stale}


def seed_agent_prefab_asset(fixture):
    assets = fixture / "Assets"
    # The saved market has content hashes for the original prefab bytes.
    # Normalize the scratch copy when checkout applied Windows line endings.
    for source in assets.glob("*.prefab"):
        original = source.read_bytes()
        normalized = original.replace(b"\r\n", b"\n")
        if original != normalized:
            source.write_bytes(normalized)
    variant = assets / "Blue Stall.prefab"
    variant_sidecar = variant.with_suffix(".prefab.rotmeta")
    base_sidecar = assets / "Market Stall.prefab.rotmeta"
    return {
        "id": json.loads(variant_sidecar.read_bytes())["id"], "kind": "prefab",
        "source": variant.relative_to(fixture).as_posix(),
        "source_hash": sha256(variant.read_bytes()).hexdigest(),
        "base_asset_id": json.loads(base_sidecar.read_bytes())["id"],
    }


def exercise_asset_move(editor, client):
    """Move a nested prefab twice while an approved app follows its ID."""
    approval(editor, client, "Allow Once")
    tools = {item["name"] for item in client.request("tools/list", {})["result"]["tools"]}
    project = editor.scene.parent
    leaf = "Lantern.prefab"
    asset_id = "prefab-nested-lantern"
    original = f"Assets/{leaf}"
    moved = f"Assets/Lights/{leaf}"
    pair = {ext: (project / (original + ext)).read_bytes() for ext in ("", ".rotmeta")}

    def invoke(name, params):
        return (call if name in tools else call_extra)(client, name, params)

    def uses(source):
        def ready():
            response = invoke("asset_find_uses", {"asset_id": asset_id})
            if response.get("error", {}).get("code") == "assets_loading":
                return None
            result = success(response)
            return result if result["source"] == source else None

        result = wait_until(ready, 30)
        assert result["asset_id"] == asset_id and not result["partial"], result
        assert len(result["open_scene"]["instances"]) == 4, result
        assert not result["open_scene"]["unsaved_changes"], result
        return result["files"]

    def primary(node):
        x0, y0, x1, y1 = node[3]
        point = f"{(x0 + x1) / 2},{(y0 + y1) / 2}"
        for action in ("move", "down", "up"):
            editor.pointer(action, point)

    def visible(label):
        return [n for n in editor.nodes() if n[3] and n[2].replace("\\", "/") == label]

    def choose(folder, *, cancel=False):
        open_asset_context(editor, leaf)
        primary(wait_until(lambda: next((n for n in editor.nodes()
                                         if n[1] == "button" and n[3]
                                         and n[2].startswith("Move to Folder")), None)))
        editor.wait_for("Move to Folder")
        chooser = wait_until(lambda: next((n for n in editor.nodes()
                                           if n[3] and "Choose a folder" in n[2]), None))
        # "Assets" also appears on the window menu and the dock. Choose a
        # newly opened entry under the combo, independent of display scale.
        previous = {n[0] for n in visible(folder)}
        primary(chooser)
        item = wait_until(lambda: next((n for n in visible(folder) if n[0] not in previous), None))
        primary(item)
        wait_until(lambda: visible(f"{folder}/{leaf}"))
        if cancel:
            editor.shot("move-choose-folder")
            editor.key("Escape")
        else:
            cancel_row = wait_until(lambda: visible("Cancel"))[-1][3]
            primary(wait_until(lambda: next((n for n in visible("Move") if n[1] == "button"
                                             and n[3][1] <= (cancel_row[1] + cancel_row[3]) / 2 <= n[3][3]), None)))
        wait_until(lambda: "Move to Folder" not in editor.labels())

    def verify(path, previous):
        wait_until(lambda: all((project / (path + ext)).is_file() and
                               not (project / (previous + ext)).exists() for ext in pair), 30)
        assert uses(path) == initial
        for ext, saved in pair.items():
            assert (project / (path + ext)).read_bytes() == saved
        assert asset_tile(editor, leaf)
        print(f"Verified {path}, both files and four uses of {asset_id}", flush=True)

    initial = uses(original)
    show_asset_browser(editor)
    primary(wait_until(lambda: asset_tile(editor, "Blue Stall.prefab")))
    choose("Assets/Lights", cancel=True)
    verify(original, moved)
    choose("Assets/Lights")
    verify(moved, original)
    editor.shot("move-lantern")
    success(invoke("scene_rename", {**guards(snapshot(client)), "object_id": "camera",
                                    "name": "Market Beacon"}))
    wait_until(lambda: current_object(client, "camera")["name"] == "Market Beacon")
    menu(editor, "Edit", "Undo")
    wait_until(lambda: current_object(client, "camera")["name"] == "Overlook")
    verify(moved, original)
    choose("Assets")
    verify(original, moved)
    editor.shot("move-returned")


def exercise_agent_prefab_asset(editor, provider_directory, fixture, expected):
    variant = Path(expected["source"]).name
    selected_source = "Assets/Market Stall.prefab"
    prompt = agent_fixture.PREFAB_ASSET_PROMPT
    remove = "Remove Asset Attachment"
    approval_prompt = "Allow Codex in Agent to edit this project?"
    launches = provider_directory / "launches.txt"
    readback = provider_directory / "prefab-asset-readback.json"
    (provider_directory / "expected-prefab-asset.json").write_text(json.dumps(expected), encoding="utf-8")

    def launch_count():
        return len(launches.read_text(encoding="utf-8").splitlines()) if launches.exists() else 0

    def assert_draft():
        editor.wait_for(selected_source)
        assert read_agent_draft(editor) == prompt
        assert launch_count() == 0 and approval_prompt not in editor.labels()

    editor.call({"Resize": {"width": 1280, "height": 800}})
    show_scene_agent(editor, "market.scene.json")
    set_agent_draft(editor, prompt)
    show_asset_browser(editor)
    base = Path(selected_source).name
    wait_until(lambda: asset_tile(editor, variant) and asset_tile(editor, base))
    editor.click(base)
    editor.wait_for(selected_source)
    attach_asset_to_agent(editor, variant)
    assert_draft()
    editor.shot("prefab-asset-attached")

    conversation_controls = None
    if os.name == "nt":
        warning_prefix = "Could not read the saved conversation."
        assert not any(label.startswith(warning_prefix) for label in editor.labels())
        editor.click("Conversation")
        editor.wait_for("Save Conversation")
        editor.wait_for("Forget Saved Conversation")
        assert any(label == "Save Conversation" and actions & 1
                   for _, _, label, _, actions in editor.nodes())
        assert not any(label.startswith(warning_prefix) for label in editor.labels())
        editor.shot("prefab-asset-conversation")
        editor.key("Escape")
        wait_until(lambda: "Save Conversation" not in editor.labels())
        conversation_controls = True

    editor.click(remove)
    wait_until(lambda: remove not in editor.labels() and f"Asset · {variant}" not in editor.labels())
    assert_draft()
    editor.shot("prefab-asset-removed")
    attach_asset_to_agent(editor, variant)
    assert_draft()
    editor.click("Send")
    editor.wait_for(approval_prompt, seconds=25)
    editor.wait_for("Allow Once")
    assert "Allow Always" not in editor.labels() and not readback.exists()
    assert agent_fixture.PREFAB_ASSET_REPLY not in editor.labels()
    editor.shot("prefab-asset-allow-once")
    time.sleep(.75)
    editor.click("Allow Once")
    editor.wait_for(agent_fixture.PREFAB_ASSET_REPLY, seconds=25)
    editor.wait_for("Send")
    editor.wait_for(selected_source)
    assert launch_count() == 1
    result = json.loads(readback.read_text(encoding="utf-8"))
    editor.shot("prefab-asset-readback")

    stale = refuse_changed_attachment(editor, fixture / expected["source"],
                                      "Read the Blue Stall variant after its file changes.",
                                      launch_count, "prefab-asset-stale")

    print("Native prefab attachment passed remove, reattach, Allow Once and stock MCP readback.", flush=True)
    if stale is not None:
        print(f"Windows refused the changed prefab before provider launch. {stale}", flush=True)
    return {"expected": expected, "readback": result, "provider_launches": launch_count(),
            "selected_source": selected_source, "approval": "Allow Once",
            "conversation_controls_without_warning": conversation_controls, "stale_source_refusal": stale}


def animation_clip_fixture(fixture):
    path = "Assets/Open.anim.json"
    source = fixture / path
    content = source.read_bytes()
    sidecar = source.with_name(source.name + ".rotmeta")
    return {"clip_id": json.loads(sidecar.read_bytes())["id"], "path": path,
            "digest": sha256(content).hexdigest(), "clip": json.loads(content)}


def exercise_agent_animation_clip(editor, provider_directory, fixture):
    expected = animation_clip_fixture(fixture)
    target = Path(expected["path"]).name
    selected_source = "Assets/Spin.anim.json"
    selected_tile = Path(selected_source).name
    prompt = agent_fixture.ANIMATION_CLIP_PROMPT
    remove = "Remove Asset Attachment"
    approval_prompt = "Allow Codex in Agent to edit this project?"
    launches = provider_directory / "launches.txt"
    readback = provider_directory / "animation-clip-readback.json"
    (provider_directory / "expected-animation-clip.json").write_text(
        json.dumps(expected), encoding="utf-8",
    )

    def launch_count():
        return len(launches.read_text(encoding="utf-8").splitlines()) if launches.exists() else 0

    def assert_draft():
        editor.wait_for(selected_source)
        assert read_agent_draft(editor) == prompt
        assert launch_count() == 0 and approval_prompt not in editor.labels()

    editor.call({"Resize": {"width": 1280, "height": 800}})
    show_scene_agent(editor, "clips.scene.json")
    set_agent_draft(editor, prompt)
    show_asset_browser(editor)
    wait_until(lambda: asset_tile(editor, target) and asset_tile(editor, selected_tile))
    editor.click(selected_tile)
    editor.wait_for(selected_source)
    attach_asset_to_agent(editor, target)
    assert_draft()
    editor.shot("animation-clip-attached")
    editor.click(remove)
    wait_until(lambda: remove not in editor.labels() and f"Asset · {target}" not in editor.labels())
    assert_draft()
    editor.shot("animation-clip-removed")
    attach_asset_to_agent(editor, target)
    assert_draft()
    editor.click("Send")
    editor.wait_for(approval_prompt, seconds=25)
    editor.wait_for("Allow Once")
    assert "Allow Always" not in editor.labels() and not readback.exists()
    assert agent_fixture.ANIMATION_CLIP_REPLY not in editor.labels()
    editor.shot("animation-clip-allow-once")
    time.sleep(.75)
    editor.click("Allow Once")
    editor.wait_for(agent_fixture.ANIMATION_CLIP_REPLY, seconds=25)
    editor.wait_for("Send")
    editor.wait_for(selected_source)
    assert launch_count() == 1
    result = json.loads(readback.read_text(encoding="utf-8"))
    editor.shot("animation-clip-readback")

    stale = refuse_changed_attachment(editor, fixture / expected["path"],
                                      "Read the Open clip after its file changes.",
                                      launch_count, "animation-clip-stale")
    print("Native Animation Clip attachment passed remove, reattach, Allow Once and stock MCP readback.",
          flush=True)
    if stale is not None:
        print(f"Windows refused the changed Animation Clip before provider launch. {stale}", flush=True)
    return {"expected": expected, "readback": result, "provider_launches": launch_count(),
            "selected_source": selected_source, "approval": "Allow Once", "stale_source_refusal": stale}


def seed_agent_prefab(fixture):
    assets = ROOT / "examples" / "rot-yard" / "Assets"
    source = fixture / agent_fixture.PREFAB_SOURCE
    for name in (source.name, source.name + ".rotmeta", "Gable Roof.obj", "Gable Roof.obj.rotmeta"):
        shutil.copyfile(assets / name, source.parent / name)
    content = source.read_bytes()
    scene = json.loads(content)["scene"]
    roof = next(obj for obj in scene["objects"] if obj["id"] == agent_fixture.PREFAB_OBJECT)
    sidecar = json.loads(source.with_suffix(".prefab.rotmeta").read_text(encoding="utf-8"))
    return {
        "document": {"kind": "prefab", "asset_id": sidecar["id"], "source": agent_fixture.PREFAB_SOURCE,
                     "source_hash": sha256(content).hexdigest(), "root_id": scene["id"],
                     "host_scene_id": "button-counter"},
        # Rot deserializes transforms as f32. MCP exposes those same values
        # as JSON numbers, including the single-precision representation of 2.15.
        "roof_transform": {
            field: [unpack("!f", pack("!f", value))[0] for value in values]
            for field, values in roof["transform"].items()
        },
    }


def exercise_agent_prefab(editor, verifier, provider_directory, expected):
    scene_label = "Scene · counter.scene.json"
    prefab_label = f"Prefab · {agent_fixture.PREFAB_NAME}"
    prefab_tile = Path(agent_fixture.PREFAB_SOURCE).name
    scene_draft = "An unsent Counter draft to restore."
    prefab_draft = "This unsent Riverside draft belongs to this visit."
    asset_label = "Asset · Marker.lua"
    approve_prompt = "Allow Codex in Agent to edit this project?"
    (provider_directory / "expected-prefab.json").write_text(json.dumps(expected), encoding="utf-8")

    def show_agent(label):
        if agent_composer(editor) is None:
            if any(role == "button" and name == "Agent" and bounds
                   for _, role, name, bounds, _ in editor.nodes()):
                editor.click("Agent")
            else:
                open_agent(editor)
        editor.wait_for(label)

    def open_prefab():
        open_asset_context(editor, prefab_tile)
        editor.wait_for("Open Prefab")
        editor.click("Open Prefab")
        editor.wait_for("Back to Scene")
        show_agent(prefab_label)
        assert read_agent_draft(editor) == "" and "Remove Asset Attachment" not in editor.labels()
        assert scene_label not in editor.labels() and agent_fixture.PREFAB_SCENE_REPLY not in editor.labels()

    def leave_prefab():
        editor.click("Back to Scene")
        wait_until(lambda: "Back to Scene" not in editor.labels())
        show_agent(scene_label)
        editor.wait_for(agent_fixture.PREFAB_SCENE_REPLY)
        editor.wait_for(asset_label)

    def submit(prompt):
        set_agent_draft(editor, prompt)
        editor.click("Send")
        editor.wait_for(approve_prompt, seconds=25)
        editor.wait_for("Allow Once")
        assert "Allow Always" not in editor.labels()

    def allow_panel():
        time.sleep(.75)
        editor.click("Allow Once")

    @contextmanager
    def listen_provider(port_file):
        with socket.socket() as listener:
            listener.bind(("127.0.0.1", 0))
            listener.listen(1)
            listener.settimeout(15)
            (provider_directory / port_file).write_text(str(listener.getsockname()[1]), encoding="utf-8")
            yield listener

    def wait_retired(connection):
        connection.settimeout(15)
        try:
            assert connection.recv(1) == b""
        except ConnectionResetError:
            pass
        wait_until(lambda: "Allow Once" not in editor.labels())

    editor.call({"Resize": {"width": 1280, "height": 800}})
    show_agent(scene_label)
    submit(agent_fixture.PREFAB_SCENE_PROMPT)
    allow_panel()
    editor.wait_for(agent_fixture.PREFAB_SCENE_REPLY, seconds=25)
    editor.wait_for("Send")
    set_agent_draft(editor, scene_draft)
    attach_asset_to_agent(editor, "Marker.lua")
    assert read_agent_draft(editor) == scene_draft

    open_prefab()
    editor.shot("agent-prefab-fresh")
    submit(agent_fixture.PREFAB_EDIT_PROMPT)
    editor.wait_for(f"Codex in Agent can read and change the {agent_fixture.PREFAB_NAME} prefab draft.")
    assert "Codex in Agent can read and change counter.scene." not in editor.labels()
    editor.shot("agent-prefab-allow-once")
    allow_panel()
    editor.wait_for(agent_fixture.PREFAB_EDIT_REPLY, seconds=25)
    editor.wait_for("Send")
    approval(editor, verifier, "Allow Once")
    amended = snapshot(verifier)
    assert amended["document"] == expected["document"] and amended["dirty"]
    roof = agent_fixture.PREFAB_OBJECT
    assert current_object(verifier, roof)["transform"] == moved(expected["roof_transform"], .5)
    editor.shot("agent-prefab-edited")
    menu(editor, "Edit", "Undo ")
    restored = snapshot(verifier)
    assert restored["document"] == expected["document"] and not restored["dirty"]
    assert current_object(verifier, roof)["transform"] == expected["roof_transform"]
    editor.shot("agent-prefab-undo")
    set_agent_draft(editor, prefab_draft)
    assert read_agent_draft(editor) == prefab_draft
    leave_prefab()
    assert read_agent_draft(editor) == scene_draft
    assert agent_fixture.PREFAB_EDIT_REPLY not in editor.labels()
    editor.shot("agent-prefab-scene-restored")

    with listen_provider("pending-scene-port") as listener:
        submit(agent_fixture.PREFAB_PENDING_PROMPT)
        connection, _ = listener.accept()
        with connection:
            connection.settimeout(15)
            assert connection.recv(1) == b"1"
            editor.shot("agent-prefab-pending-scene")
            open_prefab()
            wait_retired(connection)
    assert not (provider_directory / "retired-scene-read").exists()
    assert agent_fixture.PREFAB_EDIT_REPLY not in editor.labels()
    assert prefab_draft not in editor.labels() and read_agent_draft(editor) == ""
    editor.shot("agent-prefab-pending-retired")

    with listen_provider("running-prefab-port") as listener:
        submit(agent_fixture.PREFAB_HOLD_PROMPT)
        allow_panel()
        editor.wait_for(agent_fixture.PREFAB_HOLD_REPLY, seconds=25)
        connection, _ = listener.accept()
        with connection:
            connection.settimeout(15)
            assert connection.recv(1) == b"1"
            editor.shot("agent-prefab-running")
            leave_prefab()
            try:
                connection.sendall(b"r")
            except (BrokenPipeError, ConnectionResetError):
                pass
            wait_retired(connection)
    assert agent_fixture.PREFAB_HOLD_REPLY not in editor.labels()
    assert not (provider_directory / "retired-prefab-read").exists()
    editor.shot("agent-prefab-running-retired")
    print("Prefab Agent verified a fresh visit, exact draft edit and Undo, restored the scene draft "
          "and attachment, and retired pending and running turns on document changes.", flush=True)


def seed_lua_repair(fixture):
    source = fixture / agent_fixture.FAULT_SOURCE
    repaired = source.read_bytes()
    # Marker reads its action inside pcall, so a misspelt host call is caught.
    # Misspell pcall itself: the first update then calls a missing global.
    assert repaired.count(agent_fixture.LUA_TYPO_FIXED) == 1
    typo = repaired.replace(agent_fixture.LUA_TYPO_FIXED, agent_fixture.LUA_TYPO)
    source.write_bytes(typo)
    sidecar = json.loads(source.with_suffix(".lua.rotmeta").read_text(encoding="utf-8"))
    return {
        "line": repaired[:repaired.index(agent_fixture.LUA_TYPO_FIXED)].count(b"\n") + 1,
        "source": {"asset_id": sidecar["id"], "source": agent_fixture.FAULT_SOURCE,
                   "accepted_hash": sha256(typo).hexdigest()},
        "repaired_hash": sha256(repaired).hexdigest(),
    }, repaired


def enable_lua_review(editor):
    connection_panel(editor)
    row_button(editor, "Review each Lua edit", "Review each Lua edit")
    menu(editor, "Window", "AI Connection…")
    wait_until(lambda: "Recent Activity" not in editor.labels())


def exercise_agent_consent(editor, verifier, provider_directory, fixture):
    def send(prompt):
        set_agent_draft(editor, prompt)
        editor.click("Send")

    source = fixture / agent_fixture.REVEAL_ASSET_SOURCE
    identity = agent_fixture.REVEAL_ASSET_ID
    before = source.read_bytes()
    approval(editor, verifier, "Allow Once")
    open_agent(editor)
    send(agent_fixture.LUA_AUTO_PROMPT)
    editor.wait_for("Allow for Session", seconds=25)
    time.sleep(.75)
    editor.shot("session-prompt")
    editor.click("Allow for Session")
    editor.wait_for(agent_fixture.LUA_AUTO_DONE, seconds=30)
    editor.wait_for("Send")
    changed = b"-- Marker test\n" + before
    assert source.read_bytes() == changed

    def inspect():
        return success(call_extra(verifier, agent_fixture.LUA_INSPECT, {"asset_id": identity}))

    def write(observed, text):
        return call_extra(verifier, agent_fixture.LUA_PROPOSE, {
            **guards(observed), "expected_asset_revision": observed["asset_revision"], "asset_id": identity,
            "expected_source_digest": observed["source_digest"], "text": text})

    observed = inspect()
    assert observed["text"].encode() == changed
    expect_error(write(observed, "return {"), "invalid_lua")
    assert source.read_bytes() == changed
    receipt = success(write(observed, before.decode()))
    assert receipt["status"] == "applied" and receipt["source_digest"] == sha256(before).hexdigest()
    assert source.read_bytes() == before
    stale = write(observed, "return {}")
    assert stale["error"]["code"] in ("stale_asset_revision", "source_changed")
    assert source.read_bytes() == before

    enable_lua_review(editor)
    send(agent_fixture.LUA_STAGED_PROMPT)
    editor.wait_for(agent_fixture.LUA_STAGED_DONE, seconds=30)
    editor.wait_for("Send")
    editor.wait_for(agent_fixture.LUA_REVIEW)
    assert "Allow Once" not in editor.labels() and source.read_bytes() == before
    connection_panel(editor)
    editor.wait_for("Agent access for this session")
    editor.shot("session-grant")
    row_button(editor, "Agent access for this session", "Revoke")
    wait_until(lambda: "Agent access for this session" not in editor.labels())
    menu(editor, "Window", "AI Connection…")
    wait_until(lambda: agent_fixture.LUA_REVIEW not in editor.labels())
    send(agent_fixture.LUA_AUTO_PROMPT)
    editor.wait_for("Allow for Session", seconds=25)
    time.sleep(.75)
    editor.click("Deny")
    editor.wait_for("Send", seconds=25)
    assert source.read_bytes() == before
    result = success(write(inspect(), changed.decode()))
    assert result["status"] == "awaiting_review" and source.read_bytes() == before
    assert (provider_directory / "launches.txt").read_text().splitlines() == ["started"] * 3
    print("Session approval, subsequent turn, revocation, independent external access and both Lua modes passed.", flush=True)


def exercise_agent_lua_review(editor, verifier, provider_directory, fixture, expected, repaired, seeded):
    enable_lua_review(editor)
    source = fixture / agent_fixture.FAULT_SOURCE
    location = f"{agent_fixture.FAULT_SOURCE}:{expected['line']}"
    caption = f"Lua fault · {location}"
    review = agent_fixture.LUA_REVIEW
    apply = "Apply Lua Change"
    approval_prompt = "Allow Codex in Agent to edit this project?"
    connection_panel_labels = {"Recent Activity", "Connection Settings"}
    line_number = expected["line"]
    old_line, new_line = (
        content.decode("utf-8").split("\n")[line_number - 1].replace("\r", r"\r")
        for content in (seeded[source], repaired)
    )
    expected_diff = {f"-{line_number:>5} {old_line}", f"+{line_number:>5} {new_line}"}
    receipt = provider_directory / "lua-proposal-id"
    launches = provider_directory / "launches.txt"
    (provider_directory / "expected-repair.json").write_text(
        json.dumps(expected, ensure_ascii=True), encoding="utf-8")

    def expect_seeded():
        for path, content in seeded.items():
            assert path.read_bytes() == content, path

    def agent_labels():
        assert agent_composer(editor) is not None
        labels = editor.labels()
        assert connection_panel_labels.isdisjoint(labels), labels
        return labels

    def stage(previous=None):
        if agent_composer(editor) is None:
            editor.click("Agent")
        editor.wait_for(caption)
        assert {review, apply}.isdisjoint(agent_labels())
        set_agent_draft(editor, agent_fixture.LUA_REPAIR_PROMPT)
        editor.click("Send")
        editor.wait_for(approval_prompt, seconds=25)
        editor.wait_for("Allow Once")
        assert {review, apply, "Allow Always"}.isdisjoint(agent_labels())
        assert (receipt.read_text(encoding="utf-8") if receipt.is_file() else None) == previous
        expect_seeded()
        time.sleep(.75)
        editor.click("Allow Once")

        def new_proposal():
            proposal = receipt.read_text(encoding="utf-8") if receipt.is_file() else ""
            return proposal if proposal.isdecimal() and proposal != previous else None

        proposal_id = wait_until(new_proposal, seconds=25)
        editor.wait_for(f"{agent_fixture.LUA_REPAIR_REPLY} Proposal {proposal_id}.", seconds=25)
        editor.wait_for("Send")
        expect_seeded()
        editor.wait_for(review)
        assert apply not in agent_labels()
        if previous is None:
            editor.shot("lua-review-agent-entry")
        editor.click(review)
        editor.wait_for(apply)
        labels = editor.labels()
        assert connection_panel_labels.isdisjoint(labels)
        assert agent_fixture.FAULT_SOURCE in labels, labels
        diff = {label for label in labels if label.startswith(("-", "+"))
                and label[1:6].strip().isdigit() and label[6:7] == " "}
        assert diff == expected_diff, diff
        expect_seeded()
        return proposal_id

    editor.call({"Resize": {"width": 1280, "height": 800}})
    agent_composer(editor) or open_agent(editor)
    editor.click("Play")
    select_agent_fault(editor, agent_fixture.LUA_TYPO_NAME, location)
    editor.shot("lua-review-console")
    editor.click("Draft in Agent")
    editor.wait_for(caption)
    assert not launches.exists() and approval_prompt not in editor.labels()
    editor.shot("lua-review-draft")
    editor.click("Stop")

    discarded = stage()
    editor.shot("lua-review-diff")
    editor.click("Discard")
    wait_until(lambda: review not in editor.labels() and apply not in editor.labels())
    agent_labels()
    expect_seeded()
    editor.shot("lua-review-discard")

    stage(discarded)
    editor.click(apply)
    imported = "Lua change imported."
    editor.wait_for(imported, seconds=35)
    labels = agent_labels()
    assert imported in labels and {review, apply}.isdisjoint(labels), labels
    assert source.read_bytes() == repaired
    assert launches.read_text(encoding="utf-8").splitlines() == ["started", "started"]
    editor.shot("lua-review-imported")

    approval(editor, verifier, "Allow Once")
    observed = success(call_extra(verifier, agent_fixture.LUA_INSPECT, {
        "asset_id": expected["source"]["asset_id"],
    }))
    assert observed["asset_id"] == expected["source"]["asset_id"]
    assert observed["source"] == agent_fixture.FAULT_SOURCE
    assert observed["source_digest"] == expected["repaired_hash"]
    assert observed["text"].encode("utf-8") == repaired and observed["next_offset"] is None
    editor.click("Play")

    def repaired_play():
        state = success(call(verifier, "behavior_runtime_inspect"))
        if (state["playing"] and state.get("runtime_scene_id") == "button-counter"
                and state["tick"] is not None and int(state["tick"]) > 0):
            assert state["diagnostic"] is None, state["diagnostic"]
            return True
        return False

    wait_until(repaired_play, seconds=25)
    editor.shot("lua-review-play")
    editor.click("Stop")
    print("Lua repair checked exact source, rejected no-diff/invalid/stale proposals, "
          "and passed native Discard, Apply and reimport directly from Agent, then repaired Play.",
          flush=True)


def exercise_agent_script_starter(editor, verifier, provider_directory, fixture, starter):
    source = fixture / starter.source
    sidecar = source.with_suffix(source.suffix + ".rotmeta")
    artifact = f"{starter.kind}-starter"
    approval_prompt = "Allow Codex in Agent to edit this project?"
    launches = provider_directory / "launches.txt"
    editor.call({"Resize": {"width": 1280, "height": 800}})
    agent_composer(editor) or open_agent(editor)
    set_agent_draft(editor, starter.prompt)
    assert not launches.exists() and not source.exists() and not sidecar.exists()
    editor.click("Send")
    editor.wait_for(approval_prompt, seconds=25)
    assert "Allow Always" not in editor.labels()
    assert not source.exists() and not sidecar.exists()
    editor.shot(f"{artifact}-approval")
    time.sleep(.75)
    editor.click("Allow Once")
    editor.wait_for(starter.reply, seconds=30)
    editor.wait_for("Send")
    assert launches.read_text(encoding="utf-8").splitlines() == ["started"]
    receipt = json.loads((provider_directory / f"{artifact}.json").read_text(encoding="utf-8"))
    assert receipt["source"] == starter.source
    digest = receipt["source_digest"]
    assert sha256(source.read_bytes()).hexdigest() == digest
    assert json.loads(sidecar.read_text(encoding="utf-8"))["id"] == receipt["asset_id"]

    approval(editor, verifier, "Allow Once")
    attachment = {
        "object_id": agent_fixture.STARTER_OBJECT,
        "component_id": agent_fixture.STARTER_COMPONENT,
    }
    component = success(call(verifier, "scene_components_inspect", attachment))["component"]
    assert component["type"] == "script" and component["source_kind"] == "asset"
    assert component["binding"]["source_id"] == receipt["asset_id"]
    attached_revision = snapshot(verifier)["revision"]
    assert int(attached_revision) == int(receipt["scene_revision"]) + 1
    authored_rotation = current_object(verifier, agent_fixture.STARTER_OBJECT)["transform"]["rotation"]
    editor.click("Ground")
    editor.shot(f"{artifact}-attached")
    editor.click("Play")

    def starter_play():
        state = success(call(verifier, "behavior_runtime_inspect"))
        if (state["playing"] and state.get("runtime_scene_id") == "button-counter"
                and state["tick"] is not None and int(state["tick"]) > 0):
            assert state["diagnostic"] is None, state["diagnostic"]
            assert state["state_captured_revision"] == attached_revision
            if starter == agent_fixture.VISUAL_STARTER:
                ground = next(obj for obj in state["objects"] if obj["id"] == agent_fixture.STARTER_OBJECT)
                change = abs(ground["transform"]["rotation"][1] - authored_rotation[1])
                return change if change >= 0.1 else None
            return True
        return False

    result = wait_until(starter_play, seconds=25)
    if starter == agent_fixture.VISUAL_STARTER:
        print(f"Ground rotated {result:.3f} radians around Y in the attached Play revision.", flush=True)
    editor.shot(f"{artifact}-play")
    editor.click("Stop")

    def stopped():
        state = success(call(verifier, "behavior_runtime_inspect"))
        return not state["playing"] and not state["busy"]

    wait_until(stopped)
    menu(editor, "Edit", "Undo ")
    undone = snapshot(verifier)
    assert not undone["dirty"]
    assert int(undone["revision"]) == int(receipt["scene_revision"]) + 2
    assert sha256(source.read_bytes()).hexdigest() == digest and sidecar.is_file()
    expect_error(call(verifier, "scene_components_inspect", attachment), "component_not_found")
    expect_error(call(verifier, "scene_undo", guards(undone)), "no_undo")
    editor.shot(f"{artifact}-undo")
    return {source: source.read_bytes(), sidecar: sidecar.read_bytes()}

@contextmanager
def requested_project_form(binary, out, address):
    # The stock adapter launches its sibling editor. Connect only to the
    # inspection address supplied to that adapter for this disposable trial.
    editor = Editor(binary, out)

    def connect():
        try:
            return socket.create_connection(address, timeout=.3)
        except OSError:
            return None

    try:
        editor.sock = wait_until(connect, seconds=90)
        editor.sock.settimeout(30)
        assert editor._exact(8) == b"eins\0\0\0\1"

        def socket_owner():
            # Identify the editor independently of the eventual MCP creation
            # receipt. Match both ends of the established server connection.
            server = f"{address[0]}:{address[1]}"
            host, port = editor.sock.getsockname()
            peer = f"{host}:{port}"
            output = subprocess.check_output(["netstat", "-ano", "-p", "tcp"], text=True, timeout=10)
            for line in output.splitlines():
                row = line.split()
                if len(row) == 5 and row[:3] == ["TCP", server, peer]:
                    return row[-1]
            return None

        editor.pid = wait_until(socket_owner, seconds=10)
        editor.wait_for("Create Project", 45)
        yield editor
    except BaseException:
        if editor.sock is not None:
            try:
                editor.shot("failure")
                editor.dump_labels("failure")
            except Exception as error:
                print(f"Could not capture New Project inspection: {error}", flush=True)
        raise
    finally:
        if editor.sock is not None:
            editor.sock.close()


def fill_project_form(editor, name, destination):
    def fields():
        return sorted(
            (node[-1] for _, node in editor.tree()[2][0]
             if node[0] == "textInput" and isinstance(node[-1], dict)
             and node[-1].get("bounds")),
            key=lambda props: props["bounds"][1],
        )

    assert len(fields()) == 2, editor.labels()
    values = [name, str(destination)]
    for index, value in enumerate(values):
        x0, y0, x1, y1 = fields()[index]["bounds"]
        pos = f"{(x0 + x1) / 2},{(y0 + y1) / 2}"
        editor.pointer("down", pos)
        editor.pointer("up", pos)
        editor.key("Ctrl+A")
        editor.text(value)
        wait_until(lambda: fields()[index].get("value") == value)
    assert [field.get("value") for field in fields()] == values


def exercise_project_start(editor_binary, adapter_binary, out):
    assert os.path.samefile(editor_binary, adapter_binary.with_name("rot-editor.exe"))
    prefs = {
        "format": "rot-editor-preferences", "version": 1,
        "hierarchy_width": 180, "inspector_width": 340,
        "hierarchy_side": "left", "inspector_side": "right",
        "hierarchy_visible": True, "inspector_visible": True,
        "recent": [], "cameras": [], "bindings": [], "ui_scale": 1,
        "movement_speed": 4, "style": "plain",
    }

    def request(client, action="status"):
        return call_extra(client, "project_new_request", {"action": action})

    def terminal_error(client, code):
        def failed():
            reply = request(client)
            if "error" not in reply:
                assert success(reply) == {"state": "requested"}, reply
                return None
            expect_error(reply, code)
            assert set(reply) == {"ok", "error"} and set(reply["error"]) == {"code", "message"}, reply
            return reply
        return wait_until(failed, seconds=60)

    def launch(stack, profile, name, binary=adapter_binary):
        client = launch_client(stack, binary, None, profile, name, cwd=out)

        def stop_tree():
            # rot-mcp does not own the creator window's lifetime. Clean up
            # every fixture-launched sibling, including on an assertion failure
            # before the inspection socket becomes available.
            if client.process.poll() is None:
                result = subprocess.run(
                    ["taskkill", "/F", "/T", "/PID", str(client.process.pid)],
                    capture_output=True, text=True, timeout=15,
                )
                assert result.returncode == 0 or client.process.poll() is not None, result.stderr
        stack.callback(stop_tree)
        return client

    def trial_environment(profile, label, allowed=True):
        with socket.socket() as reservation:
            reservation.bind(("127.0.0.1", 0))
            address = reservation.getsockname()
        state = Path(profile["APPDATA"]) / "rot" / label / "editor.json"
        state.parent.mkdir(parents=True)
        state.write_text(json.dumps({**prefs, "allow_ai_connections": allowed}), encoding="utf-8")
        return {**profile,
                "EGUI_INSPECTION": f"{address[0]}:{address[1]}",
                "ROT_EDITOR_STATE": str(state),
                "ROT_EDITOR_MUTE_AUDIO": "1",
                "ROT_RECOVERY_DIR": str(state.with_suffix(".recovery"))}, address

    destination = out / "Creator Chosen Location"
    destination.mkdir()
    with ExitStack() as stack:
        profile = windows_profile(stack)
        trust = Path(profile["LOCALAPPDATA"]) / "Rot-Trust" / "ai-apps.json"
        cancel_env, cancel_address = trial_environment(profile, "cancel")
        create_env, create_address = trial_environment(profile, "create")
        first = launch(stack, cancel_env, "Windows Cancel Project Request")
        second = launch(stack, create_env, "Windows Create Project Request")
        for client in (first, second):
            assert success(request(client)) == {"state": "none"}
        projects = success(call(first, "project_list"))
        assert projects["projects"] == [], projects
        assert projects["new_project"] == {
            "tool": "rot_tools",
            "arguments": {"action": "call", "name": "project_new_request",
                          "arguments": {"action": "open"}},
        }, projects
        listed = first.request("tools/list")
        encoded = json.dumps(listed, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
        assert len(encoded) < 15_000, len(encoded)

        assert success(request(first, "open")) == {"state": "requested"}
        with requested_project_form(editor_binary, out / "Cancel", cancel_address) as cancel:
            wait_until(lambda: success(request(first)) == {"state": "awaiting_creator"})
            assert success(request(first, "open")) == {"state": "awaiting_creator"}
            assert success(request(second, "open")) == {"state": "requested"}
            busy = terminal_error(second, "project_request_busy")
            assert not any(value in busy["error"]["message"]
                           for value in (cancel.pid, str(destination))), busy
            assert success(request(first)) == {"state": "awaiting_creator"}
            fill_project_form(cancel, "Cancelled Project", destination)
            cancel.shot("project-start-cancel")
            assert not list(destination.iterdir()) and not trust.exists()
            cancel.click("Cancel")
            wait_until(lambda: success(request(first)) == {"state": "cancelled"})
            assert request(second) == busy
            assert not list(destination.iterdir()) and not trust.exists()

        assert success(request(second, "open")) == {"state": "requested"}
        with requested_project_form(editor_binary, out / "Create", create_address) as creator:
            assert creator.pid != cancel.pid
            wait_until(lambda: success(request(second)) == {"state": "awaiting_creator"})
            creator.click("Basic 3D")
            name = "Windows Garden"
            fill_project_form(creator, name, destination)
            creator.shot("project-start-creator-form")
            assert not list(destination.iterdir()) and not trust.exists()
            creator.click("Create Project")

            def created():
                result = success(request(second))
                return result if result["state"] == "created" else None

            receipt = wait_until(created, seconds=45)
            scene = destination / name / "scene.json"
            assert receipt["editor_id"] == creator.pid, receipt
            reported = Path(receipt["scene"])
            # The canonical receipt can use a Windows verbatim path prefix.
            assert reported.is_absolute() and reported.parts[-2:] == scene.parts[-2:], receipt
            assert reported.samefile(scene), receipt
            assert scene.parent.joinpath("Assets").is_dir()
            saved = scene.read_bytes()
            authored = json.loads(saved)
            assert authored["format"] == "rot-scene" and authored["scene"]["id"] == "main", authored
            objects = authored["scene"]["objects"]
            assert len(objects) == 4 and {"Ground", "Cube"} <= {obj["name"] for obj in objects}, authored
            assert set(destination.iterdir()) == {scene.parent}
            assert success(request(first)) == {"state": "cancelled"} and not trust.exists()

            def discovered():
                entries = success(call(second, "project_list"))["projects"]
                return next((item for item in entries if item["id"] == creator.pid), None)

            found = wait_until(discovered, seconds=40)
            assert found["scene"] == receipt["scene"] and found["connected"] is False, found
            target = {"project": creator.pid}
            pending = call(second, "project_connect", target)
            expect_error(pending, "approval_required")
            approval(creator, second, "Allow Once", pending, capture="project-start-allow-once")
            opened = success(call(second, "project_connect", target))
            assert opened["editor"]["id"] == creator.pid, opened
            assert opened["editor"]["scene"] == receipt["scene"] and opened["object_count"] == len(objects)
            assert {obj["id"] for obj in opened["objects"]} == {obj["id"] for obj in objects}, opened
            assert scene.read_bytes() == saved, "Opening the approved project changed its scene bytes"
            if trust.exists():
                # The adapter registers its identity before asking for approval.
                # Allow Once must leave every record without persistent access.
                apps = json.loads(trust.read_text(encoding="utf-8"))["apps"]
                assert all(app["allowed"] is False for app in apps), "Allow Once persisted project access"
            creator.shot("project-start-opened")

    with ExitStack() as stack:
        profile = windows_profile(stack)
        disabled_env, _ = trial_environment(profile, "disabled", allowed=False)
        disabled = launch(stack, disabled_env, "Windows Disabled Project Request")
        assert success(request(disabled, "open")) == {"state": "requested"}
        terminal_error(disabled, "connections_disabled")
        assert success(call(disabled, "project_list"))["projects"] == []

        with tempfile.TemporaryDirectory(prefix="rot-failed-editor-", dir=profile["TEMP"]) as folder:
            with ExitStack() as startup_stack:
                failed_bin = Path(folder)
                failed_adapter = failed_bin / adapter_binary.name
                shutil.copyfile(adapter_binary, failed_adapter)
                (failed_bin / "rot-editor.exe").write_bytes(b"Not a Windows executable")
                failed = launch(startup_stack, profile, "Windows Failed Project Request", failed_adapter)
                refusal = request(failed, "open")
                expect_error(refusal, "editor_start_failed")
                assert request(failed) == refusal
                assert success(call(failed, "project_list"))["projects"] == []
        assert not (Path(profile["LOCALAPPDATA"]) / "Rot-Trust" / "ai-apps.json").exists()

    assert set(destination.iterdir()) == {scene.parent} and scene.read_bytes() == saved
    print("Confirmed private Windows project requests, Cancel, Basic 3D creation, "
          "fresh Allow Once, disabled preferences, and invalid editor startup.", flush=True)


def exercise_agent_conversation_save(editor_binary, out, isolated_display):
    sample = ROOT / "examples" / "content" / "button-counter"
    fixture = out / "Button Counter"
    shutil.copytree(sample, fixture, ignore=shutil.ignore_patterns(".rot-cache", ".rot"))

    def authored_files():
        generated = {".rot", ".rot-cache", ".rot-assets.json", ".rot-assets.lock"}
        return {path.relative_to(fixture): path.read_bytes()
                for path in fixture.rglob("*")
                if path.is_file() and path.relative_to(fixture).parts[0] not in generated
                and not path.name.endswith(".rot-lock")}

    seeded = authored_files()
    counter, tally = "counter.scene.json", "tally.scene.json"
    chat_prompt = agent_fixture.CONVERSATION_PROMPT
    chat_reply = agent_fixture.CONVERSATION_REPLY
    draft = agent_fixture.CONVERSATION_DRAFT
    followup = agent_fixture.CONVERSATION_FOLLOWUP
    after_followup = "Keep this unsent note open until I close Rot."

    with ExitStack() as stack:
        provider = Path(stack.enter_context(tempfile.TemporaryDirectory(
            prefix="rot-agent-conversation-", dir=out,
        )))
        env = windows_profile(stack) if os.name == "nt" else {}
        private_state = Path(env.get("LOCALAPPDATA", provider)) / "Conversation State"
        private_state.mkdir()
        env.update(agent_fixture.launch_environment(provider, fixture))
        env["ROT_EDITOR_STATE"] = str(private_state / "editor.json")
        launches = provider / "launches.txt"
        reads = provider / "conversation-reads.txt"
        driver = WindowsEditor if os.name == "nt" else Editor

        def line_count(path):
            return len(path.read_text(encoding="utf-8").splitlines()) if path.exists() else 0

        @contextmanager
        def visit(stage, filename):
            with driver(editor_binary, out / stage, fixture / filename, env=env,
                        in_place=True, foreground=isolated_display, lease=150) as editor:
                try:
                    editor.wait_for("File", 85)
                    editor.call({"Resize": {"width": 1280, "height": 800}})
                    show_scene_agent(editor, filename)
                    yield editor
                except BaseException:
                    try:
                        editor.shot("failure")
                        editor.dump_labels("failure")
                    except Exception as error:
                        print(f"Could not capture Agent Conversation inspection: {error}", flush=True)
                    raise
                menu(editor, "File", "Exit")
                if os.name == "nt":
                    assert editor.process.wait(timeout=20) == 0
                else:
                    wait_until(lambda: not Path(f"/proc/{editor.pid}").exists(), seconds=20)

        def submit(editor, expected_reply, count, capture):
            assert line_count(launches) == line_count(reads) == count
            editor.click("Send")
            editor.wait_for("Allow Codex in Agent to edit this project?", seconds=25)
            editor.wait_for("Allow Once")
            time.sleep(.75)
            assert "Allow Always" not in editor.labels() and expected_reply not in editor.labels()
            assert line_count(reads) == count, "The provider read Counter before approval"
            editor.shot(capture)
            editor.click("Allow Once")
            editor.wait_for(expected_reply, seconds=25)
            editor.wait_for("Send")
            assert line_count(launches) == line_count(reads) == count + 1

        def assert_empty(editor):
            assert read_agent_draft(editor) == ""
            assert {chat_prompt, chat_reply, draft, followup, "Remove Asset Attachment"}.isdisjoint(editor.labels())

        with visit("Save", counter) as editor:
            assert_empty(editor)
            set_agent_draft(editor, chat_prompt)
            submit(editor, chat_reply, 0, "conversation-first-approval")
            set_agent_draft(editor, draft)
            attach_asset_to_agent(editor, "Marker.lua")
            assert read_agent_draft(editor) == draft
            editor.wait_for("Remove Asset Attachment")
            menu(editor, "Conversation", "Save Conversation")
            editor.wait_for("Conversation saved on this machine.")
            editor.shot("conversation-saved")

        with visit("Reopen", counter) as editor:
            assert line_count(launches) == line_count(reads) == 1
            editor.wait_for(chat_prompt)
            editor.wait_for(chat_reply)
            assert read_agent_draft(editor) == draft and "Remove Asset Attachment" not in editor.labels()
            editor.shot("conversation-restored")
            open_scene_in_agent(editor, tally)
            assert_empty(editor)
            editor.shot("conversation-sibling")
            open_scene_in_agent(editor, counter)
            assert read_agent_draft(editor) == draft
            submit(editor, followup, 1, "conversation-fresh-approval")
            set_agent_draft(editor, after_followup)
            menu(editor, "Conversation", "Forget Saved Conversation")
            editor.wait_for("Saved conversation removed from this machine.")
            editor.wait_for(followup)
            assert read_agent_draft(editor) == after_followup
            editor.shot("conversation-forgot-in-memory")

        with visit("Forgotten", counter) as editor:
            assert_empty(editor)
            assert line_count(launches) == line_count(reads) == 2
            editor.shot("conversation-reopened-empty")

    assert authored_files() == seeded, "Saving and forgetting Conversation changed authored project files"
    print("Saved Agent text and draft restored only in Counter, required fresh Allow Once, "
          "and stayed visible after Forget until exit. Authored project bytes matched.", flush=True)

def exercise_play_check_refresh(editor_binary, adapter_binary, out, isolated_display):
    fixture = out / "Rot Yard"
    shutil.copytree(ROOT / "examples" / "rot-yard", fixture,
                    ignore=shutil.ignore_patterns(".rot-cache", ".rot", "*.rot-lock"))
    scene = fixture / "lift.scene.json"
    sidecar = scene.with_name("lift.scene.play-check.json")
    original_scene = scene.read_bytes()
    original_check = sidecar.read_bytes()
    original_case = json.loads(original_check)
    name = original_case["name"]
    assert name == "Sliding Gate Travel"
    assert len(original_case["frames"]) == 120 and len(original_case["expectations"]) == 2
    agent_entry = "Review Play Check Refresh"
    confirm = "Confirm Play Check Refresh"
    dismiss = "Dismiss Play Check Refresh"
    requester = "Rot Yard Refresh Assistant"
    retention = "Keeps the recorded inputs and expectations."
    panel_labels = {"Recent Activity", "Connection Settings"}
    approval_prompt = "Allow Codex in Agent to edit this project?"

    with ExitStack() as stack:
        env = windows_profile(stack) if os.name == "nt" else {}
        provider = Path(stack.enter_context(
            tempfile.TemporaryDirectory(prefix="rot-agent-refresh-", dir=out)
        ))
        env.update(agent_fixture.launch_environment(provider, fixture))
        launches = provider / "launches.txt"
        agent_request = provider / "play-check-refresh-request.json"
        driver = WindowsEditor if os.name == "nt" else Editor
        editor = stack.enter_context(driver(editor_binary, out / "Editor", scene, env=env,
                                            in_place=True, foreground=isolated_display, lease=240))
        try:
            editor.wait_for("File", 85)
            editor.call({"Resize": {"width": 1280, "height": 800}})
            transport = stack.enter_context(ExitStack())
            client = launch_client(transport, adapter_binary, editor, env, requester)
            approval(editor, client, "Allow Once")

            def rename_camera(before, after):
                prior_scene, prior_check = scene.read_bytes(), sidecar.read_bytes()
                editor.wait_for(before, seconds=25)
                editor.click(before)
                value = wait_until(lambda: next(
                    (node_id for node_id, node in editor.tree()[2][0] if node[0] == "textInput"
                     and isinstance(node[-1], dict) and node[-1].get("value") == before),
                    None,
                ))
                editor.events([{"AccessKitActionRequest": {
                    "action": "focus", "targetTree": bytes(16), "targetNode": value, "data": None,
                }}])
                wait_until(lambda: editor.tree()[2][3] == value)
                editor.key("Ctrl+A")
                editor.text(after)
                editor.key("Enter")
                editor.key("Ctrl+S")
                wait_until(lambda: f'"name": "{after}"'.encode("utf-8") in scene.read_bytes())
                wait_until(lambda: not snapshot(client)["dirty"])
                assert scene.read_bytes() != prior_scene and sidecar.read_bytes() == prior_check
                return scene.read_bytes()

            saved_scene = rename_camera("Lift Dock Camera", "Lift Dock Review Camera")
            assert saved_scene != original_scene and sidecar.read_bytes() == original_check

            def asset_revision():
                reply = call(client, "asset_inspect")
                if reply.get("error", {}).get("code") == "assets_loading":
                    return None
                return success(reply)["asset_revision"]

            def begin(operation):
                assets = wait_until(asset_revision, seconds=40)
                state = snapshot(client)
                assert not state["dirty"], state
                result = success(call_extra(client, operation, {
                    **guards(state), "expected_asset_revision": assets,
                }))
                if operation == "play_check_refresh_request":
                    assert result["review"] == "AI Connection", result
                return result["operation_id"]

            def inspect(operation_id, *states):
                def ready():
                    receipt = success(call_extra(client, "play_check_inspect", {
                        "operation_id": operation_id, "details": True,
                    }))
                    assert receipt["operation_id"] == operation_id, receipt
                    if receipt["state"] in states:
                        return receipt
                    assert receipt["state"] in {"preparing", "awaiting_review", "running"}, receipt
                    return None
                return wait_until(ready, seconds=60)

            def close_connection():
                if "Recent Activity" in editor.labels():
                    row_button(editor, "Recent Activity", "Close")
                elif "Connection Settings" in editor.labels():
                    row_button(editor, "Connection Settings", "Close")
                wait_until(lambda: panel_labels.isdisjoint(editor.labels()))

            def capture_check(label, capture, *, edit=False):
                close_connection()
                menu(editor, "Window", "Play Checks")
                if edit:
                    editor.click("Edit Check")
                editor.wait_for(label)
                editor.shot(capture)
                editor.key("Escape")
                wait_until(lambda: "Play Checks" not in editor.labels())

            def review_card(app):
                editor.wait_for(f"{app} asks to refresh {name}.")
                editor.wait_for(retention)
                labels = editor.labels()
                assert any(label.startswith("Refreshes ") and "scene/source" in label
                           for label in labels), labels
                for button in (confirm, dismiss):
                    wait_until(lambda: any(label == button and role == "button" and actions & 1
                                           for _, role, label, _, actions in editor.nodes()))

            def review(*, check_agent=False):
                operation_id = begin("play_check_refresh_request")
                inspect(operation_id, "awaiting_review")
                if check_agent:
                    close_connection()
                    show_scene_agent(editor, scene.name)
                    labels = editor.labels()
                    assert (panel_labels | {agent_entry, confirm, dismiss, retention,
                                            f"{requester} asks to refresh {name}."}).isdisjoint(labels), labels
                connection_panel(editor)
                review_card(requester)
                assert scene.read_bytes() == saved_scene and sidecar.read_bytes() == original_check
                return operation_id

            def press_review_key(control):
                assert control in {confirm, dismiss}, control
                wait_until(lambda: editor.focused() == ["button", "Close"])
                editor.key("Tab")
                wait_until(lambda: editor.focused() == ["button", confirm])
                if control == dismiss:
                    editor.key("Tab")
                    wait_until(lambda: editor.focused() == ["button", dismiss])
                editor.key("Enter")

            def confirm_and_replay(operation_id, before_check, capture_prefix, *, keyboard=False):
                assert scene.read_bytes() == saved_scene and sidecar.read_bytes() == before_check
                (press_review_key if keyboard else editor.click)(confirm)
                refreshed = inspect(operation_id, "complete")
                check_bytes = sidecar.read_bytes()
                case = json.loads(check_bytes)
                assert scene.read_bytes() == saved_scene and check_bytes != before_check
                assert refreshed["case_name"] == name and refreshed["identity"] == case["identity"], refreshed
                assert case["identity"]["scene_sha256"] == sha256(saved_scene).hexdigest()
                assert case["identity"] != json.loads(before_check)["identity"]
                assert {key: value for key, value in case.items() if key != "identity"} == {
                    key: value for key, value in original_case.items() if key != "identity"
                }
                capture_check("Play check refresh complete.", f"{capture_prefix}-approved", edit=True)

                replay = inspect(begin("play_check_start"), "complete")
                report = replay["report"]
                assert report["status"] == "passed" and report["name"] == name, report
                assert report["completed_tick"] == len(original_case["frames"]), report
                assert report["identity"] == case["identity"], report
                assert [row["expectation"] for row in report["results"]] == original_case["expectations"], report
                assert all(row["passed"] for row in report["results"]), report
                assert scene.read_bytes() == saved_scene and sidecar.read_bytes() == check_bytes
                capture_check("Passed", f"{capture_prefix}-replayed")
                return refreshed, replay, check_bytes

            stale = inspect(begin("play_check_start"), "complete")
            assert stale["report"]["status"] == "stale", stale
            capture_check("Out of date", "play-check-refresh-stale")

            dismissed_id = review(check_agent=True)
            editor.shot("play-check-refresh-proposed")
            editor.click(dismiss)
            dismissed = inspect(dismissed_id, "dismissed")
            assert scene.read_bytes() == saved_scene and sidecar.read_bytes() == original_check

            disconnected_id = review()
            assert disconnected_id != dismissed_id
            success(call(client, "project_disconnect"))
            expect_error(call(client, "scene_inspect"), "project_disconnected")
            wait_until(lambda: confirm not in editor.labels() and dismiss not in editor.labels())
            assert scene.read_bytes() == saved_scene and sidecar.read_bytes() == original_check
            approval(editor, client, "Allow Once",
                     call(client, "project_connect", {"project": str(scene.parent)}))
            disconnected = inspect(disconnected_id, "dismissed", "failed")

            refreshed_id = review()
            assert refreshed_id not in {dismissed_id, disconnected_id}
            # Ordinary stdio EOF leaves a submitted proposal for its creator.
            transport.close()
            client = launch_client(stack, adapter_binary, editor, env, "Rot Yard Replay Assistant")
            approval(editor, client, "Allow Once")
            inspect(refreshed_id, "awaiting_review")
            connection_panel(editor)
            review_card(requester)
            refreshed, replay, external_check = confirm_and_replay(
                refreshed_id, original_check, "play-check-refresh",
            )

            saved_scene = rename_camera("Lift Dock Review Camera", "Lift Dock Agent Camera")
            editor.call({"Resize": {"width": 1024, "height": 560}})
            time.sleep(.5)
            show_scene_agent(editor, scene.name)

            def button_node(label):
                return wait_until(lambda: next(
                    (node for node in editor.nodes() if node[1] == "button" and node[2] == label
                     and node[3] and node[4] & 1),
                    None,
                ))

            def capture_compact(capture, *controls):
                with editor.shot(capture).open("rb") as png:
                    header = png.read(24)
                assert header[:16] == b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR", header
                width, height = unpack(">II", header[16:24])
                assert (width, height) == (1024, 560), (width, height)
                for _, _, label, (left, top, right, bottom), _ in controls:
                    assert 0 <= left < right <= width and 0 <= top < bottom <= height, (
                        label, (left, top, right, bottom), (width, height),
                    )

            def launch_count():
                return len(launches.read_text(encoding="utf-8").splitlines()) if launches.exists() else 0

            def wait_for_agent_entry(operation_id):
                wait_until(lambda: {confirm, dismiss}.isdisjoint(editor.labels()))
                editor.wait_for(agent_entry)
                assert agent_composer(editor) is not None
                assert panel_labels.isdisjoint(editor.labels())
                inspect(operation_id, "awaiting_review")
                assert scene.read_bytes() == saved_scene and sidecar.read_bytes() == external_check

            def open_agent_review(operation_id, *, entry_capture=None):
                wait_for_agent_entry(operation_id)
                if entry_capture:
                    composer = wait_until(lambda: agent_composer(editor))
                    entry = button_node(agent_entry)
                    capture_compact(entry_capture, entry, composer)
                    ex0, ey0, ex1, ey1 = entry[3]
                    cx0, cy0, cx1, cy1 = composer[3]
                    assert ex1 <= cx0 or cx1 <= ex0 or ey1 <= cy0 or cy1 <= ey0, (entry[3], composer[3])
                editor.click(agent_entry)
                review_card("Codex in Agent")
                editor.wait_for("Close")
                assert panel_labels.isdisjoint(editor.labels())
                assert scene.read_bytes() == saved_scene and sidecar.read_bytes() == external_check

            def docked_review(previous=None):
                count = 0 if previous is None else 1
                prompt = agent_fixture.PLAY_CHECK_REFRESH_PROMPT
                no_review = panel_labels | {agent_entry, confirm, dismiss}
                prior_offer = agent_request.read_bytes() if agent_request.is_file() else None
                assert (json.loads(prior_offer)["operation_id"] if prior_offer else None) == previous
                set_agent_draft(editor, prompt)
                assert read_agent_draft(editor) == prompt
                assert launch_count() == count and no_review.isdisjoint(editor.labels())
                assert scene.read_bytes() == saved_scene and sidecar.read_bytes() == external_check
                editor.click("Send")
                editor.wait_for(approval_prompt, seconds=25)
                editor.wait_for("Allow Once")
                assert (no_review | {"Allow Always"}).isdisjoint(editor.labels())
                assert (agent_request.read_bytes() if agent_request.is_file() else None) == prior_offer
                assert scene.read_bytes() == saved_scene and sidecar.read_bytes() == external_check
                if previous is None:
                    editor.shot("play-check-refresh-agent-allow-once")
                time.sleep(.75)
                editor.click("Allow Once")
                editor.wait_for("Send", seconds=25)
                offer = json.loads(agent_request.read_text(encoding="utf-8"))
                operation_id = offer["operation_id"]
                assert offer["review"] == "Agent" and operation_id != previous, offer
                editor.wait_for(f"{agent_fixture.PLAY_CHECK_REFRESH_REPLY} Request {operation_id}.")
                assert launch_count() == count + 1 and read_agent_draft(editor) == ""
                return offer

            agent_dismissed_offer = docked_review()
            agent_dismissed_id = agent_dismissed_offer["operation_id"]
            open_agent_review(agent_dismissed_id, entry_capture="play-check-refresh-agent-entry")
            capture_compact("play-check-refresh-agent-proposed",
                            *(button_node(label) for label in ("Close", confirm, dismiss)))
            wait_until(lambda: editor.focused() == ["button", "Close"])
            before_undo = snapshot(client)
            editor.key("Ctrl+Z")
            after_undo = snapshot(client)
            assert guards(after_undo) == guards(before_undo) and not after_undo["dirty"], after_undo
            inspect(agent_dismissed_id, "awaiting_review")
            editor.key("Enter")
            open_agent_review(agent_dismissed_id)
            editor.key("Escape")
            wait_for_agent_entry(agent_dismissed_id)
            wait_until(lambda: editor.focused() == ["button", agent_entry])
            editor.key("Enter")
            review_card("Codex in Agent")
            press_review_key(dismiss)
            agent_dismissed = inspect(agent_dismissed_id, "dismissed")
            wait_until(lambda: {agent_entry, confirm, dismiss}.isdisjoint(editor.labels()))
            assert scene.read_bytes() == saved_scene and sidecar.read_bytes() == external_check
            editor.shot("play-check-refresh-agent-dismissed")

            editor.call({"Resize": {"width": 1280, "height": 800}})
            time.sleep(.5)
            show_scene_agent(editor, scene.name)
            agent_confirmed_offer = docked_review(agent_dismissed_id)
            open_agent_review(agent_confirmed_offer["operation_id"])
            editor.shot("play-check-refresh-agent-before-confirm")
            agent_refreshed, agent_replay, refreshed_check = confirm_and_replay(
                agent_confirmed_offer["operation_id"], external_check, "play-check-refresh-agent",
                keyboard=True,
            )
        except BaseException:
            progress = provider / "progress.txt"
            if progress.is_file():
                print(progress.read_text(encoding="utf-8"), flush=True)
            try:
                editor.shot("failure")
                editor.dump_labels("failure")
            except Exception as error:
                print(f"Could not capture Play Check refresh inspection: {error}", flush=True)
            raise

    assert scene.read_bytes() == saved_scene and sidecar.read_bytes() == refreshed_check
    (out / "play-check-refresh-evidence.json").write_text(json.dumps({
        "stale": stale, "dismissed": dismissed, "disconnected": disconnected,
        "refreshed": refreshed, "replay": replay,
        "agent": {"dismissed_offer": agent_dismissed_offer, "dismissed": agent_dismissed,
                  "reopened_after_close_and_escape": True,
                  "dialog_blocks_scene_undo": True,
                  "confirmed_offer": agent_confirmed_offer, "refreshed": agent_refreshed,
                  "replay": agent_replay},
    }, indent=2) + "\n", encoding="utf-8")
    print(f"{name} became stale after an Inspector edit. Dismissal and explicit disconnect left "
          "the check unchanged. External and Agent reviews survived transport EOF and passed at "
          "tick 120 after creator confirmation with the same input frames and expectations.", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("editor", type=Path)
    parser.add_argument("adapter", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("--isolated-display", action="store_true",
                        help="Linux private compositor already selected by the caller")
    scenario = parser.add_mutually_exclusive_group()
    scenario.add_argument("--measure", action="store_true",
                          help="measure the Linux reference budget with release executables")
    scenario.add_argument("--visual-script-write", action="store_true",
                          help="exercise an exact guarded replacement in Button Counter")
    scenario.add_argument("--visual-script-review", action="store_true",
                          help="exercise creator review and Play in Button Counter")
    scenario.add_argument("--scene-open", action="store_true",
                          help="open saved Button Counter scenes from AI Connection and Agent")
    scenario.add_argument("--agent-consent", action="store_true", help="Check Agent session access and both Lua modes")
    scenario.add_argument("--agent-goal", action="store_true", help="Verify a typed goal after a promise")
    scenario.add_argument("--agent-brief", action="store_true", help="Agree on a game brief and start work")
    scenario.add_argument("--agent-dock", action="store_true",
                          help="exercise the docked Agent with a private provider and stock MCP")
    scenario.add_argument("--agent-build", action="store_true",
                          help="exercise Agent Build review with a player beside the editor")
    scenario.add_argument("--agent-fault", action="store_true",
                          help="exercise a native Console Lua fault and an approved Agent diagnostic read")
    scenario.add_argument("--agent-lua-review", action="store_true",
                          help="exercise a native Console fault, reviewed Lua repair and a fresh Play run")
    scenario.add_argument("--agent-lua-starter", action="store_true",
                          help="create, inspect and attach a native Lua starter in Agent")
    scenario.add_argument("--agent-visual-starter", action="store_true",
                          help="create, inspect and play a native Visual Script starter in Agent")
    scenario.add_argument("--agent-imported-asset", action="store_true",
                          help="attach and inspect a registered import in the native Agent dock")
    scenario.add_argument("--agent-material", action="store_true",
                          help="attach and read a registered material in the native Agent dock")
    scenario.add_argument("--asset-move", action="store_true",
                          help="move the nested lantern from Assets, inspect it in an approved app and move it back")
    scenario.add_argument("--agent-prefab-asset", action="store_true",
                          help="attach and read a registered prefab variant in the native Agent dock")
    scenario.add_argument("--agent-animation-clip", action="store_true",
                          help="attach and read an Animation Clip in the native Agent dock")
    scenario.add_argument("--agent-prefab", action="store_true",
                          help="exercise native Agent across scene and prefab document changes")
    scenario.add_argument("--agent-conversation-save", action="store_true",
                          help="save, restore and forget a conversation across editor restarts")
    scenario.add_argument("--play-check-refresh", action="store_true",
                          help="review and replay a stale saved Play Check from AI Connection and Agent")
    scenario.add_argument("--project-start", action="store_true",
                          help="exercise the New Project form from a stock Windows external MCP app")
    args = parser.parse_args()
    if args.project_start and os.name != "nt":
        parser.error("project startup smoke requires Windows")
    if args.measure and (os.name == "nt" or not args.isolated_display):
        parser.error("latency measurement requires a private Linux compositor")
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    if args.agent_conversation_save:
        exercise_agent_conversation_save(args.editor, out, args.isolated_display)
        return
    if args.play_check_refresh:
        exercise_play_check_refresh(args.editor, args.adapter.resolve(strict=True), out,
                                    args.isolated_display)
        return
    if args.project_start:
        exercise_project_start(args.editor.resolve(strict=True), args.adapter.resolve(strict=True), out)
        return
    starter = None
    if args.agent_lua_starter:
        starter = agent_fixture.LUA_STARTER
    elif args.agent_visual_starter:
        starter = agent_fixture.VISUAL_STARTER
    asset_attachment = (args.agent_imported_asset or args.agent_material
                        or args.agent_prefab_asset or args.agent_animation_clip)
    attachment_scenario = args.agent_fault or asset_attachment
    agent_scenario = (args.agent_consent or args.agent_goal or args.agent_brief or args.agent_dock or args.agent_build or args.scene_open or attachment_scenario or args.agent_prefab
                      or args.agent_lua_review or starter is not None)
    if args.agent_animation_clip:
        sample = ROOT / "examples" / "content" / "animation-clips"
        fixture = out / "Animation Clips"
        scene = fixture / "clips.scene.json"
        names = ()
    elif args.asset_move or args.agent_prefab_asset:
        sample = ROOT / "examples" / "content" / "nested-prefabs"
        fixture = out / "Nested Prefabs"
        scene = fixture / "market.scene.json"
        names = ("Market inspector",) if args.asset_move else ()
    elif args.visual_script_write or args.visual_script_review or agent_scenario:
        sample = ROOT / "examples" / "content" / "button-counter"
        fixture = out / "Button Counter"
        scene = fixture / "counter.scene.json"
        if attachment_scenario:
            names = ()
        elif args.agent_prefab:
            names = ("Agent Prefab Verifier",)
        elif args.agent_lua_review:
            names = ("Agent Lua Review Verifier",)
        elif starter is not None:
            names = (f"Agent {starter.kind.title()} Starter Verifier",)
        elif args.agent_build:
            names = ("Agent Build Verifier",)
        elif args.agent_dock or args.agent_brief or args.agent_goal or args.agent_consent:
            names = ("Agent Dock Verifier",)
        elif args.scene_open:
            names = (SCENE_OPEN_ASSISTANT,)
        elif args.visual_script_review:
            names = ("Counter Review Assistant",)
        else:
            names = ("Counter Script Assistant",)
    else:
        sample = ROOT / "examples" / "rot-platformer"
        fixture = out / "Canopy Session"
        scene = fixture / "level-1.scene.json"
        names = (NORTH, SOUTH, DECLINED)
    shutil.copytree(sample, fixture,
                    ignore=shutil.ignore_patterns(".rot-cache", ".rot"))
    created = {}
    if args.agent_fault:
        fault = seed_agent_fault(fixture)
    if args.agent_imported_asset:
        imports = seed_imported_attachment(fixture)
    if args.agent_material:
        materials = seed_agent_materials(fixture)
    if args.asset_move or args.agent_prefab_asset:
        prefab_asset = seed_agent_prefab_asset(fixture)
    if args.asset_move:
        (fixture / "Assets" / "Lights").mkdir(exist_ok=True)
    if args.agent_prefab:
        prefab = seed_agent_prefab(fixture)
    if args.agent_lua_review:
        repair, repaired = seed_lua_repair(fixture)
    if args.asset_move or args.scene_open or attachment_scenario or args.agent_prefab or args.agent_lua_review or starter is not None:
        seeded = {path: path.read_bytes() for path in fixture.rglob("*") if path.is_file()}
    with ExitStack() as stack:
        env = windows_profile(stack) if os.name == "nt" else {}
        provider_directory = None
        if agent_scenario:
            provider_directory = Path(stack.enter_context(
                tempfile.TemporaryDirectory(prefix="rot-agent-fixture-", dir=out)
            ))
            env.update(agent_fixture.launch_environment(provider_directory, fixture))
        driver = WindowsEditor if os.name == "nt" else Editor
        instance = driver(args.editor, out / "Editor", scene, in_place=True,
                          env=env, foreground=args.isolated_display, lease=220)
        if os.name == "nt" and args.agent_dock:
            # Resolve the directory normally, but pass an alias for the saved
            # filename. Project Scenes returns the on-disk spelling.
            instance.scene = instance.scene.with_name("Counter.scene.json")
        editor = stack.enter_context(instance)
        editor.wait_for("File", 85)
        clients = [launch_client(stack, args.adapter.resolve(strict=True), editor, env, name)
                   for name in names]
        try:
            if args.asset_move:
                exercise_asset_move(editor, clients[0])
            elif args.visual_script_write:
                exercise_visual_script_write(editor, clients[0])
            elif args.visual_script_review:
                exercise_visual_script_review(editor, clients[0])
            elif args.scene_open:
                exercise_scene_open(editor, clients[0], provider_directory, seeded)
            elif args.agent_consent:
                exercise_agent_consent(editor, clients[0], provider_directory, fixture)
            elif args.agent_goal:
                exercise_agent_goal(editor, clients[0], provider_directory)
            elif args.agent_brief:
                exercise_agent_brief(editor, clients[0], provider_directory)
            elif args.agent_dock:
                exercise_agent_dock(editor, clients[0], provider_directory, sample)
            elif args.agent_build:
                exercise_agent_build(editor, clients[0], provider_directory, sample)
            elif args.agent_fault:
                exercise_agent_fault(editor, provider_directory, fixture, fault)
            elif args.agent_imported_asset:
                exercise_agent_imported_asset(editor, provider_directory, fixture, imports)
            elif args.agent_material:
                material_evidence = exercise_agent_material(editor, provider_directory, fixture, materials)
            elif args.agent_prefab_asset:
                prefab_asset_evidence = exercise_agent_prefab_asset(
                    editor, provider_directory, fixture, prefab_asset,
                )
            elif args.agent_animation_clip:
                animation_clip_evidence = exercise_agent_animation_clip(editor, provider_directory, fixture)
            elif args.agent_prefab:
                exercise_agent_prefab(editor, clients[0], provider_directory, prefab)
            elif args.agent_lua_review:
                exercise_agent_lua_review(editor, clients[0], provider_directory, fixture, repair,
                                          repaired, seeded)
            elif starter is not None:
                created = exercise_agent_script_starter(editor, clients[0], provider_directory, fixture, starter)
            else:
                exercise(editor, *clients, args.measure, out)
        except BaseException:
            if provider_directory is not None:
                progress = provider_directory / "progress.txt"
                if progress.is_file():
                    print(progress.read_text(encoding="utf-8"), flush=True)
            # Keep the original error: a failed capture must not replace it.
            for capture in (editor.shot, editor.dump_labels):
                try:
                    capture("failure")
                except Exception as error:
                    print(f"Could not save the failure capture: {error}", flush=True)
            raise
    if args.asset_move or args.scene_open or attachment_scenario or args.agent_prefab or args.agent_lua_review or starter is not None:
        if args.agent_lua_review:
            seeded[fixture / agent_fixture.FAULT_SOURCE] = repaired
        for path, content in seeded.items():
            assert path.read_bytes() == content, path
        if args.asset_move or starter is not None or asset_attachment or args.agent_prefab or args.scene_open:
            added = set()
            for path in fixture.rglob("*"):
                if (path.is_file() and path not in seeded and not path.name.endswith(".rot-lock")
                        and path.relative_to(fixture).parts[0] not in
                        {".rot", ".rot-cache", ".rot-assets.json", ".rot-assets.lock"}):
                    added.add(path)
            assert added == set(created), added
            for path, content in created.items():
                assert path.read_bytes() == content, path
        if starter is not None:
            play = "Ground rotation in Play" if starter == agent_fixture.VISUAL_STARTER else "Play"
            print(f"{starter.kind.title()} starter confirmed exact creation, refused stale/occupied "
                  f"requests, and passed attachment, {play} and native Undo. "
                  "All seeded bytes matched after shutdown.", flush=True)
        elif asset_attachment or args.agent_prefab or args.scene_open:
            print("No authored files changed or were created.", flush=True)
        elif args.agent_lua_review:
            print("Repaired Lua and all other seeded files match after editor shutdown.", flush=True)
        else:
            print("Seeded project files match after editor shutdown.", flush=True)
    if args.agent_material:
        material_evidence["authored_files_unchanged"] = True
        (out / "material-attachment-evidence.json").write_text(
            json.dumps(material_evidence, indent=2) + "\n", encoding="utf-8",
        )
    if args.agent_prefab_asset:
        prefab_asset_evidence["authored_files_unchanged"] = True
        (out / "prefab-attachment-evidence.json").write_text(
            json.dumps(prefab_asset_evidence, indent=2) + "\n", encoding="utf-8",
        )
    if args.agent_animation_clip:
        animation_clip_evidence["authored_files_unchanged"] = True
        (out / "animation-clip-attachment-evidence.json").write_text(
            json.dumps(animation_clip_evidence, indent=2) + "\n", encoding="utf-8",
        )


if __name__ == "__main__":
    main()
