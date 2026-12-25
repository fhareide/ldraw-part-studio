//! The building tools from `ldps_core::construct` (LDPE's Isecalc, Ytruder,
//! PathTruder, Lines2Pattern, SymSplitter and friends), their options in the
//! Geometry tools panel, and measuring.

use super::App;
use crate::actions::Action;
use eframe::egui;
use ldps_core::construct::{self, YtruderMode, YtruderOptions};
use ldps_core::model::{Kind, TextEdit};
use ldps_core::tools::{EdgerOptions, Surroundings, ToolResult};
use std::collections::BTreeSet;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum YMode {
    Distance,
    ToPlane,
    Mirror,
}

pub struct BuildState {
    pub y_axis: usize,
    pub y_mode: YMode,
    pub y_value: f64,
    /// Add edge and conditional lines to new faces with the edger.
    pub edges: bool,
    pub profile: BTreeSet<usize>,
    pub path: BTreeSet<usize>,
    pub pattern_colour: String,
    pub pattern_quads: bool,
    pub reduce_flat_deg: f64,
    pub sym_axis: usize,
    pub sym_at: f64,
    /// The mirror plane goes through the middle of the part (its bounds
    /// along the axis), rather than at `sym_at`.
    pub sym_middle: bool,
    /// Pair lines whose mirror images miss by up to this much (LDU).
    pub sym_near: f64,
}

impl Default for BuildState {
    fn default() -> Self {
        BuildState {
            y_axis: 1,
            y_mode: YMode::Distance,
            y_value: -4.0,
            edges: true,
            profile: BTreeSet::new(),
            path: BTreeSet::new(),
            pattern_colour: "16".into(),
            pattern_quads: true,
            reduce_flat_deg: 0.5,
            sym_axis: 0,
            sym_at: 0.0,
            sym_middle: true,
            sym_near: 0.05,
        }
    }
}

fn axis_picker(ui: &mut egui::Ui, axis: &mut usize) {
    for (k, n) in ["X", "Y", "Z"].iter().enumerate() {
        ui.selectable_value(axis, k, *n);
    }
}

impl App {
    fn apply_result(&mut self, label: &str, r: ToolResult) {
        if !r.edits.is_empty() {
            self.commit_edits(&r.edits, label);
        }
        self.status = r.summary;
    }

    fn need_selection(&mut self, what: &str) -> Option<BTreeSet<usize>> {
        let lines = self.target_lines();
        if lines.is_empty() {
            self.status = format!("{what}: select lines first");
            None
        } else {
            Some(lines)
        }
    }

    fn edges(&self) -> Option<EdgerOptions> {
        self.geo.build.edges.then_some(self.edger_options())
    }

    pub(super) fn run_construct(&mut self, a: Action) {
        let p = self.config.precision;
        match a {
            Action::Isecalc => {
                // Selected faces inside subfiles count as faces of the file here.
                let mut doc = self.doc.clone();
                let mut sel = self.target_lines();
                let mut last = sel.last().copied();
                for (line, faces) in self.inner_selected() {
                    last = last.max(Some(line));
                    let n = doc.lines.len();
                    doc.lines.extend(faces);
                    sel.extend(n..doc.lines.len());
                }
                if sel.is_empty() {
                    self.need_selection("Isecalc");
                } else {
                    let (_, _, faces) = self.surroundings();
                    let (_, lines) = self.tjunction_around();
                    let mut r = construct::isecalc(&doc, &sel, Surroundings { lines: &lines, conds: &[], faces: &faces }, p);
                    for e in &mut r.edits {
                        e.line = last.map_or(self.doc.lines.len(), |l| l + 1).min(self.doc.lines.len());
                    }
                    self.apply_result("Isecalc", r);
                }
            }
            Action::Ytruder => {
                if let Some(sel) = self.need_selection("Ytruder") {
                    let b = &self.geo.build;
                    let mode = match b.y_mode {
                        YMode::Distance => YtruderMode::Distance(b.y_value),
                        YMode::ToPlane => YtruderMode::ToPlane(b.y_value),
                        YMode::Mirror => YtruderMode::Mirror(b.y_value),
                    };
                    let opts = YtruderOptions { axis: b.y_axis, mode, edges: self.edges() };
                    let r = construct::ytruder(&self.doc, &sel, opts, p);
                    self.apply_result("Ytruder", r);
                }
            }
            Action::PathTruder => {
                let b = &self.geo.build;
                if b.profile.is_empty() || b.path.is_empty() {
                    self.dock.show(crate::dock::Pane::Tools);
                    self.status = "PathTruder: set the profile and the path first (Geometry tools panel)".into();
                    return;
                }
                match construct::pathtruder(&self.doc, &b.profile, &b.path, self.edges(), p) {
                    Ok(r) => self.apply_result("PathTruder", r),
                    Err(e) => self.status = format!("PathTruder: {e}"),
                }
            }
            Action::Lines2Pattern => {
                if let Some(sel) = self.need_selection("Lines2Pattern") {
                    let b = &self.geo.build;
                    match construct::lines_to_pattern(&self.doc, &sel, b.pattern_colour.trim(), b.pattern_quads) {
                        Ok(r) => self.apply_result("Lines2Pattern", r),
                        Err(e) => self.status = format!("Lines2Pattern: {e}"),
                    }
                }
            }
            Action::MeshReducer => {
                let scope = if self.geo.selection_only { self.need_selection("Mesh reducer") } else { None };
                if self.geo.selection_only && scope.is_none() {
                    return;
                }
                let r = construct::reduce_mesh(&self.doc, scope.as_ref(), self.geo.build.reduce_flat_deg);
                self.apply_result("Mesh reducer", r);
            }
            Action::SplitQuads => {
                if let Some(sel) = self.need_selection("Split quads") {
                    let r = construct::split_quads(&self.doc, &sel);
                    self.apply_result("Split quads", r);
                }
            }
            Action::InlineSubfile => self.inline_selected(),
            Action::MakeSubfile => self.make_subfile(),
            Action::SymmetrySplit => self.symmetry_split(),
            Action::Measure => self.measure(),
            _ => {}
        }
    }

