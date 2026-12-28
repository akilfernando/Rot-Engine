#!/usr/bin/env python3
"""Build the Root Motion sample: a jointed box figure whose Route clip carries
its own travel, and the scene that walks it into a wall. The figure also has
in-place clips for walking in four directions and a Breathe clip, which the
Directions scene blends on two parameters with an additive layer, and a
Climb clip that lifts it onto a ledge from an Animator layer.

Writes Assets/Walker.glb, Assets/steer.lua, Assets/climb.lua,
route.scene.json, directions.scene.json and climb.scene.json next to this
file. Standard library only. Run it again after changing the figure, the
route or the clips:

    python3 examples/content/root-motion/make_walker.py
"""
import hashlib
import json
import math
import struct
from pathlib import Path

HERE = Path(__file__).resolve().parent
MODEL_ID = "walker"  # Assets/Walker.glb.rotmeta
CLIP = "Route"

# The route, in the figure's own space: (seconds, x, z, yaw degrees).
# Walk 4.8 m ahead, turn left, walk 3.6 m, turn right, then walk 6 m on.
WALK_SPEED = 1.2
ROUTE = [
    (0.0, 0.0, 0.0, 0.0),
    (4.0, 0.0, 4.8, 0.0),
    (5.0, 0.0, 4.8, 90.0),
    (8.0, 3.6, 4.8, 90.0),
    (9.0, 3.6, 4.8, 0.0),
    (14.0, 3.6, 10.8, 0.0),
]
DURATION = ROUTE[-1][0]
STEPS_PER_SECOND = 8
STRIDE_SECONDS = 1.0  # two steps
HIP_HEIGHT = 0.95
THIGH, SHIN = 0.48, 0.47
# Half the angle a leg sweeps for one 0.6 m step at 1.2 m/s.
SWING = math.degrees(math.asin(WALK_SPEED * STRIDE_SECONDS / 2 / 2 / (THIGH + SHIN)))

# Where the figure starts in the scene, and the wall across its last leg.
START = (-1.8, 0.0, -5.0)
WALL_Z = 2.5


def route_at(t):
    for (t0, x0, z0, y0), (t1, x1, z1, y1) in zip(ROUTE, ROUTE[1:]):
        if t <= t1:
            f = (t - t0) / (t1 - t0)
            return x0 + (x1 - x0) * f, z0 + (z1 - z0) * f, y0 + (y1 - y0) * f
    return ROUTE[-1][1:]


def moving(t):
    """1 while the route walks, 0.4 while it turns in place, 0 at the end."""
    if t >= DURATION - 1e-6:
        return 0.0
    for (t0, x0, z0, _), (t1, x1, z1, _) in zip(ROUTE, ROUTE[1:]):
        if t0 <= t < t1:
            return 1.0 if (x0, z0) != (x1, z1) else 0.4
    return 0.0


def quat_x(degrees):
    h = math.radians(degrees) / 2
    return [math.sin(h), 0.0, 0.0, math.cos(h)]


def quat_y(degrees):
    h = math.radians(degrees) / 2
    return [0.0, math.sin(h), 0.0, math.cos(h)]


def box(x0, y0, z0, x1, y1, z1):
    """Positions, normals and indices of an axis-aligned box."""
    faces = [
        ((1, 0, 0), [(x1, y0, z0), (x1, y1, z0), (x1, y1, z1), (x1, y0, z1)]),
        ((-1, 0, 0), [(x0, y0, z1), (x0, y1, z1), (x0, y1, z0), (x0, y0, z0)]),
        ((0, 1, 0), [(x0, y1, z0), (x0, y1, z1), (x1, y1, z1), (x1, y1, z0)]),
        ((0, -1, 0), [(x0, y0, z1), (x0, y0, z0), (x1, y0, z0), (x1, y0, z1)]),
        ((0, 0, 1), [(x1, y0, z1), (x1, y1, z1), (x0, y1, z1), (x0, y0, z1)]),
        ((0, 0, -1), [(x0, y0, z0), (x0, y1, z0), (x1, y1, z0), (x1, y0, z0)]),
    ]
    positions, normals, indices = [], [], []
    for normal, corners in faces:
        base = len(positions)
        positions += corners
        normals += [normal] * 4
        indices += [base, base + 1, base + 2, base, base + 2, base + 3]
    return positions, normals, indices


def boxes(*parts):
    positions, normals, indices = [], [], []
    for part in parts:
        p, n, i = box(*part)
        indices += [index + len(positions) for index in i]
        positions += p
        normals += n
    return positions, normals, indices


