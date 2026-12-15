//! The Add tools (Shift+A), after LDPE's: a helper vertex, an edge line, a
//! conditional line, a triangle and a quad. Decisions in
//! `docs/add-tools-decisions.md`.
//!
//! They run inside Draw, so points snap the same way (vertices and helper
//! vertices, edges, the grid; X/Y/Z and typed lengths). The selected vertices
//! are used first, in pick order; clicks give the rest. The tool stays on,
//! one undo step per item, until Esc or a right-click. Afterwards the box at
//! the bottom left changes the last item's points, colour and winding.

use super::App;
use super::draw::{dv, facing};
use eframe::egui;
use glam::DVec3;
use ldps_core::decimal::Dec;
use ldps_core::geometry::{QuadShape, quad_shape, quad_warp_deg};
use ldps_core::model::{Kind, TextEdit, Vertex, format_kind};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AddKind {
    Vertex,
    Line,
    Cond,
    Triangle,
    Quad,
}

impl AddKind {
    pub fn label(self) -> &'static str {
        match self {
            AddKind::Vertex => "Vertex",
            AddKind::Line => "Line",
            AddKind::Cond => "Conditional line",
            AddKind::Triangle => "Triangle",
            AddKind::Quad => "Quad",
        }
    }

    /// Points one item takes.
    pub fn needs(self) -> usize {
        match self {
            AddKind::Vertex => 1,
            AddKind::Line => 2,
            AddKind::Cond | AddKind::Quad => 4,
            AddKind::Triangle => 3,
        }
    }
}

/// The last item added, for its box: where its lines are, what the text was
/// before, and what it was right after.
pub struct LastAdd {
    /// Lines the same step deleted (Draw's triangle that became a quad).
    delete: Vec<usize>,
    at: usize,
    lines: Vec<Kind>,
    colour: String,
    base_text: String,
    made: String,
}

/// A quad from four points: as given, reordered when they cross (a bow-tie),
/// or two triangles when it is bent or dented. The note says which.
pub fn quad_or_triangles(v: [Vertex; 4]) -> Option<(Vec<Vec<Vertex>>, Option<&'static str>)> {
    let orders = [[0, 1, 2, 3], [0, 1, 3, 2], [0, 2, 1, 3]];
    let at = |o: [usize; 4]| o.map(|i| v[i]);
    let shape = |o: [usize; 4]| quad_shape(at(o).map(|x| x.f()));
    let warp = |o: [usize; 4]| quad_warp_deg(at(o).map(|x| x.f()));
    for (k, &o) in orders.iter().enumerate() {
        if shape(o) == QuadShape::Convex && warp(o) < 1.0 {
            return Some((vec![at(o).to_vec()], (k > 0).then_some("the points crossed; reordered into a quad")));
        }
    }
    let shorter = |q: [Vertex; 4]| {
        let d = |a: Vertex, b: Vertex| dv(&a).distance(dv(&b));
        if d(q[0], q[2]) <= d(q[1], q[3]) {
            vec![vec![q[0], q[1], q[2]], vec![q[0], q[2], q[3]]]
        } else {
            vec![vec![q[1], q[2], q[3]], vec![q[1], q[3], q[0]]]
        }
    };
    if let Some(&o) = orders.iter().find(|&&o| shape(o) == QuadShape::Convex) {
        return Some((shorter(at(o)), Some("the quad was bent; made two triangles")));
    }
    if let Some((o, i)) = orders.iter().find_map(|&o| match shape(o) {
        QuadShape::Concave(i) => Some((o, i)),
        _ => None,
    }) {
        let q = at(o);
        let r = |k: usize| q[(i + k) % 4];
        return Some((vec![vec![r(0), r(1), r(2)], vec![r(0), r(2), r(3)]], Some("the quad was dented; made two triangles")));
    }
    None
}

fn add_edits(delete: &[usize], at: usize, kinds: &[Kind], colour: &str) -> Vec<TextEdit> {
    let mut edits: Vec<TextEdit> = delete.iter().map(|&i| TextEdit::delete(i)).collect();
    if !kinds.is_empty() {
        edits.push(TextEdit { line: at, remove: 0, insert: kinds.iter().map(|k| format_kind(colour, k)).collect() });
    }
    edits
}

