//! Lossless LDraw document model.
//!
//! The text is the source of truth. Every line keeps its original text
//! (`Line::raw`); the parsed form is derived from it. Writing a document back
//! out reproduces the input byte for byte, apart from a dropped BOM and a
//! normalised line ending when a file mixes them. Edits replace whole lines, so
//! untouched lines never change.

use crate::decimal::Dec;
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
pub enum Colour {
    /// A code from LDConfig.ldr, or 16 (main colour) / 24 (edge colour).
    Code(u32),
    /// A direct colour such as `0x2FF0000`. The value includes the type nibble.
    Direct(u32),
}

impl Colour {
    pub const MAIN: Colour = Colour::Code(16);
    pub const EDGE: Colour = Colour::Code(24);

    pub fn parse(t: &str) -> Option<Colour> {
        let hex = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).or_else(|| t.strip_prefix('#'));
        match hex {
            Some(h) if !h.is_empty() && h.bytes().all(|c| c.is_ascii_hexdigit()) => u32::from_str_radix(h, 16).ok().map(Colour::Direct),
            Some(_) => None,
            None if t.bytes().all(|c| c.is_ascii_digit()) => t.parse().ok().map(Colour::Code),
            None => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct Vertex {
    pub x: Dec,
    pub y: Dec,
    pub z: Dec,
}

impl Vertex {
    pub fn new(x: Dec, y: Dec, z: Dec) -> Vertex {
        Vertex { x, y, z }
    }

    pub fn f(&self) -> [f64; 3] {
        [self.x.to_f64(), self.y.to_f64(), self.z.to_f64()]
    }

    pub fn round(&self, places: u32) -> Vertex {
        Vertex::new(self.x.round(places), self.y.round(places), self.z.round(places))
    }

    pub fn max_decimals(&self) -> u32 {
        self.x.decimals().max(self.y.decimals()).max(self.z.decimals())
    }
}

/// A type 1 line. `mat` is in file order `a b c d e f g h i`, so a point
/// `p` maps to `(a*px + b*py + c*pz + x, d*px + e*py + f*pz + y, ...)`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SubfileRef {
    pub pos: Vertex,
    pub mat: [Dec; 9],
    pub file: String,
}

impl SubfileRef {
    pub fn mat_f(&self) -> [f64; 9] {
        self.mat.map(|d| d.to_f64())
    }

