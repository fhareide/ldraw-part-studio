//! Dockable panels: tabs that can be dragged, split, closed and reopened.
//!
//! The layout is an `egui_tiles` tree of [`Pane`]s, saved to `layout.json`
//! in the config folder a moment after it changes, and restored at start.
//! A panel the user closed stays closed; a panel added in a newer version
//! appears in its default place.
//!
//! Each [`Workspace`] (Build, Review) has a layout of its own, as Kinebrick
//! Studio's Build and Simulate do: Review's is `layout-review.json`, with the
//! Review panel (the Parts Tracker's summaries) on the left.

use crate::settings::config_dir;
use eframe::egui::{self, Color32, Stroke, Ui, WidgetText};
use egui_tiles::{Container, Linear, LinearDir, SimplificationOptions, Tile, TileId, Tiles, Tree, UiResponse};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Pane {
    View3D,
    Text,
    Problems,
    Selection,
    Tools,
    Library,
    Colours,
    Primitives,
    History,
    Header,
    Review,
    #[serde(other)]
    Unknown,
}

/// The two modes, switched in the middle of the menu bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Workspace {
    #[default]
    Build,
    Review,
}

impl Workspace {
    pub fn title(self) -> &'static str {
        match self {
            Workspace::Build => "Build",
            Workspace::Review => "Review",
        }
    }

    /// Its panels, in menu order, and where each goes by default.
    fn panes(self) -> &'static [(Pane, Group)] {
        match self {
            Workspace::Build => PANES,
            Workspace::Review => REVIEW_PANES,
        }
    }

    fn file(self) -> &'static str {
        match self {
            Workspace::Build => "layout.json",
            Workspace::Review => "layout-review.json",
        }
    }
}

/// Where a panel goes by default, and when it is reopened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Group {
    Left,
    Centre,
    Bottom,
    Right,
}

const PANES: &[(Pane, Group)] = &[
    (Pane::Text, Group::Left),
    (Pane::View3D, Group::Centre),
    (Pane::Problems, Group::Bottom),
    (Pane::History, Group::Bottom),
    (Pane::Selection, Group::Right),
    (Pane::Tools, Group::Right),
    (Pane::Colours, Group::Right),
    (Pane::Header, Group::Right),
    (Pane::Primitives, Group::Right),
    (Pane::Library, Group::Right),
];

/// Review: the tracker's list beside the text, the checks under the 3D view.
const REVIEW_PANES: &[(Pane, Group)] = &[
    (Pane::Review, Group::Left),
    (Pane::Text, Group::Left),
    (Pane::View3D, Group::Centre),
    (Pane::Problems, Group::Bottom),
    (Pane::History, Group::Bottom),
    (Pane::Header, Group::Right),
    (Pane::Selection, Group::Right),
    (Pane::Library, Group::Right),
];

impl Pane {
    pub fn title(self) -> &'static str {
        match self {
            Pane::View3D => "3D view",
            Pane::Text => "Text",
            Pane::Problems => "Problems",
            Pane::Selection => "Selection",
            Pane::Tools => "Geometry tools",
            Pane::Library => "Parts library",
            Pane::Colours => "Colours",
            Pane::Primitives => "Primitives",
            Pane::History => "History",
            Pane::Header => "Header",
            Pane::Review => "Review",
            Pane::Unknown => "?",
        }
    }

    /// Panels that manage their own scrolling (the rest get a scroll area).
    fn scrolls_itself(self) -> bool {
        matches!(self, Pane::View3D | Pane::Text | Pane::Problems | Pane::Library | Pane::History | Pane::Review)
    }

    /// Every panel of a workspace, in menu order.
    pub fn all(ws: Workspace) -> impl Iterator<Item = Pane> {
        ws.panes().iter().map(|(p, _)| *p)
    }

    fn group(self) -> Group {
        PANES.iter().chain(REVIEW_PANES).find(|(p, _)| *p == self).map_or(Group::Right, |(_, g)| *g)
    }
}

