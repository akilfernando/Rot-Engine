"""Write the FBX and GLB twin fixtures in crates/rot-assets/tests/fixtures/fbx/.

Run only in Blender's background mode, never with a window:

    blender -b --factory-startup --python scripts/make_fbx_fixtures.py

Each scene is built from code, so the files can be regenerated. The Blender
version and the exporter settings are written to README.md beside them.
Name scenes after `--` to rewrite only those, for example `-- skinned_arm`;
the other fixtures keep their bytes.
"""

import math
import os
import struct
import sys
import zlib

import bpy
import mathutils

OUT = os.path.join(
    os.path.dirname(os.path.dirname(os.path.abspath(__file__))),
    "crates",
    "rot-assets",
    "tests",
    "fixtures",
    "fbx",
)
LIMIT = 60 * 1024
# Blender writes translation, rotation and scale curves for every bone in
# every stack: about 60 KB for the animated arm's two short clips, keyed at
# every frame.
ANIMATED_LIMIT = 96 * 1024

# Y up in metres: FBX unit scale 100 (metres) with no scaling on the roots.
FBX_Y_UP_METRES = dict(
    axis_up="Y",
    axis_forward="-Z",
    apply_scale_options="FBX_SCALE_UNITS",
)
# Z up in centimetres: FBX unit scale 1 (centimetres); Blender scales the
# root objects by 100 to keep their size.
FBX_Z_UP_CENTIMETRES = dict(
    axis_up="Z",
    axis_forward="Y",
    apply_scale_options="FBX_SCALE_NONE",
)
FBX_COMMON = dict(
    use_selection=False,
    object_types={"ARMATURE", "EMPTY", "MESH"},
    use_mesh_modifiers=False,
    mesh_smooth_type="OFF",
    bake_anim=False,
    add_leaf_bones=False,
    path_mode="COPY",
    embed_textures=True,
)
GLB_COMMON = dict(
    export_format="GLB",
    export_yup=True,
    export_apply=False,
    export_animations=False,
    export_materials="EXPORT",
)
# Animated scenes: every NLA track becomes one FBX stack and one glTF
# animation of the same name, both sampled at every frame with linear keys.
FBX_ANIMATION = dict(
    bake_anim=True,
    bake_anim_use_all_bones=False,
    bake_anim_use_nla_strips=True,
    bake_anim_use_all_actions=False,
    bake_anim_force_startend_keying=True,
    bake_anim_step=1.0,
    bake_anim_simplify_factor=0.0,
)
GLB_ANIMATION = dict(
    export_animations=True,
    export_animation_mode="NLA_TRACKS",
    export_force_sampling=True,
    export_frame_step=1,
    export_optimize_animation_size=False,
    export_anim_slide_to_zero=True,
)


def reset():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    scene = bpy.context.scene
    scene.unit_settings.system = "METRIC"
    scene.unit_settings.scale_length = 1.0


def material(name, color, roughness=0.5):
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    bsdf = mat.node_tree.nodes["Principled BSDF"]
    bsdf.inputs["Base Color"].default_value = (*color, 1.0)
    bsdf.inputs["Roughness"].default_value = roughness
    bsdf.inputs["Metallic"].default_value = 0.0
    return mat


def png_bytes(size, pixel):
    """A plain 8-bit RGB PNG: no colour-profile chunks, which Rot refuses."""
    rows = b"".join(
        b"\0" + bytes(round(255 * c) for x in range(size) for c in pixel(x, y)[:3])
        for y in range(size)
    )

    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

    header = struct.pack(">IIBBBBB", size, size, 8, 2, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(rows, 9))
        + chunk(b"IEND", b"")
    )


def generated_image(name, size, pixel, non_color=False):
    # Load and pack a file this script writes, so the packed bytes are the
    # plain PNG above. The file is removed once Blender holds the bytes.
    path = os.path.join(OUT, name + ".png")
    with open(path, "wb") as file:
        file.write(png_bytes(size, pixel))
    image = bpy.data.images.load(path)
    image.pack()
    os.remove(path)
    if non_color:
        image.colorspace_settings.name = "Non-Color"
    return image


