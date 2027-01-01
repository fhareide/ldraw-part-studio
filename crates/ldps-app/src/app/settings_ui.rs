//! The Settings window: a sidebar of pages in groups under a search field, the
//! open page's cards of rows (a label, a line on what it does, its control at
//! the right), and Reset page, Cancel and Save at the foot. It edits a draft
//! that only takes effect on Save.
//!
//! The design is the Claude Design canvas "Part Studio settings", after
//! Kinebrick Studio's window. A new setting is one row on its page here (the
//! search finds it by its label and the words given with it), and a line in
//! [`copy_page`].

use super::App;
use super::unofficial::{self, Unofficial};
use crate::actions::{Action, Keymap, shortcut_text};
use crate::settings::{MouseScheme, PartAround, Settings, Theme};
use eframe::egui::{self, Align, Color32, FontFamily, FontId, Layout, Pos2, Rect, Response, RichText, Sense, Stroke, StrokeKind, TextStyle, Ui, pos2, vec2};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    General,
    Appearance,
    Keyboard,
    Agents,
    Library,
    NewParts,
    Precision,
    Editor,
    View3D,
    Mouse,
    Tools,
}

/// The pages in sidebar order: (page, group, name, icon, what it is for).
/// The icons are Phosphor's.
const PAGES: [(Page, &str, &str, &str, &str); 11] = [
    (Page::General, "App", "General", "\u{E434}", "How the app starts and keeps your work."),
    (Page::Appearance, "App", "Appearance", "\u{E6C8}", "The theme, the size of the interface and its accent."),
    (Page::Keyboard, "App", "Keyboard", "\u{E2D8}", "Click a shortcut, then press the new keys. Esc stops. Single keys work when the 3D view has the keyboard."),
    (Page::Agents, "App", "AI agents", "\u{E762}", "Agents such as Claude Code that look at the open part and help edit it."),
    (Page::Library, "Parts", "Library and import", "\u{E256}", "Where the LDraw parts are, and where imported ones go."),
    (Page::NewParts, "Parts", "New parts", "\u{E236}", "What a new part's header starts with."),
    (Page::Precision, "Parts", "Precision and checks", "\u{E40C}", "How numbers are rounded and what counts as a problem."),
    (Page::Editor, "Editing", "Text editor", "\u{E484}", "How the text looks."),
    (Page::View3D, "Editing", "3D view", "\u{E1DA}", "What the view draws, and in which colours. The View menu has the switches too."),
    (Page::Mouse, "Editing", "Mouse and picking", "\u{E33A}", "How you turn the view and select in it."),
    (Page::Tools, "Editing", "Geometry tools", "\u{E906}", "What the tools start with."),
];

pub(super) const ICON_X: &str = "\u{E4F6}";
pub(super) const ICON_SEARCH: &str = "\u{E30C}";
const ICON_RESET: &str = "\u{E038}";
const ICON_UP: &str = "\u{E08E}";

// ------------------------------------------------------------ look

/// The window's colours, for the dark or the light theme.
#[derive(Clone, Copy)]
pub(super) struct Look {
    pub side: Color32,
    pub panel: Color32,
    pub card: Color32,
    pub raised: Color32,
    pub sunken: Color32,
    pub line: Color32,
    pub border: Color32,
    pub text: Color32,
    pub weak: Color32,
    pub faint: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    /// Behind what is chosen: the open page, a segment.
    pub chosen: Color32,
    pub ok: Color32,
    pub error: Color32,
}

fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

fn mix(a: Color32, b: Color32, a_part: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 * a_part + y as f32 * (1.0 - a_part)).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

fn luminance(c: Color32) -> f32 {
    0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32
}

impl Look {
    pub fn of(v: &egui::Visuals) -> Look {
        let picked = v.hyperlink_color;
        let (dark, side) = (v.dark_mode, if v.dark_mode { hex(0x161616) } else { hex(0xeceef0) });
        // On white the accent has to be darker to read.
        let accent = if dark { picked } else { mix(picked, hex(0x00306b), 0.42) };
        let on_accent = if luminance(accent) > 130.0 { hex(0x101418) } else { Color32::WHITE };
        let chosen = mix(accent, side, if dark { 0.24 } else { 0.18 });
        if dark {
            Look {
                side,
                panel: hex(0x1f1f1f),
                card: hex(0x252525),
                raised: hex(0x2e2e2e),
                sunken: hex(0x141414),
                line: hex(0x303030),
                border: hex(0x3e3e3e),
                text: hex(0xe6e6e1),
                weak: hex(0xa3a39c),
                faint: hex(0x8b8b84),
                accent,
                on_accent,
                chosen,
                ok: hex(0x8ce08c),
                error: hex(0xff7a6c),
            }
        } else {
            Look {
                side,
                panel: hex(0xf7f8f9),
                card: Color32::WHITE,
                raised: Color32::WHITE,
                sunken: hex(0xf1f3f5),
                line: hex(0xdfe2e6),
                border: hex(0xc3c8ce),
                text: hex(0x1b1d20),
                weak: hex(0x565b62),
                faint: hex(0x666b72),
                accent,
                on_accent,
                chosen,
                ok: hex(0x1d6b2a),
                error: hex(0xb3261e),
            }
        }
    }

    /// egui's own controls (fields, numbers, colour buttons) in these colours.
    pub fn apply(&self, ui: &mut Ui) {
        let st = ui.style_mut();
        st.text_styles = [
            (TextStyle::Small, inter(11.5)),
            (TextStyle::Body, inter(13.0)),
            (TextStyle::Button, inter(12.5)),
            (TextStyle::Monospace, FontId::monospace(12.0)),
            (TextStyle::Heading, strong(15.0)),
        ]
        .into();
        st.drag_value_text_style = TextStyle::Monospace;
        st.spacing.button_padding = vec2(12.0, 4.0);
        let v = &mut st.visuals;
        v.override_text_color = Some(self.text);
        v.weak_text_color = Some(self.weak);
        v.extreme_bg_color = self.sunken;
        v.text_edit_bg_color = Some(self.sunken);
        for (w, line) in [
            (&mut v.widgets.inactive, self.border),
            (&mut v.widgets.hovered, self.faint),
            (&mut v.widgets.active, self.accent),
            (&mut v.widgets.open, self.accent),
        ] {
            w.bg_stroke = Stroke::new(1.0, line);
            w.weak_bg_fill = self.raised;
            w.bg_fill = self.raised;
            w.corner_radius = 4.into();
            w.expansion = 0.0;
        }
    }
}

pub(super) fn inter(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("inter".into()))
}

pub(super) fn strong(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("inter-strong".into()))
}

pub(super) fn icon(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}

/// Loads the window's fonts beside egui's own. Called before the first frame:
/// new fonts later would garble the text laid out with the old ones.
pub(super) fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let usual = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    for (name, data) in [
        ("inter", &include_bytes!("../../assets/fonts/Inter-Regular.ttf")[..]),
        ("inter-strong", &include_bytes!("../../assets/fonts/Inter-SemiBold.ttf")[..]),
        ("icons", &include_bytes!("../../assets/fonts/Phosphor-Regular.ttf")[..]),
    ] {
        fonts.font_data.insert(name.into(), std::sync::Arc::new(egui::FontData::from_static(data)));
        // egui's own fonts after it, for what it lacks.
        fonts.families.insert(FontFamily::Name(name.into()), std::iter::once(name.to_string()).chain(usual.clone()).collect());
    }
    ctx.set_fonts(fonts);
}

