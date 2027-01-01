//! The application: one LDraw file, shown as text and in 3D, kept in sync.
//!
//! The text is the only document state. Every change re-parses it,
//! re-checks it and rebuilds the mesh (subfiles stay cached). Everything the
//! user can do is an [`Action`], run from menus, the tool bars, the command
//! palette or a shortcut, and every edit is one undo step.
//!
//! The window is a menu bar, a tool bar, a status bar and dockable panels
//! (see [`crate::dock`]). Settings, the layout and recent files are saved in
//! the user's config folder.

mod bi_import;
mod obj_import;
mod clipboard;
mod complete;
mod bi_index;
mod bi_pics;
mod bi_window;
mod t2l;
mod unofficial;
pub mod update;
mod construct;
mod disk;
mod draw;
mod findprims;
mod geo;
mod hide;
mod textbar;
mod header;
mod occlude;
mod panes;
mod add;
mod agent;
mod cursor;
mod measure;
mod menus;
mod merge;
mod modeling;
mod prims;
mod review;
mod problem_view;
mod problems;
mod inline;
mod inner;
mod liblist;
pub mod render;
mod select;
mod selection_ui;
mod settings_ui;
mod shell;
mod snap;
mod tabs;
mod tools;
#[cfg(test)]
mod ui_tests;
mod viewheader;
mod xform;

use crate::actions::{Action, Keymap};
use crate::dock::{Dock, Pane, Workspace};
use crate::history::History;
use crate::settings::{PartAround, Settings, Theme, config_dir};
use crate::viewport::{StdView, Viewport};
use eframe::egui;
use ldps_core::check::apply_fixes;
use ldps_core::colours::Colours;
use ldps_core::library::{find_library, library_file, library_root};
use ldps_core::mesh::{Mesh, MeshBuilder, SubfileCache};
use ldps_core::model::{Colour, Eol};
use ldps_core::round::round_document;
use ldps_core::{CheckConfig, Context, Document, Issue, Library, Precision, Severity, check};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tools::{EditMode, Selection, ToolState};

/// What to do once the user has answered "save changes?".
#[derive(Clone, Debug)]
enum AfterSave {
    /// Read the file again into the current tab.
    Reload(PathBuf),
    CloseTab,
    Quit,
}

/// The text box's last galley and what it was made for: version, (dark, x y z group colours),
/// font size, marks key and the window of lines laid out for real.
type InlineKey = (u64, u64, Vec<inline::Fold>, Vec<bool>);
type HighlightCache = (u64, (bool, bool), f32, u64, (usize, usize), Arc<egui::Galley>);

pub struct App {
    // Document
    path: Option<PathBuf>,
    text: String,
    saved_text: String,
    eol: Eol,
    doc: Document,
    issues: Vec<Issue>,
    marks: HashMap<usize, Severity>,
    mesh: Mesh,
    /// Editing a subfile in context: its other copies in the part, as mesh
    /// owners, and the placement of each in mesh coordinates.
    copies: Vec<(u32, ldps_core::mesh::Affine)>,
    /// Edit in place, and how the part around a subfile is drawn, as they
    /// were when the mesh was last placed.
    placed_as: (bool, PartAround),
    /// The text cursor is in an unfolded subfile: its tab, and the lines of
    /// it the cursor is on.
    inline_focus: Option<(u64, Vec<usize>)>,
    /// Editing in place: the part's tab whose text shows the subfile being
    /// edited (see `inline.rs`).
    inline_host: Option<u64>,
    /// The editor's text with the unfolded subfiles in it, and what it was made from.
    inline_cache: Option<(InlineKey, inline::View)>,
    /// The lines of this file hidden while working (see `hide.rs`).
    hidden_idx: rustc_hash::FxHashSet<usize>,
    /// Find and replace over the text.
    find: textbar::FindState,
    /// Characters to select in the text next frame (a find match, a caret).
    text_select: Option<(usize, usize)>,
    /// A row of the shown text to scroll to next frame.
    scroll_row: Option<usize>,
    /// Collapse the text's selection to its caret next frame.
    text_deselect: bool,
    /// File > Import from LEGO instructions.
    bi: bi_import::ImportState,
    /// File > Import OBJ: the mesh waiting for its units and up axis.
    obj_import: Option<obj_import::ObjImport>,
    review: review::ReviewState,
    /// The layout of the mode not shown, kept while switching back and forth.
    other_dock: Option<Dock>,
    /// The link that makes this the one running copy (`single.rs`).
    instance: Option<crate::single::Instance>,
    version: u64,
    build_ms: f64,

    // Library and checking
    library: Option<Arc<Library>>,
    /// The settings the library was opened from.
    library_from: (Option<PathBuf>, Vec<String>),
    colours: Colours,
    cache: SubfileCache,
    config: CheckConfig,
    main_colour: u32,

    // Editing
    sel: Selection,
    /// The 3D cursor (per tab, not saved).
    cursor3d: [f64; 3],
    tools: ToolState,
    geo: geo::GeoState,
    history: History,
    /// The text after the last rebuild, to record typing for undo.
    last_text: String,
    /// The editor cursor range last frame, to notice when it moves.
    last_cursor: Option<(usize, usize)>,
    cursor_line: usize,
    /// Select this line range in the editor; `true` also moves keyboard focus there.
    jump: Option<(usize, usize, bool)>,
    /// The 3D view's clipboard: text a paste key brought, and whether a
    /// Paste from a menu is waiting for the clipboard.
    paste: clipboard::Paste,
    highlight_cache: Option<HighlightCache>,

    // Shell
    render_state: Option<egui_wgpu::RenderState>,
    viewport: Viewport,
    dock: Dock,
    settings: Settings,
    keymap: Keymap,
    /// Commands chosen this frame, run once drawing is done.
    queued: Vec<Action>,
    /// The window fills the screen.
    full_screen: bool,
    status: String,
    /// AI agents in the window, through the live link (`agent.rs`).
    agent: agent::AgentState,
    status_time: Instant,
    shell: shell::ShellState,
    settings_ui: settings_ui::SettingsUi,
    panes: panes::PaneState,
    confirm: Option<AfterSave>,
    allow_close: bool,
    last_title: String,
    last_autosave: Instant,
    tabs: tabs::Tabs,
    /// Files changed on disk by other programs (`disk.rs`).
    disk: disk::DiskState,
    updates: update::UpdateState,
}

fn new_part(s: &Settings) -> String {
    format!(
        "0 Untitled part\n0 Name: untitled.dat\n0 Author: {}\n0 !LDRAW_ORG Unofficial_Part\n0 !LICENSE {}\n\n0 BFC CERTIFY CCW\n\n",
        s.author_line(),
        s.default_license
    )
}

fn open_library(s: &Settings) -> Option<Arc<Library>> {
    let others: Vec<PathBuf> = s.other_libraries.iter().map(|p| p.trim()).filter(|p| !p.is_empty()).map(PathBuf::from).chain(unofficial::downloaded()).collect();
    Library::open_with(&open_library_root(s)?, &others).ok().map(Arc::new)
}

/// Why there is no library, for the status line and the Library pane.
fn no_library(s: &Settings) -> String {
    let set = "set it in Settings > Library and import";
    match open_library_root(s).map(|r| library_root(&r, true)) {
        Some(Err(e)) => format!("No LDraw library: {e}; {set}"),
        _ => format!("No LDraw library found: {set}"),
    }
}

