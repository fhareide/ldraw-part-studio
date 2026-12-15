//! Moving, turning and scaling in the 3D view: the transform orientations
//! (Global, Local, Normal), axis and plane locks, the gizmo on the selection,
//! and the guide line with steps along a locked axis. The guide line and its
//! steps follow Kinebrick Studio's (MIT), adapted.

use super::App;
use crate::viewport::project;
use eframe::egui::{self, Color32, Pos2, Stroke};
use glam::{DMat3, DMat4, DVec3, DVec4};
use ldps_core::mesh::Affine;
use ldps_core::model::{Kind, Vertex};
use std::collections::HashSet;

/// What a drag or a G / R / S does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Xform {
    Move,
    Rotate,
    Scale,
}

impl Xform {
    pub fn label(self) -> &'static str {
        match self {
            Xform::Move => "Move",
            Xform::Rotate => "Rotate",
            Xform::Scale => "Scale",
        }
    }
}

/// Which axes the gizmo and the axis locks use.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Orient {
    /// The file's own X, Y and Z.
    #[default]
    Global,
    /// A selected subfile's own axes (its matrix); the file's otherwise.
    Local,
    /// Z along the selected faces' normal (or those around the selected
    /// vertices); X along a selected edge or line when there is one.
    Normal,
}

impl Orient {
    pub const ALL: [Orient; 3] = [Orient::Global, Orient::Local, Orient::Normal];

    pub fn label(self) -> &'static str {
        match self {
            Orient::Global => "Global",
            Orient::Local => "Local",
            Orient::Normal => "Normal",
        }
    }

    pub fn next(self) -> Orient {
        match self {
            Orient::Global => Orient::Local,
            Orient::Local => Orient::Normal,
            Orient::Normal => Orient::Global,
        }
    }
}

/// A move along one axis, or in the plane of the other two (Shift).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lock {
    Axis(usize, Orient),
    Plane(usize, Orient),
}

impl Lock {
    pub fn axis(self) -> usize {
        match self {
            Lock::Axis(k, _) | Lock::Plane(k, _) => k,
        }
    }

    pub fn orient(self) -> Orient {
        match self {
            Lock::Axis(_, o) | Lock::Plane(_, o) => o,
        }
    }

    /// The lock after pressing axis key `k` (Shift: `plane`), as in Blender:
    /// first the global axis, then the same axis in `second` (the chosen
    /// orientation, or Normal while that is Global), then no lock.
    pub fn cycle(now: Option<Lock>, k: usize, plane: bool, second: Orient) -> Option<Lock> {
        let make = |o| if plane { Lock::Plane(k, o) } else { Lock::Axis(k, o) };
        match now {
            Some(l) if l == make(Orient::Global) && second != Orient::Global => Some(make(second)),
            Some(l) if l == make(Orient::Global) || l == make(second) => None,
            _ => Some(make(Orient::Global)),
        }
    }

    pub fn describe(self) -> String {
        let n = ["X", "Y", "Z"][self.axis()];
        match self {
            Lock::Axis(_, o) => format!("along {n} ({})", o.label()),
            Lock::Plane(_, o) => format!("not along {n} ({})", o.label()),
        }
    }
}

pub const COLOURS: [Color32; 3] = [Color32::from_rgb(230, 80, 80), Color32::from_rgb(110, 200, 90), Color32::from_rgb(90, 140, 240)];
const HOT: Color32 = Color32::from_rgb(255, 210, 60);
/// The gizmo's size on screen (points).
const GIZMO_PX: f32 = 80.0;
/// The middle handle's radius (points).
const MIDDLE: f32 = 9.0;
const RING: usize = 64;
/// How near the pointer must be to take a handle (points).
const REACH: f32 = 8.0;

/// `m` applied about `c`: p ↦ m (p − c) + c, with values within rounding of
/// a whole number made whole (so quarter turns give clean 0, 1 and −1).
pub fn affine_about(m: DMat3, c: DVec3) -> Affine {
    let t = c - m * c;
    let w = |x: f64| if (x - x.round()).abs() < 1e-12 { x.round() } else { x };
    let (x, y, z) = (m.x_axis, m.y_axis, m.z_axis);
    Affine([w(x.x), w(y.x), w(z.x), t.x, w(x.y), w(y.y), w(z.y), t.y, w(x.z), w(y.z), w(z.z), t.z])
}