// ------------------------------------------------------------ controls

/// An on/off switch.
fn switch(ui: &mut Ui, k: &Look, on: &mut bool, what: &str) -> Response {
    let (r, mut resp) = ui.allocate_exact_size(vec2(32.0, 18.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, ui.is_enabled(), *on, what));
    let t = ui.ctx().animate_bool_responsive(resp.id, *on);
    let line = if *on || resp.has_focus() { k.accent } else { k.faint };
    let fill = if *on { k.accent } else if resp.hovered() { k.raised } else { k.sunken };
    ui.painter().rect(r, 9.0, fill, Stroke::new(1.0, line), StrokeKind::Inside);
    let x = egui::lerp(r.left() + 9.0..=r.right() - 9.0, t);
    ui.painter().circle_filled(pos2(x, r.center().y), 6.0, if *on { k.on_accent } else { k.weak });
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Two to four choices side by side; returns the one clicked.
pub(super) fn segments(ui: &mut Ui, k: &Look, what: &str, names: &[&str], now: usize) -> Option<usize> {
    let texts: Vec<_> = names.iter().map(|n| ui.painter().layout_no_wrap(n.to_string(), inter(12.0), Color32::PLACEHOLDER)).collect();
    let width = texts.iter().map(|g| g.size().x + 20.0).sum::<f32>() + 4.0;
    let (outer, _) = ui.allocate_exact_size(vec2(width, 28.0), Sense::hover());
    ui.painter().rect(outer, 6.0, k.sunken, Stroke::new(1.0, k.border), StrokeKind::Inside);
    let id = ui.scope_id().with(("segments", what));
    let mut x = outer.left() + 2.0;
    let mut picked = None;
    for (i, g) in texts.into_iter().enumerate() {
        let r = Rect::from_min_size(pos2(x, outer.top() + 2.0), vec2(g.size().x + 20.0, 24.0));
        let resp = ui.interact(r, id.with(i), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, ui.is_enabled(), i == now, format!("{what}: {}", names[i])));
        if i == now {
            ui.painter().rect_filled(r, 4.0, k.chosen);
        }
        if resp.has_focus() {
            ui.painter().rect_stroke(r, 4.0, Stroke::new(1.0, k.accent), StrokeKind::Inside);
        }
        let c = if i == now || resp.hovered() { k.text } else { k.weak };
        ui.painter().galley(r.center() - g.size() / 2.0, g, c);
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            picked = Some(i);
        }
        x = r.right();
    }
    picked
}

/// A small button that is only an icon.
pub(super) fn icon_button(ui: &mut Ui, k: &Look, glyph: &str, tip: &str, shown: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(24.0, 24.0), if shown { Sense::click() } else { Sense::hover() });
    if !shown {
        return false;
    }
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), tip));
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(r, 4.0, k.raised);
    }
    let c = if resp.hovered() { k.text } else { k.weak };
    ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, glyph, icon(14.0), c);
    resp.on_hover_text(tip).clicked()
}

fn button(ui: &mut Ui, label: &str) -> bool {
    ui.add(egui::Button::new(label).min_size(vec2(0.0, 28.0))).clicked()
}

fn field(ui: &mut Ui, text: &mut String, hint: &str, width: f32) {
    ui.add_sized([width, 28.0], egui::TextEdit::singleline(text).hint_text(hint).margin(egui::Margin::symmetric(8, 5)).align(egui::Align2::LEFT_CENTER));
}

fn colour(ui: &mut Ui, c: &mut [u8; 3]) {
    ui.label(RichText::new(format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])).monospace());
    ui.color_edit_button_srgb(c);
}

// ------------------------------------------------------------ pages

/// What a page is drawn with. Without `ui` nothing is drawn: it only counts
/// the settings the search finds.
struct Rows<'a> {
    ui: Option<&'a mut Ui>,
    k: Look,
    filter: &'a str,
    hits: usize,
}

