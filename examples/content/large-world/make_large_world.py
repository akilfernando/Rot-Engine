#!/usr/bin/env python3
"""Build the large world sample: a road through twelve scenes.

Writes world.scene.json, one scene for each part, and the terrains and
textures in Assets. Standard library only. Run it again after changing the
world here:

    python3 examples/content/large-world/make_large_world.py
"""
import base64
import json
import math
import random
import struct
import zlib
from pathlib import Path

HERE = Path(__file__).resolve().parent
ASSETS = HERE / "Assets"
LENGTH = 40.0
SAMPLES = 65
TEXELS = 512
# Name, colours of the ground, and whether hills stand beside the road.
PARTS = [
    ("meadow", (96, 140, 62), (120, 160, 74), False),
    ("green-hills", (84, 128, 58), (104, 150, 66), True),
    ("orchard", (120, 134, 60), (144, 152, 76), False),
    ("red-hills", (150, 96, 66), (172, 116, 80), True),
    ("heath", (128, 104, 116), (150, 126, 132), False),
    ("sand", (198, 176, 122), (212, 192, 140), False),
    ("dunes", (204, 180, 120), (220, 198, 144), True),
    ("marsh", (76, 104, 84), (92, 124, 96), False),
    ("grey-hills", (118, 122, 126), (140, 144, 146), True),
    ("quarry", (136, 130, 122), (160, 154, 144), False),
    ("snow-hills", (208, 216, 222), (228, 234, 238), True),
    ("snowfield", (214, 222, 228), (234, 240, 244), False),
]


def thing(key, name, translation, components=(), rotation=(0, 0, 0), scale=(1, 1, 1), parent=None, tags=()):
    made = {
        "id": key, "name": name, "enabled": True, "parent": parent,
        "transform": {"translation": [round(v, 3) for v in translation],
                      "rotation": [round(v, 3) for v in rotation], "scale": [round(v, 3) for v in scale]},
        "components": [{"id": f"{key}-{part['id']}", "enabled": True,
                        **{k: v for k, v in part.items() if k != "id"}} for part in components],
    }
    if tags:
        made["tags"] = list(tags)
    return made


def mesh(geometry, material):
    return {"id": "mesh", "type": "mesh_renderer", "geometry": geometry, "tint": [1, 1, 1, 1], "material": material}


CUBE = {"type": "cube"}
SPHERE = {"type": "primitive", "shape": "sphere"}
CYLINDER = {"type": "primitive", "shape": "cylinder"}


def collider(shape):
    return {"id": "collider", "type": "collider", "role": "blocker", "offset": [0, 0, 0], "shape": shape}


BOX = {"type": "box", "half_extents": [0.5, 0.5, 0.5]}


def script(owner, source, properties=None):
    return {"id": "script", "type": "script", "source_kind": "asset",
            "binding": {"object_id": owner, "source_id": f"large-world-{source}", "enabled": True,
                        "properties": properties or {}}}


def material(name, tint, roughness, texture=None, tiling=None):
    made = {"name": name, "tint": tint, "filter": "linear", "address": "repeat",
            "response": {"type": "dielectric", "roughness": roughness}}
    if texture:
        made["base_color_texture"] = texture
        made["uv_tiling"] = tiling
    return made


