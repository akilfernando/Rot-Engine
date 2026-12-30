#!/usr/bin/env python3
"""Build the Surface Layers sample: a brick wall with and without its height
map, and a car body and a table top with and without a clear coat.

Writes the pictures, their sidecars and layers.scene.json next to this file.
Assets/walk.lua is written by hand. Standard library only; every picture is
drawn here and has no other source. Run it again after a change:

    python3 examples/content/surface-layers/make_sample.py
"""
import json
import math
import struct
import zlib
from pathlib import Path

HERE = Path(__file__).resolve().parent
ASSETS = HERE / "Assets"
IDS = {
    "bricks.png": ("asset-52b1c80e94d7a36f1e0c8b21", "base_color_srgb"),
    "bricks-height.png": ("asset-52b1c80e94d7a36f1e0c8b22", "data_linear"),
    "bricks-normal.png": ("asset-52b1c80e94d7a36f1e0c8b23", "normal_linear"),
    "wood.png": ("asset-52b1c80e94d7a36f1e0c8b24", "base_color_srgb"),
    "varnish.png": ("asset-52b1c80e94d7a36f1e0c8b25", "data_linear"),
    "walk.lua": ("asset-52b1c80e94d7a36f1e0c8b26", None),
}
SIZE = 256  # pixels on each side of a picture
COURSES, BRICKS = 8, 4  # in one square metre
JOINT = 0.09  # of a course


def png(name, pixel):
    """Write an 8-bit RGB PNG; pixel(u, v) returns three floats in 0..1,
    with v down the picture."""
    rows = bytearray()
    for y in range(SIZE):
        rows.append(0)
        for x in range(SIZE):
            color = pixel((x + 0.5) / SIZE, (y + 0.5) / SIZE)
            rows.extend(round(max(0.0, min(1.0, c)) * 255) for c in color)

    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

    (ASSETS / name).write_bytes(
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", SIZE, SIZE, 8, 2, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(bytes(rows), 9))
        + chunk(b"IEND", b"")
    )


def smooth(low, high, value):
    at = max(0.0, min(1.0, (value - low) / (high - low)))
    return at * at * (3.0 - 2.0 * at)


def ripple(u, v, seed):
    """Slow bumps that repeat with the picture, about -1 to 1."""
    turn = 2.0 * math.pi
    return 0.5 * math.sin(turn * (3 * u + 2 * v) + seed) + 0.5 * math.sin(
        turn * (2 * u - 5 * v) + 2.3 * seed
    )


def brick(u, v):
    """The brick at a point: its number and how far in from its edge the
    point is, 0 at the middle of the joint and 1 on the face."""
    course = int(v * COURSES) % COURSES
    along = u * BRICKS + 0.5 * (course % 2)
    column = int(along) % BRICKS
    down = v * COURSES % 1.0
    # Both distances in courses; a brick is twice as long as it is high.
    edge = min(along % 1.0, 1.0 - along % 1.0) * COURSES / BRICKS
    edge = min(edge, down, 1.0 - down)
    return course * BRICKS + column, smooth(JOINT * 0.5, JOINT * 1.5, edge)


def height(u, v):
    number, face = brick(u % 1.0, v % 1.0)
    # Each brick sits a little differently, and none is quite flat.
    proud = 0.88 + 0.08 * math.sin(number * 2.4) + 0.04 * ripple(u, v, number)
    return 0.05 + (proud - 0.05) * face


def bricks(u, v):
    number, face = brick(u, v)
    shade = 1.0 + 0.16 * math.sin(number * 5.1) + 0.08 * ripple(u, v, number)
    clay = (0.62 * shade, 0.29 * shade, 0.21 * shade)
    mortar = 0.63 + 0.04 * ripple(u, v, 1.0)
    return tuple(mortar + (c - mortar) * face for c in clay)


