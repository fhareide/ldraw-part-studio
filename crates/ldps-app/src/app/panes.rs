//! What each dockable panel shows.

use super::App;
use super::liblist::{self, LibKind};
use crate::dock::Pane;
use crate::editor::{Marks, Palette, layout_lines, line_char_range, line_of_char};
use eframe::egui;
use egui::text::{CCursor, CCursorRange};
use egui::{Color32, FontId, RichText};
use ldps_core::Severity;
use ldps_core::model::Colour;
use std::sync::Arc;

#[derive(Default)]
pub struct PaneState {
    /// Panels to open after the dock is drawn.
    pub show: Vec<Pane>,
    pub reset_layout: bool,
    lib_search: String,
    lib_kind: Option<LibKind>,
    /// The library's files with their titles, also for the names offered in the text.
    pub(super) lib_list: liblist::LibList,
    /// The names offered while a reference is typed.
    pub(super) complete: Option<super::complete::Complete>,
    /// The list was asked for with its shortcut.
    pub(super) complete_ask: bool,
    pub(super) own_files: super::complete::OwnFiles,
    /// A new number for each mesh the list shows.
    pub(super) ghosts: u64,
    lib_selected: Option<String>,
    lib_filtered: Vec<usize>,
    lib_filter_key: Option<(String, Option<LibKind>, usize)>,
    colour_search: String,
    /// The colours the file uses, and the version of it they are from.
    colours_used: Option<(u64, Vec<(u32, usize)>)>,
    /// The editor's colour boxes and vertex highlights, and what they were made from.
    pub(super) marks: Marks,
    /// Laid-out editor lines, kept between frames.
    pub(super) line_galleys: crate::editor::LineGalleys,
    marks_key: (u64, u64),
    /// With subfiles unfolded: the editor row the text cursor is on, and
    /// the segment of the text it is in.
    pub(super) inline_cursor: (usize, Option<usize>),
    /// The rows last selected in the text's margin: where it started, and to.
    margin_rows: Option<(usize, usize)>,
    /// The margin just moved the cursor: it counts as a click in the text.
    margin_moved: bool,
    /// The mouse went down in the margin and is still held.
    margin_held: bool,
    /// The colour picker opened from a colour number in the text.
    pub(super) colour_pop: Option<ColourPop>,
    pub prims: super::prims::PrimState,
    pub header: super::header::HeaderState,
    /// The text selected when the right mouse button went down on it: the
    /// click must not lose it.
    right_range: Option<(usize, usize)>,
    /// Problems: "Selected" is ticked: only the selection's own show.
    pub(super) problems_selected: bool,
    /// Problems: the one clicked, shown in the 3D view.
    pub(super) problem: Option<super::problem_view::ShownProblem>,
    /// Problems: the groups (problem types) folded shut.
    pub(super) problems_folded: std::collections::HashSet<&'static str>,
}

/// The colour picker over the text, for the colour number of one row.
pub(super) struct ColourPop {
    pub row: usize,
    /// The line's text when it opened: a pick only applies to that.
    pub line: String,
    pub at: egui::Pos2,
    pub search: String,
    pub opened: bool,
}

/// The second token of a line of the text (its colour number), as a char
/// range, for lines of type 1 to 5.
pub(super) fn colour_token(line: &str) -> Option<std::ops::Range<usize>> {
    let chars: Vec<char> = line.chars().collect();
    let mut k = 0;
    let tok = |k: &mut usize| {
        while *k < chars.len() && chars[*k].is_whitespace() {
            *k += 1;
        }
        let s = *k;
        while *k < chars.len() && !chars[*k].is_whitespace() {
            *k += 1;
        }
        (s < *k).then_some(s..*k)
    };
    let ty = tok(&mut k)?;
    if !matches!(chars[ty.start..ty.end].iter().collect::<String>().as_str(), "1" | "2" | "3" | "4" | "5") {
        return None;
    }
    tok(&mut k)
}

/// What a double-click on column `at` of a line selects, as a char range: a
/// whole number with its sign and decimals, or a whole file name, also one
/// with spaces in a reference. `None`: a word, as usual.
fn token_at(line: &str, at: usize) -> Option<std::ops::Range<usize>> {
    let chars: Vec<char> = line.chars().collect();
    let on = |k: usize| chars.get(k).is_some_and(|c| !c.is_whitespace());
    // The caret goes after a letter clicked on its right half.
    let at = if on(at) { at } else { at.checked_sub(1).filter(|&k| on(k))? };
    let start = (0..at).rev().find(|&k| !on(k)).map_or(0, |k| k + 1);
    let end = (at..chars.len()).find(|&k| !on(k)).unwrap_or(chars.len());
    let token: String = chars[start..end].iter().collect();
    if let ldps_core::model::Kind::Ref(r) = ldps_core::model::Line::parse(line).kind {
        let last = line.trim_end().chars().count();
        let first = last - r.file.trim().chars().count().min(last);
        if at >= first {
            return Some(first..last);
        }
    }
    let file = [".dat", ".ldr", ".mpd", ".png"].iter().any(|x| token.to_ascii_lowercase().ends_with(x));
    (file || token.parse::<f64>().is_ok()).then_some(start..end)
}

