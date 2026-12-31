//! The 3D view: orbit camera, wgpu renderer drawing to an offscreen texture,
//! highlight of selected lines, and picking.

use bytemuck::{Pod, Zeroable};
use eframe::egui;
use egui_wgpu::wgpu;
use egui_wgpu::wgpu::util::DeviceExt;
use glam::{DMat4, DVec3, DVec4, Vec3};
use ldps_core::mesh::{CONTEXT, Mesh, OwnerRef, Winding};
use std::collections::{HashMap, HashSet};

const SAMPLES: u32 = 4;
const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct TriVertex {
    pos: [f32; 3],
    normal: [f32; 3],
    color: [u8; 4],
    flags: u32,
}

/// One line, drawn as a screen-space quad. `c` and `d` are the control
/// points of a conditional line (unused otherwise).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LineInst {
    a: [f32; 3],
    b: [f32; 3],
    c: [f32; 3],
    d: [f32; 3],
    color: [u8; 4],
    kind: u32,
}

const EDGE: u32 = 0;
const COND: u32 = 1;
const HIGHLIGHT: u32 = 2;
/// A thin outline of a face, drawn over shaded faces.
const FACE_WIRE: u32 = 3;
/// Added to [`EDGE`] and [`COND`] for a line with a colour of its own in the
/// file, which the colours from the settings leave alone.
const COLOURED: u32 = 4;

fn line_kind(kind: u32, coloured: bool) -> u32 {
    if coloured { kind + COLOURED } else { kind }
}

impl LineInst {
    fn new(p: [[f64; 3]; 2], color: [u8; 4], kind: u32) -> LineInst {
        let (a, b) = (f3(p[0]), f3(p[1]));
        LineInst { a, b, c: a, d: b, color, kind }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniforms {
    view_proj: [[f32; 4]; 4],
    eye: [f32; 4],
    light: [f32; 4],
    params: [f32; 4],
    highlight: [f32; 4],
    view: [f32; 4],
    cond: [f32; 4],
    edge: [f32; 4],
}

/// Right-handed view matrix (camera looks down its -Z).
pub(crate) fn look_at_rh(eye: DVec3, target: DVec3, up: DVec3) -> DMat4 {
    let f = (target - eye).normalize();
    let s = f.cross(up).normalize();
    let u = s.cross(f);
    DMat4::from_cols(
        DVec4::new(s.x, u.x, -f.x, 0.0),
        DVec4::new(s.y, u.y, -f.y, 0.0),
        DVec4::new(s.z, u.z, -f.z, 0.0),
        DVec4::new(-s.dot(eye), -u.dot(eye), f.dot(eye), 1.0),
    )
}

/// Right-handed perspective with depth 0..1 (wgpu).
pub(crate) fn perspective_rh(fov_y: f64, aspect: f64, near: f64, far: f64) -> DMat4 {
    let h = 1.0 / (fov_y * 0.5).tan();
    let r = far / (near - far);
    DMat4::from_cols(
        DVec4::new(h / aspect, 0.0, 0.0, 0.0),
        DVec4::new(0.0, h, 0.0, 0.0),
        DVec4::new(0.0, 0.0, r, -1.0),
        DVec4::new(0.0, 0.0, r * near, 0.0),
    )
}

/// Right-handed orthographic projection with depth 0..1 (wgpu); `h` is half
/// the visible height.
fn orthographic_rh(h: f64, aspect: f64, near: f64, far: f64) -> DMat4 {
    let d = near - far;
    DMat4::from_cols(
        DVec4::new(1.0 / (h * aspect), 0.0, 0.0, 0.0),
        DVec4::new(0.0, 1.0 / h, 0.0, 0.0),
        DVec4::new(0.0, 0.0, 1.0 / d, 0.0),
        DVec4::new(0.0, 0.0, near / d, 1.0),
    )
}

/// How close zooming in can come: the view is then about 0.01 LDU high, so a
/// gap of 0.001 shows (issue 21). Much closer, the graphics card's numbers
/// are too coarse and lines jump about.
const NEAREST: f64 = 0.02;

#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub target: DVec3,
    pub distance: f64,
    /// Radians around the vertical axis.
    pub yaw: f64,
    /// Radians above the horizon.
    pub pitch: f64,
    pub fov_y: f64,
    /// Orthographic instead of perspective.
    pub ortho: bool,
    /// Ortho came from picking a standard view: orbiting goes back to perspective.
    pub ortho_from_view: bool,
    /// Which way is up on screen after free rotation (square to the view);
    /// None: upright, from `yaw` and `pitch`.
    pub up: Option<DVec3>,
}

impl Default for Camera {
    fn default() -> Self {
        Camera {
            target: DVec3::ZERO,
            distance: 200.0,
            yaw: (-35f64).to_radians(),
            pitch: 30f64.to_radians(),
            fov_y: 30f64.to_radians(),
            ortho: false,
            ortho_from_view: false,
            up: None,
        }
    }
}

impl Camera {
    /// LDraw: -Y is up, the front of a part faces -Z.
    pub fn eye(&self) -> DVec3 {
        self.target + self.dir() * self.distance
    }

    /// The eye to judge from which side of a face is seen and what is nearer.
    /// Orthographic views look the same way everywhere: from very far off.
    pub fn seen_from(&self) -> DVec3 {
        self.target + self.dir() * self.distance * if self.ortho { 1e5 } else { 1.0 }
    }

    /// From the target towards the eye.
    pub fn dir(&self) -> DVec3 {
        DVec3::new(self.pitch.cos() * self.yaw.sin(), -self.pitch.sin(), -self.pitch.cos() * self.yaw.cos())
    }

    /// Free rotation: turn about the screen's own axes, the eye moving to the
    /// right and up on screen by these angles (radians).
    fn turn(&mut self, right: f64, up: f64) {
        let dir = self.dir();
        let hint = self.up_hint();
        let u = (hint - dir * hint.dot(dir)).normalize();
        let way = u.cross(dir) * right + u * up;
        let Some(t) = way.try_normalize() else { return };
        let (sin, cos) = way.length().sin_cos();
        let new = (dir * cos + t * sin).normalize();
        let turned = u + ((t * cos - dir * sin) - t) * u.dot(t);
        self.up = Some((turned - new * turned.dot(new)).normalize());
        self.pitch = (-new.y).clamp(-1.0, 1.0).asin();
        // Straight up or down every yaw is the same place.
        if new.x.hypot(new.z) > 1e-9 {
            self.yaw = new.x.atan2(-new.z);
        }
    }

    /// Upside down: past straight up or straight down.
    pub fn flipped(&self) -> bool {
        self.up.is_some_and(|u| u.y > 1e-6)
    }

    /// The angles counted on past straight up and straight down, where
    /// `pitch` alone cannot say that the view is upside down.
    fn angles_over(&self) -> (f64, f64) {
        use std::f64::consts::PI;
        if self.flipped() { (self.yaw + PI, PI - self.pitch) } else { (self.yaw, self.pitch) }
    }

    /// Look from these angles, where a pitch past a right angle is upside down.
    fn look_from(&mut self, yaw: f64, pitch: f64) {
        use std::f64::consts::PI;
        let (sin, cos) = pitch.sin_cos();
        if cos > -1e-9 {
            (self.yaw, self.pitch, self.up) = (yaw, sin.asin(), None);
        } else {
            (self.yaw, self.pitch) = (yaw + PI, sin.asin());
            self.up = Some(DVec3::new(-sin * yaw.sin(), -cos, sin * yaw.cos()));
        }
    }

    /// Turn round the upright axis and up or down. Without a `stop` it goes on
    /// past straight up and down; a view that is upside down already always does.
    fn tilt(&mut self, yaw: f64, pitch: f64, stop: Option<f64>) {
        let (y, p) = self.angles_over();
        let p = match stop {
            Some(s) if !self.flipped() => (p + pitch).clamp(-s, s),
            _ => p + pitch,
        };
        self.look_from(y + yaw, p);
    }

    /// Which way is up on screen (before it is made square to the view).
    /// Looking straight down (or up) it is the way the camera faced before it
    /// tilted: away from the viewer, level with the ground; otherwise -Y.
    pub fn up_hint(&self) -> DVec3 {
        if let Some(up) = self.up {
            up
        } else if std::f64::consts::FRAC_PI_2 - self.pitch.abs() < 1e-3 {
            DVec3::new(-self.yaw.sin(), 0.0, self.yaw.cos()) * self.pitch.signum()
        } else {
            DVec3::NEG_Y
        }
    }

    pub fn view_proj(&self, aspect: f64, radius: f64) -> DMat4 {
        let view = look_at_rh(self.eye(), self.target, self.up_hint());
        let far = self.distance + radius * 2.0 + 10.0;
        if self.ortho {
            // The same size at the target as the perspective view, so switching does not jump.
            let h = self.distance * (self.fov_y * 0.5).tan();
            let near = self.distance - radius * 2.0 - 10.0;
            orthographic_rh(h, aspect.max(0.01), near, far) * view
        } else {
            let near = (self.distance - radius * 2.0).max(self.distance * 0.01);
            perspective_rh(self.fov_y, aspect.max(0.01), near, far) * view
        }
    }

