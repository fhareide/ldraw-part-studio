//! Open files as tabs, and subfiles edited in the context of their part.
//!
//! The file being edited lives in the `App` fields as before (`text`, `doc`,
//! `history`, ...). Every other open file is parked in its tab as a
//! [`Stash`]; switching tabs swaps the two.
//!
//! A subfile opened from a part (Ctrl+click its name) remembers the part's
//! tab (`root`) and the name the part uses for it (`ref_name`). While it is
//! being edited the 3D view draws the whole part around one copy of it, and
//! every open file of the same part is used instead of its copy on disk, so
//! the part, the subfile and all its copies stay in step before anything is
//! saved.

use super::*;
use crate::viewport::Camera;
use ldps_core::library::locate;
use ldps_core::mesh::Focus;
use ldps_core::model::{Kind, normalize_name};
use std::collections::HashSet;
use std::path::Path;

/// Everything the editor keeps per file, for a file that is open but not the
/// one being edited.
pub(super) struct Stash {
    pub path: Option<PathBuf>,
    pub text: String,
    pub saved_text: String,
    pub eol: Eol,
    pub doc: Document,
    sel: Selection,
    pub history: History,
    cursor_line: usize,
    camera: Option<Camera>,
    cursor3d: [f64; 3],
}

pub(super) struct Tab {
    pub id: u64,
    /// A subfile opened from a part: the tab of the part at the top...
    pub root: Option<u64>,
    /// ... and the name the part uses for it (`s/3001s01.dat`).
    pub ref_name: Option<String>,
    /// Which copy of the subfile the 3D view is drawn around: an index into
    /// `Mesh::instances`, or else the first copy from `root_line` of the part.
    pub instance: Option<usize>,
    pub root_line: Option<u32>,
    /// Or the copy placed exactly here (set when editing in place).
    pub instance_xf: Option<ldps_core::mesh::Affine>,
    /// A library file: the user has to unlock it before editing.
    pub locked: bool,
    /// Set for every tab except the one being edited.
    pub stash: Option<Box<Stash>>,
    /// Subfiles unfolded in this file's text.
    pub inline: Vec<super::inline::Fold>,
    /// Lines hidden while working (H), known by their text; never saved.
    pub hidden: HashSet<String>,
    /// A subfile open only to be edited in its part's text (unfolded, or
    /// edited in place): not in the tab strip until opened on purpose.
    pub in_background: bool,
    /// Drawn on its own, without the part around it (opened by Ctrl+click).
    pub alone: bool,
}

pub(super) struct Tabs {
    pub list: Vec<Tab>,
    pub active: usize,
    next_id: u64,
}

impl Default for Tabs {
    fn default() -> Self {
        Tabs { list: vec![Tab::new(0)], active: 0, next_id: 1 }
    }
}

impl Tab {
    pub(super) fn new(id: u64) -> Tab {
        Tab {
            id,
            root: None,
            ref_name: None,
            instance: None,
            root_line: None,
            instance_xf: None,
            locked: false,
            stash: None,
            inline: Vec::new(),
            hidden: HashSet::new(),
            in_background: false,
            alone: false,
        }
    }
}

impl Tabs {
    pub fn current(&self) -> &Tab {
        &self.list[self.active]
    }

    pub fn current_mut(&mut self) -> &mut Tab {
        &mut self.list[self.active]
    }

    /// The tab at the top of the current tab's tree (itself for a part).
    pub fn tree_id(&self) -> u64 {
        let t = self.current();
        t.root.unwrap_or(t.id)
    }

    pub fn index_of(&self, id: u64) -> Option<usize> {
        self.list.iter().position(|t| t.id == id)
    }
}

/// The folder reference names are relative to: the file's folder, or for
/// a subfile (`s/x.dat`) the folder above it.
pub(super) fn base_dir(path: Option<&Path>, ref_name: Option<&str>) -> Option<PathBuf> {
    let mut dir = path?.parent()?.to_path_buf();
    for _ in 0..ref_name.map_or(0, |n| n.matches('/').count()) {
        dir = dir.parent()?.to_path_buf();
    }
    Some(dir)
}

