#!/usr/bin/env python3
"""Build the Generated LODs sample: one rock model whose import settings ask
for two lower-detail meshes, placed once near the camera and once far away.

Writes Assets/Rock.glb, Assets/Rock.glb.rotmeta and auto-lod.scene.json next
to this file. Standard library only. Run it again after changing the rock or
the scene:

    python3 examples/content/auto-lod/make_sample.py
"""
import hashlib
import json
import math
import struct
from pathlib import Path

HERE = Path(__file__).resolve().parent
MODEL_ID = "lod-rock"  # Assets/Rock.glb.rotmeta
LODS = [0.5, 0.25]
# Screen Heights that Use Model LODs and placement start from.
HEIGHTS = [0.3, 0.15, 0.07]
RINGS, SEGMENTS = 40, 64


def resource_id(domain, key):
    """The editor's ID for a model resource: SHA-256 of model/domain/key."""
    digest = hashlib.sha256(f"{MODEL_ID}/{domain}/{key}".encode()).hexdigest()
    return f"glb-{domain}-{digest}"


def radius(theta, phi):
    return 1.0 + 0.08 * math.sin(3 * theta) * math.cos(4 * phi) + 0.05 * math.sin(7 * phi + 2 * theta)


def rock():
    """A bumpy UV sphere with a UV seam and smooth normals."""
    positions, uvs = [], []

    def point(theta, phi):
        r = radius(theta, phi)
        return (r * math.sin(theta) * math.cos(phi), r * math.cos(theta), r * math.sin(theta) * math.sin(phi))

    positions.append((0.0, radius(0.0, 0.0), 0.0))
    uvs.append((0.5, 0.0))
    for ring in range(1, RINGS):
        theta = math.pi * ring / RINGS
        for column in range(SEGMENTS + 1):
            phi = 2 * math.pi * (column % SEGMENTS) / SEGMENTS
            positions.append(point(theta, phi))
            uvs.append((column / SEGMENTS, ring / RINGS))
    positions.append((0.0, -radius(math.pi, 0.0), 0.0))
    uvs.append((0.5, 1.0))
    # Round once to f32 so seam copies share exact position bits.
    positions = [tuple(struct.unpack("<3f", struct.pack("<3f", *p))) for p in positions]
    top, bottom = 0, len(positions) - 1

    def at(ring, column):
        return 1 + ring * (SEGMENTS + 1) + column

    indices = []
    for column in range(SEGMENTS):
        indices += [top, at(0, column + 1), at(0, column)]
        for ring in range(RINGS - 2):
            a, b = at(ring, column), at(ring, column + 1)
            c, d = at(ring + 1, column), at(ring + 1, column + 1)
            indices += [a, b, d, a, d, c]
        indices += [bottom, at(RINGS - 2, column), at(RINGS - 2, column + 1)]
    # Smooth normals: face normals summed per position, so the seam is smooth.
    sums = {}
    for i in range(0, len(indices), 3):
        p = [positions[j] for j in indices[i:i + 3]]
        u = [p[1][k] - p[0][k] for k in range(3)]
        v = [p[2][k] - p[0][k] for k in range(3)]
        n = (u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0])
        for j in indices[i:i + 3]:
            s = sums.setdefault(positions[j], [0.0, 0.0, 0.0])
            for k in range(3):
                s[k] += n[k]
    normals = []
    for p in positions:
        s = sums[p]
        length = math.sqrt(sum(c * c for c in s))
        normals.append(tuple(c / length for c in s))
    return positions, normals, uvs, indices


