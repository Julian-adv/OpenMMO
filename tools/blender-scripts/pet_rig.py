"""Blender 5.2. Run from the project root after pet_mesh.py."""

import sys
from math import acos, atan2, cos, pi, sin
from pathlib import Path

import bpy
import numpy as np
from mathutils import Quaternion, Vector

sys.path.insert(0, str(Path(__file__).parent))
from icon_render import add_light, principled, save_icon

ROOT = Path.cwd()
species = sys.argv[sys.argv.index("--") + 1]
if species not in ("puppy", "kitten"):
    raise ValueError(species)
cat = species == "kitten"
OUT = ROOT / "assets/pets" / species
bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene
scene.unit_settings.system = "METRIC"
scene.render.fps = 30
bpy.context.preferences.filepaths.save_version = 0


def model(name, vertices, faces, mat):
    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata(vertices, [], faces)
    mesh.update()
    for poly in mesh.polygons:
        poly.use_smooth = True
    obj = bpy.data.objects.new(name, mesh)
    scene.collection.objects.link(obj)
    mesh.materials.append(mat)
    return obj


def pos(x, y, z, face=False):
    if cat:
        return Vector((x, -y, z)) * 0.0083
    return Vector((x * 0.0077, -y * 0.0082, (z * 0.83 + 10.4 if face else z) * 0.01))


d = np.load(OUT / "coat.npz")
v, f, uv, tags = [d[k] for k in ("vertices", "triangles", "uv", "tags")]
coat = principled("Silver tabby" if cat else "Chestnut and cream", (1, 1, 1, 1), 0.87)
node = coat.node_tree.nodes.new("ShaderNodeTexImage")
node.image = bpy.data.images.load(str(OUT / "coat.png"))
node.image.pack()
coat.node_tree.links.new(
    node.outputs[0], coat.node_tree.nodes["Principled BSDF"].inputs["Base Color"]
)
points = []
for (x, y, z), tag in zip(v, tags):
    if not cat and tag in [2, 3]:
        x = (
            x
            + np.sign(x)
            * (
                0.33 * sin(0.83 * z + 0.4 * y)
                + 0.46
                * sin(
                    1.55 * y
                    + 1.55 * sin(0.62 * z + 0.26 * y)
                    + 0.45 * sin(0.84 * z + 0.19 * x)
                    + 0.065 * (z - 44) ** 2
                )
            )
        ) * 0.87
        y += sin(0.51 * z) * 0.9
    if not cat and tag == 4:
        y += max(0, z - 49) ** 2 * 0.013
    p = pos(x, y, z, tag in [1, 2, 3])
    if tag == 0:
        p.z = max(0, p.z)
    points.append(p)
_, index, inverse = np.unique(v, axis=0, return_index=True, return_inverse=True)
ids = inverse.reshape(-1)[f]
animal = model("Tabby" if cat else "Spaniel", [points[i] for i in index], ids, coat)
tex = animal.data.uv_layers.new()
for loop in animal.data.loops:
    tex.data[loop.index].uv = uv[f.flat[loop.index]]

vertices, faces, colors, joints = [], [], [], []


def point(p, color, bone):
    vertices.append(p)
    colors.append(
        tuple((int(color[i : i + 2], 16) / 255) ** 2.2 for i in [0, 2, 4]) + (1,)
    )
    joints.append(bone)


def ell(c, r, color, bone="Head", n=9, m=5, tilt=0):
    start = len(vertices)
    if not cat and bone == "Head" and c[2] > 49:
        c = (c[0] * 0.93, c[1] - 0.43, c[2] + 0.07)
        r = (r[0] * 0.98, r[1] * 0.89, r[2] * 0.98)
    for j in range(m + 1):
        lat = (j / m - 0.5) * pi
        for i in range(n if 0 < j < m else 1):
            a = 2 * pi * i / n
            x, y, z = (
                cos(a) * cos(lat) * r[0],
                sin(a) * cos(lat) * r[1],
                sin(lat) * r[2],
            )
            p = pos(
                c[0] + x,
                c[1] + y * cos(tilt) - z * sin(tilt),
                c[2] + z * cos(tilt) + y * sin(tilt),
                bone == "Head",
            )
            point(p, color, bone)
    for i in range(n):
        k = (i + 1) % n
        faces.append((start, start + 1 + i, start + 1 + k))
        for j in range(m - 2):
            b = start + 1 + n * j
            faces.append((b + i, b + n + i, b + n + k, b + k))
        b = start + 1 + n * (m - 2)
        faces.append((b + k, b + i, b + n))


