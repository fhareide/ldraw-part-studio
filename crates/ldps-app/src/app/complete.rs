//! Files offered while a type 1 line is typed in the text: parts, subparts
//! and primitives of the libraries, files next to the part and subfiles open
//! in tabs. Tab goes through them; the one marked is drawn in the 3D view,
//! and the text only changes when it is taken.

use super::liblist::{self, BY_NAME, LibEntry, LibKind, Rank};
use super::{App, inline, tabs};
use crate::editor::{line_char_range, line_of_char};
use eframe::egui;
use egui::text::CCursorRange;
use egui::{Color32, FontId, Key, RichText};
use ldps_core::Document;
use ldps_core::mesh::{Affine, Mesh, MeshBuilder};
use ldps_core::model::{Colour, normalize_name};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How many files the list shows at most.
const SHOWN: usize = 200;
/// How many files next to the part are looked at.
const OWN: usize = 1000;
const ROW: f32 = 22.0;

/// What a line being typed asks for.
#[derive(Clone, Debug, PartialEq)]
struct Spot {
    /// The part of a name or title typed so far.
    query: String,
    /// The line up to the name when all before it is there; else what is to
    /// be filled in, from the colour on.
    before: Before,
    /// Surely a name; else it may be the start of a number.
    sure: bool,
}

#[derive(Clone, Debug, PartialEq)]
enum Before {
    Full(String),
    Short { indent: String, colour: String, pos: Option<String> },
}

/// Read a line with the caret at byte `caret`. `asked`: the user asked for
/// the list, so an empty name and a number will do.
fn spot(line: &str, caret: usize, asked: bool) -> Option<Spot> {
    let (left, right) = (line.get(..caret)?, line.get(caret..)?);
    // The start of each word before the caret.
    let mut words: Vec<(usize, &str)> = vec![];
    for w in left.split_whitespace() {
        words.push((w.as_ptr() as usize - left.as_ptr() as usize, w));
    }
    if words.first()?.1 != "1" || !left[words[0].0 + 1..].starts_with(char::is_whitespace) {
        return None;
    }
    let number = |w: &str| w.parse::<f64>().is_ok() && !w.starts_with(|c: char| c.is_ascii_alphabetic());
    // A word being typed is not finished: the caret is right after it.
    let open = !left.ends_with(char::is_whitespace);
    let indent = left[..words[0].0].to_string();
    let colour_of = |w: &str| Colour::parse(w).is_some();
    // Everything before the name is there: 1, a colour and twelve numbers.
    let done = |n: usize| words.len() > n || words.len() == n && !open;
    if done(14) && colour_of(words[1].1) && words[2..14].iter().all(|w| number(w.1)) {
        let from = words.get(14).map_or(caret, |w| w.0);
        let query = left[from..].trim_end().to_string();
        return (asked || !query.is_empty()).then(|| Spot { query, before: Before::Full(left[..from].to_string()), sure: true });
    }
    // The short form: only typed at the end of the line.
    if !right.trim().is_empty() {
        return None;
    }
    let last_open = |n: usize| open && words.len() == n + 1;
    let maybe_part = |w: &str| w.len() >= 4 && w.bytes().all(|b| b.is_ascii_digit());
    let mut n = 1;
    let mut colour = "16".to_string();
    if let Some((_, w)) = words.get(1)
        && colour_of(w)
        && !(last_open(1) && maybe_part(w))
    {
        colour = w.to_string();
        n = 2;
        if last_open(1) {
            return None; // Still typing the colour.
        }
    }
    let numbers = if n == 2 { words[2..].iter().take_while(|w| number(w.1)).count() } else { 0 };
    // With a position typed, the name comes after it.
    let mut pos = None;
    if numbers >= 3 && !(numbers == 3 && last_open(4)) {
        pos = Some(words[2..5].iter().map(|w| w.1).collect::<Vec<_>>().join(" "));
        n = 5;
    }
    let rest = &words[n.min(words.len())..];
    let sure = match rest {
        [] if asked => true,
        [] => return None,
        // A number: the next part of the position, or a part's number.
        [(_, w)] if number(w) || w.starts_with(['-', '+', '.']) => {
            if !(open && maybe_part(w)) {
                return None;
            }
            asked
        }
        [(_, w), ..] if number(w) || w.starts_with(['-', '+', '.']) => return None,
        _ => true,
    };
    let query = rest.first().map_or("", |w| left[w.0..].trim_end()).to_string();
    Some(Spot { query, before: Before::Short { indent, colour, pos }, sure })
}

impl Spot {
    /// The whole line with this file; `place` for a line without a position.
    fn line(&self, name: &str, place: &str) -> String {
        let name = liblist::in_reference(name);
        match &self.before {
            Before::Full(s) => format!("{s}{name}"),
            Before::Short { indent, colour, pos } => format!("{indent}1 {colour} {} 1 0 0 0 1 0 0 0 1 {name}", pos.as_deref().unwrap_or(place)),
        }
    }
}

pub struct Complete {
    /// The row of the shown text, its line, and the caret in the whole text.
    row: usize,
    line: String,
    caret: usize,
    /// The subfile's tab for a line of one unfolded, and its piece of the text.
    tab: Option<u64>,
    seg: Option<usize>,
    spot: Spot,
    asked: bool,
    hits: Vec<LibEntry>,
    total: usize,
    marked: Option<usize>,
    /// Bring the marked row into view.
    follow: bool,
    /// The library is still being read.
    loading: bool,
    /// Where the caret is on screen, kept while a press on the list has the keyboard.
    at: Option<egui::Rect>,
    /// Where the list was last drawn.
    area: egui::Rect,
    /// The marked file, for the 3D view, with a number for each.
    pub ghost: Option<(u64, Arc<Mesh>)>,
    /// The part without the line, when the line draws something already.
    pub without: Option<(u64, Mesh)>,
}

