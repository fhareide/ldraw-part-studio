//! Snapping while moving (G), as Blender snaps.
//!
//! The magnet (Shift+Tab) turns snapping on or off; Ctrl flips it while held.
//! "Snap to" picks what a move can land on: grid steps (increment),
//! vertices, edges (and their middles) and faces, any mix. A vertex, edge or
//! face under the pointer wins; with none there, the move goes in grid
//! steps when increment is on. "Snap with" picks which point of what moves
//! lands on the target: the closest one, the middle, the average or the
//! vertex selected last.
//!
//! What can be snapped to is taken when the move starts, without what
//! moves: the part's own vertices and edges, the subfiles' (snapping to a
//! subfile works whether or not it can be edited in place), and faces.

use super::App;
use crate::settings::{SnapTo, SnapWith};
use crate::viewport::{ViewResult, project, ray};
use eframe::egui::Pos2;
use glam::DVec3;
use ldps_core::mesh::ray_triangle;
use std::collections::{BTreeSet, HashSet};

/// What a move can snap to, taken when it starts.
#[derive(Clone, Debug, Default)]
pub(super) struct SnapTargets {
    verts: Vec<DVec3>,
    edges: Vec<(DVec3, DVec3)>,
    tris: Vec<[[f64; 3]; 3]>,
    /// Where the moving points start, and the one selected last.
    moving: Vec<DVec3>,
    active: Option<DVec3>,
}

/// What the pointer is on, and where.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Hit {
    Vertex(DVec3),
    Middle(DVec3),
    Edge(DVec3),
    Face(DVec3),
}

impl Hit {
    pub(super) fn point(self) -> DVec3 {
        match self {
            Hit::Vertex(p) | Hit::Middle(p) | Hit::Edge(p) | Hit::Face(p) => p,
        }
    }
}

/// Points compared at a ten-thousandth of an LDU.
fn key(p: DVec3) -> [i64; 3] {
    (p * 1e4).round().to_array().map(|x| x as i64)
}

fn seg_dist(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

impl SnapTargets {
    /// The target under `pos`, within `radius` pixels: a vertex first, then
    /// an edge (its middle when near it), then a face.
    pub(super) fn find(&self, to: SnapTo, v: &ViewResult, pos: Pos2, radius: f32) -> Option<Hit> {
        let (vp, rect) = (v.view_proj, v.rect);
        if to.vertex {
            let best = self
                .verts
                .iter()
                .filter_map(|p| {
                    let d = project(&vp, rect, p.to_array())?.distance(pos);
                    (d < radius).then_some((d, p.distance(v.eye), *p))
                })
                .min_by(|a, b| (a.0, a.1).partial_cmp(&(b.0, b.1)).unwrap());
            if let Some((_, _, p)) = best {
                return Some(Hit::Vertex(p));
            }
        }
        if to.edge {
            let near = self
                .edges
                .iter()
                .filter_map(|(a, b)| {
                    let (sa, sb) = (project(&vp, rect, a.to_array())?, project(&vp, rect, b.to_array())?);
                    let d = seg_dist(pos, sa, sb);
                    (d < radius * 0.7).then_some((d, *a, *b, sa, sb))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, a, b, sa, sb)) = near {
                if sa.lerp(sb, 0.5).distance(pos) < 8.0 {
                    return Some(Hit::Middle((a + b) * 0.5));
                }
                let ab = sb - sa;
                let k = ((pos - sa).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0) as f64;
                return Some(Hit::Edge(a.lerp(b, k)));
            }
        }
        if to.face {
            let (o, d) = ray(&vp, rect, pos);
            let t = self.tris.iter().filter_map(|t| ray_triangle(o.into(), d.into(), t)).min_by(f64::total_cmp)?;
            return Some(Hit::Face(o + d * t));
        }
        None
    }

    /// The point of what moves that lands on `target`.
    pub(super) fn source(&self, with: SnapWith, target: DVec3) -> Option<DVec3> {
        let m = &self.moving;
        if m.is_empty() {
            return None;
        }
        let median = m.iter().copied().sum::<DVec3>() / m.len() as f64;
        Some(match with {
            SnapWith::Closest => *m.iter().min_by(|a, b| a.distance_squared(target).total_cmp(&b.distance_squared(target)))?,
            SnapWith::Center => {
                let lo = m.iter().copied().fold(DVec3::splat(f64::INFINITY), DVec3::min);
                let hi = m.iter().copied().fold(DVec3::splat(f64::NEG_INFINITY), DVec3::max);
                (lo + hi) * 0.5
            }
            SnapWith::Median => median,
            SnapWith::Active => self.active.filter(|a| m.iter().any(|p| key(*p) == key(*a))).unwrap_or(median),
        })
    }
}

impl App {
    /// Whether snapping is on now: the magnet, flipped while Ctrl is held.
    pub(super) fn snapping(&self, ctrl: bool) -> bool {
        self.settings.snap != ctrl
    }

    /// What a move of `moving` (lines, when `lines` is given) can snap to.
    pub(super) fn snap_targets(&mut self, moving: &[[f64; 3]], lines: Option<&BTreeSet<usize>>) -> SnapTargets {
        let moving: Vec<DVec3> = moving.iter().map(|p| DVec3::from(*p)).collect();
        let still: HashSet<[i64; 3]> = moving.iter().map(|p| key(*p)).collect();
        let free = |p: &[f64; 3]| !still.contains(&key(DVec3::from(*p)));
        let moves = |s: u32| lines.is_some_and(|l| l.contains(&(s as usize)));
        let mut verts: Vec<DVec3> = self.vertices().iter().map(|x| DVec3::from(x.f())).collect();
        let subs: Vec<(DVec3, u32)> = self.sub_vertices().iter().map(|(x, s)| (DVec3::from(x.f()), *s)).collect();
        verts.extend(subs.into_iter().filter(|(_, s)| !moves(*s)).map(|(p, _)| p));
        verts.retain(|p| free(&p.to_array()));
        let mesh = &self.mesh;
        let edges = mesh
            .lines
            .iter()
            .chain(&mesh.outlines)
            .filter(|l| !moves(l.source) && l.p.iter().all(free))
            .map(|l| (DVec3::from(l.p[0]), DVec3::from(l.p[1])))
            .collect();
        let tris = mesh.tris.iter().filter(|t| !moves(t.source) && t.p.iter().all(free)).map(|t| t.p).collect();
        let active = self.sel.verts.last().map(|x| DVec3::from(x.f()));
        SnapTargets { verts, edges, tris, moving, active }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn targets() -> SnapTargets {
        SnapTargets {
            moving: vec![DVec3::new(0.0, 0.0, 0.0), DVec3::new(10.0, 0.0, 0.0), DVec3::new(10.0, 4.0, 0.0)],
            active: Some(DVec3::new(10.0, 4.0, 0.0)),
            ..Default::default()
        }
    }

    #[test]
    fn snap_with_picks_the_point_that_lands() {
        let t = targets();
        let at = DVec3::new(12.0, 0.0, 0.0);
        assert_eq!(t.source(SnapWith::Closest, at), Some(DVec3::new(10.0, 0.0, 0.0)));
        assert_eq!(t.source(SnapWith::Center, at), Some(DVec3::new(5.0, 2.0, 0.0)));
        assert_eq!(t.source(SnapWith::Median, at), Some(DVec3::new(20.0 / 3.0, 4.0 / 3.0, 0.0)));
        assert_eq!(t.source(SnapWith::Active, at), Some(DVec3::new(10.0, 4.0, 0.0)));
    }
}
