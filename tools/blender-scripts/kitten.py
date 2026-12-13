"""Silver tabby shapes and coat markings in sculpt coordinates."""

import numpy as np


def head(o):
    o(0, 24, 49.8, 12.6, 11.1, 10.9)
    o(0, 26.8, 46, 11.8, 9.6, 7.6, 2.1)
    o(0, 33.4, 46, 3, 4.9, 4.2, 1.2, -15)
    o(0, 33.6, 41.8, 3.9, 4, 2.2, 1.2)
    for s in (-1, 1):
        o(2.35 * s, 35.1, 43.8, 3.5, 3.7, 2.62, 1.15)
        o(8.8 * s, 28, 45.6, 3.6, 5.7, 4.4, 1.8, 0, 28 * s)
        o(5.2 * s, 32, 52.8, 4.6, 2.4, 1.85, 1.3, 0, 14 * s)


def ear_width(t):
    return 6.45 * (1 - t**1.6) ** 0.75 + 0.14


def ear():
    verts, faces = [], []
    n = 20
    for j in range(13):
        t = j / 12
        w = ear_width(t)
        for i in range(n):
            a = i * 2 * np.pi / n
            u, v = np.cos(a), np.sin(a)
            depth = v * 0.55 if v < 0 else v * (0.62 - 0.72 * np.exp(-4 * u * u))
            verts.append(
                (
                    8.2 + 3.35 * t + w * u,
                    25.4 + t + w * (depth - 0.35 * u),
                    52 + 15.2 * t + 2 * u * (1 - t),
                )
            )
            if j:
                p = j * n + i
                q = j * n + (i + 1) % n
                faces.extend([(p - n, q - n, q), (p - n, q, p)])
    for i in range(1, n - 1):
        faces.extend([(0, i + 1, i), (12 * n, 12 * n + i, 12 * n + i + 1)])
    return np.array(verts), np.array(faces)


def tail(o):
    for y, z, angle, r in [
        (-25, 34, -24, 2.7),
        (-31, 38, -48, 3.1),
        (-34.6, 44, -70, 3.3),
        (-36, 51, -90, 3.45),
        (-35.2, 57, -112, 3.4),
        (-32.5, 61, -138, 3.2),
        (-28, 63.1, -168, 2.95),
        (-24, 62.7, -198, 2.45),
        (-21.8, 61.5, -218, 1.65),
    ]:
        o(0, y, z, r, 6.1 if r > 2.5 else 3.2, r, 1.2, angle)


def paint(points, tag, edge, fiber):
    x, y, z = points.T
    a = abs(x)
    body, head, ear, tail = tag == 0, tag == 1, (tag == 2) | (tag == 3), tag == 4
    color = np.full_like(points, [157, 156, 166])

    def layer(mask, rgb):
        color[:] += (rgb - color) * np.clip(mask, 0, 1)[:, None]

    dark = [75, 73, 84]
    white = [255, 246, 234]
    layer((z - 25) / 19, [119, 118, 132])
    layer(body * (z - 34) / 7, [84, 83, 99])
    flank = y + 2.8 * np.sin(0.23 * z + 0.15 * y) + 0.16 * z + 0.45 * edge
    layer(body * (z > 22) * (0.25 + 0.95 * np.cos(flank * 0.86)) * (z - 21) / 19, dark)
    layer(
        body
        * (z < 25)
        * (0.35 + np.cos(z * 1.08 + 0.42 * a + 0.17 * y + 0.32 * edge))
        * 0.67,
        dark,
    )
    bib = np.minimum(y - 18.3, 8.3 - a + 0.15 * (z - 30)) - np.maximum(0, 18 - z) * 2
    layer(
        body
        * (
            np.maximum.reduce(
                [
                    bib,
                    9 - z + 0.5 * np.sin(y),
                    np.minimum(22 - z, 6 - a) - np.maximum(0, abs(y) - 10) * 1.55,
                ]
            )
            + edge
        ),
        white,
    )
    layer(body * (4 - z) * 0.09, [173, 153, 145])
    layer(head * (56 - z) / 12, [204, 193, 182])
    nape = np.clip((25 - y) / 10, 0, 1)
    nape *= nape * (3 - 2 * nape)
    stripes = a * 1.36 - 0.46 * abs(z - 55) * (1 - nape)
    strands = np.sin(6 * x + 0.45 * z + 0.3 * y + np.sin(2 * x + 0.45 * y))
    stripes += nape * (0.09 * a * np.sin(0.45 * z) + 0.35 * strands)
    layer(head * nape * (0.38 + 0.16 * strands), [87, 85, 99])
    layer(
        head
        * np.clip((z - 50 + 7 * nape + edge) / 4, 0, 1)
        * (0.34 - 0.33 * nape + np.cos(stripes + edge * 0.58)),
        dark,
    )
    for h in [46, 49.7]:
        layer(
            head
            * np.clip((a - 5) / 3, 0, 1)
            * (1.6 - abs(z - h + 0.43 * (a - 7) - 0.34 * edge)),
            dark,
        )
    layer(
        head * (y > 29) * (1.22 - ((a - 5) / 3.25) ** 2 - ((z - 49.5) / 2.8) ** 2),
        [60, 54, 61],
    )
    blaze = np.minimum(56 - z - 0.95 * a, 1.28 + 0.35 * abs(z - 51) - a)
    layer(
        head
        * (y > 25)
        * (np.maximum(blaze, 47.25 - z - 0.28 * a) + edge * 0.46 + 0.45),
        white,
    )
    layer(head * (y > 36) * (1 - abs(z - 42.5 - 0.1 * a) * 4), [113, 77, 73])
    for dx, dz in [(2, 44.2), (3.4, 43.8), (4.2, 44.6), (2.95, 45)]:
        layer(
            head * (y > 36) * (0.73 - 12 * ((a - dx) ** 2 + (z - dz) ** 2)),
            [127, 106, 99],
        )
    t = np.clip((z - 52) / 15.2, 0, 1)
    w = ear_width(t)
    u = (a - 8.2 - 3.35 * t) / w
    layer(ear * (abs(u) - 0.67) * 4, [219, 207, 199])
    inside = ear * (y > 25.4 + t - 0.31 * w - 0.35 * u * w)
    layer(inside * (0.89 - abs(u) + 0.035 * edge) * 7, [231, 160, 152])
    layer(inside * (0.65 - abs(u)) * 1.25, [169, 92, 96])
    layer(tail * (0.28 + np.cos(0.77 * (z + 0.37 * y) + edge * 0.28)), dark)
    layer(tail * (z + y * 0.74 - 42 + edge * 0.55), white)
    return np.clip(
        color * (1 + 0.032 * fiber + 0.025 * np.sin(3 * x + y + 0.6 * z))[:, None],
        0,
        255,
    )
