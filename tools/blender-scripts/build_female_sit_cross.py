"""Author the modular_female seated leg-cross animations (enter, idle, exit)."""

import math
from pathlib import Path
import sys
import tempfile

import bpy
from mathutils import Matrix, Quaternion, Vector

ROOT = Path(__file__).resolve().parents[2]
BASE_GLB = ROOT / "assets/modular_human_female_01/rig_v1/female-base.glb"
OUT_DIR = ROOT / "assets/animations/female_sit_cross"
BLEND_PATH = OUT_DIR / "female_sit_cross.blend"
RAW_GLB = Path(tempfile.gettempdir()) / "female_sit_cross_raw.glb"

FPS = 30
ENTER_FRAMES = 45   # 1.50s
IDLE_FRAMES = 180   # 6.00s seamless loop
EXIT_FRAMES = 45    # 1.50s


def smoothstep(t):
    t = max(0.0, min(1.0, t))
    return t * t * (3.0 - 2.0 * t)


def smootherstep(t):
    t = max(0.0, min(1.0, t))
    return t * t * t * (t * (t * 6.0 - 15.0) + 10.0)


def world_head(arm, pb):
    return arm.matrix_world @ pb.head


def set_world_rotation(arm, pb, world_quat):
    parent_mat = arm.matrix_world @ pb.parent.matrix if pb.parent else arm.matrix_world
    parent_rot = parent_mat.to_quaternion()
    rest_local = (pb.parent.bone.matrix_local.inverted() @ pb.bone.matrix_local) if pb.parent else pb.bone.matrix_local
    rest_rot = rest_local.to_quaternion()
    local_rot = parent_rot.inverted() @ world_quat
    pb.rotation_quaternion = (rest_rot.inverted() @ local_rot).normalized()
    bpy.context.view_layer.update()


def aim_bone_world(arm, pb, child_pb, target_world):
    origin = world_head(arm, pb)
    cur_dir = (world_head(arm, child_pb) - origin).normalized()
    tgt_dir = (target_world - origin).normalized()
    delta = cur_dir.rotation_difference(tgt_dir)
    cur_world = (arm.matrix_world @ pb.matrix).to_quaternion()
    set_world_rotation(arm, pb, (delta @ cur_world).normalized())


def solve_limb_world(arm, upper_name, lower_name, end_name, target_world, pole_world, end_world_quat=None):
    upper = arm.pose.bones[upper_name]
    lower = arm.pose.bones[lower_name]
    end = arm.pose.bones[end_name]

    origin = world_head(arm, upper)
    joint = world_head(arm, lower)
    end_pos = world_head(arm, end)
    a = (joint - origin).length
    b = (end_pos - joint).length

    vec = target_world - origin
    dist = vec.length
    min_d = abs(a - b) + 1e-4
    max_d = a + b - 1e-4
    if dist < min_d:
        dist = min_d
    elif dist > max_d:
        dist = max_d
    direction = vec.normalized()

    along = (a * a - b * b + dist * dist) / (2.0 * dist)
    perp = max(0.0, a * a - along * along) ** 0.5

    bend = pole_world - origin
    bend = bend - direction * bend.dot(direction)
    if bend.length < 1e-6:
        bend = Vector((0.0, -1.0, 0.0))
        bend = bend - direction * bend.dot(direction)
    bend.normalize()

    elbow = origin + direction * along + bend * perp
    clamped_target = origin + direction * dist

    aim_bone_world(arm, upper, lower, elbow)
    aim_bone_world(arm, lower, end, clamped_target)
    if end_world_quat is not None:
        set_world_rotation(arm, end, end_world_quat)


def apply_world_delta(arm, bone_name, axis, angle_rad):
    pb = arm.pose.bones[bone_name]
    cur_world = (arm.matrix_world @ pb.matrix).to_quaternion()
    delta = Quaternion(axis, angle_rad)
    set_world_rotation(arm, pb, (delta @ cur_world).normalized())


def capture_pose(arm):
    pose = {}
    for pb in arm.pose.bones:
        pose[pb.name] = {
            "loc": pb.location.copy(),
            "quat": pb.rotation_quaternion.copy(),
            "scale": pb.scale.copy(),
            "world_quat": (arm.matrix_world @ pb.matrix).to_quaternion(),
            "world_head": world_head(arm, pb).copy(),
        }
    return pose


