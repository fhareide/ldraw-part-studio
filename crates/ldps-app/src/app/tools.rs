//! Editing in 3D: selection, grab/move, transforms and polygon tools.
//!
//! Nothing here changes geometry directly. Every operation produces text
//! edits through `ldps_core::edit`, so the text stays the source of truth and
//! every change is one undo step.

use super::App;
use crate::viewport::{ViewResult, project, ray};
use eframe::egui;
use egui::{Color32, Pos2, Stroke};
use glam::DVec3;
use ldps_core::edit::{
    Axis, centre, cond_text, delete_lines, flip_winding, map_vertices, merge_vertices, polygon_text,
    snap_value, transform_lines, transform_vertex, transform_vertices, vertex_users,
};
use ldps_core::mesh::Affine;
use ldps_core::model::{Kind, TextEdit, Vertex};
use ldps_core::{Dec, Document};
use std::collections::{BTreeSet, HashSet};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EditMode {
    Primitives,
    Vertices,
}

#[derive(Default)]
pub struct Selection {
    /// Selected lines (from the text cursor or a pick in 3D).
    pub lines: BTreeSet<usize>,
    /// Selected vertices, in the order they were picked.
    pub verts: Vec<Vertex>,
}

impl Selection {
    pub fn toggle_vert(&mut self, v: Vertex) {
        match self.verts.iter().position(|x| *x == v) {
            Some(i) => {
                self.verts.remove(i);
            }
            None => self.verts.push(v),
        }
    }
}

enum Target {
    Verts(HashSet<Vertex>),
    Lines(BTreeSet<usize>),
}

pub struct Grab {
    base_text: String,
    base_doc: Document,
    target: Target,
    centre: DVec3,
    start: Pos2,
    axis: Option<Axis>,
    delta: [f64; 3],
}

pub struct ToolState {
    pub mode: EditMode,
    pub grid: f64,
    pub grab: Option<Grab>,
    box_start: Option<Pos2>,
    pub show_transform: bool,
    pub move_by: [f64; 3],
    pub rotate_axis: Axis,
    pub rotate_deg: f64,
    pub scale_by: f64,
    pub vertex_edit: [f64; 3],
    /// Vertex positions of the current document, cached per version.
    verts_cache: (u64, Vec<Vertex>),
}

impl Default for ToolState {
    fn default() -> Self {
        ToolState {
            mode: EditMode::Primitives,
            grid: 1.0,
            grab: None,
            box_start: None,
            show_transform: false,
            move_by: [0.0; 3],
            rotate_axis: Axis::Y,
            rotate_deg: 90.0,
            scale_by: 1.0,
            vertex_edit: [0.0; 3],
            verts_cache: (u64::MAX, vec![]),
        }
    }
}

fn axis_dir(a: Axis) -> DVec3 {
    match a {
        Axis::X => DVec3::X,
        Axis::Y => DVec3::Y,
        Axis::Z => DVec3::Z,
    }
}

fn dist_to_segment(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
    (a + ab * t).distance(p)
}

impl App {
    fn vertices(&mut self) -> &[Vertex] {
        if self.tools.verts_cache.0 != self.version {
            let mut v: Vec<Vertex> = vertex_users(&self.doc).into_keys().collect();
            v.sort_by(|a, b| a.f().partial_cmp(&b.f()).unwrap_or(std::cmp::Ordering::Equal));
            self.tools.verts_cache = (self.version, v);
        }
        &self.tools.verts_cache.1
    }

    /// Lines the current selection acts on: selected lines, plus (in vertex
    /// mode) every line that uses a selected vertex.
    pub(super) fn target_lines(&self) -> BTreeSet<usize> {
        let mut lines = self.sel.lines.clone();
        if !self.sel.verts.is_empty() {
            let set: HashSet<&Vertex> = self.sel.verts.iter().collect();
            for (i, l) in self.doc.lines.iter().enumerate() {
                if l.kind.vertices().iter().any(|v| set.contains(v)) {
                    lines.insert(i);
                }
            }
        }
        lines.retain(|&i| self.doc.lines.get(i).is_some_and(|l| l.kind.is_geometry()));
        lines
    }

