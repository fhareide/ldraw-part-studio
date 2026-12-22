//! Finding tex2ldraw, downloading it when it is missing, and asking a
//! running tex2ldraw to show the prints of a part
//! (`docs/tex2ldraw-bridge-decisions.md`).
//!
//! Installed copies are looked for where each system's installs go
//! (`/Applications/tex2ldraw.app`, the Downloads folder and others). When
//! there is none, Part Studio offers to download the latest release from
//! GitHub into its own settings folder: the file is checked against the size
//! and SHA-256 GitHub gives for it, then unpacked (macOS: the app out of the
//! disk image; Linux: the program out of the archive). The downloaded copy is
//! checked for a newer release at most once a day, and only updated on a
//! click. Downloads go through the system's own `curl`.

use crate::settings::config_dir;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

/// Where tex2ldraw's releases are published.
const REPO: &str = "fhareide/tex2ldraw-releases";
pub(super) const PAGE: &str = "https://github.com/fhareide/tex2ldraw-releases/releases/latest";
/// How often the downloaded copy is checked for a newer release.
const CHECK_EVERY: Duration = Duration::from_secs(24 * 3600);

/// The folder a downloaded tex2ldraw goes in.
pub(super) fn download_dir() -> PathBuf {
    config_dir().join("tex2ldraw")
}

/// The program of the downloaded copy, if there is one.
pub(super) fn downloaded() -> Option<PathBuf> {
    let d = download_dir();
    let p = if cfg!(windows) {
        d.join("tex2ldraw.exe")
    } else if cfg!(target_os = "macos") {
        d.join("tex2ldraw.app/Contents/MacOS/tex2ldraw")
    } else {
        d.join("tex2ldraw")
    };
    p.is_file().then_some(p)
}

/// The release the downloaded copy is.
pub(super) fn downloaded_version() -> Option<String> {
    std::fs::read_to_string(download_dir().join("version.txt")).ok().map(|s| s.trim().to_string())
}

/// "0.32.0" as numbers, for comparing: the numbers and dots at the start, so
/// "0.31.1-windows (1).exe" is 0.31.1.
fn parse_version(v: &str) -> Vec<u64> {
    let v = v.trim().trim_start_matches(['v', 'V']);
    let end = v.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(v.len());
    v[..end].split('.').filter(|x| !x.is_empty()).map(|x| x.parse().unwrap_or(0)).collect()
}

pub(super) fn newer(latest: &str, have: &str) -> bool {
    let (mut a, mut b) = (parse_version(latest), parse_version(have));
    let n = a.len().max(b.len());
    a.resize(n, 0);
    b.resize(n, 0);
    a > b
}

/// An installed tex2ldraw program (the released one, which answers as
/// `tex2ldraw cli ...`), outside Part Studio's own download.
pub(super) fn installed() -> Option<PathBuf> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
    let mut places: Vec<PathBuf> = vec![];
    if cfg!(target_os = "macos") {
        places.push("/Applications/tex2ldraw.app/Contents/MacOS/tex2ldraw".into());
        if let Some(h) = &home {
            places.push(h.join("Applications/tex2ldraw.app/Contents/MacOS/tex2ldraw"));
            places.push(h.join("Downloads/tex2ldraw.app/Contents/MacOS/tex2ldraw"));
        }
    } else if cfg!(windows) {
        for (var, rel) in [("LOCALAPPDATA", "Programs\\tex2ldraw\\tex2ldraw.exe"), ("ProgramFiles", "tex2ldraw\\tex2ldraw.exe")] {
            if let Some(b) = std::env::var_os(var) {
                places.push(PathBuf::from(b).join(rel));
            }
        }
    } else {
        places.push("/opt/tex2ldraw/tex2ldraw".into());
        if let Some(h) = &home {
            places.push(h.join(".local/bin/tex2ldraw"));
            places.push(h.join("Applications/tex2ldraw"));
        }
    }
    if let Some(p) = places.into_iter().find(|p| p.is_file()) {
        return Some(p);
    }
    // A release saved and left where it was: the newest in Downloads or on the Desktop.
    let home = home?;
    let mut found: Vec<(Vec<u64>, PathBuf)> = vec![];
    for dir in [home.join("Downloads"), home.join("Desktop")] {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_lowercase();
            if !name.starts_with("tex2ldraw") {
                continue;
            }
            let version = parse_version(name.trim_start_matches("tex2ldraw").trim_start_matches('-'));
            let p = e.path();
            let program = if cfg!(windows) {
                (name.ends_with(".exe") && p.is_file()).then_some(p)
            } else if cfg!(target_os = "macos") {
                Some(p.join("Contents/MacOS/tex2ldraw")).filter(|p| p.is_file())
            } else {
                // an unpacked release: tex2ldraw-0.32.0-linux-x86_64/tex2ldraw or tex2ldraw/tex2ldraw
                Some(p.join("tex2ldraw")).filter(|p| p.is_file())
            };
            if let Some(program) = program {
                found.push((version, program));
            }
        }
    }
    found.sort();
    found.pop().map(|(_, p)| p)
}

