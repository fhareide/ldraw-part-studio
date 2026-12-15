//! Part checks. Each issue names a line, a stable code, and where one is
//! safe, a fix expressed as text edits (so the editor can preview and undo it
//! like any other edit).

use crate::geometry::{QuadShape, V3, corner_angle, min_triangle_angle, quad_shape, quad_warp_deg};
use crate::header::{Header, check_header};
use crate::library::Library;
use crate::model::{Colour, Document, Kind, Line, TextEdit, Vertex, format_kind, normalize_name};
use crate::round::{Precision, round_line};
use serde::Serialize;
use std::collections::HashMap;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub enum Severity {
    Info,
    Warning,
    Error,
}

#[derive(Clone, Debug, Serialize)]
pub struct Fix {
    pub label: String,
    pub edits: Vec<TextEdit>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Issue {
    /// 0-based line index, or `None` for a file-level issue.
    pub line: Option<usize>,
    pub severity: Severity,
    pub code: &'static str,
    pub message: String,
    pub fix: Option<Fix>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CheckConfig {
    /// A triangle (or quad corner) with an angle below this is collinear.
    pub collinear_deg: f64,
    /// A quad bent more than this is a warning...
    pub coplanar_warn_deg: f64,
    /// ...and more than this, an error.
    pub coplanar_error_deg: f64,
    pub precision: Precision,
    /// Report numbers with more decimals than `precision`.
    pub check_precision: bool,
    /// Check the official header (only for files that have one).
    pub check_header: bool,
}

impl Default for CheckConfig {
    fn default() -> Self {
        CheckConfig {
            collinear_deg: 0.025,
            coplanar_warn_deg: 1.0,
            coplanar_error_deg: 3.0,
            precision: Precision::default(),
            check_precision: true,
            check_header: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Context<'a> {
    /// Path or name of the file, used for the Name: check and self references.
    pub file_name: Option<&'a str>,
    /// Folder of the file, for references found next to it.
    pub base_dir: Option<&'a Path>,
    pub library: Option<&'a Library>,
}

fn vf<const N: usize>(v: &[Vertex; N]) -> [V3; N] {
    v.map(|x| x.f())
}

fn issue(line: usize, severity: Severity, code: &'static str, message: impl Into<String>) -> Issue {
    Issue { line: Some(line), severity, code, message: message.into(), fix: None }
}

impl Issue {
    fn with_fix(mut self, label: impl Into<String>, edits: Vec<TextEdit>) -> Issue {
        self.fix = Some(Fix { label: label.into(), edits });
        self
    }
}

fn tri_text(l: &Line, v: [Vertex; 3]) -> String {
    format_kind(&l.colour_raw, &Kind::Tri(v))
}

fn quad_text(l: &Line, v: [Vertex; 4]) -> String {
    format_kind(&l.colour_raw, &Kind::Quad(v))
}

/// Identical-vertex pairs in a polygon (exact decimal equality).
fn identical_pairs(v: &[Vertex]) -> Vec<(usize, usize)> {
    let mut out = vec![];
    for i in 0..v.len() {
        for j in i + 1..v.len() {
            if v[i] == v[j] {
                out.push((i, j));
            }
        }
    }
    out
}

/// Key for spotting duplicate geometry: values quantised to 1e-6.
fn qv(v: &Vertex) -> [i64; 3] {
    v.f().map(|c| (c * 1e6).round() as i64)
}

/// What makes two lines duplicates: type, colour, sorted vertices and file.
type DuplicateKey = (u8, Option<Colour>, Vec<[i64; 3]>, String);

fn duplicate_key(l: &Line) -> Option<DuplicateKey> {
    let ty = l.kind.line_type()?;
    let (verts, file) = match &l.kind {
        Kind::Ref(r) => {
            let mut v = vec![qv(&r.pos)];
            v.extend(r.mat.chunks(3).map(|c| qv(&Vertex::new(c[0], c[1], c[2]))));
            (v, normalize_name(&r.file))
        }
        Kind::Line(_) | Kind::Tri(_) | Kind::Quad(_) => {
            let mut v: Vec<_> = l.kind.vertices().iter().map(qv).collect();
            v.sort();
            (v, String::new())
        }
        Kind::Cond(c) => {
            let mut ends = vec![qv(&c[0]), qv(&c[1])];
            let mut ctrl = vec![qv(&c[2]), qv(&c[3])];
            ends.sort();
            ctrl.sort();
            ends.extend(ctrl);
            (ends, String::new())
        }
        _ => return None,
    };
    Some((ty, l.colour, verts, file))
}

pub fn check(doc: &Document, ctx: &Context, cfg: &CheckConfig) -> Vec<Issue> {
    let mut out = Vec::new();

    if doc.not_utf8 {
        out.push(Issue {
            line: None,
            severity: Severity::Warning,
            code: "encoding",
            message: "file is not UTF-8 (read as Latin-1)".into(),
            fix: None,
        });
    }
    if doc.mixed_eol {
        out.push(Issue {
            line: None,
            severity: Severity::Info,
            code: "mixed-line-endings",
            message: "file mixes CRLF and LF line endings".into(),
            fix: None,
        });
    }

    let embedded = doc.embedded_files();
    let is_mpd = !embedded.is_empty();
    let header = Header::read(doc);
    if cfg.check_header && !is_mpd && header.is_library_file() {
        check_header(doc, ctx.file_name, &mut out);
    }
    let own_name = header.name.as_ref().map(|(_, n)| normalize_name(n));

    let mut seen: HashMap<_, usize> = HashMap::new();
    let mut certify: Option<usize> = None;
    let mut first_geometry: Option<usize> = None;
    let mut has_geometry = false;

    for (i, l) in doc.lines.iter().enumerate() {
        if let Kind::Invalid(why) = &l.kind {
            out.push(issue(i, Severity::Error, "syntax", why.clone()));
            continue;
        }
        if l.kind.is_geometry() {
            has_geometry = true;
            first_geometry.get_or_insert(i);
        }

        if let Some(c) = l.colour {
            check_colour(i, l, c, ctx, &mut out);
        }

        match &l.kind {
            Kind::Comment(_) => check_meta(doc, i, l, &mut certify, first_geometry, &mut out),
            Kind::Ref(r) => {
                let det = r.determinant();
                if det.abs() < 1e-9 {
                    out.push(issue(i, Severity::Error, "singular-matrix", "the matrix is singular (determinant 0)"));
                }
                let target = normalize_name(&r.file);
                if own_name.as_deref() == Some(target.as_str()) {
                    out.push(issue(i, Severity::Error, "self-reference", "file references itself"));
                } else if let Some(lib) = ctx.library {
                    let local = || ctx.base_dir.is_some_and(|d| d.join(target.replace('/', std::path::MAIN_SEPARATOR_STR)).is_file());
                    if lib.resolve(&r.file).is_none() && !embedded.contains(&target) && !local() {
                        out.push(issue(i, Severity::Error, "missing-file", format!("'{}' was not found in the library", r.file)));
                    }
                }
            }
            Kind::Line(v) => {
                if v[0] == v[1] {
                    out.push(
                        issue(i, Severity::Error, "identical-vertices", "both end points are the same")
                            .with_fix("Delete the line", vec![TextEdit::delete(i)]),
                    );
                }
            }
            Kind::Cond(v) => {
                if v[0] == v[1] {
                    out.push(
                        issue(i, Severity::Error, "identical-vertices", "both end points are the same")
                            .with_fix("Delete the line", vec![TextEdit::delete(i)]),
                    );
                } else if v[2] == v[3] {
                    out.push(issue(i, Severity::Error, "cond-controls-identical", "the two control points are the same"));
                }
            }
            Kind::Tri(v) => check_tri(i, v, cfg, &mut out),
            Kind::Quad(v) => check_quad(i, l, v, cfg, &mut out),
            Kind::Helper(_) => out.push(
                issue(i, Severity::Warning, "helper-vertex", "helper vertex (0 !LPE VERTEX): remove before submitting")
                    .with_fix("Remove every helper vertex", helper_removal(doc)),
            ),
            Kind::Empty | Kind::Invalid(_) => {}
        }

        if let Some(key) = duplicate_key(l) {
            if let Some(&first) = seen.get(&key) {
                out.push(
                    issue(i, Severity::Error, "duplicate", format!("same as line {}", first + 1))
                        .with_fix("Delete the duplicate", vec![TextEdit::delete(i)]),
                );
            } else {
                seen.insert(key, i);
            }
        }

        if cfg.check_precision
            && let Some(text) = round_line(l, cfg.precision)
        {
            out.push(
                issue(
                    i,
                    Severity::Info,
                    "precision",
                    format!(
                        "more than {} decimals{}",
                        cfg.precision.coords,
                        if matches!(l.kind, Kind::Ref(_)) { format!(" (matrix: {})", cfg.precision.matrix) } else { String::new() }
                    ),
                )
                .with_fix("Round", vec![TextEdit::replace(i, text)]),
            );
        }
    }

    if has_geometry && certify.is_none() && !is_mpd && header.is_library_file() {
        let nocertify = doc.lines.iter().any(|l| matches!(l.kind.meta(), Some(("BFC", r)) if r.starts_with("NOCERTIFY")));
        if !nocertify {
            out.push(Issue {
                line: None,
                severity: Severity::Warning,
                code: "bfc-uncertified",
                message: "no '0 BFC CERTIFY CCW' line".into(),
                fix: None,
            });
        }
    }
    out
}

fn check_colour(i: usize, l: &Line, c: Colour, ctx: &Context, out: &mut Vec<Issue>) {
    if let Some(lib) = ctx.library.filter(|lib| !lib.colours.is_empty()) {
        if !lib.colours.is_valid(c) {
            out.push(issue(i, Severity::Error, "unknown-colour", format!("colour '{}' is not in LDConfig.ldr", l.colour_raw)));
        }
    } else if let Colour::Direct(v) = c
        && v >> 24 != 2
    {
        out.push(issue(i, Severity::Error, "unknown-colour", format!("'{}' is not a 0x2RRGGBB direct colour", l.colour_raw)));
    }
    if c == Colour::EDGE && matches!(l.kind, Kind::Tri(_) | Kind::Quad(_)) {
        out.push(
            issue(i, Severity::Error, "edge-colour-on-face", "colour 24 (edge colour) used on a face")
                .with_fix("Use colour 16", vec![TextEdit::replace(i, format_kind("16", &l.kind))]),
        );
    }
}

fn check_meta(doc: &Document, i: usize, l: &Line, certify: &mut Option<usize>, first_geometry: Option<usize>, out: &mut Vec<Issue>) {
    let Some(("BFC", rest)) = l.kind.meta() else { return };
    let words: Vec<&str> = rest.split_whitespace().collect();
    let valid = matches!(
        words.as_slice(),
        ["CERTIFY"]
            | ["CERTIFY", "CCW" | "CW"]
            | ["NOCERTIFY"]
            | ["CCW" | "CW"]
            | ["CLIP"]
            | ["CLIP", "CCW" | "CW"]
            | ["CCW" | "CW", "CLIP"]
            | ["NOCLIP"]
            | ["INVERTNEXT"]
    );
    if !valid {
        out.push(issue(i, Severity::Error, "bfc-syntax", format!("unknown BFC statement '{rest}'")));
        return;
    }
    match words[0] {
        "CERTIFY" => {
            if certify.is_some() {
                out.push(issue(i, Severity::Warning, "bfc-certify-repeated", "BFC CERTIFY appears more than once"));
            }
            certify.get_or_insert(i);
            if first_geometry.is_some_and(|g| g < i) {
                out.push(issue(i, Severity::Error, "bfc-certify-late", "BFC CERTIFY must come before the first geometry line"));
            }
            if words.get(1) == Some(&"CW") {
                out.push(issue(i, Severity::Info, "bfc-cw", "CW winding; new parts should use CCW"));
            }
        }
        "INVERTNEXT" => {
            let next = doc.lines[i + 1..].iter().find(|n| n.kind != Kind::Empty);
            if !matches!(next.map(|n| &n.kind), Some(Kind::Ref(_))) {
                out.push(issue(i, Severity::Error, "bfc-invertnext", "BFC INVERTNEXT must be followed by a type 1 line"));
            }
        }
        _ => {}
    }
}

fn check_tri(i: usize, v: &[Vertex; 3], cfg: &CheckConfig, out: &mut Vec<Issue>) {
    if !identical_pairs(v).is_empty() {
        out.push(
            issue(i, Severity::Error, "identical-vertices", "triangle has identical vertices")
                .with_fix("Delete the triangle", vec![TextEdit::delete(i)]),
        );
        return;
    }
    let a = min_triangle_angle(vf(v));
    if a < cfg.collinear_deg {
        out.push(
            issue(i, Severity::Error, "collinear", format!("triangle is collinear (smallest angle {a:.4}°)"))
                .with_fix("Delete the triangle", vec![TextEdit::delete(i)]),
        );
    }
}

fn check_quad(i: usize, l: &Line, v: &[Vertex; 4], cfg: &CheckConfig, out: &mut Vec<Issue>) {
    let pairs = identical_pairs(v);
    if !pairs.is_empty() {
        let mut e = issue(i, Severity::Error, "identical-vertices", "quad has identical vertices");
        // One repeated neighbour: the quad is really a triangle.
        if let [(a, b)] = pairs.as_slice()
            && (b - a == 1 || (*a == 0 && *b == 3))
        {
            let keep: Vec<Vertex> = (0..4).filter(|k| k != b).map(|k| v[k]).collect();
            e = e.with_fix("Replace with a triangle", vec![TextEdit::replace(i, tri_text(l, keep.try_into().unwrap()))]);
        }
        out.push(e);
        return;
    }
    let f = vf(v);
    for k in 0..4 {
        let a = corner_angle(&f, k);
        if a > 180.0 - cfg.collinear_deg {
            let keep: Vec<Vertex> = (0..4).filter(|&j| j != k).map(|j| v[j]).collect();
            out.push(
                issue(i, Severity::Error, "collinear", format!("vertex {} lies on the edge between its neighbours", k + 1))
                    .with_fix("Replace with a triangle", vec![TextEdit::replace(i, tri_text(l, keep.try_into().unwrap()))]),
            );
            return;
        }
        if a < cfg.collinear_deg {
            out.push(issue(i, Severity::Error, "collinear", format!("corner {} has a zero angle", k + 1)));
            return;
        }
    }
    let split = |a: usize| -> Vec<String> {
        let t1 = [v[a], v[(a + 1) % 4], v[(a + 2) % 4]];
        let t2 = [v[(a + 2) % 4], v[(a + 3) % 4], v[a]];
        vec![tri_text(l, t1), tri_text(l, t2)]
    };
    match quad_shape(f) {
        QuadShape::Bowtie => {
            let mut e = issue(i, Severity::Error, "bowtie", "quad vertices are in the wrong order (bow-tie)");
            for order in [[0, 1, 3, 2], [0, 2, 1, 3]] {
                let p = order.map(|k| v[k]);
                if quad_shape(vf(&p)) == QuadShape::Convex {
                    e = e.with_fix("Reorder the vertices (check the winding afterwards)", vec![TextEdit::replace(i, quad_text(l, p))]);
                    break;
                }
            }
            out.push(e);
            return;
        }
        QuadShape::Concave(r) => {
            out.push(
                issue(i, Severity::Error, "concave", format!("quad is concave at vertex {}", r + 1))
                    .with_fix("Split into two triangles", vec![TextEdit::replace_many(i, split(r))]),
            );
            return;
        }
        QuadShape::Convex | QuadShape::Degenerate => {}
    }
    let warp = quad_warp_deg(f);
    if warp > cfg.coplanar_warn_deg {
        let severity = if warp > cfg.coplanar_error_deg { Severity::Error } else { Severity::Warning };
        out.push(
            issue(i, severity, "not-coplanar", format!("quad is bent by {warp:.3}°"))
                .with_fix("Split into two triangles", vec![TextEdit::replace_many(i, split(0))]),
        );
    }
}

/// Apply every available fix once, skipping fixes whose lines overlap an
/// earlier one. Returns the number of fixes applied. Run it again (with a
/// fresh check) to settle fixes that interact.
pub fn apply_fixes(doc: &mut Document, issues: &[Issue], wanted: impl Fn(&Issue) -> bool) -> usize {
    let mut taken = std::collections::HashSet::new();
    let mut edits = vec![];
    let mut n = 0;
    for is in issues.iter().filter(|i| wanted(i)) {
        let Some(fix) = &is.fix else { continue };
        let lines: Vec<usize> = fix.edits.iter().map(|e| e.line).collect();
        if lines.iter().any(|l| taken.contains(l)) {
            continue;
        }
        taken.extend(lines);
        edits.extend(fix.edits.iter().cloned());
        n += 1;
    }
    doc.apply(&edits);
    n
}

/// Edits that delete every helper vertex (`0 !LPE VERTEX`) in the file.
pub fn helper_removal(doc: &Document) -> Vec<TextEdit> {
    (0..doc.lines.len()).filter(|&i| matches!(doc.lines[i].kind, Kind::Helper(_))).map(TextEdit::delete).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str) -> Vec<Issue> {
        let cfg = CheckConfig { check_header: false, ..Default::default() };
        check(&Document::parse(text), &Context::default(), &cfg)
    }

    fn codes(text: &str) -> Vec<&'static str> {
        run(text).into_iter().map(|i| i.code).collect()
    }

    #[test]
    fn clean_geometry_passes() {
        assert!(codes("0 t\n0 BFC CERTIFY CCW\n4 16 0 0 0 1 0 0 1 1 0 0 1 0\n3 16 0 0 0 1 0 0 0 1 0\n2 24 0 0 0 1 0 0\n").is_empty());
    }

    #[test]
    fn helper_vertices_are_flagged_with_a_fix_for_all() {
        let text = "0 t\n0 BFC CERTIFY CCW\n0 !LPE VERTEX 1 2 3\n3 16 0 0 0 1 0 0 0 1 0\n0 !LPE VERTEX 4 5 6\n";
        let issues = run(text);
        let h: Vec<_> = issues.iter().filter(|i| i.code == "helper-vertex").collect();
        assert_eq!(h.len(), 2);
        assert_eq!(helper_removal(&Document::parse(text)).len(), 2);
    }

    #[test]
    fn geometry_errors() {
        assert_eq!(codes("3 16 0 0 0 1 0 0 2 0 0"), ["collinear"]);
        assert_eq!(codes("3 16 0 0 0 0 0 0 2 0 0"), ["identical-vertices"]);
        assert_eq!(codes("4 16 0 0 0 1 1 0 1 0 0 0 1 0"), ["bowtie"]);
        assert_eq!(codes("4 16 0 0 0 2 0 0 0.5 0.5 0 0 2 0"), ["concave"]);
        assert_eq!(codes("4 16 0 0 0 1 0 0 1 1 0.1 0 1 0"), ["not-coplanar"]);
        assert_eq!(codes("4 16 0 0 0 1 0 0 2 0 0 0 1 0"), ["collinear"]);
        assert_eq!(codes("2 24 1 1 1 1 1 1"), ["identical-vertices"]);
        assert_eq!(codes("5 24 0 0 0 1 0 0 1 1 1 1 1 1"), ["cond-controls-identical"]);
        assert_eq!(codes("3 24 0 0 0 1 0 0 0 1 0"), ["edge-colour-on-face"]);
        assert_eq!(codes("1 16 0 0 0 1 0 0 0 0 0 0 0 1 stud.dat"), ["singular-matrix"]);
    }

    #[test]
    fn duplicates_ignore_vertex_order() {
        let c = codes("3 16 0 0 0 1 0 0 0 1 0\n3 16 1 0 0 0 1 0 0 0 0\n");
        assert_eq!(c, ["duplicate"]);
    }

    #[test]
    fn bfc_rules() {
        assert_eq!(codes("0 BFC CERTIFY CW"), ["bfc-cw"]);
        assert_eq!(codes("0 BFC CERTIFY CCWW"), ["bfc-syntax"]);
        assert_eq!(codes("0 BFC INVERTNEXT\n2 24 0 0 0 1 0 0"), ["bfc-invertnext"]);
        assert_eq!(codes("2 24 0 0 0 1 0 0\n0 BFC CERTIFY CCW"), ["bfc-certify-late"]);
    }

    #[test]
    fn fixes_resolve_issues() {
        let text = "0 BFC CERTIFY CCW\n4 16 0 0 0 1 1 0 1 0 0 0 1 0\n4 16 0 0 0 2 0 0 0.5 0.5 0 0 2 0\n4 16 0 0 0 1 0 0 1 1 0.1 0 1 0\n4 16 0 0 0 1 0 0 1 1 0 1 1 0\n3 16 0 0 0 1 0 0 0 1.00001 0\n";
        let mut doc = Document::parse(text);
        let cfg = CheckConfig { check_header: false, ..Default::default() };
        for _ in 0..3 {
            let issues = check(&doc, &Context::default(), &cfg);
            apply_fixes(&mut doc, &issues, |_| true);
        }
        let left = check(&doc, &Context::default(), &cfg);
        assert!(left.is_empty(), "{left:#?}\n{}", doc.to_text());
    }
}
