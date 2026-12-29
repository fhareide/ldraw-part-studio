//! Tools that build or restructure geometry: Isecalc, Ytruder, PathTruder,
//! Lines2Pattern, mesh reducer, quad splitting, inlining, subfiles and the
//! symmetry splitter.
//!
//! Like the tools in [`crate::tools`], each reads the document and returns
//! text edits plus a summary, so it previews, applies and undoes like any
//! other edit. Existing vertices are kept exactly; only new points are rounded.

use crate::decimal::Dec;
use crate::edit::{invert_line, with_inverts};
use crate::geometry::{V3, cross, dot, len, sub};
use crate::model::{Document, Kind, Line, SubfileRef, TextEdit, Vertex, format_kind};
use crate::round::{Precision, round_vertex};
use crate::tools::{EdgerOptions, RectifierOptions, Surroundings, ToolResult, crossings_around, edger, face_crossings, insert_point, new_vertex, rectify};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

type QKey = [i64; 3];

fn qkey(p: V3) -> QKey {
    p.map(|v| (v * 1000.0).round() as i64)
}

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(a: V3, s: f64) -> V3 {
    a.map(|x| x * s)
}

fn norm(a: V3) -> V3 {
    let l = len(a).max(1e-300);
    a.map(|x| x / l)
}

fn same(a: V3, b: V3) -> bool {
    qkey(a) == qkey(b)
}

/// Insert `lines` at `at`, then let the edger add the edge and conditional
/// lines the new faces need (against everything already in the file). One
/// edit, so it is one undo step.
fn insert_with_edges(doc: &Document, at: usize, lines: Vec<String>, edges: Option<EdgerOptions>, p: Precision) -> (TextEdit, usize) {
    let n = lines.len();
    let Some(opts) = edges.filter(|_| n > 0) else {
        return (TextEdit { line: at, remove: 0, insert: lines }, 0);
    };
    let mut d2 = doc.clone();
    d2.apply(&[TextEdit { line: at, remove: 0, insert: lines.clone() }]);
    let scope: BTreeSet<usize> = (at..at + n).collect();
    let r = edger(&d2, Some(&scope), Surroundings::default(), opts, p);
    let before = d2.lines.len();
    d2.apply(&r.edits);
    let added = d2.lines.len() - before;
    let all: Vec<String> = d2.lines[at..at + n + added].iter().map(|l| l.raw.clone()).collect();
    (TextEdit { line: at, remove: 0, insert: all }, added)
}

fn polygon(colour: &str, pts: &[V3], p: Precision) -> Option<String> {
    let mut v: Vec<V3> = vec![];
    for &q in pts {
        if !v.iter().any(|w| same(*w, q)) {
            v.push(q);
        }
    }
    let vx: Vec<Vertex> = v.iter().map(|q| new_vertex(*q, p.coords)).collect();
    match vx.as_slice() {
        [a, b, c] => Some(format_kind(colour, &Kind::Tri([*a, *b, *c]))),
        [a, b, c, d] => Some(format_kind(colour, &Kind::Quad([*a, *b, *c, *d]))),
        _ => None,
    }
}

// ---------------------------------------------------------------- isecalc

/// Edge lines where the selected faces pass through each other, other faces
/// or the faces of subfiles (`around`), without cutting anything (LDPE's
/// Isecalc). When selected faces cross each other, only those crossings count:
/// both sides were picked, so other faces are not meant. Edge lines that are
/// there already are not added again.
pub fn isecalc(doc: &Document, selected: &BTreeSet<usize>, around: Surroundings, p: Precision) -> ToolResult {
    if !selected.iter().any(|&i| matches!(doc.lines.get(i).map(|l| &l.kind), Some(Kind::Tri(_) | Kind::Quad(_)))) {
        let summary = "Isecalc: select a triangle or quad of this file; it is checked against all others, also those in subfiles";
        return ToolResult { edits: vec![], summary: summary.into() };
    }
    let key = |a: V3, b: V3| if qkey(a) <= qkey(b) { (qkey(a), qkey(b)) } else { (qkey(b), qkey(a)) };
    let own = doc.lines.iter().filter_map(|l| match &l.kind {
        Kind::Line([a, b]) => Some(key(a.f(), b.f())),
        _ => None,
    });
    let mut seen: HashSet<(QKey, QKey)> = own.chain(around.lines.iter().map(|s| key(s[0], s[1]))).collect();
    let mut lines = vec![];
    let mut crossings = face_crossings(doc, selected);
    let among = crossings.iter().any(|(_, b, _)| selected.contains(b));
    if among {
        crossings.retain(|(_, b, _)| selected.contains(b));
    }
    let others = if among { vec![] } else { crossings_around(doc, selected, around.faces) };
    for s in crossings.into_iter().map(|(_, _, s)| s).chain(others) {
        let v = s.map(|q| new_vertex(q, p.coords));
        // One too short for the decimals would be a line to the same point.
        if v[0] != v[1] && seen.insert(key(v[0].f(), v[1].f())) {
            lines.push(format_kind("24", &Kind::Line(v)));
        }
    }
    let n = lines.len();
    let edits = if n == 0 { vec![] } else { vec![TextEdit { line: insert_point(doc, Some(selected)), remove: 0, insert: lines }] };
    ToolResult { edits, summary: format!("Isecalc: added {n} edge line(s) where {} cross", if among { "the selected faces" } else { "faces" }) }
}

// ---------------------------------------------------------------- ytruder

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum YtruderMode {
    /// Move along the axis by this much.
    Distance(f64),
    /// Down (or up) the axis to the plane where it has this value.
    ToPlane(f64),
    /// To the mirror image across the plane where the axis has this value.
    Mirror(f64),
}

#[derive(Clone, Copy, Debug)]
pub struct YtruderOptions {
    pub axis: usize,
    pub mode: YtruderMode,
    /// Add edge and conditional lines with the edger.
    pub edges: Option<EdgerOptions>,
}

/// Extrude the selected edge lines into faces along X, Y or Z (LDPE's Ytruder).
pub fn ytruder(doc: &Document, selected: &BTreeSet<usize>, opts: YtruderOptions, p: Precision) -> ToolResult {
    let k = opts.axis.min(2);
    let to = |q: V3| -> V3 {
        let mut r = q;
        r[k] = match opts.mode {
            YtruderMode::Distance(d) => q[k] + d,
            YtruderMode::ToPlane(v) => v,
            YtruderMode::Mirror(v) => 2.0 * v - q[k],
        };
        r
    };
    let mut lines = vec![];
    for &i in selected {
        if let Some(Line { kind: Kind::Line([a, b]), .. }) = doc.lines.get(i) {
            let (a, b) = (a.f(), b.f());
            if let Some(t) = polygon("16", &[a, b, to(b), to(a)], p) {
                lines.push(t);
            }
        }
    }
    if lines.is_empty() {
        return ToolResult { edits: vec![], summary: "Ytruder: select edge lines (type 2) to extrude".into() };
    }
    let n = lines.len();
    let (edit, e) = insert_with_edges(doc, insert_point(doc, Some(selected)), lines, opts.edges, p);
    ToolResult { edits: vec![edit], summary: format!("Ytruder: {n} face(s), {e} edge or conditional line(s)") }
}

// ---------------------------------------------------------------- chains

/// Join edge lines into chains of points, in order. Closed chains end on
/// their first point again.
pub fn chains(segs: &[[V3; 2]]) -> Vec<Vec<V3>> {
    let mut at: HashMap<QKey, Vec<usize>> = HashMap::new();
    for (i, s) in segs.iter().enumerate() {
        at.entry(qkey(s[0])).or_default().push(i);
        at.entry(qkey(s[1])).or_default().push(i);
    }
    let mut used = vec![false; segs.len()];
    let mut out = vec![];
    // Start at loose ends first, so open chains come out whole.
    let mut starts: Vec<usize> = (0..segs.len()).collect();
    starts.sort_by_key(|&i| !(at[&qkey(segs[i][0])].len() == 1 || at[&qkey(segs[i][1])].len() == 1));
    for s in starts {
        if used[s] {
            continue;
        }
        used[s] = true;
        let (a, b) = if at[&qkey(segs[s][1])].len() == 1 { (segs[s][1], segs[s][0]) } else { (segs[s][0], segs[s][1]) };
        let mut chain = vec![a, b];
        loop {
            let end = *chain.last().unwrap();
            let Some(&j) = at[&qkey(end)].iter().find(|&&j| !used[j]) else { break };
            used[j] = true;
            let next = if same(segs[j][0], end) { segs[j][1] } else { segs[j][0] };
            chain.push(next);
            if same(next, chain[0]) {
                break;
            }
        }
        out.push(chain);
    }
    out
}

fn selected_segments(doc: &Document, selected: &BTreeSet<usize>) -> Vec<[V3; 2]> {
    selected
        .iter()
        .filter_map(|&i| match doc.lines.get(i).map(|l| &l.kind) {
            Some(Kind::Line([a, b])) => Some([a.f(), b.f()]),
            _ => None,
        })
        .collect()
}

// ---------------------------------------------------------------- pathtruder