def restore_pose(arm, pose):
    for name, data in pose.items():
        pb = arm.pose.bones[name]
        pb.rotation_mode = "QUATERNION"
        pb.location = data["loc"].copy()
        pb.rotation_quaternion = data["quat"].copy()
        pb.scale = data["scale"].copy()
    bpy.context.view_layer.update()


def set_hips_world_position(arm, target_world):
    hips = arm.pose.bones["Hips"]
    cur = world_head(arm, hips)
    delta_world = target_world - cur
    local_delta = (arm.matrix_world.to_3x3() @ hips.bone.matrix_local.to_3x3()).inverted() @ delta_world
    hips.location = hips.location + local_delta
    bpy.context.view_layer.update()


def eval_crossed_pose(arm, base_pose, cross_t, lift_arc=0.0, hand_lift=0.0, idle_phase=None):
    """Pose the rig between sit_idle (cross_t=0) and crossed-leg (cross_t=1).

    lift_arc in [0, 1] raises the right knee/foot during transition to clear the left knee.
    idle_phase in [0, 1) adds seamless periodic breathing, gaze, and dangling foot sway.
    """
    restore_pose(arm, base_pose)

    s = smootherstep(cross_t)

    breath = 0.0
    gaze_yaw = 0.0
    gaze_tilt = 0.0
    foot_swing = 0.0
    foot_bob = 0.0
    if idle_phase is not None:
        w = 2.0 * math.pi * idle_phase
        breath = math.sin(2.0 * w)
        gaze_yaw = math.sin(w)
        gaze_tilt = math.sin(w - 0.6)
        foot_swing = math.sin(w + 0.4) + 0.30 * math.sin(2.0 * w + 0.2)
        foot_bob = math.sin(w - 0.3)

    # Subtle hip weight shift onto left buttock + forward-upright pelvis (-X in Z-up/-Y-forward)
    # so lifting skirts drape smoothly over the crossed thigh instead of flaring upward.
    hips_base = base_pose["Hips"]["world_head"]
    hips_target = hips_base + Vector((0.012 * s, 0.008 * s, 0.0))
    set_hips_world_position(arm, hips_target)
    apply_world_delta(arm, "Hips", Vector((1.0, 0.0, 0.0)), math.radians(-8.5 * s))
    apply_world_delta(arm, "Hips", Vector((0.0, 1.0, 0.0)), math.radians(-2.0 * s))
    apply_world_delta(arm, "Hips", Vector((0.0, 0.0, 1.0)), math.radians(4.5 * s))

    # Counter-balance pelvic tilt so upper torso stays comfortably poised + breathing.
    spine_lean = math.radians(3.2 * lift_arc + 6.5 * s)
    apply_world_delta(arm, "Spine", Vector((1.0, 0.0, 0.0)), spine_lean)
    apply_world_delta(arm, "Spine", Vector((0.0, 1.0, 0.0)), math.radians(1.4 * s))
    apply_world_delta(arm, "Spine1", Vector((1.0, 0.0, 0.0)), math.radians(0.7 * breath))
    apply_world_delta(arm, "Spine2", Vector((1.0, 0.0, 0.0)), math.radians(0.8 * breath))
    apply_world_delta(arm, "Spine2", Vector((0.0, 0.0, 1.0)), math.radians(-2.5 * s + 0.8 * gaze_yaw))

    # Poised head/neck posture + slow idle glance.
    apply_world_delta(arm, "Neck", Vector((0.0, 0.0, 1.0)), math.radians(-2.0 * s + 1.8 * gaze_yaw))
    apply_world_delta(arm, "Neck", Vector((0.0, 1.0, 0.0)), math.radians(1.0 * s + 0.6 * gaze_tilt))
    apply_world_delta(arm, "Head", Vector((0.0, 0.0, 1.0)), math.radians(-3.0 * s + 3.2 * gaze_yaw))
    apply_world_delta(arm, "Head", Vector((0.0, 1.0, 0.0)), math.radians(1.5 * s + 1.2 * gaze_tilt))
    apply_world_delta(arm, "Head", Vector((1.0, 0.0, 0.0)), math.radians(-2.2 * s + 0.6 * breath))

    # Left (supporting) leg glides inward and slightly forward so knee sits gracefully lower.
    l_foot_base = base_pose["LeftFoot"]["world_head"]
    l_foot_cross = Vector((0.022, -0.500, l_foot_base.z))
    l_foot_tgt = l_foot_base.lerp(l_foot_cross, s)
    l_knee_pole = Vector((0.155, -0.95, 0.50)).lerp(Vector((-0.020, -0.98, 0.44)), s)
    l_foot_q = (Quaternion(Vector((0.0, 0.0, 1.0)), math.radians(-8.0 * s)) @ base_pose["LeftFoot"]["world_quat"]).normalized()
    solve_limb_world(arm, "LeftUpLeg", "LeftLeg", "LeftFoot", l_foot_tgt, l_knee_pole, l_foot_q)

    # Right (crossed) leg: knee sits cleanly over left thigh without flaring skirts upward.
    r_knee_base = base_pose["RightLeg"]["world_head"]
    r_knee_cross = Vector((0.092, -0.382, 0.582))
    r_knee_tgt = r_knee_base.lerp(r_knee_cross, s)
    r_knee_tgt.z += 0.120 * lift_arc
    r_knee_tgt.y -= 0.045 * lift_arc

    r_upleg = arm.pose.bones["RightUpLeg"]
    r_leg = arm.pose.bones["RightLeg"]
    r_foot = arm.pose.bones["RightFoot"]
    aim_bone_world(arm, r_upleg, r_leg, r_knee_tgt)

    # Hang right shin down and slightly forward-left of the supporting left shin.
    r_knee_now = world_head(arm, r_leg)
    r_foot_base = base_pose["RightFoot"]["world_head"]
    r_shin_base_dir = (r_foot_base - r_knee_base).normalized()
    r_shin_cross_dir = Vector((0.28, -0.30, -0.91)).normalized()
    r_shin_dir = r_shin_base_dir.lerp(r_shin_cross_dir, s).normalized()
    # During lift-over, bend knee slightly further back so foot clears the supporting shin.
    r_shin_dir = (r_shin_dir + Vector((0.06 * lift_arc, 0.24 * lift_arc, 0.08 * lift_arc))).normalized()
    if idle_phase is not None:
        r_shin_dir = (r_shin_dir + Vector((0.018 * foot_swing, -0.028 * foot_swing, 0.0))).normalized()
    aim_bone_world(arm, r_leg, r_foot, r_knee_now + r_shin_dir * 0.5)

    # Keep RightFoot aligned with the shin's diagonal axis (no lateral ankle inversion),
    # and keep the ankle slightly flexed (-6 deg) so heeled boots (+30 deg) form a natural
    # arch without over-extending the instep.
    r_toe = arm.pose.bones["RightToeBase"]
    foot_fwd = (world_head(arm, r_toe) - world_head(arm, r_foot)).normalized()
    ankle_axis = foot_fwd.cross(r_shin_dir).normalized()
    r_foot_pitch = math.radians(-6.0 * s + 6.0 * lift_arc + 2.5 * foot_bob)
    apply_world_delta(arm, "RightFoot", ankle_axis, r_foot_pitch)
    apply_world_delta(arm, "RightToeBase", ankle_axis, math.radians(1.5 * foot_bob))

    # Shoulders follow breathing gently.
    apply_world_delta(arm, "LeftShoulder", Vector((0.0, 1.0, 0.0)), math.radians(0.6 * breath))
    apply_world_delta(arm, "RightShoulder", Vector((0.0, 1.0, 0.0)), math.radians(-0.6 * breath))

    # Hands lift clear during leg-cross transition, then rest gracefully on mid-thigh.
    r_knee = world_head(arm, r_leg)
    r_hip = world_head(arm, r_upleg)
    thigh_mid = r_hip.lerp(r_knee, 0.62)
    thigh_near_knee = r_hip.lerp(r_knee, 0.74)

    l_hand_base = base_pose["LeftHand"]["world_head"]
    r_hand_base = base_pose["RightHand"]["world_head"]

    # Both hands rest gracefully on top of the crossed thigh (right on mid-thigh, left near knee)
    # so both sit squarely over the thigh on bare legs and cleanly on top of lifting skirts.
    r_hand_cross = Vector((thigh_mid.x - 0.015, thigh_mid.y - 0.010, thigh_mid.z + 0.090))
    l_hand_cross = Vector((thigh_near_knee.x + 0.045, thigh_near_knee.y + 0.025, thigh_near_knee.z + 0.080))

    r_hand_tgt = r_hand_base.lerp(r_hand_cross, s)
    l_hand_tgt = l_hand_base.lerp(l_hand_cross, s)

    r_hand_tgt.z += 0.085 * hand_lift + 0.002 * breath
    r_hand_tgt.x -= 0.055 * hand_lift
    l_hand_tgt.z += 0.065 * hand_lift + 0.002 * breath
    l_hand_tgt.x += 0.045 * hand_lift

    l_sh = world_head(arm, arm.pose.bones["LeftArm"])
    r_sh = world_head(arm, arm.pose.bones["RightArm"])
    l_elbow_pole = Vector((l_sh.x + 0.075, l_sh.y + 0.08, l_sh.z - 0.27))
    r_elbow_pole = Vector((r_sh.x - 0.075, r_sh.y + 0.08, r_sh.z - 0.27))

    # Keep the natural sit_idle local wrist bend so forearm -> wrist -> palm stays smooth,
    # with a gentle world pitch-up (-X in Z-up/-Y-forward) so palms lie flat along the thigh.
    solve_limb_world(arm, "LeftArm", "LeftForeArm", "LeftHand", l_hand_tgt, l_elbow_pole, None)
    solve_limb_world(arm, "RightArm", "RightForeArm", "RightHand", r_hand_tgt, r_elbow_pole, None)

    # Gently angle palms to follow the crossed thigh without kinking the wrists.
    apply_world_delta(arm, "LeftHand", Vector((1.0, 0.0, 0.0)), math.radians(-12.0 * s))
    apply_world_delta(arm, "LeftHand", Vector((0.0, 0.0, 1.0)), math.radians(16.0 * s))
    apply_world_delta(arm, "LeftHand", Vector((0.0, 1.0, 0.0)), math.radians(-10.0 * s))
    apply_world_delta(arm, "RightHand", Vector((1.0, 0.0, 0.0)), math.radians(-26.0 * s))
    apply_world_delta(arm, "RightHand", Vector((0.0, 0.0, 1.0)), math.radians(-18.0 * s))
    apply_world_delta(arm, "RightHand", Vector((0.0, 1.0, 0.0)), math.radians(10.0 * s))

    # Keep palms cleanly resting on the bare thigh skin surface while preserving local wrist angle.
    if s > 0.05 or hand_lift > 0.05:
        _lift_hands_above_thighs(arm, l_hand_tgt, l_elbow_pole, r_hand_tgt, r_elbow_pole)


