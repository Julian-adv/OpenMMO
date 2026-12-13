"""Build the coat mesh and paint its UV atlas before running pet_rig.py."""

import argparse
from pathlib import Path

import fast_simplification
import numpy as np
import xatlas
from PIL import Image
from scipy.ndimage import distance_transform_edt
from skimage.measure import marching_cubes

parser = argparse.ArgumentParser()
parser.add_argument("species", choices=["puppy", "kitten"])
species = parser.parse_args().species
OUT = Path("assets/pets") / species
OUT.mkdir(parents=True, exist_ok=True)
parts = []


def sculpt(tag, budget, lo, hi, step, make):
    size = np.ceil((np.array(hi) - lo) / step).astype(int) + 1
    axes = np.ogrid[tuple(slice(0, n) for n in size)]
    x, y, z = [a.astype("f") * step + v for a, v in zip(axes, lo)]
    field = np.full(size, 99, "f")

    def oval(cx, cy, cz, rx, ry, rz, blend=0.8, tilt=0, lean=0):
        a, b, c = x - cx, y - cy, z - cz
        t = np.radians(tilt)
        b, c = b * np.cos(t) + c * np.sin(t), c * np.cos(t) - b * np.sin(t)
        t = np.radians(lean)
        a, c = a * np.cos(t) + c * np.sin(t), c * np.cos(t) - a * np.sin(t)
        d = (np.sqrt((a / rx) ** 2 + (b / ry) ** 2 + (c / rz) ** 2) - 1) * min(
            rx, ry, rz
        )
        field[:] = np.minimum(field, d) - np.maximum(0, blend - abs(field - d)) ** 2 / (
            4 * blend
        )

    make(oval)
    np.maximum(field, -z, out=field)
    for i in range(3):
        assert np.take(field, [0, -1], axis=i).min() > 0, (tag, i)
    v, f, _, _ = marching_cubes(field, 0, gradient_direction="ascent")
    v, f = fast_simplification.simplify(v * step + lo, f, target_count=budget, agg=5)
    parts.append((tag, v, f))
    print(tag, len(f), flush=True)


def body(o):
    o(0, 7, 29.5, 10.7, 19, 11.7, 2, 3)
    o(0, -8, 30.7, 9.0, 15, 9.6, 3, -4)
    o(0, -16, 30, 10.4, 11.3, 10.6, 3)
    o(0, 16.5, 34.7, 10, 10.3, 13.6, 3, -22)
    o(0, 21, 41, 9.6, 9, 11.5, 2, -25)
    o(0, 20, 28, 7, 6, 9, 2, 8)
    for s in [-1, 1]:
        for x, y in [(3.1, 20.7), (5, 19)]:
            o(x * s, y, 26, 2.8, 4, 6, 0.7, 12, s * 22)
        o(7 * s, 14, 26, 5, 6.7, 10, 2, -10)
        o(7 * s, 12, 18, 3.3, 3.7, 6, 1.6, -9)
        o(7 * s, 13.6, 11.5, 2.85, 3, 8.3, 1.5, -9)
        o(7 * s, 14.6, 5, 3.2, 3.1, 3.9, 1.1)
        o(7 * s, -16.8, 25, 5.9, 8.4, 11.5, 2.4, -18)
        o(7 * s, -14, 19, 4.25, 5.7, 6.4, 1.9, -9)
        o(7 * s, -17.8, 14.8, 3.2, 3.65, 7.6, 1.4, 39)
        o(7 * s, -21, 10, 2.65, 3.3, 4.2, 1.1, 14)
        o(7 * s, -19.8, 7, 2.55, 2.7, 5.5, 1.2, -17)
        for y in [15, -19]:
            o(7 * s, y + 1.1, 2.65, 3.87, 4.64, 2.97, 1.3)
            for dx in [-2.38, 0, 2.38]:
                o(7 * s + dx, y + 4.3 - abs(dx) * 0.33, 1.9, 1.72, 2.59, 2.18, 0.25)


def head(o):
    o(0, 25.8, 49.5, 13, 11.8, 12.1)
    o(0, 28.2, 45.6, 11.9, 10.3, 8.35, 2.6)
    o(0, 35.7, 46, 5.45, 7.55, 4.6, 1.65, -8)
    o(0, 35, 38.6, 5.2, 6.55, 1.89, 0.85, -10)
    for s in [-1, 1]:
        o(s * 3.12, 38.6, 43.9, 4, 5.45, 3.55, 0.95, 2)
        o(s * 7.4, 30, 45, 4.9, 6.3, 5.2, 1.2)
        o(s * 6.2, 34.2, 52, 4, 2.55, 2.36, 1.6, 0, -s * 13)
        o(s * 1.4, 24, 60.25, 2.0, 4.2, 1.65, 0.7, -18, 0)
        o(s * 9.9, 27, 43.3, 2.12, 4.4, 4.6, 0.8, -12, s * 33)


