//! Extrude and bevel on a file's own faces, in the manner of Blender.
//!
//! They only make faces: no edge or conditional lines are added. Lines that
//! are already there follow the geometry they sit on: a line along an edge
//! that a bevel shortens is shortened with it, and one along an edge that a
//! bevel cuts away goes with it. Every result is a list of text edits on the
//! document, so the caller makes it one undo step.

use crate::decimal::Dec;
use crate::geometry::{V3, quad_shape, quad_warp_deg, QuadShape};
use crate::model::{Document, Kind, TextEdit, Vertex, format_kind};
use std::collections::{BTreeSet, HashMap, HashSet};

pub type Edge = (Vertex, Vertex);

fn key(a: Vertex, b: Vertex) -> Edge {
    if a.f() <= b.f() { (a, b) } else { (b, a) }
}

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn mul(a: V3, k: f64) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}
fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn len(a: V3) -> f64 {
    dot(a, a).sqrt()
}
fn unit(a: V3) -> V3 {
    let l = len(a);
    if l > 0.0 { mul(a, 1.0 / l) } else { a }
}

/// Newell's normal of a polygon (not unit).
fn newell(p: &[V3]) -> V3 {
    let mut n = [0.0; 3];
    for k in 0..p.len() {
        let (a, b) = (p[k], p[(k + 1) % p.len()]);
        n[0] += (a[1] - b[1]) * (a[2] + b[2]);
        n[1] += (a[2] - b[2]) * (a[0] + b[0]);
        n[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    n
}

fn vx(p: V3, places: u32) -> Vertex {
    let d = |x: f64| Dec::from_f64(x, places).unwrap_or(Dec::ZERO);
    Vertex::new(d(p[0]), d(p[1]), d(p[2]))
}

/// A polygon as LDraw faces: a triangle, a quad when it is flat and convex,
/// else triangles (fanned from the first corner, paired into quads where
/// that keeps them flat). Repeated corners are dropped.
pub fn polygon_faces(v: &[Vertex]) -> Vec<Kind> {
    let mut c: Vec<Vertex> = vec![];
    for x in v {
        if c.last() != Some(x) {
            c.push(*x);
        }
    }
    while c.len() > 1 && c.first() == c.last() {
        c.pop();
    }
    let good_quad = |q: [Vertex; 4]| {
        let p = q.map(|x| x.f());
        quad_shape(p) == QuadShape::Convex && quad_warp_deg(p) < 0.5
    };
    match c.len() {
        0..=2 => vec![],
        3 => vec![Kind::Tri([c[0], c[1], c[2]])],
        4 => {
            let q = [c[0], c[1], c[2], c[3]];
            if good_quad(q) {
                vec![Kind::Quad(q)]
            } else {
                // Split along the shorter diagonal.
                let d02 = len(sub(c[2].f(), c[0].f()));
                let d13 = len(sub(c[3].f(), c[1].f()));
                if d02 <= d13 {
                    vec![Kind::Tri([c[0], c[1], c[2]]), Kind::Tri([c[0], c[2], c[3]])]
                } else {
                    vec![Kind::Tri([c[1], c[2], c[3]]), Kind::Tri([c[1], c[3], c[0]])]
                }
            }
        }
        n => {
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
    }
}

fn face_text(colour: &str, v: &[Vertex]) -> Vec<String> {
    polygon_faces(v).iter().map(|k| format_kind(colour, k)).collect()
}

/// The file's faces: line, corners in order, colour.
struct Face {
    line: usize,
    v: Vec<Vertex>,
    colour: String,
}

fn faces(doc: &Document) -> Vec<Face> {
    doc.lines
        .iter()
        .enumerate()
        .filter_map(|(i, l)| match &l.kind {
            Kind::Tri(_) | Kind::Quad(_) => Some(Face { line: i, v: l.kind.vertices().to_vec(), colour: l.colour_raw.clone() }),
            _ => None,
        })
        .collect()
}

// ------------------------------------------------------------ extrude

/// What an extrude made: the edits, and the vertices it moved out (to select).
pub struct Extruded {
    pub edits: Vec<TextEdit>,
    pub moved: Vec<Vertex>,
}

/// The normal of a face, as its winding gives it (unit).
pub fn face_normal(v: &[Vertex]) -> V3 {
    unit(newell(&v.iter().map(|x| x.f()).collect::<Vec<_>>()))
}

/// Extrude groups of faces: each group moves by its own offset, with side
/// quads from its border to where the border was. Lines on edges inside a
/// group move with it; lines on its border stay.
pub fn extrude_faces(doc: &Document, groups: &[(Vec<usize>, V3)], places: u32) -> Extruded {
    let all = faces(doc);
    let by_line: HashMap<usize, &Face> = all.iter().map(|f| (f.line, f)).collect();
    let mut edits = vec![];
    let mut append = vec![];
    let mut moved_all: Vec<Vertex> = vec![];
    let mut moved_lines: HashMap<usize, Vec<String>> = HashMap::new();
    for (lines, d) in groups {
        let group: Vec<&Face> = lines.iter().filter_map(|l| by_line.get(l).copied()).collect();
        let mut count: HashMap<Edge, usize> = HashMap::new();
        for f in &group {
            for k in 0..f.v.len() {
                *count.entry(key(f.v[k], f.v[(k + 1) % f.v.len()])).or_default() += 1;
            }
        }
        let verts: HashSet<Vertex> = group.iter().flat_map(|f| f.v.iter().copied()).collect();
        let mv: HashMap<Vertex, Vertex> = verts.iter().map(|v| (*v, vx(add(v.f(), *d), places))).collect();
        for f in &group {
            let top: Vec<Vertex> = f.v.iter().map(|x| mv[x]).collect();
            edits.push(TextEdit { line: f.line, remove: 1, insert: face_text(&f.colour, &top) });
            // Side walls on the group's border, facing out.
            let n = face_normal(&f.v);
            for k in 0..f.v.len() {
                let (a, b) = (f.v[k], f.v[(k + 1) % f.v.len()]);
                if count[&key(a, b)] != 1 {
                    continue;
                }
                let wall = if dot(*d, n) >= 0.0 { [a, b, mv[&b], mv[&a]] } else { [b, a, mv[&a], mv[&b]] };
                append.extend(face_text(&f.colour, &wall));
            }
        }
        // Lines inside the group move with it.
        for (i, l) in doc.lines.iter().enumerate() {
            let (a, b) = match &l.kind {
                Kind::Line([a, b]) | Kind::Cond([a, b, _, _]) => (*a, *b),
                _ => continue,
            };
            if verts.contains(&a) && verts.contains(&b) && count.get(&key(a, b)).is_some_and(|&c| c >= 2) {
                let k = match &l.kind {
                    Kind::Line([a, b]) => Kind::Line([mv[a], mv[b]]),
                    Kind::Cond([a, b, c, e]) => Kind::Cond([mv[a], mv[b], vx(add(c.f(), *d), places), vx(add(e.f(), *d), places)]),
                    _ => unreachable!(),
                };
                moved_lines.insert(i, vec![format_kind(&l.colour_raw, &k)]);
            }
        }
        let mut m: Vec<Vertex> = mv.into_values().collect();
        m.sort_by(|a, b| a.f().partial_cmp(&b.f()).unwrap_or(std::cmp::Ordering::Equal));
        moved_all.extend(m);
    }
    edits.extend(moved_lines.into_iter().map(|(i, t)| TextEdit { line: i, remove: 1, insert: t }));
    if !append.is_empty() {
        edits.push(TextEdit { line: doc.lines.len(), remove: 0, insert: append });
    }
    moved_all.dedup();
    Extruded { edits, moved: moved_all }
}

/// Extrude edges into quads, moved by `d`. A quad continues the face on its
/// edge (wound the same way, in its colour), else it faces along `facing`,
/// in `colour`.
pub fn extrude_edges(doc: &Document, edges: &[Edge], d: V3, facing: V3, colour: &str, places: u32) -> Extruded {
    let all = faces(doc);
    let mut append = vec![];
    let mut moved = vec![];
    for &(a, b) in edges {
        let (a2, b2) = (vx(add(a.f(), d), places), vx(add(b.f(), d), places));
        // The face on the edge, and which way round it has it.
        let on = all.iter().find_map(|f| {
            (0..f.v.len()).find_map(|k| {
                let (x, y) = (f.v[k], f.v[(k + 1) % f.v.len()]);
                if (x, y) == (a, b) {
                    Some((true, f.colour.clone()))
                } else if (x, y) == (b, a) {
                    Some((false, f.colour.clone()))
                } else {
                    None
                }
            })
        });
        let quad = match &on {
            // The face runs a to b: the new quad runs b to a.
            Some((true, _)) => [b, a, a2, b2],
            Some((false, _)) => [a, b, b2, a2],
            None => {
                let q = [a, b, b2, a2];
                if dot(face_normal(&q), facing) < 0.0 { [b, a, a2, b2] } else { q }
            }
        };
        let colour = on.map(|(_, c)| c).unwrap_or_else(|| colour.to_string());
        append.extend(face_text(&colour, &quad));
        for x in [a2, b2] {
            if !moved.contains(&x) {
                moved.push(x);
            }
        }
    }
    let edits = if append.is_empty() { vec![] } else { vec![TextEdit { line: doc.lines.len(), remove: 0, insert: append }] };
    Extruded { edits, moved }
}

// ------------------------------------------------------------ bevel

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BevelOptions {
    /// How far the new edges are from the old ones, in LDU.
    pub width: f64,
    pub segments: usize,
    /// 0.5 round, 0.25 straight, towards 1 square, towards 0 hollow.
    pub profile: f64,
}

impl Default for BevelOptions {
    fn default() -> Self {
        BevelOptions { width: 1.0, segments: 1, profile: 0.5 }
    }
}

/// Points from `p0` to `p1` round the corner `k`, `segments` + 1 of them,
/// on a superellipse set by the profile.
fn profile_arc(p0: V3, p1: V3, k: V3, segments: usize, profile: f64) -> Vec<V3> {
    if segments <= 1 {
        return vec![p0, p1];
    }
    let (u, v) = (sub(p0, k), sub(p1, k));
    let c = add(k, add(u, v));
    let p = profile.clamp(0.01, 0.99);
    let n = -2.0 / p.log2();
    (0..=segments)
        .map(|i| {
            let t = i as f64 / segments as f64 * std::f64::consts::FRAC_PI_2;
            let (cs, sn) = (t.cos().powf(2.0 / n), t.sin().powf(2.0 / n));
            sub(sub(c, mul(v, cs)), mul(u, sn))
        })
        .collect()
}

/// One vertex being bevelled: the edges round it in order, and the faces
/// between them.
struct Ring {
    /// Other ends of the edges round the vertex.
    ends: Vec<Vertex>,
    /// faces[i] lies between ends[i] and ends[i + 1] (wrapping when closed).
    faces: Vec<usize>,
    closed: bool,
}

fn ring(v: Vertex, fs: &[Face], at: &[usize]) -> Option<Ring> {
    // Each face at v: its two neighbours of v.
    let sides: Vec<(usize, Vertex, Vertex)> = at
        .iter()
        .map(|&f| {
            let c = &fs[f].v;
            let k = c.iter().position(|x| *x == v).unwrap();
            (f, c[(k + c.len() - 1) % c.len()], c[(k + 1) % c.len()])
        })
        .collect();
    let count = |x: Vertex| sides.iter().filter(|s| s.1 == x || s.2 == x).count();
    // Start on a border edge if there is one.
    let (mut cur, mut end) = match sides.iter().find_map(|s| {
        if count(s.1) == 1 {
            Some((s.0, s.1))
        } else if count(s.2) == 1 {
            Some((s.0, s.2))
        } else {
            None
        }
    }) {
        Some(x) => x,
        None => (sides.first()?.0, sides.first()?.1),
    };
    let start = (cur, end);
    let mut ends = vec![end];
    let mut faces = vec![];
    let mut used = HashSet::new();
    loop {
        used.insert(cur);
        faces.push(cur);
        let s = sides.iter().find(|s| s.0 == cur)?;
        let next_end = if s.1 == end { s.2 } else { s.1 };
        let next = sides.iter().find(|t| t.0 != cur && (t.1 == next_end || t.2 == next_end));
        match next {
            Some(t) if (t.0, next_end) != start && !used.contains(&t.0) => {
                ends.push(next_end);
                cur = t.0;
                end = next_end;
            }
            Some(t) if t.0 == start.0 => {
                // Back round to the first face: closed.
                if used.len() != sides.len() {
                    return None; // more than one fan meets here
                }
                return Some(Ring { ends, faces, closed: true });
            }
            Some(_) => return None,
            None => {
                ends.push(next_end);
                if used.len() != sides.len() {
                    return None;
                }
                return Some(Ring { ends, faces, closed: false });
            }
        }
    }
}

/// Bevel edges between two faces (or, with `vertices`, cut the corners at
/// those vertices). Returns the edits, or why it could not.
pub fn bevel(doc: &Document, edges: &[Edge], vertices: &[Vertex], o: BevelOptions, places: u32) -> Result<Vec<TextEdit>, String> {
    let fs = faces(doc);
    let w = o.width;
    if w <= 0.0 {
        return Ok(vec![]);
    }
    let mut edge_faces: HashMap<Edge, Vec<usize>> = HashMap::new();
    let mut vert_faces: HashMap<Vertex, Vec<usize>> = HashMap::new();
    for (i, f) in fs.iter().enumerate() {
        for k in 0..f.v.len() {
            edge_faces.entry(key(f.v[k], f.v[(k + 1) % f.v.len()])).or_default().push(i);
            vert_faces.entry(f.v[k]).or_default().push(i);
        }
    }
    let vertex_mode = edges.is_empty();
    let bev: HashSet<Edge> = edges.iter().map(|&(a, b)| key(a, b)).filter(|e| edge_faces.get(e).is_some_and(|f| f.len() == 2)).collect();
    if !vertex_mode && bev.is_empty() {
        return Err("Bevel: select edges between two faces".into());
    }
    let mut at: Vec<Vertex> =
        if vertex_mode { vertices.to_vec() } else { bev.iter().flat_map(|(a, b)| [*a, *b]).collect() };
    at.sort_by(|a, b| a.f().partial_cmp(&b.f()).unwrap_or(std::cmp::Ordering::Equal));
    at.dedup();
    let at_set: HashSet<Vertex> = at.iter().copied().collect();

    // Per vertex: the point on each unbevelled edge, the new corner(s) in each
    // face, and the ends of the bevel strips.
    let mut corner: HashMap<(usize, Vertex), Vec<Vertex>> = HashMap::new();
    let mut slide: HashMap<(Vertex, Vertex), Vertex> = HashMap::new(); // (v, other end) -> point
    let mut strip_end: HashMap<(Edge, Vertex), (usize, Vec<Vertex>)> = HashMap::new(); // first face, arc
    let mut new_faces: Vec<(String, Vec<Vertex>, V3)> = vec![];
    for &v in &at {
        let Some(list) = vert_faces.get(&v) else { continue };
        let r = ring(v, &fs, list).ok_or_else(|| format!("Bevel: the faces round {} {} {} do not make one fan", v.x, v.y, v.z))?;
        let n = r.ends.len();
        let p = v.f();
        let u: Vec<V3> = r.ends.iter().map(|x| unit(sub(x.f(), p))).collect();
        let l: Vec<f64> = r.ends.iter().map(|x| len(sub(x.f(), p))).collect();
        let is_bev = |i: usize| bev.contains(&key(v, r.ends[i % n]));
        let face_after = |i: usize| -> Option<usize> { if r.closed { Some(i % r.faces.len()) } else { (i < r.faces.len()).then_some(i) } };
        let face_before = |i: usize| -> Option<usize> { if r.closed { Some((i + r.faces.len() - 1) % r.faces.len()) } else { i.checked_sub(1) } };
        let sin = |a: V3, b: V3| len(cross(a, b)).max(1e-6);
        // Points on unbevelled edges.
        let mut s_pt: Vec<Option<V3>> = vec![None; n];
        for i in 0..n {
            if is_bev(i) {
                continue;
            }
            let mut cand = vec![];
            if face_before(i).is_some() {
                let j = (i + n - 1) % n;
                if is_bev(j) {
                    cand.push(w / sin(u[j], u[i]));
                }
            }
            if face_after(i).is_some() {
                let j = (i + 1) % n;
                if is_bev(j) {
                    cand.push(w / sin(u[i], u[j]));
                }
            }
            let d = if cand.is_empty() { w } else { cand.iter().sum::<f64>() / cand.len() as f64 };
            let other_cut = at_set.contains(&r.ends[i]);
            let d = d.min(l[i] * if other_cut { 0.45 } else { 0.9 });
            s_pt[i] = Some(add(p, mul(u[i], d)));
        }
        let sv: Vec<Option<Vertex>> = s_pt.iter().map(|x| x.map(|q| vx(q, places))).collect();
        for (x, end) in sv.iter().zip(&r.ends) {
            if let Some(x) = x {
                slide.insert((v, *end), *x);
            }
        }
        // Each face's new corner, from ends[i] round to ends[i + 1].
        let mut x_of: HashMap<usize, Vertex> = HashMap::new();
        for (fi, &f) in r.faces.iter().enumerate() {
            let (i, j) = (fi, (fi + 1) % n);
            let seq: Vec<Vertex> = match (is_bev(i), is_bev(j)) {
                (true, true) => {
                    let s = sin(u[i], u[j]);
                    vec![vx(add(p, mul(add(u[i], u[j]), w / s)), places)]
                }
                (true, false) => vec![sv[j].unwrap()],
                (false, true) => vec![sv[i].unwrap()],
                (false, false) => {
                    let (a, b) = (s_pt[i].unwrap(), s_pt[j].unwrap());
                    if vertex_mode {
                        profile_arc(a, b, p, o.segments, o.profile).into_iter().map(|q| vx(q, places)).collect()
                    } else {
                        vec![sv[i].unwrap(), sv[j].unwrap()]
                    }
                }
            };
            if seq.len() == 1 {
                x_of.insert(fi, seq[0]);
            }
            // In the face's own winding: does it go ends[i] -> v -> ends[j]?
            let c = &fs[f].v;
            let k = c.iter().position(|x| *x == v).unwrap();
            let prev = c[(k + c.len() - 1) % c.len()];
            let seq = if prev == r.ends[i] { seq } else { seq.into_iter().rev().collect() };
            corner.insert((f, v), seq);
        }
        // The strip ends at this vertex, and the hole round it.
        let mut hole: Vec<Vertex> = vec![];
        for i in 0..n {
            if is_bev(i) {
                let (Some(fb), Some(fa)) = (face_before(i), face_after(i)) else { continue };
                let (x0, x1) = (x_of[&fb], x_of[&fa]);
                // The corner of the profile: the point on the edge across from the middle.
                let mid = mul(add(x0.f(), x1.f()), 0.5);
                let k = add(p, mul(u[i], dot(sub(mid, p), u[i])));
                let arc: Vec<Vertex> = profile_arc(x0.f(), x1.f(), k, o.segments, o.profile).into_iter().map(|q| vx(q, places)).collect();
                strip_end.insert((key(v, r.ends[i]), v), (r.faces[fb], arc.clone()));
                hole.extend(arc);
            } else if let Some(x) = sv[i] {
                hole.push(x);
                if vertex_mode && o.segments > 1 && face_after(i).is_some() {
                    let j = (i + 1) % n;
                    let arc = profile_arc(s_pt[i].unwrap(), s_pt[j].unwrap(), p, o.segments, o.profile);
                    hole.extend(arc[1..arc.len() - 1].iter().map(|q| vx(*q, places)));
                }
            }
        }
        let mut h: Vec<Vertex> = vec![];
        for x in hole {
            if h.last() != Some(&x) {
                h.push(x);
            }
        }
        while h.len() > 1 && h.first() == h.last() {
            h.pop();
        }
        // A vertex on the open border of the faces leaves no hole to fill.
        if r.closed && h.len() >= 3 {
            let around: V3 = r.faces.iter().map(|&f| face_normal(&fs[f].v)).fold([0.0; 3], add);
            let colour = common_colour(r.faces.iter().map(|&f| fs[f].colour.as_str()));
            new_faces.push((colour, h, around));
        }
    }
    // Strips along the bevelled edges.
    for &(a, b) in &bev {
        let (Some((fa, arc_a)), Some((fb, arc_b))) = (strip_end.get(&((a, b), a)), strip_end.get(&((a, b), b))) else { continue };
        let arc_b: Vec<Vertex> = if fa == fb { arc_b.clone() } else { arc_b.iter().rev().copied().collect() };
        let two = &edge_faces[&(a, b)];
        let around = add(face_normal(&fs[two[0]].v), face_normal(&fs[two[1]].v));
        let colour = common_colour(two.iter().map(|&f| fs[f].colour.as_str()));
        for k in 0..arc_a.len().saturating_sub(1) {
            new_faces.push((colour.clone(), vec![arc_a[k], arc_a[k + 1], arc_b[k + 1], arc_b[k]], around));
        }
    }

    let mut edits = vec![];
    // The faces round the bevelled vertices, with their corners cut.
    let touched: BTreeSet<usize> = corner.keys().map(|(f, _)| *f).collect();
    for f in touched {
        let face = &fs[f];
        let mut c = vec![];
        for x in &face.v {
            match corner.get(&(f, *x)) {
                Some(seq) => c.extend(seq.iter().copied()),
                None => c.push(*x),
            }
        }
        edits.push(TextEdit { line: face.line, remove: 1, insert: face_text(&face.colour, &c) });
    }
    // Lines: gone with a bevelled edge, shortened along a cut one.
    for (i, l) in doc.lines.iter().enumerate() {
        let (a, b) = match &l.kind {
            Kind::Line([a, b]) | Kind::Cond([a, b, _, _]) => (*a, *b),
            _ => continue,
        };
        if bev.contains(&key(a, b)) {
            edits.push(TextEdit::delete(i));
            continue;
        }
        let (na, nb) = (slide.get(&(a, b)).copied().unwrap_or(a), slide.get(&(b, a)).copied().unwrap_or(b));
        if (na, nb) != (a, b) {
            let k = match &l.kind {
                Kind::Line(_) => Kind::Line([na, nb]),
                Kind::Cond([_, _, c, d]) => Kind::Cond([na, nb, *c, *d]),
                _ => unreachable!(),
            };
            edits.push(TextEdit { line: i, remove: 1, insert: vec![format_kind(&l.colour_raw, &k)] });
        }
    }
    let mut append = vec![];
    for (colour, mut poly, around) in new_faces {
        let pts: Vec<V3> = poly.iter().map(|x| x.f()).collect();
        if dot(newell(&pts), around) < 0.0 {
            poly.reverse();
        }
        append.extend(face_text(&colour, &poly));
    }
    if !append.is_empty() {
        edits.push(TextEdit { line: doc.lines.len(), remove: 0, insert: append });
    }
    Ok(edits)
}

fn common_colour<'a>(mut it: impl Iterator<Item = &'a str>) -> String {
    let first = it.next().unwrap_or("16").to_string();
    if it.all(|c| c == first) { first } else { "16".into() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f64, y: f64, z: f64) -> Vertex {
        vx([x, y, z], 3)
    }

    /// A closed 10 LDU cube, faces wound outwards.
    fn cube() -> Document {
        let p = |i: usize| {
            let b = |k: usize| if i >> k & 1 == 1 { 10 } else { 0 };
            format!("{} {} {}", b(0), b(1), b(2))
        };
        let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
        let mut s = String::new();
        for q in quads {
            s += &format!("4 16 {} {} {} {}\n", p(q[0]), p(q[1]), p(q[2]), p(q[3]));
        }
        s += "2 24 10 0 0 10 10 0\n";
        Document::parse(&s)
    }

    fn after(doc: &Document, edits: &[TextEdit]) -> Document {
        let mut d = doc.clone();
        d.apply(edits);
        d
    }

    fn area(d: &Document) -> f64 {
        d.lines
            .iter()
            .filter(|l| matches!(l.kind, Kind::Tri(_) | Kind::Quad(_)))
            .map(|l| len(newell(&l.kind.vertices().iter().map(|x| x.f()).collect::<Vec<_>>())) / 2.0)
            .sum()
    }

    /// Every edge of the faces is shared by exactly two faces.
    fn closed(d: &Document) -> bool {
        let mut c: HashMap<Edge, i32> = HashMap::new();
        for l in &d.lines {
            if let Kind::Tri(_) | Kind::Quad(_) = l.kind {
                let x = l.kind.vertices();
                for k in 0..x.len() {
                    *c.entry(key(x[k], x[(k + 1) % x.len()])).or_default() += 1;
                }
            }
        }
        // And wound the same way: each edge once in each direction.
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
        c.values().all(|&n| n == 2) && dir.iter().all(|(a, b)| dir.contains(&(*b, *a)))
    }

    #[test]
    fn extruding_the_top_of_a_cube_makes_it_taller() {
        let d = cube();
        // The z = 10 face is line 1.
        let e = extrude_faces(&d, &[(vec![1], [0.0, 0.0, 5.0])], 3);
        let out = after(&d, &e.edits);
        assert!(closed(&out), "{}", out.to_text());
        assert!((area(&out) - (600.0 + 4.0 * 50.0)).abs() < 1e-6, "{}", area(&out));
        assert_eq!(e.moved.len(), 4);
        // No line was made; the one there stays.
        assert_eq!(out.lines.iter().filter(|l| matches!(l.kind, Kind::Line(_))).count(), 1);
    }

    #[test]
    fn extruding_an_edge_makes_a_quad_that_continues_its_face() {
        let d = Document::parse("4 16 0 0 0 10 0 0 10 10 0 0 10 0\n");
        let e = extrude_edges(&d, &[(v(10.0, 0.0, 0.0), v(10.0, 10.0, 0.0))], [5.0, 0.0, 0.0], [0.0, 0.0, 1.0], "16", 3);
        let out = after(&d, &e.edits);
        let n0 = face_normal(out.lines[0].kind.vertices());
        let n1 = face_normal(out.lines[1].kind.vertices());
        assert!(dot(n0, n1) > 0.99, "same way: {}", out.to_text());
    }

    #[test]
    fn bevelling_one_cube_edge_chamfers_it() {
        let d = cube();
        let e = (v(10.0, 0.0, 0.0), v(10.0, 10.0, 0.0));
        let edits = bevel(&d, &[e], &[], BevelOptions { width: 2.0, segments: 1, profile: 0.5 }, 3).unwrap();
        let out = after(&d, &edits);
        assert!(closed(&out), "{}", out.to_text());
        // A 2 x 2 corner cut along 10: area 600 - 2*20 - 2*2 (the two caps' corners) + chamfer 10*sqrt(8)
        let want = 600.0 - 40.0 - 4.0 + 10.0 * 8f64.sqrt();
        assert!((area(&out) - want).abs() < 1e-6, "{} vs {want}", area(&out));
        // The edge line on the bevelled edge went with it.
        assert!(!out.to_text().contains("2 24 10 0 0 10 10 0"));
    }

    #[test]
    fn rounded_bevel_and_a_corner_of_three_edges() {
        let d = cube();
        let o = BevelOptions { width: 2.0, segments: 4, profile: 0.5 };
        let e = (v(10.0, 0.0, 0.0), v(10.0, 10.0, 0.0));
        let out = after(&d, &bevel(&d, &[e], &[], o, 3).unwrap());
        assert!(closed(&out), "round: {}", out.to_text());
        // Three edges at the corner 10 10 10.
        let c = v(10.0, 10.0, 10.0);
        let es = [(c, v(0.0, 10.0, 10.0)), (c, v(10.0, 0.0, 10.0)), (c, v(10.0, 10.0, 0.0))];
        let out = after(&d, &bevel(&d, &es, &[], BevelOptions { width: 1.0, segments: 1, profile: 0.5 }, 3).unwrap());
        assert!(closed(&out), "corner: {}", out.to_text());
    }

    #[test]
    fn vertex_bevel_cuts_the_corner() {
        let d = cube();
        let out = after(&d, &bevel(&d, &[], &[v(10.0, 10.0, 10.0)], BevelOptions { width: 3.0, segments: 1, profile: 0.5 }, 3).unwrap());
        assert!(closed(&out), "{}", out.to_text());
        let tris = out.lines.iter().filter(|l| matches!(l.kind, Kind::Tri(_))).count();
        assert!(tris >= 1, "the cut face: {}", out.to_text());
    }
}
