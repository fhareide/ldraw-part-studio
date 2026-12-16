//! Review mode: the LDraw.org Parts Tracker's Review Summaries, opening on
//! "Focus Parts", and the parts on them opened fresh from the tracker
//! (`docs/review-mode-decisions.md`).
//!
//! The tracker has no endpoint for a summary yet. One is proposed
//! (`/api/summaries`, `/api/summaries/{id}`, see the decisions) and used when
//! it answers; until then the page is read (`/tracker/summary/{id}`): the
//! summaries are the links in its Tracker menu, and each part is a card with
//! its tracker link, file name, description, picture and a status icon titled
//! like `Needs 2 More Votes (N)`. Opening a part fetches its current file and the
//! unofficial files it uses into `<settings>/review/<name>/`, laid out as
//! Part Studio looks for subfiles next to the file it opens; official
//! subfiles come from the user's library.

use super::App;
use crate::settings::config_dir;
use eframe::egui;
use ldps_core::library::Library;
use ldps_core::model::{Document, Kind, normalize_name};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

const TRACKER: &str = "https://library.ldraw.org";
/// The summary opened first: "Focus Parts".
const FOCUS: u32 = 1;
/// Files of one part fetched from the tracker, at most.
const MAX_FILES: usize = 60;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Summary {
    pub id: u32,
    pub title: String,
}

/// A part on a summary.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Entry {
    /// The heading it is under ("" before the first).
    pub section: String,
    /// Its page on the tracker: `/parts/{id}`.
    pub tracker_id: u64,
    /// The file name without `.dat`, as the card shows it.
    pub name: String,
    pub description: String,
    pub picture: Option<String>,
    /// "Needs 2 More Votes" and its vote code "N"; none for an official part.
    pub status: Option<String>,
    pub code: Option<String>,
    /// False when the card says "Not releaseable" (a subfile holds it back).
    pub releasable: bool,
}

impl Entry {
    pub fn page(&self) -> String {
        format!("{TRACKER}/parts/{}", self.tracker_id)
    }
}

/// The text between `start` and the next `end` after `from`, and where it ends.
fn between<'a>(s: &'a str, from: usize, start: &str, end: &str) -> Option<(&'a str, usize)> {
    let a = s[from..].find(start)? + from + start.len();
    let b = s[a..].find(end)? + a;
    Some((&s[a..b], b + end.len()))
}

