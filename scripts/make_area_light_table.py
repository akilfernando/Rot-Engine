#!/usr/bin/env python3
"""Compute the table the surface shader lights Area lights' highlights with.

Writes crates/rot-render/assets/area-light-table.bin. Needs numpy; takes
about three minutes. Run it again only when `direct_response` in surface.wgsl
or the table's layout changes, and commit the file.

The method is linearly transformed cosines: Heitz, Dupuy, Hill and Neubelt,
"Real-Time Polygonal-Light Shading with Linearly Transformed Cosines", ACM
Transactions on Graphics 35(4), 2016. For each roughness and view angle a
3x3 matrix is fitted that turns a clamped cosine into the shape of the
surface shader's GGX lobe times the cosine. Light from a polygon is then the
form factor of the polygon under the inverse matrix. This is our own fit of
our own lobe; no published code or table is copied.

Layout: SIZE x SIZE texels of RGBA16F, twice. Row j, column i holds the
roughness lerp(0.08, 1, i / (SIZE - 1)) and the view cosine 1 - (j / (SIZE -
1))^2. The first image is the inverse matrix's a, b, c and d, where the
matrix is [a 0 b; 0 c 0; d 0 e]; the second is e, the lobe's whole light
with a Fresnel of one, and the part of it (1 - VoH)^5 weighs. Both are over
the share of the fitted lobe above the surface, so the part of it that falls
below, which lights nothing, is made up for: they can exceed one.
"""
import math
import multiprocessing
import struct
import sys
from pathlib import Path

import numpy as np

SIZE = 64
LOW = 0.08
# The last row: a surface seen nearer to edge-on reads it too.
LEAST_NV = 0.015
SAMPLES = 32
OUT = Path(__file__).resolve().parent.parent / "crates/rot-render/assets/area-light-table.bin"

grid = (np.arange(SAMPLES) + 0.5) / SAMPLES
U1, U2 = (axis.ravel() for axis in np.meshgrid(grid, grid))
PHI = 2 * np.pi * U2


def lobe(l, v, alpha):
    """The GGX lobe times the cosine with a Fresnel of one, its sampling
    density and (1 - VoH)^5."""
    a2 = alpha * alpha
    h = l + v
    h = h / np.maximum(np.linalg.norm(h, axis=1, keepdims=True), 1e-20)
    nl = np.maximum(l[:, 2], 0.0)
    nv = v[2]
    nh = np.clip(h[:, 2], 0.0, 1.0)
    vh = np.clip(h @ v, 1e-9, 1.0)
    d = a2 / (np.pi * np.maximum((1 - nh * nh) + a2 * nh * nh, 1e-20) ** 2)
    lambda_v = nl * math.sqrt(nv * nv * (1 - a2) + a2)
    lambda_l = nv * np.sqrt(nl * nl * (1 - a2) + a2)
    value = d * 0.5 / np.maximum(lambda_v + lambda_l, 1e-20) * nl
    return value, d * nh / (4 * vh), (1 - vh) ** 5


def lobe_samples(v, alpha):
    cos2 = (1 - U1) / (1 + (alpha * alpha - 1) * U1)
    sin = np.sqrt(np.maximum(1 - cos2, 0.0))
    h = np.stack([sin * np.cos(PHI), sin * np.sin(PHI), np.sqrt(cos2)], axis=1)
    return 2 * (h @ v)[:, None] * h - v


COSINE = np.stack(
    [np.sqrt(U1) * np.cos(PHI), np.sqrt(U1) * np.sin(PHI), np.sqrt(1 - U1)], axis=1
)


def matrix(params, axis):
    """The fitted matrix: a stretch and a skew about the lobe's mean direction."""
    m11, m22, m13 = params
    x, z = axis
    turn = np.array([[z, 0, x], [0, 1, 0], [-x, 0, z]])
    return turn @ np.array([[m11, 0, m13], [0, m22, 0], [0, 0, 1.0]])


def cosine_lobe(l, inverse, det):
    p = l @ inverse.T
    length = np.maximum(np.linalg.norm(p, axis=1), 1e-20)
    return np.maximum(p[:, 2] / length, 0) / np.pi * det / length**3


def fitted_matrix(params):
    return matrix(
        [max(params[0], 1e-6), max(params[1], 1e-6), params[2]],
        (math.sin(params[3]), math.cos(params[3])),
    )


def above(m):
    """The share of a fitted lobe that is above the surface."""
    return np.mean((COSINE @ m.T)[:, 2] > 0)


def error(params, whole, v, alpha, from_lobe):
    """The difference between the lobe and the fit, summed over directions.

    The paper sums its cube, which holds the peak and lets grazing views
    drift. This sum and a free axis halve the difference there, and the fit
    keeps the lobe's whole light above the surface.
    """
    m = fitted_matrix(params)
    inverse = np.linalg.inv(m)
    det = abs(np.linalg.det(inverse))
    total = 0.0
    turned = COSINE @ m.T
    turned = turned / np.linalg.norm(turned, axis=1, keepdims=True)
    share = np.mean(turned[:, 2] > 0)
    if share < 0.3:
        return 10.0 - share
    whole = whole / share
    for l in (from_lobe, turned):
        value, density, _ = lobe(l, v, alpha)
        fitted = cosine_lobe(l, inverse, det)
        miss = np.where(l[:, 2] > 0, np.abs(value - whole * fitted), 0.0)
        total += np.sum(miss / np.maximum(density + fitted, 1e-20))
    return total / U1.size


