import argparse
import math
import sys
from pathlib import Path

import bmesh
import bpy
from mathutils import Matrix, Vector

DOOR_HALF_W = 1.02
DOOR_SHOULDER = 1.90
DOOR_HEIGHT = 2.86
DOOR_CAP_ANGLES_DEG = (30.0, 60.0)


def parse_args():
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    p = argparse.ArgumentParser()
    p.add_argument("--in", dest="inp", required=True)
    p.add_argument("--out", required=True)
    p.add_argument("--yaw", type=float, default=0.0, help="glTF Y rotation in degrees")
    p.add_argument("--width", type=float, required=True, help="target outer X width (m)")
    p.add_argument("--depth", type=float, required=True, help="target outer length along shaft (m)")
    p.add_argument("--height", type=float, required=True, help="target total ridge height (m)")
    p.add_argument("--front-z", type=float, default=1.68, help="glTF +Z front outer plane (m); doorway hinges sit at +1.50")
    p.add_argument("--sink", type=float, default=0.15, help="sink bottom below y=0 (m)")
    p.add_argument("--back-cavity", type=float, default=1.52, help="Blender +Y back end of carved stair pit (m)")
    p.add_argument("--no-smooth-roof", action="store_true", help="skip gable roof slope planar smoothing")
    return p.parse_args(argv)


def smooth_gable_roof(bm, min_y, max_y, half_w, min_z, height):
    y_lo = min_y + 0.34
    y_hi = max_y - 0.34
    x_lo = 0.16
    x_hi = half_w * 0.86
    z_floor = min_z + height * 0.56
    normal_overrides = {}

    for sign in (-1.0, 1.0):
        pts = []
        for f in bm.faces:
            if f.material_index != 0:
                continue
            c = f.calc_center_median()
            n = f.normal
            if (
                c.z > z_floor + 0.15
                and (x_lo + 0.12) < sign * c.x < (x_hi - 0.12)
                and (y_lo + 0.20) < c.y < (y_hi - 0.20)
                and n.z > 0.35
                and sign * n.x > 0.25
            ):
                pts.append((sign * c.x, c.z))
        if len(pts) < 10:
            continue

        mx = sum(p[0] for p in pts) / len(pts)
        mz = sum(p[1] for p in pts) / len(pts)
        num = sum((p[0] - mx) * (p[1] - mz) for p in pts)
        den = sum((p[0] - mx) ** 2 for p in pts)
        if den < 1e-6:
            continue
        slope = num / den
        intercept = mz - slope * mx
        avg_n = Vector((-sign * slope, 0.0, 1.0)).normalized()
        avg_p = Vector((sign * mx, 0.0, mz))

        roof_verts = {}
        for v in bm.verts:
            sx = sign * v.co.x
            if not (x_lo < sx < x_hi and y_lo < v.co.y < y_hi and v.co.z > z_floor):
                continue
            z_pred = intercept + slope * sx
            if abs(v.co.z - z_pred) > 0.25:
                continue
            if not any(f.material_index == 0 for f in v.link_faces):
                continue
            wy = min(1.0, (v.co.y - y_lo) / 0.12, (y_hi - v.co.y) / 0.12)
            wx = min(1.0, (sx - x_lo) / 0.10, (x_hi - sx) / 0.10)
            w = max(0.0, min(1.0, wy * wx))
            if w > 0.0:
                roof_verts[v] = w

        # Gentle 3D smoothing (avoids flipping overhanging shingle micro-triangles)
        for v, w in roof_verts.items():
            dist = (v.co - avg_p).dot(avg_n)
            v.co -= avg_n * (dist * 0.72 * w)

        for _ in range(4):
            deltas = {}
            for v, w in roof_verts.items():
                nbrs = [e.other_vert(v).co for e in v.link_edges if e.other_vert(v) in roof_verts]
                if nbrs:
                    avg_nb = sum(nbrs, Vector((0, 0, 0))) / len(nbrs)
                    deltas[v] = (avg_nb - v.co) * (0.25 * w)
            for v, dv in deltas.items():
                v.co += dv

        bm.verts.index_update()
        for v, w in roof_verts.items():
            normal_overrides[v.index] = (avg_n, w)
        print(f"SMOOTH_ROOF sign={sign:+.0f}: fit={len(pts)} faces, smoothed={len(roof_verts)} verts, slope={slope:.3f}")

    return normal_overrides


def arch_profile_xz():
    cap_h = DOOR_HEIGHT - DOOR_SHOULDER
    pts = [(-DOOR_HALF_W, -1.0), (-DOOR_HALF_W, DOOR_SHOULDER)]
    for deg in DOOR_CAP_ANGLES_DEG:
        t = math.radians(deg)
        pts.append((-DOOR_HALF_W * math.cos(t), DOOR_SHOULDER + cap_h * math.sin(t)))
    pts.append((0.0, DOOR_HEIGHT))
    for deg in reversed(DOOR_CAP_ANGLES_DEG):
        t = math.radians(deg)
        pts.append((DOOR_HALF_W * math.cos(t), DOOR_SHOULDER + cap_h * math.sin(t)))
    pts.append((DOOR_HALF_W, DOOR_SHOULDER))
    pts.append((DOOR_HALF_W, -1.0))
    return pts


