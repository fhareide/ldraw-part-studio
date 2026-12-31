struct Uniforms {
    view_proj: mat4x4<f32>,
    // w = 1: where the eye is. w = 0 (orthographic): the way towards it, the
    // same from everywhere.
    eye: vec4<f32>,
    light: vec4<f32>,
    // x: BFC view (1 = all its colours, 2 = back faces red, front faces as they are), y: unused, z: lighting (1 = on)
    params: vec4<f32>,
    highlight: vec4<f32>,
    // x, y: view size in pixels, z: line width in pixels, w: show every conditional line
    view: vec4<f32>,
    // Conditional lines: rgb, and a = 1 to draw them all in this colour.
    cond: vec4<f32>,
    // Edge lines: the same.
    edge: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: Uniforms;

struct TriIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
    @location(3) flags: u32,
};

struct TriOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
    @location(3) @interpolate(flat) flags: u32,
};

fn towards_eye(world: vec3<f32>) -> vec3<f32> {
    return normalize(u.eye.xyz - world * u.eye.w);
}

@vertex
fn vs_tri(v: TriIn) -> TriOut {
    var o: TriOut;
    o.clip = u.view_proj * vec4<f32>(v.pos, 1.0);
    o.world = v.pos;
    o.normal = v.normal;
    o.color = v.color;
    o.flags = v.flags;
    return o;
}

@fragment
fn fs_tri(i: TriOut) -> @location(0) vec4<f32> {
    let to_eye = towards_eye(i.world);
    var n = normalize(i.normal);
    // The stored normal points to the front (CCW) side of certified
    // triangles. Smoothed, it bends near an outline and can point away from
    // the eye on a face seen from the front, so which side is seen is judged
    // from the face's own plane, turned to the side the stored normal is on.
    let g = cross(dpdx(i.world), dpdy(i.world));
    let gl = length(g);
    var face = n;
    if (gl > 1e-12) {
        face = g / gl * select(-1.0, 1.0, dot(g, n) >= 0.0);
    }
    let front = dot(face, to_eye) >= 0.0;
    if (!front) {
        n = -n;
    }
    var base = i.color;
    if (u.params.x > 0.5) {
        // BFC colours keep the face's own alpha: a dimmed or X-ray face
        // stays see-through, as it is drawn without writing depth.
        if ((i.flags & 1u) == 1u) {
            if (!front) {
                base = vec4<f32>(0.85, 0.2, 0.2, i.color.a);
            } else if (u.params.x < 1.5) {
                base = vec4<f32>(0.25, 0.75, 0.3, i.color.a);
            }
        } else {
            base = vec4<f32>(0.35, 0.45, 0.85, i.color.a);
        }
    }
    let key = max(dot(n, normalize(u.light.xyz)), 0.0);
    let head = max(dot(n, to_eye), 0.0);
    let shade = select(1.0, 0.35 + 0.4 * key + 0.3 * head, u.params.z > 0.5);
    return vec4<f32>(min(base.rgb * shade, vec3<f32>(1.0)), base.a);
}

// Selected faces where they can be seen: the highlight, shaded by how the
// face turns to the eye so the shape still reads through it.
@fragment
fn fs_overlay(i: TriOut) -> @location(0) vec4<f32> {
    let to_eye = towards_eye(i.world);
    let g = cross(dpdx(i.world), dpdy(i.world));
    let gl = length(g);
    var facing = 1.0;
    if (gl > 1e-12) {
        facing = abs(dot(g / gl, to_eye));
    }
    let shade = 0.55 + 0.45 * facing;
    return vec4<f32>(u.highlight.rgb * shade, u.highlight.a);
}

// Selected faces behind others: a faint tint, so what is in front is not
// taken for part of the selection.
@fragment
fn fs_overlay_hidden(i: TriOut) -> @location(0) vec4<f32> {
    return vec4<f32>(u.highlight.rgb, u.highlight.a * 0.22);
}

// Lines are drawn as screen-space quads (6 vertices per line instance), so
// they can be wider than one pixel on every platform.
//
// kind 0: edge line; 3: face wire (thin); 1: conditional line, shown only when its two control
// points project to the same side of it (as LDraw specifies); 2: highlight.
struct LineIn {
    @location(0) a: vec3<f32>,
    @location(1) b: vec3<f32>,
    @location(2) c: vec3<f32>,
    @location(3) d: vec3<f32>,
    @location(4) color: vec4<f32>,
    @location(5) kind: u32,
};

