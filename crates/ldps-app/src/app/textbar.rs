//! The bar over the text: line tools (comment, hide, round, sort, move,
//! flip, inline, split), find and replace, and inserting lines.

use super::App;
use super::viewheader::{divider, icon_button, icon_button_if};
use crate::actions::Action;
use crate::editor::line_char_range;
use ldps_core::model::TextEdit;

/// Find and replace, in a bar under the text bar.
#[derive(Default)]
pub(super) struct FindState {
    pub open: bool,
    /// The replace row shows too (Ctrl+H).
    pub replace: bool,
    pub find: String,
    pub with: String,
    pub case: bool,
    /// Only in the lines selected when this was ticked.
    pub in_sel: bool,
    pub scope: Option<(usize, usize)>,
    /// Put the keyboard in the find field next frame.
    pub focus: bool,
    /// The match shown: byte range in the text, and the text version it is for.
    pub hit: Option<(usize, usize, u64)>,
    pub note: String,
}

/// The byte ranges where `needle` occurs in `hay[range]`, ASCII case folded
/// unless `case`.
pub(super) fn find_all(hay: &str, needle: &str, case: bool, range: std::ops::Range<usize>) -> Vec<(usize, usize)> {
    if needle.is_empty() {
        return vec![];
    }
    let fold = |s: &str| if case { s.to_string() } else { s.to_ascii_lowercase() };
    let (h, n) = (fold(&hay[range.clone()]), fold(needle));
    let mut out = vec![];
    let mut at = 0;
    while let Some(k) = h[at..].find(&n) {
        let s = range.start + at + k;
        out.push((s, s + needle.len()));
        at += k + n.len().max(1);
    }
    out
}

/// Byte offset where line `l` starts (the text's length past the end).
fn line_byte(text: &str, l: usize) -> usize {
    if l == 0 {
        return 0;
    }
    text.match_indices('\n').nth(l - 1).map_or(text.len(), |(i, _)| i + 1)
}

/// The order Sort puts lines in.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum SortBy {
    Type,
    Colour,
}

/// Where each of the lines goes when sorted: the selected geometry lines
/// change places among themselves; comments and the rest stay put.
pub(super) fn sorted(doc: &ldps_core::Document, lines: &[usize], by: SortBy) -> Vec<TextEdit> {
    let slots: Vec<usize> = lines.iter().copied().filter(|&i| doc.lines.get(i).is_some_and(|l| l.kind.is_geometry())).collect();
    let mut order = slots.clone();
    let ty = |i: usize| doc.lines[i].kind.line_type();
    let col = |i: usize| {
        let c = doc.lines[i].colour_raw.trim().to_string();
        (c.parse::<i64>().unwrap_or(i64::MAX), c)
    };
    order.sort_by(|&a, &b| match by {
        SortBy::Type => ty(a).cmp(&ty(b)).then_with(|| col(a).cmp(&col(b))),
        SortBy::Colour => col(a).cmp(&col(b)).then_with(|| ty(a).cmp(&ty(b))),
    });
    slots.iter().zip(&order).filter(|(s, o)| s != o).map(|(&s, &o)| TextEdit::replace(s, doc.lines[o].raw.trim_end().to_string())).collect()
}

