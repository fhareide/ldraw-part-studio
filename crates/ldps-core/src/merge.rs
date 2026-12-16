//! Merge variants, as Blender's Merge menu (M) and LDPE's merge commands.
//!
//! - [`merge_at`]: every selected vertex to one point: the first selected,
//!   the last selected or their average.
//! - [`merge_nearest`]: each selected vertex on its own to the nearest
//!   unselected vertex, edge or face, within a distance limit. Merging onto
//!   an edge can split the faces and lines along that edge, so the new point
//!   is not left as a T-junction.
//!
//! Like every other edit, the result is a list of text edits. Lines that
//! collapse (two corners on one point) are left for the checker, as the
//! plain merge leaves them.

use crate::decimal::Dec;
use crate::edit::{map_vertices, merge_vertices};
use crate::model::{Document, Kind, TextEdit, Vertex, format_kind};
use crate::round::Precision;
use std::collections::{HashMap, HashSet};

/// Where [`merge_at`] puts the selected vertices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeAt {
    First,
    Last,
    Average,
}

/// Move all selected vertices (in the order they were picked) to one point.
/// Returns the edits and the point.
pub fn merge_at(doc: &Document, verts: &[Vertex], at: MergeAt, p: Precision) -> (Vec<TextEdit>, Vertex) {
    match at {
        MergeAt::First => merge_vertices(doc, verts, false, p),
        MergeAt::Average => merge_vertices(doc, verts, true, p),
        MergeAt::Last => {
            let mut v = verts.to_vec();
            v.reverse();
            merge_vertices(doc, &v, false, p)
        }
    }
}

/// What [`merge_nearest`] looks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeTo {
    Vertex,
    /// The nearest point on an edge; with `split`, the faces and lines along
    /// that edge (in this file) are split at the new point.
    Edge {
        split: bool,
    },
    /// The nearest point on a triangle or quad.
    Face,
}

/// Geometry that can be merged onto but never changes: what subfiles draw.
/// The part's own lines are found from the document.
#[derive(Clone, Debug, Default)]
pub struct FixedTargets {
    pub verts: Vec<[f64; 3]>,
    pub edges: Vec<[[f64; 3]; 2]>,
    pub tris: Vec<[[f64; 3]; 3]>,
}

/// The result of [`merge_nearest`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NearestMerge {
    pub edits: Vec<TextEdit>,
    /// Where each vertex that moved went.
    pub moved: HashMap<Vertex, Vertex>,
    /// Selected vertices with nothing within reach.
    pub stayed: usize,
    /// Lines split along an edge.
    pub split: usize,
}

type P = [f64; 3];

/// An own edge, by its end points.
type Edge = (Vertex, Vertex);

fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn add_scaled(a: P, d: P, t: f64) -> P {
    [a[0] + d[0] * t, a[1] + d[1] * t, a[2] + d[2] * t]
}

fn dist2(a: P, b: P) -> f64 {
    let d = sub(a, b);
    dot(d, d)
}

/// The closest point to `p` on the segment `a`-`b`.
pub fn closest_on_segment(p: P, a: P, b: P) -> P {
    let ab = sub(b, a);
    let len2 = dot(ab, ab);
    if len2 <= 1e-18 {
        return a;
    }
    let t = (dot(sub(p, a), ab) / len2).clamp(0.0, 1.0);
    add_scaled(a, ab, t)
}

/// The closest point to `p` on the triangle `a`, `b`, `c` (inside or on its
/// border), by which Voronoi region of the triangle `p` falls in.
pub fn closest_on_triangle(p: P, [a, b, c]: [P; 3]) -> P {
    let (ab, ac, ap) = (sub(b, a), sub(c, a), sub(p, a));
    let (d1, d2) = (dot(ab, ap), dot(ac, ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = sub(p, b);
    let (d3, d4) = (dot(ab, bp), dot(ac, bp));
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return add_scaled(a, ab, d1 / (d1 - d3));
    }
    let cp = sub(p, c);
    let (d5, d6) = (dot(ab, cp), dot(ac, cp));
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return add_scaled(a, ac, d2 / (d2 - d6));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        return add_scaled(b, sub(c, b), (d4 - d3) / ((d4 - d3) + (d5 - d6)));
    }
    let denom = va + vb + vc;
    if denom.abs() <= 1e-18 {
        // A degenerate triangle: the closest point on its sides.
        return [closest_on_segment(p, a, b), closest_on_segment(p, b, c), closest_on_segment(p, c, a)]
            .into_iter()
            .min_by(|x, y| dist2(p, *x).total_cmp(&dist2(p, *y)))
            .unwrap_or(a);
    }
    let (v, w) = (vb / denom, vc / denom);
    add_scaled(add_scaled(a, ab, v), ac, w)
}