def textured_cube():
    reset()
    bpy.ops.mesh.primitive_cube_add(size=1.0, location=(0.5, 0.25, -1.0))
    cube = bpy.context.object
    cube.name = "Crate"
    mat = material("Crate Paint", (0.9, 0.8, 0.7), 0.4)
    tree = mat.node_tree
    bsdf = tree.nodes["Principled BSDF"]
    checker = generated_image(
        "checker",
        8,
        lambda x, y: (0.9, 0.5, 0.1, 1.0) if (x + y) % 2 else (0.1, 0.2, 0.8, 1.0),
    )
    base = tree.nodes.new("ShaderNodeTexImage")
    base.image = checker
    tree.links.new(base.outputs["Color"], bsdf.inputs["Base Color"])
    bumps = generated_image(
        "bumps",
        4,
        lambda x, y: (0.5 + 0.1 * (x % 2), 0.5, 1.0, 1.0),
        non_color=True,
    )
    normal_image = tree.nodes.new("ShaderNodeTexImage")
    normal_image.image = bumps
    normal_map = tree.nodes.new("ShaderNodeNormalMap")
    tree.links.new(normal_image.outputs["Color"], normal_map.inputs["Color"])
    tree.links.new(normal_map.outputs["Normal"], bsdf.inputs["Normal"])
    cube.data.materials.append(mat)


def empty(name, location, rotation_deg, scale, parent=None):
    obj = bpy.data.objects.new(name, None)
    bpy.context.scene.collection.objects.link(obj)
    obj.location = location
    obj.rotation_euler = [math.radians(a) for a in rotation_deg]
    obj.scale = scale
    if parent is not None:
        obj.parent = parent
    return obj


def mesh_child(name, location, rotation_deg, scale, parent, mat, size=0.5):
    bpy.ops.mesh.primitive_cube_add(size=size)
    obj = bpy.context.object
    obj.name = name
    obj.data.materials.append(mat)
    obj.parent = parent
    obj.location = location
    obj.rotation_euler = [math.radians(a) for a in rotation_deg]
    obj.scale = scale
    return obj


def hierarchy():
    reset()
    paint = material("Frame Paint", (0.2, 0.6, 0.3), 0.6)
    trim = material("Trim", (0.7, 0.1, 0.1), 0.3)
    rig = empty("Rig", (1.0, 2.0, 0.5), (0.0, 0.0, 30.0), (2.0, 2.0, 2.0))
    arm = empty("Arm", (0.5, 0.0, 0.25), (15.0, -20.0, 40.0), (0.5, 0.5, 0.5), rig)
    mesh_child("Hand", (0.0, 1.0, 0.0), (10.0, 0.0, -35.0), (1.0, 2.0, 0.5), arm, paint)
    mesh_child("Base", (-0.5, 0.0, -0.25), (0.0, 45.0, 0.0), (1.5, 1.0, 1.0), rig, trim)
    # An object whose parent inverse is not identity: Blender bakes the
    # offset into the exported local transform, like a pivoted child.
    offset = mesh_child("Offset", (0.25, -0.5, 0.75), (0.0, 0.0, 60.0), (1.0, 1.0, 1.0), arm, trim)
    bpy.context.view_layer.update()
    offset.matrix_parent_inverse = (
        mathutils.Matrix.Translation((0.3, 0.2, -0.1))
        @ mathutils.Matrix.Rotation(math.radians(25.0), 4, "X")
    )


