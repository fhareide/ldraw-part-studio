//! The window of File > Import from LEGO instructions: parts or sets at the
//! left, the elements of the one picked at the right, as a grid of pictures
//! or a list. Only what is on screen is drawn, and only its pictures fetched.

use super::App;
use super::bi_import::{Mode, Want, age, want, want_number};
use super::bi_index::{BiIndex, Element, InLdraw};
use super::bi_pics::{Kind, Shown};
use super::settings_ui::{ICON_SEARCH, ICON_X, Look, icon, icon_button, inter, segments, strong};
use super::viewheader::{bar_menu, drop_button, menu_choice};
use crate::settings::{LdrawFilter, LegoView, MouldFilter, PrintFilter, SortBy};
use eframe::egui::{self, Align, Align2, Color32, Layout, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use std::sync::Arc;

const SIDE: f32 = 300.0;
const FOOT: f32 = 46.0;
/// The narrowest and widest pictures of the grid.
const SIZES: std::ops::RangeInclusive<f32> = 72.0..=220.0;

const MOULDS: [(MouldFilter, &str, &str); 3] =
    [(MouldFilter::Any, "All moulds", ""), (MouldFilter::Missing, "Not in LDraw", "new to make"), (MouldFilter::Has, "In LDraw", "")];
const PRINTS: [(PrintFilter, &str, &str); 3] = [(PrintFilter::Any, "Printed or plain", ""), (PrintFilter::Printed, "Printed", ""), (PrintFilter::Plain, "Plain", "")];
const LDRAW: [(LdrawFilter, &str, &str); 4] = [
    (LdrawFilter::Any, "In LDraw or not", ""),
    (LdrawFilter::NoMould, "New mould", "LDraw lacks the shape"),
    (LdrawFilter::NoPrint, "New print", "has the shape only"),
    (LdrawFilter::Has, "In LDraw", ""),
];
const SORTS: [(SortBy, &str, &str); 5] = [
    (SortBy::Usual, "Usual order", "most used first in a set"),
    (SortBy::MissingFirst, "New to LDraw first", ""),
    (SortBy::Newest, "Newest first", "by its newest set"),
    (SortBy::Name, "Name", ""),
    (SortBy::Colour, "Colour", ""),
];

/// What a click in the elements asks for.
enum Ask {
    Only(String),
    Toggle(String),
    Import(Want),
    Show(Mode, String),
    Prints(String),
}

/// A menu button of a filter, lit when it is not at its default. Returns the
/// new choice.
fn filter<T: Copy + PartialEq>(ui: &mut Ui, k: &Look, what: &str, list: &[(T, &str, &str)], now: T) -> Option<T> {
    let name = list.iter().find(|c| c.0 == now).map_or("", |c| c.1);
    let r = drop(ui, k, what, name, now != list[0].0);
    let mut picked = None;
    bar_menu(&r, 250.0, false, |ui| {
        for (v, name, about) in list {
            if menu_choice(ui, *v == now, name, about).clicked() {
                picked = Some(*v);
            }
        }
    });
    picked
}

/// A button with a word and an arrow, as wide as it needs.
fn drop(ui: &mut Ui, k: &Look, what: &str, text: &str, lit: bool) -> Response {
    let w = ui.painter().layout_no_wrap(text.into(), inter(12.0), k.text).size().x + 30.0;
    let (r, _) = ui.allocate_exact_size(vec2(w, 28.0), Sense::hover());
    let resp = drop_button(ui, r, &format!("{what}: {text}"), text, what, None);
    if lit {
        ui.painter().rect_stroke(r, 6.0, Stroke::new(1.0, k.accent), StrokeKind::Inside);
    }
    resp
}

/// Text on one line, cut with … at `width`.
fn line(ui: &Ui, at: egui::Pos2, width: f32, text: &str, font: egui::FontId, c: Color32) {
    lines(ui, at, width, 1, text, font, c);
}

/// Text on `most` lines, cut with … at the end of the last.
fn lines(ui: &Ui, at: egui::Pos2, width: f32, most: usize, text: &str, font: egui::FontId, c: Color32) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, c);
    job.wrap = egui::text::TextWrapping { max_rows: most, break_anywhere: most == 1, ..egui::text::TextWrapping::truncate_at_width(width.max(1.0)) };
    let g = ui.painter().layout_job(job);
    ui.painter().galley(at, g, c);
}

/// A label with a colour behind it; returns its width.
fn pill(ui: &Ui, at: egui::Pos2, text: &str, c: Color32) -> f32 {
    let g = ui.painter().layout_no_wrap(text.into(), strong(10.0), c);
    let r = Rect::from_min_size(at, g.size() + vec2(10.0, 4.0));
    // on a photo, which is white in both themes
    ui.painter().rect(r, 4.0, Color32::from_rgb(0x1f, 0x22, 0x26), Stroke::new(1.0, c.gamma_multiply(0.6)), StrokeKind::Inside);
    ui.painter().galley(r.min + vec2(5.0, 2.0), g, c);
    r.width()
}