/// A key the list takes from the text.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ListKey {
    Next,
    Prev,
    Take,
    Close,
}

/// Files next to the part, kept for a few seconds.
#[derive(Default)]
pub struct OwnFiles {
    dir: Option<PathBuf>,
    at: Option<Instant>,
    list: Vec<LibEntry>,
}

impl OwnFiles {
    fn get(&mut self, dir: Option<&Path>) -> &[LibEntry] {
        let fresh = self.at.is_some_and(|t| t.elapsed() < Duration::from_secs(5));
        if !fresh || self.dir.as_deref() != dir {
            self.list.clear();
            for sub in ["", "s/", "48/", "8/"] {
                let Some(files) = dir.and_then(|d| std::fs::read_dir(d.join(sub)).ok()) else { continue };
                for f in files.flatten().take(OWN) {
                    let name = normalize_name(&format!("{sub}{}", f.file_name().to_string_lossy()));
                    if name.ends_with(".dat") {
                        self.list.push(LibEntry::new(&name, liblist::title_of(&f.path()), LibKind::Own));
                    }
                }
            }
            self.dir = dir.map(Path::to_path_buf);
            self.at = Some(Instant::now());
        }
        &self.list
    }
}

impl App {
    /// Ctrl+Space: offer files for the line at the caret.
    pub(super) fn ask_complete(&mut self, ctx: &egui::Context) {
        // The space itself (a hard one on a Mac) is not typed.
        ctx.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Text(t) if t == " " || t == "\u{a0}")));
        self.panes.complete_ask = true;
    }

    /// Take the list's keys before the text box sees them.
    pub(super) fn complete_keys(&mut self, ctx: &egui::Context, id: egui::Id) -> Option<ListKey> {
        let c = self.panes.complete.as_ref()?;
        let marked = c.marked.is_some();
        let mut key = None;
        ctx.input_mut(|i| {
            i.events.retain(|e| {
                let egui::Event::Key { key: k, pressed: true, modifiers: m, .. } = e else { return true };
                let hit = match k {
                    Key::Tab if m.is_none() => ListKey::Next,
                    Key::Tab if m.shift_only() => ListKey::Prev,
                    Key::ArrowDown if m.is_none() => ListKey::Next,
                    Key::ArrowUp if m.is_none() => ListKey::Prev,
                    Key::Enter if m.is_none() && marked => ListKey::Take,
                    Key::Escape => ListKey::Close,
                    _ => return true,
                };
                key = key.or(Some(hit));
                false
            });
        });
        if key.is_some() {
            // egui lets go of the text at Escape.
            ctx.memory_mut(|m| m.request_focus(id));
        }
        key
    }

    /// Open, keep or close the list after the text box had its turn.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn complete_follow(
        &mut self,
        ctx: &egui::Context,
        id: egui::Id,
        view: Option<&inline::View>,
        shown: Option<&str>,
        cursor: Option<CCursorRange>,
        at: Option<egui::Rect>,
        typed: bool,
    ) {
        let asked = std::mem::take(&mut self.panes.complete_ask);
        let open = self.panes.complete.is_some();
        if !(open || asked || typed && self.settings.complete_refs) {
            return;
        }
        let Some(cursor) = cursor else {
            // A press on the list itself takes the keyboard from the text.
            let on_list = self.panes.complete.as_ref().is_some_and(|c| ctx.pointer_latest_pos().is_some_and(|p| c.area.contains(p)));
            if on_list {
                ctx.memory_mut(|m| m.request_focus(id));
            } else {
                self.panes.complete = None;
            }
            return;
        };
        let caret = cursor.primary.index.0;
        let text = shown.unwrap_or(&self.text);
        let row = line_of_char(text, caret);
        let line = text.split('\n').nth(row).unwrap_or_default().to_string();
        let mut again = asked || typed;
        let mut keep_asked = asked;
        let read = self.panes.complete.as_ref().is_some_and(|c| c.loading) && self.library_files(ctx).is_some();
        if let Some(c) = &self.panes.complete {
            let same = c.row == row && c.line == line && c.caret == caret && cursor.is_empty();
            if !same && !typed {
                self.panes.complete = None;
                if !asked {
                    return;
                }
            } else if same && read {
                again = true;
                keep_asked |= c.asked;
            }
        }
        if !again {
            return;
        }
        self.panes.complete = None;
        let locked = self.tabs.current().locked || self.reviewing();
        if locked || !cursor.is_empty() {
            return;
        }
        if line.trim_start().starts_with("1 ") {
            // Read it now, so it is there when the name is typed.
            self.library_files(ctx);
        }
        let shown = shown.unwrap_or(&self.text);
        let (start, _) = line_char_range(shown, row);
        let column: usize = line.chars().take(caret - start).map(char::len_utf8).sum();
        let Some(spot) = spot(&line, column, keep_asked) else {
            if keep_asked {
                self.set_status("Suggest files: put the text cursor at the end of a type 1 line, or in its file name");
            }
            return;
        };
        let seg = view.and_then(|v| v.segs.iter().position(|s| row >= s.first_row && row < s.first_row + s.rows));
        let piece = view.zip(seg).map(|(v, k)| &v.segs[k]);
        if piece.is_some_and(|s| s.locked) {
            return;
        }
        let tab = piece.and_then(|s| s.tab);
        let own_line = view.map_or(row, |v| v.line_of_row(row).1);
        let (hits, total, loading) = self.complete_hits(ctx, tab, &spot, keep_asked);
        if hits.is_empty() && !loading {
            if keep_asked {
                self.set_status(format!("No file found for \"{}\"", spot.query));
            }
            return;
        }
        let marked = (spot.sure && !hits.is_empty()).then_some(0);
        // A line that draws something already is drawn as the marked file instead.
        let source = own_line as u32;
        let draws = tab.is_none() && (self.mesh.tris.iter().any(|t| t.source == source) || self.mesh.lines.iter().any(|l| l.source == source));
        let without = draws.then(|| {
            let mut m = self.mesh.clone();
            m.tris.retain(|t| t.source != source);
            m.lines.retain(|l| l.source != source);
            m.conds.retain(|c| c.source != source);
            m.outlines.retain(|l| l.source != source);
            // Never the part's own version, so the view uploads it afresh.
            ((1 << 61) + self.ghost_number(), m)
        });
        let area = egui::Rect::from_min_size(at.map_or(egui::Pos2::ZERO, |r| r.left_bottom()), egui::Vec2::ZERO);
        self.panes.complete =
            Some(Complete { row, line, caret, tab, seg, spot, asked: keep_asked, hits, total, marked, follow: true, loading, at, area, ghost: None, without });
        self.complete_draw();
        ctx.request_repaint();
    }

    fn ghost_number(&mut self) -> u64 {
        self.panes.ghosts += 1;
        self.panes.ghosts
    }

    fn library_files(&mut self, ctx: &egui::Context) -> Option<Arc<Vec<LibEntry>>> {
        let lib = self.library.clone()?;
        self.panes.lib_list.get(&lib, ctx)
    }

    /// The tab a line belongs to, by its number in the list of tabs.
    fn tab_of(&self, tab: Option<u64>) -> usize {
        tab.and_then(|t| self.tabs.index_of(t)).unwrap_or(self.tabs.active)
    }

    fn dir_of(&self, i: usize) -> Option<PathBuf> {
        tabs::base_dir(self.tab_path(i), self.tabs.list[i].ref_name.as_deref())
    }

    /// The files that fit, best first, how many there are, and whether the
    /// library is still being read.
    fn complete_hits(&mut self, ctx: &egui::Context, tab: Option<u64>, spot: &Spot, asked: bool) -> (Vec<LibEntry>, usize, bool) {
        let files = self.library_files(ctx);
        let loading = files.is_none() && self.library.is_some();
        let i = self.tab_of(tab);
        // Never the file itself.
        let itself = self.tab_ref_name(i);
        let q = liblist::query(&spot.query);
        // `s\` is for the part's own subparts: only the folder `s` next to it.
        let subparts = q.starts_with("s/");
        // `p\` is for the primitives; the reference itself goes without it.
        let (q, prims) = q.strip_prefix("p/").map_or((q.as_str(), false), |rest| (rest, true));
        // A `\` is only ever in a name, never in a description ("Top/Side").
        let by_name = !prims && (subparts || spot.query.contains('\\'));
        let fits = |e: &LibEntry| liblist::rank(e, q).filter(|r| !by_name || r.0 <= BY_NAME);
        let mut dir = self.dir_of(i);
        if subparts && self.tabs.list[i].ref_name.is_none() && itself.as_deref().is_some_and(|n| n.starts_with("s/")) {
            // A subpart opened by itself is in that folder.
            dir = dir.and_then(|d| d.parent().map(Path::to_path_buf));
        }
        let beside = |p: &Path| dir.as_ref().is_some_and(|d| p.starts_with(d));
        let open: Vec<LibEntry> = (0..self.tabs.list.len())
            .filter(|&k| k != i && (!subparts || self.tab_path(k).is_none_or(beside)))
            .filter_map(|k| {
                let first = match &self.tabs.list[k].stash {
                    Some(s) => s.text.lines().next().unwrap_or_default().to_string(),
                    None => self.text.lines().next().unwrap_or_default().to_string(),
                };
                Some(LibEntry::new(&self.tab_ref_name(k)?, liblist::title_in(&first), LibKind::Own))
            })
            .collect();
        let in_p = dir.as_ref().and_then(|d| d.file_name()).is_some_and(|n| n.eq_ignore_ascii_case("p"));
        let own = self.panes.own_files.get(dir.as_deref());
        // What the settings leave out is still shown for a folder typed by name.
        let s = &self.settings;
        let folder = prims || by_name;
        let wanted = |e: &LibEntry| {
            folder
                || match e.kind {
                    LibKind::Part | LibKind::Other => s.complete_parts,
                    LibKind::Subpart => s.complete_subparts,
                    LibKind::Primitive => s.complete_primitives,
                    LibKind::Own => s.complete_own,
                }
        };
        // The whole name of a file, also of one left out.
        let mut whole = false;
        let mut seen: HashSet<&str> = itself.as_deref().into_iter().collect();
        let mut found: Vec<(Rank, &LibEntry)> = vec![];
        // The user's own first: a reference finds those before the library's.
        for e in own.iter().chain(&open) {
            if (!prims || in_p)
                && seen.insert(&e.name)
                && let Some(r) = fits(e)
            {
                whole |= e.name == q;
                if wanted(e) {
                    found.push((r, e));
                }
            }
        }
        for e in files.iter().flat_map(|f| f.iter()) {
            if !seen.contains(e.name.as_str())
                && (!prims || e.kind == LibKind::Primitive)
                && let Some(r) = fits(e)
                // The part may itself be in the library's folder.
                && (!subparts || self.library.as_ref().and_then(|l| l.resolve(&e.name)).is_some_and(beside))
            {
                whole |= e.name == q;
                if wanted(e) {
                    found.push((r, e));
                }
            }
        }
        // What may be a number is only taken as the start of a file's name,
        // and a whole name that is there already needs no help.
        if !spot.sure {
            found.retain(|(r, _)| r.0 <= BY_NAME);
        } else if !asked && !prims && matches!(spot.before, Before::Full(_)) && whole {
            return (vec![], 0, false);
        }
        let total = found.len();
        found.sort_by(|a, b| (a.0, &a.1.name).cmp(&(b.0, &b.1.name)));
        (found.into_iter().take(SHOWN).map(|(_, e)| e.clone()).collect(), total, loading)
    }

    /// The marked file's line, as it would be in the text.
    fn complete_line(&self) -> Option<String> {
        let c = self.panes.complete.as_ref()?;
        let place = if self.settings.complete_at_cursor && c.tab.is_none() {
            let v = self.cursor_vertex3d();
            format!("{} {} {}", v.x, v.y, v.z)
        } else {
            "0 0 0".to_string()
        };
        Some(c.spot.line(&c.hits.get(c.marked?)?.name, &place))
    }

    /// Make the marked file's mesh for the 3D view.
    fn complete_draw(&mut self) {
        let mesh = self.complete_line().map(|line| {
            let tab = self.panes.complete.as_ref().and_then(|c| c.tab);
            let i = self.tab_of(tab);
            let dir = self.dir_of(i);
            let names: Vec<Option<String>> = (0..self.tabs.list.len()).map(|k| self.tab_ref_name(k)).collect();
            let mut open: HashMap<String, &Document> = HashMap::new();
            for (k, n) in names.iter().enumerate().filter(|(k, _)| *k != i) {
                if let Some(n) = n {
                    open.insert(n.clone(), self.tabs.list[k].stash.as_ref().map_or(&self.doc, |s| &s.doc));
                }
            }
            let one = MeshBuilder {
                library: self.library.as_deref(),
                colours: &self.colours,
                base_dir: dir.as_deref(),
                main_colour: Colour::Code(self.main_colour),
                cache: &mut self.cache,
                open: Some(&open),
                focus: None,
            }
            .build(&Document::parse(&line));
            // From the line's file to the file the view is in.
            let around = self.mesh.active_instance.and_then(|k| self.mesh.instances[k].xf.inverse()).unwrap_or(Affine::IDENTITY);
            let copies: Vec<Affine> = match tab {
                None => vec![Affine::IDENTITY],
                Some(t) if self.tabs.current().root == Some(t) => vec![around],
                Some(_) => self.mesh.owners.iter().filter(|o| o.file.is_some() && o.file == names[i]).map(|o| around.mul(&o.xf)).collect(),
            };
            let mut all = Mesh::default();
            for xf in copies {
                all.append(one.clone().transformed(&xf));
            }
            all
        });
        let n = self.ghost_number();
        if let Some(c) = &mut self.panes.complete {
            c.ghost = mesh.map(|m| (n, Arc::new(m)));
        }
    }

    /// Draw the list and do what its keys and clicks say. True when it
    /// changed the text.
    pub(super) fn complete_ui(&mut self, ctx: &egui::Context, id: egui::Id, key: Option<ListKey>, view: Option<&inline::View>, shown: Option<&str>, at: Option<egui::Rect>) -> bool {
        let Some(c) = &mut self.panes.complete else { return false };
        let n = c.hits.len();
        let mut take = false;
        let before = c.marked;
        match key {
            Some(ListKey::Close) => {
                self.panes.complete = None;
                ctx.request_repaint();
                return false;
            }
            Some(ListKey::Take) => take = true,
            Some(ListKey::Next) if n > 0 => c.marked = Some(c.marked.map_or(0, |m| (m + 1) % n)),
            Some(ListKey::Prev) if n > 0 => c.marked = Some(c.marked.map_or(n - 1, |m| (m + n - 1) % n)),
            _ => {}
        }
        c.follow |= c.marked != before;
        c.at = at.or(c.at);
        if !take && let Some(at) = c.at {
            let screen = ctx.content_rect();
            // Inside the text panel, so it does not cover the 3D view beside it.
            let panel = self.agent.text.as_ref().map_or(screen, |t| t.2);
            let width = 480f32.min(panel.width() - 24.0).max(260.0);
            let x = at.left().min(panel.right() - width - 14.0).max(screen.left() + 4.0);
            let rows = n.clamp(1, 9) as f32;
            // Over the line when there is no room under it.
            let up = at.bottom() + rows * ROW + 50.0 > screen.bottom() && at.top() > screen.center().y;
            let (pivot, pos) = if up { (egui::Align2::LEFT_BOTTOM, egui::pos2(x, at.top() - 4.0)) } else { (egui::Align2::LEFT_TOP, egui::pos2(x, at.bottom() + 4.0)) };
            let mut clicked = None;
            let area = egui::Area::new(egui::Id::unique("ldps-complete")).order(egui::Order::Foreground).pivot(pivot).fixed_pos(pos).show(ctx, |ui| {
                egui::Frame::popup(ui.style()).inner_margin(egui::Margin::same(4)).show(ui, |ui| {
                    ui.set_width(width);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let mut scroll = egui::ScrollArea::vertical().max_height(9.0 * ROW).auto_shrink([false, true]);
                    if c.follow && c.marked.is_none_or(|m| m == 0) {
                        // A new list starts at its top, wherever the last one was.
                        scroll = scroll.vertical_scroll_offset(0.0);
                    }
                    scroll.show(ui, |ui| {
                        for (i, e) in c.hits.iter().enumerate() {
                            let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), ROW), egui::Sense::click());
                            if c.follow && c.marked == Some(i) {
                                ui.scroll_to_rect(r, None);
                            }
                            if resp.clicked() {
                                clicked = Some(i);
                            }
                            if !ui.is_rect_visible(r) {
                                continue;
                            }
                            let v = ui.visuals();
                            let (fill, strong) = match () {
                                _ if c.marked == Some(i) => (v.selection.bg_fill, v.strong_text_color()),
                                _ if resp.hovered() => (v.widgets.hovered.weak_bg_fill, v.strong_text_color()),
                                _ => (Color32::TRANSPARENT, v.text_color()),
                            };
                            let weak = if c.marked == Some(i) { strong } else { v.weak_text_color() };
                            let p = ui.painter();
                            p.rect_filled(r, 3.0, fill);
                            let y = r.center().y;
                            let name = p.text(egui::pos2(r.left() + 6.0, y), egui::Align2::LEFT_CENTER, liblist::in_reference(&e.name), FontId::monospace(12.5), strong);
                            let kind = p.text(egui::pos2(r.right() - 10.0, y), egui::Align2::RIGHT_CENTER, e.kind.one(), FontId::proportional(11.5), weak);
                            let x = (r.left() + 120.0).max(name.right() + 12.0);
                            let room = egui::Rect::from_x_y_ranges(x..=(kind.left() - 10.0).max(x), r.y_range());
                            p.with_clip_rect(room.intersect(p.clip_rect())).text(egui::pos2(x, y), egui::Align2::LEFT_CENTER, &e.title, FontId::proportional(12.5), weak);
                        }
                    });
                    if c.loading {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Reading the library...");
                        });
                        if n == 0 {
                            return;
                        }
                    }
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.add_space(6.0);
                        let keys = if c.marked.is_some() { "Tab: next   Enter: insert   Esc: close" } else { "Tab: look at the first   Esc: close" };
                        ui.label(RichText::new(keys).weak().size(11.0));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add_space(6.0);
                            let many = if c.total > n { format!("{n} of {}", c.total) } else { format!("{n} file{}", if n == 1 { "" } else { "s" }) };
                            ui.label(RichText::new(many).weak().size(11.0));
                        });
                    });
                });
            });
            c.area = area.response.rect;
            c.follow = false;
            if let Some(i) = clicked {
                c.marked = Some(i);
                take = true;
            }
        }
        if !take {
            if self.panes.complete.as_ref().is_some_and(|c| c.marked != before) {
                self.complete_draw();
                ctx.request_repaint();
            }
            return false;
        }
        let Some(line) = self.complete_line() else { return false };
        let Some(c) = self.panes.complete.take() else { return false };
        let name = c.hits[c.marked.unwrap_or(0)].name.clone();
        ctx.memory_mut(|m| m.request_focus(id));
        let Some(new) = self.set_row(view, shown, c.row, &line, "Insert file", c.seg) else { return true };
        // The caret goes to the end of the line.
        let (_, end) = line_char_range(&new, c.row);
        self.text_select = Some((end, end));
        self.set_status(format!("Inserted {}", liblist::in_reference(&name)));
        ctx.request_repaint();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::Keymap;
    use crate::dock::Dock;
    use crate::settings::Settings;
    use egui::{Event, Modifiers};

    struct Typist {
        app: App,
        ctx: egui::Context,
        dir: PathBuf,
    }

    impl Drop for Typist {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    impl Typist {
        /// A part with an empty last line, the caret on it, and a small library.
        fn new(tag: &str, text: &str) -> Typist {
            let dir = std::env::temp_dir().join(format!("ldps-complete-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let square = |t: &str| format!("0 {t}\n4 16 0 0 0 1 0 0 1 1 0 0 1 0\n");
            for (f, t) in [
                ("parts/3001.dat", "Brick  2 x  4"),
                ("parts/3001old.dat", "~Moved to 3001"),
                ("parts/s/3001s01.dat", "~Brick  2 x  4 without Faces"),
                ("p/stud.dat", "Stud"),
                ("p/stud4.dat", "Stud Tube Solid"),
                ("p/stud3.dat", "Stud Solid"),
            ] {
                let f = dir.join(f);
                std::fs::create_dir_all(f.parent().unwrap()).unwrap();
                std::fs::write(f, square(t)).unwrap();
            }
            let mut app = App::bare(Settings::default(), Keymap::default(), None, Dock::default(), None);
            app.library = Some(Arc::new(ldps_core::Library::open(&dir).unwrap()));
            app.set_text(text.into(), true);
            let mut t = Typist { app, ctx: egui::Context::default(), dir };
            t.frame(vec![]);
            // Wait for the list, so the tests do not depend on the disk.
            let until = Instant::now() + Duration::from_secs(20);
            while t.app.library_files(&t.ctx.clone()).is_none() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(5));
            }
            t.ctx.memory_mut(|m| m.request_focus(Self::id()));
            let end = t.app.text.chars().count();
            t.app.text_select = Some((end, end));
            t.frame(vec![]);
            t
        }

        fn id() -> egui::Id {
            egui::Id::unique("ldps-editor")
        }

        fn frame(&mut self, events: Vec<Event>) {
            let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0))), events, ..Default::default() };
            let app = &mut self.app;
            self.ctx
                .run_ui(raw, |ui| {
                    app.handle_shortcuts(&ui.ctx().clone());
                    app.editor(ui)
                })
                .drop_without_applying_deltas();
        }

        fn typed(&mut self, t: &str) {
            for c in t.chars() {
                self.frame(vec![Event::Text(c.to_string())]);
            }
        }

        fn key(&mut self, key: Key, modifiers: Modifiers) {
            self.frame(vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }]);
            self.frame(vec![Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers }]);
        }

        fn names(&self) -> Vec<&str> {
            self.app.panes.complete.as_ref().map_or(vec![], |c| c.hits.iter().map(|h| h.name.as_str()).collect())
        }

        fn marked(&self) -> Option<&str> {
            let c = self.app.panes.complete.as_ref()?;
            Some(&c.hits[c.marked?].name)
        }

        fn last(&self) -> &str {
            self.app.text.lines().last().unwrap()
        }

        /// What is offered for a line typed in the file `path`.
        fn offered(&mut self, path: PathBuf, line: &str) -> Vec<String> {
            self.app.set_text("0 Test\n".into(), true);
            self.app.path = Some(path);
            self.app.text_select = Some((7, 7));
            self.frame(vec![]);
            self.typed(line);
            self.names().into_iter().map(str::to_string).collect()
        }

        /// Where the marked file is drawn in 3D.
        fn drawn(&self) -> Option<([f64; 3], [f64; 3])> {
            self.app.panes.complete.as_ref()?.ghost.as_ref()?.1.bounds()
        }
    }

    #[test]
    fn typing_tab_and_enter_put_a_file_in() {
        let mut t = Typist::new("typing", "0 Test\n0 Name: test.dat\n");
        t.app.cursor3d = [10.0, -4.0, 2.5];
        t.typed("1 16 stud");
        assert_eq!(t.names(), ["stud.dat", "stud4.dat", "stud3.dat"]);
        assert_eq!(t.marked(), Some("stud.dat"));
        assert_eq!(t.drawn(), Some(([10.0, -4.0, 2.5], [11.0, -3.0, 2.5])));
        // Tab goes through them, round, in 3D only.
        let first = t.app.panes.complete.as_ref().unwrap().ghost.as_ref().unwrap().0;
        t.key(Key::Tab, Modifiers::NONE);
        assert_eq!(t.marked(), Some("stud4.dat"));
        assert_ne!(t.app.panes.complete.as_ref().unwrap().ghost.as_ref().unwrap().0, first);
        t.key(Key::Tab, Modifiers::SHIFT);
        t.key(Key::Tab, Modifiers::SHIFT);
        assert_eq!(t.marked(), Some("stud3.dat"));
        assert_eq!(t.last(), "1 16 stud");
        t.key(Key::Enter, Modifiers::NONE);
        assert_eq!(t.last(), "1 16 10 -4 2.5 1 0 0 0 1 0 0 0 1 stud3.dat");
        assert!(t.app.panes.complete.is_none());
        assert_eq!(t.app.mesh.tris.len(), 2);
        // The caret is at the end: Enter starts a new line, as always.
        t.frame(vec![]);
        t.key(Key::Enter, Modifiers::NONE);
        t.typed("0");
        assert!(t.app.text.ends_with("stud3.dat\n0"), "{}", t.app.text);
        t.app.undo();
        t.app.undo();
        assert_eq!(t.last(), "1 16 stud");
    }

    #[test]
    fn the_place_is_a_setting() {
        let mut t = Typist::new("place", "0 Test\n");
        t.app.cursor3d = [10.0, 0.0, 0.0];
        t.app.settings.complete_at_cursor = false;
        t.typed("1 brick 2");
        t.key(Key::Enter, Modifiers::NONE);
        assert_eq!(t.last(), "1 16 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat");
        // And the list as a whole.
        t.app.settings.complete_refs = false;
        t.frame(vec![]);
        t.key(Key::Enter, Modifiers::NONE);
        t.typed("1 16 stud");
        assert!(t.app.panes.complete.is_none());
        t.app.ask_complete(&t.ctx.clone());
        t.frame(vec![]);
        assert_eq!(t.marked(), Some("stud.dat"));
    }

    #[test]
    fn a_number_is_only_taken_after_tab() {
        let mut t = Typist::new("number", "0 Test\n");
        t.typed("1 16 300");
        assert!(t.names().is_empty());
        t.typed("1");
        assert_eq!((t.names(), t.marked(), t.drawn()), (vec!["3001.dat", "s/3001s01.dat"], None, None));
        t.key(Key::Tab, Modifiers::NONE);
        t.key(Key::Tab, Modifiers::NONE);
        t.key(Key::Enter, Modifiers::NONE);
        assert_eq!(t.last(), "1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\3001s01.dat");
        // Not marked: Enter is a new line.
        t.frame(vec![]);
        t.key(Key::Enter, Modifiers::NONE);
        t.typed("1 16 3001");
        t.key(Key::Enter, Modifiers::NONE);
        t.typed("0");
        assert!(t.app.text.ends_with("1 16 3001\n0"), "{}", t.app.text);
    }

    #[test]
    fn escape_and_a_moved_caret_close_the_list() {
        let mut t = Typist::new("close", "0 Test\n");
        t.typed("1 16 stud");
        t.key(Key::Escape, Modifiers::NONE);
        assert!(t.app.panes.complete.is_none());
        assert_eq!(t.last(), "1 16 stud");
        // The text still has the keyboard.
        t.typed("4");
        assert_eq!((t.last(), t.marked()), ("1 16 stud4", Some("stud4.dat")));
        t.key(Key::ArrowLeft, Modifiers::NONE);
        assert!(t.app.panes.complete.is_none());
    }

    #[test]
    fn a_click_on_the_list_takes_a_file() {
        let mut t = Typist::new("click", "0 Test\n");
        t.typed("1 16 stud");
        t.frame(vec![]);
        let area = t.app.panes.complete.as_ref().unwrap().area;
        let pos = area.left_top() + egui::vec2(40.0, 5.0 + 1.5 * ROW);
        t.frame(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            t.frame(vec![Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
        }
        t.frame(vec![]);
        assert_eq!(t.last(), "1 16 0 0 0 1 0 0 0 1 0 0 0 1 stud4.dat");
        t.typed("x");
        assert!(t.last().ends_with("stud4.datx"));
    }

    #[test]
    fn a_file_already_there_is_drawn_as_the_marked_one() {
        let mut t = Typist::new("there", "0 Test\n1 16 9 0 0 1 0 0 0 1 0 0 0 1 stud.dat");
        assert_eq!(t.app.mesh.tris.len(), 2);
        t.app.ask_complete(&t.ctx.clone());
        t.frame(vec![]);
        let c = t.app.panes.complete.as_ref().unwrap();
        assert_eq!(c.without.as_ref().unwrap().1.tris.len(), 0);
        assert_eq!(t.drawn().unwrap().0, [9.0, 0.0, 0.0]);
    }

    #[test]
    fn the_part_is_not_offered_to_itself() {
        let mut t = Typist::new("itself", "0 Test\n");
        t.app.path = Some(t.dir.join("mine/stud4.dat"));
        std::fs::create_dir_all(t.dir.join("mine")).unwrap();
        std::fs::write(t.dir.join("mine/studded.dat"), "0 My own\n3 16 0 0 0 1 0 0 0 1 0\n").unwrap();
        t.typed("1 16 stud");
        assert_eq!(t.names(), ["stud.dat", "stud3.dat", "studded.dat"]);
        t.app.settings.workspace = crate::dock::Workspace::Review;
        t.app.ask_complete(&t.ctx.clone());
        t.frame(vec![]);
        assert!(t.app.panes.complete.is_none());
    }

    #[test]
    fn subparts_by_folder_are_only_those_next_to_the_part() {
        let mut t = Typist::new("subparts", "0 Test\n");
        // Not saved: there is no folder, and the library's are not offered.
        t.typed("1 16 s\\");
        assert!(t.names().is_empty());
        let mine = t.dir.join("mine");
        std::fs::create_dir_all(mine.join("s")).unwrap();
        for f in ["s/3001s02.dat", "s/other.dat", "stand.dat"] {
            std::fs::write(mine.join(f), "0 Mine\n3 16 0 0 0 1 0 0 0 1 0\n").unwrap();
        }
        assert_eq!(t.offered(mine.join("test.dat"), "1 16 s\\"), ["s/other.dat", "s/3001s02.dat"]);
        assert_eq!(t.offered(mine.join("test.dat"), "1 16 S\\30"), ["s/3001s02.dat"]);
        // Without the folder, the library's are still found.
        assert!(t.offered(mine.join("test.dat"), "1 16 3001s").contains(&"s/3001s01.dat".to_string()));
        // From a subpart opened by itself: the others in its folder.
        assert_eq!(t.offered(mine.join("s/other.dat"), "1 16 s\\"), ["s/3001s02.dat"]);
        // A part in the library's own folder.
        let parts = t.dir.join("parts");
        assert_eq!(t.offered(parts.join("3001.dat"), "1 16 s\\"), ["s/3001s01.dat"]);
    }

    #[test]
    fn the_settings_choose_what_is_listed() {
        let mut t = Typist::new("kinds", "0 Test\n");
        let mine = t.dir.join("mine");
        std::fs::create_dir_all(mine.join("s")).unwrap();
        std::fs::write(mine.join("3001mine.dat"), "0 Mine\n").unwrap();
        std::fs::write(mine.join("s/sub.dat"), "0 Sub\n").unwrap();
        let f = mine.join("test.dat");
        assert_eq!(t.offered(f.clone(), "1 16 3001"), ["3001.dat", "3001mine.dat", "s/3001s01.dat"]);
        t.app.settings.complete_subparts = false;
        assert_eq!(t.offered(f.clone(), "1 16 3001"), ["3001.dat", "3001mine.dat"]);
        t.app.settings.complete_own = false;
        assert_eq!(t.offered(f.clone(), "1 16 3001"), ["3001.dat"]);
        t.app.settings.complete_parts = false;
        assert!(t.offered(f.clone(), "1 16 3001").is_empty());
        assert_eq!(t.offered(f.clone(), "1 16 stud4"), ["stud4.dat"]);
        t.app.settings.complete_primitives = false;
        assert!(t.offered(f.clone(), "1 16 stud4").is_empty());
        // A folder typed by name is shown all the same.
        assert_eq!(t.offered(f.clone(), "1 16 p\\stud4"), ["stud4.dat"]);
        assert_eq!(t.offered(f.clone(), "1 16 s\\"), ["s/sub.dat"]);
        // A whole name needs no help, also of a kind that is left out.
        t.app.settings.complete_parts = true;
        assert!(t.offered(f, "1 16 0 0 0 1 0 0 0 1 0 0 0 1 stud.dat").is_empty());
    }

    #[test]
    fn a_folder_is_not_looked_for_in_descriptions() {
        let mut t = Typist::new("folder", "0 Test\n");
        let (mine, p) = (t.dir.join("mine/test.dat"), t.dir.join("p"));
        std::fs::create_dir_all(t.dir.join("mine")).unwrap();
        std::fs::write(t.dir.join("mine/holes.dat"), "0 Brick with Top/Side Holes\n").unwrap();
        assert_eq!(t.offered(mine.clone(), "1 16 p\\"), ["stud.dat", "stud4.dat", "stud3.dat"]);
        assert_eq!(t.offered(mine.clone(), "1 16 p\\tube"), ["stud4.dat"]);
        t.key(Key::Enter, Modifiers::NONE);
        assert_eq!(t.last(), "1 16 0 0 0 1 0 0 0 1 0 0 0 1 stud4.dat");
        // Also when the whole name is there: the `p\\` has to go.
        assert_eq!(t.offered(mine.clone(), "1 16 0 0 0 1 0 0 0 1 0 0 0 1 p\\stud.dat"), ["stud.dat"]);
        assert!(t.offered(mine.clone(), "1 16 op\\").is_empty());
        assert_eq!(t.offered(mine, "1 16 top/side"), ["holes.dat"]);
        assert_eq!(t.offered(p.join("stud.dat"), "1 16 p\\stud4"), ["stud4.dat"]);
    }

    fn at_end(line: &str) -> Option<Spot> {
        spot(line, line.len(), false)
    }

    fn filled(line: &str) -> Option<String> {
        at_end(line).map(|s| format!("{}{}", if s.sure { "" } else { "? " }, s.line("x.dat", "5 6 7")))
    }

    #[test]
    fn a_name_is_found_in_short_and_whole_lines() {
        let is = |line: &str, want: &str| assert_eq!(filled(line).as_deref(), Some(want), "{line}");
        is("1 stud", "1 16 5 6 7 1 0 0 0 1 0 0 0 1 x.dat");
        is("1 4 brick 2 x 4", "1 4 5 6 7 1 0 0 0 1 0 0 0 1 x.dat");
        is("  1 16 4-4", "  1 16 5 6 7 1 0 0 0 1 0 0 0 1 x.dat");
        is("1 0x2FF0000 s", "1 0x2FF0000 5 6 7 1 0 0 0 1 0 0 0 1 x.dat");
        is("1 16 1 -2 3.5 stud", "1 16 1 -2 3.5 1 0 0 0 1 0 0 0 1 x.dat");
        is("1 16 1 2 3 2 0 0 0 2 0 0 0 2 st", "1 16 1 2 3 2 0 0 0 2 0 0 0 2 x.dat");
        is("1 16 1 2 3 2 0 0 0 2 0 0 0 2 3001", "1 16 1 2 3 2 0 0 0 2 0 0 0 2 x.dat");
        // May be a part's number, or a position.
        is("1 3001", "? 1 16 5 6 7 1 0 0 0 1 0 0 0 1 x.dat");
        is("1 16 3001", "? 1 16 5 6 7 1 0 0 0 1 0 0 0 1 x.dat");
        assert_eq!(at_end("1 4 brick 2 x 4").unwrap().query, "brick 2 x 4");
    }

    #[test]
    fn numbers_and_other_lines_are_left_alone() {
        let lines = ["", "1", "1 ", "1 16", "1 16 ", "1 16 10", "1 16 -", "1 16 -1000", "1 16 3001 ", "1 16 0 0 1000", "1 16 0 0 0 1 0 0", "1 16 10 stud"]
            .into_iter()
            .chain(["0 stud", "3 16 stud", "16 stud", "1 16 0 0 0 1 0 0 0 1 0 0 0 1", "1 16 0 0 0 1 0 0 0 1 0 0 0 1 "]);
        for l in lines {
            assert_eq!(at_end(l), None, "{l:?}");
        }
        // In the middle of a short line; in the name of a whole one.
        assert_eq!(spot("1 16 stud more", 9, false), None);
        assert_eq!(spot("1 16 0 0 0 1 0 0 0 1 0 0 0 1 stud.dat", 33, false).unwrap().query, "stud");
        // Asked for: an empty name will do.
        assert_eq!(spot("1 16 ", 5, true).unwrap().query, "");
        assert!(spot("1 16 3001", 9, true).unwrap().sure);
    }

    #[test]
    fn in_an_unfolded_subfile_it_goes_into_that_file_and_shows_in_every_copy() {
        let mut t = Typist::new("unfolded", "0 Test\n");
        let mine = t.dir.join("mine");
        std::fs::create_dir_all(mine.join("s")).unwrap();
        std::fs::write(mine.join("s/sub.dat"), "0 Sub\n3 16 0 0 0 1 0 0 0 1 0\n0 // here").unwrap();
        t.app.path = Some(mine.join("test.dat"));
        t.app.cursor3d = [7.0; 3];
        let copy = |x: u32| format!("1 16 {x} 0 0 1 0 0 0 1 0 0 0 1 s\\sub.dat");
        t.app.set_text(format!("0 Test\n{}\n{}", copy(100), copy(200)), true);
        t.app.toggle_fold(1);
        t.frame(vec![]);
        let shown = t.app.inline_view().unwrap().text;
        let end = shown.find("0 // here").unwrap() + "0 // here".len();
        t.app.text_select = Some((end, end));
        t.frame(vec![]);
        t.key(Key::Enter, Modifiers::NONE);
        t.typed("1 stud");
        assert_eq!(t.marked(), Some("stud.dat"));
        assert_eq!(t.drawn(), Some(([100.0, 0.0, 0.0], [201.0, 1.0, 0.0])));
        assert!(!t.names().contains(&"s/sub.dat"));
        let part = t.app.text.clone();
        t.key(Key::Enter, Modifiers::NONE);
        assert_eq!(t.app.text, part);
        let k = t.app.tabs.index_of(t.app.tabs.current().inline[0].tab).unwrap();
        assert!(t.app.tabs.list[k].stash.as_ref().unwrap().text.ends_with("0 // here\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 stud.dat"));
    }
}