/// The latest release's file for this system.
#[derive(Clone, Debug)]
pub(super) struct Release {
    pub version: String,
    pub name: String,
    pub size: u64,
    url: String,
    sha256: String,
    /// What the release says about itself (Markdown).
    pub notes: String,
}

/// Why this system gets no download, if it doesn't.
pub(super) fn unsupported() -> Option<&'static str> {
    if cfg!(target_os = "macos") && std::env::consts::ARCH != "aarch64" {
        return Some("tex2ldraw runs on Macs with Apple silicon only.");
    }
    if cfg!(all(not(windows), not(target_os = "macos"))) && std::env::consts::ARCH != "x86_64" {
        return Some("tex2ldraw for Linux is built for x86-64 only.");
    }
    None
}

/// `curl` with the arguments every request gets: follow redirects, fail on
/// an HTTP error, quiet but for errors.
pub(super) fn curl() -> std::process::Command {
    let mut c = std::process::Command::new("curl");
    c.args(["-fsSL", "-A", "ldraw-part-studio", "--connect-timeout", "20"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // no console window
    }
    c
}

/// Ask GitHub for the latest tex2ldraw.
pub(super) fn latest() -> Result<Release, String> {
    latest_of(REPO, "tex2ldraw")
}

/// Ask GitHub for the latest release of `name` in `repo`.
pub(super) fn latest_of(repo: &str, name: &str) -> Result<Release, String> {
    let out = curl()
        .arg(format!("https://api.github.com/repos/{repo}/releases/latest"))
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("Could not run curl to reach GitHub: {e}"))?;
    if !out.status.success() {
        return Err(format!("GitHub did not answer: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    let v: Value = serde_json::from_slice(&out.stdout).map_err(|_| "GitHub's answer was not understood".to_string())?;
    pick_asset(&v, repo, name)
}

/// The file for this system in a release, as GitHub's API gives it.
fn pick_asset(v: &Value, repo: &str, what: &str) -> Result<Release, String> {
    let want = if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    };
    let version = v["tag_name"].as_str().unwrap_or("").trim_start_matches('v').to_string();
    let a = v["assets"]
        .as_array()
        .and_then(|a| a.iter().find(|a| a["name"].as_str().is_some_and(|n| n.to_lowercase().contains(want))))
        .ok_or_else(|| format!("{what} {version} has no download for this system"))?;
    let url = a["browser_download_url"].as_str().unwrap_or("").to_string();
    if !url.starts_with(&format!("https://github.com/{repo}/releases/download/")) {
        return Err(format!("The download is not where {what}'s releases are"));
    }
    let sha256 = a["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).unwrap_or("").to_lowercase();
    if sha256.len() != 64 {
        return Err("GitHub gives no checksum for the download, so it can't be checked".into());
    }
    Ok(Release { version, name: a["name"].as_str().unwrap_or("").to_string(), size: a["size"].as_u64().unwrap_or(0), url, sha256, notes: v["body"].as_str().unwrap_or("").to_string() })
}

/// A download under way.
pub(super) struct Download {
    pub release: Option<Release>,
    /// Bytes downloaded so far.
    pub done: Arc<AtomicU64>,
    /// Set by Cancel.
    pub cancel: Arc<AtomicBool>,
    /// The version installed, or why not.
    pub rx: Receiver<Result<String, String>>,
    /// The release, once GitHub named it.
    pub found: Receiver<Release>,
}

/// Download and unpack the latest tex2ldraw on a thread.
pub(super) fn start_download(ctx: &eframe::egui::Context) -> Download {
    let (tx, rx) = channel();
    let (ftx, found) = channel();
    let done = Arc::new(AtomicU64::new(0));
    let cancel = Arc::new(AtomicBool::new(false));
    let (d, c, ctx) = (done.clone(), cancel.clone(), ctx.clone());
    std::thread::spawn(move || {
        let r = (|| {
            let rel = latest()?;
            let _ = ftx.send(rel.clone());
            ctx.request_repaint();
            install(&rel, &d, &c, &ctx)?;
            Ok(rel.version)
        })();
        let _ = tx.send(r);
        ctx.request_repaint();
    });
    Download { release: None, done, cancel, rx, found }
}

fn install(rel: &Release, done: &AtomicU64, cancel: &AtomicBool, ctx: &eframe::egui::Context) -> Result<(), String> {
    let dir = download_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("Could not make {}: {e}", dir.display()))?;
    let file = dir.join(format!("{}.part", rel.name));
    fetch(rel, &file, done, cancel, ctx)?;
    let r = unpack(&file, &dir);
    let _ = std::fs::remove_file(&file);
    r?;
    std::fs::write(dir.join("version.txt"), &rel.version).map_err(|e| e.to_string())?;
    Ok(())
}

/// Download a release's file to `file` and check it; none is left when that
/// fails or is cancelled.
pub(super) fn fetch(rel: &Release, file: &Path, done: &AtomicU64, cancel: &AtomicBool, ctx: &eframe::egui::Context) -> Result<(), String> {
    let _ = std::fs::remove_file(file);
    let mut child = curl()
        .arg("-o")
        .arg(file)
        .arg(&rel.url)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("Could not run curl: {e}"))?;
    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = std::fs::remove_file(file);
            return Err("Download cancelled".into());
        }
        done.store(std::fs::metadata(file).map_or(0, |m| m.len()), Ordering::Relaxed);
        ctx.request_repaint();
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    let mut err = String::new();
                    if let Some(mut e) = child.stderr.take() {
                        let _ = e.read_to_string(&mut err);
                    }
                    let _ = std::fs::remove_file(file);
                    return Err(format!("The download failed: {}", err.trim()));
                }
                break;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(200)),
            Err(e) => return Err(format!("The download failed: {e}")),
        }
    }
    check_file(file, rel.size, &rel.sha256).inspect_err(|_| {
        let _ = std::fs::remove_file(file);
    })
}