fn unescape(s: &str) -> String {
    s.replace("&quot;", "\"").replace("&#039;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

/// The summaries in the page's Tracker menu, in menu order.
pub(super) fn parse_menu(html: &str) -> Vec<Summary> {
    let mut out: Vec<Summary> = vec![];
    let mut at = 0;
    let key = "<a href=\"https://library.ldraw.org/tracker/summary/";
    while let Some((id, next)) = between(html, at, key, "\"") {
        at = next;
        let Ok(id) = id.parse() else { continue };
        let Some((title, next)) = between(html, at, ">", "</a>") else { break };
        at = next;
        let title = unescape(title.trim());
        if !title.is_empty() && !out.iter().any(|s| s.id == id) {
            out.push(Summary { id, title });
        }
    }
    out
}

/// A summary page: its title and its parts, each under its heading.
pub(super) fn parse_summary(html: &str) -> (String, Vec<Entry>) {
    let main = html.find("<main").unwrap_or(0);
    let title = between(html, main, "<div class=\"text-2xl font-bold\">", "</div>").map_or(String::new(), |(t, _)| unescape(t.trim()));
    let mut entries = vec![];
    let mut section = String::new();
    let mut at = main;
    loop {
        let head = html[at..].find("<div class=\"text-lg font-bold\">").map(|i| i + at);
        let card = html[at..].find("<a href=\"https://library.ldraw.org/parts/").map(|i| i + at);
        match (head, card) {
            (Some(h), c) if c.is_none_or(|c| h < c) => {
                let Some((t, next)) = between(html, h, ">", "</div>") else { break };
                section = unescape(t.trim());
                at = next;
            }
            (_, Some(c)) => {
                let Some((id, next)) = between(html, c, "/parts/", "\"") else { break };
                let end = html[next..].find("</a>").map_or(html.len(), |i| i + next);
                let card = &html[next..end];
                at = end;
                let Ok(tracker_id) = id.parse() else { continue };
                let name = between(card, 0, "font-bold p-2\">", "</div>").map_or(String::new(), |(t, _)| unescape(t.trim()));
                let description = between(card, 0, "whitespace-pre-wrap\">", "</p>").map_or(String::new(), |(t, _)| unescape(t.trim()));
                let picture = between(card, 0, "<img", ">").and_then(|(img, _)| between(img, 0, "src=\"", "\"")).map(|(u, _)| unescape(u));
                let mut e =
                    Entry { section: section.clone(), tracker_id, name, description, picture, releasable: true, ..Default::default() };
                let mut t = 0;
                while let Some((label, next)) = between(card, t, "svg title=\"", "\"") {
                    t = next;
                    let label = unescape(label);
                    if label == "Not releaseable" {
                        e.releasable = false;
                    } else if !label.starts_with("My Vote") && e.status.is_none() {
                        match label.rsplit_once(" (") {
                            Some((s, code)) => {
                                e.status = Some(s.to_string());
                                e.code = Some(code.trim_end_matches(')').to_string());
                            }
                            None => e.status = Some(label),
                        }
                    }
                }
                if !e.name.is_empty() {
                    entries.push(e);
                }
            }
            _ => break,
        }
    }
    (title, entries)
}

/// The proposed endpoints' answers: the summaries, and one summary by section.
pub(super) fn parse_api(index: &[u8], summary: &[u8]) -> Option<(Vec<Summary>, String, Vec<Entry>)> {
    let index: serde_json::Value = serde_json::from_slice(index).ok()?;
    let summary: serde_json::Value = serde_json::from_slice(summary).ok()?;
    let menu = index["data"]
        .as_array()?
        .iter()
        .filter_map(|s| Some(Summary { id: s["id"].as_u64()? as u32, title: s["header"].as_str()?.to_string() }))
        .collect();
    let d = &summary["data"];
    let mut entries = vec![];
    for sec in d["sections"].as_array()? {
        let heading = sec["heading"].as_str().unwrap_or("").to_string();
        for p in sec["parts"].as_array().into_iter().flatten() {
            let file = p["filename"].as_str().unwrap_or("");
            let name = file.rsplit('/').next().unwrap_or(file).trim_end_matches(".dat").to_string();
            let official = p["official"].as_bool().unwrap_or(false);
            let code = p["vote_code"].as_str().map(|c| c.trim_matches(['(', ')']).to_string());
            entries.push(Entry {
                section: heading.clone(),
                tracker_id: p["id"].as_u64().unwrap_or(0),
                name,
                description: p["description"].as_str().unwrap_or("").to_string(),
                picture: p["thumb"].as_str().or(p["image"].as_str()).filter(|u| !u.is_empty()).map(String::from),
                status: (!official).then(|| p["status_label"].as_str().unwrap_or("").to_string()),
                code: if official { None } else { code },
                releasable: official || p["ready_for_admin"].as_bool().unwrap_or(false),
            });
        }
    }
    Some((menu, d["header"].as_str().unwrap_or("").to_string(), entries))
}

/// A summary, from the endpoint when the tracker has it, else from its page.
fn load_summary(id: u32) -> Result<(Vec<Summary>, String, Vec<Entry>), String> {
    let api = get(&format!("{TRACKER}/api/summaries")).and_then(|index| Ok((index, get(&format!("{TRACKER}/api/summaries/{id}"))?)));
    if let Ok((index, summary)) = api
        && let Some(r) = parse_api(&index, &summary)
    {
        return Ok(r);
    }
    let b = get(&format!("{TRACKER}/tracker/summary/{id}"))?;
    let html = String::from_utf8_lossy(&b);
    let (title, entries) = parse_summary(&html);
    Ok((parse_menu(&html), title, entries))
}

fn get(url: &str) -> Result<Vec<u8>, String> {
    let out = super::t2l::curl()
        .arg(url)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("Could not run curl to reach the Parts Tracker: {e}"))?;
    if out.status.success() { Ok(out.stdout) } else { Err(format!("{url}: {}", String::from_utf8_lossy(&out.stderr).trim())) }
}

/// Where on the tracker a file referred to as `name` (normalised) may be.
fn tracker_paths(name: &str) -> Vec<String> {
    if let Some(rest) = name.strip_prefix("s/") {
        return vec![format!("parts/s/{rest}")];
    }
    if name.starts_with("48/") || name.starts_with("8/") {
        return vec![format!("p/{name}")];
    }
    vec![format!("parts/{name}"), format!("p/{name}"), format!("parts/s/{name}")]
}

/// Is the library's copy of `name` an official one? An unofficial copy is
/// fetched again: the tracker's is the one under review.
fn official(lib: Option<&Library>, name: &str) -> bool {
    lib.and_then(|l| l.resolve(name)).is_some_and(|p| !p.components().any(|c| c.as_os_str().eq_ignore_ascii_case("unofficial")))
}

/// Fetch a part and the unofficial files it uses into `dir`. The part's path.
fn fetch_part(e: &Entry, lib: Option<Arc<Library>>, dir: &Path) -> Result<PathBuf, String> {
    let _ = std::fs::remove_dir_all(dir);
    let file = format!("{}.dat", e.name.to_lowercase());
    // an official part (no status) is read from the official library first
    let kinds: &[&str] = if e.status.is_none() { &["official", "unofficial"] } else { &["unofficial", "official"] };
    let mut root = None;
    'found: for kind in kinds {
        for rel in tracker_paths(&file) {
            if let Ok(bytes) = get(&format!("{TRACKER}/library/{kind}/{rel}")) {
                root = Some((rel, bytes));
                break 'found;
            }
        }
    }
    let (rel, bytes) = root.ok_or_else(|| format!("The tracker has no file {file}"))?;
    let path = dir.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
    let base = path.parent().unwrap_or(dir).to_path_buf();
    write(&path, &bytes)?;
    // its subfiles, as Part Studio looks for them: next to it, by the name they are referred to by
    let mut todo = refs(&bytes);
    let mut seen: Vec<String> = vec![];
    while let Some(name) = todo.pop() {
        if seen.contains(&name) || official(lib.as_deref(), &name) {
            continue;
        }
        seen.push(name.clone());
        if seen.len() > MAX_FILES {
            return Err(format!("{} uses more than {MAX_FILES} unofficial files", e.name));
        }
        let got = tracker_paths(&name).iter().find_map(|rel| get(&format!("{TRACKER}/library/unofficial/{rel}")).ok());
        if let Some(b) = got {
            write(&base.join(name.replace('/', std::path::MAIN_SEPARATOR_STR)), &b)?;
            todo.extend(refs(&b));
        }
        // not on the tracker either: the Problems panel says it is missing
    }
    Ok(path)
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("Could not make {}: {e}", d.display()))?;
    }
    std::fs::write(path, bytes).map_err(|e| format!("Could not write {}: {e}", path.display()))
}

