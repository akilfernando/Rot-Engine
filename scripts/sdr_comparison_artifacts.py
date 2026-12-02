#!/usr/bin/env python3
"""Make blinded SDR image pairs and summarize the rendered ramp/scene metrics.

Pass the output directory from sdr_matched_scene_gpu_probe. Requires Pillow.
The operator key is written separately from the review images.
"""
from argparse import ArgumentParser
from collections import Counter
from hashlib import sha256
from math import atan2, degrees, sqrt
from pathlib import Path
from statistics import median
import json
import random
import struct

from PIL import Image, ImageChops, ImageDraw, ImageStat, PngImagePlugin


VIEWS = ("gallery", "night-market")
OPERATORS = ("pbr-neutral", "tony")
EXPOSURES = (-2, 0, 2)
WIDTH = 256
ROWS = ("toe", "neutral-highlights", "cyan-highlights", "rose-highlights", "lab-swatches")
LUT_DIGESTS = {
    "tony_mc_mapface.dds": "a492a9f4dd981e05ff5f1edbf6775ac26b8c8bbeaaecc8b48207873bf46dbdf0",
    "tony_mc_mapface.hlsl": "901604677fd9cfb5d1eb54deec98f1dbc1cbe84cd050fbf6a147f332d32a147e",
    "LICENSE-MIT": "b00743beb398b2dac3fbc451e780b9f4cb0e9bdc04a27ff448e919b3bf1dc32a",
}


def image(root, name, ev, operator):
    return Image.open(root / f"{name}-ev{ev:+}-{operator}.ppm").convert("RGB")


def read_swatch_input(root):
    raw = (root / "swatches-256x6.rgba16f").read_bytes()
    return [channels[:3] for channels in struct.iter_unpack("<4e", raw)]


def linear(code):
    value = code / 255
    return value / 12.92 if value <= 0.04045 else ((value + 0.055) / 1.055) ** 2.4


def hue(rgb):
    red, green, blue = rgb
    return degrees(atan2(sqrt(3) * (green - blue), 2 * red - green - blue))


def hue_error(stimulus, encoded):
    output = tuple(map(linear, encoded))
    if max(stimulus) - min(stimulus) < 0.02 or max(output) - min(output) < 0.005:
        return None
    return abs((hue(output) - hue(stimulus) + 180) % 360 - 180)


def metrics_for_swatches(source, rgb):
    result = {}
    pixels = rgb.get_flattened_data()
    for index, name in enumerate(ROWS):
        start = index * WIDTH
        data = [pixels[x] for x in range(start, start + WIDTH)]
        stimulus = source[start : start + WIDTH]
        row = {
            "distinct_rgb_codes": len(set(data)),
            "adjacent_color_changes": sum(a != b for a, b in zip(data, data[1:])),
            "rgb_at_first_and_last_sample": [data[0], data[-1]],
        }
        if index < 2:
            row["max_channel_spread"] = max(max(p) - min(p) for p in data)
            row["reversals"] = sum(b[0] < a[0] for a, b in zip(data, data[1:]))
        else:
            errors = [e for s, p in zip(stimulus, data) if (e := hue_error(s, p)) is not None]
            row["hue_drift_deg_median_max"] = [median(errors), max(errors)]
            row["hue_samples"] = len(errors)
        result[name] = row
    start = len(ROWS) * WIDTH
    result["negative_inputs"] = {
        "signed_and_explicitly_clamped_rgb_match": all(
            pixels[x] == pixels[x + 1] for x in range(start, start + WIDTH, 2)
        ),
        "example_input_and_code": [[source[x], pixels[x]] for x in range(start, start + 10, 2)],
    }
    return result


def image_metrics(rgb):
    bins = Counter(rgb.get_flattened_data())
    return {
        "pixels": rgb.width * rgb.height,
        "any_channel_at_255": sum(count for code, count in bins.items() if 255 in code),
        "white_pixels": bins[(255, 255, 255)],
        "black_pixels": bins[(0, 0, 0)],
        "near_black_nonzero_pixels_max_code_16": sum(
            count for code, count in bins.items() if 0 < max(code) <= 16
        ),
    }


def blind_pair(left, right, caption):
    assert left.size == right.size
    width, height = left.size
    pair = Image.new("RGB", (width * 2 + 12, height + 48), (20, 21, 23))
    pair.paste(left, (0, 48))
    pair.paste(right, (width + 12, 48))
    label = ImageDraw.Draw(pair)
    label.text((14, 16), f"A  {caption}", fill="white", font_size=22)
    label.text((width + 26, 16), f"B  {caption}", fill="white", font_size=22)
    return pair