def quads_and_concave():
    reset()
    left = material("Left Paint", (0.95, 0.85, 0.2), 0.5)
    right = material("Right Paint", (0.15, 0.3, 0.9), 0.5)
    # A 2x1 grid of quads, then a concave arrow-shaped polygon (7 corners).
    verts = [
        (0, 0, 0), (1, 0, 0), (2, 0, 0),
        (0, 1, 0), (1, 1, 0), (2, 1, 0),
        (3.0, 0.0, 0), (4.0, 0.0, 0), (4.0, 0.3, 0), (4.6, 0.3, 0),
        (3.5, 1.2, 0), (2.4, 0.3, 0), (3.0, 0.3, 0),
    ]
    faces = [(0, 1, 4, 3), (1, 2, 5, 4), (6, 7, 8, 9, 10, 11, 12)]
    mesh = bpy.data.meshes.new("Panel")
    mesh.from_pydata(verts, [], faces)
    mesh.update()
    mesh.materials.append(left)
    mesh.materials.append(right)
    mesh.polygons[0].material_index = 0
    mesh.polygons[1].material_index = 1
    mesh.polygons[2].material_index = 1
    obj = bpy.data.objects.new("Panel", mesh)
    bpy.context.scene.collection.objects.link(obj)
    obj.location = (-1.0, 0.0, 0.5)
    obj.rotation_euler = (math.radians(70.0), 0.0, math.radians(10.0))


def skinned_arm():
    """A three-bone arm in a cylinder, with weights blended across joints."""
    reset()
    data = bpy.data.armatures.new("ArmRig")
    rig = bpy.data.objects.new("ArmRig", data)
    bpy.context.scene.collection.objects.link(rig)
    rig.location = (0.5, -0.25, 0.3)
    rig.rotation_euler = (0.0, 0.0, math.radians(20.0))
    bpy.context.view_layer.objects.active = rig
    bpy.ops.object.mode_set(mode="EDIT")
    heads = [(0.0, 0.0, 0.0), (1.0, 0.0, 0.05), (2.0, 0.0, 0.0), (2.6, 0.0, 0.0)]
    parent = None
    for index, name in enumerate(("Upper", "Fore", "Hand")):
        bone = data.edit_bones.new(name)
        bone.head = heads[index]
        bone.tail = heads[index + 1]
        bone.roll = math.radians(15.0 * index)
        if parent is not None:
            bone.parent = parent
            bone.use_connect = True
        parent = bone
    bpy.ops.object.mode_set(mode="OBJECT")

    # Rings along X from 0 to 2.6, twelve sides, radius 0.2, capped ends.
    rings, sides, radius, length = 14, 12, 0.2, 2.6
    verts = []
    for ring in range(rings):
        x = length * ring / (rings - 1)
        for side in range(sides):
            angle = 2 * math.pi * side / sides
            verts.append((x, radius * math.cos(angle), radius * math.sin(angle)))
    faces = []
    for ring in range(rings - 1):
        for side in range(sides):
            a = ring * sides + side
            b = ring * sides + (side + 1) % sides
            faces.append((a, b, b + sides, a + sides))
    faces.append(tuple(reversed(range(sides))))
    faces.append(tuple((rings - 1) * sides + side for side in range(sides)))
    mesh = bpy.data.meshes.new("ArmSkin")
    mesh.from_pydata(verts, [], faces)
    mesh.update()
    mesh.materials.append(material("Skin Paint", (0.8, 0.55, 0.4), 0.7))
    arm = bpy.data.objects.new("ArmSkin", mesh)
    bpy.context.scene.collection.objects.link(arm)
    arm.parent = rig
    arm.location = (0.1, 0.0, 0.0)

    # Each bone's weight falls off linearly over 0.35 either side of its
    # span, so vertices near a joint take two or three bones.
    spans = [(0.0, 1.0), (1.0, 2.0), (2.0, 2.6)]
    groups = [arm.vertex_groups.new(name=name) for name in ("Upper", "Fore", "Hand")]
    for index, (x, _, _) in enumerate(verts):
        raw = []
        for start, end in spans:
            outside = max(start - x, x - end, 0.0)
            raw.append(max(0.0, 1.0 - outside / 0.35))
        total = sum(raw)
        for group, weight in zip(groups, raw):
            if weight > 0.0:
                group.add([index], weight / total, "REPLACE")
    modifier = arm.modifiers.new("Armature", "ARMATURE")
    modifier.object = rig
    return rig


