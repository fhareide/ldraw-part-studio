//! Blender's select tools: edge loops and rings, the shortest path, linked,
//! more and less, select similar and select by trait. The joins come from
//! `ldps_core::topo`.
//!
//! In the vertex and edge modes the selection is vertices: a face counts as
//! selected when all its corners are, an edge when both its ends are. In the
//! line mode it is document lines.

use super::App;
use super::tools::{EditMode, PickHit, Selection, T_FACES};
use crate::actions::Action;
use eframe::egui;
use ldps_core::model::Vertex;
use ldps_core::topo::{Similar, Topo};
use std::collections::HashSet;
use std::rc::Rc;

/// A select tool that can be run again with other numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SelOp {
    Loops,
    Rings,
    Boundary,
    More,
    Less,
    Similar(Similar),
    Sharp,
    NonManifold,
    Loose,
    Triangles,
    Quads,
    Checker,
    Random,
}

impl SelOp {
    pub fn label(self) -> String {
        match self {
            SelOp::Loops => "Select edge loops".into(),
            SelOp::Rings => "Select edge rings".into(),
            SelOp::Boundary => "Select boundary loop".into(),
            SelOp::More => "Select more".into(),
            SelOp::Less => "Select less".into(),
            SelOp::Similar(s) => format!("Select similar: {}", s.label().to_lowercase()),
            SelOp::Sharp => "Select sharp edges".into(),
            SelOp::NonManifold => "Select non-manifold".into(),
            SelOp::Loose => "Select loose geometry".into(),
            SelOp::Triangles => "Select triangles".into(),
            SelOp::Quads => "Select quads".into(),
            SelOp::Checker => "Checker deselect".into(),
            SelOp::Random => "Select random".into(),
        }
    }

    /// Has numbers to change afterwards.
    fn adjustable(self) -> bool {
        matches!(self, SelOp::Similar(_) | SelOp::Sharp | SelOp::Random)
    }
}

pub struct SelectState {
    topo: Option<(u64, Rc<Topo>)>,
    /// Per kind of "similar": degrees, or a fraction of the size.
    pub similar: [f64; 6],
    pub sharp_deg: f64,
    pub random_ratio: f64,
    pub random_seed: u64,
    /// The last tool, for changing its numbers: the selection and mode it
    /// started from, and what it made.
    last: Option<(SelOp, Selection, EditMode, Selection)>,
    /// L was pressed: select linked under the mouse on the next view frame.
    pub linked_pending: bool,
    /// Shift+G: the "Select similar" menu, open at this point.
    pub similar_menu: Option<egui::Pos2>,
    /// The last click in the view: where and when, to tell a double-click.
    pub last_click: Option<(egui::Pos2, f64)>,
}

impl Default for SelectState {
    fn default() -> Self {
        let mut similar = [0.0; 6];
        for (k, s) in ALL_SIMILAR.iter().enumerate() {
            similar[k] = s.default_threshold();
        }
        SelectState { topo: None, similar, sharp_deg: 30.0, random_ratio: 0.5, random_seed: 1, last: None, linked_pending: false, similar_menu: None, last_click: None }
    }
}

const ALL_SIMILAR: [Similar; 6] =
    [Similar::Coplanar, Similar::Normal, Similar::Area, Similar::Perimeter, Similar::Length, Similar::Direction];

fn similar_slot(s: Similar) -> usize {
    ALL_SIMILAR.iter().position(|&x| x == s).unwrap_or(0)
}

/// A small random number generator, enough for "select random".
fn shuffle_keep(n: usize, ratio: f64, seed: u64) -> Vec<bool> {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 11) as f64 / (1u64 << 53) as f64 <= ratio
        })
        .collect()
}

impl App {
    pub(super) fn topo(&mut self) -> Rc<Topo> {
        match &self.tools.select.topo {
            Some((v, t)) if *v == self.version => t.clone(),
            _ => {
                let t = Rc::new(Topo::new(&self.doc));
                self.tools.select.topo = Some((self.version, t.clone()));
                t
            }
        }
    }

    fn vert_mode(&self) -> bool {
        matches!(self.tools.mode, EditMode::Vertices | EditMode::Edges)
    }

    fn sel_vert_ids(&self, t: &Topo) -> HashSet<usize> {
        self.sel.verts.iter().filter_map(|v| t.vertex(v)).collect()
    }

