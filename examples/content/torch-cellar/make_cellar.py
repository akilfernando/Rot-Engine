#!/usr/bin/env python3
"""Build the Torch cellar sample: a dark 2D room, its lights and its atlas.

Writes the pictures in Assets, their .rotmeta files, Assets/Cellar.atlas and
cellar.scene.json. Standard library only. Run it again after a change:

    python3 examples/content/torch-cellar/make_cellar.py
"""
import base64
import json
import pathlib
import struct
import zlib

HERE = pathlib.Path(__file__).resolve().parent
ASSETS = HERE / "Assets"
SIZE = 16
CLEAR = (0, 0, 0, 0)

# Letters are colours, a dot is clear.
PALETTE = {
    "k": (38, 32, 40), "s": (112, 108, 120), "S": (146, 142, 152), "d": (74, 70, 84),
    "w": (150, 98, 54), "W": (186, 130, 74), "b": (98, 62, 36), "i": (96, 104, 118),
    "y": (240, 196, 72), "Y": (255, 232, 150), "o": (240, 128, 40), "r": (188, 60, 40),
    "g": (86, 132, 74), "G": (122, 170, 94), "f": (232, 182, 142), "p": (92, 70, 140),
    "P": (124, 100, 178), "v": (220, 216, 228),
}
BARREL = """
................
....bbbbbbbb....
..bbWWWWWWWWbb..
..bWwwWwwWwwWb..
.iiiiiiiiiiiiii.
.bWwwWwwwWwwwWb.
.bWwwWwwwWwwwWb.
.bWwwWwwwWwwwWb.
.bWwwWwwwWwwwWb.
.bWwwWwwwWwwwWb.
.bWwwWwwwWwwwWb.
.iiiiiiiiiiiiii.
..bWwwWwwWwwWb..
..bbwwwwwwwwbb..
....bbbbbbbb....
................
"""
CRATE = """
bbbbbbbbbbbbbbbb
bWWWWWWWWWWWWWWb
bWbbbbbbbbbbbbWb
bWbWwwwwwwwwbbWb
bWbwWwwwwwwbwbWb
bWbwwWwwwwbwwbWb
bWbwwwWwwbwwwbWb
bWbwwwwWbwwwwbWb
bWbwwwwbWwwwwbWb
bWbwwwbwwWwwwbWb
bWbwwbwwwwWwwbWb
bWbwbwwwwwwWwbWb
bWbbwwwwwwwwWbWb
bWbbbbbbbbbbbbWb
bWWWWWWWWWWWWWWb
bbbbbbbbbbbbbbbb
"""
KEY = """
................
................
.....yyyy.......
....yYYYYy......
...yYy..yYy.....
...yYy..yYy.....
....yYYYYy......
.....yYYy.......
......Yy........
......Yy........
......Yyyy......
......Yy........
......Yyyyy.....
......Yy.yy.....
......yy........
................
"""
MUSHROOM = """
................
................
................
................
.....rrrrrr.....
...rrrrvvrrrr...
..rrvvrrrrrvrr..
..rrvvrrrrrrrr..
..rrrrrrrvvrrr..
...kkffffffkk...
.....ffffff.....
.....fffvff.....
.....ffvvff.....
.....ffffff.....
....gGgffgGg....
..gGgGgGgGgGgG..
"""
HERO = """
................
.....pppppp.....
....pPPPPPPp....
...pPPPPPPPPp...
...pkkkkkkkkp...
...pffkffkffp...
...pffffffffp...
....pffffffp....
...ppPPPPPPpp...
..pPpPPPPPPpPp..
..pPpPPyyPPpPp..
..ff.PPPPPP.ff..
.....PPPPPP.....
.....pp..pp.....
.....bb..bb.....
....bbb..bbb....
"""
FLAMES = [
    ["........", "...o....", "...oo...", "..oyo...", "..oyyo..", ".oyYyo..", ".oyYYo..", "..oyyo.."],
    ["...o....", "...o....", "..oo....", "..oyo...", ".oyyo...", ".oyYyo..", ".oYYyo..", "..oyyo.."],
    ["........", "....o...", "...oo...", "...oyo..", "..oyyo..", "..oyYyo.", "..oYYyo.", "..oyyo.."],
    ["...o....", "..oo....", "..oyo...", "..oyyo..", ".oyyyo..", ".oyYyo..", ".oyYYyo.", "..oyyo.."],
]
STICK = ["...ww...", "..iiii..", "...Ww...", "...Ww...", "...Ww...", "...Ww...", "...bb...", "........"]