/// Read an LDraw file as editor text (with `\n`) and its line ending.
pub(super) fn read_ldraw(path: &Path) -> std::io::Result<(String, Eol)> {
    let doc = Document::from_bytes(&ldps_core::files::read(path)?);
    let text = doc.lines.iter().map(|l| l.raw.as_str()).collect::<Vec<_>>().join("\n") + if doc.final_newline { "\n" } else { "" };
    Ok((text, doc.eol))
}

pub(super) fn same_file(a: &Path, b: &Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(x), Ok(y)) if x == y)
}

fn file_title(path: Option<&Path>) -> String {
    path.and_then(|p| p.file_name()).map_or("untitled.dat".into(), |n| n.to_string_lossy().to_string())
}

impl App {
    fn stash(&mut self) -> Box<Stash> {
        Box::new(Stash {
            path: self.path.take(),
            text: std::mem::take(&mut self.text),
            saved_text: std::mem::take(&mut self.saved_text),
            eol: self.eol,
            doc: std::mem::replace(&mut self.doc, Document::parse("")),
            sel: std::mem::take(&mut self.sel),
            history: std::mem::take(&mut self.history),
            cursor_line: self.cursor_line,
            camera: Some(self.viewport.camera),
            cursor3d: std::mem::take(&mut self.cursor3d),
        })
    }

    fn unstash(&mut self, s: Box<Stash>) {
        let s = *s;
        self.path = s.path;
        self.text = s.text;
        self.saved_text = s.saved_text;
        self.eol = s.eol;
        self.doc = s.doc;
        self.sel = s.sel;
        self.history = s.history;
        self.cursor_line = s.cursor_line;
        self.cursor3d = s.cursor3d;
        self.panes.prims.shape.centre = s.cursor3d;
        self.last_text = self.text.clone();
        self.last_cursor = None;
        self.inline_focus = None;
        self.highlight_cache = None;
        self.jump = Some((self.cursor_line, self.cursor_line, false));
        match s.camera {
            // The field of view is a setting, not the tab's.
            Some(c) => self.viewport.camera = crate::viewport::Camera { fov_y: self.viewport.camera.fov_y, ..c },
            None => self.viewport.reframe(),
        }
        self.rebuild();
    }

    /// Switch to another tab.
    pub(super) fn activate(&mut self, i: usize) {
        if i == self.tabs.active || i >= self.tabs.list.len() {
            return;
        }
        self.finish_grab(false);
        self.tools.draw.reset();
        // Switching tabs shows the file's own text (editing in place sets
        // this again after switching).
        self.inline_host = None;
        let s = self.stash();
        self.tabs.current_mut().stash = Some(s);
        self.tabs.active = i;
        let s = self.tabs.list[i].stash.take().expect("inactive tabs are stashed");
        self.unstash(s);
    }

    fn push_tab(&mut self, tab: Tab, path: Option<PathBuf>, text: String, eol: Eol) -> usize {
        let at = self.push_tab_behind(tab, path, text, eol);
        self.activate(at);
        at
    }

    /// Add a tab without switching to it.
    pub(super) fn push_tab_behind(&mut self, mut tab: Tab, path: Option<PathBuf>, text: String, eol: Eol) -> usize {
        tab.stash = Some(Box::new(Stash {
            path,
            saved_text: text.clone(),
            doc: Document::parse(&text),
            text,
            eol,
            sel: Selection::default(),
            history: History::default(),
            cursor_line: 0,
            camera: None,
            cursor3d: [0.0; 3],
        }));
        // Subfiles go right after the tabs of their part.
        let at = match tab.root {
            Some(r) => {
                let last = self.tabs.list.iter().rposition(|t| t.id == r || t.root == Some(r));
                last.map_or(self.tabs.list.len(), |k| k + 1)
            }
            None => self.tabs.list.len(),
        };
        self.tabs.list.insert(at, tab);
        if at <= self.tabs.active {
            self.tabs.active += 1;
        }
        at
    }

    pub(super) fn new_tab_id(&mut self) -> u64 {
        self.tabs.next_id += 1;
        self.tabs.next_id - 1
    }

