"""blender -b --python-exit-code 1 -P tools/blender-scripts/build_innkeeper.py -- top bottom boots"""
import hashlib
import json
import shutil
import sys
from pathlib import Path

import bpy
import numpy as np

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / 'tools'))
from lib.glb import read_glb, view_bytes, write_glb
from lib.glb_accessors import accessor

ITEMS = ROOT / 'assets/items'
DEST = ITEMS / 'female_innkeeper_outfit'
CONCEPT = DEST / 'concepts/front-v1.png'


def shape(part, x, y, z):
    if part == 'bottom':
        flare = max(0, .95 - z)
        return x * (1 + .13 * flare), y * (1 + .07 * flare), z
    if part == 'boots':
        if y > .06 and z < 0:
            cx, cy = (.211, .101) if x > 0 else (-.220, .083)
            cy += .17 * z
            width = min(3.1, 1.65 - 23 * z)
            x, y = cx + (x - cx) * width, cy + (y - cy) * width
        heel = min(1, max(0, (y + .018) / .08)) * min(1, max(0, (.145 - z) / .105))
        return x, y, z - heel * min(.037, max(0, z + .071) * .49)
    return x, y, z


def bake(obj, part, path):
    tree = obj.active_material.node_tree
    nodes = tree.nodes
    color = nodes['Principled BSDF'].inputs['Base Color'].links[0].from_node

    def node(kind, *args, **settings):
        n = nodes.new('ShaderNode' + kind)
        for key, value in settings.items():
            setattr(n, key, value)
        for socket, arg in zip(n.inputs, args):
            if isinstance(arg, bpy.types.NodeSocket):
                tree.links.new(arg, socket)
            else:
                socket.default_value = arg
        return n.outputs[0]

    def op(mode, *args):
        return node('Math', *args, operation=mode)

    def tint(rgb, scale):
        return node('MixRGB', 1, rgb, (*scale, 1), blend_type='MULTIPLY')

    def overlay(base, layer, *masks):
        mask = masks[0]
        for m in masks[1:]:
            mask = op('MULTIPLY', mask, m)
        return node('MixRGB', mask, base, layer)

    def band(value, lo, hi, fade=.003):
        return node('MapRange', value, lo, lo + fade, 0, 1) if hi is None else op(
            'MINIMUM', band(value, lo, None, fade), node('MapRange', value, hi - fade, hi, 1, 0))

    def project(cx, cy, width, height, u, v, w, h):
        a = node('MapRange', x, cx - width / 2, cx + width / 2, u / 420, (u + w) / 420)
        b = node('MapRange', z, cy - height / 2, cy + height / 2, 1 - (v + h) / 630, 1 - v / 630)
        return node('TexImage', node('CombineXYZ', a, b, 0), image=art)

    art = bpy.data.images.load(str(CONCEPT))
    x, y, z = node('SeparateXYZ', node('NewGeometry')).node.outputs
    ax = op('ABSOLUTE', x)
    front = op('LESS_THAN', y, -.035)
    rgb = color.outputs[0]
    red, green, blue = node('SeparateXYZ', rgb).node.outputs
    if part == 'top':
        linen = tint(rgb, (.98, .88, .76))
        teal = tint(rgb, (.028, .107, .125))
        neckline = op('ADD', 1.365, op('MULTIPLY', .095, node('MapRange', ax, .085, .105, 0, 1)))
        vest = op('MAXIMUM', op('LESS_THAN', z, neckline), band(ax, .089, None))
        result = overlay(linen, teal, vest, band(ax, -.1, .168), band(z, 1.287, None),
                         band(green, .095, None, .04))
        pin = project(0, 1.411, .085, .046, 198, 116, 31, 17)
        result = overlay(result, pin, front, band(ax, -.1, .042, .009), band(z, 1.389, 1.433, .009))
    elif part == 'bottom':
        wool = tint(red, (.069, .31, .345))
        result = overlay(tint(rgb, (.83, .72, .59)), wool,
                         band(op('DIVIDE', blue, green), .60, None, .16),
                         band(op('DIVIDE', red, green), 2.3, None, .7))
        pocket = project(.066, .752, .106, .114, 226, 330, 33, 37)
        result = overlay(result, pocket, front, band(x, .013, .119, .012), band(z, .695, .809, .012))
        stripes = op('MAXIMUM', band(z, .502, .514), band(z, .522, .531))
        result = overlay(result, tint(rgb, (.071, .19, .21)), stripes, front, band(green, .24, None, .11))
    else:
        result = tint(rgb, (2.35, 1.36, .95))
    output = nodes['Material Output'].inputs['Surface']
    surface = output.links[0].from_socket
    tree.links.new(node('Emission', result), output)
    image = bpy.data.images.new('Brigid ' + part, 4096, 4096, alpha=False)
    target = nodes.new('ShaderNodeTexImage')
    target.image = image
    nodes.active = target
    scene = bpy.context.scene
    scene.render.engine = 'CYCLES'
    scene.cycles.samples = 1
    bpy.ops.object.select_all(action='DESELECT')
    obj.select_set(True)
    bpy.context.view_layer.objects.active = obj
    bpy.ops.object.bake(type='EMIT', margin=12, margin_type='EXTEND')
    image.filepath_raw = str(path)
    image.file_format = 'PNG'
    image.save()
    tree.links.new(surface, output)
    color.image = image
    for n in list(nodes)[::-1]:
        if n.type != 'OUTPUT_MATERIAL' and not any(s.is_linked for s in n.outputs):
            nodes.remove(n)