impl App {
    /// The bar of tools over the text.
    pub(super) fn text_bar(&mut self, ui: &mut egui::Ui) {
        let mut act = None;
        let mut insert = None;
        let mut sort = None;
        let mut only = false;
        let mut go = None;
        let mut panel = false;
        let mut round_file = false;
        let review = self.reviewing();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let keymap = &self.keymap;
            let tip = |ui: &egui::Ui, tip: &str, a: Action| {
                let key = keymap.shortcut(a).map(|s| format!(" ({})", ui.ctx().format_shortcut(&s))).unwrap_or_default();
                format!("{tip}{key}")
            };
            let b_if = |ui: &mut egui::Ui, on: bool, text: &str, a: Action, paint: Icon| -> Option<Action> {
                let t = tip(ui, text, a);
                // Editing buttons are off in Review mode.
                icon_button_if(ui, on && !(review && a.edits()), false, &t, paint).clicked().then_some(a)
            };
            let b = |ui: &mut egui::Ui, text: &str, a: Action, paint: Icon| b_if(ui, true, text, a, paint);
            let undo_tip = self.history.undo_label().map_or("Nothing to undo".to_string(), |l| format!("Undo {l}"));
            let redo_tip = self.history.redo_label().map_or("Nothing to redo".to_string(), |l| format!("Redo {l}"));
            let (can_undo, can_redo) = (self.history.can_undo(), self.history.can_redo());
            act = act.or(b_if(ui, can_undo, &undo_tip, Action::Undo, icon::undo));
            act = act.or(b_if(ui, can_redo, &redo_tip, Action::Redo, icon::redo));
            let r = icon_button(ui, false, "History: every change to this file; a click goes back (or forward) to it", icon::history);
            egui::Popup::menu(&r).show(|ui| {
                ui.set_min_width(320.0);
                egui::ScrollArea::vertical().max_height(420.0).stick_to_bottom(true).show(ui, |ui| {
                    if let Some(n) = self.history_list(ui) {
                        go = Some(n);
                        ui.close();
                    }
                });
                ui.separator();
                if ui.button("Open the History panel").clicked() {
                    panel = true;
                    ui.close();
                }
            });
            divider(ui);
            act = act.or(b(ui, "Comment the selected lines out (0 //), or back in", Action::ToggleComment, icon::comment));
            act = act.or(b(ui, "Hide the selected lines in the 3D view (not saved)", Action::Hide, icon::hide));
            act = act.or(b(ui, "Show the hidden lines again", Action::ShowAll, icon::show));
            only = icon_button(ui, false, "Draw only the selected lines: hide the rest", icon::only).clicked();
            act = act.or(b(ui, "Frame in 3D: bring the selected lines into the middle of the 3D view", Action::FrameLines, icon::frame));
            divider(ui);
            act = act.or(b(ui, "Find and replace in the text", Action::FindText, icon::find));
            divider(ui);
            let r = icon_button_if(ui, !review, false, "Round the selected lines (shared corners move together)", icon::round);
            egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                let key = tip(ui, "Round the selection", Action::RoundSelection);
                if ui.button(key).clicked() {
                    act = Some(Action::RoundSelection);
                    ui.close();
                }
                ui.horizontal(|ui| {
                    ui.label("Axes");
                    for (k, n) in ["X", "Y", "Z"].iter().enumerate() {
                        ui.checkbox(&mut self.tools.round_axes[k], *n);
                    }
                });
                let p = self.config.precision;
                ui.horizontal(|ui| {
                    // Menus draw buttons bare; this must look like a field.
                    let w = &mut ui.visuals_mut().widgets.inactive;
                    w.weak_bg_fill = w.bg_fill;
                    let mut places = self.tools.round_places.unwrap_or(p.coords);
                    let label = ui.label("Decimals");
                    let field = ui.add(egui::DragValue::new(&mut places).range(0..=8).speed(0.05)).labelled_by(label.id);
                    if field.on_hover_text("For the coordinates, when rounding from here. The settings stay as they are.").changed() {
                        self.tools.round_places = (places != p.coords).then_some(places);
                    }
                    if self.tools.round_places.is_some() && ui.small_button(format!("Back to {}", p.coords)).on_hover_text("The decimals in Settings").clicked() {
                        self.tools.round_places = None;
                    }
                });
                ui.label(egui::RichText::new(format!("Matrices to {} (Settings)", p.matrix)).weak());
                ui.separator();
                if ui.button("Round all numbers in the file").clicked() {
                    round_file = true;
                    ui.close();
                }
            });
            let r = icon_button_if(ui, !review, false, "Sort the selected lines (all, with none selected)", icon::sort);
            egui::Popup::menu(&r).show(|ui| {
                if ui.button("By line type, then colour").clicked() {
                    sort = Some(SortBy::Type);
                    ui.close();
                }
                if ui.button("By colour, then line type").clicked() {
                    sort = Some(SortBy::Colour);
                    ui.close();
                }
                ui.label(egui::RichText::new("Comments stay where they are").weak());
            });
            act = act.or(b(ui, "Move the selected lines up", Action::MoveLinesUp, icon::up));
            act = act.or(b(ui, "Move the selected lines down", Action::MoveLinesDown, icon::down));
            act = act.or(b(ui, "Flip the winding of the selected faces", Action::Flip, icon::flip));
            act = act.or(b(ui, "Inline: replace the selected subfile reference by its lines", Action::InlineSubfile, icon::inline));
            act = act.or(b(ui, "Split the selected quads into triangles", Action::SplitQuads, icon::split));
            act = act.or(b(ui, "Join triangle pairs into quads (Rectifier)", Action::Rectifier, icon::to_quads));
            divider(ui);
            let r = icon_button_if(ui, !review, false, "Insert a new line after the cursor", icon::insert);
            egui::Popup::menu(&r).show(|ui| {
                for (what, label) in [
                    (Insert::History, "History line (today, your name)"),
                    (Insert::Keywords, "Keywords line"),
                    (Insert::Reference, "Subfile reference"),
                    (Insert::Mirrored, "Subfile reference, mirrored on X"),
                ] {
                    let mut button = egui::Button::new(label);
                    if matches!(what, Insert::Reference) {
                        button = button.shortcut_text(self.keymap.text(Action::InsertReference));
                    }
                    if ui.add(button).clicked() {
                        insert = Some(what);
                        ui.close();
                    }
                }
            });
        });
        if let Some(n) = go {
            self.history_go(n);
        }
        if panel {
            self.dock.show(crate::dock::Pane::History);
        }
        if only {
            self.draw_selection_only();
        }
        if let Some(a) = act {
            self.queue(a);
        }
        if round_file {
            self.round_all(self.round_precision());
        }
        if let Some(by) = sort {
            self.sort_lines(by);
        }
        if let Some(w) = insert {
            self.insert_new_line(w);
        }
        if self.find.open {
            self.find_bar(ui);
        }
    }

    /// Ctrl+F (or Ctrl+H with `replace`): open the find bar, with the
    /// selected text (one line of it) to look for.
    pub(super) fn open_find(&mut self, replace: bool) {
        self.find.open = true;
        self.find.replace |= replace;
        self.find.focus = true;
        let lines: Vec<usize> = self.sel.lines.iter().copied().collect();
        if let (Some(&a), Some(&b)) = (lines.iter().min(), lines.iter().max()) {
            self.find.scope = Some((a, b));
            self.find.in_sel = b > a && self.find.in_sel;
        }
    }

    fn find_range(&self) -> std::ops::Range<usize> {
        match (self.find.in_sel, self.find.scope) {
            (true, Some((a, b))) => line_byte(&self.text, a)..line_byte(&self.text, b + 1),
            _ => 0..self.text.len(),
        }
    }

    /// The match shown, if it is still there.
    fn current_hit(&self) -> Option<(usize, usize)> {
        let (a, b, v) = self.find.hit?;
        let ok = v == self.version
            && self
                .text
                .get(a..b)
                .is_some_and(|t| if self.find.case { t == self.find.find } else { t.eq_ignore_ascii_case(&self.find.find) });
        ok.then_some((a, b))
    }

    /// Show the next (or previous) match after the one shown or the cursor.
    pub(super) fn find_next(&mut self, forward: bool) {
        let all = find_all(&self.text, &self.find.find, self.find.case, self.find_range());
        if all.is_empty() {
            self.find.hit = None;
            self.find.note = if self.find.find.is_empty() { String::new() } else { "Not found".into() };
            return;
        }
        let from = self.current_hit().map_or_else(|| line_byte(&self.text, self.cursor_line), |(a, _)| a);
        let k = if forward {
            all.iter().position(|&(a, _)| a > from || (self.current_hit().is_none() && a >= from)).unwrap_or(0)
        } else {
            all.iter().rposition(|&(a, _)| a < from).unwrap_or(all.len() - 1)
        };
        let (a, b) = all[k];
        self.find.hit = Some((a, b, self.version));
        self.find.note = format!("{} of {}", k + 1, all.len());
        let line = self.text[..a].matches('\n').count();
        self.show_text_hit(line, a, b);
    }

    /// Scroll to a match and select it in the text.
    fn show_text_hit(&mut self, line: usize, a: usize, b: usize) {
        self.jump = Some((line, line, false));
        if self.tabs.current().inline.is_empty() {
            let ca = self.text[..a].chars().count();
            let cb = ca + self.text[a..b].chars().count();
            self.text_select = Some((ca, cb));
        }
    }

    /// Replace the match shown, then show the next one.
    pub(super) fn replace_one(&mut self) {
        let Some((a, b)) = self.current_hit() else { return self.find_next(true) };
        let mut t = self.text.clone();
        t.replace_range(a..b, &self.find.with);
        self.commit(t, "Replace");
        // Go on from just after what was put in.
        let at = a + self.find.with.len();
        self.find.hit = None;
        let all = find_all(&self.text, &self.find.find, self.find.case, self.find_range());
        if let Some(&(na, nb)) = all.iter().find(|&&(x, _)| x >= at).or(all.first()) {
            self.find.hit = Some((na, nb, self.version));
            self.find.note = format!("{} left", all.len());
            let line = self.text[..na].matches('\n').count();
            self.show_text_hit(line, na, nb);
        } else {
            self.find.note = "No more".into();
        }
    }

    /// Replace every match (in the selected lines when ticked). One undo step.
    pub(super) fn replace_all(&mut self) {
        let all = find_all(&self.text, &self.find.find, self.find.case, self.find_range());
        if all.is_empty() {
            self.find.note = "Not found".into();
            return;
        }
        let mut t = self.text.clone();
        for &(a, b) in all.iter().rev() {
            t.replace_range(a..b, &self.find.with);
        }
        self.commit(t, "Replace all");
        self.find.hit = None;
        self.find.note = format!("Replaced {}", all.len());
        self.set_status(format!("Replaced {} match(es)", all.len()));
    }

    fn find_bar(&mut self, ui: &mut egui::Ui) {
        let mut next = None;
        let mut close = false;
        let (mut one, mut every) = (false, false);
        let before = (self.find.find.clone(), self.find.case, self.find.in_sel);
        egui::Frame::NONE.fill(ui.visuals().faint_bg_color).inner_margin(egui::Margin::symmetric(6, 4)).corner_radius(4).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let r = ui.add(egui::TextEdit::singleline(&mut self.find.find).hint_text("Find").desired_width(160.0));
                if std::mem::take(&mut self.find.focus) {
                    r.request_focus();
                }
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    next = Some(!ui.input(|i| i.modifiers.shift));
                    r.request_focus();
                }
                if r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    close = true;
                }
                if icon_button(ui, false, "Previous (Shift+Enter)", icon::prev).clicked() {
                    next = Some(false);
                }
                if icon_button(ui, false, "Next (Enter)", icon::next).clicked() {
                    next = Some(true);
                }
                ui.checkbox(&mut self.find.case, "Aa").on_hover_text("Match case");
                let can_sel = self.find.scope.is_some_and(|(a, b)| b > a);
                ui.add_enabled(can_sel, egui::Checkbox::new(&mut self.find.in_sel, "In selection"))
                    .on_hover_text("Only in the lines selected when the bar opened")
                    .on_disabled_hover_text("Select more than one line first");
                ui.label(egui::RichText::new(&self.find.note).weak());
                if ui.small_button("×").on_hover_text("Close (Esc)").clicked() {
                    close = true;
                }
            });
            if self.find.replace {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let r = ui.add(egui::TextEdit::singleline(&mut self.find.with).hint_text("Replace with").desired_width(160.0));
                    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        one = true;
                        r.request_focus();
                    }
                    one |= ui.small_button("Replace").clicked();
                    every |= ui.small_button("Replace all").clicked();
                });
            }
        });
        if before != (self.find.find.clone(), self.find.case, self.find.in_sel) {
            // Typing finds as you go, from where the cursor is.
            self.find.hit = None;
            if !self.find.find.is_empty() {
                next = Some(true);
            } else {
                self.find.note.clear();
            }
        }
        if close {
            self.find.open = false;
            self.find.hit = None;
        } else if one {
            self.replace_one();
        } else if every {
            self.replace_all();
        } else if let Some(f) = next {
            self.find_next(f);
        }
    }

    /// The match outlined in the text, given where the editor drew it.
    pub(super) fn find_hit_chars(&self) -> Option<(usize, usize)> {
        if !self.find.open || !self.tabs.current().inline.is_empty() {
            return None;
        }
        let (a, b) = self.current_hit()?;
        let ca = self.text[..a].chars().count();
        Some((ca, ca + self.text[a..b].chars().count()))
    }

    /// Alt+Up / Alt+Down: move the selected lines (from the first to the
    /// last) one line up or down. One undo step.
    pub(super) fn move_lines(&mut self, up: bool) {
        let n = self.doc.lines.len();
        let (Some(&a), Some(&b)) = (self.sel.lines.iter().min(), self.sel.lines.iter().max()) else { return };
        if (up && a == 0) || (!up && b + 1 >= n) || b >= n {
            return;
        }
        let (lo, hi) = if up { (a - 1, b) } else { (a, b + 1) };
        let mut block: Vec<String> = (lo..=hi).map(|i| self.doc.lines[i].raw.trim_end().to_string()).collect();
        if up {
            block.rotate_left(1);
        } else {
            block.rotate_right(1);
        }
        let edits: Vec<TextEdit> = block.into_iter().enumerate().map(|(k, t)| TextEdit::replace(lo + k, t)).collect();
        let mut doc = self.doc.clone();
        doc.apply(&edits);
        self.commit_doc(doc, if up { "Move lines up" } else { "Move lines down" });
        let (na, nb) = if up { (a - 1, b - 1) } else { (a + 1, b + 1) };
        self.sel.lines = (na..=nb).collect();
        self.cursor_line = na;
        self.jump = Some((na, nb, true));
    }

    /// Sort the selected lines (or, with none or one selected, every line).
    pub(super) fn sort_lines(&mut self, by: SortBy) {
        let mut lines: Vec<usize> = self.sel.lines.iter().copied().collect();
        if lines.len() < 2 {
            lines = (0..self.doc.lines.len()).collect();
        }
        lines.sort_unstable();
        let edits = sorted(&self.doc, &lines, by);
        if edits.is_empty() {
            return self.set_status("Sort: already in order");
        }
        let mut doc = self.doc.clone();
        doc.apply(&edits);
        self.commit_doc(doc, "Sort");
        self.set_status(format!("Sorted: {} line(s) moved", edits.len()));
    }

    /// Put a new line after the cursor's line and the cursor at its end.
    pub(super) fn insert_new_line(&mut self, what: Insert) {
        let line = match what {
            Insert::History => {
                let who = self.settings.history_name().map_or(String::new(), |w| w + " ");
                format!("0 !HISTORY {} {who}", ldps_core::header_edit::today())
            }
            Insert::Keywords => "0 !KEYWORDS ".to_string(),
            Insert::Reference => "1 16 0 0 0 1 0 0 0 1 0 0 0 1 ".to_string(),
            Insert::Mirrored => "1 16 0 0 0 -1 0 0 0 1 0 0 0 1 ".to_string(),
        };
        let at = (self.cursor_line + 1).min(self.doc.lines.len());
        let b = line_byte(&self.text, at);
        let mut t = self.text.clone();
        if b == t.len() && !t.is_empty() && !t.ends_with('\n') {
            t.push('\n');
        }
        let b = b.min(t.len());
        t.insert_str(b, &format!("{line}\n"));
        self.commit(t, "Insert line");
        self.cursor_line = at;
        self.jump = Some((at, at, true));
        if self.tabs.current().inline.is_empty() {
            let (_, end) = line_char_range(&self.text, at);
            self.text_select = Some((end, end));
        }
    }
}