/// The files a file's type 1 lines refer to, normalised.
fn refs(bytes: &[u8]) -> Vec<String> {
    let doc = Document::from_bytes(bytes);
    let mut out: Vec<String> = vec![];
    for l in &doc.lines {
        if let Kind::Ref(r) = &l.kind {
            let n = normalize_name(&r.file);
            if !out.contains(&n) {
                out.push(n);
            }
        }
    }
    out
}

/// A picture of a card: asked for, then its file, then its texture.
enum Pic {
    Asked,
    None,
    Tex(egui::TextureHandle),
}

type Loaded = Result<(Vec<Summary>, String, Vec<Entry>), String>;

#[derive(Default)]
pub(super) struct ReviewState {
    summaries: Vec<Summary>,
    picked: Option<u32>,
    /// Each summary read: its title and parts.
    lists: HashMap<u32, (String, Vec<Entry>)>,
    loading: Option<(u32, Receiver<Loaded>)>,
    opening: Option<(String, Receiver<Result<PathBuf, String>>)>,
    pics: HashMap<u64, Pic>,
    pic_rx: Option<Receiver<(u64, Option<egui::ColorImage>)>>,
    pic_tx: Option<std::sync::mpsc::Sender<(u64, String)>>,
    filter: String,
    error: Option<String>,
    /// The part last opened from the list, and the file it was saved to.
    pub current: Option<(Entry, PathBuf)>,
}

