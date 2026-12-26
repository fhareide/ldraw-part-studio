//! Geometry edits, expressed as text edits.
//!
//! Every 3D operation in the editor goes through here and comes out as a list
//! of [`TextEdit`]s, so it is previewed, applied and undone exactly like
//! typing. Vertices are identified by their exact coordinates: moving a vertex
//! moves it in every line that uses that point, which keeps shared corners
//! together.

use crate::decimal::Dec;
use crate::mesh::Affine;
use crate::model::{Document, Kind, SubfileRef, TextEdit, Vertex, format_kind};
use crate::round::Precision;
use std::collections::{BTreeSet, HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
    Z,
}

impl Axis {
    pub fn index(self) -> usize {
        self as usize
    }
}

impl Affine {
    pub fn translation(d: [f64; 3]) -> Affine {
        Affine([1., 0., 0., d[0], 0., 1., 0., d[1], 0., 0., 1., d[2]])
    }

    /// Rotation about an axis through `centre`, in degrees (right-handed).
    pub fn rotation(axis: Axis, degrees: f64, centre: [f64; 3]) -> Affine {
        let (s, c) = degrees.to_radians().sin_cos();
        // Exact values for quarter turns, so 90° gives clean 0/1/-1.
        let snap = |v: f64| if (v - v.round()).abs() < 1e-12 { v.round() } else { v };
        let (s, c) = (snap(s), snap(c));
        let r = match axis {
            Axis::X => Affine([1., 0., 0., 0., 0., c, -s, 0., 0., s, c, 0.]),
            Axis::Y => Affine([c, 0., s, 0., 0., 1., 0., 0., -s, 0., c, 0.]),
            Axis::Z => Affine([c, -s, 0., 0., s, c, 0., 0., 0., 0., 1., 0.]),
        };
        Self::about(r, centre)
    }

    pub fn scale(f: [f64; 3], centre: [f64; 3]) -> Affine {
        Self::about(Affine([f[0], 0., 0., 0., 0., f[1], 0., 0., 0., 0., f[2], 0.]), centre)
    }

    pub fn mirror(axis: Axis, centre: [f64; 3]) -> Affine {
        let mut f = [1.0; 3];
        f[axis.index()] = -1.0;
        Self::scale(f, centre)
    }

    fn about(m: Affine, c: [f64; 3]) -> Affine {
        Affine::translation(c).mul(&m).mul(&Affine::translation([-c[0], -c[1], -c[2]]))
    }

    pub fn is_mirroring(&self) -> bool {
        self.det() < 0.0
    }
}

fn to_dec(v: f64, places: u32) -> Dec {
    Dec::from_f64(v, places).unwrap_or(Dec::ZERO)
}

/// Apply a transform to a vertex, rounding to `places` decimals.
pub fn transform_vertex(v: &Vertex, xf: &Affine, places: u32) -> Vertex {
    let p = xf.apply(v.f());
    Vertex::new(to_dec(p[0], places), to_dec(p[1], places), to_dec(p[2], places))
}

/// Every vertex of a type 2-5 line, with the lines and positions that use it.
pub fn vertex_users(doc: &Document) -> rustc_hash::FxHashMap<Vertex, Vec<(usize, usize)>> {
    let mut map: rustc_hash::FxHashMap<Vertex, Vec<(usize, usize)>> = Default::default();
    for (i, l) in doc.lines.iter().enumerate() {
        for (k, v) in l.kind.vertices().iter().enumerate() {
            map.entry(*v).or_default().push((i, k));
        }
    }
    map
}

fn replace_vertices(kind: &Kind, f: &impl Fn(&Vertex) -> Option<Vertex>) -> Option<Kind> {
    let mut changed = false;
    let mut map = |v: &Vertex| match f(v) {
        Some(n) if n != *v => {
            changed = true;
            n
        }
        _ => *v,
    };
    let k = match kind {
        Kind::Line(v) => Kind::Line(v.each_ref().map(&mut map)),
        Kind::Tri(v) => Kind::Tri(v.each_ref().map(&mut map)),
        Kind::Quad(v) => Kind::Quad(v.each_ref().map(&mut map)),
        Kind::Cond(v) => Kind::Cond(v.each_ref().map(&mut map)),
        Kind::Helper(v) => Kind::Helper(v.each_ref().map(&mut map)),
        _ => return None,
    };
    changed.then_some(k)
}

/// Replace vertices wherever they occur. `f` returns the new position for a
/// vertex that should move.
pub fn map_vertices(doc: &Document, f: impl Fn(&Vertex) -> Option<Vertex>) -> Vec<TextEdit> {
    doc.lines
        .iter()
        .enumerate()
        .filter_map(|(i, l)| replace_vertices(&l.kind, &f).map(|k| TextEdit::replace(i, format_kind(&l.colour_raw, &k))))
        .collect()
}

