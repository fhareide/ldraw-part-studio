//! Editing the official header as fields, for the Header panel.
//!
//! [`HeaderFields`] holds one value per header line kind, read from the text.
//! [`set_edits`] turns changed fields back into text edits: a line that
//! exists is replaced where it is, a new one is inserted where the
//! specification puts it, and an emptied one is removed. Nothing else in
//! the file moves. [`tidy_edits`] rewrites the whole header in the standard
//! order, with a blank line between groups.
//!
//! Written from the LDraw.org "Official Library Header Specification"
//! (revision of 21 February 2025) and the !CATEGORY and !KEYWORDS language
//! extension.

use crate::header::Header;
use crate::model::{Document, Kind, TextEdit};

/// Official !CATEGORY values, spelt as the specification spells them
/// (including "Constraction" and "Pov-RAY").
pub const CATEGORIES: &[&str] = &[
    "Animal",
    "Antenna",
    "Arch",
    "Arm",
    "Bar",
    "Baseplate",
    "Belville",
    "Boat",
    "Bracket",
    "Brick",
    "Car",
    "Clikits",
    "Cockpit",
    "Cone",
    "Constraction",
    "Constraction Accessory",
    "Container",
    "Conveyor",
    "Crane",
    "Cylinder",
    "Dish",
    "Door",
    "Duplo",
    "Electric",
    "Exhaust",
    "Fence",
    "Figure",
    "Figure Accessory",
    "Flag",
    "Flexible",
    "Forklift",
    "Freestyle",
    "Garage",
    "Glass",
    "Grab",
    "Helper",
    "Hinge",
    "Homemaker",
    "Hose",
    "Ladder",
    "Lever",
    "Magnet",
    "Minifig",
    "Minifig Accessory",
    "Minifig Arm",
    "Minifig Assembly",
    "Minifig Body",
    "Minifig Footwear",
    "Minifig Hand",
    "Minifig Head",
    "Minifig Headwear",
    "Minifig Hips",
    "Minifig Hipwear",
    "Minifig Leg",
    "Minifig Lower",
    "Minifig Neckwear",
    "Minifig Torso",
    "Minifig Upper",
    "Modulex",
    "Monorail",
    "Moved",
    "Mursten",
    "Obsolete",
    "Panel",
    "Plane",
    "Plant",
    "Plate",
    "Platform",
    "Pov-RAY",
    "Propeller",
    "Quatro",
    "Rack",
    "Roadsign",
    "Rock",
    "Scala",
    "Screw",
    "Sheet Cardboard",
    "Sheet Fabric",
    "Sheet Plastic",
    "Slope",
    "Sphere",
    "Staircase",
    "Sticker",
    "Sticker Shortcut",
    "String",
    "Support",
    "Tail",
    "Tap",
    "Technic",
    "Tile",
    "Tipper",
    "Tractor",
    "Trailer",
    "Train",
    "Turntable",
    "Tyre",
    "Vehicle",
    "Wedge",
    "Wheel",
    "Winch",
    "Window",
    "Windscreen",
    "Wing",
    "Znap",
];

/// `!LDRAW_ORG` types, without the `Unofficial_` prefix.
pub const TYPES: &[&str] = &["Part", "Subpart", "Primitive", "8_Primitive", "48_Primitive", "Shortcut"];

/// `!LDRAW_ORG` qualifiers. `Physical_Colour` is deprecated.
pub const QUALIFIERS: &[&str] = &["Alias", "Flexible_Section", "Physical_Colour"];

/// The BFC values allowed in a header.
pub const BFC_VALUES: &[&str] = &["CERTIFY CCW", "CERTIFY CW", "NOCERTIFY"];

/// The value `!PREVIEW` must not have (it is the default).
pub const IDENTITY_PREVIEW: &str = "16 0 0 0 1 0 0 0 1 0 0 0 1";

/// The kinds of header line, in the order the specification gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Field {
    Title,
    Name,
    Author,
    LdrawOrg,
    License,
    Help,
    Bfc,
    Category,
    Keywords,
    Cmdline,
    Preview,
    History,
}

impl Field {
    pub const ALL: [Field; 12] = [
        Field::Title,
        Field::Name,
        Field::Author,
        Field::LdrawOrg,
        Field::License,
        Field::Help,
        Field::Bfc,
        Field::Category,
        Field::Keywords,
        Field::Cmdline,
        Field::Preview,
        Field::History,
    ];