    pub fn determinant(&self) -> f64 {
        let [a, b, c, d, e, f, g, h, i] = self.mat_f();
        a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub enum Kind {
    Empty,
    /// Type 0: the text after the `0`, trimmed.
    Comment(String),
    Ref(SubfileRef),
    Line([Vertex; 2]),
    Tri([Vertex; 3]),
    Quad([Vertex; 4]),
    /// Type 5: two end points, then two control points.
    Cond([Vertex; 4]),
    /// `0 !LPE VERTEX x y z`: a helper vertex, as LDPE writes it. It is a
    /// comment to LDraw, so it draws nothing; the editor shows it, snaps to
    /// it and builds from it. Not allowed in a submitted part.
    Helper([Vertex; 1]),
    /// A line that is not valid LDraw, with the reason.
    Invalid(String),
}

impl Kind {
    pub fn line_type(&self) -> Option<u8> {
        Some(match self {
            Kind::Comment(_) | Kind::Helper(_) => 0,
            Kind::Ref(_) => 1,
            Kind::Line(_) => 2,
            Kind::Tri(_) => 3,
            Kind::Quad(_) => 4,
            Kind::Cond(_) => 5,
            Kind::Empty | Kind::Invalid(_) => return None,
        })
    }

    pub fn vertices(&self) -> &[Vertex] {
        match self {
            Kind::Line(v) => v,
            Kind::Tri(v) => v,
            Kind::Quad(v) => v,
            Kind::Cond(v) => v,
            Kind::Helper(v) => v,
            _ => &[],
        }
    }

    pub fn is_geometry(&self) -> bool {
        matches!(self.line_type(), Some(1..=5))
    }

    /// For type 0 lines: the first word (`BFC`, `!LDRAW_ORG`, `Name:`...) and the rest.
    pub fn meta(&self) -> Option<(&str, &str)> {
        let Kind::Comment(text) = self else { return None };
        let text = text.as_str();
        match text.find(char::is_whitespace) {
            Some(i) => Some((&text[..i], text[i..].trim())),
            None => Some((text, "")),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Line {
    pub raw: String,
    /// The colour token as written, empty for type 0 and empty lines.
    pub colour_raw: String,
    pub colour: Option<Colour>,
    pub kind: Kind,
}

/// Byte offset in `raw` just past the first `n` whitespace-separated tokens,
/// with the whitespace after them skipped.
fn rest_after_tokens(raw: &str, n: usize) -> &str {
    let mut rest = raw;
    for _ in 0..n {
        rest = rest.trim_start();
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        rest = &rest[end..];
    }
    rest.trim_start()
}

fn parse_vertices<const N: usize>(t: &[&str]) -> Result<[Vertex; N], String> {
    let mut out = [Vertex::default(); N];
    for (i, v) in out.iter_mut().enumerate() {
        let n = |k: usize| -> Result<Dec, String> {
            let tok = t[i * 3 + k];
            tok.parse().map_err(|_| format!("'{tok}' is not a number"))
        };
        *v = Vertex::new(n(0)?, n(1)?, n(2)?);
    }
    Ok(out)
}

impl Default for Vertex {
    fn default() -> Self {
        Vertex::new(Dec::ZERO, Dec::ZERO, Dec::ZERO)
    }
}

impl Line {
    pub fn parse(raw: &str) -> Line {
        let t: Vec<&str> = raw.split_whitespace().collect();
        let mut line = Line { raw: raw.to_string(), colour_raw: String::new(), colour: None, kind: Kind::Empty };
        let Some(&first) = t.first() else { return line };
        if first == "0" {
            line.kind = match t.as_slice() {
                [_, "!LPE", "VERTEX", x, y, z] => match parse_vertices::<1>(&[x, y, z]) {
                    Ok(v) => Kind::Helper(v),
                    Err(_) => Kind::Comment(rest_after_tokens(raw, 1).trim_end().to_string()),
                },
                _ => Kind::Comment(rest_after_tokens(raw, 1).trim_end().to_string()),
            };
            return line;
        }
        let expected = match first {
            "1" => 15,
            "2" => 8,
            "3" => 11,
            "4" | "5" => 14,
            _ => {
                line.kind = Kind::Invalid(format!("unknown line type '{first}'"));
                return line;
            }
        };
        if t.len() < expected || (first != "1" && t.len() > expected) {
            let what = if first == "1" { "a colour, 12 numbers and a file name" } else { "a colour and coordinates" };
            line.kind =
                Kind::Invalid(format!("type {first} line needs {} fields ({what}) after the type, found {}", expected - 1, t.len() - 1));
            return line;
        }
        line.colour_raw = t[1].to_string();
        line.colour = Colour::parse(t[1]);
        if line.colour.is_none() {
            line.kind = Kind::Invalid(format!("'{}' is not a colour", t[1]));
            return line;
        }
        let nums = &t[2..];
        let kind = match first {
            "1" => parse_vertices::<4>(nums).map(|v| {
                let mat = [v[1].x, v[1].y, v[1].z, v[2].x, v[2].y, v[2].z, v[3].x, v[3].y, v[3].z];
                Kind::Ref(SubfileRef { pos: v[0], mat, file: rest_after_tokens(raw, 14).trim_end().to_string() })
            }),
            "2" => parse_vertices::<2>(nums).map(Kind::Line),
            "3" => parse_vertices::<3>(nums).map(Kind::Tri),
            "4" => parse_vertices::<4>(nums).map(Kind::Quad),
            _ => parse_vertices::<4>(nums).map(Kind::Cond),
        };
        line.kind = kind.unwrap_or_else(Kind::Invalid);
        line
    }

    /// Build a line from parsed parts, written in canonical form.
    pub fn from_kind(colour_raw: &str, kind: Kind) -> Line {
        Line::parse(&format_kind(colour_raw, &kind))
    }
}

/// Canonical text for a line: single spaces, canonical numbers.
pub fn format_kind(colour_raw: &str, kind: &Kind) -> String {
    let vs = |vs: &[Vertex]| vs.iter().map(|v| format!("{} {} {}", v.x, v.y, v.z)).collect::<Vec<_>>().join(" ");
    match kind {
        Kind::Empty => String::new(),
        Kind::Comment(t) if t.is_empty() => "0".into(),
        Kind::Comment(t) => format!("0 {t}"),
        Kind::Ref(r) => {
            let m: Vec<String> = r.mat.iter().map(|d| d.to_string()).collect();
            format!("1 {colour_raw} {} {} {}", vs(&[r.pos]), m.join(" "), r.file)
        }
        Kind::Line(v) => format!("2 {colour_raw} {}", vs(v)),
        Kind::Tri(v) => format!("3 {colour_raw} {}", vs(v)),
        Kind::Quad(v) => format!("4 {colour_raw} {}", vs(v)),
        Kind::Cond(v) => format!("5 {colour_raw} {}", vs(v)),
        Kind::Helper(v) => format!("0 !LPE VERTEX {}", vs(v)),
        Kind::Invalid(_) => String::new(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Eol {
    Lf,
    CrLf,
}

/// A change to a document: replace `remove` lines starting at `line`
/// (0-based) with `insert`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TextEdit {
    pub line: usize,
    pub remove: usize,
    pub insert: Vec<String>,
}

impl TextEdit {
    pub fn replace(line: usize, text: impl Into<String>) -> TextEdit {
        TextEdit { line, remove: 1, insert: vec![text.into()] }
    }

    pub fn replace_many(line: usize, texts: Vec<String>) -> TextEdit {
        TextEdit { line, remove: 1, insert: texts }
    }

    pub fn delete(line: usize) -> TextEdit {
        TextEdit { line, remove: 1, insert: vec![] }
    }

    pub fn insert(line: usize, text: impl Into<String>) -> TextEdit {
        TextEdit { line, remove: 0, insert: vec![text.into()] }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Document {
    pub lines: Vec<Line>,
    pub eol: Eol,
    pub final_newline: bool,
    pub had_bom: bool,
    pub mixed_eol: bool,
    /// The bytes were not UTF-8 and were read as Latin-1.
    pub not_utf8: bool,
}

impl Document {
    pub fn parse(text: &str) -> Document {
        Self::parse_lines(text, |_, p| Line::parse(p))
    }

    fn parse_lines(text: &str, mut parse: impl FnMut(usize, &str) -> Line) -> Document {
        let (text, had_bom) = match text.strip_prefix('\u{feff}') {
            Some(t) => (t, true),
            None => (text, false),
        };
        let mut parts: Vec<&str> = text.split('\n').collect();
        let final_newline = text.ends_with('\n');
        if final_newline {
            parts.pop();
        }
        let crlf = parts.iter().filter(|p| p.ends_with('\r')).count();
        // The last line has no ending to judge when the file has no final newline.
        let judged = if final_newline { parts.len() } else { parts.len().saturating_sub(1) };
        let crlf_judged = parts[..judged].iter().filter(|p| p.ends_with('\r')).count();
        let eol = if crlf * 2 > parts.len().max(1) { Eol::CrLf } else { Eol::Lf };
        let mixed_eol = crlf_judged != 0 && crlf_judged != judged;
        // More than one \r: 0.10.0 and older wrote new subfiles so (issue 35).
        let lines = parts.iter().enumerate().map(|(i, p)| parse(i, p.trim_end_matches('\r'))).collect();
        Document { lines, eol, final_newline, had_bom, mixed_eol, not_utf8: false }
    }

    /// Like [`Document::parse`], but lines whose text has not changed are
    /// taken from `old` instead of being parsed again (much faster after a
    /// small edit to a big file).
    pub fn parse_reusing(text: &str, old: &Document) -> Document {
        let mut by_text: Option<std::collections::HashMap<&str, &Line>> = None;
        Self::parse_lines(text, |i, p| {
            if let Some(l) = old.lines.get(i).filter(|l| l.raw == p) {
                return l.clone();
            }
            let map = by_text.get_or_insert_with(|| old.lines.iter().map(|l| (l.raw.as_str(), l)).collect());
            match map.get(p) {
                Some(l) => (*l).clone(),
                None => Line::parse(p),
            }
        })
    }

    pub fn from_bytes(bytes: &[u8]) -> Document {
        match std::str::from_utf8(bytes) {
            Ok(text) => Document::parse(text),
            Err(_) => {
                let text: String = bytes.iter().map(|&b| b as char).collect();
                let mut doc = Document::parse(&text);
                doc.not_utf8 = true;
                doc
            }
        }
    }

    pub fn to_text(&self) -> String {
        let eol = match self.eol {
            Eol::Lf => "\n",
            Eol::CrLf => "\r\n",
        };
        let mut out = String::with_capacity(self.lines.iter().map(|l| l.raw.len() + 2).sum());
        for (i, l) in self.lines.iter().enumerate() {
            out.push_str(&l.raw);
            if i + 1 < self.lines.len() || self.final_newline {
                out.push_str(eol);
            }
        }
        out
    }

    /// Apply edits. Edits must not overlap; they are applied from the bottom
    /// up so line numbers refer to the document before any edit.
    pub fn apply(&mut self, edits: &[TextEdit]) {
        let mut sorted: Vec<&TextEdit> = edits.iter().collect();
        sorted.sort_by(|a, b| b.line.cmp(&a.line).then(b.remove.cmp(&a.remove)));
        for e in sorted {
            let start = e.line.min(self.lines.len());
            let end = (e.line + e.remove).min(self.lines.len());
            self.lines.splice(start..end, e.insert.iter().map(|t| Line::parse(t)));
        }
    }

    /// Names declared by `0 FILE` lines (multi-part documents), lower-cased.
    pub fn embedded_files(&self) -> Vec<String> {
        self.lines
            .iter()
            .filter_map(|l| match l.kind.meta() {
                Some(("FILE", name)) if !name.is_empty() => Some(normalize_name(name)),
                _ => None,
            })
            .collect()
    }
}

/// Lookup key for a file reference: lower case, forward slashes.
pub fn normalize_name(name: &str) -> String {
    name.trim().replace('\\', "/").to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_doubled_carriage_return_is_read_as_one_line_ending() {
        let d = Document::parse("0 a\r\r\n3 16 0 0 0 1 0 0 0 1 0\r\r\n");
        assert_eq!((d.lines.len(), d.eol, d.lines[0].raw.as_str()), (2, Eol::CrLf, "0 a"));
        assert_eq!(d.to_text(), "0 a\r\n3 16 0 0 0 1 0 0 0 1 0\r\n");
    }

    const SAMPLE: &str = "0 Brick  2 x  4\r\n0 Name: 3001.dat\r\n\r\n0 BFC CERTIFY CCW\r\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\3001s01.dat\r\n4 16 -40 0 -20 -40 24 -20 40 24 -20 40 0 -20\r\n2 24 0.5000 1 2 3 4 5\r\n0\r\n";

    #[test]
    fn round_trips_exactly() {
        let doc = Document::parse(SAMPLE);
        assert_eq!(doc.eol, Eol::CrLf);
        assert!(!doc.mixed_eol);
        assert_eq!(doc.to_text(), SAMPLE);
        let no_nl = "0 a\n0 b";
        assert_eq!(Document::parse(no_nl).to_text(), no_nl);
    }

    #[test]
    fn parses_all_line_types() {
        let doc = Document::parse(SAMPLE);
        assert_eq!(doc.lines[0].kind, Kind::Comment("Brick  2 x  4".into()));
        assert_eq!(doc.lines[3].kind.meta(), Some(("BFC", "CERTIFY CCW")));
        let Kind::Ref(r) = &doc.lines[4].kind else { panic!() };
        assert_eq!(r.file, "s\\3001s01.dat");
        assert_eq!(r.determinant(), 1.0);
        assert!(matches!(doc.lines[5].kind, Kind::Quad(_)));
        assert_eq!(doc.lines[6].colour, Some(Colour::EDGE));
        assert_eq!(doc.lines[7].kind, Kind::Comment(String::new()));
    }

    #[test]
    fn file_names_may_contain_spaces() {
        let l = Line::parse("1 4 0 0 0 1 0 0 0 1 0 0 0 1 my part.dat ");
        let Kind::Ref(r) = l.kind else { panic!() };
        assert_eq!(r.file, "my part.dat");
    }

    #[test]
    fn reports_bad_lines() {
        for bad in [
            "3 16 0 0 0 1 1 1",
            "2 24 0 0 0 1 1 1 9",
            "4 x 0 0 0 1 0 0 1 1 0 0 1 0",
            "2 24 0 0 0 1 one 1",
            "7 1 2 3",
            "1 16 0 0 0 1 0 0 0 1 0 0 0 1",
        ] {
            assert!(matches!(Line::parse(bad).kind, Kind::Invalid(_)), "{bad}");
        }
    }

    #[test]
    fn direct_colours() {
        assert_eq!(Colour::parse("0x2FF0000"), Some(Colour::Direct(0x2FF0000)));
        assert_eq!(Colour::parse("#2FF0000"), Some(Colour::Direct(0x2FF0000)));
        assert_eq!(Colour::parse("0x"), None);
        assert_eq!(Colour::parse("-1"), None);
    }

    #[test]
    fn edits_apply_bottom_up() {
        let mut doc = Document::parse("0 a\n0 b\n0 c\n");
        doc.apply(&[TextEdit::delete(0), TextEdit::replace_many(2, vec!["0 c1".into(), "0 c2".into()]), TextEdit::insert(1, "0 new")]);
        assert_eq!(doc.to_text(), "0 new\n0 b\n0 c1\n0 c2\n");
    }

    #[test]
    fn latin1_fallback() {
        let doc = Document::from_bytes(b"0 Author: J\xf8rgen\n");
        assert!(doc.not_utf8);
        assert_eq!(doc.lines[0].kind.meta(), Some(("Author:", "Jørgen")));
    }

    #[test]
    fn parse_reusing_matches_a_fresh_parse() {
        let old = Document::parse("0 a\r\n2 24 0 0 0 1 1 1\r\n3 16 0 0 0 1 0 0 0 1 0\r\n");
        for t in ["0 a\r\n3 16 0 0 0 1 0 0 0 1 0\r\n", "2 24 0 0 0 1 1 1\n0 b\n0 a", "", "\u{feff}0 a\n"] {
            let (a, b) = (Document::parse_reusing(t, &old), Document::parse(t));
            assert_eq!(a.lines, b.lines, "{t:?}");
            assert_eq!((a.eol, a.final_newline, a.had_bom, a.mixed_eol), (b.eol, b.final_newline, b.had_bom, b.mixed_eol), "{t:?}");
        }
    }

    #[test]
    fn lpe_helper_vertices_round_trip() {
        let l = Line::parse("0 !LPE VERTEX 1.5 -2 0");
        assert_eq!(l.kind.line_type(), Some(0));
        assert_eq!(l.kind.vertices().len(), 1);
        assert_eq!(format_kind("", &l.kind), "0 !LPE VERTEX 1.5 -2 0");
        assert!(matches!(Line::parse("0 !LPE VERTEX a b c").kind, Kind::Comment(_)));
    }

}
