//! The Problems panel: problems grouped by type, with Fix similar, Select
//! similar, Copy problem info, and a quick fix for the line at the cursor.

use super::App;
use super::tools::EditMode;
use crate::dock::Pane;
use crate::editor::Palette;
use eframe::egui;
use egui::{Color32, RichText};
use ldps_core::Severity;
use ldps_core::check::apply_fixes;
use ldps_core::model::Kind;
use ldps_core::round::Precision;
use ldps_core::problems::{self, Group};

/// One row of the panel: a group's header, or one problem.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Row {
    Group(usize),
    Issue(usize),
}

/// What a click in the panel asks for, done after drawing.
enum Ask {
    /// To this problem's line in the text and, if asked, in 3D.
    Jump(usize, bool),
    Fix(usize),
    FixSimilar(&'static str),
    SelectSimilar(&'static str),
    Copy(Vec<usize>),
    Fold(&'static str),
}

impl App {
    /// The problems to list, grouped by type, and the rows to draw: each
    /// group's header, then its problems unless the group is folded.
    pub(super) fn problem_groups(&mut self) -> (Vec<Group>, Vec<Row>) {
        let shown = self.problem_rows().0;
        let groups = problems::group_by_code(&self.issues, &shown);
        let mut rows = vec![];
        for (k, g) in groups.iter().enumerate() {
            rows.push(Row::Group(k));
            if !self.panes.problems_folded.contains(g.code) {
                rows.extend(g.issues.iter().map(|&i| Row::Issue(i)));
            }
        }
        (groups, rows)
    }

    /// Fix every problem of this type in the file, as one undo step. Fixes
    /// that touch the same line run in later rounds, as Fix all does.
    pub(super) fn fix_similar(&mut self, code: &str) {
        if self.refuse_in_review() {
            return;
        }
        if self.tabs.current().locked {
            self.set_status("This is a library file: choose Edit anyway above the text to change it");
            return;
        }
        if self.issues.iter().any(|i| i.code == code && i.is_precision_sum()) {
            return self.round_for_tracker();
        }
        let before = self.text.clone();
        let mut total = 0;
        for _ in 0..5 {
            let mut doc = self.doc.clone();
            let issues = self.issues.clone();
            let n = apply_fixes(&mut doc, &issues, |i| i.code == code);
            if n == 0 {
                break;
            }
            total += n;
            self.text = doc.to_text();
            self.rebuild();
        }
        if self.text != before {
            self.history.record(&before, &format!("Fix similar ({code})"));
            self.last_text = self.text.clone();
        }
        self.set_status(format!("Fix similar ({code}): {total} fix(es) applied"));
    }

    /// Round the whole file to the final decimals, and never to more than the
    /// Parts Tracker takes.
    pub(super) fn round_for_tracker(&mut self) {
        let p = self.config.precision;
        self.round_all(Precision { coords: p.coords.min(5), matrix: p.matrix.min(5) });
    }

    /// Select the lines of every problem of this type, in the text and in
    /// the 3D view.
    pub(super) fn select_similar_problems(&mut self, code: &str) {
        let mut lines = problems::lines_of(&self.issues, &problems::similar(&self.issues, code));
        if let Some(f) = self.issues.iter().find(|i| i.code == code && i.is_precision_sum()).and_then(|i| i.fix.as_ref()) {
            lines = f.edits.iter().map(|e| e.line).collect();
        }
        if lines.is_empty() {
            self.set_status(format!("{code}: no lines to select (the problem is about the whole file)"));
            return;
        }
        self.tools.mode = EditMode::Primitives;
        self.sel.verts.clear();
        self.sel.lines = lines.iter().copied().collect();
        self.jump = Some((lines[0], lines[0], false));
        self.set_status(format!("Selected {} line(s) with {code}", lines.len()));
    }

    /// The points of what a line draws, for a subfile of all in it.
    fn drawn_points(&self, line: usize) -> Vec<[f64; 3]> {
        let source = line as u32;
        match self.doc.lines.get(line).map(|l| &l.kind) {
            Some(Kind::Ref(r)) => {
                let pts: Vec<_> = self.mesh.tris.iter().filter(|t| t.source == source).flat_map(|t| t.p).collect();
                // Its place when the file is not found or draws no faces.
                if pts.is_empty() { vec![r.pos.f()] } else { pts }
            }
            Some(k) => k.vertices().iter().map(|v| v.f()).collect(),
            None => vec![],
        }
    }

    /// Frame these points, with `room` (a part of their size) round them, and
    /// never so close that the place is lost.
    fn frame_points(&mut self, pts: &[[f64; 3]], room: f64) {
        let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
        for p in pts {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        for k in 0..3 {
            let more = ((hi[k] - lo[k]) * room).max(2.0);
            lo[k] -= more;
            hi[k] += more;
        }
        self.viewport.frame_box(lo, hi);
    }

    /// Frame what is selected, or the line at the text cursor. False if that
    /// draws nothing.
    pub(super) fn frame_chosen(&mut self) -> bool {
        let pts: Vec<[f64; 3]> = if self.sel.verts.is_empty() && self.sel.inner.is_empty() {
            let lines: Vec<usize> = if self.sel.lines.is_empty() { vec![self.cursor_line] } else { self.sel.lines.iter().copied().collect() };
            lines.iter().flat_map(|&l| self.drawn_points(l)).collect()
        } else {
            self.selection_box().map_or(vec![], |(lo, hi)| vec![lo, hi])
        };
        if pts.is_empty() {
            self.set_status("The selected text draws nothing to frame in 3D");
            return false;
        }
        self.frame_points(&pts, 0.05);
        true
    }

    /// Frame a line in the 3D view, with some of the part around it.
    pub(super) fn frame_problem(&mut self, line: usize) {
        let mut pts = self.drawn_points(line);
        // Closer in on a part of a face that is wrong.
        let area = self.panes.problem.as_ref().map(|s| &s.pin.area).filter(|a| a.len() > 2);
        let close = area.is_some();
        if let Some(a) = area {
            pts = a.clone();
        }
        if pts.is_empty() {
            self.set_status(format!("Line {} draws nothing to frame in 3D", line + 1));
            return;
        }
        self.frame_points(&pts, if close { 0.5 } else { 0.05 });
        self.panes.show.push(Pane::View3D);
    }

    /// These problems as text, for the clipboard.
    pub(super) fn problem_info(&self, which: &[usize]) -> String {
        problems::describe_all(&self.doc, &self.issues, which)
    }

    /// Apply the fix of the worst fixable problem on the line at the text
    /// cursor (or the first selected line, from the 3D view).
    pub(super) fn quick_fix(&mut self) {
        let line = if self.sel.lines.contains(&self.cursor_line) || self.sel.lines.is_empty() {
            self.cursor_line
        } else {
            *self.sel.lines.iter().next().unwrap()
        };
        let Some(i) = problems::quick_fix_at(&self.issues, line) else {
            self.set_status(format!("Quick fix: nothing to fix on line {}", line + 1));
            return;
        };
        let issue = self.issues[i].clone();
        let label = issue.fix.as_ref().map_or("Fix".to_string(), |f| f.label.clone());
        self.apply_doc_change(|d| apply_fixes(d, std::slice::from_ref(&issue), |_| true), &label);
    }

    pub(super) fn problems_pane(&mut self, ui: &mut egui::Ui) {
        let p = Palette::new(ui.visuals().dark_mode);
        // Review mode shows the problems but offers no fixes.
        let review = self.reviewing();
        let (_, _, only_sel, of_sel) = self.problem_rows();
        let (groups, rows) = self.problem_groups();
        let errors = self.issues.iter().filter(|i| i.severity == Severity::Error).count();
        let warnings = self.issues.iter().filter(|i| i.severity == Severity::Warning).count();
        let infos = self.issues.len() - errors - warnings;
        let colour = |s: Severity| match s {
            Severity::Error => p.error,
            Severity::Warning => p.warning,
            Severity::Info => Color32::GRAY,
        };
        let mut ask: Option<Ask> = None;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("{errors} errors")).color(if errors > 0 { p.error } else { Color32::GRAY }));
            ui.label(RichText::new(format!("{warnings} warnings")).color(if warnings > 0 { p.warning } else { Color32::GRAY }));
            if ui.checkbox(&mut self.settings.show_info_issues, format!("{infos} info")).changed() {
                let _ = self.settings.save();
            }
            ui.separator();
            let tip = "Only the problems on the selected lines and vertices, when some are selected";
            ui.checkbox(&mut self.panes.problems_selected, format!("Selected ({of_sel})")).on_hover_text(tip);
            let tip = "A click on a problem also brings its line into the middle of the 3D view";
            if ui.checkbox(&mut self.settings.frame_problems, "Frame in 3D").on_hover_text(tip).changed() {
                let _ = self.settings.save();
            }
            if !self.mesh.missing.is_empty() {
                ui.label(RichText::new(format!("Missing: {}", self.mesh.missing.join(", "))).color(p.error));
            }
            let (mut fix_all, mut round, mut fold, mut unfold, mut copy) = (false, false, false, false, false);
            super::viewheader::more_menu(ui, |ui| {
                fix_all = ui.add_enabled(!review, egui::Button::new("Fix all")).on_hover_text("Apply every automatic fix").clicked();
                round = ui.add_enabled(!review, egui::Button::new("Round all numbers")).clicked();
                ui.separator();
                fold = ui.button("Fold all groups").clicked();
                unfold = ui.button("Unfold all groups").clicked();
                copy = ui.button("Copy all problem info").on_hover_text("Every problem listed, as text").clicked();
                if fix_all || round || fold || unfold || copy {
                    ui.close();
                }
            });
            if fix_all {
                self.queue(crate::actions::Action::FixAll);
            }
            if round {
                self.queue(crate::actions::Action::RoundAll);
            }
            if fold {
                self.panes.problems_folded.extend(groups.iter().map(|g| g.code));
            }
            if unfold {
                self.panes.problems_folded.clear();
            }
            if copy {
                ask = Some(Ask::Copy(groups.iter().flat_map(|g| g.issues.iter().copied()).collect()));
            }
        });
        ui.separator();
        if rows.is_empty() {
            ui.label(RichText::new(if only_sel { "No problems in the selection." } else { "No problems found." }).weak());
        }
        let mut set = |a: Ask| ask = Some(a);
        let w = ui.available_width();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, 18.0, rows.len(), |ui, range| {
            ui.set_max_width(w);
            for k in range {
                match rows[k] {
                    Row::Group(g) => {
                        let g = &groups[g];
                        let folded = self.panes.problems_folded.contains(g.code);
                        let all_of_type = problems::similar(&self.issues, g.code).len();
                        ui.horizontal(|ui| {
                            let arrow = if folded { "⏵" } else { "⏷" };
                            let fix = (g.fixable > 0 && !review).then(|| format!("Fix {}", g.fixable));
                            let room = button_width(ui, "Select") + fix.as_ref().map_or(0.0, |f| button_width(ui, f));
                            let text = RichText::new(format!("{arrow} {}  {}", g.code, g.issues.len())).color(colour(g.severity)).strong();
                            let head = short_label(ui, text, room)
                                .on_hover_text(if folded { "Unfold" } else { "Fold" });
                            if head.clicked() {
                                set(Ask::Fold(g.code));
                            }
                            head.context_menu(|ui| group_menu(ui, g.code, g.fixable > 0 && !review, all_of_type, &g.issues, &mut set));
                            if let Some(fix) = fix
                                && ui
                                    .small_button(fix)
                                    .on_hover_text("Fix similar: fix every problem of this type")
                                    .clicked()
                            {
                                set(Ask::FixSimilar(g.code));
                            }
                            if ui
                                .small_button("Select")
                                .on_hover_text("Select similar: select the lines of every problem of this type")
                                .clicked()
                            {
                                set(Ask::SelectSimilar(g.code));
                            }
                        });
                    }
                    Row::Issue(idx) => {
                        let is = &self.issues[idx];
                        let all_of_type = problems::similar(&self.issues, is.code).len();
                        ui.horizontal(|ui| {
                            ui.add_space(14.0);
                            ui.label(RichText::new(problems::severity_word(is.severity)).color(colour(is.severity)).monospace());
                            let loc = is.line.map_or("file".to_string(), |l| format!("line {}", l + 1));
                            let room = is.fix.as_ref().filter(|_| !review).map_or(0.0, |f| button_width(ui, &f.label).min(ui.available_width() * 0.6));
                            let text = format!("{loc}: {}", is.message);
                            let link = short_label(ui, RichText::new(&text).color(ui.visuals().hyperlink_color), room)
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .on_hover_text(format!("{text}\n[{}] Right-click for more", is.code));
                            if link.clicked()
                                && is.line.is_some()
                            {
                                set(Ask::Jump(idx, self.settings.frame_problems));
                            }
                            link.context_menu(|ui| {
                                if !review
                                    && let Some(f) = &is.fix
                                    && ui.button(&f.label).clicked()
                                {
                                    set(Ask::Fix(idx));
                                    ui.close();
                                }
                                if is.line.is_some()
                                    && ui.button("Frame in 3D").on_hover_text("Bring its line into the middle of the 3D view").clicked()
                                {
                                    set(Ask::Jump(idx, true));
                                    ui.close();
                                }
                                if ui.button("Copy problem info").clicked() {
                                    set(Ask::Copy(vec![idx]));
                                    ui.close();
                                }
                                ui.separator();
                                group_menu(
                                    ui,
                                    is.code,
                                    !review && self.issues.iter().any(|i| i.code == is.code && i.fix.is_some()),
                                    all_of_type,
                                    &[],
                                    &mut set,
                                );
                            });
                            if !review
                                && let Some(f) = &is.fix
                                && ui.add(egui::Button::new(&f.label).small().truncate()).on_hover_text(&f.label).clicked()
                            {
                                set(Ask::Fix(idx));
                            }
                        });
                    }
                }
            }
        });
        match ask {
            None => {}
            Some(Ask::Jump(idx, frame)) => {
                let Some(l) = self.issues[idx].line else { return };
                self.show_problem(idx);
                self.jump = Some((l, l, true));
                self.panes.show.push(Pane::Text);
                if frame {
                    self.frame_problem(l);
                    self.face_problem(ui.input(|i| i.time));
                }
            }
            Some(Ask::Fix(idx)) => {
                let issue = self.issues[idx].clone();
                if issue.is_precision_sum() {
                    return self.round_for_tracker();
                }
                self.apply_doc_change(|d| apply_fixes(d, std::slice::from_ref(&issue), |_| true), "Fix");
            }
            Some(Ask::FixSimilar(code)) => self.fix_similar(code),
            Some(Ask::SelectSimilar(code)) => self.select_similar_problems(code),
            Some(Ask::Copy(which)) => {
                let n = which.len();
                ui.ctx().copy_text(self.problem_info(&which));
                self.set_status(format!("Copied {n} problem(s)"));
            }
            Some(Ask::Fold(code)) if !self.panes.problems_folded.remove(code) => {
                self.panes.problems_folded.insert(code);
            }
            Some(Ask::Fold(_)) => {}
        }
    }
}

