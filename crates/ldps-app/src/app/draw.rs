//! Draw: adding geometry in the 3D view, in the manner of Blender's Poly
//! Build (see docs/draw-tool-decisions.md and docs/research-draw-geometry.md).
//!
//! - A click builds a triangle from the nearest open edge (an edge of one
//!   face, or an edge line with no face), and the next click on its new side
//!   makes the pair a quad when the four points are flat. Away from any open
//!   edge, clicks draw a chain of edge lines.
//! - Dragging an open edge pulls out a quad; F fills the next face along a
//!   hole; B on two edges bridges them; Shift+click deletes.
//! - Points snap to vertices, then edges (and their middles), then the grid on
//!   the working plane: the face under the pointer, a plane set by the user,
//!   or the world plane facing the view. Ctrl turns snapping off, X/Y/Z lock
//!   the direction from the last point, and a typed number is the length.
//! - New faces get edge lines on their open edges and folds, conditional lines
//!   on gentle folds, and lose those that end up inside a flat surface.

use super::App;
use crate::viewport::{ViewResult, project, ray};
use eframe::egui::{self, Color32, Pos2, Stroke};
use glam::DVec3;
use ldps_core::Dec;
use ldps_core::Document;
use ldps_core::edit::{cond_text, polygon_text};
use ldps_core::mesh::{CONTEXT, ray_triangle};
use ldps_core::model::{Kind, TextEdit, Vertex};
use std::collections::{HashMap, HashSet};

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
}

pub struct DrawState {
    pub on: bool,
    pub plane_choice: PlaneChoice,
    pub plane: Option<Plane>,
    /// The next click on a face sets the plane to it.
    pub pick_plane: bool,
    /// The last point of a chain of edge lines.
    chain: Option<Vertex>,
    /// The last triangle built from an edge: the next one may make it a quad.
    last_tri: Option<[Vertex; 3]>,
    /// An edge marked with B, to bridge to.
    bridge: Option<Edge>,
    /// Dragging an open edge out: the edge and where on it the drag began.
    drag: Option<(Edge, DVec3)>,
    lock: Option<usize>,
    typed: String,
    /// The open edges of the document, per version.
    open_cache: (u64, Vec<Edge>),
    cursor: Option<Cursor>,
}

impl Default for DrawState {
    fn default() -> Self {
        DrawState {
            on: false,
            plane_choice: PlaneChoice::Auto,
            plane: None,
            pick_plane: false,
            chain: None,
            last_tri: None,
            bridge: None,
            drag: None,
            lock: None,
            typed: String::new(),
            open_cache: (u64::MAX, vec![]),
            cursor: None,
        }
    }
}

impl DrawState {
    /// A number is being typed or a line is under way: digit keys belong to Draw.
    pub fn busy(&self) -> bool {
        self.on && (self.chain.is_some() || self.drag.is_some() || !self.typed.is_empty())
    }

    /// Forget what is under way (on leaving Draw or changing file).
    pub fn reset(&mut self) {
        self.chain = None;
        self.last_tri = None;
        self.bridge = None;
        self.drag = None;
        self.lock = None;
        self.typed.clear();
        self.pick_plane = false;
    }
}

fn key_of(a: Vertex, b: Vertex) -> Edge {
    if a.f() <= b.f() { (a, b) } else { (b, a) }
}

fn dv(v: &Vertex) -> DVec3 {
    DVec3::from(v.f())
}

fn face_normal(p: &[DVec3]) -> DVec3 {
    if p.len() == 4 { (p[2] - p[0]).cross(p[3] - p[1]) } else { (p[1] - p[0]).cross(p[2] - p[0]) }
}

/// Whether four points (in order) make a convex quad flat within `max_deg`.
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