def drawing(text):
    rows = [row for row in text.split("\n") if row]
    return [[(*PALETTE[c], 255) if c != "." else CLEAR for c in row] for row in rows]


def brick(x, y, light):
    """A wall of offset bricks with a dark joint, lighter along each top."""
    row = y // 4
    along = (x + 4 * (row % 2)) % 8
    if y % 4 == 3 or along == 7:
        return (*PALETTE["k"], 255)
    shade = PALETTE["S"] if y % 4 == 0 else PALETTE["s"]
    speck = 10 if (x * 7 + y * 13 + row * 5) % 11 == 0 else 0
    return (*(max(0, int(c * light) - speck) for c in shade), 255)


def tiles():
    """Three 16 px tiles: the back wall, the floor's top and the solid wall."""
    rows = []
    for y in range(SIZE):
        row = [brick(x, y, 0.62) for x in range(SIZE)]
        moss = [y < 2 + (x * 5 % 7 == 0) + (x * 3 % 5 == 0) for x in range(SIZE)]
        row += [(*PALETTE["G" if y == 0 else "g"], 255) if moss[x] else brick(x, y, 1.0) for x in range(SIZE)]
        row += [brick(x, y, 1.0) for x in range(SIZE)]
        rows.append(row)
    return rows


def torch():
    rows = [sum((drawing("\n".join(frame))[y] for frame in FLAMES), []) for y in range(8)]
    return rows + [drawing("\n".join(STICK))[y] * len(FLAMES) for y in range(8)]


