"""A private Codex stand-in for the native Agent dock smoke."""
from base64 import b64decode
from contextlib import contextmanager
from dataclasses import dataclass
from hashlib import sha256
import json
import os
from pathlib import Path
import shlex
import socket
import struct
import subprocess
import sys
import time
import tomllib

sys.path.insert(0, str(Path(__file__).resolve().parent))
from mcp_smoke import Adapter

GOAL_PROMPT = "Make a counting game."
GOAL_DONE = "Verified a committed press."
BRIEF_PROMPT = "Make an original poker-inspired card game."
BRIEF_RULES = "Deal five cards, discard twice, score pairs with one bonus."
BRIEF_LOOK = "Paper cards, pointer and keyboard controls, sliding deals."
BRIEF_ROUND = "Play a round, see the result and restart."
BRIEF_DONE = "Started the agreed round."
FIRST_PROMPT = "Move Marker a quarter unit."
STOP_PROMPT = "Move Marker three quarters of a unit."
FINAL_PROMPT = "Move Marker half a unit and show me Game."
FIRST_REPLY = "Marker moved."
FINAL_REPLY = "Marker moved again. Here is Game."
REVEAL_OBJECT_PROMPT = "Offer to show Door in the Hierarchy."
REVEAL_OBJECT_REPLY = "Door is ready to show in the Hierarchy."
REVEAL_ASSET_PROMPT = "Offer to show Marker.lua in Assets."
REVEAL_ASSET_REPLY = "Marker.lua is ready to show in Assets."
REVEAL_ASSET_SOURCE = "Assets/Marker.lua"
REVEAL_ASSET_ID = "asset-adca9d5e69b1fdf1e92f735e"
TALLY_PROMPT = "Show the current Game frame in Tally."
TALLY_PARTIAL = "Here is a Game frame from the unfinished Tally turn."
RESUME_PROMPT = "Confirm the scene and remember the previous completed request."
RESUME_REPLY = "Back in Counter, with the earlier Game reply."
PROPOSED_SCENE = "Proposed Room"
LANDING_FILE = "Landing.scene.json"
CREATE_PROMPT = "Propose a new room for review."
CREATE_REPLY = "Open Review New Scene Request in Agent to choose the room's name."
OPEN_COUNTER_PROMPT = "Ask to open the saved Counter scene."
OPEN_COUNTER_REPLY = "Open Requested Scene in Agent is ready for creator review."
CONFIRM_COUNTER_PROMPT = "Confirm which saved Counter document is open."
CONFIRM_COUNTER_REPLY = "The saved button-counter scene is open."
LANDING_PROMPT = "Confirm that Landing is open."
LANDING_REPLY = "Landing is open."
BUILD_PROMPT = "Request a standalone build of Counter for review."
BUILD_CHECK_PROMPT = "Check my last build and which scene is open."
BUILD_CHECK_REPLY = "The build finished and Counter is still open."
BUILD_REPLY = "Open Review Build Request in Agent to choose a build folder."
FAULT_SOURCE = "Assets/Marker.lua"
FAULT_MARKER = "Counter Marker smoke fault"
LUA_TYPO_FIXED = b"pcall("
LUA_TYPO = b"pcal("
LUA_TYPO_NAME = "'pcal'"
FAULT_PROMPT = "Explain the attached Marker runtime fault from the current Play run."
FAULT_REPLY = "The Marker runtime diagnostic matches the attached Console fault."
LUA_AUTO_PROMPT = "Add an explanatory comment to Marker.lua."
LUA_AUTO_DONE = "Confirmed the new Marker import."
LUA_STAGED_PROMPT = "Propose a comment for review on Marker.lua."
LUA_STAGED_DONE = "Marker is ready for review."
LUA_REPAIR_PROMPT = "Prepare the smallest repair for this Lua fault in the editor's review."
LUA_REPAIR_REPLY = "The Marker repair is awaiting creator review."
LUA_REVIEW = "Review Lua Change"
LUA_INSPECT = "lua_script_source_inspect"
LUA_PROPOSE = "lua_script_source_propose"
IMPORTED_ASSET_PROMPT = "Tell me the exact source and kind of this attached asset."
IMPORTED_ASSET_REPLY = "AgentProbe.lua is the attached project Script asset."
MATERIAL_PROMPT = "What are the registered source and roughness of this attached material?"
MATERIAL_REPLY = "The attached material matches its registered source and roughness."
PREFAB_ASSET_PROMPT = "Which registered prefab is attached, and which prefab is its direct base?"
PREFAB_ASSET_REPLY = "Blue Stall is a registered variant of Market Stall."
ANIMATION_CLIP_PROMPT = "When does the opened event fire in the attached Animation Clip?"
ANIMATION_CLIP_REPLY = "The opened event in Open fires at 1 second."
PLAY_CHECK_REFRESH_PROMPT = "Prepare a refresh of the saved Sliding Gate Travel Play Check."
PLAY_CHECK_REFRESH_REPLY = "The Sliding Gate Travel refresh is ready for creator review."
CONVERSATION_PROMPT = "Check which saved scene is open."
CONVERSATION_REPLY = "Counter is open and ready."
CONVERSATION_DRAFT = "Check Counter again and recall what we confirmed."
CONVERSATION_FOLLOWUP = "Counter is still open, as we confirmed before."
PREFAB_SOURCE = "Assets/Riverside.prefab"
PREFAB_NAME = "Riverside"
PREFAB_OBJECT = "roof"
PREFAB_SCENE_PROMPT = "Confirm that Counter is open before editing the prefab."
PREFAB_SCENE_REPLY = "Counter is open and unchanged."
PREFAB_PENDING_PROMPT = "Read Counter again before I open the prefab."
PREFAB_EDIT_PROMPT = "Move the prefab roof half a unit to the right."
PREFAB_EDIT_REPLY = "The prefab roof moved half a unit in this draft."
PREFAB_HOLD_PROMPT = "Read Riverside again while I decide what to change."
PREFAB_HOLD_REPLY = "I found the original roof in this Riverside visit."
STARTER_OBJECT = "ground"
STARTER_COMPONENT = "ground-counter-starter"
FIXTURE_DIRECTORY = "AGENT_DOCK_SMOKE_DIRECTORY"
PROJECT_DIRECTORY = "AGENT_DOCK_SMOKE_PROJECT"
ROT_KEYS = {"ROT_MCP_LOCATOR", "ROT_MCP_PANEL_BINDING", "ROT_MCP_PANEL_TOKEN"}


