//! The official part header: reading it and checking it.
//!
//! Follows the LDraw.org "Official Library Header Specification": title,
//! `Name:`, `Author:`, `!LDRAW_ORG`, `!LICENSE` first and in that order, then
//! the optional lines (`!HELP`, `BFC`, `!CATEGORY`, `!KEYWORDS`, `!CMDLINE`,
//! `!HISTORY`).

use crate::check::{Fix, Issue, Severity};
use crate::model::{Document, Kind, TextEdit, normalize_name};

/// License lines the Parts Tracker accepts. The CCAL and "Not
/// redistributable" lines are deprecated: no part in the library has them.
pub const KNOWN_LICENSES: &[&str] = &[
    "Licensed under CC BY 4.0 : see CAreadme.txt",
    "Licensed under CC BY 2.0 and CC BY 4.0 : see CAreadme.txt",
    "Marked with CC0 1.0 : see CAreadme.txt",
];

/// Accepted, but the Parts Tracker warns about it.
const CC_BY_2: &str = "Licensed under CC BY 2.0 and CC BY 4.0 : see CAreadme.txt";

const PART_TYPES: &[&str] = &["Part", "Subpart", "Primitive", "8_Primitive", "48_Primitive", "Shortcut", "Helper", "Configuration"];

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
        let mut h = Header { end: doc.lines.iter().position(|l| l.kind.is_geometry()).unwrap_or(doc.lines.len()), ..Default::default() };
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
        if let Some((i, l)) = doc.lines.iter().enumerate().find(|(_, l)| l.kind != Kind::Empty)
            && let Kind::Comment(t) = &l.kind
        {
            let is_meta =
                t.starts_with('!') || t.starts_with("//") || matches!(l.kind.meta(), Some(("Name:" | "Author:" | "BFC" | "FILE", _)));
            if !t.is_empty() && !is_meta {
                h.title = Some((i, t.clone()));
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
        out.push(Issue { line, severity, code, message, fix: None, other: None, at: vec![] });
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
                        other: None,
                        at: vec![],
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
        Some((i, a)) if a.is_empty() => push(Some(*i), Severity::Error, "header-author", "Author: is empty".into()),
        _ => {}
    }
    match &h.ldraw_org {
        None => push(None, Severity::Error, "header-type", "missing '0 !LDRAW_ORG <type>' line".into()),
        Some((i, v)) => {
            if let Some(p) = ldraw_org_problem(v) {
                push(Some(*i), Severity::Error, "header-type", format!("!LDRAW_ORG {p}"));
            }
        }
    }
    match &h.license {
        None => push(None, Severity::Error, "header-license", "missing '0 !LICENSE' line".into()),
        Some((i, v)) if !KNOWN_LICENSES.contains(&v.as_str()) => {
            push(Some(*i), Severity::Error, "header-license", format!("'{v}' is not a license the Parts Tracker accepts"))
        }
        Some((i, v)) if v == CC_BY_2 => {
            push(Some(*i), Severity::Warning, "header-license", "the Parts Tracker warns about CC BY 2.0: new parts use CC BY 4.0".into())
        }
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
    let tidy = crate::header_edit::tidy_edits(doc);
    let fix = (!tidy.is_empty()).then(|| Fix { label: "Tidy the header".into(), edits: tidy });
    // The optional lines in order too: each field after the ones before it.
    let fields = crate::header_edit::HeaderFields::read(doc).1;
    let optional_out = fields.all().windows(2).any(|w| w[0].0 > w[1].0);
    if present.windows(2).any(|w| w[0] > w[1]) {
        with_fix.push(Issue {
            other: None,
            at: vec![],
            line: present.first().copied(),
            severity: Severity::Warning,
            code: "header-order",
            message: "header lines should be: title, Name:, Author:, !LDRAW_ORG, !LICENSE".into(),
            fix,
        });
    } else if optional_out {
        with_fix.push(Issue {
            other: None,
            at: vec![],
            line: fields.all().windows(2).find(|w| w[0].0 > w[1].0).map(|w| w[1].1),
            severity: Severity::Info,
            code: "header-order",
            message: "then !HELP, BFC, !CATEGORY, !KEYWORDS, !CMDLINE, !PREVIEW, !HISTORY".into(),
            fix,
        });
    }

    for (i, v) in &h.history {
        let date = v.split_whitespace().next().unwrap_or("");
        let who = v[date.len()..].trim_start();
        let who_ok = (who.starts_with('[') && who.contains(']')) || (who.starts_with('{') && who.contains('}'));
        if !valid_date(date) || !who_ok {
            push(
                Some(*i),
                Severity::Error,
                "header-history",
                "!HISTORY should be 'YYYY-MM-DD [user] text' or 'YYYY-MM-DD {Real Name} text'".into(),
            );
        }
    }
    out.extend(with_fix);
    check_fields(doc, file_name, out);
}

/// Attach an insert fix to each missing-line problem in `issues` (from
/// [`check_header`]): the line goes where the header order puts it. The
/// title has no fix: there is nothing to fill it with.
pub fn add_insert_fixes(doc: &Document, file_name: Option<&str>, author: &str, issues: &mut [Issue]) {
    use crate::header_edit::{Field, HeaderFields, OrgLine, kind_from_path, name_folder};
    let (f, at) = HeaderFields::read(doc);
    let path_kind = file_name.and_then(kind_from_path);
    let kind = OrgLine::parse(&f.ldraw_org).map(|o| o.kind).or(path_kind.map(str::to_string)).unwrap_or_else(|| "Part".into());
    for is in issues.iter_mut().filter(|i| i.line.is_none() && i.fix.is_none()) {
        let (field, value) = match is.code {
            "header-name" => {
                let Some(base) = file_name.map(|p| p.rsplit(['/', '\\']).next().unwrap_or(p)) else { continue };
                (Field::Name, format!("{}{base}", name_folder(&kind)))
            }
            "header-author" if !author.trim().is_empty() => (Field::Author, author.trim().to_string()),
            "header-type" => (Field::LdrawOrg, format!("Unofficial_{}", path_kind.unwrap_or("Part"))),
            "header-license" => (Field::License, KNOWN_LICENSES[0].to_string()),
            _ => continue,
        };
        let line = field.line(&value);
        is.fix = Some(Fix { label: format!("Insert '{line}'"), edits: vec![TextEdit::insert(at.insert_at(field), line)] });
    }
}

/// The edits that give a file `0 BFC CERTIFY CCW`: in place of a
/// `0 BFC NOCERTIFY`, or inserted where the header order puts it.
pub fn certify_edits(doc: &Document) -> Vec<TextEdit> {
    use crate::header_edit::{Field, HeaderFields};
    let (f, at) = HeaderFields::read(doc);
    let line = Field::Bfc.line("CERTIFY CCW");
    match at.of(Field::Bfc).next() {
        Some(i) if f.bfc.trim() == "NOCERTIFY" => vec![TextEdit::replace(i, line)],
        _ => vec![TextEdit::insert(at.insert_at(Field::Bfc), line)],
    }
}

/// Header lines that may appear once but appear again. A repeat with the
/// same value can go; one with another value needs the author to choose.
pub fn check_duplicates(doc: &Document, out: &mut Vec<Issue>) {
    use crate::header_edit::Field;
    let end = doc.lines.iter().position(|l| l.kind.is_geometry()).unwrap_or(doc.lines.len());
    let mut first: Vec<(Field, usize, String)> = vec![];
    for (i, l) in doc.lines[..end].iter().enumerate() {
        let Some((key, rest)) = l.kind.meta() else { continue };
        let Some(f) = Field::ALL.iter().copied().find(|f| f.keyword() == Some(key)) else { continue };
        // Repeated BFC CERTIFY lines have their own check.
        if f.multi() || f == Field::Bfc {
            continue;
        }
        let value = rest.split_whitespace().collect::<Vec<_>>().join(" ");
        let Some((_, at, v)) = first.iter().find(|(g, _, _)| *g == f) else {
            first.push((f, i, value));
            continue;
        };
        let mut is = Issue {
            other: None,
            at: vec![],
            line: Some(i),
            severity: Severity::Info,
            code: "header-duplicate",
            message: format!("'0 {key}' is already on line {}", at + 1),
            fix: None,
        };
        if *v == value {
            is.fix = Some(Fix { label: "Delete the repeat".into(), edits: vec![TextEdit::delete(i)] });
        }
        out.push(is);
    }
}

/// Pad single-digit sizes in a description: `Brick 2 x 4` becomes
/// `Brick  2 x  4`. Returns the description unchanged when it has no sizes.
pub fn pad_sizes(title: &str) -> String {
    // Tokens with their byte ranges, so spacing elsewhere is kept as written.
    let mut tokens: Vec<(usize, &str)> = vec![];
    let mut start = None;
    for (i, c) in title.char_indices().chain(std::iter::once((title.len(), ' '))) {
        match (c.is_whitespace(), start) {
            (true, Some(s)) => {
                tokens.push((s, &title[s..i]));
                start = None;
            }
            (false, None) => start = Some(i),
            _ => {}
        }
    }
    let is_num = |t: &str| t.chars().all(|c| c.is_ascii_digit() || c == '.') && t.parse::<f64>().is_ok();
    let word = |i: usize| tokens.get(i).map_or("", |t| t.1);
    let size = |i: usize| {
        is_num(word(i)) && ((i >= 2 && word(i - 1) == "x" && is_num(word(i - 2))) || (word(i + 1) == "x" && is_num(word(i + 2))))
    };
    let mut out = String::new();
    let mut last = 0;
    for (i, &(at, t)) in tokens.iter().enumerate() {
        let gap = &title[last..at];
        out.push_str(gap);
        if i > 0 && size(i) && t.split('.').next().is_some_and(|w| w.len() == 1) && gap.len() < 2 {
            out.push(' ');
        }
        out.push_str(t);
        last = at + t.len();
    }
    out.push_str(&title[last..]);
    out
}

/// Sizes in a description with more than two decimals.
fn long_decimals(title: &str) -> bool {
    let tokens: Vec<&str> = title.split_whitespace().collect();
    tokens.iter().enumerate().any(|(i, t)| {
        let near_x = (i > 0 && tokens[i - 1] == "x") || tokens.get(i + 1) == Some(&"x");
        near_x && t.split_once('.').is_some_and(|(w, d)| !w.is_empty() && d.len() > 2 && d.chars().all(|c| c.is_ascii_digit()))
    })
}

/// The checks that need the header read as fields: description, type,
/// folder, category, keywords, help, preview, history order, old forms.
fn check_fields(doc: &Document, file_name: Option<&str>, out: &mut Vec<Issue>) {
    use crate::header_edit::{
        CATEGORIES, Field, HeaderFields, IDENTITY_PREVIEW, OrgLine, first_word, keyword_lines, kind_from_path, name_folder,
    };
    let (f, at) = HeaderFields::read(doc);
    let line_of = |fl: Field| at.of(fl).next();
    let org = OrgLine::parse(&f.ldraw_org);
    let kind = org.as_ref().map(|o| o.kind.as_str());
    let alias = org.as_ref().is_some_and(|o| o.qualifiers.iter().any(|q| q == "Alias"));
    let mut issue = |line: Option<usize>, severity, code, message: String, fix: Option<(&str, Vec<TextEdit>)>| {
        out.push(Issue { other: None, at: vec![], line, severity, code, message, fix: fix.map(|(l, e)| Fix { label: l.into(), edits: e }) });
    };

    // Description.
    if let Some(t) = line_of(Field::Title) {
        let title = f.title.as_str();
        if title.contains('\t') {
            let fixed = title.replace('\t', " ");
            issue(
                Some(t),
                Severity::Warning,
                "header-description",
                "the description has a tab".into(),
                Some(("Replace tabs with spaces", vec![TextEdit::replace(t, format!("0 {fixed}"))])),
            );
        }
        if kind == Some("Subpart") && !title.starts_with('~') {
            issue(
                Some(t),
                Severity::Error,
                "header-description",
                "a subpart's description starts with '~'".into(),
                Some(("Add '~'", vec![TextEdit::replace(t, format!("0 ~{title}"))])),
            );
        }
        if alias && !title.trim_start_matches(['~', '|']).starts_with('=') {
            issue(
                Some(t),
                Severity::Error,
                "header-description",
                "an alias's description starts with '='".into(),
                Some(("Add '='", vec![TextEdit::replace(t, format!("0 ={title}"))])),
            );
        }
        // Primitive descriptions follow their own pattern ("Ring 17 x 1.0").
        let sized = !matches!(kind, Some("Primitive" | "8_Primitive" | "48_Primitive"));
        let padded = pad_sizes(title);
        if sized && padded != title {
            issue(
                Some(t),
                Severity::Info,
                "header-description",
                "sizes with one digit take a leading space ('Brick  2 x  4')".into(),
                Some(("Pad the sizes", vec![TextEdit::replace(t, format!("0 {padded}"))])),
            );
        }
        if sized && long_decimals(title) {
            issue(Some(t), Severity::Info, "header-description", "sizes in the description have two decimals at most".into(), None);
        }
        if title.ends_with("(Needs Work)") {
            let last = at.all().iter().map(|(_, i)| *i).max().unwrap_or(0);
            let explained = doc.lines.iter().skip(last + 1).any(|l| matches!(&l.kind, Kind::Comment(c) if c.starts_with("//")));
            if !explained {
                issue(
                    Some(t),
                    Severity::Info,
                    "header-needs-work",
                    "'(Needs Work)' needs a '0 //' comment after the header saying what is left".into(),
                    None,
                );
            }
        }
    }

    // Name: folder against the type, and the type against the file's folder.
    // Files that only point to their new name ("~Moved to") keep the old place.
    let moved = f.title.trim_start_matches('~').starts_with("Moved to");
    if let (Some(k), Some(n)) = (kind, line_of(Field::Name))
        && !moved
    {
        let want = name_folder(k);
        let (folder, base) = f.name.trim().rsplit_once('\\').map_or(("", f.name.trim()), |(a, b)| (a, b));
        let have = if folder.is_empty() { String::new() } else { format!("{folder}\\") };
        // Some official low-resolution primitives sit in p\ itself.
        let low_res_in_p = k == "8_Primitive" && have.is_empty();
        let checked = !matches!(k, "Part" | "Shortcut" | "Primitive") || !have.is_empty();
        if checked && !low_res_in_p && !have.eq_ignore_ascii_case(want) {
            {
                issue(
                    Some(n),
                    Severity::Error,
                    "header-name-folder",
                    format!("a {k} has Name: {want}<file>"),
                    Some(("Fix the folder", vec![TextEdit::replace(n, format!("0 Name: {want}{base}"))])),
                );
            }
        }
    }
    if let (Some(k), Some(path), Some(o)) = (kind, file_name, line_of(Field::LdrawOrg))
        && let Some(want) = kind_from_path(path)
        && want != k
        && !moved
        && !(want == "Part" && k == "Shortcut")
        && !(want == "Primitive" && k == "8_Primitive")
    {
        let mut fixed = org.clone().unwrap_or_default();
        fixed.kind = want.into();
        issue(
            Some(o),
            Severity::Warning,
            "header-type-folder",
            format!("the file is in the {want} folder but !LDRAW_ORG says {k}"),
            Some(("Use the folder's type", vec![TextEdit::replace(o, format!("0 !LDRAW_ORG {}", fixed.to_value()))])),
        );
    }
    if let Some(o) = &org
        && o.qualifiers.iter().any(|q| q == "Physical_Colour")
    {
        issue(line_of(Field::LdrawOrg), Severity::Info, "header-type", "the Physical_Colour qualifier is deprecated".into(), None);
    }

    // Category. Only parts have one; primitives and subparts do not.
    let is_part = matches!(kind, Some("Part" | "Shortcut"));
    if let Some(c) = line_of(Field::Category) {
        if !CATEGORIES.contains(&f.category.trim()) {
            issue(Some(c), Severity::Error, "header-category", format!("'{}' is not an official category", f.category.trim()), None);
        }
    } else if is_part && !f.title.is_empty() && !CATEGORIES.contains(&first_word(&f.title)) {
        issue(
            line_of(Field::Title),
            Severity::Error,
            "header-category",
            format!("'{}' is not a category, so the part needs a '0 !CATEGORY' line", first_word(&f.title)),
            None,
        );
    }

    // Keywords: parts only, no repeats, lines of 80 characters at most.
    let kw: Vec<usize> = at.of(Field::Keywords).collect();
    if let Some(&k0) = kw.first() {
        if matches!(kind, Some("Subpart" | "Primitive" | "8_Primitive" | "48_Primitive")) {
            issue(Some(k0), Severity::Info, "header-keywords", "!KEYWORDS is for parts, not subparts or primitives".into(), None);
        }
        let list = f.keyword_list();
        let mut seen: Vec<String> = vec![];
        let mut unique: Vec<String> = vec![];
        for k in &list {
            if !seen.contains(&k.to_lowercase()) {
                seen.push(k.to_lowercase());
                unique.push(k.clone());
            }
        }
        let too_long = kw.iter().any(|&i| doc.lines[i].raw.trim_end().chars().count() > 80);
        if unique.len() < list.len() || too_long {
            let mut edits =
                vec![TextEdit { line: k0, remove: 1, insert: keyword_lines(&unique).iter().map(|l| format!("0 !KEYWORDS {l}")).collect() }];
            edits.extend(kw[1..].iter().map(|&i| TextEdit::delete(i)));
            let what = if unique.len() < list.len() { "a keyword is repeated" } else { "!KEYWORDS lines should be 80 characters at most" };
            issue(Some(k0), Severity::Info, "header-keywords", what.into(), Some(("Rewrap the keywords", edits)));
        }
    }

    // !HELP rows of 50 characters at most.
    for (i, h) in at.of(Field::Help).zip(f.help.iter()) {
        if h.chars().count() > 50 {
            issue(Some(i), Severity::Info, "header-help", "!HELP lines should be 50 characters at most".into(), None);
        }
    }

    // !PREVIEW: left out when it is the default.
    if let Some(p) = line_of(Field::Preview) {
        let v = f.preview.split_whitespace().collect::<Vec<_>>().join(" ");
        let numbers_ok =
            v.split_whitespace().count() == 13 && v.split_whitespace().all(|t| t.parse::<f64>().is_ok() || t.starts_with("0x"));
        if v == IDENTITY_PREVIEW {
            issue(
                Some(p),
                Severity::Warning,
                "header-preview",
                "a !PREVIEW of the default view is left out".into(),
                Some(("Remove the line", vec![TextEdit::delete(p)])),
            );
        } else if !numbers_ok {
            issue(Some(p), Severity::Warning, "header-preview", "!PREVIEW is '<colour> x y z a b c d e f g h i'".into(), None);
        }
    }

    // !HISTORY oldest first.
    let dates: Vec<(usize, &str)> =
        at.of(Field::History).zip(f.history.iter()).map(|(i, h)| (i, h.split_whitespace().next().unwrap_or(""))).collect();
    if let Some(w) = dates.windows(2).find(|w| valid_date(w[0].1) && valid_date(w[1].1) && w[1].1 < w[0].1) {
        issue(Some(w[1].0), Severity::Info, "header-history", "!HISTORY lines go oldest first".into(), None);
    }

    // Old forms of the type line.
    let end = doc.lines.iter().position(|l| l.kind.is_geometry()).unwrap_or(doc.lines.len());
    for (i, l) in doc.lines[..end].iter().enumerate() {
        let Kind::Comment(c) = &l.kind else { continue };
        if let Some(rest) = c.strip_prefix("LDRAW_ORG ") {
            issue(
                Some(i),
                Severity::Warning,
                "header-obsolete",
                "'0 LDRAW_ORG' is the old form of '0 !LDRAW_ORG'".into(),
                Some(("Use !LDRAW_ORG", vec![TextEdit::replace(i, format!("0 !LDRAW_ORG {}", rest.trim()))])),
            );
        } else if c.starts_with("Official LCAD ") || c.starts_with("Unofficial ") || c.starts_with("Un-official ") {
            issue(Some(i), Severity::Warning, "header-obsolete", "an old form of the type line: use '0 !LDRAW_ORG'".into(), None);
        }
    }
    crate::tracker::check_names(
        &f,
        [line_of(Field::Title), line_of(Field::Name), line_of(Field::LdrawOrg), line_of(Field::Keywords)],
        out,
    );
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
        let mut out = vec![];
        let old = GOOD.replace("Licensed under CC BY 4.0 : see CAreadme.txt", "Redistributable under CCAL version 2.0 : see CAreadme.txt");
        check_header(&Document::parse(&old), Some("3001.dat"), &mut out);
        assert_eq!(out.iter().map(|i| (i.code, i.severity)).collect::<Vec<_>>(), [("header-license", Severity::Error)]);
        out.clear();
        check_header(&Document::parse(&GOOD.replace("CC BY 4.0 :", "CC BY 2.0 and CC BY 4.0 :")), Some("3001.dat"), &mut out);
        assert_eq!(out.iter().map(|i| (i.code, i.severity)).collect::<Vec<_>>(), [("header-license", Severity::Warning)]);
        assert!(codes(&GOOD.replace("Licensed under CC BY 4.0", "Marked with CC0 1.0"), "3001.dat").is_empty());
    }

    #[test]
    fn pads_sizes_and_keeps_other_spacing() {
        assert_eq!(pad_sizes("Brick 2 x 4"), "Brick  2 x  4");
        assert_eq!(pad_sizes("Brick  1 x 10"), "Brick  1 x 10");
        assert_eq!(pad_sizes("Sticker 1.6 x 1.3 with  5 Chevrons"), "Sticker  1.6 x  1.3 with  5 Chevrons");
        assert_eq!(pad_sizes("Plate  2 x  2 x  0.667"), "Plate  2 x  2 x  0.667");
        assert_eq!(pad_sizes("Minifig Head"), "Minifig Head");
    }

    #[test]
    fn field_checks() {
        let c = codes(&GOOD.replace("0 Brick  2 x  4", "0 Brick 2 x 4"), "parts/3001.dat");
        assert_eq!(c, ["header-description"]);
        let c = codes(&GOOD.replace("0 Brick  2 x  4", "0 Thing"), "parts/3001.dat");
        assert_eq!(c, ["header-category"]);
        let c = codes(&GOOD.replace("0 BFC CERTIFY CCW", "0 BFC CERTIFY CCW\n0 !CATEGORY Brick\n0 !KEYWORDS a, b, a"), "parts/3001.dat");
        assert_eq!(c, ["header-keywords"]);
        let c = codes(&GOOD.replace("Part UPDATE", "Subpart UPDATE"), "parts/s/3001.dat");
        assert!(c.contains(&"header-name-folder") && c.contains(&"header-description"), "{c:?}");
        let c =
            codes(&GOOD.replace("0 !HISTORY 2002-05-07", "0 !PREVIEW 16 0 0 0 1 0 0 0 1 0 0 0 1\n0 !HISTORY 2002-05-07"), "parts/3001.dat");
        assert_eq!(c, ["header-preview"]);
        let c = codes(&GOOD.replace("0 !LDRAW_ORG", "0 LDRAW_ORG"), "parts/3001.dat");
        assert!(c.contains(&"header-obsolete"), "{c:?}");
        let c = codes(
            &GOOD
                .replace("0 BFC CERTIFY CCW\n", "")
                .replace("[PTadmin] Official Update 2002-03\n", "[PTadmin] Official Update 2002-03\n0 BFC CERTIFY CCW\n"),
            "parts/3001.dat",
        );
        assert_eq!(c, ["header-order"]);
        let c = codes(GOOD, "p/3001.dat");
        assert_eq!(c, ["header-type-folder"]);
    }


    #[test]
    fn missing_lines_get_insert_fixes() {
        let bare = "0 Brick  2 x  4\n0 BFC CERTIFY CCW\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\3001s01.dat\n";
        let doc = Document::parse(bare);
        // One fix at a time, checking again in between, as Fix all does.
        let mut fixed = doc.clone();
        for _ in 0..4 {
            let mut out = vec![];
            check_header(&fixed, Some("parts/s/3001s01.dat"), &mut out);
            add_insert_fixes(&fixed, Some("parts/s/3001s01.dat"), "A. Person [ap]", &mut out);
            let is = out.iter().find(|i| i.line.is_none()).unwrap();
            assert!(is.fix.is_some(), "{}", is.code);
            fixed.apply(&is.fix.as_ref().unwrap().edits);
        }
        let head: Vec<String> = fixed.to_text().lines().take(5).map(str::to_string).collect();
        assert_eq!(
            head,
            [
                "0 Brick  2 x  4",
                "0 Name: s\\3001s01.dat",
                "0 Author: A. Person [ap]",
                "0 !LDRAW_ORG Unofficial_Subpart",
                "0 !LICENSE Licensed under CC BY 4.0 : see CAreadme.txt"
            ]
        );
        // No author in the settings: no fix for that line.
        let mut out = vec![];
        check_header(&doc, Some("3001.dat"), &mut out);
        add_insert_fixes(&doc, Some("3001.dat"), "", &mut out);
        assert!(out.iter().any(|i| i.code == "header-author" && i.fix.is_none()));
    }

    #[test]
    fn certify_goes_in_place_of_nocertify_or_in_order() {
        let doc = Document::parse("0 t\n0 Name: a.dat\n0 BFC NOCERTIFY\n3 16 0 0 0 1 0 0 0 1 0\n");
        assert_eq!(certify_edits(&doc), [TextEdit::replace(2, "0 BFC CERTIFY CCW")]);
        let doc = Document::parse("0 t\n0 Name: a.dat\n0 !HISTORY 2020-01-01 [a] x\n3 16 0 0 0 1 0 0 0 1 0\n");
        assert_eq!(certify_edits(&doc), [TextEdit::insert(2, "0 BFC CERTIFY CCW")]);
    }

    #[test]
    fn duplicated_header_lines() {
        let mut out = vec![];
        let text = GOOD.replace("0 BFC CERTIFY CCW\n", "0 BFC CERTIFY CCW\n0 Author: James Jessiman\n0 Name: 3002.dat\n");
        check_duplicates(&Document::parse(&text), &mut out);
        let got: Vec<_> = out.iter().map(|i| (i.code, i.severity, i.fix.is_some())).collect();
        assert_eq!(got, [("header-duplicate", Severity::Info, true), ("header-duplicate", Severity::Info, false)]);
        out.clear();
        check_duplicates(&Document::parse(GOOD), &mut out);
        assert!(out.is_empty());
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
