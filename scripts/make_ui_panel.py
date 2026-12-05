#!/usr/bin/env python3
"""Write a panel texture for a sliced UI Image as a PNG file.

A square with rounded corners, a light edge and a dark, nearly opaque
middle. Draw it as Sliced with each border set to the corner radius plus
the edge, so the corners keep their shape at any size. Import it with the
Base Color role.

    python3 scripts/make_ui_panel.py out/panel.png
    python3 scripts/make_ui_panel.py out/panel.png --size 64 --radius 16

The default is 32 by 32 pixels with a radius of 8 and an edge of 2; the
borders are then 10 pixels.
"""
import argparse
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from make_lookup_tables import png  # noqa: E402

EDGE = (0.86, 0.9, 0.96, 1.0)
MIDDLE = (0.1, 0.12, 0.16, 0.92)


def coverage(x, y, size, radius, inset):
    """How much of the pixel at (x, y) is inside the rounded square shrunk
    by `inset`, from a 4 by 4 grid of samples."""
    inside = 0
    low, high = inset, size - inset
    r = max(0.0, radius - inset)
    for sy in range(4):
        for sx in range(4):
            px, py = x + (sx + 0.5) / 4, y + (sy + 0.5) / 4
            if not (low <= px <= high and low <= py <= high):
                continue
            cx = min(max(px, low + r), high - r)
            cy = min(max(py, low + r), high - r)
            if (px - cx) ** 2 + (py - cy) ** 2 <= r * r:
                inside += 1
    return inside / 16


def panel(size, radius, edge):
    rows = []
    for y in range(size):
        row = bytearray([0])  # PNG filter type None
        for x in range(size):
            outer = coverage(x, y, size, radius, 0.0)
            inner = coverage(x, y, size, radius, edge)
            # The share of the covered part that is middle rather than edge.
            t = inner / outer if outer > 0 else 0.0
            color = [e + (m - e) * t for m, e in zip(MIDDLE[:3], EDGE[:3])]
            alpha = outer * (EDGE[3] + (MIDDLE[3] - EDGE[3]) * t)
            row.extend(round(max(0.0, min(1.0, c)) * 255) for c in color)
            row.append(round(max(0.0, min(1.0, alpha)) * 255))
        rows.append(bytes(row))
    return b"".join(rows)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("output")
    parser.add_argument("--size", type=int, default=32, choices=[16, 32, 64, 128])
    parser.add_argument("--radius", type=int, default=8)
    parser.add_argument("--edge", type=int, default=2)
    args = parser.parse_args()
    if not 0 <= args.edge <= args.radius <= args.size // 2:
        parser.error("needs 0 <= edge <= radius <= size / 2")
    with open(args.output, "wb") as file:
        file.write(png(args.size, args.size, panel(args.size, args.radius, args.edge)))


if __name__ == "__main__":
    main()
