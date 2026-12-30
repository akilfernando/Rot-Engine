#!/usr/bin/env python3
"""Build the Paper Scout sample: one picture of a character that bends on
bones, with Idle and Walk clips.

Writes the pictures in Assets, Assets/Scout.glb with the two clips, the
scripts' and pictures' .rotmeta files and scout.scene.json. The mesh and
weights in Assets/scout.rig2d are the engine's: when the picture or the bones
change, this writes a plain starting rig, and this command makes the mesh:

    python3 examples/content/paper-scout/make_scout.py
    ROT_BLESS=1 cargo test -p rot-editor paper_scout

Standard library only.
"""
import hashlib
import json
import math
import pathlib
import struct
import zlib

HERE = pathlib.Path(__file__).resolve().parent
ASSETS = HERE / "Assets"
WIDTH, HEIGHT = 160, 192
# World units a pixel of the picture is.
UNIT = 1 / 48
MODEL_ID = "scout-clips"

INK = (44, 38, 52)
COAT, COAT_DARK = (62, 122, 150), (44, 92, 118)
SCARF, SKIN, HAIR = (222, 98, 66), (240, 196, 160), (120, 72, 48)
TROUSER, BOOT = (92, 82, 104), (74, 52, 44)

# Name, parent, start, tip and draw order, in pixels from the picture's
# top-left corner. The scout faces right; the far arm and leg are on the left.
BONES = [
    ("Hips", None, (80, 122), (80, 104), 0),
    ("Chest", "Hips", (80, 104), (80, 68), 0),
    ("Head", "Chest", (80, 66), (82, 22), 1),
    ("Far Arm", "Chest", (66, 76), (42, 90), 0),
    ("Far Forearm", "Far Arm", (42, 90), (18, 102), 0),
    ("Near Arm", "Chest", (94, 76), (118, 90), 2),
    ("Near Forearm", "Near Arm", (118, 90), (143, 102), 2),
    ("Far Thigh", "Hips", (70, 124), (60, 150), 0),
    ("Far Shin", "Far Thigh", (60, 150), (54, 182), 0),
    ("Near Thigh", "Hips", (90, 124), (100, 150), 1),
    ("Near Shin", "Near Thigh", (100, 150), (106, 182), 1),
]


def capsule(x, y, a, b, r0, r1):
    """How far a place is outside a limb that tapers from r0 to r1."""
    dx, dy = b[0] - a[0], b[1] - a[1]
    along = max(0.0, min(1.0, ((x - a[0]) * dx + (y - a[1]) * dy) / (dx * dx + dy * dy)))
    return math.sqrt((x - a[0] - dx * along) ** 2 + (y - a[1] - dy * along) ** 2) - (r0 + (r1 - r0) * along)


# Painted in order: a color and how far outside the shape a place is.
SHAPES = [
    (TROUSER, lambda x, y: capsule(x, y, (70, 122), (60, 150), 9, 8)),
    (TROUSER, lambda x, y: capsule(x, y, (60, 150), (55, 176), 8, 7)),
    (BOOT, lambda x, y: capsule(x, y, (54, 181), (62, 182), 7, 6)),
    (TROUSER, lambda x, y: capsule(x, y, (90, 122), (100, 150), 9, 8)),
    (TROUSER, lambda x, y: capsule(x, y, (100, 150), (105, 176), 8, 7)),
    (BOOT, lambda x, y: capsule(x, y, (106, 181), (114, 182), 7, 6)),
    (COAT_DARK, lambda x, y: capsule(x, y, (68, 78), (42, 90), 8, 7)),
    (COAT_DARK, lambda x, y: capsule(x, y, (42, 90), (24, 99), 7, 6)),
    (SKIN, lambda x, y: capsule(x, y, (18, 102), (17, 102.5), 6, 6)),
    (COAT, lambda x, y: capsule(x, y, (80, 82), (80, 118), 16, 19)),
    (COAT_DARK, lambda x, y: capsule(x, y, (70, 124), (92, 124), 4, 4)),
    (COAT, lambda x, y: capsule(x, y, (92, 78), (118, 90), 8, 7)),
    (COAT, lambda x, y: capsule(x, y, (118, 90), (136, 99), 7, 6)),
    (SKIN, lambda x, y: capsule(x, y, (142, 102), (143, 102.5), 6, 6)),
    (HAIR, lambda x, y: capsule(x, y, (76, 36), (78, 40), 24, 22)),
    (SKIN, lambda x, y: capsule(x, y, (86, 42), (86, 46), 18, 16)),
    (SCARF, lambda x, y: capsule(x, y, (68, 66), (92, 67), 6, 6)),
    (SCARF, lambda x, y: capsule(x, y, (68, 68), (62, 84), 4, 5)),
]
DOTS = [(INK, 90, 42, 2.4), (INK, 100, 42, 2.4), (COAT_DARK, 84, 92, 2), (COAT_DARK, 84, 104, 2)]


