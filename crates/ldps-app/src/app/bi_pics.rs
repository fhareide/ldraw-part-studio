//! The pictures of Import from LEGO instructions: element photos and set
//! boxes from Rebrickable, many at once and each shown as it comes, kept on
//! disk. The ones Rebrickable lacks are asked of tex2ldraw, which knows LEGO's.
//!
//! Threads fetch and decode them. Each frame says which pictures are on
//! screen and not here yet, so ones scrolled past are not fetched.

use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Element,
    Set,
}

pub type Key = (Kind, String);

/// Pictures in one request, and requests at a time.
const BATCH: usize = 16;
const THREADS: usize = 3;
/// How long "there is no picture" is believed, and a picture kept.
const NONE_FOR: Duration = Duration::from_secs(7 * 24 * 3600);
const KEPT_FOR: Duration = Duration::from_secs(90 * 24 * 3600);
/// Textures kept, at most.
const TEXTURES: usize = 900;

enum Got {
    Pic(egui::TextureHandle),
    /// Nobody has one.
    None,
    /// No connection: tried again later.
    Failed,
}

enum Slot {
    Pic { tex: egui::TextureHandle, used: u64 },
    None,
    Failed(Instant),
}

#[derive(Default)]
struct Queue {
    /// On screen and not here, from the top.
    want: Vec<Key>,
    /// Rebrickable has none: for tex2ldraw.
    ask: Vec<Key>,
    /// Being fetched.
    taken: HashSet<Key>,
    closed: bool,
}

struct Shared {
    queue: Mutex<Queue>,
    more: Condvar,
    dir: PathBuf,
}

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Wait for keys to fetch, from `from`; None when the app closes.
    fn take(&self, from: fn(&mut Queue) -> &mut Vec<Key>, most: usize) -> Option<Vec<Key>> {
        let mut q = self.lock();
        loop {
            if q.closed {
                return None;
            }
            let list = from(&mut q);
            if !list.is_empty() {
                let n = list.len().min(most);
                let keys: Vec<Key> = list.drain(..n).collect();
                q.taken.extend(keys.iter().cloned());
                return Some(keys);
            }
            q = self.more.wait(q).unwrap_or_else(|e| e.into_inner());
        }
    }
}

pub struct Pics {
    slots: HashMap<Key, Slot>,
    want: Vec<Key>,
    frame: u64,
    shared: Option<Arc<Shared>>,
    rx: Receiver<(Key, Got)>,
    tx: Sender<(Key, Got)>,
}

impl Default for Pics {
    fn default() -> Self {
        let (tx, rx) = channel();
        Pics { slots: HashMap::new(), want: vec![], frame: 0, shared: None, rx, tx }
    }
}

impl Drop for Pics {
    fn drop(&mut self) {
        if let Some(s) = &self.shared {
            s.lock().closed = true;
            s.more.notify_all();
        }
    }
}

/// A picture as it stands.
pub enum Shown {
    Pic(egui::TextureHandle),
    Waiting,
    None,
}

