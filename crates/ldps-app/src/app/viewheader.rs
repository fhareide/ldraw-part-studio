//! The header of the 3D view, in the style of Blender's: what a click
//! selects, grid, projection, X-ray, the
//! Overlays popover and the shading buttons. Also the axis gizmo and the
//! statistics drawn over the view.

use super::App;
use super::tools::{ALL_TYPES, EditMode, T_CONDS, T_FACES, T_LINES, T_REFS};
use crate::actions::Action;
use crate::viewport::{StdView, ViewResult, project};
use eframe::egui;
use egui::containers::menu::{MenuButton, MenuConfig};
use egui::{Color32, Painter, Pos2, Rect, Response, RichText, Sense, Stroke, vec2};
use glam::DVec3;

/// A "⋯" button at the right of a panel's first row, with the panel's
/// commands, so panels show fields rather than rows of buttons.
pub(super) fn more_menu(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.menu_button(RichText::new("…").strong(), add).response.on_hover_text("More");
    });
}

/// A square icon button, drawn rather than taken from a font so it looks
/// the same everywhere.
pub(super) fn icon_button(ui: &mut egui::Ui, selected: bool, tip: &str, paint: impl FnOnce(&Painter, Rect, Color32, Color32)) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(26.0, 22.0), Sense::click());
    let v = ui.style().interact_selectable(&resp, selected);
    let p = ui.painter();
    if selected {
        p.rect_filled(rect, 4.0, ui.visuals().selection.bg_fill);
    } else if resp.hovered() {
        p.rect_filled(rect, 4.0, v.weak_bg_fill);
    }
    let fg = if selected { ui.visuals().strong_text_color() } else { v.fg_stroke.color };
    paint(p, rect.shrink2(vec2(7.0, 5.0)), fg, fg.gamma_multiply(0.35));
    resp.on_hover_text(tip)
}

/// A small triangle used by the select-type icons: its corners.
fn tri(r: Rect) -> [Pos2; 3] {
    [r.left_bottom(), r.right_bottom(), egui::pos2(r.center().x, r.top())]
}

/// The gizmo icons: arrows, a ring, or handles with boxes.
fn paint_gizmo(p: &Painter, r: Rect, fg: Color32, faint: Color32, kind: super::xform::Xform) {
    use super::xform::Xform;
    let c = r.left_bottom() + vec2(2.0, -2.0);
    let (x, y) = (r.right_bottom() + vec2(0.0, -2.0), r.left_top() + vec2(2.0, 0.0));
    let s = Stroke::new(1.5, fg);
    match kind {
        Xform::Move => {
            for (end, d) in [(x, vec2(1.0, 0.0)), (y, vec2(0.0, -1.0))] {
                p.line_segment([c, end], s);
                let n = vec2(-d.y, d.x);
                p.add(egui::Shape::convex_polygon(vec![end + d * 2.0, end - d * 3.0 + n * 2.5, end - d * 3.0 - n * 2.5], fg, Stroke::NONE));
            }
        }
        Xform::Rotate => {
            p.circle_stroke(r.center(), r.height() * 0.5, s);
            p.circle_filled(r.center(), 1.5, faint);
            p.circle_filled(r.center() + vec2(r.height() * 0.5, 0.0), 2.2, fg);
        }
        Xform::Scale => {
            for end in [x, y] {
                p.line_segment([c, end], s);
                p.rect_filled(Rect::from_center_size(end, vec2(4.5, 4.5)), 0.5, fg);
            }
            p.rect_stroke(Rect::from_min_max(c - vec2(0.0, 5.0), c + vec2(5.0, 0.0)), 0.0, Stroke::new(1.0, faint), egui::StrokeKind::Middle);
        }
    }
}

/// The Draw icon: a pen over a line.
fn paint_pen(p: &Painter, r: Rect, fg: Color32, faint: Color32) {
    p.line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, faint));
    let tip = r.left_bottom() + vec2(2.0, -2.0);
    let top = r.right_top() + vec2(-1.0, 1.0);
    let d = (top - tip).normalized();
    let n = vec2(-d.y, d.x) * 2.2;
    let body = tip + d * 3.0;
    p.add(egui::Shape::convex_polygon(vec![tip, body + n, top + n, top - n, body - n], fg, Stroke::NONE));
}

/// The Add icons: a helper vertex's cross, a line, a conditional line, a
/// triangle and a quad.
fn paint_add(p: &Painter, r: Rect, fg: Color32, faint: Color32, kind: super::add::AddKind) {
    use super::add::AddKind;
    let s = Stroke::new(1.5, fg);
    match kind {
        AddKind::Vertex => {
            let (c, d) = (r.center(), r.height() * 0.45);
            p.line_segment([c + vec2(-d, -d), c + vec2(d, d)], s);
            p.line_segment([c + vec2(-d, d), c + vec2(d, -d)], s);
        }
        AddKind::Line => {
            let (a, b) = (r.left_bottom(), r.right_top());
            p.line_segment([a, b], Stroke::new(2.0, fg));
            p.circle_filled(a, 2.0, fg);
            p.circle_filled(b, 2.0, fg);
        }
        AddKind::Cond => {
            let (a, b) = (r.left_bottom(), r.right_top());
            p.extend(egui::Shape::dashed_line(&[a, b], Stroke::new(2.0, fg), 3.0, 2.0));
            p.circle_stroke(r.left_top() + vec2(1.5, 1.5), 1.8, Stroke::new(1.0, faint));
            p.circle_stroke(r.right_bottom() - vec2(1.5, 1.5), 1.8, Stroke::new(1.0, faint));
        }
        AddKind::Triangle => {
            p.add(egui::Shape::convex_polygon(tri(r).to_vec(), faint, s));
        }
        AddKind::Quad => {
            let q = vec![r.left_bottom(), r.right_bottom() + vec2(-2.0, 0.0), r.right_top(), r.left_top() + vec2(2.0, 0.0)];
            p.add(egui::Shape::convex_polygon(q, faint, s));
        }
    }
}