@dataclass(frozen=True)
class Starter:
    kind: str
    name: str
    source: str
    prompt: str
    create_tool: str
    inspect_tool: str
    occupied_name: str

    @property
    def reply(self):
        return f"{self.name} is ready and attached to Ground."


LUA_STARTER = Starter(
    "lua", "CounterStarter", "Assets/CounterStarter.lua",
    "Create a plain Lua starter named CounterStarter and attach it to Ground.",
    "lua_script_create", LUA_INSPECT, "Marker",
)
VISUAL_STARTER = Starter(
    "visual", "GroundSpin", "Assets/GroundSpin.vscript",
    "Create a Visual Script starter named GroundSpin and attach it to Ground.",
    "visual_script_create", "visual_script_source_inspect", "Counter",
)

# Keep using the editor's normal PATH lookup and process launch. The compiled
# Windows shim simply hands the private stdio pipes and arguments to Python.
WINDOWS_SHIM = r"""
use std::os::windows::process::CommandExt;
use std::process::{Command, ExitCode};

fn main() -> ExitCode {
    let status = Command::new(env!("ROT_SMOKE_PYTHON"))
        .args(["-I", "-B", "-u", env!("ROT_SMOKE_FIXTURE")])
        .args(std::env::args_os().skip(1))
        .creation_flags(0x0800_0000)
        .status();
    if status.is_ok_and(|status| status.success()) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
"""


def launch_environment(directory, project):
    script = str(Path(__file__).resolve())
    python = str(Path(sys.executable).resolve(strict=True))
    if os.name == "nt":
        subprocess.run(
            ["rustc", "--edition=2021", "--crate-name", "codex", "-",
             "-o", str(directory / "codex.exe")],
            input=WINDOWS_SHIM, text=True, check=True, timeout=60,
            env={**os.environ, "ROT_SMOKE_PYTHON": python, "ROT_SMOKE_FIXTURE": script},
        )
    else:
        program = directory / "codex"
        program.write_text("#!/bin/sh\nexec " + shlex.join(
            [python, "-I", "-B", "-u", script]) + ' "$@"\n', encoding="utf-8")
        program.chmod(0o700)
    poison_key = "rOt_Dock_Stale" if os.name == "nt" else "ROT_DOCK_STALE"
    return {
        "PATH": os.pathsep.join((str(directory), os.environ["PATH"])),
        FIXTURE_DIRECTORY: str(directory),
        PROJECT_DIRECTORY: str(project),
        poison_key: "the provider must not receive this value",
    }


def emit(kind, **fields):
    print(json.dumps({"type": kind, **fields}, ensure_ascii=True), flush=True)


def provider_config():
    args = sys.argv[1:]
    config, = (value for flag, value in zip(args, args[1:]) if flag == "-c"
               and value.startswith("mcp_servers="))
    servers = tomllib.loads(config)["mcp_servers"]
    assert set(servers) == {"rot"}
    rot = servers["rot"]
    assert rot["args"][0] == "--panel" and len(rot["args"]) == 2
    assert rot["args"][1].startswith("rot-panel-codex-")
    assert set(rot["env_vars"]) == ROT_KEYS
    assert args[-1] == "-" and "--ignore-user-config" in args and "--ignore-rules" in args
    assert ("--sandbox", "read-only") in zip(args, args[1:])
    assert set(key.upper() for key in os.environ if key.upper().startswith("ROT_")) == ROT_KEYS
    assert Path(rot["command"]).is_absolute()
    assert Path(rot["command"]).name.lower() == ("rot-mcp.exe" if os.name == "nt" else "rot-mcp")
    assert not Path.cwd().resolve().is_relative_to(Path(os.environ[PROJECT_DIRECTORY]).resolve())
    return rot


def capture_game(client):
    reply = client.call("viewport_screenshot", {"view": "game"})
    receipt = reply["structuredContent"]
    assert receipt["ok"] is True, receipt
    frame = receipt["result"]
    assert frame["status"] == "ready" and frame["view"] == "game", frame
    assert frame["mime_type"] == "image/png" and frame.get("runtime_stale") is not True, frame
    assert int(frame["capture_id"]) > 0, frame
    image, = (item for item in reply["content"] if item["type"] == "image")
    assert image["mimeType"] == "image/png"
    png = b64decode(image["data"], validate=True)
    assert 24 <= len(png) <= 40_000 and png[:16] == b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR"
    size = (frame["width"], frame["height"])
    assert size == struct.unpack_from(">II", png, 16) and all(1 <= edge <= 512 for edge in size)
    return png


@contextmanager
def panel_client(rot):
    # Give the stock adapter the exact turn environment plus system/profile
    # paths. Provider credentials and unrelated test variables never reach it.
    system_keys = {
        "APPDATA", "COMSPEC", "HOME", "LOCALAPPDATA", "PATH", "SYSTEMROOT",
        "TEMP", "TMP", "TMPDIR", "USERPROFILE", "WINDIR", "XDG_CONFIG_HOME",
        "XDG_RUNTIME_DIR",
    }
    env = {key: value for key, value in os.environ.items() if key.upper() in system_keys}
    env.update({key: os.environ[key] for key in ROT_KEYS})
    client = Adapter.__new__(Adapter)
    client.next_id = 0
    client.process = subprocess.Popen(
        [rot["command"], *rot["args"]], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
        creationflags=subprocess.CREATE_NO_WINDOW if os.name == "nt" else 0,
        stderr=subprocess.DEVNULL, text=True, encoding="utf-8",
    )
    try:
        init = client.request("initialize", {
            "protocolVersion": "2025-06-18", "capabilities": {},
            "clientInfo": {"name": "Agent Dock Smoke", "version": "1"},
        })
        assert "result" in init
        client.notify("notifications/initialized")

        yield client
    finally:
        client.process.stdin.close()
        try:
            client.process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            client.process.kill()
            client.process.wait(timeout=5)
        client.process.stdout.close()


def panel_call(client, name, arguments=None):
    emit("item.started", item={"type": "mcp_tool_call", "server": "rot", "tool": name})
    reply = client.call(name, arguments)["structuredContent"]
    assert reply.get("ok") is True
    return reply["result"]