    /// Whether the tab is an untouched new part that a file may replace.
    fn is_blank(&self, i: usize) -> bool {
        let fresh = |path: &Option<PathBuf>, text: &str, saved: &str, hist: &History| path.is_none() && text == saved && !hist.can_undo();
        if i == self.tabs.active {
            fresh(&self.path, &self.text, &self.saved_text, &self.history)
        } else {
            self.tabs.list[i].stash.as_ref().is_some_and(|s| fresh(&s.path, &s.text, &s.saved_text, &s.history))
        }
    }

    pub(super) fn tab_path(&self, i: usize) -> Option<&Path> {
        if i == self.tabs.active { self.path.as_deref() } else { self.tabs.list[i].stash.as_ref()?.path.as_deref() }
    }

    pub(super) fn tab_dirty(&self, i: usize) -> bool {
        if i == self.tabs.active { self.dirty() } else { self.tabs.list[i].stash.as_ref().is_some_and(|s| s.text != s.saved_text) }
    }

    pub(super) fn tab_title(&self, i: usize) -> String {
        let t = &self.tabs.list[i];
        t.ref_name.clone().filter(|_| t.root.is_some()).unwrap_or_else(|| file_title(self.tab_path(i)))
    }

    /// The part the current subfile is drawn in, if any.
    pub(super) fn context_title(&self) -> Option<String> {
        let root = self.tabs.index_of(self.tabs.current().root?)?;
        Some(self.tab_title(root))
    }

    pub(super) fn new_tab(&mut self) {
        let id = self.new_tab_id();
        let text = new_part(&self.settings);
        self.push_tab(Tab::new(id), None, text, Eol::CrLf);
    }

    /// Open a file in a tab: the tab it is already open in, the current tab
    /// if that is an untouched new part, or a new one.
    pub(super) fn open_in_tab(&mut self, path: PathBuf) {
        if let Some(i) = (0..self.tabs.list.len()).find(|&i| self.tab_path(i).is_some_and(|p| same_file(p, &path))) {
            self.activate(i);
            return;
        }
        if self.is_blank(self.tabs.active) {
            self.open(path);
            return;
        }
        match read_ldraw(&path) {
            Ok((text, eol)) => {
                let id = self.new_tab_id();
                self.push_tab(Tab::new(id), Some(path.clone()), text, eol);
                self.settings.add_recent(path.clone());
                let _ = self.settings.save();
                self.set_status(format!("Opened {}", path.display()));
            }
            Err(e) => self.set_status(format!("Could not open {}: {e}", path.display())),
        }
    }

    /// Open a new, unsaved subfile as a tab drawn inside the current part.
    /// `name` is how the part refers to it (`s\3001s01.dat`), `path` where
    /// it will be saved.
    pub(super) fn new_subfile_tab(&mut self, name: &str, path: PathBuf, text: String, root_line: Option<u32>) {
        let tree = self.tabs.tree_id();
        let id = self.new_tab_id();
        let tab = Tab { root: Some(tree), ref_name: Some(normalize_name(name)), root_line, ..Tab::new(id) };
        self.push_tab(tab, Some(path), text, Eol::CrLf);
        // Not on disk yet: unsaved until the user saves it.
        self.saved_text = String::new();
    }

    /// Open a new part and its subparts, none saved yet: the first file is
    /// the part, the rest are subfiles drawn inside it. Each is (reference
    /// name, path it will be saved at, text).
    pub(super) fn open_built_files(&mut self, files: Vec<(String, PathBuf, String)>) {
        let mut it = files.into_iter();
        let Some((_, path, text)) = it.next() else { return };
        let id = self.new_tab_id();
        let main = self.push_tab(Tab::new(id), Some(path), text, Eol::CrLf);
        self.saved_text = String::new();
        for (name, path, text) in it {
            self.new_subfile_tab(&name, path, text, None);
        }
        let main = self.tabs.index_of(id).unwrap_or(main);
        self.activate(main);
        self.rebuild();
    }

