//! File > Import from LEGO instructions: search tex2ldraw's index of LEGO's
//! Building Instructions by part or set, pick an element, and open its base
//! mesh as a new part (with a subpart per moulded colour) in unsaved tabs.
//!
//! The search runs here, in memory, over the index tex2ldraw writes
//! (`tex2ldraw-cli index`, kept in Part Studio's settings folder and renewed
//! in the background once a day). tex2ldraw itself runs only to renew it,
//! for pictures and to fetch the element picked; prints stay in tex2ldraw.

use super::App;
use super::bi_index::BiIndex;
use eframe::egui;
use ldps_core::import::{ImportOptions, PartInfo, build_part, parse_obj};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Mode {
    #[default]
    Parts,
    Sets,
}

#[derive(Clone, PartialEq)]
enum Job {
    /// tex2ldraw writing the search index anew.
    Index,
    Images(&'static str),
    Export(String),
}

/// A picture: its file once known, then its texture.
enum Pic {
    Asked,
    None,
    File(PathBuf),
    Tex(egui::TextureHandle),
}

#[derive(Default)]
pub(super) struct ImportState {
    pub open: bool,
    mode: Mode,
    query: String,
    only_missing: bool,
    results: Vec<Value>,
    /// The mould or set whose elements are shown.
    picked: Option<String>,
    elements: Vec<Value>,
    jobs: Vec<(Job, Receiver<Result<Value, String>>)>,
    /// Pictures by "element:<id>" or "set:<sku>".
    pics: HashMap<String, Pic>,
    /// Pictures rows on screen asked for, not requested yet.
    wanted: Vec<String>,
    /// The search index, and one being read from disk.
    index: Option<Arc<BiIndex>>,
    loading: Option<Receiver<Result<BiIndex, String>>>,
    /// Bumped each time another index is read, so results are worked out again.
    generation: u64,
    /// What the results shown were worked out for.
    shown_for: Option<(Mode, String, u64)>,
    /// The index was renewed (or that was started) this session.
    renewed: bool,
    error: Option<String>,
    note: Option<String>,
    /// Whether a tex2ldraw was found, looked for when the window opens.
    pub found: Option<bool>,
    /// tex2ldraw being downloaded.
    download: Option<super::t2l::Download>,
    /// The daily check for a newer tex2ldraw, and a newer one it found.
    checking: Option<Receiver<Result<super::t2l::Release, String>>>,
    update: Option<super::t2l::Release>,
}

/// The tex2ldraw command line: the program, its first arguments, and the
/// folder to run it in.
struct Cmd {
    argv: Vec<String>,
    cwd: Option<PathBuf>,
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
        return Some(Cmd { argv: setting_args(s), cwd: None });
    }
    if let Some(p) = on_path("tex2ldraw-cli") {
        return Some(Cmd { argv: vec![p.display().to_string()], cwd: None });
    }
    if let Some((python, root)) = checkout() {
        return Some(Cmd { argv: vec![python.display().to_string(), "-m".into(), "tex2ldraw.cli_tool".into()], cwd: Some(root) });
    }
    // the released app, installed, on the PATH or downloaded by Part Studio, answers as `tex2ldraw cli ...`
    let program = super::t2l::installed().or_else(|| on_path("tex2ldraw")).or_else(super::t2l::downloaded)?;
    Some(Cmd { argv: vec![program.display().to_string(), "cli".into()], cwd: None })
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

/// Run tex2ldraw-cli with `args` on a thread; the answer arrives on the receiver.
fn spawn(setting: &str, args: Vec<String>, ctx: &egui::Context) -> Receiver<Result<Value, String>> {
    let (tx, rx) = channel();
    let cmd = find_command(setting);
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let r = (|| {
            let cmd = cmd.ok_or("tex2ldraw was not found. Set its command in Settings > General > Import from LEGO instructions.")?;
            let mut c = std::process::Command::new(&cmd.argv[0]);
            c.args(&cmd.argv[1..]).args(&args).stdin(std::process::Stdio::null());
            if let Some(d) = &cmd.cwd {
                c.current_dir(d);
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
        })();
        let _ = tx.send(r);
        ctx.request_repaint();
    });
    rx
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

fn now_secs() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

/// "today", "yesterday" or "N days ago".
fn age(made: f64) -> String {
    match ((now_secs() - made) / 86400.0).floor() as i64 {
        ..=0 => "today".into(),
        1 => "yesterday".into(),
        n => format!("{n} days ago"),
    }
}

fn load_texture(ctx: &egui::Context, path: &Path) -> Option<egui::TextureHandle> {
    let bytes = std::fs::read(path).ok()?;
    let img = image::load_from_memory(&bytes).ok()?.to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let c = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    Some(ctx.load_texture(path.display().to_string(), c, egui::TextureOptions::LINEAR))
}

impl App {
    fn bi_run(&mut self, job: Job, args: Vec<String>, ctx: &egui::Context) {
        let rx = spawn(&self.settings.tex2ldraw_command, args, ctx);
        self.bi.jobs.retain(|(j, _)| *j != job);
        self.bi.jobs.push((job, rx));
    }

