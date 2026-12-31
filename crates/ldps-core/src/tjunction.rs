//! T-junctions: a vertex that lies on another face's edge without being one
//! of its corners. Renderers can leave a crack along such an edge; splitting
//! the face at the vertex closes it.
//!
//! The risky ones are those where the vertex is a little off the edge, on a
//! smooth or flat surface. Along a hard edge the edge line hides any crack,
//! and a vertex exactly on the edge renders fine. See
//! `docs/overlap-tjunction-decisions.md`.

use crate::check::{Issue, Severity};
use crate::geometry::{V3, cross, dot, len, min_triangle_angle, sub};
use crate::model::{Document, Kind, TextEdit, Vertex, format_kind};
use crate::tools::{Scope, ToolResult, new_vertex};
use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};

/// How far, in LDU, a vertex may be off an edge and still be on it (the
/// Parts Tracker's rounding depth), and how far it must be from the ends.
pub const TOLERANCE: f64 = 0.01;
/// Closer than this to the edge counts as exactly on it.
pub const EXACT: f64 = 1e-6;

#[derive(Clone, Copy, Debug)]
pub struct TOptions {
    pub tolerance: f64,
    /// Also vertices exactly on an edge and edges with an edge line along
    /// them (LDPE's "fix aggressively").
    pub all: bool,
}

impl Default for TOptions {
    fn default() -> Self {
        TOptions { tolerance: TOLERANCE, all: false }
    }
}

/// Geometry from referenced subfiles, in the document's coordinates.
#[derive(Clone, Copy, Default)]
pub struct Around<'a> {
    /// Vertices that subfiles draw.
    pub points: &'a [V3],
    /// Edge lines (type 2) that subfiles draw.
    pub lines: &'a [[V3; 2]],
}

#[derive(Clone, Debug, PartialEq)]
pub struct TJunction {
    /// The face to split (0-based line).
    pub line: usize,
    /// Its edge the vertex lies on (from corner `edge` to the next).
    pub edge: usize,
    pub point: Vertex,
    /// How far the vertex is off the edge.
    pub distance: f64,
    /// An edge line runs along the edge there.
    pub hard: bool,
}

impl TJunction {
    /// Off the edge, on a soft edge: the kind that shows cracks.
    pub fn risky(&self) -> bool {
        self.distance > EXACT && !self.hard
    }
}

/// Segments bucketed in a grid by their bounds (grown by a margin), to find
/// those that may pass near a point.
struct SegGrid {
    segs: Vec<[V3; 2]>,
    cell: f64,
    grid: HashMap<[i64; 3], Vec<usize>>,
    /// Segments across too many cells: always checked.
    long: Vec<usize>,
}

impl SegGrid {
    fn new(segs: Vec<[V3; 2]>, margin: f64) -> SegGrid {
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for p in segs.iter().flatten() {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        // Cells about as big as an average segment, but not so many that
        // an empty file area costs much.
        let extent = (0..3).map(|k| hi[k] - lo[k]).fold(0.0, f64::max);
        let average = segs.iter().map(|s| len(sub(s[1], s[0]))).sum::<f64>() / segs.len().max(1) as f64;
        let cell = average.max(extent / 1024.0).max(margin * 4.0).max(1e-3);
        let mut g = SegGrid { segs: vec![], cell, grid: HashMap::default(), long: vec![] };
        for (i, s) in segs.iter().enumerate() {
            let a = [0, 1, 2].map(|k| g.key(s[0][k].min(s[1][k]) - margin));
            let b = [0, 1, 2].map(|k| g.key(s[0][k].max(s[1][k]) + margin));
            if (0..3).map(|k| b[k] - a[k] + 1).product::<i64>() > 512 {
                g.long.push(i);
                continue;
            }
            for x in a[0]..=b[0] {
                for y in a[1]..=b[1] {
                    for z in a[2]..=b[2] {
                        g.grid.entry([x, y, z]).or_default().push(i);
                    }
                }
            }
        }
        g.segs = segs;
        g
    }

    fn key(&self, v: f64) -> i64 {
        (v / self.cell).floor() as i64
    }

    /// Segments that may pass within the margin of `p`.
    fn near(&self, p: V3) -> impl Iterator<Item = usize> + '_ {
        let k = p.map(|v| self.key(v));
        self.grid.get(&k).into_iter().flatten().chain(&self.long).copied()
    }
}