def kitten_eyes():
    for side in (-1, 1):
        start = len(vertices)
        point(pos(side * 4.94, 35.68, 49.75), "120f18", "Head")
        for ring, (rx, rz, depth, shade) in enumerate(
            [
                (1.25, 1.68, 2.22, "101018"),
                (1.35, 1.76, 2.18, "678c3b"),
                (2.09, 2.08, 1.64, "a6d85e"),
                (2.24, 2.23, 1.5, "304732"),
                (2.63, 2.49, 1.38, "20191f"),
                (2.96, 2.8, -0.55, "372931"),
            ]
        ):
            base = len(vertices)
            for i in range(16):
                t = 2 * pi * i / 16
                x = rx * cos(t)
                z = rz * sin(t) + 0.11 * x
                color = shade
                if ring == 2:
                    color = "548942" if z > 0.4 else "b3d56a" if z < -0.5 else shade
                point(
                    pos(
                        side * (4.94 + x),
                        33.75 + depth - 0.33 * max(0, depth - 1.18) - 0.37 * x,
                        49.75 + z,
                    ),
                    color,
                    "Head",
                )
                j = (i + 1) % 16
                poly = (
                    (start, base + i, base + j)
                    if not ring
                    else (base + i - 16, base + i, base + j, base + j - 16)
                )
                faces.append(poly if side == 1 else poly[::-1])
        ell(
            (side * 4.94 - 0.64, 35.62 + side * 0.23, 50.62),
            (0.47, 0.27, 0.5),
            "ffffff",
            n=8,
            m=4,
        )
        ell(
            (side * 4.94 + 0.87, 35.34 - side * 0.32, 49.07),
            (0.17, 0.15, 0.18),
            "fafae4",
            n=6,
            m=3,
        )
        ell((side * 0.85, 38.7, 46.1), (0.4, 0.35, 0.33), "9d5358", n=7, m=4)
    ell((0, 38.3, 46.25), (1.51, 0.93, 0.83), "ef9287", n=12)
    ell((0, 38.54, 45.77), (0.84, 0.57, 0.68), "d97d78", n=8, m=4)


if cat:
    kitten_eyes()
else:
    for s in (-1, 1):
        ell((s * 6.55, 36.24, 50.37), (2.43, 1.68, 2.45), "3b2018", n=14, m=8)
        ell((s * 6.47, 36.75, 50.4), (2.11, 1.49, 2.12), "241817", n=14, m=8)
        ell((s * 6.31, 37.32, 50.12), (1.74, 1.08, 1.8), "79411e")
        ell((s * 6.25, 37.72, 50.56), (1.45, 0.91, 1.56), "100c0d")
        ell((s * 6.25 - 0.56, 38.56, 51.31), (0.5, 0.28, 0.47), "ffffff", n=7, m=4)
        ell((s * 6.25 + 0.72, 38.49, 50.01), (0.18, 0.14, 0.19), "d3ac85", n=5, m=3)
    ell((0, 43.22, 46.81), (3.36, 2.05, 2.28), "30211c", n=16, m=8, tilt=0.22)
    ell((0, 43.9, 45.8), (1.98, 1.07, 1.68), "30211c")
    for s in (-1, 1):
        ell((s * 1.92, 44.67, 46.78), (0.93, 0.55, 0.75), "100c0a", n=8, m=4)
    ell((0, 37.9, 40.42), (6.34, 4.22, 2.08), "431e1d", n=14, tilt=-0.07)
    ell((0, 41.25, 39.35), (2.95, 3.0, 1.08), "da7a74", n=14, tilt=-0.34)
    ell((0, 41.55, 40.26), (0.10, 2.28, 0.16), "a44446", n=6, m=4, tilt=-0.34)