fn keymap_path() -> PathBuf {
    config_dir().join("keymap.ron")
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, files: Vec<PathBuf>, allow_agents: bool, instance: Option<crate::single::Instance>) -> App {
        let settings = Settings::load();
        let keymap: Keymap = std::fs::read_to_string(keymap_path()).ok().and_then(|t| ron::from_str(&t).ok()).unwrap_or_default();
        let library = open_library(&settings);
        settings_ui::install_fonts(&cc.egui_ctx);
        let dock = Dock::load(settings.workspace);
        let mut app = App::bare(settings, keymap, library, dock, cc.wgpu_render_state.clone());
        let names: Vec<&str> = app.menus().into_iter().map(|m| m.0).collect();
        crate::mac_menu::install(&names);
        app.apply_settings(&cc.egui_ctx);
        let reopen = app.settings.open_file.clone().filter(|p| app.settings.reopen_last_file && !disk::is_model(p));
        match files.first().cloned().or(reopen.filter(|p| ldps_core::files::is_file(p))) {
            Some(p) => app.open(p),
            None => app.new_file(),
        }
        for p in files.into_iter().skip(1) {
            app.open_in_tab(p);
        }
        crate::single::set_context(&cc.egui_ctx);
        app.instance = instance;
        app.shell.recovery = shell::find_autosaves();
        app.agent.by_flag = allow_agents;
        let agents = app.settings.allow_agents || allow_agents;
        app.set_live(&cc.egui_ctx, agents);
        let lib = match &app.library {
            Some(l) => format!("Library: {} ({} files)", library_file(&l.root).display(), l.len()),
            None => no_library(&app.settings),
        };
        app.set_status(lib);
        app.update_at_start(&cc.egui_ctx);
        app
    }

    /// The app with no file and no window: what `new` starts from (and tests use).
    fn bare(
        settings: Settings,
        keymap: Keymap,
        library: Option<Arc<Library>>,
        dock: Dock,
        render_state: Option<egui_wgpu::RenderState>,
    ) -> App {
        let colours = library.as_ref().map(|l| l.colours.clone()).unwrap_or_default();
        App {
            path: None,
            text: String::new(),
            saved_text: String::new(),
            eol: Eol::CrLf,
            doc: Document::parse(""),
            issues: vec![],
            marks: HashMap::new(),
            mesh: Mesh::default(),
            copies: Vec::new(),
            placed_as: (true, PartAround::default()),
            inline_focus: None,
            inline_host: None,
            inline_cache: None,
            hidden_idx: Default::default(),
            find: Default::default(),
            text_select: None,
            scroll_row: None,
            text_deselect: false,
            bi: Default::default(),
            obj_import: None,
            review: Default::default(),
            other_dock: None,
            instance: None,
            updates: Default::default(),
            version: 0,
            build_ms: 0.0,
            library_from: (open_library_root(&settings), settings.other_libraries.clone()),
            library,
            colours,
            cache: SubfileCache::default(),
            config: CheckConfig::default(),
            main_colour: 16,
            sel: Selection::default(),
            cursor3d: [0.0; 3],
            tools: ToolState::default(),
            geo: geo::GeoState::default(),
            history: History::default(),
            last_text: String::new(),
            last_cursor: None,
            cursor_line: 0,
            jump: None,
            paste: clipboard::Paste::default(),
            highlight_cache: None,
            render_state,
            viewport: Viewport::default(),
            dock,
            settings,
            keymap,
            queued: vec![],
            full_screen: false,
            status: String::new(),
            agent: Default::default(),
            status_time: Instant::now(),
            shell: shell::ShellState::default(),
            settings_ui: settings_ui::SettingsUi::default(),
            panes: panes::PaneState::default(),
            confirm: None,
            allow_close: false,
            last_title: String::new(),
            last_autosave: Instant::now(),
            tabs: tabs::Tabs::default(),
            disk: Default::default(),
        }
    }

    fn set_status(&mut self, s: impl Into<String>) {
        self.status = s.into();
        self.status_time = Instant::now();
    }

    fn queue(&mut self, a: Action) {
        self.queued.push(a);
    }

    fn dirty(&self) -> bool {
        self.text != self.saved_text
    }

    fn file_name(&self) -> String {
        self.path.as_ref().and_then(|p| p.file_name()).map_or("untitled.dat".into(), |n| n.to_string_lossy().to_string())
    }

    /// The folder this file's references are relative to.
    fn base_dir(&self) -> Option<PathBuf> {
        tabs::base_dir(self.path.as_deref(), self.tabs.current().ref_name.as_deref())
    }

    // ------------------------------------------------------------ settings

    /// Make the app match the settings (also used live while editing them).
    fn apply_settings(&mut self, ctx: &egui::Context) {
        let s = self.settings.clone();
        self.set_live(ctx, s.allow_agents || self.agent.by_flag);
        match s.theme {
            Theme::Dark => ctx.set_theme(egui::ThemePreference::Dark),
            Theme::Light => ctx.set_theme(egui::ThemePreference::Light),
            Theme::System => ctx.set_theme(egui::ThemePreference::System),
        }
        let accent = egui::Color32::from_rgb(s.accent[0], s.accent[1], s.accent[2]);
        for theme in [egui::Theme::Dark, egui::Theme::Light] {
            ctx.style_mut_of(theme, |st| {
                st.visuals.selection.bg_fill = accent.gamma_multiply(0.55);
                st.visuals.selection.stroke.color = accent;
                st.visuals.hyperlink_color = accent;
                // Room around things: egui's defaults are tight.
                st.spacing.interact_size.y = 24.0;
                st.spacing.item_spacing = egui::vec2(8.0, 6.0);
                st.spacing.button_padding = egui::vec2(10.0, 4.0);
                st.spacing.window_margin = egui::Margin::same(14);
                st.spacing.menu_margin = egui::Margin::same(8);
                st.spacing.menu_spacing = 4.0;
            });
        }
        ctx.set_zoom_factor(s.ui_scale.clamp(0.5, 2.5));
        self.apply_view_settings();
        self.apply_other_settings();
    }

    /// The settings that change how the 3D view draws (also for `render`).
    fn apply_view_settings(&mut self) {
        let s = &self.settings;
        let o = &mut self.viewport.options;
        o.edges = s.show_edges;
        o.conds = s.show_conds;
        o.bfc = s.show_bfc;
        o.bfc_back = s.show_bfc_back;
        o.axes = s.show_axes;
        o.face_wires = s.show_face_wires;
        self.viewport.camera.fov_y = (s.fov_deg as f64).to_radians();
        o.line_width = s.line_width;
        o.cond_width = s.cond_width;
        self.tools.move_adjacent = s.move_adjacent;
        o.ortho_views = s.ortho_views;
        o.free_orbit = s.free_orbit;
        o.cond_own_colour = s.cond_own_colour;
        o.cond_colour = s.cond_colour;
        o.edge_own_colour = s.edge_own_colour;
        o.edge_colour = s.edge_colour;
        o.floor = s.show_floor;
        o.background_dark = s.background_dark;
        o.background_light = s.background_light;
        o.middle_orbit = s.mouse == crate::settings::MouseScheme::MiddleOrbit;
        o.zoom_to_mouse = s.zoom_to_mouse;
        o.invert_zoom = s.invert_zoom;
    }

    fn apply_other_settings(&mut self) {
        let s = self.settings.clone();
        self.tools.pick_radius = s.pick_radius;
        self.tools.marker_size = s.vertex_marker_size;
        self.tools.grid = s.grid_step;
        self.geo.edger.hard_deg = s.edger_hard_deg;
        self.geo.edger.flat_deg = s.edger_flat_deg;
        self.geo.edger.match_dist = s.edger_match.clamp(0.0001, 0.1);
        self.geo.unify_tolerance = s.unify_tolerance;
        self.geo.rectifier.coplanar_deg = s.rectifier_flat_deg;

        let config = CheckConfig {
            precision: Precision { coords: s.coord_decimals, matrix: s.matrix_decimals },
            collinear_deg: s.collinear_deg,
            coplanar_warn_deg: s.coplanar_warn_deg,
            coplanar_error_deg: s.coplanar_error_deg,
            tjunctions: s.warn_tjunctions,
            author: s.author_line(),
            ..self.config.clone()
        };
        // One that could not be read may be there by now.
        let from = (open_library_root(&s), s.other_libraries.clone());
        let library_changed = from != self.library_from || (self.library.is_none() && from.0.is_some());
        // These change how the mesh is placed and drawn.
        let placing_changed = self.placed_as != (s.inline_edit, s.part_around);
        let rebuild = config != self.config || s.main_colour != self.main_colour || library_changed || placing_changed;
        self.config = config;
        self.main_colour = s.main_colour;
        if library_changed {
            self.library_from = from;
            self.open_library_again(&s);
        }
        if rebuild && !self.text.is_empty() {
            self.rebuild();
        }
    }

    fn open_library_again(&mut self, s: &Settings) {
        self.library = open_library(s);
        self.colours = self.library.as_ref().map(|l| l.colours.clone()).unwrap_or_default();
        self.cache.clear();
    }

    /// A library's files changed under the same settings.
    fn reload_library(&mut self) {
        self.open_library_again(&self.settings.clone());
        if !self.text.is_empty() {
            self.rebuild();
        }
    }

    fn save_settings(&mut self) {
        if let Err(e) = self.settings.save() {
            self.set_status(format!("Could not save settings: {e}"));
        }
        let km = ron::ser::to_string_pretty(&self.keymap, ron::ser::PrettyConfig::default());
        match km {
            Ok(t) if !self.keymap.overrides.is_empty() => {
                let _ = std::fs::create_dir_all(config_dir());
                let _ = std::fs::write(keymap_path(), t);
            }
            _ => {
                let _ = std::fs::remove_file(keymap_path());
            }
        }
    }

    // ------------------------------------------------------------ files

    fn new_file(&mut self) {
        self.path = None;
        self.eol = Eol::CrLf;
        self.set_text(new_part(&self.settings), true);
        self.viewport.reframe();
    }

    fn open(&mut self, path: PathBuf) {
        // The editor works with \n; the file's own line ending is restored on save.
        match tabs::read_ldraw(&path) {
            Ok((text, eol)) => {
                self.eol = eol;
                self.path = Some(path.clone());
                self.cache.clear();
                self.set_text(text, true);
                self.viewport.reframe();
                self.settings.add_recent(path.clone());
                self.remember_open();
                self.set_status(format!("Opened {}", path.display()));
            }
            Err(e) => self.set_status(format!("Could not open {}: {e}", path.display())),
        }
    }

    fn pick_file() -> Option<PathBuf> {
        rfd::FileDialog::new().add_filter("LDraw", &["dat", "ldr", "mpd"]).pick_file()
    }

    /// Save; returns whether the file was written.
    fn save(&mut self, save_as: bool) -> bool {
        let path = match (&self.path, save_as) {
            // A file inside a zip can only be saved somewhere else.
            (Some(p), false) if ldps_core::files::split(p).is_none() => Some(p.clone()),
            _ => rfd::FileDialog::new().add_filter("LDraw", &["dat", "ldr", "mpd"]).set_file_name(self.file_name()).save_file(),
        };
        path.is_some_and(|p| self.save_to(p))
    }

    /// The text with the file name of `path` on its `Name:` line (a folder
    /// such as `s\` stays): `None` when it is there already, when there is no
    /// such line, or in a file that holds several.
    fn text_named(&self, path: &std::path::Path) -> Option<String> {
        if !self.doc.embedded_files().is_empty() {
            return None;
        }
        let file = path.file_name()?.to_string_lossy();
        let (line, name) = ldps_core::header::Header::read(&self.doc).name?;
        let (folder, old) = name.trim().rfind(['\\', '/']).map_or(("", name.trim()), |i| name.trim().split_at(i + 1));
        if old == file {
            return None;
        }
        let mut doc = self.doc.clone();
        doc.apply(&[ldps_core::model::TextEdit::replace(line, format!("0 Name: {folder}{file}"))]);
        Some(doc.to_text())
    }

    /// Write the file to `path`, which becomes its place.
    fn save_to(&mut self, path: PathBuf) -> bool {
        // A new file name goes on the Name: line too, as an undo step.
        let moved = !self.path.as_deref().is_some_and(|p| tabs::same_file(p, &path));
        let in_library = self.library.as_deref().is_some_and(|l| l.entries().any(|(_, p)| p == path));
        let renamed = if moved && !in_library { self.text_named(&path) } else { None };
        let text = renamed.as_ref().unwrap_or(&self.text);
        let out = match self.eol {
            Eol::CrLf => text.replace('\n', "\r\n"),
            Eol::Lf => text.clone(),
        };
        match std::fs::write(&path, out) {
            Ok(()) => {
                if let Some(text) = renamed {
                    self.history.record(&self.text, "Name after Save as");
                    self.text = text;
                    self.last_text = self.text.clone();
                }
                self.saved_text = self.text.clone();
                self.set_status(format!("Saved {}", path.display()));
                // A library file saved somewhere else is the user's own copy.
                if moved && !in_library {
                    self.tabs.current_mut().locked = false;
                }
                if moved && self.path.is_some() {
                    self.leave_part_if_renamed(&path);
                }
                self.path = Some(path.clone());
                self.settings.add_recent(path);
                self.remember_open();
                shell::clear_autosave(self.path.as_deref());
                // Other tabs read this file from disk once it is closed.
                self.cache.clear();
                self.rebuild();
                true
            }
            Err(e) => {
                self.set_status(format!("Could not save: {e}"));
                false
            }
        }
    }

    /// Do `after`, first asking to save if there are unsaved changes.
    fn guard(&mut self, after: AfterSave) {
        // Quitting asks about every file with changes, one at a time.
        if matches!(after, AfterSave::Quit)
            && let Some(i) = (0..self.tabs.list.len()).find(|&i| self.tab_dirty(i))
        {
            self.activate(i);
        }
        if self.dirty() {
            self.confirm = Some(after);
        } else {
            self.finish(after);
        }
    }

    fn finish(&mut self, after: AfterSave) {
        match after {
            AfterSave::Reload(p) => self.open(p),
            AfterSave::CloseTab => self.close_tab(),
            AfterSave::Quit if (0..self.tabs.list.len()).any(|i| self.tab_dirty(i)) => self.guard(AfterSave::Quit),
            AfterSave::Quit => {
                self.allow_close = true;
                self.shell.close_now = true;
            }
        }
    }

    // ------------------------------------------------------------ text

    fn set_text(&mut self, text: String, as_saved: bool) {
        if as_saved {
            self.saved_text = text.clone();
            self.history.clear();
            self.sel = Selection::default();
            self.tools.grab = None;
        }
        self.text = text;
        self.rebuild();
        self.last_text = self.text.clone();
    }

    /// Replace the text as one undo step.
    fn commit(&mut self, text: String, label: &str) {
        if text == self.text {
            return;
        }
        if self.tabs.current().locked {
            self.set_status("This is a library file: choose Edit anyway above the text to change it");
            return;
        }
        if self.refuse_in_review() {
            return;
        }
        self.history.record(&self.text, label);
        self.text = text;
        self.rebuild();
        self.last_text = self.text.clone();
    }

    /// Review mode is for looking: nothing changes the file there.
    /// (From the settings: the dock is taken out while its panes draw.)
    pub(super) fn reviewing(&self) -> bool {
        self.settings.workspace == Workspace::Review
    }

    /// In Review mode, say so and return true: the caller changes nothing.
    pub(super) fn refuse_in_review(&mut self) -> bool {
        if self.reviewing() {
            self.set_status("Review mode is for looking: switch to Build (Ctrl+Alt+1) to edit");
        }
        self.reviewing()
    }

    pub(super) fn undo(&mut self) {
        if self.undo_inline(false) {
            return;
        }
        let hidden = self.tabs.current().hidden.clone();
        if let Some((text, label, was_hidden)) = self.history.undo_with(&self.text, &hidden) {
            self.restore_step(text, was_hidden);
            self.set_status(format!("Undo {label}"));
        }
    }

    fn redo(&mut self) {
        if self.undo_inline(true) {
            return;
        }
        let hidden = self.tabs.current().hidden.clone();
        if let Some((text, label, was_hidden)) = self.history.redo_with(&self.text, &hidden) {
            self.restore_step(text, was_hidden);
            self.set_status(format!("Redo {label}"));
        }
    }

    /// Go back to a step's text and, for a hide step, its hidden lines.
    fn restore_step(&mut self, text: String, hidden: Option<std::collections::HashSet<String>>) {
        if self.refuse_in_review() {
            return;
        }
        if let Some(h) = hidden {
            self.tabs.current_mut().hidden = h;
        }
        self.text = text;
        self.rebuild();
        self.last_text = self.text.clone();
    }

    /// Re-parse, re-check and rebuild the mesh from the text.
    fn rebuild(&mut self) {
        self.rebuild_with(true, None);
    }

    /// Rebuild from a document already made from the text (no parsing), and
    /// with `checks` false without running the checks: for each step of a
    /// move (they run once when it ends).
    pub(super) fn rebuild_from(&mut self, doc: Document, checks: bool) {
        self.rebuild_with(checks, Some(doc));
    }

    /// Rebuild from the text, leaving the checks for later.
    pub(super) fn rebuild_with_checks_later(&mut self) {
        self.rebuild_with(false, None);
    }

    /// Commit a document made by applying edits (one undo step), without
    /// parsing the text again.
    pub(super) fn commit_doc(&mut self, doc: Document, label: &str) {
        let text = doc.to_text();
        if text == self.text {
            return;
        }
        if self.tabs.current().locked {
            self.set_status("This is a library file: choose Edit anyway above the text to change it");
            return;
        }
        if self.refuse_in_review() {
            return;
        }
        self.history.record(&self.text, label);
        self.text = text;
        self.rebuild_from(doc, true);
        self.last_text = self.text.clone();
    }

    fn rebuild_with(&mut self, checks: bool, parsed: Option<Document>) {
        let t0 = Instant::now();
        #[cfg(test)]
        let lap = |name: &str, t: &mut Instant| {
            REBUILD_TIMES.with(|m| *m.borrow_mut().entry(name.to_string()).or_default() += t.elapsed().as_secs_f64() * 1000.0);
            *t = Instant::now();
        };
        #[cfg(not(test))]
        let lap = |_: &str, _: &mut Instant| {};
        let mut t = Instant::now();
        self.doc = match parsed {
            Some(d) => d,
            None => Document::parse_reusing(&self.text, &self.doc),
        };
        lap("parse", &mut t);
        let name = self.path.as_ref().map(|p| p.to_string_lossy().to_string());
        let base_dir = self.base_dir();
        // Subfiles open in tabs count as there, saved or not.
        let open: Vec<String> = (0..self.tabs.list.len())
            .filter(|&i| i != self.tabs.active)
            .filter_map(|i| self.tab_ref_name(i))
            .collect();
        let ctx = Context { file_name: name.as_deref(), base_dir: base_dir.as_deref(), library: self.library.as_deref(), open: &open };
        if checks {
            self.issues = check(&self.doc, &ctx, &self.config);
            lap("checks", &mut t);
        }
        self.find_hidden();
        self.mesh = self.build_mesh(base_dir);
        self.leave_out_hidden();
        lap("mesh", &mut t);
        if checks {
            // T-junctions need what the subfiles draw, so they come after the mesh.
            if self.config.tjunctions {
                let (points, lines) = self.tjunction_around();
                let around = ldps_core::tjunction::Around { points: &points, lines: &lines };
                self.issues.extend(ldps_core::tjunction::issues(&self.doc, around, self.building().coords));
                lap("t-junctions", &mut t);
            }
            // While building, they are one problem to see to at the end.
            if !self.reviewing() && self.building() != self.config.precision {
                ldps_core::check::sum_up_precision(&self.doc, &mut self.issues);
            }
            self.issues.sort_by_key(|i| (std::cmp::Reverse(i.severity), i.line));
            self.marks.clear();
            for i in &self.issues {
                if let Some(l) = i.line {
                    let m = self.marks.entry(l).or_insert(i.severity);
                    *m = (*m).max(i.severity);
                }
            }
        }
        self.place_in_scene();
        self.version += 1;
        let n = self.doc.lines.len();
        self.sel.lines.retain(|&l| l < n);
        if !self.sel.verts.is_empty() && self.tools.grab.is_none() {
            // Keep vertices that still exist: the file's own, or drawn by a subfile.
            let users = ldps_core::edit::vertex_users(&self.doc);
            let subs: std::collections::HashSet<_> = self.sub_vertices().iter().map(|(v, _)| *v).collect();
            self.sel.verts.retain(|v| users.contains_key(v) || subs.contains(v));
        }
        lap("selection", &mut t);
        self.build_ms = t0.elapsed().as_secs_f64() * 1000.0;
    }

    /// Editing in place, a subfile is drawn where its copy sits in the part
    /// (the camera keeps looking at the part); otherwise in its own
    /// coordinates.
    fn place_in_scene(&mut self) {
        let inline = self.settings.inline_edit;
        let xf = self.mesh.active_instance.filter(|_| inline).map(|k| self.mesh.instances[k].xf.0);
        self.viewport.model = match xf {
            Some(m) => glam::DMat4::from_cols_array(&[
                m[0], m[4], m[8], 0.0, m[1], m[5], m[9], 0.0, m[2], m[6], m[10], 0.0, m[3], m[7], m[11], 1.0,
            ]),
            None => glam::DMat4::IDENTITY,
        };
        self.placed_as = (inline, self.settings.part_around);
        self.viewport.options.fade_context = !self.settings.part_around.solid();
        // The other copies of the subfile being edited, so they can show
        // the selection and vertices too.
        self.copies.clear();
        if !self.part_shown() {
            return;
        }
        if let (Some(k), Some(i)) = (self.mesh.active_owner, self.mesh.active_instance)
            && let Some(back) = self.mesh.instances[i].xf.inverse()
        {
            let file = self.mesh.owners[k as usize].file.clone();
            for (j, o) in self.mesh.owners.iter().enumerate() {
                if j as u32 != k && file.is_some() && o.file == file {
                    self.copies.push((j as u32, back.mul(&o.xf)));
                }
            }
        }
    }

    fn apply_doc_change(&mut self, f: impl FnOnce(&mut Document) -> usize, what: &str) {
        if self.refuse_in_review() {
            return;
        }
        let mut doc = self.doc.clone();
        let n = f(&mut doc);
        if n > 0 {
            self.commit(doc.to_text(), what);
        }
        self.set_status(format!("{what}: {n} change(s)"));
    }

    fn fix_all(&mut self) {
        let mut total = 0;
        for _ in 0..5 {
            let issues = self.issues.clone();
            let mut doc = self.doc.clone();
            // Not the whole part's rounding, which is for when it is finished.
            let n = apply_fixes(&mut doc, &issues, |i| (i.severity > Severity::Info || i.code == "precision") && !i.is_precision_sum());
            if n == 0 {
                break;
            }
            total += n;
            self.commit(doc.to_text(), "Fix all");
        }
        self.set_status(format!("Fix all: {total} fix(es) applied"));
    }

    /// The decimals new numbers get while the part is built: never fewer than
    /// the finished part has.
    pub(super) fn building(&self) -> Precision {
        let (b, p) = (self.settings.build_decimals, self.config.precision);
        Precision { coords: b.max(p.coords), matrix: b.max(p.matrix) }
    }

    /// Round the whole file, for a part that is finished, as one undo step
    /// with the faces that collapse by it. Says how many problems that made.
    pub(super) fn round_all(&mut self, p: Precision) {
        if self.refuse_in_review() {
            return;
        }
        let edits = round_document(&self.doc, p);
        self.round_with(&edits, p, ldps_core::round::ALL_AXES);
    }

    /// Commit edits that round, as one undo step, and say whether they made
    /// new problems. The selected vertices follow.
    fn round_with(&mut self, edits: &[ldps_core::model::TextEdit], p: Precision, axes: ldps_core::round::Axes) {
        if edits.is_empty() {
            return self.set_status(format!("Round: already at {} decimals (matrices {})", p.coords, p.matrix));
        }
        let problems = |a: &App| a.issues.iter().filter(|i| i.severity > Severity::Info && i.code != "precision").count();
        let (before, version) = (problems(self), self.version);
        let verts: Vec<_> = self.sel.verts.iter().map(|v| ldps_core::round::round_vertex(v, p.coords, axes)).collect();
        let tidied = self.commit_moved(edits, "Round");
        if self.version == version {
            return; // Refused; the status says why.
        }
        self.follow_verts(verts, &tidied);
        self.drop_gone_verts(); // Few decimals can bring two together.
        let more = match problems(self).saturating_sub(before) {
            0 => "no new problems".to_string(),
            n => format!("{n} new problem(s), see the Problems panel"),
        };
        self.set_status(format!("Rounded {} line(s) to {} decimals{tidied}; {more}", edits.len(), p.coords));
    }

    /// Insert a line after the cursor (or the selection), as one undo step.
    fn insert_line(&mut self, text: String, label: &str) {
        let at = self.sel.lines.iter().next_back().map_or(self.doc.lines.len(), |l| l + 1).min(self.doc.lines.len());
        self.commit_edits(&[ldps_core::model::TextEdit::insert(at, text)], label);
        self.sel.lines = [at].into();
        self.jump = Some((at, at, false));
    }

    // ------------------------------------------------------------ commands

    fn enabled(&self, a: Action) -> bool {
        if self.reviewing() && a.edits() {
            return false;
        }
        let has_sel = !self.sel.lines.is_empty() || !self.sel.verts.is_empty();
        match a {
            Action::Undo => self.history.can_undo(),
            Action::Redo => self.history.can_redo(),
            Action::Reload | Action::RevealFile => self.path.is_some(),
            Action::NextTab | Action::PrevTab => self.tabs.list.len() > 1,
            Action::NextCopy => self.mesh.instances.len() > 1,
            Action::OpenSubfile => self.subfile_line().is_some(),
            Action::Delete
            | Action::Cut
            | Action::SelectConnected
            | Action::SelectLinkedColour
            | Action::SelectSameColour
            | Action::SelectSameType
            | Action::Move
            | Action::Rotate
            | Action::Scale
            | Action::Flip
            | Action::FlipEdge
            | Action::EdgesToConds
            | Action::CondsToEdges
            | Action::SnapToGrid
            | Action::MirrorX
            | Action::MirrorY
            | Action::MirrorZ
            | Action::Intersector
            | Action::SplitEdges
            | Action::Subdivide
            | Action::SmoothVertices
            | Action::Flatten
            | Action::MakeRound => has_sel,
            Action::Copy | Action::Duplicate | Action::FrameSelection | Action::TakeColour => has_sel || !self.sel.inner.is_empty(),
            Action::Merge | Action::MergeLast | Action::MergeAverage => self.sel.verts.len() >= 2,
            Action::MergeNearestVertex | Action::MergeNearestEdge | Action::MergeNearestEdgeSplit | Action::MergeNearestFace => {
                !self.sel.verts.is_empty()
            }
            _ => true,
        }
    }

    /// Whether a command is "checked", for toggles in menus.
    fn checked(&self, a: Action) -> Option<bool> {
        let o = &self.viewport.options;
        Some(match a {
            Action::ToggleEdges => o.edges,
            Action::ToggleConds => o.conds,
            Action::ToggleBfc => o.bfc,
            Action::ToggleBfcBack => o.bfc_back && !o.bfc,
            Action::ToggleFreeOrbit => o.free_orbit,
            Action::ToggleAxes => o.axes,
            Action::ToggleFloor => o.floor,
            Action::ToggleFaces => !o.faces,
            Action::ToggleMoveAdjacent => self.tools.move_adjacent,
            Action::ToggleOrtho => self.viewport.camera.ortho,
            Action::ToggleAllConds => o.all_conds,
            Action::ToggleLighting => o.lighting,
            Action::ToggleSmooth => o.smooth,
            Action::ToggleContext => self.settings.part_around != PartAround::Hidden,
            Action::ModePrimitives => self.tools.mode == EditMode::Primitives && self.tools.types == tools::ALL_TYPES,
            Action::ModeVertices => self.tools.mode == EditMode::Vertices,
            Action::ModeEdges => self.tools.mode == EditMode::Edges,
            Action::SelectLines => self.tools.selects(tools::T_LINES),
            Action::SelectConds => self.tools.selects(tools::T_CONDS),
            Action::SelectFaces => self.tools.selects(tools::T_FACES),
            Action::SelectSubfiles => self.tools.selects(tools::T_REFS),
            Action::ToggleFaceWires => o.face_wires,
            Action::ToggleVertexDots => self.settings.show_vertex_dots,
            Action::ToggleNearMisses => self.settings.show_near_misses,
            Action::ToggleStats => self.settings.show_stats,
            Action::ToggleSidebar => self.dock.is_front(Pane::Selection),
            Action::FullScreen => self.full_screen,
            Action::ToggleXray => self.settings.xray,
            Action::ToggleInline => self.settings.inline_edit,
            Action::ToggleSnap => self.settings.snap,
            Action::GizmoMove => self.tools.gizmo == Some(xform::Xform::Move),
            Action::ToggleDraw => self.tools.draw.on,
            Action::GizmoRotate => self.tools.gizmo == Some(xform::Xform::Rotate),
            Action::GizmoScale => self.tools.gizmo == Some(xform::Xform::Scale),
            Action::ShadeWireframe => !o.faces,
            Action::ShadeSolid => o.faces && o.lighting && !o.smooth,
            Action::ShadeSmooth => o.faces && o.lighting && o.smooth,
            Action::ShadeUnlit => o.faces && !o.lighting,
            _ => return None,
        })
    }

    fn run(&mut self, ctx: &egui::Context, a: Action) {
        if (self.tools.grab.is_some() || self.dragging_field()) && !matches!(a, Action::FrameAll | Action::FrameSelection) {
            return; // finish or cancel the move first
        }
        self.tidy_inner();
        if !self.enabled(a) {
            return;
        }
        // Picking a select mode leaves Draw.
        if matches!(
            a,
            Action::ModeVertices | Action::ModeEdges | Action::SelectFaces | Action::SelectSubfiles | Action::SelectLines | Action::SelectConds | Action::ModePrimitives
        ) {
            self.tools.draw.on = false;
            self.tools.draw.add = None;
            self.tools.draw.reset();
        }
        match a {
            Action::New => self.new_tab(),
            Action::Open => {
                if let Some(p) = Self::pick_file() {
                    self.open_in_tab(p);
                }
            }
            Action::Save => {
                // Save writes what the editor shows: the unfolded subfiles,
                // or the part hosting the subfile being edited.
                if self.save(false) {
                    self.save_unfolded();
                }
            }
            Action::SaveAs => {
                self.save(true);
            }
            Action::SaveAll => self.save_all(),
            Action::CloseTab => self.guard(AfterSave::CloseTab),
            Action::NextTab => self.cycle_tab(1),
            Action::PrevTab => self.cycle_tab(-1),
            Action::OpenSubfile => {
                if let Some(l) = self.subfile_line() {
                    self.open_subfile(l);
                }
            }
            Action::NextCopy => self.cycle_instance(1),
            Action::ToggleContext => {
                use PartAround::*;
                self.set_part_around(if self.settings.part_around == Hidden { Faded } else { Hidden });
            }
            Action::Reload => {
                if let Some(p) = self.path.clone() {
                    self.guard(AfterSave::Reload(p));
                }
            }
            Action::RevealFile => {
                if let Some(p) = &self.path {
                    shell::reveal(p);
                }
            }
            Action::Settings => self.settings_ui.open(&self.settings, &self.keymap),
            Action::Quit => self.guard(AfterSave::Quit),

            Action::Undo => self.undo(),
            Action::Redo => self.redo(),
            Action::Delete => self.delete_selection(),
            Action::Duplicate => self.duplicate_selection(),
            Action::Copy => self.copy_selection(ctx, false),
            Action::Cut => self.copy_selection(ctx, true),
            Action::Paste => self.paste_action(ctx),
            Action::Hide => self.hide_selection(false),
            Action::HideOthers => self.hide_selection(true),
            Action::ShowAll => self.show_all(),
            Action::ToggleComment => self.toggle_comment(),
            Action::SuggestFiles => self.ask_complete(ctx),
            Action::InsertReference => {
                self.dock.show(Pane::Text);
                self.insert_new_line(textbar::Insert::Reference);
            }
            Action::FindText => {
                self.dock.show(Pane::Text);
                self.open_find(false);
            }
            Action::ReplaceText => {
                self.dock.show(Pane::Text);
                self.open_find(true);
            }
            Action::MoveLinesUp => self.move_lines(true),
            Action::MoveLinesDown => self.move_lines(false),
            Action::SelectAll => self.select_all(),
            Action::SelectNone => self.sel = Selection::default(),
            Action::SelectInverse => self.select_inverse(),
            Action::SelectConnected => self.select_connected(),
            Action::SelectLinkedColour => self.select_linked_colour(),
            Action::Extrude => self.begin_extrude(false),
            Action::ExtrudeIndividual => self.begin_extrude(true),
            Action::Bevel => self.begin_bevel(false),
            Action::BevelVertices => self.begin_bevel(true),
            Action::SelectLinkedPick => self.tools.select.linked_pending = true,
            Action::SelectSimilarMenu => self.tools.select.similar_menu = self.tools.last_pointer,
            Action::SelectMore => self.select_op(select::SelOp::More),
            Action::SelectLess => self.select_op(select::SelOp::Less),
            Action::SelectLoops => self.select_op(select::SelOp::Loops),
            Action::SelectRings => self.select_op(select::SelOp::Rings),
            Action::SelectBoundary => self.select_op(select::SelOp::Boundary),
            Action::SelectSharp => self.select_op(select::SelOp::Sharp),
            Action::SelectNonManifold => self.select_op(select::SelOp::NonManifold),
            Action::SelectLoose => self.select_op(select::SelOp::Loose),
            Action::SelectTriangles => self.select_op(select::SelOp::Triangles),
            Action::SelectQuads => self.select_op(select::SelOp::Quads),
            Action::SelectChecker => self.select_op(select::SelOp::Checker),
            Action::SelectRandom => {
                self.tools.select.random_seed = self.tools.select.random_seed.wrapping_add(1);
                self.select_op(select::SelOp::Random)
            }
            Action::SimilarCoplanar => self.select_op(select::SelOp::Similar(ldps_core::topo::Similar::Coplanar)),
            Action::SimilarNormal => self.select_op(select::SelOp::Similar(ldps_core::topo::Similar::Normal)),
            Action::SimilarArea => self.select_op(select::SelOp::Similar(ldps_core::topo::Similar::Area)),
            Action::SimilarPerimeter => self.select_op(select::SelOp::Similar(ldps_core::topo::Similar::Perimeter)),
            Action::SimilarLength => self.select_op(select::SelOp::Similar(ldps_core::topo::Similar::Length)),
            Action::SimilarDirection => self.select_op(select::SelOp::Similar(ldps_core::topo::Similar::Direction)),
            Action::SelectSameColour => self.select_similar(true),
            Action::SelectSameType => self.select_similar(false),
            Action::TakeColour => self.take_colour(),
            Action::ToggleDraw => {
                self.tools.draw.on = !self.tools.draw.on || self.tools.draw.add.is_some();
                self.tools.draw.add = None;
                self.tools.draw.reset();
                self.status = if self.tools.draw.on {
                    "Draw (faces only): click from an open edge to add a face, elsewhere a triangle's corners; drag an edge to extrude; F fill, B bridge, Shift+click delete, Ctrl flips snapping, Esc leaves".into()
                } else {
                    "Left Draw".into()
                };
                if self.tools.draw.on {
                    self.draw_seed_from_selection();
                }
            }
            Action::DrawPlaneFromSelection => self.draw_plane_from_selection(),
            Action::ModePrimitives => {
                self.tools.mode = EditMode::Primitives;
                self.tools.types = tools::ALL_TYPES;
            }
            Action::ModeVertices => self.tools.mode = EditMode::Vertices,
            Action::ModeEdges => self.tools.mode = EditMode::Edges,
            Action::SelectLines => self.tools.select_only(tools::T_LINES),
            Action::SelectConds => self.tools.select_only(tools::T_CONDS),
            Action::SelectFaces => self.tools.select_only(tools::T_FACES),
            Action::SelectSubfiles => self.tools.select_only(tools::T_REFS),
            Action::ToggleFaceWires => {
                self.settings.show_face_wires ^= true;
                self.viewport.options.face_wires = self.settings.show_face_wires;
                self.save_settings();
            }
            Action::ToggleNearMisses => {
                self.settings.show_near_misses ^= true;
                self.save_settings();
            }
            Action::ToggleVertexDots => {
                self.settings.show_vertex_dots ^= true;
                self.save_settings();
            }
            Action::FullScreen => ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!self.full_screen)),
            Action::ToggleSidebar => {
                if self.dock.is_front(Pane::Selection) {
                    self.dock.hide_column(Pane::Selection);
                } else {
                    self.dock.show(Pane::Selection);
                }
            }
            Action::ToggleStats => {
                self.settings.show_stats ^= true;
                self.save_settings();
            }
            Action::ToggleInline => {
                let hosted = self.hosted();
                self.settings.inline_edit ^= true;
                self.save_settings();
                // Off while a subfile is edited in place: back to the part,
                // the subfile still unfolded in its text.
                if !self.settings.inline_edit
                    && let Some((i, _)) = hosted
                {
                    let camera = self.viewport.camera;
                    self.activate(i);
                    self.viewport.keep_camera(camera);
                }
                self.rebuild();
                self.set_status(if self.settings.inline_edit {
                    "Edit in place: click a subfile of your own to edit it inside the part"
                } else {
                    "Edit in place is off"
                });
            }
            Action::ToggleSnap => {
                self.settings.snap ^= true;
                self.save_settings();
                self.set_status(if self.settings.snap { "Snapping on: Ctrl turns it off while held" } else { "Snapping off: Ctrl turns it on while held" });
            }
            Action::ToggleXray => {
                self.settings.xray ^= true;
                self.save_settings();
                self.set_status(if self.settings.xray { "X-ray: picking goes through faces" } else { "Picking only what can be seen" });
            }
            Action::ShadeWireframe => self.viewport.options.faces = false,
            Action::ShadeSolid | Action::ShadeSmooth | Action::ShadeUnlit => {
                let o = &mut self.viewport.options;
                let smooth = a == Action::ShadeSmooth;
                o.faces = true;
                o.lighting = a != Action::ShadeUnlit;
                if a != Action::ShadeUnlit && o.smooth != smooth {
                    o.smooth = smooth;
                    self.version += 1; // normals are made with the mesh
                }
            }
            Action::CommandPalette => self.shell.palette_open(),

            Action::FrameAll => {
                self.viewport.reframe();
                self.version += 1;
            }
            Action::FrameSelection => {
                self.frame_chosen();
            }
            Action::FrameLines => {
                if self.frame_chosen() {
                    self.panes.show.push(crate::dock::Pane::View3D);
                    self.face_chosen(ctx.input(|i| i.time));
                }
            }
            Action::ViewFront => self.viewport.set_view(StdView::Front),
            Action::ViewBack => self.viewport.set_view(StdView::Back),
            Action::ViewLeft => self.viewport.set_view(StdView::Left),
            Action::ViewRight => self.viewport.set_view(StdView::Right),
            Action::ViewTop => self.viewport.set_view(StdView::Top),
            Action::ViewBottom => self.viewport.set_view(StdView::Bottom),
            Action::ViewIso => self.viewport.set_view(StdView::Iso),
            Action::ToggleEdges => {
                self.settings.show_edges ^= true;
                self.viewport.options.edges = self.settings.show_edges;
            }
            Action::ToggleConds => {
                self.settings.show_conds ^= true;
                self.viewport.options.conds = self.settings.show_conds;
            }
            // The two BFC views replace each other.
            Action::ToggleBfc => {
                self.settings.show_bfc ^= true;
                self.settings.show_bfc_back = false;
                self.apply_view_settings();
            }
            Action::ToggleBfcBack => {
                self.settings.show_bfc_back = !self.settings.show_bfc_back || self.settings.show_bfc;
                self.settings.show_bfc = false;
                self.apply_view_settings();
            }
            Action::ToggleAxes => {
                self.settings.show_axes ^= true;
                self.viewport.options.axes = self.settings.show_axes;
            }
            Action::ToggleFloor => {
                self.settings.show_floor ^= true;
                self.viewport.options.floor = self.settings.show_floor;
            }
            Action::ToggleFaces => self.viewport.options.faces ^= true,
            Action::ToggleOrtho => self.viewport.toggle_ortho(),
            Action::ToggleFreeOrbit => {
                self.settings.free_orbit ^= true;
                self.apply_view_settings();
                if !self.settings.free_orbit {
                    self.viewport.camera.up = None; // upright again
                }
                self.save_settings();
            }
            Action::ToggleMoveAdjacent => {
                self.tools.move_adjacent ^= true;
                self.settings.move_adjacent = self.tools.move_adjacent;
                self.save_settings();
            }
            Action::ToggleAllConds => self.viewport.options.all_conds ^= true,
            Action::ToggleLighting => self.viewport.options.lighting ^= true,
            Action::ToggleSmooth => {
                self.viewport.options.smooth ^= true;
                self.version += 1; // normals are made with the mesh
            }
            Action::ZoomIn | Action::ZoomOut | Action::ZoomReset => {
                let s = &mut self.settings.ui_scale;
                *s = match a {
                    Action::ZoomIn => (*s + 0.1).min(2.5),
                    Action::ZoomOut => (*s - 0.1).max(0.5),
                    _ => 1.0,
                };
                *s = (*s * 10.0).round() / 10.0;
                ctx.set_zoom_factor(*s);
                let _ = self.settings.save();
            }

            Action::Move => self.begin_transform(xform::Xform::Move),
            Action::Rotate => self.begin_transform(xform::Xform::Rotate),
            Action::Scale => self.begin_transform(xform::Xform::Scale),
            Action::GizmoMove => self.toggle_gizmo(xform::Xform::Move),
            Action::GizmoRotate => self.toggle_gizmo(xform::Xform::Rotate),
            Action::GizmoScale => self.toggle_gizmo(xform::Xform::Scale),
            Action::NextOrientation => {
                self.tools.orient = self.tools.orient.next();
                self.status = format!("Orientation: {}", self.tools.orient.label());
            }
            Action::AddMenu => self.tools.add_menu = Some(self.tools.last_pointer.unwrap_or_default()),
            Action::SnapMenu => self.tools.snap_menu = Some(self.tools.last_pointer.unwrap_or_default()),
            Action::CursorToSelected => self.cursor_to_selected(),
            Action::CursorToOrigin => self.cursor_to_origin(),
            Action::SelectionToCursor => self.selection_to_cursor(),
            Action::OriginToCursor => self.origin_to_cursor(),
            Action::AddVertex => self.begin_add(add::AddKind::Vertex),
            Action::AddLine => self.begin_add(add::AddKind::Line),
            Action::AddCond => self.begin_add(add::AddKind::Cond),
            Action::AddTriangle => self.begin_add(add::AddKind::Triangle),
            Action::AddQuad => self.begin_add(add::AddKind::Quad),
            Action::RemoveHelpers => self.remove_helpers(),
            Action::MergeMenu => self.tools.merge_menu = Some(self.tools.last_pointer.unwrap_or_default()),
            Action::Merge => self.merge_at(ldps_core::merge::MergeAt::First),
            Action::MergeLast => self.merge_at(ldps_core::merge::MergeAt::Last),
            Action::MergeAverage => self.merge_at(ldps_core::merge::MergeAt::Average),
            Action::MergeNearestVertex => self.merge_nearest(ldps_core::merge::MergeTo::Vertex),
            Action::MergeNearestEdge => self.merge_nearest(ldps_core::merge::MergeTo::Edge { split: false }),
            Action::MergeNearestEdgeSplit => self.merge_nearest(ldps_core::merge::MergeTo::Edge { split: true }),
            Action::MergeNearestFace => self.merge_nearest(ldps_core::merge::MergeTo::Face),
            Action::SnapToGrid => self.snap_selection(),
            Action::Flip => self.flip_selection(),
            Action::FlipEdge => self.flip_edge(),
            Action::EdgesToConds => self.convert_lines(true),
            Action::CondsToEdges => self.convert_lines(false),
            Action::MirrorX => self.mirror_selection(ldps_core::edit::Axis::X),
            Action::MirrorY => self.mirror_selection(ldps_core::edit::Axis::Y),
            Action::MirrorZ => self.mirror_selection(ldps_core::edit::Axis::Z),

            Action::Isecalc
            | Action::Ytruder
            | Action::PathTruder
            | Action::Lines2Pattern
            | Action::MeshReducer
            | Action::SplitQuads
            | Action::InlineSubfile
            | Action::MakeSubfile
            | Action::SymmetrySplit
            | Action::Measure => self.run_construct(a),
            Action::Primgen => {
                self.dock.show(Pane::Primitives);
                self.panes.prims.show_primgen = true;
            }
            Action::FindPrimitives => {
                self.dock.show(Pane::Primitives);
                self.panes.prims.find.start = true;
            }
            Action::Edger
            | Action::HeadLines
            | Action::Unificator
            | Action::Rectifier
            | Action::Slice
            | Action::Intersector
            | Action::FixTJunctions
            | Action::FixAllTJunctions
            | Action::SplitEdges
            | Action::Subdivide
            | Action::SmoothVertices
            | Action::Flatten
            | Action::MakeRound => self.run_geo(a),
            Action::FindTJunctions => self.find_tjunctions(),
            Action::FixAll => self.fix_all(),
            Action::QuickFix => self.quick_fix(),
            Action::RoundSelection => self.round_selection(),
            Action::RoundAll => self.round_all(self.config.precision),

            Action::ResetLayout => self.dock.reset(),
            Action::FocusText => {
                self.dock.show(Pane::Text);
                self.jump = Some((self.cursor_line, self.cursor_line, true));
            }
            Action::FocusView => {
                self.dock.show(Pane::View3D);
                ctx.memory_mut(|m| m.surrender_focus(egui::Id::unique("ldps-editor")));
            }

            Action::Shortcuts => self.shell.show_shortcuts = true,
            Action::PrintInTex2ldraw => self.print_in_tex2ldraw(),
            Action::ModeBuild => self.set_workspace(Workspace::Build),
            Action::ModeReview => self.set_workspace(Workspace::Review),
            Action::ImportObj => self.pick_obj_import(),
            Action::ImportLego => {
                self.bi.open = true;
                self.bi.found = None; // looked for again: it may have been installed since
            }
            Action::LdrawSpec => ctx.open_url(egui::OpenUrl::new_tab("https://www.ldraw.org/article/218.html")),
            Action::CheckUpdates => self.check_for_update(ctx),
            Action::About => self.shell.show_about = true,
        }
    }

    /// Shortcuts: single keys only work when the text editor does not have
    /// the keyboard; Ctrl/Alt shortcuts work everywhere except where the
    /// editor needs them itself (select all, duplicate).
    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if self.settings_ui.capturing(ctx) || self.shell.palette.is_some() {
            return;
        }
        let typing = ctx.egui_wants_keyboard_input();
        if self.bevel_running() {
            // The wheel sets the segments, not the zoom; keys belong to the bevel.
            let mut notches = 0;
            ctx.input_mut(|i| {
                i.events.retain(|e| match e {
                    egui::Event::MouseWheel { delta, .. } => {
                        notches += delta.y.signum() as i32;
                        false
                    }
                    _ => true,
                });
                i.smooth_scroll_delta = egui::Vec2::ZERO;
            });
            if let Some(r) = &mut self.tools.bevel.run {
                r.wheel += notches;
            }
            return;
        }
        self.digit_row(ctx, typing);
        self.view_keys(ctx, typing);
        if !typing {
            self.clipboard_events(ctx);
        }
        let mut hits = vec![];
        // Longer chords first, so Shift+F is not taken as F.
        let mut list: Vec<(Action, egui::KeyboardShortcut)> =
            Action::ALL.iter().filter_map(|&a| self.keymap.shortcut(a).map(|s| (a, s))).collect();
        list.sort_by_key(|(_, s)| std::cmp::Reverse(s.modifiers.shift as u8 + s.modifiers.command as u8 + s.modifiers.alt as u8));
        for (a, s) in list {
            let plain = !(s.modifiers.command || s.modifiers.ctrl || s.modifiers.alt);
            // While moving, X/Y/Z, Enter and Esc belong to the move.
            if plain && self.tools.grab.is_some() {
                continue;
            }
            // In Draw, X/Y/Z lock, F fills and B bridges; digits type a length
            // while a line or drag is under way.
            use egui::Key as K;
            if plain && self.tools.draw.on {
                let draw_keys = [K::X, K::Y, K::Z, K::F, K::B];
                let digits = [K::Num0, K::Num1, K::Num2, K::Num3, K::Num4, K::Num5, K::Num6, K::Num7, K::Num8, K::Num9, K::Period, K::Minus];
                if draw_keys.contains(&s.logical_key) || (self.tools.draw.busy() && digits.contains(&s.logical_key)) {
                    continue;
                }
            }
            if typing && (plain || matches!(a, Action::SelectAll | Action::SelectNone | Action::SelectInverse | Action::Duplicate)) {
                continue;
            }
            if ctx.input_mut(|i| i.consume_shortcut(&s)) {
                hits.push(a);
            }
        }
        for a in hits {
            self.run(ctx, a);
        }
    }

    /// The digit row of keyboards that type other characters there without
    /// Shift (French: `'` on 4 and `-` on 6): those keys count as their digits
    /// too, unless the user gave the character itself a shortcut.
    fn digit_row(&mut self, ctx: &egui::Context, typing: bool) {
        use egui::Key as K;
        if typing || self.tools.grab.is_some() || (self.tools.draw.on && self.tools.draw.busy()) {
            return;
        }
        let digits = [K::Num0, K::Num1, K::Num2, K::Num3, K::Num4, K::Num5, K::Num6, K::Num7, K::Num8, K::Num9];
        let bound = |key: K| Action::ALL.iter().any(|&a| self.keymap.shortcut(a) == Some(egui::KeyboardShortcut::new(egui::Modifiers::NONE, key)));
        ctx.input_mut(|i| {
            for e in &mut i.events {
                if let egui::Event::Key { key, physical_key: Some(p), modifiers, .. } = e
                    && modifiers.is_none()
                    && digits.contains(p)
                    && !digits.contains(key)
                    && !bound(*key)
                {
                    *key = *p;
                }
            }
        });
    }

    /// Blender's view keys: the numpad (or the top row with "Emulate numpad")
    /// and Home. They are taken out of the input, so the top-row meanings
    /// (select modes) do not fire as well.
    fn view_keys(&mut self, ctx: &egui::Context, typing: bool) {
        use egui::Key as K;
        if typing || self.tools.grab.is_some() || (self.tools.draw.on && self.tools.draw.busy()) {
            return;
        }
        let emulate = self.settings.emulate_numpad;
        let digits = [K::Num0, K::Num1, K::Num2, K::Num3, K::Num4, K::Num5, K::Num6, K::Num7, K::Num8, K::Num9];
        let is_view_key = |key: K, m: egui::Modifiers| {
            if m.alt || m.shift {
                return false;
            }
            key == K::Home && !m.command
                || crate::numpad::is_numpad(key) && (digits.contains(&key) || matches!(key, K::Period | K::Plus | K::Minus))
                || emulate && digits.contains(&key)
        };
        let mut keys = vec![];
        ctx.input_mut(|i| {
            i.events.retain(|e| match e {
                egui::Event::Key { key, pressed, modifiers, .. } if is_view_key(*key, *modifiers) => {
                    if *pressed {
                        keys.push((*key, modifiers.command));
                    }
                    false
                }
                // The text a digit key also sends.
                egui::Event::Text(t) if keys.last().is_some_and(|(k, _)| k.name() == t.as_str()) => false,
                _ => true,
            })
        });
        let step = 15f64.to_radians();
        for (key, ctrl) in keys {
            let v = &mut self.viewport;
            match (key, ctrl) {
                (K::Num1, false) => v.set_view(StdView::Front),
                (K::Num1, true) => v.set_view(StdView::Back),
                (K::Num3, false) => v.set_view(StdView::Right),
                (K::Num3, true) => v.set_view(StdView::Left),
                (K::Num7, false) => v.set_view(StdView::Top),
                (K::Num7, true) => v.set_view(StdView::Bottom),
                (K::Num9, _) => v.opposite(),
                (K::Num4, false) => v.orbit_by(-step, 0.0),
                (K::Num6, false) => v.orbit_by(step, 0.0),
                (K::Num8, false) => v.orbit_by(0.0, step),
                (K::Num2, false) => v.orbit_by(0.0, -step),
                (K::Num4, true) => v.pan_by(-0.1, 0.0),
                (K::Num6, true) => v.pan_by(0.1, 0.0),
                (K::Num8, true) => v.pan_by(0.0, 0.1),
                (K::Num2, true) => v.pan_by(0.0, -0.1),
                (K::Num5, _) => v.toggle_ortho(),
                (K::Plus, true) => self.run(ctx, Action::SelectMore),
                (K::Minus, true) => self.run(ctx, Action::SelectLess),
                (K::Plus, false) => v.zoom_by(1.0 / 1.2),
                (K::Minus, false) => v.zoom_by(1.2),
                (K::Period, _) => self.run(ctx, Action::FrameSelection),
                (K::Home, _) => self.run(ctx, Action::FrameAll),
                _ => {}
            }
        }
    }

    // ------------------------------------------------------------ autosave

    fn autosave(&mut self) {
        let every = self.settings.autosave_minutes;
        let any_dirty = (0..self.tabs.list.len()).any(|i| self.tab_dirty(i));
        if every == 0 || !any_dirty || self.last_autosave.elapsed() < Duration::from_secs(every as u64 * 60) {
            return;
        }
        self.last_autosave = Instant::now();
        let mut result = Ok(());
        if self.dirty() {
            result = shell::write_autosave(self.path.as_deref(), &self.text);
        }
        for s in self.tabs.list.iter().filter_map(|t| t.stash.as_deref()) {
            if s.text != s.saved_text {
                result = result.and(shell::write_autosave(s.path.as_deref(), &s.text));
            }
        }
        if let Err(e) = result {
            self.set_status(format!("Autosave failed: {e}"));
        }
    }

    /// Save every file with changes; stops at one the user does not save.
    fn save_all(&mut self) {
        let back = self.tabs.current().id;
        for i in 0..self.tabs.list.len() {
            if self.tab_dirty(i) {
                self.activate(i);
                if !self.save(false) {
                    return;
                }
            }
        }
        if let Some(i) = self.tabs.index_of(back) {
            self.activate(i);
        }
    }

    /// The type 1 line to open: the selected or cursor line.
    fn subfile_line(&self) -> Option<usize> {
        let is_ref = |i: usize| matches!(self.doc.lines.get(i).map(|l| &l.kind), Some(ldps_core::model::Kind::Ref(_)));
        let sel = (self.sel.lines.len() == 1).then(|| *self.sel.lines.iter().next().unwrap());
        sel.filter(|&i| is_ref(i)).or(Some(self.cursor_line).filter(|&i| is_ref(i)))
    }
}