fn round(p: P, places: u32) -> Vertex {
    let d = |x: f64| Dec::from_f64(x, places).unwrap_or(Dec::ZERO);
    Vertex::new(d(p[0]), d(p[1]), d(p[2]))
}

/// The sides of a line that can be merged onto or split: an edge line, a
/// conditional line's two end points, the sides of a triangle or quad.
fn sides(kind: &Kind) -> Vec<(Vertex, Vertex)> {
    match kind {
        Kind::Line([a, b]) | Kind::Cond([a, b, _, _]) => vec![(*a, *b)],
        Kind::Tri([a, b, c]) => vec![(*a, *b), (*b, *c), (*c, *a)],
        Kind::Quad([a, b, c, d]) => vec![(*a, *b), (*b, *c), (*c, *d), (*d, *a)],
        _ => vec![],
    }
}

/// Split `kind` where its side `a`-`b` (either way round) meets `p`.
/// Returns None when the line has no such side, or already uses `p`.
fn split_kind(kind: &Kind, a: Vertex, b: Vertex, p: Vertex) -> Option<Vec<Kind>> {
    if kind.vertices().contains(&p) {
        return None;
    }
    let is = |x: Vertex, y: Vertex| (x == a && y == b) || (x == b && y == a);
    match *kind {
        Kind::Line([x, y]) if is(x, y) => Some(vec![Kind::Line([x, p]), Kind::Line([p, y])]),
        Kind::Cond([x, y, c1, c2]) if is(x, y) => Some(vec![Kind::Cond([x, p, c1, c2]), Kind::Cond([p, y, c1, c2])]),
        Kind::Tri(v) => (0..3).find(|&i| is(v[i], v[(i + 1) % 3])).map(|i| {
            let (x, y, z) = (v[i], v[(i + 1) % 3], v[(i + 2) % 3]);
            vec![Kind::Tri([x, p, z]), Kind::Tri([p, y, z])]
        }),
        // A quad x-y-z-w with p on x-y: the quad x-p-z-w and the triangle
        // p-y-z, both flat and convex when the quad was, winding kept.
        Kind::Quad(v) => (0..4).find(|&i| is(v[i], v[(i + 1) % 4])).map(|i| {
            let (x, y, z, w) = (v[i], v[(i + 1) % 4], v[(i + 2) % 4], v[(i + 3) % 4]);
            vec![Kind::Quad([x, p, z, w]), Kind::Tri([p, y, z])]
        }),
        _ => None,
    }
}

