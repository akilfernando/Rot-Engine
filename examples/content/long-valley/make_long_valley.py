#!/usr/bin/env python3
"""Build the long valley sample: two large terrains that meet in the middle.

Writes long-valley.scene.json, and the terrains and textures in Assets.
Standard library only. Run it again after changing the valley here:

    python3 examples/content/long-valley/make_long_valley.py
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
# Each terrain: a sample every metre, and the highest its ground can be.
COLUMNS, ROWS = 513, 257
SIZE = (512.0, 256.0)
HEIGHT = 80.0
TEXELS = 256
# Name and the middle along X. The west one's last column is the east one's
# first.
TERRAINS = [("West", -256.0), ("East", 256.0)]
# The ground's layers, with two colours each: the first is the base.
LAYERS = [
    ("Grass", (84, 122, 52), (118, 148, 70)),
    ("Rock", (104, 100, 94), (142, 136, 126)),
    ("Path", (146, 118, 82), (176, 146, 104)),
    ("Snow", (214, 222, 230), (242, 246, 250)),
]


def smooth(low, high, value):
    part = min(max((value - low) / (high - low), 0), 1)
    return part * part * (3 - 2 * part)


def path(x):
    """Where the path lies. Assets/walk.lua follows it with the same numbers."""
    return 22 * math.sin(x / 90) + 9 * math.sin(x / 37 + 1)


def ground(x, z):
    """The height of the valley: level across the path, with hills beside it."""
    floor = 8 + 4 * math.sin(x / 140)
    away = abs(z - path(x))
    hills = 0.62 + 0.2 * math.sin(x / 61 + z / 83) + 0.18 * math.sin(x / 43 - z / 47 + 2)
    meadow = 1.2 * math.sin(x / 23) * math.sin(z / 19)
    return floor + meadow * smooth(4, 20, away) + 60 * hills * smooth(14, 105, away)


def share(x, z):
    """How much of Rock, Path and Snow lies here, of 255 with the grass."""
    slope = math.hypot(ground(x + 1, z) - ground(x - 1, z), ground(x, z + 1) - ground(x, z - 1)) / 2
    trodden = 1 - smooth(1.2, 2.6, abs(z - path(x)))
    snow = smooth(46, 56, ground(x, z)) * (1 - trodden)
    rock = smooth(0.62, 0.9, slope) * (1 - snow) * (1 - trodden)
    return [int(255 * part) for part in (rock, trodden, snow)]


def terrains():
    """Both files. Their shared column has the same heights and paint, and
    the ground goes straight through it, so the light agrees too."""
    grids = []
    for _, middle in TERRAINS:
        places = [(middle + column - SIZE[0] / 2, row - SIZE[1] / 2) for row in range(ROWS) for column in range(COLUMNS)]
        heights = [round(ground(x, z) / HEIGHT * 65535) for x, z in places]
        paint = bytes(part for x, z in places for part in share(x, z))
        grids.append((heights, paint))
    west, east = grids[0][0], grids[1][0]
    for row in range(ROWS):
        first = row * COLUMNS
        last = first + COLUMNS - 1
        assert east[first] == west[last]
        # As Match Edges does: the step in from the edge has the slope of the
        # step to it.
        east[first + 1] = 2 * west[last] - west[last - 1]
    return [{"format": "rot-terrain", "version": 1, "size": SIZE, "height": HEIGHT, "columns": COLUMNS, "rows": ROWS,
             "heights": base64.b64encode(struct.pack(f"<{len(heights)}H", *heights)).decode(),
             "weights": base64.b64encode(paint).decode()} for heights, paint in grids]


def picture(index):
    """A PNG of soft patches in the layer's two colours that repeats."""
    _, low, high = LAYERS[index]
    pick = random.Random(index)
    shades = [[0.0] * TEXELS for _ in range(TEXELS)]
    for cells, weight in ((8, 0.4), (32, 0.35), (128, 0.25)):
        size = TEXELS // cells
        grid = [[pick.random() for _ in range(cells)] for _ in range(cells)]
        for y in range(TEXELS):
            upper, lower = grid[y // size], grid[(y // size + 1) % cells]
            down = smooth(0, size, y % size)
            for x in range(TEXELS):
                left, right = x // size, (x // size + 1) % cells
                over = smooth(0, size, x % size)
                top = upper[left] + (upper[right] - upper[left]) * over
                bottom = lower[left] + (lower[right] - lower[left]) * over
                shades[y][x] += weight * (top + (bottom - top) * down)
    # Sixteen shades keep the file small.
    colours = [bytes(a + (b - a) * shade // 15 for a, b in zip(low, high)) for shade in range(16)]
    rows = b"".join(b"\0" + b"".join(colours[min(int(shade * 16), 15)] for shade in row) for row in shades)

    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))

    header = struct.pack(">IIBBBBB", TEXELS, TEXELS, 8, 2, 0, 0, 0)
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header)
            + chunk(b"IDAT", zlib.compress(rows, 9)) + chunk(b"IEND", b""))


def thing(key, name, translation, components=(), rotation=(0, 0, 0), scale=(1, 1, 1), parent=None):
    return {
        "id": key, "name": name, "enabled": True, "parent": parent,
        "transform": {"translation": [round(v, 3) for v in translation], "rotation": list(rotation),
                      "scale": [round(v, 3) for v in scale]},
        "components": [{"id": f"{key}-{part['id']}", "enabled": True,
                        **{k: v for k, v in part.items() if k != "id"}} for part in components],
    }


def mesh(geometry, material):
    return {"id": "mesh", "type": "mesh_renderer", "geometry": geometry, "tint": [1, 1, 1, 1], "material": material}


