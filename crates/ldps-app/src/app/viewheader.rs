//! The header of the 3D view, in the style of Blender's: what a click
//! selects, grid, projection, X-ray, the
//! Overlays popover and the shading buttons. Also the axis balls and the
//! statistics drawn over the view.

use super::App;
use super::settings_ui::{Look, inter, strong};
use super::tools::{ALL_TYPES, EditMode, T_CONDS, T_FACES, T_LINES, T_REFS};
use crate::actions::Action;
use crate::settings::PartAround;
use crate::viewport::{ViewResult, project};
use eframe::egui;
use egui::{Color32, Painter, Pos2, Rect, Response, RichText, Sense, Stroke, vec2};
use glam::DVec3;

/// A "⋯" button at the right of a panel's first row, with the panel's
/// commands, so panels show fields rather than rows of buttons.
pub(super) fn more_menu(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.menu_button(RichText::new("…").strong(), add).response.on_hover_text("More");
    });
}

/// Go to the next row of a wrapping bar when something this wide no longer
/// fits. egui does it for plain widgets, but not for one inside a scope
/// (`add_enabled_ui`, a combo box): that runs off the edge instead.
pub(super) fn wrap_for(ui: &mut egui::Ui, width: f32) {
    if ui.layout().main_wrap() && ui.available_size_before_wrap().x < width && width <= ui.max_rect().width() {
        ui.end_row();
    }
}

/// A line between two groups of a bar; where the next group starts a new row
/// there is none.
pub(super) fn divider(ui: &mut egui::Ui) {
    if ui.layout().main_wrap() && ui.available_size_before_wrap().x < ICON.x + 16.0 {
        ui.end_row();
    } else {
        ui.add_space(3.0);
        ui.separator();
    }
}

/// An [`icon_button`] that can be off.
pub(super) fn icon_button_if(ui: &mut egui::Ui, enabled: bool, selected: bool, tip: &str, paint: impl FnOnce(&Painter, Rect, Color32, Color32)) -> Response {
    wrap_for(ui, ICON.x);
    ui.add_enabled_ui(enabled, |ui| icon_button(ui, selected, tip, paint)).inner
}

/// How big an icon button is.
const ICON: egui::Vec2 = vec2(26.0, 22.0);

/// A square icon button, drawn rather than taken from a font so it looks
/// the same everywhere.
pub(super) fn icon_button(ui: &mut egui::Ui, selected: bool, tip: &str, paint: impl FnOnce(&Painter, Rect, Color32, Color32)) -> Response {
    let (rect, resp) = ui.allocate_exact_size(ICON, Sense::click());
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

/// One button of the 3D view's bars: `r` is where it goes, the icon is
/// painted in an 18-point square in its middle.
fn cell(ui: &mut egui::Ui, r: Rect, what: &str, on: bool, enabled: bool, tip: &str, paint: impl FnOnce(&Painter, Rect, Color32, Color32)) -> Response {
    let id = ui.scope_id().with(("view-bar", what));
    let resp = ui.interact(r, id, if enabled { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, on, what));
    let k = Look::of(ui.visuals());
    let fg = match (enabled, on) {
        (false, _) => k.faint.gamma_multiply(0.45),
        (true, true) => ui.visuals().strong_text_color(),
        (true, false) => k.text,
    };
    if on {
        ui.painter().rect_filled(r, 4.0, ui.visuals().selection.bg_fill);
    } else if enabled && (resp.hovered() || resp.has_focus()) {
        ui.painter().rect_filled(r, 4.0, k.border);
    }
    paint(ui.painter(), Rect::from_center_size(r.center(), vec2(18.0, 18.0)), fg, fg.gamma_multiply(0.45));
    resp.on_hover_text(tip)
}

/// The small arrow of a button that opens a menu.
fn chevron(p: &Painter, c: Pos2, col: Color32) {
    p.line(vec![c + vec2(-2.7, -1.3), c + vec2(0.0, 1.4), c + vec2(2.7, -1.3)], Stroke::new(1.3, col));
}

/// A button that opens a menu: an icon, a word where there is room, an arrow.
pub(super) fn drop_button(ui: &mut egui::Ui, r: Rect, what: &str, text: &str, tip: &str, icon: Option<IconPaint>) -> Response {
    let resp = ui.interact(r, ui.scope_id().with(("view-bar", what)), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, what));
    let k = Look::of(ui.visuals());
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp));
    let fill = if open || resp.hovered() || resp.has_focus() { k.border } else { k.raised };
    let p = ui.painter();
    p.rect(r, 6.0, fill, Stroke::new(1.0, k.border), egui::StrokeKind::Inside);
    let mut x = r.left() + 7.0;
    if let Some(paint) = icon {
        paint(p, Rect::from_center_size(egui::pos2(x + 9.0, r.center().y), vec2(18.0, 18.0)), k.text, k.text.gamma_multiply(0.45));
        x += 23.0;
    }
    if !text.is_empty() {
        p.text(egui::pos2(x, r.center().y), egui::Align2::LEFT_CENTER, text, inter(12.0), k.text);
    }
    chevron(p, egui::pos2(r.right() - 11.0, r.center().y), k.weak);
    if open { resp } else { resp.on_hover_text(tip) }
}

type IconPaint<'a> = &'a dyn Fn(&Painter, Rect, Color32, Color32);

/// The well a row of joined buttons sits in.
fn well(ui: &egui::Ui, r: Rect) {
    let k = Look::of(ui.visuals());
    ui.painter().rect(r, 6.0, k.sunken, Stroke::new(1.0, k.border), egui::StrokeKind::Inside);
}

/// A menu under a bar button.
pub(super) fn bar_menu(r: &Response, width: f32, stays: bool, add: impl FnOnce(&mut egui::Ui)) {
    let close = if stays { egui::PopupCloseBehavior::CloseOnClickOutside } else { egui::PopupCloseBehavior::CloseOnClick };
    egui::Popup::menu(r).close_behavior(close).gap(6.0).show(|ui| {
        Look::of(ui.visuals()).apply(ui);
        ui.set_width(width);
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        add(ui);
    });
}

pub(super) fn menu_title(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).font(inter(12.0)).weak());
}

/// A choice in a menu: its name, and at the right what it means.
pub(super) fn menu_choice(ui: &mut egui::Ui, on: bool, name: &str, about: &str) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, name));
    let k = Look::of(ui.visuals());
    if on {
        ui.painter().rect_filled(r, 5.0, ui.visuals().selection.bg_fill);
    } else if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(r, 5.0, k.border);
    }
    let fg = if on { ui.visuals().strong_text_color() } else { k.text };
    let y = r.center().y;
    ui.painter().text(egui::pos2(r.left() + 8.0, y), egui::Align2::LEFT_CENTER, name, inter(12.5), fg);
    ui.painter().text(egui::pos2(r.right() - 8.0, y), egui::Align2::RIGHT_CENTER, about, inter(11.5), if on { fg } else { k.weak });
    resp
}

/// Small buttons side by side in a menu, `per_row` to a row. Returns the one clicked.
fn chips(ui: &mut egui::Ui, per_row: usize, list: &[(String, bool, &str)]) -> Option<usize> {
    let w = (ui.available_width() - 4.0 * (per_row as f32 - 1.0)) / per_row as f32;
    let mut clicked = None;
    for (row, part) in list.chunks(per_row).enumerate() {
        ui.horizontal(|ui| {
            for (i, (name, on, tip)) in part.iter().enumerate() {
                let (r, resp) = ui.allocate_exact_size(vec2(w, 24.0), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, *on, name));
                let k = Look::of(ui.visuals());
                let fill = match (*on, resp.hovered() || resp.has_focus()) {
                    (true, _) => ui.visuals().selection.bg_fill,
                    (false, true) => k.border,
                    (false, false) => k.raised,
                };
                ui.painter().rect(r, 4.0, fill, Stroke::new(1.0, k.line), egui::StrokeKind::Inside);
                let fg = if *on { ui.visuals().strong_text_color() } else { k.text };
                ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, name, inter(12.0), fg);
                if resp.clicked() {
                    clicked = Some(row * per_row + i);
                }
                if !tip.is_empty() {
                    resp.on_hover_text(*tip);
                }
            }
        });
    }
    clicked
}

