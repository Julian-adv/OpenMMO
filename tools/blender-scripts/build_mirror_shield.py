"""Turn the Tripo mirror shield into the game model and its icon.

    blender -b -P tools/blender-scripts/build_mirror_shield.py

The source faces +Z with its base on the ground. The game model takes the
Earth Shield's frame: front -Z (glTF), origin at the rear grip a third of the
way down from the top, the back just behind the origin, 85 cm across.
"""
import json
import math
import sys
from pathlib import Path

import bpy
from mathutils import Matrix, Vector

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / 'tools/blender-scripts'))
from icon_render import render_icon  # noqa: E402

sys.path.insert(0, str(ROOT / 'tools'))
from lib.glb import read_glb, write_glb  # noqa: E402

ICONS_ONLY = '--icons-only' in sys.argv
SOURCE = ROOT / 'assets/items/mirror_shield/tripo_v1/source/model.glb'
WORK = ROOT / 'assets/items/mirror_shield/tripo_v1/mirror_shield.blend'
GAME = ROOT / 'client/public/models/armor/mirror_shield.glb'
ICON = ROOT / 'client/public/items/armor/mirror_shield.png'
DIAMETER = 0.85
# The Earth Shield's grip sits this share of the height up from the bottom,
# and its back reaches this far behind the grip.
GRIP_SHARE = 0.534 / 0.8
BACK_BEHIND_GRIP = 0.015
TEXTURE = 1024
# Polished bronze; `envReflect` is the reflection strength the client reads.
METALLIC = 0.9
ROUGHNESS = 0.25
REFLECT = 1.4