    /// The word after `0 `, or `None` for the title.
    pub fn keyword(self) -> Option<&'static str> {
        Some(match self {
            Field::Title => return None,
            Field::Name => "Name:",
            Field::Author => "Author:",
            Field::LdrawOrg => "!LDRAW_ORG",
            Field::License => "!LICENSE",
            Field::Help => "!HELP",
            Field::Bfc => "BFC",
            Field::Category => "!CATEGORY",
            Field::Keywords => "!KEYWORDS",
            Field::Cmdline => "!CMDLINE",
            Field::Preview => "!PREVIEW",
            Field::History => "!HISTORY",
        })
    }

    /// Fields that may have several lines.
    pub fn multi(self) -> bool {
        matches!(self, Field::Help | Field::Keywords | Field::History)
    }

    /// Which blank-line group the field belongs to in a tidy header.
    fn group(self) -> u8 {
        match self {
            Field::Title | Field::Name | Field::Author | Field::LdrawOrg | Field::License => 0,
            Field::Help => 1,
            Field::Bfc => 2,
            Field::Category | Field::Keywords => 3,
            Field::Cmdline => 4,
            Field::Preview => 5,
            Field::History => 6,
        }
    }

    /// The line for one value.
    pub fn line(self, value: &str) -> String {
        match self.keyword() {
            None => format!("0 {value}"),
            Some(k) => format!("0 {k} {value}"),
        }
    }
}

/// The header as values: one string per single field (empty when absent)
/// and one string per line for the fields that have several.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HeaderFields {
    pub title: String,
    pub name: String,
    pub author: String,
    pub ldraw_org: String,
    pub license: String,
    pub help: Vec<String>,
    pub bfc: String,
    pub category: String,
    pub keywords: Vec<String>,
    pub cmdline: String,
    pub preview: String,
    pub history: Vec<String>,
}

/// Where each field's lines are in the document.
#[derive(Clone, Debug, Default)]
pub struct FieldLines {
    lines: Vec<(Field, usize)>,
}

impl FieldLines {
    pub fn of(&self, f: Field) -> impl Iterator<Item = usize> + '_ {
        self.lines.iter().filter(move |(g, _)| *g == f).map(|(_, i)| *i)
    }

    /// Every header field line, in document order.
    pub fn all(&self) -> &[(Field, usize)] {
        &self.lines
    }

    /// The line after the last line of any field before `f`, which is where
    /// a new `f` line goes.
    pub(crate) fn insert_at(&self, f: Field) -> usize {
        self.lines.iter().filter(|(g, _)| *g < f).map(|(_, i)| i + 1).max().unwrap_or(0)
    }
}

impl HeaderFields {
    pub fn get(&self, f: Field) -> Vec<String> {
        let one = |s: &String| if s.trim().is_empty() { vec![] } else { vec![s.trim().to_string()] };
        let many = |v: &Vec<String>| v.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        match f {
            Field::Title => one(&self.title),
            Field::Name => one(&self.name),
            Field::Author => one(&self.author),
            Field::LdrawOrg => one(&self.ldraw_org),
            Field::License => one(&self.license),
            Field::Help => many(&self.help),
            Field::Bfc => one(&self.bfc),
            Field::Category => one(&self.category),
            Field::Keywords => many(&self.keywords),
            Field::Cmdline => one(&self.cmdline),
            Field::Preview => one(&self.preview),
            Field::History => many(&self.history),
        }
    }

    fn set(&mut self, f: Field, v: String) {
        match f {
            Field::Title => self.title = v,
            Field::Name => self.name = v,
            Field::Author => self.author = v,
            Field::LdrawOrg => self.ldraw_org = v,
            Field::License => self.license = v,
            Field::Help => self.help.push(v),
            Field::Bfc => self.bfc = v,
            Field::Category => self.category = v,
            Field::Keywords => self.keywords.push(v),
            Field::Cmdline => self.cmdline = v,
            Field::Preview => self.preview = v,
            Field::History => self.history.push(v),
        }
    }