/// Points of an icon drawn on an 18 x 18 grid.
fn on_grid(r: Rect) -> impl Fn(f32, f32) -> Pos2 {
    move |x, y| r.min + vec2(x, y) * (r.width() / 18.0)
}

/// The tool icons of the gizmos: four arrows, a turning arrow, a box pulled out.
fn paint_gizmo(p: &Painter, r: Rect, fg: Color32, faint: Color32, kind: super::xform::Xform) {
    use super::xform::Xform;
    let at = on_grid(r);
    let s = Stroke::new(1.5, fg);
    match kind {
        Xform::Move => {
            p.line_segment([at(9.0, 2.5), at(9.0, 15.5)], s);
            p.line_segment([at(2.5, 9.0), at(15.5, 9.0)], s);
            for tip in [[(7.0, 4.5), (9.0, 2.5), (11.0, 4.5)], [(7.0, 13.5), (9.0, 15.5), (11.0, 13.5)], [(4.5, 7.0), (2.5, 9.0), (4.5, 11.0)], [(13.5, 7.0), (15.5, 9.0), (13.5, 11.0)]] {
                p.line(tip.iter().map(|&(x, y)| at(x, y)).collect(), s);
            }
        }
        Xform::Rotate => {
            // Most of a circle, clockwise, with an arrow at its end.
            let arc = (0..=24).map(|i| {
                let a = (20.0 + 300.0 * i as f32 / 24.0).to_radians();
                at(9.0 + 6.0 * a.cos(), 9.0 + 6.0 * a.sin())
            });
            p.line(arc.collect(), s);
            p.line(vec![at(14.9, 2.4), at(14.4, 5.8), at(10.9, 5.6)], s);
            p.circle_filled(at(9.0, 9.0), 1.7, fg);
        }
        Xform::Scale => {
            p.rect_stroke(Rect::from_min_max(at(2.5, 2.5), at(15.5, 15.5)), 1.0, Stroke::new(1.0, faint), egui::StrokeKind::Middle);
            p.rect_filled(Rect::from_min_max(at(2.5, 9.5), at(8.5, 15.5)), 0.5, fg);
            p.line_segment([at(9.0, 9.0), at(13.5, 4.5)], s);
            p.line(vec![at(10.0, 4.3), at(13.7, 4.3), at(13.7, 8.0)], s);
        }
    }
}

/// The Select tool: a pointer.
fn paint_arrow(p: &Painter, r: Rect, fg: Color32, _: Color32) {
    let at = on_grid(r);
    // In convex pieces: the head, and the tail below it.
    p.add(egui::Shape::convex_polygon(vec![at(4.5, 2.0), at(14.0, 10.6), at(4.5, 14.6)], fg, Stroke::NONE));
    p.line_segment([at(8.0, 10.0), at(10.7, 15.8)], Stroke::new(2.4, fg));
}

/// The Draw icon: a pen over a line.
fn paint_pen(p: &Painter, r: Rect, fg: Color32, faint: Color32) {
    let at = on_grid(r);
    p.line_segment([at(3.0, 16.0), at(15.0, 16.0)], Stroke::new(1.0, faint));
    p.add(egui::Shape::convex_polygon(vec![at(3.5, 13.8), at(4.6, 10.2), at(12.0, 2.8), at(14.8, 5.6), at(7.3, 13.0)], fg, Stroke::NONE));
}

/// The Add icons: a helper vertex, a line, a conditional line, a triangle
/// and a quad.
fn paint_add(p: &Painter, r: Rect, fg: Color32, faint: Color32, kind: super::add::AddKind) {
    use super::add::AddKind;
    let at = on_grid(r);
    let s = Stroke::new(1.6, fg);
    let (a, b) = (at(3.5, 14.5), at(14.5, 3.5));
    match kind {
        AddKind::Vertex => {
            p.line_segment([at(9.0, 2.5), at(9.0, 15.5)], Stroke::new(1.0, faint));
            p.line_segment([at(2.5, 9.0), at(15.5, 9.0)], Stroke::new(1.0, faint));
            p.circle_filled(at(9.0, 9.0), 2.2, fg);
        }
        AddKind::Line | AddKind::Cond => {
            if kind == AddKind::Line {
                p.line_segment([a, b], s);
            } else {
                p.extend(egui::Shape::dashed_line(&[a, b], s, 2.8, 2.2));
            }
            p.circle_filled(a, 2.0, fg);
            p.circle_filled(b, 2.0, fg);
        }
        AddKind::Triangle => {
            p.add(egui::Shape::closed_line(vec![at(9.0, 3.0), at(15.5, 15.0), at(2.5, 15.0)], s));
        }
        AddKind::Quad => {
            p.add(egui::Shape::closed_line(vec![at(3.0, 3.5), at(15.0, 3.5), at(15.0, 14.5), at(3.0, 14.5)], s));
        }
    }
}

/// The Edges icon: a thin triangle with one side bold, dots at its ends.
fn paint_edge(p: &Painter, r: Rect, fg: Color32, faint: Color32) {
    let [a, b, c] = tri(r.shrink(3.0));
    let thin = Stroke::new(1.0, faint);
    p.line_segment([a, b], thin);
    p.line_segment([c, a], thin);
    p.line_segment([b, c], Stroke::new(1.8, fg));
    for q in [b, c] {
        p.circle_filled(q, 2.2, fg);
    }
}

/// What a click selects: `t` as a mask of line types, or the vertices.
fn paint_type(p: &Painter, r: Rect, fg: Color32, faint: Color32, t: u8, verts: bool) {
    let at = on_grid(r);
    let [a, b, c] = tri(r.shrink(3.0));
    match t {
        // A brick with two studs.
        T_REFS => {
            for (x0, y0, x1, y1) in [(2.5, 8.0, 15.5, 15.0), (5.0, 5.0, 8.0, 7.5), (10.0, 5.0, 13.0, 7.5)] {
                p.rect_filled(Rect::from_min_max(at(x0, y0), at(x1, y1)), 0.5, fg);
            }
        }
        T_LINES => {
            p.line_segment([at(3.0, 14.5), at(15.0, 3.5)], Stroke::new(1.8, fg));
        }
        T_CONDS => {
            p.extend(egui::Shape::dashed_line(&[at(3.0, 14.5), at(15.0, 3.5)], Stroke::new(1.8, fg), 3.4, 2.8));
        }
        T_FACES => {
            p.add(egui::Shape::convex_polygon(vec![a, b, c], fg, Stroke::NONE));
        }
        _ => {
            let thin = Stroke::new(1.0, faint);
            if t == ALL_TYPES {
                p.add(egui::Shape::convex_polygon(vec![a, b, c], fg.gamma_multiply(0.75), Stroke::new(1.5, fg)));
            } else {
                p.add(egui::Shape::closed_line(vec![a, b, c], thin));
            }
            if verts {
                for q in [a, b, c] {
                    p.circle_filled(q, 2.2, fg);
                }
            }
        }
    }
}

/// The controls of the bar over the 3D view.
#[derive(Clone, Copy, PartialEq)]
enum Item {
    Select,
    InPlace,
    Orient,
    Pivot,
    Plane,
    Snap,
    Overlays,
    Xray,
    Shading,
}

