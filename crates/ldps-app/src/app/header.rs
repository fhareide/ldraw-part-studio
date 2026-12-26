//! The Header panel: every header line as a field, kept in step with the
//! text. Changing a field rewrites only that line (or adds it where the
//! specification puts it); typing in the text updates the fields. Bursts of
//! typing in the fields are one undo step, like typing in the editor.

use super::App;
use eframe::egui;
use egui::{Color32, RichText};
use ldps_core::Severity;
use ldps_core::check::apply_fixes;
use ldps_core::header::KNOWN_LICENSES;
use ldps_core::header_edit::{
    BFC_VALUES, CATEGORIES, HeaderFields, HistoryEntry, OrgLine, QUALIFIERS, TYPES, first_word, name_folder, new_header, set_edits,
    tidy_edits, tidy_lines, today,
};
use ldps_core::model::TextEdit;

pub struct HeaderState {
    /// The single-line fields; the lists are in the buffers below.
    fields: HeaderFields,
    /// `!HELP` and `!KEYWORDS` as one line of text per header line. Kept
    /// apart so a new empty line survives while it is being typed.
    help: String,
    keywords: String,
    history: Vec<HistoryEntry>,
    /// The document version the fields were read from.
    seen_version: u64,
    /// The text right after the panel last wrote to it: when the text is
    /// still that, the fields are already up to date.
    written: Option<String>,
}

impl Default for HeaderState {
    fn default() -> Self {
        HeaderState {
            fields: HeaderFields::default(),
            help: String::new(),
            keywords: String::new(),
            history: vec![],
            seen_version: u64::MAX,
            written: None,
        }
    }
}

impl HeaderState {
    fn load(&mut self, f: HeaderFields) {
        self.help = f.help.join("\n");
        self.keywords = f.keywords.join("\n");
        self.history = f.history.iter().map(|h| HistoryEntry::parse(h)).collect();
        self.fields = f;
    }

    /// The fields as they are now in the panel.
    fn current(&self) -> HeaderFields {
        let mut f = self.fields.clone();
        f.help = self.help.lines().map(str::to_string).collect();
        f.keywords = self.keywords.lines().map(str::to_string).collect();
        f.history = self.history.iter().map(HistoryEntry::to_value).collect();
        f
    }
}

/// A label for the grid's first column, with a tooltip.
fn label(ui: &mut egui::Ui, text: &str, tip: &str) {
    ui.label(text).on_hover_text(tip);
}

fn wide(ui: &mut egui::Ui, s: &mut String, hint: &str) -> egui::Response {
    ui.add(egui::TextEdit::singleline(s).hint_text(hint).desired_width(f32::INFINITY))
}

impl App {
    /// The file's path or, for a subfile tab, its name in the part.
    fn header_file_name(&self) -> Option<String> {
        self.path.as_ref().map(|p| p.to_string_lossy().to_string()).or_else(|| self.tabs.current().ref_name.clone())
    }

    fn header_sync(&mut self) {
        let st = &mut self.panes.header;
        if st.seen_version == self.version {
            return;
        }
        st.seen_version = self.version;
        if st.written.as_deref() != Some(self.text.as_str()) {
            st.written = None;
            st.load(HeaderFields::read(&self.doc).0);
        }
    }

    /// Write the panel's fields into the text.
    fn header_write(&mut self) {
        let edits = set_edits(&self.doc, &self.panes.header.current());
        if edits.is_empty() {
            return;
        }
        let before = self.text.clone();
        self.commit_edits(&edits, "Edit header");
        if self.text == before {
            // Refused (a locked library file): show the text as it is.
            self.panes.header.load(HeaderFields::read(&self.doc).0);
        } else {
            self.panes.header.written = Some(self.text.clone());
        }
    }

    fn header_add(&mut self) {
        let file = self.header_file_name();
        let f = new_header(file.as_deref(), &self.settings.author_line(), &self.settings.default_license);
        let mut lines = tidy_lines(&f);
        lines.push(String::new());
        let at = self.doc.lines.iter().position(|l| l.kind != ldps_core::model::Kind::Empty).unwrap_or(0);
        self.commit_edits(&[TextEdit { line: at, remove: 0, insert: lines }], "Add header");
        self.jump = Some((at, at, true));
    }

