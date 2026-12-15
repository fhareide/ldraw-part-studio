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
