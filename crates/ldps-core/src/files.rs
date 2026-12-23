//! Files in folders and inside zips, read the same way.
//!
//! A file in a zip has a path as if the zip were a folder
//! (`.../complete.zip/ldraw/parts/3001.dat`), so `parent`, `file_name` and
//! `strip_prefix` work on it like on any other path; the functions here read
//! both kinds. Names in a zip are found whatever their case, as LDraw names are.

use crate::disk::{FileStamp, stamp};
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use zip::ZipArchive;

/// One open file read by several threads, each from its own place.
#[derive(Clone)]
struct Shared {
    file: Arc<Mutex<File>>,
    at: u64,
    len: u64,
}

impl Read for Shared {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut f = self.file.lock().unwrap_or_else(|e| e.into_inner());
        f.seek(SeekFrom::Start(self.at))?;
        let n = f.read(buf)?;
        self.at += n as u64;
        Ok(n)
    }
}

impl Seek for Shared {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let at = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(n) => self.len.checked_add_signed(n),
            SeekFrom::Current(n) => self.at.checked_add_signed(n),
        };
        self.at = at.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}

/// An open zip and its files by lower-case name.
struct Zip {
    archive: ZipArchive<Shared>,
    names: HashMap<String, (usize, String)>,
}

impl Zip {
    fn open(path: &Path) -> io::Result<Zip> {
        let file = File::open(path)?;
        let len = file.metadata()?.len();
        let archive = ZipArchive::new(Shared { file: Arc::new(Mutex::new(file)), at: 0, len }).map_err(io::Error::other)?;
        let names = (0..archive.len())
            .filter_map(|i| {
                let n = archive.name_for_index(i)?.ok()?.replace('\\', "/");
                // No name may lead out of the zip.
                (!n.ends_with('/') && !n.starts_with('/') && !n.split('/').any(|p| p == "..")).then(|| (n.to_ascii_lowercase(), (i, n)))
            })
            .collect();
        Ok(Zip { archive, names })
    }

    /// The start of a file (`limit` bytes at most).
    fn read(&self, name: &str, limit: u64) -> io::Result<Vec<u8>> {
        let (i, _) = self.names.get(name).ok_or(io::ErrorKind::NotFound)?;
        let mut archive = self.archive.clone();
        let mut out = Vec::new();
        archive.by_index(*i).map_err(io::Error::other)?.take(limit).read_to_end(&mut out)?;
        Ok(out)
    }
}

/// The zips read so far by path, each as it was on disk then.
type Opened = HashMap<PathBuf, (FileStamp, Arc<Zip>)>;

/// One replaced on disk since is opened again.
static OPEN: Mutex<Option<Opened>> = Mutex::new(None);

fn open_zip(path: &Path) -> io::Result<Arc<Zip>> {
    let now = stamp(path).ok_or(io::ErrorKind::NotFound)?;
    let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    let open = open.get_or_insert_default();
    if let Some((then, z)) = open.get(path)
        && *then == now
    {
        return Ok(z.clone());
    }
    open.remove(path);
    let z = Arc::new(Zip::open(path)?);
    open.insert(path.to_path_buf(), (now, z.clone()));
    Ok(z)
}

/// Let go of a zip, so it can be replaced or deleted.
pub fn close(zip: &Path) {
    if let Some(open) = OPEN.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        open.remove(zip);
    }
}

/// Is this file a zip, whatever its name?
pub fn is_zip(path: &Path) -> bool {
    let mut start = [0; 4];
    File::open(path).and_then(|mut f| f.read_exact(&mut start)).is_ok() && start == *b"PK\x03\x04"
}

/// Unpack a whole zip into the folder `dir`. A file that would land outside it is an error.
pub fn unzip(zip: &Path, dir: &Path) -> io::Result<()> {
    ZipArchive::new(File::open(zip)?).and_then(|mut z| z.extract(dir)).map_err(io::Error::other)
}

/// The zip a path leads into, and the lower-case name in it (empty for the
/// zip itself). None for a path outside any zip.
pub fn split(path: &Path) -> Option<(PathBuf, String)> {
    let zip = path.ancestors().find(|a| a.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) && a.is_file())?;
    let rest = path.strip_prefix(zip).ok()?;
    let name: Vec<String> = rest.components().map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase()).collect();
    Some((zip.to_path_buf(), name.join("/")))
}

/// A file's bytes, from a folder or from inside a zip.
pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    match split(path) {
        Some((zip, name)) if !name.is_empty() => open_zip(&zip)?.read(&name, u64::MAX),
        _ => std::fs::read(path),
    }
}