def shape(name):
    return {"type": "primitive", "shape": name}


def collider(kind):
    return {"id": "collider", "type": "collider", "role": "blocker", "offset": [0, 0, 0], "shape": kind}


def material(name, tint, roughness, **more):
    return {"name": name, "tint": tint, "filter": "linear", "address": "repeat",
            "response": {"type": "dielectric", "roughness": roughness}, **more}


def scene():
    objects = [
        thing(name.lower(), name, (middle, 0, 0), [
            mesh({"type": "imported", "asset": f"long-valley-{name.lower()}"}, "ground"),
            collider({"type": "mesh"})])
        for name, middle in TERRAINS]
    start = -40.0
    objects += [
        thing("walker", "Walker", (start, ground(start, path(start)) + 0.05, path(start)), [
            {"id": "controller", "type": "character_controller", "radius": 0.3, "height": 1.6,
             "offset": [0, 0.8, 0], "step_height": 0.2, "skin_width": 0.015, "snap_to_ground": 0.2},
            {"id": "script", "type": "script", "source_kind": "asset",
             "binding": {"object_id": "walker", "source_id": "long-valley-walk", "enabled": True, "properties": {}}}]),
        thing("figure", "Figure", (0, 0.8, 0), [mesh(shape("capsule"), "coat")],
              scale=(0.6, 0.8, 0.6), parent="walker"),
        # Behind the walker, looking along the valley.
        thing("camera", "Camera", (-9, 4.5, 0), [
            {"id": "camera", "type": "camera",
             "view": {"type": "transform_perspective", "vertical_fov_degrees": 55.0,
                      "clip": {"near": 0.1, "far": 1500.0}}}],
              rotation=(-0.18, round(-math.pi / 2, 4), 0), parent="walker"),
        thing("sun", "Sun", (0, 60, 0), [
            {"id": "light", "type": "light", "color": [1, 0.95, 0.85], "intensity": 2.5,
             "kind": {"type": "directional", "shadow": {
                 "enabled": True, "quality": "standard", "depth_bias_texels": 1.5, "normal_bias_texels": 2.0}}}],
              rotation=(-0.8, 0.6, 0)),
    ]
    pick = random.Random(314)
    for number in range(1, 41):
        x = -490 + 980 * (number - pick.random()) / 40
        z = path(x) + pick.choice((-1, 1)) * pick.uniform(6, 30)
        tall = pick.uniform(2.5, 4.5)
        foot = ground(x, z)
        objects.append(thing(f"tree-{number}", f"Tree {number}", (x, foot + tall / 2 - 0.2, z),
                             [mesh(shape("cylinder"), "wood"), collider({"type": "box", "half_extents": [0.5] * 3})],
                             scale=(0.4, tall / 2, 0.4)))
        objects.append(thing(f"crown-{number}", f"Crown {number}", (x, foot + tall + 0.8, z),
                             [mesh(shape("sphere"), "leaf")], scale=(3, 4, 3)))
    layers = [f"long-valley-{name.lower()}" for name, _, _ in LAYERS]
    return {
        "id": "long-valley", "objects": objects,
        "materials": {
            "ground": material("Ground", [1, 1, 1], 0.95, base_color_texture=layers[0], terrain_layers=layers[1:],
                               uv_tiling=[64, 32]),
            "coat": material("Coat", [0.7, 0.2, 0.15], 0.7),
            "wood": material("Wood", [0.36, 0.25, 0.15], 0.85),
            "leaf": material("Leaf", [0.16, 0.34, 0.14], 0.9),
        },
        "display": {"type": "surface_hdr", "exposure_stops": 0.0},
        "background": [0.4, 0.6, 0.8],
        "sky": {"zenith": [0.12, 0.3, 0.68], "horizon": [0.62, 0.74, 0.85],
                "ground": [0.2, 0.2, 0.18], "intensity": 0.9, "show_backdrop": True},
        "fog": {"color": [0.62, 0.74, 0.85], "mode": "linear", "start": 250.0, "end": 1400.0},
        "gameplay_camera": "camera-camera",
    }


def asset(name, data, meta):
    if data is not None:
        (ASSETS / name).write_bytes(data)
    (ASSETS / f"{name}.rotmeta").write_text(json.dumps(meta, indent=2) + "\n", newline="\n")


def save_scene(name, made):
    """The scene with one object to a line."""
    objects = ",\n    ".join(json.dumps(item, separators=(",", ":")) for item in made.pop("objects"))
    head = ",\n  ".join(f"{json.dumps(key)}: {json.dumps(value)}" for key, value in made.items())
    text = ('{"format": "rot-scene", "format_version": 23, "scene": {\n  '
            f'{head},\n  "objects": [\n    {objects}\n  ]\n}}}}\n')
    json.loads(text)
    (HERE / f"{name}.scene.json").write_text(text, newline="\n")


def main():
    ASSETS.mkdir(exist_ok=True)
    asset("walk.lua", None, {"id": "long-valley-walk"})
    for (name, _), made in zip(TERRAINS, terrains()):
        asset(f"{name}.terrain", (json.dumps(made, indent=1) + "\n").encode(),
              {"id": f"long-valley-{name.lower()}", "mesh_normal_policy": "authored_when_complete"})
    for index, (name, _, _) in enumerate(LAYERS):
        asset(f"{name}.png", picture(index),
              {"id": f"long-valley-{name.lower()}", "texture_role": "base_color_srgb"})
    save_scene("long-valley", scene())


if __name__ == "__main__":
    main()