    /// The selected faces: in line mode the selected triangles and quads,
    /// otherwise faces with every corner selected.
    pub(super) fn sel_faces(&self, t: &Topo) -> HashSet<usize> {
        if self.vert_mode() {
            let vs = self.sel_vert_ids(t);
            (0..t.faces.len()).filter(|&f| t.faces[f].verts.iter().all(|v| vs.contains(v))).collect()
        } else {
            self.sel.lines.iter().filter_map(|l| t.face_of_line.get(l).copied()).collect()
        }
    }

    /// The selected edges: both ends selected, or (line mode) the edges of
    /// selected edge and conditional lines and the sides of selected faces.
    pub(super) fn sel_edges(&self, t: &Topo) -> HashSet<usize> {
        if self.vert_mode() {
            let vs = self.sel_vert_ids(t);
            (0..t.edges.len()).filter(|&e| vs.contains(&t.edges[e].a) && vs.contains(&t.edges[e].b)).collect()
        } else {
            let mut out: HashSet<usize> =
                (0..t.edges.len()).filter(|&e| t.edges[e].lines.iter().any(|l| self.sel.lines.contains(l))).collect();
            for f in self.sel_faces(t) {
                out.extend(t.faces[f].edges.iter().copied());
            }
            out
        }
    }

    fn put_verts(&mut self, t: &Topo, ids: impl IntoIterator<Item = usize>, add: bool) {
        if !add {
            self.sel.verts.clear();
        }
        for k in ids {
            let v = t.verts[k];
            if !self.sel.verts.contains(&v) {
                self.sel.verts.push(v);
            }
        }
    }

    /// Select edges: as vertices, in edge mode unless in vertex mode.
    fn put_edges(&mut self, t: &Topo, edges: impl IntoIterator<Item = usize>, add: bool) {
        if self.tools.mode == EditMode::Primitives {
            self.tools.mode = EditMode::Edges;
            self.sel = Selection::default();
        }
        let ids: Vec<usize> = edges.into_iter().flat_map(|e| [t.edges[e].a, t.edges[e].b]).collect();
        self.put_verts(t, ids, add);
    }

    /// Select faces: their corners, or (line mode) their lines.
    fn put_faces(&mut self, t: &Topo, faces: impl IntoIterator<Item = usize>, add: bool) {
        if self.vert_mode() {
            let ids: Vec<usize> = faces.into_iter().flat_map(|f| t.faces[f].verts.clone()).collect();
            self.put_verts(t, ids, add);
        } else {
            if self.tools.types & T_FACES == 0 {
                self.tools.types |= T_FACES;
            }
            if !add {
                self.sel.lines.clear();
            }
            self.sel.lines.extend(faces.into_iter().map(|f| t.faces[f].line));
        }
    }

    /// Run a select tool on the selection.
    pub(super) fn select_op(&mut self, op: SelOp) {
        let base = self.sel.clone();
        let mode = self.tools.mode;
        self.run_select(op);
        self.tools.select.last = op.adjustable().then(|| (op, base, mode, self.sel.clone()));
    }

