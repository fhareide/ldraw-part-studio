//! What is in the menus: one list for the window's own menu bar and, on a Mac,
//! the system's at the top of the screen (see `mac_menu.rs`).

use super::App;
use crate::actions::Action;
use crate::dock::Pane;
use crate::mac_menu::{Entry, Pick};
use eframe::egui;
use egui::RichText;
use std::path::PathBuf;

/// One entry of a menu.
#[derive(Clone, Debug)]
pub(super) enum Item {
    Do(Action),
    /// A command under another name ("Undo Move").
    Named(Action, String),
    Line,
    /// A small heading over the entries below it.
    Head(&'static str),
    Sub(&'static str, Vec<Item>),
    /// The recent files, the autosaves left, the overlays: each its own look
    /// in the window.
    Recent,
    Recover,
    Overlays,
    Pane(Pane),
}

fn all(list: &[Action]) -> impl Iterator<Item = Item> + '_ {
    list.iter().map(|&a| Item::Do(a))
}

/// Groups of commands with a line between them.
fn groups(list: &[&[Action]]) -> Vec<Item> {
    let mut out = vec![];
    for g in list {
        if !out.is_empty() {
            out.push(Item::Line);
        }
        out.extend(all(g));
    }
    out
}

pub(super) fn add() -> Vec<Item> {
    use Action::*;
    groups(&[&[AddVertex, AddLine, AddCond, AddTriangle, AddQuad], &[RemoveHelpers]])
}

pub(super) fn snap() -> Vec<Item> {
    use Action::*;
    groups(&[&[CursorToSelected, CursorToOrigin], &[SelectionToCursor], &[OriginToCursor]])
}

pub(super) fn merge() -> Vec<Item> {
    use Action::*;
    groups(&[&[Merge, MergeLast, MergeAverage], &[MergeNearestVertex, MergeNearestEdge, MergeNearestEdgeSplit, MergeNearestFace]])
}

pub(super) fn similar() -> Vec<Item> {
    use Action::*;
    let mut out = vec![Item::Head("FACES")];
    out.extend(all(&[SimilarCoplanar, SimilarNormal, SimilarArea, SimilarPerimeter]));
    out.push(Item::Head("EDGES"));
    out.extend(all(&[SimilarLength, SimilarDirection]));
    out.push(Item::Head("LINES"));
    out.extend(all(&[SelectSameColour, SelectSameType]));
    out
}

fn select() -> Vec<Item> {
    use Action::*;
    let mut out = groups(&[
        &[SelectAll, SelectNone, SelectInverse],
        &[SelectRandom, SelectChecker],
        &[SelectMore, SelectLess],
        &[SelectConnected, SelectLinkedPick, SelectLinkedColour],
    ]);
    out.push(Item::Sub("Select similar", similar()));
    out.push(Item::Sub("Select all by trait", groups(&[&[SelectNonManifold, SelectLoose, SelectSharp, SelectTriangles, SelectQuads]])));
    out.push(Item::Sub("Select loops", groups(&[&[SelectLoops, SelectRings, SelectBoundary]])));
    out.push(Item::Line);
    out.push(Item::Head("A CLICK PICKS"));
    out.extend(all(&[ModeVertices, ModeEdges, SelectFaces, SelectSubfiles, SelectLines, SelectConds, ModePrimitives]));
    out.push(Item::Line);
    out.push(Item::Do(ToggleXray));
    out
}

fn geometry() -> Vec<Item> {
    use Action::*;
    let mut out = vec![Item::Do(Move), Item::Sub("Add", add()), Item::Sub("Snap (3D cursor)", snap()), Item::Line];
    out.extend(groups(&[&[Extrude, ExtrudeIndividual, Bevel, BevelVertices], &[SplitEdges, Subdivide, SmoothVertices, Flatten, MakeRound]]));
    out.extend([Item::Line, Item::Sub("Merge", merge()), Item::Do(SnapToGrid), Item::Line]);
    out.extend(groups(&[
        &[Flip, MirrorX, MirrorY, MirrorZ],
        &[FlipEdge, EdgesToConds, CondsToEdges],
        &[Cut, Copy, Paste, Duplicate, Delete, TakeColour, ToggleMoveAdjacent],
    ]));
    out
}

/// The overlays by kind, some with a shorter name than elsewhere.
pub(super) const OVERLAYS: [(&str, &[Action]); 4] = {
    use Action::*;
    [
        ("LINES", &[ToggleEdges, ToggleConds, ToggleAllConds]),
        ("FACES", &[ToggleFaceWires, ToggleBfc, ToggleBfcBack]),
        ("VERTICES", &[ToggleVertexDots, ToggleNearMisses]),
        ("GUIDES", &[ToggleFloor, ToggleAxes, ToggleStats]),
    ]
};

pub(super) fn overlay_label(a: Action) -> &'static str {
    match a {
        Action::ToggleAxes => "Axis balls",
        Action::ToggleAllConds => "All conditional lines",
        _ => a.label(),
    }
}

