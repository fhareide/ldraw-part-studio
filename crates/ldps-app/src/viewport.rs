//! The 3D view: orbit camera, wgpu renderer drawing to an offscreen texture,
//! highlight of selected lines, and picking.

use eframe::egui;
use bytemuck::{Pod, Zeroable};
use egui_wgpu::wgpu;
use egui_wgpu::wgpu::util::DeviceExt;
use glam::{DMat4, DVec3, DVec4, Mat4, Vec3};
use ldps_core::mesh::{Mesh, Winding};
use std::collections::HashSet;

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

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LineVertex {
    pos: [f32; 3],
    color: [u8; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniforms {
    view_proj: [[f32; 4]; 4],
    eye: [f32; 4],
    light: [f32; 4],
    params: [f32; 4],
    highlight: [f32; 4],
}

/// Right-handed view matrix (camera looks down its -Z).
fn look_at_rh(eye: DVec3, target: DVec3, up: DVec3) -> DMat4 {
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
fn perspective_rh(fov_y: f64, aspect: f64, near: f64, far: f64) -> DMat4 {
    let h = 1.0 / (fov_y * 0.5).tan();
    let r = far / (near - far);
    DMat4::from_cols(
        DVec4::new(h / aspect, 0.0, 0.0, 0.0),
        DVec4::new(0.0, h, 0.0, 0.0),
        DVec4::new(0.0, 0.0, r, -1.0),
        DVec4::new(0.0, 0.0, r * near, 0.0),
    )
}

#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub target: DVec3,
    pub distance: f64,
    /// Radians around the vertical axis.
    pub yaw: f64,
    /// Radians above the horizon.
    pub pitch: f64,
    pub fov_y: f64,
}

impl Default for Camera {
    fn default() -> Self {
        Camera {
            target: DVec3::ZERO,
            distance: 200.0,
            yaw: (-35f64).to_radians(),
            pitch: 30f64.to_radians(),
            fov_y: 30f64.to_radians(),
        }
    }
}

impl Camera {
    /// LDraw: -Y is up, the front of a part faces -Z.
    pub fn eye(&self) -> DVec3 {
        let dir = DVec3::new(
            self.pitch.cos() * self.yaw.sin(),
            -self.pitch.sin(),
            -self.pitch.cos() * self.yaw.cos(),
        );
        self.target + dir * self.distance
    }

    pub fn view_proj(&self, aspect: f64, radius: f64) -> DMat4 {
        let view = look_at_rh(self.eye(), self.target, DVec3::NEG_Y);
        let near = (self.distance - radius * 2.0).max(self.distance * 0.01).max(0.01);
        let far = self.distance + radius * 2.0 + 10.0;
        perspective_rh(self.fov_y, aspect.max(0.01), near, far) * view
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
}

struct Gpu {
    tri_opaque: wgpu::RenderPipeline,
    tri_trans: wgpu::RenderPipeline,
    lines: wgpu::RenderPipeline,
    overlay_tri: wgpu::RenderPipeline,
    overlay_line: wgpu::RenderPipeline,
    uniforms: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    targets: Option<Targets>,
    texture_id: Option<egui::TextureId>,
    opaque: Buf,
    trans: Buf,
    edge: Buf,
    cond: Buf,
    sel_tris: Buf,
    sel_lines: Buf,
}

pub struct ViewOptions {
    pub bfc: bool,
    pub edges: bool,
    pub conds: bool,
    pub lighting: bool,
}

impl Default for ViewOptions {
    fn default() -> Self {
        ViewOptions { bfc: false, edges: true, conds: true, lighting: true }
    }
}

pub struct Viewport {
    pub camera: Camera,
    pub options: ViewOptions,
    gpu: Option<Gpu>,
    mesh_version: u64,
    selection_key: (u64, Vec<usize>),
    radius: f64,
    framed: bool,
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
    Some(egui::pos2(
        rect.left() + ((x + 1.0) * 0.5) as f32 * rect.width(),
        rect.top() + ((1.0 - y) * 0.5) as f32 * rect.height(),
    ))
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
    const TRI: [wgpu::VertexAttribute; 4] =
        wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Unorm8x4, 3 => Uint32];
    const LINE: [wgpu::VertexAttribute; 2] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Unorm8x4];
    (
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<TriVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &TRI,
        },
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<LineVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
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
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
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
        let (tri_layout, line_layout) = vertex_layouts();

        let make = |label: &str,
                    vs: &str,
                    fs: &str,
                    vbuf: &wgpu::VertexBufferLayout,
                    topology: wgpu::PrimitiveTopology,
                    depth_write: bool,
                    depth_compare: wgpu::CompareFunction,
                    bias: wgpu::DepthBiasState| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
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
        use wgpu::CompareFunction::{Always, LessEqual};
        use wgpu::PrimitiveTopology::{LineList, TriangleList};
        // Faces are pushed back a little so edge lines on them always win.
        let face_bias = wgpu::DepthBiasState { constant: 2, slope_scale: 1.5, clamp: 0.0 };
        let none = wgpu::DepthBiasState::default();
        Gpu {
            tri_opaque: make("faces", "vs_tri", "fs_tri", &tri_layout, TriangleList, true, LessEqual, face_bias),
            tri_trans: make("transparent faces", "vs_tri", "fs_tri", &tri_layout, TriangleList, false, LessEqual, face_bias),
            lines: make("lines", "vs_line", "fs_line", &line_layout, LineList, true, LessEqual, none),
            overlay_tri: make("highlight faces", "vs_tri", "fs_overlay", &tri_layout, TriangleList, false, Always, none),
            overlay_line: make("highlight lines", "vs_line", "fs_line", &line_layout, LineList, false, Always, none),
            uniforms,
            bind_group,
            targets: None,
            texture_id: None,
            opaque: Buf::empty(),
            trans: Buf::empty(),
            edge: Buf::empty(),
            cond: Buf::empty(),
            sel_tris: Buf::empty(),
            sel_lines: Buf::empty(),
        }
    }

    fn ensure_targets(&mut self, rs: &egui_wgpu::RenderState, size: [u32; 2]) {
        if self.targets.as_ref().is_some_and(|t| t.size == size) {
            return;
        }
        let device = &rs.device;
        let tex = |label, format, samples, usage| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: samples,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let attach = wgpu::TextureUsages::RENDER_ATTACHMENT;
        let targets = Targets {
            size,
            msaa: tex("ldps msaa", COLOR_FORMAT, SAMPLES, attach),
            depth: tex("ldps depth", DEPTH_FORMAT, SAMPLES, attach),
            resolve: tex("ldps view", COLOR_FORMAT, 1, attach | wgpu::TextureUsages::TEXTURE_BINDING),
        };
        let mut renderer = rs.renderer.write();
        match self.texture_id {
            Some(id) => renderer.update_egui_texture_from_wgpu_texture(device, &targets.resolve, wgpu::FilterMode::Linear, id),
            None => {
                self.texture_id =
                    Some(renderer.register_native_texture(device, &targets.resolve, wgpu::FilterMode::Linear))
            }
        }
        self.targets = Some(targets);
    }
}

