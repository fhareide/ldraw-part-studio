//! Find primitives: look through the plain geometry for what library
//! primitives draw (`ldps_core::primfind`). The finds are listed with a tick
//! box each, and the ticked ones are replaced in one undo step.

use super::App;
use eframe::egui;
use egui::{Color32, RichText};
use ldps_core::Document;
use ldps_core::primfind::{self, Find, FindOptions};
use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

pub struct FindState {
    pub opts: FindOptions,
    /// Set by the menu action: start a search when the panel next shows.
    pub start: bool,
    /// A search in the background, and the text it searches.
    running: Option<(Receiver<Vec<Find>>, String)>,
    /// The finds, each with its tick.
    found: Vec<(Find, bool)>,
    /// The text the finds were made from: they only apply to that.
    found_for: String,
    /// What was searched: "the part" or "the selection".
    searched: &'static str,
    searched_once: bool,
    error: Option<String>,
}

impl Default for FindState {
    fn default() -> Self {
        FindState {
            opts: FindOptions::default(),
            start: false,
            running: None,
            found: vec![],
            found_for: String::new(),
            searched: "the part",
            searched_once: false,
            error: None,
        }
    }
}

impl App {
    fn find_start(&mut self, ctx: &egui::Context) {
        let f = &mut self.panes.prims.find;
        f.error = None;
        let Some(lib) = self.library.clone() else {
            f.error = Some("No LDraw library: set it in Settings > General".into());
            return;
        };
        let doc = self.doc.clone();
        let scope: Option<BTreeSet<usize>> = (!self.sel.lines.is_empty()).then(|| self.sel.lines.clone());
        f.searched = if scope.is_some() { "the selection" } else { "the part" };
        let opts = f.opts;
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let load = |n: &str| lib.resolve(n).and_then(|p| std::fs::read(p).ok()).map(|b| Arc::new(Document::from_bytes(&b)));
            let finds = primfind::find(&doc, scope.as_ref(), opts, &load);
            let _ = tx.send(finds);
            ctx.request_repaint();
        });
        f.running = Some((rx, self.text.clone()));
    }

    fn find_poll(&mut self) {
        let f = &mut self.panes.prims.find;
        let Some((rx, text)) = &f.running else { return };
        match rx.try_recv() {
            Ok(finds) => {
                f.found_for = text.clone();
                f.found = finds.into_iter().map(|x| {
                    let tick = !x.changes_shape;
                    (x, tick)
                }).collect();
                f.searched_once = true;
                f.running = None;
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                f.error = Some("The search stopped with an error".into());
                f.running = None;
            }
        }
    }

    fn find_apply(&mut self) {
        let f = &mut self.panes.prims.find;
        if f.found_for != self.text {
            f.error = Some("The part changed since the search: find again".into());
            return;
        }
        let ticked: Vec<&Find> = f.found.iter().filter(|(_, t)| *t).map(|(x, _)| x).collect();
        let n = ticked.len();
        let lines: usize = ticked.iter().map(|x| x.removes.len()).sum();
        let edits = primfind::apply(&ticked, self.config.precision);
        f.found.clear();
        f.searched_once = false;
        self.sel.lines.clear();
        self.sel.verts.clear();
        self.commit_edits(&edits, "Replace with primitives");
        self.set_status(format!("Replaced {lines} lines with {n} primitive find{}", if n == 1 { "" } else { "s" }));
    }

    /// Select a find's lines, so the view and the editor show them.
    fn find_show(&mut self, k: usize) {
        let Some((x, _)) = self.panes.prims.find.found.get(k) else { return };
        let (first, last) = (x.removes[0], *x.removes.last().unwrap_or(&x.removes[0]));
        self.sel.lines = x.removes.iter().copied().collect();
        self.sel.verts.clear();
        self.jump = Some((first, last, false));
    }

    pub(super) fn find_ui(&mut self, ui: &mut egui::Ui) {
        self.find_poll();
        if std::mem::take(&mut self.panes.prims.find.start) && self.panes.prims.find.running.is_none() {
            self.find_start(ui.ctx());
        }
        let f = &mut self.panes.prims.find;
        ui.horizontal(|ui| {
            ui.label("Tolerance").on_hover_text("How far the geometry may be from the primitive");
            ui.add(egui::DragValue::new(&mut f.opts.tolerance).range(0.001..=1.0).speed(0.005).max_decimals(3).suffix(" LDU"));
        });
        ui.horizontal(|ui| {
            ui.checkbox(&mut f.opts.odd_counts, "Odd segment counts")
                .on_hover_text("Also find circles with 24, 32, ... sides. They are drawn with 16 or 48, which changes the shape a little.");
            ui.checkbox(&mut f.opts.studs, "Studs");
        });
        let what = if self.sel.lines.is_empty() { "Find in the part" } else { "Find in the selection" };
        let mut start = false;
        ui.horizontal(|ui| {
            let busy = f.running.is_some();
            start = ui.add_enabled(!busy, egui::Button::new(what)).clicked();
            if busy {
                ui.spinner();
                ui.label("Searching…");
            }
        });
        if start {
            self.find_start(ui.ctx());
        }
        let f = &mut self.panes.prims.find;
        if let Some(e) = &f.error {
            ui.label(RichText::new(e).color(Color32::from_rgb(230, 90, 90)));
        }
        if !f.searched_once {
            return;
        }
        if f.found.is_empty() {
            ui.label(format!("Nothing found in {}", f.searched));
            return;
        }
        let stale = f.found_for != self.text;
        let lines: usize = f.found.iter().map(|(x, _)| x.removes.len()).sum();
        ui.label(format!("{} finds in {}, {lines} lines", f.found.len(), f.searched));
        let ticked = f.found.iter().filter(|(_, t)| *t).count();
        let mut apply = false;
        ui.horizontal(|ui| {
            if ui.small_button("All").clicked() {
                f.found.iter_mut().for_each(|(_, t)| *t = true);
            }
            if ui.small_button("None").clicked() {
                f.found.iter_mut().for_each(|(_, t)| *t = false);
            }
            let label = format!("Replace {ticked}");
            apply = ui
                .add_enabled(ticked > 0 && !stale, egui::Button::new(label))
                .on_hover_text("Replace the ticked finds with primitives, as one undo step")
                .clicked();
        });
        if stale {
            ui.label(RichText::new("The part changed since the search: find again").color(ui.visuals().warn_fg_color));
        }
        let mut show = None;
        let warn = ui.visuals().warn_fg_color;
        egui::ScrollArea::vertical().id_salt("prim-finds").max_height(320.0).show(ui, |ui| {
            for (k, (x, tick)) in f.found.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.checkbox(tick, "");
                    let mut tip = format!(
                        "{}\n{} lines from line {}\nUp to {:.4} LDU off",
                        x.files.join(" + "),
                        x.removes.len(),
                        x.removes[0] + 1,
                        x.deviation
                    );
                    if x.invert {
                        tip += "\nFaces point inwards: BFC INVERTNEXT";
                    }
                    for n in &x.notes {
                        tip += &format!("\n{n}");
                    }
                    if ui.link(&x.label).on_hover_text(tip).clicked() {
                        show = Some(k);
                    }
                    ui.label(RichText::new(format!("{} lines", x.removes.len())).weak().size(11.0));
                    if x.changes_shape {
                        ui.label(RichText::new("changes shape").color(warn).size(11.0));
                    }
                });
            }
        });
        if let Some(k) = show {
            self.find_show(k);
        }
        if apply {
            self.find_apply();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dock::Dock;
    use crate::actions::Keymap;
    use crate::settings::Settings;
    use ldps_core::Library;
    use ldps_core::primitives::{Family, Resolution, generate};

    /// A library with just the 16-segment cylinder.
    fn library() -> Arc<Library> {
        let root = std::env::temp_dir().join(format!("ldps-findprims-{}", std::process::id()));
        std::fs::create_dir_all(root.join("parts")).unwrap();
        std::fs::create_dir_all(root.join("p")).unwrap();
        let (name, text) = generate(Family::Cylinder, 16, Resolution::Standard, 0, "t", "t").unwrap();
        std::fs::write(root.join("p").join(name), text).unwrap();
        Arc::new(Library::open(&root).unwrap())
    }

    /// A 16-sided cylinder wall, radius 10, height 8, as plain quads.
    fn cylinder() -> String {
        let p = |i: u32, y: f64| {
            let a = std::f64::consts::TAU * i as f64 / 16.0;
            format!("{:.4} {y} {:.4}", 10.0 * a.cos(), 10.0 * a.sin())
        };
        (0..16).map(|i| format!("4 16 {} {} {} {}\n", p(i + 1, 8.0), p(i + 1, 0.0), p(i, 0.0), p(i, 8.0))).collect()
    }

    fn frame(app: &mut App, ctx: &egui::Context) {
        let out = ctx.run_ui(egui::RawInput::default(), |ui| app.find_ui(ui));
        out.drop_without_applying_deltas();
    }

    #[test]
    fn finds_and_replaces_in_one_undo_step() {
        let mut app = App::bare(Settings::default(), Keymap::default(), Some(library()), Dock::default(), None);
        app.set_text(format!("0 Test\n0 BFC CERTIFY CCW\n{}", cylinder()), true);
        let ctx = egui::Context::default();
        app.panes.prims.find.start = true;
        for _ in 0..500 {
            frame(&mut app, &ctx);
            if app.panes.prims.find.running.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let f = &app.panes.prims.find;
        assert_eq!(f.found.len(), 1, "{:?}", f.error);
        assert!(f.found[0].1, "ticked");
        assert_eq!(f.found[0].0.files, vec!["4-4cyli.dat"]);

        // Clicking a find selects its lines.
        app.find_show(0);
        assert_eq!(app.sel.lines.len(), 16);

        app.find_apply();
        let geometry: Vec<&str> = app.doc.lines.iter().filter(|l| l.kind.is_geometry()).map(|l| l.raw.as_str()).collect();
        assert_eq!(geometry, vec!["1 16 0 0 0 10 0 0 0 8 0 0 0 10 4-4cyli.dat"]);
        assert_eq!(app.history.undo_label(), Some("Replace with primitives"));
    }

    #[test]
    fn a_changed_part_is_not_replaced() {
        let mut app = App::bare(Settings::default(), Keymap::default(), Some(library()), Dock::default(), None);
        app.set_text(format!("0 Test\n0 BFC CERTIFY CCW\n{}", cylinder()), true);
        let ctx = egui::Context::default();
        app.panes.prims.find.start = true;
        for _ in 0..500 {
            frame(&mut app, &ctx);
            if app.panes.prims.find.running.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let before = app.text.clone() + "2 24 0 0 0 1 1 1\n";
        app.set_text(before.clone(), true);
        app.find_apply();
        assert_eq!(app.text, before);
        assert!(app.panes.prims.find.error.is_some());
    }
}