    /// An unused subpart name next to the root part: `s\<part>s01.dat`, and
    /// the path it will be saved at.
    pub(super) fn free_subpart_name(&self) -> Option<(String, PathBuf)> {
        let root = self.tabs.index_of(self.tabs.tree_id()).unwrap_or(self.tabs.active);
        let part = self.tab_path(root)?.to_path_buf();
        let stem = part.file_stem()?.to_string_lossy().to_string();
        let dir = part.parent()?.join("s");
        (1..100).find_map(|n| {
            let file = format!("{stem}s{n:02}.dat");
            let path = dir.join(&file);
            let name = format!("s\\{file}");
            let open = self.tabs.list.iter().any(|t| t.ref_name.as_deref() == Some(normalize_name(&name).as_str()));
            (!path.exists() && !open).then_some((name, path))
        })
    }

    /// The file the part at the top of this tab's tree refers to by `name`,
    /// and whether it is a library file. One found nowhere may be open in a
    /// tab from somewhere else.
    pub(super) fn locate_subfile(&self, name: &str) -> Option<(PathBuf, bool)> {
        let root = self.tabs.index_of(self.tabs.tree_id()).unwrap_or(self.tabs.active);
        let base = base_dir(self.tab_path(root), None);
        if let Some(l) = locate(self.library.as_deref(), base.as_deref(), name) {
            return Some((l.path, !l.own));
        }
        let i = (0..self.tabs.list.len()).find(|&i| i != root && self.tab_ref_name(i).as_deref() == Some(name))?;
        Some((self.tab_path(i)?.to_path_buf(), self.tabs.list[i].locked))
    }

    /// The name a part refers to an open file by (normalised): the one it was
    /// opened with, or from its path, with the folder for `s/`, `48/` and `8/`.
    pub(super) fn tab_ref_name(&self, i: usize) -> Option<String> {
        if let Some(n) = &self.tabs.list[i].ref_name {
            return Some(normalize_name(n));
        }
        let path = self.tab_path(i)?;
        let file = normalize_name(&path.file_name()?.to_string_lossy());
        let dir = path.parent().and_then(Path::file_name).map(|d| normalize_name(&d.to_string_lossy()));
        Some(match dir.as_deref() {
            Some(d @ ("s" | "48" | "8")) => format!("{d}/{file}"),
            _ => file,
        })
    }

    /// A subfile opened from a part and now saved as `path`: under another
    /// name the part does not use it, so the tab becomes a file of its own,
    /// and the part draws the file it refers to again.
    pub(super) fn leave_part_if_renamed(&mut self, path: &Path) {
        let t = self.tabs.current_mut();
        let Some(name) = t.ref_name.clone().filter(|_| t.root.is_some()) else { return };
        let file = normalize_name(&file_title(Some(path)));
        if name.rsplit('/').next() == Some(file.as_str()) {
            return;
        }
        (t.root, t.ref_name, t.root_line) = (None, None, None);
        (t.instance, t.instance_xf) = (None, None);
        (t.in_background, t.alone) = (false, false);
        // Subfiles unfolded in it are drawn with it from now on.
        let (id, folds) = (t.id, t.inline.clone());
        for f in folds {
            if let Some(i) = self.tabs.index_of(f.tab) {
                (self.tabs.list[i].root, self.tabs.list[i].root_line) = (Some(id), Some(f.line as u32));
            }
        }
        self.set_status(format!("Saved {}: the part still uses {name}", path.display()));
    }

    /// The text of a subfile the current file refers to: an open tab first,
    /// then the file on disk.
    pub(super) fn subfile_document(&self, file: &str) -> Option<Document> {
        let name = normalize_name(file);
        if let Some(t) = self.tabs.list.iter().find(|t| t.ref_name.as_deref() == Some(name.as_str())) {
            return Some(match &t.stash {
                Some(s) => s.doc.clone(),
                None => self.doc.clone(),
            });
        }
        let (path, _) = self.locate_subfile(&name)?;
        if let Some(i) = (0..self.tabs.list.len()).find(|&i| self.tab_path(i) == Some(path.as_path())) {
            return Some(self.tabs.list[i].stash.as_ref().map_or_else(|| self.doc.clone(), |s| s.doc.clone()));
        }
        read_ldraw(&path).ok().map(|(t, _)| Document::parse(&t))
    }