/// How much of the bar is shown: with less room the words go first, then the
/// select modes and the shading buttons become menus.
#[derive(Clone, Copy)]
struct Fit {
    words: bool,
    select_menu: bool,
    shading_menu: bool,
    gap: f32,
}

const FITS: [Fit; 4] = [
    Fit { words: true, select_menu: false, shading_menu: false, gap: 6.0 },
    Fit { words: false, select_menu: false, shading_menu: false, gap: 6.0 },
    Fit { words: false, select_menu: true, shading_menu: false, gap: 3.0 },
    Fit { words: false, select_menu: true, shading_menu: true, gap: 3.0 },
];
/// How high the bar's controls are, and one button in a row of joined ones.
const BAR: f32 = 28.0;
const CELL: egui::Vec2 = vec2(28.0, 24.0);
/// The least room between the bar's three groups.
const BETWEEN: f32 = 8.0;

impl Item {
    /// Fixed, whatever is chosen, so nothing in the bar moves when it changes.
    fn width(self, f: Fit) -> f32 {
        match self {
            Item::Select if f.select_menu => 48.0,
            Item::Select => 7.0 * CELL.x + 2.0 * 7.0 + 4.0,
            Item::InPlace | Item::Xray => 28.0,
            Item::Orient => if f.words { 98.0 } else { 48.0 },
            Item::Pivot | Item::Overlays => 48.0,
            // In place of the orientation and the pivot, and as wide.
            Item::Plane => Item::Orient.width(f) + f.gap + Item::Pivot.width(f),
            Item::Snap => 28.0 + if f.words { 78.0 } else { 23.0 },
            Item::Shading if f.shading_menu => 48.0,
            Item::Shading => 3.0 * CELL.x + 4.0,
        }
    }
}

/// The tools in the column at the left of the 3D view.
#[derive(Clone, Copy, PartialEq)]
enum Tool {
    Select,
    Gizmo(super::xform::Xform),
    Draw,
    Add(super::add::AddKind),
}

impl App {
    /// A command's shortcut, for a tooltip.
    fn key_tip(&self, a: Action) -> String {
        let k = self.keymap.text(a);
        if k.is_empty() { String::new() } else { format!("  ({k})") }
    }

