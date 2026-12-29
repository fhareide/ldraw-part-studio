//! Draw: adding geometry in the 3D view, in the manner of Blender's Poly
//! Build (see docs/draw-tool-decisions.md and docs/research-draw-geometry.md).
//!
//! - A click builds a triangle from the nearest open edge (an edge of one
//!   face, or an edge line with no face), and the next click on its new side
//!   makes the pair a quad when the four points are flat. Away from any open
//!   edge, three clicks are the corners of a new triangle (a fourth beside
//!   its new side makes it a quad). Draw makes faces only, never lines.
//! - Dragging an open edge pulls out a quad; F fills the next face along a
//!   hole; B on two edges bridges them; Shift+click deletes.
//! - Points snap to vertices, then edges (and their middles), then the grid on
//!   the working plane: the face under the pointer, a plane set by the user,
//!   or the world plane facing the view. Ctrl turns snapping off, X/Y/Z lock
//!   the direction from the last point, and a typed number is the length.
//! - Only faces and the lines drawn as lines are made: no edge or conditional
//!   lines on the new faces (the Edger adds those).

use super::App;
use crate::viewport::{ViewResult, project, ray};
use eframe::egui::{self, Color32, Pos2, Stroke};
use glam::DVec3;
use ldps_core::Dec;
use ldps_core::Document;
use ldps_core::mesh::{CONTEXT, ray_triangle};
use ldps_core::model::{Kind, TextEdit, Vertex};
use std::collections::HashMap;

type Edge = (Vertex, Vertex);

/// A plane to draw on: a point and two unit directions in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plane {
    pub origin: DVec3,
    pub u: DVec3,
    pub v: DVec3,
}

impl Plane {
    pub fn normal(&self) -> DVec3 {
        self.u.cross(self.v).normalize_or_zero()
    }

    /// The world plane across axis `k` (0 X, 1 Y: the floor, 2 Z) through `o`.
    pub fn world(k: usize, o: DVec3) -> Plane {
        let (u, v) = match k {
            0 => (DVec3::Z, DVec3::Y),
            1 => (DVec3::X, DVec3::Z),
            _ => (DVec3::X, DVec3::Y),
        };
        Plane { origin: o, u, v }
    }

    /// A plane through three points (none when they are in a line).
    pub fn through(a: DVec3, b: DVec3, c: DVec3) -> Option<Plane> {
        let u = (b - a).try_normalize()?;
        let n = u.cross(c - a).try_normalize()?;
        Some(Plane { origin: a, u, v: n.cross(u) })
    }

    fn hit(&self, o: DVec3, d: DVec3) -> Option<DVec3> {
        let n = self.normal();
        let den = d.dot(n);
        (den.abs() > 1e-9).then(|| o + d * ((self.origin - o).dot(n) / den))
    }