_BODY_CACHE = None


def _get_body_cache():
    global _BODY_CACHE
    if _BODY_CACHE is not None:
        return _BODY_CACHE
    body = bpy.data.objects["female_body"]
    vgroups = {g.index: g.name for g in body.vertex_groups}
    leg_ids = set()
    lh_ids = []
    rh_ids = []
    for i, v in enumerate(body.data.vertices):
        lw = lhw = rhw = 0.0
        for g in v.groups:
            gn = vgroups.get(g.group, "")
            if gn in ("LeftUpLeg", "RightUpLeg", "Hips"):
                lw += g.weight
            elif gn.startswith("LeftHand"):
                lhw += g.weight
            elif gn.startswith("RightHand"):
                rhw += g.weight
        if lw > 0.5 and v.co.z < 1.02:
            leg_ids.add(i)
        if lhw > 0.5:
            lh_ids.append(i)
        if rhw > 0.5:
            rh_ids.append(i)
    leg_tris = []
    for poly in body.data.polygons:
        if all(vid in leg_ids for vid in poly.vertices):
            verts = poly.vertices
            for k in range(1, len(verts) - 1):
                leg_tris.append((verts[0], verts[k], verts[k + 1]))
    _BODY_CACHE = (body, leg_tris, lh_ids, rh_ids)
    return _BODY_CACHE