def png(name, rows):
    height, width = len(rows), len(rows[0])
    raw = b"".join(b"\0" + bytes(v for pixel in row for v in pixel) for row in rows)

    def part(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    header = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    data = b"\x89PNG\r\n\x1a\n" + part(b"IHDR", header) + part(b"IDAT", zlib.compress(raw, 9)) + part(b"IEND", b"")
    (ASSETS / f"{name}.png").write_bytes(data)
    write(f"Assets/{name}.png.rotmeta", {
        "id": f"cellar-{name}", "texture_role": "base_color_srgb",
        "texture_filter": "pixel", "texture_compression": "none",
    })


def write(path, value):
    (HERE / path).write_text(json.dumps(value, indent=2) + "\n")


WIDTH, HEIGHT = 24, 12
WALL, TOP, SOLID = 1, 2, 3


def cells():
    grid = [[WALL] * WIDTH for _ in range(HEIGHT)]
    grid[0] = [SOLID] * WIDTH
    grid[1] = [TOP] * WIDTH
    grid[-1] = [SOLID] * WIDTH
    for row in grid:
        row[0] = row[-1] = SOLID
    for x in range(15, 21):
        grid[4][x] = TOP
    return base64.b64encode(b"".join(struct.pack("<H", cell) for row in grid for cell in row)).decode()


def node(name, at, components, scale=1.0):
    key = name.lower().replace(" ", "-")
    return {
        "id": key, "name": name, "enabled": True, "parent": None,
        "transform": {"translation": [*at, 0.0], "rotation": [0.0, 0.0, 0.0], "scale": [scale, scale, 1.0]},
        "components": [{"id": f"{key}-{part['type'].replace('_', '-')}", "enabled": True, **part} for part in components],
    }


def sprite(name, size=1.0, order=0, **fields):
    return {"type": "sprite_renderer", "texture": f"cellar-{name}", "color": [1.0, 1.0, 1.0, 1.0],
            "size": [size, size], "sorting_order": order, "lit": True, **fields}


def light(color, intensity, inner, outer, **fields):
    return {"type": "light_2d", "color": color, "intensity": intensity,
            "inner_radius": inner, "outer_radius": outer, **fields}


def torch_node(name, at):
    flame = {"name": "burn", "frames": [0, 1, 2, 3], "fps": 8.0, "mode": "loop"}
    return node(name, at, [
        sprite("torch", order=1, columns=4, rows=1, clips=[flame], default_clip="burn", lit=False) | {"size": [0.7, 1.4]},
        light([1.0, 0.62, 0.28], 1.2, 0.6, 5.0),
    ])


def scene():
    camera = {"type": "camera", "view": {
        "type": "transform_orthographic", "vertical_size": 12.0, "aspect_ratio": 1.7777778,
        "clip": {"near": 0.1, "far": 100.0}}}
    objects = [
        node("Camera", (0.0, 0.0), [camera]),
        node("Walls", (-12.0, -6.0), [{
            "type": "tilemap", "texture": "cellar-tiles", "columns": 3, "rows": 1, "cell_size": 1.0,
            "width": WIDTH, "height": HEIGHT, "cells": cells(), "lit": True}]),
        node("Moonlight", (0.0, 5.0), [light([0.45, 0.55, 1.0], 0.12, 0.0, 1.0, kind="global")]),
        torch_node("Left Torch", (-7.5, -0.5)),
        torch_node("Right Torch", (6.0, 1.5)),
        node("Barrel", (-9.0, -3.25), [sprite("barrel", 1.5)]),
        node("Second Barrel", (-7.4, -3.25), [sprite("barrel", 1.5)]),
        node("Crate", (4.0, -3.25), [sprite("crate", 1.5)]),
        node("Small Crate", (5.4, -3.5), [sprite("crate")]),
        node("Key", (7.5, -0.4), [sprite("key", 1.2)]),
        node("Mushroom", (-2.2, -3.5), [sprite("mushroom")]),
        node("Far Mushroom", (9.0, -3.5), [sprite("mushroom")]),
        node("Keeper", (0.0, -3.0), [sprite("keeper", 2.0, order=2), {
            "type": "script", "source_kind": "asset",
            "binding": {"object_id": "keeper", "source_id": "cellar-keeper-lua", "enabled": True, "properties": {}}}]),
    ]
    objects[0]["transform"]["translation"][2] = 10.0
    lamp = node("Lamp", (0.0, 0.1), [light([1.0, 0.92, 0.7], 1.3, 1.0, 6.0, angle=70.0)])
    lamp["parent"] = "keeper"
    lamp["transform"]["rotation"] = [0.0, 0.0, -1.570796]
    return {"id": "torch-cellar", "objects": objects + [lamp], "background": [0.0, 0.0, 0.0],
            "gameplay_camera": "camera-camera"}


def main():
    ASSETS.mkdir(exist_ok=True)
    png("tiles", tiles())
    png("torch", torch())
    for name, text in [("barrel", BARREL), ("crate", CRATE), ("key", KEY), ("mushroom", MUSHROOM), ("keeper", HERO)]:
        png(name, drawing(text))
    write("Assets/keeper.lua.rotmeta", {"id": "cellar-keeper-lua"})
    write("Assets/Cellar.atlas", {"folder": True, "padding": 4, "max_size": 256})
    write("Assets/Cellar.atlas.rotmeta", {"id": "cellar-atlas"})
    write("cellar.scene.json", {"format": "rot-scene", "format_version": 23, "scene": scene()})
    write(".rot-project.json", {
        "startup_scene": {"file": "cellar.scene.json", "scene_id": "torch-cellar"},
        "scenes_in_build": [{"file": "cellar.scene.json", "scene_id": "torch-cellar"}],
        "player": {"title": "Torch Cellar", "product_version": "1.0.0"},
        "actions": {"move_x": {"label": "Move X", "kind": {
            "type": "axis1d", "negative": ["a", "arrow_left"], "positive": ["d", "arrow_right"],
            "gamepad": "left_x"}}},
    })


if __name__ == "__main__":
    main()
