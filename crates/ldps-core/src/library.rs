//! The LDraw parts libraries on disk: file lookup and colours.
//!
//! The main library is LDraw's official one: a folder with `parts` and `p`,
//! or the `complete.zip` LDraw.org ships. After it come any number of others
//! (the Parts Tracker's unofficial parts, someone's own), each a folder or a
//! zip too. The main library is searched first, so no other file hides an
//! official one; then the others in their order, the `unofficial` folder
//! inside the main library and `ldrawunf.zip` next to it.

use crate::colours::Colours;
use crate::files;
use crate::model::normalize_name;
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

/// What LDraw.org calls its zips: the official library and the unofficial parts.
const COMPLETE_ZIP: &str = "complete.zip";
const UNOFFICIAL_ZIP: &str = "ldrawunf.zip";

/// One library: its top folder (in a zip, the one inside it that has `parts`
/// and `p`), and how many files it added.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub root: PathBuf,
    pub official: bool,
    pub files: usize,
}

#[derive(Debug, Default)]
pub struct Library {
    /// The main library's top folder.
    pub root: PathBuf,
    /// The main library, then the others in search order.
    pub sources: Vec<Source>,
    /// Reference key (`s/3001s01.dat`, `48/1-4cyli.dat`) to path.
    index: HashMap<String, PathBuf>,
    pub colours: Colours,
}

/// The top folder of the library at `path`: a folder or a zip, or a folder
/// that holds the library's zip or its `ldraw` folder. `main` is LDraw's
/// official library, which must have `parts`; another may have only `p`.
pub fn library_root(path: &Path, main: bool) -> io::Result<PathBuf> {
    let has = |d: &Path| files::is_dir(&d.join("parts")) || (!main && files::is_dir(&d.join("p")));
    let no = |why: &str| Err(io::Error::new(io::ErrorKind::NotFound, format!("{} {why}", path.display())));
    if has(path) {
        return Ok(path.to_path_buf());
    }
    if path.is_file() {
        return match files::library_in_zip(path) {
            Ok(Some(root)) if has(&root) => Ok(root),
            Ok(_) => no("has no LDraw parts in it"),
            Err(_) => no("is not a zip that can be read"),
        };
    }
    if !path.is_dir() {
        return no("is not there");
    }
    let zips: &[&str] = if main { &[COMPLETE_ZIP] } else { &[UNOFFICIAL_ZIP, COMPLETE_ZIP] };
    if let Some(root) = zips.iter().map(|z| path.join(z)).filter(|z| z.is_file()).find_map(|z| library_root(&z, main).ok()) {
        return Ok(root);
    }
    let inner = path.join("ldraw");
    if has(&inner) {
        return Ok(inner);
    }
    no(if main { "has no parts folder and no complete.zip" } else { "has no parts or p folder and no LDraw zip" })
}

/// The file or folder a user knows a library by: its zip, or its folder.
pub fn library_file(root: &Path) -> PathBuf {
    files::split(root).map_or_else(|| root.to_path_buf(), |(zip, _)| zip)
}

/// All LDraw files (`.dat`, `.ldr`, `.mpd`) under `dir`, sorted; `dir` may be
/// inside a zip.
pub fn ldraw_files(dir: &Path) -> Vec<PathBuf> {
    let mut all = files::walk(dir);
    all.retain(|p| is_ldraw_file(p));
    all.sort();
    all
}

pub fn is_ldraw_file(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "dat" | "ldr" | "mpd"))
}

impl Library {
    pub fn open(path: &Path) -> io::Result<Library> {
        Library::open_with(path, &[])
    }

    /// The library at `path` with others after it. Ones that can't be read are
    /// left out ([`library_root`] tells why).
    pub fn open_with(path: &Path, others: &[PathBuf]) -> io::Result<Library> {
        let root = library_root(path, true)?;
        let mut lib = Library { root: root.clone(), ..Default::default() };
        lib.add(root.clone(), true);
        for o in others {
            if let Ok(r) = library_root(o, false) {
                lib.add(r, false);
            }
        }
        // LDraw's own places for the unofficial parts.
        lib.add(root.join("unofficial"), false);
        let file = library_file(&root);
        let folder = if file == root { Some(root.as_path()) } else { file.parent() };
        if let Some(Ok(r)) = folder.map(|f| f.join(UNOFFICIAL_ZIP)).filter(|z| z.is_file()).map(|z| library_root(&z, false)) {
            lib.add(r, false);
        }
        lib.index_dir(&root.join("models"));
        lib.colours = files::read(&root.join("LDConfig.ldr")).map(|t| Colours::parse_ldconfig(&String::from_utf8_lossy(&t))).unwrap_or_default();
        Ok(lib)
    }