    fn run_select(&mut self, op: SelOp) {
        let t = self.topo();
        let s = &self.tools.select;
        let (sharp, ratio, seed) = (s.sharp_deg, s.random_ratio, s.random_seed);
        match op {
            SelOp::Loops | SelOp::Rings => {
                let base = self.sel_edges(&t);
                if base.is_empty() {
                    self.status = "Select an edge first".into();
                    return;
                }
                let all: HashSet<usize> =
                    base.iter().flat_map(|&e| if op == SelOp::Loops { t.edge_loop(e) } else { t.edge_ring(e) }).collect();
                self.put_edges(&t, all, false);
            }
            SelOp::Boundary => {
                let faces = self.sel_faces(&t);
                if faces.is_empty() {
                    self.status = "Select faces first".into();
                    return;
                }
                let b = t.boundary(&faces);
                self.put_edges(&t, b, false);
            }
            SelOp::More | SelOp::Less if self.vert_mode() => {
                let vs = self.sel_vert_ids(&t);
                let n = if op == SelOp::More { t.grow_verts(&vs) } else { t.shrink_verts(&vs) };
                // Keep the order they were picked in, new ones after.
                self.sel.verts.retain(|v| t.vertex(v).is_none_or(|k| n.contains(&k)));
                let mut extra: Vec<usize> = n.difference(&vs).copied().collect();
                extra.sort();
                self.put_verts(&t, extra, true);
            }
            SelOp::More | SelOp::Less => {
                // Lines: those sharing a vertex with the selection.
                let users = ldps_core::edit::vertex_users(&self.doc);
                let ok = |i: usize| {
                    self.doc.lines.get(i).is_some_and(|l| l.kind.is_geometry() && super::tools::type_mask(&l.kind) & self.tools.types != 0)
                };
                let touching = |i: usize| -> Vec<usize> {
                    self.doc.lines[i]
                        .kind
                        .vertices()
                        .iter()
                        .flat_map(|v| users.get(v).into_iter().flatten().map(|(l, _)| *l))
                        .filter(|&l| ok(l))
                        .collect()
                };
                let sel = self.sel.lines.clone();
                self.sel.lines = if op == SelOp::More {
                    sel.iter().flat_map(|&i| touching(i)).chain(sel.iter().copied()).collect()
                } else {
                    sel.iter().copied().filter(|&i| touching(i).iter().all(|l| sel.contains(l))).collect()
                };
            }
            SelOp::Similar(what) => {
                let th = self.tools.select.similar[similar_slot(what)];
                if what.on_faces() {
                    let base = self.sel_faces(&t);
                    if base.is_empty() {
                        self.status = "Select a face first".into();
                        return;
                    }
                    let f = t.similar_faces(&base, what, th);
                    self.put_faces(&t, f, false);
                } else {
                    let base = self.sel_edges(&t);
                    if base.is_empty() {
                        self.status = "Select an edge first".into();
                        return;
                    }
                    let e = t.similar_edges(&base, what, th);
                    self.put_edges(&t, e, false);
                }
            }
            SelOp::Sharp => self.put_edges(&t, t.sharp_edges(sharp), false),
            SelOp::NonManifold => self.put_edges(&t, t.non_manifold(), false),
            SelOp::Loose => {
                let lines = t.loose_lines();
                if self.vert_mode() {
                    let vs: Vec<usize> =
                        lines.iter().flat_map(|&l| self.doc.lines[l].kind.vertices().to_vec()).filter_map(|v| t.vertex(&v)).collect();
                    self.put_verts(&t, vs, false);
                } else {
                    self.sel.lines = lines;
                }
            }
            SelOp::Triangles | SelOp::Quads => {
                let n = if op == SelOp::Triangles { 3 } else { 4 };
                let f: Vec<usize> = (0..t.faces.len()).filter(|&f| t.faces[f].verts.len() == n).collect();
                self.put_faces(&t, f, false);
            }
            SelOp::Checker => {
                if self.vert_mode() {
                    let Some(first) = self.sel.verts.first().and_then(|v| t.vertex(v)) else { return };
                    let set = self.sel_vert_ids(&t);
                    let keep = Topo::checker(first, &set, |v| t.vert_neighbours(v));
                    self.sel.verts.retain(|v| t.vertex(v).is_some_and(|k| keep.contains(&k)));
                } else {
                    let faces = self.sel_faces(&t);
                    let start = t.face_of_line.get(&self.cursor_line).copied().filter(|f| faces.contains(f));
                    let Some(first) = start.or_else(|| faces.iter().min().copied()) else {
                        // Not faces: every other line.
                        self.sel.lines = self.sel.lines.iter().copied().step_by(2).collect();
                        return;
                    };
                    let keep = Topo::checker(first, &faces, |f| t.face_neighbours(f));
                    let gone: HashSet<usize> = faces.difference(&keep).map(|&f| t.faces[f].line).collect();
                    self.sel.lines.retain(|l| !gone.contains(l));
                }
            }
            SelOp::Random => {
                if self.vert_mode() {
                    let all = self.vertices().to_vec();
                    let keep = shuffle_keep(all.len(), ratio, seed);
                    for (v, k) in all.into_iter().zip(keep) {
                        if k && !self.sel.verts.contains(&v) {
                            self.sel.verts.push(v);
                        }
                    }
                } else {
                    let ok: Vec<usize> = (0..self.doc.lines.len())
                        .filter(|&i| super::tools::type_mask(&self.doc.lines[i].kind) & self.tools.types != 0)
                        .collect();
                    let keep = shuffle_keep(ok.len(), ratio, seed);
                    self.sel.lines.extend(ok.into_iter().zip(keep).filter(|(_, k)| *k).map(|(i, _)| i));
                }
            }
        }
        let n = if self.vert_mode() { self.sel.verts.len() } else { self.sel.lines.len() };
        self.status = format!("{}: {n} selected", op.label());
    }