/// The outer product d dᵀ.
fn outer(d: DVec3) -> DMat3 {
    DMat3::from_cols(d * d.x, d * d.y, d * d.z)
}

/// Scale by `f` along `d` only, or (plane) along everything but `d`.
pub fn scale_matrix(f: f64, lock: Option<(DVec3, bool)>) -> DMat3 {
    match lock {
        None => DMat3::from_diagonal(DVec3::splat(f)),
        Some((d, false)) => DMat3::IDENTITY + outer(d) * (f - 1.0),
        Some((d, true)) => DMat3::IDENTITY * f + outer(d) * (1.0 - f),
    }
}

/// Right-handed axes with Z along `z`, X as near the file's X as it can be.
fn from_z(z: DVec3) -> DMat3 {
    let mut x = DVec3::X - z * z.x;
    if x.length() < 1e-6 {
        x = DVec3::Z - z * z.z;
    }
    let x = x.normalize();
    DMat3::from_cols(x, z.cross(x), z)
}

/// Unit, square axes from a subfile's matrix (columns), keeping its handedness.
fn orthonormal(m: DMat3) -> Option<DMat3> {
    let x = m.x_axis.try_normalize()?;
    let y = (m.y_axis - x * x.dot(m.y_axis)).try_normalize()?;
    let mut z = x.cross(y);
    if z.dot(m.z_axis) < 0.0 {
        z = -z;
    }
    Some(DMat3::from_cols(x, y, z))
}

impl App {
    /// The axes (columns X, Y, Z) of an orientation for what is selected.
    pub(super) fn orient_basis(&self, o: Orient) -> DMat3 {
        match o {
            Orient::Global => DMat3::IDENTITY,
            Orient::Local => self.local_basis().unwrap_or(DMat3::IDENTITY),
            Orient::Normal => self.normal_basis(),
        }
    }

    /// The first selected subfile reference's own axes.
    fn local_basis(&self) -> Option<DMat3> {
        self.target_lines().iter().find_map(|&i| match &self.doc.lines[i].kind {
            Kind::Ref(r) => {
                let m = r.mat_f();
                orthonormal(DMat3::from_cols(DVec3::new(m[0], m[3], m[6]), DVec3::new(m[1], m[4], m[7]), DVec3::new(m[2], m[5], m[8])))
            }
            _ => None,
        })
    }

    fn normal_basis(&self) -> DMat3 {
        let sel: HashSet<Vertex> = self.sel.verts.iter().copied().collect();
        // Faces' normals, turned to agree with the first, so faces wound
        // either way add up rather than cancel.
        let add = |sum: &mut DVec3, n: DVec3| *sum += if sum.dot(n) < 0.0 { -n } else { n };
        let (mut inside, mut around) = (DVec3::ZERO, DVec3::ZERO);
        let mut along: Option<DVec3> = None;
        let mut picked_ref = false;
        for (i, l) in self.doc.lines.iter().enumerate() {
            let picked = self.sel.lines.contains(&i);
            let v = l.kind.vertices();
            let p: Vec<DVec3> = v.iter().map(|x| DVec3::from(x.f())).collect();
            match &l.kind {
                Kind::Tri(_) | Kind::Quad(_) => {
                    let n = if p.len() == 4 { (p[2] - p[0]).cross(p[3] - p[1]) } else { (p[1] - p[0]).cross(p[2] - p[0]) };
                    if picked || (!sel.is_empty() && v.iter().all(|x| sel.contains(x))) {
                        add(&mut inside, n);
                    } else if v.iter().any(|x| sel.contains(x)) {
                        add(&mut around, n);
                    }
                }
                Kind::Line(_) | Kind::Cond(_) if picked || (sel.contains(&v[0]) && sel.contains(&v[1])) => {
                    along.get_or_insert(p[1] - p[0]);
                }
                Kind::Ref(_) if picked => picked_ref = true,
                _ => {}
            }
        }
        if along.is_none() && self.sel.verts.len() == 2 {
            along = Some(DVec3::from(self.sel.verts[1].f()) - DVec3::from(self.sel.verts[0].f()));
        }
        let z = if inside.length() > 1e-9 { inside } else { around };
        match (z.try_normalize(), along.and_then(|a| a.try_normalize())) {
            (Some(z), Some(a)) => match (a - z * z.dot(a)).try_normalize() {
                Some(x) => DMat3::from_cols(x, z.cross(x), z),
                None => from_z(z),
            },
            (Some(z), None) => from_z(z),
            (None, Some(x)) => {
                let z = x.any_orthonormal_vector();
                DMat3::from_cols(x, z.cross(x), z)
            }
            (None, None) if picked_ref => self.local_basis().unwrap_or(DMat3::IDENTITY),
            (None, None) => DMat3::IDENTITY,
        }
    }
}

