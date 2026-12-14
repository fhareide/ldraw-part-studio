//! The official part header: reading it and checking it.
//!
//! Follows the LDraw.org "Official Library Header Specification": title,
//! `Name:`, `Author:`, `!LDRAW_ORG`, `!LICENSE` first and in that order, then
//! the optional lines (`!HELP`, `BFC`, `!CATEGORY`, `!KEYWORDS`, `!CMDLINE`,
//! `!HISTORY`).

use crate::check::{Fix, Issue, Severity};
use crate::model::{Document, Kind, TextEdit, normalize_name};

/// Licence lines currently accepted by the Parts Tracker.
pub const KNOWN_LICENSES: &[&str] = &[
    "Licensed under CC BY 4.0 : see CAreadme.txt",
    "Licensed under CC BY 2.0 and CC BY 4.0 : see CAreadme.txt",
    "Redistributable under CCAL version 2.0 : see CAreadme.txt",
    "Not redistributable : see NonCAreadme.txt",
];

const PART_TYPES: &[&str] = &[
    "Part",
    "Subpart",
    "Primitive",
    "8_Primitive",
    "48_Primitive",
    "Shortcut",
    "Helper",
    "Configuration",
];

const QUALIFIERS: &[&str] = &["Alias", "Physical_Colour", "Flexible_Section"];

/// Header fields, with the line each was found on.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Header {
    pub title: Option<(usize, String)>,
    pub name: Option<(usize, String)>,
    pub author: Option<(usize, String)>,
    pub ldraw_org: Option<(usize, String)>,
    pub license: Option<(usize, String)>,
    pub bfc: Option<(usize, String)>,
    pub category: Option<(usize, String)>,
    pub history: Vec<(usize, String)>,
    /// Index of the first line of type 1 to 5: the header ends before it.
    pub end: usize,
}

impl Header {
    pub fn read(doc: &Document) -> Header {
        let mut h = Header {
            end: doc.lines.iter().position(|l| l.kind.is_geometry()).unwrap_or(doc.lines.len()),
            ..Default::default()
        };
        for (i, l) in doc.lines[..h.end].iter().enumerate() {
            let Some((key, rest)) = l.kind.meta() else { continue };
            let v = Some((i, rest.to_string()));
            match key {
                "Name:" if h.name.is_none() => h.name = v,
                "Author:" if h.author.is_none() => h.author = v,
                "!LDRAW_ORG" if h.ldraw_org.is_none() => h.ldraw_org = v,
                "!LICENSE" if h.license.is_none() => h.license = v,
                "BFC" if h.bfc.is_none() => h.bfc = v,
                "!CATEGORY" if h.category.is_none() => h.category = v,
                "!HISTORY" => h.history.push((i, rest.to_string())),
                _ => {}
            }
        }
        // The title is the first line, if it is a plain comment.
        if let Some((i, l)) = doc.lines.iter().enumerate().find(|(_, l)| l.kind != Kind::Empty) {
            if let Kind::Comment(t) = &l.kind {
                let is_meta = t.starts_with('!')
                    || t.starts_with("//")
                    || matches!(l.kind.meta(), Some(("Name:" | "Author:" | "BFC" | "FILE", _)));
                if !t.is_empty() && !is_meta {
                    h.title = Some((i, t.clone()));
                }
            }
        }
        h
    }

    /// Whether this file claims to be an LDraw library file (and so should
    /// follow the header rules).
    pub fn is_library_file(&self) -> bool {
        self.ldraw_org.is_some() || self.name.is_some()
    }
}

fn valid_date(d: &str) -> bool {
    let b = d.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
        && (1..=12).contains(&d[5..7].parse::<u32>().unwrap_or(0))
        && (1..=31).contains(&d[8..10].parse::<u32>().unwrap_or(0))
}

/// Check `!LDRAW_ORG` values like `Unofficial_Part Alias UPDATE 2024-01`.
fn ldraw_org_problem(v: &str) -> Option<String> {
    let t: Vec<&str> = v.split_whitespace().collect();
    let Some(ty) = t.first() else { return Some("is empty".into()) };
    let base = ty.strip_prefix("Unofficial_").unwrap_or(ty);
    if !PART_TYPES.contains(&base) {
        return Some(format!("has unknown type '{ty}'"));
    }
    let mut rest = &t[1..];
    while let Some(q) = rest.first() {
        if QUALIFIERS.contains(q) {
            rest = &rest[1..];
        } else {
            break;
        }
    }
    let official = !ty.starts_with("Unofficial_");
    match rest {
        [] if !official => None,
        ["ORIGINAL"] => None,
        ["UPDATE", u] if u.len() == 7 && u.as_bytes()[4] == b'-' => None,
        [] => Some("is missing ORIGINAL or UPDATE YYYY-RR".into()),
        other => Some(format!("has unexpected '{}'", other.join(" "))),
    }
}