/// Asks tex2ldraw for pictures: the kind's word and the numbers, giving the
/// file of each it has.
pub type AskTex2ldraw = Arc<dyn Fn(&'static str, Vec<String>) -> Option<HashMap<String, PathBuf>> + Send + Sync>;

impl Pics {
    /// The picture of an element or set, asked for when it is not here.
    pub fn get(&mut self, kind: Kind, id: &str) -> Shown {
        if !is_id(id) {
            return Shown::None;
        }
        let key = (kind, id.to_string());
        match self.slots.get_mut(&key) {
            Some(Slot::Pic { tex, used }) => {
                *used = self.frame;
                return Shown::Pic(tex.clone());
            }
            Some(Slot::None) => return Shown::None,
            Some(Slot::Failed(at)) if at.elapsed() < Duration::from_secs(20) => return Shown::None,
            _ => {}
        }
        self.want.push(key);
        Shown::Waiting
    }

    /// Take the pictures that came. Before the window is drawn.
    pub fn begin(&mut self) {
        self.frame += 1;
        while let Ok((key, got)) = self.rx.try_recv() {
            let slot = match got {
                Got::Pic(tex) => Slot::Pic { tex, used: self.frame },
                Got::None => Slot::None,
                Got::Failed => Slot::Failed(Instant::now()),
            };
            self.slots.insert(key, slot);
        }
        let mut used: Vec<u64> = self.slots.values().filter_map(|s| if let Slot::Pic { used, .. } = s { Some(*used) } else { None }).collect();
        if used.len() > TEXTURES {
            used.sort_unstable();
            let old = used[used.len() - TEXTURES * 2 / 3].min(self.frame - 1);
            self.slots.retain(|_, s| !matches!(s, Slot::Pic { used, .. } if *used < old));
        }
    }

    /// Fetch what the window asked for and has not got. After it is drawn.
    pub fn end(&mut self, ctx: &egui::Context, dir: &Path, ask: impl FnOnce() -> AskTex2ldraw) {
        let want = std::mem::take(&mut self.want);
        if want.is_empty() && self.shared.is_none() {
            return;
        }
        let shared = self.shared.get_or_insert_with(|| start(dir.to_path_buf(), self.tx.clone(), ctx.clone(), ask()));
        let mut q = shared.lock();
        let mut seen = HashSet::new();
        q.want = want.into_iter().filter(|k| !q.taken.contains(k) && seen.insert(k.clone())).collect();
        if !q.want.is_empty() {
            shared.more.notify_all();
        }
    }
}

/// A number that can go in an address and a file name.
fn is_id(id: &str) -> bool {
    !id.is_empty() && id.len() < 40 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn start(dir: PathBuf, tx: Sender<(Key, Got)>, ctx: egui::Context, ask: AskTex2ldraw) -> Arc<Shared> {
    let _ = std::fs::create_dir_all(&dir);
    let shared = Arc::new(Shared { queue: Mutex::default(), more: Condvar::new(), dir });
    for _ in 0..THREADS {
        let (s, tx, ctx) = (shared.clone(), tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            while let Some(keys) = s.take(|q| &mut q.want, BATCH) {
                fetch(&s, &keys, &tx, &ctx);
            }
        });
    }
    let s = shared.clone();
    std::thread::spawn(move || {
        clean(&s.dir);
        while let Some(keys) = s.take(|q| &mut q.ask, 40) {
            ask_tex2ldraw(&s, &keys, &ask, &tx, &ctx);
        }
    });
    shared
}

fn file_of(dir: &Path, (kind, id): &Key) -> PathBuf {
    dir.join(format!("{}-{id}.jpg", word(*kind)))
}

fn word(kind: Kind) -> &'static str {
    if kind == Kind::Set { "set" } else { "element" }
}

fn address((kind, id): &Key) -> String {
    match kind {
        Kind::Element => format!("https://cdn.rebrickable.com/media/thumbs/parts/elements/{id}.jpg/250x250p.jpg"),
        // a set's number has its version: 10314-1
        Kind::Set => format!("https://cdn.rebrickable.com/media/thumbs/sets/{id}{}.jpg/250x250p.jpg", if id.contains('-') { "" } else { "-1" }),
    }
}

fn age(p: &Path) -> Option<Duration> {
    std::fs::metadata(p).ok()?.modified().ok()?.elapsed().ok()
}

/// Throw away pictures kept for long.
fn clean(dir: &Path) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        let ours = p.extension().is_some_and(|x| x == "jpg" || x == "none" || x == "part");
        if ours && age(&p).is_some_and(|a| a > KEPT_FOR) {
            let _ = std::fs::remove_file(&p);
        }
    }
}