impl App {
    fn review_load(&mut self, id: u32, ctx: &egui::Context) {
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(load_summary(id));
            ctx.request_repaint();
        });
        self.review.error = None;
        self.review.loading = Some((id, rx));
    }

    /// One worker fetching card pictures, so a list does not start forty downloads at once.
    fn review_pictures(&mut self, ctx: &egui::Context) {
        if self.review.pic_tx.is_some() {
            return;
        }
        let (tx, jobs) = channel::<(u64, String)>();
        let (done, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            for (id, url) in jobs {
                let img = get(&url).ok().and_then(|b| image::load_from_memory(&b).ok()).map(|i| {
                    let i = i.thumbnail(128, 128).to_rgba8();
                    egui::ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], i.as_raw())
                });
                if done.send((id, img)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        self.review.pic_tx = Some(tx);
        self.review.pic_rx = Some(rx);
    }

    fn review_poll(&mut self, ctx: &egui::Context) {
        if let Some((id, rx)) = &self.review.loading
            && let Ok(r) = rx.try_recv()
        {
            let id = *id;
            self.review.loading = None;
            match r {
                Ok((menu, title, entries)) => {
                    if !menu.is_empty() {
                        self.review.summaries = menu;
                    }
                    self.review.lists.insert(id, (title, entries));
                }
                Err(e) => self.review.error = Some(e),
            }
        }
        if let Some(rx) = &self.review.pic_rx {
            for (id, img) in rx.try_iter() {
                let pic = img.map_or(Pic::None, |c| Pic::Tex(ctx.load_texture(format!("review-{id}"), c, egui::TextureOptions::LINEAR)));
                self.review.pics.insert(id, pic);
            }
        }
        if let Some((name, rx)) = &self.review.opening
            && let Ok(r) = rx.try_recv()
        {
            let name = name.clone();
            self.review.opening = None;
            match r {
                Ok(path) => {
                    let entry = self.review.lists.values().flat_map(|(_, l)| l).find(|e| e.name == name).cloned();
                    self.open_in_tab(path.clone());
                    self.dock.show(crate::dock::Pane::Problems);
                    self.review.current = entry.map(|e| (e, path));
                }
                Err(e) => self.review.error = Some(e),
            }
        }
    }

    fn review_open(&mut self, e: &Entry, ctx: &egui::Context) {
        let (tx, rx) = channel();
        let (entry, lib, ctx) = (e.clone(), self.library.clone(), ctx.clone());
        let dir = config_dir().join("review").join(e.name.to_lowercase());
        std::thread::spawn(move || {
            let _ = tx.send(fetch_part(&entry, lib, &dir));
            ctx.request_repaint();
        });
        self.review.error = None;
        self.review.opening = Some((e.name.clone(), rx));
    }

    /// The Review panel.
    pub(super) fn review_pane(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.review_pictures(&ctx);
        self.review_poll(&ctx);
        let picked = self.review.picked.unwrap_or(FOCUS);
        if !self.review.lists.contains_key(&picked) && self.review.loading.is_none() && self.review.error.is_none() {
            self.review_load(picked, &ctx);
        }
        egui::Frame::NONE.inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let title = self.review.summaries.iter().find(|s| s.id == picked).map_or("Focus Parts".to_string(), |s| s.title.clone());
                // Narrower in a narrow panel, leaving room for the buttons.
                let w = (ui.available_width() - 110.0).clamp(120.0, 220.0);
                egui::ComboBox::from_id_salt("review-summary").selected_text(title).width(w).show_ui(ui, |ui| {
                    for s in self.review.summaries.clone() {
                        if ui.selectable_label(s.id == picked, &s.title).clicked() {
                            self.review.picked = Some(s.id);
                        }
                    }
                });
                let busy = self.review.loading.is_some();
                if busy {
                    ui.spinner();
                } else if ui.small_button("⟳").on_hover_text("Read the summary from the Parts Tracker again").clicked() {
                    self.review.lists.remove(&picked);
                    self.review.error = None;
                }
                if ui.small_button("Tracker").on_hover_text(format!("{TRACKER}/tracker/summary/{picked}")).clicked() {
                    ctx.open_url(egui::OpenUrl::new_tab(format!("{TRACKER}/tracker/summary/{picked}")));
                }
            });
            ui.add(
                egui::TextEdit::singleline(&mut self.review.filter)
                    .hint_text("Filter by number, name or status")
                    .desired_width(f32::INFINITY),
            );
            if let Some(e) = self.review.error.clone() {
                ui.colored_label(ui.visuals().error_fg_color, e);
                if ui.small_button("Try again").clicked() {
                    self.review.error = None;
                }
            }
            if let Some((name, _)) = &self.review.opening {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(format!("Fetching {name} and its unofficial files from the tracker..."));
                });
            }
            if let Some((e, _)) = self.review.current.clone() {
                self.review_current(ui, &e, &ctx);
            }
        });
        ui.separator();
        let Some((_, entries)) = self.review.lists.get(&picked).cloned() else {
            ui.label(egui::RichText::new("Reading the summary from the Parts Tracker...").weak());
            return;
        };
        let words: Vec<String> = self.review.filter.to_lowercase().split_whitespace().map(String::from).collect();
        let shown: Vec<&Entry> = entries
            .iter()
            .filter(|e| {
                let hay =
                    format!("{} {} {} {}", e.name, e.description, e.status.as_deref().unwrap_or("official"), e.section).to_lowercase();
                words.iter().all(|w| hay.contains(w.as_str()))
            })
            .collect();
        // A vertical scroll area grows to its content's width of the frame
        // before: held to the panel's width, rows wrap instead of overflowing.
        let w = ui.available_width();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.set_max_width(w);
            let mut section = None;
            for e in shown {
                if section != Some(&e.section) {
                    section = Some(&e.section);
                    if !e.section.is_empty() {
                        ui.add_space(6.0);
                        ui.label(egui::RichText::new(&e.section).strong());
                    }
                }
                if self.review_row(ui, e, &ctx) {
                    self.review_open(e, &ctx);
                }
            }
        });
    }

    /// The part opened from the list: its status and the way to vote on it.
    fn review_current(&mut self, ui: &mut egui::Ui, e: &Entry, ctx: &egui::Context) {
        ui.add_space(4.0);
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(format!("{}.dat", e.name)).strong());
                ui.label(status_text(ui, e));
            });
            ui.horizontal(|ui| {
                if ui.button("Open on tracker").on_hover_text("Its page on the Parts Tracker, to vote (needs your tracker login)").clicked()
                {
                    ctx.open_url(egui::OpenUrl::new_tab(e.page()));
                }
                if ui.button("Fetch again").on_hover_text("Read it and its unofficial files from the tracker again").clicked() {
                    self.review_open(e, ctx);
                }
            });
        });
    }

    /// One part: picture, number, description and status. True when clicked.
    fn review_row(&mut self, ui: &mut egui::Ui, e: &Entry, _ctx: &egui::Context) -> bool {
        let current = self.review.current.as_ref().is_some_and(|(c, _)| c.tracker_id == e.tracker_id);
        let r = ui
            .horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(56.0, 56.0), egui::Sense::hover());
                if ui.is_rect_visible(rect) && !self.review.pics.contains_key(&e.tracker_id) {
                    if let (Some(url), Some(tx)) = (&e.picture, &self.review.pic_tx) {
                        let _ = tx.send((e.tracker_id, url.clone()));
                    }
                    self.review.pics.insert(e.tracker_id, Pic::Asked);
                }
                match self.review.pics.get(&e.tracker_id) {
                    Some(Pic::Tex(t)) => {
                        let s = t.resolution_vec2();
                        let k = (rect.width() / s.x).min(rect.height() / s.y);
                        let img = egui::Rect::from_center_size(rect.center(), s * k);
                        ui.painter().rect_filled(rect, 3.0, egui::Color32::WHITE);
                        ui.painter().image(
                            t.id(),
                            img,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            egui::Color32::WHITE,
                        );
                    }
                    _ => {
                        ui.painter().rect_filled(rect, 3.0, ui.visuals().faint_bg_color);
                    }
                }
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new(&e.name).strong().monospace());
                    ui.add(egui::Label::new(egui::RichText::new(&e.description).small()).truncate());
                    ui.label(status_text(ui, e));
                });
            })
            .response;
        let r = ui.interact(r.rect, ui.scope_id().with(("review-row", e.tracker_id)), egui::Sense::click());
        if current || r.hovered() {
            let fill = if current {
                ui.visuals().selection.bg_fill.gamma_multiply(0.35)
            } else {
                ui.visuals().widgets.hovered.weak_bg_fill.gamma_multiply(0.5)
            };
            ui.painter().rect_filled(r.rect.expand(2.0), 4.0, fill);
        }
        r.on_hover_text(format!("{}\nClick to fetch it from the tracker and open it", e.page())).clicked()
    }
}