fn open_library_root(s: &Settings) -> Option<PathBuf> {
    if s.library_path.trim().is_empty() { find_library() } else { Some(PathBuf::from(s.library_path.trim())) }
}

#[cfg(test)]
thread_local! {
    /// Milliseconds spent in each part of `rebuild`, for the perf test.
    pub(crate) static REBUILD_TIMES: std::cell::RefCell<std::collections::BTreeMap<String, f64>> = Default::default();
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.handed_over(ui.ctx());
        let full = ui.input(|i| i.viewport().fullscreen == Some(true));
        // Each frame of it: the title bar comes some time after the start.
        if full || self.full_screen {
            crate::mac_menu::hide_title(full);
        }
        self.full_screen = full;
        self.system_menu_bar(ui.ctx());
        self.put_down_tools();
        self.frame_ui(ui);
        self.drop_live(ui.ctx());
        self.agent_frame(&ui.ctx().clone());
    }

    /// An agent's clicks and keys go in with the real ones.
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        self.agent_input(raw);
    }
}

impl App {
    /// Switch between Build and Review, each with its own layout.
    pub(super) fn set_workspace(&mut self, ws: Workspace) {
        if self.dock.ws == ws {
            return;
        }
        self.dock.save_if_changed(true);
        let next = self.other_dock.take().filter(|d| d.ws == ws).unwrap_or_else(|| Dock::load(ws));
        self.other_dock = Some(std::mem::replace(&mut self.dock, next));
        self.settings.workspace = ws;
        let _ = self.settings.save();
        self.put_down_tools();
        // Too many decimals are listed line by line in Review only.
        if self.building() != self.config.precision && !self.text.is_empty() {
            self.rebuild();
        }
    }