fn simplification() -> SimplificationOptions {
    SimplificationOptions { all_panes_must_have_tabs: true, ..Default::default() }
}

fn tree_id() -> egui::Id {
    egui::Id::unique("ldps-dock")
}

/// The default layout: text | (3D view over problems/history) | side tabs.
pub fn default_tree(ws: Workspace) -> Tree<Pane> {
    let mut tiles = Tiles::default();
    let tabs = |tiles: &mut Tiles<Pane>, g: Group| {
        let ids: Vec<TileId> = ws.panes().iter().filter(|(_, pg)| *pg == g).map(|(p, _)| tiles.insert_pane(*p)).collect();
        tiles.insert_tab_tile(ids)
    };
    let left = tabs(&mut tiles, Group::Left);
    let centre = tabs(&mut tiles, Group::Centre);
    let bottom = tabs(&mut tiles, Group::Bottom);
    let right = tabs(&mut tiles, Group::Right);
    let mut column = Linear::new(LinearDir::Vertical, vec![centre, bottom]);
    column.shares.set_share(centre, 0.74);
    column.shares.set_share(bottom, 0.26);
    let column = tiles.insert_container(Container::Linear(column));
    let mut row = Linear::new(LinearDir::Horizontal, vec![left, column, right]);
    row.shares.set_share(left, 0.31);
    row.shares.set_share(column, 0.47);
    row.shares.set_share(right, 0.22);
    let root = tiles.insert_container(Container::Linear(row));
    Tree::new(tree_id(), root, tiles)
}

#[derive(Serialize, Deserialize)]
struct Saved {
    tree: Tree<Pane>,
    /// Panels that existed when this was saved: anything newer is added.
    known: Vec<Pane>,
}

pub struct Dock {
    pub tree: Tree<Pane>,
    pub ws: Workspace,
    dirty: Option<Instant>,
}

impl Default for Dock {
    fn default() -> Self {
        Dock::new(Workspace::Build)
    }
}

impl Dock {
    pub fn new(ws: Workspace) -> Dock {
        Dock { tree: default_tree(ws), ws, dirty: None }
    }

    fn path(&self) -> std::path::PathBuf {
        config_dir().join(self.ws.file())
    }

    pub fn load(ws: Workspace) -> Dock {
        let saved: Option<Saved> =
            std::fs::read_to_string(Dock::new(ws).path()).ok().and_then(|t| serde_json::from_str(&t).ok());
        let Some(saved) = saved else { return Dock::new(ws) };
        let mut dock = Dock { tree: saved.tree, ws, dirty: None };
        // Repair: drop unknown and duplicate panes; the 3D view must exist.
        let mut seen = Vec::new();
        let ids: Vec<(TileId, Pane)> = dock
            .tree
            .tiles
            .iter()
            .filter_map(|(id, t)| match t {
                Tile::Pane(p) => Some((*id, *p)),
                _ => None,
            })
            .collect();
        for (id, p) in ids {
            if p == Pane::Unknown || seen.contains(&p) || !Pane::all(ws).any(|q| q == p) {
                dock.tree.remove_recursively(id);
            } else {
                seen.push(p);
            }
        }
        if !seen.contains(&Pane::View3D) || dock.tree.root().is_none() {
            return Dock::new(ws);
        }
        let root = dock.tree.root().unwrap();
        dock.tree = Tree::new(tree_id(), root, std::mem::take(&mut dock.tree.tiles));
        for p in Pane::all(ws).filter(|p| !saved.known.contains(p)) {
            dock.show(p);
        }
        dock.tree.simplify(&simplification());
        dock
    }

    pub fn changed(&mut self) {
        self.dirty = Some(Instant::now());
    }

