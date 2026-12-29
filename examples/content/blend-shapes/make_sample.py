#!/usr/bin/env python3
"""Build the Blend Shapes sample: one cartoon face with the shapes Smile,
Blink and Surprise and a clip that plays them, placed twice.

Writes Assets/Face.glb, its sidecar and blend-shapes.scene.json next to this
file. Assets/Face.lua is written by hand. Standard library only; the face is
made here and has no other source. Run it again after changing the face or
the scene:

    python3 examples/content/blend-shapes/make_sample.py
"""
import hashlib
import json
import math
import struct
from pathlib import Path

HERE = Path(__file__).resolve().parent
MODEL_ID = "blend-shapes-face"  # Assets/Face.glb.rotmeta
SCRIPT_ID = "blend-shapes-face-lua"  # Assets/Face.lua.rotmeta
CLIP = "Greeting"
SHAPES = ["Smile", "Blink", "Surprise"]
REST = "Rest"

HEAD = (0.42, 0.52, 0.42)
SKIN = (0.80, 0.48, 0.32)
LID = (0.62, 0.33, 0.21)
HAIR = (0.09, 0.05, 0.03)
WHITE = (0.90, 0.90, 0.88)
PUPIL = (0.02, 0.03, 0.05)
MOUTH = (0.35, 0.04, 0.05)


def resource_id(domain, key):
    """The editor's ID for a model resource: SHA-256 of model/domain/key."""
    digest = hashlib.sha256(f"{MODEL_ID}/{domain}/{key}".encode()).hexdigest()
    return f"glb-{domain}-{digest}"


class Face:
    """Vertices in every shape, their colours and the triangles between them."""

    def __init__(self):
        self.poses = {name: [] for name in [REST, *SHAPES]}
        self.colors = []
        self.indices = []

    def part(self, points, triangles, color, outward):
        """Add a part. `points` gives each vertex for a shape's name; each
        triangle is turned to face `outward` of its centre at rest."""
        start = len(self.colors)
        for name, pose in self.poses.items():
            pose += points(name)
        rest = self.poses[REST]
        self.colors += [color] * (len(rest) - start)
        for a, b, c in triangles:
            a, b, c = (start + i for i in (a, b, c))
            p = [rest[i] for i in (a, b, c)]
            normal = cross(sub(p[1], p[0]), sub(p[2], p[0]))
            if dot(normal, normal) < 1e-16:
                continue  # The middle of a disc, where a row is one point.
            centre = [sum(q[k] for q in p) / 3 for k in range(3)]
            if dot(normal, outward(centre)) < 0:
                b, c = c, b
            self.indices += [a, b, c]


def sub(a, b):
    return [a[k] - b[k] for k in range(3)]


def dot(a, b):
    return sum(a[k] * b[k] for k in range(3))


def cross(a, b):
    return (a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0])


def smooth_normals(positions, indices):
    sums = [[0.0, 0.0, 0.0] for _ in positions]
    for i in range(0, len(indices), 3):
        corners = indices[i:i + 3]
        p = [positions[j] for j in corners]
        n = cross(sub(p[1], p[0]), sub(p[2], p[0]))
        for j in corners:
            for k in range(3):
                sums[j][k] += n[k]
    # A point no triangle uses faces the front.
    return [tuple(c / math.sqrt(dot(s, s)) for c in s) if dot(s, s) else (0.0, 0.0, 1.0) for s in sums]


def ellipsoid(centre, radii, rings, segments):
    """Points and triangles of an ellipsoid; its poles are one vertex each."""
    points = [(centre[0], centre[1] + radii[1], centre[2])]
    for ring in range(1, rings):
        theta = math.pi * ring / rings
        for column in range(segments):
            phi = 2 * math.pi * column / segments
            points.append((
                centre[0] + radii[0] * math.sin(theta) * math.sin(phi),
                centre[1] + radii[1] * math.cos(theta),
                centre[2] + radii[2] * math.sin(theta) * math.cos(phi),
            ))
    points.append((centre[0], centre[1] - radii[1], centre[2]))
    at = lambda ring, column: 1 + ring * segments + column % segments
    triangles = []
    for column in range(segments):
        triangles.append((0, at(0, column), at(0, column + 1)))
        for ring in range(rings - 2):
            a, b = at(ring, column), at(ring, column + 1)
            c, d = at(ring + 1, column), at(ring + 1, column + 1)
            triangles += [(a, b, d), (a, d, c)]
        triangles.append((len(points) - 1, at(rings - 2, column), at(rings - 2, column + 1)))
    return points, triangles