    /// Add the parts and primitives under `root`, unless it is there already.
    fn add(&mut self, root: PathBuf, official: bool) {
        if self.sources.iter().any(|s| s.root == root) {
            return;
        }
        let files = self.index_dir(&root.join("parts")) + self.index_dir(&root.join("p"));
        if files > 0 || official {
            self.sources.push(Source { root, official, files });
        }
    }

    /// Index the files under `dir` no earlier folder has; returns how many.
    fn index_dir(&mut self, dir: &Path) -> usize {
        let before = self.index.len();
        for path in ldraw_files(dir) {
            let Ok(rel) = path.strip_prefix(dir) else { continue };
            let key = normalize_name(&rel.to_string_lossy());
            self.index.entry(key).or_insert(path);
        }
        self.index.len() - before
    }

    /// The library a file of this one is in.
    pub fn source_of(&self, path: &Path) -> Option<&Source> {
        self.sources.iter().filter(|s| path.starts_with(&s.root)).max_by_key(|s| s.root.as_os_str().len())
    }

    /// Whether a reference leads to a file of the main library.
    pub fn is_official(&self, name: &str) -> bool {
        self.resolve(name).and_then(|p| self.source_of(p)).is_some_and(|s| s.official)
    }

    pub fn resolve(&self, name: &str) -> Option<&Path> {
        self.index.get(&normalize_name(name)).map(PathBuf::as_path)
    }

    pub fn len(&self) -> usize {
        self.index.len()
    }

    /// Every file the library can resolve, as its reference name
    /// (`3001.dat`, `s/3001s01.dat`, `48/1-4cyli.dat`) and path.
    pub fn entries(&self) -> impl Iterator<Item = (&str, &Path)> {
        self.index.iter().map(|(k, p)| (k.as_str(), p.as_path()))
    }

    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    /// The official parts and primitives (`parts/` and `p/`), sorted.
    pub fn official_files(&self) -> Vec<PathBuf> {
        let mut v = ldraw_files(&self.root.join("parts"));
        v.extend(ldraw_files(&self.root.join("p")));
        v
    }
}

/// Where a reference leads: the file, and whether it is the user's own (not
/// one of the library's).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Located {
    pub path: PathBuf,
    pub own: bool,
}

/// The file `name` refers to in a file whose references are relative to
/// `base_dir`. In order: next to the file, in the library, and in the parts
/// folders the file itself is in (a user's own library: `User/parts` finds
/// files in `User/p`). A file of the user's own library so never replaces
/// one of the main library, except next to the part.
pub fn locate(library: Option<&Library>, base_dir: Option<&Path>, name: &str) -> Option<Located> {
    let key = normalize_name(name);
    if let Some(path) = next_to(base_dir, &key) {
        return Some(Located { path, own: true });
    }
    if let Some(p) = library.and_then(|l| l.resolve(&key)) {
        return Some(Located { path: p.to_path_buf(), own: false });
    }
    // Not in the library when it was read; it may have been added since.
    let find = |paths: Vec<PathBuf>, own| paths.into_iter().find(|p| p.is_file()).map(|path| Located { path, own });
    find(library_paths(library, &key), false).or_else(|| find(own_paths(base_dir, &key), true))
}

/// The file `key` (a normalised name) next to a file in `base_dir`.
pub(crate) fn next_to(base_dir: Option<&Path>, key: &str) -> Option<PathBuf> {
    base_dir.map(|d| d.join(native(key))).filter(|p| p.is_file())
}