impl Rows<'_> {
    fn finds(&self, label: &str, words: &str) -> bool {
        let hay = format!("{label} {words}").to_lowercase();
        self.filter.split_whitespace().all(|w| hay.contains(w))
    }

    /// A card of rows under its name, left out when the search finds none.
    fn section(&mut self, title: &str, mut body: impl FnMut(&mut Rows)) {
        let mut count = Rows { ui: None, k: self.k, filter: self.filter, hits: 0 };
        body(&mut count);
        self.hits += count.hits;
        let (k, filter) = (self.k, self.filter);
        let Some(ui) = self.ui.as_deref_mut().filter(|_| count.hits > 0) else { return };
        ui.label(RichText::new(title.to_uppercase()).font(strong(11.0)).color(k.weak).extra_letter_spacing(0.6));
        ui.add_space(6.0);
        egui::Frame::new().fill(k.card).stroke(Stroke::new(1.0, k.line)).corner_radius(6).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            body(&mut Rows { ui: Some(ui), k, filter, hits: 0 });
        });
        ui.add_space(16.0);
    }

    /// One row of a card, drawn by `add`, with a line above all but the first.
    fn any(&mut self, label: &str, words: &str, add: impl FnOnce(&mut Ui, &Look)) {
        if !self.finds(label, words) {
            return;
        }
        self.hits += 1;
        let k = self.k;
        let Some(ui) = self.ui.as_deref_mut() else { return };
        if self.hits > 1 {
            let y = ui.cursor().top();
            ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(1.0, k.line));
        }
        egui::Frame::new().inner_margin(egui::Margin::symmetric(12, 9)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui, &k);
        });
    }

    /// The label and its line at the left, a control `width` wide at the right.
    fn row(&mut self, label: &str, desc: &str, words: &str, width: f32, control: impl FnOnce(&mut Ui, &Look)) {
        self.any(label, words, |ui, k| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let text = ui.available_width() - width - 24.0;
                if desc.is_empty() {
                    // On the control's middle.
                    ui.allocate_ui_with_layout(vec2(text, 28.0), Layout::left_to_right(Align::Center), |ui| {
                        ui.set_width(text);
                        ui.label(label);
                    });
                } else {
                    ui.vertical(|ui| {
                        ui.set_width(text);
                        label_and_line(ui, k, label, desc);
                    });
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| control(ui, k));
            });
        });
    }

    /// The label and its line, and the control on a line of its own below:
    /// for paths and commands, which need the room.
    fn wide(&mut self, label: &str, desc: &str, words: &str, control: impl FnOnce(&mut Ui, &Look)) {
        self.any(label, words, |ui, k| {
            label_and_line(ui, k, label, desc);
            ui.add_space(8.0);
            control(ui, k);
        });
    }

    fn switch(&mut self, label: &str, desc: &str, words: &str, on: &mut bool) {
        self.row(label, desc, words, 32.0, |ui, k| {
            switch(ui, k, on, label);
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn num<T: egui::emath::Numeric>(&mut self, label: &str, desc: &str, words: &str, v: &mut T, range: std::ops::RangeInclusive<T>, speed: f64, unit: &str) {
        self.row(label, desc, words, 96.0, |ui, k| number(ui, k, v, range, speed, unit));
    }

    fn colour(&mut self, label: &str, words: &str, c: &mut [u8; 3]) {
        self.row(label, "", words, 110.0, |ui, _| colour(ui, c));
    }

    /// A colour of the user's own, or LDraw's when switched off.
    fn own_colour(&mut self, label: &str, desc: &str, words: &str, own: &mut bool, c: &mut [u8; 3]) {
        self.row(label, desc, words, 160.0, |ui, k| {
            ui.add_enabled_ui(*own, |ui| ui.with_layout(Layout::right_to_left(Align::Center), |ui| colour(ui, c)));
            switch(ui, k, own, label);
        });
    }

    fn choice(&mut self, label: &str, desc: &str, words: &str, names: &[&str], now: usize, width: f32) -> Option<usize> {
        let mut picked = None;
        self.row(label, desc, words, width, |ui, k| picked = segments(ui, k, label, names, now));
        picked
    }
}

fn number<T: egui::emath::Numeric>(ui: &mut Ui, k: &Look, v: &mut T, range: std::ops::RangeInclusive<T>, speed: f64, unit: &str) {
    ui.visuals_mut().widgets.inactive.weak_bg_fill = k.sunken;
    ui.visuals_mut().widgets.hovered.weak_bg_fill = k.sunken;
    ui.add_sized([96.0, 28.0], egui::DragValue::new(v).range(range).speed(speed).suffix(unit));
}

fn label_and_line(ui: &mut Ui, k: &Look, label: &str, desc: &str) {
    ui.add(egui::Label::new(RichText::new(label).color(k.text)).wrap());
    if !desc.is_empty() {
        ui.add_space(1.0);
        ui.add(egui::Label::new(RichText::new(desc).small().color(k.weak)).wrap());
    }
}

/// What the library fields lead to, looked up once per path while the window
/// is open: (path, main library or not) to what was found, or why not.
type Probes = HashMap<(String, bool), Result<String, String>>;

fn probe(probes: &mut Probes, path: &str, main: bool) -> Result<String, String> {
    use ldps_core::library::{find_library, library_file, library_root};
    probes
        .entry((path.trim().to_string(), main))
        .or_insert_with(|| {
            let name = |root: &Path| library_file(root).file_name().map_or_else(String::new, |n| n.to_string_lossy().to_string());
            if path.trim().is_empty() {
                let root = find_library().ok_or("None found by itself: choose LDraw's folder or complete.zip.")?;
                return Ok(format!("Found by itself: {}", library_file(&root).display()));
            }
            let root = library_root(Path::new(path.trim()), main).map_err(|e| e.to_string())?;
            Ok(match main {
                true => format!("LDraw library found ({})", name(&root)),
                false => format!("Parts found ({})", name(&root)),
            })
        })
        .clone()
}

fn probe_line(ui: &mut Ui, k: &Look, found: &Result<String, String>) {
    let (text, c) = match found {
        Ok(t) => (t, k.ok),
        Err(t) => (t, k.error),
    };
    ui.add_space(5.0);
    ui.add(egui::Label::new(RichText::new(text).small().color(c)).wrap());
}

fn pick_folder() -> Option<PathBuf> {
    rfd::FileDialog::new().pick_folder()
}

fn pick_zip() -> Option<PathBuf> {
    rfd::FileDialog::new().add_filter("Zip", &["zip"]).pick_file()
}

/// A path with its buttons: a folder, or a zip too.
fn path_field(ui: &mut Ui, path: &mut String, hint: &str, zip: bool, after: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(vec2(ui.available_width(), 28.0), Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        after(ui);
        let mut picked = None;
        if zip && button(ui, "Zip...") {
            picked = pick_zip();
        }
        if button(ui, if zip { "Folder..." } else { "Browse..." }) {
            picked = pick_folder();
        }
        field(ui, path, hint, ui.available_width());
        if let Some(p) = picked {
            *path = p.display().to_string();
        }
    });
}

/// The Parts Tracker's parts: Download, or how far it is, or its day with
/// Update and Remove. It works at once, not on Save.
fn unofficial_row(r: &mut Rows, u: &mut Unofficial) {
    let desc = "The Parts Tracker's parts that are not in the official library yet, about 70 MB from LDraw.org. Used at once, after the ones you add below.";
    r.wide("Unofficial parts", desc, "extra tracker ldrawunf zip download update ldraw.org", |ui, k| {
        ui.horizontal(|ui| {
            ui.set_min_height(28.0);
            ui.spacing_mut().item_spacing.x = 8.0;
            if let Some((done, total)) = u.progress() {
                let text = if total > 0.0 { format!("{done:.0} of {total:.0} MB") } else { "Asking LDraw.org...".into() };
                let part = if total > 0.0 { done / total } else { 0.0 };
                ui.add(egui::ProgressBar::new(part).desired_width(200.0).desired_height(8.0).fill(k.accent));
                ui.label(RichText::new(text).color(k.weak));
                if button(ui, "Cancel") {
                    u.cancel();
                }
                return;
            }
            let day = unofficial::day();
            if button(ui, if day.is_some() { "Update" } else { "Download" }) {
                u.start(ui.ctx());
            }
            if let Some(day) = day {
                if button(ui, "Remove") {
                    u.remove();
                }
                let how = u.result.as_ref().and_then(|r| r.as_ref().ok()).map_or_else(|| "Parts".to_string(), |r| format!("{r}: parts"));
                ui.label(RichText::new(format!("{how} from {day}")).small().color(k.ok));
            }
        });
        if let Some(e @ Err(_)) = &u.result {
            probe_line(ui, k, e);
        }
    });
}

fn library_page(r: &mut Rows, d: &mut Settings, probes: &mut Probes, u: &mut Unofficial) {
    r.section("LDraw library", |r| {
        let desc = "LDraw's official parts: the folder with parts and p, or complete.zip as it is. Empty finds it automatically.";
        r.wide("LDraw library", desc, "ldrawdir path location folder zip complete", |ui, k| {
            path_field(ui, &mut d.library_path, "Automatic", true, |_| {});
            probe_line(ui, k, &probe(probes, &d.library_path, true));
        });
    });
    r.section("Additional libraries", |r| {
        unofficial_row(r, u);
        const WORDS: &str = "extra other unofficial tracker ldrawunf own folder zip path";
        let desc = "Searched after the library above, from the top down: folders or zips, such as parts of your own. An ldrawunf.zip next to the library is found by itself.";
        r.wide("Additional libraries", desc, WORDS, |ui, _| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let mut add = None;
                if button(ui, "Add folder...") {
                    add = pick_folder();
                }
                if button(ui, "Add zip...") {
                    add = pick_zip();
                }
                d.other_libraries.extend(add.map(|p| p.display().to_string()));
            });
        });
        let (mut remove, mut up) = (None, None);
        let several = d.other_libraries.len() > 1;
        for (i, path) in d.other_libraries.iter_mut().enumerate() {
            r.any("Additional libraries", WORDS, |ui, k| {
                path_field(ui, path, "A folder or a zip", true, |ui| {
                    if icon_button(ui, k, ICON_X, "Remove from the list", true) {
                        remove = Some(i);
                    }
                    if several && icon_button(ui, k, ICON_UP, "Search it earlier", i > 0) {
                        up = Some(i);
                    }
                });
                if path.trim().is_empty() {
                    probe_line(ui, k, &Err("Choose a folder or a zip.".into()));
                } else {
                    probe_line(ui, k, &probe(probes, path, false));
                }
            });
        }
        if let Some(i) = up {
            d.other_libraries.swap(i, i - 1);
        }
        if let Some(i) = remove {
            d.other_libraries.remove(i);
        }
    });
    r.section("Import from LEGO instructions", |r| {
        let desc = "How to start tex2ldraw's command line: a program, or a command such as python -m tex2ldraw.cli_tool. Empty finds it.";
        r.wide("tex2ldraw command", desc, "import texture lego instructions", |ui, _| {
            field(ui, &mut d.tex2ldraw_command, "Automatic", ui.available_width());
        });
        r.wide("Work folder", "Imported parts are saved in parts/ and parts/s/ inside it.", "import lego instructions path", |ui, _| {
            path_field(ui, &mut d.import_folder, "Not set", false, |_| {});
        });
    });
}

