"""Build crypt_warbow or shadow_bow from its Tripo source in bow.glb's hand frame."""

import hashlib
import json
from pathlib import Path
import runpy
import sys
import tempfile

import bpy
from mathutils import Matrix, Vector
import numpy as np

ROOT = Path(__file__).resolve().parents[2]
NAME = sys.argv[sys.argv.index('--') + 1]
SOURCE = ROOT / f'assets/items/{NAME}/tripo_v1/source.glb'
LENGTH = 1.5
# bow.glb: string along -Z, back of the grip at z 0.116; handProps.ts BOW_POSITION is fitted to it.
# Aligning the back skips risers that carry a stone between grip and string.
GRIP_BACK = Vector((0, 0, 0.116))
# A single side view leaves Tripo to guess depth (limbs ~8.6 cm wide); scale Y to 5 cm limbs like bow.glb.
DEPTH = 0.05
ICON_ROTATION = ('90', '0', '-145')
# shadow_bow: violet limb runes glow like Shadowfang's; the riser stone stays unlit.
RUNES = {'shadow_bow': {'color': [0.55, 0.3, 1.0], 'strength': 1.5, 'outside_x': 0.15}}


def limb_uv_mask(mesh, width, height, outside_x):
    mesh.calc_loop_triangles()
    uv = mesh.uv_layers.active.data
    mask = np.zeros((height, width), dtype=bool)
    for tri in mesh.loop_triangles:
        if abs(sum(mesh.vertices[v].co.x for v in tri.vertices) / 3) <= outside_x:
            continue
        pts = np.array([[uv[loop].uv.x * width, uv[loop].uv.y * height] for loop in tri.loops])
        x0, y0 = np.maximum(np.floor(pts.min(0)).astype(int), 0)
        x1, y1 = np.minimum(np.ceil(pts.max(0)).astype(int), (width - 1, height - 1))
        xs, ys = np.meshgrid(np.arange(x0, x1 + 1), np.arange(y0, y1 + 1))
        p = np.stack([xs + 0.5, ys + 0.5], -1)
        a, b, c = pts
        w = [(q1[0] - q0[0]) * (p[..., 1] - q0[1]) - (q1[1] - q0[1]) * (p[..., 0] - q0[0])
             for q0, q1 in ((b, c), (c, a), (a, b))]
        inside = ((w[0] >= 0) & (w[1] >= 0) & (w[2] >= 0)) | ((w[0] <= 0) & (w[1] <= 0) & (w[2] <= 0))
        mask[ys[inside], xs[inside]] = True
    return mask


def add_runes(item, rune):
    material = item.data.materials[0]
    shader = material.node_tree.nodes.get('Principled BSDF')
    color = shader.inputs['Base Color'].links[0].from_node.image
    width, height = color.size
    pixels = np.empty(width * height * 4, dtype=np.float32)
    color.pixels.foreach_get(pixels)
    pixels = pixels.reshape(height, width, 4)
    red, green, blue = pixels[..., 0], pixels[..., 1], pixels[..., 2]
    glow = np.clip(((red + green + blue) / 3 - 0.3) * 5, 0, 1)
    glow *= np.clip((blue - green - 0.08) * 12, 0, 1)
    glow *= limb_uv_mask(item.data, width, height, rune['outside_x'])
    emission_pixels = np.ones((height, width, 4), dtype=np.float32)
    emission_pixels[..., :3] = glow[..., None] * np.array(rune['color'], dtype=np.float32)
    emission = bpy.data.images.new(f'{NAME}_runes', width=width, height=height)
    emission.colorspace_settings.name = color.colorspace_settings.name
    emission.pixels.foreach_set(emission_pixels.ravel())
    emission.pack()
    node = material.node_tree.nodes.new('ShaderNodeTexImage')
    node.image = emission
    material.node_tree.links.new(node.outputs['Color'], shader.inputs['Emission Color'])
    shader.inputs['Emission Strength'].default_value = rune['strength']
    return float(glow.mean())

bpy.ops.wm.read_factory_settings(use_empty=True)
bpy.ops.import_scene.gltf(filepath=str(SOURCE))
item = next(obj for obj in bpy.context.scene.objects if obj.type == 'MESH')
world = item.matrix_world.copy()
item.parent = None
item.data.transform(world)
item.matrix_world = Matrix.Identity(4)
mesh = item.data

dims = [max(v.co[i] for v in mesh.vertices) - min(v.co[i] for v in mesh.vertices) for i in range(3)]
long_axis = dims.index(max(dims))
if long_axis == 1:
    mesh.transform(Matrix.Rotation(-1.5708, 4, 'Z'))
