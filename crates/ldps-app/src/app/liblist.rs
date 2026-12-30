//! The library's files with their titles, for the Library panel and for the
//! names offered while a reference is typed (see `complete`), and how well
//! each one fits what was typed.

use eframe::egui;
use ldps_core::Library;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LibKind {
    Part,
    Subpart,
    Primitive,
    Other,
    /// Not from a library: next to the part, or open in a tab.
    Own,
}

impl LibKind {
    pub fn label(self) -> &'static str {
        match self {
            LibKind::Part => "Parts",
            LibKind::Subpart => "Subparts",
            LibKind::Primitive => "Primitives",
            LibKind::Other | LibKind::Own => "Other",
        }
    }

    /// What one file of the kind is.
    pub fn one(self) -> &'static str {
        match self {
            LibKind::Part => "Part",
            LibKind::Subpart => "Subpart",
            LibKind::Primitive => "Primitive",
            LibKind::Other => "Model",
            LibKind::Own => "Your file",
        }
    }
}

#[derive(Clone, Debug)]
pub struct LibEntry {
    /// The normalised reference name (`s/3001s01.dat`).
    pub name: String,
    pub title: String,
    pub kind: LibKind,
    /// Lowercase name and title, for searching.
    pub key: String,
    /// The lowercase title, with single spaces.
    plain: String,
    /// How many official parts use it (primitives only).
    uses: u32,
}

impl LibEntry {
    pub fn new(name: &str, title: String, kind: LibKind) -> LibEntry {
        let lower = title.to_lowercase();
        let plain = lower.split_whitespace().collect::<Vec<_>>().join(" ");
        LibEntry { name: name.to_string(), key: format!("{} {lower}", name.to_lowercase()), title, kind, plain, uses: uses(name) }
    }

    pub fn moved(&self) -> bool {
        self.plain.starts_with("~moved to")
    }
}

/// How many of the official parts use a primitive, counted in LDraw's
/// complete.zip of late 2026: only there to put the common ones first.
fn uses(name: &str) -> u32 {
    static USES: OnceLock<rustc_hash::FxHashMap<&'static str, u32>> = OnceLock::new();
    let all = USES.get_or_init(|| include_str!("prim_uses.txt").lines().filter_map(|l| l.split_once(' ')).filter_map(|(n, k)| Some((k, n.parse().ok()?))).collect());
    all.get(name).copied().unwrap_or(0)
}

/// How a file fits a search; the smallest is best. By how it was found, then
/// files not meant to be used on their own last, the most used first, and
/// the shortest names first.
pub type Rank = (u8, bool, std::cmp::Reverse<u32>, usize);

/// Ranks up to this one were found by the start of their name.
pub const BY_NAME: u8 = 2;