    /// Replace the selected type 1 lines with what their files draw.
    fn inline_selected(&mut self) {
        let refs: Vec<usize> =
            self.sel.lines.iter().copied().filter(|&i| matches!(self.doc.lines.get(i).map(|l| &l.kind), Some(Kind::Ref(_)))).collect();
        if refs.is_empty() {
            self.status = "Inline: select subfile lines (type 1)".into();
            return;
        }
        let p = self.config.precision;
        let mut edits = vec![];
        let mut missing = vec![];
        let mut count = 0;
        for &i in refs.iter().rev() {
            let l = &self.doc.lines[i];
            let Kind::Ref(r) = &l.kind else { continue };
            let Some(sub) = self.subfile_document(&r.file) else {
                missing.push(r.file.clone());
                continue;
            };
            let inverted = i > 0 && matches!(self.doc.lines[i - 1].kind.meta(), Some(("BFC", rest)) if rest.contains("INVERTNEXT"));
            let lines = construct::inline_lines(r, &l.colour_raw, inverted, &sub, p);
            count += lines.len();
            if inverted {
                edits.push(TextEdit { line: i - 1, remove: 2, insert: lines });
            } else {
                edits.push(TextEdit { line: i, remove: 1, insert: lines });
            }
        }
        if !edits.is_empty() {
            self.commit_edits(&edits, "Inline");
        }
        self.status = if missing.is_empty() {
            format!("Inlined {} subfile(s) as {count} line(s)", refs.len())
        } else {
            format!("Inlined {} subfile(s); not found: {}", refs.len() - missing.len(), missing.join(", "))
        };
    }

    fn author(&self) -> (String, String) {
        (self.settings.author_line(), self.settings.default_license.clone())
    }

    /// Move the selected geometry into a new subpart and open it in a tab,
    /// drawn inside the part.
    fn make_subfile(&mut self) {
        let Some(sel) = self.need_selection("New subfile") else { return };
        let Some((name, path)) = self.free_subpart_name() else {
            self.status = "New subfile: save the part first, so the subpart has a folder to go in".into();
            return;
        };
        let (lines, edits) = construct::extract_subfile(&self.doc, &sel, &name);
        let first = *sel.iter().next().unwrap() as u32;
        let (author, license) = self.author();
        let title = self.doc_title();
        let text = construct::subfile_text(&name, &title, &author, &license, &lines);
        self.commit_edits(&edits, "Move to subfile");
        let n = lines.len();
        self.new_subfile_tab_behind(&name, path, text, Some(first));
        self.status = format!("Moved {n} line(s) to {name}: save it with Save all");
    }

    /// The part's title, for a subpart's description.
    fn doc_title(&self) -> String {
        self.doc
            .lines
            .iter()
            .find_map(|l| match &l.kind {
                Kind::Comment(t) if !t.is_empty() => Some(t.trim_start_matches('~').to_string()),
                _ => None,
            })
            .unwrap_or_else(|| "Subpart".into())
    }

