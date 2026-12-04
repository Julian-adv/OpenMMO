"""Build the winter event's snowmen into client/public/models/objects/.

Run: blender -b --factory-startup -P tools/make_snowmen.py -- <out_dir> [preview.png]

Three snowmen built from primitives and painted with vertex colours: a tall one in
a top hat, one in an upturned bucket, and a small one in a knit cap. Each stands
on a heap of snow so it still reads as built from snow when the ground is bare.
Each also has a melting version for when the game is out of winter: lower, leaning
and drooping, in a puddle of its own meltwater.
The front is -Y, the game's +Z. See doc/assets/props.md.
"""

import math
import random
import sys

import bmesh
import bpy
from mathutils import Matrix, Vector, noise

args = sys.argv[sys.argv.index("--") + 1 :]
out_dir = args[0]
preview = args[1] if len(args) > 1 else None

SNOW = "#e3e9ef"
SNOW_SHADE = "#b9c6d6"
COAL = "#211f1f"
CARROT = "#df6a24"
CARROT_TIP = "#f2994a"
TWIG = "#5b3c22"
IVORY = "#f1ebde"
HOLLY = "#2c6b34"
BERRY = "#c0222c"
WET_SNOW = "#d9e0e8"
WET_SHADE = "#8ba0b6"
MELT_WATER = "#5d7286"
MELT_EDGE = "#8293a3"

# Balls from the ground up: (radius, height / width).
# Arms: (side, up, forward) direction of each, from the middle ball's sides.
SNOWMEN = {
    "snowman_tophat": {
        "balls": ((0.46, 0.9), (0.34, 0.92), (0.25, 1.0)),
        "scarf": ("#b52532", IVORY),
        "hat": "top",
        "arms": ((1, 0.6, -0.1), (-1, 0.35, 0.05)),
        "heap": 0.82,
        "seed": 1,
    },
    "snowman_bucket": {
        "balls": ((0.5, 0.86), (0.35, 0.9), (0.24, 1.0)),
        "scarf": ("#2d7448", IVORY),
        "hat": "bucket",
        "arms": ((1, 0.15, 0.1), (-1, 0.2, -0.05)),
        "heap": 0.86,
        "seed": 2,
    },
    "snowman_small": {
        "balls": ((0.31, 0.9), (0.21, 1.0)),
        "scarf": ("#e6ab2e", "#c0362c"),
        "hat": "beanie",
        "arms": ((1, 1.4, -0.15), (-1, 0.3, 0.1)),
        "heap": 0.6,
        "seed": 3,
    },
}

# Share of two touching balls' heights that overlap.
STACK = 0.84
# Depth the bottom ball sinks into its heap.
SINK = 0.08


def linear(hex_color):
    channels = [int(hex_color[i : i + 2], 16) / 255 for i in (1, 3, 5)]
    return Vector([c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4 for c in channels])


def rgba(color):
    return (*color, 1.0)


