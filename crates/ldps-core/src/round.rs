//! Exact rounding of coordinates and matrices.

use crate::model::{Document, Kind, Line, SubfileRef, TextEdit, Vertex, format_kind};
use std::collections::HashSet;

/// Which of X, Y and Z to round.
pub type Axes = [bool; 3];
pub const ALL_AXES: Axes = [true; 3];

/// Float noise is cut where it would stay, with 6 to 8 decimals. Rounding to
/// fewer cuts it anyway (and `denoise` would make 0.00007 a 0); with more,
/// all digits are meant.
fn round_dec(d: crate::Dec, places: u32) -> crate::Dec {
    if (6..=8).contains(&places) { d.denoise().round(places) } else { d.round(places) }
}

/// A vertex rounded on the axes asked for (float noise cut first).
pub fn round_vertex(v: &Vertex, places: u32, axes: Axes) -> Vertex {
    let c = |d: crate::Dec, on: bool| if on { round_dec(d, places) } else { d };
    Vertex::new(c(v.x, axes[0]), c(v.y, axes[1]), c(v.z, axes[2]))
}

/// A subfile reference rounded: its position on the axes asked for, its
/// whole matrix to the matrix decimals.
fn round_ref(s: &SubfileRef, p: Precision, axes: Axes) -> Kind {
    Kind::Ref(SubfileRef { pos: round_vertex(&s.pos, p.coords, axes), mat: s.mat.map(|d| round_dec(d, p.matrix)), file: s.file.clone() })
}

/// Edits that round the given vertices wherever a line uses them (so shared
/// corners stay together) and the given subfile references, only on the
/// axes asked for.
pub fn round_vertices(doc: &Document, verts: &HashSet<Vertex>, refs: &HashSet<usize>, p: Precision, axes: Axes) -> Vec<TextEdit> {
    let mut out = vec![];
    for (i, l) in doc.lines.iter().enumerate() {
        let r = |vs: &[Vertex]| -> Vec<Vertex> { vs.iter().map(|v| if verts.contains(v) { round_vertex(v, p.coords, axes) } else { *v }).collect() };
        let k = match &l.kind {
            Kind::Ref(s) if refs.contains(&i) => round_ref(s, p, axes),
            Kind::Line(v) => Kind::Line(r(v).try_into().expect("two")),
            Kind::Tri(v) => Kind::Tri(r(v).try_into().expect("three")),
            Kind::Quad(v) => Kind::Quad(r(v).try_into().expect("four")),
            Kind::Cond(v) => Kind::Cond(r(v).try_into().expect("four")),
            _ => continue,
        };
        if k != l.kind {
            out.push(TextEdit::replace(i, format_kind(&l.colour_raw, &k)));
        }
    }
    out
}
use serde::Serialize;

/// How many decimals to keep.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Precision {
    /// Vertex coordinates and subfile positions.
    pub coords: u32,
    /// The 3x3 matrix of subfile references.
    pub matrix: u32,
}

impl Default for Precision {
    fn default() -> Self {
        Precision { coords: 4, matrix: 5 }
    }
}

/// The line rounded to `p`, or `None` if nothing changes. Only numbers that
/// have too many decimals are touched, but a changed line is written in
/// canonical form.
pub fn round_kind(kind: &Kind, p: Precision) -> Option<Kind> {
    let r = |vs: &[Vertex]| -> Vec<Vertex> { vs.iter().map(|v| round_vertex(v, p.coords, ALL_AXES)).collect() };
    let rounded = match kind {
        Kind::Ref(s) => round_ref(s, p, ALL_AXES),
        Kind::Line(v) => Kind::Line(r(v).try_into().ok()?),
        Kind::Tri(v) => Kind::Tri(r(v).try_into().ok()?),
        Kind::Quad(v) => Kind::Quad(r(v).try_into().ok()?),
        Kind::Cond(v) => Kind::Cond(r(v).try_into().ok()?),
        _ => return None,
    };
    (rounded != *kind).then_some(rounded)
}