/// Move the selected vertices (everywhere they are used). Returns the edits
/// and where each vertex went, so a selection can follow its vertices.
pub fn transform_vertices(
    doc: &Document,
    selected: &HashSet<Vertex>,
    xf: &Affine,
    p: Precision,
) -> (Vec<TextEdit>, HashMap<Vertex, Vertex>) {
    let moved: HashMap<Vertex, Vertex> = selected.iter().map(|v| (*v, transform_vertex(v, xf, p.coords))).collect();
    let edits = map_vertices(doc, |v| moved.get(v).copied());
    (edits, moved)
}

/// Transform whole lines: polygons and lines move all their vertices,
/// subfile references get a new position and matrix.
pub fn transform_lines(doc: &Document, lines: &BTreeSet<usize>, xf: &Affine, p: Precision) -> Vec<TextEdit> {
    let mut out = vec![];
    for &i in lines {
        let Some(l) = doc.lines.get(i) else { continue };
        let kind = match &l.kind {
            Kind::Ref(r) => {
                let m = r.mat_f();
                let a = &xf.0;
                let mut n = [0.0; 9];
                for row in 0..3 {
                    for col in 0..3 {
                        n[row * 3 + col] = (0..3).map(|k| a[row * 4 + k] * m[k * 3 + col]).sum();
                    }
                }
                Kind::Ref(SubfileRef {
                    pos: transform_vertex(&r.pos, xf, p.coords),
                    mat: n.map(|v| to_dec(v, p.matrix)),
                    file: r.file.clone(),
                })
            }
            k => match replace_vertices(k, &|v| Some(transform_vertex(v, xf, p.coords))) {
                Some(k) => k,
                None => continue,
            },
        };
        let text = format_kind(&l.colour_raw, &kind);
        if text != l.raw {
            out.push(TextEdit::replace(i, text));
        }
    }
    // A mirror turns polygons inside out, so flip them to keep their BFC
    // winding. Subfile references need nothing: BFC already inverts a
    // reference whose matrix has a negative determinant.
    if xf.is_mirroring() {
        for e in &mut out {
            let transformed = crate::model::Line::parse(&e.insert[0]);
            if let Some(kind) = flip_kind(&transformed.kind) {
                e.insert[0] = format_kind(&transformed.colour_raw, &kind);
            }
        }
    }
    out
}

/// Like [`transform_lines`], and also bring along the data next to them: every
/// other line (edges, conditional lines, faces) with a vertex on one of the
/// moved lines' vertices gets that vertex moved too, so nothing tears open.
pub fn transform_lines_adjacent(doc: &Document, lines: &BTreeSet<usize>, xf: &Affine, p: Precision) -> Vec<TextEdit> {
    let mut out = transform_lines(doc, lines, xf, p);
    let moved: HashMap<Vertex, Vertex> = lines
        .iter()
        .filter_map(|&i| doc.lines.get(i))
        .flat_map(|l| l.kind.vertices().iter().copied())
        .map(|v| (v, transform_vertex(&v, xf, p.coords)))
        .collect();
    if moved.is_empty() {
        return out;
    }
    for (i, l) in doc.lines.iter().enumerate() {
        if lines.contains(&i) {
            continue;
        }
        if let Some(k) = replace_vertices(&l.kind, &|v| moved.get(v).copied()) {
            out.push(TextEdit::replace(i, format_kind(&l.colour_raw, &k)));
        }
    }
    out.sort_by_key(|e| e.line);
    out
}

fn flip_kind(kind: &Kind) -> Option<Kind> {
    match kind {
        Kind::Tri([a, b, c]) => Some(Kind::Tri([*a, *c, *b])),
        Kind::Quad([a, b, c, d]) => Some(Kind::Quad([*a, *d, *c, *b])),
        _ => None,
    }
}

/// Reverse the winding of triangles and quads. For subfile references, add
/// or remove a `0 BFC INVERTNEXT` line in front; or, for a flat subfile, turn
/// it by its matrix. `flat` gives that turned reference
/// ([`crate::refcheck::flipped_flat`]), or `None` when it is not flat.
pub fn flip_winding(doc: &Document, lines: &BTreeSet<usize>, flat: impl Fn(&SubfileRef) -> Option<SubfileRef>) -> Vec<TextEdit> {
    let mut out = vec![];
    for &i in lines {
        let Some(l) = doc.lines.get(i) else { continue };
        match &l.kind {
            Kind::Ref(r) => out.push(match (invert_line(doc, i), flat(r)) {
                (Some(k), _) => TextEdit::delete(k),
                (None, Some(turned)) => TextEdit::replace(i, format_kind(&l.colour_raw, &Kind::Ref(turned))),
                (None, None) => TextEdit::insert(i, "0 BFC INVERTNEXT"),
            }),
            k => {
                if let Some(f) = flip_kind(k) {
                    out.push(TextEdit::replace(i, format_kind(&l.colour_raw, &f)));
                }
            }
        }
    }
    out
}