    fn bi_busy(&self, f: impl Fn(&Job) -> bool) -> bool {
        self.bi.jobs.iter().any(|(j, _)| f(j))
    }

    /// Request pictures that rows on screen asked for, a batch per kind at a time.
    fn bi_ask_pictures(&mut self, ctx: &egui::Context) {
        for kind in ["element", "set"] {
            if self.bi_busy(|j| *j == Job::Images(kind)) {
                continue;
            }
            let prefix = format!("{kind}:");
            let mut ids = vec![];
            self.bi.wanted.retain(|k| match k.strip_prefix(&prefix) {
                Some(id) if ids.len() < 40 => {
                    ids.push(id.to_string());
                    false
                }
                _ => true,
            });
            if ids.is_empty() {
                continue;
            }
            for i in &ids {
                self.bi.pics.insert(format!("{kind}:{i}"), Pic::Asked);
            }
            let mut args = vec!["images".to_string(), kind.to_string()];
            args.extend(ids);
            self.bi_run(Job::Images(kind), args, ctx);
        }
    }

    /// Keep the index at hand: read it from disk, have tex2ldraw write it
    /// when there is none or it is a day old, and read it again after.
    fn bi_index_tick(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.bi.loading
            && let Ok(r) = rx.try_recv()
        {
            self.bi.loading = None;
            match r {
                Ok(ix) => {
                    self.bi.index = Some(Arc::new(ix));
                    self.bi.generation += 1;
                }
                Err(e) => self.bi.error = Some(e),
            }
        }
        let path = index_path();
        if self.bi.index.is_none() && self.bi.loading.is_none() && path.is_file() {
            self.bi_read_index(ctx);
        }
        let old = self.bi.index.as_ref().is_some_and(|ix| now_secs() - ix.made > 24.0 * 3600.0);
        let missing = self.bi.index.is_none() && self.bi.loading.is_none() && !path.is_file();
        if (old || missing) && !self.bi.renewed {
            self.bi_renew_index(ctx);
        }
    }