class Figure:
    def __init__(self, seed):
        self.mesh = bmesh.new()
        self.paint = self.mesh.verts.layers.float_color.new("Color")
        self.rng = random.Random(seed)
        self.seed = seed

    def tint(self, verts, color):
        value = rgba(linear(color))
        for vert in verts:
            vert[self.paint] = value

    def smooth(self, verts):
        # Caps of cylinders stay flat; everything else is shaded smooth.
        for face in {f for v in verts for f in v.link_faces}:
            face.smooth = len(face.verts) <= 4

    def lump(self, centre, radius, height, segments=(20, 12), roughness=0.035, shade=True, colors=(SNOW, SNOW_SHADE)):
        """A ball of packed snow."""
        made = bmesh.ops.create_uvsphere(
            self.mesh,
            u_segments=segments[0],
            v_segments=segments[1],
            radius=radius,
            matrix=Matrix.Translation(centre) @ Matrix.Diagonal((1, 1, height, 1)),
        )["verts"]
        offset = Vector((self.seed * 7.3, self.seed * 3.1, self.rng.uniform(0, 50)))
        snow, under = linear(colors[0]), linear(colors[1])
        for vert in made:
            normal = (vert.co - centre).normalized()
            bump = noise.noise(vert.co * 4.0 + offset) + 0.35 * noise.noise(vert.co * 11.0 + offset)
            vert.co += normal * bump * radius * roughness
            if shade:
                t = max(0.0, -normal.z) * 0.55 + 0.08 * (noise.noise(vert.co * 6.0 + offset) + 1)
                vert[self.paint] = rgba(snow.lerp(under, min(t, 1.0)))
        self.smooth(made)
        return made

    def ball(self, centre, radius, color, squash=(1, 1, 1), segments=(8, 5)):
        made = bmesh.ops.create_uvsphere(
            self.mesh,
            u_segments=segments[0],
            v_segments=segments[1],
            radius=radius,
            matrix=Matrix.Translation(centre) @ Matrix.Diagonal((*squash, 1)),
        )["verts"]
        self.tint(made, color)
        self.smooth(made)
        return made

    def rod(self, start, end, radius_start, radius_end, color, segments=7):
        """A tapered cylinder from `start` to `end`."""
        axis = end - start
        made = bmesh.ops.create_cone(
            self.mesh,
            cap_ends=True,
            segments=segments,
            radius1=radius_start,
            radius2=radius_end,
            depth=axis.length,
        )["verts"]
        turn = axis.to_track_quat("Z", "Y").to_matrix().to_4x4()
        bmesh.ops.transform(
            self.mesh, verts=made, matrix=Matrix.Translation((start + end) / 2) @ turn
        )
        self.tint(made, color)
        self.smooth(made)
        return made

    def ring(self, centre, radius, tube, colors, stretch=1.0, sides=24, tube_sides=6, wobble=0.0):
        """A torus round the Z axis; `colors` alternate along it in stripes of three segments."""
        rings = []
        for i in range(sides):
            angle = i * math.tau / sides
            out = Vector((math.cos(angle), math.sin(angle), 0))
            lift = wobble * math.sin(angle * 2 + 0.6)
            color = rgba(linear(colors[(i // 3) % len(colors)]))
            ring = []
            for j in range(tube_sides):
                theta = j * math.tau / tube_sides
                point = centre + out * (radius + tube * math.cos(theta))
                point.z += tube * stretch * math.sin(theta) + lift
                vert = self.mesh.verts.new(point)
                vert[self.paint] = color
                ring.append(vert)
            rings.append(ring)
        for i in range(sides):
            a, b = rings[i], rings[(i + 1) % sides]
            for j in range(tube_sides):
                k = (j + 1) % tube_sides
                self.mesh.faces.new((a[j], b[j], b[k], a[k])).smooth = True
        return [v for ring in rings for v in ring]

    def strip(self, points, normals, across, width, thick, colors):
        """A flat band through `points`, lying on the surface whose outward normals are `normals`."""
        sections = []
        for point, normal, color in zip(points, normals, colors):
            color = rgba(linear(color))
            side = across * (width / 2)
            depth = normal * thick
            section = [
                self.mesh.verts.new(point - side),
                self.mesh.verts.new(point + side),
                self.mesh.verts.new(point + side + depth),
                self.mesh.verts.new(point - side + depth),
            ]
            for vert in section:
                vert[self.paint] = color
            sections.append(section)
        for a, b in zip(sections, sections[1:]):
            for j in range(4):
                k = (j + 1) % 4
                self.mesh.faces.new((a[j], b[j], b[k], a[k]))
        self.mesh.faces.new(list(reversed(sections[0])))
        self.mesh.faces.new(sections[-1])


def on_ball(centre, radius, height, yaw, pitch, lift=1.0):
    """Point on a ball at `yaw` from the front (-Y) toward +X and `pitch` up from its equator."""
    direction = Vector((math.sin(yaw) * math.cos(pitch), -math.cos(yaw) * math.cos(pitch), math.sin(pitch)))
    point = centre + Vector((direction.x * radius, direction.y * radius, direction.z * radius * height)) * lift
    return point, direction


def neck(lower, upper):
    """Height and radius of the narrowest point between two stacked balls."""
    (c1, r1, h1), (c2, r2, h2) = [(c.z, r, h) for c, r, h in (lower, upper)]

    def width(z):
        best = 0.0
        for c, r, h in ((c1, r1, h1), (c2, r2, h2)):
            t = (z - c) / (r * h)
            if abs(t) < 1:
                best = max(best, r * math.sqrt(1 - t * t))
        return best

    steps = [c1 + (c2 - c1) * i / 200 for i in range(201)]
    z = min(steps, key=width)
    return z, width(z)


def ragged(radius, sides, low, spread, offset, frequency):
    """Distance to the edge of a ragged round patch, one per side."""
    return [radius * (low + spread * (noise.noise(Vector((math.cos(a), math.sin(a), 0)) * frequency + offset) + 1) / 2)
            for a in (i * math.tau / sides for i in range(sides))]


def disc(fig, reach, rings, top, rise):
    """A fan of rings out to `reach`; `rise(point, share)` lifts each ring point."""
    sides = len(reach)
    centre = fig.mesh.verts.new((0, 0, top))
    grid = []
    for r in range(1, rings + 1):
        share = r / rings
        ring = []
        for i in range(sides):
            angle = i * math.tau / sides
            distance = reach[i] * share
            point = Vector((math.cos(angle) * distance, math.sin(angle) * distance, 0))
            rise(point, share)
            ring.append(fig.mesh.verts.new(point))
        grid.append(ring)
    for i in range(sides):
        fig.mesh.faces.new((centre, grid[0][i], grid[0][(i + 1) % sides])).smooth = True
    for inner, outer in zip(grid, grid[1:]):
        for i in range(sides):
            j = (i + 1) % sides
            fig.mesh.faces.new((inner[i], outer[i], outer[j], inner[j])).smooth = True
    return [centre, *[v for ring in grid for v in ring]]


def heap(fig, radius, colors=(SNOW, SNOW_SHADE)):
    """A low drift of snow the snowman stands in."""
    height = radius * 0.17
    sides, rings = 30, 5
    offset = Vector((fig.seed * 2.3, 1.7, 0))
    reach = ragged(radius, sides, 0.88, 0.22, offset, 1.6)

    def rise(point, share):
        point.z = height * (1 - share**2) ** 0.7 - 0.03 * share
        point.z += 0.025 * noise.noise(point * 5 + offset) * (1 - share * 0.5)

    made = disc(fig, reach, rings, height, rise)
    snow, under = linear(colors[0]), linear(colors[1])
    for vert in made:
        edge = math.hypot(vert.co.x, vert.co.y) / radius
        vert[fig.paint] = rgba(snow.lerp(under, 0.25 * edge**3 + 0.05 * (noise.noise(vert.co * 7) + 1)))
    # A few loose snowballs at the foot.
    for k in range(3):
        angle = fig.rng.uniform(0, math.tau)
        size = fig.rng.uniform(0.05, 0.085) * radius / 0.8
        distance = reach[int(angle / math.tau * sides) % sides] * fig.rng.uniform(0.72, 0.86)
        fig.lump(
            Vector((math.cos(angle) * distance, math.sin(angle) * distance, size * 0.6)),
            size,
            0.85,
            segments=(10, 6),
            roughness=0.08,
            colors=colors,
        )


def puddle(fig, radius):
    """A thin sheet of meltwater, darkest in the middle."""
    offset = Vector((fig.seed * 4.1, 2.9, 0))
    reach = ragged(radius, 30, 0.78, 0.38, offset, 1.9)

    def rise(point, share):
        point.z = 0.016 - 0.026 * share**2

    made = disc(fig, reach, 4, 0.016, rise)
    water, edge = linear(MELT_WATER), linear(MELT_EDGE)
    for vert in made:
        share = math.hypot(vert.co.x, vert.co.y) / radius
        vert[fig.paint] = rgba(water.lerp(edge, min(1.0, share**2 + 0.06 * (noise.noise(vert.co * 5) + 1))))


def arm(fig, root, direction, length, thickness):
    direction = direction.normalized()
    end = root + direction * length
    fig.rod(root, end, thickness, thickness * 0.55, TWIG, segments=6)
    # One twig off the stick and a forked tip.
    fork = root + direction * length * 0.62
    side = direction.cross(Vector((0, 0, 1)))
    if side.length < 0.1:
        side = Vector((1, 0, 0))
    side.normalize()
    up = (direction + Vector((0, 0, 0.9)) + side * 0.3).normalized()
    fig.rod(fork, fork + up * length * 0.3, thickness * 0.6, thickness * 0.35, TWIG, segments=5)
    for spread in (-0.55, 0.5):
        tip = (direction + side * spread + Vector((0, 0, 0.15))).normalized()
        fig.rod(end - direction * 0.01, end + tip * length * 0.16, thickness * 0.5, thickness * 0.3, TWIG, segments=5)


def face(fig, centre, radius, height, droop=0.0):
    scale = radius / 0.25
    for side in (-1, 1):
        point, normal = on_ball(centre, radius, height, side * 0.33, 0.27, 0.97)
        fig.ball(point, 0.036 * scale, COAL, (1, 1, 1.15))
    for i in range(5):
        yaw = (i - 2) * 0.2
        pitch = -0.27 + 0.11 * (yaw / 0.4) ** 2
        point, _ = on_ball(centre, radius, height, yaw, pitch, 0.99)
        fig.ball(point, 0.022 * scale, COAL)
    base, normal = on_ball(centre, radius, height, 0.06, 0.07, 0.86)
    aim = (normal + Vector((0.12, 0, -0.18 - droop))).normalized()
    nose = fig.rod(base, base + aim * 0.27 * scale, 0.05 * scale, 0.006 * scale, CARROT, segments=10)
    tip, root = linear(CARROT_TIP), linear(CARROT)
    for vert in nose:
        t = max(0.0, min(1.0, (vert.co - base).dot(aim) / (0.27 * scale)))
        vert[fig.paint] = rgba(root.lerp(tip, t))


def scarf(fig, lower, upper, colors):
    z, width = neck(lower, upper)
    tube = width * 0.2
    fig.ring(Vector((0, 0, z)), width + tube * 0.5, tube, colors, stretch=1.35, wobble=tube * 0.25)
    # The knot and a tail hanging down the front of the lower ball.
    centre, radius, height = lower
    knot, _ = on_ball(Vector((0, 0, z)), width + tube * 1.2, 1.0, 0.55, -0.1)
    fig.ball(knot, tube * 1.2, colors[0], (1, 0.8, 1.1))
    # Plain cloth down to a band of the second colour at the end.
    steps = (0, 0.15, 0.3, 0.45, 0.6, 0.74, 0.75, 0.84, 0.85, 1.0)
    shades = [colors[0]] * 6 + [colors[1]] * 2 + [colors[0]] * 2
    for yaw, drop, spread in ((0.55, 1.0, 0.0), (0.72, 0.68, 0.08)):
        points, normals = [], []
        top = math.asin(max(-1.0, min(1.0, (z - tube - centre.z) / (radius * height))))
        for t in steps:
            point, normal = on_ball(centre, radius, height, yaw + spread * t, top - drop * 0.9 * t, 1.01)
            points.append(point)
            normals.append(normal)
        across = Vector((math.cos(yaw), math.sin(yaw), 0))
        fig.strip(points, normals, across, radius * 0.36, tube * 0.35, shades)


def top_hat(fig, centre, radius):
    scale = radius / 0.25
    base = centre + Vector((0, 0, radius * 0.86))
    tilt = Matrix.Translation(base) @ Matrix.Rotation(0.16, 4, "Y") @ Matrix.Rotation(-0.06, 4, "X")
    made = []
    made += fig.rod(Vector((0, 0, 0)), Vector((0, 0, 0.024 * scale)), 0.27 * scale, 0.27 * scale, "#1d1b20", 24)
    made += fig.rod(Vector((0, 0, 0.01)), Vector((0, 0, 0.32 * scale)), 0.165 * scale, 0.18 * scale, "#1d1b20", 20)
    made += fig.rod(Vector((0, 0, 0.02 * scale)), Vector((0, 0, 0.075 * scale)), 0.172 * scale, 0.174 * scale, "#a51f2a", 20)
    for side in (-1, 1):
        made += fig.ball(Vector((side * 0.045 * scale, -0.17 * scale, 0.06 * scale)), 0.045 * scale, HOLLY, (1.3, 0.35, 0.6))
    for dx, dz in ((-0.012, 0.072), (0.016, 0.07), (0.002, 0.052)):
        made += fig.ball(Vector((dx * scale, -0.185 * scale, dz * scale)), 0.016 * scale, BERRY)
    bmesh.ops.transform(fig.mesh, verts=made, matrix=tilt)


def bucket(fig, centre, radius):
    scale = radius / 0.24
    base = centre + Vector((0, 0, radius * 0.7))
    tilt = Matrix.Translation(base) @ Matrix.Rotation(-0.24, 4, "Y") @ Matrix.Rotation(0.1, 4, "X")
    made = []
    made += fig.rod(Vector((0, 0, 0)), Vector((0, 0, 0.27 * scale)), 0.205 * scale, 0.155 * scale, "#87909a", 20)
    made += fig.rod(Vector((0, 0, -0.004)), Vector((0, 0, 0.028 * scale)), 0.212 * scale, 0.21 * scale, "#5d646d", 20)
    made += fig.rod(Vector((0, 0, 0.13 * scale)), Vector((0, 0, 0.155 * scale)), 0.185 * scale, 0.182 * scale, "#6c737c", 20)
    # The handle hangs down one side.
    points = [Vector((math.cos(a) * 0.2 * scale, 0, 0.05 * scale - math.sin(a) * 0.17 * scale))
              for a in (i * math.pi / 8 for i in range(9))]
    turn = Matrix.Rotation(0.5, 3, "Z")
    points = [turn @ p for p in points]
    for a, b in zip(points, points[1:]):
        made += fig.rod(a, b, 0.008 * scale, 0.008 * scale, "#4d535a", 5)
    bmesh.ops.transform(fig.mesh, verts=made, matrix=tilt)


def beanie(fig, centre, radius):
    tilt = Matrix.Translation(centre) @ Matrix.Rotation(0.18, 4, "Y") @ Matrix.Rotation(-0.1, 4, "X")
    cap_radius = radius * 1.07
    sides, rings, edge = 20, 6, 1.15
    made = []
    top = fig.mesh.verts.new((0, 0, cap_radius))
    made.append(top)
    grid = []
    for r in range(1, rings + 1):
        polar = edge * r / rings
        ring = []
        for i in range(sides):
            angle = i * math.tau / sides
            vert = fig.mesh.verts.new((
                math.cos(angle) * math.sin(polar) * cap_radius,
                math.sin(angle) * math.sin(polar) * cap_radius,
                math.cos(polar) * cap_radius,
            ))
            ring.append(vert)
        grid.append(ring)
        made += ring
    for i in range(sides):
        fig.mesh.faces.new((top, grid[0][i], grid[0][(i + 1) % sides])).smooth = True
    for inner, outer in zip(grid, grid[1:]):
        for i in range(sides):
            j = (i + 1) % sides
            fig.mesh.faces.new((inner[i], outer[i], outer[j], inner[j])).smooth = True
    blue = linear("#3463b0")
    stripe = linear(IVORY)
    for vert in made:
        polar = math.acos(max(-1.0, min(1.0, vert.co.z / cap_radius)))
        vert[fig.paint] = rgba(stripe if 0.55 < polar < 0.72 else blue)
    band_z = math.cos(edge) * cap_radius
    made += fig.ring(Vector((0, 0, band_z)), math.sin(edge) * cap_radius, radius * 0.1, (IVORY,), stretch=1.4, sides=24, tube_sides=6)
    pompom = fig.lump(Vector((0, 0, cap_radius + radius * 0.22)), radius * 0.3, 1.0, segments=(12, 8), roughness=0.12, shade=False)
    fig.tint(pompom, IVORY)
    made += pompom
    bmesh.ops.transform(fig.mesh, verts=made, matrix=tilt)


HATS = {"top": top_hat, "bucket": bucket, "beanie": beanie}


def slumped(spec):
    """The same snowman half melted: lower balls, a smaller heap and drooping arms."""
    count = len(spec["balls"])
    shrink = [(1.06, 0.72)] + [(0.86, 0.85)] * (count - 2) + [(0.82, 0.92)]
    return {
        **spec,
        "balls": tuple((r * s, h * t) for (r, h), (s, t) in zip(spec["balls"], shrink)),
        "arms": tuple((side, up * 0.25 - 0.45, forward) for side, up, forward in spec["arms"]),
        "heap": spec["heap"] * 0.72,
    }


def lean(fig, base, offset):
    """Bend everything above height `base` over, by `offset` at the top."""
    top = max(vert.co.z for vert in fig.mesh.verts)
    for vert in fig.mesh.verts:
        t = max(0.0, (vert.co.z - base) / (top - base))
        vert.co += offset * t * t


def build(name, spec, melting=False):
    """A snowman; `melting` slumps it, leans it over and stands it in its meltwater."""
    fig = Figure(spec["seed"])
    snow = (WET_SNOW, WET_SHADE) if melting else (SNOW, SNOW_SHADE)
    if melting:
        spec = slumped(spec)
        puddle(fig, spec["heap"] * 1.7)
    heap(fig, spec["heap"], snow)
    balls = []
    z = None
    for radius, height in spec["balls"]:
        half = radius * height
        z = half - SINK if z is None else z + (balls[-1][1] * balls[-1][2] + half) * STACK
        balls.append((Vector((0, 0, z)), radius, height))
        fig.lump(*balls[-1], colors=snow)
    head, body = balls[-1], balls[-2]
    face(fig, *head, droop=0.7 if melting else 0.0)
    scarf(fig, body, head, spec["scarf"])
    HATS[spec["hat"]](fig, head[0], head[1])
    centre, radius, height = body
    if len(balls) == 3:
        # A melting snowman has lost its middle button into the puddle.
        for pitch in (0.42,) if melting else (0.42, 0.08):
            point, _ = on_ball(centre, radius, height, -0.05, pitch, 0.99)
            fig.ball(point, 0.042, COAL, (1, 0.8, 1))
        point, _ = on_ball(*balls[0], -0.05, 0.62, 0.99)
        fig.ball(point, 0.042, COAL, (1, 0.8, 1))
        if melting:
            fig.ball(Vector((0.12, -spec["heap"] * 1.2, 0.025)), 0.042, COAL, (1, 0.85, 0.65))
    for side, up, forward in spec["arms"]:
        root, _ = on_ball(centre, radius, height, side * math.pi / 2, 0.22, 0.8)
        arm(fig, root, Vector((side, -forward, up)), radius * 1.75, radius * 0.07)
    if melting:
        bottom = balls[0]
        side = 1 if spec["seed"] % 2 else -1
        top = head[0].z + head[1]
        lean(fig, bottom[0].z + bottom[1] * bottom[2] * 0.5, Vector((0.2 * side, -0.06, -0.04)) * top)

    data = bpy.data.meshes.new(name)
    fig.mesh.normal_update()
    fig.mesh.to_mesh(data)
    fig.mesh.free()
    data.materials.append(MATERIAL)
    obj = bpy.data.objects.new(name, data)
    bpy.context.scene.collection.objects.link(obj)
    return obj


bpy.ops.wm.read_factory_settings(use_empty=True)

MATERIAL = bpy.data.materials.new("snowman")
MATERIAL.use_nodes = True
shader = next(n for n in MATERIAL.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
shader.inputs["Roughness"].default_value = 0.85
shader.inputs["Metallic"].default_value = 0.0
paint = MATERIAL.node_tree.nodes.new("ShaderNodeVertexColor")
paint.layer_name = "Color"
MATERIAL.node_tree.links.new(paint.outputs["Color"], shader.inputs["Base Color"])

built = {name: build(name, spec) for name, spec in SNOWMEN.items()}
built.update({f"{name}_melting": build(f"{name}_melting", spec, melting=True) for name, spec in SNOWMEN.items()})

for name, obj in built.items():
    bpy.ops.object.select_all(action="DESELECT")
    obj.select_set(True)
    bpy.context.view_layer.objects.active = obj
    bpy.ops.export_scene.gltf(
        filepath=f"{out_dir}/{name}.glb",
        export_format="GLB",
        export_yup=True,
        export_apply=True,
        export_animations=False,
        export_cameras=False,
        export_lights=False,
        use_selection=True,
    )
    low = Vector(tuple(min((obj.matrix_world @ Vector(c))[i] for c in obj.bound_box) for i in range(3)))
    high = Vector(tuple(max((obj.matrix_world @ Vector(c))[i] for c in obj.bound_box) for i in range(3)))
    triangles = sum(len(p.vertices) - 2 for p in obj.data.polygons)
    print("RESULT %s x=%.2f..%.2f y=%.2f..%.2f z=%.2f..%.2f tris=%d" % (
        name, low.x, high.x, low.y, high.y, low.z, high.z, triangles))

if preview:
    scene = bpy.context.scene
    # The game camera: orthographic, from -X/+Z in game axes, 35.26 degrees down.
    right = Vector((1, -1, 0)).normalized()
    near = Vector((-1, -1, 0)).normalized()
    for i, obj in enumerate(built.values()):
        obj.location = right * (i % 3 - 1) * 1.7 + near * (i // 3) * 2.2
        obj.rotation_euler = (0, 0, math.radians(-45))
    stand_in = bpy.data.meshes.new("player")
    capsule = bmesh.new()
    bmesh.ops.create_cone(capsule, cap_ends=True, segments=12, radius1=0.25, radius2=0.2, depth=1.9,
                          matrix=Matrix.Translation((0, 0, 0.95)))
    capsule.to_mesh(stand_in)
    capsule.free()
    player = bpy.data.objects.new("player", stand_in)
    player.location = right * 2.9
    scene.collection.objects.link(player)

    pitch = math.atan(1 / math.sqrt(2))
    back = Vector((-math.cos(pitch) / math.sqrt(2), -math.cos(pitch) / math.sqrt(2), math.sin(pitch)))
    aim = right * 0.6 + near * 1.1 + Vector((0, 0, 0.6))
    camera = bpy.data.objects.new("camera", bpy.data.cameras.new("camera"))
    camera.data.type = "ORTHO"
    camera.data.ortho_scale = 8.0
    camera.location = aim + back * 30
    camera.rotation_euler = (-back).to_track_quat("-Z", "Y").to_euler()
    scene.collection.objects.link(camera)
    scene.camera = camera
    sun = bpy.data.objects.new("sun", bpy.data.lights.new("sun", "SUN"))
    sun.data.energy = 3.0
    sun.rotation_euler = (math.radians(50), 0, math.radians(-30))
    scene.collection.objects.link(sun)
    world = bpy.data.worlds.new("world")
    world.use_nodes = True
    world.node_tree.nodes["Background"].inputs["Color"].default_value = (0.42, 0.45, 0.5, 1)
    world.node_tree.nodes["Background"].inputs["Strength"].default_value = 0.9
    scene.world = world
    ground = bpy.data.meshes.new("ground")
    plane = bmesh.new()
    bmesh.ops.create_grid(plane, x_segments=1, y_segments=1, size=12)
    plane.to_mesh(ground)
    plane.free()
    floor = bpy.data.objects.new("ground", ground)
    floor_material = bpy.data.materials.new("ground")
    floor_material.use_nodes = True
    floor_shader = next(n for n in floor_material.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
    floor_shader.inputs["Base Color"].default_value = (0.16, 0.2, 0.11, 1)
    ground.materials.append(floor_material)
    scene.collection.objects.link(floor)
    scene.render.engine = "BLENDER_EEVEE"
    scene.render.resolution_x = 1280
    scene.render.resolution_y = 900
    scene.render.filepath = preview
    bpy.ops.render.render(write_still=True)
