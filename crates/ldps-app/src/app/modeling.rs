//! Bevel (Ctrl+B, and Ctrl+Shift+B for vertices), as in Blender: the mouse
//! sets the width, the wheel or a typed number the segments and width, and
//! the box at the bottom left changes width, segments and profile
//! afterwards. The geometry comes from `ldps_core::meshops::bevel`.

use super::App;
use crate::viewport::{ViewResult, project};
use eframe::egui;
use glam::DVec3;
use ldps_core::meshops::BevelOptions;
use ldps_core::model::{Document, Vertex};

/// A bevel under way.
pub struct BevelRun {
    base_text: String,
    base_doc: Document,
    edges: Vec<(Vertex, Vertex)>,
    verts: Vec<Vertex>,
    centre: DVec3,
    start: Option<egui::Pos2>,
    pub opts: BevelOptions,
    typed: String,
    /// The segments as typed after S.
    typed_segments: String,
    /// Typing goes to the segments (after S), not the width.
    typing_segments: bool,
    /// Wheel notches since the last frame (the app takes them from the view).
    pub wheel: i32,
}

#[derive(Default)]
pub struct BevelState {
    pub run: Option<BevelRun>,
    /// The last bevel, for its box: what it started from and what it made.
    last: Option<(BevelRun, String)>,
    /// Profile for the next bevel (kept between bevels, as Blender does).
    pub profile: f64,
}

impl BevelRun {
    fn clone_for_box(&self) -> BevelRun {
        BevelRun {
            base_text: self.base_text.clone(),
            base_doc: self.base_doc.clone(),
            edges: self.edges.clone(),
            verts: self.verts.clone(),
            centre: self.centre,
            start: None,
            opts: self.opts,
            typed: String::new(),
            typed_segments: String::new(),
            typing_segments: false,
            wheel: 0,
        }
    }
}

impl App {
    pub(super) fn bevel_running(&self) -> bool {
        self.tools.bevel.run.is_some()
    }

    /// Ctrl+B: bevel the selected edges; Ctrl+Shift+B: the selected vertices.
    pub(super) fn begin_bevel(&mut self, vertices: bool) {
        if self.tools.grab.is_some() || self.tools.draw.on {
            return;
        }
        let t = self.topo();
        let (edges, verts): (Vec<(Vertex, Vertex)>, Vec<Vertex>) = if vertices {
            (vec![], self.sel.verts.clone())
        } else {
            let es = self.sel_edges(&t).into_iter().map(|e| (t.verts[t.edges[e].a], t.verts[t.edges[e].b])).collect();
            (es, vec![])
        };
        if edges.is_empty() && verts.is_empty() {
            self.status = if vertices { "Bevel vertices: select vertices first".into() } else { "Bevel: select edges first".into() };
            return;
        }
        let pts: Vec<DVec3> =
            edges.iter().flat_map(|(a, b)| [a, b]).chain(verts.iter()).map(|v| DVec3::from(v.f())).collect();
        let centre = pts.iter().sum::<DVec3>() / pts.len() as f64;
        let profile = if self.tools.bevel.profile > 0.0 { self.tools.bevel.profile } else { 0.5 };
        self.tools.bevel.run = Some(BevelRun {
            base_text: self.text.clone(),
            base_doc: self.doc.clone(),
            edges,
            verts,
            centre,
            start: self.tools.last_pointer,
            opts: BevelOptions { width: 0.0, segments: 1, profile },
            typed: String::new(),
            typed_segments: String::new(),
            typing_segments: false,
            wheel: 0,
        });
        self.status = "Bevel: move the mouse for the width, wheel for segments; type a width, or S then segments; click or Enter keeps, Esc cancels".into();
    }

