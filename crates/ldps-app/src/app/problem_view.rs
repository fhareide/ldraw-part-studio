//! The clicked problem in the 3D view: the lines it is about, the spot that is
//! wrong, and a card that says what to do.

use super::App;
use super::tools::SELECTED;
use crate::viewport::{ViewResult, project};
use eframe::egui;
use egui::{Color32, Pos2, RichText, Stroke};
use glam::DVec3;
use ldps_core::check::{Issue, apply_fixes};
use ldps_core::edit::{delete_lines, with_inverts};
use ldps_core::mesh::ray_triangle;
use ldps_core::model::Kind;
use ldps_core::pinpoint::{Pinpoint, pinpoint};

const OTHER: Color32 = Color32::from_rgb(70, 170, 255);
const WRONG: Color32 = Color32::from_rgb(255, 60, 60);

/// The problem shown in the 3D view, until it is fixed or closed.
pub(super) struct ShownProblem {
    issue: Issue,
    pub(super) pin: Pinpoint,
    /// Its line's text and that of the other line, to know them again.
    text: [Option<String>; 2],
    /// The file it is in.
    file: (usize, Option<std::path::PathBuf>),
    version: u64,
}

impl App {
    fn line_texts(&self, is: &Issue) -> [Option<String>; 2] {
        [is.line, is.other].map(|l| l.and_then(|l| self.text.lines().nth(l)).map(str::to_string))
    }

    /// Show this problem in the 3D view, if there is something to point at.
    pub(super) fn show_problem(&mut self, idx: usize) {
        let Some(issue) = self.issues.get(idx).cloned() else { return };
        let pin = pinpoint(&self.doc, &issue, &self.config);
        self.panes.problem = (!pin.advice.is_empty() && !pin.line.is_empty()).then(|| ShownProblem {
            text: self.line_texts(&issue),
            pin,
            issue,
            file: (self.tabs.active, self.path.clone()),
            version: self.version,
        });
    }

    /// After a change to the file: the same problem again, or none if it is
    /// solved.
    pub(super) fn follow_problem(&mut self) {
        let Some(s) = &self.panes.problem else { return };
        if s.file != (self.tabs.active, self.path.clone()) {
            self.panes.problem = None;
            return;
        }
        if s.version == self.version {
            return;
        }
        // Its line, which may have moved, or changed where it was.
        let same = |i: &&Issue| i.code == s.issue.code;
        let found = self
            .issues
            .iter()
            .filter(same)
            .find(|i| self.line_texts(i) == s.text)
            .or_else(|| self.issues.iter().filter(same).find(|i| i.line == s.issue.line));
        self.panes.problem = found.cloned().map(|issue| ShownProblem {
            pin: pinpoint(&self.doc, &issue, &self.config),
            text: self.line_texts(&issue),
            issue,
            file: (self.tabs.active, self.path.clone()),
            version: self.version,
        });
    }

    /// Turn the view to where the shown problem can be seen, if it is seen
    /// edge-on or something is in front of it.
    pub(super) fn face_problem(&mut self, now: f64) {
        let Some(s) = &self.panes.problem else { return };
        let spot = s.pin.spot();
        let mid = spot.iter().map(|p| DVec3::from(*p)).sum::<DVec3>() / spot.len().max(1) as f64;
        let normal = s.pin.normal.map(DVec3::from);
        let along = s.pin.line.first().filter(|_| normal.is_none()).map(|[a, b]| DVec3::from(*b) - DVec3::from(*a));
        self.face_spot(mid, normal, along, now);
    }

    /// The same for the one face or line selected; more of them, or a subfile,
    /// have no one side to look at.
    pub(super) fn face_chosen(&mut self, now: f64) {
        if !self.sel.verts.is_empty() || !self.sel.inner.is_empty() || self.sel.lines.len() > 1 {
            return;
        }
        let line = self.sel.lines.first().copied().unwrap_or(self.cursor_line);
        let Some(kind) = self.doc.lines.get(line).map(|l| &l.kind) else { return };
        let v: Vec<DVec3> = kind.vertices().iter().map(|v| v.f().into()).collect();
        let (n, normal, along) = match kind {
            Kind::Line(_) | Kind::Cond(_) => (2, None, Some(v[1] - v[0])),
            Kind::Tri(_) => (3, (v[1] - v[0]).cross(v[2] - v[0]).try_normalize(), None),
            Kind::Quad(_) => (4, (v[2] - v[0]).cross(v[3] - v[1]).try_normalize(), None),
            _ => return,
        };
        self.face_spot(v[..n].iter().sum::<DVec3>() / n as f64, normal, along, now);
    }

    /// Turn the view so that `mid` can be seen, if something is in front of it
    /// or its face (`normal`) or line (`along`) is seen end-on.
    fn face_spot(&mut self, mid: DVec3, normal: Option<DVec3>, along: Option<DVec3>, now: f64) {
        let along = along.and_then(DVec3::try_normalize);
        let model = self.viewport.model;
        let inv = model.inverse();
        // As far as the camera is, in the part's own size.
        let far = inv.transform_vector3(self.viewport.camera.dir() * self.viewport.camera.distance).length();
        let clear = |d: DVec3| {
            let from = mid + d * (far * 1e-4).max(0.01);
            !self.mesh.tris.iter().any(|t| ray_triangle(from.into(), d.into(), &t.p).is_some_and(|k| k < far))
        };
        let square = |d: DVec3| normal.is_none_or(|n| n.dot(d).abs() > 0.35) && along.is_none_or(|a| a.dot(d).abs() < 0.9);
        let present = inv.transform_vector3(self.viewport.camera.dir()).normalize();
        if square(present) && clear(present) {
            return;
        }
        let mut ways: Vec<DVec3> = vec![];
        for x in -2..=2 {
            for y in -2..=2 {
                for z in -2..=2 {
                    if let Some(d) = DVec3::new(x as f64, y as f64, z as f64).try_normalize() {
                        ways.push(d);
                    }
                }
            }
        }
        ways.extend(normal.into_iter().flat_map(|n| [n, -n]));
        ways.retain(|d| square(*d));
        ways.sort_by(|a, b| b.dot(present).total_cmp(&a.dot(present)));
        // Nothing sees it: at least not edge-on.
        let way = ways.iter().copied().find(|d| clear(*d)).or_else(|| (!square(present)).then(|| ways.first().copied()).flatten());
        if let Some(d) = way {
            self.viewport.look_along(model.transform_vector3(d), now);
        }
    }