def verify_goal(client, guards):
    def operate(action, **args):
        queued = panel_call(client, f"behavior_runtime_{action}", {**guards, **args})
        deadline = time.monotonic() + 16
        while time.monotonic() < deadline:
            state = panel_call(client, "behavior_runtime_inspect", {"operation_id": queued["operation_id"]})
            op = state["operation"]
            if op and op["state"] not in {"pending", "unverified"} and not state["busy"]:
                assert op["state"] == "completed" and state["diagnostic"] is None, op
                return state
            time.sleep(.08)
        raise AssertionError("Counter step did not settle")

    def read(state):
        return panel_call(client, "rot_tools", {"action": "call", "name": "behavior_runtime_variables",
            "arguments": {**guards, "expected_run_id": state["frame_run_id"], "expected_tick": state["tick"],
                          "expected_commit_revision": state["commit_revision"], "variable": "presses"}})

    state = operate("reset")
    before = read(state)
    assert before["value"] == 0 and not before["goal_verified"], before
    inputs = state["input"]
    state = operate("step", expected_run_id=state["run_id"], expected_tick=state["tick"],
                    expected_map_identity=inputs["map_identity"], expected_input_epoch=inputs["epoch"],
                    input_frame={"press": {"type": "button", "held": True, "pressed": True, "released": False}})
    after = read(state)
    assert after["value"] == 1 and after["goal_verified"] and after["end_turn"], after


def inspect_and_move(rot, delta, image_path=None):
    with panel_client(rot) as client:
        move_marker(client, delta, image_path)


def move_marker(client, delta, image_path=None):
    state = panel_call(client, "scene_inspect")
    assert state["scene_id"] == "button-counter"
    marker = next(item for item in state["objects"] if item["id"] == "marker")
    transform = marker["transform"]
    transform["translation"][0] += delta
    result = panel_call(client, "scene_transform", {
        "object_id": "marker", "transform": transform,
        "expected_session_token": state["session_token"], "expected_revision": state["revision"],
    })
    assert result["transform"] == transform
    if image_path is not None:
        emit("item.started", item={"type": "mcp_tool_call", "server": "rot",
                                   "tool": "viewport_screenshot"})
        image_path.write_bytes(capture_game(client))


def request_reveal(rot, request):
    with panel_client(rot) as client:
        state = panel_call(client, "scene_inspect")
        assert state["scene_id"] == "button-counter"
        guards = {
            "expected_session_token": state["session_token"], "expected_revision": state["revision"],
        }
        if request == REVEAL_OBJECT_PROMPT:
            assert "door" not in state["selected_object_ids"]
            name = "scene_object_reveal_request"
            args = {"object_id": "door", **guards}
            target = {"object_id": "door", "path": "Door"}
            action, reply = "Show in Hierarchy", REVEAL_OBJECT_REPLY
        else:
            entry = panel_call(client, "rot_tools", {
                "action": "call", "name": "asset_entry_inspect",
                "arguments": {"asset_id": REVEAL_ASSET_ID},
            })
            asset = entry["asset"]
            assert (asset["id"], asset["source"]) == (REVEAL_ASSET_ID, REVEAL_ASSET_SOURCE)
            name = "asset_reveal_request"
            args = {"asset_id": REVEAL_ASSET_ID, "expected_asset_revision": entry["asset_revision"],
                    **guards}
            target = {"asset_id": REVEAL_ASSET_ID, "source": REVEAL_ASSET_SOURCE}
            action, reply = "Show in Assets", REVEAL_ASSET_REPLY
        receipt = panel_call(client, "rot_tools", {"action": "call", "name": name, "arguments": args})
        assert receipt == {"status": "awaiting_creator", "review": f"Choose {action} in Agent.",
                           "session_token": state["session_token"], "revision": state["revision"],
                           **target}, receipt
    return reply


def propose_scene(rot):
    with panel_client(rot) as client:
        state = panel_call(client, "scene_inspect")
        assert state["scene_id"] == "button-counter-tally"
        args = {
            "name": PROPOSED_SCENE, "expected_session_token": state["session_token"],
            "expected_revision": state["revision"],
        }
        request = {"action": "call", "name": "project_scene_create_request"}
        stale = client.call("rot_tools", {
            **request, "arguments": {**args, "expected_revision": str(int(state["revision"]) + 1)},
        })["structuredContent"]
        assert stale.get("ok") is False and "result" not in stale
        assert stale["error"]["code"] == "stale_revision"
        receipt = panel_call(client, "rot_tools", {**request, "arguments": args})
        assert receipt == {
            "status": "awaiting_creator", "file": f"{PROPOSED_SCENE}.scene.json",
            "name": PROPOSED_SCENE, "review": "Agent",
            "session_token": state["session_token"], "revision": state["revision"],
        }


def verify_landing(rot, directory):
    scene_id = (directory / "landing-scene-id").read_text(encoding="utf-8")
    with panel_client(rot) as client:
        state = panel_call(client, "scene_inspect")
        assert state["scene_id"] == scene_id and not state["dirty"]


def request_open_counter(rot, filename, dirty):
    with panel_client(rot) as client:
        before = panel_call(client, "scene_inspect")
        assert before["document"] == {"kind": "scene", "scene_id": "button-counter-tally"}
        assert before["dirty"] is dirty, before
        listed = panel_call(client, "rot_tools", {
            "action": "call", "name": "project_scene_list", "arguments": {},
        })
        expected = {
            "counter.scene.json": False, "tally.scene.json": True,
        }
        expected[filename] = False
        assert listed["scene_count"] == len(expected) and listed["next_offset"] is None, listed
        assert {row["file"]: row["open"] for row in listed["scenes"]} == expected, listed
        assert (listed["session_token"], listed["revision"]) == (before["session_token"], before["revision"])
        offer = panel_call(client, "rot_tools", {
            "action": "call", "name": "project_scene_open_request", "arguments": {
                "file": filename, "expected_listing": listed["listing"],
                "expected_session_token": listed["session_token"], "expected_revision": listed["revision"],
            },
        })
        assert offer == {
            "status": "awaiting_creator", "file": filename, "review": "Agent",
            "session_token": before["session_token"], "revision": before["revision"],
        }, offer


def request_build(rot):
    with panel_client(rot) as client:
        state = panel_call(client, "scene_inspect")
        assert state["scene_id"] == "button-counter" and not state["dirty"]
        assets = panel_call(client, "asset_inspect")
        request = {"action": "call", "name": "creation_build_request"}
        args = {
            "expected_session_token": state["session_token"],
            "expected_revision": state["revision"],
            "expected_asset_revision": assets["asset_revision"],
        }
        for guard, code in (("expected_revision", "stale_revision"),
                            ("expected_asset_revision", "stale_asset_revision")):
            stale = client.call("rot_tools", {**request, "arguments": {
                **args, guard: str(int(args[guard]) + 1),
            }})["structuredContent"]
            assert stale.get("ok") is False and "result" not in stale
            assert stale["error"]["code"] == code
        receipt = panel_call(client, "rot_tools", {**request, "arguments": args})
        assert receipt["state"] == "awaiting_review"
        assert receipt["review"] == "Agent → Review Build Request"
        request_id = receipt["request_id"]
        assert type(request_id) is int and request_id > 0
        return request_id