/// The height of a row of the text box.
/// The row at height `y` in the galley (rows may differ in height, so it is
/// looked up, not worked out from the first row's height).
pub(super) fn row_at_y(g: &egui::Galley, y: f32) -> usize {
    g.rows.partition_point(|r| r.rect().bottom() <= y)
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
            Pane::Problems => self.problems_pane(ui),
            Pane::Selection => self.selection_ui(ui),
            Pane::Tools => self.geo_ui(ui),
            Pane::Library => self.library_pane(ui),
            Pane::Colours => self.colours_pane(ui),
            Pane::Primitives => self.prims_pane(ui),
            Pane::History => self.history_pane(ui),
            Pane::Header => self.header_pane(ui),
            Pane::Review => self.review_pane(ui),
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
        });
        let mut selected: Vec<usize> = self.sel.lines.iter().copied().collect();
        self.light_inner();
        // Each select mode shows what it picks more clearly (as Blender does).
        {
            use super::tools::{ALL_TYPES, EditMode, T_CONDS, T_LINES};
            let t = self.tools.types;
            let adding_conds = self.adding_conds();
            let o = &mut self.viewport.options;
            let lines_mode = self.tools.mode == EditMode::Primitives && t != ALL_TYPES;
            let (edge, cond) = match () {
                _ if !lines_mode => (1.0, 1.0),
                _ if t & (T_LINES | T_CONDS) == 0 => (0.7, 0.7), // faces
                _ => (if t & T_LINES != 0 { 1.7 } else { 0.7 }, if t & T_CONDS != 0 { 1.7 } else { 0.7 }),
            };
            o.edge_scale = edge;
            o.cond_scale = cond;
            o.force_all_conds = (lines_mode && t & T_CONDS != 0) || adding_conds;
            o.xray = self.settings.xray;
        }
        let mut copies: Vec<u32> = self.copies.iter().map(|c| c.0).collect();
        // The cursor in an unfolded subfile: its lines in every copy.
        self.viewport.copies_only = false;
        if let Some((owners, lines)) = self.inline_highlight() {
            self.viewport.copies_only = true;
            copies = owners;
            selected = lines;
        }
        // Comparing primitive finds: their lines lit, or the part as it would
        // be after replacing them (only looked at: no editing in it).
        let compare = self.compare_view();
        let ghost = self.panes.complete.as_ref().and_then(|c| c.ghost.clone());
        let offered = ghost.is_some();
        self.viewport.ghost = ghost.filter(|_| compare.is_none());
        if let Some((after, version, lines)) = &compare {
            self.viewport.copies_only = false;
            copies.clear();
            selected = lines.clone();
            if *after && let Some(mesh) = self.panes.prims.find.preview.as_ref().map(|p| &p.mesh) {
                let view = self.viewport.ui(ui, &rs, mesh, *version, &selected, &copies);
                let r = view.rect;
                let text = "After: the primitives as they would be. Nothing is replaced until Replace in Primitives.";
                ui.painter().text(r.left_top() + egui::vec2(10.0, 10.0), egui::Align2::LEFT_TOP, text, egui::FontId::proportional(13.0), ui.visuals().warn_fg_color);
                return;
            }
        }
        // The line being typed, drawn as the name marked in the list instead.
        let without = self.panes.complete.as_ref().filter(|_| offered).and_then(|c| c.without.as_ref());
        let (mesh, version) = without.map_or((&self.mesh, self.version), |(v, m)| (m, *v));
        if offered {
            selected.clear();
        }
        let view = self.viewport.ui(ui, &rs, mesh, version, &selected, &copies);
        self.agent.view = Some((view.view_proj, view.rect));
        self.view_interaction(ui, &view);
        self.tool_column(ui, view.rect);
        self.subfile_bar(ui, view.rect);
        self.last_tool_box(ui, view.rect);
        self.problem_card(ui, view.rect);
        self.last_select_box(ui, view.rect);
        self.last_bevel_box(ui, view.rect);
        self.last_add_box(ui, view.rect);
        self.add_popup(ui, view.rect);
        self.snap_popup(ui, view.rect);
        self.merge_popup(ui, view.rect);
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
        self.menu_item(ui, Move);
        self.menu_item(ui, AddMenu);
        ui.menu_button("Merge", |ui| self.merge_menu_items(ui));
        for a in [Flip, FlipEdge, Cut, Copy, Paste, Duplicate, Delete] {
            self.menu_item(ui, a);
        }
        ui.menu_button("Split, subdivide, smooth, flatten", |ui| {
            for a in [SplitEdges, Subdivide, SmoothVertices, Flatten, MakeRound] {
                self.menu_item(ui, a);
            }
        });
        ui.separator();
        for a in [SelectAll, SelectNone, SelectConnected, SelectLinkedColour, SelectSameColour] {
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
        self.recovery_bar(ui);
        // Always: the open files, and + for a new part.
        self.tab_strip(ui);
        self.text_bar(ui);
        ui.separator();
        let id = egui::Id::unique("ldps-editor");
        let size = self.settings.editor_font_size.clamp(8.0, 32.0);
        let font = FontId::monospace(size);
        let dark = ui.visuals().dark_mode;

        // Subfiles unfolded in the text: the editor shows them in place.
        let view = self.inline_view();
        if view.is_none() {
            self.inline_focus = None;
        }
        let to_row = |v: &Option<super::inline::View>, l: usize| v.as_ref().map_or(l, |v| v.row_of_line(l));
        if let Some((a, b, focus)) = self.jump {
            let shown = view.as_ref().map_or(self.text.as_str(), |v| v.text.as_str());
            let (start, _) = line_char_range(shown, to_row(&view, a));
            let (_, end) = line_char_range(shown, to_row(&view, b));
            let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(start), CCursor::new(end))));
            state.store(ui.ctx(), id);
            if focus {
                ui.ctx().memory_mut(|m| m.request_focus(id));
            }
        }
        // Deselected in 3D: the text keeps only its caret.
        if std::mem::take(&mut self.text_deselect)
            && let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), id)
            && let Some(r) = state.cursor.char_range()
        {
            state.cursor.set_char_range(Some(CCursorRange::one(r.primary)));
            state.store(ui.ctx(), id);
            // The caret's own line is not selected again.
            self.last_cursor = Some((r.primary.index.0, r.primary.index.0));
        }
        // A find match, or a caret after inserting a line.
        if let Some((a, b)) = self.text_select.take() {
            let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(a), CCursor::new(b))));
            state.store(ui.ctx(), id);
            // The cursor moved: the next frame picks the lines up from it.
            self.last_cursor = None;
        }
        let complete_key = self.complete_keys(ui.ctx(), id);
        let find_hit = self.find_hit_chars();

        let version = self.version;
        let sel_key = self.update_editor_marks(dark);
        let changed_subs = self.changed_subfiles();
        let self_dirty = self.dirty();
        let inline_marks = view.as_ref().map(|v| self.inline_marks(v));
        let mut text_resp = None;
        let marks = inline_marks.as_ref().unwrap_or(&self.panes.marks);
        let lines = &mut self.panes.line_galleys;
        let cache = &mut self.highlight_cache;
        let tint = self.settings.editor_group_colours;
        let font_for_layout = font.clone();
        let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, _wrap: f32| {
            let text = buf.as_str();
            if lines.atlas_restarted(ui) {
                *cache = None;
            }
            // The lines on screen, and a few screens around them, are laid out
            // for real; the rest get stand-ins until they come near.
            let row_h = ui.fonts_mut(|f| f.row_height(&font_for_layout)).max(1.0);
            let top = ui.cursor().top();
            let clip = ui.clip_rect();
            let first = ((clip.top() - top) / row_h).floor().max(0.0) as usize;
            let last = ((clip.bottom() - top) / row_h).ceil().max(0.0) as usize;
            let screen = (last - first.min(last)).max(40);
            let window = (first / screen, last / screen);
            let real = (first / screen).saturating_sub(2) * screen..(last / screen + 3) * screen;
            if let Some((v, d, s, k, w, g)) = cache.as_ref()
                && *v == version
                && *d == (dark, tint)
                && *s == size
                && *k == sel_key
                && *w == window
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
            let galley = layout_lines(ui, lines, text, &font_for_layout, &Palette::new(dark).with_groups(tint), marks, style, real);
            *cache = Some((version, (dark, tint), size, sel_key, window, galley.clone()));
            galley
        };

        let numbers = self.settings.editor_line_numbers;
        let line_count = view.as_ref().map_or_else(|| self.text.split('\n').count(), |v| v.segs.iter().map(|s| s.first_line + s.rows).max().unwrap_or(1)).max(1);
        let digit = size * 0.62;
        // A column for the fold arrows of subfile lines.
        // The part hosting the subfile being edited (its lines are the other
        // file in the view, and the block is this file).
        let host = view.as_ref().and_then(|v| v.host);
        let host_line = view.as_ref().and_then(|v| v.segs.iter().find(|s| s.block)).filter(|_| host.is_some()).map(|s| s.ref_line);
        let cur_id = self.tabs.current().id;
        let has_refs = host.is_some() || self.doc.lines.iter().any(|l| matches!(l.kind, ldps_core::model::Kind::Ref(_)));
        let fold_w = if has_refs { (size * 0.9).max(10.0) } else { 0.0 };
        // With subfiles to unfold, room for four digits from the start, so
        // the text does not jump sideways when a long one opens.
        let digits = line_count.to_string().len().max(if has_refs { 4 } else { 1 });
        let gutter_w = fold_w + if numbers { 12.0 + digit * digits as f32 } else { 10.0 };
        let mut buf = view.as_ref().map(|v| v.text.clone());
        let mut changed = false;
        let mut cursor = None;
        // The mouse is down on the text (a click there, not keys, moved the cursor).
        let mut pressed = false;
        // Page Up and Page Down: the caret moves with the text; with the
        // keyboard nowhere and the mouse over the text, it only scrolls.
        let caret = ui.ctx().memory(|m| m.has_focus(id));
        let mut page = 0;
        let mut page_select = false;
        if caret || (ui.rect_contains_pointer(ui.max_rect()) && !ui.ctx().egui_wants_keyboard_input()) {
            ui.input_mut(|i| {
                i.events.retain(|e| match e {
                    egui::Event::Key { key: key @ (egui::Key::PageUp | egui::Key::PageDown), pressed: true, modifiers, .. }
                        if !modifiers.command && !modifiers.alt =>
                    {
                        page += if *key == egui::Key::PageDown { 1 } else { -1 };
                        page_select = modifiers.shift;
                        false
                    }
                    _ => true,
                })
            });
        }
        let pasted = ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Paste(_))));
        let mut fold_line = None;
        let mut context_line = None;
        let mut open_line: Option<(Option<u64>, usize)> = None;
        let mut unlock_tab = None;
        let mut colour_click: Option<(usize, String, egui::Pos2)> = None;
        let folds = self.tabs.current().inline.clone();
        let fold_names: Vec<(usize, String)> = view
            .as_ref()
            .map(|v| v.segs.iter().filter(|s| s.block).map(|s| (s.ref_line, s.name.clone())).collect())
            .unwrap_or_default();
        let focus_rows: Vec<usize> = match (&view, &self.inline_focus) {
            (Some(v), Some((t, lines))) => v
                .segs
                .iter()
                .find(|s| s.tab == Some(*t))
                .map(|s| lines.iter().map(|l| s.first_row + l.saturating_sub(s.first_line)).collect())
                .unwrap_or_default(),
            _ => vec![],
        };
        let locked = self.tabs.current().locked || self.settings.workspace == crate::dock::Workspace::Review;
        let is_ref =
            |doc: &ldps_core::Document, i: usize| matches!(doc.lines.get(i).map(|l| &l.kind), Some(ldps_core::model::Kind::Ref(_)));
        // Scroll bars that always keep their room, so the text never shifts.
        ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
        // A wheel or trackpad scroll that is mostly up or down scrolls only
        // up or down: no drifting sideways.
        let over = ui.rect_contains_pointer(ui.max_rect());
        ui.ctx().input_mut(|i| {
            let d = i.smooth_scroll_delta;
            if over && d.y.abs() > d.x.abs() {
                i.smooth_scroll_delta.x = 0.0;
            }
        });
        egui::ScrollArea::both()
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
            .id_salt("editor-scroll")
            .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let (gutter, _) = ui.allocate_exact_size(egui::vec2(gutter_w, 0.0), egui::Sense::hover());
                // Line highlights go behind the text: keep a place for them
                // now and fill it in once the text is laid out.
                let behind = ui.painter().add(egui::Shape::Noop);
                let target: &mut String = match buf.as_mut() {
                    Some(b) => b,
                    None => &mut self.text,
                };
                // Letting go in the margin counts as a click outside the text,
                // which would take its keyboard and its selection.
                let surrender = |on| ui.ctx().memory_mut(|m| std::mem::replace(&mut m.options.input_options.surrender_focus_on, on));
                let usual = self.panes.margin_held.then(|| surrender(egui::SurrenderFocusOn::Never));
                let out = egui::TextEdit::multiline(target)
                    .id(id)
                    .code_editor()
                    .frame(egui::Frame::NONE)
                    .desired_width(f32::INFINITY)
                    .desired_rows(40)
                    .layouter(&mut layouter)
                    .interactive(!locked)
                    .show(ui);
                if let Some(on) = usual {
                    ui.ctx().memory_mut(|m| m.options.input_options.surrender_focus_on = on);
                }
                // Selecting with the mouse past an edge: the text follows, faster
                // the farther out the pointer is (issue 30).
                let (held, pointer, dt) = ui.input(|i| (i.pointer.primary_down(), i.pointer.latest_pos(), i.stable_dt.min(0.1)));
                if held && out.response.is_pointer_button_down_on() && let Some(pos) = pointer {
                    let clip = ui.clip_rect();
                    let past = |v: f32, r: egui::Rangef| if v < r.min { v - r.min } else if v > r.max { v - r.max } else { 0.0 };
                    let (x, y) = (past(pos.x, clip.x_range()), past(pos.y, clip.y_range()));
                    // One way at a time: down past the bottom must not drift sideways.
                    let by = if y != 0.0 { egui::vec2(0.0, y) } else { egui::vec2(x, 0.0) };
                    if by != egui::Vec2::ZERO {
                        let step = by.normalized() * (60.0 + 8.0 * by.length()) * dt;
                        ui.scroll_with_delta_animation(-step, egui::style::ScrollAnimation::none());
                        ui.ctx().request_repaint();
                    }
                }
                changed = out.response.changed();
                cursor = out.cursor_range;
                pressed = std::mem::take(&mut self.panes.margin_moved) || out.response.contains_pointer() && ui.input(|i| i.pointer.any_down() || i.pointer.any_released());
                // Where the text is, for an agent's clicks on a line.
                self.agent.text = Some((out.galley.clone(), out.galley_pos, ui.clip_rect()));
                let shown: &str = buf.as_deref().unwrap_or(&self.text);
                // A right-click in the selected text keeps it, for its menu.
                let (right, right_up) = ui.input(|i| (i.pointer.secondary_pressed(), i.pointer.secondary_released()));
                if right && out.response.hovered() && let Some(pos) = pointer {
                    let c = out.galley.cursor_from_pos(pos - out.galley_pos).index.0;
                    self.panes.right_range = self.last_cursor.filter(|(a, b)| a != b && (*a.min(b)..=*a.max(b)).contains(&c));
                }
                if right_up && let Some((a, b)) = self.panes.right_range.take() {
                    self.text_select = Some((b, a));
                    ui.ctx().request_repaint();
                }
                text_resp = Some(out.response.response.clone());
                // A double-click takes a whole number or file name (issue 19).
                if out.response.double_clicked() && let Some(pos) = out.response.interact_pointer_pos() {
                    let c = out.galley.cursor_from_pos(pos - out.galley_pos).index.0;
                    let row = line_of_char(shown, c);
                    let (start, end) = line_char_range(shown, row);
                    let text: String = shown.chars().skip(start).take(end - start).collect();
                    if let Some(t) = token_at(&text, c - start) {
                        self.text_select = Some((start + t.start, start + t.end));
                        ui.ctx().request_repaint();
                    }
                }
                // A click on a colour number (its coloured box) opens the
                // colour picker for that line.
                let (command, pointer) = ui.input(|i| (i.modifiers.command, i.pointer.latest_pos()));
                if !command
                    && let Some(pos) = pointer.filter(|p| out.response.rect.contains(*p) && ui.clip_rect().contains(*p))
                {
                    let rel = pos - out.galley_pos;
                    let row = row_at_y(&out.galley, rel.y);
                    let hit = out.galley.rows.get(row).and_then(|r| {
                        let text: String = r.glyphs.iter().map(|g| g.chr).collect();
                        let t = colour_token(&text)?;
                        let (a, b) = (r.glyphs.get(t.start)?, r.glyphs.get(t.end - 1)?);
                        let x = rel.x - r.pos.x;
                        (x >= a.pos.x - 1.0 && x <= b.pos.x + b.advance_width + 1.0).then(|| (text, egui::pos2(out.galley_pos.x + r.pos.x + a.pos.x, out.galley_pos.y + r.pos.y + r.size.y)))
                    });
                    if let Some((text, at)) = hit
                        && marks.swatches.get(row).copied().flatten().is_some()
                    {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        if out.response.clicked() {
                            colour_click = Some((row, text, at));
                        }
                    }
                }
                let last_row = out.galley.rows.len().saturating_sub(1);
                // Where to scroll for a row: its start, with the line type and
                // the colour, not its middle (issue 31).
                let row_start = |r: usize| {
                    let g = out.galley.rows.get(r)?.rect().translate(out.galley_pos.to_vec2());
                    Some(egui::Rect::from_x_y_ranges(gutter.left()..=gutter.left() + 1.0, g.y_range()))
                };
                // The margin with the line numbers: a click selects the line, a
                // drag several, Shift+click up to there.
                let margin = egui::Rect::from_x_y_ranges(gutter.left() + fold_w..=gutter.right(), out.response.rect.y_range());
                let r = ui.interact(margin, id.with("margin"), egui::Sense::click_and_drag());
                let (down, hit, shift) = ui.input(|i| (i.pointer.primary_down(), i.pointer.primary_pressed(), i.modifiers.shift));
                if r.is_pointer_button_down_on() && down && let Some(pos) = pointer {
                    let row = row_at_y(&out.galley, pos.y - out.galley_pos.y).min(last_row);
                    let from = match self.panes.margin_rows {
                        Some((from, _)) if !hit || shift => from.min(last_row),
                        _ => row,
                    };
                    if hit || self.panes.margin_rows != Some((from, row)) {
                        self.panes.margin_rows = Some((from, row));
                        let (start, _) = line_char_range(shown, from.min(row));
                        let (_, end) = line_char_range(shown, from.max(row));
                        // With the last line's newline, so deleting leaves no empty line.
                        let end = end + (from.max(row) < last_row) as usize;
                        self.text_select = Some((end, start));
                        self.panes.margin_moved = true;
                        ui.ctx().memory_mut(|m| m.request_focus(id));
                    }
                    // Dragged past the top or bottom: the text follows.
                    if !ui.clip_rect().y_range().contains(pos.y)
                        && let Some(r) = row_start(row)
                    {
                        ui.scroll_to_rect(r, None);
                    }
                    ui.ctx().request_repaint();
                }
                self.panes.margin_held = r.is_pointer_button_down_on() && down;
                if page != 0 {
                    let clip = ui.clip_rect();
                    let row_h = out.galley.rows.first().map_or(size, |r| r.rect().height()).max(1.0);
                    let rows = page * ((clip.height() / row_h) as isize - 1).max(1);
                    let mut scroll = true;
                    if caret && let Some(range) = cursor {
                        let at = range.primary.index.0;
                        let row = line_of_char(shown, at);
                        let to = row.saturating_add_signed(rows).min(last_row);
                        let (start, end) = line_char_range(shown, to);
                        let new = (start + at - line_char_range(shown, row).0).min(end);
                        self.text_select = Some((if page_select { range.secondary.index.0 } else { new }, new));
                        // A caret out of sight: go where it is now.
                        if let (Some(from), Some(to)) = (row_start(row), row_start(to))
                            && !clip.y_range().contains(from.center().y)
                        {
                            ui.scroll_to_rect_animation(to, Some(egui::Align::Center), egui::style::ScrollAnimation::none());
                            scroll = false;
                        }
                    }
                    if scroll {
                        ui.scroll_with_delta_animation(egui::vec2(0.0, -(rows as f32) * row_h), egui::style::ScrollAnimation::none());
                    }
                    ui.ctx().request_repaint();
                }
                // The file a row shows (None: this tab's) and its line there.
                let row_line = |r: usize| view.as_ref().map_or((None, r), |v| v.line_of_row(r));
                // Ctrl+click (Cmd+click) a subfile line opens the subfile in its
                // tab (also one inside an unfolded subfile).
                // Read from the raw pointer, not the text box's own click, which a
                // modifier key may turn into something else.
                let (command, released, pointer) =
                    ui.input(|i| (i.modifiers.command, i.pointer.primary_released(), i.pointer.latest_pos()));
                if command && let Some(pos) = pointer.filter(|p| out.response.rect.contains(*p) && ui.clip_rect().contains(*p)) {
                    let c = out.galley.cursor_from_pos(pos - out.galley_pos);
                    let (tab, line) = row_line(line_of_char(shown, c.index.0));
                    let target = match tab {
                        None => is_ref(&self.doc, line).then_some((None, line)),
                        Some(t) => self
                            .tabs
                            .index_of(t)
                            .and_then(|i| self.tabs.list[i].stash.as_ref())
                            .is_some_and(|s| is_ref(&s.doc, line))
                            .then_some((Some(t), line)),
                    };
                    if let Some(t) = target {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        if released {
                            open_line = Some(t);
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
                // Unfolded subfiles: a frame round the block and a bar down a
                // tinted gutter; the text keeps the editor's own background.
                let block = if dark { Color32::from_rgb(90, 150, 255) } else { Color32::from_rgb(40, 100, 220) };
                let rows_rect = |a: usize, n: usize| {
                    let r0 = out.galley.rows.get(a)?.rect();
                    let r1 = out.galley.rows.get(a + n - 1)?.rect();
                    let r = egui::Rect::from_x_y_ranges(gutter.left()..=clip.right(), r0.top()..=r1.bottom())
                        .translate(egui::vec2(0.0, out.galley_pos.y));
                    (r.bottom() >= clip.top() && r.top() <= clip.bottom()).then_some(r)
                };
                for seg in view.iter().flat_map(|v| &v.segs).filter(|s| s.block) {
                    if let Some(r) = rows_rect(seg.first_row, seg.rows) {
                        let gutter_part = egui::Rect::from_x_y_ranges(gutter.x_range(), r.y_range());
                        shapes.push(egui::Shape::rect_filled(gutter_part, 0.0, block.gamma_multiply(if dark { 0.14 } else { 0.10 })));
                        let bar = egui::Rect::from_x_y_ranges(gutter.left() + fold_w * 0.5 - 1.5..=gutter.left() + fold_w * 0.5 + 1.5, r.y_range());
                        shapes.push(egui::Shape::rect_filled(bar, 1.0, block.gamma_multiply(0.8)));
                        let frame = egui::Rect::from_x_y_ranges(r.left()..=r.right() - 1.0, r.y_range());
                        shapes.push(egui::Shape::rect_stroke(frame, 0.0, egui::Stroke::new(1.0, block.gamma_multiply(0.6)), egui::StrokeKind::Inside));
                    }
                }
                // Lines selected in 3D or with the text cursor (more than just
                // the cursor line): the accent colour behind them.
                let cursor_row = match &view {
                    Some(v) if self.inline_focus.is_some() => focus_rows.first().copied().unwrap_or(self.panes.inline_cursor.0).min(v.segs.last().map_or(0, |s| s.first_row + s.rows)),
                    _ => to_row(&view, self.cursor_line),
                };
                let sel_rows: Vec<usize> =
                    if self.inline_focus.is_some() { focus_rows.clone() } else { self.sel.lines.iter().map(|&l| to_row(&view, l)).collect() };
                let many = sel_rows.len() > 1 || sel_rows.iter().any(|&l| l != cursor_row);
                if many {
                    let fill = accent.gamma_multiply(if dark { 0.38 } else { 0.30 });
                    for &l in &sel_rows {
                        if let Some(r) = row_rect(l) {
                            band(r, fill, accent, &mut shapes);
                        }
                    }
                }
                if self.settings.editor_highlight_line
                    && let Some(r) = row_rect(cursor_row)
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
                // Line numbers, one per galley row (no wrapping in a code
                // editor): a subfile's rows count its own lines. And beside
                // each subfile line, an arrow that unfolds it.
                let small = FontId::monospace((size - 2.0).max(7.0));
                let first_row = row_at_y(&out.galley, clip.top() - out.galley_pos.y).min(out.galley.rows.len());
                for (i, row) in out.galley.rows.iter().enumerate().skip(first_row) {
                    let r = row.rect().translate(out.galley_pos.to_vec2());
                    if r.top() > clip.bottom() {
                        break;
                    }
                    if r.bottom() < clip.top() {
                        continue;
                    }
                    let (tab, line) = row_line(i);
                    if numbers {
                        let in_block = view.as_ref().and_then(|v| v.seg_of_row(i)).is_some_and(|s| s.block);
                        let color = if in_block {
                            block.gamma_multiply(if i == cursor_row { 1.0 } else { 0.75 })
                        } else if tab.is_some() {
                            if i == cursor_row { p.text } else { Color32::GRAY }
                        } else {
                            match self.marks.get(&line) {
                                Some(Severity::Error) => p.error,
                                Some(Severity::Warning) => p.warning,
                                _ if i == cursor_row => p.text,
                                _ => Color32::GRAY,
                            }
                        };
                        painter.text(egui::pos2(gutter.right() - 4.0, r.center().y), egui::Align2::RIGHT_CENTER, (line + 1).to_string(), small.clone(), color);
                    }
                    let arrow = match host {
                        None => tab.is_none() && is_ref(&self.doc, line),
                        Some(h) => tab == Some(h) && host_line == Some(line),
                    };
                    if arrow && fold_w > 0.0 {
                        let open = host.is_some() || folds.iter().any(|f| f.line == line);
                        let c = egui::pos2(gutter.left() + fold_w * 0.5, r.center().y);
                        let hit = egui::Rect::from_center_size(c, egui::vec2(fold_w, r.height()));
                        let resp = ui.interact(hit, id.with(("fold", line)), egui::Sense::click());
                        let k = (size * 0.28).max(3.0);
                        let col = if resp.hovered() { p.text } else if open { block } else { Color32::GRAY };
                        let pts = if open {
                            vec![c + egui::vec2(-k, -k * 0.6), c + egui::vec2(k, -k * 0.6), c + egui::vec2(0.0, k * 0.7)]
                        } else {
                            vec![c + egui::vec2(-k * 0.6, -k), c + egui::vec2(k * 0.7, 0.0), c + egui::vec2(-k * 0.6, k)]
                        };
                        painter.add(egui::Shape::convex_polygon(pts, col, egui::Stroke::NONE));
                        // Changed and not saved: a dot by the arrow.
                        let name = match (host, &self.doc.lines.get(line).map(|l| &l.kind)) {
                            (Some(_), _) => fold_names.first().map(|(_, n)| n.clone()).unwrap_or_default(),
                            (None, Some(ldps_core::model::Kind::Ref(x))) => ldps_core::model::normalize_name(&x.file),
                            _ => String::new(),
                        };
                        let changed = if host.is_some() { self_dirty } else { changed_subs.contains(&name) };
                        if changed {
                            painter.circle_filled(c + egui::vec2(k * 1.1, -k * 0.9), (k * 0.45).max(2.0), ui.visuals().warn_fg_color);
                        }
                        if resp.clicked() {
                            fold_line = Some(line);
                        }
                        resp.on_hover_text(match (open, changed) {
                            (true, false) => "Fold the subfile away",
                            (true, true) => "Fold the subfile away (it has changes not saved yet)",
                            (false, false) => "Unfold the subfile here to edit it (Ctrl+click the line opens it in its tab)",
                            (false, true) => "Unfold the subfile here: it has changes not saved yet (Ctrl+click the line opens it in its tab)",
                        });
                        // After the line: what is unfolded, or that another
                        // line shows this file.
                        let at = egui::pos2(r.right() + 3.0 * digit, r.center().y);
                        if open {
                            let seg = view.as_ref().and_then(|v| v.segs.iter().find(|s| s.block && s.ref_line == line));
                            let locked = seg.is_some_and(|s| s.locked);
                            let note = if locked {
                                format!("{name}: library file, read-only")
                            } else if changed {
                                format!("{name}: changed, not saved (Ctrl+S saves it with the part)")
                            } else {
                                format!("{name}: edits here go to this file")
                            };
                            let tone = if changed { ui.visuals().warn_fg_color } else { block };
                            let rect = painter.text(at, egui::Align2::LEFT_CENTER, note, small.clone(), tone);
                            let mut x = rect.right() + 2.0 * digit;
                            let mut link = |label: &str, tip: &str, key: &str| {
                                let r2 = painter.text(egui::pos2(x, r.center().y), egui::Align2::LEFT_CENTER, label, small.clone(), p.text);
                                let resp = ui.interact(r2.expand(2.0), id.with((key, line)), egui::Sense::click());
                                if resp.hovered() {
                                    painter.hline(r2.x_range(), r2.bottom(), egui::Stroke::new(1.0, p.text));
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                x = r2.right() + 2.0 * digit;
                                resp.on_hover_text(tip).clicked()
                            };
                            if locked && link("[Edit anyway]", "Unlock this library file for editing", "unlock") {
                                unlock_tab = seg.map(|s| s.tab.unwrap_or(cur_id));
                            }
                            if link("[In context]", "Open it in its own tab, drawn in the part with the rest faded (Alt+Enter)", "context") {
                                context_line = Some(line);
                            }
                        } else if let Some((at_line, _)) = fold_names.iter().find(|(_, n)| *n == name) {
                            painter.text(at, egui::Align2::LEFT_CENTER, format!("same file as unfolded at line {}", at_line + 1), small.clone(), Color32::GRAY);
                        }
                    }
                }
                // A library file's rows, greyed.
                for seg in view.iter().flat_map(|v| &v.segs).filter(|s| s.block && s.locked) {
                    if let Some(r) = rows_rect(seg.first_row, seg.rows) {
                        painter.rect_filled(r, 0.0, ui.visuals().panel_fill.gamma_multiply(0.45));
                    }
                }
                // The find match, outlined (the editor may not have the keyboard).
                if let Some((a, b)) = find_hit {
                    let (ra, rb) = (out.galley.pos_from_cursor(CCursor::new(a)), out.galley.pos_from_cursor(CCursor::new(b)));
                    let r = egui::Rect::from_min_max(ra.left_top(), egui::pos2(rb.right().max(ra.left() + 2.0), ra.bottom())).translate(out.galley_pos.to_vec2());
                    let c = ui.visuals().warn_fg_color;
                    ui.painter().rect(r.expand(1.0), 2.0, c.gamma_multiply(0.25), egui::Stroke::new(1.5, c), egui::StrokeKind::Outside);
                }
                if let Some((a, _, _)) = self.jump.take()
                    && let Some(mut r) = row_start(to_row(&view, a))
                {
                    // A find match far along its line is what to show.
                    if let Some((_, b)) = find_hit {
                        let hit = out.galley.pos_from_cursor(CCursor::new(b)).translate(out.galley_pos.to_vec2());
                        if r.y_range().contains(hit.center().y) {
                            (r.min.x, r.max.x) = (hit.left(), hit.left() + 1.0);
                        }
                    }
                    ui.scroll_to_rect(r, Some(egui::Align::Center));
                }
                // A row of the shown text (one inside an unfolded subfile).
                if let Some(row) = self.scroll_row.take().and_then(row_start) {
                    ui.scroll_to_rect(row, Some(egui::Align::Center));
                }
            });
        });

        // Where the caret is on screen, for the names offered there.
        let caret_at = self.agent.text.as_ref().zip(cursor).map(|((g, pos, _), c)| g.pos_from_cursor(c.primary).translate(pos.to_vec2()));

        if let Some((row, line, at)) = colour_click {
            self.panes.colour_pop = Some(ColourPop { row, line, at, search: String::new(), opened: false });
        }
        if let Some((row, code)) = self.colour_popover(ui.ctx(), buf.as_deref()) {
            self.set_row_colour(view.as_ref(), buf.as_deref(), row, code);
            return;
        }
        if let Some(t) = unlock_tab
            && let Some(i) = self.tabs.index_of(t)
        {
            self.tabs.list[i].locked = false;
            self.highlight_cache = None;
        }
        if let Some(l) = context_line {
            if host.is_some() {
                // Already the file edited: show its own text, in its tab.
                self.inline_host = None;
                self.tabs.current_mut().in_background = false;
            } else {
                self.open_subfile(l);
            }
            return;
        }
        if let Some((tab, l)) = open_line {
            // A line of an unfolded subfile: open what it refers to from there.
            if let Some(i) = tab.and_then(|t| self.tabs.index_of(t)) {
                self.activate(i);
            }
            self.open_subfile(l);
            return;
        }
        if let Some(l) = fold_line {
            if host.is_some() {
                self.fold_hosted();
            } else {
                self.toggle_fold(l);
            }
            return;
        }
        if changed {
            match (&view, &buf) {
                (Some(v), Some(new)) => {
                    if let super::inline::Applied::Refused(why) = self.apply_inline_edit(v, new, self.panes.inline_cursor.1) {
                        self.set_status(format!("Not changed: {why}"));
                        self.highlight_cache = None;
                    }
                }
                _ => {
                    self.history.record(&self.last_text, "Typing");
                    self.rebuild();
                    self.last_text = self.text.clone();
                }
            }
        }
        if let Some(r) = text_resp {
            r.context_menu(|ui| {
                use crate::actions::Action::*;
                self.menu_item(ui, FrameLines);
                ui.separator();
                for a in [ToggleComment, Hide, ShowAll] {
                    self.menu_item(ui, a);
                }
            });
        }
        self.complete_follow(ui.ctx(), id, view.as_ref(), buf.as_deref(), cursor, caret_at, changed && !pasted);
        if self.complete_ui(ui.ctx(), id, complete_key, view.as_ref(), buf.as_deref(), caret_at) {
            return;
        }
        // The text cursor selects lines, but only when it moves, so a
        // selection made in 3D is not overwritten.
        if let Some(range) = cursor {
            let key = (range.primary.index.0, range.secondary.index.0);
            if self.last_cursor != Some(key) {
                self.last_cursor = Some(key);
                let shown: &str = buf.as_deref().unwrap_or(&self.text);
                let (a, b) = (line_of_char(shown, key.0), line_of_char(shown, key.1));
                // A selection that ends where a line starts has nothing of it.
                let starts_line = |at: usize| at > 0 && shown.chars().nth(at - 1) == Some('\n');
                let rows = a.min(b)..=a.max(b) - (a != b && starts_line(key.0.max(key.1))) as usize;
                match &view {
                    None => {
                        self.cursor_line = a;
                        self.sel.lines = rows.collect();
                    }
                    Some(v) => {
                        self.panes.inline_cursor = (a, v.segs.iter().position(|s| a >= s.first_row && a < s.first_row + s.rows));
                        match v.line_of_row(a) {
                            // Editing a subfile in place, a click on a line of
                            // the part: back to the part (as a click on its
                            // geometry in 3D), the line selected there. The
                            // text stays as it is: the part with the subfile
                            // unfolded.
                            (Some(t), l) if v.host == Some(t) && pressed => {
                                let lines: std::collections::BTreeSet<usize> = rows
                                    .filter_map(|r| match v.line_of_row(r) {
                                        (Some(u), l) if u == t => Some(l),
                                        _ => None,
                                    })
                                    .collect();
                                if let Some(i) = self.tabs.index_of(t) {
                                    let camera = self.viewport.camera;
                                    self.activate(i);
                                    self.viewport.keep_camera(camera);
                                    self.cursor_line = l;
                                    self.sel = super::Selection { lines, ..Default::default() };
                                    self.inline_focus = None;
                                    self.panes.inline_cursor = (a, None);
                                    // The same text: the cursor stays where it was clicked.
                                    self.text_select = Some((key.1, key.0));
                                    self.set_status(format!("Editing {}", self.tab_title(i)));
                                }
                            }
                            (None, l) => {
                                self.cursor_line = l;
                                self.inline_focus = None;
                                self.sel.lines = rows.filter_map(|r| match v.line_of_row(r) {
                                    (None, l) => Some(l),
                                    _ => None,
                                })
                                .collect();
                            }
                            (Some(t), _) => {
                                self.cursor_line = v.seg_of_row(a).map_or(self.cursor_line, |s| s.ref_line);
                                let lines = rows
                                    .filter_map(|r| match v.line_of_row(r) {
                                        (Some(u), l) if u == t => Some(l),
                                        _ => None,
                                    })
                                    .collect();
                                self.inline_focus = Some((t, lines));
                                self.sel.lines.clear();
                            }
                        }
                    }
                }
            }
        }
    }

    /// Bring the editor's marks up to date; returns a key that changes
    /// whenever the selection highlights do.
    fn update_editor_marks(&mut self, dark: bool) -> u64 {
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
        m.hidden = self.hidden_idx.clone();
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
            m.swatches = Self::swatches(&self.colours, &self.doc);
        }
        key.1
    }

    /// Per line, the colour its colour number stands for.
    pub(super) fn swatches(colours: &ldps_core::colours::Colours, doc: &ldps_core::Document) -> Vec<Option<Color32>> {
        use ldps_core::model::{Colour, Kind};
        // 16 and 24 show the colours LDConfig.ldr gives them (Main_Colour
        // #FFFF80, Edge_Colour #7F7F7F), as other LDraw editors do, not
        // the main colour the 3D view uses.
        let own = |code: u32, fallback: [u8; 3]| colours.get(code).map_or(fallback, |d| [d.value[0], d.value[1], d.value[2]]);
        let (c16, c24) = (own(16, [0xFF, 0xFF, 0x80]), own(24, [0x7F, 0x7F, 0x7F]));
        doc.lines
            .iter()
            .map(|l| {
                if !matches!(l.kind, Kind::Ref(_) | Kind::Line(_) | Kind::Tri(_) | Kind::Quad(_) | Kind::Cond(_)) {
                    return None;
                }
                let c = match l.colour? {
                    Colour::Code(16) => c16,
                    Colour::Code(24) => c24,
                    c => {
                        let v = colours.face_rgba(c);
                        [v[0], v[1], v[2]]
                    }
                };
                Some(Color32::from_rgb(c[0], c[1], c[2]))
            })
            .collect()
    }

    /// The problems to list, and the selection filter: whether something is
    /// selected, whether only its problems show, and how many it has.
    pub(super) fn problem_rows(&mut self) -> (Vec<usize>, bool, bool, usize) {
        let show_info = self.settings.show_info_issues;
        let has_sel = !self.sel.lines.is_empty() || !self.sel.verts.is_empty();
        // Only when asked for: the lines selected and those using a selected vertex.
        let only_sel = has_sel && self.panes.problems_selected;
        let in_sel = |line: Option<usize>| {
            line.is_some_and(|l| {
                self.sel.lines.contains(&l)
                    || (!self.sel.verts.is_empty()
                        && self.doc.lines.get(l).is_some_and(|x| x.kind.vertices().iter().any(|v| self.sel.verts.contains(v))))
            })
        };
        let of_sel = if has_sel { (0..self.issues.len()).filter(|&i| in_sel(self.issues[i].line)).count() } else { 0 };
        let shown: Vec<usize> = (0..self.issues.len())
            .filter(|&i| show_info || self.issues[i].severity > Severity::Info)
            // The whole part's rounding shows whatever is selected.
            .filter(|&i| !only_sel || self.issues[i].is_precision_sum() || in_sel(self.issues[i].line))
            .collect();
        (shown, has_sel, only_sel, of_sel)
    }

    fn history_pane(&mut self, ui: &mut egui::Ui) {
        let w = ui.available_width();
        egui::ScrollArea::vertical().auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
            ui.set_max_width(w);
            if let Some(n) = self.history_list(ui) {
                self.history_go(n);
            }
        });
    }

    /// Every step of this file's history, oldest at the top, the current
    /// state highlighted, the steps that can be redone below it in italics.
    /// Returns how far to go: negative back, positive forward.
    pub(super) fn history_list(&self, ui: &mut egui::Ui) -> Option<isize> {
        let ago = |t: std::time::Instant| {
            let s = t.elapsed().as_secs();
            match s {
                0..=59 => "just now".to_string(),
                60..=3599 => format!("{} min ago", s / 60),
                _ => format!("{} h ago", s / 3600),
            }
        };
        let undo: Vec<(String, std::time::Instant)> = self.history.undo_steps().map(|(l, t)| (l.to_string(), t)).collect();
        let redo: Vec<(String, std::time::Instant)> = self.history.redo_steps().map(|(l, t)| (l.to_string(), t)).collect();
        let mut go: Option<isize> = None;
        let total = undo.len() + redo.len();
        let num_w = 12.0 + 8.0 * total.to_string().len() as f32;
        // One full-width row: its number, what changed, and when; striped,
        // the current state highlighted with a bar, steps to redo faint.
        let row = |ui: &mut egui::Ui, k: usize, current: bool, redo: bool, label: &str, when: String| -> bool {
            let h = 24.0;
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width().max(100.0), h), egui::Sense::click());
            let v = ui.visuals();
            let p = ui.painter();
            if current {
                p.rect_filled(rect, 3.0, v.selection.bg_fill.gamma_multiply(0.55));
                p.rect_filled(egui::Rect::from_min_size(rect.min, egui::vec2(3.0, h)), 1.0, v.selection.stroke.color);
            } else if resp.hovered() {
                p.rect_filled(rect, 3.0, v.widgets.hovered.weak_bg_fill);
            } else if k % 2 == 1 {
                p.rect_filled(rect, 0.0, v.faint_bg_color);
            }
            let y = rect.center().y;
            let weak = v.weak_text_color();
            let text = if current { v.strong_text_color() } else if redo { weak } else { v.text_color() };
            p.text(egui::pos2(rect.left() + num_w - 4.0, y), egui::Align2::RIGHT_CENTER, k.to_string(), FontId::monospace(12.0), weak);
            // Italics for the steps that can be redone.
            let mut job = egui::text::LayoutJob::default();
            job.append(label, 0.0, egui::TextFormat { font_id: FontId::proportional(14.0), color: text, italics: redo, ..Default::default() });
            let when = p.text(egui::pos2(rect.right() - 8.0, y), egui::Align2::RIGHT_CENTER, when, FontId::proportional(12.0), weak);
            // Cut short rather than drawn over the time.
            job.wrap = egui::text::TextWrapping::truncate_at_width((when.left() - rect.left() - num_w - 16.0).max(0.0));
            let g = ui.fonts_mut(|f| f.layout_job(job));
            p.galley(egui::pos2(rect.left() + num_w + 8.0, y - g.size().y / 2.0), g, text);
            let r = resp.on_hover_text(if current {
                "This is where you are"
            } else if redo {
                "Redo up to here"
            } else {
                "Go back to here"
            });
            r.clicked() && !current
        };
        ui.spacing_mut().item_spacing.y = 0.0;
        if row(ui, 0, undo.is_empty(), false, "Opened", String::new()) {
            go = Some(-(undo.len() as isize));
        }
        for (i, (label, when)) in undo.iter().enumerate() {
            let back = undo.len() - 1 - i;
            if row(ui, i + 1, back == 0, false, label, ago(*when)) {
                go = Some(-(back as isize));
            }
        }
        for (i, (label, when)) in redo.iter().enumerate() {
            if row(ui, undo.len() + i + 1, false, true, label, ago(*when)) {
                go = Some(i as isize + 1);
            }
        }
        if undo.is_empty() && redo.is_empty() {
            ui.add_space(6.0);
            ui.label(RichText::new("Nothing changed yet.").weak());
        }
        go
    }

    /// Go back (negative) or forward through the history.
    pub(super) fn history_go(&mut self, n: isize) {
        for _ in 0..n.unsigned_abs() {
            if n < 0 { self.undo() } else { self.redo() }
        }
    }

    fn library_pane(&mut self, ui: &mut egui::Ui) {
        let Some(lib) = self.library.clone() else {
            ui.label(super::no_library(&self.settings));
            if ui.button("Open settings").clicked() {
                self.settings_ui.open_at(&self.settings, &self.keymap, super::settings_ui::Page::Library);
            }
            return;
        };
        let Some(entries) = self.panes.lib_list.get(&lib, ui.ctx()) else {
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
        let key = (self.panes.lib_search.to_lowercase(), self.panes.lib_kind, Arc::as_ptr(&entries) as usize);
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
        let w = ui.available_width();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, row_h, n, |ui, rows| {
            ui.set_max_width(w);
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
        if let Some(name) = insert {
            self.insert_line(format!("1 16 0 0 0 1 0 0 0 1 0 0 0 1 {}", liblist::in_reference(&name)), "Insert part");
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
        let used = self.colours_used_row(ui);
        ui.add(egui::TextEdit::singleline(&mut self.panes.colour_search).hint_text("Search colours").desired_width(f32::INFINITY));
        ui.add_space(4.0);
        let search = self.panes.colour_search.to_lowercase();
        let pick = self.colour_grid(ui, &search).or(used);
        self.pick_colour(pick);
    }

    /// Do what a click (false) or right-click (true) on a colour is for.
    pub(super) fn pick_colour(&mut self, pick: Option<(u32, bool)>) {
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

    /// The colours this file uses, to swap between them without a search. By
    /// number, so that a box stays in its place while colours change.
    pub(super) fn colours_used_row(&mut self, ui: &mut egui::Ui) -> Option<(u32, bool)> {
        if self.panes.colours_used.as_ref().is_none_or(|(v, _)| *v != self.version) {
            self.panes.colours_used = Some((self.version, super::tools::colours_used(self.doc.lines.iter())));
        }
        let used = &self.panes.colours_used.as_ref()?.1;
        if used.is_empty() {
            return None;
        }
        let mut pick = None;
        ui.add_space(4.0);
        ui.label(RichText::new("In this part").strong());
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(3.0, 3.0);
            for &(code, n) in used {
                let about = format!("{}\nUsed by {n} line{}", self.colour_name(code), if n == 1 { "" } else { "s" });
                pick = pick.or(self.colour_box(ui, code, about));
            }
        });
        ui.add_space(6.0);
        pick
    }

    /// One colour as a box; a click (false) or right-click (true) on it.
    fn colour_box(&self, ui: &mut egui::Ui, code: u32, about: String) -> Option<(u32, bool)> {
        // 16 looks as the 3D view shows it.
        let shown = if code == 16 { self.main_colour } else { code };
        let value = self.colours.face_rgba(Colour::Code(shown));
        let (rect, r) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::click());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &about));
        ui.painter().rect_filled(rect, 3.0, Color32::from_rgb(value[0], value[1], value[2]));
        if value[3] < 255 {
            // Transparent: a diagonal stripe.
            ui.painter()
                .line_segment([rect.left_bottom(), rect.right_top()], egui::Stroke::new(2.0, Color32::from_white_alpha(120)));
        }
        if code == 16 {
            let ink = if value[..3].iter().map(|&c| c as u32).sum::<u32>() > 380 { Color32::BLACK } else { Color32::WHITE };
            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "16", egui::FontId::proportional(11.0), ink);
        }
        if code == self.tools.new_colour {
            // The colour for new faces: a dot in the corner.
            ui.painter().circle(rect.right_top() + egui::vec2(-5.0, 5.0), 3.5, Color32::WHITE, egui::Stroke::new(1.0, Color32::BLACK));
        }
        let stroke = if r.hovered() || code == self.main_colour {
            egui::Stroke::new(2.0, ui.visuals().strong_text_color())
        } else {
            egui::Stroke::new(1.0, Color32::from_black_alpha(80))
        };
        ui.painter().rect_stroke(rect, 3.0, stroke, egui::StrokeKind::Inside);
        let r = r.on_hover_text(about);
        if r.clicked() {
            Some((code, false))
        } else {
            // 16 cannot look like itself.
            (r.secondary_clicked() && code != 16).then_some((code, true))
        }
    }

    /// Whether a colour matches a search: by name (any order of words) or code.
    fn colour_matches(code: u32, name: &str, search: &str) -> bool {
        let name = name.to_lowercase().replace('_', " ");
        search.is_empty() || code.to_string() == search.trim() || search.split_whitespace().all(|w| name.contains(w))
    }

    /// 16, 24 and every colour of the table as boxes; a click (false) or
    /// right-click (true) on one.
    fn colour_grid(&self, ui: &mut egui::Ui, search: &str) -> Option<(u32, bool)> {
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
                if !Self::colour_matches(code, &def.name, search) {
                    continue;
                }
                pick = pick.or(self.colour_box(ui, code, format!("{code}  {}", def.name.replace('_', " "))));
            }
        });
        pick
    }

    /// The colour picker opened from the text: a search box and the colours
    /// as a list with their names. Returns the row and the colour picked.
    fn colour_popover(&mut self, ctx: &egui::Context, shown: Option<&str>) -> Option<(usize, u32)> {
        let pop = self.panes.colour_pop.as_mut()?;
        let shown = shown.unwrap_or(&self.text);
        // The line changed under it (an edit, an undo): close.
        if shown.split('\n').nth(pop.row).map(|l| l.trim_end_matches('\r')) != Some(pop.line.as_str()) {
            self.panes.colour_pop = None;
            return None;
        }
        let current = colour_token(&pop.line).map(|r| pop.line.chars().skip(r.start).take(r.len()).collect::<String>()).unwrap_or_default();
        let mut pick = None;
        let mut close = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let first = !pop.opened;
        pop.opened = true;
        let colours = &self.colours;
        let area = egui::Area::new(egui::Id::unique("ldps-colour-pop")).order(egui::Order::Foreground).fixed_pos(pop.at + egui::vec2(0.0, 2.0)).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
                ui.set_width(280.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("Colour of line {}", pop.row + 1)).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(format!("now {current}")).weak());
                    });
                });
                ui.add_space(4.0);
                let r = ui.add(egui::TextEdit::singleline(&mut pop.search).hint_text("Search by name or number").desired_width(f32::INFINITY));
                if first {
                    r.request_focus();
                }
                let search = pop.search.to_lowercase();
                let mut list: Vec<(u32, String, Color32)> = vec![];
                for (code, name) in [(16u32, "Main colour"), (24, "Edge colour")] {
                    if Self::colour_matches(code, name, &search) {
                        list.push((code, name.into(), Color32::TRANSPARENT));
                    }
                }
                for (code, def) in colours.sorted() {
                    if code != 16 && code != 24 && Self::colour_matches(code, &def.name, &search) {
                        list.push((code, def.name.replace('_', " "), Color32::from_rgb(def.value[0], def.value[1], def.value[2])));
                    }
                }
                // Enter takes the first.
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    pick = list.first().map(|x| x.0);
                }
                ui.add_space(4.0);
                egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                    if list.is_empty() {
                        ui.label(RichText::new("No colour of that name").weak());
                    }
                    for (code, name, c) in list {
                        let h = 22.0;
                        let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), h), egui::Sense::click());
                        if resp.hovered() || code.to_string() == current {
                            ui.painter().rect_filled(rect, 4.0, ui.visuals().widgets.hovered.weak_bg_fill);
                        }
                        let sw = egui::Rect::from_min_size(rect.min + egui::vec2(4.0, 3.0), egui::vec2(h - 6.0, h - 6.0));
                        if c == Color32::TRANSPARENT {
                            ui.painter().rect_stroke(sw, 3.0, egui::Stroke::new(1.0, ui.visuals().text_color()), egui::StrokeKind::Inside);
                        } else {
                            ui.painter().rect_filled(sw, 3.0, c);
                        }
                        ui.painter().text(egui::pos2(sw.right() + 8.0, rect.center().y), egui::Align2::LEFT_CENTER, format!("{code:>4}  {name}"), egui::FontId::monospace(12.0), ui.visuals().text_color());
                        if resp.clicked() {
                            pick = Some(code);
                        }
                    }
                });
            });
        });
        // A click anywhere else closes it (not the click that opened it).
        if !first && ctx.input(|i| i.pointer.any_pressed()) && ctx.pointer_interact_pos().is_some_and(|p| !area.response.rect.contains(p)) {
            close = true;
        }
        let row = pop.row;
        if close || pick.is_some() {
            self.panes.colour_pop = None;
        }
        pick.map(|c| (row, c))
    }

    /// Give a row of the shown text another line, as one undo step. Returns
    /// the shown text after it, or None when it was refused (the status says why).
    pub(super) fn set_row(&mut self, view: Option<&super::inline::View>, shown: Option<&str>, row: usize, line: &str, label: &str, seg: Option<usize>) -> Option<String> {
        let shown = shown.unwrap_or(&self.text);
        let mut lines: Vec<&str> = shown.split('\n').collect();
        *lines.get_mut(row)? = line;
        let new = lines.join("\n");
        match view {
            Some(v) => {
                if let super::inline::Applied::Refused(why) = self.apply_inline_edit(v, &new, seg) {
                    self.set_status(format!("Not changed: {why}"));
                    return None;
                }
            }
            None => {
                self.text = new.clone();
                self.history.record(&self.last_text, label);
                self.rebuild();
                self.last_text = self.text.clone();
            }
        }
        self.highlight_cache = None;
        Some(new)
    }

    /// Give a row of the text another colour number.
    pub(super) fn set_row_colour(&mut self, view: Option<&super::inline::View>, shown: Option<&str>, row: usize, code: u32) {
        if self.refuse_in_review() {
            return;
        }
        let Some(line) = shown.unwrap_or(&self.text).split('\n').nth(row) else { return };
        let Some(t) = colour_token(line) else { return };
        let mut line = line.to_string();
        let start: usize = line.chars().take(t.start).map(char::len_utf8).sum();
        let end: usize = line.chars().take(t.end).map(char::len_utf8).sum();
        line.replace_range(start..end, &code.to_string());
        let name = self.colours.name(code).map(|n| n.replace('_', " ")).unwrap_or_else(|| ["Main colour", "Edge colour"][(code == 24) as usize].into());
        if self.set_row(view, shown, row, &line, "Colour", None).is_none() {
            return;
        }
        self.set_status(format!("Line {}: colour {code} {name}", row + 1));
    }
}

