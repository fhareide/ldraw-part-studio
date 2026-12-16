//! Split edges, subdivide faces and smooth vertices, in the manner of Blender.
//!
//! - [`split_edges`] cuts edges at the midpoint, or into equal parts. The
//!   faces on a cut edge are filled again with quads and triangles, fanned
//!   from a new point, and edge and conditional lines along it are cut too.
//! - [`subdivide`] splits faces with Catmull-Clark (any face becomes quads),
//!   Loop (triangles) or a flat split. The border of the selection stays
//!   where it is, and edges with an edge line stay sharp, like a crease in
//!   Blender. Faces next to the selection get the new border points, so no
//!   T-junctions are left. Lines along subdivided edges are cut and follow
//!   their edge; the Edger can add lines on the new edges.
//! - [`smooth`] moves each selected vertex towards the middle of its
//!   neighbours.
//!
//! New points are rounded to the coordinate decimals; points that do not move
//! keep their exact text. Every result is a list of text edits on the
//! document, so the caller makes it one undo step. See
//! `docs/subdivide-decisions.md`.

use crate::decimal::Dec;
use crate::edit::map_vertices;
use crate::geometry::{QuadShape, V3, cross, len, quad_shape, quad_warp_deg, sub};
use crate::meshops::polygon_faces;
use crate::model::{Document, Kind, TextEdit, Vertex, format_kind};
use crate::round::Precision;
use crate::tools::{self, EdgerOptions, Surroundings};
use std::collections::{BTreeSet, HashMap, HashSet};

pub type Edge = (Vertex, Vertex);

fn key(a: Vertex, b: Vertex) -> Edge {
    if a.f() <= b.f() { (a, b) } else { (b, a) }
}

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn mul(a: V3, k: f64) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}

fn lerp(a: V3, b: V3, t: f64) -> V3 {
    add(a, mul(sub(b, a), t))
}

fn mean(ps: impl IntoIterator<Item = V3>) -> V3 {
    let (mut s, mut n) = ([0.0; 3], 0.0);
    for p in ps {
        s = add(s, p);
        n += 1.0;
    }
    if n > 0.0 { mul(s, 1.0 / n) } else { s }
}

fn vx(p: V3, places: u32) -> Vertex {
    let d = |x: f64| Dec::from_f64(x, places).unwrap_or(Dec::ZERO);
    Vertex::new(d(p[0]), d(p[1]), d(p[2]))
}

fn tri_area(a: V3, b: V3, c: V3) -> f64 {
    len(cross(sub(b, a), sub(c, a))) / 2.0
}

// ------------------------------------------------------------ filling faces

/// Points added along edges, in order from `key.0` to `key.1`.
type Inserts = HashMap<Edge, Vec<Vertex>>;

/// The points from `a` to `b`, ends included.
fn chain(a: Vertex, b: Vertex, ins: &Inserts) -> Vec<Vertex> {
    let k = key(a, b);
    let mut mid = ins.get(&k).cloned().unwrap_or_default();
    if k.0 != a {
        mid.reverse();
    }
    let mut out = vec![a];
    out.extend(mid);
    out.push(b);
    out
}

/// A face's corners with the points on its sides, and where the first
/// added point is; `None` when no side has any.
fn refill(corners: &[Vertex], ins: &Inserts) -> Option<(Vec<Vertex>, usize)> {
    let n = corners.len();
    let mut poly = vec![];
    let mut start = None;
    for k in 0..n {
        let c = chain(corners[k], corners[(k + 1) % n], ins);
        poly.push(c[0]);
        if c.len() > 2 && start.is_none() {
            start = Some(poly.len());
        }
        poly.extend(&c[1..c.len() - 1]);
    }
    start.map(|s| (poly, s))
}

fn good_quad(q: [Vertex; 4]) -> bool {
    let p = q.map(|x| x.f());
    quad_shape(p) == QuadShape::Convex && quad_warp_deg(p) < 0.5
}

fn flat(a: Vertex, b: Vertex, d: Vertex) -> bool {
    tri_area(a.f(), b.f(), d.f()) < 1e-9
}

/// A polygon with points along its sides as faces: fanned from corner
/// `start` (a point added on a side), with pairs joined into quads where
/// they are flat and convex. When a fan from there would lay a triangle
/// along a side (two or more points on that side), the next corner that
/// makes a clean fan is used; when none does, the polygon is cut ear by ear.
fn fill(poly: &[Vertex], start: usize) -> Vec<Kind> {
    let n0 = poly.len();
    let mut c: Vec<Vertex> = vec![];
    for k in 0..n0 {
        let x = poly[(start + k) % n0];
        if c.last() != Some(&x) {
            c.push(x);
        }
    }
    while c.len() > 1 && c.first() == c.last() {
        c.pop();
    }
    let n = c.len();
    if n < 3 {
        return vec![];
    }
    let clean = |k: usize| (1..n - 1).all(|i| !flat(c[k], c[(k + i) % n], c[(k + i + 1) % n]));
    let Some(apex) = (0..n).find(|&k| clean(k)) else {
        return ear_clip(&c).map(|t| pair(&t)).unwrap_or_else(|| polygon_faces(&c));
    };
    let c: Vec<Vertex> = (0..n).map(|i| c[(apex + i) % n]).collect();
    let mut out = vec![];
    let mut i = 1;
    while i + 1 < n {
        if i + 2 < n && good_quad([c[0], c[i], c[i + 1], c[i + 2]]) {
            out.push(Kind::Quad([c[0], c[i], c[i + 1], c[i + 2]]));
            i += 2;
        } else {
            out.push(Kind::Tri([c[0], c[i], c[i + 1]]));
            i += 1;
        }
    }
    out
}

