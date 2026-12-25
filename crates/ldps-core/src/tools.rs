//! Geometry tools: edger, unificator, rectifier, plane slicer and intersector.
//!
//! Each tool reads the document and returns text edits plus a short summary,
//! so it previews, applies and undoes like any other edit. Tools act on the
//! top-level lines of the document: subfile contents are never changed.
//! Original vertices are kept exactly; only new points are rounded.

use crate::decimal::Dec;
use crate::geometry::{QuadShape, V3, angle_deg, corner_angle, cross, dot, len, quad_shape, quad_warp_deg, sub};
use crate::model::{Document, Kind, TextEdit, Vertex, format_kind};
use crate::round::Precision;
use std::collections::{BTreeSet, HashMap, HashSet};

/// Which lines a tool acts on: `None` means the whole document.
/// Line segments, for example the edges around a scope.
pub type Segments = Vec<[[f64; 3]; 2]>;
/// Conditional lines: their two ends, then their two control points.
pub type CondLines = Vec<[[f64; 3]; 4]>;
/// Triangles, for example the faces around a scope.
pub type Triangles = Vec<[[f64; 3]; 3]>;

pub type Scope<'a> = Option<&'a BTreeSet<usize>>;

#[derive(Clone, Debug, Default)]
pub struct ToolResult {
    pub edits: Vec<TextEdit>,
    pub summary: String,
}

fn in_scope(scope: Scope, i: usize) -> bool {
    scope.is_none_or(|s| s.contains(&i))
}

/// Where new lines go: after the last line in scope, or after the last
/// geometry line of the document.
pub(crate) fn insert_point(doc: &Document, scope: Scope) -> usize {
    match scope.and_then(|s| s.iter().next_back()) {
        Some(&last) => (last + 1).min(doc.lines.len()),
        None => doc.lines.iter().rposition(|l| l.kind.is_geometry()).map_or(doc.lines.len(), |i| i + 1),
    }
}

fn faces<'a>(doc: &'a Document, scope: Scope<'a>) -> impl Iterator<Item = (usize, &'a str, &'a [Vertex])> + 'a {
    doc.lines.iter().enumerate().filter_map(move |(i, l)| match &l.kind {
        Kind::Tri(v) if in_scope(scope, i) => Some((i, l.colour_raw.as_str(), &v[..])),
        Kind::Quad(v) if in_scope(scope, i) => Some((i, l.colour_raw.as_str(), &v[..])),
        _ => None,
    })
}

/// Grid key for a point, so points closer than about 0.0005 LDU match.
type QKey = [i64; 3];

fn qkey(p: V3) -> QKey {
    p.map(|v| (v * 1000.0).round() as i64)
}

fn edge_key(a: V3, b: V3) -> (QKey, QKey) {
    let (a, b) = (qkey(a), qkey(b));
    if a <= b { (a, b) } else { (b, a) }
}

pub(crate) fn new_vertex(p: V3, places: u32) -> Vertex {
    let d = |v: f64| Dec::from_f64(v, places).unwrap_or(Dec::ZERO);
    Vertex::new(d(p[0]), d(p[1]), d(p[2]))
}

// ---------------------------------------------------------------- edger

#[derive(Clone, Copy, Debug)]
pub struct EdgerOptions {
    /// Faces folding by more than this many degrees get a hard edge (type 2).
    pub hard_deg: f64,
    /// Faces folding by less than this are flat and get no line.
    pub flat_deg: f64,
    /// Add conditional lines (type 5) on folds between flat and hard.
    pub conditional: bool,
    /// Add edge lines where a face has no neighbour.
    pub boundary: bool,
    /// On the surface of a minifig head, conditional lines only on the
    /// folds of the plain head ([`crate::head`]), not on the print's.
    pub head: bool,
}

impl Default for EdgerOptions {
    fn default() -> Self {
        EdgerOptions { hard_deg: 50.0, flat_deg: 0.5, conditional: true, boundary: true, head: false }
    }
}

#[derive(Clone)]
struct EdgeUse {
    a: Vertex,
    b: Vertex,
    /// A point on each face using this edge, off the edge.
    others: Vec<Vertex>,
    /// At least one face using it is in scope.
    wanted: bool,
}

/// Geometry around the document's own lines, in the document's coordinates:
/// usually everything that referenced subfiles draw.
#[derive(Clone, Copy, Default)]
pub struct Surroundings<'a> {
    /// Edge lines that already exist.
    pub lines: &'a [[V3; 2]],
    /// Conditional lines that already exist, with their control points.
    pub conds: &'a [[V3; 4]],
    /// Faces (as triangles) that neighbour the document's faces.
    pub faces: &'a [[V3; 3]],
}