collar_start = len(vertices)
for j in range(4):
    for i in range(36):
        a = 2 * pi * i / 36
        radius = 1 if j < 2 else 0.95
        z = 37 - 4.3 * cos(a) + (-1.16 if j in (0, 3) else 1.16)
        point(
            pos(11.25 * radius * sin(a), 16.6 + 11.94 * radius * cos(a), z),
            "175054" if j < 2 else "603719",
            "Chest",
        )
for i in range(36):
    for j in range(4):
        a = j * 36
        b = (j + 1) % 4 * 36
        k = (i + 1) % 36
        faces.append(tuple(collar_start + x for x in [a + i, a + k, b + k, b + i]))
for i in range(10):
    a = 2 * pi * (i + 0.5) / 10
    ell(
        (11.36 * sin(a), 16.6 + 12.04 * cos(a), 37 - 4.3 * cos(a)),
        (0.69, 0.63, 0.52),
        "e7ae5a",
        "Chest",
        7,
        4,
    )
ell((0, 28.84, 31.5), (0.54, 0.52, 1.57), "e3ad5b", "Chest", 7, 4)
ell((0, 28.93, 28.94), (2.76, 0.57, 2.2), "edb55b", "Chest", 18, 5)
ell((0, 29.4, 28.94), (2.41, 0.27, 1.91), "995b26", "Chest", 14, 4)
for i in range(8):
    a = pi * i / 4
    r = 1.95 if i % 2 == 0 else 0.53
    point(pos(r * sin(a) * 1.24, 29.72, 28.94 + r * cos(a)), "ffdb8a", "Chest")
point(pos(0, 30.38, 28.94), "ffc25c", "Chest")
for i in range(8):
    faces.append(
        (len(vertices) - 1, len(vertices) - 9 + (i + 1) % 8, len(vertices) - 9 + i)
    )


if cat:
    for p in vertices[collar_start:]:
        p.x *= 0.89
        p.y = p.y * 0.88 - 0.025 + 0.44 * max(0, 0.267 - p.z)


def lock(path, widths, bone, palette, axis=(1, 0, 0)):
    coords = [pos(*p, face=bone.startswith(("Head", "Ear"))) for p in path]
    for j, center in enumerate(coords):
        t = (coords[min(j + 1, len(path) - 1)] - coords[max(0, j - 1)]).normalized()
        b = t.cross(Vector(axis)).normalized()
        a = b.cross(t).normalized()
        base = len(vertices)
        for i in range(6):
            ang = i * pi / 3
            point(
                center + (a * cos(ang) + b * 0.62 * sin(ang)) * widths[j] * 0.008,
                palette[j],
                bone,
            )
        if j:
            for i in range(6):
                k = (i + 1) % 6
                faces.append((base - 6 + i, base - 6 + k, base + k, base + i))


if cat:
    snow = ["ddcabc", "fff9eb", "fff9eb"]
    for side in (-1, 1):
        for i in range(3):
            lock(
                [
                    (3 * side, 38, 44.2 - i * 0.44),
                    (8 * side, 37.6, 44.9 - i * 1.15),
                    (15 * side, 34, 45.4 - i * 2.1),
                ],
                [0.106, 0.075, 0.012],
                "Head",
                snow,
                (0, 0, 1),
            )
            lock(
                [
                    (9.4 * side, 28, 44 + i * 1.75),
                    (11.6 * side, 28, 44 + i * 1.75),
                    ((13.35 - i * 0.28) * side, 27, 43.6 + i * 1.97),
                ],
                [1.14, 0.92, 0.04],
                "Head",
                ["aeabb0", "bab5b4", "eee4db"]
                if i != 1
                else ["6a6674", "716e7b", "a7a0a1"],
                (0, 0, 1),
            )
        lock(
            [
                (0, 38.38, 43.94),
                (1.45 * side, 38.42, 42.86),
                (3.48 * side, 38.32, 43.05),
            ],
            [0.1, 0.127, 0.025],
            "Head",
            ["6f443d"] * 3,
            (0, 1, 0),
        )
        lock(
            [(side * 8, 24, 56), (side * 9, 26, 57.5), (side * 10.4, 27.2, 60.2)],
            [1.1, 0.7, 0.01],
            "EarL" if side == 1 else "EarR",
            snow,
        )
        lock(
            [(side * 3.7, 23, 31), (side * 4, 25, 27), (side * 2.7, 24, 22)],
            [1.25, 1.8, 0.03],
            "Chest",
            snow,
        )
    lock(
        [(0, 38.5, 45.6), (0, 38.48, 43.85)],
        [0.128, 0.09],
        "Head",
        ["914b4b", "754242"],
    )