    /// Orbiting away from an axis view goes back to perspective.
    fn leave_view_ortho(&mut self) {
        if self.ortho_from_view {
            self.ortho = false;
            self.ortho_from_view = false;
        }
    }

    /// Point the camera at a box, keeping the angle.
    pub fn frame(&mut self, lo: DVec3, hi: DVec3) {
        self.target = (lo + hi) * 0.5;
        let r = ((hi - lo).length() * 0.5).max(1.0);
        self.distance = r / (self.fov_y * 0.5).sin() * 1.1;
    }
}

struct Targets {
    size: [u32; 2],
    msaa: wgpu::TextureView,
    depth: wgpu::TextureView,
    resolve: wgpu::TextureView,
    /// The finished picture, also for copying out (`Viewport::read_pixels`).
    resolve_tex: wgpu::Texture,
    /// The depth texture, for `fs_line_front`.
    depth_bind: wgpu::BindGroup,
}

struct Buf {
    buffer: Option<wgpu::Buffer>,
    count: u32,
}

impl Buf {
    fn empty() -> Buf {
        Buf { buffer: None, count: 0 }
    }

    fn set<T: Pod>(&mut self, device: &wgpu::Device, data: &[T], label: &str) {
        self.count = data.len() as u32;
        self.buffer = (!data.is_empty()).then(|| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents: bytemuck::cast_slice(data),
                usage: wgpu::BufferUsages::VERTEX,
            })
        });
    }

    fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>, pipeline: &'a wgpu::RenderPipeline) {
        if let Some(b) = &self.buffer {
            pass.set_pipeline(pipeline);
            pass.set_vertex_buffer(0, b.slice(..));
            pass.draw(0..self.count, 0..1);
        }
    }

    /// Draw line instances: six vertices (two triangles) each.
    fn draw_lines<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>, pipeline: &'a wgpu::RenderPipeline) {
        if let Some(b) = &self.buffer {
            pass.set_pipeline(pipeline);
            pass.set_vertex_buffer(0, b.slice(..));
            pass.draw(0..6, 0..self.count);
        }
    }
}

struct Gpu {
    tri_opaque: wgpu::RenderPipeline,
    tri_trans: wgpu::RenderPipeline,
    lines: wgpu::RenderPipeline,
    /// Edge, conditional and wire lines, tested against the faces' depth at
    /// their middle pixel (in a pass of their own).
    lines_front: wgpu::RenderPipeline,
    depth_layout: wgpu::BindGroupLayout,
    overlay_tri: wgpu::RenderPipeline,
    overlay_tri_hidden: wgpu::RenderPipeline,
    overlay_line: wgpu::RenderPipeline,
    uniforms: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    targets: Option<Targets>,
    texture_id: Option<egui::TextureId>,
    /// The size the egui texture was last registered at.
    texture_size: [u32; 2],
    opaque: Buf,
    trans: Buf,
    edge: Buf,
    wire: Buf,
    cond: Buf,
    sel_tris: Buf,
    sel_lines: Buf,
    /// A mesh shown on top of the part (`Viewport::ghost`): its solid faces.
    ghost: Buf,
    /// Face outlines drawn over shaded faces.
    face_wire: Buf,
    /// The floor grid, and what it was made for (mesh version, dark theme).
    floor: Buf,
    floor_key: (u64, bool),
}

/// Width in points that the edge and conditional lines scale from.
pub const BASE_LINE_WIDTH: f32 = 1.5;

pub struct ViewOptions {
    pub bfc: bool,
    /// Only back faces red; the others keep their colours (`bfc` goes first).
    pub bfc_back: bool,
    pub edges: bool,
    pub conds: bool,
    pub lighting: bool,
    /// Draw faces; off is a wireframe: the sides of every face, edge and
    /// conditional lines.
    pub faces: bool,
    /// Standard views (front, top, ...) are orthographic.
    pub ortho_views: bool,
    /// Orbiting turns the view about the screen's own axes, without a stop.
    pub free_orbit: bool,
    /// While every conditional line is shown, draw them in `cond_colour`, to
    /// tell them from edge lines. Otherwise they look like edge lines.
    pub cond_own_colour: bool,
    pub cond_colour: [u8; 3],
    /// Edge lines in `edge_colour` instead of their LDraw edge colour.
    pub edge_own_colour: bool,
    pub edge_colour: [u8; 3],
    /// A floor with a stud grid under the part.
    pub floor: bool,
    /// Draw the part around a subfile being edited see-through.
    pub fade_context: bool,
    /// X-ray (as Blender's): every face half see-through.
    pub xray: bool,
    /// Smooth shading where conditional lines mark a curved surface.
    pub smooth: bool,
    /// Thin outlines of every triangle and quad over the shaded faces.
    pub face_wires: bool,
    /// Show every conditional line, not only those LDraw would draw from here.
    pub all_conds: bool,
    /// Edge line (type 2) thickness in points (scaled for high-DPI
    /// screens).
    pub line_width: f32,
    /// Conditional line (type 5) thickness, likewise, while every one is
    /// shown; otherwise they are as thick as edge lines. The outlines of faces
    /// keep [`BASE_LINE_WIDTH`].
    pub cond_width: f32,
    /// Set per frame by the select mode: wider edge or conditional lines,
    /// and every conditional line while picking or adding them.
    pub edge_scale: f32,
    pub cond_scale: f32,
    pub force_all_conds: bool,
    /// Small X/Y/Z indicator in the corner.
    pub axes: bool,
    /// Background for dark and light themes.
    pub background_dark: [u8; 3],
    pub background_light: [u8; 3],
    /// Middle-drag orbits and Shift+middle pans (Blender style), instead of
    /// right-drag orbiting and middle-drag panning.
    pub middle_orbit: bool,
    pub zoom_to_mouse: bool,
    pub invert_zoom: bool,
}

impl Default for ViewOptions {
    fn default() -> Self {
        ViewOptions {
            bfc: false,
            bfc_back: false,
            edges: true,
            conds: true,
            lighting: true,
            faces: true,
            ortho_views: true,
            free_orbit: false,
            cond_own_colour: true,
            cond_colour: [0xe5, 0x46, 0xff],
            edge_own_colour: true,
            edge_colour: [12, 12, 14],
            floor: true,
            fade_context: true,
            xray: false,
            smooth: true,
            face_wires: true,
            all_conds: false,
            line_width: 1.5,
            cond_width: 2.0,
            edge_scale: 1.0,
            cond_scale: 1.0,
            force_all_conds: false,
            axes: true,
            background_dark: [58, 61, 68],
            background_light: [232, 234, 238],
            middle_orbit: false,
            zoom_to_mouse: true,
            invert_zoom: false,
        }
    }
}

/// The axis view nearest to a camera direction (yaw and pitch in radians):
/// top or bottom when it looks down or up more than 45°, else the nearest of
/// front, right, back and left.
pub fn snap_to_axis_view(yaw: f64, pitch: f64) -> (f64, f64) {
    let quarter = std::f64::consts::FRAC_PI_2;
    let yaw = (yaw / quarter).round() * quarter;
    if pitch.abs() > quarter / 2.0 { (yaw, quarter * pitch.signum()) } else { (yaw, 0.0) }
}

/// Standard views, as camera yaw and pitch in degrees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StdView {
    Front,
    Back,
    Left,
    Right,
    Top,
    Bottom,
    Iso,
}

impl StdView {
    fn angles(self) -> (f64, f64) {
        match self {
            StdView::Front => (0.0, 0.0),
            StdView::Back => (180.0, 0.0),
            StdView::Left => (-90.0, 0.0),
            StdView::Right => (90.0, 0.0),
            StdView::Top => (0.0, 90.0),
            StdView::Bottom => (0.0, -90.0),
            StdView::Iso => (-45.0, 35.264),
        }
    }
}

pub struct Viewport {
    pub camera: Camera,
    pub options: ViewOptions,
    /// Where the mesh sits in the scene the camera looks at: identity, or
    /// when a subfile is edited in place, its copy's placement in the part.
    pub model: DMat4,
    gpu: Option<Gpu>,
    mesh_version: u64,
    /// X-ray as the faces were last built.
    built_xray: bool,
    selection_key: (u64, Vec<usize>, Vec<u32>, bool),
    /// Lit too, by place in the mesh: triangles, edge and conditional lines.
    lit: [HashSet<usize>; 3],
    /// The selection is of lines in the files of `copies` only (a subfile
    /// unfolded in the part's text), not of the file the mesh is built from.
    pub copies_only: bool,
    /// Something drawn lit in the view that the part does not have (a file
    /// offered while its name is typed), with a number for each new one.
    pub ghost: Option<(u64, std::sync::Arc<Mesh>)>,
    ghost_key: Option<u64>,
    ghost_radius: f64,
    radius: f64,
    framed: bool,
    /// While orbiting: where the drag has taken the camera, before any Alt
    /// snap to an axis view (only its angles and up count).
    /// With 1, or -1 when the drag began upside down: sideways goes the other
    /// way then, so the part follows the mouse.
    orbit_raw: Option<(Camera, f64)>,
    /// The same for a drag on the axis balls.
    ball_side: f64,
    /// The view is turning to another side.
    turning: Option<Turning>,
}

