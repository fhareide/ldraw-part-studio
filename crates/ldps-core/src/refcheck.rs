//! Checks that look inside the files a part refers to: `~Moved to` parts,
//! empty and flat subfiles, and references that lead back to the part.
//!
//! Severities follow LDPE (see `docs/parts-tracker-decisions.md`). The
//! files read here are kept in a cache shared by every check, keyed by path
//! and modification time, so checking again after an edit reads nothing new.

use crate::check::{Issue, Severity};
use crate::decimal::Dec;
use crate::library::{Library, locate};
use crate::model::{Document, Kind, SubfileRef, TextEdit, Vertex, format_kind, normalize_name};
use rustc_hash::{FxHashMap, FxHashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::SystemTime;

/// Smallest and largest corner.
type Bounds = [[f64; 3]; 2];

/// A size below this counts as flat.
const FLAT: f64 = 1e-6;

/// What the checks need to know about one file.
struct Info {
    /// The colour and reference a `~Moved to` file points to.
    moved_to: Option<(String, SubfileRef)>,
    /// The bounds of its own lines (types 2 to 5).
    own: Option<Bounds>,
    /// Its references: normalised name and transform (position, then the
    /// matrix by rows).
    refs: Vec<(String, [f64; 12])>,
}

impl Info {
    fn read(doc: &Document) -> Info {
        let first = doc.lines.iter().find(|l| l.kind != Kind::Empty);
        let moved = matches!(first.map(|l| &l.kind), Some(Kind::Comment(t)) if t.trim_start_matches('~').starts_with("Moved to"));
        let mut info = Info { moved_to: None, own: None, refs: vec![] };
        for l in &doc.lines {
            match &l.kind {
                Kind::Ref(r) => {
                    if moved && info.moved_to.is_none() {
                        info.moved_to = Some((l.colour_raw.clone(), r.clone()));
                    }
                    info.refs.push((normalize_name(&r.file), affine(r)));
                }
                Kind::Line(v) => grow(&mut info.own, v),
                Kind::Tri(v) => grow(&mut info.own, v),
                Kind::Quad(v) => grow(&mut info.own, v),
                // The control points are not drawn.
                Kind::Cond(v) => grow(&mut info.own, &v[..2]),
                _ => {}
            }
        }
        info
    }
}

fn affine(r: &SubfileRef) -> [f64; 12] {
    let [x, y, z] = r.pos.f();
    let m = r.mat_f();
    [x, y, z, m[0], m[1], m[2], m[3], m[4], m[5], m[6], m[7], m[8]]
}

fn grow(b: &mut Option<Bounds>, vs: &[Vertex]) {
    for v in vs {
        add_point(b, v.f());
    }
}

fn add_point(b: &mut Option<Bounds>, p: [f64; 3]) {
    let [lo, hi] = b.get_or_insert([p, p]);
    for k in 0..3 {
        lo[k] = lo[k].min(p[k]);
        hi[k] = hi[k].max(p[k]);
    }
}

fn transform(t: &[f64; 12], p: [f64; 3]) -> [f64; 3] {
    let m = &t[3..];
    [0, 1, 2].map(|r| t[r] + m[3 * r] * p[0] + m[3 * r + 1] * p[1] + m[3 * r + 2] * p[2])
}

/// Parsed files, by path, with the modification time they were read at; and
/// the bounds of each file with everything it refers to.
#[derive(Default)]
struct Cache {
    files: FxHashMap<PathBuf, (Option<SystemTime>, Arc<Info>)>,
    /// By folder of the checked file (whose files come first) and path. The
    /// bool says whether every subfile was found.
    bounds: FxHashMap<(Option<PathBuf>, PathBuf), (Option<Bounds>, bool)>,
}

static CACHE: LazyLock<Mutex<Cache>> = LazyLock::new(Default::default);

/// One check's view of the subfiles.
pub(crate) struct Subfiles<'a> {
    library: Option<&'a Library>,
    base_dir: Option<&'a Path>,
    /// Names the checked file is known by, normalised.
    own: Vec<String>,
    found: FxHashMap<String, Option<(PathBuf, Arc<Info>)>>,
    /// Bounds of files with a subfile missing: for this check only, as the
    /// subfile may turn up.
    partial: FxHashMap<PathBuf, Option<Bounds>>,
    /// Files that do not lead back to the checked file.
    no_way_back: FxHashSet<PathBuf>,
}