    fn target(&self) -> Option<Target> {
        if !self.sel.verts.is_empty() {
            Some(Target::Verts(self.sel.verts.iter().copied().collect()))
        } else {
            let lines: BTreeSet<usize> = self
                .sel
                .lines
                .iter()
                .copied()
                .filter(|&i| self.doc.lines.get(i).is_some_and(|l| l.kind.is_geometry()))
                .collect();
            (!lines.is_empty()).then_some(Target::Lines(lines))
        }
    }

    fn target_points(&self, t: &Target) -> Vec<[f64; 3]> {
        match t {
            Target::Verts(v) => v.iter().map(|v| v.f()).collect(),
            Target::Lines(lines) => lines
                .iter()
                .filter_map(|&i| self.doc.lines.get(i))
                .flat_map(|l| match &l.kind {
                    Kind::Ref(r) => vec![r.pos.f()],
                    k => k.vertices().iter().map(|v| v.f()).collect(),
                })
                .collect(),
        }
    }

    fn edits_for(&self, doc: &Document, t: &Target, xf: &Affine) -> Vec<TextEdit> {
        let p = self.config.precision;
        match t {
            Target::Verts(v) => transform_vertices(doc, v, xf, p).0,
            Target::Lines(l) => transform_lines(doc, l, xf, p),
        }
    }

    /// Apply a transform to the selection as one undo step.
    pub(super) fn apply_transform(&mut self, label: &str, make: impl FnOnce([f64; 3]) -> Affine) {
        let Some(t) = self.target() else {
            self.status = "Select vertices or lines first".into();
            return;
        };
        let Some(c) = centre(self.target_points(&t)) else { return };
        let xf = make(c);
        let edits = self.edits_for(&self.doc, &t, &xf);
        self.commit_edits(&edits, label);
        let places = self.config.precision.coords;
        self.sel.verts = self.sel.verts.iter().map(|v| transform_vertex(v, &xf, places)).collect();
    }

    pub(super) fn commit_edits(&mut self, edits: &[TextEdit], label: &str) {
        if edits.is_empty() {
            self.status = format!("{label}: nothing to change");
            return;
        }
        let mut doc = self.doc.clone();
        doc.apply(edits);
        self.commit(doc.to_text(), label);
        self.status = format!("{label}: {} line(s) changed", edits.len());
    }

    pub(super) fn delete_selection(&mut self) {
        let lines = self.target_lines();
        self.commit_edits(&delete_lines(&lines), "Delete");
        self.sel = Selection::default();
    }

    pub(super) fn flip_selection(&mut self) {
        let lines = self.target_lines();
        let edits = flip_winding(&self.doc, &lines);
        self.commit_edits(&edits, "Flip winding");
    }

    pub(super) fn merge_selection(&mut self) {
        if self.sel.verts.len() < 2 {
            self.status = "Merge: select two or more vertices".into();
            return;
        }
        let (edits, to) = merge_vertices(&self.doc, &self.sel.verts, false, self.config.precision);
        self.commit_edits(&edits, "Merge vertices");
        self.sel.verts = vec![to];
    }

    pub(super) fn snap_selection(&mut self) {
        let grid = self.tools.grid;
        let places = self.config.precision.coords;
        let set: HashSet<Vertex> = match self.target() {
            Some(Target::Verts(v)) => v,
            Some(Target::Lines(l)) => l
                .iter()
                .flat_map(|&i| self.doc.lines[i].kind.vertices().to_vec())
                .collect(),
            None => return,
        };
        let snap = |v: &Vertex| {
            let f = v.f();
            Vertex::new(snap_value(f[0], grid, places), snap_value(f[1], grid, places), snap_value(f[2], grid, places))
        };
        let edits = map_vertices(&self.doc, |v| set.contains(v).then(|| snap(v)));
        self.commit_edits(&edits, "Snap to grid");
        self.sel.verts = self.sel.verts.iter().map(snap).collect();
    }

