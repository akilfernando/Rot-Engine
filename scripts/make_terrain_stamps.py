#!/usr/bin/env python3
"""Draw the grey stamps that come with the editor's terrain tools.

White is the stamp's full height and black leaves the ground alone. Only
whole numbers, + - * / and square roots are used, so every machine draws the
same pixels. `--check` compares the pixels in the repository instead.
"""

import math
import struct
import sys
import zlib
from pathlib import Path

FOLDER = Path(__file__).resolve().parent.parent / "crates/rot-editor/assets/terrain-stamps"
SIDE = 128


def smooth(value):
    value = min(max(value, 0.0), 1.0)
    return value * value * (3.0 - 2.0 * value)


def corner(seed, x, y):
    """0 up to 1 for a whole-numbered place."""
    bits = (seed * 374761393 + x * 668265263 + y * 2147483647) & 0xFFFFFFFF
    bits = ((bits ^ (bits >> 13)) * 1274126177) & 0xFFFFFFFF
    return ((bits ^ (bits >> 16)) & 0xFFFF) / 65536.0


def value_noise(seed, x, y):
    column, row = math.floor(x), math.floor(y)
    right, down = smooth(x - column), smooth(y - row)
    near = corner(seed, column, row) * (1 - right) + corner(seed, column + 1, row) * right
    far = corner(seed, column, row + 1) * (1 - right) + corner(seed, column + 1, row + 1) * right
    return near * (1 - down) + far * down


def layers(seed, x, y, crests):
    """Noise in five layers, 0 to 1, with sharp crests when asked."""
    total = most = 0.0
    share, size = 1.0, 3.0
    for layer in range(5):
        value = value_noise(seed + layer, x * size, y * size)
        if crests:
            value = 1.0 - abs(2.0 * value - 1.0)
        total += value * share
        most += share
        share *= 0.5
        size *= 1.9
        # A turn each layer, so the layers' squares do not line up.
        x, y = 0.8 * x - 0.6 * y, 0.6 * x + 0.8 * y
    return total / most


def mountain(x, y):
    rock = layers(11, x + 2, y + 2, True)
    distance = math.sqrt(x * x + y * y) + 0.5 * (0.6 - rock)
    cone = max(1.0 - max(distance, 0.0), 0.0)
    edge = 1.0 - smooth((math.sqrt(x * x + y * y) - 0.6) / 0.38)
    return cone * (0.6 + 0.4 * cone) * edge


def crater(x, y):
    distance = math.sqrt(x * x + y * y) + 0.16 * (layers(23, x + 2, y + 2, False) - 0.5)
    outside = 1.0 - smooth((distance - 0.5) / 0.46)
    inside = 0.1 + 0.9 * smooth((distance - 0.2) / 0.3)
    return outside * outside * inside * (0.7 + 0.6 * layers(29, x + 2, y + 2, True))


def ridge(x, y):
    bend = 0.5 * (value_noise(37, x * 1.5 + 2, 1.5) - 0.5)
    rock = layers(41, x + 2, y + 2, True)
    across = max(abs(y - bend) / 0.55 + 0.6 * (0.6 - rock), 0.0)
    along = 1.0 - smooth((abs(x) + 0.3 * (0.6 - rock) - 0.1) / 0.8)
    edge = 1.0 - smooth((abs(y) - 0.6) / 0.38)
    return max(1.0 - across, 0.0) * along * edge


STAMPS = {"mountain": mountain, "crater": crater, "ridge": ridge}


def pixels(shape):
    heights = [
        shape((column + 0.5) * 2.0 / SIDE - 1.0, (row + 0.5) * 2.0 / SIDE - 1.0)
        for row in range(SIDE)
        for column in range(SIDE)
    ]
    top = max(heights)
    return bytes(int(max(height, 0.0) / top * 255.0 + 0.5) for height in heights)


def png(grey):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    rows = b"".join(b"\0" + grey[row * SIDE:(row + 1) * SIDE] for row in range(SIDE))
    header = struct.pack(">IIBBBBB", SIDE, SIDE, 8, 0, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(rows, 9)) + chunk(b"IEND", b"")
    )


def drawn(path):
    """The pixels of a file this script wrote."""
    data = path.read_bytes()
    at, packed = 8, b""
    while at < len(data):
        length = struct.unpack(">I", data[at:at + 4])[0]
        if data[at + 4:at + 8] == b"IDAT":
            packed += data[at + 8:at + 8 + length]
        at += 12 + length
    rows = zlib.decompress(packed)
    return b"".join(rows[row * (SIDE + 1) + 1:(row + 1) * (SIDE + 1)] for row in range(SIDE))


def stale():
    return [name for name, shape in STAMPS.items() if drawn(FOLDER / f"{name}.png") != pixels(shape)]


def main(arguments):
    if arguments == ["--check"]:
        wrong = stale()
        if wrong:
            print("Run scripts/make_terrain_stamps.py: " + ", ".join(wrong))
        return 1 if wrong else 0
    if arguments:
        print(__doc__)
        return 2
    FOLDER.mkdir(parents=True, exist_ok=True)
    for name, shape in STAMPS.items():
        (FOLDER / f"{name}.png").write_bytes(png(pixels(shape)))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