    /// Select what is joined to whatever is under the mouse (Blender's L).
    pub(super) fn select_linked_under(&mut self, v: &crate::viewport::ViewResult, pos: egui::Pos2) {
        let Some(hit) = self.pick_at(v, pos) else {
            self.status = "Select linked: nothing under the mouse".into();
            return;
        };
        if let PickHit::Inner(l, k) = hit {
            return self.all_inner(l, k);
        }
        let before = self.sel.clone();
        self.sel = Selection::default();
        match hit {
            PickHit::Inner(..) => {}
            PickHit::Vertex(x) => self.sel.verts = vec![x],
            PickHit::Edge(a, b) => self.sel.verts = vec![a, b],
            PickHit::Line(l) => {
                self.sel.lines = [l].into();
            }
        }
        self.select_connected();
        let new = std::mem::replace(&mut self.sel, before);
        for x in new.verts {
            if !self.sel.verts.contains(&x) {
                self.sel.verts.push(x);
            }
        }
        self.sel.lines.extend(new.lines);
    }

    /// Double-click or Alt+click: the loop (or with `ring`, the ring) through
    /// the edge under the mouse. Shift adds to the selection.
    pub(super) fn loop_click(&mut self, v: &crate::viewport::ViewResult, pos: egui::Pos2, ring: bool, add: bool) {
        // In vertex mode, the nearest edge (as Blender does).
        let mode = self.tools.mode;
        if mode == EditMode::Vertices {
            self.tools.mode = EditMode::Edges;
        }
        let hit = self.pick_at(v, pos);
        self.tools.mode = mode;
        let t = self.topo();
        let Some(PickHit::Edge(a, b)) = hit else { return };
        let Some(e) = t.edge(&a, &b) else { return };
        let es = if ring { t.edge_ring(e) } else { t.edge_loop(e) };
        let n = es.len();
        self.put_edges(&t, es, add);
        self.status = format!("Edge {}: {n} edges", if ring { "ring" } else { "loop" });
    }

    /// Ctrl+click: the shortest path from the last pick to this one.
    /// Returns false when there is no path to take (so the click toggles).
    pub(super) fn path_click(&mut self, hit: &PickHit) -> bool {
        let t = self.topo();
        match hit {
            PickHit::Vertex(x) | PickHit::Edge(x, _) => {
                let Some(from) = self.sel.verts.last().and_then(|v| t.vertex(v)) else { return false };
                let to_ends: Vec<Vertex> = match hit {
                    PickHit::Edge(a, b) => vec![*a, *b],
                    _ => vec![*x],
                };
                // To the nearer end of a picked edge.
                let paths: Vec<Vec<usize>> =
                    to_ends.iter().filter_map(|v| t.vertex(v)).filter_map(|k| t.vertex_path(from, k)).collect();
                let Some(best) = paths.into_iter().min_by_key(|p| p.len()) else { return false };
                self.put_verts(&t, best, true);
                let ends: Vec<usize> = to_ends.iter().filter_map(|v| t.vertex(v)).collect();
                self.put_verts(&t, ends, true);
                true
            }
            PickHit::Inner(..) => false,
            PickHit::Line(l) => {
                let (Some(&to), Some(&from)) = (t.face_of_line.get(l), t.face_of_line.get(&self.cursor_line)) else { return false };
                if !self.sel.lines.contains(&self.cursor_line) {
                    return false;
                }
                let Some(p) = t.face_path(from, to) else { return false };
                self.put_faces(&t, p, true);
                self.cursor_line = *l;
                true
            }
        }
    }

