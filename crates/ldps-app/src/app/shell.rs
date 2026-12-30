//! The window around the panels: menus, tool bar, status bar, command
//! palette, dialogs, autosave and recovery.

use super::{AfterSave, App};
use crate::actions::{Action, shortcut_text};
use crate::dock::Pane;
use crate::settings::config_dir;
use eframe::egui;
use egui::RichText;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Default)]
pub struct ShellState {
    pub palette: Option<PaletteState>,
    pub show_about: bool,
    /// The logo for the About box, loaded the first time it opens.
    logo: Option<egui::TextureHandle>,
    pub show_shortcuts: bool,
    pub close_now: bool,
    /// Autosaves found at start that differ from their files: offered in a
    /// bar over the text of the file they belong to (or its part), and under
    /// File > Recover unsaved work.
    pub recovery: Vec<Autosave>,
    /// How far the tool column reaches into the 3D view, and how high the
    /// statistics are, last frame.
    pub tools_right: f32,
    pub stats_h: f32,
    /// The Build | Review switch: its width last frame, and where its
    /// middle goes this frame.
    switch_w: f32,
    switch_x: f32,
    /// The width of the version (and a waiting update) at the right, last frame.
    version_w: f32,
}

#[derive(Default)]
pub struct PaletteState {
    query: String,
    selected: usize,
}

impl ShellState {
    pub fn palette_open(&mut self) {
        self.palette = Some(PaletteState::default());
    }
}

// ---------------------------------------------------------------- autosave

pub struct Autosave {
    pub file: PathBuf,
    pub original: Option<PathBuf>,
    pub when: SystemTime,
}

fn autosave_dir() -> PathBuf {
    config_dir().join("autosave")
}

/// One autosave per file: named after the file, with a hash of its full path.
fn autosave_name(original: Option<&Path>) -> String {
    match original {
        Some(p) => {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            p.to_string_lossy().to_lowercase().hash(&mut h);
            let stem = p.file_stem().map_or("part".into(), |s| s.to_string_lossy().to_string());
            format!("{stem}-{:08x}.dat", h.finish() as u32)
        }
        None => "untitled.dat".into(),
    }
}

pub fn write_autosave(original: Option<&Path>, text: &str) -> std::io::Result<()> {
    let dir = autosave_dir();
    std::fs::create_dir_all(&dir)?;
    let name = autosave_name(original);
    std::fs::write(dir.join(&name), text)?;
    std::fs::write(dir.join(name + ".path"), original.map_or(String::new(), |p| p.to_string_lossy().to_string()))
}

pub fn clear_autosave(original: Option<&Path>) {
    let name = autosave_name(original);
    let _ = std::fs::remove_file(autosave_dir().join(&name));
    let _ = std::fs::remove_file(autosave_dir().join(name + ".path"));
}

/// The autosaves left by a session that did not close, except those with
/// nothing to recover (the same text as the file), which are removed.
pub fn find_autosaves() -> Vec<Autosave> {
    let mut out = all_autosaves();
    out.retain(|a| {
        let keep = worth_keeping(a);
        if !keep {
            discard(a);
        }
        keep
    });
    out
}

/// Whether an autosave holds anything its file does not.
fn worth_keeping(a: &Autosave) -> bool {
    let kept = std::fs::read_to_string(&a.file).unwrap_or_default().replace("\r\n", "\n");
    let on_disk = a.original.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| t.replace("\r\n", "\n"));
    !kept.trim().is_empty() && on_disk.as_deref() != Some(kept.as_str())
}

fn all_autosaves() -> Vec<Autosave> {
    let Ok(rd) = std::fs::read_dir(autosave_dir()) else { return vec![] };
    let mut out: Vec<Autosave> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "dat"))
        .map(|file| {
            let original = std::fs::read_to_string(file.with_extension("dat.path"))
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .map(PathBuf::from);
            let when = std::fs::metadata(&file).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
            Autosave { file, original, when }
        })
        .collect();
    out.sort_by_key(|a| std::cmp::Reverse(a.when));
    out
}

fn discard(a: &Autosave) {
    let _ = std::fs::remove_file(&a.file);
    let _ = std::fs::remove_file(a.file.with_extension("dat.path"));
}

fn ago(t: SystemTime) -> String {
    let s = SystemTime::now().duration_since(t).map_or(0, |d| d.as_secs());
    match s {
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", s / 60),
        3600..86400 => format!("{} h ago", s / 3600),
        _ => format!("{} days ago", s / 86400),
    }
}