/// A smooth turn of the view, the short way round.
struct Turning {
    /// When it began, on egui's clock.
    start: f64,
    /// Yaw, pitch (see `Camera::angles_over`) and roll at the start, and how
    /// far the first two go.
    from: (f64, f64, f64),
    by: (f64, f64),
    target: (DVec3, DVec3),
    /// Ends as a view along an axis, orthographic if the settings say so.
    axis: bool,
    /// The camera as last placed: anything else that moves it ends the turn.
    last: Camera,
}

/// How long the view takes to turn, in seconds: quick enough to follow.
const TURN_TIME: f64 = 0.2;

fn same_place(a: &Camera, b: &Camera) -> bool {
    (a.yaw, a.pitch, a.up, a.target) == (b.yaw, b.pitch, b.up, b.target)
}

/// The view this frame, for the app to handle clicks, drags and overlays.
pub struct ViewResult {
    pub response: egui::Response,
    pub rect: egui::Rect,
    pub view_proj: DMat4,
    pub eye: DVec3,
    pub forward: DVec3,
}

/// Screen position of a world point, or `None` behind the camera.
pub fn project(vp: &DMat4, rect: egui::Rect, p: [f64; 3]) -> Option<egui::Pos2> {
    let c = *vp * DVec4::new(p[0], p[1], p[2], 1.0);
    if c.w <= 1e-9 {
        return None;
    }
    let (x, y) = (c.x / c.w, c.y / c.w);
    Some(egui::pos2(rect.left() + ((x + 1.0) * 0.5) as f32 * rect.width(), rect.top() + ((1.0 - y) * 0.5) as f32 * rect.height()))
}

/// The part of a line that can be on screen: what is in front of the camera
/// and not very far outside the view.
pub struct ScreenLine {
    pub a: egui::Pos2,
    pub b: egui::Pos2,
    /// Where `a` and `b` are along the whole line, and their depths.
    t: [f64; 2],
    w: [f64; 2],
}

impl ScreenLine {
    pub fn new(vp: &DMat4, rect: egui::Rect, a: [f64; 3], b: [f64; 3]) -> Option<ScreenLine> {
        let (ca, cb) = (*vp * DVec3::from(a).extend(1.0), *vp * DVec3::from(b).extend(1.0));
        let (mut t0, mut t1) = (0f64, 1f64);
        let sides = |c: DVec4| [c.z, 10.0 * c.w + c.x, 10.0 * c.w - c.x, 10.0 * c.w + c.y, 10.0 * c.w - c.y];
        for (fa, fb) in sides(ca).into_iter().zip(sides(cb)) {
            if fa < 0.0 && fb < 0.0 {
                return None;
            } else if fa < 0.0 {
                t0 = t0.max(fa / (fa - fb));
            } else if fb < 0.0 {
                t1 = t1.min(fa / (fa - fb));
            }
        }
        if t0 > t1 {
            return None;
        }
        let at = |t: f64| ca.lerp(cb, t);
        let place = |c: DVec4| {
            (c.w > 1e-9).then(|| {
                egui::pos2(
                    rect.left() + ((c.x / c.w + 1.0) * 0.5) as f32 * rect.width(),
                    rect.top() + ((1.0 - c.y / c.w) * 0.5) as f32 * rect.height(),
                )
            })
        };
        let (p, q) = (at(t0), at(t1));
        Some(ScreenLine { a: place(p)?, b: place(q)?, t: [t0, t1], w: [p.w, q.w] })
    }

    /// How far `pos` is from it on screen, and how far along the whole line
    /// (0 to 1) the nearest point is in the model.
    pub fn nearest(&self, pos: egui::Pos2) -> (f32, f64) {
        let ab = self.b - self.a;
        let k = if ab.length_sq() > 0.0 { ((pos - self.a).dot(ab) / ab.length_sq()).clamp(0.0, 1.0) } else { 0.0 };
        let d = (self.a + ab * k).distance(pos);
        // The nearer half of a line in perspective takes more of the screen.
        let (k, [w0, w1]) = (k as f64, self.w);
        let k = k * w0 / ((1.0 - k) * w1 + k * w0);
        (d, self.t[0] + (self.t[1] - self.t[0]) * k)
    }
}

/// World-space ray under a screen position: origin and unit direction.
pub fn ray(vp: &DMat4, rect: egui::Rect, pos: egui::Pos2) -> (DVec3, DVec3) {
    let nx = ((pos.x - rect.left()) / rect.width()) as f64 * 2.0 - 1.0;
    let ny = 1.0 - ((pos.y - rect.top()) / rect.height()) as f64 * 2.0;
    let inv = vp.inverse();
    let a = inv * DVec4::new(nx, ny, 0.0, 1.0);
    let b = inv * DVec4::new(nx, ny, 1.0, 1.0);
    let (a, b) = (a.truncate() / a.w, b.truncate() / b.w);
    (a, (b - a).normalize())
}

fn rgba(c: [u8; 4]) -> [u8; 4] {
    c
}

fn vertex_layouts() -> (wgpu::VertexBufferLayout<'static>, wgpu::VertexBufferLayout<'static>) {
    const TRI: [wgpu::VertexAttribute; 4] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Unorm8x4, 3 => Uint32];
    const LINE: [wgpu::VertexAttribute; 6] = wgpu::vertex_attr_array![
        0 => Float32x3, 1 => Float32x3, 2 => Float32x3, 3 => Float32x3, 4 => Unorm8x4, 5 => Uint32
    ];
    (
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<TriVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &TRI,
        },
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<LineInst>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &LINE,
        },
    )
}

impl Gpu {
    fn new(device: &wgpu::Device) -> Gpu {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ldps shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ldps uniforms"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            }],
        });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ldps uniforms"),
            size: std::mem::size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ldps uniforms"),
            layout: &bgl,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ldps layout"),
            bind_group_layouts: &[Some(&bgl)],
            ..Default::default()
        });
        let depth_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ldps scene depth"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Depth,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: true,
                },
                count: None,
            }],
        });
        let front_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ldps line layout"),
            bind_group_layouts: &[Some(&bgl), Some(&depth_layout)],
            ..Default::default()
        });
        let (tri_layout, line_layout) = vertex_layouts();

        let make_in = |layout: &wgpu::PipelineLayout,
                    label: &str,
                    vs: &str,
                    fs: &str,
                    vbuf: &wgpu::VertexBufferLayout,
                    topology: wgpu::PrimitiveTopology,
                    depth_write: bool,
                    depth_compare: wgpu::CompareFunction,
                    bias: wgpu::DepthBiasState| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers: &[Some(vbuf.clone())],
                },
                primitive: wgpu::PrimitiveState { topology, cull_mode: None, ..Default::default() },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(depth_write),
                    depth_compare: Some(depth_compare),
                    stencil: Default::default(),
                    bias,
                }),
                multisample: wgpu::MultisampleState { count: SAMPLES, ..Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: COLOR_FORMAT,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let make = |label: &str,
                    vs: &str,
                    fs: &str,
                    vbuf: &wgpu::VertexBufferLayout,
                    topology: wgpu::PrimitiveTopology,
                    depth_write: bool,
                    depth_compare: wgpu::CompareFunction,
                    bias: wgpu::DepthBiasState| make_in(&layout, label, vs, fs, vbuf, topology, depth_write, depth_compare, bias);
        use wgpu::CompareFunction::{Always, Greater, LessEqual};
        use wgpu::PrimitiveTopology::TriangleList;
        // Lines are lifted towards the eye in the shader (`lifted_z`) so they
        // win over the faces they lie on. Faces get only a tiny constant push:
        // a slope-scaled one grew without bound at grazing angles and let the
        // faces behind show through.
        let face_bias = wgpu::DepthBiasState { constant: 2, slope_scale: 0.0, clamp: 0.0 };
        let none = wgpu::DepthBiasState::default();
        Gpu {
            tri_opaque: make("faces", "vs_tri", "fs_tri", &tri_layout, TriangleList, true, LessEqual, face_bias),
            tri_trans: make("transparent faces", "vs_tri", "fs_tri", &tri_layout, TriangleList, false, LessEqual, face_bias),
            lines: make("lines", "vs_line", "fs_line", &line_layout, TriangleList, true, LessEqual, none),
            lines_front: make_in(&front_layout, "lines in front", "vs_line", "fs_line_front", &line_layout, TriangleList, false, Always, none),
            depth_layout,
            // The selected faces: in view where they are the front surface
            // (the same depth as drawn), faint where something is in front.
            overlay_tri: make("highlight faces", "vs_tri", "fs_overlay", &tri_layout, TriangleList, false, LessEqual, face_bias),
            overlay_tri_hidden: make("highlight hidden faces", "vs_tri", "fs_overlay_hidden", &tri_layout, TriangleList, false, Greater, face_bias),
            overlay_line: make("highlight lines", "vs_line", "fs_line", &line_layout, TriangleList, false, Always, none),
            uniforms,
            bind_group,
            targets: None,
            texture_id: None,
            texture_size: [0, 0],
            opaque: Buf::empty(),
            trans: Buf::empty(),
            edge: Buf::empty(),
            wire: Buf::empty(),
            cond: Buf::empty(),
            sel_tris: Buf::empty(),
            sel_lines: Buf::empty(),
            ghost: Buf::empty(),
            face_wire: Buf::empty(),
            floor: Buf::empty(),
            floor_key: (u64::MAX, false),
        }
    }

    /// Make the render targets for this size; true when new ones were made.
    fn ensure_targets(&mut self, device: &wgpu::Device, size: [u32; 2]) -> bool {
        if self.targets.as_ref().is_some_and(|t| t.size == size) {
            return false;
        }
        let make = |label, format, samples, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let attach = wgpu::TextureUsages::RENDER_ATTACHMENT;
        let depth = make("ldps depth", DEPTH_FORMAT, SAMPLES, attach | wgpu::TextureUsages::TEXTURE_BINDING).create_view(&Default::default());
        let depth_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ldps scene depth"),
            layout: &self.depth_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&depth) }],
        });
        let resolve_tex = make("ldps view", COLOR_FORMAT, 1, attach | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC);
        self.targets = Some(Targets {
            size,
            msaa: make("ldps msaa", COLOR_FORMAT, SAMPLES, attach).create_view(&Default::default()),
            depth,
            resolve: resolve_tex.create_view(&Default::default()),
            resolve_tex,
            depth_bind,
        });
        true
    }
}