/// Add the missing edge and conditional lines for the faces in scope.
///
/// Faces from `around` and faces outside the scope count as neighbours, so an
/// edge where a face meets a primitive is judged by its real fold, and lines
/// that already exist there are not drawn twice.
pub fn edger(doc: &Document, scope: Scope, around: Surroundings, opts: EdgerOptions, p: Precision) -> ToolResult {
    let mut existing: Vec<[V3; 2]> = around.lines.to_vec();
    existing.extend(around.conds.iter().map(|c| [c[0], c[1]]));
    let mut have: HashSet<(QKey, QKey)> = existing.iter().map(|s| edge_key(s[0], s[1])).collect();
    for l in &doc.lines {
        if let Kind::Line([a, b]) | Kind::Cond([a, b, _, _]) = &l.kind {
            have.insert(edge_key(a.f(), b.f()));
        }
    }
    let mut edges: HashMap<(QKey, QKey), EdgeUse> = HashMap::new();
    let mut order: Vec<(QKey, QKey)> = vec![];
    let own = faces(doc, None).map(|(i, _, v)| (in_scope(scope, i), v.to_vec()));
    let extra = around.faces.iter().map(|t| (false, t.map(|x| new_vertex(x, p.coords)).to_vec()));
    for (wanted, v) in own.chain(extra) {
        let n = v.len();
        for i in 0..n {
            let (a, b) = (v[i], v[(i + 1) % n]);
            // The corner next to `b` along the face: never on the edge itself.
            let other = v[(i + 2) % n];
            let k = edge_key(a.f(), b.f());
            if k.0 == k.1 {
                continue;
            }
            let e = edges.entry(k).or_insert_with(|| {
                order.push(k);
                EdgeUse { a, b, others: vec![], wanted: false }
            });
            e.others.push(other);
            e.wanted |= wanted;
        }
    }
    // Lines and face edges often meet at T-junctions: one long edge along
    // several shorter ones. Find those by overlap, not only by end points.
    existing.extend(doc.lines.iter().filter_map(|l| match &l.kind {
        Kind::Line([a, b]) | Kind::Cond([a, b, _, _]) => Some([a.f(), b.f()]),
        _ => None,
    }));
    let existing = SegIndex::new(existing);
    let edge_segs = SegIndex::new(order.iter().map(|k| [edges[k].a.f(), edges[k].b.f()]).collect());
    let (mut hard, mut conds, mut bounds) = (vec![], vec![], 0);
    for (n, k) in order.iter().enumerate() {
        if have.contains(k) {
            continue;
        }
        let e = &edges[k];
        if !e.wanted {
            continue;
        }
        let seg = [e.a.f(), e.b.f()];
        if existing.near(seg).any(|j| covers(existing.segs[j], seg)) {
            continue;
        }
        let mut others = e.others.clone();
        if others.len() == 1 {
            // A neighbour whose edge runs along part of this one.
            let found = edge_segs.near(seg).find(|&j| j != n && overlap_len(seg, edge_segs.segs[j]) > COLLINEAR_TOL);
            if let Some(j) = found {
                others.push(edges[&order[j]].others[0]);
            }
        }
        let e = EdgeUse { others, ..*e };
        match e.others.len() {
            1 => {
                if opts.boundary {
                    hard.push(format_kind("24", &Kind::Line([e.a, e.b])));
                    bounds += 1;
                }
            }
            2 => {
                let (a, b) = (e.a.f(), e.b.f());
                let (p, q) = (e.others[0].f(), e.others[1].f());
                let dir = sub(b, a);
                let n1 = cross(dir, sub(p, a));
                let n2 = cross(sub(q, a), dir);
                let fold = angle_deg(n1, n2);
                if fold >= opts.hard_deg {
                    hard.push(format_kind("24", &Kind::Line([e.a, e.b])));
                } else if opts.head && crate::head::on_head_surface(&[e.a, e.b, e.others[0], e.others[1]]) {
                    // Below, from where the plain head has its folds.
                } else if fold > opts.flat_deg && opts.conditional {
                    conds.push(format_kind("24", &Kind::Cond([e.a, e.b, e.others[0], e.others[1]])));
                }
            }
            // Three or more faces on one edge: always a visible edge.
            _ => hard.push(format_kind("24", &Kind::Line([e.a, e.b]))),
        }
    }
    if opts.head && opts.conditional {
        conds.extend(crate::head::head_lines(doc, scope, around, p).edits.into_iter().flat_map(|e| e.insert));
    }
    let summary = format!("Edger: {} edge line(s) ({} on open boundaries), {} conditional line(s)", hard.len(), bounds, conds.len());
    let mut lines = hard;
    lines.extend(conds);
    let edits = if lines.is_empty() { vec![] } else { vec![TextEdit { line: insert_point(doc, scope), remove: 0, insert: lines }] };
    ToolResult { edits, summary }
}

/// Distance under which points count as on a line, for overlap tests.
const COLLINEAR_TOL: f64 = 1e-3;

/// The part of segment `s` that `t` lies along, as a range of distances
/// from `s[0]`; `None` when they are not on one line.
fn overlap_range(s: [V3; 2], t: [V3; 2]) -> Option<(f64, f64)> {
    let d = sub(s[1], s[0]);
    let l = len(d);
    if l < 1e-12 {
        return None;
    }
    let u = d.map(|x| x / l);
    let off = |p: V3| {
        let w = sub(p, s[0]);
        let along = dot(w, u);
        (along, len(sub(w, u.map(|x| x * along))))
    };
    let ((t0, d0), (t1, d1)) = (off(t[0]), off(t[1]));
    if d0 > COLLINEAR_TOL || d1 > COLLINEAR_TOL {
        return None;
    }
    Some((t0.min(t1).max(0.0), t0.max(t1).min(l)))
}

fn overlap_len(s: [V3; 2], t: [V3; 2]) -> f64 {
    overlap_range(s, t).map_or(0.0, |(a, b)| b - a)
}

/// `t` covers all of `s`.
fn covers(t: [V3; 2], s: [V3; 2]) -> bool {
    let l = len(sub(s[1], s[0]));
    overlap_range(s, t).is_some_and(|(a, b)| a <= COLLINEAR_TOL && b >= l - COLLINEAR_TOL)
}

/// Segments bucketed in a grid, to find the ones near a segment quickly.
struct SegIndex {
    segs: Vec<[V3; 2]>,
    cell: f64,
    grid: HashMap<[i64; 3], Vec<usize>>,
    /// Segments too long to bucket: always checked.
    long: Vec<usize>,
}