/// Show a file in the system file manager.
pub fn reveal(path: &Path) {
    #[cfg(windows)]
    let _ = std::process::Command::new("explorer").arg(format!("/select,{}", path.display())).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg("-R").arg(path).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    if let Some(dir) = path.parent() {
        let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
    }
}

// ---------------------------------------------------------------- UI

impl App {
    /// A menu entry for a command: its label, shortcut, enabled state and
    /// (for toggles) a check mark.
    pub(super) fn menu_item(&mut self, ui: &mut egui::Ui, a: Action) {
        self.menu_item_labelled(ui, a, a.label());
    }

    fn menu_item_labelled(&mut self, ui: &mut egui::Ui, a: Action, label: &str) {
        let key = self.keymap.text(a);
        let enabled = self.enabled(a);
        let r = match self.checked(a) {
            Some(on) => {
                // A check mark (or the same space) before the label, and the shortcut after.
                let strong = ui.visuals().strong_text_color();
                let mark = RichText::new("✔").color(if on { strong } else { egui::Color32::TRANSPARENT });
                ui.add_enabled(enabled, egui::Button::new((mark, label)).shortcut_text(key.clone()))
            }
            None => ui.add_enabled(enabled, egui::Button::new(label).shortcut_text(key.clone())),
        };
        if r.clicked() {
            self.queue(a);
            ui.close();
        }
    }