/// Dots on the corners so far and a dashed outline through the pointer
/// (closed for a face).
pub(super) fn poly_preview(painter: &egui::Painter, v: &crate::viewport::ViewResult, pts: &[DVec3], closed: bool) {
    let col = egui::Color32::from_rgb(90, 170, 255);
    let sp: Vec<egui::Pos2> = pts.iter().filter_map(|p| crate::viewport::project(&v.view_proj, v.rect, p.to_array())).collect();
    if sp.len() != pts.len() || sp.is_empty() {
        return;
    }
    for p in &sp[..sp.len() - 1] {
        painter.circle_filled(*p, 3.5, col);
    }
    if closed && sp.len() >= 3 {
        let mut ring = sp.clone();
        ring.push(sp[0]);
        painter.add(egui::Shape::convex_polygon(sp.clone(), col.gamma_multiply(0.18), egui::Stroke::NONE));
        painter.extend(egui::Shape::dashed_line(&ring, egui::Stroke::new(1.5, col), 5.0, 4.0));
    } else if sp.len() >= 2 {
        painter.extend(egui::Shape::dashed_line(&sp, egui::Stroke::new(2.0, col), 6.0, 3.0));
    }
}

impl App {
    /// Shift+A > an item: start adding it, from the selection first.
    pub(super) fn begin_add(&mut self, kind: AddKind) {
        if self.tools.grab.is_some() || self.bevel_running() {
            return;
        }
        // The same kind again (its top-bar button): stop.
        if self.tools.draw.add == Some(kind) && self.tools.draw.add_points.is_empty() {
            self.end_add();
            self.status = "Add: done".into();
            return;
        }
        let d = &mut self.tools.draw;
        d.reset();
        d.on = true;
        d.add = Some(kind);
        d.add_points = self.sel.verts.iter().take(kind.needs()).copied().collect();
        // A vertex with none selected: one on the 3D cursor to start with.
        if kind == AddKind::Vertex && d.add_points.is_empty() {
            let c = self.cursor_vertex3d();
            self.tools.draw.add_points.push(c);
        }
        self.status = format!("Add {}: click the points · Esc or right-click: stop", kind.label().to_lowercase());
        self.add_progress();
    }

    /// Stop adding (and Draw with it).
    pub(super) fn end_add(&mut self) {
        let d = &mut self.tools.draw;
        d.reset();
        d.add = None;
        d.on = false;
    }

    /// A clicked point.
    pub(super) fn add_point(&mut self, p: Vertex) {
        let d = &mut self.tools.draw;
        if d.add_points.last() == Some(&p) || (d.add != Some(AddKind::Line) && d.add_points.contains(&p)) {
            self.status = "That point is already used".into();
            return;
        }
        d.add_points.push(p);
        d.typed.clear();
        d.lock = None;
        self.add_progress();
    }

    /// Build the item once it has its points.
    fn add_progress(&mut self) {
        let Some(kind) = self.tools.draw.add else { return };
        let pts = self.tools.draw.add_points.clone();
        let eye = self.viewport.camera.eye();
        let face_colour = self.tools.new_colour.to_string();
        let mut next: Vec<Vertex> = vec![];
        let built: Option<(Vec<Kind>, String)> = match kind {
            AddKind::Vertex if !pts.is_empty() => Some((pts.iter().map(|v| Kind::Helper([*v])).collect(), String::new())),
            AddKind::Line if pts.len() >= 2 => {
                next = vec![pts[1]];
                Some((vec![Kind::Line([pts[0], pts[1]])], "24".into()))
            }
            AddKind::Cond if pts.len() == 2 => match self.cond_controls(pts[0], pts[1]) {
                Some([c, d]) => Some((vec![Kind::Cond([pts[0], pts[1], c, d])], "24".into())),
                None => {
                    self.status = "Conditional line: not on an edge between two faces, so click the two control points".into();
                    None
                }
            },
            AddKind::Cond if pts.len() >= 4 => Some((vec![Kind::Cond([pts[0], pts[1], pts[2], pts[3]])], "24".into())),
            AddKind::Triangle if pts.len() >= 3 => {
                let f = facing(&pts[..3], eye);
                Some((vec![Kind::Tri([f[0], f[1], f[2]])], face_colour))
            }
            AddKind::Quad if pts.len() >= 4 => match quad_or_triangles([pts[0], pts[1], pts[2], pts[3]]) {
                Some((faces, note)) => {
                    if let Some(n) = note {
                        self.status = format!("Quad: {n}");
                    }
                    let kinds = faces
                        .iter()
                        .map(|f| {
                            let f = facing(f, eye);
                            if f.len() == 4 { Kind::Quad([f[0], f[1], f[2], f[3]]) } else { Kind::Tri([f[0], f[1], f[2]]) }
                        })
                        .collect();
                    Some((kinds, face_colour))
                }
                None => {
                    self.status = "Quad: the four points are in a line; nothing added".into();
                    self.tools.draw.add_points.clear();
                    None
                }
            },
            _ => None,
        };
        if let Some((kinds, colour)) = built {
            let quad_note = self.status.starts_with("Quad:").then(|| self.status.clone());
            self.add_commit(vec![], kinds, colour, &format!("Add {}", kind.label().to_lowercase()));
            if let Some(n) = quad_note {
                self.status = n;
            }
            self.tools.draw.add_points = next;
        }
    }

