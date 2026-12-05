"""Render the Cloak of Invisibility icon from the upright Tripo model with a fading translucent shader."""

import math
from pathlib import Path
import sys

import bpy
from mathutils import Matrix, Vector

SCRIPTS = Path(__file__).resolve().parent
REPO = SCRIPTS.parents[1]
sys.path.insert(0, str(SCRIPTS))
from icon_render import render_icon, setup_icon_studio

SOURCE = REPO / "assets/items/invisibility_cloak/tripo_v1/source/model_url.glb"
DEFAULT_OUT = REPO / "client/public/items/armor/invisibility_cloak.png"
BROOCH = Vector((0.165, 0.0, 0.385))


def build_translucent_material(obj, zmin: float, zmax: float) -> None:
    mat = obj.data.materials[0]
    nt = mat.node_tree
    bsdf = next(n for n in nt.nodes if n.type == "BSDF_PRINCIPLED")
    out = next(n for n in nt.nodes if n.type == "OUTPUT_MATERIAL")

    bsdf.inputs["Emission Color"].default_value = (0, 0, 0, 1)
    bsdf.inputs["Emission Strength"].default_value = 0.0

    tex_coord = nt.nodes.new("ShaderNodeTexCoord")
    sep = nt.nodes.new("ShaderNodeSeparateXYZ")
    nt.links.new(tex_coord.outputs["Object"], sep.inputs["Vector"])

    t_height = nt.nodes.new("ShaderNodeMapRange")
    t_height.clamp = True
    t_height.inputs["From Min"].default_value = zmin
    t_height.inputs["From Max"].default_value = zmax
    t_height.inputs["To Min"].default_value = 0.0
    t_height.inputs["To Max"].default_value = 1.0
    nt.links.new(sep.outputs["Z"], t_height.inputs["Value"])

    core_fade = nt.nodes.new("ShaderNodeMapRange")
    core_fade.interpolation_type = "SMOOTHSTEP"
    core_fade.clamp = True
    core_fade.inputs["From Min"].default_value = 0.14
    core_fade.inputs["From Max"].default_value = 0.94
    core_fade.inputs["To Min"].default_value = 0.015
    core_fade.inputs["To Max"].default_value = 0.80
    nt.links.new(t_height.outputs["Result"], core_fade.inputs["Value"])

    lw = nt.nodes.new("ShaderNodeLayerWeight")
    lw.inputs["Blend"].default_value = 0.45

    rim_pow = nt.nodes.new("ShaderNodeMath")
    rim_pow.operation = "POWER"
    rim_pow.inputs[1].default_value = 1.65
    nt.links.new(lw.outputs["Facing"], rim_pow.inputs[0])

    rim_height = nt.nodes.new("ShaderNodeMapRange")
    rim_height.interpolation_type = "SMOOTHSTEP"
    rim_height.clamp = True
    rim_height.inputs["From Min"].default_value = 0.0
    rim_height.inputs["From Max"].default_value = 0.58
    rim_height.inputs["To Min"].default_value = 0.28
    rim_height.inputs["To Max"].default_value = 0.78
    nt.links.new(t_height.outputs["Result"], rim_height.inputs["Value"])

    rim_alpha = nt.nodes.new("ShaderNodeMath")
    rim_alpha.operation = "MULTIPLY"
    nt.links.new(rim_pow.outputs[0], rim_alpha.inputs[0])
    nt.links.new(rim_height.outputs["Result"], rim_alpha.inputs[1])

    cloth_alpha = nt.nodes.new("ShaderNodeMath")
    cloth_alpha.operation = "ADD"
    cloth_alpha.use_clamp = True
    nt.links.new(core_fade.outputs["Result"], cloth_alpha.inputs[0])
    nt.links.new(rim_alpha.outputs[0], cloth_alpha.inputs[1])

    brooch_dist = nt.nodes.new("ShaderNodeVectorMath")
    brooch_dist.operation = "DISTANCE"
    brooch_dist.inputs[1].default_value = tuple(BROOCH)
    nt.links.new(tex_coord.outputs["Object"], brooch_dist.inputs[0])

    brooch_mask = nt.nodes.new("ShaderNodeMapRange")
    brooch_mask.clamp = True
    brooch_mask.inputs["From Min"].default_value = 0.040
    brooch_mask.inputs["From Max"].default_value = 0.072
    brooch_mask.inputs["To Min"].default_value = 1.0
    brooch_mask.inputs["To Max"].default_value = 0.0
    nt.links.new(brooch_dist.outputs["Value"], brooch_mask.inputs["Value"])

    surf_alpha = nt.nodes.new("ShaderNodeMath")
    surf_alpha.operation = "MAXIMUM"
    nt.links.new(cloth_alpha.outputs[0], surf_alpha.inputs[0])
    nt.links.new(brooch_mask.outputs["Result"], surf_alpha.inputs[1])

    geom = nt.nodes.new("ShaderNodeNewGeometry")
    lp = nt.nodes.new("ShaderNodeLightPath")

    back_scale = nt.nodes.new("ShaderNodeMix")
    back_scale.data_type = "FLOAT"
    back_scale.inputs["A"].default_value = 1.0
    back_scale.inputs["B"].default_value = 0.16
    nt.links.new(geom.outputs["Backfacing"], back_scale.inputs["Factor"])

    depth_gt = nt.nodes.new("ShaderNodeMath")
    depth_gt.operation = "GREATER_THAN"
    depth_gt.inputs[1].default_value = 0.5
    nt.links.new(lp.outputs["Transparent Depth"], depth_gt.inputs[0])

    depth_scale = nt.nodes.new("ShaderNodeMix")
    depth_scale.data_type = "FLOAT"
    depth_scale.inputs["A"].default_value = 1.0
    depth_scale.inputs["B"].default_value = 0.24
    nt.links.new(depth_gt.outputs[0], depth_scale.inputs["Factor"])

    alpha_a = nt.nodes.new("ShaderNodeMath")
    alpha_a.operation = "MULTIPLY"
    nt.links.new(surf_alpha.outputs[0], alpha_a.inputs[0])
    nt.links.new(back_scale.outputs["Result"], alpha_a.inputs[1])

    final_alpha = nt.nodes.new("ShaderNodeMath")
    final_alpha.operation = "MULTIPLY"
    nt.links.new(alpha_a.outputs[0], final_alpha.inputs[0])
    nt.links.new(depth_scale.outputs["Result"], final_alpha.inputs[1])

    front_mask = nt.nodes.new("ShaderNodeMath")
    front_mask.operation = "SUBTRACT"
    front_mask.inputs[0].default_value = 1.0
    nt.links.new(geom.outputs["Backfacing"], front_mask.inputs[1])

    rim_front = nt.nodes.new("ShaderNodeMath")
    rim_front.operation = "MULTIPLY"
    nt.links.new(rim_alpha.outputs[0], rim_front.inputs[0])
    nt.links.new(front_mask.outputs[0], rim_front.inputs[1])

    rim_emit = nt.nodes.new("ShaderNodeEmission")
    rim_emit.inputs["Color"].default_value = (0.76, 0.91, 1.0, 1.0)
    emit_strength = nt.nodes.new("ShaderNodeMath")
    emit_strength.operation = "MULTIPLY"
    emit_strength.inputs[1].default_value = 1.75
    nt.links.new(rim_front.outputs[0], emit_strength.inputs[0])

    brooch_glint = nt.nodes.new("ShaderNodeMath")
    brooch_glint.operation = "MULTIPLY"
    brooch_glint.inputs[1].default_value = 0.55
    nt.links.new(brooch_mask.outputs["Result"], brooch_glint.inputs[0])

    total_emit = nt.nodes.new("ShaderNodeMath")
    total_emit.operation = "ADD"
    nt.links.new(emit_strength.outputs[0], total_emit.inputs[0])
    nt.links.new(brooch_glint.outputs[0], total_emit.inputs[1])
    nt.links.new(total_emit.outputs[0], rim_emit.inputs["Strength"])

    cloth_shader = nt.nodes.new("ShaderNodeAddShader")
    nt.links.new(bsdf.outputs["BSDF"], cloth_shader.inputs[0])
    nt.links.new(rim_emit.outputs["Emission"], cloth_shader.inputs[1])

    transp = nt.nodes.new("ShaderNodeBsdfTransparent")
    mix_shader = nt.nodes.new("ShaderNodeMixShader")
    nt.links.new(final_alpha.outputs[0], mix_shader.inputs["Fac"])
    nt.links.new(transp.outputs["BSDF"], mix_shader.inputs[1])
    nt.links.new(cloth_shader.outputs["Shader"], mix_shader.inputs[2])
    nt.links.new(mix_shader.outputs["Shader"], out.inputs["Surface"])


