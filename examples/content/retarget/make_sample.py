#!/usr/bin/env python3
"""Build the Retarget sample: a second character whose skeleton differs from
the Runner's, and the scene where both play the Runner's Run clip.

The Mannequin's bones have Unreal names (pelvis, spine_01, upperarm_l, ...),
each bone's X axis points along the bone where the Runner's Y axis does, its
spine has four bones where the Runner's has three, its legs are 1.3 times as
long, its torso 0.9 times and its forearms 1.2 times. It has a thumb and an
index finger on each hand (thumb_01_l, index_03_r, ...), which carry the
Runner's finger motion. Its rest pose follows the Runner's, so the same arm
swing points both arms the same way. It has no clips of its own: its sidecar
takes the Runner's.

Reads Assets/Runner.glb for the Runner's rest pose and the Runner's placed
objects from ../runner-wave/run-and-wave.scene.json. Writes
Assets/Mannequin.glb, Assets/Mannequin.glb.rotmeta and retarget.scene.json
next to this file. Standard library only. Run it again after changing the
Mannequin or the scene:

    python3 examples/content/retarget/make_sample.py
"""
import copy
import hashlib
import json
import math
import struct
from pathlib import Path

HERE = Path(__file__).resolve().parent
RUNNER_ID = "runner"  # Assets/Runner.glb.rotmeta
MODEL_ID = "mannequin"  # Assets/Mannequin.glb.rotmeta
CLIP = "Run"
LEGS, TORSO, FOREARMS = 1.3, 0.9, 1.2
# Where each character stands, side by side across the track.
RUNNER_AT = (-0.45, 0.0, 0.0)
MANNEQUIN_AT = (0.45, 0.0, 0.0)

# Mannequin bones: name, parent, the Runner bone it stands for (None for
# the extra spine bone), and the bone it points at.
SIDES = [("l", "Left"), ("r", "Right")]
BONES = [
    ("root", "Mannequin", None, None),
    ("pelvis", "root", "Hips", "spine_01"),
    ("spine_01", "pelvis", "Spine", "spine_02"),
    ("spine_02", "spine_01", None, "spine_03"),
    ("spine_03", "spine_02", "Chest", "spine_04"),
    ("spine_04", "spine_03", "UpperChest", "neck_01"),
    ("neck_01", "spine_04", "Neck", "head"),
    ("head", "neck_01", "Head", None),
]
for s, side in SIDES:
    BONES += [
        (f"clavicle_{s}", "spine_04", f"{side}Shoulder", f"upperarm_{s}"),
        (f"upperarm_{s}", f"clavicle_{s}", f"{side}Arm", f"lowerarm_{s}"),
        (f"lowerarm_{s}", f"upperarm_{s}", f"{side}ForeArm", f"hand_{s}"),
        (f"hand_{s}", f"lowerarm_{s}", f"{side}Hand", None),
        (f"thigh_{s}", "pelvis", f"{side}UpLeg", f"calf_{s}"),
        (f"calf_{s}", f"thigh_{s}", f"{side}Leg", f"foot_{s}"),
        (f"foot_{s}", f"calf_{s}", f"{side}Foot", f"ball_{s}"),
        (f"ball_{s}", f"foot_{s}", f"{side}Toes", None),
        (f"thumb_01_{s}", f"hand_{s}", f"{side}HandThumb1", f"thumb_02_{s}"),
        (f"thumb_02_{s}", f"thumb_01_{s}", f"{side}HandThumb2", None),
        (f"index_01_{s}", f"hand_{s}", f"{side}HandIndex1", f"index_02_{s}"),
        (f"index_02_{s}", f"index_01_{s}", f"{side}HandIndex2", f"index_03_{s}"),
        (f"index_03_{s}", f"index_02_{s}", f"{side}HandIndex3", None),
    ]
# Box half-thickness of each bone's mesh, and its material.
THICKNESS = {"pelvis": 0.11, "spine": 0.1, "neck": 0.035, "head": 0.09, "clavicle": 0.03,
             "upperarm": 0.035, "lowerarm": 0.03, "hand": 0.03, "thigh": 0.05, "calf": 0.04,
             "foot": 0.035, "ball": 0.03, "thumb": 0.012, "index": 0.01}
