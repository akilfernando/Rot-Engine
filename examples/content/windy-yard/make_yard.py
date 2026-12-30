#!/usr/bin/env python3
"""Build the Windy Yard sample: a dummy whose arm a ball knocks loose while
it goes on marching, and a fan that blows grass, smoke and leaves.

Writes Assets/Dummy.glb, whose bones have one clip and no mesh, the
.rotmeta files, windy-yard.scene.json and .rot-project.json. Standard library
only. Run it again after changing it:

    python3 examples/content/windy-yard/make_yard.py
"""
import hashlib
import json
import math
import pathlib
import random
import struct

HERE = pathlib.Path(__file__).resolve().parent
MODEL_ID = "windy-yard-dummy"
SCENE_ID = "windy-yard"
STEPS = 24
SECONDS = 1.0

WOOD, JOINT, CLOTH = [0.78, 0.58, 0.36, 1.0], [0.5, 0.34, 0.2, 1.0], [0.72, 0.26, 0.2, 1.0]
RED, METAL, LEAF = [0.85, 0.2, 0.15, 1.0], [0.55, 0.6, 0.66, 1.0], [0.8, 0.45, 0.12, 1.0]

# Name, parent, place under the parent, length and radius of its limb, which
# way the limb points and the mass of its body. The dummy faces +Z.
UP, DOWN = 1, -1
BONES = [
    ("Hips", None, (0.0, 0.92, 0.0), 0.16, 0.13, UP, 8.0),
    ("Chest", "Hips", (0.0, 0.16, 0.0), 0.42, 0.15, UP, 12.0),
    ("Head", "Chest", (0.0, 0.5, 0.0), 0.2, 0.12, UP, 3.0),
]
for side, x in (("Left", 1), ("Right", -1)):
    BONES += [
        (f"{side} Arm", "Chest", (0.24 * x, 0.36, 0.0), 0.3, 0.055, DOWN, 1.6),
        (f"{side} Forearm", f"{side} Arm", (0.0, -0.3, 0.0), 0.3, 0.045, DOWN, 1.0),
        (f"{side} Thigh", "Hips", (0.1 * x, 0.0, 0.0), 0.42, 0.075, DOWN, 4.0),
        (f"{side} Shin", f"{side} Thigh", (0.0, -0.42, 0.0), 0.42, 0.06, DOWN, 2.5),
    ]
# How far each Joint turns, in radians. A Hinge bends about X.
BALL = {"Chest": 0.4, "Head": 0.6, "Arm": 1.6, "Thigh": 1.0}
HINGE = {"Forearm": [-2.4, 0.05], "Shin": [-0.05, 2.4]}
PARENT = {bone[0]: bone[1] for bone in BONES}
PLACE = {bone[0]: bone[2] for bone in BONES}


def march(t):
    """Each bone's turn about X in degrees, and the height of the hips."""
    wave = lambda by=0.0: math.sin(2 * math.pi * (t + by))
    lift = lambda by: max(0.0, wave(by))
    return {
        "Chest": 3.0 + wave(0.1) * 1.5, "Head": -3.0,
        "Left Arm": 26 * wave(), "Left Forearm": -24 - 10 * wave(),
        "Right Arm": -26 * wave(), "Right Forearm": -24 + 10 * wave(),
        "Left Thigh": -46 * lift(0.5), "Left Shin": 62 * lift(0.5),
        "Right Thigh": -46 * lift(0.0), "Right Shin": 62 * lift(0.0),
    }, 0.015 * abs(wave())


def path_of(name):
    return f"{path_of(PARENT[name])}/{name}" if PARENT[name] else name


def slug(name):
    return "dummy-" + name.lower().replace(" ", "-")


