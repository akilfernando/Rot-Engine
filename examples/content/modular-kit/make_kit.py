#!/usr/bin/env python3
"""Build the Modular Kit sample: sixteen box-built scenery pieces that share
one palette texture and one material, placed 432 times as a walled market
square, the way a modular kit is used.

Writes Assets/Kit/*.obj, Assets/Kit/Palette.png, their sidecars and
kit.scene.json next to this file. Standard library only. Run it again after
changing a piece or the layout:

    python3 examples/content/modular-kit/make_kit.py
"""
import json
import math
import re
import struct
import zlib
from pathlib import Path

HERE = Path(__file__).resolve().parent
KIT = HERE / "Assets" / "Kit"
MATERIAL = "kit"
PALETTE = "kit-palette"
# Every kit piece is marked Static: scenery that does not move.
STATIC = True

# The palette: a 4x4 grid of colours, 16 pixels each.
COLOURS = [
    (196, 182, 160), (150, 136, 118), (112, 98, 84), (230, 222, 205),
    (139, 94, 60), (176, 128, 84), (95, 64, 44), (200, 166, 120),
    (170, 64, 48), (128, 48, 40), (84, 110, 72), (120, 150, 92),
    (90, 96, 104), (150, 156, 164), (232, 200, 120), (60, 64, 70),
]
STONE, STONE_DARK, STONE_DEEP, PLASTER = 0, 1, 2, 3
WOOD, WOOD_LIGHT, WOOD_DARK, SAND = 4, 5, 6, 7
ROOF, ROOF_DARK, MOSS, LEAF = 8, 9, 10, 11
METAL, METAL_LIGHT, LAMP, IRON = 12, 13, 14, 15


