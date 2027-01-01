//! Every command in the app, with its label and default shortcut.
//!
//! Menus, the command palette and keyboard shortcuts all go through
//! [`Action`], so a command has one name, one shortcut (which the user can
//! change in Settings) and one place where it runs.

use eframe::egui::{Key, KeyboardShortcut, Modifiers};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

macro_rules! actions {
    ($($name:ident: $label:literal, $group:literal, $key:expr;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        pub enum Action { $($name),* }

        impl Action {
            pub const ALL: &'static [Action] = &[$(Action::$name),*];

            pub fn label(self) -> &'static str {
                match self { $(Action::$name => $label),* }
            }

            /// Whether the command changes the file or starts a new one to
            /// edit: these are off in Review mode, which is for looking.
            pub fn edits(self) -> bool {
                match self {
                    Action::CursorToSelected | Action::CursorToOrigin | Action::NextOrientation => false,
                    Action::Measure | Action::FindTJunctions => false,
                    Action::New | Action::ImportObj | Action::ImportLego | Action::PrintInTex2ldraw => true,
                    Action::Undo | Action::Redo | Action::Cut | Action::Paste | Action::Delete | Action::Duplicate => true,
                    Action::ToggleComment | Action::ReplaceText | Action::MoveLinesUp | Action::MoveLinesDown => true,
                    Action::InsertReference | Action::SuggestFiles => true,
                    Action::ToggleMoveAdjacent | Action::ToggleSnap => true,
                    _ => matches!(self.group(), "Geometry" | "Add" | "Merge" | "Snap" | "Tools"),
                }
            }

            /// The menu or area the command belongs to, for grouping.
            pub fn group(self) -> &'static str {
                match self { $(Action::$name => $group),* }
            }

            pub fn default_shortcut(self) -> Option<KeyboardShortcut> {
                match self { $(Action::$name => $key),* }
            }
        }
    };
}

const NONE: Modifiers = Modifiers::NONE;
const CMD: Modifiers = Modifiers::COMMAND;
const SHIFT: Modifiers = Modifiers::SHIFT;
const CMD_SHIFT: Modifiers = Modifiers { shift: true, ..Modifiers::COMMAND };
const ALT: Modifiers = Modifiers::ALT;

const fn k(m: Modifiers, key: Key) -> Option<KeyboardShortcut> {
    Some(KeyboardShortcut::new(m, key))
}