def glb():
    """A model of the bones alone, with the March clip."""
    data, views, accessors = bytearray(), [], []

    def add(values, kind, **limits):
        views.append({"buffer": 0, "byteOffset": len(data), "byteLength": 4 * sum(map(len, values))})
        for value in values:
            data.extend(struct.pack(f"<{len(value)}f", *value))
        accessors.append({"bufferView": len(views) - 1, "componentType": 5126, "count": len(values), "type": kind, **limits})
        return len(accessors) - 1

    names = [bone[0] for bone in BONES]
    nodes = []
    for name in names:
        below = [names.index(bone) for bone in names if PARENT[bone] == name]
        nodes.append({"name": name, "translation": PLACE[name], **({"children": below} if below else {})})
    times = [[SECONDS * step / STEPS] for step in range(STEPS + 1)]
    time = add(times, "SCALAR", min=times[0], max=times[-1])
    poses = [march(step / STEPS % 1) for step in range(STEPS + 1)]
    x, y, z = PLACE["Hips"]
    tracks = [("Hips", "translation", "VEC3", [[x, y + lift, z] for _, lift in poses])]
    for name in poses[0][0]:
        turns = [math.radians(turns[name]) / 2 for turns, _ in poses]
        tracks.append((name, "rotation", "VEC4", [[math.sin(half), 0.0, 0.0, math.cos(half)] for half in turns]))
    channels, samplers = [], []
    for name, target, kind, values in tracks:
        samplers.append({"input": time, "output": add(values, kind), "interpolation": "LINEAR"})
        channels.append({"sampler": len(samplers) - 1, "target": {"node": names.index(name), "path": target}})
    text = json.dumps({
        "asset": {"version": "2.0", "generator": "Rot make_yard.py"}, "scene": 0,
        "scenes": [{"nodes": [0]}], "nodes": nodes,
        "animations": [{"name": "March", "channels": channels, "samplers": samplers}],
        "buffers": [{"byteLength": len(data)}], "bufferViews": views, "accessors": accessors,
    }, separators=(",", ":")).encode()
    text += b" " * (-len(text) % 4)
    body = struct.pack("<I4s", len(text), b"JSON") + text + struct.pack("<I4s", len(data), b"BIN\0") + bytes(data)
    return struct.pack("<4sII", b"glTF", 2, 12 + len(body)) + body


def clip_id(name):
    """The ID the importer gives a model's clip (rot-assets glb::resource_id)."""
    return "glb-clip-" + hashlib.sha256(f"{MODEL_ID}/clip/{name}".encode()).hexdigest()


def node(key, name, components=(), at=(0.0, 0.0, 0.0), turn=(0.0, 0.0, 0.0), scale=(1.0, 1.0, 1.0), parent=None):
    return {"id": key, "name": name, "enabled": True, "parent": parent,
            "transform": {"translation": list(at), "rotation": list(turn), "scale": list(scale)},
            "components": [{"id": f"{key}-{part['type'].replace('_', '-')}", "enabled": True, **part} for part in components]}


def mesh(tint, shape=None, **fields):
    geometry = {"type": "primitive", "shape": shape} if shape else {"type": "cube"}
    return {"type": "mesh_renderer", "geometry": geometry, "tint": tint, **fields}


def collider(shape, offset=(0.0, 0.0, 0.0), **fields):
    return {"type": "collider", "role": "blocker", "offset": list(offset), "shape": shape, **fields}


def box(*half):
    return {"type": "box", "half_extents": list(half)}


def script(key, source, **properties):
    values = {name: {"type": "object_ref", "value": value} for name, value in properties.items()}
    return {"type": "script", "source_kind": "asset",
            "binding": {"object_id": key, "source_id": source, "enabled": True, "properties": values}}