    /// Close the current tab (the caller has asked about unsaved changes).
    pub(super) fn close_tab(&mut self) {
        shell::clear_autosave(self.path.as_deref());
        if self.tabs.list.len() == 1 {
            let t = self.tabs.current_mut();
            *t = Tab::new(t.id);
            self.new_file();
            return;
        }
        let i = self.tabs.active;
        let id = self.tabs.list[i].id;
        let next = if i + 1 < self.tabs.list.len() { i + 1 } else { i - 1 };
        self.activate(next);
        self.tabs.list.remove(i);
        if self.tabs.active > i {
            self.tabs.active -= 1;
        }
        // Its subfiles stay open, on their own; those open only to be
        // edited in its text go with it, unless they have changes.
        let mut orphaned = false;
        let active = self.tabs.list[self.tabs.active].id;
        let dirty: Vec<bool> = (0..self.tabs.list.len()).map(|k| self.tab_dirty(k)).collect();
        let mut k = 0;
        self.tabs.list.retain(|t| {
            k += 1;
            !(t.root == Some(id) && t.in_background && !dirty[k - 1] && t.id != active)
        });
        self.tabs.active = self.tabs.index_of(active).unwrap_or(0);
        for t in &mut self.tabs.list {
            if t.root == Some(id) {
                t.root = None;
                t.in_background = false;
                orphaned |= t.stash.is_none();
            }
        }
        // The closed file's copy on disk is what the other tabs see now.
        self.cache.clear();
        if orphaned {
            self.tabs.current_mut().instance = None;
            self.tabs.current_mut().instance_xf = None;
        }
        self.rebuild();
    }

    pub(super) fn cycle_tab(&mut self, step: isize) {
        let n = self.tabs.list.len() as isize;
        // The tabs in the strip only.
        let mut i = self.tabs.active as isize;
        for _ in 0..n {
            i = (i + step).rem_euclid(n);
            if !self.tabs.list[i as usize].in_background {
                break;
            }
        }
        self.activate(i as usize);
    }

    /// Open the subfile referenced on a line of the current file, in the
    /// context of the part at the top of this tab's tree.
    pub(super) fn open_subfile(&mut self, line: usize) {
        let Some(Kind::Ref(r)) = self.doc.lines.get(line).map(|l| &l.kind) else {
            self.set_status("Not a subfile line (type 1)");
            return;
        };
        let name = normalize_name(&r.file);
        let tree = self.tabs.tree_id();
        let root_line = match self.tabs.current().root {
            None => Some(line as u32),
            Some(_) => self.tabs.current().root_line,
        };
        let embedded = self.doc.lines.iter().any(|l| matches!(l.kind.meta(), Some(("FILE", n)) if normalize_name(n) == name));
        if embedded {
            self.set_status(format!("{name} is inside this file: scroll to its 0 FILE line"));
            return;
        }
        let Some((path, locked)) = self.locate_subfile(&name) else {
            self.set_status(format!("{name} was not found next to the part or in a library"));
            return;
        };
        // Already open (on its own or from this part): use that tab, shown
        // in the strip now that it was opened on purpose.
        if let Some(i) = (0..self.tabs.list.len()).find(|&i| self.tab_path(i).is_some_and(|p| same_file(p, &path))) {
            self.tabs.list[i].in_background = false;
            if self.tabs.list[i].id != tree {
                let t = &mut self.tabs.list[i];
                t.root = Some(tree);
                t.ref_name = Some(name);
                t.instance = None;
                t.instance_xf = None;
                t.root_line = root_line;
            }
            if i == self.tabs.active {
                self.rebuild();
            } else {
                self.activate(i);
            }
            return;
        }
        match read_ldraw(&path) {
            Ok((text, eol)) => {
                let id = self.new_tab_id();
                let tab = Tab { root: Some(tree), ref_name: Some(name.clone()), root_line, locked, ..Tab::new(id) };
                self.push_tab(tab, Some(path), text, eol);
                self.set_status(if locked {
                    format!("{name} is a library file: unlock it to edit")
                } else {
                    format!("Editing {name} inside its part")
                });
            }
            Err(e) => self.set_status(format!("Could not open {}: {e}", path.display())),
        }
    }