    /// The control points of a conditional line on an edge between two
    /// faces: the corner of each face across from the edge.
    fn cond_controls(&self, a: Vertex, b: Vertex) -> Option<[Vertex; 2]> {
        let mut out = vec![];
        for l in &self.doc.lines {
            if !matches!(l.kind, Kind::Tri(_) | Kind::Quad(_)) {
                continue;
            }
            let v = l.kind.vertices();
            for k in 0..v.len() {
                let (x, y) = (v[k], v[(k + 1) % v.len()]);
                if (x, y) == (a, b) || (x, y) == (b, a) {
                    out.push(v[(k + 2) % v.len()]);
                }
            }
        }
        (out.len() == 2).then(|| [out[0], out[1]])
    }

    /// Delete `delete` and add `kinds` at the end, as one undo step, and
    /// keep them for the adjust box.
    pub(super) fn add_commit(&mut self, delete: Vec<usize>, kinds: Vec<Kind>, colour: String, label: &str) {
        let base_text = self.text.clone();
        let at = self.doc.lines.len();
        self.commit_edits(&add_edits(&delete, at, &kinds, &colour), label);
        self.status = label.to_string();
        self.tools.add_last =
            (!kinds.is_empty()).then(|| LastAdd { delete, at, lines: kinds, colour, base_text, made: self.text.clone() });
    }

