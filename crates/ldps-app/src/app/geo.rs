//! The geometry tools window: edger, unificator, rectifier, slicer,
//! intersector and the building tools in `construct` from `ldps_core::tools`, each applied as one undo step.

use super::App;
use eframe::egui;
use ldps_core::edit::centre;
use ldps_core::model::{Kind, Vertex};
use ldps_core::subdiv::{self, Method, SmoothOptions, SubdivOptions};
use ldps_core::tjunction::{self, Around, TOptions};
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
    /// The tool run last from a menu or shortcut, and the undo depth its
    /// step left and whether it made one, for the "adjust last tool" box in
    /// the 3D view.
    pub last: Option<(crate::actions::Action, usize, bool)>,
    pub last_open: bool,
    /// Split edges: how many new points on each edge.
    pub split_cuts: usize,
    pub subdiv: SubdivOptions,
    pub smooth: SmoothOptions,
    /// What the last split, subdivide or smooth acted on, so adjusting it
    /// afterwards acts on the same geometry.
    pub mesh_input: Option<MeshInput>,
    /// Running the last tool again from its box.
    rerun: bool,
}

/// The geometry a split, subdivide or smooth acts on.
#[derive(Clone, Debug)]
pub enum MeshInput {
    Edges(Vec<(Vertex, Vertex)>),
    /// Document lines of triangles and quads.
    Faces(BTreeSet<usize>),
    Verts(Vec<Vertex>),
}

const HEAD_OPTION: &str = "Conditional lines as on the plain head";
const HEAD_HOVER: &str = "This file is a minifig head: conditional lines go only where the plain head folds, not on the folds of the print.";

