#!/usr/bin/env python3
"""Build the drawbridge sample: a bridge that comes down and a wall that falls.

Writes drawbridge.scene.json and the .rotmeta files of its two scripts.
Standard library only. Run it again after changing the scene here:

    python3 examples/content/drawbridge/make_drawbridge.py
"""
import json
from pathlib import Path

HERE = Path(__file__).resolve().parent
SCRIPTS = {"castle": "drawbridge-castle-lua", "walker": "drawbridge-walker-lua"}


def thing(key, name, translation, components, rotation=(0.0, 0.0, 0.0), scale=(1.0, 1.0, 1.0), parent=None):
    return {
        "id": key, "name": name, "enabled": True, "parent": parent,
        "transform": {"translation": list(translation), "rotation": list(rotation), "scale": list(scale)},
        "components": [{"id": f"{key}-{part.pop('id')}", "enabled": True, **part} for part in components],
    }


def mesh(tint, primitive=None):
    geometry = {"type": "primitive", "shape": primitive} if primitive else {"type": "cube"}
    return {"id": "mesh", "type": "mesh_renderer", "geometry": geometry, "tint": [*tint, 1.0]}


def block(key, name, translation, scale, tint, parent=None):
    """A box to walk on or round: no Rigid Body, so it is ground or a wall."""
    return thing(key, name, translation, [
        mesh(tint),
        {"id": "collider", "type": "collider", "role": "blocker", "offset": [0.0, 0.0, 0.0],
         "shape": {"type": "box", "half_extents": [0.5, 0.5, 0.5]}},
    ], scale=scale, parent=parent)


def script(key, name):
    return {"id": name, "type": "script", "source_kind": "asset",
            "binding": {"object_id": key, "source_id": SCRIPTS[name], "enabled": True, "properties": {}}}


def marker(key, name, x, tint):
    return thing(key, name, (x, 0.02, 0.0), [mesh(tint)], scale=(0.8, 0.04, 0.8))


def scene():
    stone, wood, brick = (0.45, 0.48, 0.42), (0.5, 0.34, 0.2), (0.6, 0.35, 0.3)
    objects = [
        thing("camera", "Camera", (1.0, 15.0, 19.0), [
            {"id": "camera", "type": "camera",
             "view": {"type": "transform_perspective", "vertical_fov_degrees": 50.0}},
        ], rotation=(-0.67, 0.0, 0.0)),
        thing("sun", "Sun", (0.0, 8.0, 0.0), [
            {"id": "light", "type": "light", "color": [1.0, 0.96, 0.88], "intensity": 1.6,
             "kind": {"type": "directional", "shadow": {
                 "enabled": True, "quality": "standard", "depth_bias_texels": 1.5, "normal_bias_texels": 2.0}}},
        ], rotation=(-0.9, 0.5, 0.0)),
        block("west", "West Bank", (-8.0, -0.5, 0.0), (10.0, 1.0, 6.0), stone),
        block("east", "East Bank", (9.5, -0.5, 0.0), (13.0, 1.0, 6.0), stone),
        # Turning a hinge about Z turns what hangs on it.
        thing("bridge", "Bridge Hinge", (-3.0, 0.0, 0.0), [], rotation=(0.0, 0.0, 1.3)),
        block("deck", "Bridge Deck", (3.0, -0.1, 0.0), (6.0, 0.2, 2.4), wood, parent="bridge"),
        thing("wall", "Wall Hinge", (8.0, 0.0, 0.0), []),
        block("bricks", "Wall", (-0.125, 1.5, 0.0), (0.25, 3.0, 6.0), brick, parent="wall"),
        marker("home", "Home", -10.0, (0.25, 0.75, 0.35)),
        marker("gate", "Gate", 5.5, (0.85, 0.75, 0.25)),
        marker("court", "Court", 13.5, (0.25, 0.5, 0.85)),
        thing("castle", "Castle", (0.0, 0.0, 0.0), [script("castle", "castle")]),
        thing("walker", "Walker", (-10.0, 0.6, 0.0), [
            mesh((0.9, 0.5, 0.15), "capsule"),
            {"id": "nav", "type": "nav_agent"},
            script("walker", "walker"),
        ], scale=(0.6, 0.6, 0.6)),
        thing("hud", "HUD", (0.0, 0.0, 0.0), [
            {"id": "canvas", "type": "ui_canvas", "sort_order": 0, "reference_height": 1080.0},
        ]),
        thing("line", "Line", (0.0, 0.0, 0.0), [
            {"id": "rect", "type": "ui_rect", "anchor_min": [0.0, 1.0], "anchor_max": [0.0, 1.0],
             "offset_min": [40.0, -100.0], "offset_max": [1240.0, -40.0]},
            {"id": "text", "type": "ui_text", "text": "", "font_size": 32.0,
             "color": [1.0, 1.0, 1.0, 1.0], "align_x": "left", "align_y": "center", "wrap": False},
        ], parent="hud"),
    ]
    return {
        "format": "rot-scene", "format_version": 23,
        "scene": {
            "id": "drawbridge", "objects": objects,
            "display": {"type": "surface_hdr", "exposure_stops": 0.0},
            "background": [0.4, 0.6, 0.8],
            "sky": {"zenith": [0.12, 0.3, 0.68], "horizon": [0.62, 0.74, 0.85],
                    "ground": [0.2, 0.2, 0.18], "intensity": 0.9, "show_backdrop": True},
            "gameplay_camera": "camera-camera",
        },
    }


def main():
    for name, key in SCRIPTS.items():
        (HERE / f"Assets/{name}.lua.rotmeta").write_text(json.dumps({"id": key}, indent=2) + "\n")
    (HERE / "drawbridge.scene.json").write_text(json.dumps(scene(), indent=2) + "\n")


if __name__ == "__main__":
    main()