impl SegIndex {
    fn new(segs: Vec<[V3; 2]>) -> SegIndex {
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for s in &segs {
            for p in s {
                for k in 0..3 {
                    lo[k] = lo[k].min(p[k]);
                    hi[k] = hi[k].max(p[k]);
                }
            }
        }
        let extent = (0..3).map(|k| hi[k] - lo[k]).fold(0.0, f64::max);
        let mut ix = SegIndex { segs: vec![], cell: (extent / 48.0).max(0.5), grid: HashMap::new(), long: vec![] };
        for (i, s) in segs.iter().enumerate() {
            let (a, b) = ix.cells(*s);
            let count: i64 = (0..3).map(|k| b[k] - a[k] + 1).product();
            if count > 512 {
                ix.long.push(i);
                continue;
            }
            for x in a[0]..=b[0] {
                for y in a[1]..=b[1] {
                    for z in a[2]..=b[2] {
                        ix.grid.entry([x, y, z]).or_default().push(i);
                    }
                }
            }
        }
        ix.segs = segs;
        ix
    }

    fn cells(&self, s: [V3; 2]) -> ([i64; 3], [i64; 3]) {
        let c = |v: f64| (v / self.cell).floor() as i64;
        let pad = COLLINEAR_TOL * 2.0;
        ([0, 1, 2].map(|k| c(s[0][k].min(s[1][k]) - pad)), [0, 1, 2].map(|k| c(s[0][k].max(s[1][k]) + pad)))
    }

    /// Segments whose cells touch the bounding box of `s` (each once).
    fn near(&self, s: [V3; 2]) -> impl Iterator<Item = usize> + use<'_> {
        let (a, b) = self.cells(s);
        let mut seen = HashSet::new();
        let mut out = self.long.clone();
        if (0..3).map(|k| b[k] - a[k] + 1).product::<i64>() > 4096 {
            out = (0..self.segs.len()).collect();
        } else {
            for x in a[0]..=b[0] {
                for y in a[1]..=b[1] {
                    for z in a[2]..=b[2] {
                        if let Some(list) = self.grid.get(&[x, y, z]) {
                            out.extend(list.iter().copied().filter(|i| seen.insert(*i)));
                        }
                    }
                }
            }
        }
        out.into_iter()
    }
}

// ---------------------------------------------------------------- unificator

/// Merge vertices closer than `tolerance` into one point, then remove lines
/// that collapse. Each group moves to its member with the fewest decimals
/// (ties: the one used most), so clean values win over noisy ones.
pub fn unify(doc: &Document, scope: Scope, tolerance: f64) -> ToolResult {
    let mut uses: HashMap<Vertex, usize> = HashMap::new();
    for (i, l) in doc.lines.iter().enumerate() {
        if in_scope(scope, i) {
            for v in l.kind.vertices() {
                *uses.entry(*v).or_default() += 1;
            }
        }
    }
    let mut verts: Vec<Vertex> = uses.keys().copied().collect();
    verts.sort_by(|a, b| a.f().partial_cmp(&b.f()).unwrap_or(std::cmp::Ordering::Equal));
    // Grid buckets the size of the tolerance; neighbours are in adjacent cells.
    let cell = tolerance.max(1e-9);
    let cell_of = |p: V3| p.map(|v| (v / cell).floor() as i64);
    let mut grid: HashMap<[i64; 3], Vec<usize>> = HashMap::new();
    for (i, v) in verts.iter().enumerate() {
        grid.entry(cell_of(v.f())).or_default().push(i);
    }
    // Union-find over close pairs.
    let mut parent: Vec<usize> = (0..verts.len()).collect();
    fn find(p: &mut [usize], i: usize) -> usize {
        let mut r = i;
        while p[r] != r {
            r = p[r];
        }
        let mut i = i;
        while p[i] != r {
            let n = p[i];
            p[i] = r;
            i = n;
        }
        r
    }
    for (i, v) in verts.iter().enumerate() {
        let p = v.f();
        let c = cell_of(p);
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let Some(list) = grid.get(&[c[0] + dx, c[1] + dy, c[2] + dz]) else { continue };
                    for &j in list {
                        if j > i && len(sub(verts[j].f(), p)) <= tolerance {
                            let (ri, rj) = (find(&mut parent, i), find(&mut parent, j));
                            if ri != rj {
                                parent[rj] = ri;
                            }
                        }
                    }
                }
            }
        }
    }
    let mut groups: HashMap<usize, Vec<Vertex>> = HashMap::new();
    for (i, v) in verts.iter().enumerate() {
        let r = find(&mut parent, i);
        groups.entry(r).or_default().push(*v);
    }
    let mut to: HashMap<Vertex, Vertex> = HashMap::new();
    let mut merged = 0;
    for g in groups.values().filter(|g| g.len() > 1) {
        let best = *g.iter().min_by_key(|v| (v.max_decimals(), std::cmp::Reverse(uses[*v]))).unwrap();
        for v in g {
            if *v != best {
                to.insert(*v, best);
                merged += 1;
            }
        }
    }
    let mut edits = vec![];
    let mut removed = 0;
    for (i, l) in doc.lines.iter().enumerate() {
        if !in_scope(scope, i) || !l.kind.vertices().iter().any(|v| to.contains_key(v)) {
            continue;
        }
        let m = |v: &Vertex| to.get(v).copied().unwrap_or(*v);
        let kind = match &l.kind {
            Kind::Line(v) => Kind::Line(v.each_ref().map(m)),
            Kind::Tri(v) => Kind::Tri(v.each_ref().map(m)),
            Kind::Quad(v) => Kind::Quad(v.each_ref().map(m)),
            Kind::Cond(v) => Kind::Cond(v.each_ref().map(m)),
            _ => continue,
        };
        match collapse(kind) {
            Some(k) => edits.push(TextEdit::replace(i, format_kind(&l.colour_raw, &k))),
            None => {
                edits.push(TextEdit::delete(i));
                removed += 1;
            }
        }
    }
    ToolResult {
        summary: format!(
            "Unificator: merged {merged} vertex(es), changed {} line(s), removed {removed} collapsed line(s)",
            edits.len() - removed
        ),
        edits,
    }
}