fn f3(p: [f64; 3]) -> [f32; 3] {
    [p[0] as f32, p[1] as f32, p[2] as f32]
}

type PosKey = [i64; 3];

fn pos_key(p: [f64; 3]) -> PosKey {
    p.map(|v| (v * 1000.0).round() as i64)
}

/// Per-corner normals. With `smooth`, a corner shared with other faces takes
/// the average of their normals where the surface is meant to be curved:
/// the corner ends a conditional line (LDraw's sign of a smooth surface) and
/// the faces bend less than 60° from each other. Otherwise faces are flat.
fn corner_normals(mesh: &Mesh, smooth: bool) -> Vec<[DVec3; 3]> {
    let face: Vec<DVec3> = mesh
        .tris
        .iter()
        .map(|t| {
            let a = DVec3::from(t.p[0]);
            (DVec3::from(t.p[1]) - a).cross(DVec3::from(t.p[2]) - a)
        })
        .collect();
    let unit: Vec<DVec3> = face.iter().map(|n| n.normalize_or_zero()).collect();
    if !smooth || mesh.conds.is_empty() {
        return unit.iter().map(|&n| [n; 3]).collect();
    }
    let curved: HashSet<PosKey> = mesh.conds.iter().flat_map(|c| [pos_key(c.p[0]), pos_key(c.p[1])]).collect();
    let mut at: HashMap<PosKey, Vec<usize>> = HashMap::new();
    for (i, t) in mesh.tris.iter().enumerate() {
        for p in t.p {
            let k = pos_key(p);
            if curved.contains(&k) {
                at.entry(k).or_default().push(i);
            }
        }
    }
    let cos_limit = 60f64.to_radians().cos();
    mesh.tris
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let n = unit[i];
            t.p.map(|p| {
                let Some(others) = at.get(&pos_key(p)) else { return n };
                // Faces of either winding: compare unsigned, flip to match.
                let sum: DVec3 = others
                    .iter()
                    .map(|&j| {
                        let d = unit[j].dot(n);
                        if d.abs() >= cos_limit { face[j] * d.signum() } else { DVec3::ZERO }
                    })
                    .sum();
                let s = sum.normalize_or_zero();
                if s == DVec3::ZERO { n } else { s }
            })
        })
        .collect()
}

/// How strongly the part around an edited subfile is drawn.
const CONTEXT_FACE_ALPHA: u8 = 60;
const CONTEXT_LINE_ALPHA: u8 = 80;

/// How solid faces are in X-ray (Blender's default is 0.5).
const XRAY_ALPHA: u8 = 110;

fn faded(c: [u8; 4], alpha: u8) -> [u8; 4] {
    let mut c = rgba(c);
    c[3] = c[3].min(alpha);
    c
}

fn line_colour(source: u32, c: [u8; 4], fade: bool) -> [u8; 4] {
    if source == CONTEXT && fade { faded(c, CONTEXT_LINE_ALPHA) } else { rgba(c) }
}

/// The floor: a stud grid (20 LDU, stronger every 5 studs) on the plane
/// under the part (LDraw's +Y is down), around the origin and the part, with
/// the X axis in red and the Z axis in blue.
fn floor_lines(mesh: &Mesh, dark: bool) -> Vec<LineInst> {
    const STUD: f64 = 20.0;
    let (lo, hi) = mesh.bounds().unwrap_or(([-40.0; 3], [40.0; 3]));
    let y = hi[1].max(0.0);
    let reach = [lo[0], hi[0], lo[2], hi[2]].iter().fold(0.0f64, |m, v| m.max(v.abs()));
    let n = ((reach * 1.5 / STUD).ceil() as i64).clamp(4, 200);
    let ext = n as f64 * STUD;
    let (minor, major) = if dark { ([255, 255, 255, 22], [255, 255, 255, 48]) } else { ([0, 0, 0, 22], [0, 0, 0, 50]) };
    let mut out = vec![];
    for k in -n..=n {
        let t = k as f64 * STUD;
        let (cx, cz) = if k == 0 {
            ([200, 70, 70, 200], [70, 110, 220, 200])
        } else if k % 5 == 0 {
            (major, major)
        } else {
            (minor, minor)
        };
        // Lines along X (at z = t; z = 0 is the X axis) and along Z.
        out.push(LineInst::new([[-ext, y, t], [ext, y, t]], cx, FACE_WIRE));
        out.push(LineInst::new([[t, y, -ext], [t, y, ext]], cz, FACE_WIRE));
    }
    out
}

fn tri_vertices(mesh: &Mesh, normals: &[[DVec3; 3]], fade: bool, keep: impl Fn(usize) -> bool) -> Vec<TriVertex> {
    let mut out = Vec::new();
    for (i, t) in mesh.tris.iter().enumerate() {
        if !keep(i) {
            continue;
        }
        let flags = (t.winding == Winding::Ccw) as u32;
        let color = if t.source == CONTEXT && fade { faded(t.colour, CONTEXT_FACE_ALPHA) } else { rgba(t.colour) };
        for (k, p) in t.p.into_iter().enumerate() {
            out.push(TriVertex { pos: f3(p), normal: f3(normals[i][k].into()), color, flags });
        }
    }
    out
}

impl Default for Viewport {
    fn default() -> Self {
        Viewport {
            camera: Camera::default(),
            options: ViewOptions::default(),
            model: DMat4::IDENTITY,
            gpu: None,
            mesh_version: u64::MAX,
            built_xray: false,
            selection_key: (u64::MAX, vec![], vec![], false),
            lit: Default::default(),
            copies_only: false,
            ghost: None,
            ghost_key: None,
            ghost_radius: 0.0,
            radius: 100.0,
            framed: false,
            orbit_raw: None,
            ball_side: 1.0,
            turning: None,
        }
    }
}

impl Viewport {
    /// Frame the whole mesh on the next draw.
    pub fn reframe(&mut self) {
        self.framed = false;
    }

    /// Look from a standard direction, keeping the target and distance. With
    /// `ortho_views` the view snaps to orthographic until the next orbit.
    pub fn set_view(&mut self, v: StdView) {
        let (yaw, pitch) = v.angles();
        self.camera.yaw = yaw.to_radians();
        self.camera.pitch = pitch.to_radians();
        self.camera.up = None;
        if self.options.ortho_views && !self.camera.ortho {
            self.camera.ortho = true;
            self.camera.ortho_from_view = true;
        }
    }

    /// Turn round the target by these angles (radians): yaw to the right,
    /// pitch upwards. Leaves an axis view's automatic orthographic.
    pub fn orbit_by(&mut self, yaw: f64, pitch: f64) {
        if self.options.free_orbit {
            self.camera.turn(yaw, pitch);
        } else {
            let half = std::f64::consts::FRAC_PI_2;
            self.camera.tilt(if self.camera.flipped() { -yaw } else { yaw }, pitch, Some(half));
        }
        self.camera.leave_view_ortho();
    }

    /// A drag on the axis balls by this many points: turns the part, past the
    /// top and the bottom too.
    pub fn drag_balls(&mut self, d: egui::Vec2, starts: bool) {
        if starts {
            self.ball_side = if self.camera.flipped() { -1.0 } else { 1.0 };
        }
        if d == egui::Vec2::ZERO {
            return;
        }
        let (dx, dy) = (d.x as f64 * 0.02, d.y as f64 * 0.02);
        if self.options.free_orbit {
            self.camera.turn(-dx, dy);
        } else {
            self.camera.tilt(-dx * self.ball_side, dy, None);
        }
        self.camera.leave_view_ortho();
    }