pub fn read_to_string(path: &Path) -> io::Result<String> {
    String::from_utf8(read(path)?).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// The first bytes of a file, `limit` at most.
pub fn read_start(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    match split(path) {
        Some((zip, name)) if !name.is_empty() => open_zip(&zip)?.read(&name, limit),
        _ => {
            let mut out = Vec::new();
            File::open(path)?.take(limit).read_to_end(&mut out)?;
            Ok(out)
        }
    }
}

pub fn is_file(path: &Path) -> bool {
    match split(path) {
        Some((zip, name)) if !name.is_empty() => open_zip(&zip).is_ok_and(|z| z.names.contains_key(&name)),
        _ => path.is_file(),
    }
}

/// Whether there is a folder here; in a zip, one with files in it.
pub fn is_dir(path: &Path) -> bool {
    match split(path) {
        Some((zip, name)) => open_zip(&zip).is_ok_and(|z| {
            let inside = if name.is_empty() { name } else { name + "/" };
            z.names.keys().any(|n| n.starts_with(&inside))
        }),
        None => path.is_dir(),
    }
}

/// Every file under a folder, at any depth, in no order.
pub fn walk(dir: &Path) -> Vec<PathBuf> {
    fn folder(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for e in entries.flatten() {
            match e.file_type() {
                Ok(t) if t.is_dir() => folder(&e.path(), out),
                Ok(t) if t.is_file() => out.push(e.path()),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    match split(dir) {
        None => folder(dir, &mut out),
        Some((zip, name)) => {
            let Ok(z) = open_zip(&zip) else { return out };
            let inside = if name.is_empty() { name } else { name + "/" };
            // The folder as it was asked for, so its files have it as prefix.
            let files = z.names.iter().filter(|(low, _)| low.starts_with(&inside));
            out.extend(files.map(|(_, (_, n))| n[inside.len()..].split('/').fold(dir.to_path_buf(), |p, part| p.join(part))));
        }
    }
    out
}

/// The folder in a zip that holds an LDraw library (it has `parts` or `p`),
/// as a path: `ldraw` in LDraw.org's complete.zip, the top in ldrawunf.zip.
/// The one nearest the top; a folder called `unofficial` only without another.
pub(crate) fn library_in_zip(zip: &Path) -> io::Result<Option<PathBuf>> {
    let z = open_zip(zip)?;
    let mut found: Vec<&str> = Vec::new();
    for (low, (_, name)) in &z.names {
        let mut at = 0;
        for part in low.split('/').take(low.matches('/').count()) {
            if part == "parts" || part == "p" {
                found.push(name[..at].trim_end_matches('/'));
                break;
            }
            at += part.len() + 1;
        }
    }
    let rank = |n: &&str| (n.to_ascii_lowercase().ends_with("unofficial"), n.split('/').filter(|p| !p.is_empty()).count(), n.to_string());
    Ok(found.into_iter().min_by_key(rank).map(|n| n.split('/').filter(|p| !p.is_empty()).fold(zip.to_path_buf(), |p, part| p.join(part))))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;

    /// Writes a zip holding these files.
    pub(crate) fn make_zip(path: &Path, files: &[(&str, &str)]) {
        let mut z = zip::ZipWriter::new(File::create(path).unwrap());
        for (name, text) in files {
            z.start_file(*name, zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated)).unwrap();
            z.write_all(text.as_bytes()).unwrap();
        }
        z.finish().unwrap();
    }

    pub(crate) fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ldps-files-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_zip_unpacks_and_stays_in_its_folder() {
        let d = temp("unzip");
        let (good, bad) = (d.join("package"), d.join("bad"));
        make_zip(&good, &[("app/README.md", "Read me"), ("app/s/a.txt", "a")]);
        make_zip(&bad, &[("../out.txt", "out")]);
        assert!(is_zip(&good) && !is_zip(&d.join("none")));
        unzip(&good, &d.join("new")).unwrap();
        assert_eq!(std::fs::read_to_string(d.join("new/app/README.md")).unwrap(), "Read me");
        assert_eq!(std::fs::read_to_string(d.join("new/app/s/a.txt")).unwrap(), "a");
        assert!(!is_zip(&d.join("new/app/README.md")));
        let _ = unzip(&bad, &d.join("in"));
        assert!(!d.join("out.txt").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_zip_reads_like_a_folder() {
        let zip = temp("zip").join("Complete.ZIP");
        make_zip(&zip, &[("ldraw/parts/3001.DAT", "0 Brick\n"), ("ldraw/parts/s/a.dat", "0 Sub\n"), ("ldraw/p/box.dat", "0 Box\n"), ("../out.dat", "0 Out\n")]);
        let brick = zip.join("ldraw").join("parts").join("3001.dat");
        assert_eq!(read_to_string(&brick).unwrap(), "0 Brick\n", "any case");
        assert_eq!(read_start(&brick, 3).unwrap(), b"0 B");
        assert!(is_file(&brick) && !is_file(&zip.join("ldraw").join("no.dat")) && is_file(&zip));
        assert!(is_dir(&zip.join("ldraw").join("parts")) && !is_dir(&zip.join("ldraw").join("par")));
        assert!(stamp(&brick).is_some() && stamp(&zip.join("no.dat")).is_none());
        let mut names: Vec<_> = walk(&zip.join("ldraw").join("parts")).iter().map(|p| p.strip_prefix(&zip).unwrap().to_path_buf()).collect();
        names.sort();
        assert_eq!(names, ["ldraw/parts/3001.DAT", "ldraw/parts/s/a.dat"].map(|n| n.split('/').collect::<PathBuf>()));
        assert_eq!(walk(&zip).len(), 3, "nothing from outside the zip");
        // Replaced by a newer one: read again.
        make_zip(&zip, &[("ldraw/parts/3001.dat", "0 Brick, a newer one\n")]);
        assert_eq!(read_to_string(&brick).unwrap(), "0 Brick, a newer one\n");
    }

    #[test]
    fn many_threads_read_one_zip() {
        let zip = temp("threads").join("a.zip");
        let files: Vec<(String, String)> = (0..40).map(|i| (format!("p/{i}.dat"), format!("0 {i}\n").repeat(3000))).collect();
        make_zip(&zip, &files.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect::<Vec<_>>());
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| {
                    for (name, text) in &files {
                        assert_eq!(&read_to_string(&zip.join(name)).unwrap(), text);
                    }
                });
            }
        });
    }
}