MATERIALS = {"Shell": [0.86, 0.55, 0.27], "Limb": [0.27, 0.5, 0.68]}


def material_of(name):
    return "Shell" if name.split("_")[0] in ("pelvis", "spine", "neck", "head") else "Limb"


# Quaternions are [x, y, z, w].
def q_mul(a, b):
    ax, ay, az, aw = a
    bx, by, bz, bw = b
    return [aw * bx + ax * bw + ay * bz - az * by,
            aw * by - ax * bz + ay * bw + az * bx,
            aw * bz + ax * by - ay * bx + az * bw,
            aw * bw - ax * bx - ay * by - az * bz]


def q_conj(q):
    return [-q[0], -q[1], -q[2], q[3]]


def q_rotate(q, v):
    x, y, z, _ = q_mul(q_mul(q, [v[0], v[1], v[2], 0.0]), q_conj(q))
    return [x, y, z]


def q_from_axes(x, y, z):
    """The rotation whose columns are the unit axes x, y and z."""
    m = [[x[0], y[0], z[0]], [x[1], y[1], z[1]], [x[2], y[2], z[2]]]
    trace = m[0][0] + m[1][1] + m[2][2]
    if trace > 0:
        s = math.sqrt(trace + 1.0) * 2
        q = [(m[2][1] - m[1][2]) / s, (m[0][2] - m[2][0]) / s, (m[1][0] - m[0][1]) / s, s / 4]
    elif m[0][0] > m[1][1] and m[0][0] > m[2][2]:
        s = math.sqrt(1.0 + m[0][0] - m[1][1] - m[2][2]) * 2
        q = [s / 4, (m[0][1] + m[1][0]) / s, (m[0][2] + m[2][0]) / s, (m[2][1] - m[1][2]) / s]
    elif m[1][1] > m[2][2]:
        s = math.sqrt(1.0 + m[1][1] - m[0][0] - m[2][2]) * 2
        q = [(m[0][1] + m[1][0]) / s, s / 4, (m[1][2] + m[2][1]) / s, (m[0][2] - m[2][0]) / s]
    else:
        s = math.sqrt(1.0 + m[2][2] - m[0][0] - m[1][1]) * 2
        q = [(m[0][2] + m[2][0]) / s, (m[1][2] + m[2][1]) / s, s / 4, (m[1][0] - m[0][1]) / s]
    length = math.sqrt(sum(c * c for c in q))
    return [c / length for c in q]


def euler(q):
    """Fixed-axis X then Y then Z radians, as the importer stores rotations."""
    x, y, z, w = q
    sin_y = max(-1.0, min(1.0, 2 * (w * y - z * x)))
    return [math.atan2(2 * (w * x + y * z), 1 - 2 * (x * x + y * y)), math.asin(sin_y),
            math.atan2(2 * (w * z + x * y), 1 - 2 * (y * y + z * z))]


def sub(a, b):
    return [a[i] - b[i] for i in range(3)]


def add(a, b):
    return [a[i] + b[i] for i in range(3)]


def scale(a, k):
    return [c * k for c in a]


def dot(a, b):
    return sum(a[i] * b[i] for i in range(3))


def cross(a, b):
    return [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]


def unit(a):
    length = math.sqrt(dot(a, a))
    return [c / length for c in a]


def read_glb(path):
    data = path.read_bytes()
    length = struct.unpack_from("<I", data, 12)[0]
    return json.loads(data[20:20 + length])


def runner_rest():
    """Model-space rest position of every Runner node, by name."""
    nodes = read_glb(HERE / "Assets/Runner.glb")["nodes"]
    parents = {child: index for index, node in enumerate(nodes) for child in node.get("children", [])}
    world = {}

    def pose(index):
        if index in world:
            return world[index]
        node = nodes[index]
        t = node.get("translation", [0, 0, 0])
        r = node.get("rotation", [0, 0, 0, 1])
        s = node.get("scale", [1, 1, 1])
        if index in parents:
            pt, pr, ps = pose(parents[index])
        else:
            pt, pr, ps = [0, 0, 0], [0, 0, 0, 1], 1.0
        # The Runner's scales are uniform.
        world[index] = (add(pt, q_rotate(pr, scale(t, ps))), q_mul(pr, r), ps * s[0])
        return world[index]

    return {node["name"]: pose(index)[0] for index, node in enumerate(nodes)}