    /// The middle of what is being edited, in the scene.
    pub fn middle(&self, mesh: &Mesh) -> Option<DVec3> {
        let own = mesh.active_instance.and_then(|_| mesh.bounds_of(|s| s != CONTEXT));
        let (lo, hi) = own.or_else(|| mesh.bounds())?;
        let (lo, hi) = to_scene(&self.model, DVec3::from(lo), DVec3::from(hi));
        Some((lo + hi) * 0.5)
    }

    /// Turn smoothly to look from the end of an axis (in mesh coordinates), or
    /// from the other end when it is seen from there already.
    pub fn turn_to_axis(&mut self, axis: DVec3, middle: Option<DVec3>, now: f64) {
        let mut d = self.model.transform_vector3(axis).normalize();
        if d.dot(self.camera.dir()) > 0.999 {
            d = -d;
        }
        let yaw = if d.x.hypot(d.z) > 1e-6 { d.x.atan2(-d.z) } else { 0.0 };
        self.turn_to(yaw, (-d.y).clamp(-1.0, 1.0).asin(), middle, true, now);
    }

    /// Turn smoothly to look at the same place from `d` (in the scene).
    pub fn look_along(&mut self, d: DVec3, now: f64) {
        let d = d.normalize();
        let yaw = if d.x.hypot(d.z) > 1e-6 { d.x.atan2(-d.z) } else { self.camera.yaw };
        self.camera.leave_view_ortho();
        self.turn_to(yaw, (-d.y).clamp(-1.0, 1.0).asin(), None, false, now);
    }

    /// Turn smoothly back to the slanted view the program starts with.
    pub fn turn_home(&mut self, middle: Option<DVec3>, now: f64) {
        let c = Camera::default();
        self.camera.leave_view_ortho();
        self.turn_to(c.yaw, c.pitch, middle, false, now);
    }

    fn turn_to(&mut self, yaw: f64, pitch: f64, middle: Option<DVec3>, axis: bool, now: f64) {
        let c = self.camera;
        let near = |a: f64| a.sin().atan2(a.cos());
        let (y, p) = c.angles_over();
        // Free rotation can leave the view tilted: that goes too on the way.
        let mut level = c;
        level.look_from(y, p);
        let dir = c.dir();
        let square = |u: DVec3| (u - dir * u.dot(dir)).normalize();
        let (a, b) = (square(level.up_hint()), square(c.up_hint()));
        let roll = a.cross(b).dot(dir).atan2(a.dot(b));
        let roll = if roll.abs() < 1e-6 { 0.0 } else { roll };
        self.turning = Some(Turning {
            start: now,
            from: (y, p, roll),
            by: (near(yaw - y), near(pitch - p)),
            target: (c.target, middle.unwrap_or(c.target)),
            axis,
            last: c,
        });
    }

    /// Bring a turn of the view to where it is now. True while it goes on.
    pub fn step_turn(&mut self, now: f64) -> bool {
        let Some(t) = &mut self.turning else { return false };
        if !same_place(&t.last, &self.camera) {
            self.turning = None;
            return false;
        }
        let part = ((now - t.start) / TURN_TIME).clamp(0.0, 1.0);
        let k = part * part * (3.0 - 2.0 * part);
        let c = &mut self.camera;
        c.look_from(t.from.0 + t.by.0 * k, t.from.1 + t.by.1 * k);
        c.target = t.target.0.lerp(t.target.1, k);
        if t.from.2 != 0.0 && part < 1.0 {
            let dir = c.dir();
            let u = c.up_hint();
            let u = (u - dir * u.dot(dir)).normalize();
            let (sin, cos) = (t.from.2 * (1.0 - k)).sin_cos();
            c.up = Some(u * cos + dir.cross(u) * sin);
        }
        t.last = *c;
        if part < 1.0 {
            return true;
        }
        if t.axis && self.options.ortho_views && !c.ortho {
            c.ortho = true;
            c.ortho_from_view = true;
        }
        self.turning = None;
        false
    }

    /// Look from the opposite side (Blender's Numpad 9).
    pub fn opposite(&mut self) {
        self.camera.yaw += std::f64::consts::PI;
        self.camera.pitch = -self.camera.pitch;
    }

    /// Move the view by a fraction of its height: right and up.
    pub fn pan_by(&mut self, right: f64, up: f64) {
        let eye = self.camera.eye();
        let fwd = (self.camera.target - eye).normalize();
        let r = fwd.cross(self.camera.up_hint()).normalize();
        let u = r.cross(fwd);
        let h = self.camera.distance * (self.camera.fov_y * 0.5).tan() * 2.0;
        self.camera.target += (r * right + u * up) * h;
    }

    /// Zoom: `f` below 1 comes closer.
    pub fn zoom_by(&mut self, f: f64) {
        self.camera.distance = (self.camera.distance * f).max(NEAREST);
    }

    /// Switch between orthographic and perspective by hand (this sticks).
    pub fn toggle_ortho(&mut self) {
        self.camera.ortho ^= true;
        self.camera.ortho_from_view = false;
    }

    /// Keep looking at the scene from here, whatever the next mesh is.
    pub fn keep_camera(&mut self, c: Camera) {
        self.camera = c;
        self.framed = true;
    }

    /// Frame a box (for example the selection).
    pub fn frame_box(&mut self, lo: [f64; 3], hi: [f64; 3]) {
        let (lo, hi) = to_scene(&self.model, DVec3::from(lo), DVec3::from(hi));
        self.camera.frame(lo, hi);
        self.framed = true;
    }
}

/// A box in mesh coordinates, as a box in the scene.
fn to_scene(model: &DMat4, lo: DVec3, hi: DVec3) -> (DVec3, DVec3) {
    let mut b: Option<(DVec3, DVec3)> = None;
    for k in 0..8 {
        let c =
            DVec3::new(if k & 1 == 0 { lo.x } else { hi.x }, if k & 2 == 0 { lo.y } else { hi.y }, if k & 4 == 0 { lo.z } else { hi.z });
        let p = model.transform_point3(c);
        b = Some(b.map_or((p, p), |(a, z)| (a.min(p), z.max(p))));
    }
    b.unwrap_or((lo, hi))
}

/// Scene radius for the depth range, with the mesh moved by `model`.
fn scene_radius(model: &DMat4, radius: f64) -> f64 {
    let scale = [model.x_axis, model.y_axis, model.z_axis].iter().map(|a| a.truncate().length()).fold(1.0, f64::max);
    radius * scale + model.w_axis.truncate().length()
}