    /// Edit in place: switch to the file a piece of the 3D view belongs to
    /// (an owner of the mesh), keeping the camera where it is.
    pub(super) fn edit_owner(&mut self, k: u32) {
        let Some(o) = self.mesh.owners.get(k as usize).cloned() else { return };
        let camera = self.viewport.camera;
        match o.file {
            // The part at the top of this tree.
            None => {
                if let Some(i) = self.tabs.current().root.and_then(|r| self.tabs.index_of(r)) {
                    self.activate(i);
                }
            }
            Some(name) => self.open_in_place(&name, o.root_line, o.xf),
        }
        self.viewport.keep_camera(camera);
        self.set_status(format!("Editing {}", self.tab_title(self.tabs.active)));
    }

    /// Open a subfile of this tree's part, drawn around the copy placed at `xf`.
    fn open_in_place(&mut self, name: &str, root_line: Option<u32>, xf: ldps_core::mesh::Affine) {
        let tree = self.tabs.tree_id();
        let local = self.locate_subfile(name).filter(|(_, locked)| !locked).map(|(p, _)| p);
        let found = (0..self.tabs.list.len()).find(|&i| {
            let t = &self.tabs.list[i];
            (t.root == Some(tree) && t.ref_name.as_deref() == Some(name))
                || local.as_ref().is_some_and(|l| self.tab_path(i).is_some_and(|p| same_file(p, l)))
        });
        let place = |t: &mut Tab| {
            t.root = Some(tree);
            t.ref_name = Some(name.to_string());
            t.instance = None;
            t.instance_xf = Some(xf);
            t.root_line = root_line;
            t.alone = false;
        };
        if let Some(i) = found {
            place(&mut self.tabs.list[i]);
            if i == self.tabs.active {
                self.rebuild();
            } else {
                self.activate(i);
            }
            return;
        }
        let Some(path) = local else {
            self.set_status(format!("{name} is not open and not one of your own files"));
            return;
        };
        match read_ldraw(&path) {
            Ok((text, eol)) => {
                let mut tab = Tab::new(self.new_tab_id());
                place(&mut tab);
                self.push_tab(tab, Some(path), text, eol);
            }
            Err(e) => self.set_status(format!("Could not open {}: {e}", path.display())),
        }
    }

    /// Draw around the next or previous copy of the subfile.
    pub(super) fn cycle_instance(&mut self, step: isize) {
        let n = self.mesh.instances.len() as isize;
        let Some(cur) = self.mesh.active_instance else { return };
        if n < 2 {
            return;
        }
        self.tabs.current_mut().instance = Some((cur as isize + step).rem_euclid(n) as usize);
        self.tabs.current_mut().instance_xf = None;
        self.rebuild();
        self.viewport.reframe();
    }