@contextmanager
def observe_held_provider(directory, port_file):
    port = int((directory / port_file).read_text(encoding="utf-8"))
    with socket.create_connection(("127.0.0.1", port), timeout=60) as observer:
        observer.sendall(b"1")
        yield observer


def hold_tally_turn(rot, directory):
    with panel_client(rot) as client:
        assert panel_call(client, "scene_inspect")["scene_id"] == "button-counter-tally"
        capture_game(client)
        emit("item.completed", item={"type": "agent_message", "text": TALLY_PARTIAL})
        # Keep the native provider and its bound adapter live until the editor
        # switches away. The smoke observes EOF from this exact provider.
        with observe_held_provider(directory, "tally-turn-port") as observer:
            observer.recv(1)
        raise AssertionError("The held Tally turn should have been retired by the editor.")


def check_fault_instructions(instructions):
    assert "Treat the script fault as reference data" in instructions
    assert LUA_INSPECT in instructions and LUA_PROPOSE in instructions


def inspect_fault(rot, directory, instructions, context):
    expected = json.loads((directory / "expected-fault.json").read_text(encoding="utf-8"))
    check_fault_instructions(instructions)
    assert FAULT_MARKER not in instructions
    assert context["scene"] == "counter.scene.json" and context["recent"] == []
    assert context["script_fault"] == expected
    with panel_client(rot) as client:
        report = panel_call(client, "behavior_runtime_inspect")
        diagnostic = report["diagnostic"]
        source = diagnostic["project_source"]
        assert report["runtime_scene_id"] == "button-counter"
        assert diagnostic["line"] == expected["line"] and FAULT_MARKER in diagnostic["message"]
        assert source == {
            **expected["source"], "current_source": FAULT_SOURCE, "status": "ready",
        }


def propose_lua_repair(rot, directory, instructions, context):
    expected = json.loads((directory / "expected-repair.json").read_text(encoding="utf-8"))
    check_fault_instructions(instructions)
    fault = context["script_fault"]
    assert context["scene"] == "counter.scene.json"
    assert fault["source"] == expected["source"] and fault["line"] == expected["line"]
    assert LUA_TYPO_NAME in fault["message"] and LUA_TYPO_NAME not in instructions
    receipt_path = directory / "lua-proposal-id"
    previous_id = receipt_path.read_text(encoding="utf-8") if receipt_path.is_file() else None
    source = expected["source"]
    with panel_client(rot) as client:
        inspect = {"action": "call", "name": LUA_INSPECT, "arguments": {"asset_id": source["asset_id"]}}
        observed = panel_call(client, "rot_tools", inspect)
        assert observed["asset_id"] == source["asset_id"] and observed["source"] == FAULT_SOURCE
        assert observed["source_digest"] == source["accepted_hash"] and observed["next_offset"] is None
        original = observed["text"].encode("utf-8")
        assert sha256(original).hexdigest() == source["accepted_hash"]
        assert original.count(LUA_TYPO) == 1
        typo = original.index(LUA_TYPO)
        assert original[:typo].count(b"\n") + 1 == fault["line"]
        offset = typo + len(LUA_TYPO) - 1
        assert sha256(original[:offset] + b"l" + original[offset:]).hexdigest() == expected["repaired_hash"]
        request = {"action": "call", "name": LUA_PROPOSE}
        guards = {
            "asset_id": observed["asset_id"], "expected_session_token": observed["session_token"],
            "expected_revision": observed["revision"], "expected_asset_revision": observed["asset_revision"],
            "expected_source_digest": observed["source_digest"],
        }
        if previous_id is None:
            for changes, code in (
                ({"text": observed["text"]}, "source_unchanged"),
                ({"text": "return {"}, "invalid_lua"),
                ({"text": "return {}", "expected_source_digest": "0" * 64}, "source_changed"),
            ):
                rejected = client.call("rot_tools", {
                    **request, "arguments": {**guards, **changes},
                })["structuredContent"]
                assert rejected.get("ok") is False and "result" not in rejected
                assert rejected["error"]["code"] == code
        receipt = panel_call(client, "rot_tools", {
            **request, "arguments": {**guards, "start": offset, "end": offset, "text": "l"},
        })
        assert receipt["status"] == "awaiting_review" and receipt["asset_id"] == source["asset_id"]
        assert receipt["source"] == FAULT_SOURCE and receipt["review"] == f"Agent → {LUA_REVIEW}"
        proposal_id = receipt["proposal_id"]
        assert proposal_id.isdecimal() and proposal_id != previous_id
    receipt_path.write_text(proposal_id, encoding="utf-8")
    return proposal_id


