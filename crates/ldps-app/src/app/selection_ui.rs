//! The Selection panel: what is selected, where it is, its colour, the
//! subfiles in it, and moving, turning, scaling and mirroring it by numbers.
//!
//! The design is the Claude Design canvas "Part Studio selection sidebar". It
//! replaced a second copy of these fields that floated over the 3D view.

use super::App;
use super::measure::Measure;
use super::settings_ui::{ICON_X, Look, icon_button, inter, segments, strong};
use super::tools::Selection;
use crate::actions::Action;
use crate::dock::Pane;
use eframe::egui::{self, Align, Color32, Layout, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use ldps_core::edit::{Axis, centre, transform_vertex};
use ldps_core::mesh::Affine;
use ldps_core::model::{Colour, Document, Kind, Vertex};
use std::collections::HashSet;

const AXES: [&str; 3] = ["X", "Y", "Z"];
/// Subfiles listed by name; the rest are only counted.
const FILES: usize = 8;

/// The panel's text and numbers, worked out again only when the selection or
/// the file changes, and the coordinates being typed.
#[derive(Default)]
pub struct SelectionPanel {
    of: Option<(u64, Selection)>,
    info: Info,
    edit: [f64; 3],
    /// Goes up with each new selection, so a number half typed for the one
    /// before is dropped and not given to the new one.
    turn: u64,
    /// While an X, Y or Z field is dragged.
    live: Option<Live>,
}

/// The file and the selection as they were before the drag: each step of it
/// starts from these, and all of it is one undo step.
struct Live {
    text: String,
    doc: Document,
    verts: Vec<Vertex>,
    mid: [f64; 3],
}

#[derive(Clone, Default)]
struct Info {
    title: String,
    about: String,
    /// The middle of the selection; None with nothing to place.
    mid: Option<[f64; 3]>,
    /// More than one point: `mid` is their middle.
    several: bool,
    /// Something here is the file's own, so it can move.
    movable: bool,
    measures: Vec<Measure>,
    /// Line, file name, mirrored.
    files: Vec<(usize, String, bool)>,
    more_files: usize,
    /// Faces and lines inside subfiles: "3 faces", and where they are.
    inner: Option<(String, String)>,
    /// None in the pair: several colours.
    colour: Option<Option<(Option<Colour>, String)>>,
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// A number as LDraw files have it: no zeros at the end.
pub(super) fn plain(n: f64, places: usize) -> String {
    let s = format!("{n:.places$}");
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.') } else { &s };
    if s == "-0" { "0".into() } else { s.into() }
}

fn parse(s: &str) -> Option<f64> {
    s.trim().replace(',', ".").replace('\u{2212}', "-").parse().ok()
}

fn axis_colours(ui: &Ui) -> [Color32; 3] {
    if ui.visuals().dark_mode {
        [Color32::from_rgb(240, 120, 120), Color32::from_rgb(134, 207, 102), Color32::from_rgb(127, 173, 247)]
    } else {
        [Color32::from_rgb(179, 38, 30), Color32::from_rgb(47, 122, 31), Color32::from_rgb(31, 95, 191)]
    }
}

/// A number field of exactly this size, with a letter at its left and a unit
/// at its right. Its text is cut off rather than making it wider.
#[allow(clippy::too_many_arguments)]
fn number(ui: &mut Ui, k: &Look, v: &mut f64, size: egui::Vec2, places: usize, mark: Option<(&str, Color32)>, unit: &str, what: &str) -> egui::Response {
    let (r, _) = ui.allocate_exact_size(size, Sense::hover());
    let mut ui = ui.new_child(egui::UiBuilder::new().id_salt(what).max_rect(r).layout(Layout::centered_and_justified(egui::Direction::LeftToRight)));
    ui.spacing_mut().button_padding = vec2(6.0, 4.0);
    let w = &mut ui.visuals_mut().widgets;
    (w.inactive.weak_bg_fill, w.hovered.weak_bg_fill) = (k.sunken, k.sunken);
    let resp = ui.add(
        egui::DragValue::new(v)
            .speed(0.1)
            .max_decimals(places)
            .custom_formatter(move |n, _| plain(n, places))
            .custom_parser(parse)
            .update_while_editing(false)
            .clip_text(true),
    );
    if let Some((letter, colour)) = mark {
        ui.painter().text(pos2(r.left() + 7.0, r.center().y), egui::Align2::LEFT_CENTER, letter, strong(12.0), colour);
    }
    if !unit.is_empty() {
        ui.painter().text(pos2(r.right() - 7.0, r.center().y), egui::Align2::RIGHT_CENTER, unit, inter(12.0), k.weak);
    }
    resp.on_hover_text(what)
}

/// Whether a field was left with Enter.
fn entered(ui: &Ui, r: &egui::Response) -> bool {
    r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
}

fn heading(ui: &mut Ui, k: &Look, text: &str) {
    ui.label(RichText::new(text).font(strong(12.0)).color(k.weak));
}

/// A line right across the panel, with room around it.
fn rule(ui: &mut Ui, k: &Look) {
    ui.add_space(12.0);
    let y = ui.cursor().top();
    ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(1.0, k.line));
    ui.add_space(12.0);
}

/// Things beside each other on the middle of a line as high as a button.
fn line<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let size = vec2(ui.available_width(), 28.0);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), add).inner
}