    /// The files the 3D view draws with instead of their copies on disk, the
    /// part to draw (when the current file is a subfile shown in context),
    /// and the folder references are relative to.
    pub(super) fn build_mesh(&mut self, base: Option<PathBuf>) -> Mesh {
        let tree = self.tabs.tree_id();
        let cur = self.tabs.current();
        let mut open: HashMap<String, &Document> = HashMap::new();
        for (i, t) in self.tabs.list.iter().enumerate() {
            if i != self.tabs.active
                && t.root == Some(tree)
                && let (Some(n), Some(s)) = (&t.ref_name, &t.stash)
            {
                open.insert(n.clone(), &s.doc);
            }
        }
        if let (Some(_), Some(n)) = (cur.root, &cur.ref_name) {
            open.insert(n.clone(), &self.doc);
        }
        // A file open on its own is drawn too when it is found nowhere on disk
        // (not saved yet, or kept somewhere else).
        let root_idx = self.tabs.index_of(tree).unwrap_or(self.tabs.active);
        let tree_base = base_dir(self.tab_path(root_idx), None);
        for (i, t) in self.tabs.list.iter().enumerate() {
            if i != self.tabs.active
                && i != root_idx
                && t.root != Some(tree)
                && let (Some(n), Some(s)) = (self.tab_ref_name(i), &t.stash)
                && !open.contains_key(&n)
                && locate(self.library.as_deref(), tree_base.as_deref(), &n).is_none()
            {
                open.insert(n, &s.doc);
            }
        }
        let root = cur
            .root
            .filter(|_| self.viewport.options.context && !cur.alone)
            .and_then(|id| self.tabs.list.iter().find(|t| t.id == id))
            .and_then(|t| t.stash.as_deref());
        let focus =
            root.and(cur.ref_name.clone()).map(|name| Focus { name, index: cur.instance, root_line: cur.root_line, xf: cur.instance_xf });
        let root_base = root.and_then(|s| base_dir(s.path.as_deref(), None));
        let mut builder = MeshBuilder {
            library: self.library.as_deref(),
            colours: &self.colours,
            base_dir: root_base.as_deref().or(base.as_deref()),
            main_colour: Colour::Code(self.main_colour),
            cache: &mut self.cache,
            open: Some(&open),
            focus,
        };
        if let Some(root) = root {
            let mesh = builder.build(&root.doc);
            if mesh.active_instance.is_some() {
                return mesh;
            }
        }
        // On its own (or the part no longer uses it).
        builder.focus = None;
        builder.base_dir = base.as_deref();
        builder.build(&self.doc)
    }

    /// The tab strip above the text editor.
    pub(super) fn tab_strip(&mut self, ui: &mut egui::Ui) {
        let mut activate = None;
        let mut close = None;
        let mut new = false;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let closable = self.tabs.list.iter().filter(|t| !t.in_background).count() > 1;
            // A subfile edited only in its part's text has no tab of its own:
            // the part's tab shows as the open one.
            let cur = self.tabs.current();
            let shown_active = if cur.in_background { cur.root.and_then(|r| self.tabs.index_of(r)) } else { Some(self.tabs.active) };
            for i in 0..self.tabs.list.len() {
                let t = &self.tabs.list[i];
                if t.in_background {
                    continue;
                }
                let mut label = self.tab_title(i);
                if t.locked {
                    label.push_str(" (library)");
                }
                if self.tab_dirty(i) {
                    label.push_str(" *");
                }
                let tip = self.tab_path(i).map_or("Not saved yet".into(), |p| p.display().to_string());
                let (clicked, closed) = file_tab(ui, Some(i) == shown_active, t.root.is_some(), &label, closable, &tip);
                if clicked {
                    activate = Some(i);
                }
                if closed {
                    close = Some(i);
                }
            }
            let plus = egui::Button::new(egui::RichText::new("+").size(16.0)).frame(false).min_size(egui::vec2(24.0, 22.0));
            new = ui.add(plus).on_hover_text("New part (Ctrl+N)").clicked();
        });
        if new {
            self.new_tab();
        }
        if self.tabs.current().locked {
            ui.horizontal(|ui| {
                ui.colored_label(ui.visuals().warn_fg_color, "A file from the LDraw library: changes would change your library.");
                if ui.button("Edit anyway").clicked() {
                    self.tabs.current_mut().locked = false;
                }
            });
        }
        if let Some(i) = activate {
            self.activate(i);
        }
        if let Some(i) = close {
            self.activate(i);
            self.queue(Action::CloseTab);
        }
    }

    /// The bar at the top of the 3D view while a subfile is drawn inside its
    /// part: floating over the view, so the view does not move when it comes
    /// and goes.
    pub(super) fn context_strip(&mut self, ui: &egui::Ui, view: egui::Rect) {
        let Some(part) = self.context_title() else { return };
        if self.mesh.active_instance.is_none() && !(self.viewport.options.context && !self.tabs.current().alone) {
            return;
        }
        let name = self.tab_title(self.tabs.active);
        let fill = ui.visuals().panel_fill.gamma_multiply(0.9);
        let stroke = egui::Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color.gamma_multiply(0.6));
        egui::Area::new(egui::Id::unique("ldps-context-strip"))
            .pivot(egui::Align2::CENTER_TOP)
            .fixed_pos(view.center_top() + egui::vec2(0.0, 6.0))
            .constrain_to(view)
            .show(ui.ctx(), |ui| {
                egui::Frame::new().fill(fill).stroke(stroke).corner_radius(6).inner_margin(egui::Margin::symmetric(8, 3)).show(ui, |ui| {
                    self.context_strip_row(ui, &name, &part);
                });
            });
    }

    fn context_strip_row(&mut self, ui: &mut egui::Ui, name: &str, part: &str) {
        ui.horizontal(|ui| {
            if let Some(k) = self.mesh.active_instance {
                ui.label(egui::RichText::new(format!("{name} in {part}")).strong());
                let n = self.mesh.instances.len();
                if n > 1 {
                    if ui.small_button("<").on_hover_text("Previous copy").clicked() {
                        self.cycle_instance(-1);
                    }
                    ui.label(format!("copy {} of {n}", k + 1));
                    if ui.small_button(">").on_hover_text("Next copy").clicked() {
                        self.cycle_instance(1);
                    }
                }
                if self.mesh.instances[k].xf.det() < 0.0 {
                    ui.label(egui::RichText::new("mirrored").weak());
                }
            } else if self.viewport.options.context {
                ui.label(egui::RichText::new(format!("{part} does not use {name}")).weak());
            }
        });
    }
}