/// The Edges icon: a thin triangle with one side bold, dots at its ends.
fn paint_edge(p: &Painter, r: Rect, fg: Color32, faint: Color32) {
    let [a, b, c] = tri(r);
    let thin = Stroke::new(1.0, faint);
    p.line_segment([a, b], thin);
    p.line_segment([c, a], thin);
    p.line_segment([b, c], Stroke::new(2.0, fg));
    for q in [b, c] {
        p.circle_filled(q, 2.2, fg);
    }
}

/// A brick with a stud: subfile references.
fn paint_ref(p: &Painter, r: Rect, fg: Color32) {
    let c = r.center();
    let body = Rect::from_center_size(c + vec2(0.0, 2.0), vec2(r.width() * 0.62, r.height() * 0.36));
    p.rect_filled(body, 1.0, fg.gamma_multiply(0.9));
    let stud = Rect::from_center_size(egui::pos2(c.x, body.top() - 2.0), vec2(r.width() * 0.26, 4.0));
    p.rect_filled(stud, 1.0, fg.gamma_multiply(0.9));
}

fn paint_type(p: &Painter, r: Rect, fg: Color32, faint: Color32, t: u8, verts: bool) {
    if t == T_REFS {
        paint_ref(p, r, fg);
        return;
    }
    let [a, b, c] = tri(r);
    let thin = Stroke::new(1.0, faint);
    let bold = Stroke::new(2.0, fg);
    if t & T_FACES != 0 {
        p.add(egui::Shape::convex_polygon(vec![a, b, c], fg.gamma_multiply(if t == T_FACES { 0.9 } else { 0.35 }), Stroke::NONE));
    }
    p.line_segment([a, b], if t & T_LINES != 0 { bold } else { thin });
    p.line_segment([b, c], if t & T_LINES != 0 && t != T_LINES | T_CONDS { bold } else { thin });
    if t & T_CONDS != 0 {
        // Dashed: conditional lines.
        let (s, e) = (c, a);
        for k in [0.0, 0.4, 0.8] {
            p.line_segment([s.lerp(e, k), s.lerp(e, k + 0.22)], bold);
        }
    } else {
        p.line_segment([c, a], thin);
    }
    if verts {
        for q in [a, b, c] {
            p.circle_filled(q, 2.2, fg);
        }
    }
}