def ear(o):
    o(11.6, 24.7, 53, 4.8, 6.8, 4.7, 0.8, -19, -10)
    o(14.3, 24, 47, 3.95, 7.2, 9.8, 1.3, -18, 13)
    o(15.8, 22, 41.1, 3.7, 7.75, 7.8, 1.1, -19, 8)
    for y, z, x in [(17, 40, 16.6), (21, 39, 17.4), (25, 40, 17), (28, 43, 16.1)]:
        o(x, y, z, 2.7, 3.3, 6, 0.8, -18, -9)


def tail(o):
    for y, z, r, ang in [
        (-26, 34, 3.3, -27),
        (-31, 36.4, 3.7, -33),
        (-36, 40.1, 4.6, -46),
        (-39.6, 45, 4.3, -66),
        (-40.8, 50.1, 3.85, -87),
        (-39.4, 53.4, 3.6, -128),
        (-36.7, 55.3, 2.86, -161),
        (-33, 55, 1.55, -190),
    ]:
        o(0, y, z, r, 5.5, r * 1.1, 1.1, ang)


sculpt(0, 4170, [-16, -31, -2], [16, 33, 55], 0.36, body)
if species == "kitten":
    import kitten

    torso = parts[0][1]
    torso[:, 0] *= 0.9
    torso[:, 2] -= (
        np.clip((torso[:, 2] - 32) / 9, 0, 1)
        * np.clip((12 - torso[:, 1]) / 9, 0, 1)
        * 1.9
    )
    sculpt(1, 2100, [-16, 10, 33], [16, 42, 63], 0.26, kitten.head)
    parts.append((2, *kitten.ear()))
else:
    sculpt(1, 2200, [-16, 10, 33], [16, 48, 66], 0.29, head)
    sculpt(2, 680, [4, 10, 29], [23, 36, 61], 0.27, ear)
_, v, f = parts[-1]
parts.append((3, v * [-1, 1, 1], f[:, ::-1]))
if species == "kitten":
    sculpt(4, 700, [-6, -43, 24], [6, -15, 70], 0.26, kitten.tail)
else:
    sculpt(4, 440, [-6, -49, 22], [6, -16, 64], 0.3, tail)

verts, faces, tags = [], [], []
for tag, v, f in parts:
    faces.extend(f + len(verts))
    verts.extend(v)
    tags.extend([tag] * len(v))
verts = np.array(verts, "f")
faces = np.array(faces, "i")
tags = np.array(tags)
atlas = xatlas.Atlas()
atlas.add_mesh(verts, faces)
pack = xatlas.PackOptions()
pack.resolution = 1024
pack.padding = 6
atlas.generate(pack_options=pack)
idx, faces, uv = atlas[0]
print("atlas", atlas.width, atlas.height, len(idx))
verts, tags = verts[idx], tags[idx]
np.savez(OUT / "coat.npz", vertices=verts, triangles=faces, uv=uv, tags=tags)


