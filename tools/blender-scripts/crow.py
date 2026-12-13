"""Build the shelter crow from the repository root with Blender 5.2."""

import sys
from math import cos, pi, sin
from pathlib import Path

import bpy
import numpy as np
from mathutils import Matrix, Quaternion
from mathutils import Vector as V

sys.path.insert(0, str(Path(__file__).parent))
from icon_render import add_light, principled, save_icon

bpy.ops.wm.read_factory_settings(use_empty=True)
bpy.context.preferences.filepaths.save_version = 0
scene = bpy.context.scene
scene.unit_settings.system = "METRIC"
scene.render.fps = 30
root = Path.cwd()
(root / "client/public/models/pets").mkdir(parents=True, exist_ok=True)
verts, faces, colors, weights = [], [], [], []
uvs = []
bones = {}
wings = []
X, Y, Z = V((1, 0, 0)), V((0, 1, 0)), V((0, 0, 1))
body = V((0, 0, 22))
neck = V((0, -7, 30))
bones["Body"] = (body, None)
bones["Head"] = (neck, "Body")
bones["Jaw"] = (V((0, -15, 34)), "Head")
bones["Tail"] = (V((0, 8, 18)), "Body")


def point(p, tint, joint, light=1):
    uvs.append((0.99, 0.99))
    verts.append(V(p) * 0.01)
    colors.append(tuple((min(1, light * c / 255)) ** 2.2 for c in tint) + (1,))
    weights.append({joint: 1} if isinstance(joint, str) else joint)


def bridge(n):
    b = len(verts) - n
    for i in range(n):
        j = (i + 1) % n
        faces.append((b - n + i, b - n + j, b + j, b + i))


def loft(rows, tint, joint, n=16, forward=False):
    for j, (y, z, w, h) in enumerate(rows):
        for i in range(n):
            a = 2 * pi * i / n
            p = (
                (w * cos(a), y, z + h * sin(a))
                if forward
                else (w * cos(a), y + h * sin(a), z)
            )
            point(
                p,
                tint(j, a) if callable(tint) else tint,
                joint(j) if callable(joint) else joint,
                0.95 + 0.05 * cos(a * 3 + j * 0.7),
            )
            if callable(joint):
                uvs[-1] = (i / n * 0.47, 0.04 + 0.9 * j / (len(rows) - 1))
        if j:
            bridge(n)
        else:
            faces.append(tuple(reversed(range(len(verts) - n, len(verts)))))
    faces.append(tuple(range(len(verts) - n, len(verts))))


def tube(path, radii, tint, joint, n=7, axis=X):
    path = list(map(V, path))
    for j, p in enumerate(path):
        d = (path[min(j + 1, len(path) - 1)] - path[max(0, j - 1)]).normalized()
        v = d.cross(axis).normalized()
        u = v.cross(d)
        for i in range(n):
            a = 2 * pi * i / n
            point(
                p + radii[j] * (u * cos(a) + v * sin(a)),
                tint,
                joint,
                1 + 0.08 * sin(3 * a),
            )
        if j:
            bridge(n)
        else:
            faces.append(tuple(reversed(range(len(verts) - n, len(verts)))))
    faces.append(tuple(range(len(verts) - n, len(verts))))


def oval(p, size, tint, joint, n=10, m=6):
    for j in range(m + 1):
        t = pi * (j / m - 0.5)
        for i in range(n):
            a = 2 * pi * i / n
            point(
                V(p)
                + V(
                    (
                        size[0] * cos(t) * cos(a),
                        size[1] * cos(t) * sin(a),
                        size[2] * sin(t),
                    )
                ),
                tint,
                joint,
            )
        if j:
            bridge(n)