impl Viewport {
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        rs: &egui_wgpu::RenderState,
        mesh: &Mesh,
        mesh_version: u64,
        selection: &[usize],
        copies: &[u32],
    ) -> ViewResult {
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
        let ppp = ui.ctx().pixels_per_point();
        let size = [((rect.width() * ppp) as u32).max(1), ((rect.height() * ppp) as u32).max(1)];
        let dark = ui.visuals().dark_mode;
        self.prepare(&rs.device, mesh, mesh_version, selection, copies, dark);
        self.camera_input(ui, &response, rect, mesh);
        let (vp, eye, forward) = self.render(&rs.device, &rs.queue, size, ppp, dark);
        let gpu = self.gpu.as_mut().unwrap();
        let targets = gpu.targets.as_ref().unwrap();
        if gpu.texture_size != size {
            gpu.texture_size = size;
            let mut renderer = rs.renderer.write();
            match gpu.texture_id {
                Some(id) => renderer.update_egui_texture_from_wgpu_texture(&rs.device, &targets.resolve, wgpu::FilterMode::Linear, id),
                None => gpu.texture_id = Some(renderer.register_native_texture(&rs.device, &targets.resolve, wgpu::FilterMode::Linear)),
            }
        }
        if let Some(id) = gpu.texture_id {
            ui.painter().image(id, rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
        }
        ViewResult { response, rect, view_proj: vp, eye, forward }
    }

    /// Light up single triangles and lines of the mesh, besides the selection.
    pub fn set_lit(&mut self, lit: [HashSet<usize>; 3]) {
        if self.lit != lit {
            self.lit = lit;
            self.selection_key.0 = u64::MAX;
        }
    }

    /// Upload the mesh, the selection highlight and the floor when they
    /// changed, and frame the part the first time.
    pub fn prepare(&mut self, device: &wgpu::Device, mesh: &Mesh, mesh_version: u64, selection: &[usize], copies: &[u32], dark: bool) {
        let gpu = self.gpu.get_or_insert_with(|| Gpu::new(device));

        if self.mesh_version != mesh_version || self.built_xray != self.options.xray {
            self.mesh_version = mesh_version;
            self.built_xray = self.options.xray;
            let normals = corner_normals(mesh, self.options.smooth);
            // The part around an edited subfile is drawn see-through.
            let fade = self.options.fade_context;
            let xray = self.options.xray;
            let solid = |i: usize| !xray && mesh.tris[i].colour[3] == 255 && !(fade && mesh.tris[i].source == CONTEXT);
            let opaque = tri_vertices(mesh, &normals, fade, solid);
            let mut trans = tri_vertices(mesh, &normals, fade, |i| !solid(i));
            if xray {
                // Half see-through, as Blender's X-ray.
                for t in &mut trans {
                    t.color[3] = t.color[3].min(XRAY_ALPHA);
                }
            }
            let edges: Vec<LineInst> = mesh.lines.iter().map(|l| LineInst::new(l.p, line_colour(l.source, l.colour, fade), line_kind(EDGE, l.coloured))).collect();
            // Conditional lines: which ones show is decided per frame on the GPU.
            let conds: Vec<LineInst> = mesh
                .conds
                .iter()
                .map(|c| {
                    let [a, b, c0, c1] = c.p.map(f3);
                    LineInst { a, b, c: c0, d: c1, color: line_colour(c.source, c.colour, fade), kind: line_kind(COND, c.coloured) }
                })
                .collect();
            gpu.cond.set(device, &conds, "cond lines");
            gpu.opaque.set(device, &opaque, "faces");
            gpu.trans.set(device, &trans, "transparent faces");
            gpu.edge.set(device, &edges, "edges");
            let wire: Vec<LineInst> =
                mesh.outlines.iter().map(|l| LineInst::new(l.p, line_colour(l.source, l.colour, fade), EDGE)).collect();
            gpu.wire.set(device, &wire, "wireframe");
            // Over shaded faces: faint lines, dark on light colours and light
            // on dark ones. The part around a subfile gets none.
            let face_wire: Vec<LineInst> = mesh
                .outlines
                .iter()
                .filter(|l| l.source != CONTEXT || !fade)
                .map(|l| {
                    let [r, g, b, _] = l.colour;
                    let lum = 0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32;
                    let c = if lum > 90.0 { [0, 0, 0, 70] } else { [255, 255, 255, 60] };
                    LineInst::new(l.p, c, FACE_WIRE)
                })
                .collect();
            gpu.face_wire.set(device, &face_wire, "face wires");
            if let Some((lo, hi)) = mesh.bounds() {
                let (lo, hi) = (DVec3::from(lo), DVec3::from(hi));
                // Generous, so the part around a subfile is not clipped when the
                // camera looks at the subfile rather than the middle of the part.
                self.radius = ((hi - lo).length() * 0.5 + ((lo + hi) * 0.5).length()).max(1.0);
                if !self.framed {
                    // Inside a part, frame the subfile being edited.
                    let own = mesh.active_instance.and_then(|_| mesh.bounds_of(|s| s != CONTEXT));
                    let (lo, hi) = own.map_or((lo, hi), |(a, b)| (DVec3::from(a), DVec3::from(b)));
                    let (lo, hi) = to_scene(&self.model, lo, hi);
                    self.camera.frame(lo, hi);
                    self.framed = true;
                }
            }
            self.selection_key.0 = u64::MAX;
        }

        let ghost_key = self.ghost.as_ref().map(|g| g.0);
        if self.ghost_key != ghost_key {
            self.ghost_key = ghost_key;
            self.selection_key.0 = u64::MAX;
            let ghost = self.ghost.as_ref().map(|g| &g.1);
            let tris = ghost.map_or(vec![], |m| tri_vertices(m, &corner_normals(m, self.options.smooth), false, |i| m.tris[i].colour[3] == 255));
            gpu.ghost.set(device, &tris, "offered faces");
            self.ghost_radius = 0.0;
            if let Some((lo, hi)) = ghost.and_then(|m| m.bounds()) {
                let (lo, hi) = (DVec3::from(lo), DVec3::from(hi));
                self.ghost_radius = (hi - lo).length() * 0.5 + ((lo + hi) * 0.5).length();
                // An empty part: look at what it would get.
                if !self.framed && mesh.bounds().is_none() {
                    let (lo, hi) = to_scene(&self.model, lo, hi);
                    self.camera.frame(lo, hi);
                }
            }
        }

        // Highlight of the selected text lines.
        let key = (mesh_version, selection.to_vec(), copies.to_vec(), self.copies_only);
        if self.selection_key != key {
            self.selection_key = key;
            let only = self.copies_only;
            let selected: HashSet<u32> = selection.iter().map(|&l| l as u32).collect();
            // Selected here, or the same line in another copy of the subfile.
            let copies: HashSet<u32> = copies.iter().copied().collect();
            let hit = |source: u32, o: OwnerRef| {
                (!only && source != CONTEXT && selected.contains(&source)) || (copies.contains(&o.owner) && selected.contains(&o.line))
            };
            let flat = corner_normals(mesh, false);
            let mut tris = tri_vertices(mesh, &flat, false, |i| self.lit[0].contains(&i) || hit(mesh.tris[i].source, mesh.tris[i].owner));
            let hl = [255, 140, 20, 255];
            let mut lines: Vec<LineInst> = mesh
                .lines
                .iter()
                .enumerate()
                .filter(|(i, l)| self.lit[1].contains(i) || hit(l.source, l.owner))
                .map(|(_, l)| l.p)
                .chain(mesh.conds.iter().enumerate().filter(|(i, c)| self.lit[2].contains(i) || hit(c.source, c.owner)).map(|(_, c)| [c.p[0], c.p[1]]))
                .map(|p| LineInst::new(p, hl, HIGHLIGHT))
                .collect();
            if let Some((_, g)) = &self.ghost {
                tris.extend(tri_vertices(g, &corner_normals(g, false), false, |_| true));
                lines.extend(g.lines.iter().map(|l| LineInst::new(l.p, hl, HIGHLIGHT)));
            }
            gpu.sel_tris.set(device, &tris, "highlight faces");
            gpu.sel_lines.set(device, &lines, "highlight lines");
        }

        if gpu.floor_key != (mesh_version, dark) {
            gpu.floor_key = (mesh_version, dark);
            gpu.floor.set(device, &floor_lines(mesh, dark), "floor");
        }
    }

    /// The last picture `render` drew, as RGBA rows from the top.
    pub fn read_pixels(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Option<image::RgbaImage> {
        let targets = self.gpu.as_ref()?.targets.as_ref()?;
        let [w, h] = targets.size;
        let row = (w * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ldps read-back"),
            size: (row * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &targets.resolve_tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) },
            },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        queue.submit([encoder.finish()]);
        let slice = buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
        let data = slice.get_mapped_range().ok()?;
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            let start = (y * row) as usize;
            out.extend_from_slice(&data[start..start + (w * 4) as usize]);
        }
        drop(data);
        buffer.unmap();
        image::RgbaImage::from_raw(w, h, out)
    }

    /// Zoom to a distance towards the point under the mouse, which stays
    /// there: move the target along with it. Zooming in goes to the surface
    /// seen there, or the camera would pass anything nearer than the target
    /// (issue 21); beside the part, and out, on the plane through the target.
    fn zoom_at(&mut self, new: f64, rect: egui::Rect, pos: egui::Pos2, mesh: &Mesh) {
        let old = self.camera.distance;
        let aspect = rect.width() as f64 / rect.height().max(1.0) as f64;
        let vp = self.camera.view_proj(aspect, scene_radius(&self.model, self.radius.max(self.ghost_radius)));
        let (o, dir) = ray(&vp, rect, pos);
        let surface = || {
            let to_mesh = self.model.inverse();
            // Not made one long, so the distances are the scene's.
            let (o, d) = (to_mesh.transform_point3(o), to_mesh.transform_vector3(dir));
            mesh.tris.iter().filter_map(|t| ldps_core::mesh::ray_triangle(o.into(), d.into(), &t.p)).min_by(f64::total_cmp)
        };
        let plane = || {
            let fwd = (self.camera.target - self.camera.eye()).normalize();
            let den = dir.dot(fwd);
            (den.abs() > 1e-9).then(|| (self.camera.target - o).dot(fwd) / den)
        };
        if let Some(t) = (new < old).then(surface).flatten().or_else(plane) {
            self.camera.target += (o + dir * t - self.camera.target) * (1.0 - new / old);
        }
        self.camera.distance = new;
    }

    /// Orbit, pan and zoom from the mouse.
    fn camera_input(&mut self, ui: &egui::Ui, response: &egui::Response, rect: egui::Rect, mesh: &Mesh) {
        let now = ui.input(|i| i.time);
        if self.step_turn(now) {
            ui.ctx().request_repaint();
        }
        // Camera controls.
        // Left button is for selecting. Orbit: right-drag or Alt+left-drag.
        // Pan: middle-drag, Shift+right-drag or Alt+Shift+left-drag.
        let d = response.drag_delta();
        let (alt, shift, ctrl) = ui.input(|i| (i.modifiers.alt, i.modifiers.shift, i.modifiers.command));
        let (orbit_button, pan_button) = if self.options.middle_orbit {
            (egui::PointerButton::Middle, egui::PointerButton::Secondary)
        } else {
            (egui::PointerButton::Secondary, egui::PointerButton::Middle)
        };
        // Alt+left-drag orbits only with right-button orbiting: with Blender's
        // mouse, Alt is for snapping while orbiting.
        let alt_left = !self.options.middle_orbit && response.dragged_by(egui::PointerButton::Primary) && alt;
        let pan = response.dragged_by(pan_button) || (response.dragged_by(orbit_button) && shift) || (alt_left && shift);
        let zoom = !pan && response.dragged_by(orbit_button) && ctrl;
        let orbit = !pan && !zoom && (response.dragged_by(orbit_button) || alt_left);
        if orbit {
            let (raw, side) = self.orbit_raw.get_or_insert((self.camera, if self.camera.flipped() { -1.0 } else { 1.0 }));
            let (dx, dy) = (d.x as f64 * 0.01, d.y as f64 * 0.01);
            if self.options.free_orbit {
                raw.turn(-dx, dy);
            } else {
                raw.tilt(-dx * *side, dy, Some(1.55));
            }
            let raw = *raw;
            if alt && !alt_left {
                // Snap to the nearest axis view, orthographic like one.
                let (y, p) = snap_to_axis_view(raw.yaw, raw.pitch);
                self.camera.yaw = y;
                self.camera.pitch = p;
                self.camera.up = None;
                if self.options.ortho_views && !self.camera.ortho {
                    self.camera.ortho = true;
                    self.camera.ortho_from_view = true;
                }
            } else {
                if d != egui::Vec2::ZERO {
                    self.camera.leave_view_ortho();
                }
                (self.camera.yaw, self.camera.pitch, self.camera.up) = (raw.yaw, raw.pitch, raw.up);
            }
        } else {
            self.orbit_raw = None;
        }
        if zoom {
            self.camera.distance = (self.camera.distance * (d.y as f64 * 0.01).exp()).max(NEAREST);
        } else if pan {
            let eye = self.camera.eye();
            let fwd = (self.camera.target - eye).normalize();
            let right = fwd.cross(self.camera.up_hint()).normalize();
            let up = right.cross(fwd);
            let scale = self.camera.distance * (self.camera.fov_y * 0.5).tan() * 2.0 / rect.height() as f64;
            self.camera.target += (-right * d.x as f64 + up * d.y as f64) * scale;
        }
        if response.hovered() {
            let mut scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if self.options.invert_zoom {
                scroll = -scroll;
            }
            if scroll != 0.0 {
                let old = self.camera.distance;
                let new = (old * (-scroll as f64 * 0.002).exp()).max(NEAREST);
                if let Some(pos) = response.hover_pos().filter(|_| self.options.zoom_to_mouse) {
                    self.zoom_at(new, rect, pos, mesh);
                }
                self.camera.distance = new;
            }
        }

    }

    /// Draw the view into its texture, `size` pixels; `ppp` scales line
    /// widths. Returns the view-projection, the eye and the forward direction
    /// (in mesh coordinates).
    pub fn render(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, size: [u32; 2], ppp: f32, dark: bool) -> (DMat4, DVec3, DVec3) {
        let gpu = self.gpu.get_or_insert_with(|| Gpu::new(device));
        gpu.ensure_targets(device, size);
        let aspect = size[0] as f64 / size[1].max(1) as f64;
        // Everything below works in mesh coordinates: picking, the shader.
        let vp = self.camera.view_proj(aspect, scene_radius(&self.model, self.radius.max(self.ghost_radius))) * self.model;
        let to_mesh = self.model.inverse();
        let eye = to_mesh.transform_point3(self.camera.seen_from());
        let forward = to_mesh.transform_vector3(self.camera.target - self.camera.eye()).normalize();
        let light = (Vec3::new(-0.4, -1.0, -0.6)).normalize();
        let all_conds = self.options.all_conds || self.options.force_all_conds;
        let edge = {
            let [r, g, b] = self.options.edge_colour.map(|c| c as f32 / 255.0);
            [r, g, b, self.options.edge_own_colour as u32 as f32]
        };
        let u = Uniforms {
            view_proj: vp.as_mat4().to_cols_array_2d(),
            eye: if self.camera.ortho {
                [-forward.x as f32, -forward.y as f32, -forward.z as f32, 0.0]
            } else {
                [eye.x as f32, eye.y as f32, eye.z as f32, 1.0]
            },
            light: [light.x, light.y, light.z, 0.0],
            // The shader scales its base width by `params.y` for edge lines
            // and by `params.w` for conditional lines.
            params: [
                if self.options.bfc { 1.0 } else if self.options.bfc_back { 2.0 } else { 0.0 },
                self.options.edge_scale * self.options.line_width / BASE_LINE_WIDTH,
                self.options.lighting as u32 as f32,
                self.options.cond_scale * if all_conds { self.options.cond_width } else { self.options.line_width } / BASE_LINE_WIDTH,
            ],
            highlight: [1.0, 0.62, 0.08, 0.55],
            view: [
                size[0] as f32,
                size[1] as f32,
                (BASE_LINE_WIDTH * ppp).max(1.0),
                all_conds as u32 as f32,
            ],
            // Their own look when they are what is looked at, else as edge lines.
            cond: if all_conds && self.options.cond_own_colour {
                let [r, g, b] = self.options.cond_colour.map(|c| c as f32 / 255.0);
                [r, g, b, 1.0]
            } else {
                edge
            },
            edge,
        };
        queue.write_buffer(&gpu.uniforms, 0, bytemuck::bytes_of(&u));

        let targets = gpu.targets.as_ref().unwrap();
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let c = if dark { self.options.background_dark } else { self.options.background_light };
            // The target is plain Rgba8Unorm, shown as is: bytes map straight across.
            let lin = |b: u8| b as f64 / 255.0;
            // First the floor and the solid faces, keeping their depth...
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("ldps faces"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &targets.msaa,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color { r: lin(c[0]), g: lin(c[1]), b: lin(c[2]), a: 1.0 }),
                            store: wgpu::StoreOp::Store,
                        },
                        depth_slice: None,
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &targets.depth,
                        depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                        stencil_ops: None,
                    }),
                    ..Default::default()
                });
                pass.set_bind_group(0, &gpu.bind_group, &[]);
                if self.options.floor {
                    gpu.floor.draw_lines(&mut pass, &gpu.lines);
                }
                if self.options.faces {
                    gpu.opaque.draw(&mut pass, &gpu.tri_opaque);
                    gpu.ghost.draw(&mut pass, &gpu.tri_opaque);
                }
            }
            // ... then the lines, tested against that depth at their middle
            // pixel (the depth is read-only here, so it can also be read in
            // the shader), the see-through faces and the highlights.
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ldps lines"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &targets.msaa,
                    resolve_target: Some(&targets.resolve),
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Discard },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &targets.depth,
                    depth_ops: None,
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_bind_group(0, &gpu.bind_group, &[]);
            pass.set_bind_group(1, &targets.depth_bind, &[]);
            if self.options.faces && self.options.face_wires {
                gpu.face_wire.draw_lines(&mut pass, &gpu.lines_front);
            }
            if !self.options.faces {
                gpu.wire.draw_lines(&mut pass, &gpu.lines_front);
            }
            if self.options.edges {
                gpu.edge.draw_lines(&mut pass, &gpu.lines_front);
            }
            if self.options.conds {
                gpu.cond.draw_lines(&mut pass, &gpu.lines_front);
            }
            if self.options.faces {
                gpu.trans.draw(&mut pass, &gpu.tri_trans);
            }
            gpu.sel_tris.draw(&mut pass, &gpu.overlay_tri_hidden);
            gpu.sel_tris.draw(&mut pass, &gpu.overlay_tri);
            gpu.sel_lines.draw_lines(&mut pass, &gpu.overlay_line);
        }
        queue.submit([encoder.finish()]);

        (vp, eye, forward)
    }
}