    pub(super) fn header_pane(&mut self, ui: &mut egui::Ui) {
        // Shown, not changed, in Review mode.
        ui.add_enabled_ui(!self.reviewing(), |ui| self.header_pane_inner(ui));
    }

    fn header_pane_inner(&mut self, ui: &mut egui::Ui) {
        self.header_sync();
        let has_header = !HeaderFields::read(&self.doc).1.all().is_empty();
        if !has_header {
            ui.label("This file has no header.");
            if ui.button("Add a header").on_hover_text("Name from the file, author and license from Settings").clicked() {
                self.header_add();
            }
            return;
        }
        let mut tidy = false;
        let mut add_history = false;
        let shown = self.header_file_name().unwrap_or_else(|| "Unsaved file".into());
        // The menu on the right; the path takes the rest, cut short (whole
        // on hover) so a long one never makes the panel wider than it is.
        ui.horizontal(|ui| ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            super::viewheader::more_menu(ui, |ui| {
                if ui.button("Tidy header").on_hover_text("Standard order, with a blank line between groups").clicked() {
                    tidy = true;
                    ui.close();
                }
                if ui.button("Add history line").on_hover_text("A !HISTORY line dated today, with your name from Settings").clicked() {
                    add_history = true;
                    ui.close();
                }
            });
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add(egui::Label::new(egui::RichText::new(&shown).weak()).truncate()).on_hover_text(&shown);
            });
        }));
        ui.separator();

        let file = self.header_file_name();
        let me = self.settings.author_line();
        let license = self.settings.default_license.clone();
        let user = self.settings.user_name().to_string();
        let real = self.settings.author_name.trim().to_string();
        let before = self.panes.header.current();
        let st = &mut self.panes.header;
        if add_history {
            let who = if !user.is_empty() {
                format!("[{user}]")
            } else if !real.is_empty() {
                format!("{{{real}}}")
            } else {
                String::new()
            };
            st.history.push(HistoryEntry { date: today(), who, text: String::new() });
        }

        // A vertical scroll area grows to its content's width of the frame
        // before: held to the panel's width, rows wrap instead of overflowing.
        let w = ui.available_width();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.set_max_width(w);
            egui::Grid::new("header-grid").num_columns(2).spacing([8.0, 6.0]).striped(false).show(ui, |ui| {
                label(ui, "Description", "The first line. '~' for subparts, '=' for aliases, '|' for third-party parts");
                wide(ui, &mut st.fields.title, "Brick  2 x  4");
                ui.end_row();

                label(ui, "Name", "The file name, with s\\, 48\\ or 8\\ for files in those folders");
                ui.horizontal_wrapped(|ui| {
                    if let Some(path) = &file {
                        let base = path.rsplit(['/', '\\']).next().unwrap_or(path).to_string();
                        let kind = OrgLine::parse(&st.fields.ldraw_org).map(|o| o.kind).unwrap_or_default();
                        if ui.small_button("From file").on_hover_text("The file's own name, in the folder its type belongs in").clicked() {
                            st.fields.name = format!("{}{base}", name_folder(&kind));
                        }
                    }
                    wide(ui, &mut st.fields.name, "3001.dat");
                });
                ui.end_row();

                label(ui, "Author", "Real name, then [user name] on the Parts Tracker");
                ui.horizontal(|ui| {
                    if ui.small_button("Me").on_hover_text(format!("Use '{me}' (set it in Settings > New parts)")).clicked() {
                        st.fields.author = me.clone();
                    }
                    wide(ui, &mut st.fields.author, "Real Name [username]");
                });
                ui.end_row();

                label(ui, "Type", "!LDRAW_ORG: the file's type, qualifiers and release");
                match OrgLine::parse(&st.fields.ldraw_org) {
                    Some(mut o) => {
                        let was = o.clone();
                        ui.vertical(|ui| {
                            // Both rows wrap in a narrow panel.
                            ui.horizontal_wrapped(|ui| {
                                ui.checkbox(&mut o.unofficial, "Unofficial");
                                super::viewheader::wrap_for(ui, 110.0);
                                egui::ComboBox::from_id_salt("hdr-type").selected_text(o.kind.replace('_', " ")).show_ui(ui, |ui| {
                                    for t in TYPES {
                                        ui.selectable_value(&mut o.kind, t.to_string(), t.replace('_', " "));
                                    }
                                });
                                super::viewheader::wrap_for(ui, 110.0);
                                egui::ComboBox::from_id_salt("hdr-release")
                                    .selected_text(if o.release.is_empty() {
                                        "no release"
                                    } else {
                                        o.release.split(' ').next().unwrap_or("")
                                    })
                                    .show_ui(ui, |ui| {
                                        if ui.selectable_label(o.release.is_empty(), "no release").clicked() {
                                            o.release.clear();
                                        }
                                        if ui.selectable_label(o.release == "ORIGINAL", "ORIGINAL").clicked() {
                                            o.release = "ORIGINAL".into();
                                        }
                                        if ui.selectable_label(o.release.starts_with("UPDATE"), "UPDATE").clicked()
                                            && !o.release.starts_with("UPDATE")
                                        {
                                            o.release = format!("UPDATE {}-01", &today()[..4]);
                                        }
                                    });
                                if let Some(u) = o.release.strip_prefix("UPDATE ") {
                                    let mut u = u.to_string();
                                    if ui.add(egui::TextEdit::singleline(&mut u).desired_width(64.0).hint_text("YYYY-RR")).changed() {
                                        let u = u.trim();
                                        o.release = if u.is_empty() { "UPDATE 0000-00".into() } else { format!("UPDATE {u}") };
                                    }
                                }
                            });
                            ui.horizontal_wrapped(|ui| {
                                for q in QUALIFIERS {
                                    let mut on = o.qualifiers.iter().any(|x| x == q);
                                    // The deprecated one only shows when it is set.
                                    if *q == "Physical_Colour" && !on {
                                        continue;
                                    }
                                    if ui.checkbox(&mut on, q.replace('_', " ")).changed() {
                                        o.qualifiers.retain(|x| x != q);
                                        if on {
                                            o.qualifiers.push(q.to_string());
                                        }
                                    }
                                }
                            });
                        });
                        if o != was {
                            st.fields.ldraw_org = o.to_value();
                        }
                    }
                    None => {
                        wide(ui, &mut st.fields.ldraw_org, "Unofficial_Part");
                    }
                }
                ui.end_row();

                label(ui, "License", "!LICENSE");
                ui.horizontal(|ui| {
                    if ui.small_button("Default").on_hover_text(format!("Use '{license}' (set it in Settings > New parts)")).clicked() {
                        st.fields.license = license.clone();
                    }
                    let shown = if st.fields.license.is_empty() { "(none)".to_string() } else { st.fields.license.clone() };
                    egui::ComboBox::from_id_salt("hdr-license").width(ui.available_width()).truncate().selected_text(shown).show_ui(ui, |ui| {
                        for l in KNOWN_LICENSES {
                            ui.selectable_value(&mut st.fields.license, l.to_string(), *l);
                        }
                    });
                });
                ui.end_row();
                if !st.fields.license.is_empty() && !KNOWN_LICENSES.contains(&st.fields.license.as_str()) {
                    ui.label("");
                    wide(ui, &mut st.fields.license, "");
                    ui.end_row();
                }

                label(ui, "Help", "!HELP: one line per row, 50 characters at most");
                ui.add(egui::TextEdit::multiline(&mut st.help).desired_rows(1).desired_width(f32::INFINITY));
                ui.end_row();

                label(ui, "BFC", "Official parts are 'CERTIFY CCW'");
                egui::ComboBox::from_id_salt("hdr-bfc")
                    .width(ui.available_width().min(120.0))
                    .truncate()
                    .selected_text(if st.fields.bfc.is_empty() { "(none)" } else { &st.fields.bfc })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut st.fields.bfc, String::new(), "(none)");
                        for v in BFC_VALUES {
                            ui.selectable_value(&mut st.fields.bfc, v.to_string(), *v);
                        }
                    });
                ui.end_row();

                label(ui, "Category", "!CATEGORY: needed when the description's first word is not a category");
                let implied = first_word(&st.fields.title).to_string();
                let auto = if CATEGORIES.contains(&implied.as_str()) { format!("from description: {implied}") } else { "(none)".into() };
                let shown = if st.fields.category.is_empty() { auto.clone() } else { st.fields.category.clone() };
                egui::ComboBox::from_id_salt("hdr-category").width(ui.available_width().min(220.0)).truncate().selected_text(shown).height(320.0).show_ui(ui, |ui| {
                    ui.selectable_value(&mut st.fields.category, String::new(), auto);
                    for c in CATEGORIES {
                        ui.selectable_value(&mut st.fields.category, c.to_string(), *c);
                    }
                });
                ui.end_row();

                label(ui, "Keywords", "!KEYWORDS: comma-separated, one header line per row, 80 characters a line");
                ui.add(
                    egui::TextEdit::multiline(&mut st.keywords).desired_rows(1).desired_width(f32::INFINITY).hint_text("keyword, keyword"),
                );
                ui.end_row();

                label(ui, "Command line", "!CMDLINE");
                wide(ui, &mut st.fields.cmdline, "");
                ui.end_row();

                label(ui, "Preview", "!PREVIEW: colour x y z a b c d e f g h i. Left out for the default view");
                wide(ui, &mut st.fields.preview, "16 0 0 0 1 0 0 0 1 0 0 0 1");
                ui.end_row();
            });

            ui.add_space(6.0);
            ui.label(RichText::new("History").strong()).on_hover_text("!HISTORY: date, [user name] or {real name}, what changed");
            let mut remove = None;
            // In a narrow panel the text goes below the date and the name.
            let two_rows = ui.available_width() < 330.0;
            for (i, h) in st.history.iter_mut().enumerate() {
                ui.push_id(("header-history", i), |ui| {
                    let mut cross = |ui: &mut egui::Ui| {
                        if ui.small_button("🗙").on_hover_text("Remove this line").clicked() {
                            remove = Some(i);
                        }
                    };
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.add(egui::TextEdit::singleline(&mut h.date).desired_width(76.0).hint_text("YYYY-MM-DD"));
                        // What is left beside the cross.
                        let rest = ui.available_width() - 36.0;
                        ui.add(egui::TextEdit::singleline(&mut h.who).desired_width(if two_rows { rest.min(96.0) } else { 96.0 }).hint_text("[user]"));
                        if !two_rows {
                            let rest = ui.available_width() - 36.0;
                            ui.add(egui::TextEdit::singleline(&mut h.text).desired_width(rest));
                        }
                        cross(ui);
                    });
                    if two_rows {
                        wide(ui, &mut h.text, "What changed");
                    }
                });
            }
            if let Some(i) = remove {
                st.history.remove(i);
            }
        });

        if self.panes.header.current() != before {
            self.header_write();
        }
        if tidy {
            let edits = tidy_edits(&self.doc);
            self.commit_edits(&edits, "Tidy header");
        }
        self.header_problems(ui);
    }

    /// The header's own problems, with their fixes.
    fn header_problems(&mut self, ui: &mut egui::Ui) {
        let shown: Vec<usize> = (0..self.issues.len()).filter(|&i| self.issues[i].code.starts_with("header")).collect();
        if shown.is_empty() {
            return;
        }
        ui.separator();
        let mut fix = None;
        for idx in shown {
            let is = &self.issues[idx];
            ui.horizontal_wrapped(|ui| {
                let colour = match is.severity {
                    Severity::Error => Color32::from_rgb(230, 90, 90),
                    Severity::Warning => ui.visuals().warn_fg_color,
                    Severity::Info => Color32::GRAY,
                };
                ui.label(RichText::new("⚫").color(colour));
                if ui.link(&is.message).clicked()
                    && let Some(l) = is.line
                {
                    self.jump = Some((l, l, true));
                }
                if let Some(f) = &is.fix
                    && ui.small_button(&f.label).clicked()
                {
                    fix = Some(idx);
                }
            });
        }
        if let Some(idx) = fix {
            let issue = self.issues[idx].clone();
            self.apply_doc_change(|d| apply_fixes(d, std::slice::from_ref(&issue), |_| true), "Fix header");
        }
    }
}