def feather(base, tip, normal, width, tint, joint, curve=0.34):
    base = V(base)
    d = V(tip) - base
    side = d.cross(V(normal)).normalized()
    up = side.cross(d.normalized())
    for j, (t, r) in enumerate(
        [(0, 0.42), (0.43, 1), (0.79, 0.89), (0.94, 0.64), (1, 0.045)]
    ):
        for k in [-1, 0, 1]:
            point(
                base
                + t * d
                + side * (width * r * k)
                + up * (curve * (sin(pi * t) + (0.55 if not k else 0) * r)),
                tint,
                joint,
                (0.86 if k else 1.21) * (1 - 0.15 * t),
            )
            uvs[-1] = (0.735 + 0.205 * k, 0.04 + 0.9 * t)
        if j:
            b = len(verts) - 3
            for i in (b, b + 1):
                faces.append((i - 3, i, i + 1, i - 2))


ink = (23, 23, 31)
slate = (49, 52, 70)
blue = (54, 62, 91)
leg = (48, 45, 50)
gold = (218, 169, 90)


def plumage(i, a):
    gloss = sin(2 * a + i * 0.27) ** 2
    return (34 + 6 * gloss, 35 + 8 * gloss, 45 + 15 * gloss) if i > 4 else (34, 33, 39)


def trunk_weight(j):
    t = [0] * 7 + [0.14, 0.54, 0.92]
    w = t[j] if j < len(t) else 1
    return {"Body": 1 - w, "Head": w}


profile = [
    (7, 12, 0.35, 1),
    (6, 13, 3.6, 5.1),
    (4, 15, 6, 8),
    (2, 18, 7.6, 11.92),
    (0, 21, 8.2, 13.18),
    (-0.6, 24, 8.2, 13.4),
    (-2, 27, 7.3, 11.8),
    (-5.5, 29, 6.25, 8.1),
    (-8, 31, 5.48, 6.2),
    (-9.6, 33, 5.4, 6),
    (-10.3, 35, 5.48, 6.13),
    (-10.65, 37, 5.25, 5.8),
    (-10.45, 39, 4.32, 4.88),
    (-10.3, 40.42, 2.5, 2.9),
    (-10.3, 40.9, 0.2, 0.25),
]


def rounded_profile():
    rows = []
    for i in range(len(profile) - 1):
        p, q, r, h = [
            V(profile[max(0, min(j, len(profile) - 1))]) for j in range(i - 1, i + 3)
        ]
        for t in [0, 0.5]:
            rows.append(
                q
                + 0.5
                * t
                * (
                    (r - p)
                    + t * ((2 * p - 5 * q + 4 * r - h) + t * (-p + 3 * q - 3 * r + h))
                )
            )
    return [*rows, profile[-1]]