    /// In Review mode, put down whatever editing tool is in hand: a move,
    /// a gizmo, Draw or Add. (Each frame, so a start in Review does too.)
    fn put_down_tools(&mut self) {
        if !self.reviewing() {
            return;
        }
        if self.tools.grab.is_some() {
            self.finish_grab(false);
        }
        if self.tools.gizmo.is_some() || self.tools.draw.on || self.tools.draw.add.is_some() {
            self.tools.gizmo = None;
            self.tools.draw.on = false;
            self.tools.draw.add = None;
            self.tools.draw.reset();
        }
    }

    /// Open the files another start, tex2ldraw or Finder handed to this window, and come to the front.
    fn handed_over(&mut self, ctx: &egui::Context) {
        let mut batches: Vec<Vec<PathBuf>> = self.instance.iter().flat_map(|i| i.files.try_iter()).collect();
        batches.extend(Some(crate::mac_open::take()).filter(|f| !f.is_empty()));
        if batches.is_empty() {
            return;
        }
        for p in batches.into_iter().flatten() {
            match disk::dropped_kind(&p) {
                disk::Dropped::Obj => self.import_obj_file(&p),
                _ => self.open_in_tab(p),
            }
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }

    /// One frame of the whole window (also run headless by the tests).
    pub(crate) fn frame_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let within = self.context_title().map_or(String::new(), |p| format!(" in {p}"));
        let title = format!("{}{}{} - LDraw Part Studio", self.file_name(), within, if self.dirty() { " •" } else { "" });
        if title != self.last_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.last_title = title;
        }