/// Every place [`locate`] looks for a file on disk, for one not found yet.
pub(crate) fn places(library: Option<&Library>, base_dir: Option<&Path>, key: &str) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = base_dir.map(|d| d.join(native(key))).into_iter().collect();
    v.extend(library_paths(library, key));
    v.extend(own_paths(base_dir, key));
    v
}

/// Where a file added to a library's folders since it was read would be. A
/// zip only changes as a whole.
fn library_paths(library: Option<&Library>, key: &str) -> Vec<PathBuf> {
    let Some(l) = library else { return vec![] };
    let folders = l.sources.iter().filter(|s| files::split(&s.root).is_none());
    folders.flat_map(|s| ["parts", "p"].map(|d| s.root.join(d).join(native(key)))).collect()
}

fn own_paths(base_dir: Option<&Path>, key: &str) -> Vec<PathBuf> {
    let Some(root) = base_dir.and_then(own_root) else { return vec![] };
    ["parts", "p"].iter().map(|d| root.join(d).join(native(key))).collect()
}

/// The top of the library a folder is in: above its `parts` or `p` (the
/// folder itself, or the one above for `parts/s`, `p/48` and `p/8`), or
/// else the folder itself.
fn own_root(dir: &Path) -> Option<PathBuf> {
    let dir = if dir.is_absolute() { dir.to_path_buf() } else { std::env::current_dir().ok()?.join(dir) };
    let is_top = |d: &&Path| d.file_name().is_some_and(|n| n.eq_ignore_ascii_case("parts") || n.eq_ignore_ascii_case("p"));
    let root = dir.ancestors().take(2).find(is_top).and_then(Path::parent).map(Path::to_path_buf);
    Some(root.unwrap_or(dir))
}

/// A normalised name with this system's folder separator.
fn native(key: &str) -> String {
    key.replace('/', std::path::MAIN_SEPARATOR_STR)
}