    /// The bar over the 3D view, as Blender's: what a click selects at the
    /// left, how things move in the middle, how the part is drawn at the
    /// right. One row, with less shown when it is narrow.
    pub(super) fn view_header(&mut self, ui: &mut egui::Ui) {
        use Item::*;
        let middle: &[Item] = if self.tools.draw.on { &[Plane, Snap] } else { &[Orient, Pivot, Snap] };
        let groups: [&[Item]; 3] = [&[Select, InPlace], middle, &[Overlays, Xray, Shading]];
        let width = |g: &[Item], f: Fit| g.iter().map(|i| i.width(f)).sum::<f32>() + f.gap * (g.len() as f32 - 1.0);
        let avail = ui.available_width();
        let fit = FITS.into_iter().find(|&f| groups.iter().map(|g| width(g, f)).sum::<f32>() + 2.0 * BETWEEN <= avail);
        if let Some(f) = fit {
            let (r, _) = ui.allocate_exact_size(vec2(avail, BAR), Sense::hover());
            let [l, m, e] = groups.map(|g| width(g, f));
            let starts = [0.0, l + (avail - l - m - e) / 2.0, avail - e];
            for (g, start) in groups.iter().zip(starts) {
                let mut x = (r.left() + start).round();
                for &i in *g {
                    self.bar_item(ui, i, Rect::from_min_size(egui::pos2(x, r.top()), vec2(i.width(f), BAR)), f);
                    x += i.width(f) + f.gap;
                }
            }
            return;
        }
        // Not even that: in rows.
        let f = FITS[FITS.len() - 1];
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(f.gap, 3.0);
            for &i in groups.iter().copied().flatten() {
                let (r, _) = ui.allocate_exact_size(vec2(i.width(f), BAR), Sense::hover());
                self.bar_item(ui, i, r, f);
            }
        });
    }

    fn bar_item(&mut self, ui: &mut egui::Ui, item: Item, r: Rect, f: Fit) {
        match item {
            Item::Select => self.bar_select(ui, r, f),
            Item::InPlace => {
                let tip = format!(
                    "Edit subfiles in place{}\nA click on a subfile of your own (not a library file or primitive) edits it inside the part; a click on the part goes back",
                    self.key_tip(Action::ToggleInline)
                );
                let paint = |p: &Painter, r: Rect, fg: Color32, faint: Color32| {
                    // A part with a subpart inside it, the subpart picked out.
                    let at = on_grid(r);
                    p.rect_stroke(Rect::from_min_max(at(2.0, 3.0), at(16.0, 15.0)), 2.0, Stroke::new(1.0, faint), egui::StrokeKind::Middle);
                    let inner = Rect::from_min_max(at(8.0, 5.5), at(14.0, 12.5));
                    p.rect(inner, 1.2, fg.gamma_multiply(0.35), Stroke::new(1.5, fg), egui::StrokeKind::Middle);
                };
                if cell(ui, r, "Edit subfiles in place", self.settings.inline_edit, true, &tip, paint).clicked() {
                    self.queue(Action::ToggleInline);
                }
            }
            Item::Orient => self.bar_orient(ui, r, f),
            Item::Pivot => self.bar_pivot(ui, r),
            Item::Plane => self.bar_plane(ui, r, f),
            Item::Snap => self.bar_snap(ui, r, f),
            Item::Overlays => {
                let paint = |p: &Painter, r: Rect, fg: Color32, faint: Color32| {
                    let at = on_grid(r);
                    p.circle_stroke(at(11.2, 9.0), 4.9, Stroke::new(1.3, fg));
                    p.circle(at(6.8, 9.0), 4.9, faint, Stroke::new(1.3, fg));
                };
                let b = drop_button(ui, r, "Overlays", "", "Overlays: what is drawn over the part", Some(&paint));
                bar_menu(&b, 250.0, true, |ui| self.overlays(ui));
            }
            Item::Xray => {
                let tip = format!("X-ray: clicks and boxes also pick what is behind faces{}", self.key_tip(Action::ToggleXray));
                let paint = |p: &Painter, r: Rect, fg: Color32, faint: Color32| {
                    // Two overlapping squares, the back one showing through.
                    let at = on_grid(r);
                    p.rect_stroke(Rect::from_min_max(at(6.5, 2.5), at(15.5, 11.5)), 1.5, Stroke::new(1.2, fg), egui::StrokeKind::Middle);
                    p.rect(Rect::from_min_max(at(2.5, 6.5), at(11.5, 15.5)), 1.5, faint, Stroke::new(1.2, fg), egui::StrokeKind::Middle);
                };
                if cell(ui, r, "X-ray", self.settings.xray, true, &tip, paint).clicked() {
                    self.queue(Action::ToggleXray);
                }
            }
            Item::Shading => self.bar_shading(ui, r, f),
        }
    }

    /// What a click selects: everything, then vertices, edges and faces as
    /// in any 3D program, then the LDraw lines 1, 2 and 5.
    fn bar_select(&mut self, ui: &mut egui::Ui, r: Rect, f: Fit) {
        let shift = ui.input(|i| i.modifiers.shift);
        // (name, line types or none, its command, how it is explained)
        let modes: [(&str, Option<u8>, Action, &str); 7] = [
            ("Everything", Some(ALL_TYPES), Action::ModePrimitives, "Select everything: lines, faces and subfiles"),
            ("Vertices", None, Action::ModeVertices, "Select vertices"),
            ("Edges", None, Action::ModeEdges, "Select edges"),
            ("Faces", Some(T_FACES), Action::SelectFaces, "Select faces (triangles and quads)"),
            ("Subfiles", Some(T_REFS), Action::SelectSubfiles, "Select subfiles (LDraw type 1)"),
            ("Edge lines", Some(T_LINES), Action::SelectLines, "Select edge lines (LDraw type 2)"),
            ("Conditional lines", Some(T_CONDS), Action::SelectConds, "Select conditional lines (LDraw type 5)"),
        ];
        let lines = self.tools.mode == EditMode::Primitives;
        let types = self.tools.types;
        let on = |i: usize| match modes[i] {
            (_, Some(ALL_TYPES), ..) => lines && types == ALL_TYPES,
            (_, Some(t), ..) => lines && types & t != 0 && types != ALL_TYPES,
            (_, None, Action::ModeVertices, _) => self.tools.mode == EditMode::Vertices,
            _ => self.tools.mode == EditMode::Edges,
        };
        let on: [bool; 7] = std::array::from_fn(on);
        let icon = |i: usize| {
            move |p: &Painter, r: Rect, fg: Color32, faint: Color32| match i {
                0 => paint_type(p, r, fg, faint, ALL_TYPES, true),
                1 => paint_type(p, r, fg, faint, 0, true),
                2 => paint_edge(p, r, fg, faint),
                _ => paint_type(p, r, fg, faint, modes[i].1.unwrap_or(0), false),
            }
        };
        let mut picked = None;
        if f.select_menu {
            let now = on.iter().position(|x| *x).unwrap_or(0);
            let b = drop_button(ui, r, "What a click selects", "", "What a click selects", Some(&icon(now)));
            bar_menu(&b, 210.0, false, |ui| {
                for (i, (name, ..)) in modes.iter().enumerate() {
                    if menu_choice(ui, on[i], name, &self.keymap.text(modes[i].2)).clicked() {
                        picked = Some(i);
                    }
                }
            });
        } else {
            well(ui, r);
            let mut x = r.left() + 2.0;
            for (i, &(name, t, a, about)) in modes.iter().enumerate() {
                if i == 1 || i == 4 {
                    let line = Look::of(ui.visuals()).border;
                    ui.painter().vline(x + 3.5, r.center().y - 7.0..=r.center().y + 7.0, Stroke::new(1.0, line));
                    x += 7.0;
                }
                let more = match (i, t) {
                    (2, _) => "\nAny side of a face or line: a click selects its two vertices, so they move together",
                    (_, Some(t)) if t != ALL_TYPES => "\nShift-click to add or remove it from what is picked",
                    _ => "",
                };
                let tip = format!("{about}{}{more}", self.key_tip(a));
                if cell(ui, Rect::from_min_size(egui::pos2(x, r.top() + 2.0), CELL), name, on[i], true, &tip, icon(i)).clicked() {
                    picked = Some(i);
                }
                x += CELL.x;
            }
        }
        match picked.map(|i| modes[i]) {
            Some((_, Some(ALL_TYPES), a, _)) => self.queue(a),
            Some((_, Some(t), ..)) if shift => self.tools.toggle_type(t),
            Some((_, Some(t), ..)) => self.tools.select_only(t),
            Some((_, None, Action::ModeVertices, _)) => self.tools.mode = EditMode::Vertices,
            Some(_) => self.tools.mode = EditMode::Edges,
            None => {}
        }
    }

    fn bar_orient(&mut self, ui: &mut egui::Ui, r: Rect, f: Fit) {
        use super::xform::Orient;
        let now = self.tools.orient;
        let tip = format!("Orientation of the gizmo and the second X/Y/Z press: {}{}", now.label(), self.key_tip(Action::NextOrientation));
        let paint = |p: &Painter, r: Rect, fg: Color32, _: Color32| {
            let at = on_grid(r);
            for end in [at(8.0, 3.0), at(15.0, 12.5), at(3.0, 14.5)] {
                p.line_segment([at(8.0, 10.5), end], Stroke::new(1.4, fg));
            }
        };
        let b = drop_button(ui, r, "Orientation", if f.words { now.label() } else { "" }, &tip, Some(&paint));
        bar_menu(&b, 230.0, false, |ui| {
            menu_title(ui, "Orientation");
            for o in Orient::ALL {
                let about = match o {
                    Orient::Global => "the file's axes",
                    Orient::Local => "a subfile's axes",
                    Orient::Normal => "the faces' normal",
                };
                if menu_choice(ui, now == o, o.label(), about).clicked() {
                    self.tools.orient = o;
                }
            }
        });
    }

    fn bar_pivot(&mut self, ui: &mut egui::Ui, r: Rect) {
        let cursor = self.settings.pivot_cursor;
        let tip = format!(
            "Pivot: {}\nWhat R, S, the gizmo and the Selection panel turn, scale and mirror about",
            if cursor { "the 3D cursor" } else { "the middle of the selection" }
        );
        let paint = |p: &Painter, r: Rect, fg: Color32, _: Color32| {
            let at = on_grid(r);
            let s = Stroke::new(1.4, fg);
            if cursor {
                p.circle_stroke(at(9.0, 9.0), 4.2, s);
                for (a, b) in [((9.0, 2.0), (9.0, 6.0)), ((9.0, 12.0), (9.0, 16.0)), ((2.0, 9.0), (6.0, 9.0)), ((12.0, 9.0), (16.0, 9.0))] {
                    p.line_segment([at(a.0, a.1), at(b.0, b.1)], s);
                }
            } else {
                // The corners of a box, and its middle.
                for (x, y) in [(3.5, 3.5), (14.5, 3.5), (14.5, 14.5), (3.5, 14.5)] {
                    let (dx, dy) = (if x < 9.0 { 2.8 } else { -2.8 }, if y < 9.0 { 2.8 } else { -2.8 });
                    p.line(vec![at(x + dx, y), at(x, y), at(x, y + dy)], s);
                }
                p.circle_filled(at(9.0, 9.0), 2.2, fg);
            }
        };
        let b = drop_button(ui, r, "Pivot", "", &tip, Some(&paint));
        bar_menu(&b, 230.0, false, |ui| {
            menu_title(ui, "Turn, scale and mirror about");
            for (name, about, c) in [("Middle", "of the selection", false), ("3D cursor", "Shift+right-click", true)] {
                if menu_choice(ui, cursor == c, name, about).clicked() {
                    self.settings.pivot_cursor = c;
                }
            }
        });
    }

    /// While drawing: the plane new points go on.
    fn bar_plane(&mut self, ui: &mut egui::Ui, r: Rect, f: Fit) {
        use super::draw::PlaneChoice;
        let (long, short) = match self.tools.draw.plane_choice {
            PlaneChoice::Auto => ("Plane: auto", "Auto"),
            PlaneChoice::World(0) => ("Plane: YZ (side)", "YZ"),
            PlaneChoice::World(1) => ("Plane: XZ (floor)", "XZ"),
            PlaneChoice::World(_) => ("Plane: XY (front)", "XY"),
            PlaneChoice::Fixed => ("Plane: set", "Set"),
        };
        let b = drop_button(ui, r, "Drawing plane", if f.words { long } else { short }, "The plane new points go on", None);
        bar_menu(&b, 250.0, false, |ui| {
            menu_title(ui, "Draw on");
            for (c, name, about) in [
                (PlaneChoice::Auto, "Auto", "the face there, or the view"),
                (PlaneChoice::World(1), "XZ", "floor"),
                (PlaneChoice::World(2), "XY", "front"),
                (PlaneChoice::World(0), "YZ", "side"),
            ] {
                if menu_choice(ui, self.tools.draw.plane_choice == c, name, about).clicked() {
                    self.tools.draw.plane_choice = c;
                }
            }
            if menu_choice(ui, false, "From the selection", "3 vertices or a face").clicked() {
                self.queue(Action::DrawPlaneFromSelection);
            }
            if menu_choice(ui, false, "Pick a face...", "the next click").clicked() {
                self.tools.draw.pick_plane = true;
            }
        });
    }

    /// Blender's magnet, joined to its menu: the grid step, what to snap to
    /// and with which point.
    fn bar_snap(&mut self, ui: &mut egui::Ui, r: Rect, f: Fit) {
        use crate::settings::SnapWith;
        let k = Look::of(ui.visuals());
        ui.painter().rect_filled(r, 6.0, k.raised);
        let magnet = Rect::from_min_size(r.min, vec2(28.0, r.height()));
        let tip = format!("Snapping{}\nCtrl flips it while held", self.key_tip(Action::ToggleSnap));
        let paint = |p: &Painter, r: Rect, fg: Color32, _: Color32| {
            // A horseshoe magnet: an arc with two legs.
            let at = on_grid(r);
            let mut pts = vec![at(4.7, 3.5)];
            pts.extend((0..=12).map(|i| {
                let a = std::f32::consts::PI * (i as f32 / 12.0);
                at(9.0 - 4.3 * a.cos(), 9.5 + 4.3 * a.sin())
            }));
            pts.push(at(13.3, 3.5));
            p.line(pts, Stroke::new(2.3, fg));
        };
        if cell(ui, magnet, "Snapping", self.settings.snap, true, &tip, paint).clicked() {
            self.queue(Action::ToggleSnap);
        }
        let grid = self.tools.grid;
        let step = if grid > 0.0 { format!("{grid} LDU") } else { "No grid".into() };
        let rest = Rect::from_min_max(egui::pos2(magnet.right(), r.top()), r.max);
        let b = ui.interact(rest, ui.scope_id().with(("view-bar", "Snapping options")), Sense::click());
        b.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Snapping options"));
        let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&b));
        let p = ui.painter();
        if open || b.hovered() || b.has_focus() {
            p.rect_filled(rest, egui::CornerRadius { nw: 0, sw: 0, ne: 6, se: 6 }, k.border);
        }
        p.vline(magnet.right(), r.y_range(), Stroke::new(1.0, k.border));
        p.rect_stroke(r, 6.0, Stroke::new(1.0, k.border), egui::StrokeKind::Inside);
        if f.words {
            p.text(egui::pos2(rest.left() + 8.0, r.center().y), egui::Align2::LEFT_CENTER, &step, inter(12.0), k.text);
        }
        chevron(p, egui::pos2(rest.right() - 11.0, r.center().y), k.weak);
        let b = if open { b } else { b.on_hover_text(format!("Grid step ({step}), and what moves, Draw and the 3D cursor snap to")) };
        let mut changed = false;
        bar_menu(&b, 260.0, true, |ui| {
            menu_title(ui, "Grid step (LDU)");
            let steps = [0.01, 0.1, 0.5, 1.0, 2.0, 4.0, 5.0, 10.0, 20.0, 0.0];
            let list = steps.map(|g| (if g > 0.0 { g.to_string() } else { "None".into() }, grid == g, ""));
            if let Some(i) = chips(ui, 5, &list) {
                self.tools.grid = steps[i];
            }
            ui.add_space(4.0);
            menu_title(ui, "Snap to");
            let s = &mut self.settings.snap_to;
            let list = [
                ("Grid".to_string(), s.increment, "Grid steps (increment)"),
                ("Vertex".to_string(), s.vertex, ""),
                ("Edge".to_string(), s.edge, "Edge and edge middle"),
                ("Face".to_string(), s.face, ""),
            ];
            if let Some(i) = chips(ui, 4, &list) {
                *[&mut s.increment, &mut s.vertex, &mut s.edge, &mut s.face][i] ^= true;
                changed = true;
            }
            ui.add_space(4.0);
            menu_title(ui, "Snap with");
            let with = [SnapWith::Closest, SnapWith::Center, SnapWith::Median, SnapWith::Active];
            let now = self.settings.snap_with;
            let list = [
                ("Closest".to_string(), now == with[0], "The moving vertex nearest the target"),
                ("Center".to_string(), now == with[1], "The middle of what moves"),
                ("Median".to_string(), now == with[2], "The average of what moves"),
                ("Active".to_string(), now == with[3], "The vertex selected last"),
            ];
            if let Some(i) = chips(ui, 4, &list) {
                self.settings.snap_with = with[i];
                changed = true;
            }
        });
        if changed {
            self.save_settings();
        }
    }

    fn bar_shading(&mut self, ui: &mut egui::Ui, r: Rect, f: Fit) {
        let o = &self.viewport.options;
        let on = [!o.faces, o.faces && !o.smooth, o.faces && o.smooth];
        let solid = if o.lighting { "Solid, flat shading" } else { "Solid (unlit: View > Shading)" };
        let modes = [
            ("Wireframe", "Wireframe", Action::ShadeWireframe),
            ("Solid", solid, Action::ShadeSolid),
            ("Smooth", "Solid, smooth shading on curved surfaces", Action::ShadeSmooth),
        ];
        let icon = |i: usize| {
            move |p: &Painter, r: Rect, fg: Color32, _: Color32| {
                let (c, rad) = (r.center(), 6.0);
                match i {
                    0 => {
                        p.circle_stroke(c, rad, Stroke::new(1.2, fg));
                        p.line_segment([c - vec2(rad, 0.0), c + vec2(rad, 0.0)], Stroke::new(1.0, fg));
                        p.add(egui::Shape::ellipse_stroke(c, vec2(rad * 0.45, rad), Stroke::new(1.0, fg)));
                    }
                    1 => {
                        p.circle_filled(c, rad, fg);
                    }
                    _ => {
                        p.circle(c, rad, fg.gamma_multiply(0.4), Stroke::new(1.2, fg));
                        p.circle_filled(c + vec2(-2.0, -2.2), 1.6, fg);
                    }
                }
            }
        };
        let mut picked = None;
        if f.shading_menu {
            let now = on.iter().position(|x| *x).unwrap_or(2);
            let b = drop_button(ui, r, "Shading", "", "Shading", Some(&icon(now)));
            bar_menu(&b, 150.0, false, |ui| {
                for (i, (name, _, a)) in modes.iter().enumerate() {
                    if menu_choice(ui, on[i], name, "").clicked() {
                        picked = Some(*a);
                    }
                }
            });
        } else {
            well(ui, r);
            for (i, &(name, tip, a)) in modes.iter().enumerate() {
                let at = Rect::from_min_size(egui::pos2(r.left() + 2.0 + i as f32 * CELL.x, r.top() + 2.0), CELL);
                if cell(ui, at, name, on[i], true, tip, icon(i)).clicked() {
                    picked = Some(a);
                }
            }
        }
        if let Some(a) = picked {
            self.queue(a);
        }
    }

    /// The tools, in a column over the left of the 3D view (as Blender's
    /// toolbar). A low view gets more columns.
    pub(super) fn tool_column(&mut self, ui: &egui::Ui, view: Rect) {
        use super::add::AddKind;
        use super::xform::Xform;
        const SIZE: egui::Vec2 = vec2(30.0, 28.0);
        const BREAK: f32 = 7.0;
        let tools = [
            Tool::Select,
            Tool::Gizmo(Xform::Move),
            Tool::Gizmo(Xform::Rotate),
            Tool::Gizmo(Xform::Scale),
            Tool::Draw,
            Tool::Add(AddKind::Vertex),
            Tool::Add(AddKind::Line),
            Tool::Add(AddKind::Cond),
            Tool::Add(AddKind::Triangle),
            Tool::Add(AddKind::Quad),
        ];
        let breaks = [1, 4, 5];
        let full = tools.len() as f32 * SIZE.y + breaks.len() as f32 * BREAK + 8.0;
        let room = view.height() - 16.0;
        let (rows, size) = if full <= room {
            (tools.len(), vec2(SIZE.x + 8.0, full))
        } else {
            let rows = (((room - 8.0) / SIZE.y).floor() as usize).clamp(1, tools.len());
            (rows, vec2(tools.len().div_ceil(rows) as f32 * SIZE.x + 8.0, rows as f32 * SIZE.y + 8.0))
        };
        self.shell.tools_right = 8.0 + size.x;
        let edit = !self.reviewing();
        let mut picked = None;
        egui::Area::new(egui::Id::unique("ldps-tools")).fixed_pos(view.min + vec2(8.0, 8.0)).constrain(false).show(ui.ctx(), |ui| {
            // The whole of it takes clicks, so none between the buttons reaches the part.
            let (r, _) = ui.allocate_exact_size(size, Sense::click_and_drag());
            let k = Look::of(ui.visuals());
            ui.painter().rect(r, 8.0, k.panel.gamma_multiply(0.94), Stroke::new(1.0, k.border), egui::StrokeKind::Inside);
            let mut y = r.top() + 4.0;
            for (i, tool) in tools.into_iter().enumerate() {
                let at = if rows == tools.len() {
                    if breaks.contains(&i) {
                        ui.painter().hline(r.center().x - 9.0..=r.center().x + 9.0, y + BREAK / 2.0, Stroke::new(1.0, k.border));
                        y += BREAK;
                    }
                    y += SIZE.y;
                    egui::pos2(r.left() + 4.0, y - SIZE.y)
                } else {
                    r.min + vec2(4.0 + (i / rows) as f32 * SIZE.x, 4.0 + (i % rows) as f32 * SIZE.y)
                };
                let (name, tip) = self.tool_name(tool);
                let paint = |p: &Painter, r: Rect, fg: Color32, faint: Color32| match tool {
                    Tool::Select => paint_arrow(p, r, fg, faint),
                    Tool::Gizmo(x) => paint_gizmo(p, r, fg, faint, x),
                    Tool::Draw => paint_pen(p, r, fg, faint),
                    Tool::Add(a) => paint_add(p, r, fg, faint, a),
                };
                if cell(ui, Rect::from_min_size(at, SIZE), &name, self.tool_on(tool), edit, &tip, paint).clicked() {
                    picked = Some(tool);
                }
            }
        });
        if let Some(t) = picked {
            self.pick_tool(t);
        }
    }

    fn tool_on(&self, tool: Tool) -> bool {
        let d = &self.tools.draw;
        match tool {
            Tool::Select => !d.on && self.tools.gizmo.is_none(),
            Tool::Gizmo(x) => !d.on && self.tools.gizmo == Some(x),
            Tool::Draw => d.on && d.add.is_none(),
            Tool::Add(a) => d.on && d.add == Some(a),
        }
    }

    fn tool_name(&self, tool: Tool) -> (String, String) {
        use super::add::AddKind;
        use super::xform::Xform;
        let (name, a, about) = match tool {
            Tool::Select => return ("Select".into(), "Select: no gizmo, and nothing is drawn or added".into()),
            Tool::Gizmo(Xform::Move) => ("Move", Action::GizmoMove, "Drag an arrow to move along it, the middle to move freely"),
            Tool::Gizmo(Xform::Rotate) => ("Rotate", Action::GizmoRotate, "Drag a ring to turn about its axis, the outer ring about the view"),
            Tool::Gizmo(Xform::Scale) => ("Scale", Action::GizmoScale, "Drag a handle to scale along it, the middle to scale evenly"),
            Tool::Draw => (
                "Draw",
                Action::ToggleDraw,
                "Faces only. Click from an open edge to add a triangle (the next one beside it makes a quad when flat); away from edges, three clicks are a triangle's corners. Drag an edge to extrude it. F fills along a hole, B bridges two edges, Shift+click deletes. Snaps to vertices, edges, then the grid; Ctrl flips snapping; X/Y/Z lock; type a length",
            ),
            Tool::Add(k) => {
                let a = match k {
                    AddKind::Vertex => Action::AddVertex,
                    AddKind::Line => Action::AddLine,
                    AddKind::Cond => Action::AddCond,
                    AddKind::Triangle => Action::AddTriangle,
                    AddKind::Quad => Action::AddQuad,
                };
                let name = format!("Add {}", k.label().to_lowercase());
                let tip = format!("{name}{}\nThe selected vertices first, then click the rest; stays on until Esc", self.key_tip(a));
                return (name, tip);
            }
        };
        (name.into(), format!("{name}{}\n{about}", self.key_tip(a)))
    }

    /// A click on a tool of the column; on the one in use, back to Select.
    fn pick_tool(&mut self, tool: Tool) {
        use super::add::AddKind;
        match tool {
            Tool::Select | Tool::Gizmo(_) => {
                let on = self.tool_on(tool);
                self.tools.draw.on = false;
                self.tools.draw.add = None;
                self.tools.draw.reset();
                self.tools.gizmo = match tool {
                    Tool::Gizmo(x) if !on => Some(x),
                    _ => None,
                };
            }
            Tool::Draw => self.queue(Action::ToggleDraw),
            Tool::Add(k) => self.queue(match k {
                AddKind::Vertex => Action::AddVertex,
                AddKind::Line => Action::AddLine,
                AddKind::Cond => Action::AddCond,
                AddKind::Triangle => Action::AddTriangle,
                AddKind::Quad => Action::AddQuad,
            }),
        }
    }

    /// Where the boxes with the last command's options go: the bottom left
    /// of the view, beside the tools and above the statistics.
    pub(super) fn box_corner(&self, view: Rect) -> Pos2 {
        view.left_bottom() + vec2(self.shell.tools_right + 10.0, -10.0 - self.shell.stats_h)
    }

    /// Inside a subfile: the way back to its part, its copies, and how the
    /// part around it is drawn. Always there, in one place and size, whatever
    /// is chosen in it.
    pub(super) fn subfile_bar(&mut self, ui: &egui::Ui, view: Rect) {
        let Some(part) = self.context_title() else { return };
        let name = self.tab_title(self.tabs.active);
        let left = view.left() + self.shell.tools_right + 8.0;
        let room = view.right() - 118.0 - left; // the axis balls are at the right
        let (wide, copies) = (room >= 580.0, room >= 400.0);
        let width = if wide { 580.0 } else if copies { 400.0 } else { room.clamp(210.0, 280.0) };
        let x = left + ((room - width) / 2.0).max(0.0).round();
        let shown = self.settings.part_around;
        let (now, n) = (self.mesh.active_instance, self.mesh.instances.len());
        let mirrored = now.is_some_and(|k| self.mesh.instances[k].xf.det() < 0.0);
        let (mut back, mut step, mut choose) = (false, 0, None);
        egui::Area::new(egui::Id::unique("ldps-subfile-bar")).fixed_pos(egui::pos2(x, view.top() + 8.0)).constrain_to(view).show(ui.ctx(), |ui| {
            let (r, _) = ui.allocate_exact_size(vec2(width, 36.0), Sense::click_and_drag());
            let k = Look::of(ui.visuals());
            ui.painter().rect(r, 8.0, k.card, Stroke::new(1.0, k.border), egui::StrokeKind::Inside);
            let y = r.center().y;
            let one_line = |ui: &egui::Ui, text: &str, font: egui::FontId, col: Color32, width: f32| {
                let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, col);
                job.wrap = egui::text::TextWrapping::truncate_at_width(width);
                ui.painter().layout_job(job)
            };
            // From the right: the choice, which never moves.
            let names = PartAround::ALL.map(|a| ui.painter().layout_no_wrap(a.label().to_string(), inter(12.0), Color32::PLACEHOLDER));
            let choice_w = names.iter().map(|g| g.size().x + 18.0).sum::<f32>() + 4.0;
            let mut right = r.right() - 4.0 - choice_w;
            let around = Rect::from_min_size(egui::pos2(right, y - 14.0), vec2(choice_w, 28.0));
            well(ui, around);
            let mut at = around.left() + 2.0;
            for (a, g) in PartAround::ALL.into_iter().zip(names) {
                let b = Rect::from_min_size(egui::pos2(at, around.top() + 2.0), vec2(g.size().x + 18.0, 24.0));
                let tip = format!("The part around the subfile: {}", a.about());
                let on = a == shown;
                if cell(ui, b, &format!("Part around it: {}", a.label()), on, true, &tip, |p, r, fg, _| {
                    p.galley(r.center() - g.size() / 2.0, g, fg);
                })
                .clicked()
                {
                    choose = Some(a);
                }
                at = b.right();
            }
            if wide {
                let g = one_line(ui, "Part around it", inter(12.0), k.weak, 100.0);
                right -= g.size().x + 8.0;
                ui.painter().galley(egui::pos2(right, y - g.size().y / 2.0), g, k.weak);
            }
            right -= 9.0;
            ui.painter().vline(right, y - 9.0..=y + 9.0, Stroke::new(1.0, k.border));
            right -= 4.0;
            if copies {
                // Stays when the part is hidden or there is only one, greyed.
                let live = n > 1 && shown != PartAround::Hidden;
                right -= 96.0;
                let area = Rect::from_min_size(egui::pos2(right, y - 13.0), vec2(96.0, 26.0));
                let arrow = |dir: f32| {
                    move |p: &Painter, r: Rect, fg: Color32, _: Color32| {
                        let c = r.center();
                        p.line(vec![c + vec2(-1.8 * dir, -3.6), c + vec2(1.8 * dir, 0.0), c + vec2(-1.8 * dir, 3.6)], Stroke::new(1.5, fg));
                    }
                };
                let side = vec2(22.0, 26.0);
                if cell(ui, Rect::from_min_size(area.min, side), "Previous copy", false, live, "Previous copy", arrow(-1.0)).clicked() {
                    step = -1;
                }
                if cell(ui, Rect::from_min_size(area.right_top() - vec2(side.x, 0.0), side), "Next copy", false, live, "Next copy", arrow(1.0)).clicked() {
                    step = 1;
                }
                let text = now.map_or("not used".to_string(), |i| format!("{} of {n}", i + 1));
                let col = if live { k.text } else { k.faint };
                ui.painter().text(area.center(), egui::Align2::CENTER_CENTER, text, inter(12.0), col);
                let tip = match now {
                    None => format!("{part} does not use {name}"),
                    Some(_) if mirrored => "The copy it is drawn at (this one is mirrored)".into(),
                    Some(_) => "The copy it is drawn at".into(),
                };
                ui.interact(area.shrink2(vec2(side.x, 0.0)), ui.scope_id().with("copy"), Sense::hover()).on_hover_text(tip);
                right -= 4.0;
            }
            // From the left: back to the part, then the subfile's name.
            let g = wide.then(|| one_line(ui, &part, inter(12.0), k.weak, 110.0));
            let b = Rect::from_min_size(egui::pos2(r.left() + 4.0, y - 13.0), vec2(26.0 + g.as_ref().map_or(0.0, |g| g.size().x + 8.0), 26.0));
            let tip = format!("Back to {part}");
            let resp = ui.interact(b, ui.scope_id().with("back"), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &tip));
            if resp.hovered() || resp.has_focus() {
                ui.painter().rect_filled(b, 5.0, k.border);
            }
            let c = egui::pos2(b.left() + 13.0, y);
            let s = Stroke::new(1.5, k.text);
            ui.painter().line_segment([c + vec2(-4.0, 0.0), c + vec2(4.5, 0.0)], s);
            ui.painter().line(vec![c + vec2(-0.8, -3.3), c + vec2(-4.0, 0.0), c + vec2(-0.8, 3.3)], s);
            if let Some(g) = g {
                ui.painter().galley(egui::pos2(b.left() + 25.0, y - g.size().y / 2.0), g, k.weak);
            }
            back = resp.on_hover_text(tip).clicked();
            let from = b.right() + 8.0;
            let g = one_line(ui, &name, strong(12.0), k.text, (right - from).max(0.0));
            let at = Rect::from_min_size(egui::pos2(from, y - g.size().y / 2.0), g.size());
            ui.painter().galley(at.min, g, k.text);
            ui.interact(at, ui.scope_id().with("name"), Sense::hover()).on_hover_text(&name);
        });
        if back {
            self.back_to_part();
        } else if step != 0 {
            self.cycle_instance(step);
        } else if let Some(a) = choose {
            self.set_part_around(a);
        }
    }

    /// The overlay switches, as a popover that stays open.
    fn overlays(&mut self, ui: &mut egui::Ui) {
        use Action::*;
        // The shortcuts stand at the right of the menu, not of the window.
        ui.set_width(250.0);
        let groups: [(&str, &[Action]); 4] = [
            ("Lines", &[ToggleEdges, ToggleConds, ToggleAllConds]),
            ("Faces", &[ToggleFaceWires, ToggleBfc, ToggleBfcBack]),
            ("Vertices", &[ToggleVertexDots, ToggleNearMisses]),
            ("Guides", &[ToggleFloor, ToggleAxes, ToggleStats]),
        ];
        for (i, (name, list)) in groups.iter().enumerate() {
            if i > 0 {
                ui.add_space(4.0);
            }
            ui.label(RichText::new(name.to_uppercase()).small().weak());
            for &a in *list {
                let mut on = self.checked(a).unwrap_or(false);
                let label = match a {
                    ToggleAxes => "Axis balls",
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
        for a in [SplitEdges, Subdivide, SmoothVertices, Flatten, MakeRound] {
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
        for a in [EdgesToConds, CondsToEdges] {
            self.menu_item(ui, a);
        }
        ui.separator();
        for a in [Cut, Copy, Paste, Duplicate, Delete] {
            self.menu_item(ui, a);
        }
        self.menu_item(ui, TakeColour);
        self.menu_item(ui, ToggleMoveAdjacent);
    }

    /// The axis balls in the top-right corner, which work as in Tex2LDraw:
    /// click one to look from there (again: from the other side), drag them to
    /// turn the part, or go back to the slanted view with the house.
    pub(super) fn gizmo(&mut self, ui: &egui::Ui, v: &ViewResult) {
        const R: f32 = 52.0;
        let centre = v.rect.right_top() + vec2(-R - 6.0, R + 6.0);
        self.projection_button(ui, centre + vec2(0.0, if self.viewport.options.axes { R + 18.0 } else { -R + 18.0 }));
        if !self.viewport.options.axes {
            return;
        }
        let base = v.eye + v.forward * 50.0;
        let Some(b) = project(&v.view_proj, v.rect, base.to_array()) else { return };
        let painter = ui.painter_at(v.rect);
        let now = ui.input(|i| i.time);
        let area = Rect::from_center_size(centre, vec2(2.0 * R, 2.0 * R));
        let all = ui.interact(area, egui::Id::unique("ldps-gizmo"), Sense::drag());
        if all.dragged() {
            // Not yet with a small shake during a click.
            let d = if ui.input(|i| i.pointer.is_decidedly_dragging()) { all.drag_delta() } else { egui::Vec2::ZERO };
            self.viewport.drag_balls(d, all.drag_started());
            ui.ctx().request_repaint();
        }
        if ui.rect_contains_pointer(area) || all.dragged() {
            painter.circle_filled(centre, R, Color32::from_rgba_unmultiplied(128, 134, 140, 51));
            ui.ctx().set_cursor_icon(if all.dragged() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
        }
        let look = Look::of(ui.visuals());
        // Nearer is bigger, brighter and in front; further is smaller and
        // fades into the picture.
        let dark = ui.visuals().dark_mode;
        let bg = if dark { [42.0, 45.0, 48.0] } else { [233.0, 233.0, 230.0f32] };
        let hues: [[f32; 3]; 3] = if dark {
            [[226.0, 62.0, 78.0], [86.0, 146.0, 24.0], [48.0, 120.0, 230.0]]
        } else {
            [[206.0, 42.0, 60.0], [66.0, 122.0, 12.0], [32.0, 100.0, 208.0]]
        };
        let mix = |a: [f32; 3], b: [f32; 3], t: f32| -> Color32 {
            let c = |i: usize| (a[i] + (b[i] - a[i]) * t).round().clamp(0.0, 255.0) as u8;
            Color32::from_rgb(c(0), c(1), c(2))
        };
        // LDraw: -Y is up. The labels name LDraw's own axes.
        let axes = [
            (DVec3::X, 0, "X", "Right"),
            (DVec3::NEG_X, 0, "-X", "Left"),
            (DVec3::Y, 1, "Y", "Bottom"),
            (DVec3::NEG_Y, 1, "-Y", "Top"),
            (DVec3::Z, 2, "Z", "Back"),
            (DVec3::NEG_Z, 2, "-Z", "Front"),
        ];
        let mut balls: Vec<_> = axes
            .iter()
            .filter_map(|&(d, hue, name, side)| {
                let t = project(&v.view_proj, v.rect, (base + d * 5.0).to_array())?;
                let near = -d.dot(v.forward) as f32;
                // An axis pointing at or away from the viewer looks shorter.
                let len = (t - b).normalized() * 36.0 * (1.0 + 0.08 * near) * (1.0 - near * near).max(0.0).sqrt();
                len.is_finite().then_some((near, len, d, hues[hue], name, side))
            })
            .collect();
        balls.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut clicked = None;
        for (near, len, d, hue, name, side) in balls {
            let (p, r, far) = (centre + len, 11.0 * (1.0 + 0.24 * near), (1.0 - near) / 2.0 * 0.32);
            let id = egui::Id::unique("ldps-gizmo").with(name);
            let resp = ui.interact(Rect::from_center_size(p, vec2(2.0 * r, 2.0 * r)), id, Sense::click());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{side} view, {name}")));
            let positive = !name.starts_with('-');
            let seen = mix(hue, bg, far);
            if positive {
                let edge = len.normalized() * (len.length() - 0.9 * r).max(0.0);
                painter.line_segment([centre, centre + edge], Stroke::new(4.0 * (1.0 + 0.3 * near), mix(hue, bg, 0.15 + far / 2.0)));
            }
            let (fill, text) = if resp.hovered() {
                painter.circle_filled(p, r + 2.0, look.accent);
                (Color32::WHITE, Color32::from_rgb(23, 25, 27))
            } else if positive {
                (seen, Color32::from_rgb(16, 18, 20))
            } else {
                (mix(hue, bg, 0.74 + far * 0.3), if dark { mix(hue, [255.0; 3], 0.55) } else { mix(hue, [0.0; 3], 0.38) })
            };
            painter.circle(p, r - 1.0, fill, Stroke::new(2.0, seen));
            painter.text(p, egui::Align2::CENTER_CENTER, name, egui::FontId::proportional(11.0 * (1.0 + 0.24 * near)), text);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(format!("{side} ({name})\nDrag to turn the part")).clicked() {
                clicked = Some(d);
            }
        }
        let c = centre + vec2(R - 9.0, 9.0 - R);
        let home = ui.interact(Rect::from_center_size(c, vec2(22.0, 22.0)), egui::Id::unique("ldps-gizmo-home"), Sense::click());
        home.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Slanted view"));
        if home.hovered() {
            painter.circle_filled(c, 11.0, look.panel);
        }
        let line = Stroke::new(1.5, if home.hovered() { look.text } else { look.weak });
        painter.add(egui::Shape::line([(-6.0, 0.5), (0.0, -4.5), (6.0, 0.5)].map(|(x, y)| c + vec2(x, y)).to_vec(), line));
        painter.add(egui::Shape::line([(-4.0, -0.5), (-4.0, 5.5), (4.0, 5.5), (4.0, -0.5)].map(|(x, y)| c + vec2(x, y)).to_vec(), line));
        let home = home.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Back to the slanted view").clicked();
        if home || clicked.is_some() {
            let middle = self.viewport.middle(&self.mesh);
            match clicked {
                Some(d) if !home => self.viewport.turn_to_axis(d, middle, now),
                _ => self.viewport.turn_home(middle, now),
            }
            ui.ctx().request_repaint();
        }
    }

    /// Perspective or orthographic: a round button under the axis balls.
    fn projection_button(&mut self, ui: &egui::Ui, c: Pos2) {
        let ortho = self.viewport.camera.ortho;
        let name = if ortho { "Orthographic" } else { "Perspective" };
        let resp = ui.interact(Rect::from_center_size(c, vec2(30.0, 30.0)), egui::Id::unique("ldps-projection"), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
        let k = Look::of(ui.visuals());
        let p = ui.painter();
        p.circle(c, 14.5, if resp.hovered() { k.border } else { k.panel.gamma_multiply(0.94) }, Stroke::new(1.0, k.border));
        // A floor grid, narrowing away in perspective.
        let s = Stroke::new(1.2, k.text);
        let half = |y: f32| if ortho { 5.5 } else { 5.0 + 0.4 * y };
        for y in [-5.5f32, -0.5, 5.5] {
            p.line_segment([c + vec2(-half(y), y), c + vec2(half(y), y)], s);
        }
        for t in [-1.0f32, -0.33, 0.33, 1.0] {
            p.line_segment([c + vec2(t * half(-5.5), -5.5), c + vec2(t * half(5.5), 5.5)], s);
        }
        let tip = format!("{name}{}\nClick for {}", self.key_tip(Action::ToggleOrtho), if ortho { "perspective" } else { "orthographic" });
        if resp.on_hover_text(tip).clicked() {
            self.queue(Action::ToggleOrtho);
        }
    }

    /// Statistics in the bottom-left corner of the view.
    pub(super) fn stats(&mut self, ui: &egui::Ui, v: &ViewResult) {
        self.shell.stats_h = 0.0;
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
        let text = format!(
            "Selecting {picks}\nLines {}/{geometry}   Vertices {}/{}\nTriangles {}",
            self.sel.lines.len(),
            self.sel.verts.len(),
            self.vertices().len(),
            self.mesh.tris.len()
        );
        let text = match self.inner_count() {
            0 => text,
            n => format!("{text}\nInside subfiles {n} selected"),
        };
        let painter = ui.painter_at(v.rect);
        let pos = v.rect.left_bottom() + vec2(self.shell.tools_right + 10.0, -8.0);
        let font = egui::FontId::proportional(11.5);
        let col = Look::of(ui.visuals()).text.gamma_multiply(0.85);
        // A soft shadow keeps it readable on any background.
        let shadow = if ui.visuals().dark_mode { Color32::from_black_alpha(140) } else { Color32::from_white_alpha(160) };
        painter.text(pos + vec2(1.0, 1.0), egui::Align2::LEFT_BOTTOM, &text, font.clone(), shadow);
        self.shell.stats_h = painter.text(pos, egui::Align2::LEFT_BOTTOM, text, font, col).height() + 4.0;
    }
}