else:
    cream = ["ebceb0", "fff2db", "fff5e7", "fae4c5"]
    honey = ["a45a2e", "c77a3f", "da904f", "efb376"]
    for s in [-1, 1]:
        ear = "EarL" if s == 1 else "EarR"
        lock(
            [
                (s * 10, 26, 54),
                (s * 12.4, 29.5, 52),
                (s * 13.5, 30, 48),
                (s * 13.3, 29, 44),
                (s * 12.8, 29.4, 40),
                (s * 13, 32, 38),
            ],
            [1.6, 1.85, 1.85, 1.9, 1.35, 0.03],
            ear,
            ["914722", "b96435", "914521", "77391d", "854324", "ad5c2e"],
        )
        lock(
            [
                (s * 4, 28, 59),
                (s * 7, 26, 60.1),
                (s * 10, 24, 58.9),
                (s * 11.6, 24, 58.2),
            ],
            [1.3, 1.35, 0.85, 0.04],
            "Head",
            honey,
            (0, 1, 0),
        )
        lock(
            [
                (s * 4.4, 24, 30),
                (s * 4.5, 25.35, 27.5),
                (s * 4, 24.8, 24),
                (s * 2.7, 23.6, 21),
            ],
            [1.5, 2.1, 1.7, 0.03],
            "Chest",
            cream,
        )
        lock(
            [
                (s * 1.5, -41, 48),
                (s * 2, -42.6, 53),
                (s * 2, -40, 56.6),
                (s * 1, -33, 58.6),
            ],
            [1.5, 2.2, 2.3, 0.04],
            "Tip",
            cream,
        )
    lock(
        [(0, 26, 60), (-0.5, 26, 62), (-2, 25, 64.3), (-4, 25, 64.7)],
        [1.4, 1.6, 1.05, 0.06],
        "Head",
        cream,
        (0, 1, 0),
    )
    lock(
        [(0, 24, 60), (1, 24.4, 62.4), (2.2, 25, 63.4), (4.4, 25, 63.2)],
        [2, 1.42, 1, 0.04],
        "Head",
        honey,
        (0, 1, 0),
    )
    lock(
        [(0, 24, 60.7), (1, 22, 62.1), (1, 19, 63), (0.8, 17, 62)],
        [1.3, 1.63, 0.86, 0.04],
        "Head",
        honey,
    )
    lock(
        [(0, 24, 28), (0.4, 25.6, 25), (0.4, 25.5, 22), (-1, 24, 19)],
        [1.5, 2.5, 1.7, 0.04],
        "Chest",
        cream,
    )
detail = principled(
    "Jade eyes and brass" if cat else "Amber eyes and brass", (1, 1, 1, 1), 0.63, 0.05
)
color = detail.node_tree.nodes.new("ShaderNodeVertexColor")
color.layer_name = "Tint"
detail.node_tree.links.new(
    color.outputs[0], detail.node_tree.nodes["Principled BSDF"].inputs["Base Color"]
)
trim = model("Features", vertices, faces, detail)
tint = trim.data.color_attributes.new("Tint", "FLOAT_COLOR", "POINT")
for i, c in enumerate(colors):
    tint.data[i].color = c