def mannequin_rest():
    """Model-space rest position of every Mannequin bone."""
    runner = runner_rest()
    hips = runner["Hips"]
    at = {"root": [0.0, 0.0, 0.0], "pelvis": [hips[0], hips[1] * LEGS, hips[2]]}
    for name, parent, source, _ in BONES[2:]:
        if source is None:
            continue
        here, there = runner[source], runner[
            {"Spine": "Hips", "Chest": "Spine", "UpperChest": "Chest"}.get(source)
            or next(b[2] for b in BONES if b[0] == parent and b[2])]
        part = name.split("_")[0]
        k = LEGS if part in ("thigh", "calf", "foot", "ball") else (
            FOREARMS if part in ("lowerarm", "hand", "thumb", "index") else TORSO)
        anchor = at[parent] if source not in ("Chest", "UpperChest") else None
        if anchor is None:
            # Chest and Upper Chest follow the Runner's spine above the hips.
            anchor = at["spine_01"] if source == "Chest" else at["spine_03"]
            there = runner["Spine"] if source == "Chest" else runner["Chest"]
        at[name] = add(anchor, scale(sub(here, there), k))
    # The extra spine bone halves the gap from the first to the third.
    at["spine_02"] = scale(add(at["spine_01"], at["spine_03"]), 0.5)
    return at


def frames(at):
    """Each bone's model-space rest rotation: X along the bone, Y toward the
    character's front where it can be."""
    rotation = {"root": [0.0, 0.0, 0.0, 1.0]}
    for name, parent, _, toward in BONES[1:]:
        direction = unit(sub(at[toward], at[name])) if toward else unit(sub(at[name], at[parent]))
        seed = [0.0, 0.0, 1.0] if abs(direction[2]) < 0.9 else [0.0, 1.0, 0.0]
        y = unit(sub(seed, scale(direction, dot(direction, seed))))
        rotation[name] = q_from_axes(direction, y, cross(direction, y))
    return rotation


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


def nodes():
    """(name, parent, local translation, local rotation, box or None)."""
    at = mannequin_rest()
    rotation = frames(at)
    out = [("Mannequin", None, [0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0], None)]
    for name, parent, _, toward in BONES:
        parent_at = at.get(parent, [0.0, 0.0, 0.0])
        parent_rotation = rotation.get(parent, [0.0, 0.0, 0.0, 1.0])
        inverse = q_conj(parent_rotation)
        local_t = q_rotate(inverse, sub(at[name], parent_at))
        local_r = q_mul(inverse, rotation[name])
        part = name.split("_")[0]
        shape = None
        if part in THICKNESS:
            w = THICKNESS[part]
            length = math.sqrt(dot(sub(at[toward], at[name]), sub(at[toward], at[name]))) \
                if toward else {"head": 0.2, "hand": 0.09, "ball": 0.07, "thumb": 0.035,
                                "index": 0.03}[part]
            shape = (0.0, -w, -w, length, w, w) if part != "pelvis" else (-0.04, -w, -w, length, w, w)
        out.append((name, parent, local_t, local_r, shape))
    return out


def path_of(name):
    parents = {node[0]: node[1] for node in nodes()}
    parts = [name]
    while parents[parts[-1]] is not None:
        parts.append(parents[parts[-1]])
    return "/".join(reversed(parts))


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
        "asset": {"version": "2.0", "generator": "Rot retarget make_sample.py"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [],
        "meshes": [],
        "materials": [
            {"name": name, "pbrMetallicRoughness": {"baseColorFactor": color + [1.0],
                                                    "metallicFactor": 0.0, "roughnessFactor": 0.75}}
            for name, color in MATERIALS.items()
        ],
    }
    all_nodes = nodes()
    index = {node[0]: i for i, node in enumerate(all_nodes)}
    for name, parent, translation, rotation, shape in all_nodes:
        node = {"name": name}
        if any(abs(c) > 0 for c in translation):
            node["translation"] = translation
        if rotation != [0.0, 0.0, 0.0, 1.0]:
            node["rotation"] = rotation
        children = [index[child[0]] for child in all_nodes if child[1] == name]
        if children:
            node["children"] = children
        if shape:
            positions, normals, indices = box(*shape)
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
                "material": materials.index(material_of(name))}]})
        gltf["nodes"].append(node)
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