def scout():
    """The scout in flat colors with an ink outline, smoothed at the edges."""
    rows = []
    for y in range(HEIGHT):
        row = []
        for x in range(WIDTH):
            total = [0.0, 0.0, 0.0, 0.0]
            for sub in range(4):
                px, py = x + 0.25 + 0.5 * (sub % 2), y + 0.25 + 0.5 * (sub // 2)
                color, nearest = None, 99.0
                for fill, away in SHAPES:
                    out = away(px, py)
                    nearest = min(nearest, out)
                    if out <= 0:
                        # Ink where one part passes over another.
                        color = INK if out > -1.6 else fill
                for fill, dx, dy, radius in DOTS:
                    if (px - dx) ** 2 + (py - dy) ** 2 <= radius**2:
                        color = fill
                if color is None and nearest <= 1.2:
                    color = INK
                if color:
                    for side in range(3):
                        total[side] += color[side]
                    total[3] += 1
            count = total[3]
            row.append(tuple(round(total[s] / count) for s in range(3)) + (round(count * 63.75),) if count else (0, 0, 0, 0))
        rows.append(row)
    return rows


def lantern():
    glow = lambda x, y: (255, 224, 130) if abs(x - 11.5) + abs(y - 15) < 6 else (236, 164, 70)
    rows = []
    for y in range(24):
        row = []
        for x in range(24):
            handle = abs(math.hypot(x - 11.5, y - 6) - 5) < 1.1 and y < 7
            frame = 4 <= x <= 19 and (6 <= y <= 8 or 21 <= y <= 23) or 8 < y < 21 and x in (5, 6, 17, 18)
            glass = 8 < y < 21 and 6 < x < 17
            row.append((*(INK if handle or frame else glow(x, y)), 255) if handle or frame or glass else (0, 0, 0, 0))
        rows.append(row)
    return rows


def ground():
    return [[(*((112, 150, 92) if y < 5 + (x * 7 % 5 == 0) else (134, 102, 74) if (x * 5 + y * 3) % 17 else (112, 84, 62)), 255)
             for x in range(32)] for y in range(32)]


def write(path, value):
    (HERE / path).write_text(json.dumps(value, indent=2) + "\n")


def png(name, rows):
    raw = b"".join(b"\0" + bytes(v for pixel in row for v in pixel) for row in rows)

    def part(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    header = struct.pack(">IIBBBBB", len(rows[0]), len(rows), 8, 6, 0, 0, 0)
    data = b"\x89PNG\r\n\x1a\n" + part(b"IHDR", header) + part(b"IDAT", zlib.compress(raw, 9)) + part(b"IEND", b"")
    (ASSETS / f"{name}.png").write_bytes(data)
    write(f"Assets/{name}.png.rotmeta", {
        "id": f"scout-{name}", "texture_role": "base_color_srgb", "texture_compression": "none"})


def slug(name):
    return "scout-" + name.lower().replace(" ", "-")


def place(point):
    """A place of the picture in the sprite's own space."""
    return (point[0] - WIDTH / 2) * UNIT, (HEIGHT / 2 - point[1]) * UNIT


def rest(name):
    """A bone's start and angle in the sprite's own space."""
    _, _, start, tip, _ = next(bone for bone in BONES if bone[0] == name)
    (x, y), (tx, ty) = place(start), place(tip)
    return x, y, math.atan2(ty - y, tx - x)


def local(name):
    """A bone's place and turn under its parent bone."""
    parent = next(bone[1] for bone in BONES if bone[0] == name)
    x, y, turn = rest(name)
    if parent is None:
        return x, y, turn
    px, py, pt = rest(parent)
    dx, dy = x - px, y - py
    c, s = math.cos(-pt), math.sin(-pt)
    around = (turn - pt + math.pi) % (2 * math.pi) - math.pi
    return dx * c - dy * s, dx * s + dy * c, around


def inverse_bind(name):
    x, y, turn = rest(name)
    c, s = math.cos(turn), math.sin(turn)
    # Columns of the inverse of a turn by `turn` and a move to (x, y).
    return [c, -s, 0, 0, s, c, 0, 0, 0, 0, 1, 0, -(x * c + y * s), x * s - y * c, 0, 1]


STEPS = 16


def clips():
    """Each clip's name, seconds, turns in degrees by bone, and hip height."""
    wave = lambda at, by=0.0: math.sin(2 * math.pi * (at + by))
    idle = lambda t: ({
        "Chest": 1.5 * wave(t), "Head": -2.0 * wave(t, -0.1),
        "Far Arm": 38 + 2 * wave(t), "Far Forearm": 12 + 3 * wave(t),
        "Near Arm": -38 - 2 * wave(t), "Near Forearm": 14 + 3 * wave(t),
        "Far Thigh": 10, "Near Thigh": -10, "Far Shin": 2, "Near Shin": -2,
    }, -0.02 + 0.015 * wave(t))
    walk = lambda t: ({
        "Chest": -4 + 2 * wave(t * 2 % 1), "Head": 3 - 2 * wave(t * 2 % 1),
        "Far Arm": 48 - 26 * wave(t), "Far Forearm": 22 - 10 * wave(t),
        "Near Arm": -46 + 26 * wave(t), "Near Forearm": 24 + 10 * wave(t),
        "Far Thigh": 14 + 26 * wave(t), "Near Thigh": -14 - 26 * wave(t),
        "Far Shin": -8 - 26 * max(0.0, wave(t, 0.3)), "Near Shin": -8 - 26 * max(0.0, wave(t, 0.8)),
    }, -0.05 + 0.05 * abs(wave(t)))
    return [("Idle", 2.4, idle), ("Walk", 0.9, walk)]


def path_of(name):
    parent = next(bone[1] for bone in BONES if bone[0] == name)
    return f"{path_of(parent)}/{name}" if parent else name


def glb():
    """A model of the bones alone, with the two clips."""
    data, views, accessors = bytearray(), [], []

    def add(values, kind, **limits):
        views.append({"buffer": 0, "byteOffset": len(data), "byteLength": 4 * sum(len(value) for value in values)})
        for value in values:
            data.extend(struct.pack(f"<{len(value)}f", *value))
        accessors.append({"bufferView": len(views) - 1, "componentType": 5126, "count": len(values), "type": kind, **limits})
        return len(accessors) - 1

    names = [bone[0] for bone in BONES]
    turn = lambda angle: [0.0, 0.0, math.sin(angle / 2), math.cos(angle / 2)]
    nodes = []
    for name in names:
        x, y, angle = local(name)
        node = {"name": name, "translation": [x, y, 0.0], "rotation": turn(angle)}
        below = [names.index(bone[0]) for bone in BONES if bone[1] == name]
        nodes.append(node | ({"children": below} if below else {}))
    animations = []
    for clip, seconds, pose in clips():
        times = [[seconds * step / STEPS] for step in range(STEPS + 1)]
        time = add(times, "SCALAR", min=times[0], max=times[-1])
        poses = [pose(step / STEPS % 1) for step in range(STEPS + 1)]
        x, y, _ = local("Hips")
        tracks = [("Hips", "translation", "VEC3", [[x, y + lift, 0.0] for _, lift in poses])]
        for name in poses[0][0]:
            angle = local(name)[2]
            tracks.append((name, "rotation", "VEC4", [turn(angle + math.radians(turns[name])) for turns, _ in poses]))
        channels, samplers = [], []
        for name, target, kind, values in tracks:
            samplers.append({"input": time, "output": add(values, kind), "interpolation": "LINEAR"})
            channels.append({"sampler": len(samplers) - 1, "target": {"node": names.index(name), "path": target}})
        animations.append({"name": clip, "channels": channels, "samplers": samplers})
    text = json.dumps({
        "asset": {"version": "2.0", "generator": "Rot make_scout.py"}, "scene": 0,
        "scenes": [{"nodes": [names.index(bone[0]) for bone in BONES if bone[1] is None]}],
        "nodes": nodes, "animations": animations, "buffers": [{"byteLength": len(data)}],
        "bufferViews": views, "accessors": accessors,
    }, separators=(",", ":")).encode()
    text += b" " * (-len(text) % 4)
    body = struct.pack("<I4s", len(text), b"JSON") + text + struct.pack("<I4s", len(data), b"BIN\0") + bytes(data)
    return struct.pack("<4sII", b"glTF", 2, 12 + len(body)) + body


def clip_id(name):
    """The ID the importer gives a model's clip (rot-assets glb::resource_id)."""
    return "glb-clip-" + hashlib.sha256(f"{MODEL_ID}/clip/{name}".encode()).hexdigest()


def rig():
    """A starting rig of two triangles, unless its bones and settings are these."""
    settings = {"detail": 5, "alpha": 10}
    file = ASSETS / "scout.rig2d"
    bones = [{"name": name, **({"parent": parent} if parent else {}), "from": [float(v) for v in start],
              "to": [float(v) for v in tip], **({"order": order} if order else {})}
             for name, parent, start, tip, order in BONES]
    held = json.loads(file.read_text()) if file.exists() else {}
    if held.get("bones") == bones and held.get("settings") == settings:
        return
    print("New bones: run ROT_BLESS=1 cargo test -p rot-editor paper_scout to make the mesh.")
    write("Assets/scout.rig2d", {
        "format": "rot-rig2d", "version": 1, "picture": [WIDTH, HEIGHT], "rect": [0, 0, WIDTH, HEIGHT],
        "settings": settings, "bones": bones, "outline": [[0, 1, 2, 3]],
        "points": [[0, 0], [WIDTH, 0], [WIDTH, HEIGHT], [0, HEIGHT]], "triangles": [[0, 1, 2], [0, 2, 3]],
        "weights": [[[0, 1.0]]] * 4})


def node(key, name, components, at=(0.0, 0.0, 0.0), turn=0.0, parent=None):
    return {"id": key, "name": name, "enabled": True, "parent": parent,
            "transform": {"translation": list(at), "rotation": [0.0, 0.0, turn], "scale": [1.0, 1.0, 1.0]},
            "components": [{"id": f"{key}-{part['type'].replace('_', '-')}", "enabled": True, **part} for part in components]}


def sprite(texture, size, order=0, **fields):
    return {"type": "sprite_renderer", "texture": f"scout-{texture}", "color": [1.0] * 4, "size": size, "sorting_order": order, **fields}


def scene():
    camera = {"type": "camera", "view": {
        "type": "transform_orthographic", "vertical_size": 8.0, "aspect_ratio": 1.7777778,
        "clip": {"near": 0.1, "far": 100.0}}}
    state = lambda name: {"name": name, "clip": clip_id(name), "looping": True}
    change = lambda start, end, test: {
        "from": start, "to": end, "duration": 0.18, "has_exit_time": False, "exit_time": 1.0,
        "conditions": [{"op": test, "parameter": "walking"}]}
    animator = {"type": "animator",
                "binding": {"clip": clip_id("Idle"), "looping": True,
                            "targets": {path_of(bone[0]): slug(bone[0]) for bone in BONES}},
                "state_machine": {
                    "entry_state": "Idle", "parameters": {"walking": {"type": "bool", "default": False}},
                    "states": [state("Idle"), state("Walk")],
                    "transitions": [change("Idle", "Walk", "is_true"), change("Walk", "Idle", "is_false")]}}
    script = {"type": "script", "source_kind": "asset",
              "binding": {"object_id": "scout", "source_id": "scout-walk-lua", "enabled": True, "properties": {}}}
    skin = {"type": "skin", "joints": [slug(bone[0]) for bone in BONES],
            "inverse_bind_matrices": [inverse_bind(bone[0]) for bone in BONES]}
    objects = [
        node("camera", "Camera", [camera], (0.0, 0.0, 10.0)),
        node("scout", "Scout", [
            sprite("scout", [WIDTH * UNIT, HEIGHT * UNIT], 1, rig="scout-rig"), skin, animator, script], (0.0, -0.45, 0.0)),
    ]
    for name, parent, *_ in BONES:
        x, y, turn = local(name)
        objects.append(node(slug(name), name, [], (x, y, 0.0), turn, slug(parent) if parent else "scout"))
    # Held in the hand: at the forearm's tip, upright in the Idle pose.
    x, y, turn = rest("Near Forearm")
    reach = math.hypot(*(b - a for a, b in zip(BONES[6][2], BONES[6][3]))) * UNIT
    objects.append(node("scout-lantern", "Lantern", [sprite("lantern", [0.6, 0.6], 3)],
                        (reach, -0.12, 0.0), math.radians(24) - turn, slug("Near Forearm")))
    for index in range(-5, 6):
        objects.append(node(f"ground-{index + 5}", f"Ground {index + 6}", [sprite("ground", [1.5, 1.5])],
                            (index * 1.5, -3.25, 0.0)))
    return {"id": "paper-scout", "objects": objects, "background": [0.72, 0.84, 0.9], "gameplay_camera": "camera-camera"}


def main():
    png("scout", scout())
    png("lantern", lantern())
    png("ground", ground())
    (ASSETS / "Scout.glb").write_bytes(glb())
    write("Assets/Scout.glb.rotmeta", {"id": MODEL_ID})
    write("Assets/walk.lua.rotmeta", {"id": "scout-walk-lua"})
    rig()
    write("Assets/scout.rig2d.rotmeta", {"id": "scout-rig"})
    write("scout.scene.json", {"format": "rot-scene", "format_version": 23, "scene": scene()})
    # A game keeps its identity when the rest is written again.
    held = HERE / ".rot-project.json"
    held = json.loads(held.read_text()) if held.exists() else {}
    write(".rot-project.json", {
        **{key: held[key] for key in ["game_identity"] if key in held},
        "startup_scene": {"file": "scout.scene.json", "scene_id": "paper-scout"},
        "scenes_in_build": [{"file": "scout.scene.json", "scene_id": "paper-scout"}],
        "player": {"title": "Paper Scout", "product_version": "1.0.0"},
        "actions": {"move_x": {"label": "Move X", "kind": {
            "type": "axis1d", "negative": ["a", "arrow_left"], "positive": ["d", "arrow_right"],
            "gamepad": "left_x"}}}})


if __name__ == "__main__":
    main()