/// A gizmo handle: along or about axis 0–2 of the orientation, or 3, the
/// middle (move in the view's plane, scale evenly, turn about the view).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Handle {
    pub kind: Xform,
    pub axis: usize,
}

/// The gizmo's handles as lines on screen, at `c` with `basis`'s axes.
pub fn handles(kind: Xform, vp: &DMat4, rect: egui::Rect, c: DVec3, basis: DMat3, forward: DVec3) -> Vec<(Handle, Vec<Pos2>)> {
    let screen = |p: DVec3| project(vp, rect, p.to_array());
    let Some(cs) = screen(c) else { return vec![] };
    let Some(ppu) = screen(c + forward.any_orthonormal_vector()).map(|p| p.distance(cs) as f64).filter(|d| *d > 1e-9) else {
        return vec![];
    };
    let size = GIZMO_PX as f64 / ppu;
    let circle = |r: f32| (0..=RING).map(|i| cs + egui::Vec2::angled(std::f32::consts::TAU * i as f32 / RING as f32) * r).collect::<Vec<_>>();
    let mut out = vec![];
    for k in 0..3 {
        let a = basis.col(k);
        let line: Option<Vec<Pos2>> = match kind {
            Xform::Move | Xform::Scale => [c + a * size * 0.22, c + a * size].into_iter().map(screen).collect(),
            Xform::Rotate => {
                let (u, w) = (basis.col((k + 1) % 3), basis.col((k + 2) % 3));
                (0..=RING)
                    .map(|i| {
                        let t = std::f64::consts::TAU * i as f64 / RING as f64;
                        screen(c + (u * t.cos() + w * t.sin()) * size * 0.85)
                    })
                    .collect()
            }
        };
        if let Some(line) = line {
            out.push((Handle { kind, axis: k }, line));
        }
    }
    let middle = match kind {
        Xform::Rotate => circle(GIZMO_PX * 1.05),
        _ => circle(MIDDLE),
    };
    out.push((Handle { kind, axis: 3 }, middle));
    out
}

fn distance(line: &[Pos2], p: Pos2) -> f32 {
    line.windows(2)
        .map(|w| {
            let d = w[1] - w[0];
            let t = if d.length_sq() > 0.0 { ((p - w[0]).dot(d) / d.length_sq()).clamp(0.0, 1.0) } else { 0.0 };
            (w[0] + d * t).distance(p)
        })
        .fold(f32::MAX, f32::min)
}

/// The handle under `p` (the nearest within reach; inside the middle circle
/// of Move and Scale counts too).
pub fn hit(handles: &[(Handle, Vec<Pos2>)], p: Pos2) -> Option<Handle> {
    handles
        .iter()
        .map(|(h, l)| {
            let mut d = distance(l, p);
            if h.axis == 3 && h.kind != Xform::Rotate && l.len() > 2 {
                let c = l.iter().fold(egui::Vec2::ZERO, |s, q| s + q.to_vec2()) / l.len() as f32;
                if c.to_pos2().distance(p) < MIDDLE {
                    d = 0.0;
                }
            }
            (*h, d)
        })
        .filter(|(_, d)| *d < REACH)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(h, _)| h)
}