pub fn check_header(doc: &Document, file_name: Option<&str>, out: &mut Vec<Issue>) {
    let h = Header::read(doc);
    let first_line = doc.lines.iter().position(|l| l.kind != Kind::Empty);
    let mut with_fix: Vec<Issue> = vec![];
    let mut push = |line: Option<usize>, severity, code, message: String| {
        out.push(Issue { line, severity, code, message, fix: None });
    };

    if h.title.is_none() {
        push(first_line, Severity::Error, "header-title", "the first line must be '0 <description>'".into());
    }
    match &h.name {
        None => push(None, Severity::Error, "header-name", "missing '0 Name: <file>' line".into()),
        Some((i, name)) => {
            let declared = normalize_name(name);
            let declared_base = declared.rsplit('/').next().unwrap_or(&declared);
            if let Some(file) = file_name {
                let actual = normalize_name(file);
                let actual_base = actual.rsplit('/').next().unwrap_or(&actual);
                if declared_base != actual_base {
                    // Keep any folder prefix (s\, 48\) and the file's own spelling.
                    let file_base = file.rsplit(['/', '\\']).next().unwrap_or(file);
                    let prefix = name.trim().rsplit_once('\\').map(|(p, _)| format!("{p}\\")).unwrap_or_default();
                    with_fix.push(Issue {
                        line: Some(*i),
                        severity: Severity::Error,
                        code: "header-name-mismatch",
                        message: format!("Name: says '{name}' but the file is '{actual_base}'"),
                        fix: Some(Fix {
                            label: "Use the file name".into(),
                            edits: vec![TextEdit::replace(*i, format!("0 Name: {prefix}{file_base}"))],
                        }),
                    });
                }
            }
        }
    }
    match &h.author {
        None => push(None, Severity::Error, "header-author", "missing '0 Author: <real name> [user]' line".into()),
        Some((i, a)) if a.is_empty() => {
            push(Some(*i), Severity::Error, "header-author", "Author: is empty".into())
        }
        _ => {}
    }
    match &h.ldraw_org {
        None => push(None, Severity::Warning, "header-type", "missing '0 !LDRAW_ORG <type>' line".into()),
        Some((i, v)) => {
            if let Some(p) = ldraw_org_problem(v) {
                push(Some(*i), Severity::Error, "header-type", format!("!LDRAW_ORG {p}"));
            }
        }
    }
    match &h.license {
        None => push(None, Severity::Error, "header-license", "missing '0 !LICENSE' line".into()),
        Some((i, v)) if !KNOWN_LICENSES.contains(&v.as_str()) => push(
            Some(*i),
            Severity::Warning,
            "header-license",
            format!("non-standard licence text '{v}'"),
        ),
        _ => {}
    }

    // Mandatory lines in order.
    let order = [
        h.title.as_ref().map(|x| x.0),
        h.name.as_ref().map(|x| x.0),
        h.author.as_ref().map(|x| x.0),
        h.ldraw_org.as_ref().map(|x| x.0),
        h.license.as_ref().map(|x| x.0),
    ];
    let present: Vec<usize> = order.iter().flatten().copied().collect();
    if present.windows(2).any(|w| w[0] > w[1]) {
        push(
            present.first().copied(),
            Severity::Warning,
            "header-order",
            "header lines should be: title, Name:, Author:, !LDRAW_ORG, !LICENSE".into(),
        );
    }

    for (i, v) in &h.history {
        let date = v.split_whitespace().next().unwrap_or("");
        let who = v[date.len()..].trim_start();
        let who_ok = (who.starts_with('[') && who.contains(']')) || (who.starts_with('{') && who.contains('}'));
        if !valid_date(date) || !who_ok {
            push(
                Some(*i),
                Severity::Warning,
                "header-history",
                "!HISTORY should be 'YYYY-MM-DD [user] text' or 'YYYY-MM-DD {Real Name} text'".into(),
            );
        }
    }
    out.extend(with_fix);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(text: &str, file: &str) -> Vec<&'static str> {
        let mut out = vec![];
        check_header(&Document::parse(text), Some(file), &mut out);
        out.iter().map(|i| i.code).collect()
    }

    const GOOD: &str = "0 Brick  2 x  4\n0 Name: 3001.dat\n0 Author: James Jessiman\n0 !LDRAW_ORG Part UPDATE 2004-03\n0 !LICENSE Licensed under CC BY 4.0 : see CAreadme.txt\n\n0 BFC CERTIFY CCW\n\n0 !HISTORY 2002-05-07 {unknown} BFC Certification\n0 !HISTORY 2002-06-11 [PTadmin] Official Update 2002-03\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\3001s01.dat\n";

    #[test]
    fn accepts_a_good_header() {
        assert!(codes(GOOD, "parts/3001.dat").is_empty(), "{:?}", codes(GOOD, "3001.dat"));
    }

    #[test]
    fn finds_problems() {
        let c = codes(&GOOD.replace("Name: 3001", "Name: 3002"), "3001.dat");
        assert_eq!(c, ["header-name-mismatch"]);
        let mut out = vec![];
        let sub = GOOD.replace("Name: 3001.dat", "Name: s\\3001s02.dat");
        check_header(&Document::parse(&sub), Some("parts/s/3001s01.dat"), &mut out);
        let edit = &out[0].fix.as_ref().unwrap().edits[0];
        assert_eq!(edit.insert, ["0 Name: s\\3001s01.dat"]);
        let c = codes(&GOOD.replace("Part UPDATE", "Brick UPDATE"), "3001.dat");
        assert_eq!(c, ["header-type"]);
        let c = codes(&GOOD.replace("2002-05-07", "07-05-2002"), "3001.dat");
        assert_eq!(c, ["header-history"]);
        let c = codes(&GOOD.replace("CC BY 4.0 :", "MIT :"), "3001.dat");
        assert_eq!(c, ["header-license"]);
    }

    #[test]
    fn ldraw_org_values() {
        assert_eq!(ldraw_org_problem("Unofficial_Part"), None);
        assert_eq!(ldraw_org_problem("Part Alias UPDATE 2020-01"), None);
        assert_eq!(ldraw_org_problem("48_Primitive ORIGINAL"), None);
        assert!(ldraw_org_problem("Part").is_some());
        assert!(ldraw_org_problem("Part UPDATE 20").is_some());
    }
}
