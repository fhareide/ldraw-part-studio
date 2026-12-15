//! How the geometry of a file joins up, for selecting the way Blender does:
//! edge loops and rings, the shortest path, growing and shrinking, and
//! "select similar".
//!
//! Faces are the file's own triangles and quads. Edges are their sides plus
//! the edge lines and the drawn part of conditional lines, joined where they
//! share both vertices. Vertices are joined only where they are exactly the
//! same, as everywhere else in the editor.

use crate::geometry::{V3, cross, dot, len, sub};
use crate::model::{Document, Kind, Vertex};
use std::collections::{BTreeSet, BinaryHeap, HashMap, HashSet};

#[derive(Clone, Debug, Default)]
pub struct Edge {
    pub a: usize,
    pub b: usize,
    /// Faces it is a side of.
    pub faces: Vec<usize>,
    /// Document lines of type 2 and 5 drawn along it.
    pub lines: Vec<usize>,
}

#[derive(Clone, Debug)]
pub struct Face {
    /// The document line.
    pub line: usize,
    /// Its corners, in order.
    pub verts: Vec<usize>,
    /// Its sides, in order: side k runs from corner k to k+1.
    pub edges: Vec<usize>,
}

#[derive(Clone, Debug, Default)]
pub struct Topo {
    pub verts: Vec<Vertex>,
    pub pos: Vec<V3>,
    pub edges: Vec<Edge>,
    pub faces: Vec<Face>,
    index: HashMap<Vertex, usize>,
    edge_index: HashMap<(usize, usize), usize>,
    /// Per vertex: its edges and its faces.
    pub vert_edges: Vec<Vec<usize>>,
    pub vert_faces: Vec<Vec<usize>>,
    /// Document line to face.
    pub face_of_line: HashMap<usize, usize>,
}

/// Turns sharper than this end a loop where it carries on by the straightest
/// edge (over triangles).
const MAX_TURN_DEG: f64 = 50.0;

impl Topo {
    pub fn new(doc: &Document) -> Topo {
        let mut t = Topo::default();
        for (i, l) in doc.lines.iter().enumerate() {
            match &l.kind {
                Kind::Tri(v) => t.add_face(i, v),
                Kind::Quad(v) => t.add_face(i, v),
                Kind::Line([a, b]) | Kind::Cond([a, b, _, _]) => {
                    let (a, b) = (t.vert(*a), t.vert(*b));
                    if a != b {
                        let e = t.edge_id(a, b);
                        t.edges[e].lines.push(i);
                    }
                }
                _ => {}
            }
        }
        t
    }

    fn vert(&mut self, v: Vertex) -> usize {
        if let Some(&k) = self.index.get(&v) {
            return k;
        }
        let k = self.verts.len();
        self.verts.push(v);
        self.pos.push(v.f());
        self.vert_edges.push(vec![]);
        self.vert_faces.push(vec![]);
        self.index.insert(v, k);
        k
    }

    fn edge_id(&mut self, a: usize, b: usize) -> usize {
        let key = (a.min(b), a.max(b));
        if let Some(&e) = self.edge_index.get(&key) {
            return e;
        }
        let e = self.edges.len();
        self.edges.push(Edge { a: key.0, b: key.1, ..Default::default() });
        self.edge_index.insert(key, e);
        self.vert_edges[key.0].push(e);
        self.vert_edges[key.1].push(e);
        e
    }

    fn add_face(&mut self, line: usize, v: &[Vertex]) {
        let verts: Vec<usize> = v.iter().map(|x| self.vert(*x)).collect();
        let f = self.faces.len();
        let mut edges = vec![];
        for k in 0..verts.len() {
            let (a, b) = (verts[k], verts[(k + 1) % verts.len()]);
            if a == b {
                continue;
            }
            let e = self.edge_id(a, b);
            if !self.edges[e].faces.contains(&f) {
                self.edges[e].faces.push(f);
            }
            edges.push(e);
        }
        for &x in &verts {
            if !self.vert_faces[x].contains(&f) {
                self.vert_faces[x].push(f);
            }
        }
        self.face_of_line.insert(line, f);
        self.faces.push(Face { line, verts, edges });
    }

    pub fn vertex(&self, v: &Vertex) -> Option<usize> {
        self.index.get(v).copied()
    }

