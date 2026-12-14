//! Exact rounding of coordinates and matrices.

use crate::model::{Document, Kind, Line, SubfileRef, TextEdit, format_kind};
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
    let r = |vs: &[crate::model::Vertex]| -> Vec<crate::model::Vertex> {
        vs.iter().map(|v| v.round(p.coords)).collect()
    };
    let rounded = match kind {
        Kind::Ref(s) => Kind::Ref(SubfileRef {
            pos: s.pos.round(p.coords),
            mat: s.mat.map(|d| d.round(p.matrix)),
            file: s.file.clone(),
        }),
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
    doc.lines
        .iter()
        .enumerate()
        .filter_map(|(i, l)| round_line(l, p).map(|t| TextEdit::replace(i, t)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_only_what_needs_it() {
        let p = Precision { coords: 3, matrix: 4 };
        let l = Line::parse("3 16  1.00049 2 3   4 5 6 7 8 9");
        assert_eq!(round_line(&l, p).unwrap(), "3 16 1 2 3 4 5 6 7 8 9");
        let untouched = Line::parse("3 16  1.0004 2 3   4 5 6 7 8 9");
        assert_eq!(round_line(&untouched, Precision { coords: 4, matrix: 4 }), None);
        let r = Line::parse("1 4 0.12345 0 0 0.70710678 0 0.70710678 0 1 0 -0.70710678 0 0.70710678 stud.dat");
        assert_eq!(
            round_line(&r, p).unwrap(),
            "1 4 0.123 0 0 0.7071 0 0.7071 0 1 0 -0.7071 0 0.7071 stud.dat"
        );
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