    /// Read the header fields and where they are. Only lines before the first
    /// geometry line count, and of the single fields only the first.
    pub fn read(doc: &Document) -> (HeaderFields, FieldLines) {
        let h = Header::read(doc);
        let mut fields = HeaderFields::default();
        let mut at = FieldLines::default();
        if let Some((i, t)) = &h.title {
            fields.title = t.clone();
            at.lines.push((Field::Title, *i));
        }
        for (i, l) in doc.lines[..h.end].iter().enumerate() {
            let Some((key, rest)) = l.kind.meta() else { continue };
            let Some(f) = Field::ALL.iter().copied().find(|f| f.keyword() == Some(key)) else { continue };
            if f == Field::Bfc && !BFC_VALUES.contains(&rest.split_whitespace().collect::<Vec<_>>().join(" ").as_str()) {
                continue;
            }
            if !f.multi() && at.of(f).next().is_some() {
                continue;
            }
            fields.set(f, rest.to_string());
            at.lines.push((f, i));
        }
        at.lines.sort_by_key(|(_, i)| *i);
        (fields, at)
    }

    /// The keywords as one list, split on commas.
    pub fn keyword_list(&self) -> Vec<String> {
        self.keywords
            .iter()
            .flat_map(|l| l.split(','))
            .map(|k| k.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|k| !k.is_empty())
            .collect()
    }

    /// The category the part is in: `!CATEGORY`, or else the first word of
    /// the description (after any `~`, `=`, `_` or `|`).
    pub fn effective_category(&self) -> String {
        if !self.category.trim().is_empty() {
            return self.category.trim().to_string();
        }
        first_word(&self.title).to_string()
    }
}

/// The first word of a description, after the prefix characters.
pub fn first_word(title: &str) -> &str {
    title.trim_start_matches(['~', '=', '_', '|']).split_whitespace().next().unwrap_or("")
}

/// Wrap keywords into `!KEYWORDS` lines of at most 80 characters.
pub fn keyword_lines(keywords: &[String]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut cur = String::new();
    for k in keywords {
        // "0 !KEYWORDS " is 12 characters.
        if !cur.is_empty() && 12 + cur.len() + 2 + k.len() > 80 {
            out.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push_str(", ");
        }
        cur.push_str(k);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Edits that change the document's header to `new`. Fields that did not
/// change are left alone, so typing in one field never moves other lines.
pub fn set_edits(doc: &Document, new: &HeaderFields) -> Vec<TextEdit> {
    let (old, at) = HeaderFields::read(doc);
    let mut edits: Vec<TextEdit> = vec![];
    // New lines that go at the same place are merged into one edit, in
    // field order.
    let mut inserts: Vec<(usize, Vec<String>)> = vec![];
    for f in Field::ALL {
        let (was, now) = (old.get(f), new.get(f));
        let lines: Vec<usize> = at.of(f).collect();
        // A line that is present with only spacing differences is unchanged.
        if was == now && lines.len() == was.len() {
            continue;
        }
        let texts: Vec<String> = now.iter().map(|v| f.line(v)).collect();
        match lines.split_first() {
            Some((first, rest)) => {
                edits.push(TextEdit { line: *first, remove: 1, insert: texts });
                edits.extend(rest.iter().map(|&i| TextEdit::delete(i)));
            }
            None if !texts.is_empty() => {
                let pos = at.insert_at(f);
                match inserts.iter_mut().find(|(p, _)| *p == pos) {
                    Some((_, v)) => v.extend(texts),
                    None => inserts.push((pos, texts)),
                }
            }
            None => {}
        }
    }
    edits.extend(inserts.into_iter().map(|(line, insert)| TextEdit { line, remove: 0, insert }));
    edits
}

/// The header lines in the standard order, with a blank line between groups.
pub fn tidy_lines(fields: &HeaderFields) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut group = None;
    for f in Field::ALL {
        let values = fields.get(f);
        if values.is_empty() {
            continue;
        }
        if group.is_some_and(|g| g != f.group()) {
            out.push(String::new());
        }
        group = Some(f.group());
        out.extend(values.iter().map(|v| f.line(v)));
    }
    out
}

/// Edits that rewrite the header in the standard order. Other lines found
/// among the header lines (comments) keep their order and follow it.
pub fn tidy_edits(doc: &Document) -> Vec<TextEdit> {
    let (fields, at) = HeaderFields::read(doc);
    let Some(last) = at.all().iter().map(|(_, i)| *i).max() else { return vec![] };
    let first = doc.lines.iter().position(|l| l.kind != Kind::Empty).unwrap_or(0).min(last);
    let is_field = |i: usize| at.all().iter().any(|(_, j)| *j == i);
    let mut insert = tidy_lines(&fields);
    let others: Vec<String> =
        (first..=last).filter(|&i| !is_field(i) && doc.lines[i].kind != Kind::Empty).map(|i| doc.lines[i].raw.clone()).collect();
    if !others.is_empty() {
        insert.push(String::new());
        insert.extend(others);
    }
    // Blank lines after the header stay as they are; add one if there is none.
    let end = last + 1;
    if doc.lines.get(end).is_some_and(|l| l.kind != Kind::Empty) {
        insert.push(String::new());
    }
    let current: Vec<&str> = doc.lines[first..end].iter().map(|l| l.raw.trim_end()).collect();
    if current == insert.iter().map(|s| s.as_str()).collect::<Vec<_>>() {
        return vec![];
    }
    vec![TextEdit { line: first, remove: end - first, insert }]
}

/// A `!LDRAW_ORG` value taken apart: `Unofficial_Part Alias UPDATE 2024-01`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OrgLine {
    pub unofficial: bool,
    pub kind: String,
    pub qualifiers: Vec<String>,
    /// Empty, `ORIGINAL`, or `UPDATE YYYY-RR`.
    pub release: String,
}