/// What was typed, made comparable to names and titles.
pub fn query(typed: &str) -> String {
    typed.to_lowercase().replace('\\', "/").split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn rank(e: &LibEntry, q: &str) -> Option<Rank> {
    if e.moved() {
        return None;
    }
    let base = e.name.rsplit('/').next().unwrap_or(&e.name);
    let how = if e.name == q || e.name.strip_suffix(".dat") == Some(q) {
        0
    } else if e.name.starts_with(q) {
        1
    } else if base.starts_with(q) || e.plain == q {
        BY_NAME
    } else if e.plain.starts_with(q) {
        3
    } else if q.split(' ').all(|w| e.plain.match_indices(w).any(|(i, _)| i == 0 || e.plain.as_bytes()[i - 1] == b' ')) {
        4
    } else if e.name.contains(q) {
        5
    } else if q.split(' ').all(|w| e.key.contains(w)) {
        6
    } else {
        return None;
    };
    Some((how, e.title.starts_with(['~', '=', '_']), std::cmp::Reverse(e.uses), e.name.len()))
}

/// The name as a file refers to it: LDraw separates folders with `\`.
pub fn in_reference(name: &str) -> String {
    name.replace('/', "\\")
}

type Entries = Arc<Vec<LibEntry>>;

/// Every file of the library in front, read in the background when first asked for.
#[derive(Default)]
pub struct LibList {
    of: Option<Arc<Library>>,
    slot: Arc<Mutex<Option<Entries>>>,
}

impl LibList {
    /// The list, or None while it is read (then it asks for a new frame when done).
    pub fn get(&mut self, lib: &Arc<Library>, ctx: &egui::Context) -> Option<Entries> {
        if !self.of.as_ref().is_some_and(|l| Arc::ptr_eq(l, lib)) {
            self.of = Some(lib.clone());
            self.slot = Arc::default();
            let (slot, lib, ctx) = (self.slot.clone(), lib.clone(), ctx.clone());
            std::thread::spawn(move || {
                let mut v: Vec<LibEntry> = lib
                    .entries()
                    .map(|(name, path)| LibEntry::new(name, title_of(path), kind_of(lib.source_of(path).map_or(&lib.root, |s| &s.root), path)))
                    .collect();
                v.sort_by(|a, b| a.name.cmp(&b.name));
                *slot.lock().unwrap() = Some(Arc::new(v));
                ctx.request_repaint();
            });
        }
        self.slot.lock().unwrap().clone()
    }
}

fn kind_of(root: &Path, path: &Path) -> LibKind {
    let rel = path.strip_prefix(root).unwrap_or(path).to_string_lossy().replace('\\', "/").to_ascii_lowercase();
    if rel.starts_with("p/") {
        LibKind::Primitive
    } else if rel.starts_with("parts/s/") {
        LibKind::Subpart
    } else if rel.starts_with("parts/") {
        LibKind::Part
    } else {
        LibKind::Other
    }
}

/// The first line of a file, without the `0 `.
pub fn title_of(path: &Path) -> String {
    let Ok(start) = ldps_core::files::read_start(path, 300) else { return String::new() };
    let line = start.split(|b| *b == b'\n').next().unwrap_or_default();
    let line = line.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(line);
    title_in(&String::from_utf8_lossy(line))
}

pub fn title_in(line: &str) -> String {
    let s = line.trim();
    s.strip_prefix("0 ").unwrap_or(s).trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn order(q: &str) -> Vec<String> {
        let list = [
            ("3001.dat", "Brick  2 x  4", LibKind::Part),
            ("30010.dat", "~Moved to 3001", LibKind::Part),
            ("3001a.dat", "Brick  2 x  4 without Tubes", LibKind::Part),
            ("s/3001s01.dat", "~Brick  2 x  4 without Front and Back Faces", LibKind::Subpart),
            ("3010.dat", "Brick  1 x  4", LibKind::Part),
            ("4-4cyli.dat", "Cylinder 1.0", LibKind::Primitive),
            ("4-4edge.dat", "Circle 1.0", LibKind::Primitive),
            ("48/4-4cyli.dat", "Hi-Res Cylinder 1.0", LibKind::Primitive),
            ("4-4aaaa.dat", "Never used", LibKind::Primitive),
        ];
        let q = query(q);
        let mut v: Vec<_> = list.iter().filter_map(|(n, t, k)| rank(&LibEntry::new(n, t.to_string(), *k), &q).map(|r| (r, n.to_string()))).collect();
        v.sort();
        v.into_iter().map(|x| x.1).collect()
    }

    #[test]
    fn the_likely_file_comes_first() {
        assert_eq!(order("3001"), ["3001.dat", "3001a.dat", "s/3001s01.dat"]);
        assert_eq!(order("4-4"), ["4-4edge.dat", "4-4cyli.dat", "4-4aaaa.dat", "48/4-4cyli.dat"]);
        assert_eq!(order("brick 2 x 4"), ["3001.dat", "3001a.dat", "s/3001s01.dat"]);
        assert_eq!(order("BRICK without")[0], "3001a.dat");
        assert_eq!(order("48\\4")[0], "48/4-4cyli.dat");
        assert_eq!(order("cyli"), ["4-4cyli.dat", "48/4-4cyli.dat"]);
        assert!(order("nothing").is_empty());
    }
}
