#!/usr/bin/env python3
"""Build the quarry sample: a blast that throws lit rocks, and two lens flares.

Writes Assets/chunk.glb, Assets/flare-star.png, their .rotmeta files,
Assets/swing.lua.rotmeta and quarry.scene.json. Standard library only. Run it
again after changing the rock, the star or the scene:

    python3 examples/content/particle-collision/make_quarry.py
"""
import hashlib
import json
import math
import struct

from make_textures import ASSETS, png

MODEL_ID = "quarry-chunk"
STAR_ID = "quarry-flare-star"
LAMP_SCRIPT_ID = "quarry-swing-lua"


def resource_id(domain, key):
    """The editor's ID for a model resource: SHA-256 of model/domain/key."""
    digest = hashlib.sha256(f"{MODEL_ID}/{domain}/{key}".encode()).hexdigest()
    return f"glb-{domain}-{digest}"


def chunk():
    """A broken rock about 1 unit wide: an icosphere pushed in and out, with
    flat faces. Returns positions and normals, three to a triangle."""
    gold = (1 + math.sqrt(5)) / 2
    corners = [(-1, gold, 0), (1, gold, 0), (-1, -gold, 0), (1, -gold, 0),
               (0, -1, gold), (0, 1, gold), (0, -1, -gold), (0, 1, -gold),
               (gold, 0, -1), (gold, 0, 1), (-gold, 0, -1), (-gold, 0, 1)]
    faces = [(0, 11, 5), (0, 5, 1), (0, 1, 7), (0, 7, 10), (0, 10, 11),
             (1, 5, 9), (5, 11, 4), (11, 10, 2), (10, 7, 6), (7, 1, 8),
             (3, 9, 4), (3, 4, 2), (3, 2, 6), (3, 6, 8), (3, 8, 9),
             (4, 9, 5), (2, 4, 11), (6, 2, 10), (8, 6, 7), (9, 8, 1)]

    def unit(p):
        length = math.sqrt(sum(c * c for c in p))
        return tuple(c / length for c in p)

    def push(p):
        x, y, z = p
        reach = 0.42 + 0.07 * math.sin(5 * x + 2 * y) + 0.06 * math.cos(7 * z - 3 * x)
        return (x * reach * 1.1, y * reach * 0.8, z * reach)

    positions, normals = [], []
    for face in faces:
        a, b, c = (unit(corners[i]) for i in face)
        ab, bc, ca = (unit([(p + q) / 2 for p, q in zip(*pair)]) for pair in ((a, b), (b, c), (c, a)))
        for triangle in ((a, ab, ca), (ab, b, bc), (ca, bc, c), (ab, bc, ca)):
            p = [push(corner) for corner in triangle]
            u = [p[1][k] - p[0][k] for k in range(3)]
            v = [p[2][k] - p[0][k] for k in range(3)]
            normal = unit((u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]))
            positions += p
            normals += [normal] * 3
    return positions, normals


def glb(positions, normals):
    chunks = [b"".join(struct.pack("<3f", *row) for row in rows) for rows in (positions, normals)]
    count = len(positions)
    document = {
        "asset": {"version": "2.0", "generator": "make_quarry.py"},
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "Chunk", "mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "NORMAL": 1}}]}],
        "buffers": [{"byteLength": 24 * count}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 12 * count},
            {"buffer": 0, "byteOffset": 12 * count, "byteLength": 12 * count},
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": count, "type": "VEC3",
             "min": [min(p[k] for p in positions) for k in range(3)],
             "max": [max(p[k] for p in positions) for k in range(3)]},
            {"bufferView": 1, "componentType": 5126, "count": count, "type": "VEC3"},
        ],
    }
    text = json.dumps(document, separators=(",", ":")).encode()
    text += b" " * (-len(text) % 4)
    binary = b"".join(chunks)
    total = 12 + 8 + len(text) + 8 + len(binary)
    return (
        struct.pack("<4sII", b"glTF", 2, total)
        + struct.pack("<I4s", len(text), b"JSON") + text
        + struct.pack("<I4s", len(binary), b"BIN\0") + binary
    )


def star(x, y):
    """Six thin rays from a bright middle, on black: a flare adds its light."""
    u, v = (x + 0.5) / 128 - 1.0, (y + 0.5) / 128 - 1.0
    distance = math.hypot(u, v)
    angle = math.atan2(v, u)
    ray = abs(math.cos(3 * angle)) ** 30 * max(0.0, 1.0 - distance) ** 1.5
    glow = max(0.0, 1.0 - 3.0 * distance) ** 2
    light = min(1.0, ray + glow)
    return (light, light, light, 1.0)


def thing(key, name, translation, components, rotation=(0.0, 0.0, 0.0), scale=(1.0, 1.0, 1.0)):
    return {
        "id": key, "name": name, "enabled": True, "parent": None,
        "transform": {"translation": list(translation), "rotation": list(rotation), "scale": list(scale)},
        "components": [{"id": f"{key}-{part.pop('id')}", "enabled": True, **part} for part in components],
    }


def block(key, name, translation, scale, material):
    return thing(key, name, translation, [
        {"id": "mesh", "type": "mesh_renderer", "geometry": {"type": "cube"},
         "tint": [1.0, 1.0, 1.0, 1.0], "material": material},
        {"id": "collider", "type": "collider", "role": "blocker", "offset": [0.0, 0.0, 0.0],
         "shape": {"type": "box", "half_extents": [0.5, 0.5, 0.5]}},
    ], scale=scale)


def stone(name, tint, roughness):
    return {"name": name, "tint": tint, "filter": "linear", "address": "repeat",
            "response": {"type": "dielectric", "roughness": roughness}}


