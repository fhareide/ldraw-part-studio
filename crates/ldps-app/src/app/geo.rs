//! The geometry tools window: edger, unificator, rectifier, slicer,
//! intersector and the building tools in `construct` from `ldps_core::tools`, each applied as one undo step.

use super::App;
use eframe::egui;
use ldps_core::edit::centre;
use ldps_core::model::Kind;
use ldps_core::tools::{self, EdgerOptions, IntersectOptions, Plane, RectifierOptions, Surroundings, ToolResult};
use std::collections::BTreeSet;

pub struct GeoState {
    /// Act on the selection only; otherwise on the whole file.
    pub selection_only: bool,
    pub edger: EdgerOptions,
    pub unify_tolerance: f64,
    pub rectifier: RectifierOptions,
    pub slice_axis: usize,
    pub slice_at: f64,
    pub intersect: IntersectOptions,
    /// Options of the building tools (Ytruder, PathTruder, ...).
    pub build: super::construct::BuildState,
}

impl Default for GeoState {
    fn default() -> Self {
        GeoState {
            selection_only: false,
            edger: EdgerOptions::default(),
            unify_tolerance: 0.001,
            rectifier: RectifierOptions::default(),
            slice_axis: 0,
            slice_at: 0.0,
            intersect: IntersectOptions::default(),
            build: Default::default(),
        }
    }
}

impl App {
    /// The lines a tool should act on, or `Err` with a message when the
    /// selection is required but empty.
    fn geo_scope(&self) -> Result<Option<BTreeSet<usize>>, String> {
        if !self.geo.selection_only {
            return Ok(None);
        }
        let lines = self.target_lines();
        if lines.is_empty() { Err("Select some lines first, or untick \"Selection only\"".into()) } else { Ok(Some(lines)) }
    }

    fn run_tool(&mut self, label: &str, make: impl FnOnce(&Self, Option<&BTreeSet<usize>>) -> ToolResult) {
        let scope = match self.geo_scope() {
            Ok(s) => s,
            Err(e) => {
                self.status = e;
                return;
            }
        };
        let r = make(self, scope.as_ref());
        self.commit_edits(&r.edits, label);
        self.status = r.summary;
    }

    /// What referenced subfiles draw, so the edger sees primitives as
    /// neighbours and does not repeat their lines.
    fn surroundings(&self) -> (tools::Segments, tools::Triangles) {
        let from_ref = |s: u32| matches!(self.doc.lines.get(s as usize).map(|l| &l.kind), Some(Kind::Ref(_)));
        let lines = self
            .mesh
            .lines
            .iter()
            .map(|l| (l.source, l.p))
            .chain(self.mesh.conds.iter().map(|c| (c.source, [c.p[0], c.p[1]])))
            .filter(|(s, _)| from_ref(*s))
            .map(|(_, p)| p)
            .collect();
        let faces = self.mesh.tris.iter().filter(|t| from_ref(t.source)).map(|t| t.p).collect();
        (lines, faces)
    }

    fn selection_centre(&self) -> Option<[f64; 3]> {
        let mut pts: Vec<[f64; 3]> = self.sel.verts.iter().map(|v| v.f()).collect();
        for &i in &self.target_lines() {
            pts.extend(self.doc.lines[i].kind.vertices().iter().map(|v| v.f()));
        }
        centre(pts)
    }