    /// New line from the selected vertices (in pick order). Triangles and
    /// quads are turned to face the camera, so they are correct for BFC.
    pub(super) fn create_from_selection(&mut self, cond: bool, eye: DVec3) {
        let mut v = self.sel.verts.clone();
        let text = if cond {
            match <[Vertex; 4]>::try_from(v.as_slice()) {
                Ok(a) => Some(cond_text(&a)),
                Err(_) => None,
            }
        } else {
            if v.len() >= 3 {
                let p: Vec<DVec3> = v.iter().map(|x| DVec3::from(x.f())).collect();
                let n = (p[1] - p[0]).cross(p[2] - p[0]);
                if n.dot(eye - p[0]) < 0.0 {
                    v[1..].reverse();
                }
            }
            polygon_text(if v.len() == 2 { "24" } else { "16" }, &v)
        };
        let Some(text) = text else {
            self.status = if cond {
                "Conditional line: select 2 end points, then 2 control points".into()
            } else {
                "Create: select 2 (line), 3 (triangle) or 4 (quad) vertices".into()
            };
            return;
        };
        let at = self.sel.lines.iter().next_back().map_or(self.doc.lines.len(), |l| l + 1);
        self.commit_edits(&[TextEdit::insert(at, text)], "Create");
        self.sel.lines = [at].into();
    }

    pub(super) fn set_vertex(&mut self, to: [f64; 3]) {
        let Some(&from) = self.sel.verts.first() else { return };
        let places = self.config.precision.coords;
        let d = |x: f64| Dec::from_f64(x, places).unwrap_or(Dec::ZERO);
        let new = Vertex::new(d(to[0]), d(to[1]), d(to[2]));
        let edits = map_vertices(&self.doc, |v| (*v == from).then_some(new));
        self.commit_edits(&edits, "Set vertex");
        self.sel.verts[0] = new;
    }

    fn start_grab(&mut self, pos: Pos2) {
        let Some(t) = self.target() else {
            self.status = "Move: select vertices or lines first".into();
            return;
        };
        let Some(c) = centre(self.target_points(&t)) else { return };
        self.tools.grab = Some(Grab {
            base_text: self.text.clone(),
            base_doc: self.doc.clone(),
            target: t,
            centre: DVec3::from(c),
            start: pos,
            axis: None,
            delta: [0.0; 3],
        });
        self.status = "Move: X/Y/Z lock an axis, click or Enter to finish, Esc or right-click to cancel".into();
    }

    /// Point under the mouse on the grab's plane or axis.
    fn grab_point(g: &Grab, v: &ViewResult, pos: Pos2) -> Option<DVec3> {
        let (o, d) = ray(&v.view_proj, v.rect, pos);
        match g.axis {
            None => {
                let n = v.forward;
                let den = d.dot(n);
                (den.abs() > 1e-9).then(|| o + d * ((g.centre - o).dot(n) / den))
            }
            Some(a) => {
                // Closest point on the axis line to the mouse ray.
                let ad = axis_dir(a);
                let w = g.centre - o;
                let b = ad.dot(d);
                let den = 1.0 - b * b;
                if den < 1e-9 {
                    return None;
                }
                let s = (b * d.dot(w) - ad.dot(w)) / den;
                Some(g.centre + ad * s)
            }
        }
    }