elif long_axis == 2:
    mesh.transform(Matrix.Rotation(1.5708, 4, 'Y'))
xs = [v.co.x for v in mesh.vertices]
mesh.transform(Matrix.Scale(LENGTH / (max(xs) - min(xs)), 4))
xs = [v.co.x for v in mesh.vertices]
half = (max(xs) - min(xs)) / 2
mid_x = (max(xs) + min(xs)) / 2

# The thinner of Y/Z is the depth; the other carries the string-to-grip offset.
ys = [v.co.y for v in mesh.vertices]
zs = [v.co.z for v in mesh.vertices]
if max(ys) - min(ys) > max(zs) - min(zs):
    mesh.transform(Matrix.Rotation(1.5708, 4, 'X'))


def tip_z():
    return sum(v.co.z for v in mesh.vertices if abs(v.co.x - mid_x) > half * 0.92) / max(
        1, sum(1 for v in mesh.vertices if abs(v.co.x - mid_x) > half * 0.92))


centre = [v.co for v in mesh.vertices if abs(v.co.x - mid_x) < 0.03]
centre_z = (max(c.z for c in centre) + min(c.z for c in centre)) / 2
if tip_z() > centre_z:
    mesh.transform(Matrix.Rotation(3.14159265, 4, 'X'))

string_z = tip_z()
riser = [v.co for v in mesh.vertices if abs(v.co.x - mid_x) < 0.03 and v.co.z > string_z + 0.03]
grip = Vector((
    mid_x,
    (max(c.y for c in riser) + min(c.y for c in riser)) / 2,
    max(c.z for c in riser),
))
mesh.transform(Matrix.Translation(GRIP_BACK - grip))
limbs = [v.co.y for v in mesh.vertices if half * 0.3 < abs(v.co.x - mid_x) < half * 0.6]
mesh.transform(Matrix.Diagonal((1, DEPTH / (max(limbs) - min(limbs)), 1, 1)))
mesh.update()
rune = RUNES.get(NAME)
glow_coverage = add_runes(item, rune) if rune else None

with tempfile.TemporaryDirectory(prefix=f'{NAME}-') as directory:
    prepared = Path(directory) / f'{NAME}.glb'
    bpy.ops.export_scene.gltf(filepath=str(prepared), export_format='GLB', export_animations=False)
    sys.argv = [str(__file__), '--', '--source', str(prepared), '--name', NAME,
                '--category', 'weapons', '--size', str(LENGTH), '--keep-origin',
                '--icon-rotation', *ICON_ROTATION, *(['--keep-emission'] if rune else [])]
    runpy.run_path(str(ROOT / 'tools/blender-scripts/export_item_asset.py'), run_name='__main__')
    (ROOT / f'assets/items/{NAME}/{NAME}-render.png').unlink(missing_ok=True)

item = bpy.data.objects[NAME]
generation = json.loads((SOURCE.parent / 'generation.json').read_text())
record = {
    'date': '2026-11-29',
    'source': str(SOURCE.relative_to(ROOT)),
    'source_sha256': hashlib.sha256(SOURCE.read_bytes()).hexdigest(),
    'generation_record': f'assets/items/{NAME}/tripo_v1/generation.json',
    'concept_record': generation['concept_record'],
    'tool': generation['tool'],
    'license': generation['license'],
    'method': 'Preserve generated topology and UVs; bake 1.5 m length into the mesh; match bow.glb: '
              'limbs along X, string on -Z, back of the grip at (0, 0, 0.116) m so the existing '
              'bow hand fit applies; scale depth (Y) so the limbs are 5 cm wide, since a single side view '
              'left Tripo to guess it; resize all maps to 512px WebP.',
    'limb_width_m': DEPTH,
    **({'rune_emission': {**rune, 'texel_coverage': glow_coverage}} if rune else {}),
    'length_m': LENGTH,
    'grip_back_m': list(GRIP_BACK),
    'triangles': sum(len(poly.vertices) - 2 for poly in item.data.polygons),
    'dimensions_blender_xyz_m': list(item.dimensions),
    'scale': list(item.scale),
    'model': f'client/public/models/weapons/{NAME}.glb',
    'icon': f'client/public/items/weapons/{NAME}.png',
    'blender': f'assets/items/{NAME}/{NAME}.blend',
}
(ROOT / f'doc/assets/{NAME}-model.json').write_text(json.dumps(record, indent=2) + '\n')
print('TIER_BOW', json.dumps(record))