impl<'a> Subfiles<'a> {
    pub(crate) fn new(library: Option<&'a Library>, base_dir: Option<&'a Path>, own: Vec<String>) -> Self {
        Subfiles { library, base_dir, own, found: Default::default(), partial: Default::default(), no_way_back: Default::default() }
    }

    /// The file a name refers to, as the 3D view finds it.
    fn get(&mut self, name: &str) -> Option<(PathBuf, Arc<Info>)> {
        let key = normalize_name(name);
        if let Some(f) = self.found.get(&key) {
            return f.clone();
        }
        let path = locate(self.library, self.base_dir, &key).map(|l| l.path);
        let found = path.and_then(|p| load(&p).map(|i| (p, i)));
        self.found.insert(key, found.clone());
        found
    }

    /// Bounds of a file with its subfiles, and whether every subfile was found.
    fn bounds(&mut self, path: &Path, info: &Info, stack: &mut Vec<PathBuf>) -> (Option<Bounds>, bool) {
        let key = (self.base_dir.map(Path::to_path_buf), path.to_path_buf());
        if let Some(b) = CACHE.lock().unwrap().bounds.get(&key) {
            return *b;
        }
        if let Some(b) = self.partial.get(path) {
            return (*b, false);
        }
        if stack.iter().any(|p| p == path) {
            return (None, false);
        }
        stack.push(path.to_path_buf());
        let mut b = info.own;
        let mut complete = true;
        for (name, t) in &info.refs {
            let Some((child, child_info)) = self.get(name) else {
                complete = false;
                continue;
            };
            let (cb, c) = self.bounds(&child, &child_info, stack);
            complete &= c;
            if let Some([lo, hi]) = cb {
                for corner in 0..8 {
                    let p = [0, 1, 2].map(|k| if corner >> k & 1 == 0 { lo[k] } else { hi[k] });
                    add_point(&mut b, transform(t, p));
                }
            }
        }
        stack.pop();
        if complete {
            CACHE.lock().unwrap().bounds.insert(key, (b, complete));
        } else {
            self.partial.insert(path.to_path_buf(), b);
        }
        (b, complete)
    }

    /// Whether a file draws nothing on purpose: it refers to the library's
    /// `empty.dat` placeholder, as the chord primitives do.
    fn placeholder(&mut self, info: &Info, stack: &mut Vec<PathBuf>) -> bool {
        if info.refs.iter().any(|(n, _)| n == "empty.dat") {
            return true;
        }
        info.refs.iter().any(|(n, _)| {
            let Some((p, i)) = self.get(n) else { return false };
            if stack.contains(&p) {
                return false;
            }
            stack.push(p);
            let found = self.placeholder(&i, stack);
            stack.pop();
            found
        })
    }

    /// The first subfile on a way from `path` back to the checked file.
    fn way_back(&mut self, path: &Path, info: &Info, visiting: &mut Vec<PathBuf>) -> bool {
        if self.no_way_back.contains(path) || visiting.iter().any(|p| p == path) {
            return false;
        }
        if info.refs.iter().any(|(n, _)| self.own.contains(n)) {
            return true;
        }
        visiting.push(path.to_path_buf());
        let back = info.refs.iter().any(|(n, _)| self.get(n).is_some_and(|(p, i)| self.way_back(&p, &i, visiting)));
        visiting.pop();
        if !back {
            self.no_way_back.insert(path.to_path_buf());
        }
        back
    }