    pub(super) fn menu_bar(&mut self, ui: &mut egui::Ui) {
        use Action::*;
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("File", |ui| {
                for a in [New, Open, ImportObj, ImportLego, PrintInTex2ldraw] {
                    self.menu_item(ui, a);
                }
                ui.menu_button("Open recent", |ui| {
                    let recent = self.settings.recent_files.clone();
                    if recent.is_empty() {
                        ui.label(RichText::new("No recent files").weak());
                    }
                    for p in recent {
                        let name = p.file_name().map_or(p.display().to_string(), |n| n.to_string_lossy().to_string());
                        if ui.button(name).on_hover_text(p.display().to_string()).clicked() {
                            if ldps_core::files::is_file(&p) {
                                self.open_in_tab(p);
                            } else {
                                self.settings.recent_files.retain(|r| r != &p);
                                let _ = self.settings.save();
                                self.set_status(format!("{} no longer exists", p.display()));
                            }
                            ui.close();
                        }
                    }
                    ui.separator();
                    if ui.button("Clear list").clicked() {
                        self.settings.recent_files.clear();
                        let _ = self.settings.save();
                    }
                });
                self.recovery_menu(ui);
                ui.separator();
                for a in [Save, SaveAs, SaveAll, Reload, RevealFile] {
                    self.menu_item(ui, a);
                }
                ui.separator();
                for a in [OpenSubfile, CloseTab, NextTab, PrevTab] {
                    self.menu_item(ui, a);
                }
                ui.separator();
                self.menu_item(ui, Settings);
                ui.separator();
                self.menu_item(ui, Quit);
            });
            ui.menu_button("Edit", |ui| {
                let undo = self.history.undo_label().map_or("Undo".into(), |l| format!("Undo {l}"));
                let redo = self.history.redo_label().map_or("Redo".into(), |l| format!("Redo {l}"));
                self.menu_item_labelled(ui, Undo, &undo);
                self.menu_item_labelled(ui, Redo, &redo);
                ui.separator();
                for a in [Cut, Copy, Paste, Duplicate, Delete] {
                    self.menu_item(ui, a);
                }
                self.menu_item(ui, InsertReference);
                self.menu_item(ui, SuggestFiles);
                self.menu_item(ui, ToggleMoveAdjacent);
                self.menu_item(ui, ToggleInline);
                ui.separator();
                self.menu_item(ui, CommandPalette);
                self.menu_item(ui, Settings);
            });
            ui.menu_button("Select", |ui| self.select_menu(ui));
            ui.menu_button("View", |ui| self.view_menu(ui));
            ui.menu_button("Geometry", |ui| self.geometry_menu(ui));
            ui.menu_button("Tools", |ui| {
                for a in [Edger, HeadLines, Unificator, Rectifier, Slice, Intersector, Isecalc] {
                    self.menu_item(ui, a);
                }
                ui.separator();
                for a in [FindTJunctions, FixTJunctions, FixAllTJunctions] {
                    self.menu_item(ui, a);
                }
                ui.separator();
                for a in [Ytruder, PathTruder, Lines2Pattern, MeshReducer, SplitQuads] {
                    self.menu_item(ui, a);
                }
                ui.separator();
                for a in [InlineSubfile, MakeSubfile, SymmetrySplit, Primgen, FindPrimitives] {
                    self.menu_item(ui, a);
                }
                ui.separator();
                self.menu_item(ui, Measure);
                ui.separator();
                for a in [FixAll, QuickFix, RoundAll, RoundSelection] {
                    self.menu_item(ui, a);
                }
            });
            ui.menu_button("Window", |ui| {
                for p in Pane::all(self.dock.ws) {
                    let mut open = self.dock.is_shown(p);
                    let closable = p != Pane::View3D;
                    if ui.add_enabled(closable, egui::Checkbox::new(&mut open, p.title())).clicked() {
                        self.dock.toggle(p);
                    }
                }
                ui.separator();
                for a in [FocusText, FocusView] {
                    self.menu_item(ui, a);
                }
                ui.separator();
                self.menu_item(ui, ResetLayout);
            });
            let help = ui.menu_button("Help", |ui| {
                for a in [Shortcuts, LdrawSpec] {
                    self.menu_item(ui, a);
                }
                ui.separator();
                self.menu_item(ui, CheckUpdates);
                self.menu_item(ui, About);
            });
            // The switch goes in the middle when it fits there; else just
            // after the menus. The search field shrinks to its icon when
            // the bar is short of room.
            let menus = help.response.rect.right() + 8.0;
            let bar = ui.max_rect();
            let sw = if self.shell.switch_w > 0.0 { self.shell.switch_w } else { 180.0 };
            let ver = self.shell.version_w;
            let compact = bar.right() - menus < sw + ver + 230.0 + 16.0;
            let search = if compact { 36.0 } else { 230.0 };
            let mid = bar.center().x;
            self.shell.switch_x = if mid - sw / 2.0 >= menus && mid + sw / 2.0 + 8.0 <= bar.right() - ver - search { mid } else { menus + sw / 2.0 };
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let right = ui.cursor().right();
                ui.label(RichText::new(concat!("v", env!("CARGO_PKG_VERSION"))).weak()).on_hover_text("The version of LDraw Part Studio");
                self.update_button(ui);
                self.shell.version_w = right - ui.cursor().right();
                // Looks like a search field; opens the command palette.
                let key = self.keymap.text(CommandPalette);
                let text = if compact { RichText::new("🔍").weak() } else { RichText::new(format!("🔍  Search commands      {key}")).weak() };
                let r = ui
                    .add(egui::Button::new(text).min_size(egui::vec2(search, 0.0)).fill(ui.visuals().extreme_bg_color))
                    .on_hover_text(format!("Find and run any command ({key})"));
                if r.clicked() {
                    self.queue(CommandPalette);
                }
            });
        });
        self.workspace_switch(ui);
    }

    /// Build and Review, in the middle of the menu bar, as Kinebrick Studio's Build and Simulate.
    fn workspace_switch(&mut self, ui: &mut egui::Ui) {
        use crate::dock::Workspace;
        let bar = ui.min_rect();
        let ws = self.dock.ws;
        let mut pick = None;
        let at = egui::pos2(self.shell.switch_x, bar.center().y);
        let shown = egui::Area::new(egui::Id::unique("workspace switch")).pivot(egui::Align2::CENTER_CENTER).fixed_pos(at).show(ui.ctx(), |ui| {
            let v = ui.visuals().clone();
            egui::Frame::new()
                .fill(v.extreme_bg_color)
                .stroke(egui::Stroke::new(1.0, v.widgets.noninteractive.bg_stroke.color))
                .corner_radius(7.0)
                .inner_margin(2.0)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        ui.spacing_mut().button_padding = egui::vec2(16.0, 1.0);
                        for (w, tip) in [
                            (Workspace::Build, "Make and edit parts"),
                            (Workspace::Review, "Review the Parts Tracker's focus parts and other Review Summaries"),
                        ] {
                            let on = ws == w;
                            // The chosen one is solid accent; one width for both, so nothing shifts on a click.
                            let b = if on {
                                egui::Button::new(RichText::new(w.title()).strong().color(v.strong_text_color())).fill(v.selection.bg_fill)
                            } else {
                                egui::Button::new(w.title()).frame(false)
                            };
                            let key = self.keymap.text(if w == Workspace::Build { Action::ModeBuild } else { Action::ModeReview });
                            if ui.add(b.corner_radius(5.0).min_size(egui::vec2(84.0, 0.0))).on_hover_text(format!("{tip} ({key})")).clicked() {
                                pick = Some(w);
                            }
                        }
                    });
                });
        });
        self.shell.switch_w = shown.response.rect.width();
        if let Some(w) = pick {
            self.set_workspace(w);
        }
    }

    pub(super) fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            // The counts on the right first; the message gets the room left
            // and is cut short (whole on hover) when a narrow window has too little.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let errors = self.issues.iter().filter(|i| i.severity == ldps_core::Severity::Error).count();
                let warnings = self.issues.iter().filter(|i| i.severity == ldps_core::Severity::Warning).count();
                let p = crate::editor::Palette::new(ui.visuals().dark_mode);
                let text = RichText::new(format!("{errors} errors, {warnings} warnings"));
                let text = if errors > 0 {
                    text.color(p.error)
                } else if warnings > 0 {
                    text.color(p.warning)
                } else {
                    text.weak()
                };
                if ui.link(text).on_hover_text("Show the Problems panel").clicked() {
                    self.dock.show(Pane::Problems);
                }
                ui.separator();
                if let Some(n) = self.agents_connected() {
                    let (t, tip) = match n {
                        0 => (RichText::new("Agents allowed").weak(), "AI agents may reach this window (Settings > AI agents); none is connected"),
                        _ => (RichText::new("Agent connected").color(ui.visuals().warn_fg_color), "An AI agent is connected to this window (Settings > AI agents)"),
                    };
                    ui.label(t).on_hover_text(tip);
                    ui.separator();
                }
                ui.label(RichText::new(format!("built in {:.1} ms", self.build_ms)).weak());
                ui.separator();
                ui.label(format!("{} triangles", self.mesh.tris.len()));
                ui.separator();
                ui.label(format!("Ln {}/{}", self.cursor_line + 1, self.doc.lines.len()));
                ui.separator();
                let (b, p) = (self.building(), self.config.precision);
                let (text, tip) = if b == p {
                    (format!("{}/{} decimals", p.coords, p.matrix), "Coordinate / matrix decimals (Settings > Precision and checks)".to_string())
                } else {
                    let tip = format!(
                        "Decimals while building. Tools > {} makes it {} for coordinates and {} for matrices, for the finished part (Settings > Precision and checks)",
                        Action::RoundAll.label(),
                        p.coords,
                        p.matrix
                    );
                    (format!("{} decimals", b.coords), tip)
                };
                ui.label(RichText::new(text).weak()).on_hover_text(tip);
                ui.separator();
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let fresh = self.status_time.elapsed().as_secs() < 8;
                    // In Draw, once the last message is old, what a click would do.
                    let msg = if self.tools.draw.on && !fresh && !self.tools.draw.hint.is_empty() {
                        RichText::new(&self.tools.draw.hint).weak()
                    } else if fresh {
                        RichText::new(&self.status)
                    } else {
                        RichText::new(&self.status).weak()
                    };
                    ui.add(egui::Label::new(msg).truncate());
                });
            });
        });
    }

    /// Modal dialogs and floating windows (see [`dialog_frame`]).
    pub(super) fn dialogs(&mut self, ctx: &egui::Context) {
        if let Some(after) = self.confirm.clone() {
            let mut answer = None;
            egui::Modal::new(egui::Id::unique("confirm-save")).frame(dialog_frame(ctx)).show(ctx, |ui| {
                ui.set_width(400.0);
                ui.heading("Save changes?");
                ui.add_space(10.0);
                ui.label(format!("{} has changes that are not saved.", self.file_name()));
                ui.add_space(20.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    if dialog_button(ui, "Save", true).clicked() || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        answer = Some(0);
                    }
                    if dialog_button(ui, "Don't save", false).clicked() {
                        answer = Some(1);
                    }
                    if dialog_button(ui, "Cancel", false).clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        answer = Some(2);
                    }
                });
            });
            match answer {
                Some(0) => {
                    self.confirm = None;
                    if self.save(false) {
                        self.finish(after);
                    }
                }
                Some(1) => {
                    self.confirm = None;
                    shell_discard_current(self);
                    if matches!(after, AfterSave::Quit) {
                        // Quitting anyway: go on to the next file with changes.
                        self.saved_text = self.text.clone();
                    }
                    self.finish(after);
                }
                Some(_) => self.confirm = None,
                None => {}
            }
        }

        if self.shell.show_about {
            egui::Modal::new(egui::Id::unique("about")).frame(dialog_frame(ctx)).show(ctx, |ui| {
                ui.set_width(400.0);
                let logo = self.shell.logo.get_or_insert_with(|| {
                    let icon = eframe::icon_data::from_png_bytes(crate::LOGO_PNG).unwrap_or_default();
                    let size = [icon.width as usize, icon.height as usize];
                    let image = egui::ColorImage::from_rgba_unmultiplied(size, &icon.rgba);
                    ctx.load_texture("logo", image, egui::TextureOptions::LINEAR)
                });
                ui.horizontal(|ui| {
                    ui.add(egui::Image::new((logo.id(), egui::vec2(64.0, 64.0))));
                    ui.add_space(8.0);
                    ui.vertical(|ui| {
                        ui.add_space(8.0);
                        ui.heading("LDraw Part Studio");
                        ui.label(format!("Version {}", env!("CARGO_PKG_VERSION")));
                    });
                });
                ui.add_space(8.0);
                ui.label(
                    "An editor for LDraw parts: text and 3D kept in sync, with the LDraw checks, rounding and geometry tools built in.",
                );
                ui.add_space(6.0);
                ui.label("Free and open source, MIT license.");
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.label("Inspired by ");
                    ui.hyperlink_to("LDPartEditor (LDPE)", "https://github.com/nilsschmidt1337/ldparteditor");
                    ui.label(" by Nils Schmidt.");
                });
                ui.add_space(6.0);
                ui.label(
                    "LDraw is a trademark of the Estate of James Jessiman. LEGO\u{ae} is a trademark of the LEGO Group, which does not sponsor, authorize or endorse this software.",
                );
                ui.add_space(18.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if dialog_button(ui, "Close", true).clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        self.shell.show_about = false;
                    }
                });
            });
        }

        if self.shell.show_shortcuts {
            let mut open = true;
            let mut change = false;
            egui::Window::new("Keyboard shortcuts").open(&mut open).default_size([460.0, 520.0]).show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.strong("Mouse in the 3D view");
                    let orbit = if self.viewport.options.middle_orbit { "Middle-drag" } else { "Right-drag" };
                    let pan = if self.viewport.options.middle_orbit { "Right-drag" } else { "Middle-drag" };
                    egui::Grid::new("mouse").num_columns(2).striped(true).show(ui, |ui| {
                        for (k, v) in [
                            ("Click", "Pick (Shift adds or takes off)"),
                            ("Ctrl + click", "Shortest path from the last pick"),
                            ("Double-click / Alt + click", "Edge loop (Ctrl+Alt: ring)"),
                            ("Drag left to right", "Box select, fully inside"),
                            ("Drag right to left", "Box select, touching"),
                            ("Shift / Ctrl + drag", "Add to / remove from the selection"),
                            (orbit, "Orbit"),
                            (if self.viewport.options.middle_orbit { "Alt while orbiting" } else { "Alt + drag" }, if self.viewport.options.middle_orbit { "Snap to the nearest axis view" } else { "Orbit" }),
                            (pan, "Pan"),
                            ("Shift + orbit drag", "Pan"),
                            ("Ctrl + orbit drag", "Zoom"),
                            ("Wheel", "Zoom"),
                            ("While moving: X Y Z", "Lock to an axis"),
                            ("While bevelling: wheel", "Segments"),
                            ("While bevelling: S / W", "Type the segments / width"),
                        ] {
                            ui.label(k);
                            ui.label(v);
                            ui.end_row();
                        }
                    });
                    ui.add_space(8.0);
                    ui.strong(if self.settings.emulate_numpad { "Views (numpad or top-row digits)" } else { "Views (numpad)" });
                    egui::Grid::new("numpad").num_columns(2).striped(true).show(ui, |ui| {
                        for (k, v) in [
                            ("1 / 3 / 7", "Front / right / top"),
                            ("Ctrl + 1 / 3 / 7", "Back / left / bottom"),
                            ("9", "The opposite side"),
                            ("2 4 6 8", "Orbit 15°"),
                            ("Ctrl + 2 4 6 8", "Pan"),
                            ("5", "Perspective / orthographic"),
                            ("+ / -", "Zoom"),
                            (". (numpad)", "Frame the selection"),
                            ("Home", "Frame all"),
                        ] {
                            ui.label(k);
                            ui.label(v);
                            ui.end_row();
                        }
                    });
                    let mut group = "";
                    for &a in Action::ALL {
                        if a.group() != group {
                            group = a.group();
                            ui.add_space(8.0);
                            ui.strong(group);
                        }
                        let key = self.keymap.text(a);
                        ui.horizontal(|ui| {
                            ui.label(a.label());
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(RichText::new(if key.is_empty() { "-".into() } else { key }).monospace());
                            });
                        });
                    }
                    ui.add_space(8.0);
                    if ui.button("Change shortcuts...").clicked() {
                        change = true;
                    }
                });
            });
            self.shell.show_shortcuts = open && !change;
            if change {
                self.settings_ui.open_at(&self.settings, &self.keymap, super::settings_ui::Page::Keyboard);
            }
        }

        self.palette(ctx);
    }

    /// The autosaves for the file being edited, and for subfiles of it next
    /// to it (`s\name.dat` it refers to), as indices into the list.
    pub(super) fn recovery_here(&self) -> Vec<usize> {
        let Some(path) = self.path.as_deref() else { return vec![] };
        let dir = path.parent();
        let refs: std::collections::HashSet<String> = self
            .doc
            .lines
            .iter()
            .filter_map(|l| match &l.kind {
                ldps_core::model::Kind::Ref(r) => Some(ldps_core::model::normalize_name(&r.file)),
                _ => None,
            })
            .collect();
        (0..self.shell.recovery.len())
            .filter(|&i| {
                let Some(o) = &self.shell.recovery[i].original else { return false };
                super::tabs::same_file(o, path)
                    || dir.is_some_and(|d| {
                        let name = o.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                        let in_s = o.parent().is_some_and(|p| super::tabs::same_file(p, &d.join("s")) || p == d.join("s"));
                        in_s && refs.contains(&ldps_core::model::normalize_name(&format!("s\\{name}")))
                    })
            })
            .collect()
    }

    /// A bar over the text: changes kept from a session that did not close.
    pub(super) fn recovery_bar(&mut self, ui: &mut egui::Ui) {
        let here = self.recovery_here();
        if here.is_empty() {
            return;
        }
        let names: Vec<String> = here
            .iter()
            .map(|&i| {
                let a = &self.shell.recovery[i];
                let o = a.original.as_deref();
                let name = match (o, self.path.as_deref()) {
                    (Some(o), Some(p)) if super::tabs::same_file(o, p) => o.file_name().map_or(String::new(), |n| n.to_string_lossy().into()),
                    (Some(o), _) => format!("s\\{}", o.file_name().map_or(String::new(), |n| n.to_string_lossy().into())),
                    _ => "untitled".into(),
                };
                format!("{name} ({})", ago(a.when))
            })
            .collect();
        let mut restore = false;
        let mut drop = false;
        egui::Frame::NONE
            .fill(ui.visuals().warn_fg_color.gamma_multiply(0.15))
            .inner_margin(egui::Margin::symmetric(10, 6))
            .corner_radius(4)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("Changes not saved when the app last closed: {}", names.join(", ")));
                    restore = ui.button("Restore").on_hover_text("Put the changes back (not saved until you save)").clicked();
                    drop = ui.button("Discard").clicked();
                });
            });
        ui.add_space(4.0);
        for i in here.into_iter().rev() {
            if restore || drop {
                let a = self.shell.recovery.remove(i);
                if restore {
                    self.recover(&a);
                } else {
                    discard(&a);
                }
            }
        }
    }

    /// File > Recover unsaved work: every autosave left, each to restore or discard.
    pub(super) fn recovery_menu(&mut self, ui: &mut egui::Ui) {
        if self.shell.recovery.is_empty() {
            return;
        }
        let mut restore = None;
        let mut drop = vec![];
        ui.menu_button(format!("Recover unsaved work ({})", self.shell.recovery.len()), |ui| {
            for (i, a) in self.shell.recovery.iter().enumerate() {
                ui.horizontal(|ui| {
                    let name = a.original.as_ref().map_or("untitled".into(), |p| p.display().to_string());
                    ui.label(format!("{name}  ({})", ago(a.when)));
                    if ui.small_button("Restore").clicked() {
                        restore = Some(i);
                    }
                    if ui.small_button("Discard").clicked() {
                        drop.push(i);
                    }
                });
            }
            ui.separator();
            if ui.button("Discard all").clicked() {
                drop = (0..self.shell.recovery.len()).collect();
            }
        });
        if let Some(i) = restore {
            let a = self.shell.recovery.remove(i);
            self.recover(&a);
        }
        for i in drop.into_iter().rev() {
            let a = self.shell.recovery.remove(i);
            discard(&a);
        }
    }

    /// Put an autosave's text back: into its tab if it is open (the current
    /// file or a subfile of it, without switching), else into a new tab with
    /// its own path, saved or not. It stays unsaved until saved.
    pub(super) fn recover(&mut self, a: &Autosave) {
        let Ok(text) = std::fs::read_to_string(&a.file) else { return };
        let text = text.replace("\r\n", "\n");
        discard(a);
        let Some(p) = a.original.clone() else {
            self.new_tab();
            self.commit(text, "Recovered changes");
            return self.set_status("Recovered an untitled file: save it to keep it");
        };
        let name = p.file_name().map_or(String::new(), |n| n.to_string_lossy().into());
        match (0..self.tabs.list.len()).find(|&i| self.tab_path(i).is_some_and(|q| super::tabs::same_file(q, &p))) {
            Some(i) if i == self.tabs.active => self.commit(text, "Recovered changes"),
            Some(i) => {
                let s = self.tabs.list[i].stash.as_mut().expect("inactive tabs are stashed");
                let before = std::mem::replace(&mut s.text, text);
                s.history.record(&before, "Recovered changes");
                s.doc = ldps_core::Document::parse(&s.text);
                self.rebuild();
            }
            None => {
                // A subfile of this part, drawn in it; or any other file.
                let sub = self.path.as_deref().and_then(|me| me.parent()).is_some_and(|d| p.parent() == Some(&d.join("s")));
                let on_disk = std::fs::read_to_string(&p).ok().map(|t| t.replace("\r\n", "\n"));
                let id = self.new_tab_id();
                let mut tab = super::tabs::Tab::new(id);
                if sub {
                    tab.root = Some(self.tabs.tree_id());
                    tab.ref_name = Some(ldps_core::model::normalize_name(&format!("s\\{name}")));
                }
                let i = self.push_tab_behind(tab, Some(p.clone()), text, ldps_core::model::Eol::CrLf);
                if let Some(s) = self.tabs.list[i].stash.as_mut() {
                    s.saved_text = on_disk.unwrap_or_default();
                }
                if !sub {
                    self.activate(i);
                }
                self.rebuild();
            }
        }
        self.set_status(format!("Restored the unsaved changes to {name}: save to keep them"));
    }

    fn palette(&mut self, ctx: &egui::Context) {
        let Some(state) = &mut self.shell.palette else { return };
        let q = state.query.to_lowercase();
        let hits: Vec<Action> = Action::ALL
            .iter()
            .copied()
            .filter(|a| a.label().to_lowercase().contains(&q) || a.group().to_lowercase().contains(&q))
            .filter(|&a| a != Action::CommandPalette)
            .collect();
        let (up, down, enter, esc) = ctx.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                i.consume_key(egui::Modifiers::NONE, egui::Key::Enter),
                i.consume_key(egui::Modifiers::NONE, egui::Key::Escape),
            )
        });
        if down {
            state.selected = (state.selected + 1).min(hits.len().saturating_sub(1));
        }
        if up {
            state.selected = state.selected.saturating_sub(1);
        }
        state.selected = state.selected.min(hits.len().saturating_sub(1));
        let mut run = None;
        let mut close = esc;
        let width = 460.0;
        let top = ctx.content_rect().center_top() + egui::vec2(-width / 2.0, 60.0);
        egui::Area::new(egui::Id::unique("palette")).fixed_pos(top).order(egui::Order::Foreground).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_width(width);
                let r = ui.add(egui::TextEdit::singleline(&mut state.query).hint_text("Type a command").desired_width(f32::INFINITY));
                r.request_focus();
                if r.changed() {
                    state.selected = 0;
                }
                ui.separator();
                egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                    for (i, &a) in hits.iter().enumerate() {
                        let key = self.keymap.shortcut(a).map(shortcut_text).unwrap_or_default();
                        let sel = i == state.selected;
                        let r = ui.add(
                            egui::Button::selectable(sel, format!("{}: {}", a.group(), a.label()))
                                .shortcut_text(key)
                                .min_size(egui::vec2(width, 0.0)),
                        );
                        if sel && (up || down) {
                            r.scroll_to_me(None);
                        }
                        if r.clicked() {
                            run = Some(a);
                        }
                    }
                    if hits.is_empty() {
                        ui.label(RichText::new("No matching command").weak());
                    }
                });
            });
        });
        if enter {
            run = hits.get(state.selected).copied();
        }
        if ctx.input(|i| i.pointer.any_pressed())
            && !ctx
                .layer_id_at(ctx.input(|i| i.pointer.interact_pos()).unwrap_or_default())
                .is_some_and(|l| l.id == egui::Id::unique("palette"))
        {
            close = true;
        }
        if run.is_some() || close {
            self.shell.palette = None;
        }
        if let Some(a) = run {
            self.queue(a);
        }
    }
}