def main() -> None:
    out_path = Path(sys.argv[sys.argv.index("--") + 1]) if "--" in sys.argv else DEFAULT_OUT
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.gltf(filepath=str(SOURCE))
    meshes = [obj for obj in bpy.context.scene.objects if obj.type == "MESH"]
    obj = meshes[0]
    bpy.context.view_layer.objects.active = obj
    obj.select_set(True)
    bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)

    zmin = min(v.co.z for v in obj.data.vertices)
    zmax = max(v.co.z for v in obj.data.vertices)
    build_translucent_material(obj, zmin, zmax)

    turn = Matrix.Rotation(math.radians(-90 + 14), 4, "Z")
    obj.matrix_world = turn @ obj.matrix_world
    bpy.context.view_layer.update()

    corners = [obj.matrix_world @ Vector(c) for c in obj.bound_box]
    minimum = Vector(tuple(min(v[i] for v in corners) for i in range(3)))
    maximum = Vector(tuple(max(v[i] for v in corners) for i in range(3)))
    center = (minimum + maximum) / 2
    size = max(maximum - minimum)
    obj.location -= center
    obj.scale *= 0.5 / size
    obj.location *= 0.5 / size

    scene = setup_icon_studio(
        lights=(
            ((0.7, -0.9, 1.1), 50),
            ((-1.0, -0.6, 0.4), 20),
            ((-0.4, 1.0, 0.8), 32),
        ),
        bg_color=(0.55, 0.64, 0.78, 1),
        bg_strength=1.0,
        exposure=-0.35,
    )
    scene.cycles.transparent_max_bounces = 12

    out_path.parent.mkdir(parents=True, exist_ok=True)
    render_icon([obj], str(out_path), (math.radians(-78), 0.0, 0.0), margin=1.02)


if __name__ == "__main__":
    main()
