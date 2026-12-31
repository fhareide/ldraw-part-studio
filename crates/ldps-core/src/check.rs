//! Part checks. Each issue names a line, a stable code, and where one is
//! safe, a fix expressed as text edits (so the editor can preview and undo it
//! like any other edit).

use crate::edit::{delete_lines, with_inverts};
use crate::geometry::{QuadShape, V3, angle_deg, corner_angle, min_triangle_angle, quad_shape, quad_warp_deg, sub};
use crate::header::{Header, check_header};
use crate::library::{Library, locate};
use crate::model::{Colour, Document, Kind, Line, TextEdit, Vertex, format_kind, normalize_name};
use crate::round::{Precision, round_line};
use crate::tools::collapse;
use serde::Serialize;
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
    /// The other line it is about (0-based): the one it overlaps or repeats.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub other: Option<usize>,
    /// The points that are wrong, where the message is about some.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub at: Vec<[f64; 3]>,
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
    /// Warn about risky T-junctions. [`check`] leaves this to the caller,
    /// which knows what the subfiles draw: see [`crate::tjunction::issues`].
    pub tjunctions: bool,
    /// The `0 Author:` value a missing author line is filled in with
    /// (empty: no fix).
    pub author: String,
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
            tjunctions: false,
            author: String::new(),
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
    /// Files open in the editor but maybe not saved yet (normalised names,
    /// `s/2019s01.dat`): a reference to one is not missing.
    pub open: &'a [String],
}

fn vf<const N: usize>(v: &[Vertex; N]) -> [V3; N] {
    v.map(|x| x.f())
}

fn issue(line: usize, severity: Severity, code: &'static str, message: impl Into<String>) -> Issue {
    Issue { line: Some(line), severity, code, message: message.into(), fix: None, other: None, at: vec![] }
}

impl Issue {
    /// Whether this is the one note of [`sum_up_precision`].
    pub fn is_precision_sum(&self) -> bool {
        self.code == "precision" && self.line.is_none()
    }

    fn with_other(mut self, line: usize) -> Issue {
        self.other = Some(line);
        self
    }