def _build_tri_grid(verts, tris, cell=0.03):
    grid = {}
    for ia, ib, ic in tris:
        a, b, c = verts[ia], verts[ib], verts[ic]
        x0 = math.floor(min(a.x, b.x, c.x) / cell)
        x1 = math.floor(max(a.x, b.x, c.x) / cell)
        y0 = math.floor(min(a.y, b.y, c.y) / cell)
        y1 = math.floor(max(a.y, b.y, c.y) / cell)
        tri = (a, b, c)
        for gx in range(x0, x1 + 1):
            for gy in range(y0, y1 + 1):
                grid.setdefault((gx, gy), []).append(tri)
    return grid


def _surface_z_at(grid, px, py, cell=0.03):
    best = -1e9
    for a, b, c in grid.get((math.floor(px / cell), math.floor(py / cell)), ()):
        denom = (b.y - c.y) * (a.x - c.x) + (c.x - b.x) * (a.y - c.y)
        if abs(denom) < 1e-10:
            continue
        u = ((b.y - c.y) * (px - c.x) + (c.x - b.x) * (py - c.y)) / denom
        v = ((c.y - a.y) * (px - c.x) + (a.x - c.x) * (py - c.y)) / denom
        if u >= 0.0 and v >= 0.0 and u + v <= 1.0:
            z = u * a.z + v * b.z + (1.0 - u - v) * c.z
            if z > best:
                best = z
    return best


