//! The 3D cursor, as in Blender: a point placed with Shift+right-click
//! (snapping like Draw), moved by the snap menu (Shift+S), and used as the
//! pivot, for primitives and for new helper vertices. "Origin to cursor"
//! moves the whole file so the cursor's point becomes 0,0,0. Decisions in
//! `docs/cursor-decisions.md`.

use super::App;
use crate::viewport::{ViewResult, project};
use eframe::egui::{self, Color32, Pos2, Stroke};
use glam::DVec3;
use ldps_core::decimal::Dec;
use ldps_core::edit::{centre, transform_lines};
use ldps_core::mesh::Affine;
use ldps_core::model::Vertex;

impl App {
    /// The point R, S and the gizmo turn and scale about: `c` (the
    /// selection's middle), or the 3D cursor when that is the pivot.
    pub(super) fn pivot_or(&self, c: [f64; 3]) -> [f64; 3] {
        if self.settings.pivot_cursor { self.cursor3d } else { c }
    }

    /// The cursor as a vertex, rounded to the file's precision.
    pub(super) fn cursor_vertex3d(&self) -> Vertex {
        let places = self.config.precision.coords;
        let d = |x: f64| Dec::from_f64(x, places).unwrap_or(Dec::ZERO);
        Vertex::new(d(self.cursor3d[0]), d(self.cursor3d[1]), d(self.cursor3d[2]))
    }

    /// Put the cursor somewhere (rounded to the file's precision). The
    /// Primitives panel's centre follows it.
    pub(super) fn set_cursor3d(&mut self, p: [f64; 3]) {
        let k = 10f64.powi(self.config.precision.coords as i32);
        let p = p.map(|x| {
            let r = (x * k).round() / k;
            if r == 0.0 { 0.0 } else { r }
        });
        self.cursor3d = p;
        self.panes.prims.shape.centre = p;
        self.status = format!("3D cursor at {} {} {}", p[0], p[1], p[2]);
    }

    /// Shift+right-click: the cursor where Draw would put a point.
    pub(super) fn place_cursor(&mut self, v: &ViewResult, pos: Pos2, free: bool) {
        if let Some(p) = self.snap_point(v, pos, free) {
            self.set_cursor3d(p.to_array());
        }
    }

    pub(super) fn cursor_to_selected(&mut self) {
        match self.target().and_then(|t| centre(self.target_points(&t))) {
            Some(c) => self.set_cursor3d(c),
            None => self.status = "Cursor to selected: select something first".into(),
        }
    }

    pub(super) fn cursor_to_origin(&mut self) {
        self.set_cursor3d([0.0; 3]);
    }

    /// Move the selection as a whole so its middle lands on the cursor.
    pub(super) fn selection_to_cursor(&mut self) {
        let Some(c) = self.target().and_then(|t| centre(self.target_points(&t))) else {
            self.status = "Selection to cursor: select something first".into();
            return;
        };
        let to = self.cursor3d;
        let d = [to[0] - c[0], to[1] - c[1], to[2] - c[2]];
        self.apply_transform("Selection to cursor", |_| Affine::translation(d));
    }

    /// Move the whole file so the cursor's point becomes 0,0,0. The view and
    /// the selection go along, so nothing seems to jump.
    pub(super) fn origin_to_cursor(&mut self) {
        let c = self.cursor_vertex3d().f();
        if c == [0.0; 3] {
            self.status = "Origin to cursor: the cursor is already at the origin".into();
            return;
        }
        let xf = Affine::translation([-c[0], -c[1], -c[2]]);
        let all = (0..self.doc.lines.len()).collect();
        let edits = transform_lines(&self.doc, &all, &xf, self.config.precision);
        self.commit_edits(&edits, "Origin to cursor");
        let places = self.config.precision.coords;
        self.sel.verts = self.sel.verts.iter().map(|v| ldps_core::edit::transform_vertex(v, &xf, places)).collect();
        self.viewport.camera.target -= DVec3::from(c);
        self.cursor3d = [0.0; 3];
        self.panes.prims.shape.centre = [0.0; 3];
        self.status = format!("Origin moved to {} {} {}: everything shifted by {} {} {}", c[0], c[1], c[2], -c[0], -c[1], -c[2]);
    }

    /// The cursor in the view: a red and white ring with a cross, as in
    /// Blender.
    pub(super) fn draw_cursor3d(&self, painter: &egui::Painter, v: &ViewResult) {
        let Some(p) = project(&v.view_proj, v.rect, self.cursor3d) else { return };
        if !v.rect.contains(p) {
            return;
        }
        let r = 9.0;
        let n = 16;
        for k in 0..n {
            let a0 = k as f32 / n as f32 * std::f32::consts::TAU;
            let a1 = (k + 1) as f32 / n as f32 * std::f32::consts::TAU;
            let col = if k % 2 == 0 { Color32::from_rgb(230, 60, 60) } else { Color32::WHITE };
            painter.line_segment([p + egui::vec2(a0.cos(), a0.sin()) * r, p + egui::vec2(a1.cos(), a1.sin()) * r], Stroke::new(2.0, col));
        }
        let dark = Stroke::new(1.0, Color32::from_black_alpha(200));
        for d in [egui::vec2(1.0, 0.0), egui::vec2(0.0, 1.0)] {
            painter.line_segment([p + d * (r + 2.0), p + d * (r + 8.0)], dark);
            painter.line_segment([p - d * (r + 2.0), p - d * (r + 8.0)], dark);
        }
    }

    /// The Shift+S menu at the pointer.
    pub(super) fn snap_popup(&mut self, ui: &egui::Ui, view: egui::Rect) {
        let Some(at) = self.tools.snap_menu else { return };
        let at = if view.contains(at) { at } else { view.center() };
        let shown = egui::Area::new(egui::Id::unique("ldps-snap-menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(at)
            .constrain_to(view)
            .show(ui.ctx(), |ui| {
                egui::Frame::menu(ui.style()).show(ui, |ui| {
                    ui.set_min_width(170.0);
                    ui.strong("Snap");
                    ui.separator();
                    self.snap_menu_items(ui);
                })
            });
        let picked = !self.queued.is_empty();
        let away = ui.input(|i| i.key_pressed(egui::Key::Escape) || (i.pointer.any_pressed() && !shown.response.contains_pointer()));
        if picked || away {
            self.tools.snap_menu = None;
        }
    }

    pub(super) fn snap_menu_items(&mut self, ui: &mut egui::Ui) {
        use crate::actions::Action::*;
        for a in [CursorToSelected, CursorToOrigin] {
            self.menu_item(ui, a);
        }
        ui.separator();
        self.menu_item(ui, SelectionToCursor);
        ui.separator();
        self.menu_item(ui, OriginToCursor);
    }
}