    pub(super) fn geo_ui(&mut self, ui: &mut egui::Ui) {
        {
            {
                ui.checkbox(&mut self.geo.selection_only, "Selection only")
                    .on_hover_text("Act on the selected lines (and lines using selected vertices). Otherwise: the whole file.");
                ui.separator();

                ui.strong("Edger");
                ui.horizontal(|ui| {
                    ui.label("Hard edge from");
                    ui.add(egui::DragValue::new(&mut self.geo.edger.hard_deg).range(1.0..=179.0).speed(0.5).suffix("°"));
                })
                .response
                .on_hover_text("Faces folding by more than this get an edge line; softer folds get conditional lines.");
                ui.checkbox(&mut self.geo.edger.conditional, "Conditional lines on softer folds");
                ui.checkbox(&mut self.geo.edger.boundary, "Edge lines on open boundaries");
                if ui.button("Add missing edges").clicked() {
                    let (lines, faces) = self.surroundings();
                    let (opts, p) = (self.geo.edger, self.config.precision);
                    self.run_tool("Edger", |app, scope| {
                        tools::edger(&app.doc, scope, Surroundings { lines: &lines, faces: &faces }, opts, p)
                    });
                }
                ui.separator();

                ui.strong("Unificator");
                ui.horizontal(|ui| {
                    ui.label("Merge vertices closer than");
                    ui.add(egui::DragValue::new(&mut self.geo.unify_tolerance).range(0.0001..=1.0).speed(0.001).max_decimals(4));
                });
                if ui.button("Merge close vertices").clicked() {
                    let tol = self.geo.unify_tolerance;
                    self.run_tool("Unificator", |app, scope| tools::unify(&app.doc, scope, tol));
                }
                ui.separator();

                ui.strong("Rectifier");
                ui.horizontal(|ui| {
                    ui.label("Flat within");
                    ui.add(egui::DragValue::new(&mut self.geo.rectifier.coplanar_deg).range(0.0..=10.0).speed(0.05).suffix("°"));
                });
                if ui.button("Join triangles into quads").clicked() {
                    let opts = self.geo.rectifier;
                    self.run_tool("Rectifier", |app, scope| tools::rectify(&app.doc, scope, opts));
                }
                ui.separator();

                ui.strong("Slice");
                ui.horizontal(|ui| {
                    for (k, n) in ["X", "Y", "Z"].iter().enumerate() {
                        ui.selectable_value(&mut self.geo.slice_axis, k, *n);
                    }
                    ui.label("=");
                    ui.add(egui::DragValue::new(&mut self.geo.slice_at).speed(0.1).max_decimals(4));
                    if ui.small_button("centre").on_hover_text("Use the centre of the selection").clicked()
                        && let Some(c) = self.selection_centre()
                    {
                        self.geo.slice_at = (c[self.geo.slice_axis] * 1e4).round() / 1e4;
                    }
                });
                if ui.button("Split along the plane").clicked() {
                    let plane = Plane::axis(self.geo.slice_axis, self.geo.slice_at);
                    let p = self.config.precision;
                    self.run_tool("Slice", |app, scope| tools::slice(&app.doc, scope, plane, p));
                }
                ui.separator();

                ui.strong("Intersector");
                ui.label("Cuts the selected faces where they pass through other faces.");
                ui.checkbox(&mut self.geo.intersect.both_ways, "Cut the other faces too");
                ui.checkbox(&mut self.geo.intersect.edge_lines, "Edge line along each intersection");
                if ui.button("Intersect selection").clicked() {
                    let lines = self.target_lines();
                    if lines.is_empty() {
                        self.status = "Intersector: select the faces to cut first".into();
                    } else {
                        let r = tools::intersect(&self.doc, &lines, self.geo.intersect, self.config.precision);
                        self.commit_edits(&r.edits, "Intersector");
                        self.status = r.summary;
                    }
                }
                self.construct_ui(ui);
            }
        }
    }

    /// Run a geometry tool from a menu or shortcut, with the current options.
    pub(super) fn run_geo(&mut self, a: crate::actions::Action) {
        use crate::actions::Action;
        match a {
            Action::Edger => {
                let (lines, faces) = self.surroundings();
                let (opts, p) = (self.geo.edger, self.config.precision);
                self.run_tool("Edger", |app, scope| tools::edger(&app.doc, scope, Surroundings { lines: &lines, faces: &faces }, opts, p));
            }
            Action::Unificator => {
                let tol = self.geo.unify_tolerance;
                self.run_tool("Unificator", |app, scope| tools::unify(&app.doc, scope, tol));
            }
            Action::Rectifier => {
                let opts = self.geo.rectifier;
                self.run_tool("Rectifier", |app, scope| tools::rectify(&app.doc, scope, opts));
            }
            Action::Slice => {
                let plane = Plane::axis(self.geo.slice_axis, self.geo.slice_at);
                let p = self.config.precision;
                self.run_tool("Slice", |app, scope| tools::slice(&app.doc, scope, plane, p));
            }
            Action::Intersector => {
                let lines = self.target_lines();
                if lines.is_empty() {
                    self.status = "Intersector: select the faces to cut first".into();
                } else {
                    let r = tools::intersect(&self.doc, &lines, self.geo.intersect, self.config.precision);
                    self.commit_edits(&r.edits, "Intersector");
                    self.status = r.summary;
                }
            }
            _ => {}
        }
    }
}