    fn update_grab(&mut self, v: &ViewResult, pos: Pos2) {
        let Some(g) = &self.tools.grab else { return };
        let (Some(a), Some(b)) = (Self::grab_point(g, v, g.start), Self::grab_point(g, v, pos)) else { return };
        let grid = self.tools.grid;
        let mut delta = (b - a).to_array();
        for (k, d) in delta.iter_mut().enumerate() {
            if g.axis.is_some_and(|ax| ax.index() != k) {
                *d = 0.0;
            } else if grid > 0.0 {
                *d = (*d / grid).round() * grid;
            }
        }
        if delta == g.delta {
            return;
        }
        let xf = Affine::translation(delta);
        let edits = self.edits_for(&g.base_doc, &g.target, &xf);
        let mut doc = g.base_doc.clone();
        doc.apply(&edits);
        self.text = doc.to_text();
        self.rebuild();
        if let Some(g) = &mut self.tools.grab {
            g.delta = delta;
        }
        self.status = format!("Move {:.4} {:.4} {:.4}", delta[0], delta[1], delta[2]);
    }

    fn finish_grab(&mut self, keep: bool) {
        let Some(g) = self.tools.grab.take() else { return };
        if keep && g.delta != [0.0; 3] {
            self.history.record(&g.base_text, "Move");
            self.last_text = self.text.clone();
            let xf = Affine::translation(g.delta);
            let places = self.config.precision.coords;
            self.sel.verts = self.sel.verts.iter().map(|v| transform_vertex(v, &xf, places)).collect();
            self.status = format!("Moved by {:.4} {:.4} {:.4}", g.delta[0], g.delta[1], g.delta[2]);
        } else {
            self.text = g.base_text;
            self.rebuild();
            self.status = "Move cancelled".into();
        }
    }

    /// Pick what is under a screen position: a vertex in vertex mode, a line
    /// otherwise (edges first, then faces).
    fn pick_at(&mut self, v: &ViewResult, pos: Pos2) -> Option<PickHit> {
        match self.tools.mode {
            EditMode::Vertices => {
                let vp = v.view_proj;
                let rect = v.rect;
                let eye = v.eye;
                self.vertices()
                    .iter()
                    .filter_map(|x| {
                        let s = project(&vp, rect, x.f())?;
                        let d = s.distance(pos);
                        (d < 10.0).then(|| (d, DVec3::from(x.f()).distance(eye), *x))
                    })
                    .min_by(|a, b| (a.0, a.1).partial_cmp(&(b.0, b.1)).unwrap())
                    .map(|(_, _, x)| PickHit::Vertex(x))
            }
            EditMode::Primitives => {
                let near_line = self
                    .mesh
                    .lines
                    .iter()
                    .map(|l| (l.p[0], l.p[1], l.source))
                    .chain(self.mesh.conds.iter().map(|c| (c.p[0], c.p[1], c.source)))
                    .filter_map(|(a, b, src)| {
                        let (a, b) = (project(&v.view_proj, v.rect, a)?, project(&v.view_proj, v.rect, b)?);
                        let d = dist_to_segment(pos, a, b);
                        (d < 5.0).then_some((d, src))
                    })
                    .min_by(|a, b| a.0.partial_cmp(&b.0).unwrap())
                    .map(|(_, s)| s);
                let (o, d) = ray(&v.view_proj, v.rect, pos);
                let face = self.mesh.pick(o.into(), d.into()).map(|(s, _)| s);
                near_line.or(face).map(|s| PickHit::Line(s as usize))
            }
        }
    }

    fn box_select(&mut self, v: &ViewResult, r: egui::Rect, add: bool) {
        if !add {
            self.sel = Selection::default();
        }
        let inside = |p: [f64; 3]| project(&v.view_proj, v.rect, p).is_some_and(|s| r.contains(s));
        match self.tools.mode {
            EditMode::Vertices => {
                let found: Vec<Vertex> = self.vertices().iter().copied().filter(|x| inside(x.f())).collect();
                for x in found {
                    if !self.sel.verts.contains(&x) {
                        self.sel.verts.push(x);
                    }
                }
            }
            EditMode::Primitives => {
                for (i, l) in self.doc.lines.iter().enumerate() {
                    let pts: Vec<[f64; 3]> = match &l.kind {
                        Kind::Ref(rf) => vec![rf.pos.f()],
                        k => k.vertices().iter().map(|x| x.f()).collect(),
                    };
                    if !pts.is_empty() && pts.iter().all(|p| inside(*p)) {
                        self.sel.lines.insert(i);
                    }
                }
            }
        }
        self.status = format!("{} line(s), {} vertex(es) selected", self.sel.lines.len(), self.sel.verts.len());
    }

