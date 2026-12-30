#!/usr/bin/env python3
"""Build the snow storm sample: a lamp among pines in heavy snow.

Writes storm.scene.json and Assets/storm.lua.rotmeta. Standard library only.
Run it again after changing the scene here:

    python3 examples/content/snow-storm/make_storm.py
"""
import json
import math
import random
from pathlib import Path

HERE = Path(__file__).resolve().parent
SCRIPT_ID = "snow-storm-lua"
# storm.lua emits 45,000 flakes a second and each lives this many seconds, so
# 360,000 are in the air once the storm is up.
LIFETIME = 8.0


def thing(key, name, translation, components, rotation=(0.0, 0.0, 0.0), scale=(1.0, 1.0, 1.0)):
    return {
        "id": key, "name": name, "enabled": True, "parent": None,
        "transform": {"translation": list(translation), "rotation": list(rotation), "scale": list(scale)},
        "components": [{"id": f"{key}-{part.pop('id')}", "enabled": True, **part} for part in components],
    }


def shape(key, name, translation, scale, material, primitive=None, rotation=(0.0, 0.0, 0.0)):
    geometry = {"type": "primitive", "shape": primitive} if primitive else {"type": "cube"}
    return thing(key, name, translation, [
        {"id": "mesh", "type": "mesh_renderer", "geometry": geometry,
         "tint": [1.0, 1.0, 1.0, 1.0], "material": material},
    ], rotation=rotation, scale=scale)


def material(name, tint, response):
    return {"name": name, "tint": tint, "filter": "linear", "address": "repeat", "response": response}


def matte(name, tint):
    return material(name, tint, {"type": "dielectric", "roughness": 0.9})


def pines():
    """Pines in a ring, none between the camera and the lamp."""
    place = random.Random(306)
    made = []
    while len(made) < 14 * 3:
        turn, out = place.uniform(0.0, math.tau), place.uniform(9.0, 24.0)
        x, z = out * math.cos(turn), out * math.sin(turn)
        if abs(x) < 4.0 and z > -4.0:
            continue
        tall, key = place.uniform(3.5, 7.0), len(made) // 3 + 1
        made += [
            shape(f"trunk-{key}", f"Trunk {key}", (x, 0.5, z), (0.35, 1.2, 0.35), "bark"),
            shape(f"pine-{key}", f"Pine {key}", (x, 1.0 + tall * 0.3, z),
                  (tall * 0.5, tall * 0.6, tall * 0.5), "needles", "sphere"),
            shape(f"top-{key}", f"Pine Top {key}", (x, 1.0 + tall * 0.7, z),
                  (tall * 0.3, tall * 0.5, tall * 0.3), "needles", "sphere"),
        ]
    return made


def scene():
    objects = [
        thing("camera", "Camera", (0.0, 1.9, 13.0), [
            {"id": "camera", "type": "camera",
             "view": {"type": "transform_perspective", "vertical_fov_degrees": 60.0}},
        ]),
        thing("moon", "Moon", (0.0, 10.0, 0.0), [
            {"id": "light", "type": "light", "color": [0.6, 0.72, 1.0], "intensity": 0.7,
             "kind": {"type": "directional", "shadow": {
                 "enabled": True, "quality": "standard", "depth_bias_texels": 1.5, "normal_bias_texels": 2.0}}},
        ], rotation=(-0.8, -0.6, 0.0)),
        shape("ground", "Ground", (0.0, -0.5, 0.0), (90.0, 1.0, 90.0), "snow"),
        shape("post", "Lamp Post", (1.6, 1.6, 3.0), (0.14, 3.2, 0.14), "bark"),
        shape("lantern", "Lantern", (1.6, 3.3, 3.0), (0.4, 0.4, 0.4), "glow", "sphere"),
        thing("lamp", "Lamp", (1.6, 3.3, 3.6), [
            {"id": "light", "type": "light", "color": [1.0, 0.72, 0.4], "intensity": 14.0,
             "kind": {"type": "point", "range": 14.0}},
        ]),
        thing("storm", "Snow Storm", (0.0, 11.0, 0.0), [
            {"id": "snow", "type": "particle_system", "simulate_on_gpu": True,
             "max_particles": 400_000, "emission_rate": 0.0,
             "start_lifetime": [LIFETIME, LIFETIME], "start_speed": [0.0, 0.6],
             "start_size": [0.025, 0.06], "start_color": [0.92, 0.95, 1.0, 0.85],
             "simulation_space": "world", "shape": {"type": "box", "size": [60.0, 24.0, 60.0]},
             "gravity_modifier": 0.12, "drag": 0.9, "wind": 0.35,
             "color_over_lifetime": [
                 {"time": 0.0, "color": [1.0, 1.0, 1.0, 0.0]}, {"time": 0.08, "color": [1.0, 1.0, 1.0, 1.0]},
                 {"time": 0.9, "color": [1.0, 1.0, 1.0, 1.0]}, {"time": 1.0, "color": [1.0, 1.0, 1.0, 0.0]}],
             "size_over_lifetime": [1.0, 1.0],
             "noise": {"strength": 0.7, "frequency": 0.25, "scroll_speed": 0.3}},
            {"id": "script", "type": "script", "source_kind": "asset",
             "binding": {"object_id": "storm", "source_id": SCRIPT_ID, "enabled": True,
                         "properties": {}}},
        ]),
        *pines(),
    ]
    return {
        "format": "rot-scene", "format_version": 23,
        "scene": {
            "id": "snow-storm", "objects": objects,
            "materials": {"snow": matte("Snow", [0.8, 0.85, 0.92]),
                          "bark": matte("Bark", [0.16, 0.11, 0.08]),
                          "needles": matte("Needles", [0.12, 0.2, 0.17]),
                          "glow": material("Lantern Glow", [1.0, 0.75, 0.45], {"type": "unlit"})},
            "display": {"type": "surface_hdr", "exposure_stops": 0.0},
            "background": [0.05, 0.07, 0.11],
            "ambient": {"color": [0.55, 0.65, 0.9], "intensity": 0.18},
            "fog": {"mode": "exponential", "color": [0.09, 0.12, 0.18], "density": 0.035},
            "wind": {"direction": 70.0, "strength": 0.8, "speed": 0.15},
            "gameplay_camera": "camera-camera",
        },
    }


def main():
    (HERE / "Assets/storm.lua.rotmeta").write_text(json.dumps({"id": SCRIPT_ID}, indent=2) + "\n")
    (HERE / "storm.scene.json").write_text(json.dumps(scene(), indent=2) + "\n")


if __name__ == "__main__":
    main()
