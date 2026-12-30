#!/usr/bin/env python3
"""Build the Light Shafts sample: a misty room with a window, a sliding door,
a torch and a lamp.

Writes light-shafts.scene.json and Assets/door.lua.rotmeta. Standard library
only. Run it again after changing the scene here:

    python3 examples/content/light-shafts/make_sample.py
"""
import json
from pathlib import Path

HERE = Path(__file__).resolve().parent
SCRIPT_ID = "light-shafts-door-lua"


def thing(key, name, translation, components, rotation=(0.0, 0.0, 0.0), scale=(1.0, 1.0, 1.0)):
    return {
        "id": key, "name": name, "enabled": True, "parent": None,
        "transform": {"translation": list(translation), "rotation": list(rotation), "scale": list(scale)},
        "components": [{"id": f"{key}-{part.pop('id')}", "enabled": True, **part} for part in components],
    }


def block(key, name, translation, scale, material, extra=(), primitive=None):
    geometry = {"type": "primitive", "shape": primitive} if primitive else {"type": "cube"}
    return thing(key, name, translation, [
        {"id": "mesh", "type": "mesh_renderer", "geometry": geometry,
         "tint": [1.0, 1.0, 1.0, 1.0], "material": material},
        *extra,
    ], scale=scale)


def material(name, tint, roughness, **fields):
    return {"name": name, "tint": tint, **fields, "filter": "linear", "address": "repeat",
            "response": {"type": "dielectric", "roughness": roughness}}


# The room is 8 metres wide, 4 high and 14 long, and the sun shines through
# its right wall: by a window with two posts and by a door.
WALL_X = 4.1


def right_wall(key, name, low, high, bottom=0.0, top=4.0):
    """Part of the right wall between two places along z."""
    return block(key, name, (WALL_X, 0.5 * (bottom + top), 0.5 * (low + high)),
                 (0.2, top - bottom, high - low), "plaster")


def scene():
    shadow = {"enabled": True, "depth_bias_texels": 1.5}
    objects = [
        thing("camera", "Camera", (-1.6, 1.7, 5.6), [
            {"id": "camera", "type": "camera",
             "view": {"type": "transform_perspective", "vertical_fov_degrees": 60.0}},
        ], rotation=(0.0, -0.12, 0.0)),
        thing("sun", "Sun", (6.0, 6.0, -4.0), [
            {"id": "light", "type": "light", "color": [1.0, 0.86, 0.62], "intensity": 5.0,
             "kind": {"type": "directional", "shadow": {
                 "enabled": True, "quality": "high", "depth_bias_texels": 1.5, "normal_bias_texels": 2.0}}},
        ], rotation=(-0.62, 1.95, 0.0)),
        block("floor", "Floor", (0.0, -0.1, 0.0), (8.4, 0.2, 14.4), "boards"),
        block("ceiling", "Ceiling", (0.0, 4.1, 0.0), (8.4, 0.2, 14.4), "plaster"),
        block("left-wall", "Left Wall", (-4.1, 2.0, 0.0), (0.2, 4.0, 14.4), "plaster"),
        block("back-wall", "Back Wall", (0.0, 2.0, -7.1), (8.4, 4.0, 0.2), "plaster"),
        block("front-wall", "Front Wall", (0.0, 2.0, 7.1), (8.4, 4.0, 0.2), "plaster"),
        # The window is from z -5.4 to -2.4 and the door from -0.6 to 1.0.
        right_wall("wall-back", "Right Wall Back", -7.2, -5.4),
        right_wall("wall-middle", "Right Wall Middle", -2.4, -0.6),
        right_wall("wall-front", "Right Wall Front", 1.0, 7.2),
        right_wall("wall-under", "Under the Window", -5.4, -2.4, top=1.1),
        right_wall("wall-over", "Over the Window", -5.4, -2.4, bottom=3.3),
        right_wall("wall-lintel", "Over the Door", -0.6, 1.0, bottom=2.4),
        block("post-1", "Window Post 1", (WALL_X, 2.2, -4.4), (0.2, 2.2, 0.34), "oak"),
        block("post-2", "Window Post 2", (WALL_X, 2.2, -3.4), (0.2, 2.2, 0.34), "oak"),
        block("door", "Door", (4.27, 1.2, 0.2), (0.1, 2.5, 1.8), "oak", [
            {"id": "slide", "type": "script", "source_kind": "asset",
             "binding": {"object_id": "door", "source_id": SCRIPT_ID, "enabled": True,
                         "properties": {}}},
        ]),
        block("pillar", "Pillar", (1.4, 2.0, -2.2), (0.45, 4.0, 0.45), "plaster"),
        block("table", "Table", (-1.2, 0.45, -3.6), (1.8, 0.9, 1.0), "oak"),
        block("bracket", "Torch Bracket", (-3.9, 1.95, -5.2), (0.25, 0.5, 0.12), "iron"),
        thing("torch", "Torch", (-3.55, 2.35, -5.2), [
            {"id": "light", "type": "light", "color": [1.0, 0.48, 0.14], "intensity": 7.0,
             "kind": {"type": "point", "range": 6.0}, "light_shafts": True},
        ]),
        thing("lamp", "Lamp", (-1.2, 3.8, -3.6), [
            {"id": "light", "type": "light", "color": [0.55, 0.75, 1.0], "intensity": 16.0,
             "kind": {"type": "spot", "range": 7.0, "inner_degrees": 16.0, "outer_degrees": 24.0,
                      "shadow": shadow}, "light_shafts": True},
        ], rotation=(-1.5708, 0.0, 0.0)),
    ]
    return {
        "format": "rot-scene", "format_version": 23,
        "scene": {
            "id": "light-shafts", "objects": objects,
            "materials": {"plaster": material("Plaster", [0.42, 0.4, 0.37], 0.95),
                          "boards": material("Boards", [0.3, 0.2, 0.13], 0.7),
                          "oak": material("Oak", [0.28, 0.17, 0.09], 0.75),
                          "iron": material("Iron", [0.08, 0.08, 0.09], 0.5)},
            "display": {"type": "surface_hdr", "exposure_stops": 0.0},
            "background": [0.5, 0.62, 0.75],
            "ambient": {"color": [0.75, 0.82, 1.0], "intensity": 0.12},
            "fog": {"mode": "exponential", "color": [0.03, 0.035, 0.045], "density": 0.05,
                    "sky_affect": 0.0,
                    "light_shafts": {"enabled": True, "strength": 1.5}},
            "gameplay_camera": "camera-camera",
        },
    }


def main():
    (HERE / "Assets/door.lua.rotmeta").write_text(json.dumps({"id": SCRIPT_ID}, indent=2) + "\n")
    (HERE / "light-shafts.scene.json").write_text(json.dumps(scene(), indent=2) + "\n")


if __name__ == "__main__":
    main()
