//! What each dockable panel shows.

use super::App;
use crate::dock::Pane;
use crate::editor::{Marks, Palette, layout_lines, line_char_range, line_of_char};
use eframe::egui;
use egui::text::{CCursor, CCursorRange};
use egui::{Color32, FontId, RichText};
use ldps_core::Severity;
use ldps_core::check::apply_fixes;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LibKind {
    Part,
    Subpart,
    Primitive,
    Other,
}

impl LibKind {
    fn label(self) -> &'static str {
        match self {
            LibKind::Part => "Parts",
            LibKind::Subpart => "Subparts",
            LibKind::Primitive => "Primitives",
            LibKind::Other => "Other",
        }
    }
}

pub struct LibEntry {
    pub name: String,
    pub title: String,
    pub kind: LibKind,
    /// Lowercase name and title, for searching.
    key: String,
}

#[derive(Default)]
pub struct PaneState {
    /// Panels to open after the dock is drawn.
    pub show: Vec<Pane>,
    pub reset_layout: bool,
    lib_search: String,
    lib_kind: Option<LibKind>,
    /// Filled in the background the first time the panel is shown.
    lib_entries: Option<Arc<Mutex<Option<Vec<LibEntry>>>>>,
    lib_root: Option<PathBuf>,
    lib_selected: Option<String>,
    lib_filtered: Vec<usize>,
    lib_filter_key: Option<(String, Option<LibKind>, usize)>,
    colour_search: String,
    /// The editor's colour boxes and vertex highlights, and what they were made from.
    pub(super) marks: Marks,
    /// Laid-out editor lines, kept between frames.
    line_galleys: crate::editor::LineGalleys,
    marks_key: (u64, u64),
    pub prims: super::prims::PrimState,
    pub header: super::header::HeaderState,
}

fn kind_of(root: &Path, path: &Path) -> LibKind {
    let rel = path.strip_prefix(root).unwrap_or(path).to_string_lossy().replace('\\', "/").to_ascii_lowercase();
    if rel.starts_with("p/") {
        LibKind::Primitive
    } else if rel.starts_with("parts/s/") {
        LibKind::Subpart
    } else if rel.starts_with("parts/") {
        LibKind::Part
    } else {
        LibKind::Other
    }
}

/// The first line of a file, without the `0 `.
fn title_of(path: &Path) -> String {
    use std::io::{BufRead, BufReader};
    let Ok(f) = std::fs::File::open(path) else { return String::new() };
    let mut line = Vec::new();
    let _ = BufReader::new(f).read_until(b'\n', &mut line);
    let line = line.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&line);
    let s = String::from_utf8_lossy(line);
    s.trim().strip_prefix("0 ").unwrap_or(s.trim()).trim().to_string()
}

#[cfg(test)]
thread_local! {
    /// Milliseconds spent in each pane, for the perf test.
    pub(super) static PANE_TIMES: std::cell::RefCell<std::collections::BTreeMap<String, f64>> = Default::default();
}

impl App {
    pub(super) fn pane_ui(&mut self, ui: &mut egui::Ui, pane: Pane) {
        #[cfg(test)]
        let t = std::time::Instant::now();
        self.pane_ui_inner(ui, pane);
        #[cfg(test)]
        PANE_TIMES.with(|m| *m.borrow_mut().entry(format!("{pane:?}")).or_default() += t.elapsed().as_secs_f64() * 1000.0);
    }

    fn pane_ui_inner(&mut self, ui: &mut egui::Ui, pane: Pane) {
        match pane {
            Pane::View3D => self.view_pane(ui),
            Pane::Text => self.editor(ui),
            Pane::Problems => self.problems(ui),
            Pane::Selection => self.selection_ui(ui),
            Pane::Tools => self.geo_ui(ui),
            Pane::Library => self.library_pane(ui),
            Pane::Colours => self.colours_pane(ui),
            Pane::Primitives => self.prims_pane(ui),
            Pane::History => self.history_pane(ui),
            Pane::Header => self.header_pane(ui),
            Pane::Unknown => {}
        }
    }