/// The status in its colour, with the vote code and "not releasable".
fn status_text(ui: &egui::Ui, e: &Entry) -> egui::RichText {
    let v = ui.visuals();
    let (text, colour) = match e.status.as_deref() {
        None => ("Official".to_string(), v.weak_text_color()),
        Some(s) => {
            let c = match s {
                "Certified" => egui::Color32::from_rgb(70, 170, 90),
                "Awaiting Admin Review" => egui::Color32::from_rgb(80, 140, 220),
                "Errors Found" => v.error_fg_color,
                _ => v.warn_fg_color,
            };
            (format!("{s} ({})", e.code.as_deref().unwrap_or("")), c)
        }
    };
    let text = if e.releasable { text } else { format!("{text} · not releasable") };
    egui::RichText::new(text).small().color(colour)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"<html><nav>
        <a href="https://library.ldraw.org/tracker/summary/1"
                      class="flex-1">
            Focus Parts
        </a>
        <a href="https://library.ldraw.org/tracker/summary/12"
                      class="flex-1">
            Stickerbacks
        </a></nav>
        <main class="rounded-lg bg-white p-2">
            <div class="text-2xl font-bold">Focus Parts</div>
            <div class="text-lg font-bold">Recent Parts by TLG</div>
            <div>
            <a href="https://library.ldraw.org/parts/44556">
                <div class="bg-gray-200 font-bold p-2">
                    6801
                </div>
                <img class="p-2" src="https://library.ldraw.org/media/parts/44556/6801.png?v=1" title="x" alt="x">
                <p class="text-sm p-2 font-mono whitespace-pre-wrap">Slope Brick Curved  6 x  1 x  1</p>
                <svg title="My Vote: None" class="x"></svg>
                <svg title="Not releaseable" class="x"></svg>
                <svg title="Needs 1 More Vote (CN)" class="x"></svg>
            </a></div>
            <div class="text-lg font-bold">Hold oldtimers in need of a fix</div>
            <a href="https://library.ldraw.org/parts/7">
                <div class="bg-gray-200 font-bold p-2"> u66p02s01 </div>
                <p class="text-sm p-2 font-mono whitespace-pre-wrap">~Sail with &quot;8&quot;</p>
            </a>
        </main></html>"#;

    #[test]
    fn the_menu_lists_the_summaries() {
        let m = parse_menu(PAGE);
        assert_eq!(m, vec![Summary { id: 1, title: "Focus Parts".into() }, Summary { id: 12, title: "Stickerbacks".into() }]);
    }

    #[test]
    fn the_summary_gives_each_part_under_its_heading() {
        let (title, e) = parse_summary(PAGE);
        assert_eq!(title, "Focus Parts");
        assert_eq!(e.len(), 2);
        assert_eq!(e[0].section, "Recent Parts by TLG");
        assert_eq!((e[0].tracker_id, e[0].name.as_str()), (44556, "6801"));
        assert_eq!(e[0].status.as_deref(), Some("Needs 1 More Vote"));
        assert_eq!(e[0].code.as_deref(), Some("CN"));
        assert!(!e[0].releasable);
        assert_eq!(e[0].picture.as_deref(), Some("https://library.ldraw.org/media/parts/44556/6801.png?v=1"));
        assert_eq!(e[1].section, "Hold oldtimers in need of a fix");
        assert_eq!(e[1].description, "~Sail with \"8\"");
        assert_eq!(e[1].status, None);
        assert!(e[1].releasable);
    }

    #[test]
    fn the_proposed_endpoint_is_read_the_same_way() {
        let index = br#"{"data":[{"id":1,"header":"Focus Parts"},{"id":12,"header":"Stickerbacks"}]}"#;
        let summary = br#"{"data":{"id":1,"header":"Focus Parts","sections":[
            {"heading":"Recent Parts by TLG","parts":[{"id":44556,"filename":"parts/6801.dat","description":"Slope","thumb":"https://x/t.png",
              "official":false,"status":"needs_1_more_vote","status_label":"Needs 1 More Vote","vote_code":"(CN)","ready_for_admin":false}]},
            {"heading":"Hold oldtimers","parts":[{"id":7,"filename":"parts/s/u66s01.dat","description":"Sail","thumb":"",
              "official":true,"status":"official","status_label":"Official","vote_code":null,"ready_for_admin":false}]}]}}"#;
        let (menu, title, e) = parse_api(index, summary).unwrap();
        assert_eq!(menu.len(), 2);
        assert_eq!(title, "Focus Parts");
        let (page_title, page) = parse_summary(PAGE);
        assert_eq!(title, page_title);
        assert_eq!((e[0].name.as_str(), e[0].status.as_deref(), e[0].code.as_deref()), ("6801", Some("Needs 1 More Vote"), Some("CN")));
        assert_eq!((e[0].releasable, e[0].section.as_str()), (page[0].releasable, page[0].section.as_str()));
        assert_eq!((e[1].name.as_str(), e[1].status.as_deref(), e[1].releasable), ("u66s01", None, true));
        assert_eq!(e[1].picture, None);
    }

    #[test]
    fn subfiles_are_looked_for_where_the_tracker_keeps_them() {
        assert_eq!(tracker_paths("s/6801s01.dat"), vec!["parts/s/6801s01.dat"]);
        assert_eq!(tracker_paths("48/4-4cyli.dat"), vec!["p/48/4-4cyli.dat"]);
        assert_eq!(tracker_paths("4-4edge.dat")[..2], ["parts/4-4edge.dat".to_string(), "p/4-4edge.dat".to_string()]);
    }

    #[test]
    fn references_are_read_once_each() {
        let r = refs(
            b"0 x\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 S\\6801S01.DAT\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\6801s01.dat\n3 16 0 0 0 1 0 0 0 1 0\n",
        );
        assert_eq!(r, vec!["s/6801s01.dat"]);
    }

    /// The real page, read live: run with `cargo test -- --ignored review_live`.
    #[test]
    #[ignore]
    fn review_live_focus_parts() {
        let html = String::from_utf8(get(&format!("{TRACKER}/tracker/summary/1")).unwrap()).unwrap();
        let (title, e) = parse_summary(&html);
        assert_eq!(title, "Focus Parts");
        assert!(e.len() > 5, "{}", e.len());
        assert!(parse_menu(&html).iter().any(|s| s.id == 1));
        let dir = std::env::temp_dir().join("ldps-review-live");
        let p = fetch_part(&e[0], None, &dir).unwrap();
        assert!(p.is_file());
    }
}