fn view_page(r: &mut Rows, d: &mut Settings) {
    r.section("Lines", |r| {
        r.switch("Edge lines", "", "type 2 outlines", &mut d.show_edges);
        r.switch("Conditional lines", "Shown where they would be drawn.", "type 5 optional", &mut d.show_conds);
        r.num("Edge thickness", "", "line width thick thin", &mut d.line_width, 0.5..=6.0, 0.02, " pt");
        r.num("Conditional thickness", "While all of them are shown.", "line width thick thin", &mut d.cond_width, 0.5..=6.0, 0.02, " pt");
        r.own_colour("Edge line colour", "Off: their LDraw edge colour (light on dark parts). Lines with a colour of their own in the file always keep it.", "color", &mut d.edge_own_colour, &mut d.edge_colour);
        r.own_colour("Conditional line colour", "While all of them are shown (Shift+C, or selecting or adding them). Otherwise they look like edge lines.", "condline optional color", &mut d.cond_own_colour, &mut d.cond_colour);
    });
    r.section("Faces", |r| {
        let now = if d.show_bfc { 2 } else { d.show_bfc_back as usize };
        let desc = "Green front, red back, blue uncertified. Back only leaves front faces as they are.";
        if let Some(i) = r.choice("BFC colours", desc, "winding red back faces culling certify color", &["Off", "Back only", "All"], now, 170.0) {
            (d.show_bfc, d.show_bfc_back) = (i == 2, i == 1);
        }
        r.switch("Wires on faces", "Thin outlines of every triangle and quad over the shaded faces.", "wireframe triangles", &mut d.show_face_wires);
        let desc = "The LDraw colour that 16 shows as; 16 is LDraw's own yellow. Or right-click a colour in the Colours panel.";
        r.num("Main colour", desc, "16 color default", &mut d.main_colour, 0..=511, 0.2, "");
    });
    r.section("In the view", |r| {
        let desc = "How wide the perspective view sees. A small angle is flatter, like a photo from far away.";
        r.num("Field of view", desc, "camera angle fov lens perspective", &mut d.fov_deg, 10.0..=120.0, 0.2, "°");
        r.switch("Floor", "A grid of studs (20 LDU) under the part, with its X and Z axes.", "grid", &mut d.show_floor);
        r.switch("Axis balls", "", "axes indicator xyz orientation", &mut d.show_axes);
        let now = PartAround::ALL.iter().position(|a| *a == d.part_around).unwrap_or(1);
        let desc = "Also in the bar over the view while a subfile is edited.";
        if let Some(i) = r.choice("Part around a subfile", desc, "context fade hide solid see-through", &PartAround::ALL.map(|a| a.label()), now, 190.0) {
            d.part_around = PartAround::ALL[i];
        }
        r.switch("Statistics", "What a click picks and how much is selected, in the corner.", "count", &mut d.show_stats);
        r.switch("Dots on all vertices", "Otherwise only in vertex mode.", "points", &mut d.show_vertex_dots);
        r.switch("Vertices that almost meet", "Orange rings where two vertices are close but not the same.", "gap mismatch near", &mut d.show_near_misses);
        r.num("Vertex marker size", "", "dot point", &mut d.vertex_marker_size, 2.0..=12.0, 0.05, " px");
    });
    r.section("Background", |r| {
        r.colour("Background (dark theme)", "color", &mut d.background_dark);
        r.colour("Background (light theme)", "color", &mut d.background_light);
    });
}

fn mouse_page(r: &mut Rows, d: &mut Settings) {
    r.section("Turning the view", |r| {
        let desc = "Left always selects. Middle works as in Blender: Shift pans, Ctrl zooms, Alt snaps to an axis view. With Right, Alt+left-drag orbits too and middle pans.";
        let now = (d.mouse == MouseScheme::RightOrbit) as usize;
        if let Some(i) = r.choice("Orbit with", desc, "mouse buttons rotate pan blender cad", &["Middle", "Right"], now, 120.0) {
            d.mouse = [MouseScheme::MiddleOrbit, MouseScheme::RightOrbit][i];
        }
        let desc = "Dragging turns the view any way, also upside down and tilted. A standard view puts it upright again.";
        r.switch("Free rotation", desc, "orbit trackball turntable tilt roll", &mut d.free_orbit);
        let desc = "Front, Top, Left and the others are flat; orbiting goes back to perspective. Num 5 switches by hand.";
        r.switch("Standard views are orthographic", desc, "iso ortho snap", &mut d.ortho_views);
        let desc = "The top-row digits change the view: 1 front, 3 right, 7 top (Ctrl: the opposite side), 2 4 6 8 orbit, 5 perspective, 9 the other side. The select modes then need other keys.";
        r.switch("Emulate numpad", desc, "keypad views laptop blender digits", &mut d.emulate_numpad);
    });
    r.section("Zoom", |r| {
        r.switch("Zoom towards the mouse", "Otherwise towards the centre.", "wheel scroll cursor", &mut d.zoom_to_mouse);
        r.switch("Invert wheel zoom", "", "scroll direction reverse", &mut d.invert_zoom);
    });
    r.section("Picking", |r| {
        r.num("Pick distance", "How close a click must be to a vertex or line.", "radius tolerance select", &mut d.pick_radius, 2.0..=30.0, 0.1, " px");
        r.switch("X-ray", "Clicks and boxes also pick what is hidden behind faces.", "through select", &mut d.xray);
        r.switch("Edit in place", "A click on a subfile of your own (not a library file) edits it inside the part.", "inline subfile", &mut d.inline_edit);
    });
}