    /// Mouse and keyboard in the 3D view, then the overlay on top of it.
    pub(super) fn view_interaction(&mut self, ui: &egui::Ui, v: &ViewResult) {
        let resp = &v.response;
        // Working in the 3D view takes the keyboard away from the text editor.
        if resp.is_pointer_button_down_on() || resp.clicked() {
            ui.ctx().memory_mut(|m| m.surrender_focus(egui::Id::unique("ldps-editor")));
        }
        let typing = ui.ctx().egui_wants_keyboard_input();
        let hover = resp.hover_pos();
        let (ctrl, shift) = ui.input(|i| (i.modifiers.command, i.modifiers.shift));
        let key = |k: egui::Key| !typing && ui.input(|i| i.key_pressed(k));

        if self.tools.grab.is_some() {
            if key(egui::Key::X) || key(egui::Key::Y) || key(egui::Key::Z) {
                let a = if key(egui::Key::X) { Axis::X } else if key(egui::Key::Y) { Axis::Y } else { Axis::Z };
                if let Some(g) = &mut self.tools.grab {
                    g.axis = if g.axis == Some(a) { None } else { Some(a) };
                    g.delta = [f64::NAN; 3];
                }
            }
            if let Some(p) = hover.or_else(|| ui.input(|i| i.pointer.latest_pos())) {
                self.update_grab(v, p);
            }
            if key(egui::Key::Escape) || resp.secondary_clicked() {
                self.finish_grab(false);
            } else if key(egui::Key::Enter) || resp.clicked() {
                self.finish_grab(true);
            }
        } else {
            // Ctrl + drag: box select.
            if ctrl && resp.drag_started_by(egui::PointerButton::Primary) {
                self.tools.box_start = resp.interact_pointer_pos();
            }
            if let Some(start) = self.tools.box_start {
                if let Some(now) = ui.input(|i| i.pointer.latest_pos()) {
                    let r = egui::Rect::from_two_pos(start, now);
                    ui.painter().rect_stroke(r, 0.0, Stroke::new(1.0, Color32::from_rgb(255, 200, 40)), egui::StrokeKind::Inside);
                    if resp.drag_stopped() || !ui.input(|i| i.pointer.primary_down()) {
                        self.tools.box_start = None;
                        self.box_select(v, r, shift);
                    }
                }
            }
            if resp.clicked() {
                if let Some(pos) = resp.interact_pointer_pos() {
                    let hit = self.pick_at(v, pos);
                    match hit {
                        Some(PickHit::Vertex(x)) => {
                            if !(ctrl || shift) {
                                self.sel.verts.clear();
                            }
                            self.sel.toggle_vert(x);
                            self.tools.vertex_edit = x.f();
                            self.status = format!("Vertex {} {} {}", x.x, x.y, x.z);
                        }
                        Some(PickHit::Line(l)) => {
                            if ctrl || shift {
                                if !self.sel.lines.remove(&l) {
                                    self.sel.lines.insert(l);
                                }
                            } else {
                                self.sel.lines = [l].into();
                                // Show the line, but keep the keyboard for the 3D view.
                                self.jump = Some((l, l, false));
                            }
                            self.cursor_line = l;
                            self.status = format!("Line {}", l + 1);
                        }
                        None if !(ctrl || shift) => self.sel = Selection::default(),
                        None => {}
                    }
                }
            }
            if resp.hovered() && !typing {
                if key(egui::Key::G) {
                    if let Some(p) = hover {
                        self.start_grab(p);
                    }
                }
                if key(egui::Key::Delete) {
                    self.delete_selection();
                }
                if key(egui::Key::W) {
                    self.flip_selection();
                }
                if key(egui::Key::M) {
                    self.merge_selection();
                }
                if key(egui::Key::N) {
                    self.create_from_selection(false, v.eye);
                }
                if key(egui::Key::Num1) {
                    self.tools.mode = EditMode::Primitives;
                }
                if key(egui::Key::Num2) {
                    self.tools.mode = EditMode::Vertices;
                }
                if key(egui::Key::Escape) {
                    self.sel = Selection::default();
                }
            }
        }
        self.overlay(ui, v);
    }

