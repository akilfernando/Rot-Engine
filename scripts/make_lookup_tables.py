#!/usr/bin/env python3
"""Write lookup table strips for post-processing as PNG files.

A strip of n squares of n by n pixels: red runs across each square, green
down it (the top row is green 0) and blue from square to square. Import the
file with the Linear data role and choose it as the scene's Lookup Table.

    python3 scripts/make_lookup_tables.py neutral out/neutral.png
    python3 scripts/make_lookup_tables.py warm out/warm.png --size 32

"neutral" changes nothing; "warm" lifts reds, cools shadows slightly and
adds a gentle contrast curve.
"""
import argparse
import struct
import zlib


def neutral(r, g, b):
    return r, g, b


def warm(r, g, b):
    def curve(x):
        # A gentle S-curve around the middle grey.
        return x + 0.3 * x * (1.0 - x) * (2.0 * x - 1.0)

    luma = 0.2126 * r + 0.7152 * g + 0.0722 * b
    r = curve(min(1.0, r * 1.08 + 0.02))
    g = curve(g * 1.0 + 0.005)
    b = curve(b * 0.86 + 0.04 * (1.0 - luma))
    return r, g, b


GRADES = {"neutral": neutral, "warm": warm}


def strip(size, grade):
    rows = []
    top = size - 1
    for y in range(size):
        row = bytearray([0])  # PNG filter type None
        for x in range(size * size):
            r, g, b = (x % size) / top, y / top, (x // size) / top
            out = grade(r, g, b)
            row.extend(round(max(0.0, min(1.0, c)) * 255) for c in out)
            row.append(255)
        rows.append(bytes(row))
    return size * size, size, b"".join(rows)


def png(width, height, pixels):
    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

    header = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(pixels, 9))
        + chunk(b"IEND", b"")
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("grade", choices=sorted(GRADES))
    parser.add_argument("output")
    parser.add_argument("--size", type=int, choices=[16, 32, 64], default=16)
    args = parser.parse_args()
    width, height, pixels = strip(args.size, GRADES[args.grade])
    with open(args.output, "wb") as file:
        file.write(png(width, height, pixels))


if __name__ == "__main__":
    main()