/// Cut a polygon into triangles, best-shaped ear first. Corners on a straight
/// run are never an ear, so no triangle is flat. `None` when it gets stuck.
fn ear_clip(c: &[Vertex]) -> Option<Vec<[Vertex; 3]>> {
    let p: Vec<V3> = c.iter().map(|v| v.f()).collect();
    let mut normal = [0.0; 3];
    for k in 0..p.len() {
        let (a, b) = (p[k], p[(k + 1) % p.len()]);
        normal = add(normal, cross(a, b));
    }
    let side = |u: V3, v: V3, x: V3| dot3(cross(sub(v, u), sub(x, u)), normal);
    let angle = |a: V3, b: V3, d: V3| {
        let (u, v) = (sub(b, a), sub(d, a));
        (dot3(u, v) / (len(u) * len(v)).max(1e-12)).clamp(-1.0, 1.0).acos()
    };
    let mut idx: Vec<usize> = (0..c.len()).collect();
    let mut tris = vec![];
    while idx.len() > 3 {
        let m = idx.len();
        let mut best: Option<(f64, usize)> = None;
        for k in 0..m {
            let (a, b, d) = (idx[(k + m - 1) % m], idx[k], idx[(k + 1) % m]);
            if side(p[a], p[b], p[d]) <= 1e-9 {
                continue; // flat or reflex
            }
            let inside = |x: V3| side(p[a], p[b], x) >= -1e-9 && side(p[b], p[d], x) >= -1e-9 && side(p[d], p[a], x) >= -1e-9;
            if idx.iter().any(|&j| j != a && j != b && j != d && inside(p[j])) {
                continue;
            }
            let q = angle(p[a], p[b], p[d]).min(angle(p[b], p[d], p[a])).min(angle(p[d], p[a], p[b]));
            if best.is_none_or(|(bq, _)| q > bq) {
                best = Some((q, k));
            }
        }
        let (_, k) = best?;
        let m = idx.len();
        tris.push([c[idx[(k + m - 1) % m]], c[idx[k]], c[idx[(k + 1) % m]]]);
        idx.remove(k);
    }
    if !flat(c[idx[0]], c[idx[1]], c[idx[2]]) {
        tris.push([c[idx[0]], c[idx[1]], c[idx[2]]]);
    }
    Some(tris)
}

fn dot3(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Triangles joined in pairs into quads where the quad is flat and convex.
fn pair(tris: &[[Vertex; 3]]) -> Vec<Kind> {
    let join = |t: [Vertex; 3], s: [Vertex; 3]| -> Option<[Vertex; 4]> {
        for k in 0..3 {
            let (x, y, z) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
            // `s` runs y to x; its third corner closes the quad.
            for j in 0..3 {
                if s[j] == y && s[(j + 1) % 3] == x {
                    return Some([y, z, x, s[(j + 2) % 3]]);
                }
            }
        }
        None
    };
    let mut used = vec![false; tris.len()];
    let mut out = vec![];
    for i in 0..tris.len() {
        if used[i] {
            continue;
        }
        used[i] = true;
        let q = (i + 1..tris.len()).find_map(|j| join(tris[i], tris[j]).filter(|q| !used[j] && good_quad(*q)).map(|q| (j, q)));
        match q {
            Some((j, q)) => {
                used[j] = true;
                out.push(Kind::Quad(q));
            }
            None => out.push(Kind::Tri(tris[i])),
        }
    }
    out
}

fn texts(colour: &str, kinds: &[Kind]) -> Vec<String> {
    kinds.iter().map(|k| format_kind(colour, k)).collect()
}

/// An edge or conditional line cut along `pts` (ends included).
fn cut_line(colour: &str, kind: &Kind, pts: &[Vertex]) -> Vec<String> {
    pts.windows(2)
        .filter(|w| w[0] != w[1])
        .map(|w| match kind {
            Kind::Cond([_, _, c, d]) => format_kind(colour, &Kind::Cond([w[0], w[1], *c, *d])),
            _ => format_kind(colour, &Kind::Line([w[0], w[1]])),
        })
        .collect()
}

// ------------------------------------------------------------ split edges

/// What a split made: the edits, and the vertices along the split edges
/// (their ends and the new points), to select.
#[derive(Clone, Debug, Default)]
pub struct Split {
    pub edits: Vec<TextEdit>,
    pub verts: Vec<Vertex>,
    /// New points made.
    pub made: usize,
}

/// Split each edge into `cuts + 1` equal parts. Faces using the edge are
/// filled again, and edge and conditional lines along it are cut too.
pub fn split_edges(doc: &Document, edges: &[Edge], cuts: usize, places: u32) -> Split {
    let cuts = cuts.max(1);
    let mut ins: Inserts = HashMap::new();
    let mut verts = vec![];
    let mut made = 0;
    for &(a, b) in edges {
        let k = key(a, b);
        if a == b || ins.contains_key(&k) {
            continue;
        }
        let mut pts: Vec<Vertex> = vec![];
        for i in 1..=cuts {
            let p = vx(lerp(k.0.f(), k.1.f(), i as f64 / (cuts + 1) as f64), places);
            if p != k.0 && p != k.1 && pts.last() != Some(&p) {
                pts.push(p);
            }
        }
        if pts.is_empty() {
            continue;
        }
        made += pts.len();
        for x in chain(k.0, k.1, &HashMap::from([(k, pts.clone())])) {
            if !verts.contains(&x) {
                verts.push(x);
            }
        }
        ins.insert(k, pts);
    }
    let mut edits = vec![];
    if ins.is_empty() {
        return Split { edits, verts, made };
    }
    for (i, l) in doc.lines.iter().enumerate() {
        match &l.kind {
            Kind::Tri(_) | Kind::Quad(_) => {
                if let Some((poly, start)) = refill(l.kind.vertices(), &ins) {
                    edits.push(TextEdit::replace_many(i, texts(&l.colour_raw, &fill(&poly, start))));
                }
            }
            Kind::Line([a, b]) | Kind::Cond([a, b, _, _]) if ins.contains_key(&key(*a, *b)) => {
                edits.push(TextEdit::replace_many(i, cut_line(&l.colour_raw, &l.kind, &chain(*a, *b, &ins))));
            }
            _ => {}
        }
    }
    Split { edits, verts, made }
}

// ------------------------------------------------------------ subdivide

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    /// Every face becomes quads, one per corner; the surface is smoothed.
    CatmullClark,
    /// Every triangle becomes four; the surface is smoothed. Quads are cut
    /// into two triangles first.
    Loop,
    /// Triangles into four, quads into four, nothing moves.
    Simple,
}