struct LineOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec4<f32>,
    // The line's middle (not its widened sides) in pixels, for fs_line_front.
    @location(1) @interpolate(linear) center: vec2<f32>,
};

// The faces' depth, for lines drawn in front of the faces they lie on.
@group(1) @binding(0) var scene_depth: texture_depth_multisampled_2d;

fn hidden_line() -> LineOut {
    var o: LineOut;
    o.clip = vec4<f32>(0.0, 0.0, 0.0, 0.0);
    o.color = vec4<f32>(0.0);
    return o;
}

// The depth of a line end, lifted towards the eye by about 1.5 pixels' worth
// of world distance, so lines on faces win without pushing the faces back.
// (A slope-scaled bias on the faces grew without bound at grazing angles and
// let faces behind show through the front ones.) Returned as clip z for the
// unlifted point's w, so the line stays where it is on screen.
fn lifted_z(world: vec3<f32>, clip: vec4<f32>) -> f32 {
    let p11 = length(vec3<f32>(u.view_proj[0].y, u.view_proj[1].y, u.view_proj[2].y));
    let per_px = 2.0 * clip.w / (max(u.view.y, 1.0) * max(p11, 1e-6));
    var d = 1e30;
    if (u.eye.w > 0.5) {
        d = length(u.eye.xyz - world);
        if (d < 1e-6) {
            return clip.z;
        }
    }
    // Enough for faces the line lies on, seen steeply, at the line's middle pixel.
    let lift = min(per_px * 3.0, d * 0.5);
    let c = u.view_proj * vec4<f32>(world + towards_eye(world) * lift, 1.0);
    if (c.w <= 1e-6) {
        return clip.z;
    }
    // Not past the near plane, where it would be cut off.
    return max(c.z / c.w * clip.w, 0.0);
}

// The part of a line in front of the camera and not far outside the view, as
// fractions of its length (none: the first is the larger). An end behind the
// camera has no place on screen, and one far outside is too coarse.
fn line_in_view(a: vec4<f32>, b: vec4<f32>) -> vec2<f32> {
    let k = 2.0;
    let da = array<f32, 5>(a.z, k * a.w + a.x, k * a.w - a.x, k * a.w + a.y, k * a.w - a.y);
    let db = array<f32, 5>(b.z, k * b.w + b.x, k * b.w - b.x, k * b.w + b.y, k * b.w - b.y);
    var t = vec2<f32>(0.0, 1.0);
    for (var i = 0; i < 5; i++) {
        let fa = da[i];
        let fb = db[i];
        if (fa < 0.0 && fb < 0.0) {
            return vec2<f32>(1.0, 0.0);
        }
        if (fa < 0.0) {
            t.x = max(t.x, fa / (fa - fb));
        } else if (fb < 0.0) {
            t.y = min(t.y, fa / (fa - fb));
        }
    }
    return t;
}

// Which side of the line on screen a control point is on (`n` is across the
// line, `p` on it). Behind the camera the picture of a point is mirrored.
fn side_of(n: vec2<f32>, p: vec2<f32>, c: vec4<f32>) -> f32 {
    if (abs(c.w) < 1e-6) {
        return dot(n, c.xy);
    }
    return dot(n, c.xy / c.w - p) * sign(c.w);
}