/// A line after its vertices moved: `None` if it has collapsed, a triangle if
/// a quad lost one corner.
fn collapse(kind: Kind) -> Option<Kind> {
    match kind {
        Kind::Line([a, b]) | Kind::Cond([a, b, _, _]) if a == b => None,
        Kind::Tri([a, b, c]) if a == b || b == c || a == c => None,
        Kind::Quad(v) => {
            let mut u: Vec<Vertex> = vec![];
            for (i, p) in v.iter().enumerate() {
                if *p != v[(i + 1) % 4] {
                    u.push(*p);
                }
            }
            match u.len() {
                4 if v[0] == v[2] || v[1] == v[3] => None,
                4 => Some(Kind::Quad(v)),
                3 => Some(Kind::Tri([u[0], u[1], u[2]])),
                _ => None,
            }
        }
        k => Some(k),
    }
}

// ---------------------------------------------------------------- rectifier

#[derive(Clone, Copy, Debug)]
pub struct RectifierOptions {
    /// Largest fold between the two triangles that still counts as flat.
    pub coplanar_deg: f64,
    /// Smallest corner allowed in the new quad; the largest is 180° minus
    /// this, so no corner is close to a straight line.
    pub min_corner_deg: f64,
}

impl Default for RectifierOptions {
    fn default() -> Self {
        RectifierOptions { coplanar_deg: 0.5, min_corner_deg: 5.0 }
    }
}

/// Join pairs of flat neighbouring triangles of the same colour into quads.
/// The quad keeps the triangles' winding. A conditional line along the
/// shared edge is removed, since it lies inside a flat face; a pair whose
/// shared edge has a type 2 line is left alone.
pub fn rectify(doc: &Document, scope: Scope, opts: RectifierOptions) -> ToolResult {
    let mut hard: HashSet<(QKey, QKey)> = HashSet::new();
    let mut conds: HashMap<(QKey, QKey), Vec<usize>> = HashMap::new();
    for (i, l) in doc.lines.iter().enumerate() {
        match &l.kind {
            Kind::Line([a, b]) => {
                hard.insert(edge_key(a.f(), b.f()));
            }
            Kind::Cond([a, b, _, _]) => conds.entry(edge_key(a.f(), b.f())).or_default().push(i),
            _ => {}
        }
    }
    // Directed edge -> (triangle line, index of the edge's first corner).
    let mut directed: HashMap<(Vertex, Vertex), (usize, usize)> = HashMap::new();
    let tris: Vec<(usize, [Vertex; 3])> = doc
        .lines
        .iter()
        .enumerate()
        .filter_map(|(i, l)| match l.kind {
            Kind::Tri(v) if in_scope(scope, i) => Some((i, v)),
            _ => None,
        })
        .collect();
    for (i, v) in &tris {
        for k in 0..3 {
            directed.insert((v[k], v[(k + 1) % 3]), (*i, k));
        }
    }
    let mut candidates: Vec<(f64, usize, usize, [Vertex; 4])> = vec![];
    for (i, v) in &tris {
        for k in 0..3 {
            let (a, b, c) = (v[k], v[(k + 1) % 3], v[(k + 2) % 3]);
            // Same winding means the neighbour runs the edge the other way.
            let Some(&(j, kj)) = directed.get(&(b, a)) else { continue };
            if j <= *i || doc.lines[j].colour_raw != doc.lines[*i].colour_raw {
                continue;
            }
            if hard.contains(&edge_key(a.f(), b.f())) {
                continue;
            }
            let Kind::Tri(w) = doc.lines[j].kind else { continue };
            let q = w[(kj + 2) % 3];
            let quad = [a, q, b, c];
            let f = quad.map(|x| x.f());
            if quad_shape(f) != QuadShape::Convex || quad_warp_deg(f) > opts.coplanar_deg {
                continue;
            }
            let corners = (0..4).map(|n| corner_angle(&f, n));
            let (min_corner, max_corner) = corners.fold((f64::INFINITY, 0.0_f64), |(lo, hi), c| (lo.min(c), hi.max(c)));
            if min_corner < opts.min_corner_deg || max_corner > 180.0 - opts.min_corner_deg {
                continue;
            }
            candidates.push((min_corner, *i, j, quad));
        }
    }
    // Best-shaped quads first; each triangle is used once.
    candidates.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut used: HashSet<usize> = HashSet::new();
    let mut edits = vec![];
    let mut dropped = 0;
    for (_, i, j, quad) in candidates {
        if used.contains(&i) || used.contains(&j) {
            continue;
        }
        used.insert(i);
        used.insert(j);
        edits.push(TextEdit::replace(i, format_kind(&doc.lines[i].colour_raw, &Kind::Quad(quad))));
        edits.push(TextEdit::delete(j));
        for &c in conds.get(&edge_key(quad[0].f(), quad[2].f())).into_iter().flatten() {
            if used.insert(c) {
                edits.push(TextEdit::delete(c));
                dropped += 1;
            }
        }
    }
    let quads = (edits.len() - dropped) / 2;
    ToolResult {
        edits,
        summary: format!("Rectifier: joined {quads} triangle pair(s) into quads, removed {dropped} inner conditional line(s)"),
    }
}

// ---------------------------------------------------------------- slicing

/// A plane `n·p = d`.
#[derive(Clone, Copy, Debug)]
pub struct Plane {
    pub n: V3,
    pub d: f64,
}

impl Plane {
    pub fn axis(axis: usize, value: f64) -> Plane {
        let mut n = [0.0; 3];
        n[axis] = 1.0;
        Plane { n, d: value }
    }

    pub fn through(n: V3, p: V3) -> Plane {
        let l = len(n).max(1e-300);
        let n = n.map(|v| v / l);
        Plane { n, d: dot(n, p) }
    }

    pub fn dist(&self, p: V3) -> f64 {
        dot(self.n, p) - self.d
    }
}

/// Points closer to a plane than this count as on it.
const ON_PLANE: f64 = 1e-4;

#[derive(Clone, Copy, Debug)]
struct Pt {
    v: Vertex,
    f: V3,
}