/// The file is whole and is what GitHub says it is.
fn check_file(path: &Path, size: u64, sha256: &str) -> Result<(), String> {
    let len = std::fs::metadata(path).map_or(0, |m| m.len());
    if len != size {
        return Err(format!("The download is {len} bytes, not {size}: try again"));
    }
    let mut f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    let got: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if got != sha256 {
        return Err("The download does not match GitHub's checksum, so it was not used".into());
    }
    Ok(())
}

pub(super) fn run(cmd: &mut std::process::Command) -> Result<(), String> {
    let out = cmd.output().map_err(|e| format!("Could not run {:?}: {e}", cmd.get_program()))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!("{:?} failed: {}", cmd.get_program(), String::from_utf8_lossy(&out.stderr).trim()))
    }
}

/// Copy the app in a disk image to `dest` (a path ending in `.app`).
pub(super) fn copy_app(dmg: &Path, dest: &Path) -> Result<(), String> {
    let mount = std::env::temp_dir().join(format!("ldps-dmg-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&mount);
    run(std::process::Command::new("hdiutil").args(["attach", "-nobrowse", "-readonly", "-noautoopen", "-mountpoint"]).arg(&mount).arg(dmg))?;
    let r = (|| {
        let app = std::fs::read_dir(&mount)
            .map_err(|e| e.to_string())?
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().is_some_and(|x| x == "app"))
            .ok_or("The download holds no app")?;
        let _ = std::fs::remove_dir_all(dest);
        run(std::process::Command::new("ditto").arg(&app).arg(dest))?;
        // this app's own checked download: no "downloaded from the internet" question
        let _ = std::process::Command::new("xattr").args(["-dr", "com.apple.quarantine"]).arg(dest).output();
        Ok::<(), String>(())
    })();
    let _ = std::process::Command::new("hdiutil").args(["detach", "-force"]).arg(&mount).output();
    let _ = std::fs::remove_dir(&mount);
    r
}

/// Put the downloaded file's program in `dir`, in place of any older one.
fn unpack(file: &Path, dir: &Path) -> Result<(), String> {
    if cfg!(windows) {
        // the release file is the program itself; a running one can be renamed, not replaced
        let exe = dir.join("tex2ldraw.exe");
        let old = dir.join("tex2ldraw.old.exe");
        let _ = std::fs::remove_file(&old);
        if exe.exists() {
            std::fs::rename(&exe, &old).map_err(|e| format!("Could not move the old tex2ldraw aside: {e}"))?;
        }
        std::fs::rename(file, &exe).map_err(|e| e.to_string())
    } else if cfg!(target_os = "macos") {
        copy_app(file, &dir.join("tex2ldraw.app"))
    } else {
        let work = dir.join("unpack");
        let _ = std::fs::remove_dir_all(&work);
        std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
        run(std::process::Command::new("tar").arg("-xzf").arg(file).arg("-C").arg(&work))?;
        let program = find_named(&work, "tex2ldraw").ok_or("The download holds no tex2ldraw program")?;
        let dest = dir.join("tex2ldraw");
        let _ = std::fs::remove_file(&dest);
        std::fs::rename(&program, &dest).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_dir_all(&work);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o755));
        }
        Ok(())
    }
}