# name, parent, translation, mesh boxes, material
NODES = [
    ("Walker", None, (0, 0, 0), None, None),
    ("Root", "Walker", (0, 0, 0), None, None),
    ("Hips", "Root", (0, HIP_HEIGHT, 0), [(-0.17, -0.08, -0.1, 0.17, 0.1, 0.1)], "Cloth"),
    ("Torso", "Hips", (0, 0.1, 0), [(-0.18, 0.0, -0.11, 0.18, 0.5, 0.11)], "Coat"),
    ("Head", "Torso", (0, 0.55, 0), [(-0.12, 0.0, -0.12, 0.12, 0.26, 0.12),
                                     (-0.07, 0.08, 0.12, 0.07, 0.14, 0.15)], "Skin"),
    ("LeftArm", "Torso", (0.24, 0.47, 0), [(-0.05, -0.55, -0.05, 0.05, 0.0, 0.05)], "Coat"),
    ("RightArm", "Torso", (-0.24, 0.47, 0), [(-0.05, -0.55, -0.05, 0.05, 0.0, 0.05)], "Coat"),
    ("LeftThigh", "Hips", (0.1, -0.02, 0), [(-0.07, -THIGH, -0.07, 0.07, 0.0, 0.07)], "Cloth"),
    ("LeftShin", "LeftThigh", (0, -THIGH, 0), [(-0.06, -SHIN + 0.06, -0.06, 0.06, 0.0, 0.06),
                                               (-0.06, -SHIN + 0.02, -0.08, 0.06, -SHIN + 0.06, 0.16)], "Boot"),
    ("RightThigh", "Hips", (-0.1, -0.02, 0), [(-0.07, -THIGH, -0.07, 0.07, 0.0, 0.07)], "Cloth"),
    ("RightShin", "RightThigh", (0, -THIGH, 0), [(-0.06, -SHIN + 0.06, -0.06, 0.06, 0.0, 0.06),
                                                 (-0.06, -SHIN + 0.02, -0.08, 0.06, -SHIN + 0.06, 0.16)], "Boot"),
]
MATERIALS = {
    "Coat": [0.16, 0.42, 0.62],
    "Cloth": [0.2, 0.22, 0.27],
    "Skin": [0.86, 0.66, 0.5],
    "Boot": [0.35, 0.22, 0.14],
}


def path_of(name):
    parents = {node[0]: node[1] for node in NODES}
    parts = [name]
    while parents[parts[-1]] is not None:
        parts.append(parents[parts[-1]])
    return "/".join(reversed(parts))


def tracks():
    """Keys of the Route clip: (node, path, times, values)."""
    count = int(DURATION * STEPS_PER_SECOND)
    times = [i / STEPS_PER_SECOND for i in range(count + 1)]
    out = {"Root": ([], []), "Hips": ([], [])}
    rotations = {name: [] for name in ("Root", "LeftThigh", "LeftShin", "RightThigh", "RightShin",
                                       "LeftArm", "RightArm")}
    phase = 0.0
    for i, t in enumerate(times):
        if i:
            phase += moving(times[i - 1]) / STEPS_PER_SECOND / STRIDE_SECONDS * 2 * math.pi
        amount = moving(t)
        x, z, yaw = route_at(t)
        out["Root"][1].append([x, 0.0, z])
        rotations["Root"].append(quat_y(yaw))
        bob = 0.03 * amount * abs(math.cos(phase))
        out["Hips"][1].append([0.0, HIP_HEIGHT - 0.03 * amount + bob, 0.0])
        swing = SWING * amount * math.sin(phase)
        # A forward leg is a negative turn about X; the swinging leg bends its knee.
        rotations["LeftThigh"].append(quat_x(-swing))
        rotations["RightThigh"].append(quat_x(swing))
        rotations["LeftShin"].append(quat_x(35 * amount * max(0.0, math.cos(phase))))
        rotations["RightShin"].append(quat_x(35 * amount * max(0.0, -math.cos(phase))))
        rotations["LeftArm"].append(quat_x(swing * 1.2))
        rotations["RightArm"].append(quat_x(-swing * 1.2))
    result = [("Root", "translation", times, out["Root"][1]),
              ("Hips", "translation", times, out["Hips"][1])]
    result += [(name, "rotation", times, values) for name, values in rotations.items()]
    return result


def quat_z(degrees):
    h = math.radians(degrees) / 2
    return [0.0, 0.0, math.sin(h), math.cos(h)]