/// Edge and conditional lines for `touched` edges after an edit, as LDraw
/// wants them: an edge of one face gets an edge line; of two, an edge line
/// where they fold more than `hard_deg`, a conditional line where they fold
/// more than `flat_deg`, nothing where they are flat; of none (a face that
/// was there went), its lines go too.
pub fn auto_edges(doc: &Document, touched: &[Edge], hard_deg: f64, flat_deg: f64) -> Vec<TextEdit> {
    let want: HashSet<Edge> = touched.iter().map(|(a, b)| key_of(*a, *b)).collect();
    // Per edge: each face's normal, whether it runs a→b in that face, and a
    // corner of the face off the edge (for a conditional line's control point).
    let mut faces: HashMap<Edge, Vec<(DVec3, bool, Vertex)>> = HashMap::new();
    let mut lines: HashMap<Edge, Vec<(usize, bool)>> = HashMap::new();
    for (i, l) in doc.lines.iter().enumerate() {
        let v = l.kind.vertices();
        match &l.kind {
            Kind::Tri(_) | Kind::Quad(_) => {
                let p: Vec<DVec3> = v.iter().map(dv).collect();
                let n = face_normal(&p);
                for k in 0..v.len() {
                    let (a, b) = (v[k], v[(k + 1) % v.len()]);
                    let key = key_of(a, b);
                    if want.contains(&key) {
                        let off = v[(k + 2) % v.len()];
                        faces.entry(key).or_default().push((n, key.0 == a, off));
                    }
                }
            }
            Kind::Line(_) | Kind::Cond(_) => {
                let key = key_of(v[0], v[1]);
                if want.contains(&key) {
                    lines.entry(key).or_default().push((i, matches!(l.kind, Kind::Cond(_))));
                }
            }
            _ => {}
        }
    }
    let mut delete = vec![];
    let mut insert = vec![];
    let mut keys: Vec<&Edge> = want.iter().collect();
    keys.sort_by(|a, b| (a.0.f(), a.1.f()).partial_cmp(&(b.0.f(), b.1.f())).unwrap_or(std::cmp::Ordering::Equal));
    for key in keys {
        let f = faces.get(key).map_or(&[][..], |v| v.as_slice());
        // 0: nothing, 2: edge line, 5: conditional line (with its control points).
        let goal: Option<(u8, Option<[Vertex; 2]>)> = match f {
            [] => None,
            [_] => Some((2, None)),
            [(n1, d1, c1), (n2, d2, c2)] => {
                // Faces wound the same way run a shared edge opposite ways.
                let n2 = if d1 == d2 { -*n2 } else { *n2 };
                let fold = n1.angle_between(n2).to_degrees();
                if fold > hard_deg {
                    Some((2, None))
                } else if fold > flat_deg {
                    Some((5, Some([*c1, *c2])))
                } else {
                    None
                }
            }
            _ => continue, // more than two faces: leave it alone
        };
        let have = lines.get(key).map_or(&[][..], |v| v.as_slice());
        match goal {
            None => delete.extend(have.iter().map(|(i, _)| *i)),
            Some((2, _)) => {
                delete.extend(have.iter().filter(|(_, c)| *c).map(|(i, _)| *i));
                if !have.iter().any(|(_, c)| !c) {
                    insert.extend(polygon_text("24", &[key.0, key.1]));
                }
            }
            Some((_, ctl)) => {
                delete.extend(have.iter().filter(|(_, c)| !c).map(|(i, _)| *i));
                if !have.iter().any(|(_, c)| *c)
                    && let Some([c1, c2]) = ctl
                {
                    insert.push(cond_text(&[key.0, key.1, c1, c2]));
                }
            }
        }
    }
    delete.sort_unstable();
    delete.dedup();
    let mut edits: Vec<TextEdit> = delete.into_iter().map(TextEdit::delete).collect();
    if !insert.is_empty() {
        edits.push(TextEdit { line: doc.lines.len(), remove: 0, insert });
    }
    edits
}