    /// The box over the bottom left of the view for the last select tool's
    /// numbers (as Blender's "adjust last operation").
    pub(super) fn last_select_box(&mut self, ui: &egui::Ui, view: egui::Rect) {
        let Some((op, base, mode, result)) = self.tools.select.last.clone() else { return };
        if self.sel != result || self.geo.last.is_some() {
            self.tools.select.last = None; // something else happened since
            return;
        }
        let mut changed = false;
        let mut close = false;
        egui::Area::new(egui::Id::unique("ldps-last-select"))
            .pivot(egui::Align2::LEFT_BOTTOM)
            .fixed_pos(view.left_bottom() + egui::vec2(10.0, -10.0))
            .constrain_to(view)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(260.0);
                    ui.horizontal(|ui| {
                        ui.strong(op.label());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            close = ui.add(egui::Button::new("🗙").frame(false)).on_hover_text("Done").clicked();
                        });
                    });
                    let s = &mut self.tools.select;
                    ui.horizontal(|ui| match op {
                        SelOp::Similar(w) => {
                            ui.label("Threshold");
                            let v = &mut s.similar[similar_slot(w)];
                            changed |= if w.angular() {
                                ui.add(egui::DragValue::new(v).range(0.0..=90.0).speed(0.05).suffix("°")).changed()
                            } else {
                                let mut pc = *v * 100.0;
                                let c = ui.add(egui::DragValue::new(&mut pc).range(0.0..=100.0).speed(0.1).suffix(" %")).changed();
                                *v = pc / 100.0;
                                c
                            };
                        }
                        SelOp::Sharp => {
                            ui.label("Sharper than");
                            changed |= ui.add(egui::DragValue::new(&mut s.sharp_deg).range(1.0..=180.0).speed(0.2).suffix("°")).changed();
                        }
                        SelOp::Random => {
                            ui.label("Ratio");
                            let mut pc = s.random_ratio * 100.0;
                            changed |= ui.add(egui::DragValue::new(&mut pc).range(0.0..=100.0).speed(0.5).suffix(" %")).changed();
                            s.random_ratio = pc / 100.0;
                            ui.label("Seed");
                            changed |= ui.add(egui::DragValue::new(&mut s.random_seed).speed(0.2)).changed();
                        }
                        _ => {}
                    });
                });
            });
        if close {
            self.tools.select.last = None;
        } else if changed {
            self.sel = base;
            self.tools.mode = mode;
            self.select_op(op);
        }
    }
}

/// The Select menu (3D view header) and the Shift+G "Select similar" menu.
impl App {
    pub(super) fn select_tools_menu(&mut self, ui: &mut egui::Ui) {
        use Action::*;
        for a in [SelectAll, SelectNone, SelectInverse] {
            self.menu_item(ui, a);
        }
        ui.separator();
        for a in [SelectRandom, SelectChecker] {
            self.menu_item(ui, a);
        }
        ui.separator();
        for a in [SelectMore, SelectLess] {
            self.menu_item(ui, a);
        }
        ui.separator();
        for a in [SelectConnected, SelectLinkedPick] {
            self.menu_item(ui, a);
        }
        ui.menu_button("Select similar", |ui| self.similar_menu(ui));
        ui.menu_button("Select all by trait", |ui| {
            for a in [SelectNonManifold, SelectLoose, SelectSharp, SelectTriangles, SelectQuads] {
                self.menu_item(ui, a);
            }
        });
        ui.menu_button("Select loops", |ui| {
            for a in [SelectLoops, SelectRings, SelectBoundary] {
                self.menu_item(ui, a);
            }
        });
    }

    /// Shift+G: the "Select similar" menu at the mouse, until a pick, Esc or
    /// a click elsewhere.
    pub(super) fn similar_popup(&mut self, ui: &egui::Ui, view: egui::Rect) {
        let Some(at) = self.tools.select.similar_menu else { return };
        let at = if view.contains(at) { at } else { view.center() };
        let shown = egui::Area::new(egui::Id::unique("ldps-similar-menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(at)
            .constrain_to(view)
            .show(ui.ctx(), |ui| {
                egui::Frame::menu(ui.style()).show(ui, |ui| {
                    ui.set_min_width(170.0);
                    ui.strong("Select similar");
                    ui.separator();
                    self.similar_menu(ui);
                })
            });
        // A pick queues its action.
        let picked = !self.queued.is_empty();
        let away = ui.input(|i| i.key_pressed(egui::Key::Escape) || (i.pointer.any_pressed() && !shown.response.contains_pointer()));
        if picked || away {
            self.tools.select.similar_menu = None;
        }
    }

    pub(super) fn similar_menu(&mut self, ui: &mut egui::Ui) {
        use Action::*;
        ui.label(egui::RichText::new("FACES").small().weak());
        for a in [SimilarCoplanar, SimilarNormal, SimilarArea, SimilarPerimeter] {
            self.menu_item(ui, a);
        }
        ui.label(egui::RichText::new("EDGES").small().weak());
        for a in [SimilarLength, SimilarDirection] {
            self.menu_item(ui, a);
        }
        ui.label(egui::RichText::new("LINES").small().weak());
        for a in [SelectSameColour, SelectSameType] {
            self.menu_item(ui, a);
        }
    }
}