# In-place clips: name, seconds, (forward lean, side lean) of the torso in
# degrees, and whether the legs stride ahead ("x") or step sideways ("z").
# Each loops one stride. Their lengths differ, so a blend has to keep them in
# step. The figure faces +Z; its left is +X.
DIRECTIONS = [
    ("Idle", 2.0, (0.0, 0.0), None),
    ("WalkForward", 1.0, (6.0, 0.0), "x"),
    ("WalkBack", 1.25, (-4.0, 0.0), "x"),
    ("WalkLeft", 1.5, (0.0, -5.0), "z"),
    ("WalkRight", 1.5, (0.0, 5.0), "z"),
]
BREATHE_SECONDS = 3.0


def direction_tracks(seconds, lean, stride):
    """Keys of one in-place clip: (node, path, times, values)."""
    count = int(seconds * STEPS_PER_SECOND)
    times = [i / STEPS_PER_SECOND for i in range(count + 1)]
    hips, torso = [], []
    legs = {name: [] for name in ("LeftThigh", "LeftShin", "RightThigh", "RightShin",
                                  "LeftArm", "RightArm")}
    for t in times:
        phase = 2 * math.pi * t / seconds
        amount = 1.0 if stride else 0.0
        hips.append([0.0, HIP_HEIGHT - 0.03 * amount + 0.03 * amount * abs(math.cos(phase))
                     + (0.0 if stride else 0.01 * math.sin(phase)), 0.0])
        forward, side = lean
        q = quat_x(forward)
        r = quat_z(side)
        # The torso leans forward (about X), then sideways (about Z).
        torso.append([
            q[3] * r[0] + q[0] * r[3] + q[1] * r[2] - q[2] * r[1],
            q[3] * r[1] - q[0] * r[2] + q[1] * r[3] + q[2] * r[0],
            q[3] * r[2] + q[0] * r[1] - q[1] * r[0] + q[2] * r[3],
            q[3] * r[3] - q[0] * r[0] - q[1] * r[1] - q[2] * r[2],
        ])
        swing = SWING * amount * math.sin(phase)
        turn = quat_x if stride == "x" else quat_z
        legs["LeftThigh"].append(turn(-swing if stride == "x" else abs(swing)))
        legs["RightThigh"].append(turn(swing if stride == "x" else -abs(swing)))
        legs["LeftShin"].append(quat_x(35 * amount * max(0.0, math.cos(phase))))
        legs["RightShin"].append(quat_x(35 * amount * max(0.0, -math.cos(phase))))
        arm = swing * 1.2 if stride == "x" else 3.0 * math.sin(phase)
        legs["LeftArm"].append(quat_x(arm))
        legs["RightArm"].append(quat_x(-arm))
    result = [("Hips", "translation", times, hips), ("Torso", "rotation", times, torso)]
    result += [(name, "rotation", times, values) for name, values in legs.items()]
    return result


def breathe_tracks():
    """The Breathe clip: the chest rises, the head lifts and the arms open.
    It also keys the hips, which an additive layer masked at Torso leaves out."""
    count = int(BREATHE_SECONDS * STEPS_PER_SECOND)
    times = [i / STEPS_PER_SECOND for i in range(count + 1)]
    breath = [0.5 - 0.5 * math.cos(2 * math.pi * t / BREATHE_SECONDS) for t in times]
    return [
        ("Torso", "rotation", times, [quat_x(-4.0 * b) for b in breath]),
        ("Head", "rotation", times, [quat_x(-6.0 * b) for b in breath]),
        ("LeftArm", "rotation", times, [quat_z(8.0 * b) for b in breath]),
        ("RightArm", "rotation", times, [quat_z(-8.0 * b) for b in breath]),
        ("Hips", "translation", times, [[0.0, HIP_HEIGHT + 0.2 * b, 0.0] for b in breath]),
    ]


# The Climb clip: (seconds, root height, root forward). Walk up to the
# ledge, rise onto it in place, walk on over it, then stand. It rises a
# little over the ledge so the capsule clears the edge; the controller's
# snap to ground sets it down.
LEDGE_HEIGHT = 0.5
CLIMB_RISE = 0.52
CLIMB_PATH = [
    (0.0, 0.0, 0.0),
    (0.5, 0.0, 0.4),
    (1.3, CLIMB_RISE, 0.4),
    (2.1, CLIMB_RISE, 1.4),
    (2.6, CLIMB_RISE, 1.4),
]
CLIMB_SECONDS = CLIMB_PATH[-1][0]
CLIMB_KEY_SECONDS = 0.1