fn precision_page(r: &mut Rows, d: &mut Settings) {
    r.section("Decimals", |r| {
        let desc = "For new and moved points, so that rounding does not add up. The Parts Tracker takes 5 at most: round the part when it is finished (Tools > Round all numbers).";
        r.num("While building", desc, "precision places rounding coordinate matrix", &mut d.build_decimals, 0..=10, 0.05, "");
        r.num("Finished part, coordinates", "Rounding and the checks use these. LDraw.org parts use at most 4; 3 is common.", "precision places", &mut d.coord_decimals, 0..=8, 0.05, "");
        r.num("Finished part, matrices", "For the rotation part of type 1 lines.", "precision rotation", &mut d.matrix_decimals, 0..=8, 0.05, "");
    });
    r.section("Checks", |r| {
        r.num("Collinear angle", "A corner this close to 0° or 180° is an error.", "degenerate", &mut d.collinear_deg, 0.0..=5.0, 0.001, "°");
        r.num("Coplanar warning angle", "A quad bent more than this is a warning.", "warped bend", &mut d.coplanar_warn_deg, 0.0..=10.0, 0.01, "°");
        r.num("Coplanar error angle", "A quad bent more than this is an error.", "warped bend", &mut d.coplanar_error_deg, 0.0..=20.0, 0.01, "°");
        r.switch("Show info problems", "Hints that are not errors or warnings.", "issues", &mut d.show_info_issues);
        r.switch("Frame problems in 3D", "A click on a problem also brings its line into the middle of the 3D view.", "zoom issues camera", &mut d.frame_problems);
        let desc = "A vertex just off another face's edge, on a soft edge, can leave a crack. Tools > Fix T-junctions splits the faces.";
        r.switch("Warn about T-junctions", desc, "crack check", &mut d.warn_tjunctions);
    });
}

fn tools_page(r: &mut Rows, d: &mut Settings) {
    r.section("Moving", |r| {
        r.num("Grid step", "Moves and Snap to grid use it. 0 is off.", "snap", &mut d.grid_step, 0.0..=100.0, 0.01, " LDU");
        let desc = "Moving, rotating or mirroring lines also moves the edges, conditional lines and faces on the same points.";
        r.switch("Move adjacent data", desc, "neighbours together", &mut d.move_adjacent);
    });
    r.section("Edger", |r| {
        r.num("Edger hard angle", "Faces meeting at more than this get an edge line.", "sharp", &mut d.edger_hard_deg, 0.0..=90.0, 0.1, "°");
        r.num("Edger flat angle", "Below this, faces count as flat: no line at all.", "smooth conditional", &mut d.edger_flat_deg, 0.0..=10.0, 0.01, "°");
        r.num("Edger matching distance", "Vertices closer than this count as the same one.", "precision gap unmatched", &mut d.edger_match, 0.0001..=0.1, 0.0001, " LDU");
    });
    r.section("Cleanup", |r| {
        r.num("Unificator distance", "Vertices closer than this are merged.", "merge tolerance", &mut d.unify_tolerance, 0.0..=1.0, 0.0001, " LDU");
        r.num("Merge nearest within", "Merge to nearest vertex, edge or face moves no vertex further. 0: no limit.", "distance limit", &mut d.merge_limit, 0.0..=1000.0, 0.01, " LDU");
        r.num("Rectifier flatness", "Triangle pairs flatter than this become quads.", "coplanar", &mut d.rectifier_flat_deg, 0.0..=5.0, 0.01, "°");
    });
}

fn keyboard_page(r: &mut Rows, km: &mut Keymap, capture: &mut Option<Action>) {
    let mut groups: Vec<&str> = vec![];
    for a in Action::ALL {
        if !groups.contains(&a.group()) {
            groups.push(a.group());
        }
    }
    for g in groups {
        r.section(g, |r| {
            for &a in Action::ALL.iter().filter(|a| a.group() == g) {
                r.row(a.label(), "", g, 176.0, |ui, k| {
                    let keys = km.shortcut(a);
                    if icon_button(ui, k, ICON_X, "Remove the shortcut", keys.is_some()) {
                        km.set(a, None);
                    }
                    let clash: Vec<&str> = keys.map(|s| km.conflicts(a, s)).unwrap_or_default().iter().map(|c| c.label()).collect();
                    let waiting = *capture == Some(a);
                    let text = if waiting { "Press keys...".to_string() } else { keys.map_or_else(|| "none".into(), shortcut_text) };
                    let colour = if !clash.is_empty() { k.error } else if keys.is_none() && !waiting { k.weak } else { k.text };
                    let b = egui::Button::new(RichText::new(text).font(FontId::monospace(11.5)).color(colour))
                        .fill(if waiting { k.chosen } else { k.sunken })
                        .stroke(Stroke::new(1.0, if waiting { k.accent } else { k.border }))
                        .min_size(vec2(112.0, 24.0));
                    let mut resp = ui.add(b);
                    if !clash.is_empty() {
                        resp = resp.on_hover_text(format!("Also used by: {}", clash.join(", ")));
                    }
                    if resp.clicked() {
                        *capture = if waiting { None } else { Some(a) };
                    }
                    if icon_button(ui, k, ICON_RESET, "Back to the default", keys != a.default_shortcut()) {
                        km.set(a, a.default_shortcut());
                    }
                });
            }
        });
    }
}

/// Copy one page's settings from `s` into `dst`.
fn copy_page(page: Page, s: &Settings, dst: &mut Settings) {
    macro_rules! copy {
        ($($field:ident),* $(,)?) => {{ $(dst.$field = s.$field.clone();)* }};
    }
    match page {
        Page::General => copy!(reopen_last_file, check_updates, autosave_minutes),
        Page::Appearance => copy!(theme, ui_scale, accent),
        Page::Keyboard => {}
        Page::Agents => copy!(allow_agents),
        Page::Library => copy!(library_path, other_libraries, tex2ldraw_command, import_folder),
        Page::NewParts => copy!(author_name, author_user, default_license),
        Page::Precision => {
            copy!(build_decimals, coord_decimals, matrix_decimals, collinear_deg, coplanar_warn_deg, coplanar_error_deg, show_info_issues, frame_problems, warn_tjunctions)
        }
        Page::Editor => copy!(editor_font_size, editor_line_numbers, editor_highlight_line, editor_group_colours, complete_refs, complete_parts, complete_subparts, complete_primitives, complete_own, complete_at_cursor),
        Page::View3D => copy!(
            fov_deg, show_edges, show_conds, line_width, cond_width, edge_own_colour, edge_colour, cond_own_colour, cond_colour, show_bfc, show_bfc_back,
            show_face_wires, main_colour, show_floor, show_axes, part_around, show_stats, show_vertex_dots, show_near_misses, vertex_marker_size, background_dark, background_light,
        ),
        Page::Mouse => copy!(mouse, free_orbit, ortho_views, emulate_numpad, zoom_to_mouse, invert_zoom, pick_radius, xray, inline_edit),
        Page::Tools => copy!(grid_step, move_adjacent, edger_hard_deg, edger_flat_deg, edger_match, unify_tolerance, merge_limit, rectifier_flat_deg),
    }
}

// ------------------------------------------------------------ the window

pub struct SettingsUi {
    pub open: bool,
    page: Page,
    draft: Settings,
    original: Settings,
    keymap: Keymap,
    original_keymap: Keymap,
    search: String,
    capture: Option<Action>,
    probes: Probes,
    pub(super) unofficial: Unofficial,
    /// How far the page last drew past its room at the right.
    #[cfg(test)]
    overflow: f32,
}

impl Default for SettingsUi {
    fn default() -> Self {
        SettingsUi {
            open: false,
            page: Page::General,
            draft: Settings::default(),
            original: Settings::default(),
            keymap: Keymap::default(),
            original_keymap: Keymap::default(),
            search: String::new(),
            capture: None,
            probes: HashMap::new(),
            unofficial: Unofficial::default(),
            #[cfg(test)]
            overflow: 0.0,
        }
    }
}