    pub fn edge(&self, a: &Vertex, b: &Vertex) -> Option<usize> {
        let (a, b) = (self.vertex(a)?, self.vertex(b)?);
        self.edge_index.get(&(a.min(b), a.max(b))).copied()
    }

    fn other(&self, e: usize, v: usize) -> usize {
        let x = &self.edges[e];
        if x.a == v { x.b } else { x.a }
    }

    fn dir(&self, from: usize, to: usize) -> V3 {
        let d = sub(self.pos[to], self.pos[from]);
        let l = len(d);
        if l > 0.0 { [d[0] / l, d[1] / l, d[2] / l] } else { d }
    }

    fn share_face(&self, e: usize, g: usize) -> bool {
        self.edges[e].faces.iter().any(|f| self.edges[g].faces.contains(f))
    }

    pub fn edge_len(&self, e: usize) -> f64 {
        len(sub(self.pos[self.edges[e].b], self.pos[self.edges[e].a]))
    }

    /// Unit normal (zero for a degenerate face).
    pub fn normal(&self, f: usize) -> V3 {
        let v = &self.faces[f].verts;
        let p = |k: usize| self.pos[v[k % v.len()]];
        // Newell's method, fine for warped quads too.
        let mut n = [0.0; 3];
        for k in 0..v.len() {
            let (a, b) = (p(k), p(k + 1));
            n[0] += (a[1] - b[1]) * (a[2] + b[2]);
            n[1] += (a[2] - b[2]) * (a[0] + b[0]);
            n[2] += (a[0] - b[0]) * (a[1] + b[1]);
        }
        let l = len(n);
        if l > 0.0 { [n[0] / l, n[1] / l, n[2] / l] } else { n }
    }

    pub fn area(&self, f: usize) -> f64 {
        let v = &self.faces[f].verts;
        let p0 = self.pos[v[0]];
        let mut a = 0.0;
        for k in 1..v.len().saturating_sub(1) {
            a += len(cross(sub(self.pos[v[k]], p0), sub(self.pos[v[k + 1]], p0))) / 2.0;
        }
        a
    }

    pub fn perimeter(&self, f: usize) -> f64 {
        self.faces[f].edges.iter().map(|&e| self.edge_len(e)).sum()
    }

    pub fn centre(&self, f: usize) -> V3 {
        let v = &self.faces[f].verts;
        let mut c = [0.0; 3];
        for &x in v {
            for (ck, pk) in c.iter_mut().zip(self.pos[x]) {
                *ck += pk / v.len() as f64;
            }
        }
        c
    }

    // ------------------------------------------------------------ loops

    /// The next edge of a loop that came along `e` into vertex `v`.
    fn loop_step(&self, e: usize, v: usize) -> Option<usize> {
        let here: Vec<usize> = self.vert_edges[v].iter().copied().filter(|&g| g != e).collect();
        let faces = &self.edges[e].faces;
        // Along a border (an edge of one face): the next border edge.
        if faces.len() == 1 {
            let border: Vec<usize> = here.iter().copied().filter(|&g| self.edges[g].faces.len() == 1).collect();
            return (border.len() == 1).then(|| border[0]);
        }
        // A chain of lines with no faces: the next such edge.
        if faces.is_empty() {
            let bare: Vec<usize> = here.iter().copied().filter(|&g| self.edges[g].faces.is_empty()).collect();
            if bare.len() == 1 {
                return Some(bare[0]);
            }
            return self.straightest(e, v, &bare);
        }
        // Blender: through a corner of four quads, the edge that shares no
        // face with this one.
        let face_edges: Vec<usize> = here.iter().copied().filter(|&g| !self.edges[g].faces.is_empty()).collect();
        let quads = self.vert_faces[v].iter().all(|&f| self.faces[f].verts.len() == 4);
        if quads && self.vert_faces[v].len() == 4 && face_edges.len() == 3 {
            let across: Vec<usize> = face_edges.iter().copied().filter(|&g| !self.share_face(e, g)).collect();
            return (across.len() == 1).then(|| across[0]);
        }
        // Otherwise (triangles, odd corners): the straightest edge that does
        // not share a face with this one.
        let cands: Vec<usize> = face_edges.into_iter().filter(|&g| !self.share_face(e, g)).collect();
        self.straightest(e, v, &cands)
    }

