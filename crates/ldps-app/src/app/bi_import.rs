//! File > Import from LEGO instructions: search tex2ldraw's index of LEGO's
//! Building Instructions by part or set, pick elements, and open their base
//! meshes as new parts (with a subpart per moulded colour) in unsaved tabs.
//!
//! The search runs here, in memory, over the index tex2ldraw writes
//! (`tex2ldraw-cli index`, kept in Part Studio's settings folder and renewed
//! in the background once a day), and pictures are fetched here
//! ([`super::bi_pics`]). tex2ldraw runs to renew the index and to fetch
//! meshes; prints stay in tex2ldraw. As tex2ldraw takes seconds to start,
//! the mesh of the one part picked is fetched ahead of Import, and meshes are
//! kept. The window is in [`super::bi_window`].

use super::App;
use super::bi_index::{BiIndex, Element, InLdraw};
use super::bi_pics::{AskTex2ldraw, Pics};
use crate::settings::{LdrawFilter, LegoView, MouldFilter, PrintFilter, SortBy};
use eframe::egui;
use ldps_core::import::{ImportOptions, PartInfo, build_part, parse_obj};
use serde_json::Value;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Mode {
    #[default]
    Parts,
    Sets,
}

/// How many meshes tex2ldraw fetches at a time.
const AT_ONCE: usize = 2;
/// A part picked this long is fetched ahead of Import.
const PICKED_FOR: Duration = Duration::from_millis(400);
/// A mesh kept longer is fetched again.
const MESH_FOR: Duration = Duration::from_secs(30 * 24 * 3600);

/// A mesh to fetch.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Want {
    /// The element number, or the design (`3001`, `3001;S`).
    pub id: String,
    pub element: bool,
    /// To open as a part; else fetched ahead.
    pub open: bool,
    /// From LEGO again, not the mesh kept.
    pub again: bool,
}

/// An element in the list, and what LDraw has of it.
pub(super) struct Row {
    pub el: usize,
    pub ldraw: InLdraw,
}

/// What the lists were worked out for.
#[derive(Clone, PartialEq)]
struct ListsFor {
    mode: Mode,
    query: String,
    generation: u64,
    picked: Option<String>,
    all_versions: bool,
    colour: Option<String>,
    view: LegoView,
}

#[derive(Default)]
pub(super) struct ImportState {
    pub open: bool,
    pub mode: Mode,
    pub query: String,
    /// The moulds or sets found (indexes into the index's).
    pub results: Vec<usize>,
    /// The mould or set whose elements are shown.
    pub picked: Option<String>,
    /// Its elements the filters let through, of `of` in all; `narrowed` when
    /// the search's words left some out.
    pub rows: Vec<Row>,
    pub of: usize,
    pub narrowed: bool,
    /// Every version of the mould, whatever the search's words.
    pub all_versions: bool,
    /// The colours of its elements, the most common first.
    pub colours: Vec<(String, usize)>,
    pub colour: Option<String>,
    /// The elements picked, by [`Element::key`], and since when.
    pub selected: BTreeSet<String>,
    picked_at: Option<Instant>,
    /// The number typed under Part by number.
    pub by_number: String,
    lists_for: Option<ListsFor>,
    /// Scroll the elements to the top: another mould or set.
    pub to_top: bool,

    pub pics: Pics,
    /// Meshes to fetch, and those being fetched.
    queue: VecDeque<Want>,
    running: Vec<(Want, Receiver<Result<Value, String>>)>,
    /// Of the import under way: how many parts, how many done, and what failed.
    pub total: usize,
    pub done: usize,
    failed: Vec<String>,

    /// The search index, one being read from disk, and tex2ldraw writing it.
    pub index: Option<Arc<BiIndex>>,
    pub loading: Option<Receiver<Result<BiIndex, String>>>,
    pub indexing: Option<Receiver<Result<Value, String>>>,
    /// The library's parts by Rebrickable number, the library they are of,
    /// and them being read.
    credits: Arc<HashMap<String, String>>,
    credits_of: Option<usize>,
    reading: Option<Receiver<HashMap<String, String>>>,
    /// Bumped when the index or the credits change, so the lists are worked out again.
    generation: u64,
    /// The index was renewed (or that was started) this session.
    renewed: bool,
    pub error: Option<String>,
    pub note: Option<String>,
    /// Whether a tex2ldraw was found, looked for when the window opens.
    pub found: Option<bool>,
    /// tex2ldraw being downloaded.
    pub download: Option<super::t2l::Download>,
    /// The daily check for a newer tex2ldraw, and a newer one it found.
    checking: Option<Receiver<Result<super::t2l::Release, String>>>,
    pub update: Option<super::t2l::Release>,
}

impl ImportState {
    /// Meshes of the import under way still to come.
    pub fn importing(&self) -> bool {
        self.queue.iter().chain(self.running.iter().map(|r| &r.0)).any(|w| w.open)
    }

    /// Is this mesh being fetched to open, or waiting for its turn?
    pub fn is_coming(&self, id: &str) -> bool {
        self.queue.iter().chain(self.running.iter().map(|r| &r.0)).any(|w| w.open && w.id == id)
    }

    /// Pick one element, or none, instead of the ones picked.
    pub fn select_only(&mut self, key: Option<String>) {
        self.selected = key.into_iter().collect();
        self.picked_at = Some(Instant::now());
    }

    pub fn toggle(&mut self, key: &str) {
        if !self.selected.remove(key) {
            self.selected.insert(key.to_string());
        }
        self.picked_at = Some(Instant::now());
    }

    /// Show a mould or a set.
    pub fn show(&mut self, mode: Mode, key: &str) {
        if self.mode != mode {
            self.mode = mode;
            self.query = key.to_string();
        }
        if self.picked.as_deref() != Some(key) {
            self.picked = Some(key.to_string());
            self.selected.clear();
            self.colour = None;
            self.all_versions = false;
            self.to_top = true;
        }
    }

    /// The elements picked, in the list's order, one per mould: the parts are
    /// named after their mould, so a second would be the same file.
    pub fn chosen(&self) -> Vec<&Element> {
        let Some(ix) = &self.index else { return vec![] };
        let mut moulds = HashSet::new();
        self.rows.iter().map(|r| &ix.elements[r.el]).filter(|e| self.selected.contains(e.key()) && moulds.insert(&e.mould)).collect()
    }
}