/// Find a library, a folder or a zip: `$LDRAWDIR`, then common install
/// locations. Returns its top folder.
pub fn find_library() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(d) = std::env::var_os("LDRAWDIR") {
        candidates.push(d.into());
    }
    if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        let home = PathBuf::from(home);
        candidates.push(home.join("Documents").join("LDraw"));
        candidates.push(home.join("ldraw"));
        candidates.push(home.join("LDraw"));
    }
    if cfg!(windows) {
        candidates.push("C:/LDraw".into());
        candidates.push("C:/Program Files/LDraw".into());
        candidates.push("C:/Program Files (x86)/LDraw".into());
    } else if cfg!(target_os = "macos") {
        if let Some(home) = std::env::var_os("HOME") {
            candidates.push(PathBuf::from(home).join("Library/LDraw"));
        }
        candidates.push("/Library/LDraw".into());
        candidates.push("/Applications/LDraw".into());
        candidates.push("/Applications/Bricksmith/LDraw".into());
    } else {
        if let Some(home) = std::env::var_os("HOME") {
            candidates.push(PathBuf::from(home).join(".local/share/ldraw"));
        }
        candidates.push("/usr/share/ldraw".into());
        candidates.push("/usr/local/share/ldraw".into());
        candidates.push("/opt/ldraw".into());
    }
    candidates.into_iter().find_map(|p| library_root(&p, true).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_top_of_a_users_library() {
        let root = std::env::temp_dir().join("User");
        for d in ["parts", "Parts", "parts/s", "p", "P", "p/48", "p/8", ""] {
            assert_eq!(own_root(&root.join(d)).unwrap(), root.join(""), "{d}");
        }
        // Deeper down, or in another folder, only the folder itself counts.
        assert_eq!(own_root(&root.join("parts/a/b")).unwrap(), root.join("parts/a/b"));
    }

    #[test]
    fn next_to_the_part_then_the_library_then_the_parts_own_library() {
        let root = std::env::temp_dir().join(format!("ldps-locate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["lib/parts", "lib/p", "User/parts/s", "User/p/48"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        let lib = Library::open(&root.join("lib")).unwrap();
        let base = root.join("User/parts");
        let add = |p: &str| std::fs::write(root.join(p), "0 x\n").unwrap();
        let at = |name: &str| locate(Some(&lib), Some(&base), name).map(|l| (l.path, l.own));
        assert_eq!(at("48\\A.dat"), None);
        // Added from the last place looked in to the first, so each new one
        // wins. The library was read before any of them were there.
        add("User/p/48/a.dat");
        assert_eq!(at("48\\A.dat"), Some((root.join("User/p/48/a.dat"), true)));
        std::fs::create_dir_all(root.join("lib/p/48")).unwrap();
        add("lib/p/48/a.dat");
        assert_eq!(at("48\\A.dat"), Some((root.join("lib/p/48/a.dat"), false)));
        std::fs::create_dir_all(root.join("User/parts/48")).unwrap();
        add("User/parts/48/a.dat");
        assert_eq!(at("48\\A.dat"), Some((root.join("User/parts/48/a.dat"), true)));
    }

    #[test]
    fn zips_and_folders_in_search_order() {
        use crate::files::tests::{make_zip, temp};
        let dir = temp("library");
        let own = dir.join("own");
        std::fs::create_dir_all(own.join("parts/s")).unwrap();
        std::fs::write(own.join("parts/mine.dat"), "0 Own\n").unwrap();
        std::fs::write(own.join("parts/3001.dat"), "0 Own\n").unwrap();
        std::fs::write(own.join("parts/u1.dat"), "0 Own\n").unwrap();
        // A folder with only the zip in it, as downloaded.
        let folder = dir.join("LDraw");
        std::fs::create_dir_all(&folder).unwrap();
        assert!(library_root(&folder, true).unwrap_err().to_string().contains("no complete.zip"));
        make_zip(&folder.join("complete.zip"), &[
            ("ldraw/LDConfig.ldr", "0 !COLOUR Red CODE 4 VALUE #C91A09 EDGE #333333\n"),
            ("ldraw/parts/3001.dat", "0 Official\n"),
            ("ldraw/p/48/a.dat", "0 Official\n"),
            ("ldraw/models/car.ldr", "0 Car\n"),
        ]);
        // Next to it, found by itself: files at the top of the zip.
        make_zip(&folder.join("ldrawunf.zip"), &[("parts/u1.dat", "0 Tracker\n"), ("parts/s/u1s01.dat", "0 Tracker\n"), ("p/a.dat", "0 Tracker\n")]);
        let lib = Library::open_with(&folder, &[own.clone(), dir.join("not there")]).unwrap();
        assert_eq!(lib.root, folder.join("complete.zip").join("ldraw"));
        assert_eq!(Library::open(&folder.join("complete.zip")).unwrap().root, lib.root, "the zip itself");
        let text = |n: &str| lib.resolve(n).map(|p| files::read_to_string(p).unwrap()).unwrap_or_default();
        assert_eq!(text("3001.DAT"), "0 Official\n", "nothing hides an official file");
        assert_eq!(text("48\\a.dat"), "0 Official\n");
        assert_eq!(text("mine.dat"), "0 Own\n");
        assert_eq!(text("u1.dat"), "0 Own\n", "the user's before the one found by itself");
        assert_eq!(text("s\\u1s01.dat"), "0 Tracker\n");
        assert_eq!(text("car.ldr"), "0 Car\n");
        assert_eq!(lib.colours.name(4), Some("Red"));
        assert_eq!(lib.sources.iter().map(|s| (s.official, s.files)).collect::<Vec<_>>(), [(true, 2), (false, 2), (false, 2)]);
        assert!(lib.is_official("3001.dat") && !lib.is_official("u1.dat") && !lib.is_official("none.dat"));
        assert_eq!(locate(Some(&lib), None, "u1s01.dat"), None);
        let at = locate(Some(&lib), Some(&dir), "s/u1s01.dat").unwrap();
        assert!(!at.own);
        // The unzipped library one folder down, and zips that are none.
        std::fs::create_dir_all(dir.join("un/ldraw/parts")).unwrap();
        assert_eq!(library_root(&dir.join("un"), true).unwrap(), dir.join("un/ldraw"));
        make_zip(&dir.join("other.zip"), &[("a/b.txt", "x")]);
        std::fs::write(dir.join("bad.zip"), "no zip").unwrap();
        for bad in ["other.zip", "bad.zip"] {
            assert!(library_root(&dir.join(bad), true).is_err(), "{bad}");
        }
    }
}
