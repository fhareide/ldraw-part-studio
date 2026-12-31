//! Rules the LDraw.org Parts Tracker applies to every submitted part, and
//! that the header and geometry checks do not already cover.
//!
//! Written from "Parts Tracker Submit Validation Checks and Automatic
//! Corrections" (library.ldraw.org, revision of 15 December 2026) and the
//! draft "Official Parts Library Standards". These rules run only on files
//! with an official header: models and plain files are not submitted.

use crate::check::{Issue, Severity};
use crate::header_edit::{HeaderFields, OrgLine};
use crate::model::{Document, Kind, Line, TextEdit, format_kind};

/// The number tokens of a type 1 to 5 line, as written (the file name of a
/// type 1 line is left out).
pub fn number_tokens(l: &Line) -> Vec<&str> {
    let Some(t @ 1..=5) = l.kind.line_type() else { return vec![] };
    let tokens: Vec<&str> = l.raw.split_whitespace().collect();
    let end = if t == 1 { 14.min(tokens.len()) } else { tokens.len() };
    tokens.get(2..end).map(<[&str]>::to_vec).unwrap_or_default()
}

/// Digits after the decimal point.
pub fn decimals(token: &str) -> usize {
    token.split_once('.').map_or(0, |(_, d)| d.chars().take_while(char::is_ascii_digit).count())
}

/// A leading zero (`01`, `-00.5`) or a trailing one (`2.50`, `3.0`, `4.`).
/// A single zero before the point (`0.5`) and none at all (`.5`) are fine.
pub fn bad_zeros(token: &str) -> bool {
    let m = token.trim_start_matches(['-', '+']);
    let b = m.as_bytes();
    let leading = b.len() > 1 && b[0] == b'0' && b[1].is_ascii_digit();
    let trailing = m.contains('.') && (m.ends_with('0') || m.ends_with('.'));
    leading || trailing
}

/// The highest number of decimals on a line, as written.
pub fn max_decimals(l: &Line) -> usize {
    number_tokens(l).into_iter().map(decimals).max().unwrap_or(0)
}

fn issue(line: usize, severity: Severity, code: &'static str, message: impl Into<String>) -> Issue {
    Issue { line: Some(line), severity, code, message: message.into(), fix: None, other: None, at: vec![] }
}

/// The body rules: what may appear after the header, edge line colours,
/// how numbers are written, and sticker shortcut colours.
pub fn check_body(doc: &Document, out: &mut Vec<Issue>) {
    let (fields, _) = HeaderFields::read(doc);
    let sticker_shortcut = fields.effective_category() == "Sticker Shortcut";
    let body = doc.lines.iter().position(|l| l.kind.is_geometry()).unwrap_or(doc.lines.len());
    for (i, l) in doc.lines.iter().enumerate() {
        match &l.kind {
            Kind::Comment(c) if i > body => {
                let word = c.split_whitespace().next().unwrap_or("");
                if !(word.is_empty() || word.starts_with("//") || matches!(word, "BFC" | "!TEXMAP" | "!:")) {
                    let e = issue(
                        i,
                        Severity::Error,
                        "body-meta",
                        "after the header, only '0 //' comments, BFC and !TEXMAP lines are allowed",
                    );
                    // '0 /' was meant as a comment.
                    out.push(if word.starts_with('/') { e.with_fix("Make it a '0 //' comment", vec![TextEdit::replace(i, format!("0 /{c}"))]) } else { e });
                }
            }
            Kind::Line(_) | Kind::Cond(_) if l.colour_raw != "24" => out.push(
                issue(i, Severity::Error, "line-colour", "edge lines and conditional lines must be colour 24")
                    .with_fix("Use colour 24", vec![TextEdit::replace(i, format_kind("24", &l.kind))]),
            ),
            Kind::Ref(_) if sticker_shortcut && l.colour_raw != "16" => out.push(issue(
                i,
                Severity::Warning,
                "sticker-colour",
                "a sticker shortcut uses colour 16 for the sticker and its base part",
            )),
            _ => {}
        }
        if number_tokens(l).into_iter().any(bad_zeros) {
            out.push(
                issue(i, Severity::Error, "number-format", "a number has a leading or trailing zero ('01', '2.50')")
                    .with_fix("Rewrite the numbers", vec![TextEdit::replace(i, format_kind(&l.colour_raw, &l.kind))]),
            );
        }
    }
}

/// A pattern part's file name: it ends in `pNNNN` or `pXX(X)` before `.dat`.
pub fn is_pattern_name(base: &str) -> bool {
    let Some(stem) = base.to_ascii_lowercase().strip_suffix(".dat").map(str::to_string) else { return false };
    pattern_suffix_at(&stem).is_some()
}

/// Where a pattern suffix (`pNNNN`, `pXXX` or `pXX`) starts at the end of a
/// name without its extension. A name can hold more than one `p`
/// (`98138p1p`), so each length is tried.
fn pattern_suffix_at(stem: &str) -> Option<usize> {
    let b = stem.as_bytes();
    [5, 4, 3].into_iter().filter(|&n| b.len() > n).map(|n| b.len() - n).find(|&p| {
        let tail = &b[p + 1..];
        b[p] == b'p' && if tail.len() == 4 { tail.iter().all(u8::is_ascii_digit) } else { tail.iter().all(u8::is_ascii_alphanumeric) }
    })
}