/// The tex2ldraw command line: the program, its first arguments, and the
/// folder to run it in.
struct Cmd {
    argv: Vec<String>,
    cwd: Option<PathBuf>,
    /// The LDraw library for a tex2ldraw that was not given one of its own.
    library: Option<PathBuf>,
}

/// Split a command line on spaces, keeping "quoted parts" together.
fn split_args(s: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    let mut quoted = false;
    for c in s.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// The command in the setting. The path of a program may have spaces without
/// quotes, and tex2ldraw's own program gets the `cli` it needs to answer on
/// the command line; on its own it would open its window.
fn setting_args(s: &str) -> Vec<String> {
    let mut argv = if Path::new(s).is_file() { vec![s.to_string()] } else { split_args(s) };
    if let [program] = &argv[..] {
        let name = program.rsplit(['/', '\\']).next().unwrap_or_default().to_lowercase();
        let name = name.strip_suffix(".exe").unwrap_or(&name);
        // a release keeps its version in the name: tex2ldraw-0.32.0-windows
        let release = name.strip_prefix("tex2ldraw-").is_some_and(|v| v.starts_with(|c: char| c.is_ascii_digit()));
        if name == "tex2ldraw" || release {
            argv.push("cli".into());
        }
    }
    argv
}

fn on_path(name: &str) -> Option<PathBuf> {
    let exts: &[&str] = if cfg!(windows) { &[".exe", ".cmd", ".bat"] } else { &[""] };
    std::env::split_paths(&std::env::var_os("PATH")?)
        .flat_map(|d| exts.iter().map(move |e| d.join(format!("{name}{e}"))))
        .find(|p| p.is_file())
}

/// A tex2ldraw checkout with its own Python environment (as its run.bat makes)
/// next to this program or one of the folders above it.
fn checkout() -> Option<(PathBuf, PathBuf)> {
    let py = if cfg!(windows) { ".venv/Scripts/python.exe" } else { ".venv/bin/python" };
    let starts = [std::env::current_exe().ok(), std::env::current_dir().ok()];
    for start in starts.into_iter().flatten() {
        for dir in start.ancestors().take(8) {
            let root = dir.join("tex2ldraw");
            let python = root.join(py);
            if python.is_file() && root.join("tex2ldraw").join("cli_tool.py").is_file() {
                return Some((python, root));
            }
        }
    }
    None
}

fn find_command(setting: &str) -> Option<Cmd> {
    let s = setting.trim();
    if !s.is_empty() {
        return Some(Cmd { argv: setting_args(s), cwd: None, library: None });
    }
    if let Some(p) = on_path("tex2ldraw-cli") {
        return Some(Cmd { argv: vec![p.display().to_string()], cwd: None, library: None });
    }
    if let Some((python, root)) = checkout() {
        return Some(Cmd { argv: vec![python.display().to_string(), "-m".into(), "tex2ldraw.cli_tool".into()], cwd: Some(root), library: None });
    }
    // the released app, installed, on the PATH or downloaded by Part Studio, answers as `tex2ldraw cli ...`
    let program = super::t2l::installed().or_else(|| on_path("tex2ldraw")).or_else(super::t2l::downloaded)?;
    Some(Cmd { argv: vec![program.display().to_string(), "cli".into()], cwd: None, library: None })
}

/// The command that opens tex2ldraw's own window, from the one that runs its
/// command line.
fn ui_command(mut cmd: Cmd) -> Cmd {
    if let Some(i) = cmd.argv.iter().position(|a| a == "tex2ldraw.cli_tool") {
        cmd.argv[i] = "tex2ldraw.ui.server".into();
        cmd.argv.push("--window".into());
    } else if cmd.argv.last().is_some_and(|a| a == "cli") {
        cmd.argv.pop();
    } else if let Some(p) = Path::new(&cmd.argv[0]).file_stem().filter(|s| s.eq_ignore_ascii_case("tex2ldraw-cli")).map(|_| Path::new(&cmd.argv[0])) {
        let ui = p.with_file_name(if cfg!(windows) { "tex2ldraw-ui.exe" } else { "tex2ldraw-ui" });
        cmd.argv = vec![ui.display().to_string(), "--window".into()];
    }
    cmd
}

/// Is tex2ldraw's program the copy Part Studio downloaded?
fn uses_download(setting: &str) -> bool {
    let d = super::t2l::downloaded();
    d.is_some() && find_command(setting).is_some_and(|c| d.as_ref().is_some_and(|d| Path::new(&c.argv[0]) == d.as_path()))
}

/// Run tex2ldraw-cli with `args` and wait for its answer.
fn run_cli(cmd: Option<Cmd>, args: &[String]) -> Result<Value, String> {
    let cmd = cmd.ok_or("tex2ldraw was not found. Set its command in Settings > Library and import.")?;
    let mut c = std::process::Command::new(&cmd.argv[0]);
    c.args(&cmd.argv[1..]).args(args).stdin(std::process::Stdio::null());
    if let Some(d) = &cmd.cwd {
        c.current_dir(d);
    }
    if let Some(l) = &cmd.library {
        c.env("LDRAWDIR", l);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // no console window
    }
    let out = c.output().map_err(|e| format!("Could not run {}: {e}", cmd.argv[0]))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let v: Value = serde_json::from_str(text.trim()).map_err(|_| {
        let err = String::from_utf8_lossy(&out.stderr);
        format!("tex2ldraw gave no answer: {}", err.lines().last().unwrap_or("").trim())
    })?;
    match v.get("error").and_then(Value::as_str) {
        Some(e) => Err(e.to_string()),
        None => Ok(v),
    }
}

/// Do `work` on a thread; its answer arrives on the receiver.
fn on_thread<T: Send + 'static>(ctx: &egui::Context, work: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
    let (tx, rx) = channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let _ = tx.send(work());
        ctx.request_repaint();
    });
    rx
}

/// Run tex2ldraw-cli with `args` on a thread.
fn spawn(cmd: Option<Cmd>, args: Vec<String>, ctx: &egui::Context) -> Receiver<Result<Value, String>> {
    on_thread(ctx, move || run_cli(cmd, &args))
}