pub fn draw(painter: &egui::Painter, handles: &[(Handle, Vec<Pos2>)], hot: Option<Handle>) {
    for (h, line) in handles {
        let lit = hot == Some(*h);
        let colour = if lit {
            HOT
        } else if h.axis == 3 {
            Color32::from_white_alpha(170)
        } else {
            COLOURS[h.axis]
        };
        let width = if lit { 3.5 } else { 2.5 };
        if h.axis == 3 {
            painter.add(egui::Shape::line(line.clone(), Stroke::new(if lit { 2.5 } else { 1.5 }, colour)));
            continue;
        }
        painter.add(egui::Shape::line(line.clone(), Stroke::new(width, colour)));
        if let [a, b] = line[..] {
            let d = (b - a).normalized();
            let n = egui::vec2(-d.y, d.x);
            match h.kind {
                // An arrowhead, or a box at the end of a scale handle.
                Xform::Move => {
                    painter.add(egui::Shape::convex_polygon(vec![b + d * 11.0, b + n * 5.0, b - n * 5.0], colour, Stroke::NONE));
                }
                Xform::Scale => {
                    painter.rect_filled(egui::Rect::from_center_size(b, egui::vec2(9.0, 9.0)), 1.0, colour);
                }
                Xform::Rotate => {}
            }
        }
    }
}

/// Where the orientation name sits under the gizmo: a click cycles it.
pub fn orient_pill(vp: &DMat4, rect: egui::Rect, c: DVec3, kind: Xform, painter: &egui::Painter, text: &str) -> Option<egui::Rect> {
    let cs = project(vp, rect, c.to_array())?;
    let below = if kind == Xform::Rotate { GIZMO_PX * 1.05 + 16.0 } else { GIZMO_PX * 0.55 + 22.0 };
    let galley = painter.layout_no_wrap(text.to_string(), egui::FontId::proportional(11.0), Color32::WHITE);
    let r = egui::Rect::from_center_size(cs + egui::vec2(0.0, below), galley.size() + egui::vec2(12.0, 4.0));
    Some(r)
}

/// Blender's guide line for a locked axis: the line through `c` along
/// `dir`, as far as it shows in the view.
pub fn guide_line(vp: &DMat4, view: egui::Rect, c: DVec3, dir: DVec3) -> Option<[Pos2; 2]> {
    let a = *vp * c.extend(1.0);
    let d = *vp * (c + dir.normalize_or_zero()).extend(1.0) - a;
    let (mut t0, mut t1) = (-1e7, 1e7);
    let near = 1e-4;
    if d.w.abs() < 1e-12 {
        if a.w < near {
            return None;
        }
    } else {
        let tc = (near - a.w) / d.w;
        if d.w > 0.0 { t0 = f64::max(t0, tc) } else { t1 = f64::min(t1, tc) }
    }
    if t0 >= t1 {
        return None;
    }
    let (x0, y0, w, h) = (view.min.x as f64, view.min.y as f64, view.width() as f64, view.height() as f64);
    let px = |t: f64| {
        let p: DVec4 = a + d * t;
        glam::DVec2::new(x0 + (p.x / p.w * 0.5 + 0.5) * w, y0 + (0.5 - p.y / p.w * 0.5) * h)
    };
    let (p0, p1) = (px(t0), px(t1));
    // Liang–Barsky: the part of p0–p1 inside the view (a little past its edges).
    let (lo, hi) = (glam::DVec2::new(x0 - 8.0, y0 - 8.0), glam::DVec2::new(x0 + w + 8.0, y0 + h + 8.0));
    let dp = p1 - p0;
    let (mut u0, mut u1) = (0.0f64, 1.0f64);
    for (q, r) in [(-dp.x, p0.x - lo.x), (dp.x, hi.x - p0.x), (-dp.y, p0.y - lo.y), (dp.y, hi.y - p0.y)] {
        if q.abs() < 1e-12 {
            if r < 0.0 {
                return None;
            }
        } else if q < 0.0 {
            u0 = u0.max(r / q);
        } else {
            u1 = u1.min(r / q);
        }
    }
    if u0 >= u1 {
        return None;
    }
    let at = |u: f64| {
        let p = p0 + dp * u;
        egui::pos2(p.x as f32, p.y as f32)
    };
    Some([at(u0), at(u1)])
}