/// The `0 BFC INVERTNEXT` that belongs to the subfile reference on line `i`:
/// the one just before it (blank lines aside).
pub fn invert_line(doc: &Document, i: usize) -> Option<usize> {
    if !matches!(doc.lines.get(i)?.kind, Kind::Ref(_)) {
        return None;
    }
    let k = (0..i).rev().find(|&k| doc.lines[k].kind != Kind::Empty)?;
    matches!(doc.lines[k].kind.meta(), Some(("BFC", "INVERTNEXT"))).then_some(k)
}

/// These lines and the `0 BFC INVERTNEXT` of every subfile reference among
/// them, so it is copied and deleted with its reference. Left behind, it
/// would turn the next subfile inside out.
pub fn with_inverts(doc: &Document, lines: &BTreeSet<usize>) -> BTreeSet<usize> {
    let mut out = lines.clone();
    out.extend(lines.iter().filter_map(|&i| invert_line(doc, i)));
    out
}

pub fn delete_lines(lines: &BTreeSet<usize>) -> Vec<TextEdit> {
    lines.iter().map(|&i| TextEdit::delete(i)).collect()
}

/// A new line from vertices in order: 2 make an edge line, 3 a triangle,
/// 4 a quad. `colour` is written as given.
pub fn polygon_text(colour: &str, verts: &[Vertex]) -> Option<String> {
    let kind = match verts {
        [a, b] => Kind::Line([*a, *b]),
        [a, b, c] => Kind::Tri([*a, *b, *c]),
        [a, b, c, d] => Kind::Quad([*a, *b, *c, *d]),
        _ => return None,
    };
    Some(format_kind(colour, &kind))
}

/// A conditional line from two end points and two control points.
pub fn cond_text(verts: &[Vertex; 4]) -> String {
    format_kind("24", &Kind::Cond(*verts))
}

/// Snap a value to a grid step (exactly, in decimal).
pub fn snap_value(v: f64, step: f64, places: u32) -> Dec {
    if step <= 0.0 {
        return to_dec(v, places);
    }
    to_dec((v / step).round() * step, places)
}

/// Move all selected vertices to one point (the first, or their average).
pub fn merge_vertices(doc: &Document, verts: &[Vertex], to_average: bool, p: Precision) -> (Vec<TextEdit>, Vertex) {
    let target = if to_average && !verts.is_empty() {
        let n = verts.len() as f64;
        let mut s = [0.0; 3];
        for v in verts {
            let f = v.f();
            for k in 0..3 {
                s[k] += f[k] / n;
            }
        }
        Vertex::new(to_dec(s[0], p.coords), to_dec(s[1], p.coords), to_dec(s[2], p.coords))
    } else {
        verts.first().copied().unwrap_or_default()
    };
    let set: HashSet<Vertex> = verts.iter().copied().collect();
    (map_vertices(doc, |v| set.contains(v).then_some(target)), target)
}