/// Merge each selected vertex on its own to the nearest unselected vertex,
/// edge or face no further than `limit` (no limit when `limit` <= 0).
///
/// Targets are the part's own lines and `fixed` (what subfiles draw). Edges
/// and faces that use a selected vertex are not targets, since they move
/// too. Selected vertices that are not the part's own are left alone.
pub fn merge_nearest(doc: &Document, selected: &[Vertex], to: MergeTo, limit: f64, fixed: &FixedTargets, p: Precision) -> NearestMerge {
    let sel: HashSet<Vertex> = selected.iter().copied().collect();
    let touches = |vs: &[Vertex]| vs.iter().any(|v| sel.contains(v));
    let own: HashSet<Vertex> = doc.lines.iter().flat_map(|l| l.kind.vertices().iter().copied()).collect();
    let free_fixed = |q: &P| !sel.iter().any(|s| dist2(s.f(), *q) < 1e-12);

    // Own edges, each once, remembered so they can be split.
    let mut own_edges: Vec<(Vertex, Vertex)> = vec![];
    let mut seen = HashSet::new();
    let mut own_tris: Vec<[P; 3]> = vec![];
    for l in &doc.lines {
        if matches!(l.kind, Kind::Helper(_)) || touches(l.kind.vertices()) {
            continue;
        }
        for (a, b) in sides(&l.kind) {
            if a != b && !seen.contains(&(b, a)) && seen.insert((a, b)) {
                own_edges.push((a, b));
            }
        }
        match l.kind {
            Kind::Tri([a, b, c]) => own_tris.push([a.f(), b.f(), c.f()]),
            Kind::Quad([a, b, c, d]) => {
                own_tris.push([a.f(), b.f(), c.f()]);
                own_tris.push([a.f(), c.f(), d.f()]);
            }
            _ => {}
        }
    }

    let reach2 = if limit > 0.0 { limit * limit } else { f64::INFINITY };
    let mut out = NearestMerge::default();
    // Splits to make: the own edge and the new point on it.
    let mut splits: Vec<(Vertex, Vertex, Vertex)> = vec![];
    for v in selected {
        if !own.contains(v) || out.moved.contains_key(v) {
            continue;
        }
        let q = v.f();
        // The best target: its point, and the own edge it lies on.
        let mut best: Option<(f64, P, Option<Edge>)> = None;
        let mut consider = |d: f64, at: P, edge: Option<(Vertex, Vertex)>| {
            if d <= reach2 && best.as_ref().is_none_or(|b| d < b.0) {
                best = Some((d, at, edge));
            }
        };
        match to {
            MergeTo::Vertex => {
                for t in own.iter().filter(|t| !sel.contains(t)) {
                    consider(dist2(q, t.f()), t.f(), None);
                }
                for t in fixed.verts.iter().filter(|t| free_fixed(t)) {
                    consider(dist2(q, *t), *t, None);
                }
            }
            MergeTo::Edge { .. } => {
                for &(a, b) in &own_edges {
                    let at = closest_on_segment(q, a.f(), b.f());
                    consider(dist2(q, at), at, Some((a, b)));
                }
                for [a, b] in fixed.edges.iter().filter(|e| e.iter().all(free_fixed)) {
                    let at = closest_on_segment(q, *a, *b);
                    consider(dist2(q, at), at, None);
                }
            }
            MergeTo::Face => {
                for t in own_tris.iter().chain(fixed.tris.iter().filter(|t| t.iter().all(free_fixed))) {
                    let at = closest_on_triangle(q, *t);
                    consider(dist2(q, at), at, None);
                }
            }
        }
        let Some((_, at, edge)) = best else {
            out.stayed += 1;
            continue;
        };
        let new = round(at, p.coords);
        if new == *v {
            continue;
        }
        out.moved.insert(*v, new);
        if let (MergeTo::Edge { split: true }, Some((a, b))) = (to, edge)
            && new != a
            && new != b
        {
            splits.push((a, b, new));
        }
    }

    // Move the vertices, then split along the edges, line by line.
    let mut changed: HashMap<usize, Vec<Kind>> = HashMap::new();
    for e in map_vertices(doc, |x| out.moved.get(x).copied()) {
        changed.insert(e.line, vec![crate::model::Line::parse(&e.insert[0]).kind]);
    }
    for &(a, b, at) in &splits {
        for (i, l) in doc.lines.iter().enumerate() {
            let kinds = changed.entry(i).or_insert_with(|| vec![l.kind.clone()]);
            let mut next = Vec::with_capacity(kinds.len());
            let mut did = false;
            for k in kinds.iter() {
                match split_kind(k, a, b, at) {
                    Some(parts) => {
                        did = true;
                        next.extend(parts);
                    }
                    None => next.push(k.clone()),
                }
            }
            if did {
                out.split += 1;
                *kinds = next;
            }
        }
    }
    let mut lines: Vec<usize> = changed.keys().copied().collect();
    lines.sort_unstable();
    for i in lines {
        let l = &doc.lines[i];
        let kinds = &changed[&i];
        if kinds.len() == 1 && kinds[0] == l.kind {
            continue;
        }
        let texts: Vec<String> = kinds.iter().map(|k| format_kind(&l.colour_raw, k)).collect();
        out.edits.push(TextEdit::replace_many(i, texts));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const PR: Precision = Precision { coords: 4, matrix: 5 };

    fn v(x: &str, y: &str, z: &str) -> Vertex {
        Vertex::new(x.parse().unwrap(), y.parse().unwrap(), z.parse().unwrap())
    }

    fn run(text: &str, edits: &[TextEdit]) -> String {
        let mut d = Document::parse(text);
        d.apply(edits);
        d.to_text()
    }

    #[test]
    fn merge_at_last_uses_the_last_picked() {
        let text = "2 24 0 0 0 1 0 0\n2 24 5 0 0 6 0 0\n";
        let doc = Document::parse(text);
        let picked = [v("0", "0", "0"), v("6", "0", "0")];
        let (edits, to) = merge_at(&doc, &picked, MergeAt::Last, PR);
        assert_eq!(to, v("6", "0", "0"));
        assert_eq!(run(text, &edits), "2 24 6 0 0 1 0 0\n2 24 5 0 0 6 0 0\n");
        let (_, to) = merge_at(&doc, &picked, MergeAt::First, PR);
        assert_eq!(to, v("0", "0", "0"));
        let (_, to) = merge_at(&doc, &picked, MergeAt::Average, PR);
        assert_eq!(to, v("3", "0", "0"));
    }

    #[test]
    fn nearest_vertex_skips_selected_and_respects_the_limit() {
        // The selected corner at (0.3, 0, 0): the nearest unselected vertex
        // is (0, 0, 0); (0.2, 0, 0) is nearer but selected too.
        let text = "2 24 0 0 0 10 0 0\n2 24 0.3 0 0 0.2 0 0\n2 24 50 0 0 60 0 0\n";
        let doc = Document::parse(text);
        let sel = [v("0.3", "0", "0"), v("0.2", "0", "0"), v("50", "0", "0")];
        let r = merge_nearest(&doc, &sel, MergeTo::Vertex, 1.0, &FixedTargets::default(), PR);
        assert_eq!(r.moved[&v("0.3", "0", "0")], v("0", "0", "0"));
        assert_eq!(r.moved[&v("0.2", "0", "0")], v("0", "0", "0"));
        // (50,0,0) has (60,0,0) ten away: beyond the 1 LDU limit.
        assert_eq!(r.stayed, 1);
        assert_eq!(run(text, &r.edits), "2 24 0 0 0 10 0 0\n2 24 0 0 0 0 0 0\n2 24 50 0 0 60 0 0\n");
        // With no limit it reaches.
        let r = merge_nearest(&doc, &sel[2..], MergeTo::Vertex, 0.0, &FixedTargets::default(), PR);
        assert_eq!(r.moved[&v("50", "0", "0")], v("60", "0", "0"));
    }

    #[test]
    fn nearest_vertex_can_be_a_subfiles() {
        let text = "2 24 0.5 0 0 9 0 0\n";
        let doc = Document::parse(text);
        let fixed = FixedTargets { verts: vec![[1.0, 0.0, 0.0]], ..Default::default() };
        let r = merge_nearest(&doc, &[v("0.5", "0", "0")], MergeTo::Vertex, 1.0, &fixed, PR);
        assert_eq!(run(text, &r.edits), "2 24 1 0 0 9 0 0\n");
        // A subfile's vertex that is selected never moves.
        let r = merge_nearest(&doc, &[v("1", "0", "0")], MergeTo::Vertex, 1.0, &fixed, PR);
        assert!(r.edits.is_empty());
    }

    #[test]
    fn nearest_edge_without_split() {
        // A triangle, and a loose edge line ending near its bottom side.
        let text = "3 16 0 0 0 10 0 0 0 10 0\n2 24 4 -0.5 0 4 -5 0\n";
        let doc = Document::parse(text);
        let r = merge_nearest(&doc, &[v("4", "-0.5", "0")], MergeTo::Edge { split: false }, 1.0, &FixedTargets::default(), PR);
        assert_eq!(r.split, 0);
        assert_eq!(run(text, &r.edits), "3 16 0 0 0 10 0 0 0 10 0\n2 24 4 0 0 4 -5 0\n");
    }

    #[test]
    fn nearest_edge_with_split_splits_faces_and_lines() {
        let text = "3 16 0 0 0 10 0 0 0 10 0\n4 16 10 0 0 0 0 0 0 -10 0 10 -10 0\n2 24 0 0 0 10 0 0\n5 24 0 0 0 10 0 0 0 5 0 0 -5 0\n2 24 4 0.5 5 4 5 5\n";
        let doc = Document::parse(text);
        let r = merge_nearest(&doc, &[v("4", "0.5", "5")], MergeTo::Edge { split: true }, 10.0, &FixedTargets::default(), PR);
        assert_eq!(r.split, 4);
        assert_eq!(
            run(text, &r.edits),
            "3 16 0 0 0 4 0 0 0 10 0\n3 16 4 0 0 10 0 0 0 10 0\n\
             4 16 10 0 0 4 0 0 0 -10 0 10 -10 0\n3 16 4 0 0 0 0 0 0 -10 0\n\
             2 24 0 0 0 4 0 0\n2 24 4 0 0 10 0 0\n\
             5 24 0 0 0 4 0 0 0 5 0 0 -5 0\n5 24 4 0 0 10 0 0 0 5 0 0 -5 0\n\
             2 24 4 0 0 4 5 5\n"
        );
    }

    #[test]
    fn split_is_skipped_at_an_end_point() {
        let text = "3 16 0 0 0 10 0 0 0 10 0\n2 24 -0.5 -0.5 0 -5 -5 0\n";
        let doc = Document::parse(text);
        let r = merge_nearest(&doc, &[v("-0.5", "-0.5", "0")], MergeTo::Edge { split: true }, 1.0, &FixedTargets::default(), PR);
        assert_eq!(r.split, 0);
        assert_eq!(run(text, &r.edits), "3 16 0 0 0 10 0 0 0 10 0\n2 24 0 0 0 -5 -5 0\n");
    }

    #[test]
    fn edges_that_use_the_selection_are_not_targets() {
        // The only edge near (0,0,0) is the one it ends; nothing else in reach.
        let text = "2 24 0 0 0 10 0 0\n";
        let doc = Document::parse(text);
        let r = merge_nearest(&doc, &[v("0", "0", "0")], MergeTo::Edge { split: false }, 1.0, &FixedTargets::default(), PR);
        assert!(r.edits.is_empty());
        assert_eq!(r.stayed, 1);
    }

    #[test]
    fn nearest_face_projects_onto_it() {
        let text = "4 16 0 0 0 10 0 0 10 0 10 0 0 10\n2 24 3 -0.75 4 3 -5 4\n";
        let doc = Document::parse(text);
        let r = merge_nearest(&doc, &[v("3", "-0.75", "4")], MergeTo::Face, 1.0, &FixedTargets::default(), PR);
        assert_eq!(run(text, &r.edits), "4 16 0 0 0 10 0 0 10 0 10 0 0 10\n2 24 3 0 4 3 -5 4\n");
        // A subfile's face counts too.
        let text = "2 24 3 -0.75 4 3 -5 4\n";
        let fixed = FixedTargets { tris: vec![[[0.0, -1.0, 0.0], [10.0, -1.0, 0.0], [0.0, -1.0, 10.0]]], ..Default::default() };
        let r = merge_nearest(&Document::parse(text), &[v("3", "-0.75", "4")], MergeTo::Face, 1.0, &fixed, PR);
        assert_eq!(run(text, &r.edits), "2 24 3 -1 4 3 -5 4\n");
    }

    #[test]
    fn closest_point_on_a_triangle() {
        let t = [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 0.0]];
        assert_eq!(closest_on_triangle([2.0, 3.0, 5.0], t), [2.0, 3.0, 0.0]);
        assert_eq!(closest_on_triangle([-3.0, -3.0, 1.0], t), [0.0, 0.0, 0.0]);
        assert_eq!(closest_on_triangle([5.0, -2.0, 0.0], t), [5.0, 0.0, 0.0]);
        assert_eq!(closest_on_triangle([10.0, 10.0, 0.0], t), [5.0, 5.0, 0.0]);
    }
}