def on_head(x, y, height):
    """The point over (x, y) on the front of the head, `height` above it."""
    inside = 1 - (x / HEAD[0]) ** 2 - (y / HEAD[1]) ** 2
    return (x, y, HEAD[2] * math.sqrt(max(inside, 0.0)) + height)


def grid(columns, rows):
    at = lambda row, column: row * (columns + 1) + column
    triangles = []
    for row in range(rows):
        for column in range(columns):
            a, b = at(row, column), at(row, column + 1)
            c, d = at(row + 1, column), at(row + 1, column + 1)
            triangles += [(a, b, d), (a, d, c)]
    return triangles


def patch(face, columns, rows, place, color):
    """A sheet laid over the head; `place` gives x, y and height for a shape
    and u from -1 to 1 and v from 0 to 1."""
    def points(shape):
        return [on_head(*place(shape, 2 * column / columns - 1, row / rows))
                for row in range(rows + 1) for column in range(columns + 1)]
    face.part(points, grid(columns, rows), color, lambda _: (0, 0, 1))


def solid(face, centre, radii, rings, segments, color, move=None):
    points, triangles = ellipsoid(centre, radii, rings, segments)
    face.part(
        lambda shape: [move(shape, p) if move else p for p in points],
        triangles, color, lambda p: sub(p, centre),
    )


def cheeks(shape, p):
    """A smile lifts the cheeks and pushes them out."""
    if shape != "Smile" or p[2] <= 0:
        return p
    push = sum(math.exp(-((p[0] - side * 0.21) ** 2 + (p[1] + 0.1) ** 2) / 0.012) for side in (-1, 1))
    return (p[0] * (1 + 0.05 * push), p[1] + 0.03 * push, p[2] + 0.035 * push)


def eye(face, side):
    x, y = side * 0.15, 0.09

    def disc(width, height, base, dome):
        def place(_, u, v):
            # v runs from the middle out, u once around.
            angle = math.pi * u
            return (x + width * v * math.sin(angle), y + height * v * math.cos(angle),
                    base + dome * math.sqrt(1 - v * v))
        return place

    patch(face, 24, 6, disc(0.075, 0.095, 0.004, 0.016), WHITE)
    patch(face, 16, 3, disc(0.034, 0.044, 0.021, 0.006), PUPIL)

    def lid(shape, u, v):
        # A strip folded over the eye; a blink pulls it down to the bottom.
        drop = 2.0 if shape == "Blink" else 0.24
        across = 1 - drop * v
        return (x + 0.084 * u * math.sqrt(max(1 - across * across, 0.0) * 0.94 + 0.06),
                y + 0.104 * across, 0.042 + 0.008 * (1 - u * u))

    patch(face, 12, 10, lid, LID)

    def brow(shape, u, v):
        lift = {"Surprise": 0.065, "Smile": 0.012}.get(shape, 0.0)
        return (side * (0.155 + 0.085 * u), 0.232 + lift - 0.028 * u * u + 0.026 * (v - 0.5), 0.02)

    patch(face, 12, 2, brow, HAIR)


def mouth(shape, u, v):
    width, bend, open_, drop = {
        "Smile": (0.19, 0.075, 0.030, -0.035),
        "Surprise": (0.075, 0.0, 0.075, -0.03),
    }.get(shape, (0.125, 0.0, 0.011, 0.0))
    gape = open_ * math.sqrt(max(1 - u * u, 0.0)) + 0.002
    return (width * u, -0.215 + drop + bend * u * u + gape * (2 * v - 1), 0.012)