    fn symmetry_split(&mut self) {
        let Some((name, path)) = self.free_subpart_name() else {
            self.status = "Symmetry split: save the part first, so the subpart has a folder to go in".into();
            return;
        };
        let axis = self.geo.build.sym_axis;
        let at = if self.geo.build.sym_middle {
            match self.part_middle(axis) {
                Some(m) => m,
                None => {
                    self.status = "Symmetry split: the part has no geometry".into();
                    return;
                }
            }
        } else {
            self.geo.build.sym_at
        };
        // Cut what crosses the plane first, so the halves meet there and
        // pair up instead of a face lying across both.
        let mut doc = self.doc.clone();
        let cut = ldps_core::tools::slice(&doc, None, ldps_core::tools::Plane::axis(axis, at), self.config.precision);
        doc.apply(&cut.edits);
        let s = construct::symmetry_split(&doc, axis, at, &name, self.geo.build.sym_near);
        if s.half.is_empty() {
            self.status = format!("Symmetry split: no mirrored pairs of lines found across {} = {at}", ["X", "Y", "Z"][axis]);
            return;
        }
        let first = s.edits.last().map(|e| e.line as u32);
        let (author, license) = self.author();
        let text = construct::subfile_text(&name, &self.doc_title(), &author, &license, &s.half);
        doc.apply(&s.edits);
        self.commit(doc.to_text(), "Symmetry split");
        self.new_subfile_tab_behind(&name, path, text, first);
        self.status = format!("{} (mirrored across {} = {at}): save it with Save all", s.summary, ["X", "Y", "Z"][axis]);
    }

    /// The middle of this file's geometry along an axis, rounded to the
    /// precision used for coordinates.
    pub(super) fn part_middle(&self, axis: usize) -> Option<f64> {
        let (lo, hi) = self.mesh.bounds_of(|s| s != ldps_core::mesh::CONTEXT)?;
        let m = (lo[axis] + hi[axis]) * 0.5;
        let k = 10f64.powi(self.config.precision.coords as i32);
        Some((m * k).round() / k)
    }

    /// Open a new subfile's tab, but stay in the file it came from.
    fn new_subfile_tab_behind(&mut self, name: &str, path: std::path::PathBuf, text: String, root_line: Option<u32>) {
        let here = self.tabs.current().id;
        self.new_subfile_tab(name, path, text, root_line);
        if let Some(i) = self.tabs.index_of(here) {
            self.activate(i);
        }
        self.rebuild();
    }

    /// Distance between two selected vertices, the angle at the middle of
    /// three, or the length of / angle between selected edge lines.
    fn measure(&mut self) {
        let v: Vec<[f64; 3]> = self.sel.verts.iter().map(|v| v.f()).collect();
        let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
        let len = |a: [f64; 3]| (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
        let angle = |a: [f64; 3], b: [f64; 3]| {
            let c = (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]) / (len(a) * len(b)).max(1e-300);
            c.clamp(-1.0, 1.0).acos().to_degrees()
        };
        let segs: Vec<[[f64; 3]; 2]> = self
            .sel
            .lines
            .iter()
            .filter_map(|&i| match self.doc.lines.get(i).map(|l| &l.kind) {
                Some(Kind::Line([a, b]) | Kind::Cond([a, b, _, _])) => Some([a.f(), b.f()]),
                _ => None,
            })
            .collect();
        self.status = match (v.as_slice(), segs.as_slice()) {
            ([a, b], _) => {
                let d = sub(*b, *a);
                format!("Distance {:.4} (dx {:.4}, dy {:.4}, dz {:.4})", len(d), d[0], d[1], d[2])
            }
            ([a, b, c], _) => format!("Angle at the middle vertex: {:.4}°", angle(sub(*a, *b), sub(*c, *b))),
            (_, [s]) => format!("Length {:.4}", len(sub(s[1], s[0]))),
            (_, [s, t]) => format!("Angle between the lines: {:.4}°", angle(sub(s[1], s[0]), sub(t[1], t[0]))),
            _ => "Measure: select 2 vertices (distance), 3 (angle) or 1-2 edge lines".into(),
        };
    }

