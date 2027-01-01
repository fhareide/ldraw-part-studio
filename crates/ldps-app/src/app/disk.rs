//! Files on disk: notice when another program changes or deletes an open
//! file or a subfile the part uses, and open files dropped on the window.
//!
//! No watcher: the modification times of the open files and of the
//! subfiles next to the part are looked at every two seconds while the
//! window has focus, and those of the library's files too when the window
//! gets focus back. A file whose time changed is read and its text compared,
//! so saving it here, or touching it, is not taken for a change.
//!
//! - An open file without unsaved changes is read again, as one undo step.
//! - With unsaved changes, the user is asked: reload, or keep theirs.
//! - A deleted file stays open, marked as not saved.

use super::*;
use eframe::egui;
use ldps_core::disk::{DiskChange, FileStamp, compare, stamp};
use std::path::Path;

/// How often to look while the window has focus.
const EVERY: Duration = Duration::from_secs(2);

pub(super) struct DiskState {
    /// Each open file's stamp when last read, saved or seen to be the same.
    seen: HashMap<PathBuf, FileStamp>,
    /// Files changed on disk while they have unsaved changes here: the
    /// tab, and the file's text and line ending now. The first is asked about.
    pub(super) ask: Vec<(u64, String, Eol)>,
    last: Instant,
}

impl Default for DiskState {
    fn default() -> Self {
        DiskState { seen: HashMap::new(), ask: vec![], last: Instant::now() }
    }
}

/// What a dropped file is opened as.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Dropped {
    LDraw,
    Obj,
    Other,
}

pub(super) fn dropped_kind(path: &Path) -> Dropped {
    match path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).as_deref() {
        Some("dat" | "ldr" | "mpd") => Dropped::LDraw,
        Some("obj") => Dropped::Obj,
        _ => Dropped::Other,
    }
}

/// Whether a file is a model of many parts (`.mpd`): a whole set takes
/// gigabytes and seconds per step, so it only opens when asked for.
pub(super) fn is_model(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("mpd"))
}