/// The centre of the bounding box of some points.
pub fn centre(points: impl IntoIterator<Item = [f64; 3]>) -> Option<[f64; 3]> {
    let mut b: Option<([f64; 3], [f64; 3])> = None;
    for p in points {
        let (lo, hi) = b.get_or_insert((p, p));
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    b.map(|(lo, hi)| [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, (lo[2] + hi[2]) / 2.0])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: &str, y: &str, z: &str) -> Vertex {
        Vertex::new(x.parse().unwrap(), y.parse().unwrap(), z.parse().unwrap())
    }

    fn run(text: &str, edits: &[TextEdit]) -> String {
        let mut d = Document::parse(text);
        d.apply(edits);
        d.to_text()
    }

    const P: Precision = Precision { coords: 4, matrix: 5 };

    #[test]
    fn moving_a_shared_vertex_moves_it_everywhere() {
        let text = "0 title\n3 16 0 0 0 1 0 0 0 1 0\n2 24 0 0 0 1 0 0\n3 16  5 5 5 6 6 6 7 7 7\n";
        let doc = Document::parse(text);
        let sel: HashSet<Vertex> = [v("0", "0", "0")].into();
        let (edits, moved) = transform_vertices(&doc, &sel, &Affine::translation([0.5, 0.0, -2.0]), P);
        assert_eq!(moved[&v("0", "0", "0")], v("0.5", "0", "-2"));
        assert_eq!(run(text, &edits), "0 title\n3 16 0.5 0 -2 1 0 0 0 1 0\n2 24 0.5 0 -2 1 0 0\n3 16  5 5 5 6 6 6 7 7 7\n");
    }

    #[test]
    fn rotating_lines_and_references() {
        let text = "1 4 10 0 0 1 0 0 0 1 0 0 0 1 stud.dat\n2 24 10 0 0 20 0 0\n";
        let doc = Document::parse(text);
        let all: BTreeSet<usize> = [0, 1].into();
        let edits = transform_lines(&doc, &all, &Affine::rotation(Axis::Y, 90.0, [0.0; 3]), P);
        assert_eq!(run(text, &edits), "1 4 0 0 -10 0 0 1 0 1 0 -1 0 0 stud.dat\n2 24 0 0 -10 0 0 -20\n");
    }

    #[test]
    fn mirroring_keeps_winding() {
        let text = "3 16 0 0 0 1 0 0 0 1 0\n";
        let doc = Document::parse(text);
        let edits = transform_lines(&doc, &[0].into(), &Affine::mirror(Axis::X, [0.0; 3]), P);
        assert_eq!(run(text, &edits), "3 16 0 0 0 0 1 0 -1 0 0\n");
        let r = "1 16 0 0 0 1 0 0 0 1 0 0 0 1 stud.dat\n";
        let edits = transform_lines(&Document::parse(r), &[0].into(), &Affine::mirror(Axis::X, [0.0; 3]), P);
        // No INVERTNEXT: the negative determinant already inverts the subfile.
        assert_eq!(run(r, &edits), "1 16 0 0 0 -1 0 0 0 1 0 0 0 1 stud.dat\n");
    }

    #[test]
    fn invertnext_goes_with_its_subfile() {
        let r = "1 16 0 0 0 1 0 0 0 1 0 0 0 1 stud.dat\n";
        let doc = Document::parse(&format!("0 BFC INVERTNEXT\n\n{r}{r}3 16 0 0 0 1 0 0 0 1 0\n"));
        assert_eq!(with_inverts(&doc, &[2].into()), [0, 2].into());
        assert_eq!(with_inverts(&doc, &[3, 4].into()), [3, 4].into(), "the second stud has none");
    }

    #[test]
    fn flip_and_invertnext_toggle() {
        let text = "4 16 0 0 0 1 0 0 1 1 0 0 1 0\n0 BFC INVERTNEXT\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 stud.dat\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 stud.dat\n";
        let doc = Document::parse(text);
        let edits = flip_winding(&doc, &[0, 2, 3].into(), |_| None);
        assert_eq!(
            run(text, &edits),
            "4 16 0 0 0 0 1 0 1 1 0 1 0 0\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 stud.dat\n0 BFC INVERTNEXT\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 stud.dat\n"
        );
    }

    #[test]
    fn merge_and_create() {
        let text = "2 24 0 0 0 1 0 0\n2 24 1.0002 0 0 2 0 0\n";
        let doc = Document::parse(text);
        let (edits, to) = merge_vertices(&doc, &[v("1", "0", "0"), v("1.0002", "0", "0")], false, P);
        assert_eq!(to, v("1", "0", "0"));
        assert_eq!(run(text, &edits), "2 24 0 0 0 1 0 0\n2 24 1 0 0 2 0 0\n");
        assert_eq!(polygon_text("16", &[v("0", "0", "0"), v("1", "0", "0"), v("0", "1", "0")]).unwrap(), "3 16 0 0 0 1 0 0 0 1 0");
        assert_eq!(snap_value(1.26, 0.5, 4), "1.5".parse().unwrap());
    }

    #[test]
    fn moving_lines_can_bring_adjacent_data_along() {
        // A quad, the edge along its side and a conditional line ending on it.
        let text = "4 16 0 0 0 1 0 0 1 1 0 0 1 0\n2 24 1 0 0 1 1 0\n5 24 1 1 0 2 2 0 0 5 0 3 5 0\n2 24 7 7 7 8 8 8\n";
        let doc = Document::parse(text);
        let quad: BTreeSet<usize> = [0].into();
        let xf = Affine::translation([0.0, 0.0, 2.0]);
        let alone = run(text, &transform_lines(&doc, &quad, &xf, Precision::default()));
        assert!(alone.contains("2 24 1 0 0 1 1 0"), "{alone}");
        let along = run(text, &transform_lines_adjacent(&doc, &quad, &xf, Precision::default()));
        let lines: Vec<&str> = along.lines().collect();
        assert_eq!(lines[0], "4 16 0 0 2 1 0 2 1 1 2 0 1 2");
        assert_eq!(lines[1], "2 24 1 0 2 1 1 2");
        // Only the end on the quad moves; the far end and control points stay.
        assert_eq!(lines[2], "5 24 1 1 2 2 2 0 0 5 0 3 5 0");
        assert_eq!(lines[3], "2 24 7 7 7 8 8 8");
    }
}
