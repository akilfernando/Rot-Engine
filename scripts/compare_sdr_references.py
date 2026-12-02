"""Run with Python 3, no dependencies. First use --fetch to get the three pinned inputs.
Subsequent runs read only local files. Writes a Markdown table to stdout.
"""
# SPDX-License-Identifier: Apache-2.0
# KhronosGroup/ToneMapping PBR Neutral equations, Copyright 2024 The Khronos Group Inc.
# Translated to Python for the Rot SDR reference study. Upstream pins are below.
from argparse import ArgumentParser
from hashlib import sha256
from itertools import product
from math import floor, ldexp
from pathlib import Path
import struct
from urllib.request import urlopen

CACHE = Path(__file__).resolve().parents[1] / "target/tmp/sdr-references"
TONY = "https://raw.githubusercontent.com/h3r2tic/tony-mc-mapface/0f249d366c9e960aa9828818786a6d5900fd85d9/shader/"
KHRONOS = "https://raw.githubusercontent.com/KhronosGroup/ToneMapping/180b1a7bddec33f73fe41712a2963cc3ad8e5547/PBR_Neutral/"
FILES = {
    "tony_mc_mapface.dds": (TONY, "a492a9f4dd981e05ff5f1edbf6775ac26b8c8bbeaaecc8b48207873bf46dbdf0"),
    "tony_mc_mapface.hlsl": (TONY, "901604677fd9cfb5d1eb54deec98f1dbc1cbe84cd050fbf6a147f332d32a147e"),
    "pbrNeutral.glsl": (KHRONOS, "087a1542c8d12d2d0fb89f570057e4e8365cc04eee5bff76c6e365cfa69f3734"),
}


def checked_file(name, cache, fetch):
    base, expected = FILES[name]
    path = cache / name
    if fetch:
        with urlopen(base + name, timeout=30) as response:
            data = response.read()
    else:
        data = path.read_bytes()
    if sha256(data).hexdigest() != expected:
        raise ValueError(f"Unexpected source digest for {name}")
    if fetch:
        path.write_bytes(data)
    return data


def rgb9e5(word):
    # DXGI_FORMAT_R9G9B9E5_SHAREDEXP, three unsigned 9-bit mantissas.
    scale = ldexp(1.0, (word >> 27) - 24)
    return tuple(((word >> shift) & 511) * scale for shift in (0, 9, 18))


def tony(rgb, words):
    # HLSL texel-center addressing reduces to this grid coordinate for each axis.
    position = [47 * (value / (value + 1)) for value in rgb]
    low = [floor(axis) for axis in position]
    fraction = [axis - index for axis, index in zip(position, low)]
    result = [0.0] * 3
    for corner in product((0, 1), repeat=3):
        x, y, z = [min(index + step, 47) for index, step in zip(low, corner)]
        weight = 1.0
        for step, part in zip(corner, fraction):
            weight *= part if step else 1 - part
        texel = rgb9e5(words[(z * 48 + y) * 48 + x])
        for channel in range(3):
            result[channel] += weight * texel[channel]
    return result


def khronos(rgb):
    # Python double-precision transcription of the pinned reference GLSL.
    start = 0.8 - 0.04
    x = min(rgb)
    offset = x - 6.25 * x * x if x < 0.08 else 0.04
    color = [value - offset for value in rgb]
    peak = max(color)
    if peak < start:
        return color
    d = 1.0 - start
    new_peak = 1.0 - d * d / (peak + d - start)
    g = 1.0 - 1.0 / (0.15 * (peak - new_peak) + 1.0)
    return [(value * (new_peak / peak)) * (1.0 - g) + new_peak * g for value in color]


def triple(rgb):
    return "(" + ", ".join(f"{value:.6f}" for value in rgb) + ")"


def main():
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("--fetch", action="store_true", help="Download and verify the pinned inputs")
    parser.add_argument("--cache", type=Path, default=CACHE, help="Directory for verified inputs")
    args = parser.parse_args()
    if args.fetch:
        args.cache.mkdir(parents=True, exist_ok=True)
    sources = {name: checked_file(name, args.cache, args.fetch) for name in FILES}
    dds = sources["tony_mc_mapface.dds"]
    assert dds[:4] == b"DDS " and dds[84:88] == b"DX10"
    assert struct.unpack_from("<5I", dds, 12) == (48, 48, 192, 48, 1)
    assert struct.unpack_from("<5I", dds, 128) == (67, 4, 0, 1, 0)
    words = struct.unpack("<110592I", dds[148:])
    assert rgb9e5((16 << 27) | 256) == (1, 0, 0)
    assert rgb9e5((16 << 27) | (256 << 9)) == (0, 1, 0)
    assert rgb9e5((16 << 27) | (256 << 18)) == (0, 0, 1)
    print("# Tony McMapface and Khronos PBR Neutral, 2026-12-02")
    print()
    print("Eight synthetic inputs. Both columns report relative linear SDR Rec.709 RGB "
          "before display encoding. Exposure multiplier is one.")
    print()
    print("| Scene-linear Rec.709 RGB | Tony, linear SDR RGB | Khronos, linear SDR RGB |")
    print("| --- | --- | --- |")
    for rgb in [(0, 0, 0), (.018, .018, .018), (.18, .18, .18), (1, 1, 1),
                (4, 4, 4), (4, 1, .25), (4, .1, .1), (.1, .1, 4)]:
        print(f"| {triple(rgb)} | {triple(tony(rgb, words))} | {triple(khronos(rgb))} |")

    print()
    print("Tony uses the pinned 48³ RGB9E5 DDS, the HLSL shaper, texel centers and ideal "
          "trilinear interpolation in DDS axis order. Khronos uses a transcription of "
          "the pinned analytic GLSL. Both evaluations use CPU double precision. "
          "GPU float and filtering precision may differ. These values describe the "
          "specified samples only. No display, physical luminance or preference was measured.")
    print()
    print("Run `python3 compare.py --fetch` once to acquire the three inputs. "
          "Run `python3 compare.py` to reproduce the output offline.")
    print()
    for name, (base, digest) in FILES.items():
        print(f"- [{name}]({base}{name}) SHA-256 `{digest}`")


if __name__ == "__main__":
    main()
