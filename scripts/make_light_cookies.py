#!/usr/bin/env python3
"""Write the pictures of the light shapes sample as PNG files.

`window` is a paned window with a blind half drawn, for a Spot Light's
Cookie. `leaves` is the shade under a tree, for the sun's: its edges meet,
so it repeats without a seam. White lets the light through.

    python3 scripts/make_light_cookies.py window out/window.png
    python3 scripts/make_light_cookies.py leaves out/leaves.png
"""
import argparse
import math
import os
import random
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from make_lookup_tables import png  # noqa: E402

SIZE = 256
# The light between a blind's slats, and through a leaf.
BETWEEN = (1.0, 0.86, 0.62)
LEAF = (0.10, 0.17, 0.06)


def window(u, v):
    """The light at a point, with (0, 0) the picture's top left."""
    if not (0.12 < u < 0.88 and 0.12 < v < 0.88):
        return (0.0, 0.0, 0.0)
    # One bar down and two across.
    if abs(u - 0.5) < 0.015 or min(abs(v - 0.37), abs(v - 0.63)) < 0.015:
        return (0.0, 0.0, 0.0)
    if v < 0.5 and (v * 24.0) % 1.0 < 0.55:
        return (0.0, 0.0, 0.0)
    return BETWEEN if v < 0.5 else (1.0, 0.95, 0.85)


def leaves():
    """Leaves as (x, y, turn, length), each with its copies past the edges."""
    pick = random.Random(280)
    placed = []
    for _ in range(170):
        x, y = pick.random(), pick.random()
        turn = pick.uniform(0.0, math.tau)
        length = pick.uniform(0.045, 0.085)
        for dx in (-1, 0, 1):
            for dy in (-1, 0, 1):
                if -0.1 < x + dx < 1.1 and -0.1 < y + dy < 1.1:
                    placed.append((x + dx, y + dy, math.cos(turn), math.sin(turn), length))
    return placed


def leaf_light(u, v, placed):
    for x, y, cos, sin, length in placed:
        along = ((u - x) * cos + (v - y) * sin) / length
        across = ((v - y) * cos - (u - x) * sin) / length
        # Pointed at both ends.
        if abs(along) < 1.0 and abs(across) < 0.42 * (1.0 - along * along):
            return LEAF
    return (1.0, 1.0, 1.0)


def srgb(value):
    return 12.92 * value if value <= 0.0031308 else 1.055 * value ** (1 / 2.4) - 0.055


def rows(light):
    """The picture's rows with 3 by 3 samples to a pixel."""
    out = []
    for y in range(SIZE):
        row = bytearray([0])  # PNG filter type None
        for x in range(SIZE):
            total = [0.0, 0.0, 0.0]
            for sample in range(9):
                u = (x + (sample % 3 + 0.5) / 3) / SIZE
                v = (y + (sample // 3 + 0.5) / 3) / SIZE
                total = [sum_ + value for sum_, value in zip(total, light(u, v))]
            row.extend(round(srgb(value / 9) * 255) for value in total)
            row.append(255)
        out.append(bytes(row))
    return b"".join(out)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("picture", choices=["window", "leaves"])
    parser.add_argument("output")
    options = parser.parse_args()
    if options.picture == "window":
        light = window
    else:
        placed = leaves()

        def light(u, v):
            return leaf_light(u, v, placed)

    data = png(SIZE, SIZE, rows(light))
    with open(options.output, "wb") as file:
        file.write(data)


if __name__ == "__main__":
    main()