fn s(v: &Value, k: &str) -> String {
    match &v[k] {
        Value::String(t) => t.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// Where the search index is kept: Part Studio's settings folder.
fn index_path() -> PathBuf {
    crate::settings::config_dir().join("lego-instructions-index.json")
}

/// The folder for pictures and meshes fetched before.
fn kept(what: &str) -> PathBuf {
    crate::settings::config_dir().join("lego-instructions").join(what)
}

/// The folder a mesh is kept in.
fn mesh_dir(id: &str) -> PathBuf {
    let name: String = id.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    kept("meshes").join(name)
}

/// The hand-over kept in `dir`, if it is whole and not too old, as tex2ldraw answered it.
fn kept_mesh(dir: &Path) -> Option<Value> {
    let json = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|x| x == "json"))?;
    let age = std::fs::metadata(&json).ok()?.modified().ok()?.elapsed().unwrap_or_default();
    let obj = json.with_extension("obj");
    if age > MESH_FOR || !obj.is_file() {
        return None;
    }
    let mut v: Value = serde_json::from_str(&std::fs::read_to_string(&json).ok()?).ok()?;
    v["files"]["obj"] = obj.display().to_string().into();
    Some(v)
}

/// tex2ldraw's arguments to fetch a mesh into `dir`.
fn export_args(w: &Want, dir: &Path) -> Vec<String> {
    let mut args: Vec<String> = ["export", "--out"].map(String::from).to_vec();
    args.extend([dir.display().to_string(), if w.element { "--element" } else { "--design" }.to_string(), w.id.clone()]);
    if w.again {
        args.push("--overwrite".into());
    }
    args
}

fn now_secs() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

/// "today", "yesterday" or "N days ago".
pub(super) fn age(made: f64) -> String {
    match ((now_secs() - made) / 86400.0).floor() as i64 {
        ..=0 => "today".into(),
        1 => "yesterday".into(),
        n => format!("{n} days ago"),
    }
}

/// Does the element pass the filters?
fn passes(e: &Element, ldraw: &InLdraw, view: &LegoView, colour: Option<&str>) -> bool {
    let print = match view.print {
        PrintFilter::Any => true,
        PrintFilter::Printed => e.decorated,
        PrintFilter::Plain => !e.decorated,
    };
    let ldraw = match view.ldraw {
        LdrawFilter::Any => true,
        LdrawFilter::Has => matches!(ldraw, InLdraw::Yes(_)),
        LdrawFilter::NoPrint => matches!(ldraw, InLdraw::Mould(_)),
        LdrawFilter::NoMould => *ldraw == InLdraw::No,
    };
    print && ldraw && colour.is_none_or(|c| e.color == c)
}

impl App {
    /// tex2ldraw's command line, with the library open here for one that has none set.
    fn bi_command(&self) -> Option<Cmd> {
        let library = self.library.as_ref().map(|l| ldps_core::library::library_file(&l.root));
        find_command(&self.settings.tex2ldraw_command).map(|c| Cmd { library, ..c })
    }

