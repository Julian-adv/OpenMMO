"""Render war_horn_1..4 icons right-side-up (strap hanging down) with PBR tier metal finishes."""

import math
from pathlib import Path
import sys

import bpy

SCRIPTS = Path(__file__).resolve().parent
REPO = SCRIPTS.parents[1]
sys.path.insert(0, str(SCRIPTS))
from icon_render import render_icon, setup_icon_studio

GLB = REPO / "client/public/models/objects/war_horn.glb"
OUT_DIR = REPO / "client/public/items/objects"
ICON_ROTATION_DEG = (155.0, 8.0, -30.0)
EXPOSURE = -0.2

TIERS = {
    # tier: (color_rgba, metallic_target, roughness_scale, lum_min, lum_max)
    1: None,  # Iron
    2: ((0.86, 0.36, 0.08, 1.0), 0.55, 0.62, 0.45, 1.30),  # Bronze
    3: ((0.86, 0.92, 1.00, 1.0), 0.58, 0.50, 0.55, 1.35),  # Silver
    4: ((1.00, 0.78, 0.10, 1.0), 0.60, 0.48, 0.52, 1.35),  # Gold
}


def apply_metal_tier(obj, spec) -> None:
    if spec is None:
        return
    tint, target_metal, rough_scale, lum_min, lum_max = spec
    mat = obj.data.materials[0]
    nt = mat.node_tree
    bsdf = next(n for n in nt.nodes if n.type == "BSDF_PRINCIPLED")
    sep_rm = next(n for n in nt.nodes if n.type == "SEPARATE_COLOR")
    base_socket = bsdf.inputs["Base Color"].links[0].from_socket
    rough_socket = bsdf.inputs["Roughness"].links[0].from_socket
    metal_socket = sep_rm.outputs["Blue"]

    metal_mask = nt.nodes.new("ShaderNodeMapRange")
    metal_mask.interpolation_type = "SMOOTHSTEP"
    metal_mask.clamp = True
    metal_mask.inputs["From Min"].default_value = 0.04
    metal_mask.inputs["From Max"].default_value = 0.20
    metal_mask.inputs["To Min"].default_value = 0.0
    metal_mask.inputs["To Max"].default_value = 1.0
    nt.links.new(metal_socket, metal_mask.inputs["Value"])

    hsv = nt.nodes.new("ShaderNodeSeparateColor")
    hsv.mode = "HSV"
    nt.links.new(base_socket, hsv.inputs["Color"])

    low_sat = nt.nodes.new("ShaderNodeMapRange")
    low_sat.interpolation_type = "SMOOTHSTEP"
    low_sat.clamp = True
    low_sat.inputs["From Min"].default_value = 0.36
    low_sat.inputs["From Max"].default_value = 0.20
    low_sat.inputs["To Min"].default_value = 0.0
    low_sat.inputs["To Max"].default_value = 1.0
    nt.links.new(hsv.outputs["Green"], low_sat.inputs["Value"])

    not_ivory = nt.nodes.new("ShaderNodeMapRange")
    not_ivory.interpolation_type = "SMOOTHSTEP"
    not_ivory.clamp = True
    not_ivory.inputs["From Min"].default_value = 0.62
    not_ivory.inputs["From Max"].default_value = 0.45
    not_ivory.inputs["To Min"].default_value = 0.0
    not_ivory.inputs["To Max"].default_value = 1.0
    nt.links.new(hsv.outputs["Blue"], not_ivory.inputs["Value"])

    gray_mask = nt.nodes.new("ShaderNodeMath")
    gray_mask.operation = "MULTIPLY"
    nt.links.new(low_sat.outputs["Result"], gray_mask.inputs[0])
    nt.links.new(not_ivory.outputs["Result"], gray_mask.inputs[1])

    mask = nt.nodes.new("ShaderNodeMath")
    mask.operation = "MAXIMUM"
    mask.use_clamp = True
    nt.links.new(metal_mask.outputs["Result"], mask.inputs[0])
    nt.links.new(gray_mask.outputs[0], mask.inputs[1])

    bw = nt.nodes.new("ShaderNodeRGBToBW")
    nt.links.new(base_socket, bw.inputs["Color"])

    lum = nt.nodes.new("ShaderNodeMapRange")
    lum.clamp = True
    lum.inputs["From Min"].default_value = 0.02
    lum.inputs["From Max"].default_value = 0.40
    lum.inputs["To Min"].default_value = lum_min
    lum.inputs["To Max"].default_value = lum_max
    nt.links.new(bw.outputs["Val"], lum.inputs["Value"])

    tinted = nt.nodes.new("ShaderNodeMix")
    tinted.data_type = "RGBA"
    tinted.blend_type = "MULTIPLY"
    tinted.inputs[0].default_value = 1.0
    tinted.inputs[6].default_value = tint
    nt.links.new(lum.outputs["Result"], tinted.inputs[7])

    mix_col = nt.nodes.new("ShaderNodeMix")
    mix_col.data_type = "RGBA"
    nt.links.new(mask.outputs[0], mix_col.inputs[0])
    nt.links.new(base_socket, mix_col.inputs[6])
    nt.links.new(tinted.outputs[2], mix_col.inputs[7])
    nt.links.new(mix_col.outputs[2], bsdf.inputs["Base Color"])

    mix_m = nt.nodes.new("ShaderNodeMix")
    mix_m.data_type = "FLOAT"
    mix_m.inputs[3].default_value = target_metal
    nt.links.new(mask.outputs[0], mix_m.inputs[0])
    nt.links.new(metal_socket, mix_m.inputs[2])
    nt.links.new(mix_m.outputs[0], bsdf.inputs["Metallic"])

    r_scaled = nt.nodes.new("ShaderNodeMath")
    r_scaled.operation = "MULTIPLY"
    r_scaled.use_clamp = True
    r_scaled.inputs[1].default_value = rough_scale
    nt.links.new(rough_socket, r_scaled.inputs[0])

    mix_r = nt.nodes.new("ShaderNodeMix")
    mix_r.data_type = "FLOAT"
    nt.links.new(mask.outputs[0], mix_r.inputs[0])
    nt.links.new(rough_socket, mix_r.inputs[2])
    nt.links.new(r_scaled.outputs[0], mix_r.inputs[3])
    nt.links.new(mix_r.outputs[0], bsdf.inputs["Roughness"])


def render_one(out_path: Path, tier: int) -> None:
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.gltf(filepath=str(GLB))
    meshes = [o for o in bpy.context.scene.objects if o.type == "MESH"]
    obj = meshes[0]
    size = max(obj.dimensions)
    obj.scale = tuple(s * 0.5 / size for s in obj.scale)
    obj.location = obj.location * (0.5 / size)
    apply_metal_tier(obj, TIERS[tier])

    setup_icon_studio(
        lights=(
            ((0.7, -0.9, 1.1), 45),
            ((-1.0, -0.6, 0.4), 16),
            ((-0.4, 1.0, 0.8), 24),
        ),
        exposure=EXPOSURE,
    )

    out_path.parent.mkdir(parents=True, exist_ok=True)
    render_icon(meshes, str(out_path), tuple(math.radians(a) for a in ICON_ROTATION_DEG), margin=1.02)


if __name__ == "__main__":
    for t in (1, 2, 3, 4):
        render_one(OUT_DIR / f"war_horn_{t}.png", t)