def ramp_chart(rgb):
    names = (*ROWS, "signed / explicit zero clamp")
    row_height = 42
    chart = Image.new("RGB", (WIDTH * 3, len(names) * row_height), (20, 21, 23))
    label = ImageDraw.Draw(chart)
    for index, name in enumerate(names):
        y = index * row_height
        label.text((14, y + 3), name, fill="white", font_size=15)
        segment = rgb.crop((0, index, WIDTH, index + 1))
        chart.paste(segment.resize((chart.width, 21), Image.Resampling.NEAREST), (0, y + 20))
    return chart


def save_png(image, path, **kwargs):
    info = PngImagePlugin.PngInfo()
    info.add(b"sRGB", b"\x00")
    image.save(path, pnginfo=info, **kwargs)


def main():
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("capture", type=Path)
    parser.add_argument("--seed", type=int, default=22707, help="Seed for side assignment")
    args = parser.parse_args()
    root = args.capture
    assets = Path(__file__).resolve().parents[1] / "crates/rot-render/fixtures/sdr/tony"
    for name, expected in LUT_DIGESTS.items():
        assert sha256((assets / name).read_bytes()).hexdigest() == expected, name

    source = read_swatch_input(root)
    review = root / "review"
    review.mkdir(exist_ok=True)
    key = {}
    metrics = {
        "linear_rgba16f_sha256": {
            path.name: sha256(path.read_bytes()).hexdigest()
            for path in sorted(root.glob("*.rgba16f"))
        },
        "swatches": {},
        "views": {},
        "motion": {},
    }
    randomizer = random.Random(args.seed)
    for ev in EXPOSURES:
        swatch_images = {op: image(root, "swatches", ev, op) for op in OPERATORS}
        metrics["swatches"][f"{ev:+}"] = {
            op: metrics_for_swatches(source, rgb) for op, rgb in swatch_images.items()
        }
        for view in VIEWS:
            title = f"{view} {ev:+} EV"
            order = randomizer.sample(OPERATORS, k=2)
            images = {op: image(root, view, ev, op) for op in OPERATORS}
            metrics["views"][title] = {op: image_metrics(rgb) for op, rgb in images.items()}
            name = f"{view}-ev{ev:+}"
            key[name] = dict(zip(("A", "B"), order))
            save_png(blind_pair(images[order[0]], images[order[1]], title), review / f"{name}.png")

    for ev in EXPOSURES:
        order = randomizer.sample(OPERATORS, k=2)
        charts = [ramp_chart(image(root, "swatches", ev, op)) for op in order]
        name = f"ramps-ev{ev:+}"
        key[name] = dict(zip(("A", "B"), order))
        save_png(blind_pair(*charts, f"ramps {ev:+} EV"), review / f"{name}.png")

    steps = range(5)
    motion = {op: [image(root, f"motion-{step:02}", 0, op) for step in steps] for op in OPERATORS}
    for op, frames in motion.items():
        still = image(root, "night-market", 0, op)
        assert ImageChops.difference(still, frames[2]).getbbox() is None, op
        metrics["motion"][op] = {
            "center_frame_matches_the_static_capture": True,
            "mean_absolute_rgb_code_change_per_camera_step": [
                ImageStat.Stat(ImageChops.difference(a, b)).mean
                for a, b in zip(frames, frames[1:])
            ]
        }
    order = randomizer.sample(OPERATORS, k=2)
    motion_pairs = []
    for a, b in zip(motion[order[0]], motion[order[1]]):
        a.thumbnail((960, 540))
        b.thumbnail((960, 540))
        motion_pairs.append(blind_pair(a, b, "night market camera motion, 0 EV"))
    save_png(
        motion_pairs[0], review / "night-camera.png", save_all=True,
        append_images=motion_pairs[1:] + motion_pairs[-2:0:-1], duration=125, loop=0,
    )
    key["night-camera"] = dict(zip(("A", "B"), order))
    (root / "review-key.json").write_text(json.dumps({"seed": args.seed, "pairs": key}, indent=2) + "\n")
    (root / "metrics.json").write_text(json.dumps(metrics, indent=2) + "\n")
    print(f"Blinded comparison images: {review}")


if __name__ == "__main__":
    main()