def _lift_hands_above_thighs(arm, l_tgt, l_pole, r_tgt, r_pole):
    body, leg_tris, lh_ids, rh_ids = _get_body_cache()
    for _ in range(3):
        deps = bpy.context.evaluated_depsgraph_get()
        ev = body.evaluated_get(deps)
        mesh = ev.to_mesh()
        verts = [ev.matrix_world @ v.co for v in mesh.vertices]
        grid = _build_tri_grid(verts, leg_tris)
        moved = False
        for side, h_ids, tgt, pole in (
            ("Left", lh_ids, l_tgt, l_pole),
            ("Right", rh_ids, r_tgt, r_pole),
        ):
            gaps = []
            for idx in h_ids[::2]:
                p = verts[idx]
                sz = _surface_z_at(grid, p.x, p.y)
                if sz > -1e8:
                    gaps.append(p.z - sz)
            if not gaps:
                continue
            gaps.sort()
            low = gaps[max(0, int(len(gaps) * 0.12))]
            if low < 0.001:
                tgt.z += 0.002 - low
                solve_limb_world(arm, f"{side}Arm", f"{side}ForeArm", f"{side}Hand", tgt, pole, None)
                moved = True
        ev.to_mesh_clear()
        if not moved:
            break


def keyframe_all_bones(arm, frame, tracked_bones):
    for name in tracked_bones:
        pb = arm.pose.bones[name]
        if name == "Hips":
            pb.keyframe_insert("location", frame=frame)
        pb.keyframe_insert("rotation_quaternion", frame=frame)


def iter_fcurves(action):
    for layer in action.layers:
        for strip in layer.strips:
            for bag in strip.channelbags:
                for curve in bag.fcurves:
                    yield curve


def set_linear_interpolation(action):
    for curve in iter_fcurves(action):
        for pt in curve.keyframe_points:
            pt.interpolation = "LINEAR"
        curve.update()


