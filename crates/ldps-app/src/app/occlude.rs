//! What can be seen from the camera, so a click or a box picks what is in
//! front and not what is hidden behind faces.
//!
//! Faces are sorted into screen tiles by their projected bounds; a point is
//! hidden when a face in its tile lies between it and the camera. A point on
//! a face (the face's own corners, an edge line along it) is not hidden by
//! that face.

use crate::viewport::{ViewResult, project, ray};
use eframe::egui::{Pos2, Rect};
use std::collections::HashSet;
use ldps_core::mesh::{CONTEXT, Mesh, ray_triangle};

const TILE: f32 = 24.0;

pub struct Occluder<'a> {
    mesh: &'a Mesh,
    vp: glam::DMat4,
    rect: Rect,
    cols: usize,
    rows: usize,
    tiles: Vec<Vec<u32>>,
}

impl<'a> Occluder<'a> {
    /// With `context`, the part around an edited subfile hides things too
    /// (it is drawn solid when editing in place).
    pub fn with_context(mesh: &'a Mesh, v: &ViewResult, context: bool) -> Occluder<'a> {
        let rect = v.rect;
        let cols = (rect.width() / TILE).ceil().max(1.0) as usize;
        let rows = (rect.height() / TILE).ceil().max(1.0) as usize;
        let mut tiles = vec![Vec::new(); cols * rows];
        for (i, t) in mesh.tris.iter().enumerate() {
            // The part around a subfile is drawn see-through: it hides nothing.
            if (t.source == CONTEXT && !context) || t.colour[3] < 255 {
                continue;
            }
            let pts: Vec<Pos2> = t.p.iter().filter_map(|&p| project(&v.view_proj, rect, p)).collect();
            if pts.is_empty() {
                continue; // behind the camera
            }
            let (mut lo, mut hi) = (pts[0], pts[0]);
            for p in &pts[1..] {
                lo = lo.min(*p);
                hi = hi.max(*p);
            }
            if pts.len() < 3 {
                // It goes past the camera: it may be anywhere in the view.
                (lo, hi) = (rect.min, rect.max);
            }
            let cell = |x: f32, y: f32| {
                (
                    (((x - rect.left()) / TILE).floor().max(0.0) as usize).min(cols - 1),
                    (((y - rect.top()) / TILE).floor().max(0.0) as usize).min(rows - 1),
                )
            };
            if hi.x < rect.left() || hi.y < rect.top() || lo.x > rect.right() || lo.y > rect.bottom() {
                continue;
            }
            let (c0, r0) = cell(lo.x, lo.y);
            let (c1, r1) = cell(hi.x, hi.y);
            for r in r0..=r1 {
                for c in c0..=c1 {
                    tiles[r * cols + c].push(i as u32);
                }
            }
        }
        Occluder { mesh, vp: v.view_proj, rect, cols, rows, tiles }
    }

    /// Whether a point in the model can be seen from the camera.
    pub fn visible(&self, p: [f64; 3]) -> bool {
        let Some(s) = project(&self.vp, self.rect, p) else { return false };
        if !self.rect.contains(s) {
            return true; // off screen: nothing to compare against
        }
        let (o, d) = ray(&self.vp, self.rect, s);
        let dist = (glam::DVec3::from(p) - o).dot(d);
        // Faces through the point itself do not hide it.
        let eps = 1e-3 * dist.abs().max(1.0) + 0.02;
        let c = (((s.x - self.rect.left()) / TILE) as usize).min(self.cols - 1);
        let r = (((s.y - self.rect.top()) / TILE) as usize).min(self.rows - 1);
        !self.tiles[r * self.cols + c]
            .iter()
            .any(|&i| ray_triangle(o.into(), d.into(), &self.mesh.tris[i as usize].p).is_some_and(|t| t < dist - eps))
    }

    /// The line (source) of the front face at a screen point, if any.
    pub fn front_at(&self, s: Pos2) -> Option<u32> {
        if !self.rect.contains(s) {
            return None;
        }
        let (o, d) = ray(&self.vp, self.rect, s);
        let c = (((s.x - self.rect.left()) / TILE) as usize).min(self.cols - 1);
        let r = (((s.y - self.rect.top()) / TILE) as usize).min(self.rows - 1);
        self.tiles[r * self.cols + c]
            .iter()
            .filter_map(|&i| {
                let t = &self.mesh.tris[i as usize];
                ray_triangle(o.into(), d.into(), &t.p).map(|k| (t.source, k))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(src, _)| src)
    }

    /// The lines of the front faces seen anywhere in a screen rectangle
    /// (sampled every few pixels, at most about 40 000 samples).
    pub fn front_in(&self, r: Rect) -> HashSet<u32> {
        let r = r.intersect(self.rect);
        let mut out = HashSet::new();
        if r.width() <= 0.0 || r.height() <= 0.0 {
            return out;
        }
        let step = (r.area() / 40_000.0).sqrt().max(3.0);
        let mut y = r.top() + step * 0.5;
        while y < r.bottom() {
            let mut x = r.left() + step * 0.5;
            while x < r.right() {
                if let Some(s) = self.front_at(Pos2::new(x, y)) {
                    out.insert(s);
                }
                x += step;
            }
            y += step;
        }
        out
    }

    /// Whether any part of a segment can be seen (tested at a few points).
    pub fn segment_visible(&self, a: [f64; 3], b: [f64; 3]) -> bool {
        [0.5, 0.1, 0.9, 0.3, 0.7].iter().any(|&k| self.visible(lerp(a, b, k)))
    }
}

pub fn lerp(a: [f64; 3], b: [f64; 3], k: f64) -> [f64; 3] {
    [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k]
}