fn read(ctx: &egui::Context, path: &Path) -> Option<egui::TextureHandle> {
    let img = image::load_from_memory(&std::fs::read(path).ok()?).ok()?.to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let c = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    Some(ctx.load_texture(path.display().to_string(), c, egui::TextureOptions::LINEAR))
}

impl Shared {
    fn done(&self, key: &Key, got: Got, tx: &Sender<(Key, Got)>, ctx: &egui::Context) {
        let _ = tx.send((key.clone(), got));
        self.lock().taken.remove(key);
        ctx.request_repaint();
    }
}

fn fetch(s: &Shared, keys: &[Key], tx: &Sender<(Key, Got)>, ctx: &egui::Context) {
    let mut missing = vec![];
    for k in keys {
        let file = file_of(&s.dir, k);
        if let Some(t) = read(ctx, &file) {
            s.done(k, Got::Pic(t), tx, ctx);
        } else if age(&file.with_extension("none")).is_some_and(|a| a < NONE_FOR) {
            s.done(k, Got::None, tx, ctx);
        } else {
            missing.push(k.clone());
        }
    }
    if missing.is_empty() {
        return;
    }
    let codes = download(&s.dir, &missing);
    for k in &missing {
        let (file, part) = (file_of(&s.dir, k), file_of(&s.dir, k).with_extension("part"));
        match codes.get(k) {
            Some(200) if std::fs::rename(&part, &file).is_ok() => {
                let got = read(ctx, &file).map_or(Got::None, Got::Pic);
                s.done(k, got, tx, ctx);
            }
            // Rebrickable has none
            Some(400..=499) => {
                let _ = std::fs::remove_file(&part);
                let mut q = s.lock();
                q.ask.push(k.clone());
                s.more.notify_all();
            }
            _ => {
                let _ = std::fs::remove_file(&part);
                s.done(k, Got::Failed, tx, ctx);
            }
        }
    }
}

