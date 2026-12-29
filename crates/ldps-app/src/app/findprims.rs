//! Find primitives: look through the plain geometry for what library
//! primitives draw (`ldps_core::primfind`). The finds are listed with a tick
//! box each, and the ticked ones are replaced in one undo step. Before and
//! After show the part as it is, with the ticked finds lit, and as it would
//! be, drawn from a copy, before anything is replaced. An import lists its
//! studs here too, rather than replacing them itself.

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
    /// Finds made elsewhere (an import's studs), put first in the next list.
    extra: Vec<Find>,
    /// Comparing: Some(false) lights the ticked finds in the part, Some(true)
    /// draws the part as it would be with them replaced.
    pub compare: Option<bool>,
    pub(super) preview: Option<Preview>,
    previews: u64,
}

/// The part with the ticked finds replaced, for the 3D view only.
pub(super) struct Preview {
    key: (String, Vec<bool>),
    pub mesh: ldps_core::mesh::Mesh,
    pub version: u64,
    /// The primitives' lines in it.
    pub lines: Vec<usize>,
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
            extra: vec![],
            compare: None,
            preview: None,
            previews: 0,
        }
    }
}

impl App {
    fn find_start(&mut self, ctx: &egui::Context) {
        let f = &mut self.panes.prims.find;
        f.error = None;
        let Some(lib) = self.library.clone() else {
            f.error = Some(super::no_library(&self.settings));
            return;
        };
        let doc = self.doc.clone();
        let scope: Option<BTreeSet<usize>> = (!self.sel.lines.is_empty()).then(|| self.sel.lines.clone());
        f.searched = if scope.is_some() { "the selection" } else { "the part" };
        let opts = f.opts;
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let load = |n: &str| lib.resolve(n).and_then(|p| ldps_core::files::read(p).ok()).map(|b| Arc::new(Document::from_bytes(&b)));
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
                // An import's studs first; the search's finds of the same lines
                // (a stud reads as a closed cylinder) give way to them.
                let extra = std::mem::take(&mut f.extra);
                let taken: BTreeSet<usize> = extra.iter().flat_map(|x| x.removes.iter().copied()).collect();
                let finds = finds.into_iter().filter(|x| !x.removes.iter().any(|l| taken.contains(l)));
                f.found = extra.into_iter().chain(finds).map(|x| {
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
        let p = self.building();
        let f = &mut self.panes.prims.find;
        if f.found_for != self.text {
            f.error = Some("The part changed since the search: find again".into());
            return;
        }
        let ticked: Vec<&Find> = f.found.iter().filter(|(_, t)| *t).map(|(x, _)| x).collect();
        let n = ticked.len();
        let lines: usize = ticked.iter().map(|x| x.removes.len()).sum();
        let edits = primfind::apply(&ticked, p);
        f.found.clear();
        f.compare = None;
        f.preview = None;
        f.searched_once = false;
        self.sel.lines.clear();
        self.sel.verts.clear();
        self.commit_edits(&edits, "Replace with primitives");
        self.set_status(format!("Replaced {lines} lines with {n} primitive find{}", if n == 1 { "" } else { "s" }));
    }

    /// After an import: list its studs as finds, search the part for more,
    /// and show the list with the suggestions lit. Nothing is replaced.
    pub(super) fn suggest_after_import(&mut self, studs: &[ldps_core::import::StudBlock]) {
        let f = &mut self.panes.prims.find;
        f.extra = studs
            .iter()
            .map(|b| Find {
                label: "Stud".into(),
                files: vec!["stud.dat".into()],
                colour: b.colour.clone(),
                placed: vec![ldps_core::primitives::Placed {
                    file: "stud.dat".into(),
                    pos: b.at,
                    matrix: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
                }],
                invert: false,
                removes: b.lines.clone(),
                deviation: 0.0,
                changes_shape: false,
                notes: vec!["A stud of the imported mesh (LEGO's are 4.25 high, LDraw's 4)".into()],
                centre: b.at,
                radius: 6.0,
            })
            .collect();
        f.opts.studs = true;
        f.start = true;
        f.compare = Some(false);
        self.dock.show(crate::dock::Pane::Primitives);
    }

    /// While comparing: the mesh to draw instead of the part's, its version
    /// and the lines to light; or the lines to light in the part itself.
    pub(super) fn compare_view(&mut self) -> Option<(bool, u64, Vec<usize>)> {
        let f = &self.panes.prims.find;
        let compare = f.compare?;
        if f.found.is_empty() || f.found_for != self.text {
            return None;
        }
        let ticks: Vec<bool> = f.found.iter().map(|(_, t)| *t).collect();
        if !compare {
            let lines = f.found.iter().filter(|(_, t)| *t).flat_map(|(x, _)| x.removes.iter().copied()).collect();
            return Some((false, self.version, lines));
        }
        let key = (self.text.clone(), ticks);
        if self.panes.prims.find.preview.as_ref().is_none_or(|p| p.key != key) {
            let f = &self.panes.prims.find;
            let ticked: Vec<&Find> = f.found.iter().filter(|(_, t)| *t).map(|(x, _)| x).collect();
            let edits = primfind::apply(&ticked, self.building());
            let added: BTreeSet<String> = edits.iter().flat_map(|e| e.insert.iter().map(|l| l.trim().to_string())).collect();
            let mut doc = self.doc.clone();
            doc.apply(&edits);
            let lines = doc
                .lines
                .iter()
                .enumerate()
                .filter(|(_, l)| matches!(l.kind, ldps_core::model::Kind::Ref(_)) && added.contains(l.raw.trim()))
                .map(|(i, _)| i)
                .collect();
            let base = self.base_dir();
            let mesh = ldps_core::mesh::MeshBuilder {
                library: self.library.as_deref(),
                colours: &self.colours,
                base_dir: base.as_deref(),
                main_colour: ldps_core::model::Colour::Code(self.main_colour),
                cache: &mut self.cache,
                open: None,
                focus: None,
            }
            .build(&doc);
            let f = &mut self.panes.prims.find;
            f.previews += 1;
            // Never the part's own version, so the view uploads it afresh.
            f.preview = Some(Preview { key, mesh, version: (1 << 62) + f.previews, lines });
        }
        let p = self.panes.prims.find.preview.as_ref()?;
        Some((true, p.version, p.lines.clone()))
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
        ui.horizontal_wrapped(|ui| {
            ui.label("Tolerance").on_hover_text("How far the geometry may be from the primitive");
            ui.add(egui::DragValue::new(&mut f.opts.tolerance).range(0.001..=1.0).speed(0.005).max_decimals(3).suffix(" LDU"));
        });
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut f.opts.odd_counts, "Odd segment counts")
                .on_hover_text("Also find circles with 24, 32, ... sides. They are drawn with 16 or 48, which changes the shape a little.");
            ui.checkbox(&mut f.opts.studs, "Studs");
        });
        let what = if self.sel.lines.is_empty() { "Find in the part" } else { "Find in the selection" };
        let mut start = false;
        ui.horizontal_wrapped(|ui| {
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
            ui.label("Show");
            let mut pick = |ui: &mut egui::Ui, v: bool, label: &str, tip: &str| {
                if ui.selectable_label(f.compare == Some(v), label).on_hover_text(tip).clicked() {
                    f.compare = if f.compare == Some(v) { None } else { Some(v) };
                }
            };
            pick(ui, false, "Before", "The part as it is, with the ticked finds lit");
            pick(ui, true, "After", "The part as it would be with the ticked finds replaced (nothing changes until Replace)");
        });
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
        // A folder of its own for each test: tests run at once, and one
        // rewriting a shared file could be read half written by another's search.
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("ldps-findprims-{}-{n}", std::process::id()));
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

    #[test]
    fn an_import_suggests_its_studs_and_after_shows_them_replaced() {
        let mut app = App::bare(Settings::default(), Keymap::default(), Some(library()), Dock::default(), None);
        let stud = "0 // Stud\n3 4 -6 -4 -6 6 -4 -6 6 -4 6\n3 4 -6 -4 -6 6 -4 6 -6 -4 6";
        app.set_text(format!("0 Test\n0 BFC CERTIFY CCW\n{}{stud}", cylinder()), true);
        let first = app.doc.lines.len() - 3;
        let block = ldps_core::import::StudBlock { at: [0.0, 0.0, 0.0], colour: "4".into(), lines: (first..first + 3).collect() };
        app.suggest_after_import(&[block]);
        let ctx = egui::Context::default();
        for _ in 0..500 {
            frame(&mut app, &ctx);
            if app.panes.prims.find.running.is_none() && app.panes.prims.find.searched_once {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let text = app.text.clone();
        let f = &app.panes.prims.find;
        assert_eq!(f.found.len(), 2, "the stud, then the cylinder: {:?}", f.error);
        assert_eq!(f.found[0].0.files, vec!["stud.dat"]);
        // Before: the suggestions lit in the part as it is.
        assert_eq!(f.compare, Some(false));
        let (after, _, lines) = app.compare_view().unwrap();
        assert!(!after);
        assert_eq!(lines.len(), 16 + 3);
        // After: drawn from a copy with both replaced; the part is untouched.
        app.panes.prims.find.compare = Some(true);
        let (after, version, lines) = app.compare_view().unwrap();
        assert!(after && version != app.version);
        assert_eq!(lines.len(), 2, "the two primitives are lit");
        let p = app.panes.prims.find.preview.as_ref().unwrap();
        assert_eq!(p.mesh.tris.len(), 32, "the cylinder primitive only: no stud faces (stud.dat is not in this library)");
        assert_eq!(app.text, text);
        // Unticking the stud: After keeps it as faces.
        app.panes.prims.find.found[0].1 = false;
        let (_, v2, lines) = app.compare_view().unwrap();
        assert!(v2 != version && lines.len() == 1);
        assert_eq!(app.panes.prims.find.preview.as_ref().unwrap().mesh.tris.len(), 32 + 2);
    }
}
