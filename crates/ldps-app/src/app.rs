//! The main window: text editor, 3D view and issues, all driven by one text.
//!
//! The text in the editor is the only state. Every change re-parses it,
//! re-checks it and rebuilds the mesh (subfiles stay cached). The cursor or
//! selection in the text highlights the matching geometry in 3D, and a click
//! in 3D selects the line that drew what was clicked.

mod geo;
mod tools;

use crate::editor::{Palette, highlight, line_char_range, line_of_char};
use crate::history::History;
use crate::viewport::Viewport;
use tools::{Selection, ToolState};
use eframe::egui;
use egui::text::{CCursor, CCursorRange};
use egui::{Color32, FontId, RichText};
use ldps_core::check::apply_fixes;
use ldps_core::colours::Colours;
use ldps_core::library::find_library;
use ldps_core::mesh::{Mesh, MeshBuilder, SubfileCache};
use ldps_core::model::{Colour, Eol};
use ldps_core::round::round_document;
use ldps_core::{CheckConfig, Context, Document, Issue, Library, Severity, check};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

const NEW_PART: &str = "0 Untitled part
0 Name: untitled.dat
0 Author: Your Name [username]
0 !LDRAW_ORG Unofficial_Part
0 !LICENSE Licensed under CC BY 4.0 : see CAreadme.txt

0 BFC CERTIFY CCW

1 16 0 0 0 1 0 0 0 1 0 0 0 1 stud.dat
4 16 -10 0 -10 10 0 -10 10 0 10 -10 0 10
4 16 -10 0 10 10 0 10 10 4 10 -10 4 10
2 24 -10 0 -10 10 0 -10
2 24 10 0 -10 10 0 10
2 24 10 0 10 -10 0 10
2 24 -10 0 10 -10 0 -10
";

pub struct App {
    path: Option<PathBuf>,
    text: String,
    saved_text: String,
    eol: Eol,
    library: Option<Arc<Library>>,
    colours: Colours,
    cache: SubfileCache,
    config: CheckConfig,
    main_colour: u32,

    doc: Document,
    issues: Vec<Issue>,
    marks: HashMap<usize, Severity>,
    mesh: Mesh,
    version: u64,
    build_ms: f64,