actions! {
    New: "New part", "File", k(CMD, Key::N);
    Open: "Open...", "File", k(CMD, Key::O);
    ImportObj: "Import OBJ...", "File", None;
    ImportLego: "Import from LEGO instructions...", "File", k(CMD_SHIFT, Key::I);
    PrintInTex2ldraw: "Make a print in tex2ldraw", "File", None;
    Save: "Save", "File", k(CMD, Key::S);
    SaveAs: "Save as...", "File", k(CMD_SHIFT, Key::S);
    SaveAll: "Save all", "File", k(Modifiers { alt: true, ..Modifiers::COMMAND }, Key::S);
    OpenSubfile: "Open subfile in context", "File", k(ALT, Key::Enter);
    CloseTab: "Close tab", "File", k(CMD, Key::W);
    NextTab: "Next tab", "File", k(CMD, Key::Tab);
    PrevTab: "Previous tab", "File", k(CMD_SHIFT, Key::Tab);
    Reload: "Reload from disk", "File", None;
    RevealFile: "Show in folder", "File", None;
    Settings: "Settings...", "File", k(CMD, Key::Comma);
    Quit: "Exit", "File", k(CMD, Key::Q);

    Undo: "Undo", "Edit", k(CMD, Key::Z);
    Redo: "Redo", "Edit", k(CMD, Key::Y);
    Cut: "Cut", "Edit", k(CMD, Key::X);
    Copy: "Copy", "Edit", k(CMD, Key::C);
    Paste: "Paste", "Edit", k(CMD, Key::V);
    Delete: "Delete", "Edit", k(NONE, Key::Delete);
    Duplicate: "Duplicate lines", "Edit", k(CMD, Key::D);
    Hide: "Hide selected", "Edit", k(NONE, Key::H);
    HideOthers: "Hide unselected", "Edit", k(SHIFT, Key::H);
    ShowAll: "Show hidden", "Edit", k(ALT, Key::H);
    ToggleComment: "Comment out / back in", "Edit", k(CMD, Key::Slash);
    FindText: "Find in the text", "Edit", k(CMD, Key::F);
    ReplaceText: "Replace in the text", "Edit", k(CMD, Key::H);
    InsertReference: "Insert subfile reference", "Edit", k(CMD, Key::R);
    // On a Mac, Cmd+Space is Spotlight.
    SuggestFiles: "Suggest files for a type 1 line", "Edit", k(if cfg!(target_os = "macos") { ALT } else { CMD }, Key::Space);
    MoveLinesUp: "Move lines up", "Edit", k(ALT, Key::ArrowUp);
    MoveLinesDown: "Move lines down", "Edit", k(ALT, Key::ArrowDown);
    TakeColour: "Take colour from selection", "Edit", k(NONE, Key::C);
    ToggleMoveAdjacent: "Move adjacent data", "Edit", None;
    ModeVertices: "Select vertices", "Edit", k(NONE, Key::Num1);
    ModeEdges: "Select edges", "Edit", k(NONE, Key::Num2);
    SelectFaces: "Select faces", "Edit", k(NONE, Key::Num3);
    SelectSubfiles: "Select subfiles (type 1)", "Edit", k(NONE, Key::Num7);
    SelectLines: "Select edge lines (type 2)", "Edit", k(NONE, Key::Num4);
    SelectConds: "Select conditional lines (type 5)", "Edit", k(NONE, Key::Num5);
    ModePrimitives: "Select everything", "Edit", k(NONE, Key::Num6);
    SelectAll: "Select all", "Select", k(CMD, Key::A);
    SelectNone: "Select none", "Select", k(CMD_SHIFT, Key::A);
    SelectInverse: "Invert selection", "Select", k(CMD, Key::I);
    SelectConnected: "Select linked", "Select", k(CMD, Key::L);
    SelectLinkedPick: "Select linked under the mouse", "Select", k(NONE, Key::L);
    SelectLinkedColour: "Select linked of the same colour", "Select", k(ALT, Key::L);
    SelectSimilarMenu: "Select similar...", "Select", k(SHIFT, Key::G);
    SelectMore: "Select more", "Select", None;
    SelectLess: "Select less", "Select", None;
    SelectLoops: "Edge loops", "Select", None;
    SelectRings: "Edge rings", "Select", None;
    SelectBoundary: "Boundary loop", "Select", None;
    SelectSharp: "Sharp edges", "Select", None;
    SelectNonManifold: "Non-manifold (open edges)", "Select", None;
    SelectLoose: "Loose geometry", "Select", None;
    SelectTriangles: "Triangles", "Select", None;
    SelectQuads: "Quads", "Select", None;
    SelectChecker: "Checker deselect", "Select", None;
    SelectRandom: "Select random", "Select", None;
    SimilarCoplanar: "Coplanar", "Select", None;
    SimilarNormal: "Same normal", "Select", None;
    SimilarArea: "Same area", "Select", None;
    SimilarPerimeter: "Same perimeter", "Select", None;
    SimilarLength: "Same length", "Select", None;
    SimilarDirection: "Same direction", "Select", None;
    SelectSameColour: "Select same colour", "Select", k(ALT, Key::S);
    SelectSameType: "Select same type", "Select", None;
    CommandPalette: "Command palette...", "Edit", k(CMD_SHIFT, Key::P);

    FrameAll: "Frame all", "View", k(NONE, Key::F);
    FrameSelection: "Frame selection", "View", k(SHIFT, Key::F);
    FrameLines: "Frame in 3D", "View", k(ALT, Key::F);
    ViewFront: "Front", "View", k(NONE, Key::F1);
    ViewBack: "Back", "View", k(SHIFT, Key::F1);
    ViewLeft: "Left", "View", k(NONE, Key::F2);
    ViewRight: "Right", "View", k(SHIFT, Key::F2);
    ViewTop: "Top", "View", k(NONE, Key::F3);
    ViewBottom: "Bottom", "View", k(SHIFT, Key::F3);
    ViewIso: "Isometric", "View", k(NONE, Key::F4);
    ToggleEdges: "Edge lines", "View", None;
    ToggleConds: "Conditional lines", "View", None;
    ToggleBfc: "BFC colours", "View", k(NONE, Key::B);
    ToggleBfcBack: "Red back faces (BFC)", "View", k(SHIFT, Key::B);
    ToggleAxes: "Axes indicator", "View", None;
    ToggleFloor: "Floor grid", "View", None;
    ToggleFaces: "Toggle wireframe", "View", k(NONE, Key::Z);
    ToggleOrtho: "Orthographic", "View", k(NONE, Key::O);
    ToggleFreeOrbit: "Free rotation", "View", None;
    ToggleFaceWires: "Wires on faces", "View", k(SHIFT, Key::W);
    ToggleVertexDots: "Dots on all vertices", "View", k(NONE, Key::V);
    ToggleNearMisses: "Vertices that almost meet", "View", None;
    ToggleStats: "Statistics", "View", None;
    ToggleSidebar: "Selection panel", "View", k(NONE, Key::T);
    // A Mac has its own shortcut for it (Globe+F).
    FullScreen: "Full screen", "View", if cfg!(target_os = "macos") { None } else { k(NONE, Key::F11) };
    ToggleXray: "X-ray: pick through faces", "Edit", k(ALT, Key::Z);
    ToggleInline: "Edit subfiles in place", "Edit", k(NONE, Key::Tab);
    ToggleSnap: "Snapping", "Edit", k(SHIFT, Key::Tab);
    ShadeWireframe: "Wireframe", "View", None;
    ShadeSolid: "Solid", "View", None;
    ShadeSmooth: "Solid, smooth", "View", None;
    ShadeUnlit: "Unlit (flat colours)", "View", None;
    ToggleAllConds: "Show every conditional line", "View", k(SHIFT, Key::C);
    ToggleLighting: "Lighting", "View", None;
    ToggleSmooth: "Smooth shading", "View", None;
    ToggleContext: "Show the part around a subfile", "View", None;
    NextCopy: "Next copy of the subfile", "View", None;
    ZoomIn: "Zoom interface in", "View", k(CMD, Key::Plus);
    ZoomOut: "Zoom interface out", "View", k(CMD, Key::Minus);
    ZoomReset: "Reset interface zoom", "View", k(CMD, Key::Num0);

    ToggleDraw: "Draw: add lines and faces", "Geometry", k(NONE, Key::D);
    DrawPlaneFromSelection: "Draw on the selection's plane", "Geometry", None;
    Move: "Move", "Geometry", k(NONE, Key::G);
    Rotate: "Rotate", "Geometry", k(NONE, Key::R);
    Scale: "Scale", "Geometry", k(NONE, Key::S);
    GizmoMove: "Move gizmo", "Geometry", None;
    Extrude: "Extrude", "Geometry", k(NONE, Key::E);
    ExtrudeIndividual: "Extrude individual faces", "Geometry", k(ALT, Key::E);
    Bevel: "Bevel edges", "Geometry", k(CMD, Key::B);
    BevelVertices: "Bevel vertices", "Geometry", k(CMD_SHIFT, Key::B);
    SplitEdges: "Split edges", "Geometry", None;
    Subdivide: "Subdivide", "Geometry", None;
    SmoothVertices: "Smooth vertices", "Geometry", None;
    Flatten: "Flatten", "Geometry", None;
    MakeRound: "Make round", "Geometry", None;
    GizmoRotate: "Rotate gizmo", "Geometry", k(SHIFT, Key::R);
    GizmoScale: "Scale gizmo", "Geometry", None;
    SnapMenu: "Snap...", "Snap", k(SHIFT, Key::S);
    CursorToSelected: "Cursor to selected", "Snap", None;
    CursorToOrigin: "Cursor to world origin", "Snap", None;
    SelectionToCursor: "Selection to cursor", "Snap", None;
    OriginToCursor: "Origin to cursor", "Snap", None;
    NextOrientation: "Next orientation (Global, Local, Normal)", "Geometry", k(NONE, Key::Comma);
    AddMenu: "Add...", "Add", k(SHIFT, Key::A);
    AddVertex: "Vertex (helper)", "Add", None;
    AddLine: "Line", "Add", None;
    AddCond: "Conditional line", "Add", None;
    AddTriangle: "Triangle", "Add", None;
    AddQuad: "Quad", "Add", None;
    RemoveHelpers: "Remove helper vertices", "Add", None;
    MergeMenu: "Merge...", "Merge", k(NONE, Key::M);
    Merge: "Merge at first selected", "Merge", None;
    MergeLast: "Merge at last selected", "Merge", None;
    MergeAverage: "Merge at average", "Merge", k(SHIFT, Key::M);
    MergeNearestVertex: "Merge to nearest vertex", "Merge", None;
    MergeNearestEdge: "Merge to nearest edge", "Merge", None;
    MergeNearestEdgeSplit: "Merge to nearest edge and split it", "Merge", None;
    MergeNearestFace: "Merge to nearest face", "Merge", None;
    SnapToGrid: "Snap to grid", "Geometry", None;
    Flip: "Flip winding", "Geometry", k(NONE, Key::W);
    FlipEdge: "Flip the edge between triangles", "Geometry", k(ALT, Key::W);
    EdgesToConds: "Edge lines to conditional lines", "Geometry", None;
    CondsToEdges: "Conditional lines to edge lines", "Geometry", None;
    MirrorX: "Mirror X", "Geometry", None;
    MirrorY: "Mirror Y", "Geometry", None;
    MirrorZ: "Mirror Z", "Geometry", None;

    Edger: "Add missing edges (Edger)", "Tools", None;
    HeadLines: "Add missing conditional lines of a minifig head", "Tools", None;
    Unificator: "Merge close vertices (Unificator)", "Tools", None;
    Rectifier: "Join triangles into quads (Rectifier)", "Tools", None;
    Slice: "Slice along a plane", "Tools", None;
    Intersector: "Intersect selection", "Tools", None;
    Isecalc: "Edge lines where faces cross (Isecalc)", "Tools", None;
    FindTJunctions: "Find T-junctions", "Tools", None;
    FixTJunctions: "Fix T-junctions", "Tools", None;
    FixAllTJunctions: "Fix all T-junctions (also exact and hard edges)", "Tools", None;
    Ytruder: "Extrude edge lines (Ytruder)", "Tools", None;
    PathTruder: "Sweep profile along path (PathTruder)", "Tools", None;
    Lines2Pattern: "Fill outline with faces (Lines2Pattern)", "Tools", None;
    MeshReducer: "Reduce flat mesh", "Tools", None;
    SplitQuads: "Split quads into triangles", "Tools", None;
    InlineSubfile: "Inline subfile", "Tools", None;
    MakeSubfile: "Move selection to new subfile", "Tools", None;
    SymmetrySplit: "Split symmetric part into subpart (SymSplitter)", "Tools", None;
    Primgen: "Generate primitive file (Primgen)", "Tools", None;
    FindPrimitives: "Find primitives in the geometry", "Tools", None;
    Measure: "Measure selection", "Tools", k(NONE, Key::I);
    FixAll: "Fix all problems", "Tools", None;
    QuickFix: "Quick fix the problem at the cursor", "Tools", k(CMD, Key::Period);
    RoundAll: "Round all numbers", "Tools", None;
    RoundSelection: "Round the selection", "Tools", k(ALT, Key::C);

    ModeBuild: "Build mode", "Window", k(Modifiers { alt: true, ..Modifiers::COMMAND }, Key::Num1);
    ModeReview: "Review mode: the Parts Tracker's focus parts", "Window", k(Modifiers { alt: true, ..Modifiers::COMMAND }, Key::Num2);
    ResetLayout: "Reset layout", "Window", None;
    FocusText: "Go to text editor", "Window", k(CMD, Key::E);
    FocusView: "Go to 3D view", "Window", k(CMD_SHIFT, Key::R);

    Shortcuts: "Keyboard shortcuts", "Help", k(NONE, Key::F12);
    LdrawSpec: "LDraw file format specification", "Help", None;
    CheckUpdates: "Check for updates...", "Help", None;
    About: "About LDraw Part Studio", "Help", None;
}