impl App {
    /// The menu bar: each menu's name and what is in it now.
    pub(super) fn menus(&self) -> Vec<(&'static str, Vec<Item>)> {
        use Action::*;
        let mut file: Vec<Item> = all(&[New, Open, ImportObj, ImportLego, PrintInTex2ldraw]).collect();
        file.extend([Item::Recent, Item::Recover, Item::Line]);
        file.extend(groups(&[&[Save, SaveAs, SaveAll, Reload, RevealFile], &[OpenSubfile, CloseTab, NextTab, PrevTab], &[Settings], &[Quit]]));

        let mut edit = vec![
            Item::Named(Undo, self.history.undo_label().map_or("Undo".into(), |l| format!("Undo {l}"))),
            Item::Named(Redo, self.history.redo_label().map_or("Redo".into(), |l| format!("Redo {l}"))),
            Item::Line,
        ];
        edit.extend(groups(&[
            &[Cut, Copy, Paste, Duplicate, Delete, InsertReference, SuggestFiles, ToggleMoveAdjacent, ToggleInline],
            &[CommandPalette, Settings],
        ]));

        let mut view: Vec<Item> = all(&[FrameAll, FrameSelection, FrameLines]).collect();
        view.push(Item::Sub("View from", groups(&[&[ViewFront, ViewBack, ViewLeft, ViewRight, ViewTop, ViewBottom, ViewIso]])));
        view.extend(all(&[ToggleOrtho, ToggleFreeOrbit, ToggleSidebar]));
        view.extend([Item::Line, Item::Head("SHADING")]);
        view.extend(all(&[ShadeWireframe, ShadeSolid, ShadeSmooth, ShadeUnlit]));
        view.push(Item::Overlays);
        if self.mesh.instances.len() > 1 {
            view.push(Item::Do(NextCopy));
        }
        view.push(Item::Line);
        view.extend(all(&[ZoomIn, ZoomOut, ZoomReset, FullScreen]));

        let tools = groups(&[
            &[Edger, HeadLines, Unificator, Rectifier, Slice, Intersector, Isecalc],
            &[FindTJunctions, FixTJunctions, FixAllTJunctions],
            &[Ytruder, PathTruder, Lines2Pattern, MeshReducer, SplitQuads],
            &[InlineSubfile, MakeSubfile, SymmetrySplit, Primgen, FindPrimitives],
            &[Measure],
            &[FixAll, QuickFix, RoundAll, RoundSelection],
        ]);

        let mut window: Vec<Item> = Pane::all(self.dock.ws).map(Item::Pane).collect();
        window.push(Item::Line);
        window.extend(groups(&[&[FocusText, FocusView], &[ResetLayout]]));

        vec![
            ("File", file),
            ("Edit", edit),
            ("Select", select()),
            ("View", view),
            ("Geometry", geometry()),
            ("Tools", tools),
            ("Window", window),
            ("Help", groups(&[&[Shortcuts, LdrawSpec], &[CheckUpdates, About]])),
        ]
    }

    /// These entries in a menu of the window.
    pub(super) fn show_items(&mut self, ui: &mut egui::Ui, items: &[Item]) {
        for it in items {
            match it {
                Item::Do(a) => self.menu_item(ui, *a),
                Item::Named(a, label) => self.menu_item_labelled(ui, *a, label),
                Item::Line => {
                    ui.separator();
                }
                Item::Head(t) => {
                    ui.label(RichText::new(*t).small().weak());
                }
                Item::Sub(name, list) => {
                    ui.menu_button(*name, |ui| self.show_items(ui, list));
                }
                Item::Recent => {
                    ui.menu_button("Open recent", |ui| self.recent_menu(ui));
                }
                Item::Recover => self.recovery_menu(ui),
                Item::Overlays => {
                    ui.menu_button("Overlays", |ui| self.overlays(ui));
                }
                Item::Pane(p) => {
                    let mut open = self.dock.is_shown(*p);
                    if ui.add_enabled(*p != Pane::View3D, egui::Checkbox::new(&mut open, p.title())).clicked() {
                        self.dock.toggle(*p);
                    }
                }
            }
        }
    }

    fn recent_menu(&mut self, ui: &mut egui::Ui) {
        let recent = self.settings.recent_files.clone();
        if recent.is_empty() {
            ui.label(RichText::new("No recent files").weak());
        }
        for p in recent {
            if ui.button(file_name(&p)).on_hover_text(p.display().to_string()).clicked() {
                self.open_recent(p);
                ui.close();
            }
        }
        ui.separator();
        if ui.button("Clear list").clicked() {
            self.clear_recent();
        }
    }

