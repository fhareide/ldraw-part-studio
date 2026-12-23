//! The Parts Tracker's unofficial parts, downloaded on a click in Settings >
//! Library and import (as tex2ldraw does): LDraw.org's `ldrawunf.zip`, made
//! anew there every day, kept next to the settings. It is searched after the
//! additional libraries, before an unofficial library found by itself, so an
//! update counts. Nothing is asked or fetched without a click; an update
//! downloads the file only when LDraw.org has a newer one.

use super::App;
use super::t2l::curl;
use crate::settings::config_dir;
use eframe::egui;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, SystemTime};

const URL: &str = "https://library.ldraw.org/library/unofficial/ldrawunf.zip";

fn place() -> PathBuf {
    config_dir().join("ldrawunf.zip")
}

/// The downloaded library, if there is one.
pub(super) fn downloaded() -> Option<PathBuf> {
    Some(place()).filter(|p| p.is_file())
}

/// The day the downloaded parts are from: the zip has LDraw.org's own time.
pub(super) fn day() -> Option<String> {
    let t = std::fs::metadata(place()).ok()?.modified().ok()?;
    Some(date(t.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_secs() / 86400))
}

/// Days since 1970 as "23 December 2026".
fn date(days: u64) -> String {
    const MONTHS: [&str; 12] =
        ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    let (mut d, mut y) = (days, 1970);
    let leap = |y: u64| y.is_multiple_of(4) && (!y.is_multiple_of(100) || y.is_multiple_of(400));
    while d >= 365 + leap(y) as u64 {
        d -= 365 + leap(y) as u64;
        y += 1;
    }
    let lengths = [31, 28 + leap(y) as u64, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let mut m = 0;
    while d >= lengths[m] {
        d -= lengths[m];
        m += 1;
    }
    format!("{} {} {y}", d + 1, MONTHS[m])
}

struct Download {
    done: Arc<AtomicU64>,
    /// 0 until LDraw.org said.
    total: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
    /// Whether there was a newer one, or why it failed.
    rx: Receiver<Result<bool, String>>,
}

/// What the Settings row shows and does.
#[derive(Default)]
pub(super) struct Unofficial {
    download: Option<Download>,
    /// How the last download went.
    pub result: Option<Result<String, String>>,
    /// The file changed: the library has to be opened again.
    reload: bool,
}

impl Unofficial {
    pub fn start(&mut self, ctx: &egui::Context) {
        let (tx, rx) = channel();
        let d = Download { done: Default::default(), total: Default::default(), cancel: Default::default(), rx };
        let (done, total, cancel, ctx) = (d.done.clone(), d.total.clone(), d.cancel.clone(), ctx.clone());
        std::thread::spawn(move || {
            let r = fetch(URL, &place(), &done, &total, &cancel, &|| ctx.request_repaint());
            let _ = tx.send(r);
            ctx.request_repaint();
        });
        (self.download, self.result) = (Some(d), None);
    }

    /// How far a download is: megabytes so far, and of how many (0: not known yet).
    pub fn progress(&self) -> Option<(f32, f32)> {
        let mb = |n: &AtomicU64| n.load(Ordering::Relaxed) as f32 / 1e6;
        self.download.as_ref().map(|d| (mb(&d.done), mb(&d.total)))
    }

    pub fn cancel(&self) {
        if let Some(d) = &self.download {
            d.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Delete the downloaded file.
    pub fn remove(&mut self) {
        ldps_core::files::close(&place());
        self.result = std::fs::remove_file(place()).err().map(|e| Err(format!("Could not remove it: {e}")));
        self.reload = true;
    }

    fn poll(&mut self) {
        let Some(d) = &self.download else { return };
        let r = match d.rx.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("The download stopped".into()),
            Ok(r) => r,
        };
        self.reload |= r == Ok(true);
        let cancelled = d.cancel.load(Ordering::Relaxed);
        self.result = (r.is_ok() || !cancelled).then_some(r.map(|new| if new { "Downloaded".into() } else { "Already the newest".into() }));
        self.download = None;
    }
}

/// Download `url` to `dest`, if it is newer than what is there. The old file
/// stays until the new one is whole and has parts in it.
fn fetch(url: &str, dest: &Path, done: &AtomicU64, total: &AtomicU64, cancel: &AtomicBool, tick: &dyn Fn()) -> Result<bool, String> {
    if let Some(dir) = dest.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("Could not make {}: {e}", dir.display()))?;
    }
    let head = curl().args(["-I", "--max-time", "30", url]).stdin(Stdio::null()).output().map_err(|e| format!("Could not run curl: {e}"))?;
    let size = String::from_utf8_lossy(&head.stdout)
        .lines()
        .filter_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case("content-length"))?.1.trim().parse().ok())
        .next_back();
    total.store(size.unwrap_or(0), Ordering::Relaxed);
    // A name of its own, ending in .zip so it can be read as one.
    let new = dest.with_file_name(format!("ldrawunf-{}.zip", std::process::id()));
    let r = curl_to(url, dest, &new, done, cancel, tick).and_then(|newer| {
        if newer {
            let ok = ldps_core::library::library_root(&new, false);
            ldps_core::files::close(&new);
            ok.map_err(|_| "The download is not a zip of LDraw parts, so it was not used".to_string())?;
            ldps_core::files::close(dest);
            std::fs::rename(&new, dest).map_err(|e| format!("Could not save {}: {e}", dest.display()))?;
        }
        Ok(newer)
    });
    let _ = std::fs::remove_file(&new);
    r
}