    /// Keep the index at hand: read it from disk, have tex2ldraw write it
    /// when there is none or it is a day old, and read it again after. And
    /// know which parts the library has.
    fn bi_index_tick(&mut self, ctx: &egui::Context) {
        if let Some(r) = self.bi.loading.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.bi.loading = None;
            match r {
                Ok(ix) => {
                    self.bi.index = Some(Arc::new(ix));
                    self.bi.generation += 1;
                }
                Err(e) => self.bi.error = Some(e),
            }
        }
        if let Some(r) = self.bi.indexing.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.bi.indexing = None;
            match r {
                Ok(_) => self.bi_read_index(ctx),
                Err(e) => self.bi.error = Some(e),
            }
        }
        if let Some(c) = self.bi.reading.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.bi.reading = None;
            self.bi.credits = Arc::new(c);
            self.bi.generation += 1;
        }
        let path = index_path();
        let none = self.bi.index.is_none() && self.bi.loading.is_none();
        if none && self.bi.error.is_none() && path.is_file() {
            self.bi_read_index(ctx);
        }
        let old = self.bi.index.as_ref().is_some_and(|ix| now_secs() - ix.made > 24.0 * 3600.0);
        if (old || (none && !path.is_file())) && !self.bi.renewed {
            self.bi_renew_index(ctx);
        }
        // Read anew when another library is opened (or it is read again).
        let lib = self.library.as_ref().map(|l| Arc::as_ptr(l) as usize);
        if lib != self.bi.credits_of && self.bi.reading.is_none() {
            self.bi.credits_of = lib;
            match self.library.clone() {
                Some(l) => self.bi.reading = Some(on_thread(ctx, move || super::bi_index::credits(&l))),
                None => self.bi.credits = Arc::default(),
            }
        }
    }

    fn bi_read_index(&mut self, ctx: &egui::Context) {
        self.bi.loading = Some(on_thread(ctx, || BiIndex::load(&index_path())));
    }

    pub(super) fn bi_renew_index(&mut self, ctx: &egui::Context) {
        self.bi.renewed = true;
        if self.bi.indexing.is_none() {
            let args = vec!["index".into(), "--out".into(), index_path().display().to_string()];
            self.bi.indexing = Some(spawn(self.bi_command(), args, ctx));
        }
    }

    /// Work the lists out again when what they show changed.
    pub(super) fn bi_lists(&mut self) {
        let Some(ix) = self.bi.index.clone() else { return };
        let now = ListsFor {
            mode: self.bi.mode,
            query: self.bi.query.split_whitespace().collect::<Vec<_>>().join(" "),
            generation: self.bi.generation,
            picked: self.bi.picked.clone(),
            all_versions: self.bi.all_versions,
            colour: self.bi.colour.clone(),
            view: LegoView { size: 0.0, list: false, ..self.settings.lego_view },
        };
        let before = self.bi.lists_for.replace(now.clone());
        if before.as_ref() == Some(&now) {
            return;
        }
        let same_search = before.as_ref().is_some_and(|b| (b.mode, &b.query, b.generation, b.view.moulds) == (now.mode, &now.query, now.generation, now.view.moulds));
        if !same_search {
            let found = match now.mode {
                Mode::Parts => ix.search_parts(&now.query),
                Mode::Sets => ix.search_sets(&now.query),
            };
            let keep = |i: &usize| {
                now.mode == Mode::Sets
                    || match now.view.moulds {
                        MouldFilter::Any => true,
                        MouldFilter::Missing => ix.moulds[*i].ldraw.is_none(),
                        MouldFilter::Has => ix.moulds[*i].ldraw.is_some(),
                    }
            };
            self.bi.results = found.into_iter().map(|i| i as usize).filter(keep).collect();
        }
        let Some(picked) = &now.picked else {
            self.bi.rows.clear();
            return;
        };
        let words = if now.all_versions { "" } else { now.query.as_str() };
        let (all, of) = match now.mode {
            Mode::Parts => ix.mould_elements(picked, words),
            Mode::Sets => {
                let v = ix.set_elements(picked);
                let n = v.len();
                (v, n)
            }
        };
        let mut colours: HashMap<&str, usize> = HashMap::new();
        for &e in &all {
            *colours.entry(ix.elements[e as usize].color.as_str()).or_default() += 1;
        }
        colours.remove("");
        let mut colours: Vec<(String, usize)> = colours.into_iter().map(|(c, n)| (c.to_string(), n)).collect();
        colours.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        self.bi.colours = colours;
        self.bi.narrowed = all.len() < of;
        self.bi.of = of;
        let mut rows: Vec<Row> = all
            .into_iter()
            .map(|e| Row { el: e as usize, ldraw: ix.in_ldraw(&ix.elements[e as usize], &self.bi.credits) })
            .filter(|r| passes(&ix.elements[r.el], &r.ldraw, &now.view, now.colour.as_deref()))
            .collect();
        let el = |r: &Row| &ix.elements[r.el];
        match now.view.sort {
            SortBy::Usual => {}
            SortBy::Name => rows.sort_by(|a, b| el(a).name.cmp(&el(b).name)),
            SortBy::Colour => rows.sort_by(|a, b| (&el(a).color, &el(a).name).cmp(&(&el(b).color, &el(b).name))),
            SortBy::Newest => rows.sort_by_cached_key(|r| std::cmp::Reverse(ix.newest_year(el(r)).to_string())),
            SortBy::MissingFirst => rows.sort_by_key(|r| match r.ldraw {
                InLdraw::No => 0,
                InLdraw::Mould(_) => 1,
                InLdraw::Yes(_) => 2,
            }),
        }
        // What the filters hide is not picked either.
        let shown: HashSet<&str> = rows.iter().map(|r| el(r).key()).collect();
        self.bi.selected.retain(|k| shown.contains(k.as_str()));
        self.bi.rows = rows;
    }

    /// Import parts: open the meshes kept, and fetch the others.
    pub(super) fn bi_import(&mut self, wants: Vec<Want>, ctx: &egui::Context) {
        if wants.is_empty() || !self.ensure_import_folder() {
            return;
        }
        if !self.bi.importing() {
            (self.bi.total, self.bi.done) = (0, 0);
            self.bi.failed.clear();
        }
        self.bi.note = None;
        self.bi.error = None;
        for w in wants {
            if self.bi.is_coming(&w.id) {
                continue;
            }
            self.bi.total += 1;
            // fetched ahead already: opened when it comes
            if let Some((r, _)) = self.bi.running.iter_mut().find(|(r, _)| r.id == w.id && !w.again) {
                r.open = true;
                continue;
            }
            self.bi.queue.retain(|q| q.id != w.id);
            self.bi.queue.push_back(w);
        }
        // The part opens in its tab when it comes: the window is done with.
        self.bi.open = false;
        self.bi.select_only(None);
        self.bi_fetch(ctx);
        if self.bi.importing() {
            let n = self.bi.total;
            self.set_status(if n == 1 { "Fetching the part from LEGO, a few seconds...".into() } else { format!("Fetching {n} parts from LEGO...") });
        }
    }

    /// Stop after the parts being fetched, which are kept but not opened.
    pub(super) fn bi_cancel(&mut self) {
        self.bi.queue.clear();
        for (w, _) in &mut self.bi.running {
            w.open = false;
        }
        self.bi.note = Some(format!("Stopped after {} of {} parts.", self.bi.done, self.bi.total));
    }

    /// Carry on with an import while the window is closed.
    pub(super) fn bi_in_background(&mut self, ctx: &egui::Context) {
        if self.bi.importing() {
            self.bi_fetch(ctx);
        }
    }

    /// Fetch the next meshes, open those that came, and get the one part
    /// picked ahead of Import.
    fn bi_fetch(&mut self, ctx: &egui::Context) {
        let mut came = vec![];
        self.bi.running.retain(|(w, rx)| match rx.try_recv() {
            Ok(r) => {
                came.push((w.clone(), r));
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(_) => {
                came.push((w.clone(), Err("tex2ldraw stopped".into())));
                false
            }
        });
        // A part picked and left alone for a moment.
        let ahead = |w: &Want| !w.open;
        self.bi.queue.retain(|w| w.open);
        if self.bi.selected.len() == 1
            && let Some(at) = self.bi.picked_at
        {
            if at.elapsed() < PICKED_FOR {
                ctx.request_repaint_after(PICKED_FOR);
            } else if !self.bi.running.iter().any(|(w, _)| ahead(w)) {
                self.bi.picked_at = None;
                let w = self.bi.chosen().first().map(|e| want(e, false));
                if let Some(w) = w.filter(|w| kept_mesh(&mesh_dir(&w.id)).is_none() && !self.bi.is_coming(&w.id)) {
                    self.bi.queue.push_back(w);
                }
            }
        }
        while self.bi.running.len() < AT_ONCE {
            let Some(w) = self.bi.queue.pop_front() else { break };
            let dir = mesh_dir(&w.id);
            if !w.again
                && let Some(v) = kept_mesh(&dir)
            {
                came.push((w, Ok(v)));
                continue;
            }
            let rx = spawn(self.bi_command(), export_args(&w, &dir), ctx);
            self.bi.running.push((w, rx));
        }
        for (w, r) in came.into_iter().filter(|(w, _)| w.open) {
            self.bi.done += 1;
            match r.and_then(|v| self.bi_open(&v)) {
                Ok(note) => self.bi.note = Some(note),
                Err(e) => self.bi.failed.push(format!("{}: {e}", w.id)),
            }
            if !self.bi.importing() {
                self.bi_all_done();
            }
        }
    }

    /// Say how an import of parts went.
    fn bi_all_done(&mut self) {
        let failed = &self.bi.failed;
        let good = self.bi.done.saturating_sub(failed.len());
        if self.bi.total > 1 && good > 0 {
            self.bi.note = Some(format!("Opened {good} parts, not saved yet."));
        }
        if !failed.is_empty() {
            let more = if failed.len() > 3 { format!(" and {} more", failed.len() - 3) } else { String::new() };
            self.bi.error = Some(format!("Not imported: {}{more}", failed[..failed.len().min(3)].join("; ")));
        }
        if let Some(n) = &self.bi.note {
            self.set_status(n.clone());
        }
        if let Some(e) = &self.bi.error {
            self.set_status(e.clone());
            self.bi.open = true; // to see what failed, and try again
        }
    }

    /// Build the part from tex2ldraw's hand-over and open its files.
    fn bi_open(&mut self, meta: &Value) -> Result<String, String> {
        let obj = meta["files"]["obj"].as_str().ok_or("tex2ldraw's answer named no mesh file")?;
        let text = std::fs::read_to_string(obj).map_err(|e| format!("could not read {obj}: {e}"))?;
        let design = s(meta, "design");
        let name = s(meta, "name");
        let mut extra = vec![format!("0 // Base mesh from LEGO Building Instructions, design {design}")];
        if !s(meta, "element").is_empty() {
            extra.push(format!("0 // Colours of element {}", s(meta, "element")));
        }
        let info = PartInfo {
            name: format!("{design}.dat"),
            title: if name.is_empty() { format!("Design {design}") } else { name },
            author: self.settings.author_line(),
            extra,
            history: credits(&self.settings, &ldps_core::header_edit::today()),
        };
        let mut note = self.open_obj_part(&text, info, None);
        if let Some(l) = meta["ldraw_part"].as_str() {
            note.push_str(&format!(" LDraw already has this mould as {l}.dat."));
        }
        Ok(note)
    }

    /// Build a part from an OBJ mesh and open its files, not saved yet, to
    /// be saved in the import work folder; returns what was made.
    /// `transform` brings the mesh to LDU and LDraw axes first.
    pub(super) fn open_obj_part(&mut self, obj: &str, info: PartInfo, transform: Option<[f64; 12]>) -> String {
        let part = info.name.clone();
        // Studs stay as they came: they are suggested as stud.dat below.
        let opts = ImportOptions { stud_primitives: false, transform, ..ImportOptions::default() };
        let (files, st) = build_part(&parse_obj(obj), &info, &opts);
        let folder = PathBuf::from(self.settings.import_folder.trim()).join("parts");
        let mut paths = vec![];
        for f in &files {
            let rel = f.name.replace('\\', std::path::MAIN_SEPARATOR_STR);
            paths.push((f.name.clone(), folder.join(rel), f.text.clone()));
        }
        let exists = paths.iter().filter(|(_, p, _)| p.exists()).count();
        self.open_built_files(paths);
        self.suggest_after_import(&st.stud_blocks);
        let mut note = format!(
            "Opened {part}: {} faces, {} edge and {} conditional lines, {} studs, {} colour{}. Not saved yet. Primitives lists what could be replaced: compare Before and After, then Replace.",
            st.triangles + st.quads,
            st.edges,
            st.conds,
            st.studs,
            st.colours,
            if st.colours == 1 { "" } else { "s" }
        );
        if exists > 0 {
            note.push_str(&format!(" {exists} of the files already exist in the work folder: saving replaces them."));
        }
        note
    }

    /// Ask for the import work folder if there is none yet; false if the
    /// user gave none.
    fn ensure_import_folder(&mut self) -> bool {
        if self.settings.import_folder.trim().is_empty() {
            match rfd::FileDialog::new().set_title("Work folder for imported parts").pick_folder() {
                Some(p) => {
                    self.settings.import_folder = p.display().to_string();
                    let _ = self.settings.save();
                }
                None => return false,
            }
        }
        true
    }

    /// Import an OBJ file handed over by tex2ldraw (in LDU and LDraw axes)
    /// as Import from LEGO instructions does: a new part named after the file.
    pub(super) fn import_obj_file(&mut self, path: &Path) {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) => {
                self.set_status(format!("Could not read {}: {e}", path.display()));
                return;
            }
        };
        let stem = path.file_stem().map_or("imported".into(), |s| s.to_string_lossy().to_string());
        let file = path.file_name().map_or(String::new(), |s| s.to_string_lossy().to_string());
        self.import_obj_text(&text, &stem, &file, None);
    }

    /// Build the part `<name>.dat` from an OBJ's text (from the file named
    /// `file`) and open it in the import work folder, asked for if not set.
    pub(super) fn import_obj_text(&mut self, text: &str, name: &str, file: &str, transform: Option<[f64; 12]>) {
        if !self.ensure_import_folder() {
            return;
        }
        let info = PartInfo { name: format!("{name}.dat"), title: name.to_string(), author: self.settings.author_line(), extra: vec![format!("0 // Base mesh from {file}")], history: vec![] };
        let note = self.open_obj_part(text, info, transform);
        self.set_status(note);
    }

    /// File > Make a print in tex2ldraw: show the prints of the open part's
    /// mould in tex2ldraw, in the window already open or a new one. Without
    /// tex2ldraw, the import window offers to download it.
    pub(super) fn print_in_tex2ldraw(&mut self) {
        self.prints_in_tex2ldraw(super::t2l::search_for(&self.text, &self.file_name()));
    }

    /// Show the prints of a design in tex2ldraw.
    pub(super) fn prints_in_tex2ldraw(&mut self, query: String) {
        if super::t2l::send_search(&query) {
            self.set_status(format!("tex2ldraw shows the prints of {query}"));
            return;
        }
        let Some(cmd) = find_command(&self.settings.tex2ldraw_command) else {
            self.bi.open = true;
            self.bi.found = None;
            return;
        };
        // Started plainly (a tex2ldraw from before the bridge knows no other way), then asked to
        // search once it is up: it writes its address when its page is served.
        let cmd = ui_command(cmd);
        let mut c = std::process::Command::new(&cmd.argv[0]);
        c.args(&cmd.argv[1..]).stdin(std::process::Stdio::null());
        if let Some(d) = &cmd.cwd {
            c.current_dir(d);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.creation_flags(0x0800_0000); // no console window
        }
        match c.spawn() {
            Ok(_) => {
                let q = query.clone();
                std::thread::spawn(move || {
                    for _ in 0..120 {
                        std::thread::sleep(std::time::Duration::from_secs(1));
                        if super::t2l::send_search(&q) {
                            break;
                        }
                    }
                });
                self.set_status(format!("Starting tex2ldraw to show the prints of {query}..."));
            }
            Err(e) => self.set_status(format!("Could not start tex2ldraw ({}): {e}", cmd.argv[0])),
        }
    }

    /// What the import window needs done before it is drawn.
    pub(super) fn bi_tick(&mut self, ctx: &egui::Context) {
        if self.bi.found.is_none() {
            self.bi.found = Some(find_command(&self.settings.tex2ldraw_command).is_some());
            if uses_download(&self.settings.tex2ldraw_command) && super::t2l::due_for_check() {
                self.bi.checking = Some(on_thread(ctx, super::t2l::latest));
            }
        }
        self.bi_download_tick();
        if self.bi.found == Some(true) {
            self.bi_index_tick(ctx);
            self.bi_lists();
            self.bi_fetch(ctx);
            self.bi.pics.begin();
        }
    }

    /// And after: the pictures it showed that are not here yet.
    pub(super) fn bi_pictures(&mut self, ctx: &egui::Context) {
        let setting = self.settings.tex2ldraw_command.clone();
        self.bi.pics.end(ctx, &kept("pictures"), || -> AskTex2ldraw {
            Arc::new(move |kind, ids| {
                let args: Vec<String> = ["images".to_string(), kind.to_string()].into_iter().chain(ids).collect();
                let v = run_cli(find_command(&setting), &args).ok()?;
                Some(v.as_object()?.iter().filter_map(|(id, f)| Some((id.clone(), PathBuf::from(f.as_str()?)))).collect())
            })
        });
    }

    /// Take the end of a download, or the answer of the update check.
    fn bi_download_tick(&mut self) {
        if let Some(rx) = &self.bi.checking
            && let Ok(r) = rx.try_recv()
        {
            self.bi.checking = None;
            if let Ok(rel) = r
                && super::t2l::newer(&rel.version, &super::t2l::downloaded_version().unwrap_or_default())
            {
                self.bi.update = Some(rel);
            }
        }
        let Some(d) = &mut self.bi.download else { return };
        if let Ok(rel) = d.found.try_recv() {
            d.release = Some(rel);
        }
        if let Ok(r) = d.rx.try_recv() {
            self.bi.download = None;
            match r {
                Ok(v) => {
                    self.bi.update = None;
                    self.bi.error = None;
                    self.bi.note = Some(format!("tex2ldraw {v} is downloaded and ready."));
                    self.bi.found = None; // looked for again, and the index made with it
                    self.bi.renewed = false;
                }
                Err(e) => self.bi.error = Some(e),
            }
        }
    }
}

