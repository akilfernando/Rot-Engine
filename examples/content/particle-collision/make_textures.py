#!/usr/bin/env python3
"""Draw the particle textures for the brazier sample.

Writes Assets/flame-sheet.png, eight frames of a flickering flame in a 4 by 2
sprite sheet, and Assets/spark-star.png, a four-pointed star that shows its
turn as it spins. Standard library only. Run it again after changing a shape:

    python3 examples/content/particle-collision/make_textures.py
"""
import math
import struct
import zlib
from pathlib import Path

ASSETS = Path(__file__).resolve().parent / "Assets"
FRAME = 32  # pixels on each side of one flame frame
COLUMNS, ROWS = 4, 2


def png(path, width, height, pixel):
    """Write an 8-bit RGBA PNG; pixel(x, y) returns four floats in 0..1."""
    rows = bytearray()
    for y in range(height):
        rows.append(0)  # no filter
        for x in range(width):
            rows.extend(round(max(0.0, min(1.0, c)) * 255) for c in pixel(x, y))

    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

    header = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    path.write_bytes(
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(bytes(rows), 9))
        + chunk(b"IEND", b"")
    )


def flame(frame, u, v):
    """One frame of the flame; u across and v up, both 0..1 in the frame."""
    phase = frame / (COLUMNS * ROWS) * 2.0 * math.pi
    # Each frame leans and stretches a little differently.
    lean = 0.08 * math.sin(phase) * v
    height = 0.75 + 0.15 * math.sin(phase * 2.0 + 1.0)
    x = (u - 0.5 - lean) / 0.5
    y = v / height
    # A teardrop: widest near the bottom, narrowing to a point.
    width = max(0.0, math.sin(min(y, 1.0) * math.pi) ** 0.6 * (1.0 - 0.35 * y))
    if y >= 1.0 or width <= 0.0:
        return (0.0, 0.0, 0.0, 0.0)
    edge = abs(x) / width
    alpha = max(0.0, 1.0 - edge) ** 1.5 * min(1.0, (1.0 - y) * 4.0)
    heat = max(0.0, 1.0 - edge * 1.4) * (1.0 - 0.6 * y)
    return (1.0, 0.35 + 0.6 * heat, 0.08 + 0.7 * heat**2, alpha)


def flame_sheet(x, y):
    column, row = x // FRAME, y // FRAME
    u = (x % FRAME + 0.5) / FRAME
    # Image rows run down; the flame rises from the bottom of its frame.
    v = 1.0 - (y % FRAME + 0.5) / FRAME
    return flame(row * COLUMNS + column, u, v)


def spark_star(x, y):
    size = 32
    u, v = (x + 0.5) / size * 2.0 - 1.0, (y + 0.5) / size * 2.0 - 1.0
    # Two thin crossed bars, brightest where they meet, longer on one axis
    # so a half turn looks different from none.
    along_x = max(0.0, 1.0 - abs(v) / 0.12) * max(0.0, 1.0 - abs(u))
    along_y = max(0.0, 1.0 - abs(u) / 0.12) * max(0.0, 1.0 - abs(v) / 0.6)
    glow = max(0.0, 1.0 - math.hypot(u, v) / 0.35)
    alpha = min(1.0, max(along_x, along_y) + glow)
    return (1.0, 1.0, 1.0, alpha)


def main():
    ASSETS.mkdir(exist_ok=True)
    png(ASSETS / "flame-sheet.png", FRAME * COLUMNS, FRAME * ROWS, flame_sheet)
    png(ASSETS / "spark-star.png", 32, 32, spark_star)


if __name__ == "__main__":
    main()