/// The first file called `name` in `dir` or below.
pub(super) fn find_named(dir: &Path, name: &str) -> Option<PathBuf> {
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let p = e.path();
        if p.is_dir() {
            if let Some(f) = find_named(&p, name) {
                return Some(f);
            }
        } else if e.file_name() == name {
            return Some(p);
        }
    }
    None
}

/// Has a day passed since the downloaded copy was last checked for a newer
/// release? Notes the check as done now when it has.
pub(super) fn due_for_check() -> bool {
    let f = download_dir().join("checked.txt");
    let last = std::fs::metadata(&f).and_then(|m| m.modified()).ok();
    let due = last.is_none_or(|t| t.elapsed().unwrap_or_default() > CHECK_EVERY);
    if due {
        let _ = std::fs::write(&f, "");
    }
    due
}

/// tex2ldraw's settings folder (as its config.py finds it).
fn tex2ldraw_config_dir() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("TEX2LDRAW_CONFIG") {
        return PathBuf::from(p).parent().map(Path::to_path_buf);
    }
    let base = if cfg!(windows) { std::env::var_os("APPDATA").map(PathBuf::from) } else { None };
    let base = base
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from))
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("tex2ldraw"))
}

/// Ask a running tex2ldraw (the port it wrote in `instance.json`) to search
/// for `query` and come to the front. False when none is running.
pub(super) fn send_search(query: &str) -> bool {
    let Some(dir) = tex2ldraw_config_dir() else { return false };
    let Ok(text) = std::fs::read_to_string(dir.join("instance.json")) else { return false };
    let Some(port) = serde_json::from_str::<Value>(&text).ok().and_then(|v| v["port"].as_u64()) else { return false };
    let body = serde_json::json!({ "search": query }).to_string();
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port as u16));
    let Ok(mut s) = std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(800)) else { return false };
    let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
    let req = format!(
        "POST /api/inbox HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    if s.write_all(req.as_bytes()).is_err() {
        return false;
    }
    let mut answer = String::new();
    let _ = s.read_to_string(&mut answer);
    answer.starts_with("HTTP/1.1 200") || answer.starts_with("HTTP/1.0 200")
}

