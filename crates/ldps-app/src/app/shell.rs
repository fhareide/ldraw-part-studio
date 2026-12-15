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
    pub show_shortcuts: bool,
    pub close_now: bool,
    /// Autosaves found at start, offered for recovery.
    pub recovery: Vec<Autosave>,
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

pub fn find_autosaves() -> Vec<Autosave> {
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
                let mut v = on;
                ui.add_enabled(enabled, egui::Checkbox::new(&mut v, label))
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
                for a in [New, Open] {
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
                            if p.is_file() {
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
                for a in [Duplicate, Delete] {
                    self.menu_item(ui, a);
                }
                self.menu_item(ui, ToggleMoveAdjacent);
                ui.separator();
                self.menu_item(ui, CommandPalette);
                self.menu_item(ui, Settings);
            });
            ui.menu_button("Select", |ui| {
                for a in [SelectAll, SelectNone, SelectInverse] {
                    self.menu_item(ui, a);
                }
                ui.separator();
                for a in [SelectConnected, SelectSameColour, SelectSameType] {
                    self.menu_item(ui, a);
                }
                ui.separator();
                for a in [ModePrimitives, ModeVertices] {
                    self.menu_item(ui, a);
                }
            });
            ui.menu_button("View", |ui| {
                for a in [FrameAll, FrameSelection] {
                    self.menu_item(ui, a);
                }
                ui.menu_button("View from", |ui| {
                    for a in [ViewFront, ViewBack, ViewLeft, ViewRight, ViewTop, ViewBottom, ViewIso] {
                        self.menu_item(ui, a);
                    }
                });
                self.menu_item(ui, ToggleOrtho);
                ui.separator();
                for a in [
                    ToggleFaces,
                    ToggleEdges,
                    ToggleConds,
                    ToggleAllConds,
                    ToggleBfc,
                    ToggleLighting,
                    ToggleSmooth,
                    ToggleAxes,
                    ToggleContext,
                    NextCopy,
                ] {
                    self.menu_item(ui, a);
                }
                ui.separator();
                for a in [ZoomIn, ZoomOut, ZoomReset] {
                    self.menu_item(ui, a);
                }
            });
            ui.menu_button("Geometry", |ui| {
                for a in [Move, Create, CreateCond] {
                    self.menu_item(ui, a);
                }
                ui.separator();
                for a in [Merge, MergeAverage, SnapToGrid] {
                    self.menu_item(ui, a);
                }
                ui.separator();
                for a in [Flip, MirrorX, MirrorY, MirrorZ] {
                    self.menu_item(ui, a);
                }
            });
            ui.menu_button("Tools", |ui| {
                for a in [Edger, Unificator, Rectifier, Slice, Intersector, Isecalc] {
                    self.menu_item(ui, a);
                }
                ui.separator();
                for a in [Ytruder, PathTruder, Lines2Pattern, MeshReducer, SplitQuads] {
                    self.menu_item(ui, a);
                }
                ui.separator();
                for a in [InlineSubfile, MakeSubfile, SymmetrySplit, Primgen] {
                    self.menu_item(ui, a);
                }
                ui.separator();
                self.menu_item(ui, Measure);
                ui.separator();
                for a in [FixAll, RoundAll] {
                    self.menu_item(ui, a);
                }
            });
            ui.menu_button("Window", |ui| {
                for p in Pane::all() {
                    let mut open = self.dock.is_open(p);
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
            ui.menu_button("Help", |ui| {
                for a in [Shortcuts, LdrawSpec] {
                    self.menu_item(ui, a);
                }
                ui.separator();
                self.menu_item(ui, About);
            });
        });
    }

    pub(super) fn main_toolbar(&mut self, ui: &mut egui::Ui) {
        use Action::*;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let button = |ui: &mut egui::Ui, app: &mut App, a: Action, text: &str| {
                let key = app.keymap.text(a);
                let tip = if key.is_empty() { a.label().to_string() } else { format!("{}  ({key})", a.label()) };
                if ui.add_enabled(app.enabled(a), egui::Button::new(text)).on_hover_text(tip).clicked() {
                    app.queue(a);
                }
            };
            button(ui, self, New, "New");
            button(ui, self, Open, "Open");
            button(ui, self, Save, "Save");
            ui.separator();
            button(ui, self, Undo, "Undo");
            button(ui, self, Redo, "Redo");
            ui.separator();
            button(ui, self, FixAll, "Fix all");
            button(ui, self, RoundAll, "Round");
            button(ui, self, Edger, "Edger");
            ui.separator();
            button(ui, self, CommandPalette, "Commands...");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                button(ui, self, Settings, "Settings");
            });
        });
    }

    pub(super) fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let fresh = self.status_time.elapsed().as_secs() < 8;
            let msg = RichText::new(&self.status);
            ui.label(if fresh { msg } else { msg.weak() });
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
                ui.label(RichText::new(format!("built in {:.1} ms", self.build_ms)).weak());
                ui.separator();
                ui.label(format!("{} triangles", self.mesh.tris.len()));
                ui.separator();
                ui.label(format!("Ln {}/{}", self.cursor_line + 1, self.doc.lines.len()));
                ui.separator();
                let p = self.config.precision;
                ui.label(RichText::new(format!("{}/{} decimals", p.coords, p.matrix)).weak())
                    .on_hover_text("Coordinate / matrix decimals (Settings > Precision)");
            });
        });
    }

    /// Modal dialogs and floating windows.
    pub(super) fn dialogs(&mut self, ctx: &egui::Context) {
        if let Some(after) = self.confirm.clone() {
            let mut answer = None;
            egui::Modal::new(egui::Id::unique("confirm-save")).show(ctx, |ui| {
                ui.set_width(380.0);
                ui.heading("Save changes?");
                ui.add_space(6.0);
                ui.label(format!("{} has changes that are not saved.", self.file_name()));
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() {
                        answer = Some(0);
                    }
                    if ui.button("Don't save").clicked() {
                        answer = Some(1);
                    }
                    if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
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

        if !self.shell.recovery.is_empty() {
            let mut done: Vec<usize> = vec![];
            let mut open: Option<usize> = None;
            egui::Window::new("Recover unsaved work")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.label("These changes were saved automatically but never saved to their file:");
                    ui.add_space(6.0);
                    for (i, a) in self.shell.recovery.iter().enumerate() {
                        ui.horizontal(|ui| {
                            let name = a.original.as_ref().map_or("untitled".into(), |p| p.display().to_string());
                            ui.label(format!("{name}  ({})", ago(a.when)));
                            if ui.button("Recover").clicked() {
                                open = Some(i);
                            }
                            if ui.button("Discard").clicked() {
                                done.push(i);
                            }
                        });
                    }
                    ui.add_space(6.0);
                    if ui.button("Discard all").clicked() {
                        done = (0..self.shell.recovery.len()).collect();
                    }
                });
            if let Some(i) = open {
                let a = self.shell.recovery.remove(i);
                self.recover(&a);
            }
            for i in done.into_iter().rev() {
                let a = self.shell.recovery.remove(i);
                discard(&a);
            }
        }

        if self.shell.show_about {
            egui::Modal::new(egui::Id::unique("about")).show(ctx, |ui| {
                ui.set_width(400.0);
                ui.heading("LDraw Part Studio");
                ui.label(format!("Version {}", env!("CARGO_PKG_VERSION")));
                ui.add_space(8.0);
                ui.label(
                    "An editor for LDraw parts: text and 3D kept in sync, with the LDraw checks, rounding and geometry tools built in.",
                );
                ui.add_space(6.0);
                ui.label("MIT licence. Inspired by LDPartEditor by Nils Schmidt. LDraw is a trademark of the Estate of James Jessiman.");
                ui.add_space(10.0);
                if ui.button("Close").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    self.shell.show_about = false;
                }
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
                            ("Click", "Pick (Shift adds, Ctrl toggles)"),
                            ("Drag left to right", "Box select, fully inside"),
                            ("Drag right to left", "Box select, touching"),
                            ("Shift / Ctrl + drag", "Add to / remove from the selection"),
                            (orbit, "Orbit"),
                            ("Alt + drag", "Orbit"),
                            (pan, "Pan"),
                            ("Shift + orbit drag", "Pan"),
                            ("Wheel", "Zoom"),
                            ("While moving: X Y Z", "Lock to an axis"),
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
                self.settings_ui.open(&self.settings, &self.keymap);
                self.settings_ui.page = super::settings_ui::Page::Keyboard;
            }
        }

        self.palette(ctx);
    }

    fn recover(&mut self, a: &Autosave) {
        let Ok(text) = std::fs::read_to_string(&a.file) else { return };
        match &a.original {
            Some(p) if p.is_file() => {
                self.open(p.clone());
                self.commit(text, "Recovered changes");
            }
            _ => {
                self.path = None;
                self.set_text(String::new(), true);
                self.commit(text, "Recovered changes");
            }
        }
        discard(a);
        self.set_status("Recovered unsaved changes: save to keep them");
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