/// Shortcuts the user changed: the action maps to its new shortcut, or to
/// `None` when they removed it. Everything else keeps the default.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Keymap {
    pub overrides: BTreeMap<Action, Option<Binding>>,
}

/// A shortcut in a form that serialises cleanly, like `"Ctrl+Shift+S"`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Binding(pub String);

impl Binding {
    pub fn from_shortcut(s: KeyboardShortcut) -> Binding {
        Binding(shortcut_text(s))
    }

    pub fn to_shortcut(&self) -> Option<KeyboardShortcut> {
        let mut m = Modifiers::NONE;
        let mut key = None;
        for part in self.0.split('+') {
            match part.trim() {
                "Ctrl" | "Cmd" => m |= Modifiers::COMMAND,
                "Shift" => m |= Modifiers::SHIFT,
                "Alt" | "Option" => m |= Modifiers::ALT,
                k => key = Key::from_name(k),
            }
        }
        key.map(|k| KeyboardShortcut::new(m, k))
    }
}

/// A shortcut as text, like `Ctrl+Shift+S` (`Cmd+Shift+S` on a Mac).
pub fn shortcut_text(s: KeyboardShortcut) -> String {
    let mac = cfg!(target_os = "macos");
    let mut out = String::new();
    if s.modifiers.command || s.modifiers.ctrl {
        out.push_str(if mac { "Cmd+" } else { "Ctrl+" });
    }
    if s.modifiers.alt {
        out.push_str(if mac { "Option+" } else { "Alt+" });
    }
    if s.modifiers.shift {
        out.push_str("Shift+");
    }
    out.push_str(s.logical_key.name());
    out
}