impl Default for GeoState {
    fn default() -> Self {
        GeoState {
            selection_only: false,
            edger: EdgerOptions { head: true, ..Default::default() },
            unify_tolerance: 0.001,
            rectifier: RectifierOptions::default(),
            slice_axis: 0,
            slice_at: 0.0,
            intersect: IntersectOptions::default(),
            build: Default::default(),
            last: None,
            last_open: true,
            split_cuts: 1,
            subdiv: SubdivOptions::default(),
            smooth: SmoothOptions::default(),
            mesh_input: None,
            rerun: false,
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

    /// The file is a minifig head by its name (3626..., 28621...) or shape.
    fn is_head(&self) -> bool {
        ldps_core::head::is_head_name(&self.file_name()) || ldps_core::head::is_head_shape(&self.doc)
    }

    /// The Edger's options for this file: the ones for heads only on a head.
    pub(super) fn edger_options(&self) -> EdgerOptions {
        EdgerOptions { head: self.geo.edger.head && self.is_head(), ..self.geo.edger }
    }

    /// What referenced subfiles draw, so the edger sees primitives as
    /// neighbours and does not repeat their lines.
    pub(super) fn surroundings(&self) -> (tools::Segments, tools::CondLines, tools::Triangles) {
        let from_ref = |s: u32| matches!(self.doc.lines.get(s as usize).map(|l| &l.kind), Some(Kind::Ref(_)));
        let lines = self.mesh.lines.iter().filter(|l| from_ref(l.source)).map(|l| l.p).collect();
        let conds = self.mesh.conds.iter().filter(|c| from_ref(c.source)).map(|c| c.p).collect();
        let faces = self.mesh.tris.iter().filter(|t| from_ref(t.source)).map(|t| t.p).collect();
        (lines, conds, faces)
    }

    /// What referenced subfiles draw, for the T-junction tools: their
    /// vertices, and their edge lines (which hide a crack).
    pub(super) fn tjunction_around(&self) -> (Vec<[f64; 3]>, tools::Segments) {
        let from_ref = |s: u32| matches!(self.doc.lines.get(s as usize).map(|l| &l.kind), Some(Kind::Ref(_)));
        let mut points: Vec<[f64; 3]> = vec![];
        for t in self.mesh.tris.iter().filter(|t| from_ref(t.source)) {
            points.extend(t.p);
        }
        let mut lines = vec![];
        for l in self.mesh.lines.iter().filter(|l| from_ref(l.source)) {
            points.extend(l.p);
            lines.push(l.p);
        }
        (points, lines)
    }

    fn tjunction_options(&self, all: bool) -> TOptions {
        TOptions { all, ..Default::default() }
    }

    /// Select the faces with risky T-junctions and say how many there are.
    pub(super) fn find_tjunctions(&mut self) {
        let scope = match self.geo_scope() {
            Ok(s) => s,
            Err(e) => {
                self.status = e;
                return;
            }
        };
        let (points, lines) = self.tjunction_around();
        let around = Around { points: &points, lines: &lines };
        let p = self.config.precision.coords;
        let all = tjunction::find(&self.doc, scope.as_ref(), around, self.tjunction_options(true), p);
        let risky: BTreeSet<usize> = all.iter().filter(|t| t.risky()).map(|t| t.line).collect();
        let n = all.iter().filter(|t| t.risky()).count();
        self.status = if all.is_empty() {
            "T-junctions: none found".into()
        } else {
            format!(
                "T-junctions: {n} just off an edge on {} face(s), selected; {} more exactly on an edge or along an edge line",
                risky.len(),
                all.len() - n
            )
        };
        if !risky.is_empty() {
            self.sel.lines = risky;
            self.sel.verts.clear();
        }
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
                ui.horizontal_wrapped(|ui| {
                    ui.label("Hard edge from");
                    ui.add(egui::DragValue::new(&mut self.geo.edger.hard_deg).range(1.0..=179.0).speed(0.5).suffix("°"));
                })
                .response
                .on_hover_text("Faces folding by more than this get an edge line; softer folds get conditional lines.");
                ui.checkbox(&mut self.geo.edger.conditional, "Conditional lines on softer folds");
                ui.checkbox(&mut self.geo.edger.boundary, "Edge lines on open boundaries");
                if self.is_head() {
                    ui.checkbox(&mut self.geo.edger.head, HEAD_OPTION).on_hover_text(HEAD_HOVER);
                    if ui.button("Add only the head's conditional lines").on_hover_text(HEAD_HOVER).clicked() {
                        self.run_geo_now(crate::actions::Action::HeadLines);
                    }
                }
                if ui.button("Add missing edges").clicked() {
                    let (lines, conds, faces) = self.surroundings();
                    let (opts, p) = (self.edger_options(), self.config.precision);
                    self.run_tool("Edger", |app, scope| {
                        tools::edger(&app.doc, scope, Surroundings { lines: &lines, conds: &conds, faces: &faces }, opts, p)
                    });
                }
                ui.separator();

                ui.strong("Unificator");
                ui.horizontal_wrapped(|ui| {
                    ui.label("Merge vertices closer than");
                    ui.add(egui::DragValue::new(&mut self.geo.unify_tolerance).range(0.0001..=1.0).speed(0.001).max_decimals(4));
                });
                if ui.button("Merge close vertices").clicked() {
                    let tol = self.geo.unify_tolerance;
                    self.run_tool("Unificator", |app, scope| tools::unify(&app.doc, scope, tol));
                }
                ui.separator();

                ui.strong("Rectifier");
                ui.horizontal_wrapped(|ui| {
                    ui.label("Flat within");
                    ui.add(egui::DragValue::new(&mut self.geo.rectifier.coplanar_deg).range(0.0..=10.0).speed(0.05).suffix("°"));
                });
                if ui.button("Join triangles into quads").clicked() {
                    let opts = self.geo.rectifier;
                    self.run_tool("Rectifier", |app, scope| tools::rectify(&app.doc, scope, opts));
                }
                ui.separator();

                ui.strong("Slice");
                ui.horizontal_wrapped(|ui| {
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
                ui.separator();

                ui.strong("T-junctions");
                ui.label("Vertices just off another face's edge, where a crack can show.");
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Find").on_hover_text("Select the faces to split").clicked() {
                        self.find_tjunctions();
                    }
                    if ui.button("Fix").on_hover_text("Split the faces at vertices just off a soft edge").clicked() {
                        self.run_geo_now(crate::actions::Action::FixTJunctions);
                    }
                    if ui.button("Fix all").on_hover_text("Also vertices exactly on an edge, and along edge lines").clicked() {
                        self.run_geo_now(crate::actions::Action::FixAllTJunctions);
                    }
                });
                self.construct_ui(ui);
            }
        }
    }

    /// Run a geometry tool from a menu or shortcut, with the current options,
    /// and offer its options in the 3D view to adjust it afterwards.
    pub(super) fn run_geo(&mut self, a: crate::actions::Action) {
        let before = self.history.undo_labels().len();
        self.run_geo_now(a);
        let after = self.history.undo_labels().len();
        self.geo.last = Some((a, after, after > before));
    }

    /// The "adjust last tool" box: the last tool's options, over the bottom
    /// left of the 3D view. Changing one runs the tool again in place of
    /// its last step.
    pub(super) fn last_tool_box(&mut self, ui: &egui::Ui, view: egui::Rect) {
        use crate::actions::Action;
        let Some((a, depth, stepped)) = self.geo.last else { return };
        if self.history.undo_labels().len() != depth || (stepped && self.history.undo_label() != Some(a.label())) {
            self.geo.last = None; // something else happened since
            return;
        }
        let mut changed = false;
        let mut close = false;
        egui::Area::new(egui::Id::unique("ldps-last-tool"))
            .pivot(egui::Align2::LEFT_BOTTOM)
            .fixed_pos(view.left_bottom() + egui::vec2(10.0, -10.0))
            .constrain_to(view)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(260.0);
                    ui.horizontal(|ui| {
                        let arrow = if self.geo.last_open { "⏷" } else { "⏵" };
                        if ui.add(egui::Button::new(egui::RichText::new(format!("{arrow} {}", a.label())).strong()).frame(false)).clicked()
                        {
                            self.geo.last_open ^= true;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            close = ui.add(egui::Button::new("🗙").frame(false)).on_hover_text("Done").clicked();
                        });
                    });
                    if !self.geo.last_open {
                        return;
                    }
                    let head = self.is_head();
                    let g = &mut self.geo;
                    let deg = |ui: &mut egui::Ui, v: &mut f64, r: std::ops::RangeInclusive<f64>| {
                        ui.add(egui::DragValue::new(v).range(r).speed(0.1).suffix("°")).changed()
                    };
                    egui::Grid::new("last-tool").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
                        match a {
                            Action::Edger => {
                                ui.label("Hard edge above");
                                changed |= deg(ui, &mut g.edger.hard_deg, 1.0..=179.0);
                                ui.end_row();
                                ui.label("Flat below");
                                changed |= deg(ui, &mut g.edger.flat_deg, 0.0..=30.0);
                                ui.end_row();
                                ui.label("");
                                changed |= ui.checkbox(&mut g.edger.conditional, "Conditional lines").changed();
                                ui.end_row();
                                ui.label("");
                                changed |= ui.checkbox(&mut g.edger.boundary, "Border lines").changed();
                                ui.end_row();
                                if head {
                                    ui.label("");
                                    changed |= ui.checkbox(&mut g.edger.head, HEAD_OPTION).on_hover_text(HEAD_HOVER).changed();
                                    ui.end_row();
                                }
                            }
                            Action::Unificator => {
                                ui.label("Merge closer than");
                                changed |= ui
                                    .add(egui::DragValue::new(&mut g.unify_tolerance).range(0.0001..=1.0).speed(0.001).max_decimals(4))
                                    .changed();
                                ui.end_row();
                            }
                            Action::Rectifier => {
                                ui.label("Flat within");
                                changed |= deg(ui, &mut g.rectifier.coplanar_deg, 0.0..=10.0);
                                ui.end_row();
                            }
                            Action::Slice => {
                                ui.label("Axis");
                                ui.horizontal(|ui| {
                                    for (k, n) in ["X", "Y", "Z"].iter().enumerate() {
                                        changed |= ui.selectable_value(&mut g.slice_axis, k, *n).changed();
                                    }
                                });
                                ui.end_row();
                                ui.label("At");
                                changed |= ui.add(egui::DragValue::new(&mut g.slice_at).speed(0.1).max_decimals(4)).changed();
                                ui.end_row();
                            }
                            Action::Intersector => {
                                ui.label("");
                                changed |= ui.checkbox(&mut g.intersect.both_ways, "Cut the other faces too").changed();
                                ui.end_row();
                                ui.label("");
                                changed |= ui.checkbox(&mut g.intersect.edge_lines, "Edge line along cuts").changed();
                                ui.end_row();
                            }
                            Action::SplitEdges => {
                                ui.label("Cuts");
                                changed |= ui.add(egui::DragValue::new(&mut g.split_cuts).range(1..=32).speed(0.1)).changed();
                                ui.end_row();
                            }
                            Action::Subdivide => {
                                ui.label("Method");
                                changed |= egui::ComboBox::from_id_salt("last-subdiv-method")
                                    .selected_text(g.subdiv.method.label())
                                    .show_ui(ui, |ui| {
                                        Method::ALL
                                            .iter()
                                            .fold(false, |c, m| ui.selectable_value(&mut g.subdiv.method, *m, m.label()).changed() | c)
                                    })
                                    .inner
                                    .unwrap_or(false);
                                ui.end_row();
                                ui.label("Levels");
                                changed |= ui.add(egui::DragValue::new(&mut g.subdiv.levels).range(1..=4).speed(0.05)).changed();
                                ui.end_row();
                                ui.label("");
                                changed |= ui
                                    .checkbox(&mut g.subdiv.add_lines, "Lines on new edges")
                                    .on_hover_text("Run the Edger on the new faces: conditional lines on soft folds, edge lines on hard ones")
                                    .changed();
                                ui.end_row();
                            }
                            Action::SmoothVertices => {
                                ui.label("Factor");
                                changed |= ui.add(egui::Slider::new(&mut g.smooth.factor, 0.0..=1.0).step_by(0.01)).changed();
                                ui.end_row();
                                ui.label("Repeat");
                                changed |= ui.add(egui::DragValue::new(&mut g.smooth.iterations).range(1..=100).speed(0.1)).changed();
                                ui.end_row();
                            }
                            _ => {}
                        }
                        if matches!(a, Action::SplitEdges | Action::Subdivide | Action::SmoothVertices) {
                            return;
                        }
                        ui.label("Scope");
                        changed |= egui::ComboBox::from_id_salt("last-scope")
                            .selected_text(if g.selection_only { "Selection" } else { "Whole file" })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut g.selection_only, false, "Whole file").changed()
                                    | ui.selectable_value(&mut g.selection_only, true, "Selection").changed()
                            })
                            .inner
                            .unwrap_or(false);
                        ui.end_row();
                    });
                });
            });
        if close {
            self.geo.last = None;
        } else if changed {
            self.adjust_last_tool();
        }
    }

    /// Run the last tool again, with its options as they are now, in place
    /// of its last step (and on the same geometry for split, subdivide and
    /// smooth).
    pub(super) fn adjust_last_tool(&mut self) {
        let Some((a, _, stepped)) = self.geo.last else { return };
        if stepped {
            self.undo();
        }
        self.geo.rerun = true;
        self.run_geo(a);
        self.geo.rerun = false;
    }

    fn run_geo_now(&mut self, a: crate::actions::Action) {
        use crate::actions::Action;
        match a {
            Action::Edger => {
                let (lines, conds, faces) = self.surroundings();
                let (opts, p) = (self.edger_options(), self.config.precision);
                self.run_tool("Edger", |app, scope| tools::edger(&app.doc, scope, Surroundings { lines: &lines, conds: &conds, faces: &faces }, opts, p));
            }
            Action::HeadLines => {
                let (lines, conds, faces) = self.surroundings();
                let p = self.config.precision;
                self.run_tool("Head lines", |app, scope| {
                    ldps_core::head::head_lines(&app.doc, scope, Surroundings { lines: &lines, conds: &conds, faces: &faces }, p)
                });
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
            Action::FixTJunctions | Action::FixAllTJunctions => {
                let (points, lines) = self.tjunction_around();
                let opts = self.tjunction_options(a == Action::FixAllTJunctions);
                let p = self.config.precision.coords;
                self.run_tool(a.label(), |app, scope| {
                    tjunction::fix(&app.doc, scope, Around { points: &points, lines: &lines }, opts, p)
                });
            }
            Action::SplitEdges | Action::Subdivide | Action::SmoothVertices => self.run_mesh_tool(a),
            _ => {}
        }
    }

    /// What a split, subdivide or smooth acts on: the selection, or (when
    /// adjusting it) what it acted on before.
    fn mesh_input(&mut self, a: crate::actions::Action) -> MeshInput {
        use crate::actions::Action;
        if self.geo.rerun
            && let Some(i) = &self.geo.mesh_input
        {
            return i.clone();
        }
        let t = self.topo();
        let input = match a {
            Action::SplitEdges => {
                let mut es: Vec<(Vertex, Vertex)> =
                    self.sel_edges(&t).into_iter().map(|e| (t.verts[t.edges[e].a], t.verts[t.edges[e].b])).collect();
                es.sort_by(|x, y| (x.0.f(), x.1.f()).partial_cmp(&(y.0.f(), y.1.f())).unwrap_or(std::cmp::Ordering::Equal));
                MeshInput::Edges(es)
            }
            Action::Subdivide => {
                let faces: BTreeSet<usize> = self.sel_faces(&t).into_iter().map(|f| t.faces[f].line).collect();
                self.geo.subdiv.method = subdiv::auto_method(&self.doc, &faces);
                MeshInput::Faces(faces)
            }
            _ => {
                let mut vs = self.sel.verts.clone();
                if vs.is_empty() {
                    for &i in &self.target_lines() {
                        for v in self.doc.lines[i].kind.vertices() {
                            if !vs.contains(v) {
                                vs.push(*v);
                            }
                        }
                    }
                }
                MeshInput::Verts(vs)
            }
        };
        self.geo.mesh_input = Some(input.clone());
        input
    }

    /// Split edges, subdivide or smooth, as one undo step; the result is selected.
    fn run_mesh_tool(&mut self, a: crate::actions::Action) {
        let label = a.label();
        let places = self.config.precision.coords;
        let (edits, verts, summary) = match self.mesh_input(a) {
            MeshInput::Edges(es) if es.is_empty() => {
                self.status = format!("{label}: select edges first");
                return;
            }
            MeshInput::Edges(es) => {
                let r = subdiv::split_edges(&self.doc, &es, self.geo.split_cuts, places);
                (r.edits, r.verts, format!("{label}: {} edge(s), {} new point(s)", es.len(), r.made))
            }
            MeshInput::Faces(fs) => match subdiv::subdivide(&self.doc, &fs, self.geo.subdiv, self.config.precision) {
                Ok(r) => {
                    let s = format!("{label}: {} face(s) into {} ({})", fs.len(), r.faces, self.geo.subdiv.method.label());
                    (r.edits, r.verts, s)
                }
                Err(e) => {
                    self.status = e;
                    return;
                }
            },
            MeshInput::Verts(vs) if vs.is_empty() => {
                self.status = format!("{label}: select vertices first");
                return;
            }
            MeshInput::Verts(vs) => {
                let r = subdiv::smooth(&self.doc, &vs, self.geo.smooth, places);
                (r.edits, r.verts, format!("{label}: {} vertex(es)", vs.len()))
            }
        };
        if edits.is_empty() {
            self.status = format!("{label}: nothing to change");
            return;
        }
        self.commit_edits(&edits, label);
        self.status = summary;
        // Select the result: its vertices, or in line mode the lines made of them.
        let set: std::collections::HashSet<Vertex> = verts.iter().copied().collect();
        if self.tools.mode == super::tools::EditMode::Primitives {
            let lines = (0..self.doc.lines.len()).filter(|&i| {
                let l = &self.doc.lines[i];
                matches!(l.kind, Kind::Tri(_) | Kind::Quad(_) | Kind::Line(_)) && l.kind.vertices().iter().all(|v| set.contains(v))
            });
            self.sel = super::tools::Selection { lines: lines.collect(), ..Default::default() };
        } else {
            self.sel = super::tools::Selection { verts, ..Default::default() };
        }
    }
}
