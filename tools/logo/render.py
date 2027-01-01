"""The loomwm mark in three dimensions: three windows, one of them lit.

Usage (Blender as a Python module, `pip install bpy`): render.py OUT.png [size] [samples] [part]
`part` is left, lit or right: only that pane is seen, still lit by the others.
"""
import bpy, math, sys
from mathutils import Vector

out, size, samples = sys.argv[1], int(sys.argv[2]) if len(sys.argv) > 2 else 512, int(sys.argv[3]) if len(sys.argv) > 3 else 64
part = sys.argv[4] if len(sys.argv) > 4 else ""

bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene

def material(name, build):
    m = bpy.data.materials.new(name); m.use_nodes = True
    n = m.node_tree; n.nodes.clear()
    end = n.nodes.new("ShaderNodeOutputMaterial")
    n.links.new(build(n).outputs[0], end.inputs[0])
    return m

def glass(n):
    b = n.nodes.new("ShaderNodeBsdfPrincipled")
    b.inputs["Base Color"].default_value = (0.42, 0.56, 0.86, 1)
    b.inputs["Roughness"].default_value = 0.16
    b.inputs["IOR"].default_value = 1.46
    b.inputs["Transmission Weight"].default_value = 0.93
    b.inputs["Coat Weight"].default_value = 1.0
    b.inputs["Coat Roughness"].default_value = 0.03
    return b

def amber_glass(n):
    b = n.nodes.new("ShaderNodeBsdfPrincipled")
    b.inputs["Base Color"].default_value = (1.0, 0.64, 0.30, 1)
    b.inputs["Roughness"].default_value = 0.10
    b.inputs["IOR"].default_value = 1.38
    b.inputs["Transmission Weight"].default_value = 0.80
    b.inputs["Emission Color"].default_value = (1.0, 0.42, 0.10, 1)
    b.inputs["Emission Strength"].default_value = 0.14
    b.inputs["Coat Weight"].default_value = 1.0
    b.inputs["Coat Roughness"].default_value = 0.02
    return b

def lit(n):
    """A window with somebody home: a lamp high up inside, warmer towards the sill."""
    coord = n.nodes.new("ShaderNodeTexCoord"); sep = n.nodes.new("ShaderNodeSeparateXYZ")
    ramp = n.nodes.new("ShaderNodeValToRGB"); emit = n.nodes.new("ShaderNodeEmission")
    coat = n.nodes.new("ShaderNodeBsdfPrincipled"); add = n.nodes.new("ShaderNodeAddShader")
    far = n.nodes.new("ShaderNodeVectorMath"); far.operation = "DISTANCE"
    squash = n.nodes.new("ShaderNodeVectorMath"); squash.operation = "MULTIPLY"
    squash.inputs[1].default_value = (0.62, 0.0, 1.0); far.inputs[1].default_value = (0.26, 0.0, 0.88)
    n.links.new(coord.outputs["Generated"], squash.inputs[0]); n.links.new(squash.outputs[0], far.inputs[0])
    n.links.new(far.outputs["Value"], ramp.inputs[0])
    e = ramp.color_ramp.elements
    e[0].color = (1.0, 0.90, 0.70, 1); e[0].position = 0.0
    e[1].color = (0.80, 0.075, 0.012, 1); e[1].position = 0.96
    for at, color in ((0.28, (1.0, 0.68, 0.30, 1)), (0.60, (1.0, 0.33, 0.065, 1))):
        m = e.new(at); m.color = color
    n.links.new(ramp.outputs[0], emit.inputs[0]); 
    # What you see is a lamp behind glass; what it throws on its neighbours is much stronger.
    path = n.nodes.new("ShaderNodeLightPath"); power = n.nodes.new("ShaderNodeMapRange")
    power.inputs["To Min"].default_value = 5.0; power.inputs["To Max"].default_value = 1.02
    seen = n.nodes.new("ShaderNodeMath"); seen.operation = "LESS_THAN"; seen.inputs[1].default_value = 2.5
    n.links.new(path.outputs["Ray Depth"], seen.inputs[0]); n.links.new(seen.outputs[0], power.inputs["Value"])
    n.links.new(power.outputs["Result"], emit.inputs[1])
    coat.inputs["Base Color"].default_value = (0.35, 0.12, 0.04, 1); coat.inputs["Roughness"].default_value = 0.20
    coat.inputs["Coat Weight"].default_value = 1.0
    n.links.new(emit.outputs[0], add.inputs[0]); n.links.new(coat.outputs[0], add.inputs[1])
    return add