def nla_clip(rig, name, keys):
    """One action pushed to an NLA track named `name`, starting at frame 1.

    `keys` maps a frame to (data path, value) pairs keyed on the rig.
    """
    rig.animation_data_create()
    action = bpy.data.actions.new(name)
    rig.animation_data.action = action
    for frame, values in sorted(keys.items()):
        for path, value in values:
            owner, prop = rig, path
            if path.startswith("pose.bones"):
                bone, prop = path[len('pose.bones["'):].split('"].')
                owner = rig.pose.bones[bone]
            setattr(owner, prop, value)
            owner.keyframe_insert(prop, frame=frame)
    track = rig.animation_data.nla_tracks.new()
    track.name = name
    track.strips.new(name, 1, action)
    rig.animation_data.action = None


def animated_arm():
    """The skinned arm with two clips: a bend and a wave."""
    rig = skinned_arm()
    bpy.context.scene.render.fps = 30
    bpy.context.preferences.edit.keyframe_new_interpolation_type = "LINEAR"
    for bone in rig.pose.bones:
        bone.rotation_mode = "XYZ"
    rest = mathutils.Vector((0.5, -0.25, 0.3))
    deg = math.radians
    nla_clip(
        rig,
        "Bend",
        {
            # Blender resets properties another track animates, so the
            # object's location is keyed in both clips.
            1: [("location", rest),
                ('pose.bones["Upper"].rotation_euler', (0.0, 0.0, 0.0)),
                ('pose.bones["Fore"].rotation_euler', (0.0, 0.0, 0.0))],
            9: [('pose.bones["Upper"].rotation_euler', (deg(20), 0.0, deg(35))),
                 ('pose.bones["Fore"].rotation_euler', (0.0, deg(10), deg(80)))],
            25: [("location", rest),
                 ('pose.bones["Upper"].rotation_euler', (deg(-10), deg(15), deg(5))),
                 ('pose.bones["Fore"].rotation_euler', (0.0, 0.0, deg(20)))],
        },
    )
    nla_clip(
        rig,
        "Wave",
        {
            1: [("location", rest),
                ('pose.bones["Hand"].rotation_euler', (0.0, 0.0, 0.0)),
                ('pose.bones["Hand"].scale', (1.0, 1.0, 1.0)),
                ('pose.bones["Upper"].location', (0.0, 0.0, 0.0))],
            8: [('pose.bones["Hand"].rotation_euler', (deg(70), deg(-30), deg(45))),
                 ('pose.bones["Hand"].scale', (1.25, 1.25, 1.25))],
            16: [("location", rest + mathutils.Vector((0.4, 0.2, -0.1))),
                 ('pose.bones["Hand"].rotation_euler', (deg(-60), deg(25), deg(-40))),
                 ('pose.bones["Upper"].location', (0.0, 0.1, 0.05))],
            31: [("location", rest),
                 ('pose.bones["Hand"].rotation_euler', (deg(10), 0.0, deg(170))),
                 ('pose.bones["Hand"].scale', (1.0, 1.0, 1.0)),
                 ('pose.bones["Upper"].location', (0.0, 0.0, 0.0))],
        },
    )
    for bone in rig.pose.bones:
        bone.rotation_euler = (0.0, 0.0, 0.0)
        bone.location = (0.0, 0.0, 0.0)
        bone.scale = (1.0, 1.0, 1.0)
    rig.location = rest