    /// The checks on one reference line. `invertnext` is the line of a
    /// `0 BFC INVERTNEXT` right before it.
    pub(crate) fn check_ref(&mut self, i: usize, colour_raw: &str, r: &SubfileRef, invertnext: Option<usize>, out: &mut Vec<Issue>) {
        let Some((path, info)) = self.get(&r.file) else { return };
        if normalize_name(&r.file) == "empty.dat" {
            return;
        }
        let issue = |severity, code, message: String| Issue { line: Some(i), severity, code, message, fix: None, other: None, at: vec![] };

        if let Some((colour, to)) = &info.moved_to {
            let fixed = moved_ref(colour_raw, r, colour, to);
            out.push(
                issue(Severity::Error, "moved-to", format!("'{}' has moved to '{}'", r.file, to.file))
                    .with_fix("Use the new part", vec![TextEdit::replace(i, fixed)]),
            );
            return;
        }

        if !self.own.contains(&normalize_name(&r.file)) && self.way_back(&path, &info, &mut vec![]) {
            out.push(issue(Severity::Error, "recursive-reference", format!("'{}' refers back to this file", r.file)));
            return;
        }

        let (bounds, complete) = self.bounds(&path, &info, &mut vec![]);
        if !complete {
            return;
        }
        let Some([lo, hi]) = bounds else {
            if !self.placeholder(&info, &mut vec![]) {
                out.push(issue(Severity::Warning, "empty-subfile", format!("'{}' draws nothing", r.file)));
            } else if let Some(inv) = invertnext {
                // A chord too short to draw at this resolution, but there for
                // tools that put a finer one in its place: flat on Y as the
                // other chords are.
                let fixed = flat_fix(r, 1, 0.0, |v| -v);
                out.push(
                    issue(
                        Severity::Error,
                        "flat-invertnext",
                        format!("'{}' is flat on its Y axis (and empty): use a -1 scale there instead of BFC INVERTNEXT", r.file),
                    )
                    .with_fix("Use a -1 Y scale", vec![TextEdit::delete(inv), TextEdit::replace(i, format_kind(colour_raw, &Kind::Ref(fixed)))]),
                );
            }
            return;
        };
        let flat: Vec<usize> = (0..3).filter(|&k| hi[k] - lo[k] < FLAT).collect();
        if flat.len() == 3 {
            out.push(issue(Severity::Warning, "empty-subfile", format!("'{}' is a single point", r.file)));
            return;
        }
        if r.determinant().abs() < 1e-9 {
            return;
        }
        let axis = |k: usize| ["X", "Y", "Z"][k];
        let line = |r: SubfileRef| format_kind(colour_raw, &Kind::Ref(r));
        let m = r.mat_f();
        let len = |k: usize| (m[k].powi(2) + m[3 + k].powi(2) + m[6 + k].powi(2)).sqrt();
        for &k in &flat {
            let len_k = len(k);
            // A subfile scaled the same on every axis is scaled as a whole;
            // one flat at 0 there (discs, rings, edges) looks the same at any
            // scale. Elsewhere the scale moves it, which is seldom meant.
            let even = (0..3).filter(|j| !flat.contains(j)).any(|j| (len(j) - len_k).abs() <= 1e-3 * len(j).max(len_k));
            let c = lo[k];
            if (len_k - 1.0).abs() > FLAT && !even && c.abs() >= FLAT {
                let fixed = flat_fix(r, k, c, |v| v / len_k);
                out.push(
                    issue(
                        Severity::Warning,
                        "flat-scaled",
                        format!("'{}' is flat at {} = {c}, so its scale there only moves it", r.file, axis(k)),
                    )
                    .with_fix("Make the scale 1 and keep it in place", vec![TextEdit::replace(i, line(fixed))]),
                );
            }
        }
        if let Some(inv) = invertnext
            && !flat.is_empty()
        {
            let k = mirror_axis(&flat, &lo);
            let fixed = flat_fix(r, k, lo[k], |v| -v);
            out.push(
                issue(
                    Severity::Error,
                    "flat-invertnext",
                    format!("'{}' is flat on its {} axis: use a -1 scale there instead of BFC INVERTNEXT", r.file, axis(k)),
                )
                .with_fix(format!("Use a -1 {} scale", axis(k)), vec![TextEdit::delete(inv), TextEdit::replace(i, line(fixed))]),
            );
        }
    }
}

/// Of the axes a subfile is flat on, the one to mirror it on: one where it
/// is at 0 if there is one, as it need not move then.
fn mirror_axis(flat: &[usize], lo: &[f64; 3]) -> usize {
    flat.iter().copied().find(|&k| lo[k].abs() < FLAT).unwrap_or(flat[0])
}