def create_script_starter(rot, starter):
    with panel_client(rot) as client:
        scene = panel_call(client, "scene_inspect")
        assert scene["scene_id"] == "button-counter" and not scene["dirty"]
        assets = panel_call(client, "asset_inspect")
        request = {"action": "call", "name": starter.create_tool}
        args = {
            "name": starter.name, "folder": "Assets",
            "expected_session_token": scene["session_token"],
            "expected_revision": scene["revision"],
            "expected_asset_revision": assets["asset_revision"],
        }
        if starter == LUA_STARTER:
            args["template"] = "plain"
        for changes, code in (
            ({"name": "CounterStaleStarter",
              "expected_revision": str(int(scene["revision"]) + 1)}, "stale_revision"),
            ({"name": "CounterStaleStarter",
              "expected_asset_revision": str(int(assets["asset_revision"]) + 1)}, "stale_asset_revision"),
            ({"name": starter.occupied_name}, "asset_exists"),
        ):
            refused = client.call("rot_tools", {
                **request, "arguments": {**args, **changes},
            })["structuredContent"]
            assert refused.get("ok") is False and "result" not in refused
            assert refused["error"]["code"] == code
        created = panel_call(client, "rot_tools", {**request, "arguments": args})
        assert created["source"] == starter.source and created["asset_id"]
        assert int(created["asset_revision"]) > int(assets["asset_revision"])
        inspected = panel_call(client, "rot_tools", {
            "action": "call", "name": starter.inspect_tool, "arguments": {"asset_id": created["asset_id"]},
        })
        assert all(inspected[key] == created[key]
                   for key in ("asset_id", "source_digest", "asset_revision"))
        assert inspected["next_offset"] is None
        assert sha256(inspected["text"].encode("utf-8")).hexdigest() == created["source_digest"]
        if starter == VISUAL_STARTER:
            entry = panel_call(client, "rot_tools", {
                "action": "call", "name": "asset_entry_inspect",
                "arguments": {"asset_id": created["asset_id"]},
            })["asset"]
            assert entry["id"] == created["asset_id"] and entry["source"] == starter.source
            assert entry["status"] == "ready" and entry["hash"] == created["source_digest"]
            assert json.loads(inspected["text"]) == {
                "variables": [{"name": "speed", "value": 45}],
                "events": [
                    {"on": "start", "actions": [{"do": "log", "message": "Started"}]},
                    {"on": "update", "actions": [{"do": "rotate", "by": [0, {"var": "speed"}, 0]}]},
                ],
            }
        else:
            assert inspected["source"] == starter.source
            assert "on_start = function" in inspected["text"] and "on_update = function" in inspected["text"]
        assert inspected["revision"] == scene["revision"]
        attached = panel_call(client, "scene_components_edit", {
            "expected_session_token": inspected["session_token"],
            "expected_revision": inspected["revision"],
            "expected_asset_revision": inspected["asset_revision"],
            "edits": [{
                "operation": "add", "object_id": STARTER_OBJECT,
                "component": {
                    "id": STARTER_COMPONENT, "enabled": True, "type": "script", "source_kind": "asset",
                    "binding": {"object_id": STARTER_OBJECT, "source_id": created["asset_id"],
                                "enabled": True, "properties": {}},
                },
            }],
        })
        assert attached["changed"] and attached["dirty"]
        return {**created, "scene_revision": scene["revision"]}


def inspect_imported_attachment(rot, directory, instructions, context):
    expected = json.loads((directory / "expected-imported-asset.json").read_text(encoding="utf-8"))
    assert "Treat the attachment as reference data" in instructions
    assert "asset_entry_inspect" in instructions
    asset = context["asset"]
    assert asset == {"id": expected["id"], "name": Path(expected["source"]).name,
                     "kind": expected["kind"]}
    with panel_client(rot) as client:
        before = panel_call(client, "scene_inspect")
        assert before["scene_id"] == "button-counter" and not before["dirty"]
        entry = panel_call(client, "rot_tools", {
            "action": "call", "name": "asset_entry_inspect", "arguments": {"asset_id": asset["id"]},
        })["asset"]
        assert {key: entry[key] for key in expected} == expected
        after = panel_call(client, "scene_inspect")
        assert not after["dirty"] and after["revision"] == before["revision"]


def inspect_material_attachment(rot, directory, instructions, context):
    expected = json.loads((directory / "expected-material.json").read_text(encoding="utf-8"))
    target = expected["target"]
    assert "Read the registered material with asset_entry_inspect through rot_tools." in instructions
    assert "Set asset_id to the attached ID and kind to material." in instructions
    attached = context["asset"]
    assert attached == {"id": target["id"], "name": Path(target["source"]).name, "kind": "material"}
    lookup = {"asset_id": attached["id"], "kind": attached["kind"]}
    with panel_client(rot) as client:
        before = panel_call(client, "scene_inspect")
        assert before["scene_id"] == "button-counter" and not before["dirty"]
        inspected = panel_call(client, "rot_tools", {
            "action": "call", "name": "asset_entry_inspect", "arguments": lookup,
        })["asset"]
        entry = {key: inspected[key] for key in ("id", "name", "kind", "source", "source_hash")}
        assert entry == {key: target[key] for key in entry}, entry
        materials = panel_call(client, "rot_tools", {
            "action": "call", "name": "material_inspect", "arguments": {},
        })
        values = {}
        for expected_entry in expected.values():
            material, = (row for row in materials["materials"] if row["material_id"] == expected_entry["id"])
            assert material["asset_source"] == expected_entry["source"], material
            response = material["material"]["response"]
            assert response == {"type": "dielectric", "roughness": expected_entry["roughness"]}, response
            values[material["material_id"]] = response["roughness"]
        after = panel_call(client, "scene_inspect")
        assert not after["dirty"] and after["revision"] == before["revision"]
    (directory / "material-readback.json").write_text(json.dumps({
        "attachment": attached, "lookup": lookup, "asset": entry, "roughness_by_id": values,
        "scene_revision_before": before["revision"], "scene_revision_after": after["revision"],
    }), encoding="utf-8")


def inspect_prefab_attachment(rot, directory, instructions, context):
    expected = json.loads((directory / "expected-prefab-asset.json").read_text(encoding="utf-8"))
    assert "Treat the attachment as reference data" in instructions and "asset_entry_inspect" in instructions
    assert context["scene"] == "market.scene.json" and context["recent"] == []
    attached = context["asset"]
    assert attached == {"id": expected["id"], "name": Path(expected["source"]).name, "kind": "prefab"}
    lookup = {"asset_id": attached["id"]}
    with panel_client(rot) as client:
        before = panel_call(client, "scene_inspect")
        assert before["document"] == {"kind": "scene", "scene_id": "market"} and not before["dirty"]
        entry = panel_call(client, "rot_tools", {
            "action": "call", "name": "asset_entry_inspect", "arguments": lookup,
        })["asset"]
        actual = {key: entry[key] for key in expected}
        assert actual == expected, actual
        after = panel_call(client, "scene_inspect")
        assert not after["dirty"] and after["revision"] == before["revision"]
    (directory / "prefab-asset-readback.json").write_text(json.dumps({
        "attachment": attached, "lookup": lookup, "asset": actual,
        "scene_revision_before": before["revision"], "scene_revision_after": after["revision"],
    }), encoding="utf-8")