def build_actions(arm, base_pose, tracked_bones):
    scene = bpy.context.scene
    scene.render.fps = FPS
    scene.render.fps_base = 1.0

    created = []

    # 1. sit_cross_enter (0..45)
    act_enter = bpy.data.actions.new("sit_cross_enter")
    act_enter.use_fake_user = True
    arm.animation_data.action = act_enter
    if act_enter.slots:
        arm.animation_data.action_slot = act_enter.slots[0]
    for f in range(ENTER_FRAMES + 1):
        t = f / ENTER_FRAMES
        lift = math.sin(math.pi * smoothstep(max(0.0, min(1.0, (t - 0.08) / 0.84)))) ** 1.35
        h_lift = math.sin(math.pi * smoothstep(max(0.0, min(1.0, t / 0.92))))
        eval_crossed_pose(arm, base_pose, t, lift_arc=lift, hand_lift=h_lift)
        keyframe_all_bones(arm, f, tracked_bones)
    set_linear_interpolation(act_enter)
    created.append(act_enter)

    # 2. sit_cross_idle (0..180, seamless loop)
    act_idle = bpy.data.actions.new("sit_cross_idle")
    act_idle.use_fake_user = True
    arm.animation_data.action = act_idle
    if act_idle.slots:
        arm.animation_data.action_slot = act_idle.slots[0]
    for f in range(IDLE_FRAMES + 1):
        phase = (f % IDLE_FRAMES) / IDLE_FRAMES
        eval_crossed_pose(arm, base_pose, 1.0, lift_arc=0.0, hand_lift=0.0, idle_phase=phase)
        keyframe_all_bones(arm, f, tracked_bones)
    set_linear_interpolation(act_idle)
    created.append(act_idle)

    # 3. sit_cross_exit (0..45)
    act_exit = bpy.data.actions.new("sit_cross_exit")
    act_exit.use_fake_user = True
    arm.animation_data.action = act_exit
    if act_exit.slots:
        arm.animation_data.action_slot = act_exit.slots[0]
    for f in range(EXIT_FRAMES + 1):
        t = f / EXIT_FRAMES
        cross_t = 1.0 - t
        lift = math.sin(math.pi * smoothstep(max(0.0, min(1.0, (t - 0.08) / 0.84)))) ** 1.35
        h_lift = math.sin(math.pi * smoothstep(max(0.0, min(1.0, t / 0.90))))
        eval_crossed_pose(arm, base_pose, cross_t, lift_arc=lift, hand_lift=h_lift)
        keyframe_all_bones(arm, f, tracked_bones)
    set_linear_interpolation(act_exit)
    created.append(act_exit)

    arm.animation_data.action = None
    return created


def check_mesh_clearances(arm, body, base_pose):
    """Measure leg-to-leg and hand-to-thigh clearances at key frames."""
    vgroups = {g.index: g.name for g in body.vertex_groups}

    def sample(label, cross_t, lift_arc, hand_lift, idle_phase=None):
        eval_crossed_pose(arm, base_pose, cross_t, lift_arc, hand_lift, idle_phase)
        deps = bpy.context.evaluated_depsgraph_get()
        ev = body.evaluated_get(deps)
        mesh = ev.to_mesh()
        verts = [ev.matrix_world @ v.co for v in mesh.vertices]

        def group_pts(prefix, exact=False):
            pts = []
            for i, v in enumerate(mesh.vertices):
                w = 0.0
                for g in v.groups:
                    gn = vgroups.get(g.group, "")
                    if (gn == prefix) if exact else gn.startswith(prefix):
                        w += g.weight
                if w > 0.6:
                    pts.append(verts[i])
            return pts

        lu = group_pts("LeftUpLeg", True)
        ru = group_pts("RightUpLeg", True)
        ll = group_pts("LeftLeg", True)
        rl = group_pts("RightLeg", True)
        rf = group_pts("RightFoot", True)
        lf = group_pts("LeftFoot", True)
        lh = group_pts("LeftHand")
        rh = group_pts("RightHand")

        rk = world_head(arm, arm.pose.bones["RightLeg"])
        lk = world_head(arm, arm.pose.bones["LeftLeg"])
        r_shin_min_z = min(p.z for p in rf)
        l_foot_min_z = min(p.z for p in lf)

        # Estimate vertical gap at crossing region (X in [-0.02, 0.12], Y in [-0.38, -0.18])
        lu_top = max((p.z for p in lu if -0.02 <= p.x <= 0.12 and -0.38 <= p.y <= -0.18), default=-9)
        ru_bot = min((p.z for p in ru if -0.02 <= p.x <= 0.12 and -0.38 <= p.y <= -0.18), default=9)

        # Hand bottoms vs right thigh top in hand footprint
        def hand_gap(hpts):
            if not hpts:
                return 0.0
            hx0 = min(p.x for p in hpts) - 0.015
            hx1 = max(p.x for p in hpts) + 0.015
            hy0 = min(p.y for p in hpts) - 0.015
            hy1 = max(p.y for p in hpts) + 0.015
            top = max((p.z for p in (ru + lu) if hx0 <= p.x <= hx1 and hy0 <= p.y <= hy1), default=-9)
            return min(p.z for p in hpts) - top

        print(
            f"CHECK {label:12s}: R_knee=({rk.x:+.3f},{rk.y:+.3f},{rk.z:+.3f}) "
            f"L_knee=({lk.x:+.3f},{lk.y:+.3f},{lk.z:+.3f}) "
            f"thigh_gap={ru_bot - lu_top:+.3f}m "
            f"L_foot_z={l_foot_min_z:+.3f} R_foot_z={r_shin_min_z:+.3f} "
            f"LH_gap={hand_gap(lh):+.3f} RH_gap={hand_gap(rh):+.3f}"
        )
        ev.to_mesh_clear()

    sample("enter_0%", 0.0, 0.0, 0.0)
    sample("enter_50%", 0.5, 1.0, 1.0)
    sample("crossed", 1.0, 0.0, 0.0, 0.0)
    sample("idle_25%", 1.0, 0.0, 0.0, 0.25)
    sample("idle_75%", 1.0, 0.0, 0.0, 0.75)