    fn open_recent(&mut self, p: PathBuf) {
        if ldps_core::files::is_file(&p) {
            self.open_in_tab(p);
        } else {
            self.settings.recent_files.retain(|r| r != &p);
            let _ = self.settings.save();
            self.set_status(format!("{} no longer exists", p.display()));
        }
    }

    fn clear_recent(&mut self) {
        self.settings.recent_files.clear();
        let _ = self.settings.save();
    }

    /// The same menus for the Mac's menu bar, as they are now.
    pub(super) fn system_menus(&self, ctx: &egui::Context) -> Vec<(&'static str, Vec<Entry>)> {
        // A dialog in front, or a shortcut being typed in: nothing to choose.
        let off = ctx.memory(|m| m.top_modal_layer().is_some()) || self.settings_ui.capturing(ctx);
        self.menus().into_iter().map(|(name, items)| (name, self.system_items(&items, off))).collect()
    }

    fn system_items(&self, items: &[Item], off: bool) -> Vec<Entry> {
        let command = |a: Action, label: &str| Entry::Item {
            pick: Pick::Do(a),
            label: label.to_string(),
            key: self.keymap.shortcut(a),
            enabled: !off && self.enabled(a),
            checked: self.checked(a) == Some(true),
        };
        let plain = |pick: Pick, label: String, enabled: bool| Entry::Item { pick, label, key: None, enabled: !off && enabled, checked: false };
        let mut out = vec![];
        for it in items {
            match it {
                Item::Do(a) => out.push(command(*a, a.label())),
                Item::Named(a, label) => out.push(command(*a, label)),
                Item::Line => out.push(Entry::Line),
                Item::Head(t) => out.push(Entry::Head(t.to_string())),
                Item::Sub(name, list) => out.push(Entry::Sub(name.to_string(), self.system_items(list, off))),
                Item::Recent => {
                    let mut list: Vec<Entry> = self.settings.recent_files.iter().map(|p| plain(Pick::Recent(p.clone()), file_name(p), true)).collect();
                    let any = !list.is_empty();
                    if any {
                        list.push(Entry::Line);
                    }
                    list.push(plain(Pick::ClearRecent, "Clear list".into(), any));
                    out.push(Entry::Sub("Open recent".into(), list));
                }
                Item::Recover => {
                    let left = self.autosaves();
                    let restore = left.iter().map(|(file, label)| plain(Pick::Recover(file.clone()), format!("Restore {label}"), true));
                    let discard = left.iter().map(|(file, label)| plain(Pick::Discard(file.clone()), format!("Discard {label}"), true));
                    let mut list: Vec<Entry> = restore.collect();
                    list.push(Entry::Line);
                    list.extend(discard);
                    list.push(plain(Pick::DiscardAll, "Discard all".into(), true));
                    if !left.is_empty() {
                        out.push(Entry::Sub("Recover unsaved work".into(), list));
                    }
                }
                Item::Overlays => {
                    let list = OVERLAYS.iter().flat_map(|(name, list)| {
                        std::iter::once(Entry::Head(name.to_string())).chain(list.iter().map(|&a| command(a, overlay_label(a))))
                    });
                    out.push(Entry::Sub("Overlays".into(), list.collect()));
                }
                Item::Pane(p) => out.push(Entry::Item {
                    pick: Pick::Pane(*p),
                    label: p.title().to_string(),
                    key: None,
                    enabled: !off && *p != Pane::View3D,
                    checked: self.dock.is_shown(*p),
                }),
            }
        }
        out
    }

    /// What was chosen in the Mac's menu bar, and the menus for next time.
    pub(super) fn system_menu_bar(&mut self, ctx: &egui::Context) {
        if !crate::mac_menu::shown() {
            return;
        }
        for p in crate::mac_menu::take() {
            self.pick(p);
        }
        crate::mac_menu::set(self.system_menus(ctx));
    }

    pub(super) fn pick(&mut self, p: Pick) {
        match p {
            Pick::Do(a) => self.queue(a),
            Pick::Recent(p) => self.open_recent(p),
            Pick::ClearRecent => self.clear_recent(),
            Pick::Recover(file) => self.recover_file(&file),
            Pick::Discard(file) => self.discard_recovery(|f| f == file),
            Pick::DiscardAll => self.discard_recovery(|_| true),
            Pick::Pane(p) => self.dock.toggle(p),
        }
    }
}

fn file_name(p: &std::path::Path) -> String {
    p.file_name().map_or(p.display().to_string(), |n| n.to_string_lossy().to_string())
}
