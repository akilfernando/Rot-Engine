#!/usr/bin/env python3
"""Build the Get Up half of the Ragdoll sample: the runner's two get-up
clips, and the scene where it falls, gets up and runs on.

Reads ../runner-wave/Assets/Runner.glb and adds the clips Get Up Front (from
lying face down) and Get Up Back (from lying face up). Each is a few poses,
given as joint angles over the runner's T-pose, eased from one to the next
at 24 poses a second, with the hips as high as the lowest part allows.
Writes Assets/Runner.glb, whose mesh, texture and other clips are the
source's, and get-up.scene.json from swinging-log.scene.json. Standard
library only. Run it again after changing a pose or either scene:

    python3 examples/content/ragdoll/make_sample.py
"""
import copy
import hashlib
import json
import math
import struct
from pathlib import Path

HERE = Path(__file__).resolve().parent
SOURCE = HERE.parent / "runner-wave" / "Assets" / "Runner.glb"
RUNNER_ID = "runner"  # Assets/Runner.glb.rotmeta
RATE = 24
X, Y, Z = (1, 0, 0), (0, 1, 0), (0, 0, 1)

# Degrees. pitch, spine, chest and neck lean forward; thigh below 0 lifts the
# leg forward and knee above 0 bends it; down turns an arm from the T-pose to
# the side, fwd swings it forward and elbow bends it. planted is 1 once the
# feet stay where they are and the hips move over them.
STAND = dict(pitch=2, spine=2, thigh=-4, knee=6, foot=-4, down=68, fwd=8, elbow=18, spread=4, planted=1)
CLIPS = {
    "Get Up Front": [
        (0.0, dict(pitch=90, knee=4, foot=50, down=0, fwd=-2, elbow=4, neck=-4, spread=6)),
        (0.4, dict(pitch=88, knee=6, foot=45, down=5, fwd=8, elbow=40, neck=-20, spread=6)),
        (0.85, dict(pitch=62, spine=-6, thigh=-18, knee=22, foot=30, down=15, fwd=85, elbow=12, neck=-30, spread=6)),
        (1.35, dict(pitch=58, spine=12, thigh=-98, knee=84, down=30, fwd=66, elbow=45, neck=-20, spread=10, planted=0.7)),
        (1.8, dict(pitch=34, spine=12, thigh=-88, knee=96, foot=-20, down=50, fwd=40, elbow=20, neck=-10, spread=8, planted=1)),
        (2.3, STAND),
    ],
    "Get Up Back": [
        (0.0, dict(pitch=-90, knee=4, foot=30, down=10, fwd=-4, elbow=10, spread=6)),
        (0.4, dict(pitch=-84, spine=14, chest=10, thigh=-30, knee=50, foot=10, down=50, fwd=-20, elbow=20, neck=20, spread=8)),
        (0.95, dict(pitch=-28, spine=20, chest=14, thigh=-88, knee=100, foot=-5, down=55, fwd=-35, elbow=10, neck=10, spread=10, planted=0.5)),
        (1.45, dict(pitch=24, spine=20, chest=8, thigh=-118, knee=128, foot=-20, down=50, fwd=40, elbow=15, neck=-10, spread=12, planted=1)),
        (1.85, dict(pitch=30, spine=10, thigh=-76, knee=84, foot=-22, down=55, fwd=30, elbow=20, neck=-8, spread=8, planted=1)),
        (2.35, STAND),
    ],
}
# How far each part's surface is from its joint, in metres.
THICK = {"Hips": 0.09, "Spine": 0.09, "UpperChest": 0.1, "Head": 0.1, "Head_end": 0.0}
for part, thick in (("Leg", 0.05), ("Foot", 0.06), ("Toes", 0.01), ("Toes_end", 0.01),
                    ("ForeArm", 0.04), ("Hand", 0.03), ("HandIndex3_end", 0.0)):
    THICK["Left" + part] = THICK["Right" + part] = thick


def mul(a, b):
    ax, ay, az, aw = a
    bx, by, bz, bw = b
    return (aw * bx + ax * bw + ay * bz - az * by, aw * by - ax * bz + ay * bw + az * bx,
            aw * bz + ax * by - ay * bx + az * bw, aw * bw - ax * bx - ay * by - az * bz)