    /// One frame of a bevel under way. Returns false when none is.
    pub(super) fn bevel_frame(&mut self, ui: &egui::Ui, v: &ViewResult) -> bool {
        let Some(mut run) = self.tools.bevel.run.take() else { return false };
        let typing = ui.ctx().egui_wants_keyboard_input();
        let key = |k: egui::Key| !typing && ui.input(|i| i.key_pressed(k));
        let ctrl = ui.input(|i| i.modifiers.command);
        let pointer = v.response.hover_pos().or_else(|| ui.input(|i| i.pointer.latest_pos()));
        // Typed width.
        if !typing {
            let text: String = ui.input(|i| {
                i.events
                    .iter()
                    .filter_map(|e| match e {
                        egui::Event::Text(t) => Some(t.clone()),
                        _ => None,
                    })
                    .collect()
            });
            // S: type the segments; W: back to the width (as in Blender).
            if key(egui::Key::S) || key(egui::Key::W) {
                run.typing_segments = key(egui::Key::S);
                if run.typing_segments {
                    run.typed_segments.clear();
                }
            }
            let field = if run.typing_segments { &mut run.typed_segments } else { &mut run.typed };
            field.extend(text.chars().filter(|c| c.is_ascii_digit() || *c == '.'));
            if key(egui::Key::Backspace) {
                field.pop();
            }
        }
        if run.typing_segments
            && let Ok(n) = run.typed_segments.parse::<usize>()
        {
            run.opts.segments = n.clamp(1, 32);
        }
        run.opts.segments = (run.opts.segments as i32 + std::mem::take(&mut run.wheel)).clamp(1, 32) as usize;
        // Width from how far the pointer is from the middle, compared with
        // where it started: LDU per pixel at the middle.
        let cs = project(&v.view_proj, v.rect, run.centre.to_array());
        let right = {
            let c = self.viewport.camera;
            (c.target - c.eye()).cross(c.up_hint()).normalize()
        };
        let cs1 = project(&v.view_proj, v.rect, (run.centre + right).to_array());
        if run.start.is_none() {
            run.start = pointer;
        }
        run.opts.width = match (run.typed.parse::<f64>().ok(), cs, cs1, pointer, run.start) {
            (Some(w), ..) => w,
            (None, Some(c), Some(c1), Some(p), Some(s)) => {
                let per_ldu = c.distance(c1).max(1e-3) as f64;
                let w = ((p.distance(c) - s.distance(c)) as f64 / per_ldu).max(0.0);
                let step = self.tools.grid / 10.0;
                if ctrl || step <= 0.0 { w } else { (w / step).round() * step }
            }
            _ => run.opts.width,
        };
        self.apply_bevel(&run);
        let typed = match (run.typing_segments, run.typed.is_empty()) {
            (true, _) => format!("  [segments: {}]", run.typed_segments),
            (false, true) => String::new(),
            (false, false) => format!("  [width: {}]", run.typed),
        };
        self.status = format!(
            "Bevel width {:.3}, {} segment(s){typed}  (wheel or S: segments, W: width)",
            run.opts.width, run.opts.segments
        );
        if let (Some(c), Some(p)) = (cs, pointer) {
            ui.painter_at(v.rect).line_segment([c, p], egui::Stroke::new(1.0, egui::Color32::from_white_alpha(120)));
        }
        if key(egui::Key::Escape) || v.response.secondary_clicked() {
            self.text = run.base_text.clone();
            self.rebuild();
            self.status = "Bevel cancelled".into();
        } else if key(egui::Key::Enter) || v.response.clicked() {
            if self.text != run.base_text {
                self.history.record(&run.base_text, "Bevel");
                self.last_text = self.text.clone();
                self.tools.bevel.last = Some((run.clone_for_box(), self.text.clone()));
                self.sel = Default::default();
                self.status = format!("Bevel done: width {:.3}, {} segment(s)", run.opts.width, run.opts.segments);
            } else {
                self.status = "Bevel: nothing to do at width 0".into();
            }
        } else {
            self.tools.bevel.run = Some(run);
        }
        true
    }

    /// The document with this bevel, shown live.
    fn apply_bevel(&mut self, run: &BevelRun) {
        let places = self.config.precision.coords;
        match ldps_core::meshops::bevel(&run.base_doc, &run.edges, &run.verts, run.opts, places) {
            Ok(edits) => {
                let mut doc = run.base_doc.clone();
                doc.apply(&edits);
                let text = doc.to_text();
                if text != self.text {
                    self.text = text;
                    self.rebuild();
                }
            }
            Err(e) => self.status = e,
        }
    }

    /// The box over the bottom left for the last bevel: width, segments and
    /// profile, changing it in place (one undo step still).
    pub(super) fn last_bevel_box(&mut self, ui: &egui::Ui, view: egui::Rect) {
        let Some((run, made)) = &self.tools.bevel.last else { return };
        if *made != self.text || self.geo.last.is_some() || self.bevel_running() {
            self.tools.bevel.last = None;
            return;
        }
        let mut o = run.opts;
        let mut close = false;
        egui::Area::new(egui::Id::unique("ldps-last-bevel"))
            .pivot(egui::Align2::LEFT_BOTTOM)
            .fixed_pos(view.left_bottom() + egui::vec2(10.0, -10.0))
            .constrain_to(view)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(260.0);
                    ui.horizontal(|ui| {
                        ui.strong("Bevel");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            close = ui.add(egui::Button::new("🗙").frame(false)).on_hover_text("Done").clicked();
                        });
                    });
                    egui::Grid::new("last-bevel").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
                        ui.label("Width");
                        ui.add(egui::DragValue::new(&mut o.width).range(0.0..=1000.0).speed(0.05).suffix(" LDU"));
                        ui.end_row();
                        ui.label("Segments");
                        ui.add(egui::DragValue::new(&mut o.segments).range(1..=32).speed(0.1));
                        ui.end_row();
                        ui.label("Profile");
                        ui.add(egui::Slider::new(&mut o.profile, 0.05..=0.95).step_by(0.01))
                            .on_hover_text("0.5 round, 0.25 straight, higher squarer, lower hollow");
                        ui.end_row();
                    });
                });
            });
        if close {
            self.tools.bevel.last = None;
            return;
        }
        if o != run.opts {
            let mut run = run.clone_for_box();
            run.opts = o;
            self.tools.bevel.profile = o.profile;
            // Back to before the bevel, then the new one as its own step.
            self.undo();
            self.apply_bevel(&run);
            if self.text != run.base_text {
                self.history.record(&run.base_text, "Bevel");
                self.last_text = self.text.clone();
            }
            let made = self.text.clone();
            self.tools.bevel.last = Some((run, made));
        }
    }
}