def dummy():
    """The dummy's objects: each bone, and a limb under it to see."""
    animator = {"type": "animator", "binding": {
        "clip": clip_id("March"), "looping": True,
        "targets": {path_of(name): slug(name) for name in PARENT}}}
    # Side on to the camera, with its right arm near it.
    objects = [node("dummy", "Dummy", [animator], (2.6, 0.0, 0.0), (0.0, math.pi / 2, 0.0))]
    for name, parent, place, length, radius, way, mass in BONES:
        middle = (0.0, way * length / 2, 0.0)
        parts = [collider({"type": "capsule", "radius": radius, "height": max(length, 2 * radius)}, middle),
                 {"type": "rigid_body", "body_type": "kinematic", "mass": mass, "linear_damping": 0.05, "angular_damping": 0.8}]
        if parent:
            kind = name.split()[-1]
            joint = {"type": "joint", "connected_body": slug(parent), "axis": [1.0, 0.0, 0.0],
                     "connected_anchor": list(place)}
            if kind in HINGE:
                joint |= {"kind": "hinge", "limits": HINGE[kind]}
            else:
                joint |= {"kind": "ball", "limits": [-BALL[kind], BALL[kind]]}
            parts.append(joint)
        objects.append(node(slug(name), name, parts, place, parent=slug(parent) if parent else "dummy"))
        look = CLOTH if name in ("Hips", "Chest") else WOOD
        if name == "Head":
            objects.append(node(slug(name) + "-shape", "Shape", [mesh(look, "sphere")], (0.0, 0.1, 0.0),
                                scale=(0.24, 0.3, 0.26), parent=slug(name)))
            continue
        # A capsule is 2 high and 1 across at scale 1.
        objects.append(node(slug(name) + "-shape", "Shape", [mesh(look, "capsule")], middle,
                            scale=(2 * radius, max(length, radius) / 2 + radius / 2, 2 * radius), parent=slug(name)))
        if way == DOWN:
            objects.append(node(slug(name) + "-joint", "Joint Ball", [mesh(JOINT, "sphere")],
                                scale=(2.3 * radius,) * 3, parent=slug(name)))
    return objects


def fan():
    """A fan that faces +X, and the wind in front of it."""
    # The zone blows along its own -Z: a quarter turn to the right.
    right = (0.0, -math.pi / 2, 0.0)
    wind = {"type": "wind_zone", "shape": "box", "size": [3.0, 3.2, 8.0], "strength": 1.2, "gusts": 0.35, "speed": 0.8, "falloff": 0.4}
    objects = [
        node("fan", "Fan", [], (-5.6, 1.2, -0.4)),
        node("fan-post", "Post", [mesh(METAL, "cylinder")], (-0.15, -0.65, 0.0), scale=(0.14, 0.55, 0.14), parent="fan"),
        node("fan-blades", "Blades", [mesh(METAL, "sphere"), script("fan-blades", "windy-yard-fan", wind="fan-wind")],
             scale=(0.24, 0.24, 0.24), parent="fan"),
        node("fan-wind", "Fan Wind", [wind], (4.1, 0.1, 0.0), right, parent="fan"),
    ]
    for index in range(4):
        turn = index * math.pi / 2
        objects.append(node(f"fan-blade-{index + 1}", f"Blade {index + 1}", [mesh(RED)],
                            (0.0, 1.9 * math.cos(turn), 1.9 * math.sin(turn)), (turn, 0.35, 0.0),
                            (0.12, 3.2, 1.1), parent="fan-blades"))
    return objects