    fn straightest(&self, e: usize, v: usize, cands: &[usize]) -> Option<usize> {
        let din = self.dir(self.other(e, v), v);
        let limit = MAX_TURN_DEG.to_radians().cos();
        cands
            .iter()
            .map(|&g| (dot(din, self.dir(v, self.other(g, v))), g))
            .filter(|(c, _)| *c >= limit)
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, g)| g)
    }

    /// The edge loop through edge `e`, `e` included.
    pub fn edge_loop(&self, e: usize) -> Vec<usize> {
        let mut out = vec![e];
        let mut seen: HashSet<usize> = [e].into();
        for start in [self.edges[e].b, self.edges[e].a] {
            let (mut cur, mut v) = (e, start);
            while let Some(g) = self.loop_step(cur, v) {
                if !seen.insert(g) {
                    return out; // closed: back where it started
                }
                out.push(g);
                v = self.other(g, v);
                cur = g;
            }
        }
        out
    }

    /// The side across from side `k` of a quad, or `None` for a triangle.
    fn opposite(&self, f: usize, e: usize) -> Option<usize> {
        let face = &self.faces[f];
        if face.edges.len() != 4 {
            return None;
        }
        let k = face.edges.iter().position(|&x| x == e)?;
        Some(face.edges[(k + 2) % 4])
    }

    /// The edge ring through edge `e`: across quads, side to opposite side.
    pub fn edge_ring(&self, e: usize) -> Vec<usize> {
        let mut out = vec![e];
        let mut seen: HashSet<usize> = [e].into();
        let faces = self.edges[e].faces.clone();
        for f0 in faces.into_iter().take(2) {
            let (mut cur, mut f) = (e, f0);
            while let Some(g) = self.opposite(f, cur) {
                if !seen.insert(g) {
                    break;
                }
                out.push(g);
                let next = self.edges[g].faces.iter().copied().find(|&x| x != f);
                match next {
                    Some(n) if self.edges[g].faces.len() == 2 => {
                        cur = g;
                        f = n;
                    }
                    _ => break,
                }
            }
        }
        out
    }

    /// The edges around a set of faces: sides of exactly one of them.
    pub fn boundary(&self, faces: &HashSet<usize>) -> Vec<usize> {
        let mut count: HashMap<usize, usize> = HashMap::new();
        for &f in faces {
            for &e in &self.faces[f].edges {
                *count.entry(e).or_default() += 1;
            }
        }
        let mut out: Vec<usize> = count.into_iter().filter(|(_, n)| *n == 1).map(|(e, _)| e).collect();
        out.sort();
        out
    }

    // ------------------------------------------------------------ paths

    /// The shortest way along edges from vertex `a` to `b`, both included.
    pub fn vertex_path(&self, a: usize, b: usize) -> Option<Vec<usize>> {
        let n = self.verts.len();
        dijkstra(n, a, b, |v| {
            self.vert_edges[v].iter().map(|&e| (self.other(e, v), self.edge_len(e))).collect::<Vec<_>>()
        })
    }

    /// Faces that share a side with face `f`.
    pub fn face_neighbours(&self, f: usize) -> Vec<usize> {
        let mut out: Vec<usize> =
            self.faces[f].edges.iter().flat_map(|&e| self.edges[e].faces.iter().copied()).filter(|&g| g != f).collect();
        out.sort();
        out.dedup();
        out
    }

    /// The shortest way across faces (sharing a side) from face `a` to `b`.
    pub fn face_path(&self, a: usize, b: usize) -> Option<Vec<usize>> {
        dijkstra(self.faces.len(), a, b, |f| {
            let c = self.centre(f);
            self.face_neighbours(f).into_iter().map(|g| (g, len(sub(self.centre(g), c)))).collect::<Vec<_>>()
        })
    }

    // ------------------------------------------------------------ by trait

    /// Edges between two faces at more than `deg` degrees.
    pub fn sharp_edges(&self, deg: f64) -> Vec<usize> {
        (0..self.edges.len())
            .filter(|&e| {
                let f = &self.edges[e].faces;
                f.len() == 2 && crate::geometry::angle_deg(self.normal(f[0]), self.normal(f[1])) > deg
            })
            .collect()
    }

    /// Edges that do not join exactly two faces: open borders and edges
    /// shared by three faces or more.
    pub fn non_manifold(&self) -> Vec<usize> {
        (0..self.edges.len()).filter(|&e| matches!(self.edges[e].faces.len(), 1 | 3..)).collect()
    }

    /// Document lines that join nothing: faces that share no side with
    /// another face, and edge or conditional lines that run along no face.
    pub fn loose_lines(&self) -> BTreeSet<usize> {
        let mut out = BTreeSet::new();
        for (f, face) in self.faces.iter().enumerate() {
            if self.face_neighbours(f).is_empty() {
                out.insert(face.line);
            }
        }
        for e in &self.edges {
            if e.faces.is_empty() {
                out.extend(e.lines.iter().copied());
            }
        }
        out
    }

    // ------------------------------------------------------------ grow

    /// Vertices joined by an edge to any of `verts`, and those.
    pub fn grow_verts(&self, verts: &HashSet<usize>) -> HashSet<usize> {
        let mut out = verts.clone();
        for &v in verts {
            // Through faces, as Blender does: a quad's far corner too.
            for &f in &self.vert_faces[v] {
                out.extend(self.faces[f].verts.iter().copied());
            }
            for &e in &self.vert_edges[v] {
                out.insert(self.other(e, v));
            }
        }
        out
    }

    /// `verts` without those next to a vertex that is not in it.
    pub fn shrink_verts(&self, verts: &HashSet<usize>) -> HashSet<usize> {
        verts
            .iter()
            .copied()
            .filter(|&v| {
                self.vert_edges[v].iter().all(|&e| verts.contains(&self.other(e, v)))
                    && self.vert_faces[v].iter().all(|&f| self.faces[f].verts.iter().all(|x| verts.contains(x)))
            })
            .collect()
    }

    /// Every other element, counted out from the first along the joins:
    /// keeps those an even number of steps away.
    pub fn checker(start: usize, set: &HashSet<usize>, neighbours: impl Fn(usize) -> Vec<usize>) -> HashSet<usize> {
        let mut depth: HashMap<usize, usize> = HashMap::new();
        let mut keep = HashSet::new();
        // Popped from the end: the start first.
        let mut pending: Vec<usize> = set.iter().copied().chain(std::iter::once(start)).collect();
        while let Some(s) = pending.pop() {
            if depth.contains_key(&s) || !set.contains(&s) {
                continue;
            }
            // Breadth first from each part not reached yet.
            let mut queue = std::collections::VecDeque::from([s]);
            depth.insert(s, 0);
            while let Some(x) = queue.pop_front() {
                let d = depth[&x];
                if d.is_multiple_of(2) {
                    keep.insert(x);
                }
                for y in neighbours(x) {
                    if set.contains(&y) && !depth.contains_key(&y) {
                        depth.insert(y, d + 1);
                        queue.push_back(y);
                    }
                }
            }
        }
        keep
    }

    pub fn vert_neighbours(&self, v: usize) -> Vec<usize> {
        self.vert_edges[v].iter().map(|&e| self.other(e, v)).collect()
    }
}