def pane(name, w, h, depth, radius, mat):
    """A thick pane with round corners and softened edges, standing up and facing the camera (-Y)."""
    curve = bpy.data.curves.new(name, "CURVE"); curve.dimensions = "2D"; curve.fill_mode = "BOTH"
    s = curve.splines.new("POLY"); pts = []
    # A superellipse corner leaves the straight edge earlier than a circle and reads softer.
    n, e = 3.0, radius * 1.45
    for cx, cy, a0 in ((w/2-e, h/2-e, 0), (-w/2+e, h/2-e, 90), (-w/2+e, -h/2+e, 180), (w/2-e, -h/2+e, 270)):
        for i in range(25):
            a = math.radians(a0 + i * 90 / 24); c, t = math.cos(a), math.sin(a)
            pts.append((cx + e * math.copysign(abs(c) ** (2/n), c), cy + e * math.copysign(abs(t) ** (2/n), t)))
    s.points.add(len(pts) - 1)
    for p, (x, y) in zip(s.points, pts): p.co = (x, y, 0, 1)
    s.use_cyclic_u = True
    curve.extrude = depth / 2 - 0.045; curve.bevel_depth = 0.045; curve.bevel_resolution = 8
    ob = bpy.data.objects.new(name, curve); scene.collection.objects.link(ob)
    ob.data.materials.append(mat); ob.rotation_euler = (math.radians(90), 0, 0)
    bpy.context.view_layer.objects.active = ob; ob.select_set(True)
    bpy.ops.object.convert(target="MESH"); ob = bpy.context.object
    bpy.ops.object.transform_apply(rotation=True); bpy.ops.object.shade_smooth(); ob.select_set(False)
    return ob

side = material("glass", glass); light = material("lit", lit)
mid = pane("lit", 1.12, 2.16, 0.26, 0.23, light)
# The light sits inside a thicker pane of amber glass, which gives it depth and a bright edge.
mid.scale = (0.91, 0.62, 0.955)
shell = pane("shell", 1.16, 2.20, 0.30, 0.25, material("amber", amber_glass))
for sign in (-1, 1):
    p = pane("side", 1.02, 1.92, 0.22, 0.21, side)
    p.rotation_euler = (0, 0, math.radians(-44 * sign)); p.location = (1.0 * sign, 0.42, 0)
    p.visible_camera = part in ("", "left" if sign < 0 else "right")
mid.visible_camera = shell.visible_camera = part in ("", "lit")

def area(at, aim, energy, size_, color):
    d = bpy.data.lights.new("area", "AREA"); d.energy = energy; d.size = size_; d.color = color
    o = bpy.data.objects.new("area", d); o.location = at; scene.collection.objects.link(o)
    o.rotation_euler = (Vector(aim) - Vector(at)).to_track_quat("-Z", "Y").to_euler()

area((-3.4, -2.6, 3.6), (0, 0, 0), 260, 2.4, (0.72, 0.83, 1.0))
area((3.8, -1.4, 2.2), (0, 0, 0), 150, 1.6, (0.78, 0.86, 1.0))
area((0, 2.8, 2.6), (0, 0, 0.3), 220, 2.6, (0.85, 0.90, 1.0))
area((0, -2.4, -2.6), (0, 0, 0), 30, 2.0, (1.0, 0.8, 0.6))

w = bpy.data.worlds.new("w"); scene.world = w; w.use_nodes = True
w.node_tree.nodes["Background"].inputs[0].default_value = (0.30, 0.38, 0.55, 1); w.node_tree.nodes["Background"].inputs[1].default_value = 0.55

cam = bpy.data.cameras.new("c"); cam.lens = 88; co = bpy.data.objects.new("c", cam); scene.collection.objects.link(co)
co.location = (0, -7.6, 0.62); co.rotation_euler = (Vector((0, 0, 0.0)) - co.location).to_track_quat("-Z", "Y").to_euler(); scene.camera = co

r = scene.render; r.engine = "CYCLES"; r.film_transparent = True; r.resolution_x = r.resolution_y = size
r.image_settings.file_format = "PNG"; r.image_settings.color_mode = "RGBA"; r.image_settings.color_depth = "16"; r.filepath = out
c = scene.cycles; c.samples = samples; c.use_denoising = True; c.film_transparent_glass = True; c.max_bounces = 14; c.transmission_bounces = 12; c.device = "CPU"
scene.view_settings.view_transform = "Standard"; scene.view_settings.look = "None"
r.threads_mode = "FIXED"; r.threads = 5
bpy.ops.render.render(write_still=True)