/// What the foot's buttons ask for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Done {
    Save,
    Cancel,
}

impl SettingsUi {
    /// Open on the page it was last on.
    pub fn open(&mut self, s: &Settings, km: &Keymap) {
        self.open = true;
        self.draft = s.clone();
        self.original = s.clone();
        self.keymap = km.clone();
        self.original_keymap = km.clone();
        self.search.clear();
        self.capture = None;
        self.probes.clear();
        self.unofficial.result = None;
    }

    pub fn open_at(&mut self, s: &Settings, km: &Keymap, page: Page) {
        self.open(s, km);
        self.page = page;
    }

    /// True while waiting for a key for a shortcut: the app must not act on keys.
    pub fn capturing(&self, _ctx: &egui::Context) -> bool {
        self.open
    }

    fn draw_page(&mut self, page: Page, r: &mut Rows) {
        let d = &mut self.draft;
        match page {
            Page::General => {
                r.section("Start-up", |r| {
                    r.switch("Reopen the last file", "Opens the file that was open when you quit. If you closed it first, the program starts empty. Models (.mpd) are not reopened: they can be very large.", "startup start restore", &mut d.reopen_last_file);
                    let desc = "At start, at most once a day, asks GitHub if there is a newer version. Nothing else is sent.";
                    r.switch("Check for updates", desc, "new version release upgrade startup", &mut d.check_updates);
                });
                r.section("Recovery", |r| {
                    let desc = "Keeps a recovery copy of unsaved changes. 0 turns it off.";
                    r.num("Autosave every", desc, "backup minutes crash", &mut d.autosave_minutes, 0..=60, 0.1, " min");
                });
            }
            Page::Appearance => r.section("Look", |r| {
                let themes = [Theme::System, Theme::Light, Theme::Dark];
                let now = themes.iter().position(|t| *t == d.theme).unwrap_or(0);
                if let Some(i) = r.choice("Theme", "", "dark light mode colour scheme", &["System", "Light", "Dark"], now, 190.0) {
                    d.theme = themes[i];
                }
                r.row("Interface scale", "Also Ctrl+Plus, Ctrl+Minus and Ctrl+0.", "zoom size bigger smaller dpi font", 96.0, |ui, k| {
                    let was = (d.ui_scale * 100.0).round();
                    let mut percent = was;
                    number(ui, k, &mut percent, 50.0..=250.0, 0.5, "%");
                    if percent != was {
                        d.ui_scale = percent.round() / 100.0;
                    }
                });
                r.row("Accent colour", "Selections, links, switches and the main button.", "highlight color", 110.0, |ui, _| colour(ui, &mut d.accent));
            }),
            Page::Keyboard => keyboard_page(r, &mut self.keymap, &mut self.capture),
            Page::Agents => {
                r.section("Access", |r| {
                    let desc = "An agent started with this app's MCP server can look at, click in and edit the open window. It asks you before it opens or saves files.";
                    r.switch("Let AI agents reach this window", desc, "claude code mcp", &mut d.allow_agents);
                });
                r.section("Connect", |r| {
                    r.wide("Add it to Claude Code", "Run this once in a terminal.", "agents mcp command", |ui, k| {
                        let cmd = crate::live::agent_command();
                        ui.horizontal_top(|ui| {
                            let w = ui.available_width() - 72.0;
                            egui::Frame::new().fill(k.sunken).stroke(Stroke::new(1.0, k.border)).corner_radius(4).inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
                                ui.set_width(w - 18.0);
                                ui.add(egui::Label::new(RichText::new(&cmd).monospace().size(11.5)).wrap_mode(egui::TextWrapMode::Wrap));
                            });
                            if button(ui, "Copy") {
                                ui.ctx().copy_text(cmd);
                            }
                        });
                    });
                });
            }
            Page::Library => library_page(r, d, &mut self.probes, &mut self.unofficial),
            Page::NewParts => {
                r.section("Author", |r| {
                    r.row("Author name", "Your real name, as in the header.", "header", 220.0, |ui, _| field(ui, &mut d.author_name, "Your Name", 220.0));
                    let desc = "Your LDraw.org user name. Headers get it with [brackets] around it.";
                    r.row("Author user name", desc, "header username ldraw.org", 220.0, |ui, _| field(ui, &mut d.author_user, "username", 220.0));
                });
                r.section("License", |r| {
                    r.wide("License", "The !LICENSE line of new parts.", "header licence ca cc by", |ui, _| {
                        field(ui, &mut d.default_license, "", ui.available_width());
                    });
                });
            }
            Page::Precision => precision_page(r, d),
            Page::Editor => {
                r.section("Text", |r| {
                r.num("Font size", "", "text monospace", &mut d.editor_font_size, 8.0..=32.0, 0.1, " pt");
                r.switch("Line numbers", "Coloured by the worst problem on the line.", "gutter margin", &mut d.editor_line_numbers);
                r.switch("Highlight the current line", "", "cursor row", &mut d.editor_highlight_line);
                let desc = "Two soft colours in turn, so the three numbers of a vertex read as one.";
                r.switch("Colour x y z groups", desc, "vertex color", &mut d.editor_group_colours);
                });
                r.section("Type 1 lines", |r| {
                    let desc = "Lists parts, subparts and primitives as you type a name; Tab goes through them in 3D.";
                    r.switch("Suggest files while typing", desc, "autocomplete completion part primitive reference subfile", &mut d.complete_refs);
                    let words = "autocomplete completion suggest list show";
                    r.switch("Suggest parts", "From your libraries.", words, &mut d.complete_parts);
                    r.switch("Suggest subparts", "From your libraries. s\\ always lists those next to your file.", words, &mut d.complete_subparts);
                    r.switch("Suggest primitives", "From your libraries. p\\ always lists them.", words, &mut d.complete_primitives);
                    r.switch("Suggest your own files", "Next to the file you work on, or open in a tab.", words, &mut d.complete_own);
                    let desc = "For a line typed without a position, like 1 16 stud.";
                    if let Some(i) = r.choice("Place new parts at", desc, "autocomplete origin position insert", &["3D cursor", "0,0,0"], !d.complete_at_cursor as usize, 190.0) {
                        d.complete_at_cursor = i == 0;
                    }
                });
            }
            Page::View3D => view_page(r, d),
            Page::Mouse => mouse_page(r, d),
            Page::Tools => tools_page(r, d),
        }
    }

    /// How many settings on a page the search finds.
    fn hits(&mut self, page: Page, k: Look, filter: &str) -> usize {
        let mut r = Rows { ui: None, k, filter, hits: 0 };
        self.draw_page(page, &mut r);
        r.hits
    }

    /// Whether a page differs from what is saved (its dot in the sidebar).
    fn changed(&self, page: Page) -> bool {
        if page == Page::Keyboard {
            return self.keymap != self.original_keymap;
        }
        let mut y = self.original.clone();
        copy_page(page, &self.draft, &mut y);
        y != self.original
    }

    fn reset(&mut self, page: Page) {
        if page == Page::Keyboard {
            self.keymap = Keymap::default();
        }
        copy_page(page, &Settings::default(), &mut self.draft);
        self.capture = None;
    }

    /// A key for the shortcut being set; Esc stops. Returns whether it used Esc.
    fn capture_key(&mut self, ui: &Ui) -> bool {
        let Some(a) = self.capture else { return false };
        let got = ui.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Key { key, pressed: true, modifiers, .. } => Some((*key, *modifiers)),
                _ => None,
            })
        });
        let Some((key, mods)) = got else { return false };
        self.capture = None;
        if key == egui::Key::Escape && mods.is_none() {
            return true;
        }
        let m = egui::Modifiers { command: mods.command || mods.ctrl, ctrl: false, mac_cmd: false, ..mods };
        self.keymap.set(a, Some(egui::KeyboardShortcut::new(m, key)));
        false
    }

    fn sidebar(&mut self, ui: &mut Ui, k: &Look) {
        let r = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover()).0;
        ui.painter().rect(r, 4.0, k.sunken, Stroke::new(1.0, k.border), StrokeKind::Inside);
        ui.painter().text(pos2(r.left() + 15.0, r.center().y), egui::Align2::CENTER_CENTER, ICON_SEARCH, icon(14.0), k.weak);
        let text = Rect::from_min_max(pos2(r.left() + 26.0, r.top()), r.max);
        let edit = egui::TextEdit::singleline(&mut self.search).hint_text("Find a setting").frame(egui::Frame::NONE).margin(egui::Margin::symmetric(2, 5)).align(egui::Align2::LEFT_CENTER);
        ui.put(text, edit);
        let filter = self.search.trim().to_lowercase();
        let mut group = "";
        for (page, g, name, glyph, _) in PAGES {
            if g != group {
                group = g;
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui.label(RichText::new(g.to_uppercase()).font(strong(11.0)).color(k.weak).extra_letter_spacing(0.6));
                });
                ui.add_space(4.0);
            }
            let hits = if filter.is_empty() { 0 } else { self.hits(page, *k, &filter) };
            let on = filter.is_empty() && self.page == page;
            let dim = !filter.is_empty() && hits == 0;
            let changed = filter.is_empty() && self.changed(page);
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, name));
            let fill = if on { k.chosen } else if resp.hovered() { k.raised } else { Color32::TRANSPARENT };
            let ring = if resp.has_focus() { Stroke::new(1.0, k.accent) } else { Stroke::NONE };
            let p = ui.painter();
            p.rect(r, 4.0, fill, ring, StrokeKind::Inside);
            let at = |x: f32| -> Pos2 { pos2(x, r.center().y) };
            let ink = if dim { k.faint } else { k.text };
            p.text(at(r.left() + 16.0), egui::Align2::CENTER_CENTER, glyph, icon(16.0), if on { k.accent } else { ink });
            p.text(at(r.left() + 32.0), egui::Align2::LEFT_CENTER, name, inter(13.0), ink);
            if hits > 0 {
                p.text(at(r.right() - 8.0), egui::Align2::RIGHT_CENTER, hits, FontId::monospace(11.0), k.weak);
            } else if changed {
                p.circle_filled(at(r.right() - 11.0), 3.0, k.accent);
            }
            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            if if changed { resp.on_hover_text("Changed, not saved yet") } else { resp }.clicked() {
                self.page = page;
                self.search.clear();
                self.capture = None;
            }
            ui.add_space(1.0);
        }
    }

    fn body(&mut self, ui: &mut Ui, k: &Look) {
        let filter = self.search.trim().to_lowercase();
        let mut none = true;
        for (page, _, name, _, desc) in PAGES {
            let shown = if filter.is_empty() { page == self.page } else { self.hits(page, *k, &filter) > 0 };
            if !shown {
                continue;
            }
            none = false;
            ui.label(RichText::new(name).font(strong(15.0)));
            if filter.is_empty() {
                ui.add_space(2.0);
                ui.add(egui::Label::new(RichText::new(desc).size(12.0).color(k.weak)).wrap());
                ui.add_space(6.0);
            }
            ui.add_space(10.0);
            self.draw_page(page, &mut Rows { ui: Some(ui), k: *k, filter: &filter, hits: 0 });
        }
        if none {
            ui.add_space(80.0);
            ui.vertical_centered(|ui| ui.label(RichText::new("No setting matches. Try another word.").color(k.weak)));
        }
    }

    fn footer(&mut self, ui: &mut Ui, k: &Look) -> Option<Done> {
        let mut done = None;
        ui.spacing_mut().item_spacing.x = 8.0;
        let searching = !self.search.trim().is_empty();
        let reset = egui::Button::new(RichText::new("Reset page").font(inter(13.0)).color(k.weak)).frame_when_inactive(false).min_size(vec2(0.0, 28.0));
        if ui.add_enabled(!searching, reset).on_hover_text("Put this page back to the defaults").clicked() {
            self.reset(self.page);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let save = egui::Button::new(RichText::new("Save").font(strong(13.0)).color(k.on_accent)).fill(k.accent).stroke(Stroke::NONE);
            if ui.add(save.min_size(vec2(68.0, 28.0))).clicked() {
                done = Some(Done::Save);
            }
            if ui.add(egui::Button::new(RichText::new("Cancel").font(inter(13.0))).min_size(vec2(68.0, 28.0))).clicked() {
                done = Some(Done::Cancel);
            }
            let n = PAGES.iter().filter(|p| self.changed(p.0)).count();
            if n > 0 {
                ui.label(RichText::new(format!("Unsaved changes on {n} page{}", if n == 1 { "" } else { "s" })).size(12.0).color(k.weak));
            }
        });
        done
    }

    /// The window; returns whether it was closed, and how.
    fn show(&mut self, ctx: &egui::Context) -> Option<Done> {
        let mut done = None;
        let visuals = &ctx.global_style().visuals;
        let k = Look::of(visuals);
        let screen = ctx.content_rect();
        let (w, h) = ((screen.width() - 32.0).min(820.0), (screen.height() - 32.0).clamp(300.0, 640.0));
        const SIDE: f32 = 208.0;
        let frame = egui::Frame::new().fill(k.panel).stroke(Stroke::new(1.0, k.border)).corner_radius(8).shadow(visuals.window_shadow);
        egui::Modal::new(egui::Id::unique("settings")).frame(frame).show(ctx, |ui| {
            k.apply(ui);
            let esc = self.capture_key(ui);
            let (all, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
            let (top, foot) = (all.top() + 40.0, all.bottom() - 52.0);
            let part = |a: Pos2, b: Pos2| egui::UiBuilder::new().max_rect(Rect::from_min_max(a, b));
            // Title.
            ui.painter().text(pos2(all.left() + 16.0, all.top() + 20.0), egui::Align2::LEFT_CENTER, "Settings", strong(15.0), k.text);
            ui.scope_builder(part(pos2(all.right() - 34.0, all.top() + 8.0), pos2(all.right() - 10.0, top)), |ui| {
                if icon_button(ui, &k, ICON_X, "Close (Esc): throws the changes away", true) {
                    done = Some(Done::Cancel);
                }
            });
            // Sidebar.
            let side = Rect::from_min_max(pos2(all.left(), top), pos2(all.left() + SIDE, foot));
            ui.painter().rect_filled(side, 0.0, k.side);
            ui.scope_builder(part(side.min + vec2(8.0, 10.0), side.max - vec2(8.0, 4.0)), |ui| {
                ui.set_clip_rect(side.intersect(ui.clip_rect()));
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                egui::ScrollArea::vertical().id_salt("settings pages").auto_shrink([false, false]).show(ui, |ui| self.sidebar(ui, &k));
            });
            // Page.
            ui.scope_builder(part(pos2(side.right() + 1.0, top), pos2(all.right(), foot)), |ui| {
                let salt = ("settings page", self.page as u8, self.search.is_empty());
                egui::ScrollArea::vertical().id_salt(salt).auto_shrink([false, false]).show(ui, |ui| {
                    egui::Frame::new().inner_margin(egui::Margin { left: 20, right: 20, top: 16, bottom: 0 }).show(ui, |ui| {
                        let room = ui.available_width();
                        ui.set_width(room);
                        ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
                        self.body(ui, &k);
                        #[cfg(test)]
                        {
                            self.overflow = ui.min_rect().width() - room;
                        }
                    });
                });
            });
            // Foot.
            let inside = part(pos2(all.left() + 8.0, foot + 12.0), pos2(all.right() - 16.0, foot + 40.0));
            ui.scope_builder(inside.layout(Layout::left_to_right(Align::Center)), |ui| done = done.or(self.footer(ui, &k)));
            for y in [top, foot] {
                ui.painter().hline(all.x_range(), y, Stroke::new(1.0, k.line));
            }
            ui.painter().vline(side.right(), side.y_range(), Stroke::new(1.0, k.line));
            if self.capture.is_none() && !esc && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                done = done.or(Some(Done::Cancel));
            }
        });
        done
    }
}