    sel: Selection,
    tools: ToolState,
    geo: geo::GeoState,
    history: History,
    /// The text after the last rebuild, to record typing for undo.
    last_text: String,
    /// The editor cursor range last frame, to notice when it moves.
    last_cursor: Option<(usize, usize)>,
    cursor_line: usize,
    /// Select this line range in the editor on the next frame.
    /// Select this line range in the editor; `true` also moves keyboard focus there.
    jump: Option<(usize, usize, bool)>,
    viewport: Viewport,
    show_info: bool,
    status: String,
    highlight_cache: Option<(u64, bool, Arc<egui::Galley>)>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, file: Option<PathBuf>) -> App {
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        let library = find_library().and_then(|root| Library::open(&root).ok()).map(Arc::new);
        let colours = library.as_ref().map(|l| l.colours.clone()).unwrap_or_default();
        let mut app = App {
            path: None,
            text: String::new(),
            saved_text: String::new(),
            eol: Eol::CrLf,
            library,
            colours,
            cache: SubfileCache::default(),
            config: CheckConfig::default(),
            main_colour: 71,
            doc: Document::parse(""),
            issues: vec![],
            marks: HashMap::new(),
            mesh: Mesh::default(),
            version: 0,
            build_ms: 0.0,
            sel: Selection::default(),
            tools: ToolState::default(),
            geo: geo::GeoState::default(),
            history: History::default(),
            last_text: String::new(),
            last_cursor: None,
            cursor_line: 0,
            jump: None,
            viewport: Viewport::default(),
            show_info: false,
            status: String::new(),
            highlight_cache: None,
        };
        match file {
            Some(p) => app.open(p),
            None => app.set_text(NEW_PART.to_string(), true),
        }
        app.status = match &app.library {
            Some(l) => format!("Library: {} ({} files)", l.root.display(), l.len()),
            None => "No LDraw library found (set LDRAWDIR)".into(),
        };
        app
    }

    fn open(&mut self, path: PathBuf) {
        match std::fs::read(&path) {
            Ok(bytes) => {
                let doc = Document::from_bytes(&bytes);
                self.eol = doc.eol;
                // The editor works with \n; the file's own line ending is restored on save.
                let text = doc.lines.iter().map(|l| l.raw.as_str()).collect::<Vec<_>>().join("\n")
                    + if doc.final_newline { "\n" } else { "" };
                self.path = Some(path);
                self.cache.clear();
                self.set_text(text, true);
                self.viewport.reframe();
            }
            Err(e) => self.status = format!("Could not open {}: {e}", path.display()),
        }
    }

    fn save(&mut self, save_as: bool) {
        let path = match (&self.path, save_as) {
            (Some(p), false) => Some(p.clone()),
            _ => rfd::FileDialog::new()
                .add_filter("LDraw", &["dat", "ldr", "mpd"])
                .set_file_name(self.path.as_ref().and_then(|p| p.file_name()).map_or("untitled.dat".into(), |n| n.to_string_lossy().to_string()))
                .save_file(),
        };
        let Some(path) = path else { return };
        let out = match self.eol {
            Eol::CrLf => self.text.replace('\n', "\r\n"),
            Eol::Lf => self.text.clone(),
        };
        match std::fs::write(&path, out) {
            Ok(()) => {
                self.saved_text = self.text.clone();
                self.status = format!("Saved {}", path.display());
                self.path = Some(path);
                self.rebuild();
            }
            Err(e) => self.status = format!("Could not save: {e}"),
        }
    }

    fn set_text(&mut self, text: String, as_saved: bool) {
        if as_saved {
            self.saved_text = text.clone();
            self.history.clear();
            self.sel = Selection::default();
            self.tools.grab = None;
        }
        self.text = text;
        self.rebuild();
        self.last_text = self.text.clone();
    }

    /// Replace the text as one undo step.
    fn commit(&mut self, text: String, label: &str) {
        if text == self.text {
            return;
        }
        self.history.record(&self.text, label);
        self.text = text;
        self.rebuild();
        self.last_text = self.text.clone();
    }

    fn undo(&mut self) {
        if let Some((text, label)) = self.history.undo(&self.text) {
            self.text = text;
            self.rebuild();
            self.last_text = self.text.clone();
            self.status = format!("Undo {label}");
        }
    }

    fn redo(&mut self) {
        if let Some((text, label)) = self.history.redo(&self.text) {
            self.text = text;
            self.rebuild();
            self.last_text = self.text.clone();
            self.status = format!("Redo {label}");
        }
    }

    /// Re-parse, re-check and rebuild the mesh from the text.
    fn rebuild(&mut self) {
        let t0 = Instant::now();
        self.doc = Document::parse(&self.text);
        let name = self.path.as_ref().map(|p| p.to_string_lossy().to_string());
        let base_dir = self.path.as_ref().and_then(|p| p.parent()).map(|p| p.to_path_buf());
        let ctx = Context {
            file_name: name.as_deref(),
            base_dir: base_dir.as_deref(),
            library: self.library.as_deref(),
        };
        self.issues = check(&self.doc, &ctx, &self.config);
        self.issues.sort_by_key(|i| (std::cmp::Reverse(i.severity), i.line));
        self.marks.clear();
        for i in &self.issues {
            if let Some(l) = i.line {
                let m = self.marks.entry(l).or_insert(i.severity);
                *m = (*m).max(i.severity);
            }
        }
        let mut builder = MeshBuilder {
            library: self.library.as_deref(),
            colours: &self.colours,
            base_dir: base_dir.as_deref(),
            main_colour: Colour::Code(self.main_colour),
            cache: &mut self.cache,
        };
        self.mesh = builder.build(&self.doc);
        self.version += 1;
        let n = self.doc.lines.len();
        self.sel.lines.retain(|&l| l < n);
        if !self.sel.verts.is_empty() && self.tools.grab.is_none() {
            let users = ldps_core::edit::vertex_users(&self.doc);
            self.sel.verts.retain(|v| users.contains_key(v));
        }
        self.build_ms = t0.elapsed().as_secs_f64() * 1000.0;
    }

    fn apply_doc_change(&mut self, f: impl FnOnce(&mut Document) -> usize, what: &str) {
        let mut doc = self.doc.clone();
        let n = f(&mut doc);
        if n > 0 {
            self.commit(doc.to_text(), what);
        }
        self.status = format!("{what}: {n} change(s)");
    }

    fn fix_all(&mut self) {
        let mut total = 0;
        for _ in 0..5 {
            let issues = self.issues.clone();
            let mut doc = self.doc.clone();
            let n = apply_fixes(&mut doc, &issues, |i| i.severity > Severity::Info || i.code == "precision");
            if n == 0 {
                break;
            }
            total += n;
            self.commit(doc.to_text(), "Fix all");
        }
        self.status = format!("Fix all: {total} fix(es) applied");
    }

    fn title(&self) -> String {
        let name = self.path.as_ref().and_then(|p| p.file_name()).map_or("untitled.dat".into(), |n| n.to_string_lossy().to_string());
        let dirty = if self.text != self.saved_text { " *" } else { "" };
        format!("{name}{dirty} - LDraw Part Studio")
    }

    fn menu(&mut self, ui: &mut egui::Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("File", |ui| {
                if ui.button("New").clicked() {
                    self.path = None;
                    self.set_text(NEW_PART.into(), true);
                    self.viewport.reframe();
                }
                if ui.button("Open...  Ctrl+O").clicked() {
                    if let Some(p) = rfd::FileDialog::new().add_filter("LDraw", &["dat", "ldr", "mpd"]).pick_file() {
                        self.open(p);
                    }
                }
                if ui.button("Save  Ctrl+S").clicked() {
                    self.save(false);
                }
                if ui.button("Save as...").clicked() {
                    self.save(true);
                }
            });
            ui.menu_button("View", |ui| {
                let o = &mut self.viewport.options;
                ui.checkbox(&mut o.bfc, "BFC (green front, red back, blue uncertified)");
                ui.checkbox(&mut o.edges, "Edge lines");
                ui.checkbox(&mut o.conds, "Conditional lines");
                if ui.button("Frame all  F").clicked() {
                    self.viewport.reframe();
                    self.version += 1;
                }
            });
            ui.menu_button("Tools", |ui| {
                if ui.button("Geometry tools...").clicked() {
                    self.geo.open = true;
                }
                if ui.button("Fix all").clicked() {
                    self.fix_all();
                }
                let p = self.config.precision;
                if ui.button(format!("Round all ({} / {} decimals)", p.coords, p.matrix)).clicked() {
                    self.apply_doc_change(
                        |d| {
                            let e = round_document(d, p);
                            d.apply(&e);
                            e.len()
                        },
                        "Round",
                    );
                }
                ui.separator();
                ui.checkbox(&mut self.show_info, "Show info-level issues");
                ui.horizontal(|ui| {
                    ui.label("Coordinate decimals");
                    if ui.add(egui::DragValue::new(&mut self.config.precision.coords).range(0..=8)).changed() {
                        self.rebuild();
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Matrix decimals");
                    if ui.add(egui::DragValue::new(&mut self.config.precision.matrix).range(0..=8)).changed() {
                        self.rebuild();
                    }
                });
            });
        });
    }

    fn editor(&mut self, ui: &mut egui::Ui) {
        let id = egui::Id::unique("ldps-editor");
        let font = FontId::monospace(13.0);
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
        let marks = &self.marks;
        let cache = &mut self.highlight_cache;
        let font_for_layout = font.clone();
        let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, _wrap: f32| {
            let text = buf.as_str();
            if let Some((v, d, g)) = cache.as_ref() {
                if *v == version && *d == dark && g.job.text == text {
                    return g.clone();
                }
            }
            let job = highlight(text, font_for_layout.clone(), &Palette::new(dark), marks);
            let galley = ui.fonts_mut(|f| f.layout_job(job));
            *cache = Some((version, dark, galley.clone()));
            galley
        };

        let line_count = self.text.split('\n').count().max(1);
        let gutter_w = 12.0 + 8.0 * (line_count.to_string().len() as f32);
        let mut changed = false;
        let mut cursor = None;
        egui::ScrollArea::both().auto_shrink([false, false]).id_salt("editor-scroll").show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let (gutter, _) = ui.allocate_exact_size(egui::vec2(gutter_w, 0.0), egui::Sense::hover());
                let out = egui::TextEdit::multiline(&mut self.text)
                    .id(id)
                    .code_editor()
                    .frame(egui::Frame::NONE)
                    .desired_width(f32::INFINITY)
                    .desired_rows(40)
                    .layouter(&mut layouter)
                    .show(ui);
                changed = out.response.changed();
                cursor = out.cursor_range;

                // Line numbers, one per galley row (no wrapping in a code editor).
                let painter = ui.painter();
                let clip = ui.clip_rect();
                let p = Palette::new(dark);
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
                        FontId::monospace(11.0),
                        color,
                    );
                }
                if let Some((a, _, _)) = self.jump.take() {
                    if let Some(row) = out.galley.rows.get(a) {
                        let r = row.rect().translate(out.galley_pos.to_vec2());
                        ui.scroll_to_rect(r, Some(egui::Align::Center));
                    }
                }
            });
        });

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

    fn issues_panel(&mut self, ui: &mut egui::Ui) {
        let p = Palette::new(ui.visuals().dark_mode);
        let shown: Vec<usize> = (0..self.issues.len())
            .filter(|&i| self.show_info || self.issues[i].severity > Severity::Info)
            .collect();
        let errors = self.issues.iter().filter(|i| i.severity == Severity::Error).count();
        let warnings = self.issues.iter().filter(|i| i.severity == Severity::Warning).count();
        let infos = self.issues.len() - errors - warnings;
        let mut fix: Option<usize> = None;
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{errors} errors")).color(if errors > 0 { p.error } else { Color32::GRAY }));
            ui.label(RichText::new(format!("{warnings} warnings")).color(if warnings > 0 { p.warning } else { Color32::GRAY }));
            ui.checkbox(&mut self.show_info, format!("{infos} info"));
            if ui.button("Fix all").clicked() {
                self.fix_all();
            }
            if !self.mesh.missing.is_empty() {
                ui.label(RichText::new(format!("Missing: {}", self.mesh.missing.join(", "))).color(p.error));
            }
        });
        ui.separator();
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
                    let resp = ui.link(format!("{loc}: {}  [{}]", is.message, is.code));
                    if resp.clicked() {
                        if let Some(l) = is.line {
                            self.jump = Some((l, l, true));
                        }
                    }
                    if let Some(f) = &is.fix {
                        if ui.small_button(&f.label).clicked() {
                            fix = Some(idx);
                        }
                    }
                });
            }
        });
        if let Some(idx) = fix {
            let issue = self.issues[idx].clone();
            self.apply_doc_change(|d| apply_fixes(d, std::slice::from_ref(&issue), |_| true), "Fix");
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(self.title()));
        // Our own undo covers typing and 3D edits, so take the keys before the editor does.
        let (save, open, undo, redo) = ctx.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::COMMAND, egui::Key::S),
                i.consume_key(egui::Modifiers::COMMAND, egui::Key::O),
                i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z),
                i.consume_key(egui::Modifiers::COMMAND, egui::Key::Y)
                    || i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::Z),
            )
        });
        if undo && self.tools.grab.is_none() {
            self.undo();
        }
        if redo && self.tools.grab.is_none() {
            self.redo();
        }
        if save {
            self.save(false);
        }
        if open {
            if let Some(p) = rfd::FileDialog::new().add_filter("LDraw", &["dat", "ldr", "mpd"]).pick_file() {
                self.open(p);
            }
        }

        egui::Panel::top("menu").show(ui, |ui| self.menu(ui));
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(format!(
                    "Ln {}   {} lines   {} triangles, {} lines, {} conditional   built in {:.1} ms",
                    self.cursor_line + 1,
                    self.doc.lines.len(),
                    self.mesh.tris.len(),
                    self.mesh.lines.len(),
                    self.mesh.conds.len(),
                    self.build_ms
                ));
                ui.separator();
                ui.label(&self.status);
            });
        });
        egui::Panel::bottom("issues").resizable(true).default_size(170.0).show(ui, |ui| self.issues_panel(ui));
        egui::Panel::left("editor").resizable(true).default_size(640.0).show(ui, |ui| self.editor(ui));
        egui::CentralPanel::default().show(ui, |ui| {
            let Some(rs) = frame.wgpu_render_state() else {
                ui.label("3D view needs the wgpu renderer");
                return;
            };
            if ui.input(|i| i.key_pressed(egui::Key::F)) && !ctx.egui_wants_keyboard_input() {
                self.viewport.reframe();
                self.version += 1;
            }
            let eye = glam::DVec3::from(self.viewport.camera.eye());
            self.toolbar(ui, eye);
            let ctrl = ui.input(|i| i.modifiers.command);
            let allow_orbit = self.tools.grab.is_none() && !ctrl;
            let selected: Vec<usize> = self.sel.lines.iter().copied().collect();
            let view = self.viewport.ui(ui, rs, &self.mesh, self.version, &selected, allow_orbit);
            self.view_interaction(ui, &view);
        });
        self.transform_window(&ctx);
        self.geo_window(&ctx);
    }
}