def build_sky_meadow_world() -> bpy.types.World:
    """Procedural sunlit sky, clouds, and rolling green meadow horizon for the mirror reflection."""
    world = bpy.data.worlds.new('SkyMeadowEnv')
    world.use_nodes = True
    nt = world.node_tree
    nt.nodes.clear()

    out = nt.nodes.new('ShaderNodeOutputWorld')
    bg = nt.nodes.new('ShaderNodeBackground')
    bg.inputs['Strength'].default_value = 1.35

    tc = nt.nodes.new('ShaderNodeTexCoord')
    sep = nt.nodes.new('ShaderNodeSeparateXYZ')
    nt.links.new(tc.outputs['Generated'], sep.inputs['Vector'])

    horizon_offset = nt.nodes.new('ShaderNodeMath')
    horizon_offset.operation = 'ADD'
    horizon_offset.inputs[1].default_value = 0.34
    nt.links.new(sep.outputs['Y'], horizon_offset.inputs[0])

    hill_noise = nt.nodes.new('ShaderNodeTexNoise')
    hill_noise.inputs['Scale'].default_value = 2.6
    hill_noise.inputs['Detail'].default_value = 3.5
    hill_noise.inputs['Roughness'].default_value = 0.45
    nt.links.new(tc.outputs['Generated'], hill_noise.inputs['Vector'])

    hill_amp = nt.nodes.new('ShaderNodeMapRange')
    hill_amp.inputs['From Min'].default_value = 0.25
    hill_amp.inputs['From Max'].default_value = 0.75
    hill_amp.inputs['To Min'].default_value = -0.045
    hill_amp.inputs['To Max'].default_value = 0.045
    nt.links.new(hill_noise.outputs['Fac'], hill_amp.inputs['Value'])

    elev = nt.nodes.new('ShaderNodeMath')
    elev.operation = 'ADD'
    nt.links.new(horizon_offset.outputs[0], elev.inputs[0])
    nt.links.new(hill_amp.outputs['Result'], elev.inputs[1])

    sky_t = nt.nodes.new('ShaderNodeMapRange')
    sky_t.clamp = True
    sky_t.inputs['From Min'].default_value = 0.0
    sky_t.inputs['From Max'].default_value = 0.72
    nt.links.new(elev.outputs[0], sky_t.inputs['Value'])

    sky_ramp = nt.nodes.new('ShaderNodeValToRGB')
    cr = sky_ramp.color_ramp
    cr.elements[0].position = 0.0
    cr.elements[0].color = (0.86, 0.93, 0.98, 1.0)
    cr.elements[1].position = 1.0
    cr.elements[1].color = (0.07, 0.28, 0.72, 1.0)
    e1 = cr.elements.new(0.32)
    e1.color = (0.34, 0.64, 0.94, 1.0)
    nt.links.new(sky_t.outputs['Result'], sky_ramp.inputs['Fac'])

    cloud_map = nt.nodes.new('ShaderNodeMapping')
    cloud_map.inputs['Scale'].default_value = (2.8, 5.0, 2.8)
    cloud_map.inputs['Location'].default_value = (0.3, 1.3, 0.2)
    nt.links.new(tc.outputs['Generated'], cloud_map.inputs['Vector'])

    cloud_noise = nt.nodes.new('ShaderNodeTexNoise')
    cloud_noise.inputs['Scale'].default_value = 2.2
    cloud_noise.inputs['Detail'].default_value = 5.0
    cloud_noise.inputs['Roughness'].default_value = 0.55
    nt.links.new(cloud_map.outputs['Vector'], cloud_noise.inputs['Vector'])

    cloud_mask = nt.nodes.new('ShaderNodeMapRange')
    cloud_mask.interpolation_type = 'SMOOTHSTEP'
    cloud_mask.clamp = True
    cloud_mask.inputs['From Min'].default_value = 0.54
    cloud_mask.inputs['From Max'].default_value = 0.74
    cloud_mask.inputs['To Min'].default_value = 0.0
    cloud_mask.inputs['To Max'].default_value = 0.85
    nt.links.new(cloud_noise.outputs['Fac'], cloud_mask.inputs['Value'])

    cloud_band = nt.nodes.new('ShaderNodeMapRange')
    cloud_band.interpolation_type = 'SMOOTHSTEP'
    cloud_band.clamp = True
    cloud_band.inputs['From Min'].default_value = 0.05
    cloud_band.inputs['From Max'].default_value = 0.20
    nt.links.new(elev.outputs[0], cloud_band.inputs['Value'])

    cloud_top_fade = nt.nodes.new('ShaderNodeMapRange')
    cloud_top_fade.interpolation_type = 'SMOOTHSTEP'
    cloud_top_fade.clamp = True
    cloud_top_fade.inputs['From Min'].default_value = 0.58
    cloud_top_fade.inputs['From Max'].default_value = 0.36
    nt.links.new(elev.outputs[0], cloud_top_fade.inputs['Value'])

    cloud_env = nt.nodes.new('ShaderNodeMath')
    cloud_env.operation = 'MULTIPLY'
    nt.links.new(cloud_band.outputs['Result'], cloud_env.inputs[0])
    nt.links.new(cloud_top_fade.outputs['Result'], cloud_env.inputs[1])

    cloud_fac = nt.nodes.new('ShaderNodeMath')
    cloud_fac.operation = 'MULTIPLY'
    nt.links.new(cloud_mask.outputs['Result'], cloud_fac.inputs[0])
    nt.links.new(cloud_env.outputs[0], cloud_fac.inputs[1])

    sky_with_clouds = nt.nodes.new('ShaderNodeMix')
    sky_with_clouds.data_type = 'RGBA'
    sky_with_clouds.inputs[7].default_value = (1.0, 0.99, 0.95, 1.0)
    nt.links.new(cloud_fac.outputs[0], sky_with_clouds.inputs[0])
    nt.links.new(sky_ramp.outputs['Color'], sky_with_clouds.inputs[6])

    sun_dir = Vector((-0.55, 0.22, 0.80)).normalized()
    sun_dot = nt.nodes.new('ShaderNodeVectorMath')
    sun_dot.operation = 'DOT_PRODUCT'
    sun_dot.inputs[1].default_value = tuple(sun_dir)
    nt.links.new(tc.outputs['Generated'], sun_dot.inputs[0])

    sun_core = nt.nodes.new('ShaderNodeMapRange')
    sun_core.interpolation_type = 'SMOOTHSTEP'
    sun_core.clamp = True
    sun_core.inputs['From Min'].default_value = 0.986
    sun_core.inputs['From Max'].default_value = 0.998
    nt.links.new(sun_dot.outputs['Value'], sun_core.inputs['Value'])

    sun_halo = nt.nodes.new('ShaderNodeMapRange')
    sun_halo.interpolation_type = 'SMOOTHSTEP'
    sun_halo.clamp = True
    sun_halo.inputs['From Min'].default_value = 0.91
    sun_halo.inputs['From Max'].default_value = 0.992
    sun_halo.inputs['To Min'].default_value = 0.0
    sun_halo.inputs['To Max'].default_value = 0.35
    nt.links.new(sun_dot.outputs['Value'], sun_halo.inputs['Value'])

    sky_halo = nt.nodes.new('ShaderNodeMix')
    sky_halo.data_type = 'RGBA'
    sky_halo.blend_type = 'ADD'
    sky_halo.inputs[7].default_value = (1.2, 1.05, 0.72, 1.0)
    nt.links.new(sun_halo.outputs['Result'], sky_halo.inputs[0])
    nt.links.new(sky_with_clouds.outputs[2], sky_halo.inputs[6])

    sky_final = nt.nodes.new('ShaderNodeMix')
    sky_final.data_type = 'RGBA'
    sky_final.blend_type = 'ADD'
    sky_final.inputs[7].default_value = (2.2, 2.0, 1.45, 1.0)
    nt.links.new(sun_core.outputs['Result'], sky_final.inputs[0])
    nt.links.new(sky_halo.outputs[2], sky_final.inputs[6])

    meadow_t = nt.nodes.new('ShaderNodeMapRange')
    meadow_t.clamp = True
    meadow_t.inputs['From Min'].default_value = -0.42
    meadow_t.inputs['From Max'].default_value = 0.0
    nt.links.new(elev.outputs[0], meadow_t.inputs['Value'])

    meadow_ramp = nt.nodes.new('ShaderNodeValToRGB')
    mr = meadow_ramp.color_ramp
    mr.elements[0].position = 0.0
    mr.elements[0].color = (0.06, 0.22, 0.06, 1.0)
    mr.elements[1].position = 1.0
    mr.elements[1].color = (0.36, 0.56, 0.36, 1.0)
    m1 = mr.elements.new(0.45)
    m1.color = (0.16, 0.44, 0.13, 1.0)
    m2 = mr.elements.new(0.84)
    m2.color = (0.28, 0.54, 0.19, 1.0)
    nt.links.new(meadow_t.outputs['Result'], meadow_ramp.inputs['Fac'])

    grass_var = nt.nodes.new('ShaderNodeMix')
    grass_var.data_type = 'RGBA'
    grass_var.inputs[7].default_value = (0.38, 0.52, 0.16, 1.0)
    gv_fac = nt.nodes.new('ShaderNodeMath')
    gv_fac.operation = 'MULTIPLY'
    gv_fac.inputs[1].default_value = 0.28
    nt.links.new(hill_noise.outputs['Fac'], gv_fac.inputs[0])
    nt.links.new(gv_fac.outputs[0], grass_var.inputs[0])
    nt.links.new(meadow_ramp.outputs['Color'], grass_var.inputs[6])

    is_sky = nt.nodes.new('ShaderNodeMapRange')
    is_sky.interpolation_type = 'SMOOTHSTEP'
    is_sky.clamp = True
    is_sky.inputs['From Min'].default_value = -0.02
    is_sky.inputs['From Max'].default_value = 0.02
    nt.links.new(elev.outputs[0], is_sky.inputs['Value'])

    env_mix = nt.nodes.new('ShaderNodeMix')
    env_mix.data_type = 'RGBA'
    nt.links.new(is_sky.outputs['Result'], env_mix.inputs[0])
    nt.links.new(grass_var.outputs[2], env_mix.inputs[6])
    nt.links.new(sky_final.outputs[2], env_mix.inputs[7])

    # Blend warm neutral fill so bronze stays dominant.
    env_soft = nt.nodes.new('ShaderNodeMix')
    env_soft.data_type = 'RGBA'
    env_soft.inputs[0].default_value = 0.68
    env_soft.inputs[7].default_value = (0.76, 0.69, 0.56, 1.0)
    nt.links.new(env_mix.outputs[2], env_soft.inputs[6])

    nt.links.new(env_soft.outputs[2], bg.inputs['Color'])
    nt.links.new(bg.outputs['Background'], out.inputs['Surface'])
    return world