def studio():
    scene.world = bpy.data.worlds.new("Sky")
    scene.world.use_nodes = True
    scene.world.node_tree.nodes["Background"].inputs[0].default_value = (
        0.30,
        0.31,
        0.36,
        1,
    )
    add_light((-0.77, -1.4, 1.55), 31, 1.1, (0, 0, 0.35))
    add_light((1.25, -0.5, 0.92), 14, 1, (0, 0, 0.35))
    add_light((0.34, 1.28, 1.56), 52, 1, (0, 0, 0.35))
    scene.view_settings.view_transform = "Standard"
    scene.render.engine = "CYCLES"
    scene.cycles.samples = 48
    scene.cycles.use_denoising = True
    scene.render.image_settings.file_format = "PNG"
    scene.render.film_transparent = True
    cam = bpy.data.cameras.new("Portrait")
    cam.type = "ORTHO"
    eye = bpy.data.objects.new("Portrait", cam)
    scene.collection.objects.link(eye)
    scene.camera = eye
    cam.ortho_scale = 0.707 if cat else 0.775
    direction = Vector((sin(0.71), -cos(0.71), 0.32))
    eye.location = direction * 2 + Vector((0, 0, 0.28 if cat else 0.315))
    eye.rotation_euler = (-direction).to_track_quat("-Z", "Y").to_euler()
    scene.render.resolution_x = scene.render.resolution_y = 768


rig = bpy.data.objects.new(species.title(), bpy.data.armatures.new(species.title()))
scene.collection.objects.link(rig)
bpy.context.view_layer.objects.active = rig
rig.select_set(True)
bpy.ops.object.mode_set(mode="EDIT")


def bone(name, head, parent=None):
    b = rig.data.edit_bones.new(name)
    b.head = head
    b.tail = b.head + Vector((0, 0.04, 0))
    if parent:
        b.parent = rig.data.edit_bones[parent]


bone("Hips", pos(0, -16, 30))
bone("Chest", pos(0, -16, 30), "Hips")
head_pivot = pos(0, 19, 39)
head_scale = 0.85 if cat else 0.90
bone("Head", head_pivot, "Chest")
bone("Tail", pos(0, -23, 33), "Hips")
bone("Tip", pos(0, -35, 46) if cat else pos(0, -36, 40), "Tail")
if cat:
    bone("Curl", pos(0, -34, 57), "Tip")
chains = {}
for s, side in [(1, "L"), (-1, "R")]:
    ear_pivot = head_pivot.lerp(pos(s * 11, 25, 54, True), head_scale)
    bone("Ear" + side, ear_pivot, "Head")
    for front in [True, False]:
        key = ("Fore" if front else "Rear") + side
        coords = (
            [(15, 31), (11, 18), (14.4, 5.5)]
            if front
            else [(-17, 30), (-11, 20), (-21, 10.4)]
        )
        base, mid, end = [pos(7 * s, y, z) for y, z in coords]
        parent = "Chest" if front else "Hips"
        bone(key, base, parent)
        bone(key + "Lower", mid, key)
        bone(key + "Foot", end, key + "Lower")
        chains[key] = (base, mid, end, front, s)
bpy.ops.object.mode_set(mode="OBJECT")


def bind(obj, weights):
    for b in rig.data.bones:
        obj.vertex_groups.new(name=b.name)
    for i, groups in enumerate(weights):
        influence = sum(groups.get(name, 0) for name in ("Head", "EarL", "EarR"))
        if influence:
            vertex = obj.data.vertices[i]
            vertex.co = vertex.co.lerp(head_pivot, float(influence * (1 - head_scale)))
        for joint, w in groups.items():
            if w > 0:
                obj.vertex_groups[joint].add([i], float(w), "REPLACE")
    obj.parent = rig
    obj.modifiers.new("Skin", "ARMATURE").object = rig


def ramp(x, lo, hi):
    a = min(1, max(0, (x - lo) / (hi - lo)))
    return a * a * (3 - 2 * a)