impl OrgLine {
    /// `None` when the value has words this does not know, so the panel
    /// falls back to plain text and nothing is lost.
    pub fn parse(v: &str) -> Option<OrgLine> {
        let t: Vec<&str> = v.split_whitespace().collect();
        let (ty, mut rest) = t.split_first()?;
        let unofficial = ty.starts_with("Unofficial_");
        let kind = ty.strip_prefix("Unofficial_").unwrap_or(ty);
        if !TYPES.contains(&kind) {
            return None;
        }
        let mut qualifiers = vec![];
        while let Some((q, r)) = rest.split_first()
            && QUALIFIERS.contains(q)
        {
            qualifiers.push(q.to_string());
            rest = r;
        }
        let release = match rest {
            [] => String::new(),
            ["ORIGINAL"] => "ORIGINAL".into(),
            ["UPDATE", u] => format!("UPDATE {u}"),
            _ => return None,
        };
        Some(OrgLine { unofficial, kind: kind.to_string(), qualifiers, release })
    }

    pub fn to_value(&self) -> String {
        let mut s = if self.unofficial { format!("Unofficial_{}", self.kind) } else { self.kind.clone() };
        // Qualifiers in the specification's order.
        for q in QUALIFIERS {
            if self.qualifiers.iter().any(|x| x == q) {
                s.push(' ');
                s.push_str(q);
            }
        }
        if !self.release.is_empty() {
            s.push(' ');
            s.push_str(&self.release);
        }
        s
    }
}

/// A `!HISTORY` value taken apart: `2024-05-01 [user] text`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HistoryEntry {
    pub date: String,
    /// `[UserName]` or `{Real Name}`, brackets included.
    pub who: String,
    pub text: String,
}

impl HistoryEntry {
    pub fn parse(v: &str) -> HistoryEntry {
        let v = v.trim();
        let (date, rest) = v.split_once(char::is_whitespace).unwrap_or((v, ""));
        let rest = rest.trim_start();
        let close = match rest.chars().next() {
            Some('[') => rest.find(']'),
            Some('{') => rest.find('}'),
            _ => None,
        };
        match close {
            Some(c) => HistoryEntry { date: date.into(), who: rest[..=c].into(), text: rest[c + 1..].trim().into() },
            None => HistoryEntry { date: date.into(), who: String::new(), text: rest.into() },
        }
    }

    pub fn to_value(&self) -> String {
        [self.date.trim(), self.who.trim(), self.text.trim()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" ")
    }
}

/// Today's date as `YYYY-MM-DD` (UTC), for new history entries.
pub fn today() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (y, m, d) = civil_from_days((secs / 86_400) as i64);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Days since 1970-01-01 to a calendar date (Howard Hinnant's algorithm).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

/// The folder a type belongs in, as written in `Name:` (`s\`, `48\`, `8\`).
pub fn name_folder(kind: &str) -> &'static str {
    match kind {
        "Subpart" => "s\\",
        "48_Primitive" => "48\\",
        "8_Primitive" => "8\\",
        _ => "",
    }
}