def inverse(q):
    return (-q[0], -q[1], -q[2], q[3])


def cross(a, b):
    return (a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0])


def add(a, b):
    return tuple(p + q for p, q in zip(a, b))


def turn(q, v):
    u = q[:3]
    inner = add(cross(u, v), tuple(q[3] * p for p in v))
    return add(v, tuple(2 * p for p in cross(u, inner)))


def about(axis, degrees):
    half = math.radians(degrees) / 2
    return (*(p * math.sin(half) for p in axis), math.cos(half))


class Model:
    def __init__(self, path):
        data = path.read_bytes()
        size = struct.unpack("<I", data[12:16])[0]
        self.document = json.loads(data[20:20 + size])
        self.binary = bytearray(data[28 + size:])
        self.nodes = self.document["nodes"]
        self.index = {node["name"]: i for i, node in enumerate(self.nodes)}
        self.parent = {c: i for i, node in enumerate(self.nodes) for c in node.get("children", [])}
        self.order = []
        pending = list(self.document["scenes"][0]["nodes"])
        while pending:
            self.order.append(pending.pop())
            pending += self.nodes[self.order[-1]].get("children", [])
        self.rest = self.world({}, {})

    def world(self, bends, hips):
        """Each node's world place, rotation, scale and bend for joint
        `bends` about the character's axes, over the T-pose."""
        out = {}
        for i in self.order:
            node = self.nodes[i]
            place = tuple(node.get("translation", (0, 0, 0)))
            rotation = tuple(node.get("rotation", (0, 0, 0, 1)))
            scale = node.get("scale", (1, 1, 1))[0]
            above = out.get(self.parent.get(i), ((0, 0, 0), (0, 0, 0, 1), 1, (0, 0, 0, 1)))
            bend = above[3]
            world = mul(above[1], rotation)
            if node["name"] in bends:
                bend = mul(bend, bends[node["name"]])
                world = mul(bend, self.rest[i][1])
            place = add(above[0], turn(above[1], tuple(above[2] * p for p in place)))
            out[i] = (place, world, above[2] * scale, bend)
        return out

    def append(self, values, kind):
        flat = [p for value in values for p in (value if kind != "SCALAR" else (value,))]
        while len(self.binary) % 4:
            self.binary.append(0)
        view = {"buffer": 0, "byteOffset": len(self.binary), "byteLength": 4 * len(flat)}
        self.binary += struct.pack(f"<{len(flat)}f", *flat)
        self.document["bufferViews"].append(view)
        accessor = {"bufferView": len(self.document["bufferViews"]) - 1, "componentType": 5126,
                    "count": len(values), "type": kind}
        if kind == "SCALAR":
            accessor["min"], accessor["max"] = [min(flat)], [max(flat)]
        self.document["accessors"].append(accessor)
        return len(self.document["accessors"]) - 1

    def write(self, path):
        self.document["buffers"][0]["byteLength"] = len(self.binary)
        while len(self.binary) % 4:
            self.binary.append(0)
        text = json.dumps(self.document, separators=(",", ":")).encode()
        text += b" " * (-len(text) % 4)
        path.write_bytes(
            struct.pack("<III", 0x46546C67, 2, 28 + len(text) + len(self.binary))
            + struct.pack("<II", len(text), 0x4E4F534A) + text
            + struct.pack("<II", len(self.binary), 0x004E4942) + bytes(self.binary))


def bends(pose):
    out = {"Hips": about(X, pose["pitch"]), "Spine": about(X, pose["spine"]),
           "UpperChest": about(X, pose["chest"]), "Neck": about(X, pose["neck"])}
    for side, sign in (("Left", 1), ("Right", -1)):
        out[side + "UpLeg"] = mul(about(X, pose["thigh"]), about(Z, pose["spread"] * sign))
        out[side + "Leg"] = about(X, pose["knee"])
        out[side + "Foot"] = about(X, pose["foot"])
        out[side + "Arm"] = mul(about(Y, -pose["fwd"] * sign), about(Z, -pose["down"] * sign))
        out[side + "ForeArm"] = about(Y, -pose["elbow"] * sign)
    return out