def palette_png():
    size = 64
    rows = []
    for y in range(size):
        row = bytearray([0])
        for x in range(size):
            row.extend(COLOURS[(y // 16) * 4 + x // 16])
        rows.append(bytes(row))

    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

    header = struct.pack(">IIBBBBB", size, size, 8, 2, 0, 0, 0)
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header)
            + chunk(b"IDAT", zlib.compress(b"".join(rows), 9)) + chunk(b"IEND", b""))


def cell_uv(cell):
    """The centre of a palette cell, in OBJ V-up convention."""
    u = (cell % 4 + 0.5) / 4
    v = 1 - (cell // 4 + 0.5) / 4
    return (u, v)


class Piece:
    def __init__(self):
        self.positions, self.normals, self.uvs, self.faces = [], [], [], []

    def quad(self, corners, normal, cell):
        base = len(self.positions)
        self.positions.extend(corners)
        self.normals.append(normal)
        self.uvs.append(cell_uv(cell))
        n, t = len(self.normals), len(self.uvs)
        a, b, c, d = (base + i + 1 for i in range(4))
        self.faces.append(((a, t, n), (b, t, n), (c, t, n)))
        self.faces.append(((a, t, n), (c, t, n), (d, t, n)))

    def box(self, lo, hi, cell, turn=0.0, pivot=(0.0, 0.0, 0.0)):
        """An axis-aligned box, optionally turned about X through a pivot."""
        (x0, y0, z0), (x1, y1, z1) = lo, hi

        def turned(p):
            if not turn:
                return p
            x, y, z = (p[0] - pivot[0], p[1] - pivot[1], p[2] - pivot[2])
            c, s = math.cos(turn), math.sin(turn)
            return (x + pivot[0], y * c - z * s + pivot[1], y * s + z * c + pivot[2])

        def direction(n):
            if not turn:
                return n
            c, s = math.cos(turn), math.sin(turn)
            return (n[0], n[1] * c - n[2] * s, n[1] * s + n[2] * c)

        faces = [
            ((x1, y0, z0), (x1, y1, z0), (x1, y1, z1), (x1, y0, z1), (1, 0, 0)),
            ((x0, y0, z1), (x0, y1, z1), (x0, y1, z0), (x0, y0, z0), (-1, 0, 0)),
            ((x0, y1, z0), (x0, y1, z1), (x1, y1, z1), (x1, y1, z0), (0, 1, 0)),
            ((x0, y0, z1), (x0, y0, z0), (x1, y0, z0), (x1, y0, z1), (0, -1, 0)),
            ((x1, y0, z1), (x1, y1, z1), (x0, y1, z1), (x0, y0, z1), (0, 0, 1)),
            ((x0, y0, z0), (x0, y1, z0), (x1, y1, z0), (x1, y0, z0), (0, 0, -1)),
        ]
        for *corners, normal in faces:
            self.quad([turned(p) for p in corners], direction(normal), cell)

    def prism(self, radius, y0, y1, sides, cell):
        """A closed upright prism with flat sides."""
        ring = [(radius * math.cos(2 * math.pi * i / sides), radius * math.sin(2 * math.pi * i / sides))
                for i in range(sides)]
        for i in range(sides):
            (ax, az), (bx, bz) = ring[i], ring[(i + 1) % sides]
            mid = 2 * math.pi * (i + 0.5) / sides
            self.quad([(bx, y0, bz), (bx, y1, bz), (ax, y1, az), (ax, y0, az)],
                      (math.cos(mid), 0, math.sin(mid)), cell)
        for y, normal, order in ((y1, (0, 1, 0), -1), (y0, (0, -1, 0), 1)):
            centre = len(self.positions) + 1
            self.positions.append((0.0, y, 0.0))
            self.positions.extend((x, y, z) for x, z in ring)
            self.normals.append(normal)
            self.uvs.append(cell_uv(cell))
            n, t = len(self.normals), len(self.uvs)
            for i in range(sides):
                a, b = centre + 1 + i, centre + 1 + (i + 1) % sides
                if order > 0:
                    a, b = b, a
                self.faces.append(((centre, t, n), (b, t, n), (a, t, n)))

    def obj(self, name):
        lines = [f"# Modular Kit piece: {name}. Original Rot Engine sample content; MIT OR Apache-2.0."]
        lines += [f"v {x:.4f} {y:.4f} {z:.4f}" for x, y, z in self.positions]
        lines += [f"vt {u:.4f} {v:.4f}" for u, v in self.uvs]
        lines += [f"vn {x:.4f} {y:.4f} {z:.4f}" for x, y, z in self.normals]
        lines += ["f " + " ".join(f"{p}/{t}/{n}" for p, t, n in face) for face in self.faces]
        return "\n".join(lines) + "\n"


def pieces():
    kit = {}
    p = kit["floor"] = Piece()
    p.box((-1, -0.1, -1), (1, 0, 1), STONE)
    p.box((-0.98, 0, -0.98), (-0.02, 0.01, -0.02), STONE_DARK)
    p.box((0.02, 0, 0.02), (0.98, 0.01, 0.98), STONE_DARK)
    p = kit["wall"] = Piece()
    p.box((-1, 0, -0.1), (1, 0.4, 0.12), STONE_DEEP)
    p.box((-1, 0.4, -0.1), (1, 2.5, 0.1), PLASTER)
    p = kit["wall-window"] = Piece()
    p.box((-1, 0, -0.1), (1, 0.4, 0.12), STONE_DEEP)
    p.box((-1, 0.4, -0.1), (1, 1.0, 0.1), PLASTER)
    p.box((-1, 1.0, -0.1), (-0.45, 1.9, 0.1), PLASTER)
    p.box((0.45, 1.0, -0.1), (1, 1.9, 0.1), PLASTER)
    p.box((-1, 1.9, -0.1), (1, 2.5, 0.1), PLASTER)
    p.box((-0.5, 0.95, -0.14), (0.5, 1.0, 0.14), WOOD)
    p = kit["wall-door"] = Piece()
    p.box((-1, 0, -0.1), (-0.5, 2.5, 0.1), PLASTER)
    p.box((0.5, 0, -0.1), (1, 2.5, 0.1), PLASTER)
    p.box((-0.5, 2.0, -0.1), (0.5, 2.5, 0.1), PLASTER)
    p.box((-0.55, 1.95, -0.14), (0.55, 2.02, 0.14), WOOD_DARK)
    p = kit["pillar"] = Piece()
    p.box((-0.2, 0, -0.2), (0.2, 0.3, 0.2), STONE_DEEP)
    p.box((-0.15, 0.3, -0.15), (0.15, 2.45, 0.15), STONE)
    p.box((-0.2, 2.45, -0.2), (0.2, 2.7, 0.2), STONE_DEEP)
    p = kit["beam"] = Piece()
    p.box((-1, 0, -0.14), (1, 0.22, 0.14), WOOD_DARK)
    p = kit["roof"] = Piece()
    p.box((-1.1, 0, -1.2), (1.1, 0.12, 1.2), ROOF, turn=0.35)
    p.box((-1.1, -0.06, -1.25), (1.1, 0.0, -1.15), ROOF_DARK, turn=0.35)
    p = kit["bench"] = Piece()
    p.box((-0.8, 0.4, -0.22), (0.8, 0.48, 0.22), WOOD_LIGHT)
    p.box((-0.7, 0, -0.18), (-0.6, 0.4, 0.18), WOOD_DARK)
    p.box((0.6, 0, -0.18), (0.7, 0.4, 0.18), WOOD_DARK)
    p = kit["crate"] = Piece()
    p.box((-0.4, 0, -0.4), (0.4, 0.8, 0.4), WOOD_LIGHT)
    for x in (-0.42, 0.34):
        p.box((x, 0, -0.42), (x + 0.08, 0.8, -0.34), WOOD)
        p.box((x, 0, 0.34), (x + 0.08, 0.8, 0.42), WOOD)
    p = kit["barrel"] = Piece()
    p.prism(0.34, 0, 0.9, 10, WOOD)
    p.prism(0.36, 0.15, 0.22, 10, IRON)
    p.prism(0.36, 0.68, 0.75, 10, IRON)
    p = kit["lamp"] = Piece()
    p.box((-0.12, 0, -0.12), (0.12, 0.2, 0.12), METAL)
    p.box((-0.05, 0.2, -0.05), (0.05, 2.6, 0.05), METAL)
    p.box((-0.16, 2.6, -0.16), (0.16, 2.9, 0.16), LAMP)
    p.box((-0.2, 2.9, -0.2), (0.2, 2.96, 0.2), METAL_LIGHT)
    p = kit["planter"] = Piece()
    p.box((-0.5, 0, -0.5), (0.5, 0.5, 0.5), STONE_DARK)
    p.box((-0.42, 0.5, -0.42), (0.42, 0.56, 0.42), MOSS)
    p.prism(0.28, 0.56, 1.3, 6, LEAF)
    p = kit["stairs"] = Piece()
    for step in range(5):
        p.box((-0.8, 0, -1 + step * 0.4), (0.8, 0.25 * (step + 1), -0.6 + step * 0.4), STONE)
    p = kit["arch"] = Piece()
    p.box((-1.2, 0, -0.25), (-0.8, 2.8, 0.25), STONE)
    p.box((0.8, 0, -0.25), (1.2, 2.8, 0.25), STONE)
    p.box((-1.3, 2.8, -0.3), (1.3, 3.3, 0.3), STONE_DARK)
    p.box((-0.2, 2.6, -0.32), (0.2, 3.0, 0.32), STONE_DEEP)
    p = kit["fence"] = Piece()
    for x in (-0.9, -0.05, 0.8):
        p.box((x, 0, -0.05), (x + 0.1, 1.1, 0.05), WOOD)
    for y in (0.35, 0.8):
        p.box((-1, y, -0.04), (1, y + 0.1, 0.04), WOOD_LIGHT)
    p = kit["railing"] = Piece()
    for x in (-0.95, 0.85):
        p.box((x, 0, -0.05), (x + 0.1, 1.0, 0.05), IRON)
    p.box((-1, 0.95, -0.06), (1, 1.05, 0.06), METAL)
    p.box((-1, 0.45, -0.03), (1, 0.5, 0.03), IRON)
    return kit


def placements():
    """(piece, x, y, z, turn in quarter turns) for each placed copy."""
    out = []
    half = 12
    for i in range(12):
        for j in range(12):
            out.append(("floor", -11 + 2 * i, 0, -11 + 2 * j, 0))
    for side in range(4):
        for k in range(12):
            along = -11 + 2 * k
            kind = "wall-door" if k == 6 else "wall-window" if k % 3 == 1 else "wall"
            x, z = [(along, -half), (half, along), (-along, half), (-half, -along)][side]
            out.append((kind, x, 0, z, side))
            out.append(("beam", x, 2.5, z, side))
        for k in range(12):
            along = -12 + 2 * k
            x, z = [(along, -half), (half, along), (-along, half), (-half, -along)][side]
            out.append(("pillar", x, 0, z, side))
        x, z = [(1, -half + 1.4), (half - 1.4, 1), (-1, half - 1.4), (-half + 1.4, -1)][side]
        out.append(("arch", x, 0, z, side))
    for qx, qz in ((-1, -1), (1, -1), (1, 1), (-1, 1)):
        cx, cz = 6 * qx, 6 * qz
        for dx in (-2, 2):
            for dz in (-2, 2):
                out.append(("pillar", cx + dx, 0, cz + dz, 0))
        for dx in (-1, 1):
            out.append(("wall", cx + dx, 0, cz + 2 * qz, 0))
            out.append(("roof", cx + dx, 2.7, cz, 0))
        out.append(("bench", cx, 0, cz - qz, 0))
        for k in range(3):
            out.append(("crate", cx - 1.3 + 1.3 * k, 0, cz + 1.2 * qz, 0))
        for k in range(2):
            out.append(("barrel", cx + 1.5 * (2 * k - 1), 0, cz, 0))
        out.append(("lamp", cx + 2.6 * qx, 0, cz - 2.6 * qz, 0))
    for k in range(8):
        angle = 2 * math.pi * k / 8
        out.append(("planter", 2.2 * math.cos(angle), 0, 2.2 * math.sin(angle), 0))
    for k in range(4):
        angle = 2 * math.pi * k / 4 + math.pi / 4
        out.append(("lamp", 3.6 * math.cos(angle), 0, 3.6 * math.sin(angle), 0))
        out.append(("bench", 3.4 * math.cos(angle + math.pi / 4), 0, 3.4 * math.sin(angle + math.pi / 4), k))
    for side in range(4):
        x, z = [(-8, -10), (10, -8), (8, 10), (-10, 8)][side]
        out.append(("stairs", x, 0, z, side))
    for k in range(8):
        out.append(("fence", -9 + 2 * k, 0, -1.5, 0))
        out.append(("fence", -9 + 2 * k, 0, 1.5, 0))
    for k in range(6):
        out.append(("railing", 1.5, 0, -9 + 2 * k + (k >= 3) * 6, 1))
        out.append(("railing", -1.5, 0, -9 + 2 * k + (k >= 3) * 6, 1))
    for k in range(20):
        a = 2.399963 * k
        r = 4.6 + (k % 5) * 0.9
        out.append(("crate" if k % 3 else "barrel", r * math.cos(a), 0, r * math.sin(a), k % 4))
    for k in range(12):
        out.append(("barrel", -10.5 + 1.9 * k, 0, 10.6, 0))
    return out


def vector(values):
    return [round(v, 4) if v != int(v) else int(v) for v in values]


def transform(translation, turn=0.0, scale=(1, 1, 1), tilt=0.0):
    return {"translation": vector(translation), "rotation": vector((tilt, turn, 0)), "scale": vector(scale)}


def obj_node(oid, name, tr, components):
    return {"id": oid, "name": name, "enabled": True, "parent": None, "transform": tr, "components": components}


def scene(placed):
    objects = [
        obj_node("camera", "Camera", transform((0, 18, 30), tilt=-0.55), [{
            "id": "camera-camera", "enabled": True, "type": "camera",
            "view": {"type": "transform_perspective", "vertical_fov_degrees": 45}}]),
        obj_node("sun", "Sun", transform((0, 0, 0), turn=-0.7, tilt=-0.9), [{
            "id": "sun-light", "enabled": True, "type": "light", "color": [1, 0.94, 0.84], "intensity": 2.4,
            "kind": {"type": "directional", "shadow": {
                "enabled": True, "quality": "standard", "depth_bias_texels": 1.0, "normal_bias_texels": 1.5}}}]),
    ]
    counts = {}
    for kind, x, y, z, quarter in placed:
        counts[kind] = counts.get(kind, 0) + 1
        oid = f"{kind}-{counts[kind]}"
        renderer = {
            "id": f"{oid}-mesh", "enabled": True, "type": "mesh_renderer",
            "geometry": {"type": "imported", "asset": f"kit-{kind}"},
            "tint": [1, 1, 1, 1], "material": MATERIAL,
        }
        if STATIC:
            renderer["static"] = True
        title = kind.replace("-", " ").title()
        objects.append(obj_node(oid, f"{title} {counts[kind]}",
                                transform((x, y, z), turn=quarter * math.pi / 2), [renderer]))
    return {
        "format": "rot-scene",
        "format_version": 23,
        "scene": {
            "id": "modular-kit",
            "objects": objects,
            "gameplay_camera": "camera-camera",
            "display": {"type": "surface_hdr", "exposure_stops": 0.0},
            "ambient": {"color": [0.86, 0.92, 1], "intensity": 0.5},
            "materials": {MATERIAL: {
                "name": "Kit Palette", "tint": [1, 1, 1], "base_color_texture": PALETTE,
                "filter": "nearest", "address": "clamp",
                "response": {"type": "dielectric", "roughness": 0.85}}},
        },
    }


def main():
    KIT.mkdir(parents=True, exist_ok=True)
    (KIT / "Palette.png").write_bytes(palette_png())
    (KIT / "Palette.png.rotmeta").write_text(
        json.dumps({"id": PALETTE, "texture_role": "base_color_srgb"}, indent=2) + "\n")
    for name, piece in pieces().items():
        stem = name.replace("-", " ").title()
        (KIT / f"{stem}.obj").write_text(piece.obj(name))
        (KIT / f"{stem}.obj.rotmeta").write_text(json.dumps(
            {"id": f"kit-{name}", "mesh_normal_policy": "authored_when_complete"}, indent=2) + "\n")
    placed = placements()
    text = json.dumps(scene(placed), indent=2)
    # Keep each short list of numbers on one line.
    numbers = re.compile(r"\[\s*(-?[\d.]+(?:,\s*-?[\d.]+)*)\s*\]")
    text = numbers.sub(lambda m: "[" + ", ".join(v.strip() for v in m.group(1).split(",")) + "]", text)
    (HERE / "kit.scene.json").write_text(text + "\n")
    print(f"{len(placed)} pieces from {len(pieces())} meshes")


if __name__ == "__main__":
    main()