/// Where `p` is along segment `a`-`b` and how far off it: `(along, off,
/// length)`.
fn along(a: V3, b: V3, p: V3) -> (f64, f64, f64) {
    let d = sub(b, a);
    let l = len(d);
    if l < 1e-12 {
        return (0.0, len(sub(p, a)), 0.0);
    }
    let w = sub(p, a);
    let t = dot(w, d) / l;
    (t, len(cross(w, d)) / l, l)
}

/// `p` lies on the edge, away from both ends.
fn on_edge(a: V3, b: V3, p: V3, tol: f64) -> Option<f64> {
    let (t, off, l) = along(a, b, p);
    (off <= tol && t > tol && t < l - tol).then_some(off)
}

/// An edge line along `a`-`b` passes `p`.
fn is_hard(lines: &SegGrid, a: V3, b: V3, p: V3, tol: f64) -> bool {
    let d = sub(b, a);
    let dl = len(d);
    lines.near(p).any(|j| {
        let [c, e] = lines.segs[j];
        let s = sub(e, c);
        let sl = len(s);
        if sl < 1e-12 || len(cross(d, s)) / (dl * sl) > 1e-3 {
            return false;
        }
        let (t, off, _) = along(c, e, p);
        off <= tol && t >= -tol && t <= sl + tol
    })
}

fn face_vertices(kind: &Kind) -> Option<&[Vertex]> {
    match kind {
        Kind::Tri(v) => Some(v),
        Kind::Quad(v) => Some(v),
        _ => None,
    }
}

/// Every T-junction on the faces in scope, in line order.
pub fn find(doc: &Document, scope: Scope, around: Around, opts: TOptions, places: u32) -> Vec<TJunction> {
    let tol = opts.tolerance;
    // The vertices that may split a face: the file's own corners, then the
    // subfiles' (rounded as a new vertex would be).
    let mut points: Vec<Vertex> = vec![];
    let mut seen = HashSet::default();
    for l in &doc.lines {
        if let Some(v) = face_vertices(&l.kind) {
            points.extend(v.iter().filter(|x| seen.insert(**x)));
        }
    }
    for p in around.points {
        let v = new_vertex(*p, places);
        if seen.insert(v) {
            points.push(v);
        }
    }

    let mut edges = vec![];
    let mut owner = vec![];
    for (i, l) in doc.lines.iter().enumerate() {
        if !scope.is_none_or(|s| s.contains(&i)) {
            continue;
        }
        if let Some(v) = face_vertices(&l.kind) {
            for k in 0..v.len() {
                edges.push([v[k].f(), v[(k + 1) % v.len()].f()]);
                owner.push((i, k));
            }
        }
    }
    let edges = SegGrid::new(edges, tol);
    let mut hard: Vec<[V3; 2]> = around.lines.to_vec();
    hard.extend(doc.lines.iter().filter_map(|l| match &l.kind {
        Kind::Line([a, b]) => Some([a.f(), b.f()]),
        _ => None,
    }));
    let hard = SegGrid::new(hard, tol);

    let mut out = vec![];
    for v in &points {
        let p = v.f();
        for e in edges.near(p) {
            let [a, b] = edges.segs[e];
            let Some(distance) = on_edge(a, b, p, tol) else { continue };
            let found = TJunction { line: owner[e].0, edge: owner[e].1, point: *v, distance, hard: is_hard(&hard, a, b, p, tol) };
            if opts.all || found.risky() {
                out.push(found);
            }
        }
    }
    out.sort_by(|a, b| (a.line, a.edge).cmp(&(b.line, b.edge)).then(a.distance.total_cmp(&b.distance)));
    out.dedup_by(|a, b| a.line == b.line && a.point == b.point);
    out
}

/// The smallest corner angle of a split's pieces, to choose between cuts.
fn worst_angle(pieces: &[Vec<Vertex>]) -> f64 {
    pieces
        .iter()
        .map(|p| {
            let f: Vec<V3> = p.iter().map(Vertex::f).collect();
            match f.len() {
                3 => min_triangle_angle([f[0], f[1], f[2]]),
                _ => (0..f.len()).map(|k| crate::geometry::corner_angle(&f, k)).fold(f64::INFINITY, f64::min),
            }
        })
        .fold(f64::INFINITY, f64::min)
}