def minimise(function, start, step, rounds=160):
    """Nelder and Mead's downhill simplex."""
    points = [np.array(start, float)]
    for axis in range(len(start)):
        moved = np.array(start, float)
        moved[axis] += step[axis]
        points.append(moved)
    values = [function(p) for p in points]
    for _ in range(rounds):
        order = np.argsort(values)
        points = [points[i] for i in order]
        values = [values[i] for i in order]
        if abs(values[-1] - values[0]) <= 1e-7 * (abs(values[0]) + 1e-12):
            break
        centre = np.mean(points[:-1], axis=0)
        tried = centre + (centre - points[-1])
        value = function(tried)
        if value < values[0]:
            further = centre + 2 * (centre - points[-1])
            other = function(further)
            points[-1], values[-1] = (further, other) if other < value else (tried, value)
        elif value < values[-2]:
            points[-1], values[-1] = tried, value
        else:
            nearer = centre + 0.5 * (points[-1] - centre)
            other = function(nearer)
            if other < values[-1]:
                points[-1], values[-1] = nearer, other
            else:
                for i in range(1, len(points)):
                    points[i] = points[0] + 0.5 * (points[i] - points[0])
                    values[i] = function(points[i])
    return points[int(np.argmin(values))]


def alpha_of(i):
    return (LOW + (1 - LOW) * i / (SIZE - 1)) ** 2


def row(i, near):
    """A roughness's fits from straight above to edge-on, each from the last."""
    alpha = alpha_of(i)
    first = np.zeros((SIZE, 4))
    second = np.zeros((SIZE, 4))
    fit = np.array([near, near, 0.0, 0.0])
    for j in range(SIZE):
        nv = max(1 - (j / (SIZE - 1)) ** 2, LEAST_NV)
        v = np.array([math.sqrt(1 - nv * nv), 0.0, nv])
        l = lobe_samples(v, alpha)
        value, density, schlick = lobe(l, v, alpha)
        weight = np.where(density > 0, value / np.maximum(density, 1e-20), 0.0)
        whole = weight.mean()
        if j == 1:
            mean = (weight[:, None] * l).mean(axis=0)
            fit = np.array([near, near, 0.0, math.atan2(mean[0], mean[2])])
        if j > 0:
            fit = minimise(
                lambda p: error(p, whole, v, alpha, l),
                fit,
                [0.1 * fit[0], 0.1 * fit[1], 0.1 * max(fit[0], 0.01), 0.03],
            )
        m = fitted_matrix(fit)
        share = above(m)
        inverse = np.linalg.inv(m)
        first[j] = [inverse[0, 0], inverse[0, 2], inverse[1, 1], inverse[2, 0]]
        second[j] = [
            inverse[2, 2],
            whole / share,
            (weight * schlick).mean() / share,
            0.0,
        ]
    return first, second


def table():
    # Straight above, the lobe is round and one number wide.
    v = np.array([0.0, 0.0, 1.0])
    widths = [1.0] * SIZE
    near = 1.0
    for i in reversed(range(SIZE)):
        l = lobe_samples(v, alpha_of(i))
        value, density, _ = lobe(l, v, alpha_of(i))
        whole = (value / np.maximum(density, 1e-20)).mean()
        [near] = minimise(
            lambda p: error([p[0], p[0], 0.0, 0.0], whole, v, alpha_of(i), l),
            [near],
            [0.1 * near],
        )
        widths[i] = near
    with multiprocessing.Pool(4) as pool:
        rows = pool.starmap(row, enumerate(widths), chunksize=1)
    first, second = (np.stack(image, axis=1) for image in zip(*rows))
    return first, second


def arc_fit():
    """Print the cubic ratio the shader uses for acos(x) / sqrt(1 - x^2)."""
    x = (1 - np.cos(np.linspace(0, np.pi, 4001))) / 2 * (1 - 1e-9)
    y = np.arccos(x) / np.sqrt(1 - x * x)
    weight = np.ones_like(x)
    for _ in range(30):
        rows = np.stack([np.ones_like(x), x, x**2, x**3, -y * x, -y * x**2, -y * x**3], axis=1)
        k, *_ = np.linalg.lstsq(rows * weight[:, None], y * weight, rcond=None)
        below = 1 + k[4] * x + k[5] * x**2 + k[6] * x**3
        weight = 1 / (below * y)
    fitted = (k[0] + k[1] * x + k[2] * x**2 + k[3] * x**3) / below
    print("over ", *(f"{value:.7f}" for value in k[:4]))
    print("under 1.0", *(f"{value:.7f}" for value in k[4:]))
    print(f"largest error {np.max(np.abs(fitted / y - 1)):.2e}")


if __name__ == "__main__":
    if sys.argv[1:] == ["--arc"]:
        arc_fit()
    else:
        images = table()
        OUT.write_bytes(
            b"".join(struct.pack(f"<{image.size}e", *image.ravel()) for image in images)
        )
        print(f"wrote {OUT} ({OUT.stat().st_size} bytes)")