impl Keymap {
    pub fn shortcut(&self, a: Action) -> Option<KeyboardShortcut> {
        match self.overrides.get(&a) {
            Some(b) => b.as_ref().and_then(|b| b.to_shortcut()),
            None => a.default_shortcut(),
        }
    }

    pub fn text(&self, a: Action) -> String {
        self.shortcut(a).map(shortcut_text).unwrap_or_default()
    }

    pub fn set(&mut self, a: Action, s: Option<KeyboardShortcut>) {
        if s == a.default_shortcut() {
            self.overrides.remove(&a);
        } else {
            self.overrides.insert(a, s.map(Binding::from_shortcut));
        }
    }

    /// Other actions already using a shortcut.
    pub fn conflicts(&self, a: Action, s: KeyboardShortcut) -> Vec<Action> {
        Action::ALL.iter().copied().filter(|&b| b != a && self.shortcut(b) == Some(s)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binding_round_trip() {
        for a in Action::ALL {
            if let Some(s) = a.default_shortcut() {
                let b = Binding::from_shortcut(s);
                assert_eq!(b.to_shortcut(), Some(s), "{a:?} {}", b.0);
            }
        }
    }

    #[test]
    fn defaults_have_no_conflicts() {
        let km = Keymap::default();
        for &a in Action::ALL {
            if let Some(s) = km.shortcut(a) {
                assert!(km.conflicts(a, s).is_empty(), "{a:?} clashes with {:?}", km.conflicts(a, s));
            }
        }
    }

    #[test]
    fn override_and_reset() {
        let mut km = Keymap::default();
        km.set(Action::Save, None);
        assert_eq!(km.shortcut(Action::Save), None);
        km.set(Action::Save, Action::Save.default_shortcut());
        assert!(km.overrides.is_empty());
    }

    #[test]
    fn review_mode_keeps_looking_and_drops_editing() {
        for a in [Action::Move, Action::ToggleDraw, Action::Extrude, Action::AddQuad, Action::Merge, Action::Edger, Action::FixAll]
            .into_iter()
            .chain([Action::Delete, Action::Paste, Action::Undo, Action::SelectionToCursor, Action::New, Action::GizmoMove])
        {
            assert!(a.edits(), "{a:?} should be off in Review");
        }
        for a in [Action::Copy, Action::FindText, Action::SelectAll, Action::FrameAll, Action::ToggleEdges, Action::Measure]
            .into_iter()
            .chain([Action::FindTJunctions, Action::Open, Action::Save, Action::ModeBuild, Action::ModePrimitives, Action::Hide])
        {
            assert!(!a.edits(), "{a:?} should stay on in Review");
        }
    }
}