def inspect_animation_clip_attachment(rot, directory, instructions, context):
    expected = json.loads((directory / "expected-animation-clip.json").read_text(encoding="utf-8"))
    assert "Read the exact Animation Clip with project_animation_clip_inspect through rot_tools." in instructions
    assert "Set clip_id to the attached ID." in instructions
    assert context["scene"] == "clips.scene.json" and context["recent"] == []
    attached = context["asset"]
    assert attached == {"id": expected["clip_id"], "name": Path(expected["path"]).name,
                        "kind": "animation_clip"}
    lookup = {"clip_id": attached["id"]}
    with panel_client(rot) as client:
        before = panel_call(client, "scene_inspect")
        assert before["document"] == {"kind": "scene", "scene_id": "animation-clips"} and not before["dirty"]
        result = panel_call(client, "rot_tools", {
            "action": "call", "name": "project_animation_clip_inspect", "arguments": lookup,
        })
        actual = {field: result[field] for field in ("clip_id", "path", "digest", "clip")}
        assert actual == expected, actual
        assert actual["clip"]["events"] == [{"name": "opened", "time": 1.0}]
        after = panel_call(client, "scene_inspect")
        assert not after["dirty"] and result["guards"]["revision"] == before["revision"] == after["revision"]
    (directory / "animation-clip-readback.json").write_text(json.dumps({
        "attachment": attached, "lookup": lookup, "clip_entry": actual,
        "scene_revision_before": before["revision"], "scene_revision_after": after["revision"],
    }), encoding="utf-8")


def request_play_check_refresh(rot, directory, context):
    assert context["scene"] == "lift.scene.json" and "asset" not in context
    with panel_client(rot) as client:
        scene = panel_call(client, "scene_inspect")
        assert scene["document"] == {"kind": "scene", "scene_id": "lift-dock"} and not scene["dirty"]
        assets = panel_call(client, "asset_inspect")
        result = panel_call(client, "rot_tools", {
            "action": "call", "name": "play_check_refresh_request", "arguments": {
                "expected_session_token": scene["session_token"],
                "expected_revision": scene["revision"],
                "expected_asset_revision": assets["asset_revision"],
            },
        })
        offer = {key: result[key] for key in ("operation_id", "state", "review")}
        assert offer["review"] == "Agent" and offer["state"] == "preparing", offer
        assert offer["operation_id"].isdecimal() and int(offer["operation_id"]) > 0, offer
    # panel_client has closed the stock adapter's stdin and reaped it.
    (directory / "play-check-refresh-request.json").write_text(
        json.dumps(offer), encoding="utf-8",
    )
    return offer["operation_id"]


def exercise_prefab_turn(rot, directory, context):
    request = context["request"]
    if request in (PREFAB_SCENE_PROMPT, PREFAB_PENDING_PROMPT):
        assert context["scene"] == "counter.scene.json" and "prefab" not in context
        with panel_client(rot) as client:
            if request == PREFAB_PENDING_PROMPT:
                with observe_held_provider(directory, "pending-scene-port"):
                    panel_call(client, "scene_inspect")
                    (directory / "retired-scene-read").touch()
                raise AssertionError("The pending Counter provider should have been retired")
            state = panel_call(client, "scene_inspect")
            assert state["document"] == {"kind": "scene", "scene_id": "button-counter"}
            assert not state["dirty"]
        return PREFAB_SCENE_REPLY

    assert context["prefab"] == PREFAB_NAME and "scene" not in context
    assert context["recent"] == [] and "asset" not in context
    expected = json.loads((directory / "expected-prefab.json").read_text(encoding="utf-8"))
    with panel_client(rot) as client:
        state = panel_call(client, "scene_inspect")
        assert state["document"] == expected["document"] and not state["dirty"]
        roof = next(item for item in state["objects"] if item["id"] == PREFAB_OBJECT)
        assert roof["transform"] == expected["roof_transform"]
        if request == PREFAB_HOLD_PROMPT:
            with observe_held_provider(directory, "running-prefab-port") as observer:
                emit("item.completed", item={"type": "agent_message", "text": PREFAB_HOLD_REPLY})
                if observer.recv(1):
                    panel_call(client, "scene_inspect")
                    (directory / "retired-prefab-read").touch()
            raise AssertionError("The running prefab provider should have been retired")
        assert request == PREFAB_EDIT_PROMPT
        transform = {**roof["transform"], "translation": [
            roof["transform"]["translation"][0] + .5, *roof["transform"]["translation"][1:],
        ]}
        result = panel_call(client, "scene_transform", {
            "object_id": PREFAB_OBJECT, "transform": transform,
            "expected_session_token": state["session_token"], "expected_revision": state["revision"],
        })
        assert result["transform"] == transform
    return PREFAB_EDIT_REPLY