/// "Don't save": the autosave for this file is no longer wanted either.
fn shell_discard_current(app: &mut App) {
    clear_autosave(app.path.as_deref());
}

/// The frame of a modal dialog: more room inside than a menu gets.
pub(super) fn dialog_frame(ctx: &egui::Context) -> egui::Frame {
    egui::Frame::popup(&ctx.global_style()).inner_margin(egui::Margin::symmetric(24, 20)).corner_radius(8)
}

/// A dialog's button, a little larger than others; the main one filled
/// with the accent colour.
pub(super) fn dialog_button(ui: &mut egui::Ui, label: &str, main: bool) -> egui::Response {
    let mut b = egui::Button::new(label).min_size(egui::vec2(88.0, 30.0));
    if main {
        b = b.fill(ui.visuals().selection.bg_fill);
    }
    ui.add(b)
}

#[cfg(test)]
mod recovery_tests {
    use super::*;
    use crate::actions::Keymap;
    use crate::dock::Dock;
    use crate::settings::Settings;

    /// A part on disk that refers to `s\ps01.dat` (not on disk), with
    /// autosaves of both and one of the part's text as it is on disk.
    fn setup(tag: &str) -> (App, PathBuf, Vec<Autosave>) {
        let dir = std::env::temp_dir().join(format!("ldps-recover-{tag}-{}", std::process::id()));
        let keep = dir.join("autosave");
        std::fs::create_dir_all(&keep).unwrap();
        let part = dir.join("p.dat");
        let text = "0 P\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\ps01.dat\n";
        std::fs::write(&part, text).unwrap();
        let save = |name: &str, body: &str, original: PathBuf| {
            let f = keep.join(name);
            std::fs::write(&f, body).unwrap();
            Autosave { file: f, original: Some(original), when: SystemTime::now() }
        };
        let list = vec![
            save("p.dat", "0 P changed\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\ps01.dat\n", part.clone()),
            save("ps01.dat", "0 Half\n3 16 0 0 0 1 0 0 0 1 0\n", dir.join("s").join("ps01.dat")),
            save("same.dat", text, part.clone()),
        ];
        let mut app = App::bare(Settings::default(), Keymap::default(), None, Dock::default(), None);
        app.path = Some(part.clone());
        app.set_text(text.into(), true);
        app.saved_text = app.text.clone();
        (app, dir, list)
    }