/// Paints an icon into the button's inner square: painter, area, colour,
/// faint colour.
type Icon = fn(&egui::Painter, egui::Rect, egui::Color32, egui::Color32);

/// The text bar's icons, drawn to match the 3D view header's.
mod icon {
    use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, pos2, vec2};
    use std::f32::consts::PI;

    fn arc(c: Pos2, r: f32, a0: f32, a1: f32) -> Vec<Pos2> {
        (0..=12).map(|k| a0 + (a1 - a0) * k as f32 / 12.0).map(|a| c + vec2(a.cos(), a.sin()) * r).collect()
    }

    fn head(p: &Painter, tip: Pos2, dir: egui::Vec2, fg: Color32) {
        let d = dir.normalized();
        let n = vec2(-d.y, d.x);
        p.add(Shape::convex_polygon(vec![tip, tip - d * 3.5 + n * 2.6, tip - d * 3.5 - n * 2.6], fg, Stroke::NONE));
    }

    fn turn(p: &Painter, r: Rect, fg: Color32, mirror: bool) {
        let m = |q: Pos2| if mirror { pos2(r.left() + r.right() - q.x, q.y) } else { q };
        let c = pos2(r.center().x + 1.0, r.center().y + 2.0);
        let pts: Vec<Pos2> = arc(c, 4.5, 0.0, -PI).into_iter().map(m).collect();
        let end = *pts.last().unwrap();
        p.add(Shape::line(pts, Stroke::new(1.5, fg)));
        p.line_segment([m(c + vec2(4.5, 0.0)), m(c + vec2(4.5, 3.5))], Stroke::new(1.5, fg));
        head(p, end + vec2(0.0, 2.5), vec2(0.0, 1.0), fg);
    }

    pub fn undo(p: &Painter, r: Rect, fg: Color32, _: Color32) {
        turn(p, r, fg, false);
    }

    pub fn redo(p: &Painter, r: Rect, fg: Color32, _: Color32) {
        turn(p, r, fg, true);
    }

    pub fn history(p: &Painter, r: Rect, fg: Color32, _: Color32) {
        let c = r.center();
        let s = Stroke::new(1.4, fg);
        p.circle_stroke(c, 5.5, s);
        p.line_segment([c, c + vec2(0.0, -3.5)], s);
        p.line_segment([c, c + vec2(2.6, 1.2)], s);
    }

    pub fn comment(p: &Painter, r: Rect, fg: Color32, _: Color32) {
        let s = Stroke::new(1.6, fg);
        for dx in [-2.5, 2.0] {
            let x = r.center().x + dx;
            p.line_segment([pos2(x - 2.0, r.bottom()), pos2(x + 2.0, r.top())], s);
        }
    }

    fn eye(p: &Painter, r: Rect, col: Color32) {
        let c = r.center();
        let n = 10;
        let lid = |sign: f32| -> Vec<Pos2> {
            (0..=n).map(|k| k as f32 / n as f32).map(|t| pos2(r.left() + t * r.width(), c.y + sign * 4.0 * (PI * t).sin())).collect()
        };
        let mut pts = lid(-1.0);
        pts.extend(lid(1.0).into_iter().rev().skip(1));
        p.add(Shape::closed_line(pts, Stroke::new(1.3, col)));
        p.circle_filled(c, 1.9, col);
    }

    pub fn show(p: &Painter, r: Rect, fg: Color32, _: Color32) {
        eye(p, r, fg);
    }

    pub fn hide(p: &Painter, r: Rect, fg: Color32, faint: Color32) {
        eye(p, r, faint);
        p.line_segment([r.left_bottom() + vec2(1.0, 0.0), r.right_top() - vec2(1.0, 0.0)], Stroke::new(1.6, fg));
    }

    pub fn only(p: &Painter, r: Rect, fg: Color32, faint: Color32) {
        let c = r.center();
        p.rect_filled(Rect::from_center_size(c, vec2(5.0, 5.0)), 1.0, fg);
        for dx in [-5.0, 5.0] {
            p.rect_stroke(
                Rect::from_center_size(c + vec2(dx, 0.0), vec2(2.5, 5.0)),
                0.5,
                Stroke::new(1.0, faint),
                egui::StrokeKind::Inside,
            );
        }
    }

    pub fn frame(p: &Painter, r: Rect, fg: Color32, faint: Color32) {
        let r = r.shrink(0.5);
        let s = Stroke::new(1.5, faint);
        for c in [r.left_top(), r.right_top(), r.left_bottom(), r.right_bottom()] {
            let to = r.center() - c;
            p.line_segment([c, c + vec2(3.5 * to.x.signum(), 0.0)], s);
            p.line_segment([c, c + vec2(0.0, 3.5 * to.y.signum())], s);
        }
        p.rect_filled(Rect::from_center_size(r.center(), vec2(5.0, 5.0)), 1.0, fg);
    }

    pub fn find(p: &Painter, r: Rect, fg: Color32, _: Color32) {
        let c = r.center() + vec2(-1.5, -1.5);
        let s = Stroke::new(1.6, fg);
        p.circle_stroke(c, 3.8, s);
        p.line_segment([c + vec2(2.8, 2.8), r.right_bottom()], Stroke::new(2.0, fg));
    }

    pub fn round(p: &Painter, r: Rect, fg: Color32, faint: Color32) {
        let f = Stroke::new(1.0, faint);
        let (x0, x1, y0, y1) = (r.left() + 2.5, r.right() - 2.5, r.top() + 2.5, r.bottom() - 2.5);
        for x in [x0, x1] {
            p.line_segment([pos2(x, r.top()), pos2(x, r.bottom())], f);
        }
        for y in [y0, y1] {
            p.line_segment([pos2(r.left(), y), pos2(r.right(), y)], f);
        }
        let from = r.center() + vec2(-0.5, -0.5);
        let to = pos2(x1, y1);
        p.circle_stroke(from, 1.6, Stroke::new(1.2, fg));
        p.line_segment([from + vec2(1.2, 1.2), to - vec2(1.0, 1.0)], Stroke::new(1.2, fg));
        p.circle_filled(to, 2.0, fg);
    }

    pub fn sort(p: &Painter, r: Rect, fg: Color32, _: Color32) {
        let s = Stroke::new(1.8, fg);
        for (k, w) in [(0.0, 4.0), (1.0, 7.5), (2.0, 11.0)] {
            let y = r.top() + 1.5 + k * 4.5;
            p.line_segment([pos2(r.left(), y), pos2(r.left() + w, y)], s);
        }
    }

    fn arrow(p: &Painter, r: Rect, fg: Color32, faint: Color32, up: bool) {
        let x = r.center().x;
        let (a, b) = if up { (r.bottom() - 1.0, r.top()) } else { (r.top() + 1.0, r.bottom()) };
        let y = if up { r.bottom() } else { r.top() };
        p.line_segment([pos2(r.left(), y), pos2(r.right(), y)], Stroke::new(1.2, faint));
        p.line_segment([pos2(x, a), pos2(x, b + if up { 3.0 } else { -3.0 })], Stroke::new(1.6, fg));
        head(p, pos2(x, b), vec2(0.0, if up { -1.0 } else { 1.0 }), fg);
    }

    pub fn up(p: &Painter, r: Rect, fg: Color32, faint: Color32) {
        arrow(p, r, fg, faint, true);
    }

    pub fn down(p: &Painter, r: Rect, fg: Color32, faint: Color32) {
        arrow(p, r, fg, faint, false);
    }

    pub fn flip(p: &Painter, r: Rect, fg: Color32, faint: Color32) {
        let x = r.center().x;
        p.add(Shape::convex_polygon(
            vec![pos2(r.left(), r.bottom()), pos2(x - 1.5, r.bottom()), pos2(x - 1.5, r.top())],
            faint,
            Stroke::NONE,
        ));
        p.add(Shape::closed_line(
            vec![pos2(r.right(), r.bottom()), pos2(x + 1.5, r.bottom()), pos2(x + 1.5, r.top())],
            Stroke::new(1.4, fg),
        ));
        p.add(Shape::dashed_line(&[pos2(x, r.top() - 1.0), pos2(x, r.bottom() + 1.0)], Stroke::new(1.0, fg), 2.0, 1.5));
    }

    pub fn inline(p: &Painter, r: Rect, fg: Color32, faint: Color32) {
        p.rect_stroke(r, 1.5, Stroke::new(1.0, faint), egui::StrokeKind::Inside);
        let s = Stroke::new(1.5, fg);
        for (k, w) in [(0.0, 6.0), (1.0, 4.0), (2.0, 6.0)] {
            let y = r.top() + 3.0 + k * 3.0;
            p.line_segment([pos2(r.left() + 2.5, y), pos2(r.left() + 2.5 + w, y)], s);
        }
    }

    pub fn split(p: &Painter, r: Rect, fg: Color32, _: Color32) {
        let r = r.shrink(0.5);
        p.rect_stroke(r, 0.0, Stroke::new(1.4, fg), egui::StrokeKind::Inside);
        p.line_segment([r.left_bottom(), r.right_top()], Stroke::new(1.4, fg));
    }

    pub fn to_quads(p: &Painter, r: Rect, fg: Color32, faint: Color32) {
        let r = r.shrink(0.5);
        p.add(Shape::dashed_line(&[r.left_bottom(), r.right_top()], Stroke::new(1.0, faint), 2.0, 1.5));
        p.rect_stroke(r, 0.0, Stroke::new(1.6, fg), egui::StrokeKind::Inside);
    }

    pub fn insert(p: &Painter, r: Rect, fg: Color32, faint: Color32) {
        let f = Stroke::new(1.2, faint);
        p.line_segment([pos2(r.left() + 4.0, r.top() + 1.0), pos2(r.right(), r.top() + 1.0)], f);
        p.line_segment([pos2(r.left() + 4.0, r.bottom() - 1.0), pos2(r.right(), r.bottom() - 1.0)], f);
        let s = Stroke::new(1.6, fg);
        let y = r.center().y;
        p.line_segment([pos2(r.left() + 4.5, y), pos2(r.right(), y)], s);
        let c = pos2(r.left() + 1.0, y);
        p.line_segment([c - vec2(2.2, 0.0), c + vec2(2.2, 0.0)], Stroke::new(1.4, fg));
        p.line_segment([c - vec2(0.0, 2.2), c + vec2(0.0, 2.2)], Stroke::new(1.4, fg));
    }

    fn chevron(p: &Painter, r: Rect, fg: Color32, up: bool) {
        let c = r.center();
        let d = if up { -2.0 } else { 2.0 };
        p.add(Shape::line(vec![c + vec2(-4.0, -d), c + vec2(0.0, d), c + vec2(4.0, -d)], Stroke::new(1.6, fg)));
    }

    pub fn prev(p: &Painter, r: Rect, fg: Color32, _: Color32) {
        chevron(p, r, fg, true);
    }

    pub fn next(p: &Painter, r: Rect, fg: Color32, _: Color32) {
        chevron(p, r, fg, false);
    }
}