def glb(positions, normals, uvs, indices):
    floats = lambda values: b"".join(struct.pack("<f", v) for row in values for v in row)
    chunks = [floats(positions), floats(normals), floats(uvs), b"".join(struct.pack("<I", i) for i in indices)]
    views, binary = [], b""
    for chunk in chunks:
        views.append({"buffer": 0, "byteOffset": len(binary), "byteLength": len(chunk)})
        binary += chunk
    count = len(positions)
    lo = [min(p[k] for p in positions) for k in range(3)]
    hi = [max(p[k] for p in positions) for k in range(3)]
    document = {
        "asset": {"version": "2.0", "generator": "make_sample.py"},
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "Rock", "mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2}, "indices": 3, "material": 0}]}],
        "materials": [{"name": "Stone", "pbrMetallicRoughness": {"baseColorFactor": [0.52, 0.5, 0.46, 1.0], "metallicFactor": 0.0, "roughnessFactor": 0.85}}],
        "buffers": [{"byteLength": len(binary)}],
        "bufferViews": views,
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": count, "type": "VEC3", "min": lo, "max": hi},
            {"bufferView": 1, "componentType": 5126, "count": count, "type": "VEC3"},
            {"bufferView": 2, "componentType": 5126, "count": count, "type": "VEC2"},
            {"bufferView": 3, "componentType": 5125, "count": len(indices), "type": "SCALAR"},
        ],
    }
    text = json.dumps(document, separators=(",", ":")).encode()
    text += b" " * (-len(text) % 4)
    binary += b"\0" * (-len(binary) % 4)
    total = 12 + 8 + len(text) + 8 + len(binary)
    return (
        struct.pack("<4sII", b"glTF", 2, total)
        + struct.pack("<I4s", len(text), b"JSON") + text
        + struct.pack("<I4s", len(binary), b"BIN\0") + binary
    )


def transform(translation, rotation=(0.0, 0.0, 0.0), scale=(1.0, 1.0, 1.0)):
    return {"translation": list(translation), "rotation": list(rotation), "scale": list(scale)}


def rock_object(key, name, translation):
    lod_ids = [resource_id("mesh", f"Rock\x1flod{level}") for level in range(1, len(LODS) + 1)]
    return {
        "id": key,
        "name": name,
        "enabled": True,
        "parent": None,
        "transform": transform(translation, (0.0, 0.6, 0.0)),
        "components": [{
            "id": f"{key}-mesh",
            "enabled": True,
            "type": "mesh_renderer",
            "geometry": {"type": "imported", "asset": resource_id("mesh", "Rock")},
            "tint": [1.0, 1.0, 1.0, 1.0],
            "lod_levels": [
                {"screen_height": height, "geometry": {"type": "imported", "asset": lod}}
                for lod, height in zip(lod_ids, HEIGHTS)
            ],
            "cross_fade": True,
        }],
    }


def scene():
    objects = [
        {
            "id": "camera", "name": "Camera", "enabled": True, "parent": None,
            "transform": transform((0.0, 1.0, 6.0), (-0.08, 0.0, 0.0)),
            "components": [{"id": "camera-camera", "enabled": True, "type": "camera",
                            "view": {"type": "transform_perspective", "vertical_fov_degrees": 45.0}}],
        },
        {
            "id": "sun", "name": "Sun", "enabled": True, "parent": None,
            "transform": transform((0.0, 0.0, 0.0), (-0.9, -0.5, 0.0)),
            "components": [{"id": "sun-light", "enabled": True, "type": "light",
                            "color": [1.0, 0.97, 0.9], "intensity": 1.0, "kind": {"type": "directional"}}],
        },
        {
            "id": "ground", "name": "Ground", "enabled": True, "parent": None,
            "transform": transform((0.0, -1.1, -30.0), scale=(40.0, 0.2, 80.0)),
            "components": [{"id": "ground-mesh", "enabled": True, "type": "mesh_renderer",
                            "geometry": {"type": "cube"}, "tint": [0.36, 0.4, 0.33, 1.0]}],
        },
        rock_object("near-rock", "Near Rock", (-1.2, 0.0, 0.0)),
        rock_object("far-rock", "Far Rock", (4.0, 0.0, -60.0)),
    ]
    return {
        "format": "rot-scene",
        "format_version": 23,
        "scene": {
            "id": "auto-lod",
            "objects": objects,
            "background": [0.06, 0.08, 0.1],
            "ambient": {"color": [1.0, 1.0, 1.0], "intensity": 0.15},
            "gameplay_camera": "camera-camera",
        },
    }


def main():
    assets = HERE / "Assets"
    assets.mkdir(exist_ok=True)
    (assets / "Rock.glb").write_bytes(glb(*rock()))
    (assets / "Rock.glb.rotmeta").write_text(json.dumps({"id": MODEL_ID, "lods": LODS}, indent=2) + "\n")
    (HERE / "auto-lod.scene.json").write_text(json.dumps(scene(), indent=2) + "\n")


if __name__ == "__main__":
    main()