/// The history lines of a part from LEGO's instructions: where its shape is
/// from, and who prepared it (left out while Settings has no name).
fn credits(s: &crate::settings::Settings, date: &str) -> Vec<String> {
    let mut lines = vec![format!("0 !HISTORY {date} {{LEGO Instructions App}} Original part shape")];
    if let Some(who) = s.history_name() {
        lines.push(format!("0 !HISTORY {date} {who} File preparation for LDraw Parts Tracker"));
    }
    lines
}

/// The mesh of an element: with its colours, or the plain design when it has no number.
pub(super) fn want(e: &Element, open: bool) -> Want {
    Want { id: e.key().to_string(), element: !e.element.is_empty(), open, again: false }
}

/// The mesh a number typed by hand means: an element the index knows, or a
/// design, with a revision or not (`3001;S`).
pub(super) fn want_number(ix: Option<&BiIndex>, number: &str) -> Option<Want> {
    let id = number.trim();
    let good = |c: char| c.is_ascii_alphanumeric() || c == ';';
    if id.is_empty() || !id.chars().all(good) {
        return None;
    }
    let element = ix.is_some_and(|ix| ix.mould(id).is_none() && ix.element(id).is_some());
    Some(Want { id: id.to_string(), element, open: true, again: false })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::bi_index::tests::SAMPLE;

    #[test]
    fn command_lines_keep_quoted_paths() {
        assert_eq!(split_args(r#""C:\Program Files\tex2ldraw\tex2ldraw.exe" cli"#), vec![r"C:\Program Files\tex2ldraw\tex2ldraw.exe", "cli"]);
        assert_eq!(split_args("python  -m tex2ldraw.cli_tool"), vec!["python", "-m", "tex2ldraw.cli_tool"]);
    }

    #[test]
    fn tex2ldraws_program_alone_is_asked_on_its_command_line() {
        for p in [r"C:\ldraw\apps\Tex2LDraw\Tex2LDraw.exe", "/opt/tex2ldraw/tex2ldraw", "tex2ldraw-0.32.0-windows.exe"] {
            assert_eq!(setting_args(p), [p, "cli"]);
            assert_eq!(setting_args(&format!("\"{p}\" cli")), [p, "cli"]);
        }
        assert_eq!(setting_args("tex2ldraw-cli"), ["tex2ldraw-cli"]);
        // An existing program with a space in its path, without quotes.
        let dir = std::env::temp_dir().join(format!("ldps t2l {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("tex2ldraw.exe");
        std::fs::write(&p, "").unwrap();
        let s = p.display().to_string();
        assert_eq!(setting_args(&s), [s.as_str(), "cli"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Runs the real tex2ldraw (a checkout next to this one): `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn finds_and_runs_tex2ldraw() {
        assert!(find_command("").is_some(), "no tex2ldraw found");
        let ctx = eframe::egui::Context::default();
        let rx = spawn(find_command(""), vec!["search".into(), "112021".into(), "--limit".into(), "3".into()], &ctx);
        let v = rx.recv_timeout(std::time::Duration::from_secs(120)).expect("no answer").expect("tex2ldraw failed");
        assert_eq!(v[0]["mould"], "112021");
        assert!(v[0]["ldraw"].is_null());
    }

    /// The hand-over tex2ldraw writes for an element or a design.
    fn write_mesh(dir: &Path, id: &str) {
        std::fs::create_dir_all(dir).unwrap();
        let obj = "o Shell\nusemtl ldraw_16\nv 0 0 0\nv 20 0 0\nv 20 20 0\nv 0 20 0\nv 10 10 -20\nf 1 2 5\nf 2 3 5\nf 3 4 5\nf 4 1 5\nf 1 4 3\nf 1 3 2\n";
        std::fs::write(dir.join(format!("{id}.obj")), obj).unwrap();
        std::fs::write(dir.join(format!("{id}.json")), format!(r#"{{"element":"{id}","design":"{id}","name":"Part {id}","ldraw_part":null}}"#)).unwrap();
    }

    #[test]
    fn a_mesh_fetched_before_is_used_again_when_whole() {
        let dir = std::env::temp_dir().join(format!("ldps-mesh-{}", std::process::id()));
        assert_eq!(kept_mesh(&dir), None);
        write_mesh(&dir, "4211201");
        let v = kept_mesh(&dir).unwrap();
        assert_eq!(v["files"]["obj"].as_str().unwrap(), dir.join("4211201.obj").display().to_string());
        std::fs::remove_file(dir.join("4211201.obj")).unwrap();
        assert_eq!(kept_mesh(&dir), None);
        std::fs::remove_dir_all(&dir).unwrap();
        // a revision is a part of its own, and no number leaves the folder
        assert_ne!(mesh_dir("3001;S"), mesh_dir("3001"));
        assert_eq!(mesh_dir("../../x").parent(), mesh_dir("3001").parent());
    }

    #[test]
    fn a_typed_number_is_an_element_or_a_design() {
        let ix = BiIndex::parse(SAMPLE).unwrap();
        let is = |n: &str| want_number(Some(&ix), n).map(|w| (w.id, w.element));
        assert_eq!(is(" 4136260 "), Some(("4136260".into(), true)));
        assert_eq!(is("3626"), Some(("3626".into(), false)));
        assert_eq!(is("3001;S"), Some(("3001;S".into(), false)));
        assert_eq!(is(""), None);
        assert_eq!(is("--out x"), None);
        let w = want_number(Some(&ix), "3001;S").unwrap();
        assert_eq!(export_args(&w, Path::new("d")), ["export", "--out", "d", "--design", "3001;S"]);
        assert_eq!(export_args(&Want { again: true, element: true, ..w }, Path::new("d"))[3..], ["--element", "3001;S", "--overwrite"]);
    }

    fn app_with_index() -> App {
        let settings = crate::settings::Settings { import_folder: std::env::temp_dir().display().to_string(), ..Default::default() };
        let mut app = App::bare(settings, crate::app::Keymap::default(), None, crate::dock::Dock::default(), None);
        app.bi.index = Some(Arc::new(BiIndex::parse(SAMPLE).unwrap()));
        app
    }

    #[test]
    fn the_lists_follow_the_search_and_the_filters() {
        let mut app = app_with_index();
        let shown = |app: &App| app.bi.rows.iter().map(|r| app.bi.index.as_ref().unwrap().elements[r.el].element.clone()).collect::<Vec<_>>();
        app.bi_lists();
        assert_eq!(app.bi.results.len(), 2);
        app.settings.lego_view.moulds = MouldFilter::Missing;
        app.bi_lists();
        assert_eq!(app.bi.results.len(), 1);
        app.settings.lego_view.moulds = MouldFilter::Any;

        app.bi.show(Mode::Sets, "36260");
        app.bi_lists();
        assert_eq!(shown(&app), ["4500001", "4136260"]);
        assert_eq!(app.bi.colours, [("Yellow".to_string(), 2)]);
        app.bi.selected = ["4500001".to_string(), "4136260".to_string()].into();
        // one part per mould
        assert_eq!(app.bi.chosen().len(), 1);
        // what a filter hides is not picked any more
        app.settings.lego_view.print = PrintFilter::Plain;
        app.bi_lists();
        assert_eq!(shown(&app), ["4136260"]);
        assert_eq!(app.bi.selected.len(), 1);
        app.settings.lego_view = LegoView { ldraw: LdrawFilter::NoPrint, ..Default::default() };
        app.bi_lists();
        assert_eq!(shown(&app), ["4500001"]);

        // a search narrows a mould's versions, until all are asked for
        app.settings.lego_view = LegoView::default();
        app.bi.show(Mode::Parts, "3626");
        app.bi.query = "beard".into();
        app.bi_lists();
        assert!(app.bi.narrowed);
        assert_eq!(shown(&app), ["4500001"]);
        app.bi.all_versions = true;
        app.bi_lists();
        assert_eq!(shown(&app), ["4136260", "4500001"]);
    }

    #[test]
    fn credits_name_lego_and_the_author() {
        let mut s = crate::settings::Settings::default();
        let lego = "0 !HISTORY 2026-12-15 {LEGO Instructions App} Original part shape";
        assert_eq!(credits(&s, "2026-12-15"), [lego]);
        s.author_name = "Jane Doe".into();
        assert_eq!(credits(&s, "2026-12-15")[1], "0 !HISTORY 2026-12-15 {Jane Doe} File preparation for LDraw Parts Tracker");
        s.author_user = "[jdoe]".into();
        assert_eq!(credits(&s, "2026-12-15"), [lego, "0 !HISTORY 2026-12-15 [jdoe] File preparation for LDraw Parts Tracker"]);
    }

    /// With a stand-in for tex2ldraw: parts are fetched, opened, and the ones
    /// it can't give are named.
    #[cfg(unix)]
    #[test]
    fn several_parts_are_fetched_and_opened() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("ldps-fake-t2l-{}", std::process::id()));
        write_mesh(&dir.join("made"), "x");
        let script = dir.join("fake.sh");
        // export --out DIR --element ID
        let text = format!(
            "#!/bin/sh\necho \"$5\" >> '{0}/asked'\nif [ \"$5\" = 404 ]; then echo '{{\"error\":\"no such mould\"}}'; exit 1; fi\nmkdir -p \"$3\"\n\
             sed \"s/x/$5/g\" '{0}/made/x.json' > \"$3/$5.json\"\ncp '{0}/made/x.obj' \"$3/$5.obj\"\n\
             echo \"{{\\\"design\\\":\\\"$5\\\",\\\"name\\\":\\\"Part\\\",\\\"files\\\":{{\\\"obj\\\":\\\"$3/$5.obj\\\"}}}}\"\n",
            dir.display()
        );
        std::fs::write(&script, text).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        for id in ["71001", "71002"] {
            let _ = std::fs::remove_dir_all(mesh_dir(id));
        }
        let mut app = app_with_index();
        app.settings.tex2ldraw_command = script.display().to_string();
        app.settings.import_folder = dir.display().to_string();
        let ctx = egui::Context::default();
        let one = |id: &str| Want { id: id.into(), element: true, open: true, again: false };
        let import = |app: &mut App, ids: &[&str]| {
            app.bi_import(ids.iter().map(|i| one(i)).collect(), &ctx);
            let end = Instant::now() + Duration::from_secs(20);
            while app.bi.importing() {
                assert!(Instant::now() < end, "still importing");
                std::thread::sleep(Duration::from_millis(5));
                app.bi_fetch(&ctx);
            }
        };
        let before = app.tabs.list.len();
        app.bi.open = true;
        app.bi_import(vec![one("71001")], &ctx);
        assert!(!app.bi.open, "Import closes the window");
        import(&mut app, &["71001", "404", "71002"]);
        assert_eq!((app.bi.done, app.bi.total), (3, 3));
        assert!(app.bi.open, "and a part that failed opens it again");
        assert_eq!(app.tabs.list.len(), before + 2);
        assert_eq!(app.bi.note.as_deref(), Some("Opened 2 parts, not saved yet."));
        assert_eq!(app.bi.error.as_deref(), Some("Not imported: 404: no such mould"));
        assert!(app.text.contains(" {LEGO Instructions App} Original part shape\n"), "{}", app.text);
        assert!(app.text.contains("5 24") || app.text.contains("2 24"), "{}", app.text);

        // the mesh is kept: tex2ldraw is not asked again
        let asked = || std::fs::read_to_string(dir.join("asked")).unwrap().lines().count();
        assert_eq!(asked(), 3);
        import(&mut app, &["71001"]);
        assert_eq!(asked(), 3);
        assert_eq!(app.bi.error, None);

        // cancelled: what is being fetched is not opened
        let tabs = app.tabs.list.len();
        app.bi_import(vec![Want { again: true, ..one("71001") }], &ctx);
        app.bi_cancel();
        let end = Instant::now() + Duration::from_secs(20);
        while !app.bi.running.is_empty() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
            app.bi_fetch(&ctx);
        }
        assert_eq!(app.tabs.list.len(), tabs);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// From parts to sets and back, with more parts than sets.
    #[test]
    fn parts_and_sets_can_be_switched_between() {
        let more = r#""moulds":[{"mould":"1"},{"mould":"2"},{"mould":"3"},"#;
        let mut app = app_with_index();
        app.bi.index = Some(Arc::new(BiIndex::parse(&SAMPLE.replace(r#""moulds":["#, more)).unwrap()));
        app.bi.found = Some(true);
        let mut w = Window::new(1000.0);
        w.click(&mut app, 40.0, 24.0);
        assert_eq!(app.bi.results.len(), 5);
        w.click(&mut app, 90.0, 24.0);
        assert!(app.bi.mode == Mode::Sets);
        assert_eq!(app.bi.results.len(), 2);
        w.click(&mut app, 150.0, 130.0);
        assert!(app.bi.picked.is_some() && !app.bi.rows.is_empty());
        w.click(&mut app, 40.0, 24.0);
        assert!(app.bi.mode == Mode::Parts && app.bi.picked.is_none());
        assert_eq!(app.bi.results.len(), 5);
    }

    /// The import window alone, headless.
    struct Window {
        ctx: egui::Context,
        all: egui::Rect,
        time: f64,
    }

    impl Window {
        fn new(width: f32) -> Window {
            let ctx = egui::Context::default();
            super::super::settings_ui::install_fonts(&ctx);
            Window { ctx, all: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 600.0)), time: 0.0 }
        }

        fn frame(&mut self, app: &mut App, events: Vec<egui::Event>) {
            self.time += 0.4; // no double-clicks
            let all = self.all;
            let raw = egui::RawInput { screen_rect: Some(all), time: Some(self.time), events, ..Default::default() };
            self.ctx
                .run_ui(raw, |ui| {
                    let k = super::super::settings_ui::Look::of(ui.visuals());
                    k.apply(ui);
                    ui.scope_builder(egui::UiBuilder::new().max_rect(all), |ui| app.import_ui(ui, &k));
                })
                .drop_without_applying_deltas();
        }

        fn click(&mut self, app: &mut App, x: f32, y: f32) {
            let pos = egui::pos2(x, y);
            let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            self.frame(app, vec![egui::Event::PointerMoved(pos)]);
            self.frame(app, vec![button(true)]);
            self.frame(app, vec![button(false)]);
        }
    }

    /// A click picks an element and the same again lets it go, as a grid, a
    /// list and in the narrowest window.
    #[test]
    fn elements_are_picked_with_clicks() {
        for (list, width) in [(false, 1000.0), (true, 1000.0), (false, 660.0)] {
            let mut app = app_with_index();
            app.bi.found = Some(true);
            app.settings.lego_view.list = list;
            app.bi.show(Mode::Sets, "36260");
            app.bi.query.clear();
            let mut w = Window::new(width);
            // below the filters, however many rows they take
            let top = if width < 700.0 { 230.0 } else { 175.0 };
            w.click(&mut app, 400.0, top);
            assert_eq!(app.bi.selected.iter().collect::<Vec<_>>(), ["4500001"], "list {list}, {width} wide");
            w.click(&mut app, 400.0, top);
            assert!(app.bi.selected.is_empty());
        }
    }
}