    fn view_pane(&mut self, ui: &mut egui::Ui) {
        let Some(rs) = self.render_state.clone() else {
            ui.label("The 3D view needs the wgpu renderer.");
            return;
        };
        egui::Frame::NONE.inner_margin(egui::Margin::symmetric(6, 3)).show(ui, |ui| {
            self.view_header(ui);
            self.context_strip(ui);
        });
        // Blender-style sidebar: tabs on the right edge, the panel beside them.
        egui::Panel::right("ldps-view-tabs")
            .resizable(false)
            .exact_size(24.0)
            .frame(egui::Frame::NONE.fill(ui.visuals().panel_fill))
            .show(ui, |ui| self.sidebar_tabs(ui));
        let selected: Vec<usize> = self.sel.lines.iter().copied().collect();
        // Each select mode shows what it picks more clearly (as Blender does).
        {
            use super::tools::{ALL_TYPES, EditMode, T_CONDS, T_LINES};
            let t = self.tools.types;
            let o = &mut self.viewport.options;
            let lines_mode = self.tools.mode == EditMode::Primitives && t != ALL_TYPES;
            let (edge, cond) = match () {
                _ if !lines_mode => (1.0, 1.0),
                _ if t & (T_LINES | T_CONDS) == 0 => (0.7, 0.7), // faces
                _ => (if t & T_LINES != 0 { 1.7 } else { 0.7 }, if t & T_CONDS != 0 { 1.7 } else { 0.7 }),
            };
            o.edge_scale = edge;
            o.cond_scale = cond;
            o.force_all_conds = lines_mode && t & T_CONDS != 0;
            o.xray = self.settings.xray;
        }
        let copies: Vec<u32> = self.copies.iter().map(|c| c.0).collect();
        let view = self.viewport.ui(ui, &rs, &self.mesh, self.version, &selected, &copies);
        self.view_interaction(ui, &view);
        self.floating_sidebar(ui, view.rect);
        self.last_tool_box(ui, view.rect);
        self.last_select_box(ui, view.rect);
        self.last_bevel_box(ui, view.rect);
        self.last_add_box(ui, view.rect);
        self.add_popup(ui, view.rect);
        self.snap_popup(ui, view.rect);
        self.similar_popup(ui, view.rect);
        // Shift+right-click places the 3D cursor instead.
        if !(view.response.secondary_clicked() && ui.input(|i| i.modifiers.shift)) {
            view.response.context_menu(|ui| self.view_context_menu(ui));
        }
    }

    fn view_context_menu(&mut self, ui: &mut egui::Ui) {
        use crate::actions::Action::*;
        for a in [Undo, Redo] {
            self.menu_item(ui, a);
        }
        ui.separator();
        if self.enabled(OpenSubfile) {
            self.menu_item(ui, OpenSubfile);
        }
        for a in [Move, AddMenu, Merge, Flip, Duplicate, Delete] {
            self.menu_item(ui, a);
        }
        ui.separator();
        for a in [SelectAll, SelectNone, SelectConnected, SelectSameColour] {
            self.menu_item(ui, a);
        }
        ui.separator();
        ui.menu_button("View from", |ui| {
            for a in [ViewFront, ViewBack, ViewLeft, ViewRight, ViewTop, ViewBottom, ViewIso] {
                self.menu_item(ui, a);
            }
        });
        for a in [FrameAll, FrameSelection] {
            self.menu_item(ui, a);
        }
        ui.separator();
        if ui.add_enabled(!self.sel.lines.is_empty(), egui::Button::new("Show in text editor")).clicked() {
            let a = *self.sel.lines.iter().next().unwrap();
            let b = *self.sel.lines.iter().next_back().unwrap();
            self.jump = Some((a, b, true));
            self.panes.show.push(Pane::Text);
        }
    }