/// The description of a pattern ends in `Pattern` or `Pattern (<qualifier>)`.
fn ends_with_pattern(title: &str) -> bool {
    let t = title.trim_end();
    if t.ends_with(" Pattern") || t == "Pattern" {
        return true;
    }
    t.ends_with(')') && t.rfind(" (").is_some_and(|k| t[..k].ends_with(" Pattern"))
}

/// A flexible section's name ends in `kNN` before `.dat`, or before a
/// pattern suffix (`t1094k01p01.dat`).
fn is_flexible_name(base: &str) -> bool {
    let stem = base.to_ascii_lowercase();
    let stem = stem.strip_suffix(".dat").unwrap_or(&stem);
    let stem = pattern_suffix_at(stem).map_or(stem, |p| &stem[..p]);
    let b = stem.as_bytes();
    b.len() >= 3 && b[b.len() - 3] == b'k' && b[b.len() - 2..].iter().all(u8::is_ascii_digit)
}

/// The header rules that are about names, descriptions and qualifiers
/// together. `line_of` gives the line of the title, the name, the type
/// line and the keywords, when there is one.
pub fn check_names(fields: &HeaderFields, lines: [Option<usize>; 4], out: &mut Vec<Issue>) {
    let [title_at, name_at, org_at, keywords_at] = lines;
    let title = fields.title.as_str();
    let name = fields.name.trim();
    let base = name.rsplit(['\\', '/']).next().unwrap_or(name);
    let org = OrgLine::parse(&fields.ldraw_org);
    let kind = org.as_ref().map(|o| o.kind.as_str()).unwrap_or("");
    let has = |q: &str| org.as_ref().is_some_and(|o| o.qualifiers.iter().any(|x| x == q));
    let category = fields.effective_category();
    let retired = matches!(category.as_str(), "Moved" | "Obsolete");
    let mut push = |line: Option<usize>, code, message: String| {
        out.push(Issue { line, severity: Severity::Error, code, message, fix: None, other: None, at: vec![] });
    };

    // Description.
    if title.chars().any(|c| (c.is_control() && c != '\t') || c == '\u{2028}' || c == '\u{2029}') {
        push(title_at, "header-description", "the description has an invisible control character".into());
    }
    if retired && !title.starts_with('~') {
        push(title_at, "header-description", format!("a part in the {category} category has a description starting with '~'"));
    }
    if base.len() >= 5
        && base.as_bytes()[0] == b't'
        && base.as_bytes()[1..5].iter().all(u8::is_ascii_digit)
        && !title.starts_with('|')
        && !title.starts_with("~|")
    {
        push(title_at, "header-description", "a third-party part (tNNNN.dat) has a description starting with '|' or '~|'".into());
    }
    let says_obsolete = title.ends_with("(Obsolete)") || title.starts_with("~Obsolete");
    if says_obsolete && category != "Obsolete" {
        push(title_at, "header-category", "the description says Obsolete, so the category is Obsolete".into());
    } else if category == "Obsolete" && !says_obsolete {
        push(title_at, "header-description", "an obsolete part's description ends with '(Obsolete)'".into());
    }

    // Name.
    if !name.is_empty() {
        if let Some(c) = name.chars().find(|c| !(c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-' | '.' | '\\'))) {
            push(name_at, "header-name", format!("Name: may only use a-z, 0-9, '_', '-', '.' and '\\' (found '{c}')"));
        }
        if base.starts_with('x') {
            push(name_at, "header-name", "names starting with 'x' are the old form for unknown part numbers".into());
        }
        if has("Flexible_Section") && !retired && !is_flexible_name(base) {
            push(name_at, "header-name", "a Flexible_Section part's name ends in 'kNN' ('73590ak01.dat')".into());
        }
    }

    // Qualifiers that only go with some types.
    if has("Alias") && !matches!(kind, "Part" | "Shortcut") {
        push(org_at, "header-type", "the Alias qualifier only goes with Part or Shortcut".into());
    }
    if has("Flexible_Section") && kind != "Part" {
        push(org_at, "header-type", "the Flexible_Section qualifier only goes with Part".into());
    }

    // Patterns: the description and a set keyword.
    if matches!(kind, "Part" | "Shortcut") && !retired && is_pattern_name(base) {
        if !ends_with_pattern(title) {
            push(title_at, "header-pattern", "a pattern part's description ends with 'Pattern' (or 'Pattern (<qualifier>)')".into());
        }
        let set_keyword = fields.keyword_list().iter().any(|k| {
            let k = k.to_ascii_lowercase();
            k.starts_with("set ") || k.starts_with("cmf") || k == "build-a-minifigure"
        });
        if !set_keyword {
            push(
                keywords_at.or(title_at),
                "header-pattern",
                "a pattern part has a keyword 'Set <number>', 'CMF' or 'Build-A-Minifigure' ('Set Unknown' when not known)".into(),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_as_written() {
        for t in ["0", "0.5", ".5", "-.25", "10", "-12.75", "100"] {
            assert!(!bad_zeros(t), "{t}");
        }
        for t in ["01", "-00.5", "2.50", "3.0", "4.", "58.90"] {
            assert!(bad_zeros(t), "{t}");
        }
        assert_eq!(decimals("0.123456"), 6);
        assert_eq!(decimals("12"), 0);
        let doc = Document::parse("1 16 0 0 0 1 0 0 0 1 0 0 0 1 0.dat\n");
        assert_eq!(number_tokens(&doc.lines[0]).len(), 12);
    }

    #[test]
    fn pattern_and_flexible_names() {
        assert!(is_pattern_name("3001p01.dat"));
        assert!(is_pattern_name("973p4a.dat"));
        assert!(is_pattern_name("3626cp1234.dat"));
        assert!(!is_pattern_name("3001.dat"));
        assert!(!is_pattern_name("3001p.dat"));
        assert!(!is_pattern_name("p01.dat"));
        assert!(is_pattern_name("98138p1p.dat"));
        assert!(ends_with_pattern("Brick  2 x  4 with Red Stripe Pattern"));
        assert!(ends_with_pattern("Tile  2 x  2 with Map Pattern (Sticker)"));
        assert!(!ends_with_pattern("Animal Horse with Dark Brown Bridle"));
        assert!(is_flexible_name("73590ak01.dat"));
        assert!(!is_flexible_name("73590a.dat"));
        assert!(is_flexible_name("t1094k01p01.dat"));
    }

    fn body(text: &str) -> Vec<&'static str> {
        let mut out = vec![];
        check_body(&Document::parse(text), &mut out);
        out.into_iter().map(|i| i.code).collect()
    }

    #[test]
    fn body_rules() {
        assert!(body("0 t\n0 // header comment\n3 16 0 0 0 1 0 0 0 1 0\n0 // fine\n0 BFC INVERTNEXT\n0 !TEXMAP END\n0\n").is_empty());
        assert_eq!(body("0 t\n3 16 0 0 0 1 0 0 0 1 0\n0 Inner bottom\n"), ["body-meta"]);
        // '0 /' meant a comment: the fix makes it one.
        let mut out = vec![];
        check_body(&Document::parse("0 t\n3 16 0 0 0 1 0 0 0 1 0\n0 / inner\n"), &mut out);
        assert_eq!(out[0].fix.as_ref().unwrap().edits[0].insert, ["0 // inner"]);
        assert_eq!(body("2 4 0 0 0 1 0 0\n5 16 0 0 0 1 0 0 0 1 0 0 -1 0\n2 24 0 0 0 1 0 0\n"), ["line-colour", "line-colour"]);
        assert_eq!(body("3 16 0 0 0 1.50 0 0 0 1 0\n"), ["number-format"]);
        let shortcut = "0 Sticker Shortcut\n0 !CATEGORY Sticker Shortcut\n1 4 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat\n";
        assert_eq!(body(shortcut), ["sticker-colour"]);
    }

    fn names(text: &str) -> Vec<String> {
        let doc = Document::parse(text);
        let (f, _) = HeaderFields::read(&doc);
        let mut out = vec![];
        check_names(&f, [Some(0), Some(1), Some(2), None], &mut out);
        out.into_iter().map(|i| format!("{}: {}", i.code, i.message)).collect()
    }

    #[test]
    fn name_rules() {
        let part = |title: &str, name: &str, org: &str| format!("0 {title}\n0 Name: {name}\n0 !LDRAW_ORG {org}\n");
        assert!(names(&part("Brick  2 x  4", "3001.dat", "Unofficial_Part")).is_empty());
        assert_eq!(names(&part("Brick  2 x  4", "3001A.dat", "Unofficial_Part")).len(), 1);
        assert_eq!(names(&part("Brick  2 x  4", "x123.dat", "Unofficial_Part")).len(), 1);
        assert_eq!(names(&part("Brick  2 x  4", "t0001.dat", "Unofficial_Part")).len(), 1);
        assert!(names(&part("|Brick  2 x  4", "t0001.dat", "Unofficial_Part")).is_empty());
        assert_eq!(names(&part("Brick  2 x  4 (Obsolete)", "3001.dat", "Unofficial_Part")).len(), 1);
        assert!(names(&part("~Brick  2 x  4 (Obsolete)\n0 !CATEGORY Obsolete", "3001.dat", "Unofficial_Part")).is_empty());
        assert_eq!(names(&part("Hose Flexible", "73590.dat", "Unofficial_Part Flexible_Section")).len(), 1);
        assert_eq!(names(&part("~Hose Flexible", "s\\73590s01.dat", "Unofficial_Subpart Alias")).len(), 1);
        let p = names(&part("Brick  2 x  4 with Stripe", "3001p01.dat", "Unofficial_Part"));
        assert_eq!(p.len(), 2, "{p:?}");
        let ok = part("Brick  2 x  4 with Stripe Pattern\n0 !KEYWORDS Set 6080", "3001p01.dat", "Unofficial_Part");
        assert!(names(&ok).is_empty(), "{:?}", names(&ok));
    }
}