    /// The options for the building tools, in the Geometry tools panel.
    pub(super) fn construct_ui(&mut self, ui: &mut egui::Ui) {
        let run = |ui: &mut egui::Ui, label: &str| ui.button(label).clicked();
        ui.separator();
        ui.strong("Isecalc");
        ui.label("Edge lines where the selected faces cross others, also those in subfiles, without cutting.");
        if run(ui, "Add crossing lines") {
            self.run_construct(Action::Isecalc);
        }

        ui.separator();
        ui.strong("Ytruder");
        ui.horizontal(|ui| {
            axis_picker(ui, &mut self.geo.build.y_axis);
            ui.selectable_value(&mut self.geo.build.y_mode, YMode::Distance, "by");
            ui.selectable_value(&mut self.geo.build.y_mode, YMode::ToPlane, "to");
            ui.selectable_value(&mut self.geo.build.y_mode, YMode::Mirror, "mirror at");
            ui.add(egui::DragValue::new(&mut self.geo.build.y_value).speed(0.1).max_decimals(4));
        })
        .response
        .on_hover_text("Extrude the selected edge lines along an axis: by a distance, to a plane, or to their mirror image");
        ui.checkbox(&mut self.geo.build.edges, "Add edge and conditional lines to new faces")
            .on_hover_text("Uses the edger's angle (above) on the new faces");
        if run(ui, "Extrude selection") {
            self.run_construct(Action::Ytruder);
        }

        ui.separator();
        ui.strong("PathTruder");
        ui.label("Draw the profile where the path starts; both are edge lines.");
        ui.horizontal(|ui| {
            if ui
                .button(format!("Profile ({})", self.geo.build.profile.len()))
                .on_hover_text("Use the selected lines as the profile")
                .clicked()
            {
                self.geo.build.profile = self.target_lines();
            }
            if ui.button(format!("Path ({})", self.geo.build.path.len())).on_hover_text("Use the selected lines as the path").clicked() {
                self.geo.build.path = self.target_lines();
            }
            if run(ui, "Sweep") {
                self.run_construct(Action::PathTruder);
            }
        });

        ui.separator();
        ui.strong("Lines2Pattern");
        ui.horizontal(|ui| {
            ui.label("Colour");
            ui.add(egui::TextEdit::singleline(&mut self.geo.build.pattern_colour).desired_width(50.0));
            ui.checkbox(&mut self.geo.build.pattern_quads, "Quads where flat");
        });
        if run(ui, "Fill selected outline") {
            self.run_construct(Action::Lines2Pattern);
        }

        ui.separator();
        ui.strong("Mesh");
        ui.horizontal(|ui| {
            ui.label("Reduce where flat within");
            ui.add(egui::DragValue::new(&mut self.geo.build.reduce_flat_deg).range(0.0..=10.0).speed(0.05).suffix("°"));
        });
        ui.horizontal(|ui| {
            if run(ui, "Reduce") {
                self.run_construct(Action::MeshReducer);
            }
            if run(ui, "Split quads") {
                self.run_construct(Action::SplitQuads);
            }
        });

        ui.separator();
        ui.strong("Subfiles");
        ui.horizontal(|ui| {
            if run(ui, "Inline") {
                self.run_construct(Action::InlineSubfile);
            }
            if run(ui, "Move to new subfile") {
                self.run_construct(Action::MakeSubfile);
            }
        });
        ui.horizontal(|ui| {
            ui.label("Symmetric across");
            axis_picker(ui, &mut self.geo.build.sym_axis);
            ui.checkbox(&mut self.geo.build.sym_middle, "middle")
                .on_hover_text("Mirror through the middle of the part; faces crossing it are cut there first");
            if self.geo.build.sym_middle {
                let m = self.part_middle(self.geo.build.sym_axis).map_or("-".into(), |m| format!("= {m}"));
                ui.label(egui::RichText::new(m).weak());
            } else {
                ui.label("=");
                ui.add(egui::DragValue::new(&mut self.geo.build.sym_at).speed(0.1).max_decimals(4));
            }
        });
        ui.horizontal(|ui| {
            ui.label("Near misses up to");
            ui.add(egui::DragValue::new(&mut self.geo.build.sym_near).range(0.0..=1.0).speed(0.005).max_decimals(3).suffix(" LDU"))
                .on_hover_text("Lines whose mirror image is this close (each corner) still pair up, and the copy is made to mirror exactly. 0: exact matches only.");
        });
        if run(ui, "Split into mirrored subpart") {
            self.run_construct(Action::SymmetrySplit);
        }
        ui.label(egui::RichText::new("Studs stay in the part: a mirrored stud would mirror its logo.").small().weak());
    }
}