    pub(super) fn editor(&mut self, ui: &mut egui::Ui) {
        if self.tabs.list.len() > 1 || self.tabs.current().locked {
            self.tab_strip(ui);
            ui.separator();
        }
        let id = egui::Id::unique("ldps-editor");
        let size = self.settings.editor_font_size.clamp(8.0, 32.0);
        let font = FontId::monospace(size);
        let dark = ui.visuals().dark_mode;

        if let Some((a, b, focus)) = self.jump {
            let (start, _) = line_char_range(&self.text, a);
            let (_, end) = line_char_range(&self.text, b);
            let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(start), CCursor::new(end))));
            state.store(ui.ctx(), id);
            if focus {
                ui.ctx().memory_mut(|m| m.request_focus(id));
            }
        }

        let version = self.version;
        let sel_key = self.update_editor_marks(dark);
        let marks = &self.panes.marks;
        let lines = &mut self.panes.line_galleys;
        let cache = &mut self.highlight_cache;
        let tint = self.settings.editor_group_colours;
        let font_for_layout = font.clone();
        let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, _wrap: f32| {
            let text = buf.as_str();
            if let Some((v, d, s, k, g)) = cache.as_ref()
                && *v == version
                && *d == (dark, tint)
                && *s == size
                && *k == sel_key
                && g.job.text == text
            {
                return g.clone();
            }
            let style = {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                (dark, tint, size.to_bits()).hash(&mut h);
                h.finish()
            };
            let galley = layout_lines(ui, lines, text, &font_for_layout, &Palette::new(dark).with_groups(tint), marks, style);
            *cache = Some((version, (dark, tint), size, sel_key, galley.clone()));
            galley
        };

        let numbers = self.settings.editor_line_numbers;
        let line_count = self.text.split('\n').count().max(1);
        let digit = size * 0.62;
        let gutter_w = if numbers { 12.0 + digit * (line_count.to_string().len() as f32) } else { 0.0 };
        let mut changed = false;
        let mut cursor = None;
        let mut open_line = None;
        let locked = self.tabs.current().locked;
        let is_ref =
            |doc: &ldps_core::Document, i: usize| matches!(doc.lines.get(i).map(|l| &l.kind), Some(ldps_core::model::Kind::Ref(_)));
        egui::ScrollArea::both().auto_shrink([false, false]).id_salt("editor-scroll").show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let (gutter, _) = ui.allocate_exact_size(egui::vec2(gutter_w, 0.0), egui::Sense::hover());
                // Line highlights go behind the text: keep a place for them
                // now and fill it in once the text is laid out.
                let behind = ui.painter().add(egui::Shape::Noop);
                let out = egui::TextEdit::multiline(&mut self.text)
                    .id(id)
                    .code_editor()
                    .frame(egui::Frame::NONE)
                    .desired_width(f32::INFINITY)
                    .desired_rows(40)
                    .layouter(&mut layouter)
                    .interactive(!locked)
                    .show(ui);
                changed = out.response.changed();
                cursor = out.cursor_range;
                // Ctrl+click (Cmd+click) a subfile line opens the subfile.
                // Read from the raw pointer, not the text box's own click, which a
                // modifier key may turn into something else.
                let (command, released, pointer) =
                    ui.input(|i| (i.modifiers.command, i.pointer.primary_released(), i.pointer.latest_pos()));
                if command && let Some(pos) = pointer.filter(|p| out.response.rect.contains(*p) && ui.clip_rect().contains(*p)) {
                    let c = out.galley.cursor_from_pos(pos - out.galley_pos);
                    let line = line_of_char(&self.text, c.index.0);
                    if is_ref(&self.doc, line) {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        if released {
                            open_line = Some(line);
                        }
                    }
                }

                let painter = ui.painter();
                let clip = ui.clip_rect();
                let p = Palette::new(dark);
                let accent = ui.visuals().selection.bg_fill;
                let row_rect = |l: usize| {
                    out.galley
                        .rows
                        .get(l)
                        .map(|row| row.rect().translate(out.galley_pos.to_vec2()))
                        .filter(|r| r.bottom() >= clip.top() && r.top() <= clip.bottom())
                };
                // A band across the text and gutter, with a bar at the left.
                let band = |r: egui::Rect, fill: Color32, bar: Color32, shapes: &mut Vec<egui::Shape>| {
                    let full = egui::Rect::from_x_y_ranges(gutter.left()..=clip.right(), r.y_range());
                    shapes.push(egui::Shape::rect_filled(full, 0.0, fill));
                    let bar_rect = egui::Rect::from_x_y_ranges(gutter.left()..=gutter.left() + 3.0, r.y_range());
                    shapes.push(egui::Shape::rect_filled(bar_rect, 0.0, bar));
                };
                let mut shapes = vec![];
                // Lines selected in 3D or with the text cursor (more than just
                // the cursor line): the accent colour behind them.
                let many = self.sel.lines.len() > 1 || self.sel.lines.iter().any(|&l| l != self.cursor_line);
                if many {
                    let fill = accent.gamma_multiply(if dark { 0.38 } else { 0.30 });
                    for &l in &self.sel.lines {
                        if let Some(r) = row_rect(l) {
                            band(r, fill, accent, &mut shapes);
                        }
                    }
                }
                if self.settings.editor_highlight_line
                    && let Some(r) = row_rect(self.cursor_line)
                {
                    let fill = if dark { Color32::from_white_alpha(22) } else { Color32::from_black_alpha(20) };
                    let bar = if many { accent } else { accent.gamma_multiply(0.8) };
                    band(r, fill, bar, &mut shapes);
                    // A thin outline, so the line stays clear inside a selection.
                    let full = egui::Rect::from_x_y_ranges(gutter.left()..=clip.right(), r.y_range());
                    let edge = if dark { Color32::from_white_alpha(40) } else { Color32::from_black_alpha(40) };
                    shapes.push(egui::Shape::rect_stroke(full, 0.0, egui::Stroke::new(1.0, edge), egui::StrokeKind::Inside));
                }
                painter.set(behind, egui::Shape::Vec(shapes));
                // Line numbers, one per galley row (no wrapping in a code editor).
                if numbers {
                    for (i, row) in out.galley.rows.iter().enumerate() {
                        let r = row.rect().translate(out.galley_pos.to_vec2());
                        if r.bottom() < clip.top() || r.top() > clip.bottom() {
                            continue;
                        }
                        let color = match self.marks.get(&i) {
                            Some(Severity::Error) => p.error,
                            Some(Severity::Warning) => p.warning,
                            _ if i == self.cursor_line => p.text,
                            _ => Color32::GRAY,
                        };
                        painter.text(
                            egui::pos2(gutter.right() - 4.0, r.center().y),
                            egui::Align2::RIGHT_CENTER,
                            (i + 1).to_string(),
                            FontId::monospace((size - 2.0).max(7.0)),
                            color,
                        );
                    }
                }
                if let Some((a, _, _)) = self.jump.take()
                    && let Some(row) = out.galley.rows.get(a)
                {
                    let r = row.rect().translate(out.galley_pos.to_vec2());
                    ui.scroll_to_rect(r, Some(egui::Align::Center));
                }
            });
        });

        if let Some(l) = open_line {
            self.open_subfile(l);
            return;
        }
        if changed {
            self.history.record(&self.last_text, "Typing");
            self.rebuild();
            self.last_text = self.text.clone();
        }
        // The text cursor selects lines, but only when it moves, so a
        // selection made in 3D is not overwritten.
        if let Some(range) = cursor {
            let key = (range.primary.index.0, range.secondary.index.0);
            if self.last_cursor != Some(key) {
                self.last_cursor = Some(key);
                let a = line_of_char(&self.text, key.0);
                let b = line_of_char(&self.text, key.1);
                self.cursor_line = a;
                self.sel.lines = (a.min(b)..=a.max(b)).collect();
            }
        }
    }

    /// Bring the editor's marks up to date; returns a key that changes
    /// whenever the selection highlights do.
    fn update_editor_marks(&mut self, dark: bool) -> u64 {
        use ldps_core::model::{Colour, Kind};
        use std::hash::{Hash, Hasher};
        // Every vertex a move would touch: the selected ones, and with "move
        // adjacent data" those of the selected lines, wherever they are used.
        let mut points: std::collections::HashSet<ldps_core::model::Vertex> = self.sel.verts.iter().copied().collect();
        if self.tools.move_adjacent {
            for &i in &self.sel.lines {
                if let Some(l) = self.doc.lines.get(i) {
                    points.extend(l.kind.vertices().iter().copied());
                }
            }
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let mut sorted: Vec<_> = points.iter().map(|v| v.f().map(f64::to_bits)).collect();
        sorted.sort();
        sorted.hash(&mut h);
        if !self.tools.move_adjacent {
            self.sel.lines.hash(&mut h);
        }
        dark.hash(&mut h);
        let key = (self.version, h.finish());
        if key == self.panes.marks_key {
            return key.1;
        }
        let rebuilt_text = key.0 != self.panes.marks_key.0;
        self.panes.marks_key = key;
        let m = &mut self.panes.marks;
        m.issues = self.marks.clone();
        m.vert_bg = if dark { Color32::from_rgba_unmultiplied(255, 190, 40, 70) } else { Color32::from_rgba_unmultiplied(255, 170, 0, 90) };
        m.verts.clear();
        for (i, l) in self.doc.lines.iter().enumerate() {
            let own = !self.tools.move_adjacent && self.sel.lines.contains(&i);
            let mut mask = 0u8;
            for (k, v) in l.kind.vertices().iter().enumerate() {
                if own || points.contains(v) {
                    mask |= 1 << k;
                }
            }
            if mask != 0 {
                m.verts.insert(i, mask);
            }
        }
        if rebuilt_text {
            // 16 and 24 show the colours LDConfig.ldr gives them (Main_Colour
            // #FFFF80, Edge_Colour #7F7F7F), as other LDraw editors do, not
            // the main colour the 3D view uses.
            let own = |code: u32, fallback: [u8; 3]| self.colours.get(code).map_or(fallback, |d| [d.value[0], d.value[1], d.value[2]]);
            let (c16, c24) = (own(16, [0xFF, 0xFF, 0x80]), own(24, [0x7F, 0x7F, 0x7F]));
            m.swatches = self
                .doc
                .lines
                .iter()
                .map(|l| {
                    if !matches!(l.kind, Kind::Ref(_) | Kind::Line(_) | Kind::Tri(_) | Kind::Quad(_) | Kind::Cond(_)) {
                        return None;
                    }
                    let c = match l.colour? {
                        Colour::Code(16) => c16,
                        Colour::Code(24) => c24,
                        c => {
                            let v = self.colours.face_rgba(c);
                            [v[0], v[1], v[2]]
                        }
                    };
                    Some(Color32::from_rgb(c[0], c[1], c[2]))
                })
                .collect();
        }
        key.1
    }

    fn problems(&mut self, ui: &mut egui::Ui) {
        let p = Palette::new(ui.visuals().dark_mode);
        let show_info = self.settings.show_info_issues;
        let shown: Vec<usize> = (0..self.issues.len()).filter(|&i| show_info || self.issues[i].severity > Severity::Info).collect();
        let errors = self.issues.iter().filter(|i| i.severity == Severity::Error).count();
        let warnings = self.issues.iter().filter(|i| i.severity == Severity::Warning).count();
        let infos = self.issues.len() - errors - warnings;
        let mut fix: Option<usize> = None;
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{errors} errors")).color(if errors > 0 { p.error } else { Color32::GRAY }));
            ui.label(RichText::new(format!("{warnings} warnings")).color(if warnings > 0 { p.warning } else { Color32::GRAY }));
            if ui.checkbox(&mut self.settings.show_info_issues, format!("{infos} info")).changed() {
                let _ = self.settings.save();
            }
            if !self.mesh.missing.is_empty() {
                ui.label(RichText::new(format!("Missing: {}", self.mesh.missing.join(", "))).color(p.error));
            }
            let mut fix_all = false;
            let mut round = false;
            super::viewheader::more_menu(ui, |ui| {
                fix_all = ui.button("Fix all").on_hover_text("Apply every automatic fix").clicked();
                round = ui.button("Round all numbers").clicked();
                if fix_all || round {
                    ui.close();
                }
            });
            if fix_all {
                self.queue(crate::actions::Action::FixAll);
            }
            if round {
                self.queue(crate::actions::Action::RoundAll);
            }
        });
        ui.separator();
        if shown.is_empty() {
            ui.label(RichText::new("No problems found.").weak());
        }
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, 18.0, shown.len(), |ui, rows| {
            for k in rows {
                let idx = shown[k];
                let is = &self.issues[idx];
                ui.horizontal(|ui| {
                    let (word, color) = match is.severity {
                        Severity::Error => ("error", p.error),
                        Severity::Warning => ("warning", p.warning),
                        Severity::Info => ("info", Color32::GRAY),
                    };
                    ui.label(RichText::new(word).color(color).monospace());
                    let loc = is.line.map_or("file".to_string(), |l| format!("line {}", l + 1));
                    if ui.link(format!("{loc}: {}  [{}]", is.message, is.code)).clicked()
                        && let Some(l) = is.line
                    {
                        self.jump = Some((l, l, true));
                        self.panes.show.push(Pane::Text);
                    }
                    if let Some(f) = &is.fix
                        && ui.small_button(&f.label).clicked()
                    {
                        fix = Some(idx);
                    }
                });
            }
        });
        if let Some(idx) = fix {
            let issue = self.issues[idx].clone();
            self.apply_doc_change(|d| apply_fixes(d, std::slice::from_ref(&issue), |_| true), "Fix");
        }
    }

    fn history_pane(&mut self, ui: &mut egui::Ui) {
        // Oldest at the top, the current state in the middle, redo steps below.
        let undo: Vec<String> = self.history.undo_labels().map(str::to_string).collect();
        let redo: Vec<String> = self.history.redo_labels().map(str::to_string).collect();
        let mut go: Option<isize> = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
            if ui.selectable_label(false, RichText::new("Opened").weak()).clicked() && !undo.is_empty() {
                go = Some(-(undo.len() as isize));
            }
            for (i, label) in undo.iter().enumerate() {
                let back = undo.len() - 1 - i;
                let current = back == 0;
                let r = ui.selectable_label(current, label.as_str());
                if r.clicked() && !current {
                    go = Some(-(back as isize));
                }
            }
            for (i, label) in redo.iter().enumerate() {
                if ui.selectable_label(false, RichText::new(label.as_str()).weak().italics()).clicked() {
                    go = Some(i as isize + 1);
                }
            }
            if undo.is_empty() && redo.is_empty() {
                ui.label(RichText::new("Nothing changed yet.").weak());
            }
        });
        if let Some(n) = go {
            for _ in 0..n.unsigned_abs() {
                if n < 0 { self.undo() } else { self.redo() }
            }
        }
    }

    fn library_pane(&mut self, ui: &mut egui::Ui) {
        let Some(lib) = self.library.clone() else {
            ui.label("No LDraw library. Choose its folder in Settings > General.");
            if ui.button("Open settings").clicked() {
                self.queue(crate::actions::Action::Settings);
            }
            return;
        };
        if self.panes.lib_root.as_deref() != Some(lib.root.as_path()) {
            self.panes.lib_root = Some(lib.root.clone());
            self.panes.lib_filter_key = None;
            let slot = Arc::new(Mutex::new(None));
            self.panes.lib_entries = Some(slot.clone());
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                let mut v: Vec<LibEntry> = lib
                    .entries()
                    .map(|(name, path)| {
                        let title = title_of(path);
                        let kind = kind_of(&lib.root, path);
                        let key = format!("{} {}", name.to_lowercase(), title.to_lowercase());
                        LibEntry { name: name.to_string(), title, kind, key }
                    })
                    .collect();
                v.sort_by(|a, b| a.name.cmp(&b.name));
                *slot.lock().unwrap() = Some(v);
                ctx.request_repaint();
            });
        }
        let slot = self.panes.lib_entries.clone().unwrap();
        let guard = slot.lock().unwrap();
        let Some(entries) = guard.as_ref() else {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Reading the library...");
            });
            return;
        };

        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.panes.lib_search).hint_text("Search parts").desired_width(f32::INFINITY));
        });
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.panes.lib_kind, None, "All");
            for k in [LibKind::Part, LibKind::Primitive, LibKind::Subpart] {
                ui.selectable_value(&mut self.panes.lib_kind, Some(k), k.label());
            }
        });
        let key = (self.panes.lib_search.to_lowercase(), self.panes.lib_kind, entries.len());
        if self.panes.lib_filter_key.as_ref() != Some(&key) {
            let words: Vec<&str> = key.0.split_whitespace().collect();
            self.panes.lib_filtered = (0..entries.len())
                .filter(|&i| {
                    let e = &entries[i];
                    key.1.is_none_or(|k| e.kind == k) && words.iter().all(|w| e.key.contains(w))
                })
                .collect();
            self.panes.lib_filter_key = Some(key);
        }
        let n = self.panes.lib_filtered.len();
        ui.label(RichText::new(format!("{n} of {} files.  Double-click to insert at the cursor.", entries.len())).weak());
        ui.separator();
        let mut insert: Option<String> = None;
        let row_h = ui.text_style_height(&egui::TextStyle::Body) + 4.0;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, row_h, n, |ui, rows| {
            for k in rows {
                let e = &entries[self.panes.lib_filtered[k]];
                let selected = self.panes.lib_selected.as_deref() == Some(e.name.as_str());
                let r = ui
                    .add(egui::Button::selectable(selected, format!("{}   {}", e.name, e.title)).truncate())
                    .on_hover_text(format!("{}\n{}", e.name, e.title));
                if r.clicked() {
                    self.panes.lib_selected = Some(e.name.clone());
                }
                if r.double_clicked() {
                    insert = Some(e.name.clone());
                }
            }
        });
        drop(guard);
        if let Some(name) = insert {
            self.insert_line(format!("1 16 0 0 0 1 0 0 0 1 0 0 0 1 {name}"), "Insert part");
            self.set_status(format!("Inserted {name}"));
        }
    }

    fn colours_pane(&mut self, ui: &mut egui::Ui) {
        if self.colours.is_empty() {
            ui.label("No colour table: LDConfig.ldr comes with the LDraw library.");
            return;
        }
        let has_sel = !self.sel.lines.is_empty();
        ui.label(
            RichText::new(if has_sel {
                "Click a colour to give it to the selected lines."
            } else {
                "With nothing selected, a click sets the colour for new faces (marked). Right-click sets how 16 looks in 3D."
            })
            .weak(),
        );
        ui.add(egui::TextEdit::singleline(&mut self.panes.colour_search).hint_text("Search colours").desired_width(f32::INFINITY));
        ui.add_space(4.0);
        let search = self.panes.colour_search.to_lowercase();
        let mut pick: Option<(u32, bool)> = None;
        let special = [16u32, 24];
        ui.horizontal(|ui| {
            for code in special {
                let label = if code == 16 { "16 Main colour" } else { "24 Edge colour" };
                if ui.button(label).clicked() {
                    pick = Some((code, false));
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(3.0, 3.0);
            for (code, def) in self.colours.sorted() {
                if !search.is_empty() && !def.name.to_lowercase().contains(&search) && code.to_string() != search {
                    continue;
                }
                let c = Color32::from_rgba_unmultiplied(def.value[0], def.value[1], def.value[2], 255);
                let (rect, r) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::click());
                let main = code == self.main_colour;
                ui.painter().rect_filled(rect, 3.0, c);
                if def.value[3] < 255 {
                    // Transparent: a diagonal stripe.
                    ui.painter()
                        .line_segment([rect.left_bottom(), rect.right_top()], egui::Stroke::new(2.0, Color32::from_white_alpha(120)));
                }
                if code == self.tools.new_colour {
                    // The colour for new faces: a dot in the corner.
                    ui.painter().circle(rect.right_top() + egui::vec2(-5.0, 5.0), 3.5, Color32::WHITE, egui::Stroke::new(1.0, Color32::BLACK));
                }
                let stroke = if r.hovered() || main {
                    egui::Stroke::new(2.0, ui.visuals().strong_text_color())
                } else {
                    egui::Stroke::new(1.0, Color32::from_black_alpha(80))
                };
                ui.painter().rect_stroke(rect, 3.0, stroke, egui::StrokeKind::Inside);
                let r = r.on_hover_text(format!("{code}  {}", def.name.replace('_', " ")));
                if r.clicked() {
                    pick = Some((code, false));
                }
                if r.secondary_clicked() {
                    pick = Some((code, true));
                }
            }
        });
        match pick {
            Some((code, true)) => {
                self.settings.main_colour = code;
                let _ = self.settings.save();
                self.main_colour = code;
                self.rebuild();
                self.set_status(format!("3D main colour: {code} {}", self.colours.name(code).unwrap_or("")));
            }
            Some((code, false)) if self.target_lines().is_empty() => {
                // Nothing selected: the colour for new faces.
                self.tools.new_colour = code;
                self.set_status(format!("New faces: colour {code} {}", self.colours.name(code).unwrap_or("")));
            }
            Some((code, false)) => self.recolour_selection(code),
            None => {}
        }
    }
}