    fn overlay(&mut self, ui: &egui::Ui, v: &ViewResult) {
        let painter = ui.painter_at(v.rect);
        let hl = Color32::from_rgb(255, 200, 40);
        if self.tools.mode == EditMode::Vertices {
            let (vp, rect) = (v.view_proj, v.rect);
            let all: Vec<Pos2> = self.vertices().iter().filter_map(|x| project(&vp, rect, x.f())).collect();
            for p in all {
                painter.rect_filled(egui::Rect::from_center_size(p, egui::vec2(4.0, 4.0)), 0.0, Color32::from_gray(140));
            }
        }
        for (k, x) in self.sel.verts.iter().enumerate() {
            if let Some(p) = project(&v.view_proj, v.rect, x.f()) {
                painter.rect_filled(egui::Rect::from_center_size(p, egui::vec2(8.0, 8.0)), 1.0, hl);
                painter.text(p + egui::vec2(7.0, -7.0), egui::Align2::LEFT_BOTTOM, (k + 1).to_string(), egui::FontId::proportional(11.0), hl);
            }
        }
        if let Some(g) = &self.tools.grab {
            let c = g.centre.to_array();
            if let (Some(axis), Some(p)) = (g.axis, project(&v.view_proj, v.rect, c)) {
                let col = match axis {
                    Axis::X => Color32::from_rgb(230, 70, 70),
                    Axis::Y => Color32::from_rgb(80, 200, 80),
                    Axis::Z => Color32::from_rgb(80, 130, 240),
                };
                let d = axis_dir(axis) * 1000.0;
                let (a, b) = (
                    project(&v.view_proj, v.rect, (g.centre - d).to_array()),
                    project(&v.view_proj, v.rect, (g.centre + d).to_array()),
                );
                if let (Some(a), Some(b)) = (a, b) {
                    painter.line_segment([a, b], Stroke::new(1.0, col));
                }
                painter.circle_stroke(p, 5.0, Stroke::new(1.5, col));
            }
        }
        // Hint line in the corner.
        let mode = match self.tools.mode {
            EditMode::Primitives => "Primitives (1)",
            EditMode::Vertices => "Vertices (2)",
        };
        painter.text(
            v.rect.left_top() + egui::vec2(8.0, 8.0),
            egui::Align2::LEFT_TOP,
            format!(
                "{mode}   {} line(s), {} vertex(es) selected   G move  N create  M merge  W flip  Del delete  Ctrl+drag box",
                self.sel.lines.len(),
                self.sel.verts.len()
            ),
            egui::FontId::proportional(12.0),
            Color32::from_gray(170),
        );
    }