#[cfg(test)]
mod colour_pop_tests {
    use super::*;
    use crate::actions::Keymap;
    use crate::dock::Dock;
    use crate::settings::Settings;

    #[test]
    fn the_colour_number_is_found_on_lines_of_type_1_to_5_only() {
        assert_eq!(colour_token("3 16 0 0 0 1 0 0 0 1 0"), Some(2..4));
        assert_eq!(colour_token("  2   4 0 0 0 1 1 1"), Some(6..7));
        assert_eq!(colour_token("0 // 16 x"), None);
        assert_eq!(colour_token("4"), None);
    }

    fn frame(app: &mut App, ctx: &egui::Context, events: Vec<egui::Event>) {
        let raw = egui::RawInput { events, ..Default::default() };
        ctx.run_ui(raw, |ui| app.editor(ui)).drop_without_applying_deltas();
    }

    #[test]
    fn searching_the_popover_and_enter_sets_the_lines_colour() {
        let mut app = App::bare(Settings::default(), Keymap::default(), None, Dock::default(), None);
        app.set_text("0 Test\n3 16 0 0 0 10 0 0 0 10 0\n2 24 0 0 0 1 1 1".into(), true);
        let ctx = egui::Context::default();
        frame(&mut app, &ctx, vec![]);
        app.panes.colour_pop =
            Some(ColourPop { row: 1, line: "3 16 0 0 0 10 0 0 0 10 0".into(), at: egui::pos2(40.0, 40.0), search: String::new(), opened: false });
        frame(&mut app, &ctx, vec![]);
        frame(&mut app, &ctx, vec![egui::Event::Text("edge".into())]);
        assert_eq!(app.panes.colour_pop.as_ref().unwrap().search, "edge");
        let enter = egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() };
        frame(&mut app, &ctx, vec![enter]);
        assert!(app.panes.colour_pop.is_none());
        assert_eq!(app.text.lines().nth(1), Some("3 24 0 0 0 10 0 0 0 10 0"));
        assert_eq!(app.history.undo_label(), Some("Colour"));
        // Escape closes it without a change.
        app.panes.colour_pop = Some(ColourPop { row: 2, line: "2 24 0 0 0 1 1 1".into(), at: egui::pos2(40.0, 40.0), search: String::new(), opened: false });
        let esc = egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() };
        frame(&mut app, &ctx, vec![esc]);
        assert!(app.panes.colour_pop.is_none());
        assert_eq!(app.text.lines().nth(2), Some("2 24 0 0 0 1 1 1"));
    }
}