    #[test]
    fn an_autosave_the_same_as_its_file_is_not_offered() {
        let (_, _, list) = setup("same");
        assert!(worth_keeping(&list[0]) && worth_keeping(&list[1]));
        assert!(!worth_keeping(&list[2]));
    }

    #[test]
    fn the_bar_offers_the_part_and_its_subfile_and_restores_both_without_switching() {
        let (mut app, dir, mut list) = setup("bar");
        list.pop();
        // An autosave of some other file is not offered here.
        let other = dir.join("autosave").join("o.dat");
        std::fs::write(&other, "0 O\n").unwrap();
        list.push(Autosave { file: other, original: Some(dir.join("other.dat")), when: SystemTime::now() });
        app.shell.recovery = list;
        assert_eq!(app.recovery_here(), vec![0, 1]);
        let here = app.tabs.active;
        for i in [1, 0] {
            let a = app.shell.recovery.remove(i);
            app.recover(&a);
        }
        assert_eq!(app.tabs.active, here, "still in the part");
        assert!(app.text.starts_with("0 P changed"));
        assert!(app.dirty());
        // The subfile is a tab of the part, with its own path, not saved yet.
        let sub = app.tabs.list.iter().position(|t| t.ref_name.as_deref() == Some("s/ps01.dat")).expect("a tab for the subfile");
        assert_eq!(app.tab_path(sub), Some(dir.join("s").join("ps01.dat").as_path()));
        assert!(app.tab_dirty(sub));
        // Drawn and checked with the part: no missing file.
        assert!(app.mesh.tris.len() == 1, "the subfile's triangle is drawn");
        assert_eq!(app.shell.recovery.len(), 1, "the other file's autosave stays for File > Recover");
    }
}
