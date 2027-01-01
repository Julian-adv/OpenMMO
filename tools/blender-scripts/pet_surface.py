"""Bake tangent normals and surface response for the existing pet UV atlases."""

from math import pi
from pathlib import Path

import numpy as np


def coat_atlas(verts, faces, uv, tags, size):
    from scipy.ndimage import distance_transform_edt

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
            xyz[0]
            + U[keep, None] * (xyz[1] - xyz[0])
            + V[keep, None] * (xyz[2] - xyz[0])
        )
        world[j[keep], i[keep], 3] = tags[tri[0]]
    nearest = distance_transform_edt(~mask, return_distances=False, return_indices=True)
    return world, mask, tuple(nearest)


def feather_grain(size):
    y, x = np.mgrid[:size, :size].astype("f") / size
    rng = np.random.default_rng(18)
    noise = rng.normal(0, 1, x.shape)
    shaft = (x - 0.735) / 0.205
    barbs = y - 0.27 * abs(shaft) + 0.018 * np.sin(15 * y + shaft * 3)
    spine = np.exp(-1200 * shaft**2)
    vane = 0.78 + 0.08 * np.sin(384 * barbs) + 0.06 * np.sin(526 * barbs) + 0.17 * spine
    u = x / 0.47
    curls = u * 2 * pi * 19 + 0.8 * np.sin(24 * y + 12 * pi * u)
    layer = 2 * pi * y * 17 + 0.94 * np.cos(curls)
    down = (
        0.77
        + 0.11 * np.cos(layer)
        + 0.08 * np.sin(curls * 10 + np.sin(23 * y))
        + 0.06 * np.cos(curls)
    )
    val = np.where(x < 0.5, down, vane) + noise * 0.054
    val = np.where(x > 0.96, 1, np.clip(val, 0.25, 1))
    quill = np.exp(-54 * shaft**2)
    ridges = 0.36 * np.sin(119 * barbs) + 0.18 * np.sin(212 * barbs)
    flight = 2.4 * (vane - 0.78) + 1.4 * quill + ridges
    relief = np.where(x < 0.5, (down - 0.77) * 2.1, flight)
    rough = np.where(x < 0.5, 0.62, 0.48 + 0.13 * abs(shaft) - 0.1 * quill)
    return val, np.where(x > 0.96, 0, relief), np.where(x > 0.96, 0.57, rough)


def ear_curl(x, y, z):
    return (
        y
        + 1.18 * np.sin(0.62 * z + 0.26 * y)
        + 0.58 * np.sin(0.84 * z + 0.19 * x)
        + 0.05 * (z - 44) ** 2
    )


def fur(kind, size):
    from scipy.ndimage import map_coordinates

    with np.load(f"assets/pets/{kind}/coat.npz") as data:
        world, mask, nearest = coat_atlas(
            data["vertices"], data["triangles"], data["uv"], data["tags"], size
        )
    x, y, z, tag = world[mask].T
    cat = kind == "kitten"
    rng = np.random.default_rng(124 if cat else 871)
    noise = rng.standard_normal((64, 64, 64), dtype="f")

    def fibers(a, b, along, length):
        def sample(scale):
            return map_coordinates(
                noise,
                [a * scale, b * scale, along * scale / length],
                order=1,
                mode="grid-wrap",
            )

        return sample(4.25) + 0.5 * sample(1.95) + 0.18 * sample(0.85)

    # Sample in sculpt space so the same hairs cross both sides of UV seams.
    sway = np.sin(0.4 * y + 0.21 * z + 0.32 * x)
    flank = fibers(x + 0.36 * sway, z + 0.23 * y + 0.54 * sway, y, 7 if cat else 12)
    leg = fibers(x + 0.14 * sway, y + 0.22 * np.sin(0.6 * z), z, 5)
    chest = np.clip((y - 14) / 6, 0, 1)
    body = np.clip((z - 18) / 10, 0, 1) * (1 - chest)
    hair = leg + (flank - leg) * body
    face = tag == 1
    hair[face] = 0.68 * fibers(
        x[face] + 0.32 * y[face], z[face] + 0.18 * sway[face], y[face], 3
    )
    if not cat:
        ear = (tag == 2) | (tag == 3)
        curl = ear_curl(x[ear], y[ear], z[ear])
        hair[ear] = fibers(x[ear], curl, z[ear], 9) + 0.46 * np.sin(1.7 * curl)
    tail = tag == 4
    radius = np.hypot(y[tail] + (21 if cat else 28), z[tail] - (49 if cat else 45))
    hair[tail] = fibers(x[tail] + 0.23 * sway[tail], radius, z[tail], 7)
    height = np.zeros(mask.shape, "f")
    height[mask] = hair * (0.31 if cat else 0.34)
    rough = np.where(world[:, :, 3] == 1, 0.78, 0.83 if cat else 0.87)
    return height[nearest], rough[nearest]


def bake(kind):
    from PIL import Image

    out = Path("client/public/textures/pets")
    out.mkdir(parents=True, exist_ok=True)
    if kind == "crow":
        _, height, rough = feather_grain(512)
    else:
        height, rough = fur(kind, 768)
    dy, dx = np.gradient(height)
    normal = np.stack((-dx, -dy, np.ones_like(dx)), axis=-1)
    normal /= np.linalg.norm(normal, axis=-1, keepdims=True)
    normal = np.rint(normal * 16) * 8 + 128
    occlusion = 1 + np.minimum(height, 0) * 0.52
    response = np.stack(
        (occlusion, np.clip(rough - 0.21 * height, 0.36, 1), np.zeros_like(height)),
        axis=-1,
    )
    for name, pixels in (("normal", normal), ("ao-roughness", response * 255)):
        image = Image.fromarray(np.clip(pixels[::-1], 0, 255).astype("uint8"))
        image.save(out / f"{kind}-{name}.webp", lossless=name == "normal", quality=92)


if __name__ == "__main__":
    for pet in ("kitten", "puppy", "crow"):
        bake(pet)