    /// The box over the bottom left for the last item added: its points, its
    /// colour and (faces) its winding. A change replaces the item, still as
    /// one undo step.
    pub(super) fn last_add_box(&mut self, ui: &egui::Ui, view: egui::Rect) {
        let Some(last) = &self.tools.add_last else { return };
        if last.made != self.text {
            self.tools.add_last = None;
            return;
        }
        let mut lines = last.lines.clone();
        let mut colour = last.colour.clone();
        let mut flip = false;
        let mut close = false;
        let places = self.config.precision.coords;
        egui::Area::new(egui::Id::unique("ldps-last-add"))
            .pivot(egui::Align2::LEFT_BOTTOM)
            .fixed_pos(view.left_bottom() + egui::vec2(10.0, -10.0))
            .constrain_to(view)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(300.0);
                    ui.horizontal(|ui| {
                        ui.strong("Added");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            close = ui.add(egui::Button::new("🗙").frame(false)).on_hover_text("Done").clicked();
                        });
                    });
                    egui::Grid::new("last-add").num_columns(4).spacing([6.0, 3.0]).show(ui, |ui| {
                        let mut n = 0;
                        for k in lines.iter_mut() {
                            let is_cond = matches!(k, Kind::Cond(_));
                            let vs: &mut [Vertex] = match k {
                                Kind::Helper(v) => v,
                                Kind::Line(v) => v,
                                Kind::Tri(v) => v,
                                Kind::Quad(v) | Kind::Cond(v) => v,
                                _ => continue,
                            };
                            for (j, v) in vs.iter_mut().enumerate() {
                                n += 1;
                                let cond_ctl = is_cond && j >= 2;
                                ui.label(if cond_ctl { format!("Control {}", j - 1) } else { format!("Point {n}") });
                                let mut p = v.f();
                                let mut changed = false;
                                for c in p.iter_mut() {
                                    changed |= ui.add(egui::DragValue::new(c).speed(0.1).max_decimals(places as usize)).changed();
                                }
                                if changed {
                                    let d = |x: f64| Dec::from_f64(x, places).unwrap_or(Dec::ZERO);
                                    *v = Vertex::new(d(p[0]), d(p[1]), d(p[2]));
                                }
                                ui.end_row();
                            }
                        }
                    });
                    let faces = lines.iter().any(|k| matches!(k, Kind::Tri(_) | Kind::Quad(_)));
                    let has_colour = !lines.iter().all(|k| matches!(k, Kind::Helper(_)));
                    ui.horizontal(|ui| {
                        if has_colour {
                            ui.label("Colour");
                            ui.add(egui::TextEdit::singleline(&mut colour).desired_width(60.0));
                        }
                        if faces {
                            flip = ui.button("Flip winding").clicked();
                        }
                    });
                });
            });
        if close {
            self.tools.add_last = None;
            return;
        }
        if flip {
            for k in lines.iter_mut() {
                match k {
                    Kind::Tri(v) => v.swap(1, 2),
                    Kind::Quad(v) => v.swap(1, 3),
                    _ => {}
                }
            }
        }
        let colour_ok = colour.trim().parse::<u32>().is_ok() || colour.trim().starts_with("0x");
        let last = self.tools.add_last.as_ref().unwrap();
        if lines != last.lines || (colour != last.colour && colour_ok) {
            let (at, base_text, delete) = (last.at, last.base_text.clone(), last.delete.clone());
            let colour = if colour_ok { colour.trim().to_string() } else { last.colour.clone() };
            self.undo();
            if self.text != base_text {
                // Something else was undone: leave it.
                self.tools.add_last = None;
                return;
            }
            self.commit_edits(&add_edits(&delete, at, &lines, &colour), "Add");
            self.tools.add_last = Some(LastAdd { delete, at, lines, colour, base_text, made: self.text.clone() });
        } else if colour != last.colour {
            // Being typed: keep it in the box until it is a colour.
            self.tools.add_last.as_mut().unwrap().colour = colour;
        }
    }

    /// Delete every helper vertex (`0 !LPE VERTEX`).
    pub(super) fn remove_helpers(&mut self) {
        let edits = ldps_core::check::helper_removal(&self.doc);
        if edits.is_empty() {
            self.status = "No helper vertices".into();
            return;
        }
        let n = edits.len();
        self.commit_edits(&edits, "Remove helper vertices");
        self.sel.verts.clear();
        self.status = format!("Removed {n} helper vertices");
    }

    /// The Shift+A menu at the pointer.
    pub(super) fn add_popup(&mut self, ui: &egui::Ui, view: egui::Rect) {
        let Some(at) = self.tools.add_menu else { return };
        let at = if view.contains(at) { at } else { view.center() };
        let shown = egui::Area::new(egui::Id::unique("ldps-add-menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(at)
            .constrain_to(view)
            .show(ui.ctx(), |ui| {
                egui::Frame::menu(ui.style()).show(ui, |ui| {
                    ui.set_min_width(170.0);
                    ui.strong("Add");
                    ui.separator();
                    self.add_menu_items(ui);
                })
            });
        let picked = !self.queued.is_empty();
        let away = ui.input(|i| i.key_pressed(egui::Key::Escape) || (i.pointer.any_pressed() && !shown.response.contains_pointer()));
        if picked || away {
            self.tools.add_menu = None;
        }
    }

    pub(super) fn add_menu_items(&mut self, ui: &mut egui::Ui) {
        use crate::actions::Action::*;
        for a in [AddVertex, AddLine, AddCond, AddTriangle, AddQuad] {
            self.menu_item(ui, a);
        }
        ui.separator();
        self.menu_item(ui, RemoveHelpers);
    }

    /// What a click does while adding, for the status bar.
    pub(super) fn add_hint(&self) -> String {
        let Some(kind) = self.tools.draw.add else { return String::new() };
        let n = self.tools.draw.add_points.len();
        let what = match (kind, n) {
            (AddKind::Vertex, _) => "Click: a helper vertex".to_string(),
            (AddKind::Line, 0) => "Click: the line's first point".into(),
            (AddKind::Line, _) => "Click: the next point (the lines chain)".into(),
            (AddKind::Cond, 0 | 1) => format!("Click: end point {}", n + 1),
            (AddKind::Cond, _) => format!("Click: control point {}", n - 1),
            (k, n) => format!("Click: point {} of {}", n + 1, k.needs()),
        };
        format!("Add {}: {what} · type a length · X/Y/Z lock · Esc or right-click: stop", kind.label().to_lowercase())
    }

    /// The points so far and the next one, for the view.
    pub(super) fn add_preview(&self, painter: &egui::Painter, v: &crate::viewport::ViewResult, cursor: DVec3) {
        let Some(kind) = self.tools.draw.add else { return };
        let s = |p: DVec3| crate::viewport::project(&v.view_proj, v.rect, p.to_array());
        let col = egui::Color32::from_rgb(90, 170, 255);
        let mut pts: Vec<DVec3> = self.tools.draw.add_points.iter().map(dv).collect();
        pts.push(cursor);
        let sp: Vec<egui::Pos2> = pts.iter().filter_map(|p| s(*p)).collect();
        if sp.len() != pts.len() {
            return;
        }
        for p in &sp[..sp.len() - 1] {
            painter.circle_filled(*p, 3.5, col);
        }
        match kind {
            AddKind::Triangle | AddKind::Quad if sp.len() >= 3 => {
                let mut ring = sp.clone();
                ring.push(sp[0]);
                painter.add(egui::Shape::convex_polygon(sp.clone(), col.gamma_multiply(0.18), egui::Stroke::NONE));
                painter.extend(egui::Shape::dashed_line(&ring, egui::Stroke::new(1.5, col), 5.0, 4.0));
            }
            AddKind::Cond if sp.len() >= 3 => {
                painter.line_segment([sp[0], sp[1]], egui::Stroke::new(2.0, col));
                for c in &sp[2..] {
                    painter.extend(egui::Shape::dashed_line(&[sp[0], *c], egui::Stroke::new(1.0, col), 3.0, 3.0));
                }
            }
            _ if sp.len() >= 2 => {
                painter.extend(egui::Shape::dashed_line(&sp, egui::Stroke::new(2.0, col), 6.0, 3.0));
            }
            _ => {}
        }
    }
}