/// Split a convex face at points on its edges, one after the other, keeping
/// a quad where one is left over. The pieces keep the face's winding.
fn split(poly: Vec<Vertex>, mut points: Vec<Vertex>, tol: f64, out: &mut Vec<Vec<Vertex>>) {
    let n = poly.len();
    let edge_of = |poly: &[Vertex], p: &Vertex| {
        let m = poly.len();
        (0..m)
            .filter_map(|k| {
                // A piece's edge may lean a little from the original one.
                let (t, off, l) = along(poly[k].f(), poly[(k + 1) % m].f(), p.f());
                (off <= 2.0 * tol && t > tol * 0.5 && t < l - tol * 0.5).then_some((off, k))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, k)| k)
    };
    let Some(pos) = points.iter().position(|p| edge_of(&poly, p).is_some()) else {
        out.push(poly);
        return;
    };
    let p = points.remove(pos);
    let k = edge_of(&poly, &p).unwrap();
    let c = |j: usize| poly[(k + j) % n];
    let pieces = if n == 3 {
        vec![vec![c(0), p, c(2)], vec![p, c(1), c(2)]]
    } else {
        // Cut a triangle off at either end of the edge; keep the better.
        let first = vec![vec![c(0), p, c(3)], vec![p, c(1), c(2), c(3)]];
        let second = vec![vec![p, c(1), c(2)], vec![c(0), p, c(2), c(3)]];
        if worst_angle(&second) > worst_angle(&first) { second } else { first }
    };
    // Each remaining point goes to the piece whose edge it lies on.
    let mut shares: Vec<Vec<Vertex>> = vec![vec![]; pieces.len()];
    for q in points {
        if let Some(j) = pieces.iter().position(|piece| edge_of(piece, &q).is_some()) {
            shares[j].push(q);
        }
    }
    for (piece, share) in pieces.into_iter().zip(shares) {
        split(piece, share, tol, out);
    }
}

/// The lines that replace face `line` once it is split at `points`.
fn split_face(doc: &Document, line: usize, points: Vec<Vertex>, tol: f64) -> Vec<String> {
    let l = &doc.lines[line];
    let Some(v) = face_vertices(&l.kind) else { return vec![] };
    let mut pieces = vec![];
    split(v.to_vec(), points, tol, &mut pieces);
    pieces
        .into_iter()
        .map(|p| {
            let kind = match p.as_slice() {
                [a, b, c] => Kind::Tri([*a, *b, *c]),
                [a, b, c, d] => Kind::Quad([*a, *b, *c, *d]),
                _ => unreachable!("pieces are triangles or quads"),
            };
            format_kind(&l.colour_raw, &kind)
        })
        .collect()
}

/// The T-junctions grouped by face, in line order.
fn by_face(found: &[TJunction]) -> Vec<(usize, Vec<Vertex>)> {
    let mut faces: Vec<(usize, Vec<Vertex>)> = vec![];
    for t in found {
        match faces.last_mut() {
            Some((l, pts)) if *l == t.line => pts.push(t.point),
            _ => faces.push((t.line, vec![t.point])),
        }
    }
    faces
}

/// Split the faces in scope at their T-junctions.
pub fn fix(doc: &Document, scope: Scope, around: Around, opts: TOptions, places: u32) -> ToolResult {
    let found = find(doc, scope, around, opts, places);
    let faces = by_face(&found);
    let edits: Vec<TextEdit> =
        faces.iter().map(|(line, pts)| TextEdit::replace_many(*line, split_face(doc, *line, pts.clone(), opts.tolerance))).collect();
    let summary = if found.is_empty() {
        "T-junctions: none found".to_string()
    } else {
        format!("T-junctions: split {} face(s) at {} vertex(es)", faces.len(), found.len())
    };
    ToolResult { edits, summary }
}