/// Dijkstra over small graphs given by a neighbour function.
fn dijkstra<I: IntoIterator<Item = (usize, f64)>>(n: usize, a: usize, b: usize, next: impl Fn(usize) -> I) -> Option<Vec<usize>> {
    #[derive(PartialEq)]
    struct S(f64, usize);
    impl Eq for S {}
    impl Ord for S {
        fn cmp(&self, o: &Self) -> std::cmp::Ordering {
            o.0.total_cmp(&self.0).then(o.1.cmp(&self.1))
        }
    }
    impl PartialOrd for S {
        fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
            Some(self.cmp(o))
        }
    }
    let mut dist = vec![f64::INFINITY; n];
    let mut prev = vec![usize::MAX; n];
    let mut heap = BinaryHeap::from([S(0.0, a)]);
    dist[a] = 0.0;
    while let Some(S(d, x)) = heap.pop() {
        if x == b {
            let mut path = vec![b];
            while *path.last().unwrap() != a {
                path.push(prev[*path.last().unwrap()]);
            }
            path.reverse();
            return Some(path);
        }
        if d > dist[x] {
            continue;
        }
        for (y, w) in next(x) {
            let nd = d + w;
            if nd < dist[y] {
                dist[y] = nd;
                prev[y] = x;
                heap.push(S(nd, y));
            }
        }
    }
    None
}