    /// The shown problem's outlines and its wrong spot, over everything.
    pub(super) fn draw_problem(&self, painter: &egui::Painter, v: &ViewResult) {
        let Some(s) = &self.panes.problem else { return };
        let at = |p: &[f64; 3]| -> Option<Pos2> { project(&v.view_proj, v.rect, *p) };
        let line = |[a, b]: &[[f64; 3]; 2], w: f32, c: Color32| {
            if let (Some(a), Some(b)) = (at(a), at(b)) {
                // Dark below, to stand out on any colour.
                painter.line_segment([a, b], Stroke::new(w + 2.5, Color32::from_black_alpha(150)));
                painter.line_segment([a, b], Stroke::new(w, c));
            }
        };
        for e in &s.pin.other {
            line(e, 4.0, OTHER);
        }
        for e in &s.pin.line {
            line(e, 2.0, SELECTED);
        }
        for e in &s.pin.cuts {
            line(e, 2.5, WRONG);
        }
        let ring = |p: Pos2| {
            painter.circle_stroke(p, 9.0, Stroke::new(4.5, Color32::from_black_alpha(150)));
            painter.circle_stroke(p, 9.0, Stroke::new(2.0, WRONG));
            painter.circle_filled(p, 3.0, WRONG);
        };
        let area: Option<Vec<Pos2>> = s.pin.area.iter().map(at).collect();
        if let Some(area) = area.filter(|a| a.len() > 2) {
            let b = egui::Rect::from_points(&area);
            painter.add(egui::Shape::convex_polygon(area, WRONG.gamma_multiply(0.45), Stroke::new(2.0, WRONG)));
            // Too small to notice.
            if b.width().max(b.height()) < 16.0 {
                ring(b.center());
            }
        }
        for p in s.pin.points.iter().filter_map(at) {
            ring(p);
        }
    }

    /// What the shown problem is, which colour is what, and what to do.
    pub(super) fn problem_card(&mut self, ui: &egui::Ui, view: egui::Rect) {
        self.follow_problem();
        let Some(s) = &self.panes.problem else { return };
        let is = s.issue.clone();
        let Some(line) = is.line else { return };
        let pin = s.pin.clone();
        let can_edit = !self.reviewing() && !self.tabs.current().locked;
        let (mut close, mut fix, mut delete, mut go) = (false, false, None, None);
        let width = (view.width() - 40.0).clamp(200.0, 420.0);
        egui::Area::new(egui::Id::unique("ldps-problem-card"))
            .pivot(egui::Align2::RIGHT_BOTTOM)
            .fixed_pos(view.right_bottom() + egui::vec2(-10.0, -10.0))
            .constrain_to(view)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(width);
                    ui.horizontal(|ui| {
                        let room = ui.available_width() - 28.0;
                        ui.scope(|ui| {
                            ui.set_max_width(room);
                            ui.add(egui::Label::new(RichText::new(format!("Line {}: {}", line + 1, is.message)).strong()).truncate());
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            close = ui.add(egui::Button::new("🗙").frame(false)).on_hover_text("Close (Esc)").clicked();
                        });
                    });
                    if let Some(o) = is.other {
                        ui.horizontal_wrapped(|ui| {
                            for (l, c) in [(line, SELECTED), (o, OTHER)] {
                                let text = RichText::new(format!("■ line {}", l + 1)).color(c);
                                if ui.add(egui::Label::new(text).sense(egui::Sense::click())).on_hover_text("Go to this line").clicked() {
                                    go = Some(l);
                                }
                            }
                            if !pin.area.is_empty() {
                                ui.label(RichText::new("■ drawn twice").color(WRONG));
                            }
                        });
                    }
                    ui.add(egui::Label::new(RichText::new(&pin.advice).color(ui.visuals().widgets.active.text_color())).wrap());
                    if can_edit {
                        ui.horizontal_wrapped(|ui| {
                            if let Some(f) = &is.fix {
                                fix = ui.button(&f.label).clicked();
                            } else if let Some(o) = is.other {
                                for l in [line, o] {
                                    if ui.button(format!("Delete line {}", l + 1)).clicked() {
                                        delete = Some(l);
                                    }
                                }
                            }
                        });
                    }
                });
            });
        if let Some(l) = go {
            self.jump = Some((l, l, true));
        }
        if fix {
            self.apply_doc_change(|d| apply_fixes(d, std::slice::from_ref(&is), |_| true), "Fix");
        }
        if let Some(l) = delete {
            self.apply_doc_change(
                |d| {
                    let edits = delete_lines(&with_inverts(d, &[l].into()));
                    d.apply(&edits);
                    1
                },
                "Delete overlapping face",
            );
        }
        if close {
            self.panes.problem = None;
        }
    }
}