def pose_at(keys, time):
    for (start, before), (end, after) in zip(keys, keys[1:]):
        if time <= end:
            break
    part = min(max((time - start) / (end - start), 0), 1)
    part = part * part * (3 - 2 * part)
    names = [*STAND, "chest", "neck"]
    return {n: before.get(n, 0) * (1 - part) + after.get(n, 0) * part for n in names}


def add_clip(model, name, keys):
    count = round(keys[-1][0] * RATE) + 1
    hips = model.index["Hips"]
    rotations, places = {}, []
    for frame in range(count):
        pose = pose_at(keys, frame / RATE)
        world = model.world(bends(pose), {})
        at = lambda bone: world[model.index[bone]][0]
        low = min(at(bone)[1] - thick for bone, thick in THICK.items())
        feet = (at("LeftFoot")[2] + at("RightFoot")[2]) / 2
        # Over the object while lying, over the feet once they are planted.
        along = -at("Hips")[2] * (1 - pose["planted"]) - (feet + 0.06) * pose["planted"]
        place = add(at("Hips"), (0, -low, along))
        above = world[model.parent[hips]]
        local = turn(inverse(above[1]), add(place, tuple(-p for p in above[0])))
        places.append(tuple(p / above[2] for p in local))
        for bone in bends(pose):
            i = model.index[bone]
            q = mul(inverse(world[model.parent[i]][1]), world[i][1])
            length = math.sqrt(sum(p * p for p in q))
            q = tuple(p / length for p in q)
            seen = rotations.setdefault(bone, [])
            if seen and sum(p * r for p, r in zip(q, seen[-1])) < 0:
                q = tuple(-p for p in q)
            seen.append(q)
    times = model.append([frame / RATE for frame in range(count)], "SCALAR")
    animation = {"name": name, "channels": [], "samplers": []}

    def channel(bone, path, values, kind):
        animation["samplers"].append(
            {"input": times, "interpolation": "LINEAR", "output": model.append(values, kind)})
        animation["channels"].append({"sampler": len(animation["samplers"]) - 1,
                                      "target": {"node": model.index[bone], "path": path}})

    channel("Hips", "translation", places, "VEC3")
    for bone, values in rotations.items():
        channel(bone, "rotation", values, "VEC4")
    model.document["animations"].append(animation)


def clip_id(name):
    return "glb-clip-" + hashlib.sha256(f"{RUNNER_ID}/clip/{name}".encode()).hexdigest()


def write_scene():
    scene = json.loads((HERE / "swinging-log.scene.json").read_text())
    scene = copy.deepcopy(scene)
    scene["scene"]["id"] = "get-up"
    objects = {thing["id"]: thing for thing in scene["scene"]["objects"]}
    # Back far enough to keep the whole run in view.
    objects["camera"]["transform"]["translation"] = [-8.0, 1.7, 0.0]
    # This runner looks for the log itself.
    bar = objects["log-bar"]
    bar["components"] = [part for part in bar["components"] if part["type"] != "script"]
    for part in objects["runner-rig"]["components"]:
        if part["type"] == "animator":
            part["state_machine"] = {
                "entry_state": "Run",
                "states": [
                    {"name": "Run", "clip": clip_id("Run"), "looping": True, "position": [0.0, 0.0]},
                    {"name": "Get Up Front", "clip": clip_id("Get Up Front"), "looping": False,
                     "position": [240.0, 0.0]},
                    {"name": "Get Up Back", "clip": clip_id("Get Up Back"), "looping": False,
                     "position": [240.0, 80.0]},
                ],
                "transitions": [{"from": "Getting Up", "to": "Run", "duration": 0.25,
                                 "has_exit_time": True, "exit_time": 1.0}],
                "groups": [{"name": "Getting Up", "entry": "Get Up Front",
                            "members": ["Get Up Front", "Get Up Back"], "position": [240.0, 0.0]}],
            }
        if part["type"] == "script":
            part["binding"]["source_id"] = "runner-get-up"
    (HERE / "get-up.scene.json").write_text(json.dumps(scene, indent=2) + "\n")


if __name__ == "__main__":
    model = Model(SOURCE)
    for name, keys in CLIPS.items():
        add_clip(model, name, keys)
    model.write(HERE / "Assets" / "Runner.glb")
    write_scene()