/// The smallest rotation taking unit vector `a` to unit vector `b`, as a 3x3
/// row-major matrix.
fn rotation_between(a: V3, b: V3) -> [[f64; 3]; 3] {
    let v = cross(a, b);
    let c = dot(a, b);
    if c < -1.0 + 1e-9 {
        // Opposite: half a turn about any axis square to `a`.
        let ax = norm(if a[0].abs() < 0.9 { cross(a, [1.0, 0.0, 0.0]) } else { cross(a, [0.0, 1.0, 0.0]) });
        let m = |i: usize, j: usize| 2.0 * ax[i] * ax[j] - if i == j { 1.0 } else { 0.0 };
        return [[m(0, 0), m(0, 1), m(0, 2)], [m(1, 0), m(1, 1), m(1, 2)], [m(2, 0), m(2, 1), m(2, 2)]];
    }
    let k = 1.0 / (1.0 + c);
    [
        [c + v[0] * v[0] * k, v[0] * v[1] * k - v[2], v[0] * v[2] * k + v[1]],
        [v[1] * v[0] * k + v[2], c + v[1] * v[1] * k, v[1] * v[2] * k - v[0]],
        [v[2] * v[0] * k - v[1], v[2] * v[1] * k + v[0], c + v[2] * v[2] * k],
    ]
}

fn mul(m: &[[f64; 3]; 3], v: V3) -> V3 {
    [dot(m[0], v), dot(m[1], v), dot(m[2], v)]
}