impl Pt {
    fn of(v: Vertex) -> Pt {
        Pt { v, f: v.f() }
    }
}

/// Cut a convex polygon by a plane. Returns the parts in front and behind;
/// `None` when the plane does not cross the polygon.
fn split_polygon(poly: &[Pt], plane: &Plane, places: u32) -> Option<(Vec<Pt>, Vec<Pt>)> {
    let d: Vec<f64> = poly.iter().map(|p| plane.dist(p.f)).collect();
    let side = |x: f64| {
        if x > ON_PLANE {
            1
        } else if x < -ON_PLANE {
            -1
        } else {
            0
        }
    };
    if !(d.iter().any(|&x| side(x) > 0) && d.iter().any(|&x| side(x) < 0)) {
        return None;
    }
    let (mut front, mut back) = (vec![], vec![]);
    let n = poly.len();
    for i in 0..n {
        let (p, q) = (poly[i], poly[(i + 1) % n]);
        let (sp, sq) = (side(d[i]), side(d[(i + 1) % n]));
        match sp {
            1 => front.push(p),
            -1 => back.push(p),
            _ => {
                front.push(p);
                back.push(p);
            }
        }
        if sp * sq < 0 {
            let t = d[i] / (d[i] - d[(i + 1) % n]);
            let f = [0, 1, 2].map(|k| p.f[k] + (q.f[k] - p.f[k]) * t);
            let v = new_vertex(f, places);
            let x = Pt { v, f: v.f() };
            front.push(x);
            back.push(x);
        }
    }
    Some((front, back))
}

/// Split a segment by a plane; `None` when it does not cross.
fn split_segment(a: Pt, b: Pt, plane: &Plane, places: u32) -> Option<Pt> {
    let (da, db) = (plane.dist(a.f), plane.dist(b.f));
    if !((da > ON_PLANE && db < -ON_PLANE) || (da < -ON_PLANE && db > ON_PLANE)) {
        return None;
    }
    let t = da / (da - db);
    let v = new_vertex([0, 1, 2].map(|k| a.f[k] + (b.f[k] - a.f[k]) * t), places);
    Some(Pt { v, f: v.f() })
}

/// A convex polygon as triangles and quads (a fan of quads), same winding.
/// Pieces that rounding made degenerate are dropped.
fn polygon_lines(colour: &str, poly: &[Pt]) -> Vec<String> {
    let mut p: Vec<Pt> = vec![];
    for x in poly {
        if p.last().is_none_or(|l: &Pt| l.v != x.v) {
            p.push(*x);
        }
    }
    while p.len() > 1 && p[0].v == p[p.len() - 1].v {
        p.pop();
    }
    let mut out = vec![];
    let mut i = 1;
    while i + 1 < p.len() {
        if i + 2 < p.len() {
            let q = [p[0], p[i], p[i + 1], p[i + 2]];
            let f = q.map(|x| x.f);
            if quad_shape(f) == QuadShape::Convex {
                out.push(format_kind(colour, &Kind::Quad(q.map(|x| x.v))));
                i += 2;
                continue;
            }
        }
        let t = [p[0], p[i], p[i + 1]];
        if len(cross(sub(t[1].f, t[0].f), sub(t[2].f, t[0].f))) > 1e-9 {
            out.push(format_kind(colour, &Kind::Tri(t.map(|x| x.v))));
        }
        i += 1;
    }
    out
}

/// Cut lines by a set of planes. `planes_for(i)` gives the planes that cut
/// line `i`. Faces are split into convex parts, edge and conditional lines
/// into segments. Returns the edits and how many lines were split.
fn cut_lines(doc: &Document, targets: &[usize], planes_for: impl Fn(usize) -> Vec<Plane>, places: u32) -> (Vec<TextEdit>, usize) {
    let mut edits = vec![];
    for &i in targets {
        let l = &doc.lines[i];
        let planes = planes_for(i);
        if planes.is_empty() {
            continue;
        }
        let colour = l.colour_raw.as_str();
        let out: Vec<String> = match &l.kind {
            Kind::Tri(_) | Kind::Quad(_) => {
                let mut pieces: Vec<Vec<Pt>> = vec![l.kind.vertices().iter().map(|v| Pt::of(*v)).collect()];
                let mut cut = false;
                for pl in &planes {
                    let mut next = vec![];
                    for piece in pieces {
                        match split_polygon(&piece, pl, places) {
                            Some((f, b)) => {
                                cut = true;
                                next.push(f);
                                next.push(b);
                            }
                            None => next.push(piece),
                        }
                    }
                    pieces = next;
                }
                if !cut {
                    continue;
                }
                pieces.iter().flat_map(|p| polygon_lines(colour, p)).collect()
            }
            Kind::Line([a, b]) | Kind::Cond([a, b, _, _]) => {
                let mut pts = vec![Pt::of(*a), Pt::of(*b)];
                for pl in &planes {
                    let mut next = vec![pts[0]];
                    for w in pts.windows(2) {
                        if let Some(x) = split_segment(w[0], w[1], pl, places) {
                            next.push(x);
                        }
                        next.push(w[1]);
                    }
                    pts = next;
                }
                if pts.len() == 2 {
                    continue;
                }
                pts.windows(2)
                    .filter(|w| w[0].v != w[1].v)
                    .map(|w| match &l.kind {
                        Kind::Cond([_, _, c, d]) => format_kind(colour, &Kind::Cond([w[0].v, w[1].v, *c, *d])),
                        _ => format_kind(colour, &Kind::Line([w[0].v, w[1].v])),
                    })
                    .collect()
            }
            _ => continue,
        };
        edits.push(TextEdit::replace_many(i, out));
    }
    let n = edits.len();
    (edits, n)
}