/// A row of the transforms: its name, its fields in the width they are given,
/// and Apply. In a narrow panel the fields go below the name. True: apply it.
fn row(ui: &mut Ui, name: &str, apply: bool, fields: impl FnOnce(&mut Ui, f32) -> bool) -> bool {
    const NAME: f32 = 46.0;
    const APPLY: f32 = 60.0;
    let w = ui.available_width();
    let label = |ui: &mut Ui| {
        ui.allocate_ui_with_layout(vec2(NAME, 28.0), Layout::left_to_right(Align::Center), |ui| {
            ui.set_width(NAME);
            ui.label(name);
        });
    };
    let button = |ui: &mut Ui| ui.add(egui::Button::new("Apply").min_size(vec2(APPLY, 28.0))).on_hover_text(format!("{name} (Enter in a field does the same)")).clicked();
    ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
    if w >= 370.0 {
        ui.horizontal(|ui| {
            label(ui);
            fields(ui, w - NAME - APPLY - 16.0) | (apply && button(ui))
        })
        .inner
    } else {
        let mut go = false;
        ui.horizontal(|ui| {
            label(ui);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| go = apply && button(ui));
        });
        go | ui.horizontal(|ui| fields(ui, w)).inner
    }
}

impl App {
    /// The panel. Also in Review mode, where it only shows.
    pub(super) fn selection_ui(&mut self, ui: &mut Ui) {
        self.refresh_selection_panel();
        let k = Look::of(ui.visuals());
        ui.scope(|ui| {
            k.apply(ui);
            ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
            ui.add_space(4.0);
            if self.sel == Selection::default() {
                ui.label(RichText::new("Nothing selected").font(strong(15.0)));
                ui.label(RichText::new("Click a vertex, line, face or subfile in the 3D view, or select lines in the text.").color(k.weak));
                return;
            }
            let info = self.tools.panel.info.clone();
            let can_edit = info.movable && !self.reviewing();
            ui.horizontal(|ui| {
                let text = ui.available_width() - 32.0;
                ui.vertical(|ui| {
                    ui.set_width(text);
                    ui.add(egui::Label::new(RichText::new(&info.title).font(strong(15.0))).wrap());
                    if !info.about.is_empty() {
                        ui.add(egui::Label::new(RichText::new(&info.about).small().color(k.weak)).wrap());
                    }
                });
                if icon_button(ui, &k, ICON_X, "Clear the selection", true) {
                    self.sel = Selection::default();
                }
            });
            if let Some(mid) = info.mid {
                ui.add_space(8.0);
                self.position(ui, &k, &info, mid, can_edit);
            }
            if !info.measures.is_empty() {
                rule(ui, &k);
                self.measured(ui, &k, &info.measures);
            }
            if !info.files.is_empty() {
                rule(ui, &k);
                self.selected_files(ui, &k, &info);
            }
            if let Some((what, from)) = &info.inner {
                self.selected_inside(ui, &k, what, from);
            }
            if let (Some(c), false) = (&info.colour, self.reviewing()) {
                rule(ui, &k);
                self.selected_colour(ui, &k, c.as_ref());
            }
            if !self.reviewing() {
                self.turn_into(ui, &k);
            }
            if can_edit {
                rule(ui, &k);
                self.transforms(ui, &k);
            }
            ui.add_space(8.0);
        });
    }