/// What Insert puts in.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Insert {
    History,
    Keywords,
    Reference,
    Mirrored,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_with_and_without_case_within_a_range() {
        let t = "0 Name: a.DAT\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 b.dat\n";
        assert_eq!(find_all(t, "dat", false, 0..t.len()).len(), 2);
        assert_eq!(find_all(t, "dat", true, 0..t.len()).len(), 1);
        let second = line_byte(t, 1);
        assert_eq!(find_all(t, "dat", false, second..t.len()), vec![(t.len() - 4, t.len() - 1)]);
        assert!(find_all(t, "", false, 0..t.len()).is_empty());
    }

    #[test]
    fn sorting_moves_only_geometry_among_the_lines() {
        let doc = ldps_core::Document::parse("0 // top\n3 4 0 0 0 1 0 0 0 1 0\n2 24 0 0 0 1 0 0\n0 // keep\n3 1 0 0 0 1 0 0 0 1 0\n");
        let all: Vec<usize> = (0..5).collect();
        let mut d = doc.clone();
        d.apply(&sorted(&doc, &all, SortBy::Type));
        let raw: Vec<&str> = d.lines.iter().map(|l| l.raw.as_str()).collect();
        assert_eq!(raw, ["0 // top", "2 24 0 0 0 1 0 0", "3 1 0 0 0 1 0 0 0 1 0", "0 // keep", "3 4 0 0 0 1 0 0 0 1 0"]);
        let mut d = doc.clone();
        d.apply(&sorted(&doc, &all, SortBy::Colour));
        assert_eq!(d.lines[1].raw, "3 1 0 0 0 1 0 0 0 1 0");
        assert_eq!(d.lines[4].raw, "2 24 0 0 0 1 0 0");
    }
}