fn mat_mul(a: &[[f64; 3]; 3], b: &[[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut r = [[0.0; 3]; 3];
    for (i, row) in r.iter_mut().enumerate() {
        for (j, cell) in row.iter_mut().enumerate() {
            *cell = (0..3).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    r
}

/// Sweep a profile along a path (LDPE's PathTruder). The profile is a chain
/// of edge lines drawn where the path starts; the path is a chain of edge
/// lines. Corners get mitred joints, so the profile keeps its size.
pub fn pathtruder(
    doc: &Document,
    profile: &BTreeSet<usize>,
    path_sel: &BTreeSet<usize>,
    edges: Option<EdgerOptions>,
    p: Precision,
) -> Result<ToolResult, String> {
    let prof = chains(&selected_segments(doc, profile));
    let paths = chains(&selected_segments(doc, path_sel));
    let [prof] = prof.as_slice() else { return Err("The profile must be one chain of edge lines".into()) };
    let [path] = paths.as_slice() else { return Err("The path must be one chain of edge lines".into()) };
    // Start the path at the end nearest the profile.
    let pc = scale(prof.iter().fold([0.0; 3], |a, q| add(a, *q)), 1.0 / prof.len() as f64);
    let mut path = path.clone();
    if len(sub(*path.last().unwrap(), pc)) < len(sub(path[0], pc)) {
        path.reverse();
    }
    let m = path.len() - 1;
    let closed = same(path[0], path[m]);
    let t: Vec<V3> = (0..m).map(|j| norm(sub(path[j + 1], path[j]))).collect();
    // Rotation of each segment's profile: the smallest turn from the last.
    let mut rot = vec![rotation_between(t[0], t[0])];
    for j in 1..m {
        let r = mat_mul(&rotation_between(t[j - 1], t[j]), &rot[j - 1]);
        rot.push(r);
    }
    // The plane each ring lies in: square to the path at open ends, halfway
    // between the segments at corners.
    let miter = |i: usize| -> V3 {
        let before = if i > 0 {
            Some(t[i - 1])
        } else if closed {
            Some(t[m - 1])
        } else {
            None
        };
        let after = if i < m {
            Some(t[i])
        } else if closed {
            Some(t[0])
        } else {
            None
        };
        match (before, after) {
            (Some(a), Some(b)) => norm(add(a, b)),
            (Some(a), None) | (None, Some(a)) => a,
            (None, None) => [0.0, 1.0, 0.0],
        }
    };
    // Ring at path point i, as reached by segment j: the profile offset turned
    // with the segment, moved along it onto the ring's plane.
    let ring = |i: usize, j: usize| -> Vec<V3> {
        let n = miter(i);
        prof.iter()
            .map(|q| {
                let o = mul(&rot[j], sub(*q, path[0]));
                // The profile is drawn in the first ring's plane already.
                let start = add(path[i], o);
                let denom = dot(n, t[j]);
                let s = if denom.abs() < 1e-9 { 0.0 } else { -dot(n, sub(start, path[i])) / denom };
                add(start, scale(t[j], s))
            })
            .collect()
    };
    let mut lines = vec![];
    for j in 0..m {
        let (a, b) = (ring(j, j), ring(j + 1, j));
        for k in 0..prof.len() - 1 {
            if let Some(l) = polygon("16", &[a[k], a[k + 1], b[k + 1], b[k]], p) {
                lines.push(l);
            }
        }
    }
    let n = lines.len();
    let both: BTreeSet<usize> = profile.union(path_sel).copied().collect();
    let (edit, e) = insert_with_edges(doc, insert_point(doc, Some(&both)), lines, edges, p);
    Ok(ToolResult { edits: vec![edit], summary: format!("PathTruder: {n} face(s) along {m} segment(s), {e} edge or conditional line(s)") })
}

// ---------------------------------------------------------------- lines2pattern

fn area2(poly: &[[f64; 2]]) -> f64 {
    let n = poly.len();
    (0..n).map(|i| poly[i][0] * poly[(i + 1) % n][1] - poly[(i + 1) % n][0] * poly[i][1]).sum::<f64>() / 2.0
}

fn cross2(o: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
}

fn in_tri(p: [f64; 2], a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> bool {
    let (d1, d2, d3) = (cross2(a, b, p), cross2(b, c, p), cross2(c, a, p));
    d1 >= -1e-12 && d2 >= -1e-12 && d3 >= -1e-12
}

fn segments_cross(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> bool {
    let (d1, d2) = (cross2(a, b, c), cross2(a, b, d));
    let (d3, d4) = (cross2(c, d, a), cross2(c, d, b));
    d1 * d2 < -1e-12 && d3 * d4 < -1e-12
}

/// Triangulate polygons with holes in 2D. `rings[0]` is the outline
/// (counter-clockwise), the rest are holes (clockwise). Returns triangles as
/// indices into the rings, flattened in order.
fn triangulate(rings: &[Vec<[f64; 2]>]) -> Option<Vec<[usize; 3]>> {
    let mut offset = vec![0];
    for r in rings {
        offset.push(offset.last().unwrap() + r.len());
    }
    let pts: Vec<[f64; 2]> = rings.iter().flatten().copied().collect();
    let mut poly: Vec<usize> = (0..rings[0].len()).collect();
    // Bridge holes into the outline, rightmost hole first.
    let mut holes: Vec<usize> = (1..rings.len()).collect();
    holes.sort_by(|&a, &b| {
        let mx = |h: usize| rings[h].iter().map(|p| p[0]).fold(f64::MIN, f64::max);
        mx(b).partial_cmp(&mx(a)).unwrap()
    });
    for h in holes {
        let hole: Vec<usize> = (offset[h]..offset[h + 1]).collect();
        let mi = (0..hole.len()).max_by(|&a, &b| pts[hole[a]][0].partial_cmp(&pts[hole[b]][0]).unwrap())?;
        let m = pts[hole[mi]];
        // Every edge so far (outline with bridges, and all holes) blocks a bridge.
        let mut blockers: Vec<(usize, usize)> = (0..poly.len()).map(|i| (poly[i], poly[(i + 1) % poly.len()])).collect();
        for g in 1..rings.len() {
            for i in offset[g]..offset[g + 1] {
                let j = if i + 1 == offset[g + 1] { offset[g] } else { i + 1 };
                blockers.push((i, j));
            }
        }
        let visible = |pi: usize| {
            let p = pts[poly[pi]];
            !blockers
                .iter()
                .any(|&(a, b)| a != poly[pi] && b != poly[pi] && a != hole[mi] && b != hole[mi] && segments_cross(m, p, pts[a], pts[b]))
        };
        let best = (0..poly.len()).filter(|&i| visible(i)).min_by(|&a, &b| {
            let d = |i: usize| {
                let p = pts[poly[i]];
                (p[0] - m[0]).powi(2) + (p[1] - m[1]).powi(2)
            };
            d(a).partial_cmp(&d(b)).unwrap()
        })?;
        let mut merged = poly[..=best].to_vec();
        for k in 0..=hole.len() {
            merged.push(hole[(mi + k) % hole.len()]);
        }
        merged.extend_from_slice(&poly[best..]);
        poly = merged;
    }
    // Ear clipping.
    let mut tris = vec![];
    let mut guard = 0;
    while poly.len() > 3 && guard < 100_000 {
        guard += 1;
        let n = poly.len();
        let mut clipped = false;
        for i in 0..n {
            let (ia, ib, ic) = (poly[(i + n - 1) % n], poly[i], poly[(i + 1) % n]);
            let (a, b, c) = (pts[ia], pts[ib], pts[ic]);
            if cross2(a, b, c) <= 1e-12 {
                continue; // reflex or straight
            }
            let blocked =
                poly.iter().any(|&q| q != ia && q != ib && q != ic && pts[q] != a && pts[q] != b && pts[q] != c && in_tri(pts[q], a, b, c));
            if !blocked {
                tris.push([ia, ib, ic]);
                poly.remove(i);
                clipped = true;
                break;
            }
        }
        if !clipped {
            return None;
        }
    }
    if poly.len() == 3 {
        tris.push([poly[0], poly[1], poly[2]]);
    }
    Some(tris)
}

/// Fill closed outlines of edge lines with faces (LDPE's Lines2Pattern).
/// Outlines inside the biggest one are holes. All outlines must lie in one
/// plane. With `quads`, flat triangle pairs are joined into quads.
pub fn lines_to_pattern(doc: &Document, selected: &BTreeSet<usize>, colour: &str, quads: bool) -> Result<ToolResult, String> {
    // Keep the original vertices exactly.
    let mut exact: HashMap<QKey, Vertex> = HashMap::new();
    for &i in selected {
        if let Some(Kind::Line(v)) = doc.lines.get(i).map(|l| &l.kind) {
            for x in v {
                exact.insert(qkey(x.f()), *x);
            }
        }
    }
    let loops: Vec<Vec<V3>> = chains(&selected_segments(doc, selected));
    if loops.is_empty() {
        return Err("Select the edge lines of a closed outline".into());
    }
    if loops.iter().any(|c| c.len() < 4 || !same(c[0], *c.last().unwrap())) {
        return Err("Every outline must be closed (each corner shared by two lines)".into());
    }
    let loops: Vec<Vec<V3>> = loops
        .into_iter()
        .map(|mut c| {
            c.pop();
            c
        })
        .collect();
    // The plane: Newell normal of the biggest outline.
    let newell = |c: &[V3]| {
        let mut n = [0.0; 3];
        for i in 0..c.len() {
            let (a, b) = (c[i], c[(i + 1) % c.len()]);
            n[0] += (a[1] - b[1]) * (a[2] + b[2]);
            n[1] += (a[2] - b[2]) * (a[0] + b[0]);
            n[2] += (a[0] - b[0]) * (a[1] + b[1]);
        }
        n
    };
    let big = (0..loops.len()).max_by(|&a, &b| len(newell(&loops[a])).partial_cmp(&len(newell(&loops[b]))).unwrap()).unwrap();
    let n = norm(newell(&loops[big]));
    let origin = loops[big][0];
    for q in loops.iter().flatten() {
        if dot(sub(*q, origin), n).abs() > 0.01 {
            return Err("The outlines are not in one plane".into());
        }
    }
    let u = norm(if n[0].abs() < 0.9 { cross(n, [1.0, 0.0, 0.0]) } else { cross(n, [0.0, 1.0, 0.0]) });
    let v = cross(n, u);
    let flat = |q: V3| [dot(sub(q, origin), u), dot(sub(q, origin), v)];
    let mut rings3: Vec<Vec<V3>> = vec![loops[big].clone()];
    rings3.extend(loops.iter().enumerate().filter(|(i, _)| *i != big).map(|(_, c)| c.clone()));
    let mut rings: Vec<Vec<[f64; 2]>> = rings3.iter().map(|c| c.iter().map(|q| flat(*q)).collect()).collect();
    // Outline counter-clockwise, holes clockwise.
    for (i, r) in rings.iter_mut().enumerate() {
        let ccw = area2(r) > 0.0;
        if (i == 0) != ccw {
            r.reverse();
            rings3[i].reverse();
        }
    }
    let tris = triangulate(&rings).ok_or("Could not fill the outline: do the lines cross each other?")?;
    let pts: Vec<Vertex> = rings3.iter().flatten().map(|q| exact.get(&qkey(*q)).copied().unwrap_or_else(|| new_vertex(*q, 4))).collect();
    let mut lines: Vec<String> = tris.iter().map(|t| format_kind(colour, &Kind::Tri([pts[t[0]], pts[t[1]], pts[t[2]]]))).collect();
    let ntri = lines.len();
    if quads {
        let mut d = Document::parse(&lines.join("\n"));
        let r = rectify(&d, None, RectifierOptions::default());
        d.apply(&r.edits);
        lines = d.lines.iter().filter(|l| l.kind.is_geometry()).map(|l| l.raw.clone()).collect();
    }
    let summary = format!("Lines2Pattern: {} face(s) from {ntri} triangle(s), {} hole(s)", lines.len(), rings.len() - 1);
    Ok(ToolResult { edits: vec![TextEdit { line: insert_point(doc, Some(selected)), remove: 0, insert: lines }], summary })
}

// ---------------------------------------------------------------- quads and triangles

/// Split each selected quad into two triangles along its shorter diagonal.
pub fn split_quads(doc: &Document, selected: &BTreeSet<usize>) -> ToolResult {
    let mut edits = vec![];
    for &i in selected {
        let Some(l) = doc.lines.get(i) else { continue };
        let Kind::Quad(q) = &l.kind else { continue };
        let f = q.map(|v| v.f());
        let (a, b) = if len(sub(f[0], f[2])) <= len(sub(f[1], f[3])) { ([0, 1, 2], [2, 3, 0]) } else { ([1, 2, 3], [3, 0, 1]) };
        let tri = |k: [usize; 3]| format_kind(&l.colour_raw, &Kind::Tri(k.map(|j| q[j])));
        edits.push(TextEdit::replace_many(i, vec![tri(a), tri(b)]));
    }
    let n = edits.len();
    ToolResult { edits, summary: format!("Split {n} quad(s) into triangles") }
}

// ---------------------------------------------------------------- mesh reducer

/// Remove vertices inside flat areas of triangles of one colour by moving
/// each onto a neighbour, as long as no triangle turns over or gets too thin.
/// Vertices on edge or conditional lines, on quads and on open borders stay.
pub fn reduce_mesh(doc: &Document, scope: Option<&BTreeSet<usize>>, flat_deg: f64) -> ToolResult {
    let in_scope = |i: usize| scope.is_none_or(|s| s.contains(&i));
    let mut tris: HashMap<usize, [Vertex; 3]> = HashMap::new();
    let mut pinned: HashSet<Vertex> = HashSet::new();
    for (i, l) in doc.lines.iter().enumerate() {
        match &l.kind {
            Kind::Tri(v) if in_scope(i) => {
                tris.insert(i, *v);
            }
            Kind::Line(_) | Kind::Cond(_) | Kind::Quad(_) | Kind::Tri(_) => pinned.extend(l.kind.vertices().iter().copied()),
            _ => {}
        }
    }
    let colour = |i: usize| doc.lines[i].colour_raw.as_str();
    let normal = |t: &[Vertex; 3]| -> V3 {
        let f = t.map(|v| v.f());
        cross(sub(f[1], f[0]), sub(f[2], f[0]))
    };
    let cos_flat = flat_deg.to_radians().cos();
    let mut removed = 0;
    loop {
        let mut users: HashMap<Vertex, Vec<usize>> = HashMap::new();
        for (&i, t) in &tris {
            for v in t {
                users.entry(*v).or_default().push(i);
            }
        }
        let mut touched: HashSet<usize> = HashSet::new();
        let mut changed = false;
        let mut verts: Vec<Vertex> = users.keys().copied().collect();
        verts.sort_by(|a, b| format!("{a:?}").cmp(&format!("{b:?}")));
        for v in verts {
            if pinned.contains(&v) {
                continue;
            }
            let fan = &users[&v];
            if fan.len() < 3
                || fan.iter().any(|i| touched.contains(i) || !tris.contains_key(i))
                || fan.iter().any(|&i| colour(i) != colour(fan[0]))
            {
                continue;
            }
            // Interior: every edge from v is shared by exactly two fan triangles.
            let mut edge_count: HashMap<Vertex, usize> = HashMap::new();
            for i in fan {
                for w in tris[i] {
                    if w != v {
                        *edge_count.entry(w).or_default() += 1;
                    }
                }
            }
            if edge_count.values().any(|&c| c != 2) {
                continue;
            }
            let n0 = norm(normal(&tris[&fan[0]]));
            if fan.iter().any(|i| dot(norm(normal(&tris[i])), n0) < cos_flat) {
                continue;
            }
            // Try each neighbour: the fan without the triangles that use it.
            let mut nbrs: Vec<Vertex> = edge_count.keys().copied().collect();
            nbrs.sort_by(|a, b| len(sub(a.f(), v.f())).partial_cmp(&len(sub(b.f(), v.f()))).unwrap());
            for u in nbrs {
                let new: Vec<(usize, [Vertex; 3])> =
                    fan.iter().filter(|i| !tris[i].contains(&u)).map(|&i| (i, tris[&i].map(|w| if w == v { u } else { w }))).collect();
                let ok = new.iter().all(|(i, t)| {
                    let (a, b) = (normal(t), normal(&tris[i]));
                    let f = t.map(|w| w.f());
                    len(a) > 1e-9 && dot(norm(a), norm(b)) > 0.0 && crate::geometry::min_triangle_angle(f) > 1.0
                });
                if ok {
                    for i in fan {
                        touched.insert(*i);
                        if tris[i].contains(&u) {
                            tris.remove(i);
                        }
                    }
                    for (i, t) in new {
                        tris.insert(i, t);
                    }
                    removed += 1;
                    changed = true;
                    break;
                }
            }
        }
        if !changed {
            break;
        }
    }
    let mut edits = vec![];
    let mut faces = 0;
    for (i, l) in doc.lines.iter().enumerate() {
        if let Kind::Tri(old) = &l.kind
            && in_scope(i)
        {
            match tris.get(&i) {
                None => {
                    edits.push(TextEdit::delete(i));
                    faces += 1;
                }
                Some(t) if t != old => edits.push(TextEdit::replace(i, format_kind(&l.colour_raw, &Kind::Tri(*t)))),
                _ => {}
            }
        }
    }
    edits.reverse();
    ToolResult { edits, summary: format!("Mesh reducer: removed {removed} vertex(es) and {faces} triangle(s)") }
}

// ---------------------------------------------------------------- inline

/// A matrix and position, `p' = m p + t`.
#[derive(Clone, Copy, Debug)]
struct Xf {
    m: [f64; 9],
    t: V3,
}

impl Xf {
    fn of(r: &SubfileRef) -> Xf {
        Xf { m: r.mat_f(), t: r.pos.f() }
    }
    fn apply(&self, p: V3) -> V3 {
        let m = self.m;
        [
            m[0] * p[0] + m[1] * p[1] + m[2] * p[2] + self.t[0],
            m[3] * p[0] + m[4] * p[1] + m[5] * p[2] + self.t[1],
            m[6] * p[0] + m[7] * p[1] + m[8] * p[2] + self.t[2],
        ]
    }
    fn then(&self, inner: &Xf) -> Xf {
        let (a, b) = (self.m, inner.m);
        let mut m = [0.0; 9];
        for i in 0..3 {
            for j in 0..3 {
                m[i * 3 + j] = (0..3).map(|k| a[i * 3 + k] * b[k * 3 + j]).sum();
            }
        }
        Xf { m, t: self.apply(inner.t) }
    }
    fn det(&self) -> f64 {
        let [a, b, c, d, e, f, g, h, i] = self.m;
        a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g)
    }
}

fn dec(v: f64, places: u32) -> Dec {
    Dec::from_f64(v, places).unwrap_or(Dec::ZERO)
}

/// The geometry of `sub` placed by `r`, as lines for the parent file: colour
/// 16 becomes the reference's colour, windings are reversed where the
/// placement mirrors (or `0 BFC INVERTNEXT` asks for it), and comments and
/// header lines are left out. Subfile references inside stay references.
pub fn inline_lines(r: &SubfileRef, colour: &str, invert: bool, sub: &Document, p: Precision) -> Vec<String> {
    let xf = Xf::of(r);
    let turned = (xf.det() < 0.0) != invert;
    // A file wound clockwise comes out counter-clockwise, as parts are.
    let mut flip_all = turned;
    let mut out = vec![];
    let mut invert_next = false;
    let pick = |c: &str| if c == "16" { colour.to_string() } else { c.to_string() };
    let v = |q: &Vertex| {
        let f = xf.apply(q.f());
        Vertex::new(dec(f[0], p.coords), dec(f[1], p.coords), dec(f[2], p.coords))
    };
    for l in &sub.lines {
        let inv = std::mem::take(&mut invert_next);
        match &l.kind {
            Kind::Comment(_) => {
                if let Some(("BFC", rest)) = l.kind.meta() {
                    for w in rest.split_whitespace() {
                        match w {
                            "INVERTNEXT" => invert_next = true,
                            "CW" => flip_all = !turned,
                            "CCW" => flip_all = turned,
                            _ => {}
                        }
                    }
                }
            }
            Kind::Ref(inner) => {
                let x = xf.then(&Xf::of(inner));
                let mut text = format!("1 {}", pick(&l.colour_raw));
                for c in x.t {
                    text += &format!(" {}", dec(c, p.coords));
                }
                for c in x.m {
                    text += &format!(" {}", dec(c, p.matrix));
                }
                text += &format!(" {}", inner.file);
                if inv {
                    out.push("0 BFC INVERTNEXT".into());
                }
                out.push(text);
            }
            Kind::Line(q) => out.push(format_kind(&pick(&l.colour_raw), &Kind::Line(q.map(|x| v(&x))))),
            Kind::Cond(q) => out.push(format_kind(&pick(&l.colour_raw), &Kind::Cond(q.map(|x| v(&x))))),
            Kind::Tri(q) => {
                let mut t = q.map(|x| v(&x));
                if flip_all {
                    t.swap(1, 2);
                }
                out.push(format_kind(&pick(&l.colour_raw), &Kind::Tri(t)));
            }
            Kind::Quad(q) => {
                let mut t = q.map(|x| v(&x));
                if flip_all {
                    t.swap(1, 3);
                }
                out.push(format_kind(&pick(&l.colour_raw), &Kind::Quad(t)));
            }
            Kind::Helper(q) => out.push(format_kind("", &Kind::Helper(q.map(|x| v(&x))))),
            Kind::Empty | Kind::Invalid(_) => {}
        }
    }
    out
}

/// Everything the subfile on line `at` of `doc` draws, at any depth, as lines
/// for `doc`: placed, coloured and wound as [`inline_lines`] does, with no
/// references left. `file` finds a subfile by the name in its line.
pub fn drawn_lines(doc: &Document, at: usize, file: &mut dyn FnMut(&str) -> Option<Rc<Document>>, p: Precision) -> Vec<Line> {
    fn expand(doc: &Document, at: usize, file: &mut dyn FnMut(&str) -> Option<Rc<Document>>, depth: u32, out: &mut Vec<Line>) {
        // Rounded only at the end, not at every depth.
        const FINE: Precision = Precision { coords: 14, matrix: 14 };
        let Some(Line { kind: Kind::Ref(r), colour_raw, .. }) = doc.lines.get(at) else { return };
        let Some(sub) = file(&r.file).filter(|_| depth < 30) else { return };
        let invert = at > 0 && matches!(doc.lines[at - 1].kind.meta(), Some(("BFC", rest)) if rest.contains("INVERTNEXT"));
        let inside = Document::parse(&inline_lines(r, colour_raw, invert, &sub, FINE).join("\n"));
        for (i, l) in inside.lines.iter().enumerate() {
            match &l.kind {
                Kind::Ref(_) => expand(&inside, i, file, depth + 1, out),
                k if k.is_geometry() => out.push(l.clone()),
                _ => {}
            }
        }
    }
    let mut out = vec![];
    expand(doc, at, file, 0, &mut out);
    for l in &mut out {
        let v = |q: &Vertex| round_vertex(q, p.coords, [true; 3]);
        let kind = match &l.kind {
            Kind::Line(q) => Kind::Line(q.map(|x| v(&x))),
            Kind::Cond(q) => Kind::Cond(q.map(|x| v(&x))),
            Kind::Tri(q) => Kind::Tri(q.map(|x| v(&x))),
            Kind::Quad(q) => Kind::Quad(q.map(|x| v(&x))),
            _ => continue,
        };
        *l = Line::parse(&format_kind(&l.colour_raw, &kind));
    }
    out
}

// ---------------------------------------------------------------- subfiles

/// The text of a new subpart holding `lines`, with a header.
pub fn subfile_text(name: &str, description: &str, author: &str, license: &str, lines: &[String]) -> String {
    let mut out = vec![
        format!("0 ~{description}"),
        format!("0 Name: {name}"),
        format!("0 Author: {author}"),
        "0 !LDRAW_ORG Unofficial_Subpart".to_string(),
        format!("0 !LICENSE {license}"),
        String::new(),
        "0 BFC CERTIFY CCW".to_string(),
        String::new(),
    ];
    out.extend(lines.iter().cloned());
    out.push(String::new());
    out.join("\r\n")
}

/// Move the selected geometry into a subfile: the lines to put in it, and
/// the edits that take them out and add one reference to `name` at the top
/// of the file's body, just after the header.
pub fn extract_subfile(doc: &Document, selected: &BTreeSet<usize>, name: &str) -> (Vec<String>, Vec<TextEdit>) {
    let lines: BTreeSet<usize> = selected.iter().copied().filter(|&i| doc.lines.get(i).is_some_and(|l| l.kind.is_geometry())).collect();
    let lines = with_inverts(doc, &lines);
    let moved = lines.iter().map(|&i| doc.lines[i].raw.trim().to_string()).collect();
    let mut edits: Vec<TextEdit> = lines.iter().rev().map(|&i| TextEdit::delete(i)).collect();
    if !lines.is_empty() {
        // The header ends at the first geometry line, or at the INVERTNEXT
        // that belongs to it: before every moved line, so deleting those
        // (from the end) leaves it where it was.
        let first = crate::header::Header::read(doc).end;
        let top = invert_line(doc, first).unwrap_or(first);
        edits.push(TextEdit::insert(top, format!("1 16 0 0 0 1 0 0 0 1 0 0 0 1 {name}")));
    }
    (moved, edits)
}

// ---------------------------------------------------------------- symmetry splitter

/// The result of [`symmetry_split`].
#[derive(Clone, Debug, Default)]
pub struct SymSplit {
    /// The half that goes into the subpart.
    pub half: Vec<String>,
    pub edits: Vec<TextEdit>,
    pub summary: String,
}

fn mirror_point(p: V3, axis: usize, at: f64) -> V3 {
    let mut q = p;
    q[axis] = 2.0 * at - p[axis];
    q
}

/// A line's shape for matching mirror images: type, colour and the sorted
/// vertex keys (so winding and start do not matter).
fn shape_key(l: &Line, map: impl Fn(V3) -> V3) -> Option<(u8, String, Vec<QKey>)> {
    let t = l.kind.line_type()?;
    if !(2..=5).contains(&t) {
        return None;
    }
    let vs = l.kind.vertices();
    let n = if t == 5 { 2 } else { vs.len() };
    let mut k: Vec<QKey> = vs[..n].iter().map(|v| qkey(map(v.f()))).collect();
    k.sort();
    Some((t, l.colour_raw.clone(), k))
}

/// A subfile reference for matching mirror images: file, colour, place and
/// whether it is inverted.
fn ref_key(doc: &Document, i: usize, r: &SubfileRef, axis: usize, at: f64, mirror: bool) -> (String, String, Vec<i64>) {
    let mut pos = r.pos.f();
    let mut m = r.mat_f();
    if mirror {
        pos = mirror_point(pos, axis, at);
        for j in 0..3 {
            m[axis * 3 + j] = -m[axis * 3 + j];
        }
    }
    let mut k: Vec<i64> = pos.iter().map(|v| (v * 1000.0).round() as i64).collect();
    k.extend(m.iter().map(|v| (v * 1000.0).round() as i64));
    k.push(invert_line(doc, i).is_some() as i64);
    (r.file.to_lowercase(), doc.lines[i].colour_raw.clone(), k)
}

/// Split a part that is symmetric about the plane `axis = at` (LDPE's
/// SymSplitter, made into a subpart): lines on the positive side whose mirror
/// image is also in the file move to a subpart, both copies are replaced by
/// two references to it (one mirrored), and everything else stays.
/// Studs and other references whose names start with `stud` stay in the
/// part, because a mirrored stud would mirror its logo (article 512).
///
/// `near`: lines left over after exact matching pair up when each corner of
/// one, mirrored, is within this distance (LDU) of a corner of the other (a
/// mesh whose two halves were rounded apart); the copy then becomes the exact
/// mirror image. 0 matches exactly only.
pub fn symmetry_split(doc: &Document, axis: usize, at: f64, name: &str, near: f64) -> SymSplit {
    let side = |l: &Line| -> Option<bool> {
        let vs = l.kind.vertices();
        if vs.is_empty() {
            return None;
        }
        let d: Vec<f64> = vs.iter().map(|v| v.f()[axis] - at).collect();
        if d.iter().all(|x| *x >= -1e-4) && d.iter().any(|x| *x > 1e-4) {
            Some(true)
        } else if d.iter().all(|x| *x <= 1e-4) && d.iter().any(|x| *x < -1e-4) {
            Some(false)
        } else {
            None
        }
    };
    let mut neg_shapes: HashMap<(u8, String, Vec<QKey>), Vec<usize>> = HashMap::new();
    let mut neg_refs: HashMap<(String, String, Vec<i64>), Vec<usize>> = HashMap::new();
    for (i, l) in doc.lines.iter().enumerate() {
        match &l.kind {
            Kind::Ref(r) if r.pos.f()[axis] < at - 1e-4 => neg_refs.entry(ref_key(doc, i, r, axis, at, false)).or_default().push(i),
            _ if side(l) == Some(false) => {
                if let Some(k) = shape_key(l, |p| p) {
                    neg_shapes.entry(k).or_default().push(i);
                }
            }
            _ => {}
        }
    }
    let mut half = vec![];
    let mut remove: BTreeSet<usize> = BTreeSet::new();
    let (mut studs, mut inverts) = (0, 0);
    for (i, l) in doc.lines.iter().enumerate() {
        let partner = match &l.kind {
            Kind::Ref(r) if r.pos.f()[axis] > at + 1e-4 => {
                if r.file.to_lowercase().starts_with("stud") {
                    studs += 1;
                    continue;
                }
                neg_refs.get_mut(&ref_key(doc, i, r, axis, at, true)).and_then(|v| v.pop())
            }
            _ if side(l) == Some(true) => {
                shape_key(l, |p| mirror_point(p, axis, at)).and_then(|k| neg_shapes.get_mut(&k).and_then(|v| v.pop()))
            }
            _ => None,
        };
        if let Some(j) = partner {
            if let Some(k) = invert_line(doc, i) {
                half.push(doc.lines[k].raw.trim().to_string());
                inverts += 1;
            }
            half.push(l.raw.trim().to_string());
            remove.insert(i);
            remove.insert(j);
        }
    }
    let (near_pairs, worst) = if near > 0.0 { near_misses(doc, axis, at, near, &side, &mut half, &mut remove) } else { (0, 0.0) };
    let moved = half.len() - inverts;
    let copies = remove.len() - moved;
    let remove = with_inverts(doc, &remove);
    let mut edits: Vec<TextEdit> = remove.iter().rev().map(|&i| TextEdit::delete(i)).collect();
    if let Some(&first) = remove.iter().next() {
        let mut m = ["1", "0", "0", "0", "1", "0", "0", "0", "1"];
        let plain = format!("1 16 0 0 0 {} {name}", m.join(" "));
        m[axis * 4] = "-1";
        let mut pos = ["0", "0", "0"].map(String::from);
        pos[axis] = dec(2.0 * at, 4).to_string();
        let mirrored = format!("1 16 {} {} {name}", pos.join(" "), m.join(" "));
        edits.push(TextEdit { line: first, remove: 0, insert: vec![plain, mirrored] });
    }
    let mut summary = format!("Symmetry split: {moved} line(s) moved to {name}, {copies} mirror copies replaced");
    if near_pairs > 0 {
        summary += &format!("; {near_pairs} of the pairs were up to {} LDU off and now mirror exactly", dec(worst, 4));
    }
    if studs > 0 {
        summary += &format!("; {studs} stud(s) kept in the part");
    }
    SymSplit { half, edits, summary }
}

/// The corners of a line that count for matching (a conditional line's
/// control points do not).
fn match_corners(l: &Line) -> Vec<V3> {
    let vs = l.kind.vertices();
    let n = if l.kind.line_type() == Some(5) { 2 } else { vs.len() };
    vs[..n].iter().map(|v| v.f()).collect()
}

/// How far apart two sets of corners are when each is paired with a
/// different one of the other: the largest gap of the best pairing.
fn corner_gap(a: &[V3], b: &[V3]) -> f64 {
    fn go(a: &[V3], b: &[V3], used: &mut [bool], worst: f64, best: &mut f64) {
        if worst >= *best {
            return;
        }
        let Some((p, rest)) = a.split_first() else {
            *best = worst;
            return;
        };
        for j in 0..b.len() {
            if !used[j] {
                used[j] = true;
                go(rest, b, used, worst.max(len(sub(*p, b[j]))), best);
                used[j] = false;
            }
        }
    }
    if a.len() != b.len() {
        return f64::MAX;
    }
    let mut best = f64::MAX;
    go(a, b, &mut vec![false; b.len()], 0.0, &mut best);
    best
}

/// Pair what exact matching left, within `near`; returns how many pairs and
/// the largest gap.
fn near_misses(
    doc: &Document,
    axis: usize,
    at: f64,
    near: f64,
    side: &dyn Fn(&Line) -> Option<bool>,
    half: &mut Vec<String>,
    remove: &mut BTreeSet<usize>,
) -> (usize, f64) {
    let cell = (near * 4.0).max(1.0);
    let key = |p: V3| p.map(|v| (v / cell).floor() as i64);
    let mid = |c: &[V3]| {
        let n = c.len() as f64;
        c.iter().fold([0.0; 3], |m, p| [m[0] + p[0] / n, m[1] + p[1] / n, m[2] + p[2] / n])
    };
    let geometry = |l: &Line| matches!(l.kind.line_type(), Some(2..=5));
    let mut grid: HashMap<[i64; 3], Vec<usize>> = HashMap::new();
    for (j, l) in doc.lines.iter().enumerate() {
        if geometry(l) && !remove.contains(&j) && side(l) == Some(false) {
            grid.entry(key(mid(&match_corners(l)))).or_default().push(j);
        }
    }
    let (mut pairs, mut worst) = (0, 0.0f64);
    for (i, l) in doc.lines.iter().enumerate() {
        if !geometry(l) || remove.contains(&i) || side(l) != Some(true) {
            continue;
        }
        let mirrored: Vec<V3> = match_corners(l).into_iter().map(|p| mirror_point(p, axis, at)).collect();
        let k = key(mid(&mirrored));
        let mut best: Option<(f64, usize)> = None;
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    for &j in grid.get(&[k[0] + dx, k[1] + dy, k[2] + dz]).into_iter().flatten() {
                        let o = &doc.lines[j];
                        if remove.contains(&j) || o.kind.line_type() != l.kind.line_type() || o.colour_raw != l.colour_raw {
                            continue;
                        }
                        let gap = corner_gap(&mirrored, &match_corners(o));
                        if gap <= near && best.is_none_or(|(g, _)| gap < g) {
                            best = Some((gap, j));
                        }
                    }
                }
            }
        }
        if let Some((gap, j)) = best {
            half.push(l.raw.trim().to_string());
            remove.insert(i);
            remove.insert(j);
            pairs += 1;
            worst = worst.max(gap);
        }
    }
    // A quad on one side, the same face as two triangles on the other.
    for quads_positive in [false, true] {
        let pick = |want: u8, positive: bool| -> Vec<usize> {
            (0..doc.lines.len())
                .filter(|&i| {
                    let l = &doc.lines[i];
                    l.kind.line_type() == Some(want) && !remove.contains(&i) && side(l) == Some(positive)
                })
                .collect()
        };
        let quads = pick(4, quads_positive);
        let tris = pick(3, !quads_positive);
        // Triangles sharing a side, as the four corners they cover.
        let mut by_corner: HashMap<QKey, Vec<usize>> = HashMap::new();
        for &t in &tris {
            for p in match_corners(&doc.lines[t]) {
                by_corner.entry(qkey(p)).or_default().push(t);
            }
        }
        // By the middle of the four corners: the two triangles and their corners.
        type Twos = HashMap<[i64; 3], Vec<(usize, usize, Vec<V3>)>>;
        let mut twos: Twos = HashMap::new();
        for &a in &tris {
            let ca = match_corners(&doc.lines[a]);
            let mut seen = BTreeSet::new();
            for p in &ca {
                for &b in by_corner.get(&qkey(*p)).into_iter().flatten() {
                    if b <= a || !seen.insert(b) || doc.lines[b].colour_raw != doc.lines[a].colour_raw {
                        continue;
                    }
                    let cb = match_corners(&doc.lines[b]);
                    let ka: BTreeSet<QKey> = ca.iter().map(|p| qkey(*p)).collect();
                    let mut all = ca.clone();
                    all.extend(cb.iter().filter(|p| !ka.contains(&qkey(**p))));
                    if all.len() == 4 {
                        twos.entry(key(mid(&all))).or_default().push((a, b, all));
                    }
                }
            }
        }
        for q in quads {
            let ql = &doc.lines[q];
            // The quad mirrored onto the triangles' side.
            let c: Vec<V3> = match_corners(ql).into_iter().map(|p| mirror_point(p, axis, at)).collect();
            let k = key(mid(&c));
            let mut best: Option<(f64, usize, usize)> = None;
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        for (a, b, all) in twos.get(&[k[0] + dx, k[1] + dy, k[2] + dz]).into_iter().flatten() {
                            if remove.contains(a) || remove.contains(b) || doc.lines[*a].colour_raw != ql.colour_raw {
                                continue;
                            }
                            let gap = corner_gap(&c, all);
                            if gap <= near && best.is_none_or(|(g, _, _)| gap < g) {
                                best = Some((gap, *a, *b));
                            }
                        }
                    }
                }
            }
            if let Some((gap, a, b)) = best {
                if quads_positive {
                    half.push(ql.raw.trim().to_string());
                } else {
                    half.push(doc.lines[a].raw.trim().to_string());
                    half.push(doc.lines[b].raw.trim().to_string());
                }
                remove.extend([q, a, b]);
                pairs += 1;
                worst = worst.max(gap);
            }
        }
    }
    (pairs, worst)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str, edits: &[TextEdit]) -> String {
        let mut d = Document::parse(text);
        d.apply(edits);
        d.to_text()
    }

    #[test]
    fn isecalc_adds_lines_without_cutting() {
        let t = "4 16 -10 0 -10 -10 0 10 10 0 10 10 0 -10\n4 16 0 -5 -10 0 5 -10 0 5 10 0 -5 10\n";
        let r = isecalc(&Document::parse(t), &[1].into(), Surroundings::default(), Precision::default());
        let out = run(t, &r.edits);
        assert_eq!(out.lines().filter(|l| l.starts_with("4 ")).count(), 2, "{out}");
        assert_eq!(out.lines().filter(|l| l.starts_with("2 ")).count(), 1, "{out}");
    }

    #[test]
    fn isecalc_works_with_both_faces_selected() {
        let t = "3 16 0 -27 -42 0 -17 -39 0 -21 -27\n3 16 0 -19.6912 -30.9265 -5 -21.6912 -30.9265 4 -23.6912 -30.9265\n";
        let doc = Document::parse(t);
        for sel in [vec![0], vec![1], vec![0, 1]] {
            let r = isecalc(&doc, &sel.iter().copied().collect(), Surroundings::default(), Precision::default());
            assert!(r.summary.contains("added 1 "), "{sel:?}: {}", r.summary);
        }
    }

    /// Issue 17.
    #[test]
    fn isecalc_keeps_to_the_selected_faces_when_they_cross() {
        // Two walls through a floor and a shelf.
        let flat = |y: f64| format!("4 16 -10 {y} -10 -10 {y} 10 10 {y} 10 10 {y} -10\n");
        let wall = |x: f64| format!("4 16 {x} -5 -8 {x} 5 -8 {x} 5 8 {x} -5 8\n");
        let doc = Document::parse(&(flat(0.0) + &flat(2.0) + &wall(3.0) + &wall(6.0)));
        let below = [[[-10.0, -2.0, -10.0], [-10.0, -2.0, 10.0], [30.0, -2.0, 10.0]]];
        let around = Surroundings { faces: &below, ..Default::default() };
        let added = |sel: &[usize]| {
            let r = isecalc(&doc, &sel.iter().copied().collect(), around, Precision::default());
            r.edits.into_iter().flat_map(|e| e.insert).collect::<Vec<_>>()
        };
        assert_eq!(added(&[0, 2]), ["2 24 3 0 8 3 0 -8"], "not the shelf, nor the subfile's face");
        assert_eq!(added(&[0, 2, 3]).len(), 2);
        // Only one side selected: against everything, as before.
        assert_eq!(added(&[2]).len(), 3);
        assert_eq!(added(&[2, 3]).len(), 6);
    }

    #[test]
    fn isecalc_sees_the_faces_of_subfiles() {
        // A wall through a floor that a subfile draws as two triangles.
        let floor = [[[-10.0, 0.0, -10.0], [-10.0, 0.0, 10.0], [10.0, 0.0, 10.0]], [[-10.0, 0.0, -10.0], [10.0, 0.0, 10.0], [10.0, 0.0, -10.0]]];
        let t = "4 16 2 -5 -8 2 5 -8 2 5 8 2 -5 8\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 floor.dat\n";
        let doc = Document::parse(t);
        let p = Precision::default();
        let r = isecalc(&doc, &[0].into(), Surroundings { lines: &[], conds: &[], faces: &floor, owners: &[] }, p);
        let out = run(t, &r.edits);
        let added: Vec<&str> = out.lines().filter(|l| l.starts_with("2 ")).collect();
        assert_eq!(added, ["2 24 2 0 -8 2 0 8"], "one line, not one for each triangle");
        // Again, or where the subfile has the line: nothing.
        let r = isecalc(&Document::parse(&out), &[0].into(), Surroundings { lines: &[], conds: &[], faces: &floor, owners: &[] }, p);
        assert!(r.edits.is_empty(), "{}", r.summary);
        let r = isecalc(&doc, &[0].into(), Surroundings { lines: &[[[2.0, 0.0, 8.0], [2.0, 0.0, -8.0]]], conds: &[], faces: &floor, owners: &[] }, p);
        assert!(r.edits.is_empty(), "{}", r.summary);
        // Two floors with a gap give two lines; one above gives none.
        let apart = [[[-10.0, 0.0, -9.0], [10.0, 0.0, -9.0], [2.0, 0.0, -2.0]], [[-10.0, 0.0, 9.0], [10.0, 0.0, 9.0], [2.0, 0.0, 2.0]], floor[0].map(|[x, _, z]| [x, 50.0, z])];
        let r = isecalc(&doc, &[0].into(), Surroundings { lines: &[], conds: &[], faces: &apart, owners: &[] }, p);
        assert_eq!(r.edits.iter().map(|e| e.insert.len()).sum::<usize>(), 2, "{:?}", r.edits);
        // Only the subfile selected: say what to select.
        assert!(isecalc(&doc, &[1].into(), Surroundings { lines: &[], conds: &[], faces: &floor, owners: &[] }, p).summary.contains("select a triangle or quad"));
    }

    #[test]
    fn ytruder_extrudes_edges_with_lines() {
        let t = "2 24 0 0 0 10 0 0\n2 24 10 0 0 10 0 10\n";
        let opts = YtruderOptions { axis: 1, mode: YtruderMode::Distance(-8.0), edges: Some(EdgerOptions::default()) };
        let r = ytruder(&Document::parse(t), &[0, 1].into(), opts, Precision::default());
        let out = run(t, &r.edits);
        assert_eq!(out.lines().filter(|l| l.starts_with("4 ")).count(), 2, "{out}");
        assert!(out.contains("4 16 0 0 0 10 0 0 10 -8 0 0 -8 0"), "{out}");
        // The 90° corner gets an edge line, the open ends and far side too.
        assert!(out.contains("2 24 10 0 0 10 -8 0") || out.contains("2 24 10 -8 0 10 0 0"), "{out}");
        // Mirror mode: to the other side of y = 2.
        let opts = YtruderOptions { axis: 1, mode: YtruderMode::Mirror(2.0), edges: None };
        let out = run(t, &ytruder(&Document::parse(t), &[0].into(), opts, Precision::default()).edits);
        assert!(out.contains("4 16 0 0 0 10 0 0 10 4 0 0 4 0"), "{out}");
    }

    #[test]
    fn chains_follow_lines_in_order() {
        let mut c = chains(&[[[1.0, 0.0, 0.0], [2.0, 0.0, 0.0]], [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]]]);
        assert_eq!(c.len(), 1);
        if c[0][0][0] > 1.0 {
            c[0].reverse();
        }
        assert_eq!(c[0], vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]]);
    }

    #[test]
    fn lines_to_pattern_fills_square_with_hole() {
        let mut t = String::new();
        let sq = |s: f64| [[-s, 0.0, -s], [s, 0.0, -s], [s, 0.0, s], [-s, 0.0, s]];
        for r in [sq(10.0), sq(4.0)] {
            for i in 0..4 {
                let (a, b) = (r[i], r[(i + 1) % 4]);
                t += &format!("2 24 {} {} {} {} {} {}\n", a[0], a[1], a[2], b[0], b[1], b[2]);
            }
        }
        let doc = Document::parse(&t);
        let sel: BTreeSet<usize> = (0..8).collect();
        let r = lines_to_pattern(&doc, &sel, "16", false).unwrap();
        let out = run(&t, &r.edits);
        let tris: Vec<&str> = out.lines().filter(|l| l.starts_with("3 ")).collect();
        assert_eq!(tris.len(), 8, "{out}");
        // Area: 400 - 64 = 336.
        let area: f64 = Document::parse(&out)
            .lines
            .iter()
            .filter_map(|l| if let Kind::Tri(v) = l.kind { Some(v.map(|x| x.f())) } else { None })
            .map(|f| len(cross(sub(f[1], f[0]), sub(f[2], f[0]))) / 2.0)
            .sum();
        assert!((area - 336.0).abs() < 1e-6, "{area}");
        // With quads: fewer faces.
        let r = lines_to_pattern(&doc, &sel, "16", true).unwrap();
        assert!(r.edits[0].insert.len() < 8, "{:?}", r.edits[0].insert);
    }

    #[test]
    fn pathtruder_sweeps_round_a_corner() {
        // A 2x2 square profile at the origin in the XY plane, swept along +Z
        // then turning to +X.
        let t = "2 24 -1 -1 0 1 -1 0\n2 24 1 -1 0 1 1 0\n2 24 1 1 0 -1 1 0\n2 24 -1 1 0 -1 -1 0\n\
                 2 4 0 0 0 0 0 10\n2 4 0 0 10 10 0 10\n";
        let doc = Document::parse(t);
        let r = pathtruder(&doc, &[0, 1, 2, 3].into(), &[4, 5].into(), None, Precision::default()).unwrap();
        let out = run(t, &r.edits);
        assert_eq!(out.lines().filter(|l| l.starts_with("4 16")).count(), 8, "{out}");
        // The mitred corner: turning from +Z to +X, the outside (x = -1)
        // reaches z = 11 and the inside (x = 1) stops at z = 9.
        assert!(out.contains("4 16 -1 -1 0 1 -1 0 1 -1 9 -1 -1 11"), "{out}");
        assert!(out.contains("10 -1 9 10 -1 11"), "{out}");
    }

    #[test]
    fn split_quads_on_short_diagonal() {
        let t = "4 16 0 0 0 10 0 0 10 0 1 0 0 1\n";
        let out = run(t, &split_quads(&Document::parse(t), &[0].into()).edits);
        assert_eq!(out.lines().filter(|l| l.starts_with("3 ")).count(), 2, "{out}");
    }

    #[test]
    fn mesh_reducer_removes_flat_centre() {
        // A square fan of four triangles round a centre point.
        let t = "2 24 0 0 0 10 0 0\n2 24 10 0 0 10 0 10\n2 24 10 0 10 0 0 10\n2 24 0 0 10 0 0 0\n\
                 3 16 5 0 5 0 0 0 10 0 0\n3 16 5 0 5 10 0 0 10 0 10\n3 16 5 0 5 10 0 10 0 0 10\n3 16 5 0 5 0 0 10 0 0 0\n";
        let r = reduce_mesh(&Document::parse(t), None, 1.0);
        let out = run(t, &r.edits);
        assert_eq!(out.lines().filter(|l| l.starts_with("3 ")).count(), 2, "{out}\n{}", r.summary);
        assert!(!out.contains("5 0 5"), "{out}");
    }

    #[test]
    fn drawn_lines_go_all_the_way_down() {
        let mut files = |name: &str| {
            Some(Rc::new(Document::parse(match name {
                "outer.dat" => "0 BFC CERTIFY CCW\n2 24 0 0 0 1 0 0\n0 BFC INVERTNEXT\n1 16 0 0 5 1 0 0 0 1 0 0 0 1 inner.dat\n",
                "inner.dat" => "0 BFC CERTIFY CW\n3 16 0 0 0 1 0 0 0 0 1\n3 2 0 0 0 1 0 0 0 0 1\n",
                _ => return None,
            })))
        };
        let doc = Document::parse("1 4 10 0 0 0.33333 0 0 0 1 0 0 0 1 outer.dat\n1 4 0 0 0 1 0 0 0 1 0 0 0 1 gone.dat\n");
        let raw = |at, files: &mut dyn FnMut(&str) -> Option<Rc<Document>>| -> Vec<String> {
            drawn_lines(&doc, at, files, Precision::default()).into_iter().map(|l| l.raw).collect()
        };
        // Clockwise and inverted: the two cancel out.
        assert_eq!(raw(0, &mut files), ["2 24 10 0 0 10.3333 0 0", "3 4 10 0 5 10.3333 0 5 10 0 6", "3 2 10 0 5 10.3333 0 5 10 0 6"]);
        assert!(raw(1, &mut files).is_empty());
    }

    #[test]
    fn inline_places_and_flips_mirrored() {
        let sub = Document::parse("0 BFC CERTIFY CCW\n3 16 0 0 0 1 0 0 0 0 1\n2 24 0 0 0 1 0 0\n");
        let r = match Line::parse("1 4 10 0 0 -2 0 0 0 1 0 0 0 2 x.dat").kind {
            Kind::Ref(r) => r,
            _ => panic!(),
        };
        let out = inline_lines(&r, "4", false, &sub, Precision::default());
        assert_eq!(out, vec!["3 4 10 0 0 10 0 2 8 0 0", "2 24 10 0 0 8 0 0"]);
    }

    #[test]
    fn extract_subfile_replaces_selection() {
        let t = "0 x\n3 16 0 0 0 1 0 0 0 0 1\n2 24 0 0 0 1 0 0\n";
        let (lines, edits) = extract_subfile(&Document::parse(t), &[1, 2].into(), "s\\xs01.dat");
        assert_eq!(lines.len(), 2);
        assert_eq!(run(t, &edits), "0 x\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\xs01.dat\n");
        // Lines further down: the reference still goes to the top.
        let t = "0 x\n0 BFC CERTIFY CCW\n3 16 5 0 0 6 0 0 5 1 0\n3 16 0 0 0 1 0 0 0 0 1\n";
        let (_, edits) = extract_subfile(&Document::parse(t), &[3].into(), "s\\xs01.dat");
        assert_eq!(run(t, &edits), "0 x\n0 BFC CERTIFY CCW\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\xs01.dat\n3 16 5 0 0 6 0 0 5 1 0\n");
    }

    #[test]
    fn symmetry_split_makes_two_references() {
        let t = "0 part\n3 16 1 0 0 5 0 0 5 0 5\n3 16 -1 0 0 -5 0 5 -5 0 0\n2 24 -2 0 0 2 0 0\n1 16 5 0 0 1 0 0 0 1 0 0 0 1 stud.dat\n1 16 -5 0 0 1 0 0 0 1 0 0 0 1 stud.dat\n";
        let s = symmetry_split(&Document::parse(t), 0, 0.0, "s\\ps01.dat", 0.0);
        let out = run(t, &s.edits);
        assert_eq!(s.half, vec!["3 16 1 0 0 5 0 0 5 0 5"]);
        assert!(out.contains("1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\ps01.dat"), "{out}");
        assert!(out.contains("1 16 0 0 0 -1 0 0 0 1 0 0 0 1 s\\ps01.dat"), "{out}");
        assert!(out.contains("2 24 -2 0 0 2 0 0"), "{out}");
        assert_eq!(out.matches("stud.dat").count(), 2, "{out}");
        assert!(s.summary.contains("stud"), "{}", s.summary);
    }

    #[test]
    fn symmetry_split_moves_invertnext_with_its_subfile() {
        let r = |x: i32, m: i32, f: &str| format!("1 16 {x} 0 0 {m} 0 0 0 1 0 0 0 1 {f}\n");
        let inv = "0 BFC INVERTNEXT\n";
        let keep = r(0, 1, "keep.dat");
        // A pair with INVERTNEXT on both, and one with it on one side only.
        let t = format!("{inv}{}{inv}{}{keep}{inv}{}{}", r(5, 1, "a.dat"), r(-5, -1, "a.dat"), r(7, 1, "b.dat"), r(-7, -1, "b.dat"));
        let s = symmetry_split(&Document::parse(&t), 0, 0.0, "s\\ps01.dat", 0.0);
        assert_eq!(s.half, [inv.trim(), r(5, 1, "a.dat").trim()]);
        assert!(s.summary.contains("1 line(s) moved to s\\ps01.dat, 1 mirror"), "{}", s.summary);
        let want = format!("{}{}{keep}{inv}{}{}", r(0, 1, "s\\ps01.dat"), r(0, -1, "s\\ps01.dat"), r(7, 1, "b.dat"), r(-7, -1, "b.dat"));
        assert_eq!(run(&t, &s.edits), want);
    }

    #[test]
    fn a_new_subfile_takes_invertnext_along_and_leaves_the_others() {
        let (a, b) = ("1 16 0 0 0 1 0 0 0 1 0 0 0 1 a.dat\n", "1 16 0 0 0 1 0 0 0 1 0 0 0 1 b.dat\n");
        let new = "1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\xs01.dat\n";
        let head = "0 x\n0 BFC CERTIFY CCW\n\n";
        let t = format!("{head}0 BFC INVERTNEXT\n{a}0 BFC INVERTNEXT\n{b}");
        let doc = Document::parse(&t);
        for (line, gone, stays) in [(4, a, b), (6, b, a)] {
            let (lines, edits) = extract_subfile(&doc, &[line].into(), "s\\xs01.dat");
            assert_eq!(lines, ["0 BFC INVERTNEXT", gone.trim()]);
            let out = run(&t, &edits);
            assert!(out.contains(&format!("0 BFC INVERTNEXT\n{stays}")), "{out}");
            assert!(!out.contains(&format!("0 BFC INVERTNEXT\n{new}")), "{out}");
        }
    }

    #[test]
    fn near_misses_pair_up_within_the_tolerance() {
        // The left copy is 0.02 off at one corner; a third pair is 0.3 off.
        let t = "3 16 1 0 0 5 0 0 5 0 5\n3 16 -1 0 0 -5 0 5.02 -5 0 0\n\
                 4 16 1 1 0 4 1 0 4 2 0 1 2 0\n4 16 -1 1 0 -4 1 0 -4 2 0 -1 2 0\n\
                 2 24 1 9 0 3 9 0\n2 24 -1 9 0 -3.3 9 0\n";
        let exact = symmetry_split(&Document::parse(t), 0, 0.0, "s\\ps01.dat", 0.0);
        assert_eq!(exact.half.len(), 1, "only the quads match exactly");
        let s = symmetry_split(&Document::parse(t), 0, 0.0, "s\\ps01.dat", 0.05);
        assert_eq!(s.half.len(), 2, "{:?}", s.half);
        assert!(s.half.contains(&"3 16 1 0 0 5 0 0 5 0 5".to_string()));
        assert!(s.summary.contains("1 of the pairs were up to 0.02 LDU off"), "{}", s.summary);
        let out = run(t, &s.edits);
        assert!(out.contains("2 24 -1 9 0 -3.3 9 0") && out.contains("2 24 1 9 0 3 9 0"), "too far: both stay\n{out}");
        assert!(!out.contains("5.02"), "{out}");
        // Two triangles on one side, one quad on the other, either way round.
        for (pos, neg) in [
            ("3 16 1 0 0 4 0 0 4 3 0\n3 16 1 0 0 4 3 0 1 3 0", "4 16 -1 0 0 -1 3 0 -4 3.01 0 -4 0 0"),
            ("4 16 1 0 0 4 0 0 4 3.01 0 1 3 0", "3 16 -1 0 0 -4 3 0 -4 0 0\n3 16 -1 0 0 -1 3 0 -4 3 0"),
        ] {
            let t = format!("{pos}\n{neg}\n");
            let s = symmetry_split(&Document::parse(&t), 0, 0.0, "s\\ps01.dat", 0.05);
            assert_eq!(s.half.len(), pos.lines().count(), "{t}{}", s.summary);
            let out = run(&t, &s.edits);
            assert_eq!(out.lines().filter(|l| !l.starts_with("1 ")).count(), 0, "all replaced:\n{out}");
        }
        // A different type or colour never pairs.
        let t = "3 16 1 0 0 5 0 0 5 0 5\n3 4 -1 0 0 -5 0 5.01 -5 0 0\n";
        assert!(symmetry_split(&Document::parse(t), 0, 0.0, "s\\ps01.dat", 0.05).half.is_empty());
    }

    #[test]
    fn corner_gap_takes_the_best_pairing() {
        let a = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]];
        assert_eq!(corner_gap(&a, &[[1.0, 0.0, 0.0], [0.0, 0.0, 0.1]]), 0.1);
        assert_eq!(corner_gap(&a, &[[1.0, 0.0, 0.0]]), f64::MAX);
    }
}