def element(shape, position, size, color, brightness, softness, **more):
    return {"shape": shape, "position": position, "size": size, "color": color,
            "brightness": brightness, "softness": softness, **more}


def scene():
    up = (-math.pi / 2, 0.0, 0.0)  # A cone opens along -Z; turn it to +Y.
    objects = [
        thing("camera", "Camera", (0.0, 2.4, 11.0), [
            {"id": "camera", "type": "camera",
             "view": {"type": "transform_perspective", "vertical_fov_degrees": 50.0}},
        ], rotation=(0.06, 0.0, 0.0)),
        thing("sun", "Sun", (0.0, 6.0, 0.0), [
            {"id": "light", "type": "light", "color": [1.0, 0.93, 0.8], "intensity": 2.5,
             "kind": {"type": "directional", "shadow": {
                 "enabled": True, "quality": "standard", "depth_bias_texels": 1.5, "normal_bias_texels": 2.0}}},
            {"id": "flare", "type": "lens_flare"},
        ], rotation=(-0.36, math.pi - 0.42, 0.0)),
        block("ground", "Ground", (0.0, -0.5, 0.0), (40.0, 1.0, 40.0), "sand"),
        block("wall", "Wall", (3.2, 1.5, 1.0), (1.6, 3.0, 0.5), "stone"),
        thing("blast", "Blast", (-1.2, 0.3, 0.0), [
            {"id": "rocks", "type": "particle_system", "duration": 3.0, "max_particles": 300,
             "start_lifetime": [2.2, 2.9], "start_speed": [4.0, 9.0], "start_size": [0.12, 0.5],
             "gravity_modifier": 1.0, "simulation_space": "world", "emission_rate": 0.0,
             "bursts": [{"time": 0.1, "count": 70}],
             "shape": {"type": "cone", "angle_degrees": 35.0, "radius": 0.3},
             "size_curve": {"keys": [{"time": 0.0, "value": 1.0}, {"time": 0.85, "value": 1.0},
                                     {"time": 1.0, "value": 0.0}]},
             "spin": [180.0, 540.0],
             "collision": {"bounce": 0.35, "lifetime_loss": 0.0},
             "mesh": {"geometry": {"type": "imported", "asset": resource_id("mesh", "Chunk")},
                      "material": "stone"}},
        ], rotation=up),
        thing("dust", "Dust", (-1.2, 0.2, 0.0), [
            {"id": "dust", "type": "particle_system", "duration": 3.0, "max_particles": 120,
             "start_lifetime": [1.2, 2.2], "start_speed": [0.8, 2.2], "start_size": [0.6, 1.2],
             "start_color": [0.62, 0.55, 0.45, 0.35], "drag": 1.5, "simulation_space": "world",
             "emission_rate": 0.0, "bursts": [{"time": 0.1, "count": 30}],
             "shape": {"type": "cone", "angle_degrees": 60.0, "radius": 0.4},
             "size_over_lifetime": [0.6, 2.0],
             "color_over_lifetime": [{"time": 0.0, "color": [1.0, 1.0, 1.0, 1.0]},
                                     {"time": 1.0, "color": [1.0, 1.0, 1.0, 0.0]}]},
        ], rotation=up),
        thing("lamp", "Lamp", (3.2, 1.6, -0.6), [
            {"id": "light", "type": "light", "color": [0.55, 0.75, 1.0], "intensity": 4.0,
             "kind": {"type": "point", "range": 6.0}},
            {"id": "flare", "type": "lens_flare", "intensity": 1.0, "source_radius": 0.15,
             "elements": [
                 element("texture", 0.0, 0.4, [0.8, 0.9, 1.0], 0.9, 1.0, texture=STAR_ID, angle=15.0),
                 element("streak", 0.0, 0.8, [0.45, 0.65, 1.0], 0.35, 1.0),
                 element("ring", 1.6, 0.2, [0.6, 0.8, 1.0], 0.06, 0.4),
             ]},
            {"id": "swing", "type": "script", "source_kind": "asset",
             "binding": {"object_id": "lamp", "source_id": LAMP_SCRIPT_ID, "enabled": True,
                         "properties": {}}},
        ]),
    ]
    return {
        "format": "rot-scene", "format_version": 23,
        "scene": {
            "id": "particle-quarry", "objects": objects,
            "materials": {"stone": stone("Stone", [0.42, 0.39, 0.36], 0.9),
                          "sand": stone("Sand", [0.5, 0.42, 0.32], 0.95)},
            "display": {"type": "surface_hdr", "exposure_stops": 0.0},
            "background": [0.05, 0.06, 0.08],
            "sky": {"zenith": [0.1, 0.2, 0.42], "horizon": [0.5, 0.45, 0.4],
                    "ground": [0.14, 0.12, 0.1], "intensity": 0.6, "show_backdrop": True},
            "gameplay_camera": "camera-camera",
        },
    }


def main():
    meta = lambda name, value: (ASSETS / f"{name}.rotmeta").write_text(json.dumps(value, indent=2) + "\n")
    (ASSETS / "chunk.glb").write_bytes(glb(*chunk()))
    meta("chunk.glb", {"id": MODEL_ID})
    png(ASSETS / "flare-star.png", 256, 256, star)
    meta("flare-star.png", {"id": STAR_ID, "texture_role": "base_color_srgb"})
    meta("swing.lua", {"id": LAMP_SCRIPT_ID})
    target = ASSETS.parent / "quarry.scene.json"
    target.write_text(json.dumps(scene(), indent=2) + "\n")


if __name__ == "__main__":
    main()