/// Split every face, edge and conditional line in scope that crosses the
/// plane, so the plane becomes a clean boundary (for example before deleting
/// one half, or to add detail along a line).
pub fn slice(doc: &Document, scope: Scope, plane: Plane, p: Precision) -> ToolResult {
    let targets: Vec<usize> = (0..doc.lines.len())
        .filter(|&i| in_scope(scope, i) && matches!(doc.lines[i].kind, Kind::Tri(_) | Kind::Quad(_) | Kind::Line(_) | Kind::Cond(_)))
        .collect();
    let (edits, n) = cut_lines(doc, &targets, |_| vec![plane], p.coords);
    ToolResult { edits, summary: format!("Slice: split {n} line(s) along the plane") }
}

// ---------------------------------------------------------------- intersector

#[derive(Clone, Copy, Debug)]
pub struct IntersectOptions {
    /// Also cut the other faces by the selected ones.
    pub both_ways: bool,
    /// Add an edge line along each intersection.
    pub edge_lines: bool,
}

impl Default for IntersectOptions {
    fn default() -> Self {
        IntersectOptions { both_ways: true, edge_lines: true }
    }
}

fn face_points(doc: &Document, i: usize) -> Vec<V3> {
    doc.lines[i].kind.vertices().iter().map(|v| v.f()).collect()
}

fn face_plane(f: &[V3]) -> Option<Plane> {
    let n = cross(sub(f[1], f[0]), sub(f[2], f[0]));
    (len(n) > 1e-9).then(|| Plane::through(n, f[0]))
}

/// The part of a convex face's plane-crossing: the segment where `plane`
/// crosses the face, if it does.
fn crossing(f: &[V3], plane: &Plane) -> Option<[V3; 2]> {
    let d: Vec<f64> = f.iter().map(|p| plane.dist(*p)).collect();
    let mut pts = vec![];
    for i in 0..f.len() {
        let j = (i + 1) % f.len();
        if d[i].abs() <= ON_PLANE {
            pts.push(f[i]);
        } else if (d[i] > ON_PLANE && d[j] < -ON_PLANE) || (d[i] < -ON_PLANE && d[j] > ON_PLANE) {
            let t = d[i] / (d[i] - d[j]);
            pts.push([0, 1, 2].map(|k| f[i][k] + (f[j][k] - f[i][k]) * t));
        }
    }
    if pts.len() < 2 {
        return None;
    }
    // Farthest pair: the crossing of a convex face is one segment.
    let (mut best, mut bd) = ([pts[0], pts[1]], -1.0);
    for a in 0..pts.len() {
        for b in a + 1..pts.len() {
            let dd = len(sub(pts[a], pts[b]));
            if dd > bd {
                (best, bd) = ([pts[a], pts[b]], dd);
            }
        }
    }
    (bd > ON_PLANE).then_some(best)
}

/// Where two convex faces really intersect: the overlap of the two crossing
/// segments, on their common line.
fn face_intersection(a: &[V3], b: &[V3]) -> Option<[V3; 2]> {
    let (pa, pb) = (face_plane(a)?, face_plane(b)?);
    let dir = cross(pa.n, pb.n);
    if len(dir) < 1e-6 {
        return None; // parallel or coplanar
    }
    let sa = crossing(a, &pb)?;
    let sb = crossing(b, &pa)?;
    let t = |p: V3| dot(p, dir);
    let (a0, a1) = (t(sa[0]).min(t(sa[1])), t(sa[0]).max(t(sa[1])));
    let (b0, b1) = (t(sb[0]).min(t(sb[1])), t(sb[0]).max(t(sb[1])));
    let (lo, hi) = (a0.max(b0), a1.min(b1));
    if hi - lo <= ON_PLANE * len(dir) {
        return None;
    }
    // Points on segment `sa` at parameters lo and hi.
    let at = |s: f64| {
        let (t0, t1) = (t(sa[0]), t(sa[1]));
        let u = if (t1 - t0).abs() < 1e-12 { 0.0 } else { (s - t0) / (t1 - t0) };
        [0, 1, 2].map(|k| sa[0][k] + (sa[1][k] - sa[0][k]) * u)
    };
    let seg = [at(lo), at(hi)];
    // Neighbours that only share an edge touch there; they do not cross.
    (!(on_border(a, &seg) && on_border(b, &seg))).then_some(seg)
}

/// Does this segment of a face run along one of the face's sides?
fn on_border(f: &[V3], seg: &[V3; 2]) -> bool {
    (0..f.len()).any(|i| {
        let (p, d) = (f[i], sub(f[(i + 1) % f.len()], f[i]));
        let l = len(d);
        l > 1e-9 && seg.iter().all(|s| len(cross(sub(*s, p), d)) / l <= ON_PLANE)
    })
}

/// A face's box: its lowest and highest corner.
type Box3 = (V3, V3);

fn box_of(f: &[V3]) -> Box3 {
    let of = |k: usize, pick: fn(f64, f64) -> f64| f.iter().map(|p| p[k]).reduce(pick).unwrap_or(0.0);
    ([0, 1, 2].map(|k| of(k, f64::min)), [0, 1, 2].map(|k| of(k, f64::max)))
}

/// Most pairs of faces are nowhere near each other: their boxes say so quickly.
fn apart((lo, hi): &Box3, (lo2, hi2): &Box3) -> bool {
    (0..3).any(|k| lo[k] > hi2[k] + ON_PLANE || lo2[k] > hi[k] + ON_PLANE)
}

/// The triangles and quads of the file with their boxes.
fn boxed_faces(doc: &Document) -> Vec<(usize, Vec<V3>, Box3)> {
    (0..doc.lines.len())
        .filter(|&i| matches!(doc.lines[i].kind, Kind::Tri(_) | Kind::Quad(_)))
        .map(|i| {
            let f = face_points(doc, i);
            let b = box_of(&f);
            (i, f, b)
        })
        .collect()
}