    /// Tool bar above the 3D view.
    pub(super) fn toolbar(&mut self, ui: &mut egui::Ui, eye: DVec3) {
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.tools.mode, EditMode::Primitives, "Primitives");
            ui.selectable_value(&mut self.tools.mode, EditMode::Vertices, "Vertices");
            ui.separator();
            ui.label("Grid");
            egui::ComboBox::from_id_salt("grid")
                .selected_text(if self.tools.grid > 0.0 { format!("{}", self.tools.grid) } else { "off".into() })
                .width(60.0)
                .show_ui(ui, |ui| {
                    for g in [0.0, 0.01, 0.1, 0.5, 1.0, 2.0, 4.0, 5.0, 10.0, 20.0] {
                        let label = if g > 0.0 { format!("{g}") } else { "off".into() };
                        ui.selectable_value(&mut self.tools.grid, g, label);
                    }
                });
            ui.separator();
            if ui.button("Create").on_hover_text("Line, triangle or quad from 2-4 selected vertices (N)").clicked() {
                self.create_from_selection(false, eye);
            }
            if ui.button("Cond").on_hover_text("Conditional line: 2 end points, then 2 control points").clicked() {
                self.create_from_selection(true, eye);
            }
            if ui.button("Merge").on_hover_text("Move selected vertices onto the first one (M)").clicked() {
                self.merge_selection();
            }
            if ui.button("Snap").on_hover_text("Snap selected vertices to the grid").clicked() {
                self.snap_selection();
            }
            if ui.button("Flip").on_hover_text("Reverse winding; INVERTNEXT for subfiles (W)").clicked() {
                self.flip_selection();
            }
            if ui.button("Delete").clicked() {
                self.delete_selection();
            }
            ui.separator();
            if ui.add_enabled(self.history.can_undo(), egui::Button::new("Undo")).clicked() {
                self.undo();
            }
            if ui.add_enabled(self.history.can_redo(), egui::Button::new("Redo")).clicked() {
                self.redo();
            }
            ui.toggle_value(&mut self.tools.show_transform, "Transform...");
            ui.toggle_value(&mut self.geo.open, "Geometry...")
                .on_hover_text("Edger, unificator, rectifier, slice and intersector");
        });
    }

    /// Numeric transforms and vertex coordinates.
    pub(super) fn transform_window(&mut self, ctx: &egui::Context) {
        let mut open = self.tools.show_transform;
        egui::Window::new("Transform")
            .open(&mut open)
            .default_pos([ctx.content_rect().right() - 330.0, 110.0])
            .resizable(false)
            .show(ctx, |ui| {
                let drag = |ui: &mut egui::Ui, v: &mut f64| {
                    ui.add(egui::DragValue::new(v).speed(0.1).max_decimals(4));
                };
                ui.label("Acts on selected vertices, or else selected lines. Pivot: centre of the selection.");
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("Move");
                    for k in 0..3 {
                        drag(ui, &mut self.tools.move_by[k]);
                    }
                    if ui.button("Apply").clicked() {
                        let d = self.tools.move_by;
                        self.apply_transform("Move", |_| Affine::translation(d));
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Rotate");
                    for (a, n) in [(Axis::X, "X"), (Axis::Y, "Y"), (Axis::Z, "Z")] {
                        ui.selectable_value(&mut self.tools.rotate_axis, a, n);
                    }
                    drag(ui, &mut self.tools.rotate_deg);
                    ui.label("Â°");
                    if ui.button("Apply").clicked() {
                        let (a, deg) = (self.tools.rotate_axis, self.tools.rotate_deg);
                        self.apply_transform("Rotate", |c| Affine::rotation(a, deg, c));
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Scale");
                    drag(ui, &mut self.tools.scale_by);
                    if ui.button("Apply").clicked() {
                        let s = self.tools.scale_by;
                        self.apply_transform("Scale", |c| Affine::scale([s; 3], c));
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Mirror");
                    for (a, n) in [(Axis::X, "X"), (Axis::Y, "Y"), (Axis::Z, "Z")] {
                        if ui.button(n).clicked() {
                            self.apply_transform("Mirror", |c| Affine::mirror(a, c));
                        }
                    }
                });
                if let Some(first) = self.sel.verts.first().copied() {
                    ui.separator();
                    ui.label(format!("Vertex 1 of {}: {} {} {}", self.sel.verts.len(), first.x, first.y, first.z));
                    ui.horizontal(|ui| {
                        for k in 0..3 {
                            drag(ui, &mut self.tools.vertex_edit[k]);
                        }
                        if ui.button("Set").clicked() {
                            let to = self.tools.vertex_edit;
                            self.set_vertex(to);
                        }
                    });
                }
            });
        self.tools.show_transform = open;
    }
}

enum PickHit {
    Vertex(Vertex),
    Line(usize),
}