    /// Work the panel out again if the selection or the file changed.
    fn refresh_selection_panel(&mut self) {
        let now = (self.version, &self.sel);
        if self.tools.panel.of.as_ref().is_some_and(|(v, s)| (*v, s) == now) {
            return;
        }
        let info = self.selection_info();
        let p = &mut self.tools.panel;
        p.of = Some((self.version, self.sel.clone()));
        p.info = info;
        // The field being dragged stays the same one, with its own number.
        if p.live.is_none() {
            p.edit = p.info.mid.unwrap_or_default();
            p.turn += 1;
        }
    }

    fn selection_info(&mut self) -> Info {
        let mut info = Info { measures: self.measures(), ..Default::default() };
        let points = self.target().map(|t| self.target_points(&t)).unwrap_or_default();
        info.mid = centre(points.iter().copied());
        info.several = points.len() > 1;
        let inner = self.inner_selected();
        if !inner.is_empty() {
            let all: Vec<&Kind> = inner.iter().flat_map(|(_, l)| l).map(|l| &l.kind).collect();
            let n = |f: fn(&Kind) -> bool, one: &str, many: &str| Some(all.iter().filter(|k| f(k)).count()).filter(|&n| n > 0).map(|n| count(n, one, many));
            let what = [
                n(|k| matches!(k, Kind::Tri(_) | Kind::Quad(_)), "face", "faces"),
                n(|k| matches!(k, Kind::Line(_)), "edge line", "edge lines"),
                n(|k| matches!(k, Kind::Cond(_)), "conditional line", "conditional lines"),
            ];
            let from = match &inner[..] {
                [(line, _)] => match &self.doc.lines[*line].kind {
                    Kind::Ref(r) => format!("Inside {}, line {}", r.file, line + 1),
                    _ => String::new(),
                },
                more => format!("Inside {} subfiles", more.len()),
            };
            info.inner = Some((what.into_iter().flatten().collect::<Vec<_>>().join(", "), from));
        }
        if let (Some((what, from)), true) = (&info.inner, self.sel.verts.is_empty() && self.sel.lines.is_empty()) {
            // Nothing else: it is the title.
            info.title = what.clone();
            info.about = from.clone();
        } else if self.sel.verts.is_empty() {
            self.lines_info(&mut info);
        } else {
            self.verts_info(&mut info);
        }
        info
    }

    fn verts_info(&mut self, info: &mut Info) {
        let verts = self.sel.verts.clone();
        let own: HashSet<Vertex> = self.vertices().iter().copied().collect();
        let n = verts.len();
        let fixed = verts.iter().filter(|v| !own.contains(v)).count();
        info.movable = fixed < n;
        info.title = count(n, "vertex", "vertices");
        if fixed == n {
            info.title += ", read-only";
            let from = self.sub_vertices().iter().find(|(v, _)| *v == verts[0]).map(|(_, l)| *l as usize);
            let file = from.and_then(|l| match &self.doc.lines.get(l)?.kind {
                Kind::Ref(r) => Some((l, r.file.clone())),
                _ => None,
            });
            info.about = match file {
                Some((l, file)) if n == 1 => format!("It belongs to {file} on line {}", l + 1),
                _ if n == 1 => "It belongs to a subfile".into(),
                _ => "They belong to subfiles".into(),
            };
        } else {
            let set: HashSet<&Vertex> = verts.iter().collect();
            let users = self.doc.lines.iter().filter(|l| l.kind.is_geometry() && l.kind.vertices().iter().any(|v| set.contains(v))).count();
            info.about = if users == 0 { "Not used by any line".into() } else { format!("Used by {}", count(users, "line", "lines")) };
            if fixed > 0 {
                info.about += &format!(". {fixed} of them {} to subfiles and will not move", if fixed == 1 { "belongs" } else { "belong" });
            }
        }
    }

