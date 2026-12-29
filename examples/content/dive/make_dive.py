#!/usr/bin/env python3
"""Build the dive sample: a camera that goes under water and comes up.

Writes dive.scene.json and Assets/dive.lua.rotmeta. Standard library only. Run
it again after changing the scene here:

    python3 examples/content/dive/make_dive.py
"""
import json
import math
from pathlib import Path

HERE = Path(__file__).resolve().parent
SCRIPT_ID = "dive-camera-lua"


def thing(key, name, translation, components, rotation=(0.0, 0.0, 0.0), scale=(1.0, 1.0, 1.0), parent=None):
    return {
        "id": key, "name": name, "enabled": True, "parent": parent,
        "transform": {"translation": list(translation), "rotation": list(rotation), "scale": list(scale)},
        "components": [{"id": f"{key}-{part.pop('id')}", "enabled": True, **part} for part in components],
    }


def shape(key, name, translation, scale, material, primitive=None, rotation=(0.0, 0.0, 0.0)):
    geometry = {"type": "primitive", "shape": primitive} if primitive else {"type": "cube"}
    return thing(key, name, translation, [
        {"id": "mesh", "type": "mesh_renderer", "geometry": geometry,
         "tint": [1.0, 1.0, 1.0, 1.0], "material": material},
    ], rotation=rotation, scale=scale)


def material(name, tint, roughness):
    return {"name": name, "tint": tint, "filter": "linear", "address": "repeat",
            "response": {"type": "dielectric", "roughness": roughness}}


def scene():
    objects = [
        thing("camera", "Camera", (0.0, 1.4, 10.0), [
            {"id": "camera", "type": "camera",
             "view": {"type": "transform_perspective", "vertical_fov_degrees": 60.0}},
            {"id": "dive", "type": "script", "source_kind": "asset",
             "binding": {"object_id": "camera", "source_id": SCRIPT_ID, "enabled": True,
                         "properties": {}}},
        ]),
        thing("sun", "Sun", (0.0, 8.0, 0.0), [
            {"id": "light", "type": "light", "color": [1.0, 0.95, 0.85], "intensity": 2.5,
             "kind": {"type": "directional", "shadow": {
                 "enabled": True, "quality": "standard", "depth_bias_texels": 1.5, "normal_bias_texels": 2.0}}},
        ], rotation=(-0.9, 0.5, 0.0)),
        thing("lagoon", "Lagoon", (0.0, 0.0, 0.0), [
            {"id": "water", "type": "water", "size": [60.0, 60.0],
             "color": [0.05, 0.32, 0.36], "deep_color": [0.01, 0.1, 0.16],
             "clarity": 5.0, "shore_fade": 0.3, "opacity": 0.8, "smoothness": 0.9,
             "wave_height": 0.12, "wave_length": 3.0, "wave_speed": 0.9, "direction": 60.0,
             "foam": 0.15, "depth": 6.0, "underwater": True,
             "underwater_color": [0.02, 0.2, 0.26], "underwater_visibility": 16.0},
        ]),
        shape("sand", "Sand", (0.0, -5.5, 0.0), (60.0, 1.0, 60.0), "sand"),
        shape("pier-near", "Pier Post Near", (-2.2, -1.5, 3.5), (0.5, 7.0, 0.5), "wood"),
        shape("pier-middle", "Pier Post Middle", (-2.2, -1.5, -2.0), (0.5, 7.0, 0.5), "wood"),
        shape("pier-far", "Pier Post Far", (-2.2, -1.5, -7.5), (0.5, 7.0, 0.5), "wood"),
        shape("pier-deck", "Pier Deck", (-2.2, 1.1, -2.0), (1.6, 0.2, 13.0), "wood"),
        shape("rock-near", "Rock Near", (2.6, -4.4, 3.0), (2.4, 2.0, 2.0), "rock", "sphere"),
        shape("rock-tall", "Rock Tall", (4.6, -2.2, -4.0), (3.0, 7.0, 3.0), "rock", "sphere"),
        shape("rock-far", "Rock Far", (-1.0, -3.6, -16.0), (6.0, 5.0, 4.0), "rock", "sphere"),
        shape("chest", "Chest", (0.6, -4.7, 1.0), (0.9, 0.6, 0.6), "gold", rotation=(0.0, 0.5, 0.0)),
        thing("hud", "HUD", (0.0, 0.0, 0.0), [
            {"id": "canvas", "type": "ui_canvas", "sort_order": 0, "reference_height": 1080.0},
        ]),
        thing("place", "Place", (0.0, 0.0, 0.0), [
            {"id": "rect", "type": "ui_rect", "anchor_min": [0.0, 1.0], "anchor_max": [0.0, 1.0],
             "offset_min": [40.0, -100.0], "offset_max": [520.0, -40.0]},
            {"id": "text", "type": "ui_text", "text": "Above water", "font_size": 36.0,
             "color": [1.0, 1.0, 1.0, 1.0], "align_x": "left", "align_y": "center", "wrap": False},
        ], parent="hud"),
    ]
    return {
        "format": "rot-scene", "format_version": 23,
        "scene": {
            "id": "dive", "objects": objects,
            "materials": {"sand": material("Sand", [0.62, 0.54, 0.4], 0.95),
                          "wood": material("Wood", [0.32, 0.22, 0.14], 0.85),
                          "rock": material("Rock", [0.36, 0.37, 0.38], 0.9),
                          "gold": material("Gold", [0.8, 0.55, 0.15], 0.35)},
            "display": {"type": "surface_hdr", "exposure_stops": 0.0},
            "background": [0.4, 0.6, 0.8],
            "sky": {"zenith": [0.12, 0.3, 0.68], "horizon": [0.62, 0.74, 0.85],
                    "ground": [0.2, 0.2, 0.18], "intensity": 0.9, "show_backdrop": True},
            "gameplay_camera": "camera-camera",
        },
    }


def main():
    (HERE / "Assets/dive.lua.rotmeta").write_text(json.dumps({"id": SCRIPT_ID}, indent=2) + "\n")
    (HERE / "dive.scene.json").write_text(json.dumps(scene(), indent=2) + "\n")


if __name__ == "__main__":
    main()