/// Where the selected faces pass through faces around the file (what its
/// subfiles draw, as triangles). A flat face made of several triangles gives
/// one segment, not one for each.
pub(crate) fn crossings_around(doc: &Document, selected: &BTreeSet<usize>, around: &[[V3; 3]]) -> Vec<[V3; 2]> {
    let mut mine = boxed_faces(doc);
    mine.retain(|(i, ..)| selected.contains(i));
    let corners: Vec<V3> = mine.iter().flat_map(|(_, _, (lo, hi))| [*lo, *hi]).collect();
    if corners.is_empty() {
        return vec![];
    }
    let all = box_of(&corners);
    let near: Vec<(&[V3; 3], Box3)> = around.iter().map(|t| (t, box_of(t))).filter(|(_, b)| !apart(b, &all)).collect();
    let mut out = vec![];
    for (_, f, bf) in &mine {
        // The segments by the plane of the triangle they are on: those of one
        // plane all lie on one line, where they join when they touch.
        let mut planes: Vec<(Plane, Vec<[V3; 2]>)> = vec![];
        for (t, bt) in &near {
            if apart(bf, bt) {
                continue;
            }
            let (Some(seg), Some(pl)) = (face_intersection(f, *t), face_plane(*t)) else { continue };
            match planes.iter_mut().find(|(q, _)| len(cross(q.n, pl.n)) < 1e-6 && t.iter().all(|p| q.dist(*p).abs() <= ON_PLANE)) {
                Some((_, segs)) => segs.push(seg),
                None => planes.push((pl, vec![seg])),
            }
        }
        for (_, mut segs) in planes {
            let d = sub(segs[0][1], segs[0][0]);
            let d = d.map(|x| x / len(d));
            let at = |p: &V3| dot(*p, d);
            for s in &mut segs {
                if at(&s[0]) > at(&s[1]) {
                    s.swap(0, 1);
                }
            }
            segs.sort_by(|a, b| at(&a[0]).total_cmp(&at(&b[0])));
            let mut joined: Vec<[V3; 2]> = vec![];
            for s in segs {
                match joined.last_mut() {
                    Some(l) if at(&s[0]) <= at(&l[1]) + ON_PLANE => {
                        if at(&s[1]) > at(&l[1]) {
                            l[1] = s[1];
                        }
                    }
                    _ => joined.push(s),
                }
            }
            out.extend(joined);
        }
    }
    out
}

/// Where the selected faces pass through other faces, selected or not: the
/// two lines and the segment, each pair once with a selected face first.
pub(crate) fn face_crossings(doc: &Document, selected: &BTreeSet<usize>) -> Vec<(usize, usize, [V3; 2])> {
    let faces = boxed_faces(doc);
    let mut out = vec![];
    for (a, pa, ba) in faces.iter().filter(|(i, ..)| selected.contains(i)) {
        for (b, pb, bb) in &faces {
            // Of two selected faces, the pair is taken at the first one.
            if apart(ba, bb) || b <= a && selected.contains(b) {
                continue;
            }
            if let Some(seg) = face_intersection(pa, pb) {
                out.push((*a, *b, seg));
            }
        }
    }
    out
}

