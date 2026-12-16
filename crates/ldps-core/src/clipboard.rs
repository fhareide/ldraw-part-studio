//! Lines through the system clipboard, for copy, cut and paste in the 3D view.
//!
//! The clipboard holds plain LDraw text, one line per line, so a copy can be
//! pasted into the text editor or another program, and text copied anywhere
//! can be pasted into the view. A paste of a whole file leaves its header
//! out, so the part does not get a second one.

use crate::header::Header;
use crate::header_edit::HeaderFields;
use crate::model::{Document, Kind};
use std::collections::BTreeSet;

/// The text of these lines, one per line, ending in a newline.
pub fn copy_text(doc: &Document, lines: &BTreeSet<usize>) -> String {
    let mut out = String::new();
    for l in lines.iter().filter_map(|&i| doc.lines.get(i)) {
        out.push_str(&l.raw);
        out.push('\n');
    }
    out
}

/// The lines to insert for pasted text, or `None` when it holds no LDraw
/// line at all (prose, a path, an empty clipboard).
///
/// When the text is a whole library file (it has `0 Name:` or
/// `0 !LDRAW_ORG`), its header lines are dropped; other comments stay.
/// Blank lines at the start and end are dropped too.
pub fn paste_lines(text: &str) -> Option<Vec<String>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let doc = Document::parse(text);
    let valid = |k: &Kind| !matches!(k, Kind::Empty | Kind::Invalid(_));
    if !doc.lines.iter().any(|l| valid(&l.kind)) {
        return None;
    }
    let mut drop: BTreeSet<usize> = BTreeSet::new();
    if Header::read(&doc).is_library_file() {
        let (_, at) = HeaderFields::read(&doc);
        drop.extend(at.all().iter().map(|(_, i)| *i));
    }
    let mut out: Vec<String> =
        doc.lines.iter().enumerate().filter(|(i, _)| !drop.contains(i)).map(|(_, l)| l.raw.trim_end().to_string()).collect();
    while out.first().is_some_and(|l| l.is_empty()) {
        out.remove(0);
    }
    while out.last().is_some_and(|l| l.is_empty()) {
        out.pop();
    }
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_joins_the_lines_in_order() {
        let doc = Document::parse("0 a\n3 16 0 0 0 1 0 0 0 1 0\n2 24 0 0 0 1 0 0\n");
        assert_eq!(copy_text(&doc, &[2, 1].into()), "3 16 0 0 0 1 0 0 0 1 0\n2 24 0 0 0 1 0 0\n");
    }

    #[test]
    fn snippet_is_pasted_as_it_is() {
        let t = "0 // a comment\r\n3 16 0 0 0 1 0 0 0 1 0\r\n\r\n2 24 0 0 0 1 0 0\r\n";
        assert_eq!(paste_lines(t).unwrap(), vec!["0 // a comment", "3 16 0 0 0 1 0 0 0 1 0", "", "2 24 0 0 0 1 0 0"]);
    }

    #[test]
    fn a_whole_file_loses_its_header() {
        let t = "0 Brick  1 x  2\n0 Name: 3004.dat\n0 Author: Someone\n0 !LDRAW_ORG Part UPDATE 2004-01\n\
                 0 !LICENSE Licensed under CC BY 4.0\n\n0 BFC CERTIFY CCW\n\n0 !HISTORY 2004-01-01 [x] y\n\n\
                 0 // body comment\n4 16 0 0 0 1 0 0 1 1 0 0 1 0\n";
        assert_eq!(paste_lines(t).unwrap(), vec!["0 // body comment", "4 16 0 0 0 1 0 0 1 1 0 0 1 0"]);
    }

    #[test]
    fn prose_is_not_pasted() {
        assert_eq!(paste_lines("hello world\nC:\\parts\\3001.dat"), None);
        assert_eq!(paste_lines("\n\n"), None);
    }
}
