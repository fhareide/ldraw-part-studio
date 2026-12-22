//! The LDraw parts library on disk: file lookup and colours.

use crate::colours::Colours;
use crate::model::normalize_name;
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

/// Folders searched for references, in priority order, relative to the root.
const SEARCH_DIRS: &[&str] = &["parts", "p", "unofficial/parts", "unofficial/p", "models"];

#[derive(Debug, Default)]
pub struct Library {
    pub root: PathBuf,
    /// Reference key (`s/3001s01.dat`, `48/1-4cyli.dat`) to path.
    index: HashMap<String, PathBuf>,
    pub colours: Colours,
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        match e.file_type() {
            Ok(t) if t.is_dir() => walk(&p, out),
            Ok(t) if t.is_file() => out.push(p),
            _ => {}
        }
    }
}

/// All LDraw files (`.dat`, `.ldr`, `.mpd`) under `dir`, sorted.
pub fn ldraw_files(dir: &Path) -> Vec<PathBuf> {
    let mut all = Vec::new();
    walk(dir, &mut all);
    all.retain(|p| is_ldraw_file(p));
    all.sort();
    all
}

pub fn is_ldraw_file(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "dat" | "ldr" | "mpd"))
}

impl Library {
    pub fn open(root: &Path) -> io::Result<Library> {
        if !root.join("parts").is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("{} has no parts folder; is it an LDraw library?", root.display()),
            ));
        }
        let mut index = HashMap::new();
        for sub in SEARCH_DIRS {
            let dir = root.join(sub);
            for path in ldraw_files(&dir) {
                let Ok(rel) = path.strip_prefix(&dir) else { continue };
                let key = normalize_name(&rel.to_string_lossy());
                index.entry(key).or_insert(path);
            }
        }
        let colours = std::fs::read_to_string(root.join("LDConfig.ldr")).map(|t| Colours::parse_ldconfig(&t)).unwrap_or_default();
        Ok(Library { root: root.to_path_buf(), index, colours })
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

fn library_paths(library: Option<&Library>, key: &str) -> Vec<PathBuf> {
    library.map_or(vec![], |l| SEARCH_DIRS.iter().map(|d| l.root.join(d).join(native(key))).collect())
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

/// Find a library: `$LDRAWDIR`, then common install locations.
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
    candidates.into_iter().find(|p| p.join("parts").is_dir())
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
}