def bricks_normal(u, v):
    step = 1.0 / SIZE
    # Metres of height over metres along the wall; Height is 0.03 there.
    right = (height(u + step, v) - height(u - step, v)) * 0.03 / (2.0 * step)
    down = (height(u, v + step) - height(u, v - step)) * 0.03 / (2.0 * step)
    normal = (-right, down, 1.0)
    length = math.sqrt(sum(c * c for c in normal))
    return tuple(0.5 + 0.5 * c / length for c in normal)


def wood(u, v):
    bend = v + 0.02 * math.sin(2.0 * math.pi * u) + 0.01 * ripple(u, v, 0.7)
    ring = 0.5 + 0.5 * math.sin(2.0 * math.pi * 7.0 * bend + 1.5 * ripple(u, v, 2.0))
    tone = 0.75 + 0.25 * ring
    return (0.55 * tone, 0.34 * tone, 0.19 * tone)


def varnish(u, v):
    """Red is the coat, green its roughness: worn through where a plate
    stood, and dull around it."""
    away = math.hypot(u - 0.36, v - 0.5)
    ring = 1.0 - smooth(0.02, 0.045, abs(away - 0.2))
    worn = ring * (0.75 + 0.25 * ripple(u, v, 3.0))
    return (1.0 - worn, min(1.0, 0.35 + 0.6 * ring), 0.0)


def entity(name, components, at, turn=(0, 0, 0), scale=(1, 1, 1)):
    key = name.lower().replace(" ", "-")
    for kind, component in zip(["", "-2"], components):
        component["id"] = f"{key}-{component['type'].replace('_', '-')}{kind}"
    return {
        "id": key,
        "name": name,
        "enabled": True,
        "parent": None,
        "transform": {
            "translation": [float(c) for c in at],
            "rotation": [float(c) for c in turn],
            "scale": [float(c) for c in scale],
        },
        "components": [
            {"id": c.pop("id"), "enabled": True, "type": c.pop("type"), **c}
            for c in components
        ],
    }


def mesh(material, shape=None):
    geometry = {"type": "primitive", "shape": shape} if shape else {"type": "cube"}
    return {
        "type": "mesh_renderer",
        "geometry": geometry,
        "tint": [1.0] * 4,
        "material": material,
    }


def material(name, tint, roughness, **fields):
    return {
        "name": name,
        "tint": tint,
        **fields,
        "filter": "linear",
        "address": "repeat",
        "response": {"type": "dielectric", "roughness": roughness},
    }