def mesh_bounds(obj):
    points = [v.co for v in obj.data.vertices]
    return (Vector([min(p[i] for p in points) for i in range(3)]),
            Vector([max(p[i] for p in points) for i in range(3)]))


def polish_mirror_face_for_icon(shield_obj) -> None:
    """Polish inner dome to mirror finish for the icon while keeping the bronze meander rim warm."""
    mat = shield_obj.data.materials[0]
    nt = mat.node_tree
    bsdf = next(n for n in nt.nodes if n.type == 'BSDF_PRINCIPLED')

    low, high = mesh_bounds(shield_obj)
    cx = (low.x + high.x) / 2
    cz = (low.z + high.z) / 2
    radius = (high.x - low.x) / 2

    tc = nt.nodes.new('ShaderNodeTexCoord')
    sub = nt.nodes.new('ShaderNodeVectorMath')
    sub.operation = 'SUBTRACT'
    sub.inputs[1].default_value = (cx, 0.0, cz)
    nt.links.new(tc.outputs['Object'], sub.inputs[0])

    sep = nt.nodes.new('ShaderNodeSeparateXYZ')
    nt.links.new(sub.outputs['Vector'], sep.inputs['Vector'])

    x2 = nt.nodes.new('ShaderNodeMath')
    x2.operation = 'MULTIPLY'
    nt.links.new(sep.outputs['X'], x2.inputs[0])
    nt.links.new(sep.outputs['X'], x2.inputs[1])
    z2 = nt.nodes.new('ShaderNodeMath')
    z2.operation = 'MULTIPLY'
    nt.links.new(sep.outputs['Z'], z2.inputs[0])
    nt.links.new(sep.outputs['Z'], z2.inputs[1])
    r2 = nt.nodes.new('ShaderNodeMath')
    r2.operation = 'ADD'
    nt.links.new(x2.outputs[0], r2.inputs[0])
    nt.links.new(z2.outputs[0], r2.inputs[1])
    rad = nt.nodes.new('ShaderNodeMath')
    rad.operation = 'SQRT'
    nt.links.new(r2.outputs[0], rad.inputs[0])

    inner = nt.nodes.new('ShaderNodeMapRange')
    inner.interpolation_type = 'SMOOTHSTEP'
    inner.clamp = True
    inner.inputs['From Min'].default_value = radius * 0.78
    inner.inputs['From Max'].default_value = radius * 0.71
    nt.links.new(rad.outputs[0], inner.inputs['Value'])

    mix_r = nt.nodes.new('ShaderNodeMix')
    mix_r.data_type = 'FLOAT'
    mix_r.inputs[2].default_value = 0.44
    mix_r.inputs[3].default_value = 0.19
    nt.links.new(inner.outputs['Result'], mix_r.inputs[0])
    nt.links.new(mix_r.outputs[0], bsdf.inputs['Roughness'])

    mix_m = nt.nodes.new('ShaderNodeMix')
    mix_m.data_type = 'FLOAT'
    mix_m.inputs[2].default_value = 0.72
    mix_m.inputs[3].default_value = 0.88
    nt.links.new(inner.outputs['Result'], mix_m.inputs[0])
    nt.links.new(mix_m.outputs[0], bsdf.inputs['Metallic'])

    base_in = bsdf.inputs['Base Color'].links[0].from_socket
    mix_c = nt.nodes.new('ShaderNodeMix')
    mix_c.data_type = 'RGBA'
    mix_c.inputs[7].default_value = (0.95, 0.80, 0.56, 1.0)
    fac_c = nt.nodes.new('ShaderNodeMath')
    fac_c.operation = 'MULTIPLY'
    fac_c.inputs[1].default_value = 0.10
    nt.links.new(inner.outputs['Result'], fac_c.inputs[0])
    nt.links.new(fac_c.outputs[0], mix_c.inputs[0])
    nt.links.new(base_in, mix_c.inputs[6])
    nt.links.new(mix_c.outputs[2], bsdf.inputs['Base Color'])

    if bsdf.inputs['Normal'].links:
        nmap = bsdf.inputs['Normal'].links[0].from_node
        if nmap.type == 'NORMAL_MAP':
            mix_n = nt.nodes.new('ShaderNodeMix')
            mix_n.data_type = 'FLOAT'
            mix_n.inputs[2].default_value = 1.0
            mix_n.inputs[3].default_value = 0.72
            nt.links.new(inner.outputs['Result'], mix_n.inputs[0])
            nt.links.new(mix_n.outputs[0], nmap.inputs['Strength'])