impl App {
    fn draw_round(&self, p: DVec3) -> Vertex {
        let places = self.config.precision.coords;
        let d = |x: f64| Dec::from_f64(x, places).unwrap_or(Dec::ZERO);
        Vertex::new(d(p.x), d(p.y), d(p.z))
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
        d.drag.map(|(_, at)| at).or(d.chain.map(|c| dv(&c)))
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
        if !free && !locked {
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
                return Some(Cursor { p: dv(&x), vertex: Some(x), snap: Snap::Vertex, plane });
            }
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
                    return Some(Cursor { p: dv(&self.draw_round(p)), vertex: None, snap: Snap::Middle, plane });
                }
                let ab = sb - sa;
                let k = ((pos - sa).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0) as f64;
                let p = dv(&a).lerp(dv(&b), k);
                return Some(Cursor { p: dv(&self.draw_round(p)), vertex: None, snap: Snap::Edge, plane });
            }
        }
        let (o, d) = ray(&vp, rect, pos);
        let mut p = plane.hit(o, d)?;
        let grid = self.tools.grid;
        let mut snap = if free { Snap::Free } else { Snap::Grid };
        if let Some(a) = anchor {
            if let Some(k) = self.tools.draw.lock {
                // Along a world axis from the last point.
                let ax = [DVec3::X, DVec3::Y, DVec3::Z][k];
                let w = a - o;
                let b = ax.dot(d);
                let den = 1.0 - b * b;
                let s = if den > 1e-9 { (b * d.dot(w) - ax.dot(w)) / den } else { (p - a).dot(ax) };
                let s = if free || grid <= 0.0 { s } else { (s / grid).round() * grid };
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
        Some(Cursor { p: dv(&self.draw_round(p)), vertex: None, snap, plane })
    }

    fn cursor_vertex(&self, c: &Cursor) -> Vertex {
        c.vertex.unwrap_or_else(|| self.draw_round(c.p))
    }

    /// A polygon facing the camera (its first corner kept).
    fn facing(v: &[Vertex], eye: DVec3) -> Vec<Vertex> {
        let p: Vec<DVec3> = v.iter().map(dv).collect();
        let mut out = v.to_vec();
        if p.len() >= 3 && face_normal(&p).dot(eye - p[0]) < 0.0 {
            out[1..].reverse();
        }
        out
    }

    /// Commit new faces and lines (and deletions) as one step, with the edge
    /// lines worked out for every edge the faces touch.
    fn draw_commit(&mut self, delete: &[usize], faces: Vec<Vec<Vertex>>, lines: Vec<Edge>, label: &str) {
        let mut doc = self.doc.clone();
        let mut touched: Vec<Edge> = vec![];
        for &i in delete {
            if let Some(l) = doc.lines.get(i)
                && matches!(l.kind, Kind::Tri(_) | Kind::Quad(_))
            {
                let v = l.kind.vertices();
                touched.extend((0..v.len()).map(|k| (v[k], v[(k + 1) % v.len()])));
            }
        }
        let mut insert = vec![];
        for f in &faces {
            touched.extend((0..f.len()).map(|k| (f[k], f[(k + 1) % f.len()])));
            insert.extend(polygon_text("16", f));
        }
        for (a, b) in &lines {
            insert.extend(polygon_text("24", &[*a, *b]));
        }
        let mut edits: Vec<TextEdit> = delete.iter().map(|&i| TextEdit::delete(i)).collect();
        if !insert.is_empty() {
            edits.push(TextEdit { line: doc.lines.len(), remove: 0, insert });
        }
        doc.apply(&edits);
        let (hard, flat) = (self.settings.edger_hard_deg, self.settings.edger_flat_deg);
        let more = auto_edges(&doc, &touched, hard, flat);
        doc.apply(&more);
        self.commit(doc.to_text(), label);
        self.status = format!("{label}: {} face(s), {} line(s)", faces.len(), lines.len());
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
        // A chain of edge lines under way goes on.
        if let Some(prev) = self.tools.draw.chain {
            if prev != p {
                self.draw_commit(&[], vec![], vec![(prev, p)], "Draw line");
                self.tools.draw.chain = Some(p);
            }
            return;
        }
        let edge = self.open_edge_at(v, pos, 60.0, true).filter(|(a, b)| *a != p && *b != p);
        let Some((a, b)) = edge else {
            self.tools.draw.chain = Some(p);
            self.tools.draw.last_tri = None;
            self.status = "Draw: click the next point (Enter, right-click or Esc ends the line; a typed number is its length)".into();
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
                self.draw_commit(&[i], vec![quad], vec![], "Draw quad");
                self.tools.draw.last_tri = None;
                return;
            }
        }
        if face_normal(&[dv(&a), dv(&b), dv(&p)]).length() < 1e-9 {
            self.status = "Draw: that point is in line with the edge; click away from it (or drag the edge to extrude)".into();
            return;
        }
        let tri = Self::facing(&[a, b, p], eye);
        self.draw_commit(&[], vec![tri.clone()], vec![], "Draw triangle");
        self.tools.draw.last_tri = Some([tri[0], tri[1], tri[2]]);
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
        self.draw_commit(&[], vec![face], vec![], "Fill");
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
        self.draw_commit(&[], faces, vec![], "Bridge");
    }

    /// Shift+click: delete the line or face under the pointer.
    fn draw_delete(&mut self, v: &ViewResult, pos: Pos2) {
        let Some(i) = self.draw_hover_line(v, pos) else { return };
        self.draw_commit(&[i], vec![], vec![], "Delete");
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
                self.draw_cursor(v, p, ctrl, Some(pl))
            }
            (Some(p), None) => self.draw_cursor(v, p, ctrl, None),
            _ => None,
        };
        self.tools.draw.cursor = cursor;

        if key(egui::Key::Escape) {
            let d = &mut self.tools.draw;
            if d.chain.is_some() || d.drag.is_some() || d.bridge.is_some() || d.pick_plane || !d.typed.is_empty() {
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
                    self.tools.draw.chain = None;
                    self.tools.draw.lock = None;
                }
            }
        }
        if resp.secondary_clicked() {
            self.tools.draw.chain = None;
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
        if !alt && resp.drag_started_by(egui::PointerButton::Primary) && self.tools.draw.chain.is_none() {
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
                    self.draw_commit(&[], vec![face], vec![], "Extrude");
                }
            }
            self.tools.draw.typed.clear();
            self.tools.draw.lock = None;
        } else if resp.clicked()
            && let (Some(p), Some(c)) = (hover, cursor)
        {
            if shift {
                self.draw_delete(v, p);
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
        let grid = if self.tools.grid > 0.0 { self.tools.grid } else { 20.0 };
        let pl = c.plane;
        let w = c.p - pl.origin;
        let (cu, cv) = ((w.dot(pl.u) / grid).round(), (w.dot(pl.v) / grid).round());
        let base = pl.origin + pl.u * cu * grid + pl.v * cv * grid + pl.normal() * (w.dot(pl.normal()));
        let n = 6i32;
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
        if shift {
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
        } else if let Some(prev) = self.tools.draw.chain {
            if let (Some(a), Some(b)) = (target(dv(&prev)), target(c.p)) {
                painter.line_segment([a, b], Stroke::new(2.0, preview));
            }
        } else if let Some(h) = hover {
            let p = self.cursor_vertex(&c);
            if let Some((a, b)) = self.open_edge_at(v, h, 60.0, true).filter(|(a, b)| *a != p && *b != p) {
                let pts: Vec<Pos2> = [a, b, p].iter().filter_map(|x| target(dv(x))).collect();
                if pts.len() == 3 {
                    painter.add(egui::Shape::convex_polygon(pts.clone(), preview.gamma_multiply(0.22), Stroke::NONE));
                    painter.line_segment([pts[0], pts[1]], Stroke::new(3.0, preview));
                    painter.line_segment([pts[1], pts[2]], Stroke::new(1.0, preview));
                    painter.line_segment([pts[2], pts[0]], Stroke::new(1.0, preview));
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
    fn edges_follow_the_faces() {
        // A flat square of two triangles: the diagonal needs no line; its border does.
        let d = doc("3 16 0 0 0 10 0 0 10 0 10\n3 16 0 0 0 10 0 10 0 0 10\n");
        let v: Vec<Vertex> = d.lines[0].kind.vertices().to_vec();
        let w: Vec<Vertex> = d.lines[1].kind.vertices().to_vec();
        let touched = vec![(v[0], v[1]), (v[1], v[2]), (v[2], v[0]), (w[1], w[2]), (w[2], w[0])];
        let edits = auto_edges(&d, &touched, 50.0, 0.5);
        let mut after = d.clone();
        after.apply(&edits);
        let lines = after.lines.iter().filter(|l| matches!(l.kind, Kind::Line(_))).count();
        assert_eq!(lines, 4);
        // Folded up by 90°: the shared edge becomes an edge line too.
        let f = doc("3 16 0 0 0 10 0 0 10 0 10\n3 16 0 0 0 10 0 10 0 -10 0\n");
        let v: Vec<Vertex> = f.lines[0].kind.vertices().to_vec();
        let edits = auto_edges(&f, &[(v[0], v[2])], 50.0, 0.5);
        assert_eq!(edits.len(), 1);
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