    pub(crate) fn with_fix(mut self, label: impl Into<String>, edits: Vec<TextEdit>) -> Issue {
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
pub(crate) fn quantise(v: &Vertex) -> [i64; 3] {
    qv(v)
}

fn qv(v: &Vertex) -> [i64; 3] {
    // Exact for up to six decimals (nearly every line), without going through f64.
    [v.x, v.y, v.z].map(|c| c.to_fixed(6).unwrap_or_else(|| (c.to_f64() * 1e6).round() as i64))
}

/// What makes two lines duplicates: type, sorted vertices (for a subfile:
/// its position and matrix rows, never more than four) and, for subfiles,
/// colour and file. As on the Parts Tracker, colour does not matter for
/// types 2 to 5, and conditional lines match on their end points alone.
type DuplicateKey = (u8, Option<Colour>, [[i64; 3]; 4], String);

fn duplicate_key(l: &Line) -> Option<DuplicateKey> {
    let ty = l.kind.line_type()?;
    let mut v = [[0i64; 3]; 4];
    let file = match &l.kind {
        Kind::Ref(r) => {
            v[0] = qv(&r.pos);
            for (k, c) in r.mat.chunks(3).enumerate() {
                v[k + 1] = qv(&Vertex::new(c[0], c[1], c[2]));
            }
            normalize_name(&r.file)
        }
        Kind::Line(_) | Kind::Tri(_) | Kind::Quad(_) => {
            let vs = l.kind.vertices();
            for (k, x) in vs.iter().enumerate() {
                v[k] = qv(x);
            }
            v[..vs.len()].sort();
            String::new()
        }
        Kind::Cond(c) => {
            v[0] = qv(&c[0]);
            v[1] = qv(&c[1]);
            v[..2].sort();
            String::new()
        }
        _ => return None,
    };
    let colour = if ty == 1 { l.colour } else { None };
    Some((ty, colour, v, file))
}

pub fn check(doc: &Document, ctx: &Context, cfg: &CheckConfig) -> Vec<Issue> {
    let mut out = Vec::new();

    if doc.not_utf8 {
        out.push(Issue {
            other: None,
            at: vec![],
            line: None,
            severity: Severity::Warning,
            code: "encoding",
            message: "file is not UTF-8 (read as Latin-1)".into(),
            fix: None,
        });
    }
    if doc.mixed_eol {
        out.push(Issue {
            other: None,
            at: vec![],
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
        let from = out.len();
        check_header(doc, ctx.file_name, &mut out);
        crate::header::add_insert_fixes(doc, ctx.file_name, &cfg.author, &mut out[from..]);
        crate::header::check_duplicates(doc, &mut out);
    }
    let own_name = header.name.as_ref().map(|(_, n)| normalize_name(n));
    // Files with an official header get the Parts Tracker's rules too.
    let tracker = cfg.check_header && !is_mpd && header.is_library_file();
    if tracker {
        crate::tracker::check_body(doc, &mut out);
    }

    // The names this file is known by, for references that lead back to it.
    let mut own_names: Vec<String> = own_name.iter().cloned().collect();
    if let Some(f) = ctx.file_name.filter(|_| own_names.is_empty()) {
        let n = normalize_name(f);
        own_names.push(n.rsplit('/').next().unwrap_or(&n).to_string());
    }
    let mut subfiles = (ctx.library.is_some() || ctx.base_dir.is_some())
        .then(|| crate::refcheck::Subfiles::new(ctx.library, ctx.base_dir, own_names));
    // The line of a '0 BFC INVERTNEXT' waiting for its reference.
    let mut invertnext: Option<usize> = None;

    let mut seen: rustc_hash::FxHashMap<DuplicateKey, usize> = Default::default();
    let mut certify: Option<usize> = None;
    let mut first_geometry: Option<usize> = None;
    let mut has_geometry = false;

    for (i, l) in doc.lines.iter().enumerate() {
        if let Kind::Invalid(why) = &l.kind {
            out.push(issue(i, Severity::Error, "syntax", why.clone()));
            continue;
        }
        let inverted = if l.kind == Kind::Empty { invertnext } else { invertnext.take() };
        if matches!(l.kind.meta(), Some(("BFC", rest)) if rest.split_whitespace().last() == Some("INVERTNEXT")) {
            invertnext = Some(i);
        }
        if l.kind.is_geometry() {
            has_geometry = true;
            first_geometry.get_or_insert(i);
        }

        if let Some(c) = l.colour {
            check_colour(i, l, c, ctx, &mut out);
        }

        match &l.kind {
            Kind::Comment(_) => check_meta(doc, i, l, &mut certify, first_geometry, tracker, &mut out),
            Kind::Ref(r) => {
                let det = r.determinant();
                if det.abs() < 1e-9 {
                    out.push(issue(i, Severity::Error, "singular-matrix", "the matrix is singular (determinant 0)"));
                }
                let target = normalize_name(&r.file);
                check_ref_name(i, l, r, tracker, &mut out);
                if let Some(s) = subfiles.as_mut().filter(|_| !embedded.contains(&target)) {
                    s.check_ref(i, &l.colour_raw, r, inverted, &mut out);
                }
                if own_name.as_deref() == Some(target.as_str()) {
                    out.push(issue(i, Severity::Error, "self-reference", "file references itself"));
                } else if let Some(lib) = ctx.library
                    && lib.resolve(&target).is_none()
                    && !embedded.contains(&target)
                    && locate(Some(lib), ctx.base_dir, &target).is_none()
                {
                    let (severity, code, message) = if ctx.open.contains(&target) {
                        (Severity::Info, "unsaved-subfile", "is open, but not saved where this part finds it: next to the part, or in the p or parts folder of a library")
                    } else {
                        (Severity::Error, "missing-file", "was not found next to the part, in the library, or in the parts and p folders around the part")
                    };
                    out.push(issue(i, severity, code, format!("'{}' {message}", r.file)));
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
                } else if v[2..].iter().any(|c| c == &v[0] || c == &v[1]) {
                    out.push(issue(i, Severity::Error, "identical-vertices", "a control point is the same as an end point"));
                } else if v[2..].iter().any(|c| {
                    // The direction to the control point against the line's.
                    let a = angle_deg(sub(v[1].f(), v[0].f()), sub(c.f(), v[0].f()));
                    a.min(180.0 - a) < cfg.collinear_deg
                }) {
                    out.push(issue(i, Severity::Error, "collinear", "a control point lies on the line through the end points"));
                } else if cond_invisible(v) {
                    out.push(
                        issue(i, Severity::Error, "invisible-condline", "the control points are on opposite sides in one plane, so the line never shows")
                            .with_fix("Delete the line", vec![TextEdit::delete(i)]),
                    );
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
                        .with_other(first)
                        .with_fix("Delete the duplicate", delete_lines(&with_inverts(doc, &[i].into()))),
                );
            } else {
                seen.insert(key, i);
            }
        }

        // The Parts Tracker rejects numbers with more than five decimals.
        let too_long = tracker && crate::tracker::max_decimals(l) > 5;
        // Rounding to five places at most changes nothing on lines that pass.
        let base = if cfg.check_precision { cfg.precision } else { Precision { coords: 5, matrix: 5 } };
        let precision = Precision { coords: base.coords.min(5), matrix: base.matrix.min(5) };
        if (cfg.check_precision || too_long)
            && let Some(text) = round_line(l, precision)
        {
            let message = if too_long {
                "more than 5 decimals: the Parts Tracker rejects it".to_string()
            } else {
                format!(
                    "more than {} decimals{}",
                    cfg.precision.coords,
                    if matches!(l.kind, Kind::Ref(_)) { format!(" (matrix: {})", cfg.precision.matrix) } else { String::new() }
                )
            };
            let severity = if too_long { Severity::Error } else { Severity::Info };
            out.push(issue(i, severity, "precision", message).with_fix("Round", vec![TextEdit::replace(i, text)]));
        }
    }

    // Coplanar faces lying on top of one another: the Parts Tracker rejects them.
    // Faces with a geometry error take no part; the loop above found them.
    let broken: rustc_hash::FxHashSet<usize> = out
        .iter()
        .filter(|is| {
            is.severity == Severity::Error && matches!(is.code, "identical-vertices" | "collinear" | "bowtie" | "concave" | "not-coplanar")
        })
        .filter_map(|is| is.line)
        .collect();
    for (i, other) in crate::overlap::find_with(doc, cfg, Some(&|i| !broken.contains(&i))) {
        out.push(issue(i, Severity::Error, "overlap", format!("overlaps line {} in the same plane", other + 1)).with_other(other));
    }

    // The Parts Tracker takes no part without '0 BFC CERTIFY CCW'.
    if has_geometry && certify.is_none() && !is_mpd && header.is_library_file() {
        out.push(Issue {
            other: None,
            at: vec![],
            line: None,
            severity: Severity::Error,
            code: "bfc-uncertified",
            message: "no '0 BFC CERTIFY CCW' line: the Parts Tracker requires it".into(),
            fix: Some(Fix { label: "Insert '0 BFC CERTIFY CCW' (then check the winding)".into(), edits: crate::header::certify_edits(doc) }),
        });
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
    if c == Colour::EDGE && matches!(l.kind, Kind::Tri(_) | Kind::Quad(_) | Kind::Ref(_)) {
        let what = if matches!(l.kind, Kind::Ref(_)) { "a subfile" } else { "a face" };
        out.push(
            issue(i, Severity::Error, "edge-colour-on-face", format!("colour 24 (edge colour) used on {what}"))
                .with_fix("Use colour 16", vec![TextEdit::replace(i, format_kind("16", &l.kind))]),
        );
    }
}

fn check_meta(
    doc: &Document,
    i: usize,
    l: &Line,
    certify: &mut Option<usize>,
    first_geometry: Option<usize>,
    tracker: bool,
    out: &mut Vec<Issue>,
) {
    let Some(("BFC", rest)) = l.kind.meta() else { return };
    let words: Vec<&str> = rest.split_whitespace().collect();
    // MLCad wrote these with a CERTIFY in front.
    if let ["CERTIFY", relic @ ..] = words.as_slice()
        && matches!(relic, ["CLIP"] | ["CLIP", "CCW" | "CW"] | ["NOCLIP"] | ["INVERTNEXT"])
    {
        let fixed = format!("0 BFC {}", relic.join(" "));
        out.push(
            issue(i, Severity::Warning, "bfc-mlcad", format!("'0 BFC {rest}' is left over from MLCad"))
                .with_fix(format!("Use '{fixed}'"), vec![TextEdit::replace(i, fixed)]),
        );
        if relic == ["INVERTNEXT"] && !matches!(doc.lines[i + 1..].iter().find(|n| n.kind != Kind::Empty).map(|n| &n.kind), Some(Kind::Ref(_))) {
            out.push(issue(i, Severity::Error, "bfc-invertnext", "BFC INVERTNEXT must be followed by a type 1 line"));
        }
        return;
    }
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
                if tracker {
                    out.push(issue(i, Severity::Error, "bfc-cw", "CW winding: the Parts Tracker requires CERTIFY CCW"));
                } else {
                    out.push(issue(i, Severity::Info, "bfc-cw", "CW winding; new parts should use CCW"));
                }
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

/// The reference's file name: `\\` between folders, and in a library file,
/// lower case without spaces.
fn check_ref_name(i: usize, l: &Line, r: &crate::model::SubfileRef, tracker: bool, out: &mut Vec<Issue>) {
    let with_file = |file: String| format_kind(&l.colour_raw, &Kind::Ref(crate::model::SubfileRef { file, ..r.clone() }));
    if r.file.contains('/') {
        out.push(
            issue(i, Severity::Error, "reference-slash", "folders in a reference are separated with '\\', not '/'")
                .with_fix("Use '\\'", vec![TextEdit::replace(i, with_file(r.file.replace('/', "\\")))]),
        );
    }
    if tracker && r.file.chars().any(char::is_uppercase) {
        out.push(
            issue(i, Severity::Warning, "reference-case", "file names in references are lower case")
                .with_fix("Use lower case", vec![TextEdit::replace(i, with_file(r.file.to_lowercase()))]),
        );
    }
    if tracker && r.file.contains(char::is_whitespace) {
        out.push(issue(i, Severity::Warning, "reference-space", "a file name in a reference has a space"));
    }
}

/// A conditional line whose control points lie on opposite sides of it in
/// one plane: from every view they fall on both sides, so it never shows.
/// LDPE's limit: the two directions to the control points more than 179.9°
/// apart.
pub(crate) fn cond_invisible(v: &[Vertex; 4]) -> bool {
    let [a, b, c1, c2] = vf(v);
    let d = sub(b, a);
    let dd = crate::geometry::dot(d, d);
    if dd == 0.0 {
        return false;
    }
    let off = |c: V3| {
        let t = crate::geometry::dot(sub(c, a), d) / dd;
        sub(c, [a[0] + t * d[0], a[1] + t * d[1], a[2] + t * d[2]])
    };
    angle_deg(off(c1), off(c2)) > 179.9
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
    if !identical_pairs(v).is_empty() {
        let e = issue(i, Severity::Error, "identical-vertices", "quad has identical vertices");
        // One repeated neighbour: the quad is really a triangle. Otherwise
        // it has no area.
        out.push(match collapse(l.kind.clone()) {
            Some(k) => e.with_fix("Replace with a triangle", vec![TextEdit::replace(i, format_kind(&l.colour_raw, &k))]),
            None => e.with_fix("Delete the quad", vec![TextEdit::delete(i)]),
        });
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

/// Put one note about the whole file in place of the problem of every line
/// with too many decimals. For a part that is still being built with more
/// decimals than it will have: a warning when the Parts Tracker would reject
/// it as it is.
pub fn sum_up_precision(doc: &Document, issues: &mut Vec<Issue>) {
    let (long, rest): (Vec<Issue>, Vec<Issue>) = std::mem::take(issues).into_iter().partition(|i| i.code == "precision");
    *issues = rest;
    if long.is_empty() {
        return;
    }
    let too_long = long.iter().filter_map(|i| i.line).filter(|&l| crate::tracker::max_decimals(&doc.lines[l]) > 5).count();
    let (severity, message) = if too_long > 0 {
        let s = "too many decimals for the Parts Tracker (it takes 5 at most): round them when the part is finished";
        (Severity::Warning, format!("{too_long} line(s) with {s}"))
    } else {
        (Severity::Info, format!("{} line(s) with more decimals than the finished part should have", long.len()))
    };
    let mut edits: Vec<TextEdit> = long.into_iter().filter_map(|i| i.fix).flat_map(|f| f.edits).collect();
    edits.sort_by_key(|e| e.line);
    issues.push(Issue { line: None, severity, code: "precision", message, fix: None, other: None, at: vec![] }.with_fix("Round the part", edits));
}

/// Edits that delete every helper vertex (`0 !LPE VERTEX`) in the file.
pub fn helper_removal(doc: &Document) -> Vec<TextEdit> {
    (0..doc.lines.len()).filter(|&i| matches!(doc.lines[i].kind, Kind::Helper(_))).map(TextEdit::delete).collect()
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_subfile_next_to_the_part_or_open_unsaved_is_not_missing() {
        use super::*;
        let root = std::env::temp_dir().join(format!("ldps-check-missing-{}", std::process::id()));
        let (lib_dir, part_dir) = (root.join("lib"), root.join("part"));
        std::fs::create_dir_all(lib_dir.join("parts")).unwrap();
        std::fs::create_dir_all(lib_dir.join("p")).unwrap();
        std::fs::create_dir_all(part_dir.join("s")).unwrap();
        std::fs::write(part_dir.join("s").join("xs01.dat"), "0 x\n3 16 0 0 0 1 0 0 0 1 1\n").unwrap();
        let lib = Library::open(&lib_dir).unwrap();
        let doc = Document::parse("0 x\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\xs01.dat\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\xs02.dat\n");
        let codes = |open: &[String]| {
            let ctx = Context { file_name: None, base_dir: Some(&part_dir), library: Some(&lib), open };
            check(&doc, &ctx, &CheckConfig::default()).into_iter().filter(|i| i.line.is_some_and(|l| l > 0)).map(|i| (i.line.unwrap(), i.code, i.severity)).collect::<Vec<_>>()
        };
        // s\xs01.dat is on disk next to the part; s\xs02.dat is not.
        assert_eq!(codes(&[]), vec![(2, "missing-file", Severity::Error)]);
        // Open in a tab but not saved: a note, not an error.
        assert_eq!(codes(&["s/xs02.dat".to_string()]), vec![(2, "unsaved-subfile", Severity::Info)]);
    }

    /// What the checks added for the LDPE audit report on the official
    /// library: `cargo test --release -p ldps-core library_sweep -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn library_sweep() {
        use crate::library::{find_library, ldraw_files};
        const CODES: &[&str] = &[
            "reference-slash",
            "reference-case",
            "reference-space",
            "moved-to",
            "recursive-reference",
            "empty-subfile",
            "flat-scaled",
            "flat-invertnext",
            "invisible-condline",
            "bfc-mlcad",
            "header-duplicate",
        ];
        let Some(root) = find_library() else { return };
        let lib = Library::open(&root).unwrap();
        let mut found: std::collections::BTreeMap<&str, Vec<String>> = Default::default();
        let files: Vec<_> = ldraw_files(&root.join("parts")).into_iter().chain(ldraw_files(&root.join("p"))).collect();
        for path in &files {
            let doc = Document::from_bytes(&crate::files::read(path).unwrap());
            let name = path.to_string_lossy();
            let ctx = Context { file_name: Some(&name), base_dir: path.parent(), library: Some(&lib), open: &[] };
            for i in check(&doc, &ctx, &CheckConfig::default()).into_iter().filter(|i| CODES.contains(&i.code)) {
                let line = i.line.map(|l| doc.lines[l].raw.trim().to_string()).unwrap_or_default();
                found.entry(i.code).or_default().push(format!("{}: {line} ({})", path.strip_prefix(&root).unwrap().display(), i.message));
            }
        }
        println!("{} files", files.len());
        for (code, list) in &found {
            println!("{code}: {}", list.len());
            for e in list.iter().take(8) {
                println!("    {e}");
            }
        }
    }

    /// `LDPS_PERF=file.dat cargo test --release -p ldps-core check_perf -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn check_perf() {
        use std::time::Instant;
        let Ok(path) = std::env::var("LDPS_PERF") else { return };
        let doc = Document::parse(&std::fs::read_to_string(&path).unwrap());
        let lib = crate::library::find_library().and_then(|r| Library::open(&r).ok());
        let dir = Path::new(&path).parent();
        let ctx = Context { file_name: Some(&path), base_dir: dir, library: lib.as_ref(), open: &[] };
        let cfg = CheckConfig::default();
        let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
        for pass in ["first", "again"] {
            let t = Instant::now();
            let n = check(&doc, &ctx, &cfg).len();
            println!("check ({pass}, with the library): {:.2} ms ({n} issues)", ms(t));
        }
        let ctx = Context { file_name: None, base_dir: None, library: None, open: &[] };
        let t = Instant::now();
        let n = check(&doc, &ctx, &cfg).len();
        println!("check: {:.2} ms ({n} issues)", ms(t));
        let t = Instant::now();
        let k = doc.lines.iter().filter_map(duplicate_key).count();
        println!("  duplicate_key: {:.2} ms ({k})", ms(t));
        let t = Instant::now();
        let k = doc.lines.iter().filter_map(|l| crate::round::round_line(l, cfg.precision)).count();
        println!("  round_line: {:.2} ms ({k})", ms(t));
        let t = Instant::now();
        let mut out = vec![];
        for (i, l) in doc.lines.iter().enumerate() {
            match &l.kind {
                Kind::Tri(v) => check_tri(i, v, &cfg, &mut out),
                Kind::Quad(v) => check_quad(i, l, v, &cfg, &mut out),
                _ => {}
            }
        }
        println!("  tri/quad: {:.2} ms", ms(t));
        let mut best = f64::MAX;
        let mut k = 0;
        for _ in 0..5 {
            let t = Instant::now();
            k = crate::overlap::find(&doc, &cfg).len();
            best = best.min(ms(t));
        }
        println!("  overlap: {best:.2} ms ({k}, best of 5)");
        let t = Instant::now();
        let k = crate::tjunction::issues(&doc, Default::default(), cfg.precision.coords).len();
        println!("  t-junctions: {:.2} ms ({k})", ms(t));
        let t = Instant::now();
        let _ = Header::read(&doc);
        let _ = doc.embedded_files();
        println!("  header + embedded: {:.2} ms", ms(t));
    }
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
        assert!(codes("0 t\n0 BFC CERTIFY CCW\n4 16 0 0 0 1 0 0 1 1 0 0 1 0\n3 16 0 0 0 0 1 0 -1 0 0\n2 24 0 0 0 1 0 0\n").is_empty());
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
    fn overlapping_faces_are_errors_once() {
        // A triangle inside a quad: an overlap, reported on the later line.
        let issues = run("4 16 0 0 0 2 0 0 2 2 0 0 2 0\n3 16 0.5 0.5 0 1.5 0.5 0 1 1.5 0\n");
        let found: Vec<_> = issues.iter().map(|i| (i.line, i.code, i.severity)).collect();
        assert_eq!(found, [(Some(1), "overlap", Severity::Error)]);
        assert!(issues[0].message.contains("line 1"));
        // An exact copy is only a duplicate.
        assert_eq!(codes("4 16 0 0 0 1 0 0 1 1 0 0 1 0\n4 16 0 1 0 1 1 0 1 0 0 0 0 0\n"), ["duplicate"]);
    }

    #[test]
    fn duplicates_ignore_vertex_order() {
        let c = codes("3 16 0 0 0 1 0 0 0 1 0\n3 16 1 0 0 0 1 0 0 0 0\n");
        assert_eq!(c, ["duplicate"]);
    }

    #[test]
    fn deleting_a_duplicate_subfile_takes_its_invertnext() {
        let r = |x: u32| format!("0 BFC INVERTNEXT\n1 16 {x} 0 0 1 0 0 0 1 0 0 0 1 a.dat\n");
        let mut doc = Document::parse(&format!("0 BFC CERTIFY CCW\n{}{}1 16 9 0 0 1 0 0 0 1 0 0 0 1 a.dat\n", r(0), r(0)));
        let issues = check(&doc, &Context::default(), &CheckConfig { check_header: false, ..Default::default() });
        assert_eq!(apply_fixes(&mut doc, &issues, |i| i.code == "duplicate"), 1);
        assert_eq!(doc.to_text(), format!("0 BFC CERTIFY CCW\n{}1 16 9 0 0 1 0 0 0 1 0 0 0 1 a.dat\n", r(0)));
    }

    #[test]
    fn duplicates_follow_the_parts_tracker() {
        // Types 2 to 5 ignore colour; conditional lines match on their end points.
        assert_eq!(codes("3 16 0 0 0 1 0 0 0 1 0\n3 4 1 0 0 0 1 0 0 0 0\n"), ["duplicate"]);
        assert_eq!(codes("5 24 0 0 0 1 0 0 0 1 0 0 -1 1\n5 24 1 0 0 0 0 0 0 1 1 0 -1 0\n"), ["duplicate"]);
        // Subfiles in another colour are different parts.
        assert!(codes("1 16 0 0 0 1 0 0 0 1 0 0 0 1 a.dat\n1 4 0 0 0 1 0 0 0 1 0 0 0 1 a.dat\n").is_empty());
    }

    #[test]
    fn conditional_line_control_points() {
        assert_eq!(codes("5 24 0 0 0 1 0 0 0 0 0 0 1 0"), ["identical-vertices"]);
        assert_eq!(codes("5 24 0 0 0 1 0 0 2 0 0 0 1 0"), ["collinear"]);
        // Far away but off the line: fine.
        assert!(codes("5 24 0 0 0 0 1 0 500 0 0 -1 0 1").is_empty());
        assert_eq!(codes("1 24 0 0 0 1 0 0 0 1 0 0 0 1 a.dat"), ["edge-colour-on-face"]);
    }

    #[test]
    fn too_many_decimals_can_be_one_note() {
        let sum = |body: &str| {
            let doc = Document::parse(body);
            let mut is = check(&doc, &Context::default(), &CheckConfig::default());
            let others = is.iter().filter(|i| i.code != "precision").count();
            sum_up_precision(&doc, &mut is);
            assert_eq!(is.iter().filter(|i| i.code != "precision").count(), others);
            is.into_iter().find(|i| i.code == "precision")
        };
        let i = sum("2 24 0.1234567 0 0 1 0 0\n2 24 0.12345 0 0 5 0 0\n2 24 0.5 0 0 9 0 0\n").unwrap();
        assert!(i.is_precision_sum() && i.severity == Severity::Warning && i.message.starts_with("1 line(s)"), "{i:?}");
        assert_eq!(i.fix.unwrap().edits.len(), 2, "rounds the one with five too");
        assert_eq!(sum("2 24 0.12345 0 0 5 0 0\n").unwrap().severity, Severity::Info);
        assert!(sum("2 24 0.5 0 0 9 0 0\n").is_none());
    }

    #[test]
    fn files_with_an_official_header_follow_the_parts_tracker() {
        let header = "0 Brick  2 x  4\n0 Name: 3001.dat\n0 Author: A B [ab]\n0 !LDRAW_ORG Unofficial_Part\n0 !LICENSE Licensed under CC BY 4.0 : see CAreadme.txt\n";
        let run = |body: &str| {
            let doc = Document::parse(&format!("{header}{body}"));
            let ctx = Context { file_name: Some("3001.dat"), ..Default::default() };
            check(&doc, &ctx, &CheckConfig::default()).into_iter().map(|i| (i.code, i.severity)).collect::<Vec<_>>()
        };
        assert_eq!(run("0 BFC CERTIFY CCW\n3 16 0 0 0 1 0 0 0 1 0\n"), []);
        assert_eq!(run("0 BFC NOCERTIFY\n3 16 0 0 0 1 0 0 0 1 0\n"), [("bfc-uncertified", Severity::Error)]);
        assert_eq!(run("0 BFC CERTIFY CW\n3 16 0 0 0 1 0 0 0 1 0\n"), [("bfc-cw", Severity::Error)]);
        let six = run("0 BFC CERTIFY CCW\n3 16 0 0 0 1 0 0 0 1.000001 0\n");
        assert_eq!(six, [("precision", Severity::Error)]);
        // Without a header, more decimals are only a note.
        assert_eq!(codes("3 16 0 0 0 1 0 0 0 1.000001 0"), ["precision"]);
        assert_eq!(run("0 BFC CERTIFY CCW\n2 16 0 0 0 1 0 0\n"), [("line-colour", Severity::Error)]);
    }


    #[test]
    fn invisible_conditional_lines() {
        // Control points on opposite sides, in one plane with the line.
        let c = run("5 24 0 0 0 1 0 0 0 1 0 0 -1 0");
        assert_eq!(c.iter().map(|i| (i.code, i.severity)).collect::<Vec<_>>(), [("invisible-condline", Severity::Error)]);
        assert!(c[0].fix.is_some());
        // Off that plane, or on the same side: it shows from some views.
        assert!(codes("5 24 0 0 0 1 0 0 0 1 0 0 -1 1").is_empty());
        assert!(codes("5 24 0 0 0 1 0 0 0 1 0 0 2 0").is_empty());
    }

    #[test]
    fn every_face_with_identical_vertices_has_a_fix() {
        for (line, fixed) in [
            ("3 16 0 0 0 0 0 0 1 1 0", None),
            ("4 4 0 0 0 0 0 0 1 0 0 1 1 0", Some("3 4 0 0 0 1 0 0 1 1 0")),
            ("4 4 0 0 0 1 0 0 1 1 0 0 0 0", Some("3 4 0 0 0 1 0 0 1 1 0")),
            // Opposite corners in one place, two pairs, three in one place.
            ("4 16 0 0 0 1 0 0 0 0 0 0 1 0", None),
            ("4 16 0 0 0 0 0 0 1 1 0 1 1 0", None),
            ("4 16 0 0 0 0 0 0 0 0 0 1 1 0", None),
        ] {
            let issues = run(line);
            assert_eq!(issues[0].code, "identical-vertices", "{line}");
            let e = &issues[0].fix.as_ref().unwrap_or_else(|| panic!("no fix for {line}")).edits[0];
            assert_eq!((e.remove, e.insert.first().map(String::as_str)), (1, fixed), "{line}");
        }
    }

    #[test]
    fn mlcad_bfc_relics_get_a_fix() {
        for (relic, fixed) in [
            ("CERTIFY CLIP", "0 BFC CLIP"),
            ("CERTIFY CLIP CCW", "0 BFC CLIP CCW"),
            ("CERTIFY CLIP CW", "0 BFC CLIP CW"),
            ("CERTIFY NOCLIP", "0 BFC NOCLIP"),
        ] {
            let issues = run(&format!("0 BFC {relic}"));
            assert_eq!(issues.iter().map(|i| (i.code, i.severity)).collect::<Vec<_>>(), [("bfc-mlcad", Severity::Warning)], "{relic}");
            assert_eq!(issues[0].fix.as_ref().unwrap().edits[0].insert, [fixed]);
        }
        assert_eq!(codes("0 BFC CERTIFY INVERTNEXT\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 a.dat"), ["bfc-mlcad"]);
        assert_eq!(codes("0 BFC CERTIFY INVERTNEXT\n2 24 0 0 0 1 0 0"), ["bfc-mlcad", "bfc-invertnext"]);
    }

    #[test]
    fn reference_names() {
        let issues = run("1 16 0 0 0 1 0 0 0 1 0 0 0 1 s/a.dat");
        assert_eq!(issues.iter().map(|i| (i.code, i.severity)).collect::<Vec<_>>(), [("reference-slash", Severity::Error)]);
        assert_eq!(issues[0].fix.as_ref().unwrap().edits[0].insert, ["1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\a.dat"]);
        // Upper case and spaces only matter in library files.
        assert!(codes("1 16 0 0 0 1 0 0 0 1 0 0 0 1 My Model.ldr").is_empty());
        let header = "0 Brick  2 x  4\n0 Name: 3001.dat\n0 Author: A B [ab]\n0 !LDRAW_ORG Unofficial_Part\n0 !LICENSE Licensed under CC BY 4.0 : see CAreadme.txt\n0 BFC CERTIFY CCW\n";
        let doc = Document::parse(&format!("{header}1 16 0 0 0 1 0 0 0 1 0 0 0 1 S\\A b.dat\n"));
        let ctx = Context { file_name: Some("3001.dat"), ..Default::default() };
        let got: Vec<_> = check(&doc, &ctx, &CheckConfig::default()).into_iter().map(|i| (i.code, i.severity, i.fix.map(|f| f.edits[0].insert.clone()))).collect();
        assert_eq!(
            got,
            [
                ("reference-case", Severity::Warning, Some(vec!["1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\a b.dat".to_string()])),
                ("reference-space", Severity::Warning, None)
            ]
        );
    }

    /// A library in a temporary folder, with the files a test needs.
    fn library(tag: &str, files: &[(&str, &str)]) -> (std::path::PathBuf, Library) {
        let root = std::env::temp_dir().join(format!("ldps-refcheck-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for dir in ["parts/s", "p"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        for (name, text) in files {
            std::fs::write(root.join(name), text).unwrap();
        }
        let lib = Library::open(&root).unwrap();
        (root, lib)
    }

    fn with_library(lib: &Library, file: Option<&str>, text: &str) -> Vec<Issue> {
        let ctx = Context { file_name: file, base_dir: None, library: Some(lib), open: &[] };
        let cfg = CheckConfig { check_header: false, ..Default::default() };
        check(&Document::parse(text), &ctx, &cfg)
    }

    fn fixed(text: &str, issue: &Issue) -> String {
        let mut doc = Document::parse(text);
        doc.apply(&issue.fix.as_ref().unwrap().edits);
        doc.to_text()
    }

    #[test]
    fn references_to_moved_parts() {
        let (_root, lib) = library(
            "moved",
            &[
                ("parts/old.dat", "0 ~Moved to new\n0 Name: old.dat\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 new.dat\n"),
                ("parts/new.dat", "3 16 0 0 0 1 0 0 0 1 1\n"),
            ],
        );
        let text = "1 4 5 0 0 1 0 0 0 1 0 0 0 1 old.dat\n";
        let issues = with_library(&lib, None, text);
        assert_eq!(issues.iter().map(|i| (i.code, i.severity)).collect::<Vec<_>>(), [("moved-to", Severity::Error)]);
        assert_eq!(fixed(text, &issues[0]).trim_end(), "1 4 5 0 0 1 0 0 0 1 0 0 0 1 new.dat");
    }

    #[test]
    fn empty_and_flat_subfiles() {
        let (_root, lib) = library(
            "flat",
            &[
                ("p/disc.dat", "0 Disc\n3 16 0 0 0 1 0 0 0 0 1\n"),
                ("p/raised.dat", "0 Raised\n3 16 0 1 0 1 1 0 0 1 1\n"),
                ("p/ring.dat", "0 Ring\n1 16 0 0 0 2 0 0 0 1 0 0 0 2 disc.dat\n"),
                ("parts/nothing.dat", "0 Nothing here\n"),
                ("p/empty.dat", "0 Empty\n"),
                ("p/chord.dat", "0 Chord\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 empty.dat\n"),
                ("parts/solid.dat", "3 16 0 0 0 1 0 0 0 1 1\n"),
            ],
        );
        let run = |text: &str| with_library(&lib, None, text);
        let codes = |text: &str| run(text).into_iter().map(|i| (i.code, i.severity)).collect::<Vec<_>>();
        assert_eq!(codes("1 16 0 0 0 1 0 0 0 1 0 0 0 1 nothing.dat"), [("empty-subfile", Severity::Warning)]);
        assert!(codes("1 16 0 0 0 2 0 0 0 3 0 0 0 4 solid.dat").is_empty());
        // The library's placeholder draws nothing on purpose.
        assert!(codes("1 16 0 0 0 1 0 0 0 1 0 0 0 1 chord.dat").is_empty());
        // Flat at 0 on Y (through the subfile too): any scale there is harmless.
        assert!(codes("1 16 0 0 0 2 0 0 0 1 0 0 0 2 ring.dat").is_empty());
        assert!(codes("1 16 0 0 0 1 0 0 0 20 0 0 0 1 ring.dat").is_empty());
        // Flat at Y = 1: an uneven scale there moves it. The fix keeps it in place.
        let text = "1 16 0 0 0 1 0 0 0 2 0 0 0 1 raised.dat\n";
        let issues = run(text);
        assert_eq!(issues.iter().map(|i| (i.code, i.severity)).collect::<Vec<_>>(), [("flat-scaled", Severity::Warning)]);
        assert_eq!(fixed(text, &issues[0]).trim_end(), "1 16 0 1 0 1 0 0 0 1 0 0 0 1 raised.dat");
        // Scaled the same on every axis: scaled as a whole.
        assert!(codes("1 16 0 0 0 2 0 0 0 2 0 0 0 -2 raised.dat").is_empty());
        // INVERTNEXT on a flat subfile: a -1 scale on the flat axis instead.
        let text = "0 BFC CERTIFY CCW\n0 BFC INVERTNEXT\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 disc.dat\n";
        let issues = run(text);
        assert_eq!(issues.iter().map(|i| (i.code, i.severity)).collect::<Vec<_>>(), [("flat-invertnext", Severity::Error)]);
        assert_eq!(fixed(text, &issues[0]).trim_end(), "0 BFC CERTIFY CCW\n1 16 0 0 0 1 0 0 0 -1 0 0 0 1 disc.dat");
        assert!(codes("0 BFC CERTIFY CCW\n0 BFC INVERTNEXT\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 solid.dat").is_empty());
        // Flipping one gives that -1 scale at once, and back (issue 23).
        let flip = |text: &str| {
            let doc = Document::parse(text);
            let flat = |r: &crate::model::SubfileRef| crate::refcheck::flipped_flat(r, Some(&lib), None);
            crate::edit::flip_winding(&doc, &[0].into(), flat).iter().map(|e| (e.remove, e.insert.join("|"))).collect::<Vec<_>>()
        };
        for (from, to) in [
            ("1 16 0 0 0 1 0 0 0 1 0 0 0 1 disc.dat", (1, "1 16 0 0 0 1 0 0 0 -1 0 0 0 1 disc.dat")),
            ("1 16 0 0 0 1 0 0 0 -1 0 0 0 1 disc.dat", (1, "1 16 0 0 0 1 0 0 0 1 0 0 0 1 disc.dat")),
            // Flat at Y = 1: moved, to stay where it is.
            ("1 16 0 0 0 1 0 0 0 1 0 0 0 1 raised.dat", (1, "1 16 0 2 0 1 0 0 0 -1 0 0 0 1 raised.dat")),
            ("1 16 0 0 0 1 0 0 0 1 0 0 0 1 chord.dat", (1, "1 16 0 0 0 1 0 0 0 -1 0 0 0 1 chord.dat")),
            ("1 16 0 0 0 1 0 0 0 1 0 0 0 1 solid.dat", (0, "0 BFC INVERTNEXT")),
            ("1 16 0 0 0 1 0 0 0 1 0 0 0 1 gone.dat", (0, "0 BFC INVERTNEXT")),
        ] {
            assert_eq!(flip(from), [(to.0, to.1.to_string())], "{from}");
        }
        // Also on a flat primitive that is empty on purpose (issue 15).
        let text = "0 BFC CERTIFY CCW\n0 BFC INVERTNEXT\n1 16 -8.8202 7 8.8202 19.53 0 -.20248 0 1 0 .20248 0 -19.53 chord.dat\n";
        let issues = run(text);
        assert_eq!(issues.iter().map(|i| (i.code, i.severity)).collect::<Vec<_>>(), [("flat-invertnext", Severity::Error)]);
        let text = fixed(text, &issues[0]);
        assert_eq!(text.trim_end(), "0 BFC CERTIFY CCW\n1 16 -8.8202 7 8.8202 19.53 0 -0.20248 0 -1 0 0.20248 0 -19.53 chord.dat");
        assert!(codes(&text).is_empty());
        // Flat away from 0: mirrored, then moved back.
        let text = "0 BFC CERTIFY CCW\n0 BFC INVERTNEXT\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 raised.dat\n";
        let issues = run(text);
        assert_eq!(fixed(text, &issues[0]).trim_end(), "0 BFC CERTIFY CCW\n1 16 0 2 0 1 0 0 0 -1 0 0 0 1 raised.dat");
    }

    #[test]
    fn references_that_lead_back() {
        let (_root, lib) = library(
            "loop",
            &[("parts/s/back.dat", "0 ~Back\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 mine.dat\n"), ("parts/via.dat", "0 Via\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\back.dat\n")],
        );
        let codes = |text: &str| with_library(&lib, Some("mine.dat"), text).into_iter().map(|i| (i.line, i.code, i.severity)).collect::<Vec<_>>();
        assert_eq!(codes("0 Mine\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 via.dat"), [(Some(1), "recursive-reference", Severity::Error)]);
        assert_eq!(codes("0 Mine\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\back.dat"), [(Some(1), "recursive-reference", Severity::Error)]);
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
        // Each in its own plane, so the fixed faces do not overlap.
        let text = "0 BFC CERTIFY CCW\n4 16 0 0 0 1 1 0 1 0 0 0 1 0\n4 16 0 0 10 2 0 10 0.5 0.5 10 0 2 10\n4 16 0 0 20 1 0 20 1 1 20.1 0 1 20\n4 16 0 0 30 1 0 30 1 1 30 1 1 30\n3 16 0 0 40 1 0 40 0 1.00001 40\n";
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