def part_scene(index):
    name, _, _, hills = PARTS[index]
    pick = random.Random(index)
    middle = index * LENGTH
    ground = f"large-world-ground-{name}"
    if hills:
        terrain = f"large-world-terrain-{name}"
        objects = [thing("ground", "Ground", (middle, 0, 0), [
            mesh({"type": "imported", "asset": terrain}, "ground"), collider({"type": "mesh"})])]
    else:
        objects = [thing("ground", "Ground", (middle, -0.5, 0), [mesh(CUBE, "ground"), collider(BOX)],
                         scale=(LENGTH, 1, LENGTH))]
    objects.append(thing("road", "Road", (middle, 0.01, 0), [mesh(CUBE, "road")], scale=(LENGTH, 0.02, 3)))

    def stand(number, side):
        x = middle - LENGTH / 2 + (number + pick.uniform(0.2, 0.8)) * LENGTH / 6
        return x, side * pick.uniform(5.5, 15)

    trees = 0
    for side in (-1, 1):
        for number in range(6):
            x, z = stand(number, side)
            trees += 1
            y = height(index, x - middle, z) if hills else 0
            tall = pick.uniform(1.2, 2.2)
            objects.append(thing(f"tree-{trees}", f"Tree {trees}", (x, y + tall / 2, z),
                                 [mesh(CYLINDER, "wood"), collider(BOX)], scale=(0.3, tall / 2, 0.3)))
            objects.append(thing(f"crown-{trees}", f"Crown {trees}", (x, y + tall + 0.7, z),
                                 [mesh(SPHERE, "leaf")], scale=(2, 2.4, 2)))
    for number in range(4):
        x = middle - 15 + 10 * number
        objects.append(thing(f"post-{number + 1}", f"Post {number + 1}", (x, 0.5, -2.2),
                             [mesh(CUBE, "wood"), collider(BOX)], scale=(0.15, 1, 0.15)))
    for number in range(3):
        objects.append(thing(f"crate-{number + 1}", f"Crate {number + 1}", (middle + 6, 0.45 + 0.85 * number, 3.2),
                             [mesh(CUBE, "wood"), collider(BOX),
                              {"id": "body", "type": "rigid_body", "body_type": "dynamic"}], scale=(0.8, 0.8, 0.8)))
    objects.append(thing("sign", "Sign", (middle - LENGTH / 2 + 1, 1.4, -2.6),
                         [mesh(CUBE, "ground")], scale=(0.1, 1, 1.6)))
    objects.append(thing("coin", "Coin", (middle, 1, 0), [mesh(CYLINDER, "gold"), script("coin", "coin")],
                         rotation=(0, 0, math.pi / 2), scale=(0.6, 0.04, 0.6), tags=["coin"]))
    objects.append(thing("mill", "Mill", (middle + 12, 2.5, -4.5), [mesh(CUBE, "stone"), collider(BOX)],
                         scale=(1.4, 5, 1.4)))
    objects.append(thing("sails", "Sails", (middle + 12, 4.4, -3.6), [mesh(CUBE, "wood"), script("sails", "mill")],
                         scale=(4, 0.3, 0.1)))
    return {
        "id": f"large-world-{name}", "objects": objects,
        "materials": {
            "ground": material("Ground", [1, 1, 1], 0.95, ground, [5, 5]),
            "road": material("Road", [0.42, 0.38, 0.32], 0.9),
            "wood": material("Wood", [0.36, 0.25, 0.15], 0.85),
            "leaf": material("Leaf", [0.2, 0.4, 0.16], 0.9),
            "stone": material("Stone", [0.55, 0.54, 0.5], 0.9),
            "gold": material("Gold", [0.85, 0.62, 0.15], 0.35),
        },
        "display": {"type": "surface_hdr", "exposure_stops": 0.0},
    }


def world_scene():
    box = {"offset_min": [40, -100], "offset_max": [520, -40]}
    objects = [
        thing("walker", "Walker", (-10, 0.05, 0), [
            {"id": "controller", "type": "character_controller", "radius": 0.3, "height": 1.6,
             "offset": [0, 0.8, 0], "step_height": 0.2, "skin_width": 0.015, "snap_to_ground": 0.2},
            script("walker", "walk", {}),
        ]),
        thing("figure", "Figure", (0, 0.8, 0), [mesh({"type": "primitive", "shape": "capsule"}, "coat")],
              scale=(0.6, 0.8, 0.6), parent="walker"),
        thing("camera", "Camera", (-22, 5, 7), [
            {"id": "camera", "type": "camera",
             "view": {"type": "transform_perspective", "vertical_fov_degrees": 55.0}}],
              rotation=(-0.28, -0.9, 0), parent=None),
        thing("sun", "Sun", (0, 8, 0), [
            {"id": "light", "type": "light", "color": [1, 0.95, 0.85], "intensity": 2.5,
             "kind": {"type": "directional", "shadow": {
                 "enabled": True, "quality": "standard", "depth_bias_texels": 1.5, "normal_bias_texels": 2.0}}},
        ], rotation=(-0.9, 0.5, 0)),
        thing("hud", "HUD", (0, 0, 0), [
            {"id": "canvas", "type": "ui_canvas", "sort_order": 0, "reference_height": 1080.0}]),
        thing("coins", "Coins", (0, 0, 0), [
            {"id": "rect", "type": "ui_rect", "anchor_min": [0, 1], "anchor_max": [0, 1], **box},
            {"id": "text", "type": "ui_text", "text": "Coins 0", "font_size": 36.0,
             "color": [1, 1, 1, 1], "align_x": "left", "align_y": "center", "wrap": False}], parent="hud"),
    ]
    # The camera keeps its place beside the walker.
    objects[2]["parent"] = "walker"
    objects[2]["transform"]["translation"] = [-9, 5, 8]
    for index, (name, _, _, _) in enumerate(PARTS):
        title = name.replace("-", " ").title()
        objects.append(thing(f"part-{name}", title, (0, 0, 0), [
            {"id": "part", "type": "world_part", "scene": f"{name}.scene.json",
             "center": [index * LENGTH, 3, 0], "size": [LENGTH, 10, LENGTH],
             "load_distance": 50.0, "unload_distance": 65.0}]))
    return {
        "id": "large-world", "objects": objects,
        "materials": {"coat": material("Coat", [0.7, 0.2, 0.15], 0.7)},
        "display": {"type": "surface_hdr", "exposure_stops": 0.0},
        "background": [0.4, 0.6, 0.8],
        "sky": {"zenith": [0.12, 0.3, 0.68], "horizon": [0.62, 0.74, 0.85],
                "ground": [0.2, 0.2, 0.18], "intensity": 0.9, "show_backdrop": True},
        "fog": {"color": [0.62, 0.74, 0.85], "mode": "linear", "start": 35.0, "end": 70.0},
        "gameplay_camera": "camera-camera",
    }


