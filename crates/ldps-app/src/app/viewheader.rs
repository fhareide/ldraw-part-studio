//! The header of the 3D view, in the style of Blender's: what a click
//! selects, the View / Select / Geometry menus, grid, projection, the
//! Overlays popover and the shading buttons. Also the axis gizmo and the
//! statistics drawn over the view.

use super::App;
use super::tools::{ALL_TYPES, EditMode, T_CONDS, T_FACES, T_LINES};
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
        ui.menu_button(RichText::new("⋯").strong(), add).response.on_hover_text("More");
    });
}

/// A square icon button, drawn rather than taken from a font so it looks
/// the same everywhere.
fn icon_button(ui: &mut egui::Ui, selected: bool, tip: &str, paint: impl FnOnce(&Painter, Rect, Color32, Color32)) -> Response {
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

fn paint_type(p: &Painter, r: Rect, fg: Color32, faint: Color32, t: u8, verts: bool) {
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
    pub(super) fn view_header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let shift = ui.input(|i| i.modifiers.shift);
            let lines_mode = self.tools.mode == EditMode::Primitives;
            let key = |app: &App, a: Action| {
                let k = app.keymap.text(a);
                if k.is_empty() { String::new() } else { format!("  ({k})") }
            };

            let tip = format!("Select vertices{}", key(self, Action::ModeVertices));
            if icon_button(ui, self.tools.mode == EditMode::Vertices, &tip, |p, r, fg, faint| paint_type(p, r, fg, faint, 0, true))
                .clicked()
            {
                self.tools.mode = EditMode::Vertices;
            }
            for (t, a, name) in [
                (T_LINES, Action::SelectLines, "edge lines"),
                (T_CONDS, Action::SelectConds, "conditional lines"),
                (T_FACES, Action::SelectFaces, "faces and subfiles"),
            ] {
                let on = lines_mode && self.tools.types & t != 0 && self.tools.types != ALL_TYPES;
                let tip = format!("Select {name}{}\nShift-click to add or remove it from what is picked", key(self, a));
                if icon_button(ui, on, &tip, |p, r, fg, faint| paint_type(p, r, fg, faint, t, false)).clicked() {
                    if shift {
                        self.tools.toggle_type(t);
                    } else {
                        self.tools.select_only(t);
                    }
                }
            }
            ui.add_space(3.0);
            ui.separator();
            let tip = format!("Select everything: lines, faces and subfiles{}", key(self, Action::ModePrimitives));
            let all = lines_mode && self.tools.types == ALL_TYPES;
            if icon_button(ui, all, &tip, |p, r, fg, faint| paint_type(p, r, fg, faint, ALL_TYPES, true)).clicked() {
                self.queue(Action::ModePrimitives);
            }
            ui.add_space(8.0);

            ui.spacing_mut().item_spacing.x = 6.0;
            ui.menu_button("View", |ui| self.view_menu(ui));
            ui.menu_button("Select", |ui| self.select_menu(ui));
            ui.menu_button("Geometry", |ui| self.geometry_menu(ui));

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                self.shading_buttons(ui);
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
            });
        });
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
            ("Faces", &[ToggleFaceWires, ToggleBfc]),
            ("Vertices", &[ToggleVertexDots]),
            ("Guides", &[ToggleAxes]),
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

    /// The View menu, shared by the menu bar and the 3D view header.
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
        for a in [SelectAll, SelectNone, SelectInverse] {
            self.menu_item(ui, a);
        }
        ui.separator();
        for a in [SelectConnected, SelectSameColour, SelectSameType] {
            self.menu_item(ui, a);
        }
        ui.separator();
        ui.label(RichText::new("A CLICK PICKS").small().weak());
        for a in [ModeVertices, SelectLines, SelectConds, SelectFaces, ModePrimitives] {
            self.menu_item(ui, a);
        }
    }

    pub(super) fn geometry_menu(&mut self, ui: &mut egui::Ui) {
        use Action::*;
        for a in [Move, Create, CreateCond] {
            self.menu_item(ui, a);
        }
        ui.separator();
        for a in [Merge, MergeAverage, SnapToGrid] {
            self.menu_item(ui, a);
        }
        ui.separator();
        for a in [Flip, MirrorX, MirrorY, MirrorZ] {
            self.menu_item(ui, a);
        }
        ui.separator();
        for a in [Duplicate, Delete] {
            self.menu_item(ui, a);
        }
        self.menu_item(ui, ToggleMoveAdjacent);
    }

    /// Axis gizmo in the top-right corner: click an axis to look along it.
    pub(super) fn gizmo(&mut self, ui: &egui::Ui, v: &ViewResult) {
        if !self.viewport.options.axes {
            return;
        }
        let centre = v.rect.right_top() + vec2(-48.0, 48.0);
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
            EditMode::Primitives if self.tools.types == ALL_TYPES => "Everything".to_string(),
            EditMode::Primitives => {
                let mut v = vec![];
                for (t, n) in [(T_LINES, "Edge lines"), (T_CONDS, "Conditional lines"), (T_FACES, "Faces")] {
                    if self.tools.types & t != 0 {
                        v.push(n);
                    }
                }
                v.join(" + ")
            }
        };
        let geometry: usize = self.doc.lines.iter().filter(|l| l.kind.is_geometry()).count();
        let text = format!(
            "Selecting {picks}\nLines {}/{geometry}   Vertices {}/{}\nTriangles {}",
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