impl App {
    /// The row above the 3D view.
    /// The bar over the 3D view: the editing tools on the left, the view's
    /// on the right. One row when both fit (by their widths last frame);
    /// else the view's tools go on a row of their own, and a row that is
    /// still too wide wraps.
    pub(super) fn view_header(&mut self, ui: &mut egui::Ui) {
        let avail = ui.available_width();
        let [left, right] = self.shell.view_bar;
        if left + right + 12.0 <= avail {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                let l = ui.horizontal(|ui| self.view_header_left(ui)).response.rect.width();
                let r = ui
                    .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        self.view_header_right(ui);
                        ui.min_rect().width()
                    })
                    .inner;
                self.shell.view_bar = [l, r];
            });
            return;
        }
        let l = if left > avail {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                self.view_header_left(ui);
            });
            left
        } else {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                self.view_header_left(ui);
            })
            .response
            .rect
            .width()
        };
        let wrap = right > avail;
        let r = ui
            .with_layout(egui::Layout::right_to_left(egui::Align::Min).with_main_wrap(wrap), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                self.view_header_right(ui);
                ui.min_rect().width()
            })
            .inner;
        self.shell.view_bar = [l, if wrap { right } else { r }];
    }

    /// Selection modes, Draw and Add, select everything, subfiles in place, the gizmos.
    fn view_header_left(&mut self, ui: &mut egui::Ui) {
            let shift = ui.input(|i| i.modifiers.shift);
            let lines_mode = self.tools.mode == EditMode::Primitives;
            let key = |app: &App, a: Action| {
                let k = app.keymap.text(a);
                if k.is_empty() { String::new() } else { format!("  ({k})") }
            };

            // Mesh selection as in any 3D program: vertices, edges, faces.
            let tip = format!("Select vertices{}", key(self, Action::ModeVertices));
            if icon_button(ui, self.tools.mode == EditMode::Vertices, &tip, |p, r, fg, faint| paint_type(p, r, fg, faint, 0, true))
                .clicked()
            {
                self.tools.mode = EditMode::Vertices;
            }
            let tip = format!(
                "Select edges{}\nAny side of a face or line: a click selects its two vertices, so they move together",
                key(self, Action::ModeEdges)
            );
            if icon_button(ui, self.tools.mode == EditMode::Edges, &tip, paint_edge).clicked() {
                self.tools.mode = EditMode::Edges;
            }
            let type_button = |ui: &mut egui::Ui, app: &mut App, t: u8, a: Action, name: &str, digit: &'static str| {
                let on = lines_mode && app.tools.types & t != 0 && app.tools.types != ALL_TYPES;
                let tip = format!("Select {name}{}\nShift-click to add or remove it from what is picked", key(app, a));
                let r = icon_button(ui, on, &tip, |p, r, fg, faint| {
                    paint_type(p, r, fg, faint, t, false);
                    if !digit.is_empty() {
                        // The LDraw line type, in the corner.
                        p.text(r.right_top() + vec2(5.0, -3.0), egui::Align2::RIGHT_TOP, digit, egui::FontId::proportional(9.0), fg);
                    }
                });
                if r.clicked() {
                    if shift {
                        app.tools.toggle_type(t);
                    } else {
                        app.tools.select_only(t);
                    }
                }
            };
            type_button(ui, self, T_FACES, Action::SelectFaces, "faces (triangles and quads)", "");
            type_button(ui, self, T_REFS, Action::SelectSubfiles, "subfiles (LDraw type 1)", "1");
            ui.add_space(3.0);
            ui.separator();
            // The LDraw line types: 2 (edge lines) and 5 (conditional lines).
            type_button(ui, self, T_LINES, Action::SelectLines, "edge lines (LDraw type 2)", "2");
            type_button(ui, self, T_CONDS, Action::SelectConds, "conditional lines (LDraw type 5)", "5");
            ui.add_space(3.0);
            ui.separator();
            // Draw: the poly tool, faces only; while on, where it draws.
            let tip = format!(
                "Draw{}\nFaces only. Click from an open edge to add a triangle (the next one beside it makes a quad when flat); away from edges, three clicks are a triangle's corners. Drag an edge to extrude it. F fills along a hole, B bridges two edges, Shift+click deletes. Snaps to vertices, edges, then the grid; Ctrl flips snapping; X/Y/Z lock; type a length",
                key(self, Action::ToggleDraw)
            );
            let drawing = self.tools.draw.on && self.tools.draw.add.is_none();
            // Draw, Add and the gizmos are off in Review mode.
            let edit = !self.reviewing();
            if ui.add_enabled_ui(edit, |ui| icon_button(ui, drawing, &tip, paint_pen)).inner.clicked() {
                self.queue(Action::ToggleDraw);
            }
            // Add (Shift+A): one button per kind; the running one is lit.
            {
                use super::add::AddKind;
                for (kind, a) in [
                    (AddKind::Vertex, Action::AddVertex),
                    (AddKind::Line, Action::AddLine),
                    (AddKind::Cond, Action::AddCond),
                    (AddKind::Triangle, Action::AddTriangle),
                    (AddKind::Quad, Action::AddQuad),
                ] {
                    let on = self.tools.draw.add == Some(kind);
                    let tip = format!("Add {}{}\nThe selected vertices first, then click the rest; stays on until Esc", kind.label().to_lowercase(), key(self, a));
                    if ui.add_enabled_ui(edit, |ui| icon_button(ui, on, &tip, |p, r, fg, faint| paint_add(p, r, fg, faint, kind))).inner.clicked() {
                        self.queue(a);
                    }
                }
            }
            if self.tools.draw.on {
                use super::draw::PlaneChoice;
                let name = match self.tools.draw.plane_choice {
                    PlaneChoice::Auto => "Plane: auto",
                    PlaneChoice::World(0) => "Plane: YZ (side)",
                    PlaneChoice::World(1) => "Plane: XZ (floor)",
                    PlaneChoice::World(_) => "Plane: XY (front)",
                    PlaneChoice::Fixed => "Plane: set",
                };
                ui.menu_button(RichText::new(name).small(), |ui| {
                    let d = &mut self.tools.draw;
                    ui.radio_value(&mut d.plane_choice, PlaneChoice::Auto, "Auto: the face under the pointer, else the view's")
                        .on_hover_text("On a face, points go on its plane; elsewhere on the world plane facing the view, through the last point");
                    ui.radio_value(&mut d.plane_choice, PlaneChoice::World(1), "XZ (floor)");
                    ui.radio_value(&mut d.plane_choice, PlaneChoice::World(2), "XY (front)");
                    ui.radio_value(&mut d.plane_choice, PlaneChoice::World(0), "YZ (side)");
                    ui.separator();
                    if ui.button("From the selection (3 vertices or a face)").clicked() {
                        self.queue(Action::DrawPlaneFromSelection);
                        ui.close();
                    }
                    if ui.button("Pick a face...").on_hover_text("The next click on a face sets the plane").clicked() {
                        self.tools.draw.pick_plane = true;
                        ui.close();
                    }
                });
            }
            ui.add_space(3.0);
            ui.separator();
            let tip = format!("Select everything: lines, faces and subfiles{}", key(self, Action::ModePrimitives));
            let all = lines_mode && self.tools.types == ALL_TYPES;
            if icon_button(ui, all, &tip, |p, r, fg, faint| paint_type(p, r, fg, faint, ALL_TYPES, true)).clicked() {
                self.queue(Action::ModePrimitives);
            }
            ui.add_space(3.0);
            ui.separator();
            let tip = format!(
                "Edit subfiles in place{}\nA click on a subfile of your own (not a library file or primitive) edits it inside the part; a click on the part goes back",
                key(self, Action::ToggleInline)
            );
            if icon_button(ui, self.settings.inline_edit, &tip, |p, r, fg, faint| {
                // A part with a subpart inside it, the subpart picked out.
                p.rect_stroke(r, 2.0, Stroke::new(1.0, faint), egui::StrokeKind::Middle);
                let inner = Rect::from_min_size(r.center() - vec2(1.0, 4.0), vec2(r.width() * 0.45, r.height() * 0.55));
                p.rect_filled(inner, 1.5, fg.gamma_multiply(0.35));
                p.rect_stroke(inner, 1.5, Stroke::new(1.5, fg), egui::StrokeKind::Middle);
            })
            .clicked()
            {
                self.queue(Action::ToggleInline);
            }
            ui.add_space(3.0);
            ui.separator();
            // The gizmo on the selection: move, rotate or scale (a click on
            // the one shown hides it), and the orientation it uses.
            use super::xform::{Orient, Xform};
            for (kind, a, help) in [
                (Xform::Move, Action::GizmoMove, "Move gizmo: drag an arrow to move along it, the middle to move freely"),
                (Xform::Rotate, Action::GizmoRotate, "Rotate gizmo: drag a ring to turn about its axis, the outer ring about the view"),
                (Xform::Scale, Action::GizmoScale, "Scale gizmo: drag a handle to scale along it, the middle to scale evenly"),
            ] {
                let tip = format!("{help}{}\nClick again to hide it", key(self, a));
                let on = self.tools.gizmo == Some(kind);
                if ui.add_enabled_ui(edit, |ui| icon_button(ui, on, &tip, |p, r, fg, faint| paint_gizmo(p, r, fg, faint, kind))).inner.clicked() {
                    self.queue(a);
                }
            }
            let tip = format!(
                "Orientation of the gizmo and the second X/Y/Z press{}\nGlobal: the file's axes. Local: a selected subfile's own axes. Normal: along the selected faces' normal",
                key(self, Action::NextOrientation)
            );
            egui::ComboBox::from_id_salt("orientation")
                .width(70.0)
                .selected_text(RichText::new(self.tools.orient.label()).small())
                .show_ui(ui, |ui| {
                    for o in Orient::ALL {
                        ui.selectable_value(&mut self.tools.orient, o, o.label());
                    }
                })
                .response
                .on_hover_text(tip);
            let pivot = if self.settings.pivot_cursor { "3D cursor" } else { "Middle" };
            egui::ComboBox::from_id_salt("pivot")
                .width(70.0)
                .selected_text(RichText::new(pivot).small())
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.settings.pivot_cursor, false, "Middle");
                    ui.selectable_value(&mut self.settings.pivot_cursor, true, "3D cursor");
                })
                .response
                .on_hover_text("Pivot: what R, S, the gizmo and the Selection panel turn, scale and mirror about\nMiddle: the selection's middle. 3D cursor: the cursor (Shift+right-click, Shift+S)");

    }

    /// Right to left: shading, X-ray, overlays, projection, grid and snapping.
    fn view_header_right(&mut self, ui: &mut egui::Ui) {
            let key = |app: &App, a: Action| {
                let k = app.keymap.text(a);
                if k.is_empty() { String::new() } else { format!("  ({k})") }
            };
                self.shading_buttons(ui);
                ui.add_space(4.0);
                let tip = format!("X-ray: clicks and boxes also pick what is behind faces{}", key(self, Action::ToggleXray));
                if icon_button(ui, self.settings.xray, &tip, |p, r, fg, faint| {
                    // Two overlapping squares, the back one showing through.
                    let s = r.height() * 0.75;
                    let back = Rect::from_min_size(r.right_top() - vec2(s, 0.0), vec2(s, s));
                    let front = Rect::from_min_size(r.left_bottom() - vec2(0.0, s), vec2(s, s));
                    p.rect_stroke(back, 1.0, Stroke::new(1.2, fg), egui::StrokeKind::Middle);
                    p.rect_filled(front, 1.0, faint);
                    p.rect_stroke(front, 1.0, Stroke::new(1.2, fg), egui::StrokeKind::Middle);
                })
                .clicked()
                {
                    self.queue(Action::ToggleXray);
                }
                ui.add_space(6.0);
                self.overlays_button(ui);
                ui.add_space(6.0);
                let ortho = self.viewport.camera.ortho;
                let tip = format!("Perspective or orthographic{}", key(self, Action::ToggleOrtho));
                if ui.add(egui::Button::new(if ortho { "Ortho" } else { "Persp" }).frame_when_inactive(false)).on_hover_text(tip).clicked()
                {
                    self.queue(Action::ToggleOrtho);
                }
                ui.add_space(4.0);
                egui::ComboBox::from_id_salt("grid")
                    .selected_text(if self.tools.grid > 0.0 { format!("{} LDU", self.tools.grid) } else { "No grid".into() })
                    .width(76.0)
                    .show_ui(ui, |ui| {
                        for g in [0.0, 0.01, 0.1, 0.5, 1.0, 2.0, 4.0, 5.0, 10.0, 20.0] {
                            let label = if g > 0.0 { format!("{g} LDU") } else { "No grid".into() };
                            ui.selectable_value(&mut self.tools.grid, g, label);
                        }
                    })
                    .response
                    .on_hover_text("Grid step for moving and snapping");
                ui.add_space(2.0);
                self.snap_buttons(ui);
    }

    /// Blender's magnet and its "Snap to" menu (right to left: menu, then magnet).
    fn snap_buttons(&mut self, ui: &mut egui::Ui) {
        use crate::settings::SnapWith;
        let to = self.settings.snap_to;
        let names: Vec<&str> = [(to.increment, "Grid"), (to.vertex, "Vertex"), (to.edge, "Edge"), (to.face, "Face")]
            .into_iter()
            .filter_map(|(on, n)| on.then_some(n))
            .collect();
        let label = match names.len() {
            0 => "Nothing".to_string(),
            1 => names[0].to_string(),
            _ => format!("{} +{}", names[0], names.len() - 1),
        };
        let mut changed = false;
        ui.menu_button(RichText::new(label).small(), |ui| {
            ui.label(RichText::new("Snap to").strong());
            let s = &mut self.settings.snap_to;
            changed |= ui.checkbox(&mut s.increment, "Grid steps (increment)").changed();
            changed |= ui.checkbox(&mut s.vertex, "Vertex").changed();
            changed |= ui.checkbox(&mut s.edge, "Edge and edge middle").changed();
            changed |= ui.checkbox(&mut s.face, "Face").changed();
            ui.separator();
            ui.label(RichText::new("Snap with").strong());
            for (w, name, tip) in [
                (SnapWith::Closest, "Closest", "The moving vertex nearest the target"),
                (SnapWith::Center, "Center", "The middle of what moves"),
                (SnapWith::Median, "Median", "The average of what moves"),
                (SnapWith::Active, "Active", "The vertex selected last"),
            ] {
                changed |= ui.radio_value(&mut self.settings.snap_with, w, name).on_hover_text(tip).changed();
            }
        })
        .response
        .on_hover_text("What moves, Draw and the 3D cursor snap to");
        if changed {
            self.save_settings();
        }
        let k = self.keymap.text(Action::ToggleSnap);
        let tip = if k.is_empty() { "Snapping (Ctrl flips it while held)".to_string() } else { format!("Snapping  ({k}); Ctrl flips it while held") };
        if icon_button(ui, self.settings.snap, &tip, |p, r, fg, _| {
            // A horseshoe magnet: an arc with two legs.
            let c = r.center() + vec2(0.0, -1.0);
            let rad = r.height() * 0.32;
            let arc: Vec<Pos2> = (0..=12).map(|i| {
                let a = std::f32::consts::PI * (i as f32 / 12.0);
                c + vec2(-rad * a.cos(), rad * a.sin())
            }).collect();
            p.add(egui::Shape::line(arc, Stroke::new(2.2, fg)));
            for x in [-rad, rad] {
                p.line_segment([c + vec2(x, 0.0), c + vec2(x, -rad * 1.1)], Stroke::new(2.2, fg));
            }
        })
        .clicked()
        {
            self.queue(Action::ToggleSnap);
        }
    }

    fn shading_buttons(&mut self, ui: &mut egui::Ui) {
        // Right to left: smooth, solid, wireframe.
        let o = &self.viewport.options;
        let (wire, solid, smooth) = (!o.faces, o.faces && !o.smooth, o.faces && o.smooth);
        let lit = o.lighting;
        if icon_button(ui, smooth, "Solid, smooth shading on curved surfaces", |p, r, fg, _| {
            let c = r.center();
            let rad = r.height() * 0.55;
            p.circle_filled(c, rad, fg.gamma_multiply(0.55));
            p.circle_filled(c + vec2(-rad * 0.3, -rad * 0.3), rad * 0.55, fg.gamma_multiply(0.8));
            p.circle_filled(c + vec2(-rad * 0.4, -rad * 0.4), rad * 0.25, fg);
        })
        .clicked()
        {
            self.queue(Action::ShadeSmooth);
        }
        let tip = if lit { "Solid, flat shading" } else { "Solid (unlit: View > Shading)" };
        if icon_button(ui, solid, tip, |p, r, fg, _| {
            p.circle_filled(r.center(), r.height() * 0.55, fg);
        })
        .clicked()
        {
            self.queue(Action::ShadeSolid);
        }
        if icon_button(ui, wire, "Wireframe", |p, r, fg, _| {
            let c = r.center();
            let rad = r.height() * 0.55;
            p.circle_stroke(c, rad, Stroke::new(1.3, fg));
            p.line_segment([c - vec2(rad, 0.0), c + vec2(rad, 0.0)], Stroke::new(1.0, fg));
            p.add(egui::Shape::ellipse_stroke(c, vec2(rad * 0.45, rad), Stroke::new(1.0, fg)));
        })
        .clicked()
        {
            self.queue(Action::ShadeWireframe);
        }
    }

    fn overlays_button(&mut self, ui: &mut egui::Ui) {
        let button = egui::Button::new("Overlays ⏷").selected(true);
        MenuButton::from_button(button)
            .config(MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside))
            .ui(ui, |ui| {
                ui.set_min_width(230.0);
                self.overlays(ui);
            })
            .0
            .on_hover_text("What is drawn over the part");
    }

    /// The overlay switches, as a popover that stays open.
    fn overlays(&mut self, ui: &mut egui::Ui) {
        use Action::*;
        let groups: [(&str, &[Action]); 5] = [
            ("Lines", &[ToggleEdges, ToggleConds, ToggleAllConds]),
            ("Faces", &[ToggleFaceWires, ToggleBfc, ToggleBfcBack]),
            ("Vertices", &[ToggleVertexDots]),
            ("Guides", &[ToggleFloor, ToggleAxes]),
            ("Context", &[ToggleContext, ToggleStats]),
        ];
        for (i, (name, list)) in groups.iter().enumerate() {
            if i > 0 {
                ui.add_space(4.0);
            }
            ui.label(RichText::new(name.to_uppercase()).small().weak());
            for &a in *list {
                let mut on = self.checked(a).unwrap_or(false);
                let label = match a {
                    ToggleAxes => "Axis gizmo",
                    ToggleContext => "Part around a subfile",
                    ToggleAllConds => "All conditional lines",
                    _ => a.label(),
                };
                ui.horizontal(|ui| {
                    let r = ui.checkbox(&mut on, label);
                    let k = self.keymap.text(a);
                    if !k.is_empty() {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(k).weak().small());
                        });
                    }
                    if r.changed() {
                        self.queue(a);
                    }
                });
            }
        }
    }

    /// The View menu of the menu bar.
    pub(super) fn view_menu(&mut self, ui: &mut egui::Ui) {
        use Action::*;
        for a in [FrameAll, FrameSelection] {
            self.menu_item(ui, a);
        }
        ui.menu_button("View from", |ui| {
            for a in [ViewFront, ViewBack, ViewLeft, ViewRight, ViewTop, ViewBottom, ViewIso] {
                self.menu_item(ui, a);
            }
        });
        self.menu_item(ui, ToggleOrtho);
        self.menu_item(ui, ToggleFreeOrbit);
        self.menu_item(ui, ToggleSidebar);
        ui.separator();
        ui.label(RichText::new("SHADING").small().weak());
        for a in [ShadeWireframe, ShadeSolid, ShadeSmooth, ShadeUnlit] {
            self.menu_item(ui, a);
        }
        ui.menu_button("Overlays", |ui| self.overlays(ui));
        if self.mesh.instances.len() > 1 {
            self.menu_item(ui, NextCopy);
        }
        ui.separator();
        for a in [ZoomIn, ZoomOut, ZoomReset] {
            self.menu_item(ui, a);
        }
    }

    pub(super) fn select_menu(&mut self, ui: &mut egui::Ui) {
        use Action::*;
        self.select_tools_menu(ui);
        ui.separator();
        ui.label(RichText::new("A CLICK PICKS").small().weak());
        for a in [ModeVertices, ModeEdges, SelectFaces, SelectSubfiles, SelectLines, SelectConds, ModePrimitives] {
            self.menu_item(ui, a);
        }
        ui.separator();
        self.menu_item(ui, ToggleXray);
    }

    pub(super) fn geometry_menu(&mut self, ui: &mut egui::Ui) {
        use Action::*;
        self.menu_item(ui, Move);
        ui.menu_button("Add", |ui| self.add_menu_items(ui));
        ui.menu_button("Snap (3D cursor)", |ui| self.snap_menu_items(ui));
        ui.separator();
        for a in [Extrude, ExtrudeIndividual, Bevel, BevelVertices] {
            self.menu_item(ui, a);
        }
        ui.separator();
        for a in [SplitEdges, Subdivide, SmoothVertices] {
            self.menu_item(ui, a);
        }
        ui.separator();
        ui.menu_button("Merge", |ui| self.merge_menu_items(ui));
        self.menu_item(ui, SnapToGrid);
        ui.separator();
        for a in [Flip, MirrorX, MirrorY, MirrorZ] {
            self.menu_item(ui, a);
        }
        ui.separator();
        for a in [Cut, Copy, Paste, Duplicate, Delete] {
            self.menu_item(ui, a);
        }
        self.menu_item(ui, ToggleMoveAdjacent);
    }

    /// The selected vertices' coordinates. Enter in a field (or letting go
    /// of a drag) moves the vertex, or all of them by their middle point.
    /// Vertices drawn by subfiles are shown but cannot move.
    pub(super) fn vertex_section(&mut self, ui: &mut egui::Ui) {
        if self.sel.verts.is_empty() {
            return;
        }
        let verts = self.sel.verts.clone();
        let n = verts.len() as f64;
        let mid = verts.iter().fold([0.0; 3], |s, v| {
            let p = v.f();
            [s[0] + p[0] / n, s[1] + p[1] / n, s[2] + p[2] / n]
        });
        if self.tools.float_key != verts {
            self.tools.float_key = verts.clone();
            self.tools.float_edit = mid;
        }
        let own: Vec<bool> = verts.iter().map(|v| self.is_own_vertex(v)).collect();
        let movable = own.iter().any(|&o| o);
        let places = self.config.precision.coords as usize;
        let first = verts[0];
        // Where a single vertex comes from.
        let about = if verts.len() == 1 {
            if own[0] {
                let users = self.doc.lines.iter().filter(|l| l.kind.vertices().contains(&first)).count();
                format!("Used by {users} line(s)")
            } else {
                let from = self.sub_vertices().iter().find(|(v, _)| *v == first).map(|(_, l)| *l);
                match from.and_then(|l| self.doc.lines.get(l as usize).map(|x| (l, x))) {
                    Some((l, line)) => match &line.kind {
                        ldps_core::model::Kind::Ref(r) => format!("In {} (line {}), read-only", r.file, l + 1),
                        _ => "From a subfile, read-only".into(),
                    },
                    None => "From a subfile, read-only".into(),
                }
            }
        } else if verts.len() == 2 {
            let (a, b) = (verts[0].f(), verts[1].f());
            let d = ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
            format!("Distance {d:.places$}")
        } else {
            String::new()
        };
        let mut apply = false;
        {
            {
                {
                    let title = if verts.len() == 1 { "Vertex".to_string() } else { format!("{} vertices, middle", verts.len()) };
                    ui.label(RichText::new(title).strong());
                    egui::Grid::new("vertex-window").num_columns(2).spacing([8.0, 3.0]).show(ui, |ui| {
                        for (k, (name, col)) in [
                            ("X", Color32::from_rgb(230, 80, 80)),
                            ("Y", Color32::from_rgb(110, 200, 70)),
                            ("Z", Color32::from_rgb(80, 140, 240)),
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            ui.label(RichText::new(name).color(col).strong());
                            if movable {
                                let r = ui.add(
                                    egui::DragValue::new(&mut self.tools.float_edit[k]).speed(0.1).max_decimals(places).min_decimals(0),
                                );
                                apply |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                apply |= r.drag_stopped();
                            } else {
                                ui.label(RichText::new(format!("{:.places$}", mid[k])).monospace());
                            }
                            ui.end_row();
                        }
                    });
                    if !about.is_empty() {
                        ui.label(RichText::new(&about).small().weak());
                    }
                    if movable && own.iter().any(|&o| !o) {
                        ui.label(RichText::new("Subfile vertices stay where they are").small().weak());
                    }
                }
            }
        }
        if apply && self.tools.float_edit != mid {
            let to = self.tools.float_edit;
            if verts.len() == 1 {
                self.set_vertex(to);
            } else {
                let d = [to[0] - mid[0], to[1] - mid[1], to[2] - mid[2]];
                self.apply_transform("Move", |_| ldps_core::mesh::Affine::translation(d));
            }
            self.tools.float_key.clear(); // read the new position back
        }
    }

    /// The tabs down the right edge of the 3D view (as in Blender): click one
    /// to open the sidebar on it, click the open one to close it.
    pub(super) fn sidebar_tabs(&mut self, ui: &mut egui::Ui) {
        let names = ["Item", "Tool", "View"];
        ui.add_space(6.0);
        for (k, name) in names.iter().enumerate() {
            let on = self.settings.sidebar && self.settings.sidebar_tab == k as u8;
            let galley = ui.painter().layout_no_wrap(name.to_string(), egui::FontId::proportional(12.0), Color32::WHITE);
            let size = vec2(22.0, galley.size().x + 16.0);
            let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
            let v = ui.style().interact_selectable(&resp, on);
            if on {
                ui.painter().rect_filled(rect, 3.0, ui.visuals().selection.bg_fill);
            } else if resp.hovered() {
                ui.painter().rect_filled(rect, 3.0, v.weak_bg_fill);
            }
            let col = if on { ui.visuals().strong_text_color() } else { v.fg_stroke.color };
            // Text runs top to bottom.
            let pos = egui::pos2(rect.center().x + galley.size().y * 0.5, rect.top() + 8.0);
            ui.painter()
                .add(egui::epaint::TextShape::new(pos, galley, col).with_angle(std::f32::consts::FRAC_PI_2).with_override_text_color(col));
            let key = self.keymap.text(Action::ToggleSidebar);
            if resp.on_hover_text(format!("{name}  (sidebar: {key})")).clicked() {
                if on {
                    self.settings.sidebar = false;
                } else {
                    self.settings.sidebar = true;
                    self.settings.sidebar_tab = k as u8;
                }
                self.save_settings();
            }
            ui.add_space(2.0);
        }
    }

    /// How much of the view's right side the floating sidebar covers.
    pub(super) fn sidebar_inset(&self, view: Rect) -> f32 {
        if self.settings.sidebar { self.sidebar_width(view) + SIDEBAR_GAP } else { 0.0 }
    }

    fn sidebar_width(&self, view: Rect) -> f32 {
        self.settings.sidebar_width.clamp(180.0, (view.width() - 60.0).max(180.0))
    }

    /// The sidebar, floating over the top right of the 3D view (Blender's
    /// region overlap): as tall as its contents, see-through, and wider or
    /// narrower by dragging its left edge.
    pub(super) fn floating_sidebar(&mut self, ui: &egui::Ui, view: Rect) {
        if !self.settings.sidebar {
            return;
        }
        let w = self.sidebar_width(view);
        let top_right = view.right_top() + vec2(-SIDEBAR_GAP, SIDEBAR_GAP);
        let fill = ui.visuals().panel_fill.gamma_multiply(0.9);
        let stroke = egui::Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color.gamma_multiply(0.6));
        let shown = egui::Area::new(egui::Id::unique("ldps-view-sidebar"))
            .pivot(egui::Align2::RIGHT_TOP)
            .fixed_pos(top_right)
            .constrain_to(view)
            .show(ui.ctx(), |ui| {
                egui::Frame::new().fill(fill).stroke(stroke).corner_radius(6).inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
                    ui.set_width(w - 16.0);
                    ui.set_max_height(view.height() - 2.0 * SIDEBAR_GAP - 12.0);
                    self.sidebar(ui);
                });
            });
        // Drag the left edge to change the width.
        let r = shown.response.rect;
        let edge = Rect::from_min_max(r.left_top() - vec2(3.0, 0.0), r.left_bottom() + vec2(3.0, 0.0));
        let resp = ui.interact(edge, egui::Id::unique("ldps-sidebar-edge"), Sense::drag()).on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        if resp.dragged() {
            self.settings.sidebar_width = (w - resp.drag_delta().x).clamp(180.0, 600.0);
        }
        if resp.drag_stopped() {
            self.save_settings();
        }
    }

    /// The sidebar's content.
    pub(super) fn sidebar(&mut self, ui: &mut egui::Ui) {
        let w = ui.available_width();
        egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
            ui.set_max_width(w);
            ui.add_space(4.0);
            match self.settings.sidebar_tab {
                1 => self.tool_tab(ui),
                2 => self.view_tab(ui),
                _ => self.item_tab(ui),
            }
        });
    }

    fn item_tab(&mut self, ui: &mut egui::Ui) {
        if self.sel.lines.is_empty() && self.sel.verts.is_empty() {
            ui.label(RichText::new("Nothing selected").weak());
            ui.label(RichText::new("Pick vertices or lines in the view or the text.").small().weak());
            return;
        }
        self.selection_ui(ui);
    }

    fn tool_tab(&mut self, ui: &mut egui::Ui) {
        use Action::*;
        egui::CollapsingHeader::new("Select").default_open(true).show(ui, |ui| {
            for a in [ModeVertices, ModeEdges, SelectFaces, SelectSubfiles, SelectLines, SelectConds, ModePrimitives] {
                let mut on = self.checked(a).unwrap_or(false);
                if ui.radio_value(&mut on, true, a.label()).clicked() {
                    self.queue(a);
                }
            }
            ui.add_space(2.0);
            for a in [ToggleXray, ToggleInline] {
                let mut on = self.checked(a).unwrap_or(false);
                if ui.checkbox(&mut on, a.label()).changed() {
                    self.queue(a);
                }
            }
        });
        egui::CollapsingHeader::new("Move").default_open(true).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("Grid");
                egui::ComboBox::from_id_salt("sidebar-grid")
                    .selected_text(if self.tools.grid > 0.0 { format!("{} LDU", self.tools.grid) } else { "No grid".into() })
                    .show_ui(ui, |ui| {
                        for g in [0.0, 0.01, 0.1, 0.5, 1.0, 2.0, 4.0, 5.0, 10.0, 20.0] {
                            let label = if g > 0.0 { format!("{g} LDU") } else { "No grid".into() };
                            ui.selectable_value(&mut self.tools.grid, g, label);
                        }
                    });
            });
            let mut adj = self.tools.move_adjacent;
            if ui.checkbox(&mut adj, ToggleMoveAdjacent.label()).changed() {
                self.queue(ToggleMoveAdjacent);
            }
        });
        if let Some((a, _, _)) = self.geo.last {
            ui.label(RichText::new(format!("Last tool: {}  (options in the box at the bottom left)", a.label())).small().weak());
        }
    }

    fn view_tab(&mut self, ui: &mut egui::Ui) {
        use Action::*;
        egui::CollapsingHeader::new("View").default_open(true).show(ui, |ui| {
            let mut ortho = self.viewport.camera.ortho;
            ui.horizontal(|ui| {
                if ui.selectable_value(&mut ortho, false, "Perspective").clicked() && self.viewport.camera.ortho {
                    self.queue(ToggleOrtho);
                }
                if ui.selectable_value(&mut ortho, true, "Orthographic").clicked() && !self.viewport.camera.ortho {
                    self.queue(ToggleOrtho);
                }
            });
            egui::Grid::new("sidebar-views").num_columns(3).spacing([4.0, 4.0]).show(ui, |ui| {
                for (i, (a, n)) in [
                    (ViewFront, "Front"),
                    (ViewBack, "Back"),
                    (ViewIso, "Iso"),
                    (ViewLeft, "Left"),
                    (ViewRight, "Right"),
                    (FrameAll, "Frame all"),
                    (ViewTop, "Top"),
                    (ViewBottom, "Bottom"),
                    (FrameSelection, "Selection"),
                ]
                .into_iter()
                .enumerate()
                {
                    let k = self.keymap.text(a);
                    if ui.add_sized([70.0, 20.0], egui::Button::new(n)).on_hover_text(format!("{} ({k})", a.label())).clicked() {
                        self.queue(a);
                    }
                    if i % 3 == 2 {
                        ui.end_row();
                    }
                }
            });
        });
        egui::CollapsingHeader::new("Camera").default_open(false).show(ui, |ui| {
            let c = &mut self.viewport.camera;
            egui::Grid::new("sidebar-camera").num_columns(2).spacing([8.0, 3.0]).show(ui, |ui| {
                ui.label("Distance");
                ui.add(egui::DragValue::new(&mut c.distance).speed(1.0).range(0.5..=1e6));
                ui.end_row();
                for (k, n) in ["Target X", "Target Y", "Target Z"].iter().enumerate() {
                    ui.label(*n);
                    ui.add(egui::DragValue::new(&mut c.target[k]).speed(0.5).max_decimals(2));
                    ui.end_row();
                }
                ui.label("Field of view");
                let mut deg = c.fov_y.to_degrees();
                if ui.add(egui::DragValue::new(&mut deg).speed(0.5).range(10.0..=120.0).suffix("°")).changed() {
                    c.fov_y = deg.to_radians();
                }
                ui.end_row();
            });
        });
        egui::CollapsingHeader::new("Display").default_open(true).show(ui, |ui| {
            egui::Grid::new("sidebar-thickness").num_columns(2).spacing([8.0, 3.0]).show(ui, |ui| {
                let (s, o) = (&mut self.settings, &mut self.viewport.options);
                for (name, width, shown) in [
                    ("Edge thickness", &mut s.line_width, &mut o.line_width),
                    ("Conditional", &mut s.cond_width, &mut o.cond_width),
                ] {
                    let label = ui.label(name);
                    if ui.add(egui::Slider::new(width, 0.5..=6.0).suffix(" pt")).labelled_by(label.id).changed() {
                        *shown = *width;
                    }
                    ui.end_row();
                }
            });
            for a in [ToggleFaceWires, ToggleVertexDots, ToggleAxes, ToggleStats] {
                let mut on = self.checked(a).unwrap_or(false);
                if ui.checkbox(&mut on, a.label()).changed() {
                    self.queue(a);
                }
            }
        });
    }

    /// Axis gizmo in the top-right corner: click an axis to look along it.
    pub(super) fn gizmo(&mut self, ui: &egui::Ui, v: &ViewResult) {
        if !self.viewport.options.axes {
            return;
        }
        // Left of the floating sidebar, as in Blender.
        let centre = v.rect.right_top() + vec2(-48.0 - self.sidebar_inset(v.rect), 48.0);
        let base = v.eye + v.forward * 50.0;
        let Some(b) = project(&v.view_proj, v.rect, base.to_array()) else { return };
        let painter = ui.painter_at(v.rect);
        let area = Rect::from_center_size(centre, vec2(92.0, 92.0));
        let hover = ui.rect_contains_pointer(area);
        if hover {
            painter.circle_filled(centre, 44.0, ui.visuals().widgets.hovered.weak_bg_fill.gamma_multiply(0.6));
        }
        let red = Color32::from_rgb(230, 80, 80);
        let green = Color32::from_rgb(110, 200, 70);
        let blue = Color32::from_rgb(80, 140, 240);
        // LDraw: -Y is up. The labels name LDraw's own axes.
        let axes = [
            (DVec3::X, red, "X", StdView::Right),
            (DVec3::Y, green, "Y", StdView::Bottom),
            (DVec3::Z, blue, "Z", StdView::Back),
            (DVec3::NEG_X, red, "", StdView::Left),
            (DVec3::NEG_Y, green, "", StdView::Top),
            (DVec3::NEG_Z, blue, "", StdView::Front),
        ];
        // Draw the ones pointing away first.
        let mut items: Vec<(f64, Pos2, Color32, &str, StdView, bool)> = axes
            .iter()
            .filter_map(|&(d, col, name, view)| {
                let t = project(&v.view_proj, v.rect, (base + d * 5.0).to_array())?;
                // An axis pointing at or away from the viewer looks shorter.
                let side = (1.0 - d.dot(v.forward).powi(2)).max(0.0).sqrt() as f32;
                let len = (t - b).normalized() * 34.0 * side;
                len.is_finite().then_some((d.dot(v.forward), centre + len, col, name, view, !name.is_empty()))
            })
            .collect();
        items.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
        let pointer = ui.ctx().pointer_hover_pos();
        let mut clicked = None;
        for (_, p, col, name, view, positive) in items {
            let near = pointer.is_some_and(|q| q.distance(p) < 10.0);
            if positive {
                painter.line_segment([centre, p], Stroke::new(2.0, col));
                painter.circle_filled(p, 8.0, if near { col.gamma_multiply(1.3) } else { col });
                painter.text(p, egui::Align2::CENTER_CENTER, name, egui::FontId::proportional(10.5), Color32::from_gray(20));
            } else {
                painter.circle_filled(p, 7.0, col.gamma_multiply(if near { 0.7 } else { 0.35 }));
                painter.circle_stroke(p, 7.0, Stroke::new(1.0, col.gamma_multiply(0.8)));
            }
            let id = egui::Id::unique("ldps-gizmo").with((name, positive as u8, view as u8));
            let r = ui.interact(Rect::from_center_size(p, vec2(18.0, 18.0)), id, Sense::click());
            if r.clicked() {
                clicked = Some(view);
            }
            let from = match view {
                StdView::Right => "right",
                StdView::Left => "left",
                StdView::Top => "top",
                StdView::Bottom => "bottom",
                StdView::Front => "front",
                StdView::Back => "back",
                StdView::Iso => "corner",
            };
            r.on_hover_text(format!("Look from the {from}"));
        }
        if let Some(view) = clicked {
            self.viewport.set_view(view);
        }
    }

    /// Statistics in the top-left corner of the view.
    pub(super) fn stats(&mut self, ui: &egui::Ui, v: &ViewResult) {
        if !self.settings.show_stats {
            return;
        }
        let picks = match self.tools.mode {
            EditMode::Vertices => "Vertices".to_string(),
            EditMode::Edges => "Edges".to_string(),
            EditMode::Primitives if self.tools.types == ALL_TYPES => "Everything".to_string(),
            EditMode::Primitives => {
                let mut v = vec![];
                for (t, n) in [(T_LINES, "Edge lines"), (T_CONDS, "Conditional lines"), (T_FACES, "Faces"), (T_REFS, "Subfiles")] {
                    if self.tools.types & t != 0 {
                        v.push(n);
                    }
                }
                v.join(" + ")
            }
        };
        let geometry: usize = self.doc.lines.iter().filter(|l| l.kind.is_geometry()).count();
        let editing = match (self.tabs.current().root, self.mesh.active_instance) {
            (Some(_), Some(k)) if self.mesh.instances.len() > 1 => {
                format!("Editing {} (copy {} of {})\n", self.tab_title(self.tabs.active), k + 1, self.mesh.instances.len())
            }
            (Some(_), Some(_)) => format!("Editing {}\n", self.tab_title(self.tabs.active)),
            _ => String::new(),
        };
        let text = format!(
            "{editing}Selecting {picks}\nLines {}/{geometry}   Vertices {}/{}\nTriangles {}",
            self.sel.lines.len(),
            self.sel.verts.len(),
            self.vertices().len(),
            self.mesh.tris.len()
        );
        let painter = ui.painter_at(v.rect);
        let pos = v.rect.left_top() + vec2(10.0, 8.0);
        let font = egui::FontId::proportional(11.5);
        let col = ui.visuals().text_color().gamma_multiply(0.7);
        // A soft shadow keeps it readable on any background.
        let shadow = if ui.visuals().dark_mode { Color32::from_black_alpha(140) } else { Color32::from_white_alpha(160) };
        painter.text(pos + vec2(1.0, 1.0), egui::Align2::LEFT_TOP, &text, font.clone(), shadow);
        painter.text(pos, egui::Align2::LEFT_TOP, text, font, col);
    }
}

/// Space between the floating sidebar and the view's edges.
const SIDEBAR_GAP: f32 = 6.0;