    /// Save a second after the last change, or now with `force`.
    pub fn save_if_changed(&mut self, force: bool) {
        let Some(t) = self.dirty else { return };
        if !force && t.elapsed() < Duration::from_secs(1) {
            return;
        }
        self.dirty = None;
        let saved = Saved { tree: self.tree.clone(), known: Pane::all(self.ws).collect() };
        if let Ok(text) = serde_json::to_string(&saved) {
            let _ = std::fs::create_dir_all(config_dir());
            let tmp = self.path().with_extension("json.tmp");
            if std::fs::write(&tmp, text).is_ok() {
                let _ = std::fs::rename(tmp, self.path());
            }
        }
    }

    pub fn reset(&mut self) {
        self.tree = default_tree(self.ws);
        self.changed();
    }

    pub fn is_open(&self, pane: Pane) -> bool {
        self.tree.tiles.find_pane(&pane).is_some()
    }

    /// Open and not in a hidden column, though its tab may be behind another.
    pub fn is_shown(&self, pane: Pane) -> bool {
        let mut at = self.tree.tiles.find_pane(&pane);
        at.is_some()
            && std::iter::from_fn(|| {
                let id = at?;
                at = self.tree.tiles.parent_of(id);
                Some(id)
            })
            .all(|id| self.tree.is_visible(id))
    }

    /// Open a panel (next to others of its group) and bring it to the front.
    pub fn show(&mut self, pane: Pane) {
        if !self.is_open(pane) {
            self.insert(pane);
            self.changed();
        }
        // It may be in a column hidden by `hide_column`.
        let mut at = self.tree.tiles.find_pane(&pane);
        while let Some(id) = at {
            if !self.tree.is_visible(id) {
                self.tree.set_visible(id, true);
                self.changed();
            }
            at = self.tree.tiles.parent_of(id);
        }
        self.tree.make_active(|_, t| matches!(t, Tile::Pane(p) if *p == pane));
    }

    /// Whether a panel can be seen: open, not hidden, and its tab in front.
    pub fn is_front(&self, pane: Pane) -> bool {
        self.tree.tiles.find_pane(&pane).is_some_and(|id| self.tree.active_tiles().contains(&id))
    }

    /// Hide a panel with the others in its tabs, to be brought back in the
    /// same place by `show`. Beside the 3D view or the text, only itself.
    pub fn hide_column(&mut self, pane: Pane) {
        let Some(id) = self.tree.tiles.find_pane(&pane) else { return };
        let with_main = |parent: TileId| {
            [Pane::View3D, Pane::Text].iter().any(|p| self.tree.tiles.find_pane(p).and_then(|m| self.tree.tiles.parent_of(m)) == Some(parent))
        };
        let parent = self.tree.tiles.parent_of(id).filter(|p| !with_main(*p) && matches!(self.tree.tiles.get(*p), Some(Tile::Container(Container::Tabs(_)))));
        self.tree.set_visible(parent.unwrap_or(id), false);
        self.changed();
    }

    pub fn hide(&mut self, pane: Pane) {
        if let Some(id) = self.tree.tiles.find_pane(&pane) {
            self.tree.remove_recursively(id);
            self.tree.simplify(&simplification());
            self.changed();
        }
    }

    pub fn toggle(&mut self, pane: Pane) {
        if self.is_shown(pane) { self.hide(pane) } else { self.show(pane) }
    }

    fn insert(&mut self, pane: Pane) {
        let id = self.tree.tiles.insert_pane(pane);
        // Into the tabs of a neighbour from the same group.
        let neighbour = self.ws.panes().iter().filter(|(p, g)| *g == pane.group() && *p != pane).find_map(|(p, _)| self.tree.tiles.find_pane(p));
        if let Some(n) = neighbour
            && let Some(parent) = self.tree.tiles.parent_of(n)
            && let Some(Tile::Container(c)) = self.tree.tiles.get_mut(parent)
        {
            c.add_child(id);
            return;
        }
        // Otherwise beside everything else, on the root.
        let tabs = self.tree.tiles.insert_tab_tile(vec![id]);
        match self.tree.root() {
            Some(root) => {
                let new_root = match pane.group() {
                    Group::Left => self.tree.tiles.insert_horizontal_tile(vec![tabs, root]),
                    Group::Bottom => self.tree.tiles.insert_vertical_tile(vec![root, tabs]),
                    _ => self.tree.tiles.insert_horizontal_tile(vec![root, tabs]),
                };
                self.tree.root = Some(new_root);
            }
            None => self.tree.root = Some(tabs),
        }
    }