bpy.ops.wm.read_factory_settings(use_empty=True)
bpy.ops.import_scene.gltf(filepath=str(GAME if ICONS_ONLY else SOURCE))
shield = next(o for o in bpy.context.scene.objects if o.type == 'MESH')
for other in [o for o in bpy.context.scene.objects if o is not shield]:
    bpy.data.objects.remove(other)
bpy.context.view_layer.objects.active = shield
shield.select_set(True)
bpy.ops.object.parent_clear(type='CLEAR_KEEP_TRANSFORM')
bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)


if not ICONS_ONLY:
    # Front -Y in Blender (glTF +Z) turns to +Y (glTF -Z); then scale and seat.
    low, high = mesh_bounds(shield)
    height = high.z - low.z
    shield.rotation_mode = 'XYZ'
    shield.rotation_euler = (0, 0, math.pi)
    shield.scale = (DIAMETER / height,) * 3
    bpy.ops.object.transform_apply(location=False, rotation=True, scale=True)
    low, high = mesh_bounds(shield)
    grip = Vector(((low.x + high.x) / 2, low.y + BACK_BEHIND_GRIP, low.z + (high.z - low.z) * GRIP_SHARE))
    shield.data.transform(Matrix.Translation(-grip))
    shield.name = shield.data.name = 'mirror_shield'

    for image in bpy.data.images:
        if image.size[0] > TEXTURE:
            image.scale(TEXTURE, TEXTURE)

    WORK.parent.mkdir(parents=True, exist_ok=True)
    bpy.ops.wm.save_as_mainfile(filepath=str(WORK))
    bpy.ops.export_scene.gltf(
        filepath=str(GAME), export_format='GLB', use_selection=True, export_animations=False,
        export_image_format='WEBP', export_image_quality=90, export_yup=True,
    )

    gltf, binary = read_glb(GAME)
    for material in gltf['materials']:
        pbr = material.setdefault('pbrMetallicRoughness', {})
        pbr['metallicFactor'] = METALLIC
        pbr['roughnessFactor'] = ROUGHNESS
        material.setdefault('extras', {})['envReflect'] = REFLECT
    write_glb(GAME, gltf, binary)

polish_mirror_face_for_icon(shield)
scene = bpy.context.scene
scene.world = build_sky_meadow_world()

sun_data = bpy.data.lights.new('RimSun', 'SUN')
sun_data.energy = 2.6
sun_data.color = (1.0, 0.94, 0.84)
sun_obj = bpy.data.objects.new('RimSun', sun_data)
sun_obj.rotation_euler = (math.radians(35), math.radians(-22), math.radians(20))
sun_obj.visible_glossy = False
scene.collection.objects.link(sun_obj)

scene.view_settings.exposure = -0.08
render_icon([shield], str(ICON), (math.radians(80), math.radians(28), math.radians(180)), margin=1.08)

low, high = mesh_bounds(shield)
print(json.dumps({
    'triangles': sum(len(p.vertices) - 2 for p in shield.data.polygons),
    'size_m': [round(high[i] - low[i], 3) for i in range(3)],
    'bytes': GAME.stat().st_size,
}))