pub fn round_line(line: &Line, p: Precision) -> Option<String> {
    round_kind(&line.kind, p).map(|k| format_kind(&line.colour_raw, &k))
}

/// Edits that round every line of the document.
pub fn round_document(doc: &Document, p: Precision) -> Vec<TextEdit> {
    doc.lines.iter().enumerate().filter_map(|(i, l)| round_line(l, p).map(|t| TextEdit::replace(i, t))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounding_chosen_vertices_keeps_shared_corners_together() {
        let doc = Document::parse("3 16 0.12345 0 0.98765 1 0 0 0 1 0\n2 24 0.12345 0 0.98765 5.55555 0 0\n3 16 0.12345 0 0.98765 9 9 9 8 8 8\n");
        let v = doc.lines[0].kind.vertices()[0];
        let verts: HashSet<Vertex> = [v].into_iter().collect();
        // Only X: every line with that corner changes the same way, Z stays.
        let e = round_vertices(&doc, &verts, &HashSet::new(), Precision { coords: 2, matrix: 4 }, [true, false, false]);
        assert_eq!(e.len(), 3);
        let mut d = doc.clone();
        d.apply(&e);
        assert_eq!(d.lines[1].raw, "2 24 0.12 0 0.98765 5.55555 0 0", "the other end is not selected");
        assert_eq!(d.lines[2].raw, "3 16 0.12 0 0.98765 9 9 9 8 8 8");
    }

    #[test]
    fn rounding_cuts_float_noise_first() {
        let l = Line::parse("2 24 1.20000004 0 0 0.99999996 0 0");
        assert_eq!(round_line(&l, Precision { coords: 8, matrix: 8 }).unwrap(), "2 24 1.2 0 0 1 0 0");
    }

    #[test]
    fn small_numbers_round_to_the_nearest() {
        let p = |n| Precision { coords: n, matrix: n };
        let l = Line::parse("2 24 0.0000712345 1.0000512345 0 1 0 0");
        assert_eq!(round_line(&l, p(4)).unwrap(), "2 24 0.0001 1.0001 0 1 0 0", "not cut to 0 as float noise");
        // While building, every digit is meant.
        let l = Line::parse("2 24 0.12000012345 0 0 1 0 0");
        assert_eq!(round_line(&l, p(10)).unwrap(), "2 24 0.1200001235 0 0 1 0 0");
    }

    #[test]
    fn rounds_only_what_needs_it() {
        let p = Precision { coords: 3, matrix: 4 };
        let l = Line::parse("3 16  1.00049 2 3   4 5 6 7 8 9");
        assert_eq!(round_line(&l, p).unwrap(), "3 16 1 2 3 4 5 6 7 8 9");
        let untouched = Line::parse("3 16  1.0004 2 3   4 5 6 7 8 9");
        assert_eq!(round_line(&untouched, Precision { coords: 4, matrix: 4 }), None);
        let r = Line::parse("1 4 0.12345 0 0 0.70710678 0 0.70710678 0 1 0 -0.70710678 0 0.70710678 stud.dat");
        assert_eq!(round_line(&r, p).unwrap(), "1 4 0.123 0 0 0.7071 0 0.7071 0 1 0 -0.7071 0 0.7071 stud.dat");
    }

    #[test]
    fn document_rounding_keeps_other_lines() {
        let mut doc = Document::parse("0 title\n2 24 0.00001 0 0 1 1 1\n2 24  0 0 0 1 1 1\n");
        let edits = round_document(&doc, Precision { coords: 3, matrix: 4 });
        assert_eq!(edits.len(), 1);
        doc.apply(&edits);
        assert_eq!(doc.to_text(), "0 title\n2 24 0 0 0 1 1 1\n2 24  0 0 0 1 1 1\n");
    }
}