/// Ticks closer than this (points, near the selection) are thinned out to
/// every 2nd, 5th, 10th ...
const TICK_GAP: f32 = 7.0;
/// Half a tick's length, and a stud's (every 20 LDU), in points.
const TICK: f32 = 2.5;
const STUD_TICK: f32 = 4.5;
/// Ticks show this far (LDU) either side of where the selection is, fading out.
const TICK_REACH: f64 = 120.0;
const TICK_ALPHA: f32 = 0.8;

/// Small ticks across a guide line where a move lands, at `centre + dir * m * step`,
/// around `now` (how far it has moved along the line), fading out within
/// [`TICK_REACH`].
#[allow(clippy::too_many_arguments)]
pub fn draw_steps(painter: &egui::Painter, vp: &DMat4, view: egui::Rect, centre: DVec3, dir: DVec3, now: f64, step: f64, colour: Color32) {
    if step <= 0.0 {
        return;
    }
    let at = |m: i64| project(vp, view, (centre + dir * (m as f64 * step)).to_array());
    let m0 = (now / step).round() as i64;
    let (Some(a), Some(b)) = (at(m0), at(m0 + 1)) else { return };
    let gap = a.distance(b);
    if gap < 0.5 {
        return;
    }
    let every =
        [1i64, 2, 5].iter().flat_map(|&k| (0..6).map(move |e| k * 10i64.pow(e))).filter(|&k| gap * k as f32 >= TICK_GAP).min().unwrap_or(1);
    let across = (b - a).normalized().rot90();
    // Whole studs (multiples of 20 LDU moved) get longer ticks, while the ticks are finer than studs.
    let stud = |m: i64| {
        let r = (m as f64 * step).rem_euclid(20.0);
        step * (every as f64) < 20.0 - 1e-6 && r.min(20.0 - r) < 1e-6
    };
    let reach = (TICK_REACH / step).ceil() as i64 + every;
    let mut m = (m0 - reach).div_euclid(every) * every;
    while m <= m0 + reach {
        let d = ((m as f64 * step - now).abs() / TICK_REACH).min(1.0) as f32;
        let fade = TICK_ALPHA * (1.0 - d * d * (3.0 - 2.0 * d));
        if fade > 0.02
            && let Some(p) = at(m)
            && view.contains(p)
        {
            let h = if stud(m) { STUD_TICK } else { TICK };
            painter.line_segment([p - across * h, p + across * h], Stroke::new(1.0, colour.gamma_multiply(fade)));
        }
        m += every;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axis_keys_cycle_global_then_the_chosen_orientation_then_off() {
        let n = Orient::Normal;
        let a = Lock::cycle(None, 0, false, n);
        assert_eq!(a, Some(Lock::Axis(0, Orient::Global)));
        let b = Lock::cycle(a, 0, false, n);
        assert_eq!(b, Some(Lock::Axis(0, n)));
        assert_eq!(Lock::cycle(b, 0, false, n), None);
        // Another axis starts again at Global; Shift gives the plane.
        assert_eq!(Lock::cycle(b, 1, false, n), Some(Lock::Axis(1, Orient::Global)));
        assert_eq!(Lock::cycle(b, 1, true, n), Some(Lock::Plane(1, Orient::Global)));
    }

    #[test]
    fn transforms_about_a_point() {
        let c = DVec3::new(10.0, 0.0, 0.0);
        let q = affine_about(DMat3::from_axis_angle(DVec3::Y, std::f64::consts::FRAC_PI_2), c);
        let p = q.apply([20.0, 0.0, 0.0]);
        assert!((p[0] - 10.0).abs() < 1e-9 && (p[2] + 10.0).abs() < 1e-9, "{p:?}");
        // Scaling along X only leaves Y and Z alone.
        let s = affine_about(scale_matrix(2.0, Some((DVec3::X, false))), DVec3::ZERO);
        assert_eq!(s.apply([1.0, 1.0, 1.0]), [2.0, 1.0, 1.0]);
        let s = affine_about(scale_matrix(2.0, Some((DVec3::X, true))), DVec3::ZERO);
        assert_eq!(s.apply([1.0, 1.0, 1.0]), [1.0, 2.0, 2.0]);
    }
}
