import sys
import bpy
from mathutils import Vector

argv = sys.argv
if "--" not in argv:
    raise SystemExit("Usage: blender -b -P render_prop_ortho.py -- input.glb output.png")
idx = argv.index("--")
in_glb = argv[idx + 1]
out_png = argv[idx + 2]

bpy.ops.wm.read_factory_settings(use_empty=True)
bpy.ops.import_scene.gltf(filepath=in_glb)

meshes = [o for o in bpy.context.scene.objects if o.type == "MESH"]
if not meshes:
    raise SystemExit("No mesh objects imported")

mins = Vector((1e9, 1e9, 1e9))
maxs = Vector((-1e9, -1e9, -1e9))
for obj in meshes:
    for corner in obj.bound_box:
        p = obj.matrix_world @ Vector(corner)
        mins.x = min(mins.x, p.x)
        mins.y = min(mins.y, p.y)
        mins.z = min(mins.z, p.z)
        maxs.x = max(maxs.x, p.x)
        maxs.y = max(maxs.y, p.y)
        maxs.z = max(maxs.z, p.z)

center = (mins + maxs) * 0.5
size = maxs - mins
extent = max(size.x, size.y, size.z, 0.01)

# Note: Blender glTF importer maps glTF (+X, +Y up, +Z front) -> Blender (+X, -Y front, +Z up)
print(
    f"GLB_BOUNDS gltf_W={size.x:.3f} gltf_H={size.z:.3f} gltf_D={size.y:.3f} "
    f"gltf_min=({mins.x:.3f},{mins.z:.3f},{-maxs.y:.3f}) gltf_max=({maxs.x:.3f},{maxs.z:.3f},{-mins.y:.3f})"
)

scene = bpy.context.scene
scene.render.engine = "BLENDER_EEVEE_NEXT" if "BLENDER_EEVEE_NEXT" in bpy.types.RenderSettings.bl_rna.properties["engine"].enum_items else "BLENDER_EEVEE"
scene.render.resolution_x = 512
scene.render.resolution_y = 512
scene.render.image_settings.file_format = "PNG"

world = bpy.data.worlds.new("W")
scene.world = world
world.use_nodes = True
bg = world.node_tree.nodes.get("Background")
if bg:
    bg.inputs[0].default_value = (0.85, 0.84, 0.82, 1.0)
    bg.inputs[1].default_value = 1.0

for loc, energy in [((4, -4, 5), 4.0), ((-4, 4, 3), 2.0)]:
    ldata = bpy.data.lights.new("Sun", type="SUN")
    ldata.energy = energy
    lobj = bpy.data.objects.new("Sun", ldata)
    lobj.location = loc
    lobj.rotation_euler = (center - Vector(loc)).to_track_quat("-Z", "Y").to_euler()
    scene.collection.objects.link(lobj)

cam_data = bpy.data.cameras.new("Cam")
cam_data.type = "ORTHO"
cam_data.ortho_scale = extent * 1.45
cam_obj = bpy.data.objects.new("Cam", cam_data)
scene.collection.objects.link(cam_obj)
scene.camera = cam_obj

# Camera positioned on glTF +Z (Blender -Y), looking toward origin => shows glTF front (+Z facing camera, +X to right)
views = [
    ("front_pZ", Vector((0, -extent * 3, 0))),
    ("right_pX", Vector((extent * 3, 0, 0))),
    ("iso", Vector((extent * 2.2, -extent * 2.2, extent * 1.8))),
    ("top", Vector((0, -0.001, extent * 3))),
]

for idx_v, (label, offset) in enumerate(views):
    cam_obj.location = center + offset
    cam_obj.rotation_euler = (center - cam_obj.location).to_track_quat("-Z", "Y").to_euler()
    scene.render.filepath = f"{out_png}.{idx_v}_{label}.png"
    bpy.ops.render.render(write_still=True)
print("Saved preview tiles:", out_png)