fn f3(p: [f64; 3]) -> [f32; 3] {
    [p[0] as f32, p[1] as f32, p[2] as f32]
}

fn tri_vertices(mesh: &Mesh, keep: impl Fn(usize) -> bool) -> Vec<TriVertex> {
    let mut out = Vec::new();
    for (i, t) in mesh.tris.iter().enumerate() {
        if !keep(i) {
            continue;
        }
        let a = DVec3::from(t.p[0]);
        let n = (DVec3::from(t.p[1]) - a).cross(DVec3::from(t.p[2]) - a).normalize_or_zero();
        let flags = (t.winding == Winding::Ccw) as u32;
        for p in t.p {
            out.push(TriVertex { pos: f3(p), normal: f3(n.into()), color: rgba(t.colour), flags });
        }
    }
    out
}

impl Default for Viewport {
    fn default() -> Self {
        Viewport {
            camera: Camera::default(),
            options: ViewOptions::default(),
            gpu: None,
            mesh_version: u64::MAX,
            selection_key: (u64::MAX, vec![]),
            radius: 100.0,
            framed: false,
        }
    }
}

impl Viewport {
    /// Frame the whole mesh on the next draw.
    pub fn reframe(&mut self) {
        self.framed = false;
    }

    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        rs: &egui_wgpu::RenderState,
        mesh: &Mesh,
        mesh_version: u64,
        selection: &[usize],
        allow_orbit: bool,
    ) -> ViewResult {
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
        let ppp = ui.ctx().pixels_per_point();
        let size = [((rect.width() * ppp) as u32).max(1), ((rect.height() * ppp) as u32).max(1)];
        let gpu = self.gpu.get_or_insert_with(|| Gpu::new(&rs.device));
        gpu.ensure_targets(rs, size);

        if self.mesh_version != mesh_version {
            self.mesh_version = mesh_version;
            let opaque = tri_vertices(mesh, |i| mesh.tris[i].colour[3] == 255);
            let trans = tri_vertices(mesh, |i| mesh.tris[i].colour[3] < 255);
            let edges: Vec<LineVertex> = mesh
                .lines
                .iter()
                .flat_map(|l| l.p.map(|p| LineVertex { pos: f3(p), color: rgba(l.colour) }))
                .collect();
            gpu.opaque.set(&rs.device, &opaque, "faces");
            gpu.trans.set(&rs.device, &trans, "transparent faces");
            gpu.edge.set(&rs.device, &edges, "edges");
            if let Some((lo, hi)) = mesh.bounds() {
                let (lo, hi) = (DVec3::from(lo), DVec3::from(hi));
                self.radius = ((hi - lo).length() * 0.5).max(1.0);
                if !self.framed {
                    self.camera.frame(lo, hi);
                    self.framed = true;
                }
            }
            self.selection_key.0 = u64::MAX;
        }

        // Highlight of the selected text lines.
        if self.selection_key.0 != mesh_version || self.selection_key.1 != selection {
            self.selection_key = (mesh_version, selection.to_vec());
            let selected: HashSet<u32> = selection.iter().map(|&l| l as u32).collect();
            let tris = tri_vertices(mesh, |i| selected.contains(&mesh.tris[i].source));
            let hl = [255, 200, 40, 255];
            let lines: Vec<LineVertex> = mesh
                .lines
                .iter()
                .filter(|l| selected.contains(&l.source))
                .flat_map(|l| l.p)
                .chain(mesh.conds.iter().filter(|c| selected.contains(&c.source)).flat_map(|c| [c.p[0], c.p[1]]))
                .map(|p| LineVertex { pos: f3(p), color: hl })
                .collect();
            gpu.sel_tris.set(&rs.device, &tris, "highlight faces");
            gpu.sel_lines.set(&rs.device, &lines, "highlight lines");
        }

        // Camera controls.
        let d = if allow_orbit { response.drag_delta() } else { egui::Vec2::ZERO };
        if response.dragged_by(egui::PointerButton::Primary) && !ui.input(|i| i.modifiers.shift) {
            self.camera.yaw -= d.x as f64 * 0.01;
            self.camera.pitch = (self.camera.pitch + d.y as f64 * 0.01).clamp(-1.55, 1.55);
        } else if response.dragged_by(egui::PointerButton::Secondary)
            || response.dragged_by(egui::PointerButton::Middle)
            || response.dragged_by(egui::PointerButton::Primary)
        {
            let eye = self.camera.eye();
            let fwd = (self.camera.target - eye).normalize();
            let right = fwd.cross(DVec3::NEG_Y).normalize();
            let up = right.cross(fwd);
            let scale = self.camera.distance * (self.camera.fov_y * 0.5).tan() * 2.0 / rect.height() as f64;
            self.camera.target += (-right * d.x as f64 + up * d.y as f64) * scale;
        }
        if response.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                self.camera.distance = (self.camera.distance * (-scroll as f64 * 0.002).exp()).max(0.5);
            }
        }

        let aspect = rect.width() as f64 / rect.height().max(1.0) as f64;
        let vp = self.camera.view_proj(aspect, self.radius);

        // Conditional lines: shown when both control points are on the same side.
        let conds: Vec<LineVertex> = if self.options.conds {
            let project = |p: [f64; 3]| {
                let c = vp * DVec4::new(p[0], p[1], p[2], 1.0);
                (c.x / c.w, c.y / c.w)
            };
            mesh.conds
                .iter()
                .filter(|c| {
                    let [p0, p1, c0, c1] = c.p.map(project);
                    let side = |q: (f64, f64)| (p1.0 - p0.0) * (q.1 - p0.1) - (p1.1 - p0.1) * (q.0 - p0.0);
                    side(c0) * side(c1) > 0.0
                })
                .flat_map(|c| [c.p[0], c.p[1]].map(|p| LineVertex { pos: f3(p), color: rgba(c.colour) }))
                .collect()
        } else {
            vec![]
        };
        gpu.cond.set(&rs.device, &conds, "cond lines");

        let eye = self.camera.eye();
        let light = (Vec3::new(-0.4, -1.0, -0.6)).normalize();
        let dark = ui.visuals().dark_mode;
        let u = Uniforms {
            view_proj: Mat4::from(vp.as_mat4()).to_cols_array_2d(),
            eye: [eye.x as f32, eye.y as f32, eye.z as f32, 1.0],
            light: [light.x, light.y, light.z, 0.0],
            params: [self.options.bfc as u32 as f32, 0.0, self.options.lighting as u32 as f32, 0.0],
            highlight: [1.0, 0.75, 0.1, 0.45],
        };
        rs.queue.write_buffer(&gpu.uniforms, 0, bytemuck::bytes_of(&u));

        let targets = gpu.targets.as_ref().unwrap();
        let mut encoder = rs.device.create_command_encoder(&Default::default());
        {
            let bg = if dark { 0.13 } else { 0.94 };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ldps 3d"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &targets.msaa,
                    resolve_target: Some(&targets.resolve),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r: bg, g: bg + 0.01, b: bg + 0.03, a: 1.0 }),
                        store: wgpu::StoreOp::Discard,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &targets.depth,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_bind_group(0, &gpu.bind_group, &[]);
            gpu.opaque.draw(&mut pass, &gpu.tri_opaque);
            if self.options.edges {
                gpu.edge.draw(&mut pass, &gpu.lines);
            }
            gpu.cond.draw(&mut pass, &gpu.lines);
            gpu.trans.draw(&mut pass, &gpu.tri_trans);
            gpu.sel_tris.draw(&mut pass, &gpu.overlay_tri);
            gpu.sel_lines.draw(&mut pass, &gpu.overlay_line);
        }
        rs.queue.submit([encoder.finish()]);

        if let Some(id) = gpu.texture_id {
            ui.painter().image(
                id,
                rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        }
        ViewResult { response, rect, view_proj: vp, eye, forward: (self.camera.target - eye).normalize() }
    }
}