def hair(face):
    columns, rows = 36, 10

    def points(_):
        found = []
        for row in range(rows + 1):
            for column in range(columns):
                phi = 2 * math.pi * column / columns
                # Down to the forehead in front and to the neck behind.
                theta = math.radians(72 - 28 * math.cos(phi)) * row / rows
                found.append((
                    HEAD[0] * 1.05 * math.sin(theta) * math.sin(phi),
                    HEAD[1] * 1.05 * math.cos(theta),
                    HEAD[2] * 1.05 * math.sin(theta) * math.cos(phi),
                ))
        return found

    at = lambda row, column: row * columns + column % columns
    triangles = []
    for row in range(rows):
        for column in range(columns):
            a, b = at(row, column), at(row, column + 1)
            c, d = at(row + 1, column), at(row + 1, column + 1)
            triangles += [(a, b, d), (a, d, c)] if row else [(a, d, c)]
    face.part(points, triangles, HAIR, lambda p: p)


def build():
    face = Face()
    solid(face, (0.0, 0.0, 0.0), HEAD, 32, 48, SKIN, cheeks)
    solid(face, (0.0, -0.03, 0.42), (0.045, 0.06, 0.055), 10, 16, SKIN)
    solid(face, (0.0, -0.58, -0.04), (0.16, 0.22, 0.16), 10, 20, SKIN)
    for side in (-1, 1):
        solid(face, (side * 0.415, 0.02, 0.0), (0.05, 0.1, 0.07), 10, 16, SKIN)
        eye(face, side)
    patch(face, 20, 4, mouth, MOUTH)
    hair(face)
    return face


def turn(x, y):
    """The quaternion of a turn about X, then about Y."""
    sx, cx, sy, cy = math.sin(x / 2), math.cos(x / 2), math.sin(y / 2), math.cos(y / 2)
    return (sx * cy, cx * sy, -sx * sy, cx * cy)


# Seconds, then the weights of Smile, Blink and Surprise.
WEIGHTS = [
    (0.0, (0, 0, 0)), (0.4, (0, 0, 0)), (0.5, (0, 1, 0)), (0.65, (0, 0, 0)),
    (1.2, (1, 0, 0)), (2.0, (1, 0, 0)), (2.1, (0.9, 1, 0)), (2.25, (0.8, 0, 0)),
    (2.7, (0, 0, 0)), (3.0, (0, 0, 1)), (3.5, (0, 0, 1)), (4.0, (0, 0, 0)),
]
# Seconds, then the turn of the head about X and Y.
TURNS = [(0.0, (0, 0)), (1.2, (0.08, 0.25)), (2.0, (0.08, 0.25)), (3.0, (-0.1, -0.1)), (4.0, (0, 0))]


def glb(face):
    floats = lambda rows: b"".join(struct.pack("<f", v) for row in rows for v in row)
    views, accessors, binary = [], [], b""

    def accessor(rows, kind, bounds=False):
        nonlocal binary
        data = b"".join(struct.pack("<I", i) for i in rows) if kind == "INDEX" else floats(rows)
        views.append({"buffer": 0, "byteOffset": len(binary), "byteLength": len(data)})
        binary += data
        entry = {"bufferView": len(views) - 1, "componentType": 5125 if kind == "INDEX" else 5126,
                 "count": len(rows), "type": "SCALAR" if kind == "INDEX" else kind}
        if bounds:
            # The bounds of the 32-bit numbers as stored.
            stored = [struct.unpack(f"<{len(r)}f", floats([r])) for r in rows]
            entry["min"] = [min(r[k] for r in stored) for k in range(len(rows[0]))]
            entry["max"] = [max(r[k] for r in stored) for k in range(len(rows[0]))]
        accessors.append(entry)
        return len(accessors) - 1

    rest = face.poses[REST]
    normals = smooth_normals(rest, face.indices)
    attributes = {
        "POSITION": accessor(rest, "VEC3", True),
        "NORMAL": accessor(normals, "VEC3"),
        "COLOR_0": accessor(face.colors, "VEC3"),
    }
    targets = []
    for name in SHAPES:
        pose = face.poses[name]
        posed = smooth_normals(pose, face.indices)
        targets.append({
            "POSITION": accessor([sub(a, b) for a, b in zip(pose, rest)], "VEC3", True),
            "NORMAL": accessor([sub(a, b) for a, b in zip(posed, normals)], "VEC3"),
        })
    indices = accessor(face.indices, "INDEX")
    samplers = [
        {"input": accessor([(t,) for t, _ in WEIGHTS], "SCALAR", True),
         "output": accessor([(float(w),) for _, row in WEIGHTS for w in row], "SCALAR"),
         "interpolation": "LINEAR"},
        {"input": accessor([(t,) for t, _ in TURNS], "SCALAR", True),
         "output": accessor([turn(*angles) for _, angles in TURNS], "VEC4"),
         "interpolation": "LINEAR"},
    ]
    document = {
        "asset": {"version": "2.0", "generator": "make_sample.py"},
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "Face", "mesh": 0}],
        "meshes": [{
            "name": "Face",
            "primitives": [{"attributes": attributes, "indices": indices, "material": 0, "targets": targets}],
            "weights": [0.0] * len(SHAPES),
            "extras": {"targetNames": SHAPES},
        }],
        "materials": [{"name": "Face", "pbrMetallicRoughness": {"metallicFactor": 0.0, "roughnessFactor": 0.6}}],
        "animations": [{"name": CLIP, "samplers": samplers, "channels": [
            {"sampler": 0, "target": {"node": 0, "path": "weights"}},
            {"sampler": 1, "target": {"node": 0, "path": "rotation"}},
        ]}],
        "buffers": [{"byteLength": len(binary)}],
        "bufferViews": views,
        "accessors": accessors,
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