def resource_id(model, domain, key):
    """The ID the importer gives a model resource (rot-assets glb::resource_id)."""
    return f"glb-{domain}-" + hashlib.sha256(f"{model}/{domain}/{key}".encode()).hexdigest()


def transform(translation=(0, 0, 0), rotation=(0, 0, 0), scale_=(1, 1, 1)):
    return {"translation": list(translation), "rotation": list(rotation), "scale": list(scale_)}


def obj(id, name, transform_, components, parent=None):
    return {"id": id, "name": name, "enabled": True, "parent": parent,
            "transform": transform_, "components": components}


def f32(values):
    return [struct.unpack("<f", struct.pack("<f", v))[0] for v in values]


def scene():
    wave = json.loads((HERE / "../runner-wave/run-and-wave.scene.json").read_text())["scene"]
    keep = {"sun", "track", "left-line", "right-line"}
    objects = [
        obj("camera", "Camera", transform((2.05, 1.05, 2.45), (-0.12, 0.7, 0.0)),
            [{"id": "camera-camera", "enabled": True, "type": "camera",
              "view": {"type": "transform_perspective", "vertical_fov_degrees": 34}}]),
    ]
    objects += [copy.deepcopy(o) for o in wave["objects"] if o["id"] in keep]
    # The Runner as the Runner Wave sample placed it, playing Run on its own.
    for placed in wave["objects"]:
        if placed["id"] != "runner-rig" and not placed["id"].startswith("runner-rig-node-"):
            continue
        placed = copy.deepcopy(placed)
        if placed["id"] == "runner-rig":
            placed["transform"]["translation"] = list(RUNNER_AT)
            animator = placed["components"][0]
            animator.pop("state_machine", None)
            animator["binding"]["clip"] = resource_id(RUNNER_ID, "clip", CLIP)
        objects.append(placed)
    # The Mannequin, placed as the editor places a model, playing its copy.
    rig = "mannequin-rig"
    all_nodes = nodes()
    ids = {name: f"{rig}-{name.lower().replace('_', '-')}" for name, *_ in all_nodes}
    objects.append(obj(rig, "Mannequin", transform(MANNEQUIN_AT), [{
        "id": f"{rig}-animator", "enabled": True, "type": "animator",
        "binding": {"clip": resource_id(MODEL_ID, "clip", f"{CLIP} (Runner)"), "looping": True,
                    "targets": {path_of(name): ids[name] for name, *_ in all_nodes}},
    }]))
    for name, parent, translation, rotation, shape in all_nodes:
        components = []
        if shape:
            components.append({"id": f"{ids[name]}-mesh", "enabled": True, "type": "mesh_renderer",
                               "geometry": {"type": "imported",
                                            "asset": resource_id(MODEL_ID, "mesh", path_of(name))},
                               "tint": [1.0, 1.0, 1.0, 1.0],
                               "material": f"{rig}-{material_of(name).lower()}"})
        objects.append(obj(ids[name], name, transform(f32(translation), f32(euler(rotation))),
                           components, parent=ids[parent] if parent else rig))
    materials = copy.deepcopy(wave["materials"])
    for name, color in MATERIALS.items():
        materials[f"{rig}-{name.lower()}"] = {
            "name": name, "tint": color, "filter": "linear", "address": "repeat",
            "response": {"type": "dielectric", "roughness": 0.75}}
    return {"format": "rot-scene", "format_version": 23, "scene": {
        "id": "retarget", "objects": objects, "materials": materials,
        "background": wave["background"], "ambient": wave["ambient"],
        "gameplay_camera": "camera-camera"}}


def main():
    assets = HERE / "Assets"
    (assets / "Mannequin.glb").write_bytes(glb())
    (assets / "Mannequin.glb.rotmeta").write_text(
        json.dumps({"id": MODEL_ID, "retarget_from": [RUNNER_ID]}, indent=2) + "\n")
    (HERE / "retarget.scene.json").write_text(json.dumps(scene(), indent=2) + "\n")


if __name__ == "__main__":
    main()