/// One file tab: its name and, inside the same tab, a close cross shown on
/// the open tab and the one under the mouse (room is kept for it on every
/// tab, so tabs do not move). A subfile's tab has a bar at its left.
/// Returns (clicked, close asked for: the cross or a middle-click).
fn file_tab(ui: &mut egui::Ui, active: bool, sub: bool, label: &str, closable: bool, tip: &str) -> (bool, bool) {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let v = ui.visuals().clone();
    let colour = if active { v.strong_text_color() } else { v.text_color() };
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, colour);
    let (pad, cross) = (10.0, if closable { 16.0 } else { 0.0 });
    let lead = if sub { 8.0 } else { 0.0 };
    let size = egui::vec2(lead + pad + galley.size().x + if closable { 6.0 + cross } else { 0.0 } + pad, 24.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let hovered = resp.hovered() || ui.rect_contains_pointer(rect);
    let fill = if active {
        v.selection.bg_fill
    } else if hovered {
        v.widgets.hovered.weak_bg_fill
    } else {
        v.widgets.inactive.weak_bg_fill
    };
    ui.painter().rect_filled(rect, 5.0, fill);
    if sub {
        let bar = egui::Rect::from_min_size(rect.left_top() + egui::vec2(5.0, 5.0), egui::vec2(2.0, rect.height() - 10.0));
        ui.painter().rect_filled(bar, 1.0, colour.gamma_multiply(0.6));
    }
    ui.painter().galley(egui::pos2(rect.left() + lead + pad, rect.center().y - galley.size().y / 2.0), galley, colour);
    let mut close = resp.middle_clicked();
    if closable && (active || hovered) {
        let c = egui::Rect::from_center_size(egui::pos2(rect.right() - pad - cross / 2.0, rect.center().y), egui::vec2(cross, cross));
        let b = ui.interact(c, resp.id.with("close"), egui::Sense::click());
        if b.hovered() {
            ui.painter().rect_filled(c, 3.0, v.widgets.hovered.bg_fill);
        }
        let x = c.shrink(4.5);
        let stroke = egui::Stroke::new(1.4, if b.hovered() { v.strong_text_color() } else { colour.gamma_multiply(0.7) });
        ui.painter().line_segment([x.left_top(), x.right_bottom()], stroke);
        ui.painter().line_segment([x.right_top(), x.left_bottom()], stroke);
        close |= b.on_hover_text("Close (Ctrl+W)").clicked();
    }
    let clicked = resp.on_hover_text(tip).clicked() && !close;
    (clicked, close)
}