def make_cutter(back_y):
    pts = arch_profile_xz()
    y0 = -3.0
    y1 = back_y
    n = len(pts)
    verts = [(x, y0, z) for x, z in pts] + [(x, y1, z) for x, z in pts]
    faces = [list(range(n)), list(range(2 * n - 1, n - 1, -1))]
    for i in range(n):
        j = (i + 1) % n
        faces.append([i, j, j + n, i + n])
    mesh = bpy.data.meshes.new("DoorCutter")
    mesh.from_pydata(verts, [], faces)
    bm = bmesh.new()
    bm.from_mesh(mesh)
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    bm.to_mesh(mesh)
    bm.free()
    obj = bpy.data.objects.new("DoorCutter", mesh)
    bpy.context.scene.collection.objects.link(obj)
    return obj


def main():
    args = parse_args()
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.gltf(filepath=args.inp)

    meshes = [o for o in bpy.context.scene.objects if o.type == "MESH"]
    if not meshes:
        raise SystemExit("No meshes found in input GLB")

    bpy.ops.object.select_all(action="DESELECT")
    for o in meshes:
        o.select_set(True)
    bpy.context.view_layer.objects.active = meshes[0]
    if len(meshes) > 1:
        bpy.ops.object.join()
    shell = bpy.context.object
    shell.name = "entrance_shell"
    bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)
    if args.yaw != 0.0:
        shell.data.transform(Matrix.Rotation(math.radians(args.yaw), 4, "Z"))
        shell.data.update()

    # Measure raw bounds in Blender coords (X=width, Y=-glTF_Z, Z=height)
    xs = [v.co.x for v in shell.data.vertices]
    ys = [v.co.y for v in shell.data.vertices]
    zs = [v.co.z for v in shell.data.vertices]
    min_x, max_x = min(xs), max(xs)
    min_y, max_y = min(ys), max(ys)
    min_z, max_z = min(zs), max(zs)

    sx = args.width / (max_x - min_x)
    sy = args.depth / (max_y - min_y)
    sz = args.height / (max_z - min_z)
    cx = (min_x + max_x) * 0.5
    for v in shell.data.vertices:
        v.co.x = (v.co.x - cx) * sx
        v.co.y = (v.co.y - min_y) * sy - args.front_z
        v.co.z = (v.co.z - min_z) * sz - args.sink
    shell.data.update()

    inner_mat = bpy.data.materials.new("entrance_interior_dark")
    inner_mat.use_nodes = True
    bsdf = inner_mat.node_tree.nodes["Principled BSDF"]
    bsdf.inputs["Base Color"].default_value = (0.04, 0.04, 0.045, 1.0)
    bsdf.inputs["Roughness"].default_value = 0.95
    shell.data.materials.append(inner_mat)

    cutter = make_cutter(args.back_cavity)
    cutter.data.materials.append(inner_mat)

    mod = shell.modifiers.new(name="CarveShaft", type="BOOLEAN")
    mod.operation = "DIFFERENCE"
    mod.solver = "EXACT"
    mod.object = cutter
    bpy.ops.object.select_all(action="DESELECT")
    shell.select_set(True)
    bpy.context.view_layer.objects.active = shell
    bpy.ops.object.modifier_apply(modifier=mod.name)
    bpy.data.objects.remove(cutter, do_unlink=True)

    bm = bmesh.new()
    bm.from_mesh(shell.data)
    bmesh.ops.triangulate(bm, faces=bm.faces)
    bm.normal_update()
    normal_overrides = {}
    if not args.no_smooth_roof:
        normal_overrides = smooth_gable_roof(
            bm,
            min_y=-args.front_z,
            max_y=args.depth - args.front_z,
            half_w=args.width * 0.5,
            min_z=-args.sink,
            height=args.height,
        )
    for f in bm.faces:
        f.smooth = (f.material_index == 0)
    bm.normal_update()
    tris = len(bm.faces)
    bm.to_mesh(shell.data)
    bm.free()

    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.customdata_custom_splitnormals_clear()
    bpy.ops.object.mode_set(mode="OBJECT")

    if normal_overrides:
        shell.data.update()
        loop_normals = []
        for poly in shell.data.polygons:
            for li in poly.loop_indices:
                vi = shell.data.loops[li].vertex_index
                base_n = shell.data.vertices[vi].normal if poly.use_smooth else poly.normal
                ov = normal_overrides.get(vi)
                if ov and poly.material_index == 0:
                    target_n, w = ov
                    n = (base_n * (1.0 - w) + target_n * w).normalized()
                    loop_normals.append(tuple(n))
                else:
                    loop_normals.append(tuple(base_n))
        shell.data.normals_split_custom_set(loop_normals)

    Path(args.out).parent.mkdir(parents=True, exist_ok=True)
    bpy.ops.export_scene.gltf(
        filepath=args.out,
        export_format="GLB",
        use_selection=True,
        export_image_format="WEBP",
        export_image_quality=88,
        export_yup=True,
        export_apply=True,
        export_tangents=False,
    )
    print(f"CARVED {Path(args.out).name}: {tris} tris, size=({args.width:.2f}, {args.height:.2f}, {args.depth:.2f})")


if __name__ == "__main__":
    main()
