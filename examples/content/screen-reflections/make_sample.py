#!/usr/bin/env python3
"""Build the Screen Reflections sample: a small room with a wet floor, a cart
that rolls over it, a steel ball and a Reflection Probe.

Writes screen-reflections.scene.json, Assets/cart.lua.rotmeta, and the
picture the probe reflects, Assets/room.hdr, with its .rotmeta. Standard
library only. Run it again after changing the scene here:

    python3 examples/content/screen-reflections/make_sample.py
"""
import json
import math
from pathlib import Path

HERE = Path(__file__).resolve().parent
SCRIPT_ID = "screen-reflections-cart-lua"
PICTURE_ID = "screen-reflections-room-hdr"

# The room is 8 metres wide, 3.4 high and 10 long.
HALF = (4.0, 1.7, 5.0)
WALL = [0.5, 0.46, 0.4]
CEILING = [0.32, 0.33, 0.36]
FLOOR = [0.05, 0.055, 0.065]
# Lit signs on the walls: middle, size and colour.
SIGNS = (
    ("sign-red", "Red Sign", (-2.2, 1.9, -4.86), (1.5, 0.7, 0.06), [1.0, 0.12, 0.08]),
    ("sign-blue", "Blue Sign", (1.9, 2.1, -4.86), (0.5, 1.6, 0.06), [0.1, 0.4, 1.0]),
    ("sign-amber", "Amber Sign", (3.86, 1.5, -1.6), (0.06, 0.4, 2.2), [1.0, 0.6, 0.12]),
)


def thing(key, name, translation, components, rotation=(0.0, 0.0, 0.0), scale=(1.0, 1.0, 1.0)):
    return {
        "id": key, "name": name, "enabled": True, "parent": None,
        "transform": {"translation": list(translation), "rotation": list(rotation), "scale": list(scale)},
        "components": [{"id": f"{key}-{part.pop('id')}", "enabled": True, **part} for part in components],
    }


def block(key, name, translation, scale, material, extra=(), shape=None):
    geometry = {"type": "primitive", "shape": shape} if shape else {"type": "cube"}
    return thing(key, name, translation, [
        {"id": "mesh", "type": "mesh_renderer", "geometry": geometry,
         "tint": [1.0, 1.0, 1.0, 1.0], "material": material},
        *extra,
    ], scale=scale)


def material(name, tint, roughness, **fields):
    return {"name": name, "tint": tint, **fields, "filter": "linear", "address": "repeat",
            "response": {"type": "dielectric", "roughness": roughness}}