/// The type a file's folder implies, from its path: `parts/s/x.dat` is a
/// subpart, `p/48/x.dat` a hi-res primitive. `None` when the path says
/// nothing (a file outside a library tree).
pub fn kind_from_path(path: &str) -> Option<&'static str> {
    let parts: Vec<String> = path.replace('\\', "/").to_lowercase().split('/').map(str::to_string).collect();
    let n = parts.len();
    if n < 2 {
        return None;
    }
    let parent = parts[n - 2].as_str();
    let grand = if n >= 3 { parts[n - 3].as_str() } else { "" };
    match (grand, parent) {
        ("parts" | "", "s") => Some("Subpart"),
        ("p" | "", "48") => Some("48_Primitive"),
        ("p" | "", "8") => Some("8_Primitive"),
        (_, "p") => Some("Primitive"),
        (_, "parts") => Some("Part"),
        _ => None,
    }
}

/// A starting header for a file that has none, from the settings and the
/// file's name and folder.
pub fn new_header(file_path: Option<&str>, author: &str, license: &str) -> HeaderFields {
    let kind = file_path.and_then(kind_from_path).unwrap_or("Part");
    let base = file_path.map(|p| p.rsplit(['/', '\\']).next().unwrap_or(p).to_string()).unwrap_or_default();
    HeaderFields {
        title: if kind == "Subpart" { "~".into() } else { String::new() },
        name: if base.is_empty() { String::new() } else { format!("{}{base}", name_folder(kind)) },
        author: author.into(),
        ldraw_org: format!("Unofficial_{kind}"),
        license: license.into(),
        bfc: "CERTIFY CCW".into(),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PART: &str = "0 Brick  2 x  4\n0 Name: 3001.dat\n0 Author: James Jessiman\n0 !LDRAW_ORG Part UPDATE 2004-03\n0 !LICENSE Licensed under CC BY 4.0 : see CAreadme.txt\n\n0 BFC CERTIFY CCW\n\n0 !HISTORY 2002-05-07 {unknown} BFC Certification\n0 !HISTORY 2002-06-11 [PTadmin] Official Update 2002-03\n\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\3001s01.dat\n";

    fn apply(text: &str, edits: &[TextEdit]) -> String {
        let mut d = Document::parse(text);
        d.apply(edits);
        d.to_text()
    }

    #[test]
    fn reads_fields() {
        let (f, at) = HeaderFields::read(&Document::parse(PART));
        assert_eq!(f.title, "Brick  2 x  4");
        assert_eq!(f.name, "3001.dat");
        assert_eq!(f.bfc, "CERTIFY CCW");
        assert_eq!(f.history.len(), 2);
        assert_eq!(at.of(Field::History).collect::<Vec<_>>(), [8, 9]);
        assert_eq!(f.effective_category(), "Brick");
    }

    #[test]
    fn unchanged_fields_give_no_edits() {
        let d = Document::parse(PART);
        let (f, _) = HeaderFields::read(&d);
        assert!(set_edits(&d, &f).is_empty());
    }

    #[test]
    fn edits_in_place_and_inserts_in_order() {
        let d = Document::parse(PART);
        let (mut f, _) = HeaderFields::read(&d);
        f.author = "Someone [them]".into();
        f.category = "Brick".into();
        f.keywords = vec!["box, house".into()];
        f.help = vec!["One".into()];
        f.history.pop();
        let out = apply(PART, &set_edits(&d, &f));
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines[2], "0 Author: Someone [them]");
        // !HELP after !LICENSE; !CATEGORY and !KEYWORDS after BFC.
        assert_eq!(lines[5], "0 !HELP One");
        let bfc = lines.iter().position(|l| l.contains("BFC")).unwrap();
        assert_eq!(lines[bfc + 1], "0 !CATEGORY Brick");
        assert_eq!(lines[bfc + 2], "0 !KEYWORDS box, house");
        assert_eq!(out.matches("!HISTORY").count(), 1);
        // Writing the result's own fields back changes nothing.
        let d2 = Document::parse(&out);
        let (f2, _) = HeaderFields::read(&d2);
        assert_eq!(f2.keywords, f.keywords);
        assert!(set_edits(&d2, &f2).is_empty());
    }

    #[test]
    fn tidy_orders_and_spaces() {
        let messy = "0 Thing\n0 Author: A\n0 Name: t.dat\n0 !HISTORY 2020-01-01 [a] x\n0 // note\n0 BFC CERTIFY CCW\n0 !LICENSE Licensed under CC BY 4.0 : see CAreadme.txt\n0 !LDRAW_ORG Unofficial_Part\n3 16 0 0 0 1 0 0 0 0 1\n";
        let out = apply(messy, &tidy_edits(&Document::parse(messy)));
        assert_eq!(
            out,
            "0 Thing\n0 Name: t.dat\n0 Author: A\n0 !LDRAW_ORG Unofficial_Part\n0 !LICENSE Licensed under CC BY 4.0 : see CAreadme.txt\n\n0 BFC CERTIFY CCW\n\n0 !HISTORY 2020-01-01 [a] x\n\n0 // note\n\n3 16 0 0 0 1 0 0 0 0 1\n"
        );
        assert!(tidy_edits(&Document::parse(&out)).is_empty());
        assert!(tidy_edits(&Document::parse(PART)).is_empty());
    }

    #[test]
    fn org_and_history_round_trip() {
        let o = OrgLine::parse("Unofficial_Part Alias").unwrap();
        assert!(o.unofficial && o.kind == "Part" && o.qualifiers == ["Alias"]);
        assert_eq!(o.to_value(), "Unofficial_Part Alias");
        assert_eq!(OrgLine::parse("Part UPDATE 2004-03").unwrap().release, "UPDATE 2004-03");
        assert!(OrgLine::parse("Part Strange").is_none());
        let h = HistoryEntry::parse("2002-06-11 [PTadmin] Official Update 2002-03");
        assert_eq!((h.date.as_str(), h.who.as_str(), h.text.as_str()), ("2002-06-11", "[PTadmin]", "Official Update 2002-03"));
        assert_eq!(h.to_value(), "2002-06-11 [PTadmin] Official Update 2002-03");
        assert_eq!(HistoryEntry::parse("2002-05-07 {Real Name} x").who, "{Real Name}");
    }

    #[test]
    fn dates_and_paths() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_454), (2026, 1, 1));
        assert_eq!(today().len(), 10);
        assert_eq!(kind_from_path("C:/LDraw/parts/s/3001s01.dat"), Some("Subpart"));
        assert_eq!(kind_from_path("unofficial/p/48/4-4disc.dat"), Some("48_Primitive"));
        assert_eq!(kind_from_path("x/parts/3001.dat"), Some("Part"));
        assert_eq!(kind_from_path("3001.dat"), None);
        assert_eq!(kind_from_path("s\\3001s01.dat"), Some("Subpart"));
        let h = new_header(Some("lib/parts/s/9s01.dat"), "A [a]", "L");
        assert_eq!((h.name.as_str(), h.ldraw_org.as_str(), h.title.as_str()), ("s\\9s01.dat", "Unofficial_Subpart", "~"));
    }

    #[test]
    fn keywords_wrap_at_80() {
        let k: Vec<String> = (0..30).map(|i| format!("keyword{i}")).collect();
        let lines = keyword_lines(&k);
        assert!(lines.len() > 1);
        assert!(lines.iter().all(|l| 12 + l.len() <= 80));
    }
}