/// The room a small button takes in a row, with the space before it.
fn button_width(ui: &egui::Ui, text: &str) -> f32 {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let w = ui.painter().layout_no_wrap(text.to_string(), font, Color32::GRAY).size().x;
    w + 2.0 * ui.spacing().button_padding.x + ui.spacing().item_spacing.x
}

/// A text to click, cut short to leave `room` for the buttons after it.
fn short_label(ui: &mut egui::Ui, text: RichText, room: f32) -> egui::Response {
    let w = (ui.available_width() - room).max(30.0);
    ui.scope(|ui| {
        ui.set_max_width(w);
        ui.add(egui::Label::new(text).truncate().sense(egui::Sense::click()))
    })
    .inner
}

/// The type-wide part of a right-click menu: Fix similar, Select similar,
/// and (on a group) Copy problem info for the group.
fn group_menu(ui: &mut egui::Ui, code: &'static str, fixable: bool, n: usize, group: &[usize], set: &mut impl FnMut(Ask)) {
    if ui.add_enabled(fixable, egui::Button::new(format!("Fix similar ({n} {code})"))).clicked() {
        set(Ask::FixSimilar(code));
        ui.close();
    }
    if ui.button(format!("Select similar ({n} {code})")).clicked() {
        set(Ask::SelectSimilar(code));
        ui.close();
    }
    if !group.is_empty() && ui.button("Copy problem info").clicked() {
        set(Ask::Copy(group.to_vec()));
        ui.close();
    }
}