def export(stem, fbx_settings, glb=True, animated=False):
    """Write `stem`.fbx and, unless the scene already has one, its GLB twin."""
    fbx = os.path.join(OUT, stem + ".fbx")
    paths = [fbx]
    fbx_options = {**FBX_COMMON, **fbx_settings}
    glb_options = dict(GLB_COMMON)
    if animated:
        fbx_options.update(FBX_ANIMATION)
        glb_options.update(GLB_ANIMATION)
    bpy.ops.export_scene.fbx(filepath=fbx, **fbx_options)
    if glb:
        paths.append(os.path.join(OUT, stem + ".glb"))
        bpy.ops.export_scene.gltf(filepath=paths[1], **glb_options)
    limit = ANIMATED_LIMIT if animated else LIMIT
    for path in paths:
        size = os.path.getsize(path)
        if size >= limit:
            sys.exit(f"{path} is {size} bytes; fixtures must stay under {limit}")
    return stem


def settings(options):
    """Exporter options in a stable order (sets are sorted)."""
    shown = (
        f"{key}={sorted(value) if isinstance(value, set) else value!r}"
        for key, value in sorted(options.items())
    )
    return ", ".join(shown)


# Each scene, its builder and its exports: (stem, FBX settings, GLB twin).
SCENES = [
    ("textured_cube", textured_cube, [("textured_cube", FBX_Y_UP_METRES, True)]),
    (
        "hierarchy",
        hierarchy,
        [
            ("hierarchy", FBX_Y_UP_METRES, True),
            # The same scene again; its reference is hierarchy.glb.
            ("hierarchy_z_up_cm", FBX_Z_UP_CENTIMETRES, False),
        ],
    ),
    ("quads_concave", quads_and_concave, [("quads_concave", FBX_Y_UP_METRES, True)]),
    (
        "skinned_arm",
        skinned_arm,
        [
            ("skinned_arm", FBX_Y_UP_METRES, True),
            # Its reference is skinned_arm.glb.
            ("skinned_arm_z_up_cm", FBX_Z_UP_CENTIMETRES, False),
        ],
    ),
    (
        "animated_arm",
        animated_arm,
        [
            ("animated_arm", FBX_Y_UP_METRES, True),
            # Its reference is animated_arm.glb.
            ("animated_arm_z_up_cm", FBX_Z_UP_CENTIMETRES, False),
        ],
    ),
]
ANIMATED = {"animated_arm"}


def main():
    os.makedirs(OUT, exist_ok=True)
    chosen = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else []
    unknown = set(chosen) - {name for name, _, _ in SCENES}
    if unknown:
        sys.exit(f"unknown scenes: {sorted(unknown)}")
    built = []
    written = []
    for name, build, exports in SCENES:
        written.extend(stem for stem, _, _ in exports)
        if chosen and name not in chosen:
            continue
        build()
        for stem, fbx_settings, glb in exports:
            built.append(export(stem, fbx_settings, glb, name in ANIMATED))
    with open(os.path.join(OUT, "README.md"), "w", encoding="utf-8") as readme:
        readme.write(
            "# FBX fixtures\n\n"
            "Generated by `scripts/make_fbx_fixtures.py` with Blender "
            f"{bpy.app.version_string}, run as\n"
            "`blender -b --factory-startup --python scripts/make_fbx_fixtures.py`.\n"
            "Do not edit these files by hand; change the script and rerun it.\n\n"
            "Each scene is exported twice: as binary FBX and as GLB, the reference.\n\n"
            "| Scene | FBX axes and units |\n| --- | --- |\n"
        )
        for stem in written:
            if stem.endswith("_z_up_cm"):
                twin = stem[: -len("_z_up_cm")] + ".glb"
                readme.write(f"| `{stem}` | Z up, centimetres; GLB twin `{twin}` |\n")
            else:
                readme.write(f"| `{stem}` | Y up, metres |\n")
        readme.write(
            "\nFBX settings: " + settings(FBX_COMMON)
            + ".\nGLB settings: " + settings(GLB_COMMON)
            + ".\n\nAnimated scenes (" + ", ".join(f"`{n}`" for n in sorted(ANIMATED))
            + ") add FBX settings: " + settings(FBX_ANIMATION)
            + ". They add GLB settings: " + settings(GLB_ANIMATION)
            + ".\n"
        )
    print("wrote", ", ".join(built))


main()