#[cfg(test)]
mod camera_tests {
    use super::*;

    fn rect() -> egui::Rect {
        egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(400.0, 300.0))
    }

    #[test]
    fn the_shader_compiles() {
        let module = naga::front::wgsl::parse_str(include_str!("shader.wgsl")).unwrap_or_else(|e| panic!("{}", e.emit_to_string("")));
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
            .validate(&module)
            .unwrap_or_else(|e| panic!("{e:?}"));
    }

    #[test]
    fn zooming_in_shows_a_gap_of_a_thousandth() {
        for ortho in [false, true] {
            let mut v = Viewport::default();
            v.camera.target = DVec3::new(20.0, -30.0, 10.0);
            v.camera.ortho = ortho;
            for _ in 0..200 {
                v.zoom_by(0.8);
            }
            let vp = v.camera.view_proj(4.0 / 3.0, 100.0);
            let at = |p: DVec3| project(&vp, rect(), p.to_array()).expect("in front of the camera, not cut off");
            let gap = at(v.camera.target).distance(at(v.camera.target + DVec3::Y * 0.001));
            assert!(gap > 15.0, "{gap}");
        }
    }

    #[test]
    fn zooming_in_goes_to_the_surface_under_the_mouse() {
        // A face well in front of the target.
        let t = ldps_core::Document::parse("3 16 -40 -40 -60 40 -40 -60 0 60 -60\n");
        let mesh = ldps_core::mesh::MeshBuilder {
            library: None,
            colours: &Default::default(),
            base_dir: None,
            main_colour: ldps_core::model::Colour::Code(16),
            cache: &mut Default::default(),
            open: None,
            focus: None,
        }
        .build(&t);
        for ortho in [false, true] {
            let mut v = Viewport::default();
            v.set_view(StdView::Front);
            v.camera.ortho = ortho;
            let vp = |v: &Viewport| v.camera.view_proj(4.0 / 3.0, 100.0);
            let p = DVec3::new(5.0, 3.0, -60.0);
            let pos = project(&vp(&v), rect(), p.to_array()).unwrap();
            for _ in 0..60 {
                let new = (v.camera.distance * 0.8).max(NEAREST);
                v.zoom_at(new, rect(), pos, &mesh);
                let now = project(&vp(&v), rect(), p.to_array()).expect("still in front of the camera");
                assert!(now.distance(pos) < 0.5, "it stays under the mouse: {now:?}");
            }
            assert!(v.camera.target.distance(p) < 0.1, "{:?}", v.camera.target);
            // Out again beside or over it: the target stays as deep.
            v.zoom_at(50.0, rect(), pos, &mesh);
            assert!((v.camera.target.z + 60.0).abs() < 0.1);
        }
    }

    #[test]
    fn orthographic_rays_are_parallel_and_the_target_is_centred() {
        let mut v = Viewport::default();
        v.set_view(StdView::Front);
        assert!(v.camera.ortho);
        let vp = v.camera.view_proj(4.0 / 3.0, 50.0);
        let (_, a) = ray(&vp, rect(), egui::pos2(10.0, 10.0));
        let (_, b) = ray(&vp, rect(), egui::pos2(390.0, 290.0));
        assert!(a.distance(b) < 1e-9);
        // The front view looks along +Z, at the front of the part.
        assert!(a.distance(DVec3::Z) < 1e-9);
        let c = project(&vp, rect(), [0.0, 0.0, 0.0]).unwrap();
        assert!((c.x - 200.0).abs() < 1e-3 && (c.y - 150.0).abs() < 1e-3);
    }

    #[test]
    fn top_view_is_straight_down_with_the_front_at_the_bottom() {
        let mut v = Viewport::default();
        v.set_view(StdView::Top);
        let vp = v.camera.view_proj(4.0 / 3.0, 50.0);
        let (_, d) = ray(&vp, rect(), egui::pos2(200.0, 150.0));
        // Down is +Y in LDraw.
        assert!(d.distance(DVec3::Y) < 1e-9);
        let front = project(&vp, rect(), [0.0, 0.0, -10.0]).unwrap();
        let back = project(&vp, rect(), [0.0, 0.0, 10.0]).unwrap();
        assert!(front.y > back.y);
        // Switching by hand turns it off for good.
        v.camera.ortho_from_view = true;
        v.toggle_ortho();
        assert!(!v.camera.ortho && !v.camera.ortho_from_view);
    }

    #[test]
    fn free_rotation_has_no_stop_and_starts_as_the_usual_one() {
        // A small step from upright goes where the usual orbit goes.
        let start = Camera { yaw: 0.0, pitch: 0.0, ..Default::default() };
        let (mut a, mut b) = (start, start);
        a.turn(0.2, 0.0);
        b.yaw += 0.2;
        assert!((a.eye() - b.eye()).length() < 1e-6);
        let (mut a, mut b) = (Camera::default(), Camera::default());
        a.turn(0.0, 0.2);
        b.pitch += 0.2;
        assert!((a.eye() - b.eye()).length() < 1e-6);
        // Over the top and all the way round, in steps, back to the start.
        let start = Camera::default();
        for (x, y) in [(0.0, 1.0), (1.0, 0.0), (0.6, -0.8)] {
            let mut c = start;
            let mut upside_down = false;
            for _ in 0..360 {
                let before = c;
                c.turn(x * 1f64.to_radians(), y * 1f64.to_radians());
                let up = c.up.unwrap();
                assert!((up.length() - 1.0).abs() < 1e-9 && up.dot(c.dir()).abs() < 1e-9);
                assert!(up.dot(before.up_hint()) > 0.8 || before.up.is_none(), "no jump");
                assert!(((c.eye() - before.eye()).length() / c.distance - 1f64.to_radians()).abs() < 1e-4, "even steps");
                upside_down |= up.y > 0.5;
            }
            assert!((c.eye() - start.eye()).length() < 1e-6, "{x} {y}");
            assert!(upside_down || x != 0.0);
        }
    }

    /// Run a turn to its end, in steps; gives the camera after each.
    fn run_turn(v: &mut Viewport, from: f64) -> Vec<Camera> {
        let mut all = vec![v.camera];
        for k in 1..100 {
            let more = v.step_turn(from + k as f64 * 0.01);
            all.push(v.camera);
            if !more {
                return all;
            }
        }
        panic!("it never ends");
    }

    fn sideways(c: &Camera) -> DVec3 {
        c.dir().cross(c.up_hint()).normalize()
    }

    #[test]
    fn a_click_on_an_axis_ball_turns_there_smoothly_and_again_to_the_other_side() {
        let mut v = Viewport::default();
        v.camera.target = DVec3::new(5.0, 0.0, 0.0);
        let middle = DVec3::new(10.0, 20.0, 30.0);
        for (axis, std) in [
            (DVec3::X, StdView::Right),
            (DVec3::NEG_X, StdView::Left),
            (DVec3::Y, StdView::Bottom),
            (DVec3::NEG_Y, StdView::Top),
            (DVec3::Z, StdView::Back),
            (DVec3::NEG_Z, StdView::Front),
        ] {
            v.turn_home(None, 0.0);
            run_turn(&mut v, 0.0);
            assert!(!v.camera.ortho, "home is in perspective");
            v.turn_to_axis(axis, Some(middle), 1.0);
            let steps = run_turn(&mut v, 1.0);
            assert!(steps.len() > 15, "smoothly: {}", steps.len());
            for w in steps.windows(2) {
                assert!(w[0].dir().angle_between(w[1].dir()) < 0.3 && sideways(&w[0]).dot(sideways(&w[1])) > 0.8, "no jump to {std:?}");
            }
            // The same as the standard view of that side.
            let mut s = Viewport::default();
            s.set_view(std);
            assert!(v.camera.dir().distance(s.camera.dir()) < 1e-9 && sideways(&v.camera).distance(sideways(&s.camera)) < 1e-6, "{std:?}");
            assert!(v.camera.ortho && v.camera.target.distance(middle) < 1e-9);
            v.turn_to_axis(axis, Some(middle), 2.0);
            run_turn(&mut v, 2.0);
            assert!(v.camera.dir().distance(-axis) < 1e-9, "again: the other side");
        }
        // Moving the view by hand ends the turn.
        v.turn_home(None, 3.0);
        assert!(v.step_turn(3.05));
        v.orbit_by(0.1, 0.0);
        let c = v.camera;
        assert!(!v.step_turn(3.1) && same_place(&c, &v.camera));
    }

    #[test]
    fn dragging_the_axis_balls_goes_over_the_top_and_the_other_drags_go_on_from_there() {
        let mut v = Viewport::default();
        v.set_view(StdView::Front);
        let step = egui::vec2(0.0, 5.0);
        let (mut flipped, start) = (0, v.camera);
        for k in 0..((std::f64::consts::TAU / 0.1) as usize) {
            let before = v.camera;
            v.drag_balls(step, k == 0);
            assert!(before.dir().angle_between(v.camera.dir()) < 0.11, "even steps");
            assert!(sideways(&before).dot(sideways(&v.camera)) > 0.99, "it never flips over by itself");
            flipped += v.camera.flipped() as usize;
        }
        assert!((29..=33).contains(&flipped), "half the way round is upside down: {flipped}");
        assert!(v.camera.dir().angle_between(start.dir()) < 0.11 && !v.camera.ortho);
        // Upside down, the part still follows the mouse sideways.
        for k in 0..30 {
            v.drag_balls(step, k == 0);
        }
        assert!(v.camera.flipped());
        let c = v.camera;
        v.drag_balls(egui::vec2(5.0, 0.0), true);
        let right = -sideways(&c);
        assert!(v.camera.dir().dot(right) < -1e-3 || v.camera.dir().dot(right) > 1e-3);
        let moved = v.camera.dir().dot(right).signum();
        let mut u = Viewport::default();
        u.set_view(StdView::Front);
        let r = -sideways(&u.camera);
        u.drag_balls(egui::vec2(5.0, 0.0), true);
        assert_eq!(moved, u.camera.dir().dot(r).signum(), "the same way as upright");
        // The usual orbit goes on from there, without a jump.
        let c = v.camera;
        v.orbit_by(0.05, 0.0);
        assert!(c.dir().angle_between(v.camera.dir()) < 0.06 && v.camera.flipped());
        // A tilted view from free rotation levels out on the way home.
        v.options.free_orbit = true;
        v.drag_balls(egui::vec2(30.0, 20.0), true);
        v.drag_balls(egui::vec2(-10.0, 40.0), false);
        v.turn_home(None, 0.0);
        v.step_turn(0.0);
        let steps = run_turn(&mut v, 0.0);
        for w in steps.windows(2) {
            assert!(sideways(&w[0]).dot(sideways(&w[1])) > 0.7, "no jump");
        }
        assert_eq!(v.camera.up, None);
        assert!((v.camera.pitch - Camera::default().pitch).abs() < 1e-9);
    }
}