/// The number to look prints up by: the design a part imported from LEGO's
/// instructions came from, else the leading number of its file name
/// (`3626bp01.dat` → `3626`), else the name.
pub(super) fn search_for(text: &str, file_name: &str) -> String {
    for l in text.lines().take(40) {
        if let Some(rest) = l.split("LEGO Building Instructions, design ").nth(1) {
            let d: String = rest.chars().take_while(char::is_ascii_alphanumeric).collect();
            if !d.is_empty() {
                return d;
            }
        }
    }
    let stem = file_name.rsplit(['/', '\\']).next().unwrap_or(file_name);
    let stem = stem.strip_suffix(".dat").unwrap_or(stem);
    let digits: String = stem.chars().take_while(char::is_ascii_digit).collect();
    if digits.is_empty() { stem.to_string() } else { digits }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_number() {
        assert!(newer("0.32.0", "0.31.9"));
        assert!(newer("v0.10.0", "0.9.12"));
        assert!(!newer("0.32.0", "0.32.0"));
        assert!(!newer("0.32", "0.32.0"));
        assert_eq!(parse_version("0.31.1-windows (1).exe"), vec![0, 31, 1]);
        assert!(newer("0.32.0-windows.exe", "0.31.1-windows.exe"));
    }

    #[test]
    fn the_asset_for_this_system_is_picked_and_checked() {
        let v = serde_json::json!({
            "tag_name": "v0.32.0",
            "assets": [
                {"name": "tex2ldraw-0.32.0-linux-x86_64.tar.gz", "size": 3, "digest": format!("sha256:{}", "a".repeat(64)),
                 "browser_download_url": "https://github.com/fhareide/tex2ldraw-releases/releases/download/v0.32.0/tex2ldraw-0.32.0-linux-x86_64.tar.gz"},
                {"name": "tex2ldraw-0.32.0-macos.dmg", "size": 2, "digest": format!("sha256:{}", "b".repeat(64)),
                 "browser_download_url": "https://github.com/fhareide/tex2ldraw-releases/releases/download/v0.32.0/tex2ldraw-0.32.0-macos.dmg"},
                {"name": "tex2ldraw-0.32.0-windows.exe", "size": 1, "digest": format!("sha256:{}", "c".repeat(64)),
                 "browser_download_url": "https://github.com/fhareide/tex2ldraw-releases/releases/download/v0.32.0/tex2ldraw-0.32.0-windows.exe"}
            ]
        });
        let r = pick_asset(&v, REPO, "tex2ldraw").unwrap();
        assert_eq!(r.version, "0.32.0");
        let want = if cfg!(windows) {
            "windows"
        } else if cfg!(target_os = "macos") {
            "macos"
        } else {
            "linux"
        };
        assert!(r.name.contains(want), "{}", r.name);
        // a download from anywhere else is refused
        let mut bad = v.clone();
        for a in bad["assets"].as_array_mut().unwrap() {
            a["browser_download_url"] = "https://example.com/tex2ldraw".into();
        }
        assert!(pick_asset(&bad, REPO, "tex2ldraw").is_err());
    }

    #[test]
    fn a_wrong_or_short_download_is_refused() {
        let dir = std::env::temp_dir().join(format!("ldps-t2l-check-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("x");
        std::fs::write(&f, b"abc").unwrap();
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(check_file(&f, 3, abc).is_ok());
        assert!(check_file(&f, 4, abc).is_err());
        assert!(check_file(&f, 3, &"0".repeat(64)).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn prints_are_looked_up_by_the_design_or_the_number() {
        let bi = "0 Design 12345\n0 Name: 12345.dat\n0 // Base mesh from LEGO Building Instructions, design 12345\n";
        assert_eq!(search_for(bi, "12345.dat"), "12345");
        assert_eq!(search_for("0 Minifig Head\n", "3626bp01.dat"), "3626");
        assert_eq!(search_for("", "parts/s/3626bs01.dat"), "3626");
        assert_eq!(search_for("", "x123.dat"), "x123");
    }
}