/// One warning per face with risky T-junctions, each with a fix that splits it.
pub fn issues(doc: &Document, around: Around, places: u32) -> Vec<Issue> {
    let opts = TOptions::default();
    let found = find(doc, None, around, opts, places);
    by_face(&found)
        .into_iter()
        .map(|(line, pts)| {
            let n = pts.len();
            let off = found.iter().filter(|t| t.line == line).map(|t| t.distance).fold(0.0, f64::max);
            let what = if n == 1 { "a vertex lies".to_string() } else { format!("{n} vertices lie") };
            Issue {
                line: Some(line),
                severity: Severity::Warning,
                code: "t-junction",
                message: format!("T-junction: {what} just off an edge of this face (up to {off:.4} LDU)"),
                fix: None,
                other: None,
                at: found.iter().filter(|t| t.line == line).map(|t| t.point.f()).collect(),
            }
            .with_fix("Split the face at the vertices", vec![TextEdit::replace_many(line, split_face(doc, line, pts, opts.tolerance))])
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::{CheckConfig, Context, check};

    fn fixed(text: &str, all: bool) -> Document {
        let mut doc = Document::parse(text);
        let r = fix(&doc, None, Around::default(), TOptions { all, ..Default::default() }, 4);
        doc.apply(&r.edits);
        doc
    }

    fn area(doc: &Document) -> f64 {
        let tri = |a: V3, b: V3, c: V3| len(cross(sub(b, a), sub(c, a))) / 2.0;
        doc.lines
            .iter()
            .filter_map(|l| face_vertices(&l.kind))
            .map(|v| {
                let f: Vec<V3> = v.iter().map(Vertex::f).collect();
                tri(f[0], f[1], f[2]) + if f.len() == 4 { tri(f[0], f[2], f[3]) } else { 0.0 }
            })
            .sum()
    }

    fn clean(doc: &Document) {
        let cfg = CheckConfig { check_header: false, ..Default::default() };
        let left: Vec<_> = check(doc, &Context::default(), &cfg).into_iter().filter(|i| i.severity >= Severity::Warning).collect();
        assert!(left.is_empty(), "{left:#?}\n{}", doc.to_text());
    }

    /// Two quads side by side under one long quad: the middle vertex is a
    /// T-junction on the long quad's bottom edge.
    const ROW: &str = "4 16 0 0 0 0 1 0 2 1 0 2 0 0\n4 16 0 1 0 0 2 0 1 2 0 1 1 0\n4 16 1 1 0 1 2 0 2 2 0 2 1 0\n";

    #[test]
    fn exact_t_junctions_are_found_only_with_all() {
        let doc = Document::parse(ROW);
        assert!(find(&doc, None, Around::default(), TOptions::default(), 4).is_empty());
        let all = find(&doc, None, Around::default(), TOptions { all: true, ..Default::default() }, 4);
        assert_eq!(all.len(), 1);
        assert_eq!((all[0].line, all[0].edge, all[0].distance), (0, 1, 0.0));
    }

    #[test]
    fn a_vertex_just_off_the_edge_is_risky_and_fixed_keeping_a_quad() {
        let text = ROW.replace("1 1 0", "1 1.005 0");
        let doc = Document::parse(&text);
        let found = find(&doc, None, Around::default(), TOptions::default(), 4);
        assert_eq!(found.len(), 1);
        assert!(found[0].risky());
        let before = area(&doc);
        let after = fixed(&text, false);
        // One quad became a triangle and a quad.
        let kinds: Vec<u8> = after.lines.iter().filter_map(|l| l.kind.line_type()).collect();
        assert_eq!(kinds, [3, 4, 4, 4]);
        assert!((area(&after) - before).abs() < 0.01);
        assert!(find(&after, None, Around::default(), TOptions { all: true, ..Default::default() }, 4).is_empty());
        clean(&after);
    }

    #[test]
    fn an_edge_line_along_the_edge_hides_the_crack() {
        let text = ROW.replace("1 1 0", "1 1.005 0") + "2 24 0 1 0 2 1 0\n";
        let doc = Document::parse(&text);
        assert!(find(&doc, None, Around::default(), TOptions::default(), 4).is_empty());
        let all = find(&doc, None, Around::default(), TOptions { all: true, ..Default::default() }, 4);
        assert!(all.len() == 1 && all[0].hard);
    }

    #[test]
    fn triangles_split_in_two_and_several_points_split_in_turn() {
        // A triangle with three vertices on its base, from a fan below it.
        let text = "3 16 0 0 0 4 0 0 2 2 0\n3 16 0 0 0 1 0.001 0 2 -2 0\n3 16 1 0.001 0 2 0.001 0 2 -2 0\n3 16 2 0.001 0 3 0.001 0 2 -2 0\n3 16 3 0.001 0 4 0 0 2 -2 0\n";
        let doc = Document::parse(text);
        let before = area(&doc);
        let after = fixed(text, false);
        let tris = after.lines.iter().filter(|l| matches!(l.kind, Kind::Tri(_))).count();
        assert_eq!(tris, 4 + 4);
        assert!((area(&after) - before).abs() < 0.01);
        clean(&after);
        // The winding stays: every piece of the top triangle faces +Z.
        for l in &after.lines[..4] {
            let Kind::Tri(v) = &l.kind else { panic!() };
            let n = cross(sub(v[1].f(), v[0].f()), sub(v[2].f(), v[0].f()));
            assert!(n[2] > 0.0, "{}", l.raw);
        }
    }

    #[test]
    fn subfile_vertices_split_own_faces() {
        let doc = Document::parse("4 16 0 0 0 0 0 4 4 0 4 4 0 0\n");
        let pts = [[2.0, 0.003, 0.0]];
        let around = Around { points: &pts, lines: &[] };
        let r = fix(&doc, None, around, TOptions::default(), 4);
        let mut d = doc.clone();
        d.apply(&r.edits);
        assert_eq!(d.lines.len(), 2, "{}", d.to_text());
        assert!(d.to_text().contains("2 0.003 0"));
    }

    #[test]
    fn far_off_or_near_a_corner_is_not_a_t_junction() {
        let all = TOptions { all: true, ..Default::default() };
        // 0.02 off the edge.
        let doc = Document::parse(&ROW.replace("1 1 0", "1 1.02 0"));
        assert!(find(&doc, None, Around::default(), all, 4).is_empty());
        // Within 0.01 of the corner.
        let doc = Document::parse("3 16 0 0 0 4 0 0 2 2 0\n3 16 0.005 0 0 1 -1 0 0 -1 0\n");
        assert!(find(&doc, None, Around::default(), all, 4).is_empty());
    }

    #[test]
    fn warnings_carry_a_fix() {
        let text = ROW.replace("1 1 0", "1 1.005 0");
        let mut doc = Document::parse(&text);
        let w = issues(&doc, Around::default(), 4);
        assert_eq!(w.len(), 1);
        assert_eq!((w[0].line, w[0].code, w[0].severity), (Some(0), "t-junction", Severity::Warning));
        doc.apply(&w[0].fix.as_ref().unwrap().edits);
        assert!(issues(&doc, Around::default(), 4).is_empty());
    }

    #[test]
    fn scope_limits_the_faces_split() {
        let text = ROW.replace("1 1 0", "1 1.005 0");
        let doc = Document::parse(&text);
        let only_others: std::collections::BTreeSet<usize> = [1, 2].into();
        assert!(find(&doc, Some(&only_others), Around::default(), TOptions::default(), 4).is_empty());
    }

    /// Counts risky and all T-junctions in the official parts (own faces only):
    /// `LDPS_LIBRARY=C:\Users\FGH\Documents\LDraw cargo test --release -p ldps-core tjunction_survey -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn tjunction_survey() {
        let Ok(root) = std::env::var("LDPS_LIBRARY") else { return };
        let root = std::path::PathBuf::from(root);
        let (mut files, mut risky_files, mut risky, mut all) = (0, 0, 0, 0);
        let started = std::time::Instant::now();
        for dir in ["parts", "p"] {
            for f in crate::library::ldraw_files(&root.join(dir)) {
                let Ok(bytes) = crate::files::read(&f) else { continue };
                let doc = Document::from_bytes(&bytes);
                let found = find(&doc, None, Around::default(), TOptions { all: true, ..Default::default() }, 4);
                files += 1;
                all += found.len();
                let r = found.iter().filter(|t| t.risky()).count();
                risky += r;
                risky_files += usize::from(r > 0);
            }
        }
        println!("{files} files: {all} T-junctions, {risky} risky in {risky_files} files, {:.1} s", started.elapsed().as_secs_f64());
    }
}