    /// `p` with its place in the plane rounded to `step`.
    fn snap(&self, p: DVec3, step: f64) -> DVec3 {
        if step <= 0.0 {
            return p;
        }
        let w = p - self.origin;
        let r = |x: f64| (x / step).round() * step;
        let off = w - self.u * w.dot(self.u) - self.v * w.dot(self.v);
        self.origin + self.u * r(w.dot(self.u)) + self.v * r(w.dot(self.v)) + off
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PlaneChoice {
    /// The face under the pointer, else the world plane facing the view.
    Auto,
    /// A world plane (0 X, 1 Y: the floor, 2 Z) through the last point.
    World(usize),
    /// Set from a face or three vertices.
    Fixed,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Snap {
    Vertex,
    Middle,
    Edge,
    Grid,
    Free,
}

/// Where the next point goes, and why.
#[derive(Clone, Copy)]
struct Cursor {
    p: DVec3,
    /// An existing vertex it lands on.
    vertex: Option<Vertex>,
    snap: Snap,
    plane: Plane,
    /// The edge of this file it lies on (snapped to its middle or along it).
    edge: Option<Edge>,
}

pub struct DrawState {
    pub on: bool,
    pub plane_choice: PlaneChoice,
    pub plane: Option<Plane>,
    /// The next click on a face sets the plane to it.
    pub pick_plane: bool,
    /// The corners of a free face under way (away from open edges): three
    /// make a triangle.
    pub(super) free: Vec<Vertex>,
    /// The last triangle built from an edge: the next one may make it a quad.
    last_tri: Option<[Vertex; 3]>,
    /// An edge marked with B, to bridge to.
    bridge: Option<Edge>,
    /// Dragging an open edge out: the edge and where on it the drag began.
    drag: Option<(Edge, DVec3)>,
    pub(super) lock: Option<usize>,
    pub(super) typed: String,
    /// An open edge locked (Alt+click) as the base of the next triangle.
    base: Option<Edge>,
    /// What a click, a drag and Shift+click would do here, for the status bar.
    pub hint: String,
    /// The open edges of the document, per version.
    open_cache: (u64, Vec<Edge>),
    cursor: Option<Cursor>,
    /// Shift+A: adding this kind of item instead of drawing freely.
    pub add: Option<super::add::AddKind>,
    /// The points of the item being added so far.
    pub add_points: Vec<Vertex>,
}

impl Default for DrawState {
    fn default() -> Self {
        DrawState {
            on: false,
            plane_choice: PlaneChoice::Auto,
            plane: None,
            pick_plane: false,
            free: vec![],
            last_tri: None,
            bridge: None,
            drag: None,
            lock: None,
            typed: String::new(),
            base: None,
            hint: String::new(),
            open_cache: (u64::MAX, vec![]),
            cursor: None,
            add: None,
            add_points: vec![],
        }
    }
}

impl DrawState {
    /// A number is being typed or a line is under way: digit keys belong to Draw.
    pub fn busy(&self) -> bool {
        self.on && (!self.free.is_empty() || self.drag.is_some() || !self.typed.is_empty() || !self.add_points.is_empty())
    }

    /// Forget what is under way (on leaving Draw or changing file).
    pub fn reset(&mut self) {
        self.free.clear();
        self.last_tri = None;
        self.bridge = None;
        self.drag = None;
        self.lock = None;
        self.typed.clear();
        self.pick_plane = false;
        self.base = None;
        self.add_points.clear();
    }
}

fn key_of(a: Vertex, b: Vertex) -> Edge {
    if a.f() <= b.f() { (a, b) } else { (b, a) }
}

pub(super) fn dv(v: &Vertex) -> DVec3 {
    DVec3::from(v.f())
}

fn face_normal(p: &[DVec3]) -> DVec3 {
    if p.len() == 4 { (p[2] - p[0]).cross(p[3] - p[1]) } else { (p[1] - p[0]).cross(p[2] - p[0]) }
}

/// Whether four points (in order) make a convex quad flat within `max_deg`.
/// A polygon facing the camera (its first corner kept).
pub(super) fn facing(v: &[Vertex], eye: DVec3) -> Vec<Vertex> {
    let p: Vec<DVec3> = v.iter().map(dv).collect();
    let mut out = v.to_vec();
    if p.len() >= 3 && face_normal(&p).dot(eye - p[0]) < 0.0 {
        out[1..].reverse();
    }
    out
}

pub fn quad_ok(q: [DVec3; 4], max_deg: f64) -> bool {
    let n = |a: usize, b: usize, c: usize| (q[b] - q[a]).cross(q[c] - q[a]);
    let ns = [n(0, 1, 2), n(0, 2, 3), n(1, 2, 3), n(1, 3, 0)];
    if ns.iter().any(|x| x.length() < 1e-9) || ns.iter().any(|x| x.dot(ns[0]) <= 0.0) {
        return false;
    }
    ns[0].angle_between(ns[1]).to_degrees() <= max_deg && ns[2].angle_between(ns[3]).to_degrees() <= max_deg
}

/// The edges of one face, and edge lines with no face: what Draw builds from.
pub fn open_edges(doc: &Document) -> Vec<Edge> {
    let mut faces: HashMap<Edge, usize> = HashMap::new();
    let mut lines = vec![];
    for l in &doc.lines {
        let v = l.kind.vertices();
        match &l.kind {
            Kind::Tri(_) | Kind::Quad(_) => {
                for i in 0..v.len() {
                    *faces.entry(key_of(v[i], v[(i + 1) % v.len()])).or_default() += 1;
                }
            }
            Kind::Line(_) => lines.push(key_of(v[0], v[1])),
            _ => {}
        }
    }
    let mut out: Vec<Edge> = faces.iter().filter(|(_, n)| **n == 1).map(|(e, _)| *e).collect();
    out.extend(lines.into_iter().filter(|e| !faces.contains_key(e)));
    out.sort_by(|a, b| (a.0.f(), a.1.f()).partial_cmp(&(b.0.f(), b.1.f())).unwrap_or(std::cmp::Ordering::Equal));
    out.dedup();
    out
}


impl App {
    fn draw_round(&self, p: DVec3) -> Vertex {
        let places = self.building().coords;
        let d = |x: f64| Dec::from_f64(x, places).unwrap_or(Dec::ZERO);
        Vertex::new(d(p.x), d(p.y), d(p.z))
    }

    /// A length chosen by hand: no finer than the finished part's numbers,
    /// as more would be chance.
    fn by_hand(&self, x: f64) -> f64 {
        let k = 10f64.powi(self.config.precision.coords as i32);
        (x * k).round() / k
    }

    fn open_edges_cached(&mut self) -> Vec<Edge> {
        if self.tools.draw.open_cache.0 != self.version {
            self.tools.draw.open_cache = (self.version, open_edges(&self.doc));
        }
        self.tools.draw.open_cache.1.clone()
    }

    /// The open edge nearest the pointer on screen, within `reach` points
    /// (or, when `grow`, within its own length on screen, so a triangle can
    /// be as tall as its edge is long).
    fn open_edge_at(&mut self, v: &ViewResult, pos: Pos2, reach: f32, grow: bool) -> Option<Edge> {
        let edges = self.open_edges_cached();
        edges
            .into_iter()
            .filter_map(|e| {
                let (a, b) = (project(&v.view_proj, v.rect, e.0.f())?, project(&v.view_proj, v.rect, e.1.f())?);
                let d = seg_dist(pos, a, b);
                let reach = if grow { reach.max(a.distance(b) * 1.2) } else { reach };
                (d < reach).then_some((d, e))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, e)| e)
    }

    /// The world plane facing the view most, through `o`.
    fn facing_plane(v: &ViewResult, o: DVec3) -> Plane {
        let f = v.forward.abs();
        let k = if f.y >= f.x && f.y >= f.z {
            1
        } else if f.x >= f.z {
            0
        } else {
            2
        };
        Plane::world(k, o)
    }

    /// The front face under the pointer, as a plane on its first corner.
    fn face_plane_at(&self, v: &ViewResult, pos: Pos2) -> Option<Plane> {
        let (o, d) = ray(&v.view_proj, v.rect, pos);
        let t = self
            .mesh
            .tris
            .iter()
            .filter(|t| t.source != CONTEXT)
            .filter_map(|t| ray_triangle(o.into(), d.into(), &t.p).map(|dist| (dist, t)))
            .min_by(|a, b| a.0.total_cmp(&b.0))?
            .1;
        let p = t.p.map(DVec3::from);
        Plane::through(p[0], p[1], p[2])
    }

    /// Where the drawing anchors: the chain's last point, or where a drag began.
    fn draw_anchor(&self) -> Option<DVec3> {
        let d = &self.tools.draw;
        d.drag.map(|(_, at)| at).or(d.free.last().map(dv)).or(d.add_points.last().map(dv))
    }

    fn draw_cursor(&mut self, v: &ViewResult, pos: Pos2, free: bool, plane: Option<Plane>) -> Option<Cursor> {
        let radius = self.tools.pick_radius + 2.0;
        let anchor = self.draw_anchor();
        let (vp, rect) = (v.view_proj, v.rect);
        let eye = v.eye;
        // The plane: given (a drag's), chosen, the face under the pointer, or facing the view.
        let through = anchor.unwrap_or(DVec3::ZERO);
        let plane = plane
            .or(match self.tools.draw.plane_choice {
                PlaneChoice::Fixed => self.tools.draw.plane,
                PlaneChoice::World(k) => Some(Plane::world(k, through)),
                PlaneChoice::Auto => None,
            })
            .or_else(|| self.face_plane_at(v, pos))
            .unwrap_or_else(|| Self::facing_plane(v, through));
        let locked = self.tools.draw.lock.is_some() || !self.tools.draw.typed.is_empty();
        let to = self.settings.snap_to;
        if !free && !locked && to.vertex {
            // An existing vertex (of this file or what it draws).
            let mut cands: Vec<Vertex> = self.vertices().to_vec();
            cands.extend(self.sub_vertices().iter().map(|(x, _)| *x));
            let best = cands
                .iter()
                .filter_map(|x| {
                    let d = project(&vp, rect, x.f())?.distance(pos);
                    (d < radius).then(|| ((d / 3.0).round(), dv(x).distance(eye), *x))
                })
                .min_by(|a, b| (a.0, a.1).partial_cmp(&(b.0, b.1)).unwrap());
            if let Some((_, _, x)) = best {
                return Some(Cursor { p: dv(&x), vertex: Some(x), snap: Snap::Vertex, plane, edge: None });
            }
        }
        if !free && !locked && to.edge {
            // A point on an edge: its middle when near it.
            let edges = self.mesh_edges().to_vec();
            let near = edges
                .iter()
                .filter_map(|(a, b)| {
                    let (sa, sb) = (project(&vp, rect, a.f())?, project(&vp, rect, b.f())?);
                    let d = seg_dist(pos, sa, sb);
                    (d < radius * 0.7).then_some((d, *a, *b, sa, sb))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, a, b, sa, sb)) = near {
                let mid = sa.lerp(sb, 0.5);
                if mid.distance(pos) < 8.0 {
                    let p = (dv(&a) + dv(&b)) * 0.5;
                    return Some(Cursor { p: dv(&self.draw_round(p)), vertex: None, snap: Snap::Middle, plane, edge: Some((a, b)) });
                }
                let ab = sb - sa;
                let k = ((pos - sa).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0) as f64;
                // Along the edge only as fine as the finished part.
                let len = dv(&a).distance(dv(&b)).max(1e-9);
                let p = dv(&a).lerp(dv(&b), (self.by_hand(k * len) / len).min(1.0));
                return Some(Cursor { p: dv(&self.draw_round(p)), vertex: None, snap: Snap::Edge, plane, edge: Some((a, b)) });
            }
        }
        let (o, d) = ray(&vp, rect, pos);
        let mut p = plane.hit(o, d)?;
        // On a plane square to an axis, only as fine as the finished part;
        // on others that would take the point off the plane.
        let n = plane.normal();
        if let Some(k) = (0..3).find(|&k| n[k].abs() > 1.0 - 1e-9) {
            (0..3).filter(|&j| j != k).for_each(|j| p[j] = self.by_hand(p[j]));
        }
        // Grid steps only with Increment ticked; otherwise the plane as hit.
        let grid = if to.increment { self.tools.grid } else { 0.0 };
        let free = free || !to.increment;
        let mut snap = if free { Snap::Free } else { Snap::Grid };
        if let Some(a) = anchor {
            if let Some(k) = self.tools.draw.lock {
                // Along a world axis from the last point.
                let ax = [DVec3::X, DVec3::Y, DVec3::Z][k];
                let w = a - o;
                let b = ax.dot(d);
                let den = 1.0 - b * b;
                let s = if den > 1e-9 { (b * d.dot(w) - ax.dot(w)) / den } else { (p - a).dot(ax) };
                let s = self.by_hand(if free || grid <= 0.0 { s } else { (s / grid).round() * grid });
                p = a + ax * s;
                snap = Snap::Grid;
            }
            if let Ok(len) = self.tools.draw.typed.parse::<f64>() {
                let dir = (p - a).try_normalize().unwrap_or(plane.u);
                p = a + dir * len;
                snap = Snap::Grid;
            } else if self.tools.draw.lock.is_none() && !free {
                p = plane.snap(p, grid);
            }
        } else if !free {
            p = plane.snap(p, grid);
        }
        Some(Cursor { p: dv(&self.draw_round(p)), vertex: None, snap, plane, edge: None })
    }

    /// Where a point under the pointer lands, snapped as Draw snaps (for the
    /// 3D cursor): Draw's axis lock and typed length are left out.
    pub(super) fn snap_point(&mut self, v: &ViewResult, pos: Pos2, free: bool) -> Option<DVec3> {
        let lock = self.tools.draw.lock.take();
        let typed = std::mem::take(&mut self.tools.draw.typed);
        let c = self.draw_cursor(v, pos, free, None);
        self.tools.draw.lock = lock;
        self.tools.draw.typed = typed;
        c.map(|c| c.p)
    }

    fn cursor_vertex(&self, c: &Cursor) -> Vertex {
        c.vertex.unwrap_or_else(|| self.draw_round(c.p))
    }

    fn facing(v: &[Vertex], eye: DVec3) -> Vec<Vertex> {
        facing(v, eye)
    }

    /// Commit new faces (and deletions) as one step, in the colour for new
    /// faces. Only faces: no edge or conditional lines are made (those come
    /// from the Edger or Add). New faces get the adjust box, as Add's do.
    fn draw_commit(&mut self, delete: &[usize], faces: Vec<Vec<Vertex>>, label: &str) {
        let kinds: Vec<Kind> = faces
            .iter()
            .filter_map(|f| match f.as_slice() {
                [a, b, c] => Some(Kind::Tri([*a, *b, *c])),
                [a, b, c, d] => Some(Kind::Quad([*a, *b, *c, *d])),
                _ => None,
            })
            .collect();
        let n = kinds.len();
        self.add_commit(delete.to_vec(), kinds, self.tools.new_colour.to_string(), label);
        self.status = format!("{label}: {n} face(s)");
    }

    /// Split the edge `a`-`b` at `p`: the faces on it, and the edge and
    /// conditional lines along it, keeping their colours and winding.
    fn draw_split(&mut self, a: Vertex, b: Vertex, p: Vertex) {
        let mut edits = vec![];
        let on = |x: &Vertex, y: &Vertex| (*x == a && *y == b) || (*x == b && *y == a);
        for (i, l) in self.doc.lines.iter().enumerate() {
            let col = l.colour_raw.as_str();
            let new: Vec<Kind> = match &l.kind {
                Kind::Line([x, y]) if on(x, y) => vec![Kind::Line([*x, p]), Kind::Line([p, *y])],
                Kind::Cond([x, y, c1, c2]) if on(x, y) => vec![Kind::Cond([*x, p, *c1, *c2]), Kind::Cond([p, *y, *c1, *c2])],
                Kind::Tri(_) | Kind::Quad(_) => {
                    let v = l.kind.vertices();
                    let Some(k) = (0..v.len()).find(|&k| on(&v[k], &v[(k + 1) % v.len()])) else { continue };
                    // The corners from p round: p, then the edge's far end, ..., its near end.
                    let w: Vec<Vertex> = std::iter::once(p).chain((1..=v.len()).map(|j| v[(k + j) % v.len()])).collect();
                    if w.len() == 4 {
                        vec![Kind::Tri([w[0], w[1], w[2]]), Kind::Tri([w[0], w[2], w[3]])]
                    } else {
                        // A triangle and a quad; the triangle on the side that
                        // gives it the better shape.
                        let tri_angle = |t: [Vertex; 3]| ldps_core::geometry::min_triangle_angle(t.map(|x| x.f()));
                        let (t1, t2) = ([w[0], w[1], w[2]], [w[0], w[3], w[4]]);
                        if tri_angle(t1) >= tri_angle(t2) {
                            vec![Kind::Tri(t1), Kind::Quad([w[0], w[2], w[3], w[4]])]
                        } else {
                            vec![Kind::Quad([w[0], w[1], w[2], w[3]]), Kind::Tri(t2)]
                        }
                    }
                }
                _ => continue,
            };
            let insert = new.iter().map(|k| ldps_core::model::format_kind(col, k)).collect();
            edits.push(TextEdit { line: i, remove: 1, insert });
        }
        let mut doc = self.doc.clone();
        doc.apply(&edits);
        let label = "Split edge";
        self.commit(doc.to_text(), label);
        self.status = format!("{label}: the edge split at {} {} {}", p.x, p.y, p.z);
    }

    /// A click in Draw.
    fn draw_click(&mut self, v: &ViewResult, pos: Pos2, c: Cursor) {
        let eye = v.eye;
        let p = self.cursor_vertex(&c);
        if self.tools.draw.pick_plane {
            self.tools.draw.pick_plane = false;
            match self.face_plane_at(v, pos) {
                Some(pl) => {
                    self.tools.draw.plane = Some(pl);
                    self.tools.draw.plane_choice = PlaneChoice::Fixed;
                    self.status = "Drawing on that face's plane".into();
                }
                None => self.status = "No face there: the plane is unchanged".into(),
            }
            return;
        }
        self.tools.draw.typed.clear();
        // An axis lock holds for one point, as in Add.
        self.tools.draw.lock = None;
        // A point on an edge (not one of its ends) splits it.
        let split = c.edge.filter(|(a, b)| *a != p && *b != p);
        // A free face under way: the next corner (an edge under it is split
        // there); the third makes the triangle.
        if !self.tools.draw.free.is_empty() {
            if self.tools.draw.free.contains(&p) {
                self.status = "Draw: that corner is already used".into();
                return;
            }
            if let Some((a, b)) = split {
                self.draw_split(a, b, p);
            }
            self.tools.draw.free.push(p);
            self.draw_free_progress(eye);
            return;
        }
        // A locked base: the triangle on it, wherever the point is.
        if let Some((a, b)) = self.tools.draw.base {
            if a == p || b == p || face_normal(&[dv(&a), dv(&b), dv(&p)]).length() < 1e-9 {
                self.status = "Draw: that point is in line with the locked edge; click away from it".into();
                return;
            }
            let tri = Self::facing(&[a, b, p], eye);
            self.draw_commit(&[], vec![tri.clone()], "Draw triangle");
            self.tools.draw.last_tri = Some([tri[0], tri[1], tri[2]]);
            self.tools.draw.base = None;
            return;
        }
        // On an edge: split it there, and the new vertex is a free face's
        // first corner.
        if let Some((a, b)) = split {
            self.draw_split(a, b, p);
            self.tools.draw.free = vec![p];
            self.tools.draw.last_tri = None;
            return;
        }
        let edge = self.open_edge_at(v, pos, 60.0, true).filter(|(a, b)| *a != p && *b != p);
        let Some((a, b)) = edge else {
            self.tools.draw.free = vec![p];
            self.tools.draw.last_tri = None;
            self.status = "Draw: click two more corners for a triangle (Esc or right-click drops them; a typed number is a side's length)".into();
            return;
        };
        // The last triangle and this one may make a flat quad.
        if let Some(t) = self.tools.draw.last_tri
            && t.contains(&a)
            && t.contains(&b)
            && !t.contains(&p)
            && let Some(&r) = t.iter().find(|x| **x != a && **x != b)
        {
            let q = [r, a, p, b];
            if quad_ok(q.map(|x| dv(&x)), self.settings.coplanar_warn_deg)
                && let Some(i) = self.doc.lines.iter().position(|l| {
                    matches!(l.kind, Kind::Tri(_)) && {
                        let v = l.kind.vertices();
                        t.iter().all(|x| v.contains(x))
                    }
                })
            {
                let quad = Self::facing(&q, eye);
                self.draw_commit(&[i], vec![quad], "Draw quad");
                self.tools.draw.last_tri = None;
                return;
            }
        }
        if face_normal(&[dv(&a), dv(&b), dv(&p)]).length() < 1e-9 {
            self.status = "Draw: that point is in line with the edge; click away from it (or drag the edge to extrude)".into();
            return;
        }
        let tri = Self::facing(&[a, b, p], eye);
        self.draw_commit(&[], vec![tri.clone()], "Draw triangle");
        self.tools.draw.last_tri = Some([tri[0], tri[1], tri[2]]);
    }

    /// A free face's corners so far: three make the triangle (facing the
    /// camera); fewer wait for clicks.
    fn draw_free_progress(&mut self, eye: DVec3) {
        if self.tools.draw.free.len() < 3 {
            self.status = format!("Draw: click corner {} of the triangle", self.tools.draw.free.len() + 1);
            return;
        }
        let f = std::mem::take(&mut self.tools.draw.free);
        if face_normal(&[dv(&f[0]), dv(&f[1]), dv(&f[2])]).length() < 1e-9 {
            self.status = "Draw: the three corners are in a line; nothing added".into();
            return;
        }
        let tri = Self::facing(&f[..3], eye);
        self.draw_commit(&[], vec![tri.clone()], "Draw triangle");
        self.tools.draw.last_tri = Some([tri[0], tri[1], tri[2]]);
        self.status = "Draw: triangle added; click beside its new side for a quad".into();
    }

    /// On entering Draw, as Add does: 1 to 3 selected vertices are the first
    /// corners of a triangle (3 make it at once).
    pub(super) fn draw_seed_from_selection(&mut self) {
        let n = self.sel.verts.len();
        if !(1..=3).contains(&n) || !matches!(self.tools.mode, super::tools::EditMode::Vertices | super::tools::EditMode::Edges) {
            return;
        }
        self.tools.draw.free = self.sel.verts.clone();
        let eye = self.viewport.camera.eye();
        self.draw_free_progress(eye);
    }

    /// Alt+click: lock the open edge under the pointer as the base of the next
    /// triangle, or let the locked one go.
    fn draw_lock_base(&mut self, v: &ViewResult, pos: Pos2, c: &Cursor) {
        let open = self.open_edges_cached();
        let under = c.edge.map(|(a, b)| key_of(a, b)).filter(|e| open.contains(e)).or_else(|| self.open_edge_at(v, pos, 12.0, false));
        let d = &mut self.tools.draw;
        match under {
            Some(e) if d.base.map(|(a, b)| key_of(a, b)) == Some(key_of(e.0, e.1)) => {
                d.base = None;
                self.status = "Draw: the edge is free again".into();
            }
            Some(e) => {
                d.base = Some(e);
                d.free.clear();
                self.status = "Draw: edge locked; click where the triangle's third point goes".into();
            }
            None => self.status = "Draw: Alt+click an open edge (a side of only one face) to build from it".into(),
        }
    }

    /// The quad a drag of `edge` by `d` makes.
    fn extrude_quad(&self, edge: Edge, d: DVec3, end: Option<Vertex>) -> [Vertex; 4] {
        let (a, b) = edge;
        let a2 = self.draw_round(dv(&a) + d);
        let b2 = self.draw_round(dv(&b) + d);
        // A drag that lands on a vertex lands that corner exactly.
        let (a2, b2) = match end {
            Some(x) if dv(&x).distance(dv(&a2)) < dv(&x).distance(dv(&b2)) => (x, b2),
            Some(x) => (a2, x),
            None => (a2, b2),
        };
        [a, b, b2, a2]
    }

    /// The plane a dragged edge moves on: the chosen one, else the world
    /// plane holding the edge that faces the view most.
    fn drag_plane(&self, v: &ViewResult, edge: Edge, at: DVec3) -> Plane {
        if let PlaneChoice::Fixed = self.tools.draw.plane_choice
            && let Some(p) = self.tools.draw.plane
        {
            return Plane { origin: at, ..p };
        }
        if let PlaneChoice::World(k) = self.tools.draw.plane_choice {
            return Plane::world(k, at);
        }
        let e = (dv(&edge.1) - dv(&edge.0)).normalize_or_zero();
        let best = (0..3)
            .filter(|&k| [DVec3::X, DVec3::Y, DVec3::Z][k].dot(e).abs() < 1e-6)
            .max_by(|&i, &j| {
                let f = |k: usize| [DVec3::X, DVec3::Y, DVec3::Z][k].dot(v.forward).abs();
                f(i).total_cmp(&f(j))
            });
        match best {
            Some(k) => Plane::world(k, at),
            None => {
                let n = (v.forward - e * e.dot(v.forward)).normalize_or_zero();
                Plane { origin: at, u: e, v: n.cross(e) }
            }
        }
    }

    /// F: fill the next face along the hole at the open edge under the pointer.
    fn draw_fill(&mut self, v: &ViewResult, pos: Pos2) {
        let Some((a, b)) = self.open_edge_at(v, pos, 60.0, false) else {
            self.status = "Fill: point at an open edge".into();
            return;
        };
        let open = self.open_edges_cached();
        let next = |x: Vertex, not: Vertex| {
            open.iter().find_map(|e| match *e {
                (p, q) if p == x && q != not => Some(q),
                (q, p) if p == x && q != not => Some(q),
                _ => None,
            })
        };
        let (Some(c), Some(d)) = (next(a, b), next(b, a)) else {
            self.status = "Fill: this edge has no open neighbours on both ends".into();
            return;
        };
        let face = if c == d {
            vec![a, b, c]
        } else if quad_ok([a, b, d, c].map(|x| dv(&x)), self.settings.coplanar_warn_deg) {
            vec![a, b, d, c]
        } else {
            vec![a, b, c]
        };
        let face = Self::facing(&face, v.eye);
        self.draw_commit(&[], vec![face], "Fill");
    }

    /// B: mark an open edge, then bridge it to a second one.
    fn draw_bridge(&mut self, v: &ViewResult, pos: Pos2) {
        let Some(e2) = self.open_edge_at(v, pos, 60.0, false) else {
            self.status = "Bridge: point at an open edge".into();
            return;
        };
        let Some(e1) = self.tools.draw.bridge.take().filter(|e| *e != e2) else {
            self.tools.draw.bridge = Some(e2);
            self.status = "Bridge: point at the second edge and press B".into();
            return;
        };
        let ((a, b), (c, d)) = (e1, e2);
        let dist = |x: &Vertex, y: &Vertex| dv(x).distance(dv(y));
        // The way round that does not cross over itself.
        let q = if dist(&a, &c) + dist(&b, &d) < dist(&a, &d) + dist(&b, &c) { [a, b, d, c] } else { [a, b, c, d] };
        let faces: Vec<Vec<Vertex>> = if q[1] == q[2] || q[0] == q[3] {
            let mut t: Vec<Vertex> = q.to_vec();
            t.dedup();
            if t.first() == t.last() {
                t.pop();
            }
            vec![t]
        } else if quad_ok(q.map(|x| dv(&x)), self.settings.coplanar_warn_deg) {
            vec![q.to_vec()]
        } else {
            vec![vec![q[0], q[1], q[2]], vec![q[0], q[2], q[3]]]
        };
        let faces = faces.into_iter().map(|f| Self::facing(&f, v.eye)).collect();
        self.draw_commit(&[], faces, "Bridge");
    }

    /// Shift+click: delete the line or face under the pointer.
    fn draw_delete(&mut self, v: &ViewResult, pos: Pos2) {
        let Some(i) = self.draw_hover_line(v, pos) else { return };
        self.draw_commit(&[i], vec![], "Delete");
        self.tools.draw.last_tri = None;
    }

    /// The line (edge, conditional line or face) under the pointer.
    fn draw_hover_line(&self, v: &ViewResult, pos: Pos2) -> Option<usize> {
        let r = (self.tools.pick_radius * 0.6).max(3.0);
        let near = self
            .mesh
            .lines
            .iter()
            .map(|l| (l.p, l.source))
            .chain(self.mesh.conds.iter().map(|c| ([c.p[0], c.p[1]], c.source)))
            .filter(|(_, s)| *s != CONTEXT)
            .filter_map(|(p, s)| {
                let (a, b) = (project(&v.view_proj, v.rect, p[0])?, project(&v.view_proj, v.rect, p[1])?);
                let d = seg_dist(pos, a, b);
                (d < r).then_some((d, s))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, s)| s);
        let (o, d) = ray(&v.view_proj, v.rect, pos);
        near.or_else(|| self.mesh.pick(o.into(), d.into()).map(|(s, _)| s)).map(|s| s as usize).filter(|&s| s < self.doc.lines.len())
    }

    /// Set the working plane from the selection: three vertices, or a face.
    pub(super) fn draw_plane_from_selection(&mut self) {
        let pts: Vec<DVec3> = if self.sel.verts.len() >= 3 {
            self.sel.verts.iter().map(dv).collect()
        } else {
            self.sel
                .lines
                .iter()
                .find_map(|&i| match &self.doc.lines.get(i)?.kind {
                    k @ (Kind::Tri(_) | Kind::Quad(_)) => Some(k.vertices().iter().map(dv).collect()),
                    _ => None,
                })
                .unwrap_or_default()
        };
        match (pts.len() >= 3).then(|| Plane::through(pts[0], pts[1], pts[2])).flatten() {
            Some(p) => {
                self.tools.draw.plane = Some(p);
                self.tools.draw.plane_choice = PlaneChoice::Fixed;
                self.status = "Drawing on the plane of the selection".into();
            }
            None => self.status = "Select three vertices (not in a line) or a face first".into(),
        }
    }

    /// Mouse and keys while Draw is on; then its preview.
    pub(super) fn draw_interaction(&mut self, ui: &egui::Ui, v: &ViewResult) {
        let resp = &v.response;
        let typing = ui.ctx().egui_wants_keyboard_input();
        let key = |k: egui::Key| !typing && ui.input(|i| i.key_pressed(k));
        let (ctrl, shift, alt) = ui.input(|i| (i.modifiers.command, i.modifiers.shift, i.modifiers.alt));
        let hover = resp.hover_pos();

        // Typed length, axis locks, and the keys that end or leave.
        if !typing {
            let typed: String = ui.input(|i| {
                i.events
                    .iter()
                    .filter_map(|e| match e {
                        egui::Event::Text(t) => Some(t.clone()),
                        _ => None,
                    })
                    .collect()
            });
            if self.draw_anchor().is_some() {
                for ch in typed.chars().filter(|c| c.is_ascii_digit() || *c == '.' || *c == '-') {
                    self.tools.draw.typed.push(ch);
                }
                if key(egui::Key::Backspace) {
                    self.tools.draw.typed.pop();
                }
            }
            for (k, a) in [(egui::Key::X, 0), (egui::Key::Y, 1), (egui::Key::Z, 2)] {
                if key(k) {
                    let d = &mut self.tools.draw;
                    d.lock = if d.lock == Some(a) { None } else { Some(a) };
                }
            }
        }
        let cursor = match (hover, self.tools.draw.drag) {
            (Some(p), Some((edge, at))) => {
                let pl = self.drag_plane(v, edge, at);
                self.draw_cursor(v, p, !self.snapping(ctrl), Some(pl))
            }
            (Some(p), None) => self.draw_cursor(v, p, !self.snapping(ctrl), None),
            _ => None,
        };
        self.tools.draw.cursor = cursor;

        // Shift+A: clicks give the points of the item being added.
        if self.tools.draw.add.is_some() {
            if key(egui::Key::Escape) || (resp.secondary_clicked() && !shift) {
                let d = &mut self.tools.draw;
                if d.add_points.is_empty() && d.typed.is_empty() {
                    self.end_add();
                    self.status = "Add: done".into();
                } else {
                    d.reset();
                    self.status = "Add: points dropped (Esc again stops)".into();
                }
                return;
            }
            let enter = key(egui::Key::Enter) && !self.tools.draw.typed.is_empty();
            if (enter || resp.clicked())
                && let Some(c) = cursor
            {
                let p = self.cursor_vertex(&c);
                self.add_point(p);
            }
            return;
        }

        if key(egui::Key::Escape) {
            let d = &mut self.tools.draw;
            if !d.free.is_empty() || d.drag.is_some() || d.bridge.is_some() || d.pick_plane || !d.typed.is_empty() || d.base.is_some() {
                d.reset();
                self.status = "Draw: stopped".into();
            } else {
                d.on = false;
                self.status = "Left Draw".into();
            }
            return;
        }
        if key(egui::Key::Enter) {
            match (cursor, hover, self.tools.draw.typed.is_empty()) {
                (Some(c), Some(p), false) => self.draw_click(v, p, c),
                _ => {
                    self.tools.draw.free.clear();
                    self.tools.draw.lock = None;
                }
            }
        }
        if resp.secondary_clicked() && !shift {
            self.tools.draw.free.clear();
            self.tools.draw.lock = None;
            self.tools.draw.typed.clear();
        }
        if let Some(p) = hover {
            if key(egui::Key::F) {
                self.draw_fill(v, p);
            }
            if key(egui::Key::B) {
                self.draw_bridge(v, p);
            }
        }
        // Dragging an open edge pulls out a quad.
        if !alt && resp.drag_started_by(egui::PointerButton::Primary) && self.tools.draw.free.is_empty() {
            let press = ui.input(|i| i.pointer.press_origin());
            if let Some(p0) = press
                && let Some(e) = self.open_edge_at(v, p0, 8.0, false)
            {
                let (sa, sb) = (project(&v.view_proj, v.rect, e.0.f()), project(&v.view_proj, v.rect, e.1.f()));
                let k = match (sa, sb) {
                    (Some(a), Some(b)) => ((p0 - a).dot(b - a) / (b - a).length_sq().max(1e-6)).clamp(0.0, 1.0) as f64,
                    _ => 0.5,
                };
                self.tools.draw.drag = Some((e, dv(&e.0).lerp(dv(&e.1), k)));
                self.tools.draw.last_tri = None;
            }
        }
        if let Some((edge, at)) = self.tools.draw.drag
            && !ui.input(|i| i.pointer.primary_down())
        {
            self.tools.draw.drag = None;
            if let Some(c) = cursor {
                let q = self.extrude_quad(edge, c.p - at, c.vertex);
                if dv(&q[3]).distance(dv(&q[0])) > 1e-9 && quad_ok(q.map(|x| dv(&x)), 179.0) {
                    let face = Self::facing(&q, v.eye);
                    self.draw_commit(&[], vec![face], "Extrude");
                }
            }
            self.tools.draw.typed.clear();
            self.tools.draw.lock = None;
        } else if resp.clicked()
            && let (Some(p), Some(c)) = (hover, cursor)
        {
            if shift {
                self.draw_delete(v, p);
            } else if alt {
                self.draw_lock_base(v, p, &c);
            } else {
                self.draw_click(v, p, c);
            }
        }
    }

    /// What Draw shows: the grid on the plane, the snap, the edge it builds
    /// from and what a click would make.
    pub(super) fn draw_overlay(&mut self, painter: &egui::Painter, v: &ViewResult) {
        let (vp, rect) = (v.view_proj, v.rect);
        let s = |p: DVec3| project(&vp, rect, p.to_array());
        let preview = Color32::from_rgb(90, 170, 255);
        let Some(c) = self.tools.draw.cursor else { return };
        let hover = self.tools.last_pointer;
        // A patch of grid on the plane, fading out from the pointer.
        // Sized on screen: about 120 px round the pointer, and no closer than
        // 8 px between lines (every 5th or 10th step shows instead).
        let mut grid = if self.tools.grid > 0.0 { self.tools.grid } else { 20.0 };
        let pl = c.plane;
        let px = |g: f64| match (s(c.p), s(c.p + pl.u * g), s(c.p + pl.v * g)) {
            (Some(a), Some(b), Some(d)) => a.distance(b).max(a.distance(d)),
            _ => 0.0,
        };
        for m in [5.0, 2.0, 5.0, 2.0, 5.0, 2.0] {
            if px(grid) >= 8.0 {
                break;
            }
            grid *= m;
        }
        let step_px = px(grid).max(1.0);
        let w = c.p - pl.origin;
        let (cu, cv) = ((w.dot(pl.u) / grid).round(), (w.dot(pl.v) / grid).round());
        let base = pl.origin + pl.u * cu * grid + pl.v * cv * grid + pl.normal() * (w.dot(pl.normal()));
        let n = ((120.0 / step_px).ceil() as i32).clamp(1, 6);
        for k in -n..=n {
            let fade = 1.0 - (k.abs() as f32 / (n as f32 + 1.0));
            let col = Color32::from_white_alpha((70.0 * fade) as u8);
            let off = k as f64 * grid;
            let ext = n as f64 * grid;
            for (a, b) in [
                (base + pl.v * off - pl.u * ext, base + pl.v * off + pl.u * ext),
                (base + pl.u * off - pl.v * ext, base + pl.u * off + pl.v * ext),
            ] {
                if let (Some(a), Some(b)) = (s(a), s(b)) {
                    painter.line_segment([a, b], Stroke::new(1.0, col));
                }
            }
        }
        // The open edge a click builds from (or the line under way).
        let target = |p: DVec3| s(p);
        let shift = painter.ctx().input(|i| i.modifiers.shift);
        if self.tools.draw.add.is_some() {
            self.add_preview(painter, v, c.p);
        } else if shift {
            if let Some(h) = hover
                && let Some(i) = self.draw_hover_line(v, h)
            {
                let k = &self.doc.lines[i].kind;
                let pts: Vec<Pos2> = k.vertices().iter().filter_map(|x| s(dv(x))).collect();
                let red = Color32::from_rgb(240, 80, 80);
                if pts.len() >= 3 {
                    painter.add(egui::Shape::convex_polygon(pts.clone(), red.gamma_multiply(0.3), Stroke::new(2.0, red)));
                } else if pts.len() == 2 {
                    painter.line_segment([pts[0], pts[1]], Stroke::new(3.0, red));
                }
            }
        } else if let Some((edge, at)) = self.tools.draw.drag {
            let q = self.extrude_quad(edge, c.p - at, c.vertex);
            let pts: Vec<Pos2> = q.iter().filter_map(|x| target(dv(x))).collect();
            if pts.len() == 4 {
                painter.add(egui::Shape::convex_polygon(pts, preview.gamma_multiply(0.25), Stroke::new(1.5, preview)));
            }
        } else if !self.tools.draw.free.is_empty() {
            let mut pts: Vec<DVec3> = self.tools.draw.free.iter().map(dv).collect();
            pts.push(c.p);
            super::add::poly_preview(painter, v, &pts, true);
        } else if let Some(h) = hover {
            let p = self.cursor_vertex(&c);
            let locked = self.tools.draw.base;
            // On an edge (not locked): only the snap mark; the click splits it.
            let from = match locked {
                Some(e) => Some(e),
                None if c.edge.is_some() => None,
                None => self.open_edge_at(v, h, 60.0, true),
            };
            let flat = |(a, b): Edge| a == p || b == p || face_normal(&[dv(&a), dv(&b), dv(&p)]).length() < 1e-9;
            if let Some((a, b)) = locked
                && let (Some(sa), Some(sb)) = (target(dv(&a)), target(dv(&b)))
            {
                painter.line_segment([sa, sb], Stroke::new(4.0, Color32::from_rgb(255, 160, 60)));
            }
            if let Some((a, b)) = from.filter(|e| !flat(*e)) {
                let pts: Vec<Pos2> = [a, b, p].iter().filter_map(|x| target(dv(x))).collect();
                if pts.len() == 3 {
                    painter.add(egui::Shape::convex_polygon(pts.clone(), preview.gamma_multiply(0.18), Stroke::NONE));
                    if locked.is_none() {
                        painter.line_segment([pts[0], pts[1]], Stroke::new(2.0, preview));
                    }
                    for (x, y) in [(pts[1], pts[2]), (pts[2], pts[0])] {
                        painter.extend(egui::Shape::dashed_line(&[x, y], Stroke::new(1.5, preview), 5.0, 4.0));
                    }
                }
            }
        }
        if let Some((a, b)) = self.tools.draw.bridge
            && let (Some(a), Some(b)) = (s(dv(&a)), s(dv(&b)))
        {
            painter.line_segment([a, b], Stroke::new(3.0, Color32::from_rgb(255, 160, 60)));
        }
        // The snap: a square on a vertex, a diamond on an edge, a cross on the grid.
        if let Some(p) = s(c.p) {
            let col = match c.snap {
                Snap::Vertex => Color32::from_rgb(255, 210, 60),
                Snap::Middle | Snap::Edge => Color32::from_rgb(120, 230, 140),
                Snap::Grid => preview,
                Snap::Free => Color32::from_white_alpha(200),
            };
            match c.snap {
                Snap::Vertex => {
                    painter.rect_stroke(egui::Rect::from_center_size(p, egui::vec2(10.0, 10.0)), 1.0, Stroke::new(2.0, col), egui::StrokeKind::Middle);
                }
                Snap::Middle | Snap::Edge => {
                    let d = 6.0;
                    let pts = vec![p + egui::vec2(0.0, -d), p + egui::vec2(d, 0.0), p + egui::vec2(0.0, d), p + egui::vec2(-d, 0.0)];
                    painter.add(egui::Shape::closed_line(pts, Stroke::new(2.0, col)));
                }
                Snap::Grid | Snap::Free => {
                    painter.line_segment([p - egui::vec2(6.0, 0.0), p + egui::vec2(6.0, 0.0)], Stroke::new(1.5, col));
                    painter.line_segment([p - egui::vec2(0.0, 6.0), p + egui::vec2(0.0, 6.0)], Stroke::new(1.5, col));
                }
            }
            let mut label = String::new();
            if let Some(k) = self.tools.draw.lock {
                label.push_str(["X ", "Y ", "Z "][k]);
            }
            if !self.tools.draw.typed.is_empty() {
                label.push_str(&format!("{} LDU", self.tools.draw.typed));
            } else if let Some(a) = self.draw_anchor() {
                label.push_str(&format!("{:.2}", a.distance(c.p)));
            }
            if !label.is_empty() {
                painter.text(p + egui::vec2(10.0, 10.0), egui::Align2::LEFT_TOP, label, egui::FontId::proportional(11.0), Color32::WHITE);
            }
        }
        self.tools.draw.hint = if self.tools.draw.add.is_some() { self.add_hint() } else { self.draw_hint(v, &c) };
    }

    /// What the next click would do, for the status bar.
    fn draw_hint(&mut self, v: &ViewResult, c: &Cursor) -> String {
        let d = &self.tools.draw;
        if d.drag.is_some() {
            return "Release: extrude the edge here · X/Y/Z lock a direction · type a length".into();
        }
        if !d.free.is_empty() {
            let on = if c.edge.is_some() { " (splits the edge there)" } else { "" };
            return format!(
                "Click: corner {} of the triangle{on} · Esc or right-click: drop the corners · type a length · X/Y/Z lock",
                d.free.len() + 1
            );
        }
        if d.base.is_some() {
            return "Click: the triangle's third point on the locked edge · Alt+click the edge or Esc: let it go".into();
        }
        if c.edge.is_some() {
            let open = self.open_edges_cached();
            let lock = if c.edge.is_some_and(|(a, b)| open.contains(&key_of(a, b))) { " · Alt+click: lock this edge as a base" } else { "" };
            return format!("Click: split the edge here and start a face from it{lock} · Shift+click: delete");
        }
        let near = self.tools.last_pointer.and_then(|h| self.open_edge_at(v, h, 60.0, true)).is_some();
        if near {
            "Click: a triangle from the highlighted edge · Drag an open edge: extrude · Alt+click an edge: lock it · Shift+click: delete".into()
        } else {
            "Click: a triangle's first corner · F: fill a hole · B: bridge two edges · Shift+click: delete".into()
        }
    }
}

fn seg_dist(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
    (a + ab * t).distance(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(t: &str) -> Document {
        Document::parse(t)
    }

    #[test]
    fn open_edges_are_face_borders_and_lone_lines() {
        let d = doc("3 16 0 0 0 10 0 0 10 0 10\n3 16 0 0 0 10 0 10 0 0 10\n2 24 50 0 0 60 0 0\n");
        let e = open_edges(&d);
        // Two triangles share one edge: four open edges, plus the lone line.
        assert_eq!(e.len(), 5);
    }

    #[test]
    fn quads_must_be_flat_and_convex() {
        let sq = [DVec3::ZERO, DVec3::X, DVec3::new(1.0, 0.0, 1.0), DVec3::Z];
        assert!(quad_ok(sq, 1.0));
        let bent = [DVec3::ZERO, DVec3::X, DVec3::new(1.0, 0.5, 1.0), DVec3::Z];
        assert!(!quad_ok(bent, 1.0));
        let bow = [DVec3::ZERO, DVec3::new(1.0, 0.0, 1.0), DVec3::X, DVec3::Z];
        assert!(!quad_ok(bow, 1.0));
    }

    #[test]
    fn planes_snap_within_themselves() {
        let p = Plane::world(1, DVec3::new(0.0, 24.0, 0.0));
        let q = p.snap(DVec3::new(13.0, 24.0, -7.0), 10.0);
        assert_eq!(q, DVec3::new(10.0, 24.0, -10.0));
    }
}