    fn lines_info(&self, info: &mut Info) {
        let counts = self.selection_counts();
        info.movable = info.mid.is_some();
        let of = |name: &str| counts.iter().find(|c| c.0 == name).map_or(0, |c| c.1);
        let kinds: Vec<(usize, String)> = [
            ("Edge lines", "edge line", "edge lines"),
            ("Conditional lines", "conditional line", "conditional lines"),
            ("Triangles", "triangle", "triangles"),
            ("Quads", "quad", "quads"),
            ("Subfiles", "subfile", "subfiles"),
        ]
        .iter()
        .filter(|(name, ..)| of(name) > 0)
        .map(|(name, one, many)| (of(name), count(of(name), one, many)))
        .collect();
        let total: usize = kinds.iter().map(|x| x.0).sum();
        let faces = of("Triangles") + of("Quads");
        let points = (of("Vertices") > 0).then(|| count(of("Vertices"), "vertex", "vertices"));
        match &kinds[..] {
            [] => {
                info.title = count(self.sel.lines.len(), "line of text", "lines of text");
                info.about = "Nothing in the 3D view to move".into();
            }
            [(_, only)] => {
                info.title = only.clone();
                info.about = points.unwrap_or_default();
            }
            _ => {
                info.title = if faces == total { count(total, "face", "faces") } else { count(total, "item", "items") };
                info.about = kinds.iter().map(|x| x.1.clone()).chain(points).collect::<Vec<_>>().join(", ");
            }
        }
        for &i in &self.sel.lines {
            if let Some(Kind::Ref(r)) = self.doc.lines.get(i).map(|l| &l.kind) {
                if info.files.len() < FILES {
                    info.files.push((i, r.file.clone(), r.determinant() < 0.0));
                } else {
                    info.more_files += 1;
                }
            }
        }
        // The lines a new colour goes to, as in `recolour_selection`.
        let is_line = |k: &Kind| matches!(k, Kind::Line(_) | Kind::Cond(_));
        let lines: Vec<_> = self.sel.lines.iter().filter_map(|&i| self.doc.lines.get(i)).filter(|l| l.kind.is_geometry()).collect();
        let only_lines = lines.iter().all(|l| is_line(&l.kind));
        let mut coloured = lines.iter().filter(|l| only_lines || !is_line(&l.kind));
        info.colour = coloured.next().map(|first| coloured.all(|l| l.colour_raw == first.colour_raw).then(|| (first.colour, first.colour_raw.clone())));
    }

    /// X, Y and Z of the selection. Enter, leaving a field or letting go of a
    /// drag moves it there.
    fn position(&mut self, ui: &mut Ui, k: &Look, info: &Info, mid: [f64; 3], can_edit: bool) {
        let places = self.building().coords as usize;
        heading(ui, k, if info.several { "Position of the middle" } else { "Position" });
        let cols = axis_colours(ui);
        let w = ui.available_width();
        // Beside each other, or below each other where they would not fit.
        let across = w >= 270.0;
        let size = vec2(if across { (w - 16.0) / 3.0 } else { w }, 32.0);
        let (mut apply, mut dragged) = (false, false);
        let turn = self.tools.panel.turn;
        let layout = if across { Layout::left_to_right(Align::Min) } else { Layout::top_down(Align::Min) };
        let height = if across { 32.0 } else { 3.0 * 32.0 + 8.0 };
        #[cfg(test)]
        ui.data_mut(|d| d.insert_temp(egui::Id::unique("ldps-x-field"), ui.cursor().top()));
        ui.push_id(("position", turn), |ui| {
            ui.allocate_ui_with_layout(vec2(w, height), layout, |ui| {
                for a in 0..3 {
                    if can_edit {
                        let r = number(ui, k, &mut self.tools.panel.edit[a], size, places, Some((AXES[a], cols[a])), "", &format!("{} position", AXES[a]));
                        dragged |= r.dragged();
                        apply |= r.drag_stopped() || r.lost_focus() && !ui.input(|i| i.key_pressed(egui::Key::Escape));
                    } else {
                        // To read, and to copy.
                        let (r, _) = ui.allocate_exact_size(size, Sense::hover());
                        ui.painter().rect_stroke(r, 4.0, Stroke::new(1.0, k.line), StrokeKind::Inside);
                        ui.painter().text(pos2(r.left() + 7.0, r.center().y), egui::Align2::LEFT_CENTER, AXES[a], strong(12.0), cols[a]);
                        let text = Rect::from_min_max(pos2(r.left() + 20.0, r.top()), pos2(r.right() - 6.0, r.bottom()));
                        ui.put(text, egui::Label::new(RichText::new(plain(mid[a], places)).monospace().color(k.weak)).selectable(true).truncate());
                    }
                }
            });
        });
        if self.tools.panel.live.is_some() && !dragged {
            self.end_live(!ui.input(|i| i.key_pressed(egui::Key::Escape)));
        } else if apply {
            self.move_middle(mid);
        } else if dragged {
            self.drag_middle(mid);
        }
    }