def source(path):
    return dict(path=str(path.relative_to(ROOT)), sha256=hashlib.sha256(path.read_bytes()).hexdigest())


def build(part):
    base = ITEMS / 'female_shopkeeper_outfit' / part / 'fitted_v1'
    dest = DEST / part / 'fitted_v1'
    dest.mkdir(parents=True, exist_ok=True)
    name = part + '_female_innkeeper'
    original = part + '_female_shopkeeper'
    blend = base / f'female-shopkeeper-{part}.blend'
    bpy.ops.wm.open_mainfile(filepath=str(blend))
    bpy.context.preferences.filepaths.save_version = 0
    obj = bpy.data.objects[original]
    obj.name = obj.data.name = name
    obj.active_material.name = name
    obj.modifiers[0].show_render = False
    for vertex in obj.data.vertices:
        vertex.co = shape(part, *vertex.co)
    albedo = dest / 'linen-and-leather.png'
    bake(obj, part, albedo)
    obj.modifiers[0].show_render = True
    bpy.ops.file.pack_all()
    bpy.ops.wm.save_as_mainfile(filepath=str(dest / f'female-innkeeper-{part}.blend'))
    src = base / (original + '.glb')
    doc, binary = read_glb(src)
    mesh = doc['meshes'][0]
    mesh['name'] = doc['materials'][0]['name'] = name
    garment = next(n for n in doc['nodes'] if 'mesh' in n)
    garment['name'] = garment['extras']['part_id'] = name
    positions = mesh['primitives'][0]['attributes']['POSITION']
    points = accessor(doc, binary, positions)
    for p in points:
        x, y, z = shape(part, p[0], -p[2], p[1])
        p[:] = x, z, -y
    attr = doc['accessors'][positions]
    attr.update(min=points.min(0).tolist(), max=points.max(0).tolist())
    color = next(i for i in doc['images'] if i['name'].startswith('Color_'))
    color['name'] = name
    replacements = {color['bufferView']: albedo.read_bytes(), attr['bufferView']: points.tobytes()}
    raw = bytearray()
    for i, view in enumerate(doc['bufferViews']):
        data = replacements[i] if i in replacements else view_bytes(doc, binary, i)
        raw.extend(b'\0' * (-len(raw) % 4))
        view.update(byteOffset=len(raw), byteLength=len(data))
        raw.extend(data)
    doc['buffers'][0]['byteLength'] = len(raw)
    output = dest / (name + '.glb')
    write_glb(output, doc, raw)
    shutil.copyfile(base / 'body-occlusion.json', dest / 'body-occlusion.json')
    report = dict(part=part, outfit='innkeeper', source=source(src), blend=source(blend),
                  concept=source(CONCEPT), output=source(output), rig_id=garment['extras']['rig_id'])
    (dest / 'fitting.json').write_text(json.dumps(report, indent=2) + '\n')


for slot in sys.argv[sys.argv.index('--') + 1:]:
    build(slot)