@vertex
fn vs_line(v: LineIn, @builtin(vertex_index) vi: u32) -> LineOut {
    var ca = u.view_proj * vec4<f32>(v.a, 1.0);
    var cb = u.view_proj * vec4<f32>(v.b, 1.0);
    let part = line_in_view(ca, cb);
    if (part.x >= part.y) {
        return hidden_line();
    }
    let wa = mix(v.a, v.b, part.x);
    let wb = mix(v.a, v.b, part.y);
    let whole = ca;
    ca = mix(whole, cb, part.x);
    cb = mix(whole, cb, part.y);
    // 4 and 5 are 0 and 1 with a colour of their own in the file.
    let coloured = v.kind >= 4u;
    let kind = select(v.kind, v.kind - 4u, coloured);
    if (ca.w <= 1e-6 || cb.w <= 1e-6) {
        return hidden_line();
    }
    let pa = ca.xy / ca.w;
    let pb = cb.xy / cb.w;
    if (kind == 1u && u.view.w < 0.5) {
        let cc = u.view_proj * vec4<f32>(v.c, 1.0);
        let cd = u.view_proj * vec4<f32>(v.d, 1.0);
        let n = vec2<f32>(pa.y - pb.y, pb.x - pa.x);
        // Zero counts as shown, like LDPartEditor.
        if (side_of(n, pa, cc) * side_of(n, pa, cd) < 0.0) {
            return hidden_line();
        }
    }
    let half_vp = max(u.view.xy * 0.5, vec2<f32>(1.0));
    var dir = (pb - pa) * half_vp;
    let len = length(dir);
    dir = select(vec2<f32>(1.0, 0.0), dir / len, len > 1e-6);
    let nrm = vec2<f32>(-dir.y, dir.x);
    // Two triangles: (0,-) (1,-) (1,+)  (0,-) (1,+) (0,+)
    let ends = array<f32, 6>(0.0, 1.0, 1.0, 0.0, 1.0, 0.0);
    let sides = array<f32, 6>(-1.0, -1.0, 1.0, -1.0, 1.0, 1.0);
    let end = ends[vi];
    let side = sides[vi];
    // Highlights are wider; face wires (kind 3) are hairlines.
    // params.y and params.w are the thickness of edge and conditional lines,
    // also wider in the select modes that pick them.
    let kind_scale = select(select(1.0, u.params.w, kind == 1u), u.params.y, kind == 0u);
    let width = select(u.view.z * select(kind_scale, 1.8, kind == 2u), max(u.view.z * 0.5, 1.0), kind == 3u);
    var p = select(ca, cb, end > 0.5);
    p.z = select(lifted_z(wa, ca), lifted_z(wb, cb), end > 0.5);
    // Widen sideways and extend the ends by half the width, so joints close.
    let off = (nrm * side + dir * (end * 2.0 - 1.0)) * width * 0.5;
    p = vec4<f32>(p.xy + off / half_vp * p.w, p.z, p.w);
    var o: LineOut;
    o.clip = p;
    let mid = select(pa, pb, end > 0.5);
    o.center = vec2<f32>((mid.x * 0.5 + 0.5) * u.view.x, (0.5 - mid.y * 0.5) * u.view.y);
    // Conditional lines may have a colour of their own (keeping any fading).
    // A line with its own colour in the file keeps it, but for conditional
    // lines while all of them are shown.
    let own = kind == 1u && u.cond.a > 0.5 && (!coloured || u.view.w > 0.5);
    let own_edge = kind == 0u && u.edge.a > 0.5 && !coloured;
    o.color = select(select(v.color, vec4<f32>(u.cond.rgb, v.color.a), own), vec4<f32>(u.edge.rgb, v.color.a), own_edge);
    return o;
}

@fragment
fn fs_line(i: LineOut) -> @location(0) vec4<f32> {
    return i.color;
}

// The nearest of a pixel's samples: on an outline some samples are
// background, and a hidden line just inside it must stay hidden.
fn nearest_depth(p: vec2<i32>) -> f32 {
    let size = vec2<i32>(textureDimensions(scene_depth));
    let q = clamp(p, vec2<i32>(0, 0), size - vec2<i32>(1, 1));
    var d = 1.0;
    let n = i32(textureNumSamples(scene_depth));
    for (var k = 0; k < n; k++) {
        d = min(d, textureLoad(scene_depth, q, k));
    }
    return d;
}

// How much the scene's depth changes from one pixel to the next here. Each
// way takes the smaller step of its two sides, so an outline (a jump on one
// side only) does not count, while a face seen at a glancing angle does.
fn depth_slope(p: vec2<i32>, d: f32) -> f32 {
    let gx = min(abs(nearest_depth(p + vec2<i32>(1, 0)) - d), abs(d - nearest_depth(p - vec2<i32>(1, 0))));
    let gy = min(abs(nearest_depth(p + vec2<i32>(0, 1)) - d), abs(d - nearest_depth(p - vec2<i32>(0, 1))));
    return max(gx, gy);
}

// A line is hidden only where the faces at its middle pixel are in front of
// it, so the faces it lies on never cut into its width, however steeply they
// are seen; lines behind other faces stay hidden. A face seen at a glancing
// angle changes depth a lot within the pixel, so up to a pixel and a half of
// its slope is allowed too.
@fragment
fn fs_line_front(i: LineOut) -> @location(0) vec4<f32> {
    let px = vec2<i32>(floor(i.center));
    let d = nearest_depth(px);
    if (i.clip.z > d + 1.5 * depth_slope(px, d)) {
        discard;
    }
    return i.color;
}