    /// One frame of dragging a field: the selection follows at once.
    fn drag_middle(&mut self, mid: [f64; 3]) {
        if self.tabs.current().locked {
            return; // Letting go says why it cannot move.
        }
        let to = self.tools.panel.edit;
        let places = self.building().coords;
        let mut live = match self.tools.panel.live.take() {
            Some(l) => l,
            None if to == mid => return,
            None => Live { text: self.text.clone(), doc: self.doc.clone(), verts: self.sel.verts.clone(), mid },
        };
        // The target as it was, found in the file as it was.
        self.sel.verts = std::mem::take(&mut live.verts);
        let target = self.target();
        live.verts = self.sel.verts.clone();
        if let Some(t) = target {
            let xf = Affine::translation(std::array::from_fn(|k| to[k] - live.mid[k]));
            let edits = self.edits_for(&live.doc, &t, &xf);
            let mut doc = live.doc.clone();
            doc.apply(&edits);
            self.sel.verts = live.verts.iter().map(|v| transform_vertex(v, &xf, places)).collect();
            let text = doc.to_text();
            if text != self.text {
                self.text = text;
                self.rebuild_from(doc, false);
            }
        }
        self.status = format!("Move: {}", (0..3).map(|k| format!("{} {}", AXES[k], plain(to[k], places as usize))).collect::<Vec<_>>().join("  "));
        self.tools.panel.live = Some(live);
    }

    /// The drag is over: keep it as one undo step, or put everything back.
    pub(super) fn end_live(&mut self, keep: bool) {
        let Some(live) = self.tools.panel.live.take() else { return };
        if keep && self.text != live.text {
            self.history.record(&live.text, "Move");
            self.last_text = self.text.clone();
            let tidied = self.tidy_moved(&live.doc);
            self.rebuild();
            if !tidied.is_empty() {
                self.drop_gone_verts();
            }
            self.status = format!("Move done{tidied}");
        } else {
            self.text = live.text;
            self.sel.verts = live.verts;
            self.rebuild();
            self.status = "Move cancelled".into();
        }
        self.refresh_selection_panel();
    }

    pub(super) fn dragging_field(&self) -> bool {
        self.tools.panel.live.is_some()
    }

    /// At the end of a frame: a drag whose field is no longer drawn (its
    /// panel was closed, say) ends with the button.
    pub(super) fn drop_live(&mut self, ctx: &egui::Context) {
        if self.dragging_field() && !ctx.input(|i| i.pointer.any_down() || i.pointer.any_released()) {
            self.end_live(true);
        }
    }

    /// Lengths and angles; a click on a number copies it.
    fn measured(&mut self, ui: &mut Ui, k: &Look, measures: &[Measure]) {
        let mut copy = None;
        let places = self.building().coords as usize;
        for m in measures {
            ui.horizontal_wrapped(|ui| {
                let name = ui.allocate_ui_with_layout(vec2(62.0, 24.0), Layout::left_to_right(Align::Center), |ui| {
                    ui.set_width(62.0);
                    ui.label(m.name)
                });
                let name = name.inner;
                if !m.tip.is_empty() {
                    name.on_hover_text(m.tip);
                }
                for (part, v) in &m.values {
                    let text = m.shown(*v, places);
                    let mut job = egui::text::LayoutJob::default();
                    if !part.is_empty() {
                        RichText::new(format!("{part} ")).color(k.weak).append_to(&mut job, ui.style(), egui::FontSelection::Default, Align::Center);
                    }
                    let unit = if v.is_some() { m.unit } else { "" };
                    RichText::new(format!("{text}{unit}")).monospace().append_to(&mut job, ui.style(), egui::FontSelection::Default, Align::Center);
                    let r = ui.add_enabled(v.is_some(), egui::Button::new(job).frame_when_inactive(false));
                    if r.on_hover_text("Click to copy").clicked() {
                        copy = Some(text);
                    }
                }
            });
        }
        if let Some(t) = copy {
            self.status = format!("Copied {t}");
            ui.ctx().copy_text(t);
        }
    }