def weights(x, y, z, tag):
    if tag == 1:
        return {"Head": 1}
    if tag in [2, 3]:
        w = ramp(z, 53, 59) if cat else ramp(z, 55, 47)
        return {"Head": 1 - w, ("EarL" if tag == 2 else "EarR"): w}
    if tag == 4:
        w = ramp(-y, 22, 29)
        if cat:
            w = max(w, ramp(z, 40, 46))
            t = ramp(z, 40, 51)
            curl = ramp(z, 52, 62)
            return {
                "Hips": 1 - w,
                "Tail": w * (1 - t),
                "Tip": w * t * (1 - curl),
                "Curl": curl,
            }
        t = ramp(z, 36, 46)
        return {"Hips": 1 - w, "Tail": w * (1 - t), "Tip": w * t}
    if z > 34 and y > 10:
        w = ramp(z, 37, 45) * ramp(y, 10, 18)
        return {"Chest": 1 - w, "Head": w}
    front = y > 0
    key = ("Fore" if front else "Rear") + ("L" if x > 0 else "R")
    torso = ramp(y, -13, 9)
    leg = ramp(z, 34, 18) * ramp(abs(x), 1, 6) * ramp(abs(y), 3, 9)
    if z < 19:
        leg = max(leg, ramp(z, 19, 15))
    low = ramp(z, 24, 14) if front else ramp(z, 24, 16)
    paw = ramp(z, 7, 4) if front else ramp(z, 14, 7)
    return {
        "Chest": torso * (1 - leg),
        "Hips": (1 - torso) * (1 - leg),
        key: leg * (1 - low),
        key + "Lower": leg * low * (1 - paw),
        key + "Foot": leg * low * paw,
    }


def skin():
    names = [b.name for b in rig.data.bones]
    matrix = np.zeros((len(index), len(names)))
    for i, (p, t) in enumerate(zip(v[index], tags[index])):
        for name, w in weights(*p, t).items():
            matrix[i, names.index(name)] = w
    src, dst = ids.flatten(), np.roll(ids, 1, axis=1).flatten()
    degree = np.maximum(1, np.bincount(src, minlength=len(matrix)))[:, None]
    for _ in range(3):
        total = np.zeros_like(matrix)
        np.add.at(total, src, matrix[dst])
        matrix = 0.55 * matrix + 0.45 * total / degree
    for row in matrix:
        used = np.argsort(row)[-4:]
        total = row[used].sum()
        yield {names[k]: row[k] / total for k in used}


bind(animal, skin())
bind(trim, [{joint: 1} for joint in joints])
rig.animation_data_create()
X, Y, Z = (1, 0, 0), (0, 1, 0), (0, 0, 1)


def rotate(name, x=0, y=0, z=0):
    pb = rig.pose.bones[name]
    pb.rotation_quaternion = Quaternion(Z, z) @ Quaternion(Y, y) @ Quaternion(X, x)
    pb.keyframe_insert(data_path="rotation_quaternion")


def angle(v):
    return atan2(v.y, -v.z)