/// Returns false when the server has nothing newer than `have`.
fn curl_to(url: &str, have: &Path, new: &Path, done: &AtomicU64, cancel: &AtomicBool, tick: &dyn Fn()) -> Result<bool, String> {
    let mut c = curl();
    // -R gives the file the server's time, which -z compares with.
    c.args(["-R", "-w", "%{http_code}", "--speed-limit", "1", "--speed-time", "60", "-o"]).arg(new);
    if have.is_file() {
        c.arg("-z").arg(have);
    }
    let mut child =
        c.arg(url).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("Could not run curl: {e}"))?;
    let status = loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Download cancelled".into());
        }
        done.store(std::fs::metadata(new).map_or(0, |m| m.len()), Ordering::Relaxed);
        tick();
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) => std::thread::sleep(Duration::from_millis(200)),
            Err(e) => return Err(format!("The download failed: {e}")),
        }
    };
    let (mut code, mut err) = (String::new(), String::new());
    let _ = child.stdout.take().map(|mut o| o.read_to_string(&mut code));
    let _ = child.stderr.take().map(|mut e| e.read_to_string(&mut err));
    if !status.success() {
        return Err(format!("The download failed: {}", err.trim()));
    }
    Ok(code.trim() != "304" && new.is_file())
}

impl App {
    /// Once a frame: use a finished download at once, whatever the Settings
    /// window does.
    pub(super) fn unofficial_frame(&mut self) {
        let u = &mut self.settings_ui.unofficial;
        u.poll();
        if std::mem::take(&mut u.reload) {
            self.reload_library();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;

    #[test]
    fn dates() {
        assert_eq!(date(0), "1 January 1970");
        assert_eq!(date(11016), "29 February 2000");
        assert_eq!(date(20810), "23 December 2026");
        assert_eq!(date(20818), "31 December 2026");
    }

    /// A server that answers each request with the next of `answers`: a
    /// status and a body (HEAD gets no body).
    fn serve(answers: Vec<(&'static str, Vec<u8>)>) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/ldrawunf.zip", l.local_addr().unwrap());
        std::thread::spawn(move || {
            for (status, body) in answers {
                let (mut s, _) = l.accept().unwrap();
                let mut buf = [0; 4096];
                let n = s.read(&mut buf).unwrap();
                let head = buf[..n].starts_with(b"HEAD");
                // Anything but the zip is a day newer, or curl skips it.
                let day = if body.starts_with(b"PK") { "Wed, 23" } else { "Thu, 24" };
                let _ = write!(s, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nLast-Modified: {day} Dec 2026 05:27:02 GMT\r\nConnection: close\r\n\r\n", body.len());
                if !head {
                    let _ = s.write_all(&body);
                }
            }
        });
        url
    }

    /// A zip holding one empty file, `parts/a.dat`, stored.
    fn small_zip() -> Vec<u8> {
        let name = b"parts/a.dat";
        let mut z = vec![];
        let fields = |z: &mut Vec<u8>, sig: &[u8], v: &[u16]| {
            z.extend(sig);
            v.iter().for_each(|x| z.extend(x.to_le_bytes()));
        };
        fields(&mut z, b"PK\x03\x04", &[20, 0, 0, 0, 33, 0, 0, 0, 0, 0, 0, name.len() as u16, 0]);
        z.extend(name);
        let at = z.len() as u16;
        fields(&mut z, b"PK\x01\x02", &[20, 20, 0, 0, 0, 33, 0, 0, 0, 0, 0, 0, name.len() as u16, 0, 0, 0, 0, 0, 0, 0, 0]);
        z.extend(name);
        let size = z.len() as u16 - at;
        fields(&mut z, b"PK\x05\x06", &[0, 0, 1, 1, size, 0, at, 0, 0]);
        z
    }

    #[test]
    fn a_download_replaces_the_old_one_only_when_it_is_good_and_newer() {
        let dir = std::env::temp_dir().join(format!("ldps-unofficial-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let dest = dir.join("ldrawunf.zip");
        let get = |answer: (&'static str, Vec<u8>)| {
            let url = serve(vec![("200 OK", answer.1.clone()), answer]);
            let total = AtomicU64::new(0);
            let r = fetch(&url, &dest, &Default::default(), &total, &Default::default(), &|| {});
            (r, total.into_inner())
        };
        let zip = small_zip();
        assert_eq!(get(("200 OK", zip.clone())), (Ok(true), zip.len() as u64));
        assert_eq!(std::fs::read(&dest).unwrap(), zip);
        let secs = std::fs::metadata(&dest).unwrap().modified().unwrap().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs();
        assert_eq!(date(secs / 86400), "23 December 2026", "the server's time");
        assert_eq!(get(("304 Not Modified", vec![])).0, Ok(false));
        assert!(get(("200 OK", b"<html>busy</html>".to_vec())).0.unwrap_err().contains("not a zip"));
        assert!(get(("503 Unavailable", vec![])).0.is_err());
        let stopped = fetch(&serve(vec![("200 OK", vec![]), ("200 OK", vec![])]), &dest, &Default::default(), &Default::default(), &AtomicBool::new(true), &|| {});
        assert!(stopped.is_err());
        assert_eq!(std::fs::read(&dest).unwrap(), zip, "the old one is kept");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "nothing left behind");
    }
}