def climb_at(t):
    for (t0, y0, z0), (t1, y1, z1) in zip(CLIMB_PATH, CLIMB_PATH[1:]):
        if t <= t1:
            f = (t - t0) / (t1 - t0)
            return y0 + (y1 - y0) * f, z0 + (z1 - z0) * f
    return CLIMB_PATH[-1][1:]


def climb_tracks():
    """Keys of the Climb clip: the root carries the rise and the travel."""
    count = round(CLIMB_SECONDS / CLIMB_KEY_SECONDS)
    times = [round(i * CLIMB_KEY_SECONDS, 4) for i in range(count + 1)]
    root, hips = [], []
    limbs = {name: [] for name in ("LeftThigh", "LeftShin", "RightThigh", "RightShin",
                                   "LeftArm", "RightArm")}
    for t in times:
        y, z = climb_at(t)
        root.append([0.0, y, z])
        # Both legs gather and the arms reach forward while rising.
        lift = math.sin(math.pi * (t - 0.5) / 0.8) if 0.5 < t < 1.3 else 0.0
        walking = 0.0 < t < 0.5 or 1.3 < t < 2.1
        swing = SWING * math.sin(2 * math.pi * t / STRIDE_SECONDS) if walking else 0.0
        hips.append([0.0, HIP_HEIGHT - 0.12 * lift, 0.0])
        limbs["LeftThigh"].append(quat_x(-swing - 55 * lift))
        limbs["RightThigh"].append(quat_x(swing - 45 * lift))
        limbs["LeftShin"].append(quat_x(80 * lift + 30 * max(0.0, swing) / max(SWING, 1)))
        limbs["RightShin"].append(quat_x(70 * lift + 30 * max(0.0, -swing) / max(SWING, 1)))
        limbs["LeftArm"].append(quat_x(swing * 1.2 - 100 * lift))
        limbs["RightArm"].append(quat_x(-swing * 1.2 - 100 * lift))
    result = [("Root", "translation", times, root), ("Hips", "translation", times, hips)]
    result += [(name, "rotation", times, values) for name, values in limbs.items()]
    return result


def animations():
    """Every clip in the model: Route first, then the in-place clips."""
    clips = [(CLIP, tracks())]
    clips += [(name, direction_tracks(seconds, lean, stride))
              for name, seconds, lean, stride in DIRECTIONS]
    clips.append(("Breathe", breathe_tracks()))
    clips.append(("Climb", climb_tracks()))
    return clips


class Buffer:
    def __init__(self):
        self.data = bytearray()
        self.views = []
        self.accessors = []

    def add(self, fmt, values, accessor, target=None):
        while len(self.data) % 4:
            self.data.append(0)
        offset = len(self.data)
        for value in values:
            self.data += struct.pack(fmt, *(value if isinstance(value, (list, tuple)) else [value]))
        view = {"buffer": 0, "byteOffset": offset, "byteLength": len(self.data) - offset}
        if target:
            view["target"] = target
        self.views.append(view)
        accessor["bufferView"] = len(self.views) - 1
        self.accessors.append(accessor)
        return len(self.accessors) - 1