def animate(clip, length):
    action = bpy.data.actions.new(clip)
    rig.animation_data.action = action
    action.use_fake_user = True
    run = clip == "run"
    walk = clip == "walk"
    moving = run or walk
    for frame in range(length + 1):
        scene.frame_set(frame)
        t = frame / length
        a = 2 * pi * t
        dip = sin(pi * t) ** 2 if clip == "fetch" else 0
        dy = 0.005 * (1 - cos(a)) if run else 0
        lift = (0.019 if run else 0.009) * (1 - cos(2 * a)) * 0.5 if moving else 0
        shift = Vector((0, dy, lift - 0.009 * dip))
        root = rig.pose.bones["Hips"]
        root.location = shift
        root.keyframe_insert(data_path="location")
        pitch = (0.452 if cat else 0.60) * dip + (
            0.045 * sin(a) if run else 0.015 * sin(2 * a)
        )
        rotate("Chest", pitch)
        head_pitch = (0.694 if cat else 0.63) * dip + (
            0.042 * sin(2 * a - 0.5) if moving else -0.03 + 0.07 * sin(a)
        )
        rotate(
            "Head",
            head_pitch,
            (0.18 if cat else 0.10) * sin(a) if not moving else 0,
            0.22 * sin(a) if clip == "idle" else 0,
        )
        if cat:
            sway = a if not moving else 2 * a
            rotate(
                "Tail",
                (-0.73 if run else -0.15 if walk else 0.04)
                + 0.096 * cos(sway)
                - 0.19 * dip,
                0.19 * sin(a),
                0.12 * sin(a),
            )
            rotate("Tip", -0.16 * cos(sway - 0.65), 0.23 * sin(a - 0.65))
            rotate("Curl", 0.21 * sin(sway - 1.4), 0.23 * sin(a - 1.2), 0.3 * cos(a))
            for side, sign in [("L", 1), ("R", -1)]:
                flick = (
                    max(0, cos(a - 0.9 * sign)) ** 26
                    if not moving
                    else 0.1 * sin(2 * a)
                )
                rotate(
                    "Ear" + side,
                    -0.38 if run else -0.06 * dip,
                    sign * (0.04 + 0.22 * flick),
                    -sign * 0.32 * flick,
                )
        else:
            wag = a * (4 if clip == "idle" else 1)
            rotate("Tail", 0.09 * cos(wag), 0.31 * sin(wag), 0.34 * sin(wag))
            rotate("Tip", 0.10 * sin(wag), 0.26 * sin(wag - 0.7))
            for side, s in [("L", 1), ("R", -1)]:
                rotate(
                    "Ear" + side,
                    0.10 * sin(2 * a) if moving else -0.15 * dip,
                    s * (0.17 if run else 0.065) * (0.5 + 0.5 * sin(2 * a - 0.8)),
                )
        for key, (base, mid, end, front, s) in chains.items():
            center = pos(0, -16, 30)
            rot = pitch if front else 0
            origin = center + shift + Quaternion(X, rot) @ (base - center)
            target = end.copy()
            if moving:
                phase = (
                    t
                    + (0.5 if s == 1 else 0)
                    + (0 if front else (0.5 if run else 0.74 if cat else 0.66))
                )
                phase %= 1
                contact = 0.39 if run else 0.63
                stride = 0.255 if run else 0.165
                if phase < contact:
                    target.y += stride * (phase / contact - 0.5)
                else:
                    swing = (phase - contact) / (1 - contact)
                    target.y += stride * 0.5 * cos(pi * swing)
                    target.z += (0.073 if run else 0.057 if cat else 0.044) * sin(
                        pi * swing
                    ) ** 2
            elif front:
                target.y -= (0.117 if cat else 0.074) * dip
            diff = target - origin
            length1, length2 = (mid - base).length, (end - mid).length
            dist = min(diff.length, length1 + length2 - 0.0001)
            sign = 1 if front else -1
            spread = acos((length1**2 + dist**2 - length2**2) / (2 * length1 * dist))
            bend = acos((dist**2 - length1**2 - length2**2) / (2 * length1 * length2))
            upper = angle(diff) + sign * spread - angle(mid - base)
            lower = angle(diff) + sign * (spread - bend) - angle(end - mid)
            rotate(key, upper - rot)
            rotate(key + "Lower", lower - upper)
            rotate(key + "Foot", -lower)
    rig.animation_data.action = None


for clip, length in [("idle", 96), ("walk", 24), ("run", 14), ("fetch", 18)]:
    animate(clip, length)
for p in rig.pose.bones:
    p.matrix_basis.identity()
    p.location = (0, 0, 0)
    p.rotation_quaternion = (1, 0, 0, 0)
scene.frame_start = 0
scene.frame_end = 96
scene.frame_set(0)
for obj in [animal, trim, rig]:
    obj.select_set(True)
(ROOT / "client/public/models/pets").mkdir(parents=True, exist_ok=True)
bpy.ops.export_scene.gltf(
    filepath=str(ROOT / f"client/public/models/pets/{species}.glb"),
    export_format="GLB",
    use_selection=True,
    export_animations=True,
    export_optimize_animation_keep_anim_armature=False,
    export_animation_mode="ACTIONS",
    export_frame_range=False,
    export_image_format="WEBP",
    export_image_quality=93,
    export_materials="EXPORT",
)
studio()
rig.animation_data.action = bpy.data.actions["idle"]
scene.frame_set(24)
save_icon(str(ROOT / f"client/public/items/objects/pet_{species}.png"))
bpy.ops.wm.save_as_mainfile(filepath=str(OUT / f"{species}.blend"))