def main():
    directory = Path(os.environ[FIXTURE_DIRECTORY])
    progress = directory / "progress.txt"
    with (directory / "launches.txt").open("a", encoding="utf-8") as launches:
        launches.write("started\n")
    stage = "launch arguments"
    try:
        rot = provider_config()
        stage = "prompt and selection"
        instructions, context = sys.stdin.buffer.read().decode("utf-8").split("\n", 1)
        context = json.loads(context)
        request = context["request"]
        if request == GOAL_PROMPT:
            stage = "checking the counter goal"
            with panel_client(rot) as client:
                scene = panel_call(client, "scene_inspect")
                guards = {"expected_session_token": scene["session_token"],
                          "expected_revision": scene["revision"]}
                if "brief" not in context:
                    panel_call(client, "rot_tools", {"action": "call", "name": "agent_brief_request",
                        "arguments": {**guards, "mechanics": ["Count presses", "Race the clock"],
                            "presentation": ["Space and click", "Gamepad"],
                            "milestones": ["Count one press", "Finish a race"],
                            "checks": [{"milestone": 1, "variable": "presses", "button": "press",
                                        "before": 0, "after": 1}]}})
                    reply = "Choose a counting game."
                elif context.get("recovery"):
                    assert context["milestone"] == 1 and not context["verified"]
                    verify_goal(client, guards)
                    reply = GOAL_DONE
                else:
                    reply = "I’ll build that."
            emit("item.completed", item={"type": "agent_message", "text": reply})
            emit("turn.completed")
            return 0
        if request == BRIEF_PROMPT:
            stage = "requesting the game brief"
            assert context["authoring_guides"] and ("agent_brief_request" in instructions or "brief" in context)
            if "brief" in context:
                stage = "checking answers and executing"
                assert context["brief"] == {
                    "scope": "full_game", "scope_notes": "No campaign",
                    "mechanics": BRIEF_RULES, "presentation": BRIEF_LOOK,
                    "checks": [], "creator_review": False,
                    "milestones": [BRIEF_ROUND, "Try three opponents.", "Win the tournament."],
                }
                with panel_client(rot) as client:
                    move_marker(client, .25)
                    scene = panel_call(client, "scene_inspect")
                    panel_call(client, "rot_tools", {"action": "call", "name": "agent_goal_progress",
                        "arguments": {"expected_session_token": scene["session_token"],
                                      "expected_revision": scene["revision"], "action": "review",
                                      "step": "Check the movement", "next": "Try the controls."}})
                reply = BRIEF_DONE
            else:
                with panel_client(rot) as client:
                    scene = panel_call(client, "scene_inspect")
                    guards = {"expected_session_token": scene["session_token"],
                              "expected_revision": scene["revision"]}
                    result = panel_call(client, "rot_tools", {
                        "action": "call", "name": "agent_brief_request",
                        "arguments": {**guards, "mechanics": [BRIEF_RULES, "Draw to a target."],
                                      "presentation": [BRIEF_LOOK, "Neon cards and quick cuts."],
                                      "milestones": [BRIEF_ROUND, "Try three opponents.", "Win the tournament."]},
                    })
                    assert result["status"] == "awaiting_answers"
                    refusal = client.call("scene_rename", {**guards, "object_id": "marker",
                                                          "name": "Too early"})["structuredContent"]
                    assert refusal["error"]["code"] == "awaiting_answers", refusal
                reply = "Choose how the first round should play."
            emit("item.completed", item={"type": "agent_message", "text": reply})
            emit("turn.completed")
            return 0
        if request in (REVEAL_OBJECT_PROMPT, REVEAL_ASSET_PROMPT):
            stage = "requesting a creator reveal through the stock adapter"
            reply = request_reveal(rot, request)
            emit("item.completed", item={"type": "agent_message", "text": reply})
            emit("turn.completed")
            return 0
        if request in (CONVERSATION_PROMPT, CONVERSATION_DRAFT):
            stage = "checking the saved conversation and exact scene through stock MCP"
            assert context["scene"] == "counter.scene.json"
            expected = [] if request == CONVERSATION_PROMPT else [
                {"request": CONVERSATION_PROMPT, "reply": CONVERSATION_REPLY},
            ]
            assert context["recent"] == expected and "asset" not in context
            with panel_client(rot) as client:
                state = panel_call(client, "scene_inspect")
                assert state["scene_id"] == "button-counter" and not state["dirty"]
            with (directory / "conversation-reads.txt").open("a", encoding="utf-8") as reads:
                reads.write("Counter\n")
            reply = CONVERSATION_REPLY if request == CONVERSATION_PROMPT else CONVERSATION_FOLLOWUP
            emit("item.completed", item={"type": "agent_message", "text": reply})
            emit("turn.completed")
            return 0
        if request in (PREFAB_SCENE_PROMPT, PREFAB_PENDING_PROMPT, PREFAB_EDIT_PROMPT, PREFAB_HOLD_PROMPT):
            stage = "verifying the active scene or prefab and its isolated turn"
            reply = exercise_prefab_turn(rot, directory, context)
            emit("item.completed", item={"type": "agent_message", "text": reply})
            emit("turn.completed")
            return 0
        if request == IMPORTED_ASSET_PROMPT:
            stage = "reading the exact attached import through the stock adapter"
            assert context["scene"] == "counter.scene.json" and context["recent"] == []
            inspect_imported_attachment(rot, directory, instructions, context)
            emit("item.completed", item={"type": "agent_message", "text": IMPORTED_ASSET_REPLY})
            emit("turn.completed")
            return 0
        if request == MATERIAL_PROMPT:
            stage = "reading the exact attached material and roughness through the stock adapter"
            assert context["scene"] == "counter.scene.json" and context["recent"] == []
            inspect_material_attachment(rot, directory, instructions, context)
            emit("item.completed", item={"type": "agent_message", "text": MATERIAL_REPLY})
            emit("turn.completed")
            return 0
        if request == PREFAB_ASSET_PROMPT:
            stage = "reading the attached prefab and its direct base through the stock adapter"
            inspect_prefab_attachment(rot, directory, instructions, context)
            emit("item.completed", item={"type": "agent_message", "text": PREFAB_ASSET_REPLY})
            emit("turn.completed")
            return 0
        if request == ANIMATION_CLIP_PROMPT:
            stage = "reading the attached Animation Clip keys and event through the stock adapter"
            inspect_animation_clip_attachment(rot, directory, instructions, context)
            emit("item.completed", item={"type": "agent_message", "text": ANIMATION_CLIP_REPLY})
            emit("turn.completed")
            return 0
        if request == PLAY_CHECK_REFRESH_PROMPT:
            stage = "preparing a saved Play Check refresh through stock MCP"
            operation_id = request_play_check_refresh(rot, directory, context)
            emit("item.completed", item={
                "type": "agent_message", "text": f"{PLAY_CHECK_REFRESH_REPLY} Request {operation_id}.",
            })
            emit("turn.completed")
            return 0
        starter = next((candidate for candidate in (LUA_STARTER, VISUAL_STARTER)
                        if request == candidate.prompt), None)
        if starter is not None:
            stage = f"creating, inspecting and attaching the {starter.kind} starter"
            assert context["scene"] == "counter.scene.json"
            created = create_script_starter(rot, starter)
            (directory / f"{starter.kind}-starter.json").write_text(json.dumps(created), encoding="utf-8")
            emit("item.completed", item={"type": "agent_message", "text": starter.reply})
            emit("turn.completed")
            return 0
        if request == FAULT_PROMPT:
            stage = "checking the attached Lua fault against a native runtime read"
            inspect_fault(rot, directory, instructions, context)
            emit("item.completed", item={"type": "agent_message", "text": FAULT_REPLY})
            emit("turn.completed")
            return 0
        if request in (LUA_AUTO_PROMPT,LUA_STAGED_PROMPT):
            stage = "validating a docked Lua edit"
            with panel_client(rot) as client:
                observed = panel_call(client, "rot_tools", {"action": "call", "name": LUA_INSPECT,
                    "arguments": {"asset_id": REVEAL_ASSET_ID}})
                text = "-- Marker test\n" + observed["text"]
                receipt = panel_call(client, "rot_tools", {"action": "call", "name": LUA_PROPOSE,
                    "arguments": {"asset_id": REVEAL_ASSET_ID, "expected_session_token": observed["session_token"],
                                  "expected_revision": observed["revision"], "expected_asset_revision": observed["asset_revision"],
                                  "expected_source_digest": observed["source_digest"], "text": text}})
                if request == LUA_AUTO_PROMPT:
                    assert receipt["status"] == "applied" and receipt["source_digest"] == sha256(text.encode()).hexdigest()
                    reply = LUA_AUTO_DONE
                else:
                    assert receipt["status"] == "awaiting_review"
                    reply = LUA_STAGED_DONE
            emit("item.completed", item={"type": "agent_message", "text": reply})
            emit("turn.completed")
            return 0
        if request == LUA_REPAIR_PROMPT:
            stage = "inspecting the attached Lua source and proposing a one-character repair"
            proposal_id = propose_lua_repair(rot, directory, instructions, context)
            reply = f"{LUA_REPAIR_REPLY} Proposal {proposal_id}."
            emit("item.completed", item={"type": "agent_message", "text": reply})
            emit("turn.completed")
            return 0
        if request == TALLY_PROMPT:
            stage = "held Tally turn"
            assert context["scene"] == "tally.scene.json"
            assert context["recent"] == []
            hold_tally_turn(rot, directory)
        if request == RESUME_PROMPT:
            stage = "resuming Counter"
            assert context["scene"] == "counter.scene.json"
            assert {"request": FINAL_PROMPT, "reply": FINAL_REPLY} in context["recent"]
            assert all(turn["request"] != TALLY_PROMPT for turn in context["recent"])
            with panel_client(rot) as client:
                assert panel_call(client, "scene_inspect")["scene_id"] == "button-counter"
            emit("item.completed", item={"type": "agent_message", "text": RESUME_REPLY})
            emit("turn.completed")
            return 0
        if request == BUILD_CHECK_PROMPT:
            stage = "checking the last build and current scene through stock MCP"
            assert context["scene"] == "counter.scene.json"
            request_id = int((directory / "build-request-id").read_text(encoding="utf-8"))
            with panel_client(rot) as client:
                state = panel_call(client, "scene_inspect")
                assert state["scene_id"] == "button-counter" and not state["dirty"]
                result = panel_call(client, "rot_tools", {
                    "action": "call", "name": "creation_build_request_inspect",
                    "arguments": {"request_id": request_id},
                })
                assert result["request_id"] == request_id
                assert result["state"] == "completed" and result["published"] is True
            emit("item.completed", item={"type": "agent_message", "text": BUILD_CHECK_REPLY})
            emit("turn.completed")
            return 0
        if request == BUILD_PROMPT:
            stage = "proposing a Counter standalone build"
            assert context["scene"] == "counter.scene.json"
            request_id = request_build(rot)
            (directory / "build-request-id").write_text(str(request_id), encoding="utf-8")
            emit("item.completed", item={
                "type": "agent_message", "text": f"{BUILD_REPLY} Request {request_id}.",
            })
            emit("turn.completed")
            return 0
        if request == OPEN_COUNTER_PROMPT:
            stage = "requesting the exact saved Counter scene from Tally"
            assert context["scene"] == "tally.scene.json"
            offers = directory / "scene-open-offers.txt"
            requested_file = directory / "scene-open-target.txt"
            filename = (requested_file.read_text(encoding="utf-8") if requested_file.is_file()
                        else "counter.scene.json")
            count = len(offers.read_text(encoding="utf-8").splitlines()) if offers.exists() else 0
            assert count < 2, count
            request_open_counter(rot, filename, dirty=count == 0)
            with offers.open("a", encoding="utf-8") as output:
                output.write("accepted\n")
            emit("item.completed", item={
                "type": "agent_message", "text": f"{OPEN_COUNTER_REPLY} Request {count + 1}.",
            })
            emit("turn.completed")
            return 0
        if request == CONFIRM_COUNTER_PROMPT:
            stage = "reading the saved Counter scene after fresh approval"
            assert context["scene"] == "counter.scene.json" and context["recent"] == [], context
            with panel_client(rot) as client:
                state = panel_call(client, "scene_inspect")
                assert state["document"] == {"kind": "scene", "scene_id": "button-counter"} and not state["dirty"]
            emit("item.completed", item={"type": "agent_message", "text": CONFIRM_COUNTER_REPLY})
            emit("turn.completed")
            return 0
        if request in (CREATE_PROMPT, LANDING_PROMPT):
            if request == CREATE_PROMPT:
                stage = "proposing a Tally sibling"
                assert context["scene"] == "tally.scene.json"
                propose_scene(rot)
                offers = directory / "scene-create-offers.txt"
                count = len(offers.read_text(encoding="utf-8").splitlines()) if offers.exists() else 0
                with offers.open("a", encoding="utf-8") as output:
                    output.write("accepted\n")
                reply = f"{CREATE_REPLY} Proposal {count + 1}."
            else:
                stage = "inspecting Landing after fresh approval"
                assert context["scene"] == LANDING_FILE
                verify_landing(rot, directory)
                reply = LANDING_REPLY
            emit("item.completed", item={"type": "agent_message", "text": reply})
            emit("turn.completed")
            return 0
        opened = "Counter.scene.json" if os.name == "nt" else "counter.scene.json"
        assert context["scene"] == opened
        assert context["selection"] == {"id": "marker", "name": "Marker"}
        if request == FINAL_PROMPT:
            assert {"request": STOP_PROMPT, "status": "stopped"} in context["recent"]
        delta, reply = {
            FIRST_PROMPT: (.25, FIRST_REPLY),
            STOP_PROMPT: (.75, "A stopped request was unexpectedly approved."),
            FINAL_PROMPT: (.5, FINAL_REPLY),
        }[request]
        image_path = directory / "game.png" if request == FINAL_PROMPT else None
        stage = "guarded scene edit and Game capture" if image_path else "guarded scene edit"
        progress.write_text(stage, encoding="utf-8")
        inspect_and_move(rot, delta, image_path)
        emit("item.completed", item={"type": "agent_message", "text": reply})
        if request == FIRST_PROMPT:
            stage = "waiting for the streamed reply to be observed"
            deadline = time.monotonic() + 30
            while not (directory / "reply-seen").is_file():
                assert time.monotonic() < deadline
                time.sleep(.05)
        emit("turn.completed")
    except (Exception, SystemExit) as error:
        # Keep the failing assertion identifiable without printing arguments,
        # prompts, adapter replies or turn credentials.
        frame = error.__traceback__
        while frame.tb_next is not None:
            frame = frame.tb_next
        location = f"{Path(frame.tb_frame.f_code.co_filename).name}:{frame.tb_lineno}"
        message = f"Fixture failed during {stage} ({type(error).__name__} at {location})."
        progress.write_text(message, encoding="utf-8")
        emit("turn.failed", error={"message": message})
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