def node(key, name, parent, translation, components):
    return {"id": key, "name": name, "enabled": True, "parent": parent,
            "transform": transform(translation), "components": components}


def face_mesh(key):
    return {
        "id": f"{key}-mesh", "enabled": True, "type": "mesh_renderer",
        "geometry": {"type": "imported", "asset": resource_id("mesh", "Face")},
        "tint": [1.0, 1.0, 1.0, 1.0],
    }


def scene():
    sun = node("sun", "Sun", None, (0.0, 0.0, 0.0), [
        {"id": "sun-light", "enabled": True, "type": "light", "color": [1.0, 0.97, 0.9],
         "intensity": 1.0, "kind": {"type": "directional"}}])
    sun["transform"] = transform((0.0, 0.0, 0.0), (-0.6, 0.5, 0.0))
    objects = [
        node("camera", "Camera", None, (0.0, 0.0, 3.4), [
            {"id": "camera-camera", "enabled": True, "type": "camera",
             "view": {"type": "transform_perspective", "vertical_fov_degrees": 35.0}}]),
        sun,
        node("clip-face", "Clip Face", None, (-0.7, 0.0, 0.0), [
            {"id": "clip-face-animator", "enabled": True, "type": "animator",
             "binding": {"clip": resource_id("clip", CLIP), "looping": True,
                         "targets": {"Face": "clip-face-node"}}}]),
        node("clip-face-node", "Face", "clip-face", (0.0, 0.0, 0.0), [face_mesh("clip-face")]),
        node("script-face", "Script Face", None, (0.7, 0.0, 0.0), [
            face_mesh("script-face"),
            {"id": "script-face-script", "enabled": True, "type": "script",
             "binding": {"object_id": "script-face", "source_id": SCRIPT_ID,
                         "enabled": True, "properties": {}},
             "source_kind": "asset"}]),
    ]
    return {
        "format": "rot-scene",
        "format_version": 23,
        "scene": {
            "id": "blend-shapes",
            "objects": objects,
            "background": [0.16, 0.2, 0.26],
            "ambient": {"color": [1.0, 1.0, 1.0], "intensity": 0.35},
            "gameplay_camera": "camera-camera",
        },
    }


def main():
    assets = HERE / "Assets"
    assets.mkdir(exist_ok=True)
    face = build()
    (assets / "Face.glb").write_bytes(glb(face))
    (assets / "Face.glb.rotmeta").write_text(json.dumps({"id": MODEL_ID}, indent=2) + "\n")
    (assets / "Face.lua.rotmeta").write_text(json.dumps({"id": SCRIPT_ID}, indent=2) + "\n")
    (HERE / "blend-shapes.scene.json").write_text(json.dumps(scene(), indent=2) + "\n")
    print(f"{len(face.colors)} vertices, {len(face.indices) // 3} triangles")


if __name__ == "__main__":
    main()