def scene():
    grass = random.Random(299)
    blades = [[round(value, 3) for value in (grass.uniform(-3.2, 1.6), 0.5, grass.uniform(-1.9, -0.7), grass.uniform(0, 3.1), grass.uniform(0.6, 1.2))]
              for _ in range(260)]
    # In the group's space, which is thinner and flatter than the world.
    size = (0.05, 0.6, 0.05)
    blades = [[round(x / size[0], 2), y, round(z / size[2], 2), turn, by] for x, y, z, turn, by in blades]
    smoke = {"type": "particle_system", "max_particles": 260, "start_lifetime": [2.6, 3.6], "start_speed": [0.5, 0.9],
             "start_size": [0.16, 0.26], "start_color": [0.86, 0.87, 0.9, 0.5], "force": [0.0, 1.1, 0.0], "drag": 1.6,
             "wind": 0.5, "simulation_space": "world", "emission_rate": 46.0,
             "shape": {"type": "cone", "angle_degrees": 8.0, "radius": 0.08},
             "color_over_lifetime": [{"time": 0.0, "color": [1.0, 1.0, 1.0, 0.0]}, {"time": 0.12, "color": [1.0, 1.0, 1.0, 1.0]},
                                     {"time": 1.0, "color": [1.0, 1.0, 1.0, 0.0]}],
             "size_over_lifetime": [0.7, 3.2]}
    objects = [
        node("camera", "Camera", [{"type": "camera", "view": {"type": "transform_perspective", "vertical_fov_degrees": 42.0}}],
             (-0.6, 2.1, 7.7), (-0.16, 0.0, 0.0)),
        node("sun", "Sun", [{"type": "light", "color": [1.0, 0.96, 0.88], "intensity": 1.0,
                              "kind": {"type": "directional", "shadow": {"enabled": True, "quality": "standard", "depth_bias_texels": 0.8, "normal_bias_texels": 0.7}}}],
             turn=(-0.9, -0.5, 0.0)),
        node("ground", "Ground", [mesh([0.36, 0.42, 0.26, 1.0]), collider(box(0.5, 0.5, 0.5))], (0.0, -0.5, 0.0), scale=(30.0, 1.0, 14.0)),
        *dummy(),
        node("thrower", "Thrower", [script("thrower", "windy-yard-thrower", ball="ball", target="thrower-target")], (7.6, 1.5, 0.25)),
        node("thrower-target", "Target", [], (2.65, 1.22, 0.25)),
        node("ball", "Ball", [collider({"type": "sphere", "radius": 0.13}),
                              {"type": "rigid_body", "body_type": "dynamic", "mass": 0.8, "linear_damping": 0.0, "angular_damping": 0.4},
                              script("ball", "windy-yard-ball-hit", dummy="dummy", arm="dummy-right-arm")],
             (7.6, 0.13, 0.25)),
        node("ball-shape", "Shape", [mesh(RED, "sphere")], scale=(0.26, 0.26, 0.26), parent="ball"),
        *fan(),
        node("grass", "Grass", [{"type": "foliage", "material": "grass", "placements": blades, "wind_response": 0.6}], scale=size),
        node("brazier", "Brazier", [mesh([0.2, 0.2, 0.23, 1.0], "cylinder"), collider(box(0.5, 1.0, 0.5))],
             (-3.7, 0.3, 0.45), scale=(0.42, 0.3, 0.42)),
        node("smoke", "Smoke", [smoke], (-3.7, 0.62, 0.45)),
        node("leaves", "Leaves", [script("leaves", "windy-yard-leaves")], (-4.2, 2.3, -0.2)),
    ]
    for index in range(10):
        body = {"type": "rigid_body", "body_type": "dynamic", "mass": 0.02, "gravity_scale": 0.35, "linear_damping": 1.4,
                "angular_damping": 0.6, "wind": 0.8}
        objects.append(node(f"leaf-{index + 1}", f"Leaf {index + 1}", [collider(box(0.07, 0.012, 0.05)), body],
                            ((index * 0.7) % 2, 0.0, (index * 0.45) % 1.6), parent="leaves"))
        objects.append(node(f"leaf-{index + 1}-shape", "Shape", [mesh(LEAF)], scale=(0.14, 0.024, 0.1), parent=f"leaf-{index + 1}"))
    return {"id": SCENE_ID, "objects": objects, "background": [0.5, 0.68, 0.82], "gameplay_camera": "camera-camera",
            # A breeze everywhere, which the fan's wind adds to.
            "wind": {"direction": 0.0, "strength": 0.08, "speed": 0.3},
            "materials": {"grass": {"name": "Grass", "tint": [0.3, 0.5, 0.16], "filter": "linear", "address": "repeat",
                                    "response": {"type": "dielectric", "roughness": 0.9}}}}


def write(name, value):
    (HERE / name).write_text(json.dumps(value, indent=2) + "\n")


def main():
    (HERE / "Assets" / "Dummy.glb").write_bytes(glb())
    write("Assets/Dummy.glb.rotmeta", {"id": MODEL_ID})
    for name in ("ball_hit", "thrower", "fan", "leaves"):
        write(f"Assets/{name}.lua.rotmeta", {"id": f"windy-yard-{name.replace('_', '-')}"})
    write("windy-yard.scene.json", {"format": "rot-scene", "format_version": 23, "joints_follow_owner": True, "scene": scene()})
    # A game keeps its identity when the rest is written again.
    held = HERE / ".rot-project.json"
    held = json.loads(held.read_text()) if held.exists() else {}
    write(".rot-project.json", {
        **{key: held[key] for key in ["game_identity"] if key in held},
        "startup_scene": {"file": "windy-yard.scene.json", "scene_id": SCENE_ID},
        "scenes_in_build": [{"file": "windy-yard.scene.json", "scene_id": SCENE_ID}],
        "player": {"title": "Windy Yard", "product_version": "1.0.0"}})


if __name__ == "__main__":
    main()