    /// Draw the panels. `show` draws one panel's contents.
    pub fn ui(&mut self, ui: &mut Ui, show: &mut dyn FnMut(&mut Ui, Pane)) {
        let mut b = Behavior { show, edited: false };
        self.tree.ui(&mut b, ui);
        if b.edited {
            self.changed();
        }
    }
}

struct Behavior<'a> {
    show: &'a mut dyn FnMut(&mut Ui, Pane),
    edited: bool,
}

impl egui_tiles::Behavior<Pane> for Behavior<'_> {
    fn pane_ui(&mut self, ui: &mut Ui, _tile_id: TileId, pane: &mut Pane) -> UiResponse {
        let pane = *pane;
        let bg = ui.visuals().panel_fill;
        ui.painter().rect_filled(ui.max_rect(), 0.0, bg);
        let margin = if pane == Pane::View3D { egui::Margin::ZERO } else { egui::Margin::symmetric(8, 6) };
        egui::Frame::NONE.inner_margin(margin).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            // Nothing in a panel is wider than the panel: a vertical scroll
            // area otherwise grows to its content's width of the frame
            // before, and rows that should wrap overflow instead.
            let w = ui.available_width();
            ui.set_max_width(w);
            if pane.scrolls_itself() {
                (self.show)(ui, pane);
            } else {
                egui::ScrollArea::vertical().id_salt(("pane", pane.title())).auto_shrink([false, false]).show(ui, |ui| {
                    ui.set_max_width(w);
                    (self.show)(ui, pane)
                });
            }
        });
        UiResponse::None
    }

    fn tab_title_for_pane(&mut self, pane: &Pane) -> WidgetText {
        pane.title().into()
    }

    fn is_tab_closable(&self, tiles: &Tiles<Pane>, tile_id: TileId) -> bool {
        !matches!(tiles.get(tile_id), Some(Tile::Pane(Pane::View3D)))
    }

    /// egui_tiles' tab, with the close cross only on the tab that is shown
    /// and the one under the mouse (as code editors and browsers do), so a
    /// stray click on a row of tabs does not close one. Room for it is kept
    /// on every tab, so tabs do not move as the mouse passes. Middle-click
    /// closes any tab.
    fn tab_ui(&mut self, tiles: &mut Tiles<Pane>, ui: &mut Ui, id: egui::Id, tile_id: TileId, state: &egui_tiles::TabState) -> egui::Response {
        use egui::{Align2, Sense, TextStyle, vec2};
        let text = self.tab_title_for_tile(tiles, tile_id);
        let close_size = egui::Vec2::splat(self.close_button_outer_size());
        let font_id = TextStyle::Button.resolve(ui.style());
        let galley = text.into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, font_id);
        let x_margin = self.tab_title_spacing(ui.visuals());
        let width = galley.size().x + 2.0 * x_margin + if state.closable { 4.0 + close_size.x } else { 0.0 };
        let (_, rect) = ui.allocate_space(vec2(width, ui.available_height()));
        let sense = if self.is_tile_draggable(tiles, tile_id) { Sense::click_and_drag() } else { Sense::click() };
        let resp = ui.interact(rect, id, sense);
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), state.active, galley.text()));
        if !ui.is_rect_visible(rect) || state.is_being_dragged {
            return self.on_tab_button(tiles, tile_id, resp);
        }
        let bg = self.tab_bg_color(ui.visuals(), tiles, tile_id, state);
        let stroke = self.tab_outline_stroke(ui.visuals(), tiles, tile_id, state);
        ui.painter().rect(rect.shrink(0.5), 0.0, bg, stroke, egui::StrokeKind::Inside);
        if state.active {
            ui.painter().hline(rect.x_range(), rect.bottom(), Stroke::new(stroke.width + 1.0, bg));
        }
        let color = self.tab_text_color(ui.visuals(), tiles, tile_id, state);
        let at = Align2::LEFT_CENTER.align_size_within_rect(galley.size(), rect.shrink(x_margin)).min;
        ui.painter().galley(at, galley, color);
        let hovered = ui.rect_contains_pointer(rect);
        let mut close = state.closable && resp.clicked_by(egui::PointerButton::Middle);
        if state.closable && (state.active || hovered) {
            let r = Align2::RIGHT_CENTER.align_size_within_rect(close_size, rect.shrink(x_margin));
            let b = ui.interact(r, id.with("close"), Sense::click()).on_hover_cursor(egui::CursorIcon::Default);
            let v = ui.style().interact(&b);
            let x = r.shrink(self.close_button_inner_margin()).expand(v.expansion);
            let mut stroke = v.fg_stroke;
            if !b.hovered() {
                stroke.color = stroke.color.gamma_multiply(0.6);
            }
            ui.painter().line_segment([x.left_top(), x.right_bottom()], stroke);
            ui.painter().line_segment([x.right_top(), x.left_bottom()], stroke);
            close |= b.on_hover_text("Close").clicked();
        }
        if close && self.on_tab_close(tiles, tile_id) {
            tiles.remove(tile_id);
        }
        self.on_tab_button(tiles, tile_id, resp)
    }

    fn on_tab_close(&mut self, _tiles: &mut Tiles<Pane>, _tile_id: TileId) -> bool {
        self.edited = true;
        true
    }

    fn on_edit(&mut self, action: egui_tiles::EditAction) {
        if action != egui_tiles::EditAction::TabSelected {
            self.edited = true;
        }
    }

    fn simplification_options(&self) -> SimplificationOptions {
        simplification()
    }

    fn tab_bar_height(&self, _style: &egui::Style) -> f32 {
        26.0
    }

    fn gap_width(&self, _style: &egui::Style) -> f32 {
        2.0
    }

    fn tab_bar_color(&self, visuals: &egui::Visuals) -> Color32 {
        visuals.extreme_bg_color
    }

    fn tab_outline_stroke(
        &self,
        _visuals: &egui::Visuals,
        _tiles: &Tiles<Pane>,
        _tile_id: TileId,
        _state: &egui_tiles::TabState,
    ) -> Stroke {
        Stroke::NONE
    }

    fn tab_bar_hline_stroke(&self, _visuals: &egui::Visuals) -> Stroke {
        Stroke::NONE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_has_every_pane_once() {
        for ws in [Workspace::Build, Workspace::Review] {
            let d = Dock::new(ws);
            for p in Pane::all(ws) {
                assert!(d.is_open(p), "{p:?}");
            }
        }
        assert!(!Dock::new(Workspace::Build).is_open(Pane::Review));
    }

    #[test]
    fn hide_and_show_again() {
        let mut d = Dock::default();
        d.hide(Pane::Colours);
        assert!(!d.is_open(Pane::Colours));
        d.show(Pane::Colours);
        assert!(d.is_open(Pane::Colours));
        // Back with its group, not as a new column.
        let n = d.tree.tiles.find_pane(&Pane::Tools).and_then(|t| d.tree.tiles.parent_of(t));
        let c = d.tree.tiles.find_pane(&Pane::Colours).and_then(|t| d.tree.tiles.parent_of(t));
        assert_eq!(n, c);
    }

    #[test]
    fn layout_round_trips() {
        let d = Dock::default();
        let s = Saved { tree: d.tree.clone(), known: Pane::all(Workspace::Build).collect() };
        let t = serde_json::to_string(&s).unwrap();
        let back: Saved = serde_json::from_str(&t).unwrap();
        assert_eq!(back.tree.tiles.iter().count(), d.tree.tiles.iter().count());
    }
}
