//! Dockable panels: tabs that can be dragged, split, closed and reopened.
//!
//! The layout is an `egui_tiles` tree of [`Pane`]s, saved to `layout.json`
//! in the config folder a moment after it changes, and restored at start.
//! A panel the user closed stays closed; a panel added in a newer version
//! appears in its default place.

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
    #[serde(other)]
    Unknown,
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
            Pane::Unknown => "?",
        }
    }

    /// Panels that manage their own scrolling (the rest get a scroll area).
    fn scrolls_itself(self) -> bool {
        matches!(self, Pane::View3D | Pane::Text | Pane::Problems | Pane::Library | Pane::History)
    }

    /// Every panel, in menu order.
    pub fn all() -> impl Iterator<Item = Pane> {
        PANES.iter().map(|(p, _)| *p)
    }

    fn group(self) -> Group {
        PANES.iter().find(|(p, _)| *p == self).map_or(Group::Right, |(_, g)| *g)
    }
}

fn simplification() -> SimplificationOptions {
    SimplificationOptions { all_panes_must_have_tabs: true, ..Default::default() }
}

fn tree_id() -> egui::Id {
    egui::Id::unique("ldps-dock")
}

/// The default layout: text | (3D view over problems/history) | side tabs.
pub fn default_tree() -> Tree<Pane> {
    let mut tiles = Tiles::default();
    let tabs = |tiles: &mut Tiles<Pane>, g: Group| {
        let ids: Vec<TileId> = PANES.iter().filter(|(_, pg)| *pg == g).map(|(p, _)| tiles.insert_pane(*p)).collect();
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
    dirty: Option<Instant>,
}

impl Default for Dock {
    fn default() -> Self {
        Dock { tree: default_tree(), dirty: None }
    }
}

fn layout_path() -> std::path::PathBuf {
    config_dir().join("layout.json")
}

impl Dock {
    pub fn load() -> Dock {
        let saved: Option<Saved> = std::fs::read_to_string(layout_path()).ok().and_then(|t| serde_json::from_str(&t).ok());
        let Some(saved) = saved else { return Dock::default() };
        let mut dock = Dock { tree: saved.tree, dirty: None };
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
            if p == Pane::Unknown || seen.contains(&p) {
                dock.tree.remove_recursively(id);
            } else {
                seen.push(p);
            }
        }
        if !seen.contains(&Pane::View3D) || dock.tree.root().is_none() {
            return Dock::default();
        }
        let root = dock.tree.root().unwrap();
        dock.tree = Tree::new(tree_id(), root, std::mem::take(&mut dock.tree.tiles));
        for p in Pane::all().filter(|p| !saved.known.contains(p)) {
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
        let saved = Saved { tree: self.tree.clone(), known: Pane::all().collect() };
        if let Ok(text) = serde_json::to_string(&saved) {
            let _ = std::fs::create_dir_all(config_dir());
            let tmp = layout_path().with_extension("json.tmp");
            if std::fs::write(&tmp, text).is_ok() {
                let _ = std::fs::rename(tmp, layout_path());
            }
        }
    }

    pub fn reset(&mut self) {
        self.tree = default_tree();
        self.changed();
    }

    pub fn is_open(&self, pane: Pane) -> bool {
        self.tree.tiles.find_pane(&pane).is_some()
    }

    /// Open a panel (next to others of its group) and bring it to the front.
    pub fn show(&mut self, pane: Pane) {
        if !self.is_open(pane) {
            self.insert(pane);
            self.changed();
        }
        self.tree.make_active(|_, t| matches!(t, Tile::Pane(p) if *p == pane));
    }

    pub fn hide(&mut self, pane: Pane) {
        if let Some(id) = self.tree.tiles.find_pane(&pane) {
            self.tree.remove_recursively(id);
            self.tree.simplify(&simplification());
            self.changed();
        }
    }

    pub fn toggle(&mut self, pane: Pane) {
        if self.is_open(pane) { self.hide(pane) } else { self.show(pane) }
    }

    fn insert(&mut self, pane: Pane) {
        let id = self.tree.tiles.insert_pane(pane);
        // Into the tabs of a neighbour from the same group.
        let neighbour = PANES.iter().filter(|(p, g)| *g == pane.group() && *p != pane).find_map(|(p, _)| self.tree.tiles.find_pane(p));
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
            if pane.scrolls_itself() {
                (self.show)(ui, pane);
            } else {
                egui::ScrollArea::vertical()
                    .id_salt(("pane", pane.title()))
                    .auto_shrink([false, false])
                    .show(ui, |ui| (self.show)(ui, pane));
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
        let d = Dock::default();
        for p in Pane::all() {
            assert!(d.is_open(p), "{p:?}");
        }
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
        let s = Saved { tree: d.tree.clone(), known: Pane::all().collect() };
        let t = serde_json::to_string(&s).unwrap();
        let back: Saved = serde_json::from_str(&t).unwrap();
        assert_eq!(back.tree.tiles.iter().count(), d.tree.tiles.iter().count());
    }
}