impl Method {
    pub const ALL: [Method; 3] = [Method::CatmullClark, Method::Loop, Method::Simple];

    pub fn label(self) -> &'static str {
        match self {
            Method::CatmullClark => "Catmull-Clark",
            Method::Loop => "Loop",
            Method::Simple => "Simple (flat)",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SubdivOptions {
    pub method: Method,
    /// How many times, 1 to 4.
    pub levels: usize,
    /// Run the Edger on the new faces: conditional lines on soft folds and
    /// edge lines on hard ones.
    pub add_lines: bool,
}

impl Default for SubdivOptions {
    fn default() -> Self {
        SubdivOptions { method: Method::CatmullClark, levels: 1, add_lines: true }
    }
}

/// Loop when every face is a triangle, else Catmull-Clark.
pub fn auto_method(doc: &Document, faces: &BTreeSet<usize>) -> Method {
    let all_tris = faces.iter().all(|&i| !matches!(doc.lines.get(i).map(|l| &l.kind), Some(Kind::Quad(_))));
    if all_tris { Method::Loop } else { Method::CatmullClark }
}

/// What a subdivision made: the edits, and the vertices of the new faces.
#[derive(Clone, Debug, Default)]
pub struct Subdivided {
    pub edits: Vec<TextEdit>,
    pub verts: Vec<Vertex>,
    pub faces: usize,
}

#[derive(Clone)]
struct Pt {
    pos: V3,
    /// The vertex it was in the file.
    orig: Option<Vertex>,
    /// On an original edge: which, and how far along (0 at its first end).
    on: Option<(usize, f64)>,
}

#[derive(Clone)]
struct Poly {
    pts: Vec<usize>,
    /// The document line it came from.
    line: usize,
}

struct Mesh {
    pts: Vec<Pt>,
    faces: Vec<Poly>,
    /// Sharp edges, as (smaller, larger) point ids.
    crease: HashSet<(usize, usize)>,
    /// Original edges: their two end points.
    orig_edges: Vec<(usize, usize)>,
    orig_edge_of: HashMap<(usize, usize), usize>,
}

fn ek(a: usize, b: usize) -> (usize, usize) {
    (a.min(b), a.max(b))
}

impl Mesh {
    /// How far along original edge `e` point `p` is, if it lies on it.
    fn param(&self, p: usize, e: usize) -> Option<f64> {
        let (a, b) = self.orig_edges[e];
        if p == a {
            Some(0.0)
        } else if p == b {
            Some(1.0)
        } else {
            match self.pts[p].on {
                Some((x, t)) if x == e => Some(t),
                _ => None,
            }
        }
    }

    /// The original edge that the edge from `u` to `v` lies along, and the
    /// parameter of its middle.
    fn along(&self, u: usize, v: usize) -> Option<(usize, f64)> {
        let e = match (self.pts[u].on, self.pts[v].on) {
            (Some((e, _)), _) | (_, Some((e, _))) => e,
            _ => *self.orig_edge_of.get(&ek(u, v))?,
        };
        Some((e, (self.param(u, e)? + self.param(v, e)?) / 2.0))
    }

    fn edge_faces(&self) -> HashMap<(usize, usize), Vec<usize>> {
        let mut m: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
        for (f, poly) in self.faces.iter().enumerate() {
            let n = poly.pts.len();
            for k in 0..n {
                m.entry(ek(poly.pts[k], poly.pts[(k + 1) % n])).or_default().push(f);
            }
        }
        m
    }

    /// Cut quads into two triangles along the shorter diagonal.
    fn triangulate(&mut self) {
        let mut out = vec![];
        for f in std::mem::take(&mut self.faces) {
            if f.pts.len() == 3 {
                out.push(f);
                continue;
            }
            let p = |i: usize| self.pts[f.pts[i]].pos;
            let c = &f.pts;
            let (a, b) = if len(sub(p(2), p(0))) <= len(sub(p(3), p(1))) {
                ([c[0], c[1], c[2]], [c[0], c[2], c[3]])
            } else {
                ([c[1], c[2], c[3]], [c[1], c[3], c[0]])
            };
            out.push(Poly { pts: a.to_vec(), line: f.line });
            out.push(Poly { pts: b.to_vec(), line: f.line });
        }
        self.faces = out;
    }

    fn new_point(&mut self, u: usize, v: usize, pos: V3) -> usize {
        let on = self.along(u, v);
        self.pts.push(Pt { pos, orig: None, on });
        self.pts.len() - 1
    }

    fn step(&mut self, method: Method) {
        let ef = self.edge_faces();
        let border = |e: &(usize, usize)| ef[e].len() != 2;
        let sharp = |e: &(usize, usize)| border(e) || self.crease.contains(e);
        // Per vertex: its edges, and whether it is on the border.
        let mut vedges: HashMap<usize, Vec<(usize, usize)>> = HashMap::new();
        let mut order: Vec<(usize, usize)> = ef.keys().copied().collect();
        order.sort();
        for e in &order {
            vedges.entry(e.0).or_default().push(*e);
            vedges.entry(e.1).or_default().push(*e);
        }
        let old_pos: Vec<V3> = self.pts.iter().map(|p| p.pos).collect();
        let pos = |i: usize| old_pos[i];
        let other = |e: (usize, usize), v: usize| if e.0 == v { e.1 } else { e.0 };
        let centre = |f: usize| mean(self.faces[f].pts.iter().map(|&i| pos(i)));
        // Edge points.
        let mut epos: HashMap<(usize, usize), V3> = HashMap::new();
        for e in &order {
            let mid = lerp(pos(e.0), pos(e.1), 0.5);
            let p = if sharp(e) || method == Method::Simple {
                mid
            } else {
                let fs = &ef[e];
                match method {
                    Method::CatmullClark => mul(add(add(pos(e.0), pos(e.1)), add(centre(fs[0]), centre(fs[1]))), 0.25),
                    _ => {
                        // Loop: 3/8 of each end, 1/8 of each far corner.
                        let far = |f: usize| self.faces[f].pts.iter().copied().find(|&x| x != e.0 && x != e.1).unwrap_or(e.0);
                        add(mul(add(pos(e.0), pos(e.1)), 0.375), mul(add(pos(far(fs[0])), pos(far(fs[1]))), 0.125))
                    }
                }
            };
            epos.insert(*e, p);
        }
        // Vertex points.
        let mut vpos: HashMap<usize, V3> = HashMap::new();
        if method != Method::Simple {
            let mut vfaces: HashMap<usize, Vec<usize>> = HashMap::new();
            for (f, poly) in self.faces.iter().enumerate() {
                for &x in &poly.pts {
                    vfaces.entry(x).or_default().push(f);
                }
            }
            for (&v, es) in &vedges {
                if es.iter().any(border) {
                    continue; // the border stays
                }
                let creases: Vec<&(usize, usize)> = es.iter().filter(|e| self.crease.contains(e)).collect();
                let p = pos(v);
                let np = match creases.len() {
                    0 | 1 => {
                        let n = es.len() as f64;
                        match method {
                            Method::CatmullClark => {
                                let q = mean(vfaces[&v].iter().map(|&f| centre(f)));
                                let r = mean(es.iter().map(|e| lerp(pos(e.0), pos(e.1), 0.5)));
                                mul(add(add(q, mul(r, 2.0)), mul(p, n - 3.0)), 1.0 / n)
                            }
                            _ => {
                                let beta = if es.len() == 3 { 3.0 / 16.0 } else { 3.0 / (8.0 * n) };
                                let s = es.iter().map(|e| pos(other(*e, v))).fold([0.0; 3], add);
                                add(mul(p, 1.0 - n * beta), mul(s, beta))
                            }
                        }
                    }
                    2 => {
                        let s = add(pos(other(*creases[0], v)), pos(other(*creases[1], v)));
                        mul(add(mul(p, 6.0), s), 0.125)
                    }
                    _ => p, // a corner stays
                };
                vpos.insert(v, np);
            }
        }
        // New points on the edges, and the creases carried down.
        let mut eid: HashMap<(usize, usize), usize> = HashMap::new();
        for e in &order {
            let id = self.new_point(e.0, e.1, epos[e]);
            eid.insert(*e, id);
            if self.crease.contains(e) {
                self.crease.insert(ek(e.0, id));
                self.crease.insert(ek(id, e.1));
            }
        }
        // New faces, wound as the old ones.
        let old = std::mem::take(&mut self.faces);
        let mut out = vec![];
        for f in &old {
            let c = &f.pts;
            let n = c.len();
            let e = |k: usize| eid[&ek(c[k % n], c[(k + 1) % n])];
            let quads = method == Method::CatmullClark || (method == Method::Simple && n == 4);
            if quads {
                let fc = mean(c.iter().map(|&i| pos(i)));
                self.pts.push(Pt { pos: fc, orig: None, on: None });
                let mid = self.pts.len() - 1;
                for (k, &corner) in c.iter().enumerate() {
                    out.push(Poly { pts: vec![corner, e(k), mid, e(k + n - 1)], line: f.line });
                }
            } else {
                let (ab, bc, ca) = (e(0), e(1), e(2));
                for pts in [[c[0], ab, ca], [ab, c[1], bc], [ca, bc, c[2]], [ab, bc, ca]] {
                    out.push(Poly { pts: pts.to_vec(), line: f.line });
                }
            }
        }
        self.faces = out;
        for (v, p) in vpos {
            self.pts[v].pos = p;
        }
    }
}

/// Subdivide the faces on `faces` (document lines of triangles and quads).
pub fn subdivide(doc: &Document, faces: &BTreeSet<usize>, o: SubdivOptions, p: Precision) -> Result<Subdivided, String> {
    let places = p.coords;
    let sel: Vec<usize> =
        faces.iter().copied().filter(|&i| matches!(doc.lines.get(i).map(|l| &l.kind), Some(Kind::Tri(_) | Kind::Quad(_)))).collect();
    if sel.is_empty() {
        return Err("Subdivide: select faces first".into());
    }
    // The mesh of the selected faces.
    let mut m = Mesh { pts: vec![], faces: vec![], crease: HashSet::new(), orig_edges: vec![], orig_edge_of: HashMap::new() };
    let mut id_of: HashMap<Vertex, usize> = HashMap::new();
    for &i in &sel {
        let mut pts = vec![];
        for v in doc.lines[i].kind.vertices() {
            let id = *id_of.entry(*v).or_insert_with(|| {
                m.pts.push(Pt { pos: v.f(), orig: Some(*v), on: None });
                m.pts.len() - 1
            });
            if pts.last() != Some(&id) {
                pts.push(id);
            }
        }
        while pts.len() > 1 && pts.first() == pts.last() {
            pts.pop();
        }
        if pts.len() >= 3 {
            m.faces.push(Poly { pts, line: i });
        }
    }
    for f in &m.faces {
        let n = f.pts.len();
        for k in 0..n {
            let e = ek(f.pts[k], f.pts[(k + 1) % n]);
            if !m.orig_edge_of.contains_key(&e) {
                m.orig_edge_of.insert(e, m.orig_edges.len());
                m.orig_edges.push(e);
            }
        }
    }
    // Edges with an edge line are sharp.
    let vid = |v: &Vertex| id_of.get(v).copied();
    for l in &doc.lines {
        if let Kind::Line([a, b]) = &l.kind
            && let (Some(a), Some(b)) = (vid(a), vid(b))
            && m.orig_edge_of.contains_key(&ek(a, b))
        {
            m.crease.insert(ek(a, b));
        }
    }
    let selected_ef = m.edge_faces();
    let border_orig: HashSet<usize> = selected_ef.iter().filter(|(_, f)| f.len() == 1).map(|(e, _)| m.orig_edge_of[e]).collect();
    if o.method == Method::Loop {
        m.triangulate();
    }
    for _ in 0..o.levels.clamp(1, 4) {
        m.step(o.method);
    }

    // Final vertices: points that did not move keep their text.
    let fin: Vec<Vertex> = m
        .pts
        .iter()
        .map(|pt| match pt.orig {
            Some(v) if v.f() == pt.pos => v,
            _ => vx(pt.pos, places),
        })
        .collect();
    let moved: HashMap<Vertex, Vertex> = m.pts.iter().zip(&fin).filter_map(|(pt, f)| pt.orig.filter(|o| o != f).map(|o| (o, *f))).collect();
    // The points along each original edge, from its first end.
    let mut along: Vec<Vec<(f64, usize)>> = vec![vec![]; m.orig_edges.len()];
    for (i, pt) in m.pts.iter().enumerate() {
        if let Some((e, t)) = pt.on {
            along[e].push((t, i));
        }
    }
    let mut ins: Inserts = HashMap::new();
    let mut edge_chain: HashMap<Edge, Vec<Vertex>> = HashMap::new(); // by original vertices, final points
    for (e, list) in along.iter_mut().enumerate() {
        list.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (a, b) = m.orig_edges[e];
        let (va, vb) = (m.pts[a].orig.unwrap(), m.pts[b].orig.unwrap());
        let mut mid: Vec<Vertex> = list.iter().map(|&(_, i)| fin[i]).collect();
        let k = key(va, vb);
        let mut full = vec![fin[a]];
        full.extend(mid.iter().copied());
        full.push(fin[b]);
        if k.0 != va {
            mid.reverse();
            full.reverse();
        }
        ins.insert(k, mid);
        edge_chain.insert(k, full);
    }
    // The border of the selection, cut: lines the Edger must not add.
    let mut border_segs: HashSet<Edge> = HashSet::new();
    for &e in &border_orig {
        let (a, b) = m.orig_edges[e];
        let c = &edge_chain[&key(m.pts[a].orig.unwrap(), m.pts[b].orig.unwrap())];
        border_segs.extend(c.windows(2).map(|w| key(w[0], w[1])));
    }

    // The new faces, per document line.
    let mut by_line: HashMap<usize, Vec<Kind>> = HashMap::new();
    let mut verts: Vec<Vertex> = vec![];
    let mut seen: HashSet<Vertex> = HashSet::new();
    let mut count = 0;
    for f in &m.faces {
        let vs: Vec<Vertex> = f.pts.iter().map(|&i| fin[i]).collect();
        for k in polygon_faces(&vs) {
            for v in k.vertices() {
                if seen.insert(*v) {
                    verts.push(*v);
                }
            }
            by_line.entry(f.line).or_default().push(k);
            count += 1;
        }
    }
    // Controls for a conditional line along a final edge: the next corner of
    // each final face on it.
    let mut ctrl: HashMap<Edge, Vec<Vertex>> = HashMap::new();
    for f in &m.faces {
        let n = f.pts.len();
        for k in 0..n {
            let (a, b, c) = (fin[f.pts[k]], fin[f.pts[(k + 1) % n]], fin[f.pts[(k + 2) % n]]);
            ctrl.entry(key(a, b)).or_default().push(c);
        }
    }
    let remap = |v: &Vertex| *moved.get(v).unwrap_or(v);
    let sel_set: HashSet<usize> = sel.iter().copied().collect();
    let mut edits = vec![];
    let mut new_texts: HashSet<String> = HashSet::new();
    for (i, l) in doc.lines.iter().enumerate() {
        if sel_set.contains(&i) {
            let t = texts(&l.colour_raw, by_line.get(&i).map_or(&[][..], |v| &v[..]));
            new_texts.extend(t.iter().cloned());
            edits.push(TextEdit::replace_many(i, t));
            continue;
        }
        match &l.kind {
            Kind::Tri(_) | Kind::Quad(_) => {
                // A neighbour: the new points on its sides, and moved corners.
                let corners: Vec<Vertex> = l.kind.vertices().to_vec();
                let out = match refill(&corners, &ins) {
                    Some((poly, start)) => fill(&poly.iter().map(remap).collect::<Vec<_>>(), start),
                    None if corners.iter().any(|v| moved.contains_key(v)) => polygon_faces(&corners.iter().map(remap).collect::<Vec<_>>()),
                    None => continue,
                };
                edits.push(TextEdit::replace_many(i, texts(&l.colour_raw, &out)));
            }
            Kind::Line([a, b]) | Kind::Cond([a, b, _, _]) if edge_chain.contains_key(&key(*a, *b)) => {
                let k = key(*a, *b);
                let mut pts = edge_chain[&k].clone();
                if k.0 != *a {
                    pts.reverse();
                }
                let out: Vec<String> = match &l.kind {
                    Kind::Cond([_, _, c, d]) => pts
                        .windows(2)
                        .filter(|w| w[0] != w[1])
                        .map(|w| {
                            let (c, d) = match ctrl.get(&key(w[0], w[1])) {
                                Some(cs) if cs.len() == 2 => (cs[0], cs[1]),
                                _ => (remap(c), remap(d)),
                            };
                            format_kind(&l.colour_raw, &Kind::Cond([w[0], w[1], c, d]))
                        })
                        .collect(),
                    _ => cut_line(&l.colour_raw, &l.kind, &pts),
                };
                edits.push(TextEdit::replace_many(i, out));
            }
            k => {
                let vs = k.vertices();
                if vs.iter().any(|v| moved.contains_key(v)) {
                    let one = Document { lines: vec![l.clone()], ..Document::parse("") };
                    edits.extend(map_vertices(&one, |v| moved.get(v).copied()).into_iter().map(|mut e| {
                        e.line = i;
                        e
                    }));
                }
            }
        }
    }
    if o.add_lines {
        let mut after = doc.clone();
        after.apply(&edits);
        let scope: BTreeSet<usize> = after
            .lines
            .iter()
            .enumerate()
            .filter(|(_, l)| matches!(l.kind, Kind::Tri(_) | Kind::Quad(_)) && new_texts.contains(&l.raw))
            .map(|(i, _)| i)
            .collect();
        let opts = EdgerOptions { boundary: false, ..EdgerOptions::default() };
        let r = tools::edger(&after, Some(&scope), Surroundings::default(), opts, p);
        let extra: Vec<String> = r
            .edits
            .into_iter()
            .flat_map(|e| e.insert)
            .filter(|t| match crate::model::Line::parse(t).kind {
                Kind::Line([a, b]) | Kind::Cond([a, b, _, _]) => !border_segs.contains(&key(a, b)),
                _ => true,
            })
            .collect();
        if !extra.is_empty() {
            let last = *sel.last().unwrap();
            edits.push(TextEdit { line: last + 1, remove: 0, insert: extra });
        }
    }
    Ok(Subdivided { edits, verts, faces: count })
}

// ------------------------------------------------------------ smooth

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SmoothOptions {
    /// How far towards the middle of the neighbours each step goes, 0 to 1.
    pub factor: f64,
    pub iterations: usize,
}

impl Default for SmoothOptions {
    fn default() -> Self {
        SmoothOptions { factor: 0.5, iterations: 1 }
    }
}

/// What a smooth made: the edits, and where each selected vertex went (in
/// the order given).
#[derive(Clone, Debug, Default)]
pub struct Smoothed {
    pub edits: Vec<TextEdit>,
    pub verts: Vec<Vertex>,
}

/// Move each vertex towards the middle of its neighbours along face sides.
/// A vertex on an open border follows only the border, so the outline keeps
/// its shape; a vertex on no face follows its edge lines. Vertices not
/// given stay.
pub fn smooth(doc: &Document, verts: &[Vertex], o: SmoothOptions, places: u32) -> Smoothed {
    let mut face_edges: HashMap<Edge, usize> = HashMap::new();
    let mut line_edges: HashSet<Edge> = HashSet::new();
    for l in &doc.lines {
        match &l.kind {
            Kind::Tri(_) | Kind::Quad(_) => {
                let v = l.kind.vertices();
                for k in 0..v.len() {
                    *face_edges.entry(key(v[k], v[(k + 1) % v.len()])).or_default() += 1;
                }
            }
            Kind::Line([a, b]) | Kind::Cond([a, b, _, _]) => {
                line_edges.insert(key(*a, *b));
            }
            _ => {}
        }
    }
    let mut nbr: HashMap<Vertex, Vec<Vertex>> = HashMap::new();
    let wanted: HashSet<Vertex> = verts.iter().copied().collect();
    for v in &wanted {
        let of = |e: &Edge| {
            if e.0 == *v {
                Some(e.1)
            } else if e.1 == *v {
                Some(e.0)
            } else {
                None
            }
        };
        let on_faces: Vec<(Vertex, usize)> = face_edges.iter().filter_map(|(e, &n)| of(e).map(|x| (x, n))).collect();
        let list: Vec<Vertex> = if on_faces.iter().any(|(_, n)| *n == 1) {
            on_faces.iter().filter(|(_, n)| *n == 1).map(|(x, _)| *x).collect()
        } else if !on_faces.is_empty() {
            on_faces.iter().map(|(x, _)| *x).collect()
        } else {
            line_edges.iter().filter_map(of).collect()
        };
        if !list.is_empty() {
            nbr.insert(*v, list);
        }
    }
    let mut pos: HashMap<Vertex, V3> = HashMap::new();
    for (v, list) in &nbr {
        pos.insert(*v, v.f());
        for x in list {
            pos.insert(*x, x.f());
        }
    }
    let f = o.factor.clamp(0.0, 1.0);
    for _ in 0..o.iterations.max(1) {
        let next: Vec<(Vertex, V3)> = nbr
            .iter()
            .map(|(v, list)| {
                let p = pos[v];
                let c = mean(list.iter().map(|x| pos[x]));
                (*v, lerp(p, c, f))
            })
            .collect();
        for (v, p) in next {
            pos.insert(v, p);
        }
    }
    let to: HashMap<Vertex, Vertex> = nbr.keys().map(|v| (*v, vx(pos[v], places))).filter(|(a, b)| a != b).collect();
    let edits = map_vertices(doc, |v| to.get(v).copied());
    Smoothed { edits, verts: verts.iter().map(|v| *to.get(v).unwrap_or(v)).collect() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f64, y: f64, z: f64) -> Vertex {
        vx([x, y, z], 3)
    }

    fn after(doc: &Document, edits: &[TextEdit]) -> Document {
        let mut d = doc.clone();
        d.apply(edits);
        d
    }

    fn count(d: &Document, f: impl Fn(&Kind) -> bool) -> usize {
        d.lines.iter().filter(|l| f(&l.kind)).count()
    }

    fn area(d: &Document) -> f64 {
        d.lines
            .iter()
            .map(|l| match &l.kind {
                Kind::Tri([a, b, c]) => tri_area(a.f(), b.f(), c.f()),
                Kind::Quad([a, b, c, e]) => tri_area(a.f(), b.f(), c.f()) + tri_area(a.f(), c.f(), e.f()),
                _ => 0.0,
            })
            .sum()
    }

    /// Every face side is used once in each direction: closed and wound one way.
    fn closed(d: &Document) -> bool {
        let mut dir: HashSet<(Vertex, Vertex)> = HashSet::new();
        for l in &d.lines {
            if let Kind::Tri(_) | Kind::Quad(_) = l.kind {
                let x = l.kind.vertices();
                for k in 0..x.len() {
                    if !dir.insert((x[k], x[(k + 1) % x.len()])) {
                        return false;
                    }
                }
            }
        }
        dir.iter().all(|(a, b)| dir.contains(&(*b, *a)))
    }

    /// A closed 10 LDU cube, faces wound outwards, with edge lines on its 12 edges.
    fn cube(lines: bool) -> Document {
        let p = |i: usize| {
            let b = |k: usize| if i >> k & 1 == 1 { 10 } else { 0 };
            format!("{} {} {}", b(0), b(1), b(2))
        };
        let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
        let mut s = String::new();
        for q in quads {
            s += &format!("4 16 {} {} {} {}\n", p(q[0]), p(q[1]), p(q[2]), p(q[3]));
        }
        if lines {
            for (a, b) in [(0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7)] {
                s += &format!("2 24 {} {}\n", p(a), p(b));
            }
        }
        Document::parse(&s)
    }

    #[test]
    fn splitting_a_quad_edge_makes_a_quad_and_a_triangle() {
        let d = Document::parse("4 16 0 0 0 10 0 0 10 10 0 0 10 0\n2 24 0 0 0 10 0 0\n");
        let s = split_edges(&d, &[(v(0.0, 0.0, 0.0), v(10.0, 0.0, 0.0))], 1, 3);
        let out = after(&d, &s.edits);
        assert_eq!(count(&out, |k| matches!(k, Kind::Quad(_))), 1, "{}", out.to_text());
        assert_eq!(count(&out, |k| matches!(k, Kind::Tri(_))), 1, "{}", out.to_text());
        assert!((area(&out) - 100.0).abs() < 1e-9);
        // The edge line is cut at the new point.
        assert!(out.to_text().contains("2 24 0 0 0 5 0 0"), "{}", out.to_text());
        assert!(out.to_text().contains("2 24 5 0 0 10 0 0"), "{}", out.to_text());
        assert_eq!(s.verts.len(), 3);
        assert_eq!(s.made, 1);
    }

    #[test]
    fn splitting_n_times_rounds_and_keeps_a_closed_mesh() {
        let d = cube(false);
        let s = split_edges(&d, &[(v(10.0, 0.0, 0.0), v(10.0, 10.0, 0.0))], 2, 3);
        let out = after(&d, &s.edits);
        assert!(closed(&out), "{}", out.to_text());
        assert!((area(&out) - 600.0).abs() < 1e-6);
        // Thirds of 10, rounded to 3 decimals.
        assert!(out.to_text().contains("10 3.333 0"), "{}", out.to_text());
        assert!(out.to_text().contains("10 6.667 0"), "{}", out.to_text());
        assert_eq!(s.made, 2);
    }

    #[test]
    fn splitting_cuts_conditional_lines_keeping_controls() {
        let d = Document::parse("5 24 0 0 0 0 4 0 1 0 0 -1 0 0\n");
        let s = split_edges(&d, &[(v(0.0, 4.0, 0.0), v(0.0, 0.0, 0.0))], 1, 3);
        let out = after(&d, &s.edits);
        assert_eq!(out.to_text(), "5 24 0 0 0 0 2 0 1 0 0 -1 0 0\n5 24 0 2 0 0 4 0 1 0 0 -1 0 0\n");
    }

    #[test]
    fn splitting_a_triangle_edge_never_makes_a_flat_triangle() {
        let d = Document::parse("3 16 0 0 0 10 0 0 0 10 0\n");
        let s = split_edges(&d, &[(v(0.0, 0.0, 0.0), v(10.0, 0.0, 0.0))], 3, 3);
        let out = after(&d, &s.edits);
        for l in &out.lines {
            if let Kind::Tri([a, b, c]) = l.kind {
                assert!(tri_area(a.f(), b.f(), c.f()) > 1e-6, "{}", out.to_text());
            }
        }
        assert!((area(&out) - 50.0).abs() < 1e-9);
    }

    #[test]
    fn a_triangle_cut_on_every_side_is_filled_by_ears() {
        let d = Document::parse("3 16 0 0 0 9 0 0 0 9 0\n");
        let es = [(v(0.0, 0.0, 0.0), v(9.0, 0.0, 0.0)), (v(9.0, 0.0, 0.0), v(0.0, 9.0, 0.0)), (v(0.0, 9.0, 0.0), v(0.0, 0.0, 0.0))];
        let out = after(&d, &split_edges(&d, &es, 2, 3).edits);
        assert!((area(&out) - 40.5).abs() < 1e-9, "{}", out.to_text());
        for l in &out.lines {
            let x = l.kind.vertices();
            assert!(tri_area(x[0].f(), x[1].f(), x[2].f()) > 1e-6, "{}", out.to_text());
        }
        // Every side point is used: the cut sides match up.
        assert!(out.to_text().contains("3 0 0") && out.to_text().contains("0 6 0"), "{}", out.to_text());
    }

    #[test]
    fn simple_subdivision_of_a_quad_makes_four() {
        let d = Document::parse("4 16 0 0 0 10 0 0 10 10 0 0 10 0\n");
        let o = SubdivOptions { method: Method::Simple, levels: 1, add_lines: false };
        let r = subdivide(&d, &BTreeSet::from([0]), o, Precision::default()).unwrap();
        let out = after(&d, &r.edits);
        assert_eq!(count(&out, |k| matches!(k, Kind::Quad(_))), 4, "{}", out.to_text());
        assert!((area(&out) - 100.0).abs() < 1e-9);
        assert_eq!(r.verts.len(), 9);
    }

    #[test]
    fn catmull_clark_on_a_cube_keeps_it_closed_and_rounds_it() {
        let d = cube(false);
        let all: BTreeSet<usize> = (0..6).collect();
        let o = SubdivOptions { method: Method::CatmullClark, levels: 2, add_lines: true };
        let r = subdivide(&d, &all, o, Precision { coords: 3, matrix: 5 }).unwrap();
        let out = after(&d, &r.edits);
        assert!(closed(&out), "{}", out.to_text());
        // Smaller than the cube, the corners pulled in.
        assert!(area(&out) < 600.0 && area(&out) > 200.0, "{}", area(&out));
        assert!(!out.to_text().contains(" 10 10 10"), "the corner moved");
        // Conditional lines on the new, softly folded edges.
        assert!(count(&out, |k| matches!(k, Kind::Cond(_))) > 0);
        // Every number has at most 3 decimals.
        for l in &out.lines {
            for x in l.kind.vertices() {
                assert!(x.max_decimals() <= 3);
            }
        }
    }

    #[test]
    fn edge_lines_keep_a_cube_sharp() {
        let d = cube(true);
        let all: BTreeSet<usize> = (0..6).collect();
        let o = SubdivOptions { method: Method::CatmullClark, levels: 1, add_lines: true };
        let r = subdivide(&d, &all, o, Precision::default()).unwrap();
        let out = after(&d, &r.edits);
        assert!(closed(&out), "{}", out.to_text());
        // Every edge is creased, so nothing moves: the same box, cut up.
        assert!((area(&out) - 600.0).abs() < 1e-6, "{}", area(&out));
        assert_eq!(count(&out, |k| matches!(k, Kind::Quad(_))), 24);
        // The 12 edge lines are cut in two, and no conditional lines on flat faces.
        assert_eq!(count(&out, |k| matches!(k, Kind::Line(_))), 24, "{}", out.to_text());
        assert_eq!(count(&out, |k| matches!(k, Kind::Cond(_))), 0, "{}", out.to_text());
    }

    #[test]
    fn subdividing_part_of_a_mesh_leaves_no_t_junctions() {
        // Two quads side by side; subdivide the first one.
        let d = Document::parse("4 16 0 0 0 10 0 0 10 10 0 0 10 0\n4 16 10 0 0 20 0 0 20 10 0 10 10 0\n2 24 10 0 0 10 10 0\n");
        let o = SubdivOptions { method: Method::CatmullClark, levels: 1, add_lines: false };
        let r = subdivide(&d, &BTreeSet::from([0]), o, Precision::default()).unwrap();
        let out = after(&d, &r.edits);
        let t = out.to_text();
        // The border stayed: the first quad's corners are all still there.
        assert!(t.contains("10 5 0"), "the neighbour got the border midpoint: {t}");
        assert!((area(&out) - 200.0).abs() < 1e-6, "{}", area(&out));
        // The shared edge line is cut at the midpoint.
        assert!(t.contains("2 24 10 0 0 10 5 0") && t.contains("2 24 10 5 0 10 10 0"), "{t}");
        // Open mesh: each inner side used once in each direction.
        let mut dir: HashSet<(Vertex, Vertex)> = HashSet::new();
        for l in &out.lines {
            if let Kind::Tri(_) | Kind::Quad(_) = l.kind {
                let x = l.kind.vertices();
                for k in 0..x.len() {
                    assert!(dir.insert((x[k], x[(k + 1) % x.len()])), "{t}");
                }
            }
        }
        let open = dir.iter().filter(|(a, b)| !dir.contains(&(*b, *a))).count();
        assert_eq!(open, 9, "only the outer border is open: {t}");
    }

    #[test]
    fn loop_on_a_tetrahedron_stays_closed() {
        let d =
            Document::parse("3 16 0 0 0 0 10 0 10 0 0\n3 16 0 0 0 10 0 0 0 0 10\n3 16 0 0 0 0 0 10 0 10 0\n3 16 10 0 0 0 10 0 0 0 10\n");
        let all: BTreeSet<usize> = (0..4).collect();
        assert_eq!(auto_method(&d, &all), Method::Loop);
        let o = SubdivOptions { method: Method::Loop, levels: 2, add_lines: false };
        let r = subdivide(&d, &all, o, Precision::default()).unwrap();
        let out = after(&d, &r.edits);
        assert!(closed(&out), "{}", out.to_text());
        assert_eq!(count(&out, |k| matches!(k, Kind::Tri(_))), 64);
        assert_eq!(r.faces, 64);
    }

    #[test]
    fn subdivide_needs_faces() {
        let d = Document::parse("2 24 0 0 0 1 0 0\n");
        assert!(subdivide(&d, &BTreeSet::from([0]), SubdivOptions::default(), Precision::default()).is_err());
    }

    #[test]
    fn smoothing_pulls_a_spike_in() {
        // A fan of four triangles round a raised middle point.
        let d = Document::parse(
            "3 16 0 0 5 -10 0 0 0 -10 0\n3 16 0 0 5 0 -10 0 10 0 0\n3 16 0 0 5 10 0 0 0 10 0\n3 16 0 0 5 0 10 0 -10 0 0\n2 24 0 0 5 10 0 0\n",
        );
        let r = smooth(&d, &[v(0.0, 0.0, 5.0)], SmoothOptions { factor: 0.5, iterations: 1 }, 3);
        let out = after(&d, &r.edits);
        assert_eq!(r.verts, vec![v(0.0, 0.0, 2.5)]);
        // Faces and the line through it follow.
        assert!(!out.to_text().contains("0 0 5"), "{}", out.to_text());
        assert!(out.to_text().contains("2 24 0 0 2.5 10 0 0"));
        // More iterations get closer to flat.
        let r = smooth(&d, &[v(0.0, 0.0, 5.0)], SmoothOptions { factor: 1.0, iterations: 3 }, 3);
        assert_eq!(r.verts, vec![v(0.0, 0.0, 0.0)]);
    }

    #[test]
    fn smoothing_a_border_vertex_follows_the_border() {
        // An open strip: the middle of the bottom edge sticks out.
        let d = Document::parse("4 16 0 0 0 5 -2 0 5 10 0 0 10 0\n4 16 5 -2 0 10 0 0 10 10 0 5 10 0\n");
        let r = smooth(&d, &[v(5.0, -2.0, 0.0)], SmoothOptions { factor: 1.0, iterations: 1 }, 3);
        // Its border neighbours are 0 0 0 and 10 0 0, not the top.
        assert_eq!(r.verts, vec![v(5.0, 0.0, 0.0)]);
    }
}