def paint(points, tag):
    x, y, z = points.T
    sin = np.sin
    streak = (
        x
        + 0.5 * sin(0.7 * y + 0.22 * z)
        + 0.15 * sin(2 * x + 0.3 * z)
        + 0.23 * sin(1.7 * y + 0.5 * z)
    )
    u = np.where(
        tag == 0, z + 0.13 * y + 0.42 * sin(0.5 * y), y + 0.38 * sin(0.4 * z + 0.3 * x)
    )
    fiber = (
        sin(6 * u + 0.86 * streak)
        + sin(7 * streak + u)
        + 0.48 * sin(10 * u - 5 * streak)
        + 0.3 * sin(12 * u + z)
    )
    edge = 0.4 * sin(x * 1.3 + 0.78 * z) + 0.12 * fiber + 0.26 * sin(0.94 * y + z * 1.8)
    if species == "kitten":
        return kitten.paint(points, tag, edge, fiber)
    a = np.abs(x)
    col = np.zeros_like(points) + [159, 85, 39]

    def glaze(mask, color):
        t = np.clip(mask, 0, 1)[:, None]
        col[:] += (np.array(color) - col) * t

    body = tag == 0
    head = tag == 1
    ear = (tag == 2) | (tag == 3)
    glaze(body * np.clip((z - 20) / 22, 0, 1), [202, 122, 62])
    glaze(head * np.clip((z - 40) / 18, 0, 1), [198, 122, 68])
    glaze(ear, [100, 49, 31])
    glaze(ear * ((z - 34) / 23 + 0.06 * fiber), [157, 78, 38])
    glaze(
        ear
        * np.clip((a - 15) / 6, 0, 1)
        * (0.4 + 0.28 * sin(0.98 * y - 0.27 * z + 0.27 * sin(0.81 * z))),
        [218, 112, 48],
    )
    glaze(
        head * (y > 33) * (1.4 - ((a - 6.7) / 4) ** 2 - ((z - 49.5) / 4) ** 2),
        [106, 41, 21],
    )
    glaze(
        head
        * (y > 34)
        * (
            1.38
            - ((a - 6.9) / 2.9) ** 2
            - ((z - 53.7 + 0.23 * (a - 6.9)) / 1.22) ** 2
            + 0.2 * edge
        ),
        [220, 148, 84],
    )
    glaze(
        body * np.clip((20 - y) / 7, 0, 1) * np.clip((z - 32) / 9, 0, 1) * 0.45,
        [153, 64, 29],
    )
    blaze = 1.6 + 0.19 * np.maximum(z - 50, 0) + 0.05 * (z - 53) ** 2
    white = np.maximum(
        np.minimum(blaze * 0.72 - abs(x + 0.4 * sin(z * 0.45)), y - 25),
        np.minimum(47.3 - z + 0.34 * a, y - 30 - 0.66 * a),
    )
    white = np.maximum(white, y - 37.6 - 0.65 * (z - 47))
    glaze(head * (white + 0.55 * edge + 0.3) * 1.75, [255, 241, 222])
    bib = np.minimum(y - 18.4, 8.7 - a + 0.16 * (z - 30)) - np.maximum(0, 18 - z) * 1.9
    socks = 12 - z + np.where(y > 0, -1.3 * x / 7, -1 * x / 7) + 0.8 * sin(y)
    belly = np.minimum(22 - z, 6 - a)
    glaze(
        body * (np.maximum(np.maximum(bib, socks), belly) + edge + 0.4), [255, 239, 216]
    )
    glaze(body * np.clip((4 - z) / 4, 0, 1) * 0.33, [169, 97, 58])
    glaze(body * (y > 21) * np.clip((z - 29) / 9, 0, 1) * 0.55, [137, 78, 45])
    glaze((tag == 4) * (z - 45.2 + edge), [255, 238, 205])
    glaze(head * (y > 39) * np.clip(1 - abs(z - 40.2), 0, 1), [109, 54, 31])
    glaze(
        head * (y > 40) * np.clip(0.6 - a, 0, 1) * np.clip((46 - z), 0, 1), [86, 42, 29]
    )
    for dx, dz in [(3.8, 44.5), (5.2, 43.7), (2.8, 43.1), (4.1, 42.35)]:
        glaze(
            head
            * (y > 40)
            * np.clip(1.7 - ((a - dx) ** 2 + (z - dz) ** 2) * 9, 0, 1)
            * 0.65,
            [115, 66, 37],
        )
    shade = (
        1
        + 0.013 * fiber
        + 0.01 * sin(4 * streak + u)
        + 0.03 * sin(0.53 * y + 0.8 * x + 0.6 * z)
    )
    curl = (
        y
        + 1.18 * sin(0.62 * z + 0.26 * y)
        + 0.58 * sin(0.84 * z + 0.19 * x)
        + 0.05 * (z - 44) ** 2
    )
    lock = (
        sin(1.7 * curl)
        + 0.68 * sin(3 * curl + 0.41 * x)
        + 0.4 * sin(5 * curl + 0.3 * z)
    )
    fur = np.where(
        body & (z > 20),
        z + 0.98 * sin(0.29 * y + 0.3 * x) + 0.2 * sin(0.6 * y + 0.7 * x) + 0.16 * y,
        x + 0.16 * sin(z) + 0.33 * sin(0.5 * y + 0.4 * z) + 0.4 * y,
    )
    flow = np.where(ear, curl, fur)
    fur_noise = (
        sin(flow * 9 + 0.4 * z)
        + 0.55 * sin(flow * 15 + 0.5 * x + sin(0.4 * z))
        + 0.44 * sin(flow * 19 + 0.32 * y)
    )
    shade += ear * (0.098 * lock) + np.where(ear, 0.056, 0.015) * fur_noise
    shade += np.where(ear, 0.032, 0.009) * sin(flow * 3 + 0.6 * x + 0.24 * z + 0.3 * y)
    return np.clip(col * shade[:, None], 0, 255)


size = 1024
image = np.zeros((size, size, 3), np.uint8)
mask = np.zeros((size, size), bool)
world = np.zeros((size, size, 4), "f")
for tri in faces:
    p, q, r = uv[tri] * size - 0.5
    l, b = np.ceil(np.minimum(np.minimum(p, q), r)).astype(int)
    h, t = np.floor(np.maximum(np.maximum(p, q), r)).astype(int)
    j, i = np.mgrid[b : t + 1, l : h + 1]
    a, c = q - p, r - p
    det = a[0] * c[1] - c[0] * a[1]
    if abs(det) < 1e-6:
        continue
    U = ((i - p[0]) * c[1] - (j - p[1]) * c[0]) / det
    V = ((j - p[1]) * a[0] - (i - p[0]) * a[1]) / det
    keep = (U >= 0) & (V >= 0) & (U + V <= 1)
    xyz = verts[tri]
    mask[j[keep], i[keep]] = True
    world[j[keep], i[keep], :3] = (
        xyz[0] + U[keep, None] * (xyz[1] - xyz[0]) + V[keep, None] * (xyz[2] - xyz[0])
    )
    world[j[keep], i[keep], 3] = tags[tri[0]]
image[mask] = paint(world[mask, :3], world[mask, 3])
nearest = distance_transform_edt(~mask, return_distances=False, return_indices=True)
image = image[tuple(nearest)]
Image.fromarray(image[::-1]).save(OUT / "coat.png")