/// Split the selected faces where they pass through each other or other faces
/// (and, with `both_ways`, those too), so each side can be kept or deleted. Each
/// face is cut along the full plane of every face it crosses.
pub fn intersect(doc: &Document, selected: &BTreeSet<usize>, opts: IntersectOptions, p: Precision) -> ToolResult {
    let mut cuts: HashMap<usize, Vec<Plane>> = HashMap::new();
    let mut segments: Vec<[V3; 2]> = vec![];
    for (a, b, seg) in face_crossings(doc, selected) {
        segments.push(seg);
        if let Some(pl) = face_plane(&face_points(doc, b)) {
            cuts.entry(a).or_default().push(pl);
        }
        if (opts.both_ways || selected.contains(&b))
            && let Some(pl) = face_plane(&face_points(doc, a))
        {
            cuts.entry(b).or_default().push(pl);
        }
    }
    let mut targets: Vec<usize> = cuts.keys().copied().collect();
    targets.sort();
    let (mut edits, n) = cut_lines(doc, &targets, |i| cuts.get(&i).cloned().unwrap_or_default(), p.coords);
    let mut added = 0;
    if opts.edge_lines && !segments.is_empty() {
        let mut seen = HashSet::new();
        let lines: Vec<String> = segments
            .iter()
            .filter(|s| seen.insert(edge_key(s[0], s[1])))
            .map(|s| format_kind("24", &Kind::Line([new_vertex(s[0], p.coords), new_vertex(s[1], p.coords)])))
            .collect();
        added = lines.len();
        edits.push(TextEdit { line: insert_point(doc, Some(selected)), remove: 0, insert: lines });
    }
    ToolResult { edits, summary: format!("Intersector: {} crossing(s), split {n} face(s), added {added} edge line(s)", segments.len()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str, r: &ToolResult) -> String {
        let mut d = Document::parse(text);
        d.apply(&r.edits);
        d.to_text()
    }

    const CUBE_TOP: &str = "0 BFC CERTIFY CCW\n\
        4 16 -10 0 -10 10 0 -10 10 0 10 -10 0 10\n\
        4 16 -10 0 10 10 0 10 10 10 10 -10 10 10\n";

    #[test]
    fn edger_hard_and_boundary() {
        let doc = Document::parse(CUBE_TOP);
        let r = edger(&doc, None, Surroundings::default(), EdgerOptions::default(), Precision::default());
        let out = run(CUBE_TOP, &r);
        // Shared edge folds 90°: a hard edge. 6 open edges become boundary lines.
        assert!(out.contains("2 24 10 0 10 -10 0 10") || out.contains("2 24 -10 0 10 10 0 10"), "{out}");
        assert_eq!(out.lines().filter(|l| l.starts_with("2 ")).count(), 7, "{out}");
        // Running it again adds nothing.
        let doc2 = Document::parse(&out);
        assert!(edger(&doc2, None, Surroundings::default(), EdgerOptions::default(), Precision::default()).edits.is_empty());
    }

    #[test]
    fn edger_conditional_on_soft_fold() {
        let t = "3 16 0 0 0 10 0 0 0 0 10\n3 16 10 0 0 0 1 -10 0 0 0\n";
        let doc = Document::parse(t);
        let r = edger(&doc, None, Surroundings::default(), EdgerOptions { boundary: false, ..Default::default() }, Precision::default());
        let out = run(t, &r);
        assert!(out.lines().any(|l| l.starts_with("5 24 ")), "{out}");
        // A face outside the scope is a neighbour, not a target: only its
        // shared edge with the face in scope gets a line.
        let r = edger(&doc, Some(&[0].into()), Surroundings::default(), EdgerOptions::default(), Precision::default());
        let out = run(t, &r);
        assert!(out.lines().any(|l| l.starts_with("5 24 ")), "{out}");
        assert_eq!(out.lines().filter(|l| l.starts_with("2 ")).count(), 2, "{out}");
    }

    #[test]
    fn unify_snaps_to_clean_value() {
        let t = "3 16 0 0 0 10 0 0 0 0 10\n3 16 10.0003 0 0 0 0 0.0002 10 10 10\n";
        let doc = Document::parse(t);
        let out = run(t, &unify(&doc, None, 0.01));
        assert_eq!(out, "3 16 0 0 0 10 0 0 0 0 10\n3 16 10 0 0 0 0 0 10 10 10\n");
        // A triangle squeezed to a line is removed.
        let t = "3 16 0 0 0 0.001 0 0 0 0 10\n";
        assert_eq!(run(t, &unify(&Document::parse(t), None, 0.01)), "");
    }

    #[test]
    fn rectify_joins_square() {
        let t = "3 16 0 0 0 10 0 0 10 0 10\n3 16 10 0 10 0 0 10 0 0 0\n5 24 0 0 0 10 0 10 10 0 0 0 0 10\n";
        let out = run(t, &rectify(&Document::parse(t), None, RectifierOptions::default()));
        assert_eq!(out.lines().count(), 1, "{out}");
        let doc = Document::parse(&out);
        let Kind::Quad(v) = doc.lines[0].kind else { panic!("{out}") };
        // Winding kept: normal points the same way as the first triangle's.
        let f = v.map(|x| x.f());
        let n = cross(sub(f[1], f[0]), sub(f[2], f[0]));
        assert!(n[1] < 0.0, "{out}");
        assert_eq!(quad_shape(f), QuadShape::Convex);
    }

    #[test]
    fn rectify_skips_straight_corner() {
        // Joined, these would make a quad with a 180° corner at (10,0,0).
        let t = "3 16 0 0 0 10 0 0 10 0 10\n3 16 10 0 0 0 0 0 20 0 0\n";
        assert!(rectify(&Document::parse(t), None, RectifierOptions::default()).edits.is_empty());
    }

    #[test]
    fn slice_quad_keeps_winding() {
        let t = "4 16 0 0 0 0 0 10 10 0 10 10 0 0\n2 24 0 0 0 10 0 0\n";
        let out = run(t, &slice(&Document::parse(t), None, Plane::axis(0, 4.0), Precision::default()));
        assert_eq!(out, "4 16 4 0 10 10 0 10 10 0 0 4 0 0\n4 16 0 0 0 0 0 10 4 0 10 4 0 0\n2 24 0 0 0 4 0 0\n2 24 4 0 0 10 0 0\n");
    }

    #[test]
    fn slice_triangle_into_tri_and_quad() {
        let t = "3 16 0 0 0 0 0 10 10 0 0\n";
        let out = run(t, &slice(&Document::parse(t), None, Plane::axis(0, 5.0), Precision::default()));
        assert_eq!(out.lines().count(), 2, "{out}");
        assert!(out.lines().any(|l| l.starts_with("3 ")) && out.lines().any(|l| l.starts_with("4 ")), "{out}");
    }

    #[test]
    fn intersect_crossing_quads() {
        // A horizontal plate and a vertical one passing through it.
        let t = "4 16 -10 0 -10 -10 0 10 10 0 10 10 0 -10\n4 16 0 -5 -10 0 5 -10 0 5 10 0 -5 10\n";
        let doc = Document::parse(t);
        let r = intersect(&doc, &[1].into(), IntersectOptions::default(), Precision::default());
        let out = run(t, &r);
        assert!(r.summary.contains("1 crossing"), "{}", r.summary);
        assert_eq!(out.lines().filter(|l| l.starts_with("4 ")).count(), 4, "{out}");
        assert!(out.contains("2 24 0 0 -10 0 0 10") || out.contains("2 24 0 0 10 0 0 -10"), "{out}");
        // Both selected: they cut each other just the same.
        let opts = IntersectOptions { both_ways: false, ..Default::default() };
        let both = run(t, &intersect(&doc, &[0, 1].into(), opts, Precision::default()));
        let faces = |s: &str| s.lines().filter(|l| l.starts_with("4 ")).map(String::from).collect::<Vec<_>>();
        assert_eq!(faces(&both), faces(&out));
        assert_eq!(both.lines().filter(|l| l.starts_with("2 ")).count(), 1, "{both}");
    }

    #[test]
    fn faces_that_share_an_edge_do_not_cross() {
        let doc = Document::parse(CUBE_TOP);
        assert!(face_crossings(&doc, &[0].into()).is_empty());
        assert!(face_crossings(&doc, &[0, 1].into()).is_empty());
        // A wall standing in the middle of a floor still meets it in a line.
        let t = "4 16 -10 0 -10 -10 0 10 10 0 10 10 0 -10\n4 16 0 -5 -10 0 0 -10 0 0 10 0 -5 10\n";
        assert_eq!(face_crossings(&Document::parse(t), &[0, 1].into()).len(), 1);
    }
}
