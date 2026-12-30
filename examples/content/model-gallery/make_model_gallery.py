#!/usr/bin/env python3
"""Build the model gallery sample: twenty landscapes, each with an address.

Writes gallery.scene.json and, in Assets, a terrain, a picture and a prefab
for each model. Standard library only. Run it again after changing the
models here:

    python3 examples/content/model-gallery/make_model_gallery.py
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
WIDTH = 4.0
HEIGHT = 2.0
SAMPLES = 97
TEXELS = 1024
# Name, colours from low to high ground, how rough it is, and its outline.
MODELS = [
    ("atoll", (52, 128, 150), (222, 206, 150), 0.2, "ring"),
    ("basalt-steps", (58, 62, 70), (120, 124, 130), 0.3, "steps"),
    ("blue-ridge", (44, 74, 104), (150, 180, 206), 0.6, "ridge"),
    ("canyon", (118, 58, 38), (214, 140, 92), 0.4, "cut"),
    ("chalk-cliffs", (96, 130, 78), (238, 236, 226), 0.3, "steps"),
    ("clay-hills", (128, 70, 50), (196, 130, 96), 0.7, "hills"),
    ("crater", (62, 56, 54), (166, 104, 70), 0.4, "ring"),
    ("dunes", (188, 158, 100), (240, 214, 156), 0.1, "waves"),
    ("fjord", (40, 70, 84), (170, 186, 176), 0.6, "cut"),
    ("glacier", (128, 172, 196), (244, 250, 252), 0.3, "ridge"),
    ("green-hills", (62, 104, 46), (158, 188, 92), 0.5, "hills"),
    ("heath", (94, 72, 88), (176, 142, 152), 0.5, "hills"),
    ("lone-peak", (72, 96, 66), (236, 240, 244), 0.5, "peak"),
    ("moss-mound", (48, 70, 36), (128, 156, 66), 0.3, "peak"),
    ("red-mesa", (150, 76, 44), (206, 118, 74), 0.2, "steps"),
    ("rice-terraces", (78, 118, 60), (194, 200, 110), 0.1, "steps"),
    ("salt-waves", (190, 186, 180), (250, 248, 242), 0.1, "waves"),
    ("twin-valleys", (56, 92, 58), (160, 150, 118), 0.5, "cut"),
    ("volcano", (44, 38, 40), (190, 74, 40), 0.4, "peak"),
    ("winter-ridge", (86, 100, 112), (246, 248, 250), 0.6, "ridge"),
]


def noise(number):
    """Smooth rolling ground from a few waves, 0 to 1."""
    pick = random.Random(number)
    waves = [(pick.uniform(1, 2.6) * scale, pick.uniform(0, math.tau), pick.uniform(0, math.tau), 1 / scale)
             for scale in (1, 1, 2, 2, 4, 4)]
    total = sum(part for _, _, _, part in waves)

    def at(x, z):
        value = sum(part * math.sin(step * (x * math.cos(turn) + z * math.sin(turn)) * 2 + start)
                    for step, turn, start, part in waves)
        return 0.5 + 0.5 * value / total

    return at


def height(number):
    """The ground of a model, 0 to 1, over x and z from -1 to 1."""
    _, _, _, rough, outline = MODELS[number]
    rolling = noise(number)

    def at(x, z):
        far = math.hypot(x, z)
        shape = {
            "ring": math.exp(-((far - 0.55) / 0.16) ** 2),
            "peak": max(0, 1 - far) ** 1.4,
            "ridge": max(0, 1 - abs(x + 0.35 * math.sin(2.4 * z)) * 1.6),
            "cut": min(1, abs(x + 0.3 * math.sin(3 * z)) * 2.4),
            "hills": 0.6,
            "waves": 0.5 + 0.35 * math.sin(7 * x + 1.5 * math.sin(2 * z)),
            "steps": max(0, 1.1 - far),
        }[outline]
        value = shape * (1 - rough) + shape * rolling(x, z) * rough * 1.6
        if outline == "steps":
            value = math.floor(value * 7) / 7
        # Down to the stand at the edge.
        edge = min(1, max(0, 1 - max(abs(x), abs(z))) * 5)
        return min(1, max(0, value)) * edge * edge * (3 - 2 * edge)

    return at


def terrain(ground):
    places = [2 * place / (SAMPLES - 1) - 1 for place in range(SAMPLES)]
    heights = b"".join(struct.pack("<H", round(ground(x, z) * 65535)) for z in places for x in places)
    return {"format": "rot-terrain", "version": 1, "size": [WIDTH, WIDTH], "height": HEIGHT,
            "columns": SAMPLES, "rows": SAMPLES, "heights": base64.b64encode(heights).decode()}


def picture(number, ground):
    """A PNG coloured by the height of the ground under it, in patches."""
    _, low, high, _, _ = MODELS[number]
    pick = random.Random(100 + number)
    cells = 64
    size = TEXELS // cells
    rows = bytearray()
    for down in range(cells):
        row = b""
        for across in range(cells):
            up = ground(2 * (across + 0.5) / cells - 1, 2 * (down + 0.5) / cells - 1) + pick.uniform(-0.06, 0.06)
            up = round(min(1, max(0, up)) * 15) / 15
            row += bytes(round(a + (b - a) * up) for a, b in zip(low, high)) * size
        rows += (b"\0" + row) * size

    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))

    header = struct.pack(">IIBBBBB", TEXELS, TEXELS, 8, 2, 0, 0, 0)
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header)
            + chunk(b"IDAT", zlib.compress(bytes(rows), 9)) + chunk(b"IEND", b""))


def thing(key, name, translation=(0, 0, 0), components=(), rotation=(0, 0, 0), scale=(1, 1, 1), parent=None):
    return {
        "id": key, "name": name, "enabled": True, "parent": parent,
        "transform": {"translation": list(translation), "rotation": list(rotation), "scale": list(scale)},
        "components": [{"id": f"{key}-{part['id']}", "enabled": True,
                        **{k: v for k, v in part.items() if k != "id"}} for part in components],
    }


def mesh(geometry, material):
    return {"id": "mesh", "type": "mesh_renderer", "geometry": geometry, "tint": [1, 1, 1, 1], "material": material}


def material(name, tint, roughness, texture=None):
    made = {"name": name, "tint": tint, "filter": "linear", "address": "clamp",
            "response": {"type": "dielectric", "roughness": roughness}}
    if texture:
        made["base_color_texture"] = texture
    return made


def prefab(name):
    key = f"gallery-{name}"
    geometry = {"type": "imported", "asset": f"{key}-terrain"}
    return {"id": key, "objects": [thing(key, name.replace("-", " ").title(), components=[mesh(geometry, "ground")])],
            "materials": {"ground": material("Ground", [1, 1, 1], 0.9, f"{key}-picture")}}


def gallery():
    title = {"offset_min": [-400, 40], "offset_max": [400, 120]}
    return {
        "id": "model-gallery",
        "objects": [
            thing("stand", "Stand", components=[
                {"id": "script", "type": "script", "source_kind": "asset",
                 "binding": {"object_id": "stand", "source_id": "gallery-script", "enabled": True,
                             "properties": {}}}]),
            thing("plinth", "Plinth", (0, 0.5, 0),
                  [mesh({"type": "primitive", "shape": "cylinder"}, "stone")], scale=(6, 0.5, 6), parent="stand"),
            thing("camera", "Camera", (0, 5, 7), [
                {"id": "camera", "type": "camera",
                 "view": {"type": "transform_perspective", "vertical_fov_degrees": 45.0}}], rotation=(-0.5, 0, 0)),
            thing("sun", "Sun", (0, 8, 0), [
                {"id": "light", "type": "light", "color": [1, 0.96, 0.88], "intensity": 2.5,
                 "kind": {"type": "directional", "shadow": {
                     "enabled": True, "quality": "standard", "depth_bias_texels": 1.5, "normal_bias_texels": 2.0}}},
            ], rotation=(-0.8, 0.6, 0)),
            thing("hud", "HUD", components=[
                {"id": "canvas", "type": "ui_canvas", "sort_order": 0, "reference_height": 1080.0}]),
            thing("title", "Title", components=[
                {"id": "rect", "type": "ui_rect", "anchor_min": [0.5, 0], "anchor_max": [0.5, 0], **title},
                {"id": "text", "type": "ui_text", "text": "", "font_size": 40.0, "color": [1, 1, 1, 1],
                 "align_x": "center", "align_y": "center", "wrap": False}], parent="hud"),
        ],
        "materials": {"stone": material("Stone", [0.32, 0.31, 0.3], 0.8)},
        "display": {"type": "surface_hdr", "exposure_stops": 0.0},
        "background": [0.2, 0.24, 0.3],
        "gameplay_camera": "camera-camera",
    }


def asset(name, data, meta):
    (ASSETS / name).write_bytes(data)
    (ASSETS / f"{name}.rotmeta").write_text(json.dumps(meta, indent=2) + "\n", newline="\n")


def document(scene):
    """The scene with one object to a line."""
    objects = ",\n    ".join(json.dumps(item, separators=(",", ":")) for item in scene.pop("objects"))
    head = ",\n  ".join(f"{json.dumps(key)}: {json.dumps(value)}" for key, value in scene.items())
    text = ('{"format": "rot-scene", "format_version": 23, "scene": {\n  '
            f'{head},\n  "objects": [\n    {objects}\n  ]\n}}}}\n')
    json.loads(text)
    return text


def main():
    ASSETS.mkdir(exist_ok=True)
    meta = json.dumps({"id": "gallery-script"}, indent=2) + "\n"
    (ASSETS / "gallery.lua.rotmeta").write_text(meta, newline="\n")
    for number, (name, *_) in enumerate(MODELS):
        key = f"gallery-{name}"
        ground = height(number)
        asset(f"{name}.terrain", (json.dumps(terrain(ground), indent=1) + "\n").encode(),
              {"id": f"{key}-terrain", "mesh_normal_policy": "authored_when_complete"})
        asset(f"{name}.png", picture(number, ground), {"id": f"{key}-picture", "texture_role": "base_color_srgb"})
        asset(f"{name}.prefab", document(prefab(name)).encode(), {"id": key, "address": f"models/{name}"})
    (HERE / "gallery.scene.json").write_text(document(gallery()), newline="\n")


if __name__ == "__main__":
    main()