    /// Move the selection from its middle to the typed position.
    fn move_middle(&mut self, mid: [f64; 3]) {
        let to = self.tools.panel.edit;
        // Smaller than the file can hold: only the rounding on screen.
        let least = 0.5 * 0.1f64.powi(self.building().coords as i32);
        let d: [f64; 3] = std::array::from_fn(|k| if (to[k] - mid[k]).abs() < least { 0.0 } else { to[k] - mid[k] });
        if d == [0.0; 3] {
            self.tools.panel.edit = mid;
            return;
        }
        if self.sel.verts.len() == 1 {
            self.set_vertex(to);
        } else {
            self.apply_transform("Move", |_| Affine::translation(d));
        }
        // The same selection in its new place: the field Tab went to keeps
        // the keyboard.
        let turn = self.tools.panel.turn;
        self.refresh_selection_panel();
        self.tools.panel.turn = turn;
    }

    fn selected_files(&mut self, ui: &mut Ui, k: &Look, info: &Info) {
        let mut open = None;
        for (line, file, mirrored) in &info.files {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("Line {}", line + 1)).small().color(k.weak));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(egui::Button::new("Open").min_size(vec2(0.0, 24.0))).on_hover_text("Open the subfile in a tab, shown inside this part").clicked() {
                        open = Some(*line);
                    }
                    if *mirrored {
                        ui.label(RichText::new("mirrored").small().color(k.weak));
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(egui::Label::new(RichText::new(file).monospace()).truncate());
                    });
                });
            });
        }
        if info.more_files > 0 {
            ui.label(RichText::new(format!("and {} more", info.more_files)).small().color(k.weak));
        }
        if let Some(line) = open {
            self.open_subfile(line);
        }
    }

    /// What is selected inside subfiles, and what can be done with it.
    fn selected_inside(&mut self, ui: &mut Ui, k: &Look, what: &str, from: &str) {
        rule(ui, k);
        if !self.sel.lines.is_empty() || !self.sel.verts.is_empty() {
            ui.label(RichText::new(format!("And {what}")).font(strong(12.0)));
            ui.add(egui::Label::new(RichText::new(from).small().color(k.weak)).wrap());
        }
        ui.add(egui::Label::new(RichText::new("They belong to the subfile, which stays as it is. Copies of them can go in this file.").color(k.weak)).wrap());
        if self.reviewing() {
            return;
        }
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            let size = vec2(0.0, 28.0);
            if ui.add(egui::Button::new("Copy into the part").min_size(size)).on_hover_text("Put copies in this file, in the same place").clicked() {
                self.copy_inner_here();
            }
            if ui.add(egui::Button::new("Isecalc").min_size(size)).on_hover_text("Edge lines where these faces cross other faces").clicked() {
                self.queue(Action::Isecalc);
            }
        });
    }

    fn selected_colour(&mut self, ui: &mut Ui, k: &Look, colour: Option<&(Option<Colour>, String)>) {
        let rgb = |c: [u8; 4]| Color32::from_rgb(c[0], c[1], c[2]);
        let main = Colour::Code(self.main_colour);
        let (swatch, name) = match colour {
            None => (None, "Several".to_string()),
            Some((Some(Colour::Code(16)), _)) => (Some(rgb(self.colours.face_rgba(main))), "16, main colour".into()),
            Some((Some(Colour::Code(24)), _)) => (Some(rgb(self.colours.edge_rgba(main))), "24, edge colour".into()),
            Some((Some(c @ Colour::Code(n)), _)) => {
                let name = self.colours.name(*n).map_or("not in LDConfig.ldr".into(), |s| s.replace('_', " "));
                (Some(rgb(self.colours.face_rgba(*c))), format!("{n}, {name}"))
            }
            Some((Some(c), raw)) => (Some(rgb(self.colours.face_rgba(*c))), raw.clone()),
            Some((None, raw)) => (None, raw.clone()),
        };
        line(ui, |ui| {
            ui.label("Colour");
            if let Some(c) = swatch {
                let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                ui.painter().rect(r, 4.0, c, Stroke::new(1.0, k.border), StrokeKind::Inside);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(egui::Button::new("Change").min_size(vec2(0.0, 28.0))).on_hover_text("Pick one in the Colours panel").clicked() {
                    self.panes.show.push(Pane::Colours);
                }
                if ui.add(egui::Button::new("Take").min_size(vec2(0.0, 28.0))).on_hover_text("Use this colour for new faces").clicked() {
                    self.queue(Action::TakeColour);
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(egui::Label::new(name).truncate()));
            });
        });
    }

    /// For edge and conditional lines: the other type.
    fn turn_into(&mut self, ui: &mut Ui, k: &Look) {
        let has = |f: fn(&Kind) -> bool| self.sel.lines.iter().any(|&i| self.doc.lines.get(i).is_some_and(|l| f(&l.kind)));
        let (edges, conds) = (has(|k| matches!(k, Kind::Line(_))), has(|k| matches!(k, Kind::Cond(_))));
        if !edges && !conds {
            return;
        }
        rule(ui, k);
        // As high as the buttons, so the label is on their middle.
        ui.spacing_mut().interact_size.y = 28.0;
        ui.horizontal_wrapped(|ui| {
            ui.label("Turn into");
            for (on, text, what, a) in [
                (edges, "Conditional lines", "The selected edge lines, with control points from the two faces that meet there. Others stay", Action::EdgesToConds),
                (conds, "Edge lines", "The selected conditional lines", Action::CondsToEdges),
            ] {
                if on && ui.add(egui::Button::new(text).min_size(vec2(0.0, 28.0))).on_hover_text(what).clicked() {
                    self.queue(a);
                }
            }
        });
    }

    fn transforms(&mut self, ui: &mut Ui, k: &Look) {
        let pivot = |ui: &mut Ui| segments(ui, k, "Transform about", &["Middle", "3D cursor"], self.settings.pivot_cursor as usize);
        let picked = if ui.available_width() >= 270.0 {
            line(ui, |ui| {
                heading(ui, k, "Transform about");
                ui.with_layout(Layout::right_to_left(Align::Center), pivot).inner
            })
        } else {
            heading(ui, k, "Transform about");
            pivot(ui)
        };
        if let Some(i) = picked {
            self.settings.pivot_cursor = i == 1;
            self.save_settings();
        }
        ui.add_space(6.0);
        let cols = axis_colours(ui);
        let places = self.building().coords as usize;
        let t = &mut self.tools;
        let third = |w: f32| vec2((w - 12.0) / 3.0, 28.0);
        let go = row(ui, "Move", true, |ui, w| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let mut enter = false;
            for a in 0..3 {
                if a == 2 {
                    ui.spacing_mut().item_spacing.x = 8.0; // before Apply
                }
                let r = number(ui, k, &mut t.move_by[a], third(w), places, Some((AXES[a], cols[a])), "", &format!("Move along {}", AXES[a]));
                enter |= entered(ui, &r);
            }
            enter
        });
        if go {
            let d = self.tools.move_by;
            self.apply_transform("Move", |_| Affine::translation(d));
        }
        let t = &mut self.tools;
        let go = row(ui, "Rotate", true, |ui, w| {
            let left = ui.cursor().left();
            const ALL: [Axis; 3] = [Axis::X, Axis::Y, Axis::Z];
            let now = ALL.iter().position(|a| *a == t.rotate_axis).unwrap_or(1);
            if let Some(i) = segments(ui, k, "Rotate about", &AXES, now) {
                t.rotate_axis = ALL[i];
            }
            let rest = w - (ui.cursor().left() - left);
            let r = number(ui, k, &mut t.rotate_deg, vec2(rest, 28.0), 4, None, "°", "Angle in degrees");
            entered(ui, &r)
        });
        if go {
            let (a, deg) = (self.tools.rotate_axis, self.tools.rotate_deg);
            self.apply_transform("Rotate", |c| Affine::rotation(a, deg, c));
        }
        let t = &mut self.tools;
        let go = row(ui, "Scale", true, |ui, w| {
            let r = number(ui, k, &mut t.scale_by, vec2(w, 28.0), 4, None, "\u{D7}", "Scale by");
            entered(ui, &r)
        });
        if go {
            let s = self.tools.scale_by;
            self.apply_transform("Scale", |c| Affine::scale([s; 3], c));
        }
        row(ui, "Mirror", false, |ui, w| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (name, a) in AXES.into_iter().zip([Action::MirrorX, Action::MirrorY, Action::MirrorZ]) {
                if ui.add(egui::Button::new(name).min_size(third(w))).on_hover_text(a.label()).clicked() {
                    self.queue(a);
                }
            }
            false
        });
    }
}