fn badge(l: &InLdraw) -> (&'static str, Color32) {
    match l {
        InLdraw::Yes(_) => ("In LDraw", Color32::from_rgb(0x8c, 0xe0, 0x8c)),
        InLdraw::Mould(_) => ("New print", Color32::from_rgb(0x8a, 0xc6, 0xff)),
        InLdraw::No => ("New mould", Color32::from_rgb(0xff, 0xc1, 0x5e)),
    }
}

fn plural(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// Pages about an element, a design or a set, on other sites.
fn part_pages(e: &Element) -> Vec<(&'static str, String)> {
    let id = if e.element.is_empty() { &e.design } else { &e.element };
    let mut v = vec![];
    if !e.part.is_empty() {
        v.push(("Rebrickable", format!("https://rebrickable.com/parts/{}/", e.part)));
    }
    v.push(("BrickLink", format!("https://www.bricklink.com/v2/search.page?q={id}")));
    if !e.element.is_empty() {
        v.push(("Brickset", format!("https://brickset.com/parts/{id}")));
        v.push(("LEGO Pick a Brick", format!("https://www.lego.com/pick-and-build/pick-a-brick?query={id}")));
    }
    v
}

fn set_pages(sku: &str) -> Vec<(&'static str, String)> {
    vec![
        ("Rebrickable", format!("https://rebrickable.com/sets/{sku}-1/")),
        ("BrickLink", format!("https://www.bricklink.com/v2/catalog/catalogitem.page?S={sku}-1")),
        ("Brickset", format!("https://brickset.com/sets/{sku}-1/")),
    ]
}

fn tracker_page(number: &str) -> String {
    format!("https://library.ldraw.org/parts/list?tableSearch={number}")
}

fn open(ui: &Ui, url: String) {
    ui.ctx().open_url(egui::OpenUrl::new_tab(url));
}

fn page_buttons(ui: &mut Ui, pages: Vec<(&'static str, String)>) {
    for (name, url) in pages {
        if ui.button(format!("Open on {name}")).clicked() {
            open(ui, url);
            ui.close();
        }
    }
}

impl App {
    pub(super) fn import_dialog(&mut self, ctx: &egui::Context) {
        if !self.bi.open {
            self.bi_in_background(ctx);
            return;
        }
        self.bi_tick(ctx);
        let mut open = true;
        let screen = ctx.content_rect().size();
        let k = Look::of(&ctx.global_style().visuals);
        let frame = egui::Frame::window(&ctx.global_style()).fill(k.panel).stroke(Stroke::new(1.0, k.border)).inner_margin(0);
        egui::Window::new("Import from LEGO instructions")
            .open(&mut open)
            .frame(frame)
            .default_size([(screen.x - 40.0).min(1080.0), (screen.y - 80.0).min(700.0)])
            .min_size([660.0_f32.min(screen.x - 20.0), 380.0])
            .resizable(true)
            .collapsible(false)
            .show(ctx, |ui| {
                k.apply(ui);
                let all = ui.available_rect_before_wrap();
                ui.allocate_rect(all, Sense::hover());
                ui.scope_builder(egui::UiBuilder::new().max_rect(all), |ui| self.import_ui(ui, &k));
            });
        self.bi.open &= open;
        if self.bi.found == Some(true) {
            self.bi_pictures(ctx);
        }
    }

    /// A download under way: what it is, how far, and Cancel.
    fn download_ui(&mut self, ui: &mut Ui) {
        let Some(d) = &self.bi.download else { return };
        let done = d.done.load(std::sync::atomic::Ordering::Relaxed) as f32;
        ui.horizontal(|ui| match &d.release {
            Some(r) if r.size > 0 => {
                let mb = |b: f32| b / 1_000_000.0;
                ui.add(
                    egui::ProgressBar::new(done / r.size as f32)
                        .desired_width(320.0)
                        .text(format!("Downloading tex2ldraw {}: {:.0} of {:.0} MB", r.version, mb(done), mb(r.size as f32))),
                );
                if ui.button("Cancel").clicked() {
                    d.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            }
            _ => {
                ui.spinner();
                ui.label("Asking GitHub for the latest tex2ldraw...");
            }
        });
    }

    /// No tex2ldraw on this computer: say what it is and offer to download it.
    fn missing_ui(&mut self, ui: &mut Ui) {
        ui.heading("This needs tex2ldraw");
        ui.label(
            "tex2ldraw is a free app by the same author that reads LEGO's Building Instructions. \
             Part Studio asks it for the parts and sets to search, and for the mesh of the part you pick. \
             It isn't on this computer yet.",
        );
        ui.add_space(6.0);
        if let Some(why) = super::t2l::unsupported() {
            ui.colored_label(ui.visuals().warn_fg_color, why);
        } else if self.bi.download.is_some() {
            self.download_ui(ui);
        } else {
            ui.horizontal(|ui| {
                if ui.button("Download tex2ldraw").on_hover_text("The latest release from GitHub, about 150 MB, kept in Part Studio's settings folder").clicked() {
                    self.bi.error = None;
                    self.bi.download = Some(super::t2l::start_download(ui.ctx()));
                }
                ui.hyperlink_to("Its download page", super::t2l::PAGE);
            });
        }
        ui.add_space(6.0);
        ui.label(RichText::new("Installed it already? Put it in Applications (macOS) or set its command in Settings > Library and import.").small().weak());
        if ui.button("Look again").clicked() {
            self.bi.found = None;
        }
        if let Some(e) = self.bi.error.clone() {
            ui.colored_label(ui.visuals().error_fg_color, e);
        }
    }

    pub(super) fn import_ui(&mut self, ui: &mut Ui, k: &Look) {
        let all = ui.max_rect();
        let part = |r: Rect| egui::UiBuilder::new().max_rect(r);
        if self.bi.found == Some(false) {
            ui.scope_builder(part(all.shrink(20.0)), |ui| self.missing_ui(ui));
            return;
        }
        let mut top = all.top() + 48.0;
        ui.scope_builder(part(Rect::from_min_max(all.min + vec2(12.0, 10.0), pos2(all.right() - 12.0, top))), |ui| {
            ui.horizontal(|ui| self.search_row(ui, k));
        });
        // Parts or sets, and which: the lists below are of what was just chosen.
        self.bi_lists();
        if self.bi.download.is_some() || self.bi.update.is_some() {
            ui.scope_builder(part(Rect::from_min_max(pos2(all.left() + 12.0, top), pos2(all.right() - 12.0, top + 30.0))), |ui| self.update_row(ui));
            top += 36.0;
        }
        let foot = all.bottom() - FOOT;
        ui.painter().hline(all.x_range(), top, Stroke::new(1.0, k.line));
        ui.painter().hline(all.x_range(), foot, Stroke::new(1.0, k.line));
        let side = Rect::from_min_max(pos2(all.left(), top + 1.0), pos2(all.left() + SIDE, foot));
        ui.painter().rect_filled(side, 0.0, k.side);
        ui.scope_builder(part(side.shrink2(vec2(8.0, 8.0))), |ui| {
            ui.set_clip_rect(side.intersect(ui.clip_rect()));
            self.results_ui(ui, k);
        });
        self.bi_lists();
        let main = Rect::from_min_max(pos2(side.right() + 12.0, top + 9.0), pos2(all.right() - 4.0, foot));
        ui.scope_builder(part(main), |ui| {
            ui.set_clip_rect(main.intersect(ui.clip_rect()));
            self.elements_ui(ui, k);
        });
        ui.scope_builder(part(Rect::from_min_max(pos2(all.left() + 8.0, foot + 9.0), pos2(all.right() - 12.0, all.bottom()))), |ui| {
            ui.horizontal(|ui| self.import_row(ui, k));
        });
    }

    fn search_row(&mut self, ui: &mut Ui, k: &Look) {
        let parts = self.bi.mode == Mode::Parts;
        if let Some(i) = segments(ui, k, "Search in", &["Parts", "Sets"], usize::from(!parts)) {
            let mode = if i == 0 { Mode::Parts } else { Mode::Sets };
            if mode != self.bi.mode {
                self.bi.mode = mode;
                self.bi.picked = None;
                self.bi.selected.clear();
                self.bi.colour = None;
            }
        }
        // searched as you type: the index is in memory
        let hint = if parts { "Part number, name, print, colour or set" } else { "Set number, name, theme, year or a part in it" };
        let width = (ui.available_width() - 330.0).clamp(160.0, 420.0);
        let margin = egui::Margin { left: 28, right: 28, top: 5, bottom: 5 };
        let r = ui.add_sized([width, 28.0], egui::TextEdit::singleline(&mut self.bi.query).hint_text(hint).margin(margin).align(Align2::LEFT_CENTER)).rect;
        ui.painter().text(pos2(r.left() + 15.0, r.center().y), Align2::CENTER_CENTER, ICON_SEARCH, icon(14.0), k.weak);
        if !self.bi.query.is_empty() {
            let x = Rect::from_center_size(pos2(r.right() - 15.0, r.center().y), vec2(24.0, 24.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(x), |ui| {
                if icon_button(ui, k, ICON_X, "Clear the search", true) {
                    self.bi.query.clear();
                }
            });
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if self.bi.indexing.is_some() {
                ui.label(RichText::new("Updating the index, about half a minute").small().weak());
                ui.spinner();
                return;
            }
            if ui.button("Update index").on_hover_text("Have tex2ldraw write the index again, with the sets it has read since. Done by itself once a day.").clicked() {
                self.bi.error = None;
                self.bi_renew_index(ui.ctx());
            }
            let text = match &self.bi.index {
                Some(ix) => format!("{} sets, index of {}", ix.sets.len(), age(ix.made)),
                None if self.bi.loading.is_some() => "Reading the index...".into(),
                None => "No index yet".into(),
            };
            let tip = self.bi.index.as_ref().map(|ix| format!("{} moulds and {} elements in {} sets", ix.moulds.len(), ix.elements.len(), ix.sets.len()));
            let r = ui.label(RichText::new(text).small().weak());
            if let Some(t) = tip {
                r.on_hover_text(t);
            }
        });
    }

    fn update_row(&mut self, ui: &mut Ui) {
        if self.bi.download.is_some() {
            self.download_ui(ui);
        } else if let Some(r) = self.bi.update.clone() {
            ui.horizontal(|ui| {
                let have = super::t2l::downloaded_version().unwrap_or_default();
                ui.label(format!("tex2ldraw {} is out (you have {have}).", r.version));
                if ui.button("Update").clicked() {
                    self.bi.download = Some(super::t2l::start_download(ui.ctx()));
                }
                if ui.button("Not now").clicked() {
                    self.bi.update = None;
                }
            });
        }
    }

    /// A picture in a box, white behind it as the photos are.
    fn bi_picture(&mut self, ui: &Ui, r: Rect, kind: Kind, id: &str, k: &Look) {
        let p = ui.painter();
        match self.bi.pics.get(kind, id) {
            Shown::Pic(t) => {
                p.rect_filled(r, 5.0, Color32::WHITE);
                let (box_, ts) = (r.shrink(3.0), t.resolution_vec2());
                let at = Rect::from_center_size(r.center(), ts * (box_.width() / ts.x).min(box_.height() / ts.y));
                p.image(t.id(), at, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            }
            Shown::Waiting => {
                p.rect_filled(r, 5.0, k.raised);
            }
            Shown::None => {
                p.rect_filled(r, 5.0, k.raised);
                if r.width() > 60.0 {
                    p.text(r.center(), Align2::CENTER_CENTER, "No picture", inter(11.0), k.faint);
                }
            }
        }
    }

    fn save_lego_view(&mut self, v: LegoView) {
        self.settings.lego_view = v;
        let _ = self.settings.save();
    }

    // -------------------------------------------------- parts or sets

    fn results_ui(&mut self, ui: &mut Ui, k: &Look) {
        let sets = self.bi.mode == Mode::Sets;
        let Some(ix) = self.bi.index.clone() else {
            let msg = if self.bi.indexing.is_some() { "tex2ldraw is writing the index of LEGO's instructions. This takes about half a minute the first time." } else { "Waiting for the index..." };
            ui.label(RichText::new(msg).weak());
            return;
        };
        ui.horizontal(|ui| {
            if !sets {
                let mut v = self.settings.lego_view;
                if let Some(m) = filter(ui, k, "Moulds", &MOULDS, v.moulds) {
                    v.moulds = m;
                    self.save_lego_view(v);
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(plural(self.bi.results.len(), if sets { "set" } else { "mould" })).small().weak());
            });
        });
        ui.add_space(4.0);
        if self.bi.results.is_empty() {
            ui.label(RichText::new("Nothing found. Try fewer words.").weak());
            return;
        }
        ui.spacing_mut().item_spacing.y = 2.0;
        let n = self.bi.results.len();
        let salt = ("bi-results", sets, &self.bi.query);
        egui::ScrollArea::vertical().id_salt(salt).auto_shrink([false, false]).show_rows(ui, 56.0, n, |ui, range| {
            for i in range {
                let i = self.bi.results[i];
                self.result_row(ui, k, &ix, i, sets);
            }
        });
    }

    fn result_row(&mut self, ui: &mut Ui, k: &Look, ix: &BiIndex, i: usize, sets: bool) {
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::click());
        let (key, name, sub, missing) = if sets {
            let s = &ix.sets[i];
            let sub = [s.year.as_str(), s.theme.as_str()].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ");
            (&s.sku, s.name.as_str(), sub, false)
        } else {
            let m = &ix.moulds[i];
            let ldraw = m.ldraw.as_ref().map_or("not in LDraw".into(), |l| format!("{l}.dat"));
            let printed = if m.printed > 0 { format!(", {} printed", m.printed) } else { String::new() };
            (&m.mould, ix.mould_name(m), format!("{ldraw} · {}{printed}", plural(m.elements as usize, "version")), m.ldraw.is_none())
        };
        let on = self.bi.picked.as_ref() == Some(key);
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, format!("{key} {name}")));
        if on || resp.hovered() || resp.has_focus() {
            ui.painter().rect_filled(rect, 6.0, if on { k.chosen } else { k.raised });
        }
        let pic = Rect::from_min_size(rect.min + vec2(4.0, 4.0), vec2(if sets { 64.0 } else { 48.0 }, 48.0));
        match sets {
            true => self.bi_picture(ui, pic, Kind::Set, key, k),
            false => self.bi_picture(ui, pic, Kind::Element, &ix.moulds[i].element, k),
        }
        let (x, w) = (pic.right() + 8.0, rect.right() - pic.right() - 14.0);
        line(ui, pos2(x, rect.top() + 4.0), w, name, strong(12.5), k.text);
        line(ui, pos2(x, rect.top() + 21.0), w, key, inter(11.5), k.text);
        line(ui, pos2(x, rect.top() + 37.0), w, &sub, inter(11.0), if missing { ui.visuals().warn_fg_color } else { k.weak });
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            let key = key.clone();
            self.bi.show(self.bi.mode, &key);
        }
    }

    // -------------------------------------------------- elements

    fn elements_ui(&mut self, ui: &mut Ui, k: &Look) {
        let (Some(ix), Some(picked)) = (self.bi.index.clone(), self.bi.picked.clone()) else {
            ui.add_space(ui.available_height() * 0.4);
            ui.vertical_centered(|ui| ui.label(RichText::new(if self.bi.mode == Mode::Parts { "Pick a part to see its colours and prints" } else { "Pick a set to see its parts" }).color(k.weak)));
            return;
        };
        self.elements_head(ui, k, &ix, &picked);
        ui.add_space(6.0);
        self.filter_row(ui, k);
        ui.add_space(8.0);
        if self.bi.rows.is_empty() {
            let msg = if self.bi.of == 0 { "The index has no elements of this." } else { "Nothing here matches the filters." };
            ui.label(RichText::new(msg).weak());
            return;
        }
        let ask = if self.settings.lego_view.list { self.list(ui, k, &ix) } else { self.grid(ui, k, &ix) };
        self.bi.to_top = false;
        match ask {
            Some(Ask::Only(key)) => {
                let again = self.bi.selected.len() == 1 && self.bi.selected.contains(&key);
                self.bi.select_only((!again).then_some(key));
            }
            Some(Ask::Toggle(key)) => self.bi.toggle(&key),
            Some(Ask::Import(w)) => self.bi_import(vec![w], ui.ctx()),
            Some(Ask::Show(mode, key)) => self.bi.show(mode, &key),
            Some(Ask::Prints(design)) => self.prints_in_tex2ldraw(design),
            None => {}
        }
    }

    /// What is picked, how much of it shows, and its buttons.
    fn elements_head(&mut self, ui: &mut Ui, k: &Look, ix: &BiIndex, picked: &str) {
        let sets = self.bi.mode == Mode::Sets;
        let (name, more) = if sets {
            let s = ix.set(picked);
            (s.map_or(String::new(), |s| s.name.clone()), s.map_or(String::new(), |s| format!("{} {}", s.theme, s.year)))
        } else {
            let m = ix.mould(picked);
            let l = m.and_then(|m| m.ldraw.as_ref()).map_or("LDraw lacks this mould".into(), |l| format!("In LDraw as {l}.dat"));
            (m.map_or(String::new(), |m| ix.mould_name(m).to_string()), l)
        };
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width() - 8.0, 36.0), Sense::hover());
        let mut left = r.right();
        ui.scope_builder(egui::UiBuilder::new().max_rect(r).layout(Layout::right_to_left(Align::Center)), |ui| {
            let b = drop(ui, k, "Pages about it", "Web pages", false);
            bar_menu(&b, 210.0, false, |ui| {
                if sets {
                    page_buttons(ui, set_pages(picked));
                } else {
                    let e = self.bi.rows.first().map(|r| &ix.elements[r.el]);
                    let mut pages = vec![("Rebrickable", format!("https://rebrickable.com/search/?show_printed=on&search_type=part&q={picked}"))];
                    pages.push(("BrickLink", format!("https://www.bricklink.com/v2/search.page?q={picked}")));
                    let number = ix.mould(picked).and_then(|m| m.ldraw.clone()).or(e.map(|e| e.design.clone())).unwrap_or(picked.into());
                    pages.push(("the LDraw Parts Tracker", tracker_page(&number)));
                    page_buttons(ui, pages);
                }
            });
            if sets {
                if ui.button("Instructions").on_hover_text("The set's building instructions as PDFs, on LEGO's page").clicked() {
                    open(ui, format!("https://www.lego.com/service/building-instructions/{picked}"));
                }
            } else {
                let coming = self.bi.is_coming(picked);
                let b = ui.add_enabled(!coming, egui::Button::new("Import plain shape"));
                if b.on_hover_text("The mould in the main colour (16), without the colours of one element").clicked() {
                    let w = Want { id: picked.to_string(), element: false, open: true, again: false };
                    self.bi_import(vec![w], ui.ctx());
                }
            }
            left = ui.min_rect().left();
        });
        let w = left - r.left() - 12.0;
        line(ui, r.min, w, &format!("{picked}  {name}"), strong(14.0), k.text);
        let count = match (self.bi.rows.len(), self.bi.of) {
            (n, of) if n == of => plural(of, if sets { "part" } else { "version" }),
            (n, of) => format!("{n} of {of} shown"),
        };
        line(ui, r.min + vec2(0.0, 20.0), w, &format!("{count} · {more}"), inter(11.5), k.weak);
    }

    fn filter_row(&mut self, ui: &mut Ui, k: &Look) {
        let mut v = self.settings.lego_view;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            if let Some(p) = filter(ui, k, "Prints", &PRINTS, v.print) {
                v.print = p;
            }
            if let Some(l) = filter(ui, k, "LDraw", &LDRAW, v.ldraw) {
                v.ldraw = l;
            }
            let any = "Any colour";
            let r = drop(ui, k, "Colour", self.bi.colour.as_deref().unwrap_or(any), self.bi.colour.is_some());
            let mut colour = None;
            bar_menu(&r, 230.0, false, |ui| {
                egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    if menu_choice(ui, self.bi.colour.is_none(), any, "").clicked() {
                        colour = Some(None);
                    }
                    for (c, n) in &self.bi.colours {
                        if menu_choice(ui, self.bi.colour.as_ref() == Some(c), c, &n.to_string()).clicked() {
                            colour = Some(Some(c.clone()));
                        }
                    }
                });
            });
            if let Some(c) = colour {
                self.bi.colour = c;
            }
            if let Some(s) = filter(ui, k, "Sort by", &SORTS, v.sort) {
                v.sort = s;
            }
            let quiet = |t: &str| egui::Button::new(RichText::new(t).font(inter(12.0)).color(k.accent)).frame_when_inactive(false);
            let set = (v.print, v.ldraw) != Default::default() || self.bi.colour.is_some();
            if set && ui.add(quiet("Clear filters")).clicked() {
                (v.print, v.ldraw) = Default::default();
                self.bi.colour = None;
            }
            if self.bi.narrowed && ui.add(quiet(&format!("Show all {}", self.bi.of))).on_hover_text("Also the versions without the words searched for").clicked() {
                self.bi.all_versions = true;
            }
            if let Some(i) = segments(ui, k, "Show as", &["Grid", "List"], usize::from(v.list)) {
                v.list = i == 1;
            }
            if !v.list {
                ui.spacing_mut().slider_width = 80.0;
                ui.add(egui::Slider::new(&mut v.size, SIZES).show_value(false)).on_hover_text("Picture size");
            }
        });
        if v != self.settings.lego_view {
            // a drag of the slider is saved when it ends
            if ui.input(|i| i.pointer.any_down()) {
                self.settings.lego_view = v;
            } else {
                self.save_lego_view(v);
            }
        } else if ui.input(|i| i.pointer.any_released()) {
            self.save_lego_view(v);
        }
    }

    fn grid(&mut self, ui: &mut Ui, k: &Look, ix: &Arc<BiIndex>) -> Option<Ask> {
        const GAP: f32 = 8.0;
        let size = self.settings.lego_view.size.clamp(*SIZES.start(), *SIZES.end());
        let room = ui.available_width() - 14.0;
        let cols = (((room + GAP) / (size + 12.0 + GAP)) as usize).max(1);
        // the cards share out the room left over
        let w = (room + GAP) / cols as f32 - GAP;
        let h = w - 12.0 + 74.0;
        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
        let mut area = egui::ScrollArea::vertical().id_salt("bi-grid").auto_shrink([false, false]);
        if self.bi.to_top {
            area = area.vertical_scroll_offset(0.0);
        }
        let mut ask = None;
        area.show_rows(ui, h, self.bi.rows.len().div_ceil(cols), |ui, rows| {
            for row in rows {
                ui.horizontal(|ui| {
                    for i in row * cols..((row + 1) * cols).min(self.bi.rows.len()) {
                        let (r, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
                        let (el, ldraw) = (self.bi.rows[i].el, self.bi.rows[i].ldraw.clone());
                        let e = &ix.elements[el];
                        let on = self.card(ui, k, r, &resp, e);
                        let pic = Rect::from_min_size(r.min + vec2(6.0, 6.0), vec2(w - 12.0, w - 12.0));
                        self.bi_picture(ui, pic, Kind::Element, &e.element, k);
                        let (text, c) = badge(&ldraw);
                        pill(ui, pic.left_bottom() + vec2(4.0, -21.0), text, c);
                        let (x, tw) = (r.left() + 8.0, w - 16.0);
                        lines(ui, pos2(x, pic.bottom() + 4.0), tw, 2, title(e), strong(11.5), k.text);
                        line(ui, pos2(x, pic.bottom() + 35.0), tw, &e.color, inter(11.0), k.weak);
                        line(ui, pos2(x, pic.bottom() + 50.0), tw, &format!("{} · {}", e.key(), self.uses(e)), inter(11.0), k.weak);
                        ask = self.element_input(ui, k, ix, e, &ldraw, &resp, on, pic.left_top() + vec2(12.0, 12.0)).or(ask.take());
                    }
                });
            }
        });
        ask
    }

    fn list(&mut self, ui: &mut Ui, k: &Look, ix: &Arc<BiIndex>) -> Option<Ask> {
        let mut area = egui::ScrollArea::vertical().id_salt("bi-list").auto_shrink([false, false]);
        if self.bi.to_top {
            area = area.vertical_scroll_offset(0.0);
        }
        ui.spacing_mut().item_spacing.y = 3.0;
        let mut ask = None;
        area.show_rows(ui, 52.0, self.bi.rows.len(), |ui, rows| {
            for i in rows {
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width() - 14.0, 52.0), Sense::click());
                let (el, ldraw) = (self.bi.rows[i].el, self.bi.rows[i].ldraw.clone());
                let e = &ix.elements[el];
                let on = self.card(ui, k, r, &resp, e);
                let pic = Rect::from_min_size(r.min + vec2(34.0, 4.0), vec2(44.0, 44.0));
                self.bi_picture(ui, pic, Kind::Element, &e.element, k);
                let w = r.right() - pic.right() - 104.0;
                line(ui, pos2(pic.right() + 10.0, r.top() + 9.0), w, title(e), strong(12.0), k.text);
                let sub = [e.color.as_str(), e.key(), &e.part, &self.uses(e)].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ");
                line(ui, pos2(pic.right() + 10.0, r.top() + 27.0), w, &sub, inter(11.0), k.weak);
                let (text, c) = badge(&ldraw);
                pill(ui, pos2(r.right() - 82.0, r.center().y - 9.0), text, c);
                ask = self.element_input(ui, k, ix, e, &ldraw, &resp, on, pos2(r.left() + 18.0, r.center().y)).or(ask.take());
            }
        });
        ask
    }

    /// The box behind an element; returns whether it is picked.
    fn card(&self, ui: &Ui, k: &Look, r: Rect, resp: &Response, e: &Element) -> bool {
        let on = self.bi.selected.contains(e.key());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, format!("{} {} {}", e.key(), title(e), e.color)));
        let edge = if on { Stroke::new(1.5, k.accent) } else { Stroke::new(1.0, if resp.hovered() || resp.has_focus() { k.faint } else { k.line }) };
        ui.painter().rect(r, 7.0, if on { k.chosen } else { k.card }, edge, StrokeKind::Inside);
        on
    }

    /// How much an element is used: in the set shown, or in how many sets.
    fn uses(&self, e: &Element) -> String {
        match (self.bi.mode, &self.bi.picked) {
            (Mode::Sets, Some(sku)) => format!("{}×", e.sets.get(sku).copied().unwrap_or(0)),
            _ => plural(e.sets.len(), "set"),
        }
    }

    /// An element's tick, tooltip, clicks and menu.
    #[allow(clippy::too_many_arguments)]
    fn element_input(&self, ui: &Ui, k: &Look, ix: &BiIndex, e: &Element, ldraw: &InLdraw, resp: &Response, on: bool, tick: egui::Pos2) -> Option<Ask> {
        let p = ui.painter();
        if on || resp.hovered() {
            let r = Rect::from_center_size(tick, vec2(17.0, 17.0));
            p.rect(r, 4.0, if on { k.accent } else { k.panel }, Stroke::new(1.0, if on { k.accent } else { k.faint }), StrokeKind::Inside);
            if on {
                p.line(vec![tick + vec2(-4.0, 0.0), tick + vec2(-1.0, 3.2), tick + vec2(4.2, -3.2)], Stroke::new(1.8, k.on_accent));
            }
        }
        if self.bi.is_coming(e.key()) {
            egui::Spinner::new().paint_at(ui, Rect::from_center_size(tick + vec2(24.0, 0.0), vec2(16.0, 16.0)));
        }
        let mut ask = None;
        let at_tick = resp.interact_pointer_pos().is_some_and(|q| (q - tick).abs().max_elem() < 14.0);
        let import = |again| Ask::Import(Want { again, ..want(e, true) });
        if resp.double_clicked() && !at_tick {
            ask = Some(import(false));
        } else if resp.clicked() {
            let add = at_tick || ui.input(|i| i.modifiers.command || i.modifiers.shift);
            ask = Some(if add { Ask::Toggle(e.key().into()) } else { Ask::Only(e.key().into()) });
        }
        resp.context_menu(|ui| {
            Look::of(ui.visuals()).apply(ui);
            ui.set_min_width(210.0);
            let item = |ui: &mut Ui, text: &str| {
                let hit = ui.button(text).clicked();
                if hit {
                    ui.close();
                }
                hit
            };
            if item(ui, "Import") {
                ask = Some(import(false));
            }
            if item(ui, "Fetch from LEGO again and import") {
                ask = Some(import(true));
            }
            if e.decorated && item(ui, "Show the mould's prints in tex2ldraw") {
                ask = Some(Ask::Prints(e.mould.clone()));
            }
            ui.separator();
            if item(ui, &format!("Copy {}", e.key())) {
                ui.ctx().copy_text(e.key().to_string());
            }
            if self.bi.mode == Mode::Sets && item(ui, &format!("All versions of {}", e.mould)) {
                ask = Some(Ask::Show(Mode::Parts, e.mould.clone()));
            }
            ui.menu_button(plural(e.sets.len(), "set"), |ui| {
                egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                    for (sku, n) in &e.sets {
                        let name = ix.set(sku).map_or("", |s| s.name.as_str());
                        if ui.button(format!("{sku} {name}  {n}×")).clicked() {
                            ask = Some(Ask::Show(Mode::Sets, sku.clone()));
                            ui.close();
                        }
                    }
                });
            });
            ui.separator();
            let number = match ldraw {
                InLdraw::Yes(p) | InLdraw::Mould(p) => p,
                InLdraw::No => &e.design,
            };
            let mut pages = part_pages(e);
            pages.push(("the LDraw Parts Tracker", tracker_page(number)));
            page_buttons(ui, pages);
        });
        resp.clone().on_hover_ui(|ui| {
            ui.set_max_width(320.0);
            ui.strong(title(e));
            let mut about = vec![format!("Element {}, design {}", if e.element.is_empty() { "without a number" } else { &e.element }, e.design)];
            if !e.part.is_empty() {
                about.push(format!("Rebrickable {}", e.part));
            }
            about.push(match ldraw {
                InLdraw::Yes(p) => format!("LDraw has it as {p}.dat"),
                InLdraw::Mould(p) => format!("LDraw has the shape as {p}.dat, but no part that says it has this print"),
                InLdraw::No => "LDraw lacks this mould".into(),
            });
            if e.decorated {
                about.push("Only the shape is imported: prints are made in tex2ldraw".into());
            }
            for a in about {
                ui.label(a);
            }
            ui.weak("Double-click to import. Right-click for more.");
        });
        ask
    }

    // -------------------------------------------------- the row at the bottom

    fn import_row(&mut self, ui: &mut Ui, k: &Look) {
        let field = egui::TextEdit::singleline(&mut self.bi.by_number).hint_text("Element or design number").margin(egui::Margin::symmetric(8, 5));
        let f = ui.add_sized([SIDE - 92.0, 28.0], field.align(Align2::LEFT_CENTER)).on_hover_text("Imports a part by its number, also one the index lacks. A design may have a revision: 3001;S");
        let by_number = want_number(self.bi.index.as_deref(), &self.bi.by_number);
        let enter = f.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let go = ui.add_enabled(by_number.is_some(), egui::Button::new("Import").min_size(vec2(0.0, 28.0)));
        go.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, by_number.is_some(), "Import by number"));
        if (go.clicked() || enter)
            && let Some(w) = by_number
        {
            self.bi_import(vec![w], ui.ctx());
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let chosen: Vec<Want> = self.bi.chosen().into_iter().map(|e| want(e, true)).collect();
            let picked = self.bi.selected.len();
            let text = if chosen.len() > 1 { format!("Import {} parts", chosen.len()) } else { "Import part".into() };
            let b = egui::Button::new(RichText::new(text).font(strong(13.0)).color(k.on_accent)).fill(k.accent).stroke(Stroke::NONE).min_size(vec2(110.0, 28.0));
            let r = ui.add_enabled(!chosen.is_empty(), b);
            if r.on_hover_text("The shapes with these elements' moulded colours, each a new part with a subpart per colour, not saved yet").clicked() {
                self.bi_import(chosen.clone(), ui.ctx());
            }
            if self.bi.importing() {
                if ui.button("Cancel").clicked() {
                    self.bi_cancel();
                }
                let (n, of) = (self.bi.done, self.bi.total);
                let text = if of > 1 { format!("Fetching part {} of {of} from LEGO", n + 1) } else { "Fetching from LEGO, a few seconds".into() };
                ui.label(RichText::new(text).small().weak());
                ui.spinner();
                return;
            }
            if self.bi.picked.is_some() && !self.bi.rows.is_empty() {
                if picked > 0 {
                    if ui.button("Clear").on_hover_text("Pick none").clicked() {
                        self.bi.select_only(None);
                    }
                } else if ui.button("Pick all").on_hover_text("Every element shown: narrow them with the filters first").clicked()
                    && let Some(ix) = self.bi.index.clone()
                {
                    self.bi.selected = self.bi.rows.iter().map(|r| ix.elements[r.el].key().to_string()).collect();
                }
            }
            let (text, c) = match (&self.bi.error, &self.bi.note) {
                (Some(e), _) => (e.clone(), k.error),
                (None, _) if picked > chosen.len() => (format!("{picked} picked, {} shapes: one part per mould", chosen.len()), k.weak),
                (None, _) if picked > 1 => (format!("{picked} picked"), k.weak),
                (None, Some(n)) => (n.clone(), k.ok),
                _ => (String::new(), k.weak),
            };
            ui.add(egui::Label::new(RichText::new(&text).font(inter(11.5)).color(c)).truncate()).on_hover_text(text);
        });
    }
}

fn title(e: &Element) -> &str {
    if e.name.is_empty() { "No name" } else { &e.name }
}
