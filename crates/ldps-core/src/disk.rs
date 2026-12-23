//! Noticing files changed on disk by another program.
//!
//! A [`FileStamp`] is a file's modification time and length: cheap to read,
//! and enough to tell that a file may have changed since it was last read.
//! Whether it really changed is decided by comparing its text.

use std::path::Path;
use std::time::SystemTime;

/// What a file looked like on disk when last seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileStamp {
    pub modified: Option<SystemTime>,
    pub len: u64,
}

/// The file's stamp now, or `None` if it is not there (deleted or renamed).
/// A file inside a zip has the zip's.
pub fn stamp(path: &Path) -> Option<FileStamp> {
    if let Some((zip, name)) = crate::files::split(path).filter(|(_, n)| !n.is_empty()) {
        return if crate::files::is_file(path) && !name.is_empty() { stamp(&zip) } else { None };
    }
    let m = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    Some(FileStamp { modified: m.modified().ok(), len: m.len() })
}

/// What happened to a file since it was last seen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiskChange {
    /// Still as it was.
    Same,
    /// Its stamp changed, but its text did not (saved again, touched).
    Touched(FileStamp),
    /// Its text is now this.
    Changed(FileStamp),
    /// It is gone.
    Deleted,
}

/// Compare a file on disk with what was last seen of it: its stamp then and
/// the text it had. `read` gives the file's text now (as the editor holds it).
pub fn compare(path: &Path, seen: FileStamp, text: &str, read: impl FnOnce(&Path) -> Option<String>) -> (DiskChange, Option<String>) {
    let Some(now) = stamp(path) else { return (DiskChange::Deleted, None) };
    if now == seen {
        return (DiskChange::Same, None);
    }
    match read(path) {
        // Between writes of another program: try again next time.
        None => (DiskChange::Same, None),
        Some(t) if t == text => (DiskChange::Touched(now), None),
        Some(t) => (DiskChange::Changed(now), Some(t)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("ldps-disk-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("a.dat")
    }

    fn read(p: &Path) -> Option<String> {
        std::fs::read_to_string(p).ok()
    }

    #[test]
    fn a_missing_file_has_no_stamp() {
        let p = tmp("missing");
        let _ = std::fs::remove_file(&p);
        assert_eq!(stamp(&p), None);
        assert_eq!(stamp(p.parent().unwrap()), None, "a folder is not a file");
    }

    #[test]
    fn compare_tells_same_touched_changed_and_deleted() {
        let p = tmp("compare");
        std::fs::write(&p, "0 A\n").unwrap();
        let s = stamp(&p).unwrap();
        assert_eq!(compare(&p, s, "0 A\n", read).0, DiskChange::Same);
        // A stamp that no longer matches, with the same text: only touched.
        let old = FileStamp { modified: None, len: 0 };
        assert!(matches!(compare(&p, old, "0 A\n", read).0, DiskChange::Touched(_)));
        std::fs::write(&p, "0 B, longer\n").unwrap();
        let (c, t) = compare(&p, s, "0 A\n", read);
        assert!(matches!(c, DiskChange::Changed(_)));
        assert_eq!(t.as_deref(), Some("0 B, longer\n"));
        std::fs::remove_file(&p).unwrap();
        assert_eq!(compare(&p, s, "0 A\n", read).0, DiskChange::Deleted);
    }
}