def height(index, x, z):
    """The ground beside the middle of a part with hills: level at the road
    and at both ends, where the next part begins."""
    beside = min(max((abs(z) - 4) / 8, 0), 1)
    ends = min(max((LENGTH / 2 - abs(x)) / 8, 0), 1)
    level = 0.5 + 0.25 * math.sin(x * 0.31 + index) + 0.25 * math.cos(z * 0.27 + 2 * index)
    ease = beside * beside * (3 - 2 * beside) * ends * ends * (3 - 2 * ends)
    return 6 * level * ease


def terrain(index):
    step = LENGTH / (SAMPLES - 1)
    heights = b"".join(
        struct.pack("<H", round(height(index, column * step - LENGTH / 2, row * step - LENGTH / 2) / 6 * 65535))
        for row in range(SAMPLES) for column in range(SAMPLES))
    return {"format": "rot-terrain", "version": 1, "size": [LENGTH, LENGTH], "height": 6.0,
            "columns": SAMPLES, "rows": SAMPLES, "heights": base64.b64encode(heights).decode()}


def picture(index):
    """A PNG of patches in the part's two colours."""
    _, low, high, _ = PARTS[index]
    pick = random.Random(100 + index)
    cells = 32
    size = TEXELS // cells
    rows = bytearray()
    for _ in range(cells):
        shades = [pick.randrange(9) for _ in range(cells)]
        row = b"".join(bytes(a + (b - a) * shade // 8 for a, b in zip(low, high)) * size for shade in shades)
        rows += (b"\0" + row) * size

    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))

    header = struct.pack(">IIBBBBB", TEXELS, TEXELS, 8, 2, 0, 0, 0)
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header)
            + chunk(b"IDAT", zlib.compress(bytes(rows), 9)) + chunk(b"IEND", b""))


def asset(name, data, meta):
    (ASSETS / name).write_bytes(data)
    (ASSETS / f"{name}.rotmeta").write_text(json.dumps(meta, indent=2) + "\n", newline="\n")


def save_scene(name, scene):
    """The scene with one object to a line."""
    objects = ",\n    ".join(json.dumps(item, separators=(",", ":")) for item in scene.pop("objects"))
    head = ",\n  ".join(f"{json.dumps(key)}: {json.dumps(value)}" for key, value in scene.items())
    text = ('{"format": "rot-scene", "format_version": 23, "scene": {\n  '
            f'{head},\n  "objects": [\n    {objects}\n  ]\n}}}}\n')
    json.loads(text)
    (HERE / f"{name}.scene.json").write_text(text, newline="\n")


def main():
    ASSETS.mkdir(exist_ok=True)
    for source in ("walk", "coin", "mill"):
        meta = json.dumps({"id": f"large-world-{source}"}, indent=2) + "\n"
        (ASSETS / f"{source}.lua.rotmeta").write_text(meta, newline="\n")
    for index, (name, _, _, hills) in enumerate(PARTS):
        asset(f"{name}.png", picture(index),
              {"id": f"large-world-ground-{name}", "texture_role": "base_color_srgb"})
        if hills:
            asset(f"{name}.terrain", (json.dumps(terrain(index), indent=1) + "\n").encode(),
                  {"id": f"large-world-terrain-{name}", "mesh_normal_policy": "authored_when_complete"})
        save_scene(name, part_scene(index))
    save_scene("world", world_scene())


if __name__ == "__main__":
    main()