/// Download pictures to `.part` files, all at once; the HTTP code of each.
fn download(dir: &Path, keys: &[Key]) -> HashMap<Key, u32> {
    let mut list = String::new();
    for k in keys {
        let part = file_of(dir, k).with_extension("part").display().to_string().replace('\\', "\\\\").replace('"', "\\\"");
        let _ = writeln!(list, "url = \"{}\"\noutput = \"{part}\"", address(k));
    }
    let run = || -> std::io::Result<String> {
        let mut child = super::t2l::curl()
            .args(["--max-time", "40", "--parallel", "--parallel-max", &BATCH.to_string()])
            .args(["-w", "%{http_code} %{filename_effective}\\n", "-K", "-"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()?;
        child.stdin.take().expect("piped").write_all(list.as_bytes())?;
        Ok(String::from_utf8_lossy(&child.wait_with_output()?.stdout).into_owned())
    };
    codes(&run().unwrap_or_default(), dir, keys)
}

/// curl's "<code> <file>" lines, by picture.
fn codes(out: &str, dir: &Path, keys: &[Key]) -> HashMap<Key, u32> {
    let by_file: HashMap<_, _> = keys.iter().map(|k| (file_of(dir, k).file_stem().unwrap_or_default().to_owned(), k)).collect();
    out.lines()
        .filter_map(|l| {
            let (code, file) = l.split_once(' ')?;
            let key = by_file.get(Path::new(file).file_stem()?)?;
            Some(((*key).clone(), code.parse().ok()?))
        })
        .collect()
}

fn ask_tex2ldraw(s: &Shared, keys: &[Key], ask: &AskTex2ldraw, tx: &Sender<(Key, Got)>, ctx: &egui::Context) {
    for kind in [Kind::Element, Kind::Set] {
        let of: Vec<&Key> = keys.iter().filter(|k| k.0 == kind).collect();
        if of.is_empty() {
            continue;
        }
        let found = ask(word(kind), of.iter().map(|k| k.1.clone()).collect());
        for k in of {
            let file = file_of(&s.dir, k);
            let got = match &found {
                None => Got::None, // no answer: asked again next time Part Studio runs
                Some(m) => match m.get(&k.1) {
                    Some(p) if std::fs::copy(p, &file).is_ok() => read(ctx, &file).map_or(Got::None, Got::Pic),
                    _ => {
                        let _ = std::fs::write(file.with_extension("none"), "");
                        Got::None
                    }
                },
            };
            s.done(k, got, tx, ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ldps-pics-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn only_plain_numbers_go_in_an_address() {
        assert!(is_id("6528968") && is_id("10314-1"));
        for bad in ["", "a/b", "1\"\noutput = \"x", "../x", "a b"] {
            assert!(!is_id(bad), "{bad}");
        }
        assert!(address(&(Kind::Set, "10314".into())).contains("/10314-1.jpg/"));
        assert!(address(&(Kind::Set, "10314-2".into())).contains("/10314-2.jpg/"));
    }

    #[test]
    fn curls_answers_are_matched_to_their_pictures() {
        let keys = [(Kind::Element, "1".to_string()), (Kind::Set, "1".to_string()), (Kind::Element, "2".to_string())];
        let d = Path::new("/a folder/pics");
        let got = codes("404 /a folder/pics/set-1.part\n200 /a folder/pics/element-1.part\n", d, &keys);
        assert_eq!(got.get(&keys[0]), Some(&200));
        assert_eq!(got.get(&keys[1]), Some(&404));
        assert_eq!(got.get(&keys[2]), None);
    }

    #[test]
    fn pictures_on_disk_are_shown_and_known_gaps_are_not_asked_again() {
        let dir = temp("disk");
        let (a, b) = ((Kind::Element, "11".to_string()), (Kind::Element, "12".to_string()));
        image::RgbImage::new(4, 3).save(file_of(&dir, &a)).unwrap();
        std::fs::write(file_of(&dir, &b).with_extension("none"), "").unwrap();
        let ctx = egui::Context::default();
        let mut pics = Pics::default();
        let none: AskTex2ldraw = Arc::new(|_, _| panic!("asked tex2ldraw"));
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            pics.begin();
            let (x, y) = (pics.get(Kind::Element, "11"), pics.get(Kind::Element, "12"));
            pics.end(&ctx, &dir, || none.clone());
            if let (Shown::Pic(t), Shown::None) = (&x, &y) {
                assert_eq!(t.resolution(), [4, 3]);
                break;
            }
            assert!(Instant::now() < end, "no picture");
            std::thread::sleep(Duration::from_millis(5));
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Asks Rebrickable: `cargo test -- --ignored rebrickables_pictures`.
    #[test]
    #[ignore]
    fn rebrickables_pictures_come() {
        let dir = temp("net");
        let ctx = egui::Context::default();
        let mut pics = Pics::default();
        let asked = Arc::new(Mutex::new(vec![]));
        let a = asked.clone();
        let ask: AskTex2ldraw = Arc::new(move |_, ids| {
            a.lock().unwrap().extend(ids);
            Some(HashMap::new())
        });
        let ids = ["6638729", "4211201", "99999999999"];
        let t = Instant::now();
        loop {
            pics.begin();
            let got: Vec<Shown> = ids.iter().map(|i| (Kind::Element, *i)).chain([(Kind::Set, "10314")]).map(|(k, i)| pics.get(k, i)).collect();
            pics.end(&ctx, &dir, || ask.clone());
            if !got.iter().any(|g| matches!(g, Shown::Waiting)) {
                assert_eq!(got.iter().map(|g| matches!(g, Shown::Pic(_))).collect::<Vec<_>>(), [true, true, false, true]);
                break;
            }
            assert!(t.elapsed() < Duration::from_secs(30), "no pictures");
            std::thread::sleep(Duration::from_millis(5));
        }
        println!("in {:?}", t.elapsed());
        assert_eq!(*asked.lock().unwrap(), ["99999999999"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