loft(
    rounded_profile(),
    lambda i, a: plumage(i / 2, a),
    lambda j: trunk_weight(j // 2),
    36,
)
for row in range(6, 10):
    y, z, w, h = profile[row]
    by, bz, bw, bh = profile[row - 1]
    for j in range(24):
        a = (j + 0.5 * (row % 2)) * pi / 12
        outward = V((sin(a), -cos(a), 0))
        start = V((w * sin(a), y - h * cos(a), z))
        end = V((bw * sin(a), by - bh * cos(a), bz))
        color = (36, 37, 48) if row < 8 else (39, 42, 57)
        feather(
            start - outward * 0.21,
            (end - start) * (1.21 + 0.24 * sin(j * 7 + row * 2))
            + start
            + outward * 0.02,
            outward,
            0.98,
            color,
            trunk_weight(row),
            0.16,
        )

loft(
    [
        (-13, 35, 3, 1.88),
        (-16, 35, 2.31, 1.59),
        (-18, 35, 1.84, 1.28),
        (-20.8, 34.65, 1.2, 0.88),
        (-22.46, 34.1, 0.57, 0.48),
        (-23, 33.54, 0.08, 0.09),
    ],
    (40, 40, 49),
    "Head",
    14,
    True,
)
loft(
    [
        (-13, 33.55, 2.8, 1.12),
        (-16.6, 33.55, 2, 0.71),
        (-19, 33.62, 1.42, 0.47),
        (-22.67, 33.45, 0.09, 0.1),
    ],
    ink,
    "Jaw",
    12,
    True,
)
for s in (-1, 1):
    oval((s * 4.40, -13.04, 36.35), (0.94, 1.27, 1.19), (19, 18, 23), "Head", 14, 8)
    oval((s * 4.77, -13.34, 36.35), (0.74, 1.02, 0.99), (102, 68, 44), "Head", 14, 7)
    oval((s * 5.09, -13.62, 36.36), (0.55, 0.8, 0.77), (9, 9, 14), "Head", 14, 7)
    oval((s * 5.39, -14.05, 36.73), (0.135, 0.14, 0.14), (243, 242, 232), "Head", 7, 4)
    oval((s * 1.69, -17.46, 35.54), (0.21, 0.57, 0.24), ink, "Head")
    for i in range(5):
        feather(
            (s * (0.32 + i * 0.55), -14.4, 37.2 - 0.16 * i),
            (s * (0.34 + i * 0.43), -18 + 0.28 * i, 36.14 - 0.17 * i),
            Z,
            0.45,
            slate,
            "Head",
            0.12,
        )
    foot = "Foot" + ("L" if s == 1 else "R")
    bones[foot] = (V((s * 4, 1, 14)), "Body")
    tube(
        [(s * 4, 2, 17), (s * 4, 1, 12), (s * 4.2, 2.4, 9), (s * 4.4, 1.8, 7.6)],
        [3, 2.45, 1.4, 0.85],
        ink,
        foot,
        10,
    )
    tube(
        [(s * 4.2, 2.4, 9), (s * 4.48, 0.15, 2), (s * 4.5, -0.4, 0.83)],
        [0.85, 0.59, 0.81],
        leg,
        foot,
        10,
    )
    for dx, dy in [(-2, -4), (0, -5.5), (2, -4), (0.3, 3.45)]:
        p = V((s * 4.5, -0.4, 0.74))
        d = V((dx, dy, 0))
        tube(
            [
                p,
                p + d * 0.44 - Z * 0.19,
                p + d * 0.84 - Z * 0.34,
                p + d * 0.93 - Z * 0.27,
            ],
            [0.54, 0.39, 0.37, 0.29],
            leg,
            foot,
            6,
        )
        tube(
            [
                p + d * 0.85 - Z * 0.32,
                p + d - Z * 0.21,
                p + d * 1.13 - Z * 0.41,
                p + d * 1.17 - Z * 0.735,
            ],
            [0.27, 0.24, 0.15, 0.015],
            ink,
            foot,
            5,
        )
    if s == -1:
        tube(
            [(-4.39, 1.52, 6.25), (-4.45, 0.86, 4.07)],
            [1.13, 1.08],
            (25, 75, 79),
            foot,
            16,
        )
        for z in [4.2, 6.1]:
            y = 0.86 + (z - 4.1) * 0.31
            tube(
                [(-4.42, y, z), (-4.42, y + 0.035, z + 0.12)],
                [1.13, 1.13],
                gold,
                foot,
                14,
            )
        oval((-4.42, 0.09, 5.38), (0.86, 0.32, 0.87), gold, foot, 12)
        oval((-4.42, -0.16, 5.38), (0.71, 0.15, 0.69), (113, 68, 28), foot, 10)
        for i in range(8):
            r = 0.66 if i % 2 == 0 else 0.2
            point(
                (-4.42 + r * cos(i * pi / 4), -0.34, 5.38 + r * sin(i * pi / 4)),
                gold,
                foot,
            )
        faces.append(tuple(range(len(verts) - 8, len(verts))))
for i in range(-5, 6):
    u = i / 5
    plume = f"Rectrix.{i + 5:02d}"
    bones[plume] = (V((u * 3, 7, 18.1)), "Tail")
    feather(
        (u * 3, 7, 18.1),
        (u * 6.1, 32 - 2.7 * u * u, 5.8 + 1.85 * u * u),
        Z,
        1.77,
        (42, 43, 57),
        plume,
        1.12,
    )


def frame(d, normal):
    along = d.normalized()
    across = along.cross(normal).normalized()
    return Matrix((across, along, across.cross(along))).transposed().to_quaternion()


for s in (-1, 1):
    for i in range(16):
        u = i / 15
        name = f"Flight.{'L' if s > 0 else 'R'}.{i:02d}"
        folded = V(
            (
                s * (4.1 + 4.12 * sin(pi * u * 0.86)),
                -5 - 2.45 * sin(pi * u) + 11 * u**4,
                29.25 - 8.4 * u - 0.65 * sin(2 * pi * u),
            )
        )
        end = V((s * (3.5 + 4.5 * sin(pi * u)), 13 + 15 * u, 21 - 13 * u))
        normal = V((s, 0, 0.78 - 1.13 * u))
        start = V((s * (3 + 25 * u), -11 + 1.45 * sin(2 * pi * u), 0))
        if i < 9:
            target = V((s * (5 + 2.42 * i), 12.5 + 0.9 * sin(i * 0.45), 0))
        else:
            j = i - 9
            target = V(
                (
                    s * [28, 32, 36, 40, 44, 46, 43][j],
                    [11.8, 10, 7.4, 4.25, 0.65, -3.2, -7.4][j],
                    0,
                )
            )
        spread = target - start
        d = (end - folded).normalized() * spread.length
        bones[name] = (folded, "Body")
        wings.append((name, s, u, folded, start, frame(d, normal), frame(spread, Z)))
        n = normal.normalized()
        feather(
            folded,
            folded + d,
            n,
            2.35 if i < 10 else 2.06,
            (45, 47, 63) if i % 2 else (38, 40, 53),
            name,
            0.49,
        )
        feather(
            folded + n * 0.15,
            folded + d * 0.88 + n * 0.25,
            n,
            0.11,
            (78, 77, 87),
            name,
            0.5,
        )
        feather(
            folded + n * 0.32, folded + d * 0.64 + n * 0.68, n, 2.47, slate, name, 0.72
        )
        feather(
            folded + n * 0.55 - d * 0.05,
            folded + d * (0.38 + 0.04 * (i % 2)) + n * 1.01,
            n,
            2.47,
            blue if i % 3 else (62, 64, 92),
            name,
            0.7,
        )
        feather(
            folded - n * 0.1 - d * 0.095,
            folded + d * (0.16 + 0.035 * (i % 3)) + n * 1.26,
            n,
            2.31,
            (47, 55, 80),
            name,
            0.52,
        )

mat = principled("Midnight plumage", (0.1, 0.1, 0.1, 1), 0.68, 0.08)
mat.use_backface_culling = False
tint = mat.node_tree.nodes.new("ShaderNodeVertexColor")
tint.layer_name = "Plumage"


def grain():
    size = 512
    y, x = np.mgrid[:size, :size].astype("f") / size
    rng = np.random.default_rng(18)
    noise = rng.normal(0, 1, x.shape)
    shaft = (x - 0.735) / 0.205
    barbs = y - 0.27 * abs(shaft) + 0.018 * np.sin(15 * y + shaft * 3)
    vane = (
        0.78
        + 0.08 * np.sin(384 * barbs)
        + 0.06 * np.sin(526 * barbs)
        + 0.17 * np.exp(-1200 * shaft**2)
    )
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
    img = bpy.data.images.new("Feather grain", size, size, alpha=False)
    img.pixels.foreach_set(
        np.stack((val, val, val, np.ones_like(val)), axis=2).astype("f").ravel()
    )
    img.pack()
    return img


texture = mat.node_tree.nodes.new("ShaderNodeTexImage")
texture.image = grain()
multiply = mat.node_tree.nodes.new("ShaderNodeMixRGB")
multiply.blend_type = "MULTIPLY"
multiply.inputs[0].default_value = 1
links = mat.node_tree.links
links.new(texture.outputs[0], multiply.inputs[1])
links.new(tint.outputs[0], multiply.inputs[2])
links.new(
    multiply.outputs[0], mat.node_tree.nodes["Principled BSDF"].inputs["Base Color"]
)
mesh = bpy.data.meshes.new("Corvus")
mesh.from_pydata(verts, [], faces)
mesh.update()
uv = mesh.uv_layers.new()
for poly in mesh.polygons:
    poly.use_smooth = True
    coords = [uvs[i] for i in poly.vertices]
    seam = max(x for x, y in coords) - min(x for x, y in coords) > 0.44
    for k, (x, y) in zip(poly.loop_indices, coords):
        uv.data[k].uv = (0.47 if seam and x == 0 else x, y)

attr = mesh.color_attributes.new("Plumage", "FLOAT_COLOR", "POINT")
for i, c in enumerate(colors):
    attr.data[i].color = c
animal = bpy.data.objects.new("Carrion crow", mesh)
scene.collection.objects.link(animal)
mesh.materials.append(mat)
rig = bpy.data.objects.new("Crow", bpy.data.armatures.new("Crow"))
scene.collection.objects.link(rig)
bpy.context.view_layer.objects.active = rig
rig.select_set(True)
bpy.ops.object.mode_set(mode="EDIT")
for name, (pivot, parent) in bones.items():
    b = rig.data.edit_bones.new(name)
    b.head = pivot * 0.01
    b.tail = b.head + Y * 0.025
    if parent:
        b.parent = rig.data.edit_bones[parent]
bpy.ops.object.mode_set(mode="OBJECT")
for name in bones:
    animal.vertex_groups.new(name=name)
for i, groups in enumerate(weights):
    for name, w in groups.items():
        if w:
            animal.vertex_groups[name].add([i], w, "REPLACE")
animal.parent = rig
animal.modifiers.new("Skin", "ARMATURE").object = rig
rig.animation_data_create()


def pose(name, q, delta=None):
    b = rig.pose.bones[name]
    b.rotation_quaternion = q
    b.keyframe_insert(data_path="rotation_quaternion")
    if delta is not None:
        b.location = delta * 0.01
        b.keyframe_insert(data_path="location")


def ease(x):
    t = max(0, min(1, x))
    return t * t * (3 - 2 * t)


def animate(clip, count):
    for bone in rig.pose.bones:
        bone.matrix_basis.identity()
    fan_tail = clip not in ("idle", "preen")
    spread_wings = fan_tail and clip != "fetch"
    action = bpy.data.actions.new(clip)
    rig.animation_data.action = action
    action.use_fake_user = True
    for i in range(count + 1):
        scene.frame_set(i)
        t = i / count
        a = 2 * pi * t
        altitude = 0
        opening = 0
        beat = 0
        lift = 0
        if clip in ("fly", "glide", "dive"):
            altitude = 62
            opening = 1
            beat = 0.91 * sin(a) if clip == "fly" else 0.1 * sin(a)
            lift = 1.5 * cos(a) if clip == "fly" else 1.02 + 0.48 * cos(a)
        dive = sin(pi * t) ** 2 if clip == "dive" else 0
        if dive:
            beat = 0.64 * dive + 0.26 * sin(2 * a) * dive
            altitude = 62 * (1 - dive)
            lift = 1.5 * (1 - dive)
        if clip in ("takeoff", "land"):
            phase = t if clip == "takeoff" else 1 - t
            opening = ease(phase * 1.5)
            beat = sin(phase * 2 * pi) * 0.91
            lift = 1.5 * opening
            altitude = 62 * ease(phase)
        peck = sin(pi * t) ** 4 if clip == "fetch" else 0
        preen = sin(pi * t) ** 2 if clip == "preen" else 0
        idle = clip == "idle"
        pitch = 0.53 * opening + 1.17 * peck + 0.64 * dive + 0.013 * sin(a)
        tilt = Quaternion(X, pitch)
        shift = Z * (lift - 6.42 * peck - 5.9 * dive)
        pose("Body", tilt, shift + Z * altitude)
        yaw = 0.48 * sin(a) * sin(2 * a) if idle else -2.12 * preen
        pose(
            "Head",
            Quaternion(Z, yaw)
            @ Quaternion(Y, 0.18 * sin(a) if idle else 0.18 * preen)
            @ Quaternion(
                X,
                -0.37 * opening
                + 0.21 * dive
                - 0.16 * peck
                + 0.32 * preen
                + 0.07 * sin(3 * a),
            ),
            V((-2, 0, 1.4)) * preen,
        )
        pose(
            "Jaw",
            Quaternion(X, -0.095 * (peck + dive) - 0.13 * preen * (1 + sin(6 * a))),
        )
        pose(
            "Tail",
            Quaternion(X, -0.16 * peck - 0.18 * dive + 0.055 * sin(a) - 0.06 * opening),
        )
        if fan_tail:
            fan = 0.19 * opening + 0.11 * dive + 0.07 * peck
            for feather_index in range(11):
                pose(
                    f"Rectrix.{feather_index:02d}",
                    Quaternion(Z, fan * (5 - feather_index) / 5),
                )
        for side in ("L", "R"):
            name = "Foot" + side
            pivot = bones[name][0]
            correction = tilt.inverted() @ (pivot - body - shift) - (pivot - body)
            pose(
                name,
                Quaternion(X, 1.23 * opening - pitch * (1 - opening) - 0.64 * dive),
                correction * (1 - opening),
            )
        if not spread_wings:
            continue
        for name, s, u, folded, start, rest, extended in wings:
            hinge = V((s * 4, -3, 25))
            angle = beat * (0.78 + 0.27 * u) + opening * (0.08 + 0.09 * u)
            bend = Quaternion(Y, -s * angle)
            wrist = Quaternion(
                Y,
                -s
                * (
                    0.12 * beat * u
                    + 0.055 * opening * u
                    - (0.18 * sin(a) * sin(2 * a) * u if clip == "fly" else 0)
                ),
            )
            move = tilt.inverted() @ bend
            base = hinge + move @ (start - V((s * 4, -5, 0)))
            q = rest.slerp(move @ wrist @ extended, opening) @ rest.inverted()
            pose(name, q, (base - folded) * opening)
    rig.animation_data.action = None


for clip, count in [
    ("idle", 108),
    ("preen", 66),
    ("takeoff", 18),
    ("fly", 10),
    ("glide", 42),
    ("dive", 36),
    ("land", 18),
    ("fetch", 24),
]:
    animate(clip, count)
for b in rig.pose.bones:
    b.matrix_basis.identity()
scene.frame_start = 0
scene.frame_end = 108
scene.frame_set(0)
animal.select_set(True)
bpy.ops.export_scene.gltf(
    filepath=str(root / "client/public/models/pets/crow.glb"),
    export_format="GLB",
    export_image_format="WEBP",
    export_image_quality=94,
    export_vertex_color="ACTIVE",
    use_selection=True,
    export_animation_mode="ACTIONS",
    export_frame_range=False,
    export_optimize_animation_keep_anim_armature=False,
)
scene.world = bpy.data.worlds.new("Sky")
scene.world.color = (0.42, 0.45, 0.51)
scene.render.engine = "CYCLES"
scene.cycles.samples = 24
scene.render.film_transparent = True
scene.render.resolution_x = scene.render.resolution_y = 768
scene.view_settings.view_transform = "Standard"
for p, w in [((-0.5, -0.7, 1), 16), ((0.7, -0.4, 0.65), 11), ((0.1, 0.6, 0.9), 28)]:
    add_light(p, w, 0.66, (0, 0, 0.21))
cam = bpy.data.cameras.new("Portrait")
cam.type = "ORTHO"
cam.ortho_scale = 0.49
eye = bpy.data.objects.new("Portrait", cam)
scene.collection.objects.link(eye)
scene.camera = eye
eye.location = V((-0.82, -0.78, 0.5))
eye.rotation_euler = (
    (V((0, 0.03, 0.205)) - eye.location).to_track_quat("-Z", "Y").to_euler()
)
rig.animation_data.action = bpy.data.actions["idle"]
scene.frame_set(0)
save_icon(str(root / "client/public/items/objects/pet_crow.png"))
bpy.ops.wm.save_as_mainfile(filepath=str(root / "assets/pets/crow/crow.blend"))