        // Closing the window asks about unsaved changes first.
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close {
            if (0..self.tabs.list.len()).any(|i| self.tab_dirty(i)) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.guard(AfterSave::Quit);
            } else {
                self.allow_close = true;
            }
        }
        if self.allow_close || self.shell.close_now {
            self.update_on_close();
            self.dock.save_if_changed(true);
            self.remember_open();
            if self.shell.close_now {
                self.shell.close_now = false;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }

        self.handle_shortcuts(&ctx);

        // Where the Mac's menu bar stays over the top of a full screen.
        let over = if self.full_screen { crate::mac_menu::overlap() / ctx.zoom_factor() } else { 0.0 };
        if over > 0.5 {
            egui::Panel::top("under the menu bar").exact_size(over).frame(egui::Frame::NONE.fill(egui::Color32::BLACK)).show(ui, |_| {});
        }
        egui::Panel::top("menu").show(ui, |ui| self.menu_bar(ui));
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
            let mut dock = std::mem::take(&mut self.dock);
            dock.ui(ui, &mut |ui, pane| self.pane_ui(ui, pane));
            // A pane may have opened or closed others while drawing.
            if self.panes.reset_layout {
                self.panes.reset_layout = false;
                dock.reset();
            }
            for p in self.panes.show.drain(..) {
                dock.show(p);
            }
            self.dock = dock;
        });

        self.dialogs(&ctx);
        self.update_dialog(&ctx);
        self.disk_frame(&ctx);
        self.import_dialog(&ctx);
        self.obj_import_dialog(&ctx);
        self.unofficial_frame();
        self.settings_window(&ctx);

        let queued: Vec<Action> = std::mem::take(&mut self.queued);
        for a in queued {
            self.run(&ctx, a);
        }
        self.dock.save_if_changed(false);
        self.autosave();
        // Keep the autosave timer and debounced saves going while idle.
        ctx.request_repaint_after(Duration::from_secs(1));
    }
}
