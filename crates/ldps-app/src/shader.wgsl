struct Uniforms {
    view_proj: mat4x4<f32>,
    eye: vec4<f32>,
    light: vec4<f32>,
    // x: BFC view (1 = on), y: highlight alpha, z: lighting (1 = on)
    params: vec4<f32>,
    highlight: vec4<f32>,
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
    let to_eye = normalize(u.eye.xyz - i.world);
    var n = normalize(i.normal);
    // The stored normal points to the front (CCW) side of certified triangles.
    let front = dot(n, to_eye) >= 0.0;
    if (!front) {
        n = -n;
    }
    var base = i.color;
    if (u.params.x > 0.5) {
        if ((i.flags & 1u) == 1u) {
            base = select(vec4<f32>(0.85, 0.2, 0.2, 1.0), vec4<f32>(0.25, 0.75, 0.3, 1.0), front);
        } else {
            base = vec4<f32>(0.35, 0.45, 0.85, 1.0);
        }
    }
    let key = max(dot(n, normalize(u.light.xyz)), 0.0);
    let head = max(dot(n, to_eye), 0.0);
    let shade = 0.35 + 0.4 * key + 0.3 * head;
    return vec4<f32>(min(base.rgb * shade, vec3<f32>(1.0)), base.a);
}

@fragment
fn fs_overlay(i: TriOut) -> @location(0) vec4<f32> {
    return u.highlight;
}

struct LineIn {
    @location(0) pos: vec3<f32>,
    @location(1) color: vec4<f32>,
};

struct LineOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs_line(v: LineIn) -> LineOut {
    var o: LineOut;
    o.clip = u.view_proj * vec4<f32>(v.pos, 1.0);
    o.color = v.color;
    return o;
}

@fragment
fn fs_line(i: LineOut) -> @location(0) vec4<f32> {
    return i.color;
}