impl App {
    /// Once a frame: look at the files on disk when it is time, and open
    /// files dropped on the window.
    pub(super) fn disk_frame(&mut self, ctx: &egui::Context) {
        let (got_focus, focused, dropped, hovering) = ctx.input(|i| {
            (
                i.events.iter().any(|e| matches!(e, egui::Event::WindowFocused(true))),
                i.focused,
                i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect::<Vec<PathBuf>>(),
                !i.raw.hovered_files.is_empty(),
            )
        });
        if got_focus || (focused && self.disk.last.elapsed() >= EVERY) {
            self.check_disk(got_focus);
        } else {
            self.note_new_files();
        }
        for p in dropped {
            self.open_dropped(&p);
        }
        if hovering {
            let rect = ctx.content_rect();
            let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("ldps-drop-files")));
            painter.rect_filled(rect, 0.0, egui::Color32::from_black_alpha(140));
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Drop to open (.dat, .ldr, .mpd) or import (.obj)",
                egui::FontId::proportional(20.0),
                egui::Color32::WHITE,
            );
        }
        self.disk_dialog(ctx);
    }

    /// Remember how each newly opened file is on disk, so a later change is
    /// noticed (cheap: only files not seen yet are looked at).
    fn note_new_files(&mut self) {
        for i in 0..self.tabs.list.len() {
            if let Some(p) = self.tab_path(i)
                && !self.disk.seen.contains_key(p)
                && let Some(st) = stamp(p)
            {
                let p = p.to_path_buf();
                self.disk.seen.insert(p, st);
            }
        }
    }

    /// Look for files changed on disk: the open files and the subfiles the
    /// part uses (`library`: the library's files too).
    pub(super) fn check_disk(&mut self, library: bool) {
        self.disk.last = Instant::now();
        let mut rebuild = false;
        let mut said = vec![];
        for i in 0..self.tabs.list.len() {
            let Some(path) = self.tab_path(i).map(Path::to_path_buf) else { continue };
            let Some(&seen) = self.disk.seen.get(&path) else {
                if let Some(st) = stamp(&path) {
                    self.disk.seen.insert(path, st);
                }
                continue;
            };
            let id = self.tabs.list[i].id;
            let saved = self.tab_saved_text(i).to_string();
            let mut eol = Eol::CrLf;
            let (change, text) = compare(&path, seen, &saved, |p| {
                tabs::read_ldraw(p).ok().map(|(t, e)| {
                    eol = e;
                    t
                })
            });
            let name = self.tab_title(i);
            match change {
                DiskChange::Same => {}
                DiskChange::Touched(now) => {
                    self.disk.seen.insert(path, now);
                }
                DiskChange::Changed(now) => {
                    self.disk.seen.insert(path, now);
                    let text = text.unwrap_or_default();
                    if self.tab_dirty(i) {
                        self.disk.ask.retain(|(t, _, _)| *t != id);
                        self.disk.ask.push((id, text, eol));
                    } else {
                        self.reload_tab(i, text, eol);
                        rebuild = true;
                        said.push(format!("{name} was changed by another program: read again (Undo goes back)"));
                    }
                }
                DiskChange::Deleted => {
                    self.disk.seen.remove(&path);
                    self.disk.ask.retain(|(t, _, _)| *t != id);
                    self.set_tab_saved_text(i, String::new());
                    said.push(format!("{name} was deleted or moved by another program: still open here, not saved"));
                }
            }
        }
        let subfiles = self.cache.forget_changed(library);
        if subfiles > 0 {
            rebuild = true;
            said.push(format!("{subfiles} subfile{} changed on disk: read again", if subfiles == 1 { "" } else { "s" }));
        }
        if rebuild {
            self.rebuild();
        }
        if !said.is_empty() {
            self.set_status(said.join(". "));
        }
    }

    fn tab_saved_text(&self, i: usize) -> &str {
        if i == self.tabs.active { &self.saved_text } else { self.tabs.list[i].stash.as_ref().map_or("", |s| s.saved_text.as_str()) }
    }

    fn set_tab_saved_text(&mut self, i: usize, text: String) {
        if i == self.tabs.active {
            self.saved_text = text;
        } else if let Some(s) = self.tabs.list[i].stash.as_mut() {
            s.saved_text = text;
        }
    }

    /// Put the file's text from disk in tab `i`, as one undo step. The
    /// caller rebuilds the 3D view.
    fn reload_tab(&mut self, i: usize, text: String, eol: Eol) {
        const LABEL: &str = "Reload from disk";
        if i == self.tabs.active {
            if text != self.text {
                self.history.record(&self.text, LABEL);
            }
            self.saved_text = text.clone();
            self.text = text;
            self.eol = eol;
            // Line numbers may mean other lines now.
            self.sel = Selection::default();
            self.tools.grab = None;
            self.last_text = self.text.clone();
        } else if let Some(s) = self.tabs.list[i].stash.as_mut() {
            if text != s.text {
                s.history.record(&s.text, LABEL);
            }
            s.doc = Document::parse(&text);
            s.saved_text = text.clone();
            s.text = text;
            s.eol = eol;
        }
    }

    /// Ask about the first file changed on disk while it has unsaved changes.
    fn disk_dialog(&mut self, ctx: &egui::Context) {
        if self.confirm.is_some() {
            return;
        }
        // Tabs closed since are not asked about.
        let tabs = &self.tabs;
        self.disk.ask.retain(|(id, _, _)| tabs.index_of(*id).is_some());
        let Some((id, _, _)) = self.disk.ask.first() else { return };
        let Some(i) = self.tabs.index_of(*id) else { return };
        let name = self.tab_title(i);
        let mut answer = None;
        egui::Modal::new(egui::Id::unique("ldps-disk-changed")).frame(shell::dialog_frame(ctx)).show(ctx, |ui| {
            ui.set_width(440.0);
            ui.heading("Changed on disk");
            ui.add_space(10.0);
            ui.label(format!("Another program changed {name}, and it has changes here that are not saved."));
            ui.add_space(6.0);
            ui.label("Reload reads the file again; your changes stay in Undo. Keep mine keeps your text; saving it replaces the file.");
            ui.add_space(20.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                if shell::dialog_button(ui, "Keep mine", true).clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    answer = Some(false);
                }
                if shell::dialog_button(ui, "Reload", false).clicked() {
                    answer = Some(true);
                }
            });
        });
        if let Some(reload) = answer {
            self.answer_disk(reload);
        }
    }

    /// Answer the first question about a file changed on disk.
    pub(super) fn answer_disk(&mut self, reload: bool) {
        if self.disk.ask.is_empty() {
            return;
        }
        let (id, text, eol) = self.disk.ask.remove(0);
        let Some(i) = self.tabs.index_of(id) else { return };
        if reload {
            self.reload_tab(i, text, eol);
            self.rebuild();
            self.set_status(format!("{} read again from disk (Undo brings your changes back)", self.tab_title(i)));
        } else {
            // What is on disk is what "not saved" is measured against now.
            self.set_tab_saved_text(i, text);
        }
    }

    /// Open a file dropped on the window.
    pub(super) fn open_dropped(&mut self, path: &Path) {
        match dropped_kind(path) {
            Dropped::LDraw => self.open_in_tab(path.to_path_buf()),
            Dropped::Obj => self.ask_obj_import(path),
            Dropped::Other => self.set_status(format!("Can't open {}: drop .dat, .ldr, .mpd or .obj files", path.display())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropped_files_by_extension() {
        assert_eq!(dropped_kind(Path::new("C:/x/3001.DAT")), Dropped::LDraw);
        assert_eq!(dropped_kind(Path::new("a.ldr")), Dropped::LDraw);
        assert_eq!(dropped_kind(Path::new("a.mpd")), Dropped::LDraw);
        assert_eq!(dropped_kind(Path::new("mesh.Obj")), Dropped::Obj);
        assert_eq!(dropped_kind(Path::new("a.png")), Dropped::Other);
        assert_eq!(dropped_kind(Path::new("README")), Dropped::Other);
    }
}