    fn bi_read_index(&mut self, ctx: &egui::Context) {
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(BiIndex::load(&index_path()));
            ctx.request_repaint();
        });
        self.bi.loading = Some(rx);
    }

    fn bi_renew_index(&mut self, ctx: &egui::Context) {
        self.bi.renewed = true;
        if !self.bi_busy(|j| *j == Job::Index) {
            self.bi_run(Job::Index, vec!["index".into(), "--out".into(), index_path().display().to_string()], ctx);
        }
    }

    /// Work the results out again when the words, the mode or the index changed.
    fn bi_search(&mut self) {
        let Some(ix) = self.bi.index.clone() else { return };
        let key = (self.bi.mode, self.bi.query.split_whitespace().collect::<Vec<_>>().join(" "), self.bi.generation);
        if self.bi.shown_for.as_ref() == Some(&key) {
            return;
        }
        self.bi.results = match self.bi.mode {
            Mode::Parts => ix.search_parts(&key.1),
            Mode::Sets => ix.search_sets(&key.1),
        };
        if let Some(p) = self.bi.picked.clone() {
            self.bi_pick(&p);
        }
        self.bi.shown_for = Some(key);
    }

    fn bi_pick(&mut self, key: &str) {
        let Some(ix) = self.bi.index.clone() else { return };
        self.bi.picked = Some(key.to_string());
        self.bi.elements = match self.bi.mode {
            Mode::Parts => ix.mould_elements(key),
            Mode::Sets => ix.set_elements(key),
        };
    }

    /// Take finished answers from tex2ldraw.
    fn bi_poll(&mut self, ctx: &egui::Context) {
        let ctx = ctx.clone();
        let mut done = vec![];
        self.bi.jobs.retain(|(job, rx)| match rx.try_recv() {
            Ok(r) => {
                done.push((job.clone(), r));
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(_) => false,
        });
        for (job, r) in done {
            let v = match r {
                Ok(v) => v,
                Err(e) => {
                    if matches!(job, Job::Images(_)) {
                        self.bi.pics.retain(|_, p| !matches!(p, Pic::Asked));
                    }
                    self.bi.error = Some(e);
                    continue;
                }
            };
            match job {
                Job::Index => {
                    self.bi_read_index(&ctx);
                }
                Job::Images(kind) => {
                    if let Some(m) = v.as_object() {
                        for (id, f) in m {
                            let pic = f.as_str().map_or(Pic::None, |f| Pic::File(PathBuf::from(f)));
                            self.bi.pics.insert(format!("{kind}:{id}"), pic);
                        }
                    }
                    let prefix = format!("{kind}:");
                    self.bi.pics.retain(|k, p| !(k.starts_with(&prefix) && matches!(p, Pic::Asked)));
                }
                Job::Export(_) => self.bi_open(&v),
            }
        }
    }

    /// Build the part from tex2ldraw's hand-over and open its files.
    fn bi_open(&mut self, meta: &Value) {
        let Some(obj) = meta["files"]["obj"].as_str() else {
            self.bi.error = Some("tex2ldraw's answer named no mesh file".into());
            return;
        };
        let text = match std::fs::read_to_string(obj) {
            Ok(t) => t,
            Err(e) => {
                self.bi.error = Some(format!("Could not read {obj}: {e}"));
                return;
            }
        };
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
        };
        let mut note = self.open_obj_part(&text, info, None);
        if let Some(l) = meta["ldraw_part"].as_str() {
            note.push_str(&format!(" LDraw already has this mould as {l}.dat."));
        }
        self.set_status(note.clone());
        self.bi.note = Some(note);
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
        let info = PartInfo { name: format!("{name}.dat"), title: name.to_string(), author: self.settings.author_line(), extra: vec![format!("0 // Base mesh from {file}")] };
        let note = self.open_obj_part(text, info, transform);
        self.set_status(note);
    }

    fn bi_import(&mut self, element: Option<String>, design: String, ctx: &egui::Context) {
        if !self.ensure_import_folder() {
            return;
        }
        let key = element.clone().unwrap_or_else(|| design.clone());
        let out = std::env::temp_dir().join("ldraw-part-studio-import").join(&key);
        let mut args = vec!["export".to_string(), "--out".to_string(), out.display().to_string()];
        match element {
            Some(e) => args.extend(["--element".to_string(), e]),
            None => args.extend(["--design".to_string(), design]),
        }
        self.bi.note = None;
        self.bi.error = None;
        self.bi_run(Job::Export(key), args, ctx);
    }

    /// File > Make a print in tex2ldraw: show the prints of the open part's
    /// mould in tex2ldraw, in the window already open or a new one. Without
    /// tex2ldraw, the import window offers to download it.
    pub(super) fn print_in_tex2ldraw(&mut self) {
        let query = super::t2l::search_for(&self.text, &self.file_name());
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

    /// A picture ("element:<id>" or "set:<sku>") in a `size` box; asked for
    /// the first time a row on screen shows it.
    fn bi_picture(&mut self, ui: &mut egui::Ui, key: &str, size: egui::Vec2) {
        let ctx = ui.ctx().clone();
        if !key.ends_with(':') && !self.bi.pics.contains_key(key) && !self.bi.wanted.iter().any(|k| k == key) {
            self.bi.wanted.push(key.to_string());
        }
        if let Some(Pic::File(p)) = self.bi.pics.get(key) {
            let pic = load_texture(&ctx, p).map_or(Pic::None, Pic::Tex);
            self.bi.pics.insert(key.to_string(), pic);
        }
        let (r, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        match self.bi.pics.get(key) {
            Some(Pic::Tex(t)) => {
                let ts = t.resolution_vec2();
                let k = (size.x / ts.x).min(size.y / ts.y);
                let rect = egui::Rect::from_center_size(r.center(), ts * k);
                ui.painter().image(t.id(), rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
            }
            _ => {
                ui.painter().rect_filled(r, 3.0, ui.visuals().faint_bg_color);
            }
        }
    }

    pub(super) fn import_dialog(&mut self, ctx: &egui::Context) {
        if !self.bi.open {
            return;
        }
        if self.bi.found.is_none() {
            self.bi.found = Some(find_command(&self.settings.tex2ldraw_command).is_some());
            if uses_download(&self.settings.tex2ldraw_command) && super::t2l::due_for_check() {
                let (tx, rx) = channel();
                let ctx = ctx.clone();
                std::thread::spawn(move || {
                    let _ = tx.send(super::t2l::latest());
                    ctx.request_repaint();
                });
                self.bi.checking = Some(rx);
            }
        }
        self.bi_download_tick();
        if self.bi.found == Some(true) {
            self.bi_poll(ctx);
            self.bi_index_tick(ctx);
            self.bi_search();
            self.bi_ask_pictures(ctx);
        }
        let mut open = true;
        egui::Window::new("Import from LEGO instructions")
            .open(&mut open)
            .default_size([880.0, 600.0])
            .resizable(true)
            .collapsible(false)
            .show(ctx, |ui| self.import_ui(ui, ctx));
        self.bi.open = open;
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

    /// A download under way: what it is, how far, and Cancel.
    fn download_ui(&mut self, ui: &mut egui::Ui) {
        let Some(d) = &self.bi.download else { return };
        let done = d.done.load(std::sync::atomic::Ordering::Relaxed) as f32;
        ui.horizontal(|ui| match &d.release {
            Some(r) if r.size > 0 => {
                let mb = |b: f32| b / 1_000_000.0;
                ui.add(
                    egui::ProgressBar::new(done / r.size as f32)
                        .desired_width(320.0)
                        .text(format!("Downloading tex2ldraw {}: {:.0} of {:.0} MB", r.version, mb(done), mb(r.size as f32))),
                );
                if ui.button("Cancel").clicked() {
                    d.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            }
            _ => {
                ui.spinner();
                ui.label("Asking GitHub for the latest tex2ldraw...");
            }
        });
    }

    /// No tex2ldraw on this computer: say what it is and offer to download it.
    fn missing_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.add_space(8.0);
        ui.heading("This needs tex2ldraw");
        ui.label(
            "tex2ldraw is a free app by the same author that reads LEGO's Building Instructions. \
             Part Studio asks it for the parts and sets to search, and for the mesh of the part you pick. \
             It isn't on this computer yet.",
        );
        ui.add_space(6.0);
        if let Some(why) = super::t2l::unsupported() {
            ui.colored_label(ui.visuals().warn_fg_color, why);
        } else if self.bi.download.is_some() {
            self.download_ui(ui);
        } else {
            ui.horizontal(|ui| {
                if ui.button("Download tex2ldraw").on_hover_text("The latest release from GitHub, about 150 MB, kept in Part Studio's settings folder").clicked() {
                    self.bi.error = None;
                    self.bi.download = Some(super::t2l::start_download(ctx));
                }
                ui.hyperlink_to("Its download page", super::t2l::PAGE);
            });
        }
        ui.add_space(6.0);
        ui.label(
            egui::RichText::new(
                "Installed it already? Put it in Applications (macOS) or set its command in Settings > General > Import from LEGO instructions.",
            )
            .small()
            .weak(),
        );
        if ui.small_button("Look again").clicked() {
            self.bi.found = None;
        }
        if let Some(e) = self.bi.error.clone() {
            ui.colored_label(ui.visuals().error_fg_color, e);
        }
    }

    fn import_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if self.bi.found == Some(false) {
            self.missing_ui(ui, ctx);
            return;
        }
        if self.bi.download.is_some() {
            self.download_ui(ui);
        } else if let Some(r) = self.bi.update.clone() {
            ui.horizontal(|ui| {
                let have = super::t2l::downloaded_version().unwrap_or_default();
                ui.label(format!("tex2ldraw {} is out (you have {have}).", r.version));
                if ui.button("Update").clicked() {
                    self.bi.download = Some(super::t2l::start_download(ctx));
                }
                if ui.small_button("Not now").clicked() {
                    self.bi.update = None;
                }
            });
        }
        ui.horizontal(|ui| {
            let before = self.bi.mode;
            ui.selectable_value(&mut self.bi.mode, Mode::Parts, "Parts");
            ui.selectable_value(&mut self.bi.mode, Mode::Sets, "Sets");
            if self.bi.mode != before {
                self.bi.elements.clear();
                self.bi.picked = None;
            }
            let hint = match self.bi.mode {
                Mode::Parts => "Part number, name, print or set",
                Mode::Sets => "Set number or name",
            };
            // searched as you type: the index is in memory
            ui.add(egui::TextEdit::singleline(&mut self.bi.query).hint_text(hint).desired_width(320.0));
            if !self.bi.query.is_empty() && ui.small_button("✖").on_hover_text("Clear").clicked() {
                self.bi.query.clear();
            }
            if self.bi.mode == Mode::Parts {
                ui.checkbox(&mut self.bi.only_missing, "Only moulds LDraw lacks");
            }
            if self.bi.jobs.iter().any(|(j, _)| matches!(j, Job::Export(_))) {
                ui.spinner();
            }
        });
        ui.horizontal(|ui| {
            let small = |t: String| egui::RichText::new(t).small().weak();
            match &self.bi.index {
                Some(ix) => {
                    ui.label(small(format!(
                        "{} results · index of {} moulds, {} elements, {} sets, made {}",
                        self.bi.results.len(),
                        ix.moulds.len(),
                        ix.elements.len(),
                        ix.sets.len(),
                        age(ix.made)
                    )));
                }
                None if self.bi.loading.is_some() => {
                    ui.label(small("Reading the index...".into()));
                }
                None => {
                    ui.label(small("No index yet.".into()));
                }
            }
            if self.bi_busy(|j| *j == Job::Index) {
                ui.spinner();
                ui.label(small("tex2ldraw is updating the index (about half a minute)".into()));
            } else if ui.small_button("Update index").on_hover_text("Have tex2ldraw write the index again, with the sets it has crawled since").clicked() {
                self.bi.renewed = false;
                self.bi_renew_index(ctx);
            }
        });
        if let Some(e) = self.bi.error.clone() {
            ui.colored_label(ui.visuals().error_fg_color, e);
        }
        if let Some(n) = self.bi.note.clone() {
            ui.label(egui::RichText::new(n).strong());
        }
        ui.separator();
        // two lists side by side, each running top to bottom in its own scroller
        let h = ui.available_height().max(200.0);
        ui.columns(2, |cols| {
            cols[0].set_min_height(h);
            self.results_ui(&mut cols[0], h);
            cols[1].set_min_height(h);
            egui::ScrollArea::vertical()
                .id_salt("bi-elements")
                .max_height(h)
                .auto_shrink([false, false])
                .show(&mut cols[1], |ui| self.elements_ui(ui, ctx));
        });
    }

    fn results_ui(&mut self, ui: &mut egui::Ui, height: f32) {
        if self.bi.results.is_empty() {
            let msg = if self.bi.index.is_none() { "Waiting for the index..." } else { "Nothing found." };
            ui.label(egui::RichText::new(msg).weak());
            return;
        }
        let rows: Vec<Value> = self
            .bi
            .results
            .iter()
            .filter(|r| !(self.bi.mode == Mode::Parts && self.bi.only_missing && !r["ldraw"].is_null()))
            .cloned()
            .collect();
        if rows.is_empty() {
            ui.label(egui::RichText::new("Nothing found.").weak());
            return;
        }
        let sets = self.bi.mode == Mode::Sets;
        let pic = if sets { egui::vec2(96.0, 48.0) } else { egui::vec2(48.0, 48.0) };
        let row_h = 56.0;
        egui::ScrollArea::vertical().id_salt("bi-results").max_height(height).auto_shrink([false, false]).show_rows(
            ui,
            row_h,
            rows.len(),
            |ui, range| {
                for r in &rows[range] {
                    let (key, title, sub, pic_key) = if sets {
                        let sku = s(r, "sku");
                        let more = [s(r, "year"), s(r, "theme")].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ");
                        (sku.clone(), format!("{sku}  {}", s(r, "name")), more, format!("set:{sku}"))
                    } else {
                        let lib = match r["ldraw"].as_str() {
                            Some(l) => format!("in LDraw as {l}"),
                            None => "not in LDraw".to_string(),
                        };
                        let name = s(r, "name");
                        (
                            s(r, "mould"),
                            format!("{}  {}", s(r, "mould"), if name.is_empty() { "(no name)".into() } else { name }),
                            format!("{lib} · {} elements, {} printed · {} sets", s(r, "elements"), s(r, "printed"), s(r, "sets")),
                            format!("element:{}", s(r, "element")),
                        )
                    };
                    let picked = self.bi.picked.as_deref() == Some(key.as_str());
                    let missing = !sets && r["ldraw"].is_null();
                    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), row_h), egui::Sense::click());
                    if picked || resp.hovered() {
                        let c = if picked { ui.visuals().selection.bg_fill } else { ui.visuals().widgets.hovered.weak_bg_fill };
                        ui.painter().rect_filled(rect, 4.0, c);
                    }
                    let mut row = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink(4.0)).layout(egui::Layout::left_to_right(egui::Align::Center)));
                    self.bi_picture(&mut row, &pic_key, pic);
                    row.vertical(|ui| {
                        ui.add(egui::Label::new(egui::RichText::new(title).strong()).truncate().selectable(false));
                        let sub = egui::RichText::new(sub).small();
                        let sub = if missing { sub.color(ui.visuals().warn_fg_color) } else { sub.weak() };
                        ui.add(egui::Label::new(sub).truncate().selectable(false));
                    });
                    if resp.clicked() {
                        self.bi_pick(&key);
                    }
                }
            },
        );
    }

    fn elements_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(picked) = self.bi.picked.clone() else {
            ui.label(egui::RichText::new("Pick a part or a set to see its elements.").weak());
            return;
        };
        if self.bi.elements.is_empty() {
            ui.label(egui::RichText::new("Fetching its elements...").weak());
            return;
        }
        if self.bi.mode == Mode::Parts {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(format!("Mould {picked}")).strong());
                let busy = self.bi_busy(|j| *j == Job::Export(picked.clone()));
                if ui.add_enabled(!busy, egui::Button::new("Import mould")).on_hover_text("The shape in colour 16, without an element's colours").clicked() {
                    self.bi_import(None, picked.clone(), ctx);
                }
            });
            ui.separator();
        }
        let els = self.bi.elements.clone();
        for e in &els {
            let id = s(e, "element");
            let design = s(e, "design");
            ui.horizontal(|ui| {
                self.bi_picture(ui, &format!("element:{id}"), egui::vec2(56.0, 56.0));
                ui.vertical(|ui| {
                    let name = s(e, "name");
                    ui.add(egui::Label::new(egui::RichText::new(if name.is_empty() { format!("Design {design}") } else { name }).strong()).truncate());
                    let mut bits = vec![if id.is_empty() { "no element id".into() } else { format!("element {id}") }, format!("design {design}")];
                    let colour = s(e, "color");
                    if !colour.is_empty() {
                        bits.push(colour);
                    }
                    if e["decorated"].as_bool() == Some(true) {
                        bits.push("printed (the print stays in tex2ldraw)".into());
                    }
                    ui.label(egui::RichText::new(bits.join(" · ")).small().weak());
                    let key = if id.is_empty() { design.clone() } else { id.clone() };
                    let busy = self.bi_busy(|j| *j == Job::Export(key.clone()));
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(!busy && !id.is_empty(), egui::Button::new("Import base mesh"))
                            .on_hover_text("The mould with this element's moulded colours, as a new part with a subpart per colour")
                            .clicked()
                        {
                            self.bi_import(Some(id.clone()), design.clone(), ctx);
                        }
                        if busy {
                            ui.spinner();
                            ui.label(egui::RichText::new("Fetching from LEGO...").small());
                        }
                    });
                });
            });
            ui.separator();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{find_command, setting_args, spawn, split_args};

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
        let rx = spawn("", vec!["search".into(), "112021".into(), "--limit".into(), "3".into()], &ctx);
        let v = rx.recv_timeout(std::time::Duration::from_secs(120)).expect("no answer").expect("tex2ldraw failed");
        assert_eq!(v[0]["mould"], "112021");
        assert!(v[0]["ldraw"].is_null());
    }
}