#[cfg(test)]
mod library_tests {
    use super::*;
    use crate::library::{find_library, ldraw_files};

    /// On official files: reading and writing back changes nothing, and Tidy
    /// keeps every header value and every other line.
    #[test]
    fn round_trip_and_tidy_on_official_files() {
        let Some(root) = find_library() else { return };
        let mut files = ldraw_files(&root.join("parts"));
        files.extend(ldraw_files(&root.join("p")));
        let (mut tidied, mut bad) = (0, vec![]);
        for path in files.iter().step_by(files.len() / 2000 + 1) {
            let Ok(text) = crate::files::read_to_string(path) else { continue };
            let doc = Document::parse(&text);
            let (fields, _) = HeaderFields::read(&doc);
            if !set_edits(&doc, &fields).is_empty() {
                bad.push(format!("{}: write-back changed it", path.display()));
            }
            let edits = tidy_edits(&doc);
            if edits.is_empty() {
                continue;
            }
            tidied += 1;
            let mut d = doc.clone();
            d.apply(&edits);
            let (after, _) = HeaderFields::read(&d);
            let non_empty = |d: &Document| d.lines.iter().filter(|l| l.kind != Kind::Empty).count();
            if after != fields || non_empty(&d) != non_empty(&doc) || !tidy_edits(&d).is_empty() {
                bad.push(format!("{}: tidy lost or moved something", path.display()));
            }
        }
        eprintln!("tidy changed {tidied} files");
        assert!(bad.is_empty(), "{}", bad[..bad.len().min(10)].join("\n"));
    }
}