def export_raw(arm, actions):
    # Push actions to NLA for glTF export.
    while arm.animation_data.nla_tracks:
        arm.animation_data.nla_tracks.remove(arm.animation_data.nla_tracks[0])
    for act in actions:
        track = arm.animation_data.nla_tracks.new()
        track.name = act.name
        strip = track.strips.new(act.name, 0, act)
        strip.name = act.name
        if act.slots:
            strip.action_slot = act.slots[0]

    bpy.ops.object.select_all(action="DESELECT")
    arm.select_set(True)
    bpy.context.view_layer.objects.active = arm

    bpy.ops.export_scene.gltf(
        filepath=str(RAW_GLB),
        export_format="GLB",
        use_selection=True,
        export_animations=True,
        export_animation_mode="NLA_TRACKS",
        export_nla_strips=True,
        export_nla_strips_merged_animation_name="",
        export_bake_animation=True,
        export_sampling_interpolation_fallback="LINEAR",
        export_optimize_animation_size=False,
        export_optimize_animation_keep_anim_armature=True,
        export_optimize_animation_keep_anim_object=True,
        export_skins=True,
    )


def main():
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.gltf(filepath=str(BASE_GLB))
    arm = next(o for o in bpy.data.objects if o.type == "ARMATURE")
    body = bpy.data.objects["female_body"]

    # Capture sit_idle frame 0 and the exact set of bones animated in social.glb sit_idle.
    sit_action = bpy.data.actions["sit_idle"]
    tracked_bones = sorted({
        curve.data_path.split('"')[1]
        for curve in iter_fcurves(sit_action)
        if curve.data_path.startswith('pose.bones["')
    })
    print("Tracked bones from sit_idle:", len(tracked_bones))

    arm.animation_data.action = sit_action
    if sit_action.slots:
        arm.animation_data.action_slot = sit_action.slots[0]
    bpy.context.scene.frame_set(0)
    bpy.context.view_layer.update()
    base_pose = capture_pose(arm)
    arm.animation_data.action = None

    # Clear imported actions so the saved .blend holds only our authored clips.
    for act in list(bpy.data.actions):
        bpy.data.actions.remove(act)

    check_mesh_clearances(arm, body, base_pose)
    actions = build_actions(arm, base_pose, tracked_bones)

    # Save editable .blend source with NLA tracks.
    while arm.animation_data.nla_tracks:
        arm.animation_data.nla_tracks.remove(arm.animation_data.nla_tracks[0])
    for act in actions:
        track = arm.animation_data.nla_tracks.new()
        track.name = act.name
        strip = track.strips.new(act.name, 0, act)
        strip.name = act.name
        if act.slots:
            strip.action_slot = act.slots[0]
        track.mute = act.name != "sit_cross_idle"

    bpy.context.scene.frame_start = 0
    bpy.context.scene.frame_end = IDLE_FRAMES
    bpy.context.scene.frame_set(0)
    bpy.ops.wm.save_as_mainfile(filepath=str(BLEND_PATH))

    for track in arm.animation_data.nla_tracks:
        track.mute = False
    export_raw(arm, actions)
    print("Wrote", BLEND_PATH, "and", RAW_GLB)


if __name__ == "__main__":
    main()