/// The reference turned inside out by a -1 scale on an axis its subfile is
/// flat on, drawing the same: `BFC INVERTNEXT` is an error there. `None` when
/// the subfile is not flat, is not found, or the matrix has no inverse.
pub fn flipped_flat(r: &SubfileRef, library: Option<&Library>, base_dir: Option<&Path>) -> Option<SubfileRef> {
    if r.determinant().abs() < 1e-9 {
        return None;
    }
    let mut files = Subfiles::new(library, base_dir, vec![]);
    let (path, info) = files.get(&r.file)?;
    let (bounds, complete) = files.bounds(&path, &info, &mut vec![]);
    if !complete {
        return None;
    }
    let Some([lo, hi]) = bounds else {
        // As the check has it: an empty chord is flat on Y.
        let empty = normalize_name(&r.file) != "empty.dat" && files.placeholder(&info, &mut vec![]);
        return empty.then(|| flat_fix(r, 1, 0.0, |v| -v));
    };
    let flat: Vec<usize> = (0..3).filter(|&k| hi[k] - lo[k] < FLAT).collect();
    if flat.is_empty() || flat.len() == 3 {
        return None;
    }
    let k = mirror_axis(&flat, &lo);
    Some(flat_fix(r, k, lo[k], |v| -v))
}

fn load(path: &Path) -> Option<Arc<Info>> {
    let time = crate::disk::stamp(path)?.modified;
    let mut cache = CACHE.lock().unwrap();
    match cache.files.get(path) {
        Some((t, info)) if *t == time => return Some(info.clone()),
        // A file changed: bounds that used it are out of date.
        Some(_) => cache.bounds.clear(),
        None => {}
    }
    drop(cache);
    let doc = Document::from_bytes(&crate::files::read(path).ok()?);
    let info = Arc::new(Info::read(&doc));
    CACHE.lock().unwrap().files.insert(path.to_path_buf(), (time, info.clone()));
    Some(info)
}

fn dec(v: f64) -> Dec {
    Dec::from_f64(v, 5).unwrap_or(Dec::ZERO).denoise()
}

/// The reference with matrix column `k` (the subfile's own axis, where it
/// is flat at `c`) changed by `f`, and moved so the subfile stays in place.
fn flat_fix(r: &SubfileRef, k: usize, c: f64, f: impl Fn(f64) -> f64) -> SubfileRef {
    let mut out = r.clone();
    let exact = |v: f64| if (v - v.round()).abs() < 1e-12 { Dec::from_int(v.round() as i64) } else { dec(v) };
    let mut pos = r.pos.f();
    for (row, at) in pos.iter_mut().enumerate() {
        let old = r.mat[3 * row + k].to_f64();
        let new = f(old);
        out.mat[3 * row + k] = exact(new);
        *at += (old - new) * c;
    }
    if c != 0.0 {
        out.pos = Vertex::new(exact(pos[0]), exact(pos[1]), exact(pos[2]));
    }
    out
}

/// The line that replaces a reference to a `~Moved to` file: the moved
/// file's own reference, placed where the old one was.
pub(crate) fn moved_ref(colour_raw: &str, r: &SubfileRef, moved_colour: &str, to: &SubfileRef) -> String {
    let colour = if moved_colour == "16" { colour_raw } else { moved_colour };
    let identity = to.pos.f() == [0.0; 3] && to.mat_f() == [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
    let new = if identity {
        SubfileRef { file: to.file.clone(), ..r.clone() }
    } else {
        let (a, b) = (affine(r), affine(to));
        let p = transform(&a, [b[0], b[1], b[2]]);
        let mut mat = [Dec::ZERO; 9];
        for row in 0..3 {
            for col in 0..3 {
                mat[3 * row + col] = dec((0..3).map(|k| a[3 + 3 * row + k] * b[3 + 3 * k + col]).sum());
            }
        }
        SubfileRef { pos: Vertex::new(dec(p[0]), dec(p[1]), dec(p[2])), mat, file: to.file.clone() }
    };
    format_kind(colour, &Kind::Ref(new))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moved_references_keep_their_place() {
        let doc = Document::parse(
            "1 4 10 0 0 0 0 1 0 1 0 -1 0 0 old.dat\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 new.dat\n1 16 0 -8 0 1 0 0 0 1 0 0 0 1 new.dat\n",
        );
        let r = |i: usize| match &doc.lines[i].kind {
            Kind::Ref(r) => r.clone(),
            _ => unreachable!(),
        };
        assert_eq!(moved_ref("4", &r(0), "16", &r(1)), "1 4 10 0 0 0 0 1 0 1 0 -1 0 0 new.dat");
        // A moved file with an offset: the offset turns with the old reference.
        assert_eq!(moved_ref("4", &r(0), "16", &r(2)), "1 4 10 -8 0 0 0 1 0 1 0 -1 0 0 new.dat");
    }
}