def scene():
    signs = [block(key, name, at, size, key) for key, name, at, size, _ in SIGNS]
    objects = [
        thing("camera", "Camera", (0.0, 1.35, 4.5), [
            {"id": "camera", "type": "camera",
             "view": {"type": "transform_perspective", "vertical_fov_degrees": 60.0}},
        ], rotation=(-0.13, 0.0, 0.0)),
        block("floor", "Wet Floor", (0.0, -0.1, 0.0), (8.4, 0.2, 10.4), "wet"),
        block("ceiling", "Ceiling", (0.0, 3.5, 0.0), (8.4, 0.2, 10.4), "ceiling"),
        block("left-wall", "Left Wall", (-4.1, 1.7, 0.0), (0.2, 3.4, 10.4), "plaster"),
        block("right-wall", "Right Wall", (4.1, 1.7, 0.0), (0.2, 3.4, 10.4), "plaster"),
        block("back-wall", "Back Wall", (0.0, 1.7, -5.1), (8.4, 3.4, 0.2), "plaster"),
        block("front-wall", "Front Wall", (0.0, 1.7, 5.1), (8.4, 3.4, 0.2), "plaster"),
        *signs,
        block("rail", "Rail", (0.0, 0.9, -2.8), (8.0, 0.06, 0.06), "steel"),
        block("ball", "Steel Ball", (2.1, 0.5, -1.9), (1.0, 1.0, 1.0), "steel", shape="sphere"),
        block("cart", "Cart", (0.0, 0.42, -0.9), (0.9, 0.6, 0.6), "paint", [
            {"id": "roll", "type": "script", "source_kind": "asset",
             "binding": {"object_id": "cart", "source_id": SCRIPT_ID, "enabled": True,
                         "properties": {}}},
        ]),
        thing("probe", "Reflection Probe", (0.0, 1.7, 0.0), [
            {"id": "probe", "type": "reflection_probe", "panorama": PICTURE_ID,
             "radius": 9.0, "blend_distance": 1.0},
        ]),
        thing("lamp", "Lamp", (0.0, 3.0, 0.4), [
            {"id": "light", "type": "light", "color": [1.0, 0.9, 0.76], "intensity": 7.0,
             "kind": {"type": "point", "range": 9.0,
                      "shadow": {"enabled": True, "depth_bias_texels": 1.5}}},
        ]),
    ]
    materials = {
        "plaster": material("Plaster", WALL, 0.9),
        "ceiling": material("Ceiling", CEILING, 0.95),
        "wet": material("Wet Floor", FLOOR, 0.08),
        "paint": material("Paint", [0.08, 0.5, 0.22], 0.45),
        "steel": material("Steel", [0.75, 0.76, 0.78], 0.15, metallic=1.0),
    }
    for key, name, _, _, color in SIGNS:
        materials[key] = material(name, [0.02, 0.02, 0.02], 0.8, emission_color=color, emission_intensity=2.0)
    return {
        "format": "rot-scene", "format_version": 23,
        "scene": {
            "id": "screen-reflections", "objects": objects, "materials": materials,
            "display": {"type": "surface_hdr", "exposure_stops": 0.0},
            "background": [0.01, 0.012, 0.016],
            "ambient": {"color": [0.8, 0.88, 1.0], "intensity": 0.18},
            "post_process": {"screen_reflections": {"enabled": True, "distance": 12.0}},
            "gameplay_camera": "camera-camera",
        },
    }


def seen(way):
    """The colour of the empty room from its middle, along a way."""
    far, axis = min((half / abs(part), index)
                    for index, (half, part) in enumerate(zip(HALF, way)) if abs(part) > 1e-9)
    at = [part * far for part in way]
    at[1] += HALF[1]
    if axis == 1:
        base = FLOOR if way[1] < 0.0 else CEILING
    else:
        base = WALL
        for _, _, middle, size, color in SIGNS:
            if all(abs(a - m) <= 0.5 * s + 0.12 for a, m, s in zip(at, middle, size)):
                return color
    # Brighter near the lamp, as the room is.
    away = math.dist(at, (0.0, 3.0, 0.4))
    return [part * (0.18 + 2.2 / (1.0 + away * away)) for part in base]


def picture(width=128, height=64):
    """The room as an equirectangular Radiance HDR; the middle looks along +X."""
    texels = bytearray()
    for y in range(height):
        down = math.pi * (y + 0.5) / height
        for x in range(width):
            turn = 2.0 * math.pi * ((x + 0.5) / width - 0.5)
            light = seen((math.cos(turn) * math.sin(down), math.cos(down), math.sin(turn) * math.sin(down)))
            _, power = math.frexp(max(light))
            texels += bytes(min(255, int(part * 2.0 ** (8 - power))) for part in light) + bytes([power + 128])
    return f"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y {height} +X {width}\n".encode() + bytes(texels)


def main():
    (HERE / "Assets/cart.lua.rotmeta").write_text(json.dumps({"id": SCRIPT_ID}, indent=2) + "\n")
    (HERE / "Assets/room.hdr").write_bytes(picture())
    (HERE / "Assets/room.hdr.rotmeta").write_text(
        json.dumps({"id": PICTURE_ID, "texture_role": "base_color_srgb"}, indent=2) + "\n")
    (HERE / "screen-reflections.scene.json").write_text(json.dumps(scene(), indent=2) + "\n")


if __name__ == "__main__":
    main()