impl App {
    pub(super) fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.settings_ui.open {
            return;
        }
        let Some(done) = self.settings_ui.show(ctx) else { return };
        self.settings_ui.open = false;
        if done == Done::Save {
            let recent = std::mem::take(&mut self.settings.recent_files);
            let open = self.settings.open_file.take();
            self.settings = self.settings_ui.draft.clone();
            self.settings.recent_files = recent;
            self.settings.open_file = open;
            self.settings.other_libraries.retain(|p| !p.trim().is_empty());
            self.keymap = self.settings_ui.keymap.clone();
            self.apply_settings(ctx);
            self.save_settings();
            self.set_status("Settings saved");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Key, Modifiers, PointerButton};

    struct Window {
        st: SettingsUi,
        ctx: egui::Context,
        done: Option<Done>,
    }

    impl Window {
        fn new(s: &Settings) -> Window {
            let mut st = SettingsUi::default();
            st.open(s, &Keymap::default());
            let mut w = Window { st, ctx: egui::Context::default(), done: None };
            install_fonts(&w.ctx);
            w.frame(vec![]);
            w.frame(vec![]);
            w
        }

        fn frame(&mut self, events: Vec<Event>) {
            let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900.0, 700.0))), events, ..Default::default() };
            let (st, done) = (&mut self.st, &mut self.done);
            self.ctx.run_ui(raw, |ui| *done = done.or(st.show(ui.ctx()))).drop_without_applying_deltas();
        }

        fn click(&mut self, x: f32, y: f32) {
            let pos = pos2(x, y);
            let button = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            self.frame(vec![Event::PointerMoved(pos)]);
            self.frame(vec![button(true)]);
            self.frame(vec![button(false)]);
        }

        fn key(&mut self, key: Key, modifiers: Modifiers) {
            self.frame(vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }]);
        }
    }

    #[test]
    fn every_page_fits_its_room() {
        let long = "/a/very/long/path/".repeat(12);
        let s = Settings { library_path: long.clone(), other_libraries: vec![long.clone(), String::new()], import_folder: long.clone(), default_license: long, ..Default::default() };
        let mut w = Window::new(&s);
        for p in PAGES {
            w.st.page = p.0;
            w.frame(vec![]);
            w.frame(vec![]);
            assert!(w.st.overflow <= 0.5, "{:?} is {} too wide", p.0, w.st.overflow);
            assert!(w.st.hits(p.0, Look::of(&egui::Visuals::dark()), "") > 0);
            assert!(!w.st.changed(p.0), "{:?}: only looking changes nothing", p.0);
        }
        w.st.search = "colour".into();
        w.frame(vec![]);
        assert!(w.st.overflow <= 0.5);
    }

    #[test]
    fn the_search_finds_settings_by_label_and_other_words() {
        let mut st = SettingsUi::default();
        let k = Look::of(&egui::Visuals::dark());
        let mut found = |f: &str| PAGES.iter().map(|p| p.0).filter(|p| st.hits(*p, k, f) > 0).collect::<Vec<_>>();
        assert_eq!(found("crash backup"), [Page::General]);
        assert_eq!(found("ldrawunf"), [Page::Library]);
        assert_eq!(found("vertex marker"), [Page::View3D]);
        assert_eq!(found("trackball"), [Page::Mouse]);
        assert!(found("subfile reference").contains(&Page::Keyboard));
        assert!(found("no such setting").is_empty());
    }

    /// Every setting is on one page: a changed one shows there and nowhere
    /// else, and Reset page puts back that page only.
    #[test]
    fn pages_know_their_changes() {
        let mut st = SettingsUi::default();
        st.draft.free_orbit = true;
        st.draft.other_libraries = vec!["a.zip".into()];
        st.draft.show_bfc_back = true;
        st.keymap.set(Action::InsertReference, None);
        let changed = |st: &SettingsUi| PAGES.iter().map(|p| p.0).filter(|p| st.changed(*p)).collect::<Vec<_>>();
        assert_eq!(changed(&st), [Page::Keyboard, Page::Library, Page::View3D, Page::Mouse]);
        st.reset(Page::Library);
        st.reset(Page::Keyboard);
        assert_eq!(changed(&st), [Page::View3D, Page::Mouse]);
        assert!(st.draft.other_libraries.is_empty());
    }

    #[test]
    fn clicks_and_keys() {
        let mut w = Window::new(&Settings::default());
        // The first row's switch: the window is 820 x 640 in the middle of 900 x 700.
        let (left, top) = (40.0, 30.0);
        assert!(w.st.draft.reopen_last_file);
        w.click(left + 820.0 - 20.0 - 12.0 - 16.0, top + 40.0 + 110.0);
        assert!(!w.st.draft.reopen_last_file, "the switch");
        assert!(w.st.changed(Page::General));
        // Appearance, the second page in the sidebar.
        w.click(left + 80.0, top + 40.0 + 10.0 + 28.0 + 14.0 + 20.0 + 29.0 + 14.0);
        assert_eq!(w.st.page, Page::Appearance);
        // Setting a shortcut: Esc stops only that; the next Esc closes.
        w.st.capture = Some(Action::Undo);
        w.key(Key::Escape, Modifiers::NONE);
        assert_eq!((w.st.capture, w.done), (None, None));
        w.st.capture = Some(Action::Undo);
        w.key(Key::U, Modifiers::COMMAND);
        assert_eq!(w.st.keymap.shortcut(Action::Undo).map(|s| s.logical_key), Some(Key::U));
        w.key(Key::Escape, Modifiers::NONE);
        assert_eq!(w.done, Some(Done::Cancel));
    }
}