def scene():
    ids = {name: key for name, (key, _) in IDS.items()}
    white = [1.0] * 3
    wall = {
        "base_color_texture": ids["bricks.png"],
        "normal_texture": ids["bricks-normal.png"],
    }
    tiling = {"uv_tiling": [3.0, 2.0]}
    paint = {"metallic": 0.7}
    top = {"base_color_texture": ids["wood.png"]}
    materials = {
        "bricks-flat": material("Bricks", white, 0.9, **wall, **tiling),
        "bricks-height": material(
            "Bricks with Height",
            white,
            0.9,
            **wall,
            height_texture=ids["bricks-height.png"],
            height=0.03,
            **tiling,
        ),
        "paint-bare": material("Car Paint", [0.42, 0.03, 0.03], 0.55, **paint),
        "paint-coated": material(
            "Coated Car Paint",
            [0.42, 0.03, 0.03],
            0.55,
            **paint,
            coat=1.0,
            coat_roughness=0.08,
        ),
        "wood-bare": material("Oak", white, 0.8, **top),
        "wood-varnished": material(
            "Varnished Oak",
            white,
            0.8,
            **top,
            coat=1.0,
            coat_roughness=0.4,
            coat_texture=ids["varnish.png"],
            coat_roughness_texture=ids["varnish.png"],
        ),
        "ground": material("Ground", [0.36, 0.35, 0.33], 0.95),
        "rubber": material("Rubber", [0.03, 0.03, 0.035], 0.85),
    }
    objects = [
        entity(
            "Camera",
            [
                {
                    "type": "camera",
                    "view": {
                        "type": "transform_perspective",
                        "vertical_fov_degrees": 48.0,
                    },
                },
                {
                    "type": "script",
                    "binding": {
                        "object_id": "camera",
                        "source_id": ids["walk.lua"],
                        "enabled": True,
                        "properties": {
                            "reach": {"type": "number", "value": 1.8},
                            "seconds": {"type": "number", "value": 9.0},
                        },
                    },
                    "source_kind": "asset",
                },
            ],
            (0, 1.75, 4.6),
            (-0.2, 0, 0),
        ),
        entity(
            "Sun",
            [
                {
                    "type": "light",
                    "color": [1.0, 0.95, 0.86],
                    "intensity": 2.6,
                    "kind": {
                        "type": "directional",
                        "shadow": {
                            "enabled": True,
                            "quality": "standard",
                            "depth_bias_texels": 0.5,
                            "normal_bias_texels": 1.0,
                        },
                    },
                }
            ],
            (0, 5, 0),
            (-0.75, 0.75, 0),
        ),
        entity("Ground", [mesh("ground")], (0, -0.1, 1), scale=(12, 0.2, 9)),
    ]
    for side, x, bricks_, paint_, wood_ in [
        ("Left", -1.65, "bricks-height", "paint-coated", "wood-varnished"),
        ("Right", 1.65, "bricks-flat", "paint-bare", "wood-bare"),
    ]:
        objects += [
            entity(
                f"{side} Wall",
                [mesh(bricks_)],
                (x, 1.0, -1.0),
                (0, 0.6 if x < 0 else -0.6, 0),
                (3.0, 2.0, 0.24),
            ),
            entity(
                f"{side} Car Body",
                [mesh(paint_, "sphere")],
                (x * 1.05, 0.5, 0.45),
                scale=(1.9, 0.5, 0.8),
            ),
            entity(
                f"{side} Car Cabin",
                [mesh(paint_, "sphere")],
                (x * 1.05, 0.72, 0.45),
                scale=(1.0, 0.55, 0.62),
            ),
            entity(
                f"{side} Table Top",
                [mesh(wood_)],
                (x * 0.62, 0.62, 2.1),
                scale=(1.3, 0.05, 0.8),
            ),
            entity(
                f"{side} Table Leg",
                [mesh("rubber", "cylinder")],
                (x * 0.62, 0.3, 2.1),
                scale=(0.14, 0.3, 0.14),
            ),
        ]
        for name, away in (("Front", -0.5), ("Rear", 0.5)):
            objects.append(
                entity(
                    f"{side} {name} Wheel",
                    [mesh("rubber", "cylinder")],
                    (x * 1.05 + away, 0.2, 0.7),
                    (1.5708, 0, 0),
                    (0.4, 0.08, 0.4),
                )
            )
    return {
        "format": "rot-scene",
        "format_version": 23,
        "scene": {
            "id": "surface-layers",
            "objects": objects,
            "materials": dict(sorted(materials.items())),
            "display": {"type": "surface_hdr", "exposure_stops": 0.0},
            "background": [0.05, 0.06, 0.08],
            "sky": {
                "zenith": [0.1, 0.26, 0.62],
                "horizon": [0.62, 0.72, 0.84],
                "ground": [0.16, 0.14, 0.12],
                "intensity": 0.8,
                "show_backdrop": True,
            },
            "ambient": {"color": [1.0, 1.0, 1.0], "intensity": 0.05},
            "gameplay_camera": "camera-camera",
        },
    }


def main():
    png("bricks.png", bricks)
    png("bricks-height.png", lambda u, v: (height(u, v),) * 3)
    png("bricks-normal.png", bricks_normal)
    png("wood.png", wood)
    png("varnish.png", varnish)
    for name, (key, role) in IDS.items():
        sidecar = {"id": key, **({"texture_role": role} if role else {})}
        path = ASSETS / f"{name}.rotmeta"
        path.write_text(json.dumps(sidecar, indent=2) + "\n")
    text = json.dumps(scene(), indent=2) + "\n"
    (HERE / "layers.scene.json").write_text(text)


if __name__ == "__main__":
    main()