// ------------------------------------------------------------ similar

/// What "select similar" compares.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Similar {
    /// Faces on the same plane as a selected face.
    Coplanar,
    /// Faces facing the same way.
    Normal,
    Area,
    Perimeter,
    /// Edges as long as a selected edge.
    Length,
    /// Edges running the same way (either direction).
    Direction,
}

impl Similar {
    pub const FACES: [Similar; 4] = [Similar::Coplanar, Similar::Normal, Similar::Area, Similar::Perimeter];
    pub const EDGES: [Similar; 2] = [Similar::Length, Similar::Direction];

    pub fn label(self) -> &'static str {
        match self {
            Similar::Coplanar => "Coplanar",
            Similar::Normal => "Normal",
            Similar::Area => "Area",
            Similar::Perimeter => "Perimeter",
            Similar::Length => "Length",
            Similar::Direction => "Direction",
        }
    }

    pub fn on_faces(self) -> bool {
        Similar::FACES.contains(&self)
    }

    /// The threshold's meaning, for its field: degrees or a fraction.
    pub fn angular(self) -> bool {
        matches!(self, Similar::Coplanar | Similar::Normal | Similar::Direction)
    }

    pub fn default_threshold(self) -> f64 {
        if self.angular() { 1.0 } else { 0.01 }
    }
}

impl Topo {
    /// Faces like any of `base`. `threshold` is degrees for angles (and, for
    /// coplanar, LDU off the plane too) or a fraction for sizes.
    pub fn similar_faces(&self, base: &HashSet<usize>, what: Similar, threshold: f64) -> HashSet<usize> {
        let cos = threshold.to_radians().cos();
        let close = |a: f64, b: f64| (a - b).abs() <= threshold * a.abs().max(b.abs()).max(1e-9);
        (0..self.faces.len())
            .filter(|&f| {
                base.iter().any(|&g| match what {
                    Similar::Coplanar => {
                        let (n, m) = (self.normal(g), self.normal(f));
                        let off = dot(n, sub(self.centre(f), self.centre(g))).abs();
                        dot(n, m).abs() >= cos && off <= threshold.max(1e-3)
                    }
                    Similar::Normal => dot(self.normal(g), self.normal(f)) >= cos,
                    Similar::Area => close(self.area(g), self.area(f)),
                    Similar::Perimeter => close(self.perimeter(g), self.perimeter(f)),
                    _ => false,
                })
            })
            .collect()
    }