def glb():
    buffer = Buffer()
    materials = list(MATERIALS)
    gltf = {
        "asset": {"version": "2.0", "generator": "Rot make_walker.py"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [],
        "meshes": [],
        "materials": [
            {"name": name, "pbrMetallicRoughness": {"baseColorFactor": color + [1.0],
                                                    "metallicFactor": 0.0, "roughnessFactor": 0.8}}
            for name, color in MATERIALS.items()
        ],
    }
    index = {node[0]: i for i, node in enumerate(NODES)}
    for name, parent, translation, parts, material in NODES:
        node = {"name": name, "translation": list(translation)}
        children = [index[child[0]] for child in NODES if child[1] == name]
        if children:
            node["children"] = children
        if parts:
            positions, normals, indices = boxes(*parts)
            lo = [min(p[i] for p in positions) for i in range(3)]
            hi = [max(p[i] for p in positions) for i in range(3)]
            pos = buffer.add("<3f", positions, {"componentType": 5126, "count": len(positions),
                                                "type": "VEC3", "min": lo, "max": hi}, 34962)
            nor = buffer.add("<3f", normals, {"componentType": 5126, "count": len(normals),
                                              "type": "VEC3"}, 34962)
            ind = buffer.add("<H", indices, {"componentType": 5123, "count": len(indices),
                                             "type": "SCALAR"}, 34963)
            node["mesh"] = len(gltf["meshes"])
            gltf["meshes"].append({"name": name, "primitives": [{
                "attributes": {"POSITION": pos, "NORMAL": nor}, "indices": ind,
                "material": materials.index(material)}]})
        gltf["nodes"].append(node)
    gltf["animations"] = []
    for clip_name, clip_tracks in animations():
        channels, samplers = [], []
        for name, prop, times, values in clip_tracks:
            time_accessor = buffer.add("<f", times, {"componentType": 5126, "count": len(times),
                                                     "type": "SCALAR", "min": [times[0]],
                                                     "max": [times[-1]]})
            width = 4 if prop == "rotation" else 3
            value_accessor = buffer.add(f"<{width}f", values, {
                "componentType": 5126, "count": len(values),
                "type": "VEC4" if width == 4 else "VEC3"})
            samplers.append({"input": time_accessor, "output": value_accessor,
                             "interpolation": "LINEAR"})
            channels.append({"sampler": len(samplers) - 1,
                             "target": {"node": index[name], "path": prop}})
        gltf["animations"].append({"name": clip_name, "channels": channels, "samplers": samplers})
    while len(buffer.data) % 4:
        buffer.data.append(0)
    gltf["buffers"] = [{"byteLength": len(buffer.data)}]
    gltf["bufferViews"] = buffer.views
    gltf["accessors"] = buffer.accessors
    text = json.dumps(gltf, separators=(",", ":")).encode()
    while len(text) % 4:
        text += b" "
    body = struct.pack("<I4s", len(text), b"JSON") + text
    body += struct.pack("<I4s", len(buffer.data), b"BIN\0") + bytes(buffer.data)
    return struct.pack("<4sII", b"glTF", 2, 12 + len(body)) + body


def resource_id(domain, key):
    """The ID the importer gives a model resource (rot-assets glb::resource_id)."""
    return f"glb-{domain}-" + hashlib.sha256(f"{MODEL_ID}/{domain}/{key}".encode()).hexdigest()


def transform(translation=(0, 0, 0), rotation=(0, 0, 0), scale=(1, 1, 1)):
    return {"translation": list(translation), "rotation": list(rotation), "scale": list(scale)}


def obj(id, name, transform_, components, parent=None):
    return {"id": id, "name": name, "enabled": True, "parent": parent,
            "transform": transform_, "components": components}


def cube(id, name, at, size, material, collider=False):
    components = [{"id": f"{id}-mesh", "enabled": True, "type": "mesh_renderer",
                   "geometry": {"type": "cube"}, "tint": [1, 1, 1, 1], "material": material}]
    if collider:
        components.append({"id": f"{id}-collider", "enabled": True, "type": "collider",
                           "role": "blocker", "offset": [0, 0, 0],
                           "shape": {"type": "box", "half_extents": [0.5, 0.5, 0.5]}})
    return obj(id, name, transform(at, scale=size), components)


def scene():
    rig = "walker-rig"
    ids = {name: f"{rig}-{name.lower()}" for name, *_ in NODES}
    objects = [
        obj("camera", "Camera", transform((0.0, 7.2, 8.5), (-0.62, 0.0, 0.0)),
            [{"id": "camera-camera", "enabled": True, "type": "camera",
              "view": {"type": "transform_perspective", "vertical_fov_degrees": 50}}]),
        obj("sun", "Sun", transform(rotation=(-0.95, 0.5, 0.0)),
            [{"id": "sun-light", "enabled": True, "type": "light", "color": [1.0, 0.96, 0.88],
              "intensity": 1.6, "kind": {"type": "directional",
                                         "shadow": {"enabled": True, "quality": "standard",
                                                    "depth_bias_texels": 0.8,
                                                    "normal_bias_texels": 0.7}}}]),
        cube("floor", "Floor", (0.0, -0.1, -1.5), (10.0, 0.2, 14.0), "floor", collider=True),
    ]
    # Stripes along the authored route, so the travel can be checked by eye.
    corners = [(START[0] + x, START[2] + z) for _, x, z, _ in ROUTE if True]
    legs = [(a, b) for a, b in zip(corners, corners[1:]) if a != b]
    for number, ((x0, z0), (x1, z1)) in enumerate(legs):
        length = math.hypot(x1 - x0, z1 - z0)
        size = (length + 0.08, 0.01, 0.08) if z0 == z1 else (0.08, 0.01, length + 0.08)
        objects.append(cube(f"route-{number}", "Route Line", ((x0 + x1) / 2, 0.006, (z0 + z1) / 2),
                            size, "route"))
    objects.append(cube("wall", "Wall", (1.6, 0.6, WALL_Z), (4.0, 1.2, 0.3), "wall", collider=True))
    objects.append(obj("walker", "Walker Body", transform(START),
                       [{"id": "walker-controller", "enabled": True, "type": "character_controller",
                         "radius": 0.3, "height": 1.8, "offset": [0.0, 0.9, 0.0],
                         "step_height": 0.2, "skin_width": 0.02, "snap_to_ground": 0.1}]))
    objects.append(obj(rig, "Walker Figure", transform(), [{
        "id": f"{rig}-animator", "enabled": True, "type": "animator",
        "binding": {"clip": resource_id("clip", CLIP), "looping": False,
                    "targets": {path_of(name): ids[name] for name, *_ in NODES}},
        "root_motion": {"node": path_of("Root"), "target": "walker"},
    }], parent="walker"))
    for name, parent, translation, parts, material in NODES:
        components = []
        if parts:
            components.append({"id": f"{ids[name]}-mesh", "enabled": True, "type": "mesh_renderer",
                               "geometry": {"type": "imported",
                                            "asset": resource_id("mesh", path_of(name))},
                               "tint": [1.0, 1.0, 1.0, 1.0],
                               "material": f"{rig}-{material.lower()}"})
        objects.append(obj(ids[name], name, transform(translation), components,
                           parent=ids[parent] if parent else rig))
    materials = {
        "floor": {"name": "Floor", "tint": [0.42, 0.45, 0.4], "filter": "linear",
                  "address": "repeat", "response": {"type": "dielectric", "roughness": 0.9}},
        "route": {"name": "Route Line", "tint": [0.95, 0.78, 0.25], "filter": "linear",
                  "address": "repeat", "response": {"type": "dielectric", "roughness": 0.7}},
        "wall": {"name": "Wall", "tint": [0.62, 0.34, 0.27], "filter": "linear",
                 "address": "repeat", "response": {"type": "dielectric", "roughness": 0.85}},
    }
    for name, color in MATERIALS.items():
        materials[f"{rig}-{name.lower()}"] = {
            "name": name, "tint": color, "filter": "linear", "address": "repeat",
            "response": {"type": "dielectric", "roughness": 0.8}}
    return {"format": "rot-scene", "format_version": 23, "scene": {
        "id": "root-motion-route", "objects": objects, "materials": materials,
        "background": [0.53, 0.66, 0.78], "ambient": {"color": [0.7, 0.76, 0.85], "intensity": 0.45},
        "gameplay_camera": "camera-camera"}}


STEER_ID = "directions-steer"  # Assets/steer.lua.rotmeta
# The points the steering script holds in turn, each for HOLD_TICKS ticks.
STEER_POINTS = [(0.0, 0.0), (0.0, 1.0), (1.0, 0.0), (0.0, -1.0), (-1.0, 0.0), (0.5, 0.5)]
HOLD_TICKS = 120
STEER_LUA = f"""-- Holds each blend point in turn, {HOLD_TICKS} ticks apiece.
-- move_x is the figure's right, move_y its forward.
local points = {{{", ".join("{%g, %g}" % point for point in STEER_POINTS)}}}

return {{
    on_update = function(_, _, _, host)
        local point = points[math.floor(host.frame() / {HOLD_TICKS}) % #points + 1]
        local animator = host.self:component("Animator")
        animator:set_float("move_x", point[1])
        animator:set_float("move_y", point[2])
    end,
}}
"""


def directions_scene():
    rig = "walker-rig"
    ids = {name: f"{rig}-{name.lower()}" for name, *_ in NODES}
    positions = {
        "Idle": (0.0, 0.0),
        "WalkForward": (0.0, 1.0),
        "WalkBack": (0.0, -1.0),
        "WalkLeft": (-1.0, 0.0),
        "WalkRight": (1.0, 0.0),
    }
    children = []
    for name, *_ in DIRECTIONS:
        child = {"clip": resource_id("clip", name), "threshold": positions[name][0]}
        if positions[name][1]:
            child["threshold_y"] = positions[name][1]
        children.append(child)
    objects = [
        obj("camera", "Camera", transform((2.2, 1.7, 3.6), (-0.12, 0.55, 0.0)),
            [{"id": "camera-camera", "enabled": True, "type": "camera",
              "view": {"type": "transform_perspective", "vertical_fov_degrees": 45}}]),
        obj("sun", "Sun", transform(rotation=(-0.95, 0.5, 0.0)),
            [{"id": "sun-light", "enabled": True, "type": "light", "color": [1.0, 0.96, 0.88],
              "intensity": 1.6, "kind": {"type": "directional",
                                         "shadow": {"enabled": True, "quality": "standard",
                                                    "depth_bias_texels": 0.8,
                                                    "normal_bias_texels": 0.7}}}]),
        cube("floor", "Floor", (0.0, -0.1, 0.0), (6.0, 0.2, 6.0), "floor"),
        obj(rig, "Walker Figure", transform(), [
            {
                "id": f"{rig}-animator", "enabled": True, "type": "animator",
                "binding": {"clip": resource_id("clip", "Idle"), "looping": True,
                            "targets": {path_of(name): ids[name] for name, *_ in NODES}},
                "state_machine": {
                    "entry_state": "Move",
                    "parameters": {
                        "breathe": {"type": "float", "default": 1.0},
                        "move_x": {"type": "float", "default": 0.0},
                        "move_y": {"type": "float", "default": 0.0},
                    },
                    "states": [{
                        "name": "Move",
                        "clip": resource_id("clip", "Idle"),
                        "blend": {"parameter": "move_x", "parameter_y": "move_y",
                                  "children": children},
                        "looping": True,
                    }],
                    "layers": [{
                        "name": "Breathe", "clip": resource_id("clip", "Breathe"),
                        "mask_root": path_of("Torso"), "weight": 1.0,
                        "weight_parameter": "breathe", "blending": "additive",
                    }],
                },
            },
            {"id": f"{rig}-steer", "enabled": True, "type": "script", "source_kind": "asset",
             "binding": {"object_id": rig, "source_id": STEER_ID, "enabled": True,
                         "properties": {}}},
        ]),
    ]
    for name, parent, translation, parts, material in NODES:
        components = []
        if parts:
            components.append({"id": f"{ids[name]}-mesh", "enabled": True, "type": "mesh_renderer",
                               "geometry": {"type": "imported",
                                            "asset": resource_id("mesh", path_of(name))},
                               "tint": [1.0, 1.0, 1.0, 1.0],
                               "material": f"{rig}-{material.lower()}"})
        objects.append(obj(ids[name], name, transform(translation), components,
                           parent=ids[parent] if parent else rig))
    materials = {
        "floor": {"name": "Floor", "tint": [0.42, 0.45, 0.4], "filter": "linear",
                  "address": "repeat", "response": {"type": "dielectric", "roughness": 0.9}},
    }
    for name, color in MATERIALS.items():
        materials[f"{rig}-{name.lower()}"] = {
            "name": name, "tint": color, "filter": "linear", "address": "repeat",
            "response": {"type": "dielectric", "roughness": 0.8}}
    return {"format": "rot-scene", "format_version": 23, "scene": {
        "id": "root-motion-directions", "objects": objects, "materials": materials,
        "background": [0.53, 0.66, 0.78], "ambient": {"color": [0.7, 0.76, 0.85], "intensity": 0.45},
        "gameplay_camera": "camera-camera"}}


CLIMB_SCRIPT_ID = "climb-script"  # Assets/climb.lua.rotmeta
# The tick the script turns the Climb layer off: after the climb, while the
# clip stands.
CLIMB_DONE_TICK = 140
CLIMB_LUA = f"""-- Plays the Climb layer once: after {CLIMB_DONE_TICK} ticks its weight goes to 0
-- and the figure stands on the ledge in its Idle pose.
return {{
    on_update = function(_, _, _, host)
        if host.frame() >= {CLIMB_DONE_TICK} then
            host.self:component("Animator"):set_float("climb", 0)
        end
    end,
}}
"""
CLIMB_START = (0.0, 0.0, -1.0)


def climb_scene():
    rig = "walker-rig"
    ids = {name: f"{rig}-{name.lower()}" for name, *_ in NODES}
    # The ledge's near face is 0.85 m ahead of the figure's start.
    face = CLIMB_START[2] + 0.85
    objects = [
        obj("camera", "Camera", transform((4.2, 1.5, 0.2), (-0.12, 1.5708, 0.0)),
            [{"id": "camera-camera", "enabled": True, "type": "camera",
              "view": {"type": "transform_perspective", "vertical_fov_degrees": 45}}]),
        obj("sun", "Sun", transform(rotation=(-0.95, 0.5, 0.0)),
            [{"id": "sun-light", "enabled": True, "type": "light", "color": [1.0, 0.96, 0.88],
              "intensity": 1.6, "kind": {"type": "directional",
                                         "shadow": {"enabled": True, "quality": "standard",
                                                    "depth_bias_texels": 0.8,
                                                    "normal_bias_texels": 0.7}}}]),
        cube("floor", "Floor", (0.0, -0.1, 0.0), (6.0, 0.2, 6.0), "floor", collider=True),
        cube("ledge", "Ledge", (0.0, LEDGE_HEIGHT / 2, face + 1.0), (2.0, LEDGE_HEIGHT, 2.0),
             "wall", collider=True),
        obj("walker", "Walker Body", transform(CLIMB_START),
            [{"id": "walker-controller", "enabled": True, "type": "character_controller",
              "radius": 0.3, "height": 1.8, "offset": [0.0, 0.9, 0.0],
              "step_height": 0.2, "skin_width": 0.02, "snap_to_ground": 0.1}]),
        obj(rig, "Walker Figure", transform(), [
            {
                "id": f"{rig}-animator", "enabled": True, "type": "animator",
                "binding": {"clip": resource_id("clip", "Idle"), "looping": True,
                            "targets": {path_of(name): ids[name] for name, *_ in NODES}},
                "state_machine": {
                    "entry_state": "Idle",
                    "parameters": {"climb": {"type": "float", "default": 1.0}},
                    "states": [{"name": "Idle", "clip": resource_id("clip", "Idle"),
                                "looping": True}],
                    "layers": [{
                        "name": "Climb", "clip": resource_id("clip", "Climb"),
                        "mask_root": path_of("Root"), "weight": 1.0,
                        "weight_parameter": "climb",
                    }],
                },
                "root_motion": {"node": path_of("Root"), "target": "walker",
                                "include_height": True},
            },
            {"id": f"{rig}-climb", "enabled": True, "type": "script", "source_kind": "asset",
             "binding": {"object_id": rig, "source_id": CLIMB_SCRIPT_ID, "enabled": True,
                         "properties": {}}},
        ], parent="walker"),
    ]
    for name, parent, translation, parts, material in NODES:
        components = []
        if parts:
            components.append({"id": f"{ids[name]}-mesh", "enabled": True, "type": "mesh_renderer",
                               "geometry": {"type": "imported",
                                            "asset": resource_id("mesh", path_of(name))},
                               "tint": [1.0, 1.0, 1.0, 1.0],
                               "material": f"{rig}-{material.lower()}"})
        objects.append(obj(ids[name], name, transform(translation), components,
                           parent=ids[parent] if parent else rig))
    materials = {
        "floor": {"name": "Floor", "tint": [0.42, 0.45, 0.4], "filter": "linear",
                  "address": "repeat", "response": {"type": "dielectric", "roughness": 0.9}},
        "wall": {"name": "Ledge", "tint": [0.62, 0.34, 0.27], "filter": "linear",
                 "address": "repeat", "response": {"type": "dielectric", "roughness": 0.85}},
    }
    for name, color in MATERIALS.items():
        materials[f"{rig}-{name.lower()}"] = {
            "name": name, "tint": color, "filter": "linear", "address": "repeat",
            "response": {"type": "dielectric", "roughness": 0.8}}
    return {"format": "rot-scene", "format_version": 23, "scene": {
        "id": "root-motion-climb", "objects": objects, "materials": materials,
        "background": [0.53, 0.66, 0.78], "ambient": {"color": [0.7, 0.76, 0.85], "intensity": 0.45},
        "gameplay_camera": "camera-camera"}}


def main():
    assets = HERE / "Assets"
    assets.mkdir(exist_ok=True)
    (assets / "Walker.glb").write_bytes(glb())
    (assets / "Walker.glb.rotmeta").write_text(json.dumps({"id": MODEL_ID}, indent=2) + "\n")
    (assets / "steer.lua").write_text(STEER_LUA)
    (assets / "steer.lua.rotmeta").write_text(json.dumps({"id": STEER_ID}, indent=2) + "\n")
    (assets / "climb.lua").write_text(CLIMB_LUA)
    (assets / "climb.lua.rotmeta").write_text(json.dumps({"id": CLIMB_SCRIPT_ID}, indent=2) + "\n")
    (HERE / "route.scene.json").write_text(json.dumps(scene(), indent=2) + "\n")
    (HERE / "directions.scene.json").write_text(json.dumps(directions_scene(), indent=2) + "\n")
    (HERE / "climb.scene.json").write_text(json.dumps(climb_scene(), indent=2) + "\n")


if __name__ == "__main__":
    main()