#[cfg(test)]
mod library_tests {
    use super::*;
    use crate::check::{CheckConfig, Context, check};
    use crate::library::{Library, find_library, ldraw_files};

    /// Errors with a corner this close to straight (degrees) as collinear.
    fn errors(doc: &Document, lib: &Library, collinear_deg: f64) -> usize {
        let ctx = Context { file_name: None, base_dir: None, library: Some(lib), open: &[] };
        // Duplicates are expected after inlining: two subfiles that drew the
        // same edge now draw it twice in one file (the checker offers to delete).
        // The subfile checks are about the inlined file's own lines, which
        // inlining copies as they are: they were there before, one level down.
        // Overlaps likewise: primitives may overlap faces a little, and once
        // inlined those are the file's own faces.
        const OWN: &[&str] = &["duplicate", "overlap", "invisible-condline", "moved-to", "flat-invertnext", "recursive-reference"];
        check(doc, &ctx, &CheckConfig { collinear_deg, ..Default::default() })
            .iter()
            .filter(|i| i.severity == crate::check::Severity::Error && !OWN.contains(&i.code))
            .count()
    }

    /// The mesh reducer and inlining on official parts: no new errors.
    #[test]
    fn tools_on_official_parts_add_no_errors() {
        let Some(root) = find_library() else { return };
        let Ok(lib) = Library::open(&root) else { return };
        let files = ldraw_files(&root.join("parts"));
        let (mut reduced, mut inlined, mut bad) = (0, 0, vec![]);
        for path in files.iter().step_by(files.len() / 300 + 1) {
            let Ok(text) = crate::files::read_to_string(path) else { continue };
            let doc = Document::parse(&text);
            let limit = CheckConfig::default().collinear_deg;
            let before = errors(&doc, &lib, limit);
            // Mesh reducer.
            let r = reduce_mesh(&doc, None, 0.5);
            let mut d = doc.clone();
            d.apply(&r.edits);
            if !r.edits.is_empty() {
                reduced += 1;
            }
            if errors(&d, &lib, limit) > before {
                bad.push(format!("reduce {}", path.display()));
            }
            // Inline every reference.
            let mut d = doc.clone();
            let mut edits = vec![];
            for (i, l) in doc.lines.iter().enumerate().rev() {
                let Kind::Ref(r) = &l.kind else { continue };
                let Some(p) = lib.resolve(&r.file) else { continue };
                let Ok(t) = crate::files::read_to_string(p) else { continue };
                let inv = i > 0 && matches!(doc.lines[i - 1].kind.meta(), Some(("BFC", rest)) if rest.contains("INVERTNEXT"));
                let lines = inline_lines(r, &l.colour_raw, inv, &Document::parse(&t), Precision::default());
                edits.push(TextEdit { line: if inv { i - 1 } else { i }, remove: if inv { 2 } else { 1 }, insert: lines });
            }
            if !edits.is_empty() {
                inlined += 1;
            }
            d.apply(&edits);
            // A corner just over the limit in the subfile can round to just
            // under it at the size it is drawn (s/6148328bms05.dat).
            if errors(&d, &lib, limit / 2.0) > before {
                let ctx = Context { file_name: None, base_dir: None, library: Some(&lib), open: &[] };
                let codes: Vec<String> = check(&d, &ctx, &CheckConfig::default())
                    .iter()
                    .filter(|i| i.severity == crate::check::Severity::Error && !matches!(i.code, "duplicate" | "overlap"))
                    .take(2)
                    .map(|i| format!("{} {}", i.code, i.line.map(|l| d.lines[l].raw.clone()).unwrap_or_default()))
                    .collect();
                bad.push(format!("inline {} {codes:?}", path.display()));
            }
        }
        println!("reduced {reduced}, inlined {inlined}, new errors in {}: {:?}", bad.len(), &bad[..bad.len().min(10)]);
        assert!(bad.is_empty(), "{bad:?}");
    }
}