    /// Edges like any of `base`.
    pub fn similar_edges(&self, base: &HashSet<usize>, what: Similar, threshold: f64) -> HashSet<usize> {
        let cos = threshold.to_radians().cos();
        let d = |e: usize| self.dir(self.edges[e].a, self.edges[e].b);
        (0..self.edges.len())
            .filter(|&e| {
                base.iter().any(|&g| match what {
                    Similar::Length => {
                        let (a, b) = (self.edge_len(g), self.edge_len(e));
                        (a - b).abs() <= threshold * a.max(b).max(1e-9)
                    }
                    Similar::Direction => dot(d(g), d(e)).abs() >= cos,
                    _ => false,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(text: &str) -> Document {
        Document::parse(text)
    }

    /// A 4 x 2 grid of quads in the XZ plane, 10 LDU apart.
    fn grid() -> Topo {
        let mut s = String::new();
        for x in 0..4 {
            for z in 0..2 {
                let (x0, x1, z0, z1) = (x * 10, x * 10 + 10, z * 10, z * 10 + 10);
                s += &format!("4 16 {x0} 0 {z0} {x1} 0 {z0} {x1} 0 {z1} {x0} 0 {z1}\n");
            }
        }
        Topo::new(&doc(&s))
    }

    fn v(t: &Topo, x: i32, y: i32, z: i32) -> usize {
        t.vertex(&Document::parse(&format!("2 24 {x} {y} {z} 0 0 0")).lines[0].kind.vertices()[0]).unwrap()
    }

    fn ends(t: &Topo, es: &[usize]) -> BTreeSet<[i64; 3]> {
        es.iter()
            .flat_map(|&e| [t.edges[e].a, t.edges[e].b])
            .map(|k| t.pos[k].map(|c| c.round() as i64))
            .collect()
    }

    #[test]
    fn a_loop_runs_straight_across_quads_and_stops_at_the_border() {
        let t = grid();
        let e = t.edge_index[&{
            let (a, b) = (v(&t, 10, 0, 10), v(&t, 20, 0, 10));
            (a.min(b), a.max(b))
        }];
        let l = t.edge_loop(e);
        // The middle line z = 10, from x = 0 to 40.
        assert_eq!(l.len(), 4);
        assert!(ends(&t, &l).iter().all(|p| p[2] == 10));
    }

    #[test]
    fn a_border_edge_follows_the_border_round() {
        let t = grid();
        let e = t.edge_index[&{
            let (a, b) = (v(&t, 10, 0, 0), v(&t, 20, 0, 0));
            (a.min(b), a.max(b))
        }];
        assert_eq!(t.edge_loop(e).len(), 12, "the whole outline");
    }

    #[test]
    fn a_ring_crosses_the_quads() {
        let t = grid();
        let e = t.edge_index[&{
            let (a, b) = (v(&t, 10, 0, 0), v(&t, 10, 0, 10));
            (a.min(b), a.max(b))
        }];
        let r = t.edge_ring(e);
        // The edges along x = 0..40 at z 0..10: five of them.
        assert_eq!(r.len(), 5);
        assert!(ends(&t, &r).iter().all(|p| p[2] == 0 || p[2] == 10));
    }

    #[test]
    fn over_triangles_the_loop_goes_straightest_round_a_disc() {
        // A 16-sided disc as a triangle fan: the rim is one loop.
        let mut s = String::new();
        let p = |k: i32| {
            let a = k as f64 * std::f64::consts::TAU / 16.0;
            ((a.cos() * 100.0).round() / 10.0, (a.sin() * 100.0).round() / 10.0)
        };
        for k in 0..16 {
            let ((x0, z0), (x1, z1)) = (p(k), p(k + 1));
            s += &format!("3 16 0 0 0 {x0} 0 {z0} {x1} 0 {z1}\n");
        }
        let t = Topo::new(&doc(&s));
        let rim = (0..t.edges.len()).find(|&e| t.edges[e].faces.len() == 1).unwrap();
        assert_eq!(t.edge_loop(rim).len(), 16);
        // A spoke: straight on through the centre to the other side.
        let spoke = (0..t.edges.len()).find(|&e| t.edges[e].faces.len() == 2).unwrap();
        assert_eq!(t.edge_loop(spoke).len(), 2);
    }

    #[test]
    fn shortest_path_and_coplanar() {
        let mut s = String::from("4 16 0 0 0 10 0 0 10 0 10 0 0 10\n");
        s += "4 16 10 0 0 20 0 0 20 0 10 10 0 10\n";
        // Bent up, then a separate face on the first one's plane.
        s += "4 16 20 0 0 20 -10 0 20 -10 10 20 0 10\n";
        s += "3 16 50 0 50 60 0 50 60 0 60\n";
        let t = Topo::new(&doc(&s));
        let p = t.vertex_path(v(&t, 0, 0, 0), v(&t, 20, -10, 10)).unwrap();
        assert_eq!(p.len(), 5, "along the sides: no diagonals");
        let flat = t.similar_faces(&[0].into(), Similar::Coplanar, 1.0);
        assert_eq!(flat, [0, 1, 3].into());
        assert_eq!(t.sharp_edges(30.0).len(), 1);
        assert_eq!(t.loose_lines(), [3].into());
        assert_eq!(t.face_path(0, 2), Some(vec![0, 1, 2]));
    }

    #[test]
    fn grow_shrink_and_checker() {
        let t = grid();
        let one: HashSet<usize> = [v(&t, 10, 0, 10)].into();
        let g = t.grow_verts(&one);
        assert_eq!(g.len(), 9, "the 3 x 3 corners round it");
        // The far side of the block is the grid's border: nothing outside
        // touches it, so it stays (as in Blender).
        let s = t.shrink_verts(&g);
        assert_eq!(s.len(), 6);
        assert!(s.contains(&v(&t, 10, 0, 10)) && !s.contains(&v(&t, 20, 0, 10)));
        let all: HashSet<usize> = (0..t.verts.len()).collect();
        let c = Topo::checker(v(&t, 0, 0, 0), &all, |x| t.vert_neighbours(x));
        assert_eq!(c.len(), 8, "every other of 15");
    }
}
