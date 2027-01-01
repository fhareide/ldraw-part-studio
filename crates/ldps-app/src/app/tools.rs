//! Editing in 3D: selection, grab/move, transforms and polygon tools.
//!
//! Nothing here changes geometry directly. Every operation produces text
//! edits through `ldps_core::edit`, so the text stays the source of truth and
//! every change is one undo step.

use super::App;
use super::occlude::{self, Occluder, lerp};
use super::xform::{self, Handle, Lock, Orient, Xform, affine_about, scale_matrix};
use crate::viewport::{ScreenLine, ViewResult, project, ray};
use eframe::egui;
use egui::{Color32, Pos2, Stroke};
use glam::{DMat3, DVec3};
use ldps_core::edit::{
    Axis, centre, delete_lines, flip_winding, map_vertices, snap_value, transform_lines, with_inverts,
    transform_lines_adjacent, transform_vertex, transform_vertices, vertex_users,
};
use ldps_core::mesh::Affine;
use ldps_core::mesh::ray_triangle;
use ldps_core::model::{Colour, Kind, Line, SubfileRef, TextEdit, Vertex};
use ldps_core::tools::newly_collapsed;
use ldps_core::{Dec, Document};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// The selection colour in 3D: Blender's orange, clear on yellow parts too.
pub(crate) const SELECTED: Color32 = Color32::from_rgb(255, 140, 20);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EditMode {
    Primitives,
    Vertices,
    /// Sides of faces and lines; picking one selects its two vertices.
    Edges,
}

/// What a click or box picks when selecting lines: edge lines, conditional
/// lines, faces (triangles and quads), subfile references, or any mix.
pub const T_LINES: u8 = 1;
pub const T_CONDS: u8 = 2;
pub const T_FACES: u8 = 4;
pub const T_REFS: u8 = 8;
pub const ALL_TYPES: u8 = T_LINES | T_CONDS | T_FACES | T_REFS;

/// Which select type a line belongs to (0 for comments and the like).
pub fn type_mask(k: &Kind) -> u8 {
    match k {
        Kind::Line(_) => T_LINES,
        Kind::Cond(_) => T_CONDS,
        Kind::Tri(_) | Kind::Quad(_) => T_FACES,
        Kind::Ref(_) => T_REFS,
        _ => 0,
    }
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Selection {
    /// Selected lines (from the text cursor or a pick in 3D).
    pub lines: BTreeSet<usize>,
    /// Selected vertices, in the order they were picked.
    pub verts: Vec<Vertex>,
    /// Faces and lines inside subfiles.
    pub inner: super::inner::Inner,
}

impl Selection {
    pub fn toggle_vert(&mut self, v: Vertex) {
        match self.verts.iter().position(|x| *x == v) {
            Some(i) => {
                self.verts.remove(i);
            }
            None => self.verts.push(v),
        }
    }
}

/// Where these lines are after `edits`, without the deleted ones.
pub(super) fn lines_after(lines: &BTreeSet<usize>, edits: &[TextEdit]) -> BTreeSet<usize> {
    let gone: BTreeSet<usize> = edits.iter().filter(|e| e.insert.is_empty()).map(|e| e.line).collect();
    lines.iter().filter(|i| !gone.contains(i)).map(|&i| i - gone.range(..i).count()).collect()
}

/// What cleaning up collapsed lines did, for the end of a status.
fn tidied(edits: &[TextEdit]) -> String {
    let gone = edits.iter().filter(|e| e.insert.is_empty()).count();
    let mut s = String::new();
    if gone > 0 {
        s += &format!("; {gone} collapsed line(s) removed");
    }
    if edits.len() > gone {
        s += &format!("; {} quad(s) made triangles", edits.len() - gone);
    }
    s
}

/// The colours these lines use and how many use each, by number. Without 24
/// (nearly every edge line) and direct colours, which are not in the table.
pub(super) fn colours_used<'a>(lines: impl Iterator<Item = &'a Line>) -> Vec<(u32, usize)> {
    let mut used: BTreeMap<u32, usize> = BTreeMap::new();
    for l in lines.filter(|l| l.kind.is_geometry()) {
        if let Some(Colour::Code(c)) = l.colour.filter(|c| *c != Colour::EDGE) {
            *used.entry(c).or_default() += 1;
        }
    }
    used.into_iter().collect()
}

pub(super) enum Target {
    Verts(HashSet<Vertex>),
    Lines(BTreeSet<usize>),
}

pub struct Grab {
    base_text: String,
    base_doc: Document,
    target: Target,
    centre: DVec3,
    start: Pos2,
    pub kind: Xform,
    pub lock: Option<Lock>,
    /// Local and Normal axes for what was selected when it started.
    local: DMat3,
    normal: DMat3,
    /// The transform shown now, and how far it went along the locked axis
    /// (LDU moved, degrees, or the factor), for the guide's steps.
    pub xf: Affine,
    amount: f64,
    /// Turned so far (radians) and the pointer's last angle round the centre.
    turned: f64,
    last_angle: Option<f64>,
    /// Started by dragging a gizmo handle: letting go finishes it.
    by_drag: bool,
    /// Work it out again on the next frame (the lock or kind changed).
    dirty: bool,
    /// A number typed while it runs: LDU, degrees or a factor, exactly.
    typed: String,
    /// Extruding: what is pulled out (the move is the offset), and the new
    /// vertices it made last, to select when it is done.
    extrude: Option<Extrude>,
    extrude_moved: Vec<Vertex>,
    /// What R and S turn and scale about: the selection's middle, or the 3D
    /// cursor when that is the pivot.
    pivot: DVec3,
    /// What the move can snap to, and what it snapped to last.
    snap: super::snap::SnapTargets,
    pub(super) snapped: Option<super::snap::Hit>,
}

/// What an extrude pulls out.
#[derive(Clone)]
pub(super) enum Extrude {
    /// Groups of face lines, each with its normal; one group for a region,
    /// one per face for individual faces (each moves along its own normal).
    Faces { groups: Vec<(Vec<usize>, DVec3)>, individual: bool },
    /// Edges into quads; `facing` orients quads on edges with no face.
    Edges { edges: Vec<(Vertex, Vertex)>, facing: DVec3 },
}

impl Grab {
    fn basis(&self, o: Orient) -> DMat3 {
        match o {
            Orient::Global => DMat3::IDENTITY,
            Orient::Local => self.local,
            Orient::Normal => self.normal,
        }
    }
}

pub struct ToolState {
    pub mode: EditMode,
    /// In line mode: which kinds of line can be picked.
    pub types: u8,
    pub grid: f64,
    pub grab: Option<Grab>,
    /// The gizmo shown on the selection (none: hidden), the orientation it
    /// and the axis locks use, and the handle under the pointer.
    pub gizmo: Option<Xform>,
    pub orient: Orient,
    hot: Option<Handle>,
    /// Draw: adding geometry with clicks and drags.
    pub draw: super::draw::DrawState,
    box_start: Option<Pos2>,
    /// Where the mouse last was over the 3D view, and the view itself, so a
    /// Move started from the keyboard or a menu knows where to begin.
    pub last_pointer: Option<Pos2>,
    pub view_rect: Option<egui::Rect>,
    /// From settings: how close (in pixels) a click must be to pick.
    pub pick_radius: f32,
    pub marker_size: f32,
    pub move_by: [f64; 3],
    pub rotate_axis: Axis,
    pub rotate_deg: f64,
    pub scale_by: f64,
    /// Moving lines also moves what touches them: other lines' vertices on the
    /// same points (edges, conditional lines, neighbouring faces).
    pub move_adjacent: bool,
    /// Which of X, Y and Z Round the selection works on.
    pub round_axes: [bool; 3],
    /// Decimals for the coordinates when rounding from the text bar, in place
    /// of those in the settings. Not saved.
    pub round_places: Option<u32>,
    /// A click to handle on the next frame, after switching files: the
    /// point clicked (in the scene, as the view places the mesh), so it
    /// lands on the same spot however the view moved or the bar above it
    /// came and went; and Ctrl and Shift.
    pub pending_click: Option<(DVec3, bool, bool)>,
    /// Vertex positions of the current document, cached per version.
    verts_cache: (u64, Vec<Vertex>),
    /// The edges of the current document: every side of a face, every line.
    edges_cache: (u64, Vec<(Vertex, Vertex)>),
    /// Vertices drawn by subfiles this file references (library files and
    /// primitives too), with the line that references them: they can be
    /// picked to measure or build from, but not moved.
    sub_verts_cache: (u64, Vec<(Vertex, u32)>),
    pub panel: super::selection_ui::SelectionPanel,
    pub inner: super::inner::InnerCache,
    /// Blender's select tools: loops, similar, by trait.
    pub select: super::select::SelectState,
    /// Bevel under way, and the last one for its box.
    pub bevel: super::modeling::BevelState,
    /// The Shift+A menu, open at this point.
    pub add_menu: Option<Pos2>,
    /// The Shift+S snap menu, open at this point.
    pub snap_menu: Option<Pos2>,
    /// Where the Merge menu (M) is open.
    pub merge_menu: Option<Pos2>,
    /// The last item added, for its box.
    pub add_last: Option<super::add::LastAdd>,
    /// Where the vertex dots go on screen (own, subfile, other copies), for
    /// a view and a version of the file: worked out again only when either
    /// changes, not on every frame the mouse moves.
    dots_cache: Option<(u64, [Vec<Pos2>; 3])>,
    /// The colour new faces get (Colours panel, clicked with nothing selected).
    pub new_colour: u32,
}

impl ToolState {
    /// Whether line mode picks exactly this one type.
    pub fn selects(&self, t: u8) -> bool {
        self.mode == EditMode::Primitives && self.types == t
    }

    /// Pick only this type of line (Shift adds it to the others instead).
    pub fn select_only(&mut self, t: u8) {
        self.mode = EditMode::Primitives;
        self.types = t;
    }

    pub fn toggle_type(&mut self, t: u8) {
        if self.mode != EditMode::Primitives {
            self.mode = EditMode::Primitives;
            self.types = t;
            return;
        }
        let n = self.types ^ t;
        self.types = if n == 0 { t } else { n };
    }
}

impl Default for ToolState {
    fn default() -> Self {
        ToolState {
            mode: EditMode::Primitives,
            edges_cache: (u64::MAX, vec![]),
            types: ALL_TYPES,
            pending_click: None,
            sub_verts_cache: (u64::MAX, Vec::new()),
            panel: Default::default(),
            inner: Default::default(),
            grid: 1.0,
            grab: None,
            gizmo: Some(Xform::Move),
            orient: Orient::Global,
            hot: None,
            draw: Default::default(),
            box_start: None,
            last_pointer: None,
            view_rect: None,
            pick_radius: 8.0,
            marker_size: 4.0,
            move_by: [0.0; 3],
            rotate_axis: Axis::Y,
            rotate_deg: 90.0,
            scale_by: 1.0,
            move_adjacent: true,
            round_axes: [true; 3],
            round_places: None,
            verts_cache: (u64::MAX, vec![]),
            select: Default::default(),
            bevel: Default::default(),
            add_menu: None,
            dots_cache: None,
            snap_menu: None,
            merge_menu: None,
            add_last: None,
            new_colour: 16,
        }
    }
}

impl App {
    pub(super) fn vertices(&mut self) -> &[Vertex] {
        if self.tools.verts_cache.0 != self.version {
            let hidden = &self.hidden_idx;
            let set: rustc_hash::FxHashSet<Vertex> =
                self.doc.lines.iter().enumerate().filter(|(i, _)| !hidden.contains(i)).flat_map(|(_, l)| l.kind.vertices().iter().copied()).collect();
            let mut v: Vec<([f64; 3], Vertex)> = set.into_iter().map(|x| (x.f(), x)).collect();
            v.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
            self.tools.verts_cache = (self.version, v.into_iter().map(|(_, x)| x).collect());
        }
        &self.tools.verts_cache.1
    }

    /// Every edge of this file, once: the sides of its triangles and quads,
    /// its edge lines and the drawn part of its conditional lines.
    pub(super) fn mesh_edges(&mut self) -> &[(Vertex, Vertex)] {
        if self.tools.edges_cache.0 != self.version {
            let mut seen: rustc_hash::FxHashSet<(Vertex, Vertex)> = Default::default();
            let mut out = vec![];
            for (i, l) in self.doc.lines.iter().enumerate() {
                if self.hidden_idx.contains(&i) {
                    continue;
                }
                let v = l.kind.vertices();
                let n = match &l.kind {
                    Kind::Tri(_) | Kind::Quad(_) => v.len(),
                    Kind::Line(_) | Kind::Cond(_) => 1,
                    _ => continue,
                };
                for i in 0..n {
                    let (a, b) = (v[i], v[(i + 1) % v.len()]);
                    // Both ways round count once; the key is ordered later.
                    if a != b && !seen.contains(&(b, a)) && seen.insert((a, b)) {
                        out.push((a, b));
                    }
                }
            }
            for e in &mut out {
                if e.0.f() > e.1.f() {
                    *e = (e.1, e.0);
                }
            }
            self.tools.edges_cache = (self.version, out);
        }
        &self.tools.edges_cache.1
    }

    /// The edges whose both vertices are selected.
    fn selected_edges(&mut self) -> Vec<(Vertex, Vertex)> {
        let set: HashSet<Vertex> = self.sel.verts.iter().copied().collect();
        self.mesh_edges().iter().copied().filter(|(a, b)| set.contains(a) && set.contains(b)).collect()
    }

    /// Vertices drawn by the subfiles this file references, rounded to the
    /// building decimals, without the file's own vertices: also those the
    /// file has with the final decimals only.
    pub(super) fn sub_vertices(&mut self) -> &[(Vertex, u32)] {
        if self.tools.sub_verts_cache.0 != self.version {
            let places = self.building().coords;
            let own: HashSet<Vertex> = self.vertices().iter().copied().collect();
            let is_ref = |s: u32| matches!(self.doc.lines.get(s as usize).map(|l| &l.kind), Some(Kind::Ref(_)));
            let d = |x: f64| Dec::from_f64(x, places).unwrap_or(Dec::ZERO);
            let last = self.config.precision.coords;
            let mut seen = HashSet::new();
            let mut out = Vec::new();
            let pts = self
                .mesh
                .tris
                .iter()
                .flat_map(|t| t.p.map(|p| (p, t.source)))
                .chain(self.mesh.lines.iter().flat_map(|l| l.p.map(|p| (p, l.source))))
                .chain(self.mesh.conds.iter().flat_map(|c| [(c.p[0], c.source), (c.p[1], c.source)]));
            for (p, src) in pts {
                if src == ldps_core::mesh::CONTEXT || !is_ref(src) {
                    continue;
                }
                let v = Vertex::new(d(p[0]), d(p[1]), d(p[2]));
                let rounded = Vertex::new(v.x.round(last), v.y.round(last), v.z.round(last));
                if !own.contains(&v) && !own.contains(&rounded) && seen.insert(rounded) {
                    out.push((v, src));
                }
            }
            self.tools.sub_verts_cache = (self.version, out);
        }
        &self.tools.sub_verts_cache.1
    }

    /// Whether a vertex is the file's own (it can be moved), not one drawn by a subfile.
    /// The file's helper vertices (`0 !LPE VERTEX`).
    pub(super) fn helper_vertices(&self) -> Vec<Vertex> {
        self.doc
            .lines
            .iter()
            .filter_map(|l| match l.kind {
                Kind::Helper([v]) => Some(v),
                _ => None,
            })
            .collect()
    }

    pub(super) fn is_own_vertex(&mut self, v: &Vertex) -> bool {
        self.vertices().contains(v)
    }

    /// Lines the current selection acts on: selected lines, plus (in vertex
    /// mode) every line that uses a selected vertex.
    pub(super) fn target_lines(&self) -> BTreeSet<usize> {
        let mut lines = self.sel.lines.clone();
        if !self.sel.verts.is_empty() {
            let set: HashSet<&Vertex> = self.sel.verts.iter().collect();
            for (i, l) in self.doc.lines.iter().enumerate() {
                if l.kind.vertices().iter().any(|v| set.contains(v)) {
                    lines.insert(i);
                }
            }
        }
        lines.retain(|&i| self.doc.lines.get(i).is_some_and(|l| l.kind.is_geometry()));
        lines
    }

    pub(super) fn target(&self) -> Option<Target> {
        if !self.sel.verts.is_empty() {
            Some(Target::Verts(self.sel.verts.iter().copied().collect()))
        } else {
            let lines: BTreeSet<usize> =
                self.sel.lines.iter().copied().filter(|&i| self.doc.lines.get(i).is_some_and(|l| l.kind.is_geometry())).collect();
            (!lines.is_empty()).then_some(Target::Lines(lines))
        }
    }

    pub(super) fn target_points(&self, t: &Target) -> Vec<[f64; 3]> {
        match t {
            Target::Verts(v) => v.iter().map(|v| v.f()).collect(),
            Target::Lines(lines) => lines
                .iter()
                .filter_map(|&i| self.doc.lines.get(i))
                .flat_map(|l| match &l.kind {
                    Kind::Ref(r) => vec![r.pos.f()],
                    k => k.vertices().iter().map(|v| v.f()).collect(),
                })
                .collect(),
        }
    }

    pub(super) fn edits_for(&self, doc: &Document, t: &Target, xf: &Affine) -> Vec<TextEdit> {
        let p = self.building();
        match t {
            Target::Verts(v) => transform_vertices(doc, v, xf, p).0,
            Target::Lines(l) if self.tools.move_adjacent => transform_lines_adjacent(doc, l, xf, p),
            Target::Lines(l) => transform_lines(doc, l, xf, p),
        }
    }

    /// Apply a transform to the selection as one undo step.
    pub(super) fn apply_transform(&mut self, label: &str, make: impl FnOnce([f64; 3]) -> Affine) {
        let Some(t) = self.target() else {
            self.status = "Select vertices or lines first".into();
            return;
        };
        let Some(c) = centre(self.target_points(&t)) else { return };
        let xf = make(self.pivot_or(c));
        let edits = self.edits_for(&self.doc, &t, &xf);
        let before = self.sel.verts.clone();
        let tidied = self.commit_moved(&edits, label);
        let places = self.building().coords;
        self.follow_verts(before.iter().map(|v| transform_vertex(v, &xf, places)).collect(), &tidied);
    }

    /// Commit edits that move vertices. Faces and lines that collapse because
    /// of it are cleaned up in the same undo step. Returns what to add to the
    /// status about that (empty when nothing collapsed).
    pub(super) fn commit_moved(&mut self, edits: &[TextEdit], label: &str) -> String {
        let mut doc = self.doc.clone();
        doc.apply(edits);
        let tidy = newly_collapsed(&self.doc, &doc);
        if tidy.is_empty() {
            self.commit_edits(edits, label);
            return String::new();
        }
        doc.apply(&tidy);
        let (version, lines) = (self.version, self.sel.lines.clone());
        self.commit(doc.to_text(), label);
        if self.version == version {
            return String::new();
        }
        self.sel.lines = lines_after(&lines, &tidy);
        self.status = format!("{label}: {} line(s) changed", edits.len());
        tidied(&tidy)
    }

    /// The same for a move that was shown while dragging, when it ends: the
    /// text is already changed, and its undo step recorded.
    pub(super) fn tidy_moved(&mut self, base: &Document) -> String {
        let tidy = newly_collapsed(base, &self.doc);
        if tidy.is_empty() {
            return String::new();
        }
        let mut doc = self.doc.clone();
        doc.apply(&tidy);
        self.text = doc.to_text();
        self.last_text = self.text.clone();
        let lines = lines_after(&self.sel.lines, &tidy);
        self.rebuild_from(doc, false);
        self.sel.lines = lines;
        tidied(&tidy)
    }

    /// Select the vertices in their new places, and say what collapsed.
    pub(super) fn follow_verts(&mut self, verts: Vec<Vertex>, tidied: &str) {
        self.sel.verts = verts;
        if !tidied.is_empty() {
            self.drop_gone_verts();
            self.status += tidied;
        }
    }

    /// Drop selected vertices that no line uses any more, and repeats.
    pub(super) fn drop_gone_verts(&mut self) {
        let mut there: HashSet<Vertex> = self.vertices().iter().copied().collect();
        there.extend(self.sub_vertices().iter().map(|(v, _)| *v));
        self.sel.verts.retain(|v| there.remove(v));
    }

    pub(super) fn commit_edits(&mut self, edits: &[TextEdit], label: &str) {
        if edits.is_empty() {
            self.status = format!("{label}: nothing to change");
            return;
        }
        let mut doc = self.doc.clone();
        doc.apply(edits);
        let before = self.version;
        // Edits of whole lines need no parsing again; anything else does.
        if edits.iter().all(|e| e.insert.iter().all(|l| !l.contains(['\n', '\r']))) {
            self.commit_doc(doc, label);
        } else {
            self.commit(doc.to_text(), label);
        }
        if self.version != before {
            self.status = format!("{label}: {} line(s) changed", edits.len());
        }
    }

    pub(super) fn delete_selection(&mut self) {
        let mut lines = with_inverts(&self.doc, &self.target_lines());
        // Helper vertices are not geometry, but go with their point.
        lines.extend((0..self.doc.lines.len()).filter(|i| match &self.doc.lines[*i].kind {
            Kind::Helper([v]) => self.sel.lines.contains(i) || self.sel.verts.contains(v),
            _ => false,
        }));
        self.commit_edits(&delete_lines(&lines), "Delete");
        self.sel = Selection::default();
    }

    pub(super) fn flip_selection(&mut self) {
        let lines = self.target_lines();
        let base = self.base_dir();
        let flat = |r: &SubfileRef| ldps_core::refcheck::flipped_flat(r, self.library.as_deref(), base.as_deref());
        let edits = flip_winding(&self.doc, &lines, flat);
        self.commit_edits(&edits, "Flip winding");
    }

    pub(super) fn snap_selection(&mut self) {
        let grid = self.tools.grid;
        let places = self.building().coords;
        let set: HashSet<Vertex> = match self.target() {
            Some(Target::Verts(v)) => v,
            Some(Target::Lines(l)) => l.iter().flat_map(|&i| self.doc.lines[i].kind.vertices().to_vec()).collect(),
            None => return,
        };
        let snap = |v: &Vertex| {
            let f = v.f();
            Vertex::new(snap_value(f[0], grid, places), snap_value(f[1], grid, places), snap_value(f[2], grid, places))
        };
        let edits = map_vertices(&self.doc, |v| set.contains(v).then(|| snap(v)));
        let before = self.sel.verts.clone();
        let tidied = self.commit_moved(&edits, "Snap to grid");
        self.follow_verts(before.iter().map(snap).collect(), &tidied);
    }

    pub(super) fn set_vertex(&mut self, to: [f64; 3]) {
        let Some(&from) = self.sel.verts.first() else { return };
        if !self.is_own_vertex(&from) {
            self.status = "That vertex belongs to a subfile: it can be measured and built from, not moved".into();
            return;
        }
        let places = self.building().coords;
        let d = |x: f64| Dec::from_f64(x, places).unwrap_or(Dec::ZERO);
        let new = Vertex::new(d(to[0]), d(to[1]), d(to[2]));
        let edits = map_vertices(&self.doc, |v| (*v == from).then_some(new));
        let before = self.version;
        let tidied = self.commit_moved(&edits, "Set vertex");
        // The old point is gone, and the selection with it; a refused edit
        // leaves both.
        if self.version != before {
            self.follow_verts(vec![new], &tidied);
        }
    }

    fn start_grab(&mut self, pos: Pos2, kind: Xform, lock: Option<Lock>, by_drag: bool) {
        let Some(t) = self.target() else {
            self.status = format!("{}: select vertices or lines first", kind.label());
            return;
        };
        let Some(c) = centre(self.target_points(&t)) else { return };
        let (local, normal) = (self.orient_basis(Orient::Local), self.orient_basis(Orient::Normal));
        let lines = match &t {
            Target::Lines(l) => Some(l.clone()),
            Target::Verts(_) => None,
        };
        let snap = self.snap_targets(&self.target_points(&t), lines.as_ref());
        self.tools.grab = Some(Grab {
            base_text: self.text.clone(),
            base_doc: self.doc.clone(),
            target: t,
            centre: DVec3::from(c),
            start: pos,
            kind,
            lock,
            local,
            normal,
            xf: Affine::IDENTITY,
            amount: 0.0,
            turned: 0.0,
            last_angle: None,
            by_drag,
            dirty: true,
            typed: String::new(),
            extrude: None,
            extrude_moved: vec![],
            pivot: DVec3::from(self.pivot_or(c)),
            snap,
            snapped: None,
        });
        self.status = if by_drag {
            format!("{}: Ctrl flips snapping, Shift finer, Esc or right-click cancels", kind.label())
        } else {
            format!(
                "{}: X/Y/Z lock an axis (again: {}), Shift+X/Y/Z a plane, G/R/S switch, Ctrl flips snapping, Shift finer; click or Enter keeps, Esc cancels",
                kind.label(),
                self.second_orient().label()
            )
        };
    }

    /// What a second press of an axis key locks to.
    fn second_orient(&self) -> Orient {
        if self.tools.orient == Orient::Global { Orient::Normal } else { self.tools.orient }
    }

    /// Point under the mouse on the line through `c` along `d` (the closest
    /// to the mouse ray).
    fn line_point(c: DVec3, d: DVec3, v: &ViewResult, pos: Pos2) -> Option<DVec3> {
        let (o, r) = ray(&v.view_proj, v.rect, pos);
        let w = c - o;
        let b = d.dot(r);
        let den = 1.0 - b * b;
        (den > 1e-9).then(|| c + d * ((b * r.dot(w) - d.dot(w)) / den))
    }

    /// Point under the mouse on the plane through `c` across `n`.
    fn plane_point(c: DVec3, n: DVec3, v: &ViewResult, pos: Pos2) -> Option<DVec3> {
        let (o, d) = ray(&v.view_proj, v.rect, pos);
        let den = d.dot(n);
        (den.abs() > 1e-9).then(|| o + d * ((c - o).dot(n) / den))
    }

    fn update_grab(&mut self, v: &ViewResult, pos: Pos2, free: bool, fine: bool) {
        let Some(mut g) = self.tools.grab.take() else { return };
        let increment = self.settings.snap_to.increment;
        // By hand, only as fine as the finished part: more would be chance.
        let k = 10f64.powi(self.config.precision.coords.max(4) as i32);
        let few = |x: f64| (x * k).round() / k;
        let snap = |x: f64, step: f64| few(if free || !increment || step <= 0.0 { x } else { (x / step).round() * step });
        let c = if g.kind == Xform::Move { g.centre } else { g.pivot };
        let grid = if fine { self.tools.grid / 10.0 } else { self.tools.grid };
        let angle = |p: Pos2, cs: Pos2| ((p.y - cs.y) as f64).atan2((p.x - cs.x) as f64);
        let cs = project(&v.view_proj, v.rect, c.to_array());
        let typed = g.typed.parse::<f64>().ok();
        // A vertex, edge or face under the pointer: the move takes the chosen
        // point of what moves onto it, along the locked axis or plane.
        let to = self.settings.snap_to;
        g.snapped = None;
        let places = self.building().coords as usize;
        let shown_move = |d: DVec3| d.to_array().map(|x| super::selection_ui::plain(x, places)).join(" ");
        let element = (g.kind == Xform::Move && !free && typed.is_none() && (to.vertex || to.edge || to.face))
            .then(|| g.snap.find(to, v, pos, self.tools.pick_radius + 2.0))
            .flatten()
            .and_then(|hit| g.snap.source(self.settings.snap_with, hit.point()).map(|s| (hit, hit.point() - s)));
        let made: Option<(Affine, f64, String)> = match g.kind {
            Xform::Move if element.is_some() => {
                let (hit, mut d) = element.unwrap();
                g.snapped = Some(hit);
                let mut along = 0.0;
                match g.lock {
                    Some(Lock::Axis(k, o)) => {
                        let a = g.basis(o).col(k);
                        along = d.dot(a);
                        d = a * along;
                    }
                    Some(Lock::Plane(k, o)) => {
                        let n = g.basis(o).col(k);
                        d -= n * d.dot(n);
                    }
                    None => {}
                }
                Some((Affine::translation(d.to_array()), along, format!("Move {} (snapped)", shown_move(d))))
            }
            Xform::Move => {
                // A typed distance goes along the locked axis (X when none is).
                let along = |k: usize, o: Orient| typed.map(|n| (g.basis(o).col(k) * n, n));
                let moved = match g.lock {
                    _ if typed.is_some() && !matches!(g.lock, Some(Lock::Plane(..))) => match g.lock {
                        Some(Lock::Axis(k, o)) => along(k, o),
                        _ => along(0, Orient::Global),
                    },
                    Some(Lock::Axis(k, o)) => {
                        let d = g.basis(o).col(k);
                        match (Self::line_point(c, d, v, g.start), Self::line_point(c, d, v, pos)) {
                            (Some(a), Some(b)) => {
                                let s = snap((b - a).dot(d), grid);
                                Some((d * s, s))
                            }
                            _ => None,
                        }
                    }
                    Some(Lock::Plane(k, o)) => {
                        let m = g.basis(o);
                        match (Self::plane_point(c, m.col(k), v, g.start), Self::plane_point(c, m.col(k), v, pos)) {
                            (Some(a), Some(b)) => {
                                let w = b - a;
                                Some(((0..3).filter(|&j| j != k).map(|j| m.col(j) * snap(w.dot(m.col(j)), grid)).sum(), 0.0))
                            }
                            _ => None,
                        }
                    }
                    None => match (Self::plane_point(c, v.forward, v, g.start), Self::plane_point(c, v.forward, v, pos)) {
                        (Some(a), Some(b)) => {
                            let w = b - a;
                            Some((DVec3::new(snap(w.x, grid), snap(w.y, grid), snap(w.z, grid)), 0.0))
                        }
                        _ => None,
                    },
                };
                moved.map(|(d, s)| (Affine::translation(d.to_array()), s, format!("Move {}", shown_move(d))))
            }
            Xform::Rotate => cs.map(|cs| {
                let axis = match g.lock {
                    Some(l) => g.basis(l.orient()).col(l.axis()),
                    None => -v.forward,
                };
                let now = angle(pos, cs);
                let last = g.last_angle.unwrap_or_else(|| angle(g.start, cs));
                let mut d = now - last;
                d -= std::f64::consts::TAU * (d / std::f64::consts::TAU).round();
                g.turned += d;
                g.last_angle = Some(now);
                // The screen's y runs down: a turn on screen is the other way
                // round an axis that points at the camera.
                let sign = if axis.dot(v.forward) < 0.0 { -1.0 } else { 1.0 };
                let deg = typed.unwrap_or_else(|| snap(g.turned.to_degrees() * sign, if fine { 1.0 } else { 15.0 }));
                (affine_about(DMat3::from_axis_angle(axis.normalize(), deg.to_radians()), c), deg, format!("Rotate {deg:.2}°"))
            }),
            Xform::Scale => cs.map(|cs| {
                // How far along the line from the middle to where the drag
                // began: towards the middle shrinks to 0 (flat, or all on a
                // line with an axis lock) and stays there past it, rather than
                // growing again. A typed number can still be negative.
                let (d0, d) = (g.start - cs, pos - cs);
                let f = (d.dot(d0) as f64 / (d0.length_sq() as f64).max(1.0)).max(0.0);
                let step = if fine { 0.01 } else { 0.1 };
                let f = typed.unwrap_or_else(|| snap(f, step));
                let lock = g.lock.map(|l| (g.basis(l.orient()).col(l.axis()), matches!(l, Lock::Plane(..))));
                (affine_about(scale_matrix(f, lock), c), f, format!("Scale {f:.3}"))
            }),
        };
        if let Some((xf, amount, label)) = made
            && (g.dirty || xf.0 != g.xf.0)
        {
            let edits = match &g.extrude {
                None => self.edits_for(&g.base_doc, &g.target, &xf),
                Some(ex) => {
                    let d = DVec3::from(xf.apply([0.0; 3]));
                    let places = self.building().coords;
                    let along = |n: DVec3| if matches!(g.lock, Some(Lock::Axis(..))) { amount } else { d.dot(n) };
                    let r = match ex {
                        Extrude::Faces { groups, individual: false } => {
                            let lines = groups.iter().flat_map(|(l, _)| l.clone()).collect();
                            ldps_core::meshops::extrude_faces(&g.base_doc, &[(lines, d.to_array())], places)
                        }
                        Extrude::Faces { groups, individual: true } => {
                            let gs: Vec<(Vec<usize>, [f64; 3])> = groups.iter().map(|(l, n)| (l.clone(), (*n * along(*n)).to_array())).collect();
                            ldps_core::meshops::extrude_faces(&g.base_doc, &gs, places)
                        }
                        Extrude::Edges { edges, facing } => {
                            let colour = self.tools.new_colour.to_string();
                            ldps_core::meshops::extrude_edges(&g.base_doc, edges, d.to_array(), facing.to_array(), &colour, places)
                        }
                    };
                    g.extrude_moved = r.moved;
                    r.edits
                }
            };
            let mut doc = g.base_doc.clone();
            doc.apply(&edits);
            self.text = doc.to_text();
            let whole_lines = edits.iter().all(|e| e.insert.iter().all(|l| !l.contains(['\n', '\r'])));
            g.xf = xf;
            g.amount = amount;
            g.dirty = false;
            let typed = if g.typed.is_empty() { String::new() } else { format!("  [{}]", g.typed) };
            self.status = match g.lock {
                Some(l) => format!("{label}{typed}  {}", l.describe()),
                None => format!("{label}{typed}"),
            };
            // Rebuild with the move in place, so the selection is kept (the
            // checks wait for the end of the move).
            self.tools.grab = Some(g);
            if whole_lines {
                self.rebuild_from(doc, false);
            } else {
                self.rebuild_with_checks_later();
            }
            return;
        }
        self.tools.grab = Some(g);
    }

    pub(super) fn finish_grab(&mut self, keep: bool) {
        let Some(g) = self.tools.grab.take() else { return };
        let label = if g.extrude.is_some() { "Extrude" } else { g.kind.label() };
        if keep && g.xf.0 != Affine::IDENTITY.0 {
            self.history.record(&g.base_text, label);
            self.last_text = self.text.clone();
            if g.extrude.is_some() {
                // The new geometry is selected, as in Blender.
                let moved: HashSet<Vertex> = g.extrude_moved.iter().copied().collect();
                if self.tools.mode == EditMode::Primitives {
                    self.sel.lines = (0..self.doc.lines.len())
                        .filter(|&i| {
                            let l = &self.doc.lines[i];
                            matches!(l.kind, Kind::Tri(_) | Kind::Quad(_)) && l.kind.vertices().iter().all(|v| moved.contains(v))
                        })
                        .collect();
                } else {
                    self.sel.verts = g.extrude_moved.clone();
                }
            } else {
                let places = self.building().coords;
                self.sel.verts = self.sel.verts.iter().map(|v| transform_vertex(v, &g.xf, places)).collect();
            }
            let tidied = self.tidy_moved(&g.base_doc);
            self.rebuild();
            if !tidied.is_empty() {
                self.drop_gone_verts();
            }
            self.status = format!("{label} done{tidied}");
        } else {
            self.text = g.base_text;
            self.rebuild();
            self.status = format!("{label} cancelled");
        }
    }

    /// E (Alt+E: each face on its own): pull the selected faces, or else
    /// edges, out, following the mouse along the normal.
    pub(super) fn begin_extrude(&mut self, individual: bool) {
        let Some(pos) = self.tools.last_pointer.or(self.tools.view_rect.map(|r| r.center())) else {
            self.status = "Extrude: use it over the 3D view".into();
            return;
        };
        let t = self.topo();
        let faces = self.sel_faces(&t);
        let normal_of = |f: usize| DVec3::from(ldps_core::meshops::face_normal(self.doc.lines[t.faces[f].line].kind.vertices()));
        let (ex, normal) = if !faces.is_empty() {
            let mut fs: Vec<usize> = faces.into_iter().collect();
            fs.sort();
            let n: DVec3 = fs.iter().map(|&f| normal_of(f)).sum::<DVec3>().try_normalize().unwrap_or(DVec3::NEG_Y);
            let groups = if individual {
                fs.iter().map(|&f| (vec![t.faces[f].line], normal_of(f))).collect()
            } else {
                vec![(fs.iter().map(|&f| t.faces[f].line).collect(), n)]
            };
            (Extrude::Faces { groups, individual }, Some(n))
        } else {
            let es: Vec<(Vertex, Vertex)> = self.sel_edges(&t).into_iter().map(|e| (t.verts[t.edges[e].a], t.verts[t.edges[e].b])).collect();
            if es.is_empty() {
                self.status = "Extrude: select faces or edges first".into();
                return;
            }
            let c = self.viewport.camera;
            let facing = c.eye() - c.target;
            (Extrude::Edges { edges: es, facing }, None)
        };
        self.start_grab(pos, Xform::Move, None, false);
        let Some(g) = &mut self.tools.grab else { return };
        g.extrude = Some(ex);
        if let Some(n) = normal {
            // Along the faces' normal, as in Blender.
            let x = if n.x.abs() < 0.9 { DVec3::X } else { DVec3::Y };
            let x = (x - n * x.dot(n)).normalize();
            g.normal = DMat3::from_cols(x, n.cross(x), n);
            g.lock = Some(Lock::Axis(2, Orient::Normal));
        }
        self.status = "Extrude: move the mouse, or type a length; X/Y/Z lock another way; click or Enter keeps, Esc cancels".into();
    }

    /// Where the gizmo sits: on the selection, or for turning and scaling on
    /// the 3D cursor when that is the pivot.
    fn gizmo_centre(&self, kind: Xform) -> Option<[f64; 3]> {
        let c = self.target().and_then(|t| centre(self.target_points(&t)))?;
        Some(if kind == Xform::Move { c } else { self.pivot_or(c) })
    }

    /// The gizmo's handles on the selection, in the chosen orientation.
    fn gizmo_handles(&self, v: &ViewResult) -> Vec<(Handle, Vec<Pos2>)> {
        let Some(kind) = self.tools.gizmo else { return vec![] };
        let Some(c) = self.gizmo_centre(kind) else { return vec![] };
        xform::handles(kind, &v.view_proj, v.rect, DVec3::from(c), self.orient_basis(self.tools.orient), v.forward)
    }

    /// Pick what is under a screen position: a vertex in vertex mode, a line
    /// otherwise (edges first, then faces). Only what can be seen, unless
    /// X-ray is on.
    pub(super) fn pick_at(&mut self, v: &ViewResult, pos: Pos2) -> Option<PickHit> {
        let xray = self.settings.xray;
        match self.tools.mode {
            EditMode::Vertices => {
                let vp = v.view_proj;
                let rect = v.rect;
                let eye = v.eye;
                let radius = self.tools.pick_radius + 2.0;
                let mut cands: Vec<Vertex> = self.vertices().to_vec();
                // With editing in place off, a subfile's vertices are only
                // snapped to, never selected.
                if self.settings.inline_edit {
                    cands.extend(self.sub_vertices().iter().map(|(v, _)| *v));
                }
                let mut near: Vec<(f32, f64, Vertex)> = cands
                    .iter()
                    .filter_map(|x| {
                        let s = project(&vp, rect, x.f())?;
                        let d = s.distance(pos);
                        (d < radius).then(|| (d, DVec3::from(x.f()).distance(eye), *x))
                    })
                    .collect();
                near.sort_by(|a, b| (a.0, a.1).partial_cmp(&(b.0, b.1)).unwrap());
                let occ = (!xray).then(|| Occluder::with_context(&self.mesh, v, self.settings.part_around.solid()));
                near.into_iter().find(|(_, _, x)| occ.as_ref().is_none_or(|o| o.visible(x.f()))).map(|(_, _, x)| PickHit::Vertex(x))
            }
            EditMode::Edges => {
                let radius = (self.tools.pick_radius * 0.6).max(2.0);
                let (vp, rect) = (v.view_proj, v.rect);
                let mut near: Vec<(f32, (Vertex, Vertex), [f64; 3])> = self
                    .mesh_edges()
                    .iter()
                    .filter_map(|&(a, b)| {
                        let (a3, b3) = (a.f(), b.f());
                        let (d, k) = ScreenLine::new(&vp, rect, a3, b3)?.nearest(pos);
                        (d < radius).then_some((d, (a, b), lerp(a3, b3, k)))
                    })
                    .collect();
                near.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
                let occ = (!xray).then(|| Occluder::with_context(&self.mesh, v, self.settings.part_around.solid()));
                near.into_iter().find(|(_, _, p)| occ.as_ref().is_none_or(|o| o.visible(*p))).map(|(_, e, _)| PickHit::Edge(e.0, e.1))
            }
            EditMode::Primitives => {
                let line_radius = (self.tools.pick_radius * 0.6).max(2.0);
                let types = self.tools.types;
                let doc = &self.doc;
                let ok = |src: u32| doc.lines.get(src as usize).is_some_and(|l| type_mask(&l.kind) & types != 0);
                // Its corners and type too, to find it again inside a subfile.
                type Found = (u32, Vec<[f64; 3]>, u8);
                let mut near: Vec<(f32, Found, [f64; 3])> = self
                    .mesh
                    .lines
                    .iter()
                    .map(|l| (l.p[0], l.p[1], l.source, T_LINES))
                    .chain(self.mesh.conds.iter().map(|c| (c.p[0], c.p[1], c.source, T_CONDS)))
                    .filter(|l| l.2 != ldps_core::mesh::CONTEXT && (ok(l.2) || self.picks_inside(l.2, l.3)))
                    .filter_map(|(a3, b3, src, mask)| {
                        // And the point of the line under the mouse, to test whether it is hidden.
                        let (d, k) = ScreenLine::new(&v.view_proj, v.rect, a3, b3)?.nearest(pos);
                        (d < line_radius).then_some((d, (src, vec![a3, b3], mask), lerp(a3, b3, k)))
                    })
                    .collect();
                near.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
                let occ = (!xray).then(|| Occluder::with_context(&self.mesh, v, self.settings.part_around.solid()));
                let near_line = near.into_iter().find(|(_, _, p)| occ.as_ref().is_none_or(|o| o.visible(*p))).map(|(_, s, _)| s);
                let (o, d) = ray(&v.view_proj, v.rect, pos);
                // The front face only: a face of a type that is not picked does
                // not let a click through. In X-ray, the nearest face of a type
                // that is picked, even behind others.
                let picked = |s: u32| ok(s) || self.picks_inside(s, T_FACES);
                let face = self
                    .mesh
                    .tris
                    .iter()
                    .filter(|t| t.source != ldps_core::mesh::CONTEXT && (!xray || picked(t.source)))
                    .filter_map(|t| ray_triangle(o.into(), d.into(), &t.p).map(|dist| (dist, t)))
                    .min_by(|a, b| a.0.partial_cmp(&b.0).unwrap())
                    .filter(|(_, t)| picked(t.source))
                    .map(|(_, t)| (t.source, t.p.to_vec(), T_FACES));
                let (src, corners, mask) = near_line.or(face)?;
                let line = src as usize;
                if ok(src) {
                    Some(PickHit::Line(line))
                } else {
                    self.inner_with(line, &corners, mask).map(|k| PickHit::Inner(line, k))
                }
            }
        }
    }

    /// Which editable file is under a screen position (see `Mesh::owners`):
    /// the nearest visible edge or conditional line, else the front face.
    /// The editable file (and its line) drawn under the pointer, and the
    /// point of it there (mesh coordinates).
    fn owner_at(&self, v: &ViewResult, pos: Pos2) -> Option<(ldps_core::mesh::OwnerRef, [f64; 3])> {
        // A faded part hides nothing: the subfile seen through it comes first.
        let faded = self.mesh.active_instance.is_some() && !self.settings.part_around.solid();
        faded.then(|| self.owner_among(v, pos, false)).flatten().or_else(|| self.owner_among(v, pos, true))
    }

    /// As [`Self::owner_at`], `with` the part around the subfile or without.
    fn owner_among(&self, v: &ViewResult, pos: Pos2, with: bool) -> Option<(ldps_core::mesh::OwnerRef, [f64; 3])> {
        let counts = |source: u32| with || source != ldps_core::mesh::CONTEXT;
        let occ = Occluder::with_context(&self.mesh, v, with);
        let seen = |p: [f64; 3]| self.settings.xray || occ.visible(p);
        // In vertex and edge modes, the file whose corner or edge the click
        // picks (a corner is often off every face); at the same distance, the
        // file being edited.
        let own = |o: &ldps_core::mesh::OwnerRef| Some(o.owner) != self.mesh.active_owner;
        let closest = |mut near: Vec<(f32, ldps_core::mesh::OwnerRef, [f64; 3])>| {
            near.retain(|(_, _, p)| seen(*p));
            near.sort_by(|a, b| (a.0, own(&a.1)).partial_cmp(&(b.0, own(&b.1))).unwrap());
            let first = near.first()?.0;
            near.iter().filter(|x| x.0 <= first + 1.0).min_by_key(|x| own(&x.1)).map(|x| (x.1, x.2))
        };
        let tri_edges = || self.mesh.tris.iter().filter(|t| counts(t.source)).flat_map(|t| [(t.p[0], t.p[1], t.owner), (t.p[1], t.p[2], t.owner), (t.p[2], t.p[0], t.owner)]);
        match self.tools.mode {
            EditMode::Vertices => {
                let radius = self.tools.pick_radius + 2.0;
                let near = self
                    .mesh
                    .tris
                    .iter()
                    .filter(|t| counts(t.source))
                    .flat_map(|t| t.p.iter().map(move |p| (*p, t.owner)))
                    .chain(self.mesh.lines.iter().filter(|l| counts(l.source)).flat_map(|l| l.p.iter().map(move |p| (*p, l.owner))))
                    .filter_map(|(p, o)| {
                        let d = project(&v.view_proj, v.rect, p)?.distance(pos);
                        (d < radius).then_some((d, o, p))
                    })
                    .collect();
                if let Some(o) = closest(near) {
                    return Some(o);
                }
            }
            EditMode::Edges => {
                let radius = (self.tools.pick_radius * 0.6).max(2.0);
                let near = tri_edges()
                    .chain(self.mesh.lines.iter().filter(|l| counts(l.source)).map(|l| (l.p[0], l.p[1], l.owner)))
                    .filter_map(|(a3, b3, o)| {
                        let (d, k) = ScreenLine::new(&v.view_proj, v.rect, a3, b3)?.nearest(pos);
                        (d < radius).then_some((d, o, lerp(a3, b3, k)))
                    })
                    .collect();
                if let Some(o) = closest(near) {
                    return Some(o);
                }
            }
            EditMode::Primitives => {}
        }
        let radius = (self.tools.pick_radius * 0.6).max(2.0);
        let mut near: Vec<(f32, ldps_core::mesh::OwnerRef, [f64; 3])> = self
            .mesh
            .lines
            .iter()
            .filter(|l| counts(l.source))
            .map(|l| (l.p[0], l.p[1], l.owner))
            .chain(self.mesh.conds.iter().filter(|c| counts(c.source)).map(|c| (c.p[0], c.p[1], c.owner)))
            .filter_map(|(a3, b3, owner)| {
                let (d, k) = ScreenLine::new(&v.view_proj, v.rect, a3, b3)?.nearest(pos);
                (d < radius).then_some((d, owner, lerp(a3, b3, k)))
            })
            .collect();
        near.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        if let Some((_, k, p)) = near.into_iter().find(|(_, _, p)| occ.visible(*p)) {
            return Some((k, p));
        }
        let (o, d) = ray(&v.view_proj, v.rect, pos);
        self.mesh
            .tris
            .iter()
            .filter(|t| counts(t.source))
            .filter_map(|t| ray_triangle(o.into(), d.into(), &t.p).map(|dist| (dist, t.owner)))
            .min_by(|a, b| a.0.partial_cmp(&b.0).unwrap())
            .map(|(dist, k)| (k, (o + d * dist).into()))
    }

    /// Select what is inside a screen rectangle. Dragged left to right, a
    /// line must lie fully inside; right to left, touching is enough (as in
    /// CAD programs). Faces in face mode are picked as in Blender: every face
    /// the box touches (that can be seen there, unless in X-ray).
    fn box_select(&mut self, v: &ViewResult, r: egui::Rect, op: BoxOp, touching: bool) {
        if op == BoxOp::Replace {
            self.sel = Selection::default();
        }
        let inside = |p: [f64; 3]| project(&v.view_proj, v.rect, p).is_some_and(|s| r.contains(s));
        if self.tools.mode == EditMode::Edges {
            let edges = self.mesh_edges().to_vec();
            let occ = (!self.settings.xray).then(|| Occluder::with_context(&self.mesh, v, self.settings.part_around.solid()));
            let found: Vec<(Vertex, Vertex)> = edges
                .into_iter()
                .filter(|(a, b)| {
                    let (ia, ib) = (inside(a.f()), inside(b.f()));
                    (if touching { ia || ib } else { ia && ib }) && occ.as_ref().is_none_or(|o| o.segment_visible(a.f(), b.f()))
                })
                .collect();
            if op == BoxOp::Remove {
                let gone: HashSet<Vertex> = found.iter().flat_map(|(a, b)| [*a, *b]).collect();
                self.sel.verts.retain(|x| !gone.contains(x));
            } else {
                for x in found.into_iter().flat_map(|(a, b)| [a, b]) {
                    if !self.sel.verts.contains(&x) {
                        self.sel.verts.push(x);
                    }
                }
            }
            self.status = format!("{} vertex(es) selected", self.sel.verts.len());
            return;
        }
        let all_verts = if self.tools.mode == EditMode::Vertices {
            let mut v = self.vertices().to_vec();
            if self.settings.inline_edit {
                v.extend(self.sub_vertices().iter().map(|(x, _)| *x));
            }
            v
        } else {
            vec![]
        };
        let occ = (!self.settings.xray).then(|| Occluder::with_context(&self.mesh, v, self.settings.part_around.solid()));
        let seen = |p: [f64; 3]| occ.as_ref().is_none_or(|o| o.visible(p));
        match self.tools.mode {
            EditMode::Vertices | EditMode::Edges => {
                let found: Vec<Vertex> = all_verts.into_iter().filter(|x| inside(x.f()) && seen(x.f())).collect();
                for x in found {
                    let at = self.sel.verts.iter().position(|y| *y == x);
                    match (op, at) {
                        (BoxOp::Remove, Some(i)) => {
                            self.sel.verts.remove(i);
                        }
                        (BoxOp::Remove, None) | (_, Some(_)) => {}
                        (_, None) => self.sel.verts.push(x),
                    }
                }
            }
            EditMode::Primitives => {
                // The file's own first: a box reaches inside subfiles only when
                // it holds nothing of the file itself, so that copying a box of
                // the file's faces does not copy its subfiles' too.
                let mut own = false;
                // Where to look for a subfile reference: the middles of what it draws.
                let mut drawn: std::collections::HashMap<u32, Vec<[f64; 3]>> = Default::default();
                if occ.is_some() {
                    for t in &self.mesh.tris {
                        drawn.entry(t.source).or_default().push(occlude::lerp(lerp(t.p[0], t.p[1], 0.5), t.p[2], 1.0 / 3.0));
                    }
                    for l in &self.mesh.lines {
                        drawn.entry(l.source).or_default().push(lerp(l.p[0], l.p[1], 0.5));
                    }
                }
                // Faces are picked where they show in the box, in Faces mode and in
                // Everything (a fan of triangles reaching past the box still counts).
                let face_mode = self.tools.types & T_FACES != 0;
                let seen_faces = if face_mode { occ.as_ref().map(|o| o.front_in(r)) } else { None };
                for (i, l) in self.doc.lines.iter().enumerate() {
                    if type_mask(&l.kind) & self.tools.types == 0 || self.hidden_idx.contains(&i) {
                        continue;
                    }
                    let pts: Vec<[f64; 3]> = match &l.kind {
                        Kind::Ref(rf) => vec![rf.pos.f()],
                        k => k.vertices().iter().map(|x| x.f()).collect(),
                    };
                    let face_hit = (face_mode && matches!(l.kind, Kind::Tri(_) | Kind::Quad(_))).then(|| match &seen_faces {
                        // Seen somewhere in the box. A face too small on screen for
                        // the samples to hit (but not edge-on) counts when a point
                        // just inside one of its corners is seen inside the box; a
                        // bare corner would also count faces underneath that share it.
                        Some(s) => {
                            s.contains(&(i as u32)) || {
                                let sp: Vec<Pos2> = pts.iter().filter_map(|p| project(&v.view_proj, v.rect, *p)).collect();
                                let area = (0..sp.len()).map(|k| {
                                    let (a, b) = (sp[k], sp[(k + 1) % sp.len()]);
                                    a.x * b.y - b.x * a.y
                                }).sum::<f32>().abs() * 0.5;
                                let step = (r.intersect(v.rect).area() / 40_000.0).sqrt().max(3.0);
                                let n = pts.len() as f64;
                                let c = pts.iter().fold([0.0; 3], |s, p| [s[0] + p[0] / n, s[1] + p[1] / n, s[2] + p[2] / n]);
                                sp.len() == pts.len()
                                    && area > 0.5
                                    && area < step * step * 2.0
                                    && (seen(c) && inside(c) || pts.iter().any(|p| inside(*p) && seen(lerp(*p, c, 0.1))))
                            }
                        }
                        None => {
                            let sp: Vec<Pos2> = pts.iter().filter_map(|p| project(&v.view_proj, v.rect, *p)).collect();
                            sp.len() == pts.len() && polygon_touches_rect(&sp, r)
                        }
                    });
                    let mut hit = face_hit.unwrap_or_else(|| {
                        !pts.is_empty() && if touching { pts.iter().any(|p| inside(*p)) } else { pts.iter().all(|p| inside(*p)) }
                    });
                    if face_hit.is_none() && hit && let Some(o) = &occ {
                        // Some of it must be in view, inside the box.
                        hit = match &l.kind {
                            Kind::Line([a, b]) | Kind::Cond([a, b, _, _]) => o.segment_visible(a.f(), b.f()),
                            Kind::Ref(_) => {
                                let d = drawn.get(&(i as u32)).map_or(&[][..], |v| v.as_slice());
                                d.iter().any(|p| inside(*p) && o.visible(*p)) || (d.is_empty() && o.visible(pts[0]))
                            }
                            _ => {
                                let n = pts.len() as f64;
                                let c = pts.iter().fold([0.0; 3], |s, p| [s[0] + p[0] / n, s[1] + p[1] / n, s[2] + p[2] / n]);
                                o.visible(c) || pts.iter().any(|p| inside(*p) && o.visible(*p))
                            }
                        };
                    }
                    if hit {
                        own = true;
                        if op == BoxOp::Remove {
                            self.sel.lines.remove(&i);
                        } else {
                            self.sel.lines.insert(i);
                        }
                    }
                }
                drop(seen_faces);
                if !own || op == BoxOp::Remove {
                    self.box_inner(v, r, &op, touching);
                }
                self.keep_inner();
            }
        }
        self.status = match self.inner_count() {
            0 => format!("{} line(s), {} vertex(es) selected", self.sel.lines.len(), self.sel.verts.len()),
            n => format!("{} line(s) selected, and {n} inside subfiles", self.sel.lines.len()),
        };
    }

    /// Mouse and keyboard in the 3D view, then the overlay on top of it.
    pub(super) fn view_interaction(&mut self, ui: &egui::Ui, v: &ViewResult) {
        let resp = &v.response;
        // Working in the 3D view takes the keyboard away from the text editor.
        if resp.is_pointer_button_down_on() || resp.clicked() {
            ui.ctx().memory_mut(|m| m.surrender_focus(egui::Id::unique("ldps-editor")));
        }
        let typing = ui.ctx().egui_wants_keyboard_input();
        let hover = resp.hover_pos();
        self.tools.view_rect = Some(v.rect);
        if hover.is_some() {
            self.tools.last_pointer = hover;
        }
        // Shift+right-click: the 3D cursor there (Ctrl flips snapping).
        let (shift, ctrl) = ui.input(|i| (i.modifiers.shift, i.modifiers.command));
        if resp.secondary_clicked()
            && shift
            && self.tools.grab.is_none()
            && !self.bevel_running()
            && let Some(p) = hover
        {
            self.place_cursor(v, p, !self.snapping(ctrl));
        }
        if self.bevel_frame(ui, v) {
            self.overlay(ui, v);
            return;
        }
        if self.tools.draw.on && self.tools.grab.is_none() {
            self.draw_interaction(ui, v);
            self.overlay(ui, v);
            return;
        }
        let (ctrl, shift) = ui.input(|i| (i.modifiers.command, i.modifiers.shift));
        let key = |k: egui::Key| !typing && ui.input(|i| i.key_pressed(k));

        if self.tools.grab.is_some() {
            let second = self.second_orient();
            let plane = ui.input(|i| i.modifiers.shift);
            let pointer = hover.or_else(|| ui.input(|i| i.pointer.latest_pos()));
            if let Some(g) = &mut self.tools.grab {
                for (k, a) in [(egui::Key::X, 0), (egui::Key::Y, 1), (egui::Key::Z, 2)] {
                    if key(k) {
                        g.lock = Lock::cycle(g.lock, a, plane, second);
                        g.dirty = true;
                    }
                }
                if !typing {
                    let text: String = ui.input(|i| {
                        i.events
                            .iter()
                            .filter_map(|e| match e {
                                egui::Event::Text(t) => Some(t.clone()),
                                _ => None,
                            })
                            .collect()
                    });
                    for ch in text.chars().filter(|c| c.is_ascii_digit() || *c == '.' || *c == '-') {
                        g.typed.push(ch);
                        g.dirty = true;
                    }
                    if key(egui::Key::Backspace) && g.typed.pop().is_some() {
                        g.dirty = true;
                    }
                }
                if !g.by_drag && g.extrude.is_none() {
                    for (k, kind) in [(egui::Key::G, Xform::Move), (egui::Key::R, Xform::Rotate), (egui::Key::S, Xform::Scale)] {
                        if key(k) && g.kind != kind {
                            g.kind = kind;
                            g.start = pointer.unwrap_or(g.start);
                            g.turned = 0.0;
                            g.last_angle = None;
                            g.dirty = true;
                        }
                    }
                }
            }
            if let Some(p) = pointer {
                self.update_grab(v, p, !self.snapping(ctrl), shift);
            }
            let by_drag = self.tools.grab.as_ref().is_some_and(|g| g.by_drag);
            if key(egui::Key::Escape) || resp.secondary_clicked() {
                self.finish_grab(false);
            } else if by_drag {
                if !ui.input(|i| i.pointer.primary_down()) {
                    self.finish_grab(true);
                }
            } else if key(egui::Key::Enter) || resp.clicked() {
                self.finish_grab(true);
            }
        } else {
            // A drag on a gizmo handle moves, turns or scales along it; a click
            // on the orientation name under it picks the next one.
            let alt = ui.input(|i| i.modifiers.alt);
            let handles = if self.tools.box_start.is_none() { self.gizmo_handles(v) } else { vec![] };
            let pill = match (self.tools.gizmo, handles.is_empty()) {
                (Some(kind), false) => self.gizmo_centre(kind).and_then(|c| {
                    xform::orient_pill(&v.view_proj, v.rect, DVec3::from(c), kind, &ui.painter_at(v.rect), self.tools.orient.label())
                }),
                _ => None,
            };
            let on_pill = hover.is_some_and(|p| pill.is_some_and(|r| r.contains(p)));
            self.tools.hot = if on_pill { None } else { hover.and_then(|p| xform::hit(&handles, p)) };
            if on_pill && resp.clicked() {
                self.tools.orient = self.tools.orient.next();
                self.status = format!("Orientation: {}", self.tools.orient.label());
            }
            let press = ui.input(|i| i.pointer.press_origin());
            let on_handle = press.and_then(|p| xform::hit(&handles, p));
            if !alt
                && resp.drag_started_by(egui::PointerButton::Primary)
                && let (Some(h), Some(p)) = (on_handle, press)
            {
                let lock = (h.axis < 3).then_some(Lock::Axis(h.axis, self.tools.orient));
                self.start_grab(p, h.kind, lock, true);
            }
            // Left-drag: box select (Alt+drag orbits instead). Shift adds,
            // Ctrl removes.
            if !alt && self.tools.grab.is_none() && on_handle.is_none() && resp.drag_started_by(egui::PointerButton::Primary) {
                self.tools.box_start = ui.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos());
            }
            if let Some(start) = self.tools.box_start
                && let Some(now) = ui.input(|i| i.pointer.latest_pos())
            {
                let r = egui::Rect::from_two_pos(start, now);
                let touching = now.x < start.x;
                let col = if touching { Color32::from_rgb(80, 200, 120) } else { SELECTED };
                let painter = ui.painter_at(v.rect);
                painter.rect_filled(r, 0.0, col.gamma_multiply(0.08));
                if touching {
                    // Dashed outline for a touching selection.
                    let c = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
                    for w in c.windows(2) {
                        painter.extend(egui::Shape::dashed_line(&[w[0], w[1]], Stroke::new(1.0, col), 5.0, 4.0));
                    }
                } else {
                    painter.rect_stroke(r, 0.0, Stroke::new(1.0, col), egui::StrokeKind::Inside);
                }
                if resp.drag_stopped() || !ui.input(|i| i.pointer.primary_down()) {
                    self.tools.box_start = None;
                    let op = if ctrl {
                        BoxOp::Remove
                    } else if shift {
                        BoxOp::Add
                    } else {
                        BoxOp::Replace
                    };
                    self.box_select(v, r, op, touching);
                }
            }
            // A click, or one carried over from the last frame after switching
            // files to edit in place.
            // The carried point, where it is drawn now.
            let carried = self.tools.pending_click.take().and_then(|(p, c, s)| {
                let local = self.viewport.model.inverse().transform_point3(p);
                project(&v.view_proj, v.rect, local.into()).map(|pos| (pos, c, s))
            });
            let click = resp.clicked().then(|| resp.interact_pointer_pos()).flatten().map(|p| (p, ctrl, shift));
            let model = self.viewport.model;
            let carry = |p: [f64; 3]| model.transform_point3(DVec3::from(p));
            // A click on another file's geometry: Ctrl+click opens that file
            // in its tab (always); editing in place (Tab), a plain click
            // unfolds it in this part's text, or goes back up to the part.
            // A click carried over from a switch never switches again.
            let click = match click {
                _ if carried.is_some() => carried,
                Some((pos, c, s)) => match self.owner_at(v, pos) {
                    // Ctrl+click: the subfile in its own tab. The bar over the
                    // view says how the part around it is drawn.
                    Some((o, _)) if Some(o.owner) != self.mesh.active_owner && c => {
                        let camera = self.viewport.camera;
                        self.edit_owner(o.owner);
                        self.tabs.current_mut().in_background = false;
                        // With the part in view, it stays where it is.
                        if self.tabs.current().root.is_none() || (self.settings.inline_edit && self.part_shown()) {
                            self.viewport.keep_camera(camera);
                        } else {
                            self.viewport.reframe();
                        }
                        None
                    }
                    // Editing in place: the subfile becomes the file edited,
                    // its text unfolded in the part's; the part itself, back
                    // to it. A subfile inside the one being edited is picked
                    // whole there.
                    Some((o, at)) if Some(o.owner) != self.mesh.active_owner && self.settings.inline_edit => match self.inline_target(o) {
                        Some(t) if Some(t) == self.mesh.active_owner => Some((pos, c, s)),
                        // A fresh start in the other file: what was selected
                        // there before does not come back with the click.
                        Some(t) => {
                            self.edit_inline(t);
                            self.sel = Selection::default();
                            self.tools.pending_click = Some((carry(at), false, s));
                            None
                        }
                        None => {
                            self.edit_owner(o.owner);
                            self.sel = Selection::default();
                            self.tools.pending_click = Some((carry(at), false, s));
                            None
                        }
                    },
                    // Not editing in place: a subfile is picked whole, like a
                    // library part, and folds back up if it was unfolded.
                    Some((o, _)) if Some(o.owner) != self.mesh.active_owner => {
                        self.fold_up(o);
                        Some((pos, c, s))
                    }
                    _ => Some((pos, c, s)),
                },
                None => None,
            };
            let over_gizmo = self.tools.hot.is_some() || on_pill;
            // L: what is joined to the part under the mouse.
            if std::mem::take(&mut self.tools.select.linked_pending)
                && let Some(p) = hover
            {
                self.select_linked_under(v, p);
            }
            // Double-click or Alt+click: an edge loop (Ctrl+Alt: a ring).
            // Our own double-click: two clicks in the same place (egui's
            // also counts two clicks far apart).
            let double = match (resp.clicked(), resp.interact_pointer_pos()) {
                (true, Some(p)) => {
                    let now = ui.input(|i| i.time);
                    let d = self.tools.select.last_click.is_some_and(|(q, t)| now - t < 0.4 && q.distance(p) < 6.0);
                    self.tools.select.last_click = if d { None } else { Some((p, now)) };
                    d
                }
                _ => false,
            };
            let loop_click = double || (alt && resp.clicked());
            let loop_modes = matches!(self.tools.mode, EditMode::Edges | EditMode::Vertices);
            // The first click of a double-click puts the gizmo right there:
            // the loop wins over it.
            let click = if loop_click && loop_modes && !on_pill && carried.is_none() {
                if let Some(p) = resp.interact_pointer_pos() {
                    self.loop_click(v, p, alt && ctrl, shift);
                }
                None
            } else {
                click
            };
            if let Some((pos, ctrl, shift)) = click.filter(|_| !over_gizmo) {
                let hit = self.pick_at(v, pos);
                // Ctrl+click: the shortest path from the last pick (Blender).
                if ctrl && !shift && let Some(h) = &hit && self.path_click(h) {
                    return self.overlay(ui, v);
                }
                match hit {
                    Some(PickHit::Vertex(x)) => {
                        if !(ctrl || shift) {
                            self.sel.verts.clear();
                        }
                        self.sel.toggle_vert(x);
                        self.status = format!("Vertex {} {} {}", x.x, x.y, x.z);
                    }
                    Some(PickHit::Edge(a, b)) => {
                        let both = self.sel.verts.contains(&a) && self.sel.verts.contains(&b);
                        if !(ctrl || shift) {
                            self.sel.verts = vec![a, b];
                        } else if both {
                            // Off again; a vertex stays while another selected edge uses it.
                            let rest: HashSet<Vertex> = self
                                .selected_edges()
                                .into_iter()
                                .filter(|e| *e != (a, b) && *e != (b, a))
                                .flat_map(|(x, y)| [x, y])
                                .collect();
                            self.sel.verts.retain(|x| !((*x == a || *x == b) && !rest.contains(x)));
                        } else {
                            for x in [a, b] {
                                if !self.sel.verts.contains(&x) {
                                    self.sel.verts.push(x);
                                }
                            }
                        }
                        let len = DVec3::from(a.f()).distance(DVec3::from(b.f()));
                        self.status = format!("Edge {} {} {} – {} {} {} (length {})", a.x, a.y, a.z, b.x, b.y, b.z, super::selection_ui::plain(len, self.building().coords as usize));
                    }
                    Some(PickHit::Inner(l, k)) => self.click_inner(l, k, ctrl || shift),
                    Some(PickHit::Line(l)) => {
                        if ctrl || shift {
                            if !self.sel.lines.remove(&l) {
                                self.sel.lines.insert(l);
                            }
                            self.keep_inner();
                        } else {
                            self.sel.inner = Default::default();
                            self.sel.lines = [l].into();
                            // Show the line, but keep the keyboard for the 3D view.
                            self.jump = Some((l, l, false));
                        }
                        self.cursor_line = l;
                        self.status = format!("Line {}", l + 1);
                    }
                    None if !(ctrl || shift) => {
                        // Nothing hit: the text lets go of its selection too.
                        self.sel = Selection::default();
                        self.inline_focus = None;
                        self.text_deselect = true;
                    }
                    None => {}
                }
            }
            if resp.hovered() && !typing && key(egui::Key::Escape) {
                self.panes.problem = None;
                self.sel = Selection::default();
            }
        }
        self.overlay(ui, v);
    }

    fn overlay(&mut self, ui: &egui::Ui, v: &ViewResult) {
        let painter = ui.painter_at(v.rect);
        self.draw_cursor3d(&painter, v);
        let hl = SELECTED;
        let (vp, rect) = (v.view_proj, v.rect);
        // Also while adding or drawing: new points go on them (issue 20).
        let vert_mode = self.tools.mode == EditMode::Vertices || self.tools.draw.on;
        let face_mode = self.tools.mode == EditMode::Primitives && self.tools.types == T_FACES;
        // As in Blender: vertex dots in vertex mode, face dots only in X-ray
        // (where every face can be picked through), none in the other modes
        // unless "dots on all vertices" is on in Overlays.
        let face_dots = face_mode && self.settings.xray;
        let need_occ = (vert_mode || self.settings.show_vertex_dots) && !self.settings.xray;
        let helpers: HashSet<Vertex> = self.helper_vertices().into_iter().collect();
        let all: Vec<[f64; 3]> = if vert_mode || self.settings.show_vertex_dots {
            self.vertices().iter().filter(|x| !helpers.contains(x)).map(|x| x.f()).collect()
        } else {
            vec![]
        };
        // Helper vertices (0 !LPE VERTEX): a small cross in every mode, so
        // they are not taken for corners; selected ones in the selection colour.
        {
            let s = (self.tools.marker_size * 0.9).max(3.5);
            for h in &helpers {
                if let Some(p) = project(&vp, rect, h.f()) {
                    let c = if self.sel.verts.contains(h) { hl } else { Color32::from_rgb(120, 220, 255) };
                    let st = Stroke::new(1.6, c);
                    painter.line_segment([p + egui::vec2(-s, -s), p + egui::vec2(s, s)], st);
                    painter.line_segment([p + egui::vec2(-s, s), p + egui::vec2(s, -s)], st);
                }
            }
        }
        let subs: Vec<[f64; 3]> = if vert_mode { self.sub_vertices().iter().map(|(x, _)| x.f()).collect() } else { vec![] };
        let near = if self.settings.show_near_misses { self.near_misses().to_vec() } else { vec![] };
        // What hides what, worked out only when something needs it.
        let occ_cell: std::cell::OnceCell<Option<Occluder>> = std::cell::OnceCell::new();
        let inline = self.settings.part_around.solid();
        let mesh = &self.mesh;
        let seen = |p: [f64; 3]| occ_cell.get_or_init(|| need_occ.then(|| Occluder::with_context(mesh, v, inline))).as_ref().is_none_or(|o| o.visible(p));
        let dots_key = {
            use std::hash::{Hash, Hasher};
            let mut h = rustc_hash::FxHasher::default();
            (self.version, vp.to_cols_array().map(f64::to_bits), [rect.min.x, rect.min.y, rect.max.x, rect.max.y].map(f32::to_bits)).hash(&mut h);
            (need_occ, inline, vert_mode, all.len(), subs.len(), self.copies.len()).hash(&mut h);
            h.finish()
        };
        if self.tools.dots_cache.as_ref().map(|c| c.0) != Some(dots_key) {
            let place = |pts: &mut dyn Iterator<Item = [f64; 3]>| -> Vec<Pos2> { pts.filter_map(|x| project(&vp, rect, x).filter(|_| seen(x))).collect() };
            let own = place(&mut all.iter().copied());
            let sub = place(&mut subs.iter().copied());
            let other = place(&mut self.copies.iter().flat_map(|(_, xf)| all.iter().map(|&x| xf.apply(x))));
            self.tools.dots_cache = Some((dots_key, [own, sub, other]));
        }
        let [own_dots, sub_dots, copy_dots] = &self.tools.dots_cache.as_ref().unwrap().1;
        // Vertex mode: clear dots on every vertex, as in Blender: dark with a
        // light ring. Hidden ones are not drawn (X-ray shows them). Otherwise
        // (dots switched on in Overlays) smaller.
        if !all.is_empty() || !subs.is_empty() {
            let r = if vert_mode { (self.tools.marker_size * 0.55).max(1.8) } else { (self.tools.marker_size * 0.38).max(1.2) };
            let fill = Color32::from_gray(18);
            let ring = Color32::from_white_alpha(if vert_mode { 200 } else { 140 });
            for &p in own_dots {
                painter.circle(p, r, fill, Stroke::new(0.9, ring));
            }
            // Vertices drawn by subfiles: hollow rings (they can be picked,
            // not moved), or with editing in place off, faint small dots
            // (they can only be snapped to).
            if vert_mode {
                for &p in sub_dots {
                    if self.settings.inline_edit {
                        painter.circle(p, r * 0.8, Color32::from_white_alpha(60), Stroke::new(1.2, fill));
                    } else {
                        painter.circle(p, r * 0.5, Color32::from_white_alpha(45), Stroke::new(0.8, fill.gamma_multiply(0.6)));
                    }
                }
            }
            // The same vertices in the other copies of this subfile, fainter.
            for &p in copy_dots {
                painter.circle_filled(p, r * 0.7, fill.gamma_multiply(0.5));
            }
        }
        self.draw_problem(&painter, v);
        // Vertices that almost meet: a ring round both, over everything, as
        // they are what one looks for.
        if !near.is_empty() {
            for [a, b] in &near {
                let (Some(a), Some(b)) = (project(&vp, rect, *a), project(&vp, rect, *b)) else { continue };
                let col = Color32::from_rgb(255, 150, 40);
                painter.circle_stroke(a + (b - a) * 0.5, 8.0 + a.distance(b) * 0.5, Stroke::new(2.0, col));
                if a.distance(b) > 6.0 {
                    painter.circle_filled(a, 2.0, col);
                    painter.circle_filled(b, 2.0, col);
                }
            }
        }
        // Face mode in X-ray: a dot in the middle of every face of this file.
        if face_dots {
            let accent = ui.visuals().selection.stroke.color;
            for (i, l) in self.doc.lines.iter().enumerate() {
                let pts: Vec<[f64; 3]> = match &l.kind {
                    Kind::Tri(_) | Kind::Quad(_) => l.kind.vertices().iter().map(|x| x.f()).collect(),
                    _ => continue,
                };
                let n = pts.len() as f64;
                let c = pts.iter().fold([0.0; 3], |s, p| [s[0] + p[0] / n, s[1] + p[1] / n, s[2] + p[2] / n]);
                let Some(p) = project(&vp, rect, c) else { continue };
                let sel = self.sel.lines.contains(&i);
                let side = if sel { 6.0 } else { 4.5 };
                let col = if sel {
                    hl
                } else if seen(c) {
                    Color32::from_gray(18)
                } else {
                    continue;
                };
                let r = egui::Rect::from_center_size(p, egui::vec2(side, side));
                painter.rect_filled(r, 0.0, col);
                if !sel {
                    painter.rect_stroke(r, 0.0, Stroke::new(1.0, accent.gamma_multiply(0.6)), egui::StrokeKind::Outside);
                }
            }
        }
        // Selected vertices in the other copies: hollow markers.
        for (_, xf) in &self.copies {
            for x in &self.sel.verts {
                let y = xf.apply(x.f());
                if let Some(p) = project(&vp, rect, y).filter(|_| seen(y)) {
                    let m = self.tools.marker_size * 1.5;
                    painter.rect_stroke(
                        egui::Rect::from_center_size(p, egui::vec2(m, m)),
                        1.0,
                        Stroke::new(1.5, hl),
                        egui::StrokeKind::Middle,
                    );
                }
            }
        }
        // Edge mode: the selected edges, bold.
        if self.tools.mode == EditMode::Edges {
            let now = self.tools.grab.as_ref().map_or(Affine::IDENTITY, |g| Affine(g.xf.0));
            for (a, b) in self.selected_edges() {
                if let Some(l) = ScreenLine::new(&vp, rect, now.apply(a.f()), now.apply(b.f())) {
                    painter.line_segment([l.a, l.b], Stroke::new(3.0, hl));
                }
            }
        }
        let edge_mode = self.tools.mode == EditMode::Edges;
        // While moving, the selection is drawn where it is going.
        let now = self.tools.grab.as_ref().map_or(Affine::IDENTITY, |g| Affine(g.xf.0));
        // Selected vertices: orange squares with a dark rim, clear on any colour.
        for x in &self.sel.verts {
            if let Some(p) = project(&v.view_proj, v.rect, now.apply(x.f())) {
                let m = self.tools.marker_size * if edge_mode { 1.1 } else { 1.5 };
                let r = egui::Rect::from_center_size(p, egui::vec2(m, m));
                painter.rect_filled(r.expand(1.2), 1.5, Color32::from_gray(15));
                painter.rect_filled(r, 1.0, hl);
            }
        }
        if let Some(g) = &self.tools.grab {
            // Where the move snapped: a circle, as Blender draws it.
            if let Some(hit) = g.snapped
                && let Some(p) = project(&vp, rect, hit.point().to_array())
            {
                let col = match hit {
                    super::snap::Hit::Vertex(_) => Color32::from_rgb(255, 210, 60),
                    super::snap::Hit::Middle(_) | super::snap::Hit::Edge(_) => Color32::from_rgb(120, 230, 140),
                    super::snap::Hit::Face(_) => Color32::from_rgb(120, 190, 255),
                };
                painter.circle_stroke(p, 7.0, Stroke::new(2.0, col));
                painter.circle_filled(p, 2.0, col);
            }
            // Blender's guide lines: the locked axis through where it started,
            // with steps where a move lands; a plane lock shows its two axes.
            let c = if g.kind == Xform::Move { g.centre } else { g.pivot };
            match g.lock {
                Some(Lock::Axis(k, o)) => {
                    let d = g.basis(o).col(k);
                    if let Some(line) = xform::guide_line(&vp, rect, c, d) {
                        painter.line_segment(line, Stroke::new(1.5, xform::COLOURS[k]));
                        if g.kind == Xform::Move {
                            xform::draw_steps(&painter, &vp, rect, c, d, g.amount, self.tools.grid, xform::COLOURS[k]);
                        }
                    }
                }
                Some(Lock::Plane(k, o)) => {
                    for j in (0..3).filter(|&j| j != k) {
                        if let Some(line) = xform::guide_line(&vp, rect, c, g.basis(o).col(j)) {
                            painter.line_segment(line, Stroke::new(1.0, xform::COLOURS[j].gamma_multiply(0.7)));
                        }
                    }
                }
                None => {}
            }
            // Turning and scaling: a dashed line from the centre to the pointer.
            if g.kind != Xform::Move
                && let (Some(cs), Some(p)) = (project(&vp, rect, c.to_array()), self.tools.last_pointer)
            {
                painter.extend(egui::Shape::dashed_line(&[cs, p], Stroke::new(1.0, Color32::from_white_alpha(150)), 4.0, 4.0));
            }
        } else if self.tools.draw.on {
            self.draw_overlay(&painter, v);
        } else if self.tools.gizmo.is_some() {
            let handles = self.gizmo_handles(v);
            xform::draw(&painter, &handles, self.tools.hot);
            if let Some(kind) = self.tools.gizmo
                && let Some(c) = self.gizmo_centre(kind).filter(|_| !handles.is_empty())
            {
                let label = self.tools.orient.label();
                if let Some(r) = xform::orient_pill(&vp, rect, DVec3::from(c), kind, &painter, label) {
                    let lit = self.tools.last_pointer.is_some_and(|p| r.contains(p));
                    painter.rect_filled(r, 7.0, Color32::from_black_alpha(if lit { 200 } else { 140 }));
                    painter.text(r.center(), egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(11.0), Color32::from_white_alpha(if lit { 255 } else { 200 }));
                }
            }
        }
        self.stats(ui, v);
        self.gizmo(ui, v);
    }

    /// How many vertices, edges, faces and subfiles are selected (only the
    /// kinds there are), for the Selection panel.
    pub(super) fn selection_counts(&self) -> Vec<(&'static str, usize)> {
        use ldps_core::model::Kind;
        let mut verts: std::collections::HashSet<ldps_core::model::Vertex> = self.sel.verts.iter().copied().collect();
        let mut n = [0usize; 5];
        for &i in &self.sel.lines {
            let Some(l) = self.doc.lines.get(i) else { continue };
            let k = match l.kind {
                Kind::Line(_) => 0,
                Kind::Cond(_) => 1,
                Kind::Tri(_) => 2,
                Kind::Quad(_) => 3,
                Kind::Ref(_) => 4,
                _ => continue,
            };
            n[k] += 1;
            let vs = l.kind.vertices();
            let corners = if k == 1 { 2 } else { vs.len() };
            verts.extend(vs[..corners].iter().copied());
        }
        let names = ["Edge lines", "Conditional lines", "Triangles", "Quads", "Subfiles"];
        std::iter::once(("Vertices", verts.len()))
            .chain(names.into_iter().zip(n))
            .filter(|(_, c)| *c > 0)
            .collect()
    }

    pub(super) fn mirror_selection(&mut self, a: Axis) {
        self.apply_transform("Mirror", |c| Affine::mirror(a, c));
    }

    /// Show this gizmo, or hide it when it is the one shown.
    pub(super) fn toggle_gizmo(&mut self, kind: Xform) {
        self.tools.gizmo = if self.tools.gizmo == Some(kind) { None } else { Some(kind) };
    }

    /// G, R or S: move, turn or scale with the mouse.
    pub(super) fn begin_transform(&mut self, kind: Xform) {
        let pos = self.tools.last_pointer.or(self.tools.view_rect.map(|r| r.center()));
        match pos {
            Some(p) => self.start_grab(p, kind, None, false),
            None => self.status = format!("{}: use it over the 3D view", kind.label()),
        }
    }

    // ------------------------------------------------------------ selection

    pub(super) fn select_all(&mut self) {
        match self.tools.mode {
            EditMode::Vertices | EditMode::Edges => self.sel.verts = self.vertices().to_vec(),
            EditMode::Primitives => {
                let t = self.tools.types;
                self.sel.lines = (0..self.doc.lines.len()).filter(|&i| type_mask(&self.doc.lines[i].kind) & t != 0 && !self.hidden_idx.contains(&i)).collect()
            }
        }
    }

    pub(super) fn select_inverse(&mut self) {
        match self.tools.mode {
            EditMode::Vertices | EditMode::Edges => {
                let had: HashSet<Vertex> = self.sel.verts.iter().copied().collect();
                self.sel.verts = self.vertices().iter().copied().filter(|v| !had.contains(v)).collect();
            }
            EditMode::Primitives => {
                let t = self.tools.types;
                self.sel.lines = (0..self.doc.lines.len())
                    .filter(|&i| type_mask(&self.doc.lines[i].kind) & t != 0 && !self.sel.lines.contains(&i) && !self.hidden_idx.contains(&i))
                    .collect()
            }
        }
    }

    /// Grow the selection over lines that share vertices with it.
    pub(super) fn select_connected(&mut self) {
        let users = vertex_users(&self.doc);
        let mut lines: BTreeSet<usize> = self.target_lines();
        let mut verts: HashSet<Vertex> = self.sel.verts.iter().copied().collect();
        loop {
            let before = (lines.len(), verts.len());
            for &i in &lines {
                verts.extend(self.doc.lines[i].kind.vertices().iter().copied());
            }
            for v in &verts {
                if let Some(u) = users.get(v) {
                    lines.extend(u.iter().map(|(l, _)| *l));
                }
            }
            if (lines.len(), verts.len()) == before {
                break;
            }
        }
        match self.tools.mode {
            EditMode::Vertices | EditMode::Edges => {
                self.sel.verts = self.vertices().iter().copied().filter(|v| verts.contains(v)).collect()
            }
            EditMode::Primitives => self.sel.lines = lines,
        }
    }

    /// Select the connected area of the same colour round each selected
    /// surface. Triangles, quads and subfiles are connected where they share
    /// a whole side.
    pub(super) fn select_linked_colour(&mut self) {
        let surface = |i: &usize| self.doc.lines.get(*i).is_some_and(|l| matches!(l.kind, Kind::Tri(_) | Kind::Quad(_) | Kind::Ref(_)));
        // By vertices: the faces with every corner selected, if there are any.
        let mut area: BTreeSet<usize> = self.sel.lines.iter().copied().filter(surface).collect();
        let whole = |l: &ldps_core::model::Line| !l.kind.vertices().is_empty() && l.kind.vertices().iter().all(|v| self.sel.verts.contains(v));
        area.extend((0..self.doc.lines.len()).filter(surface).filter(|&i| whole(&self.doc.lines[i])));
        if area.is_empty() {
            area = self.target_lines().into_iter().filter(surface).collect();
        }
        if area.is_empty() {
            self.status = "Select linked of the same colour: select a face first".into();
            return;
        }
        // Turned subfiles are off by a little: two grids, half a step apart,
        // so points that close are in the same place in one of them.
        type Side = (bool, [[i64; 3]; 2]);
        let mut at: HashMap<Side, Vec<usize>> = HashMap::new();
        let mut sides: HashMap<usize, Vec<Side>> = HashMap::new();
        for o in &self.mesh.outlines {
            let i = o.source as usize;
            if o.source == ldps_core::mesh::CONTEXT || !surface(&i) {
                continue;
            }
            for half in [false, true] {
                let mut p = o.p.map(|p| p.map(|x| (x * 100.0 + if half { 0.5 } else { 0.0 }).round() as i64));
                p.sort();
                if p[0] != p[1] {
                    at.entry((half, p)).or_default().push(i);
                    sides.entry(i).or_default().push((half, p));
                }
            }
        }
        let mut todo: Vec<usize> = area.iter().copied().collect();
        while let Some(i) = todo.pop() {
            for k in sides.get(&i).into_iter().flatten() {
                for &j in &at[k] {
                    if self.doc.lines[j].colour_raw == self.doc.lines[i].colour_raw && area.insert(j) {
                        todo.push(j);
                    }
                }
            }
        }
        self.status = format!("{} connected surface(s) of the same colour selected", area.len());
        self.sel = Selection { lines: area, ..Default::default() };
        self.tools.mode = EditMode::Primitives;
    }

    /// Turn the edge between two triangles to the other diagonal: the
    /// selected edges, or those between the selected triangles.
    pub(super) fn flip_edge(&mut self) {
        use ldps_core::flipedge;
        let by_edge = !self.sel.verts.is_empty();
        let mut edges: Vec<[Vertex; 2]> = vec![];
        for &i in &self.sel.lines {
            if let Some(Kind::Line([a, b]) | Kind::Cond([a, b, _, _])) = self.doc.lines.get(i).map(|l| &l.kind) {
                edges.push([*a, *b]);
            }
        }
        if by_edge {
            edges.extend(self.selected_edges().into_iter().map(|(a, b)| [a, b]));
        }
        if edges.is_empty() {
            edges = flipedge::edges_between(&self.doc, &self.sel.lines);
        }
        if edges.is_empty() {
            self.status = "Flip edge: select two triangles that share a side, or the edge between them".into();
            return;
        }
        let r = flipedge::flip_edges(&self.doc, &edges);
        let mut why = r.left.clone();
        why.sort();
        why.dedup();
        let why: Vec<&str> = why.into_iter().map(|w| w.why()).collect();
        if r.edits.is_empty() {
            self.status = format!("Flip edge: {}", why.join("; "));
            return;
        }
        let version = self.version;
        self.commit_edits(&r.edits, "Flip edge");
        if self.version == version {
            return; // Refused; the status says why.
        }
        // What was selected, so that doing it again turns them back.
        if by_edge {
            self.sel = Selection::default();
            for v in r.edges.iter().flatten() {
                if !self.sel.verts.contains(v) {
                    self.sel.verts.push(*v);
                }
            }
        } else if self.sel.lines.iter().any(|i| self.doc.lines[*i].kind.vertices().len() == 3) {
            self.sel.lines = r.faces;
        }
        self.status = format!("{} edge(s) flipped", r.edges.len());
        if !why.is_empty() {
            self.status += &format!("; {} left: {}", r.left.len(), why.join("; "));
        }
    }

    /// Select every line like the selected ones: same colour, or same type.
    pub(super) fn select_similar(&mut self, by_colour: bool) {
        let base = self.target_lines();
        let key = |i: usize| {
            let l = &self.doc.lines[i];
            if by_colour { l.colour_raw.clone() } else { format!("{:?}", l.kind.line_type()) }
        };
        let keys: HashSet<String> = base.iter().map(|&i| key(i)).collect();
        if keys.is_empty() {
            self.status = "Select something first".into();
            return;
        }
        self.sel.lines = (0..self.doc.lines.len()).filter(|&i| self.doc.lines[i].kind.is_geometry() && keys.contains(&key(i))).collect();
        self.tools.mode = EditMode::Primitives;
    }

    pub(super) fn duplicate_selection(&mut self) {
        let lines = with_inverts(&self.doc, &self.target_lines());
        if lines.is_empty() {
            return self.copy_inner_here();
        }
        let Some(&last) = lines.iter().next_back() else { return };
        let copies: Vec<String> = lines.iter().map(|&i| self.doc.lines[i].raw.clone()).collect();
        let n = copies.len();
        self.commit_edits(&[TextEdit { line: last + 1, remove: 0, insert: copies }], "Duplicate");
        self.sel.lines = (last + 1..last + 1 + n).collect();
        self.sel.verts.clear();
    }

    /// Give the selected lines a colour. Edge and conditional lines keep
    /// theirs unless only they are selected.
    pub(super) fn recolour_selection(&mut self, code: u32) {
        let lines = self.target_lines();
        let only_lines = lines.iter().all(|&i| matches!(self.doc.lines[i].kind, Kind::Line(_) | Kind::Cond(_)));
        let edits: Vec<TextEdit> = lines
            .iter()
            .filter(|&&i| only_lines || !matches!(self.doc.lines[i].kind, Kind::Line(_) | Kind::Cond(_)))
            .map(|&i| TextEdit::replace(i, ldps_core::model::format_kind(&code.to_string(), &self.doc.lines[i].kind)))
            .filter(|e| e.insert[0] != self.doc.lines[e.line].raw)
            .collect();
        if lines.is_empty() {
            self.status = "Colour: select lines first".into();
        } else {
            self.commit_edits(&edits, "Colour");
        }
    }

    /// Make the selection's colour the one for new faces: the most used, when
    /// it has several. Faces and subfiles go before edge lines, whose 24 is
    /// no colour for a face.
    pub(super) fn take_colour(&mut self) {
        let inner = self.inner_selected();
        let own = self.target_lines();
        let lines: Vec<&Line> = own.iter().map(|&i| &self.doc.lines[i]).chain(inner.iter().flat_map(|(_, l)| l)).collect();
        if lines.is_empty() {
            self.status = "Take colour: select a face first".into();
            return;
        }
        let used = colours_used(lines.iter().copied());
        let Some(&(code, _)) = used.iter().max_by_key(|&&(code, n)| (n, std::cmp::Reverse(code))) else {
            self.status = "Take colour: the selection has no colour from LDConfig.ldr that a face can have".into();
            return;
        };
        self.tools.new_colour = code;
        let more = if used.len() > 1 { format!(" (the most used of {} in the selection)", used.len()) } else { String::new() };
        self.status = format!("New faces: {}{more}", self.colour_name(code));
    }

    /// A colour as text: "4 Red".
    pub(super) fn colour_name(&self, code: u32) -> String {
        match code {
            16 => "16 Main colour".into(),
            24 => "24 Edge colour".into(),
            _ => format!("{code} {}", self.colours.name(code).unwrap_or("(not in LDConfig.ldr)").replace('_', " ")),
        }
    }

    /// Bounding box of the selection, for framing it.
    pub(super) fn selection_box(&mut self) -> Option<([f64; 3], [f64; 3])> {
        let mut pts: Vec<[f64; 3]> = self.sel.verts.iter().map(|v| v.f()).collect();
        for (_, lines) in self.inner_selected() {
            pts.extend(lines.iter().flat_map(|l| l.kind.vertices()).map(|v| v.f()));
        }
        for &i in &self.target_lines() {
            match &self.doc.lines[i].kind {
                Kind::Ref(r) => pts.push(r.pos.f()),
                k => pts.extend(k.vertices().iter().map(|v| v.f())),
            }
        }
        let first = *pts.first()?;
        Some(pts.iter().fold((first, first), |(mut lo, mut hi), p| {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
            (lo, hi)
        }))
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum BoxOp {
    Replace,
    Add,
    Remove,
}

pub(super) enum PickHit {
    Vertex(Vertex),
    Edge(Vertex, Vertex),
    Line(usize),
    /// A face or line inside the subfile on this line, by its place in what
    /// the subfile draws.
    Inner(usize, usize),
}

/// Whether a screen polygon and a rectangle overlap: a corner of one inside
/// the other, or edges that cross.
pub(super) fn polygon_touches_rect(poly: &[Pos2], r: egui::Rect) -> bool {
    let inside_poly = |p: Pos2| {
        let mut c = false;
        for k in 0..poly.len() {
            let (a, b) = (poly[k], poly[(k + 1) % poly.len()]);
            if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
                c = !c;
            }
        }
        c
    };
    let cross = |a: Pos2, b: Pos2, c: Pos2, d: Pos2| {
        let o = |p: Pos2, q: Pos2, s: Pos2| (q - p).x * (s - p).y - (q - p).y * (s - p).x;
        (o(a, b, c) > 0.0) != (o(a, b, d) > 0.0) && (o(c, d, a) > 0.0) != (o(c, d, b) > 0.0)
    };
    let corners = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()];
    poly.iter().any(|p| r.contains(*p))
        || corners.iter().any(|c| inside_poly(*c))
        || (0..poly.len()).any(|k| (0..4).any(|j| cross(poly[k], poly[(k + 1) % poly.len()], corners[j], corners[(j + 1) % 4])))
}


#[cfg(test)]
impl App {
    /// The axis or plane a move under way is locked to.
    pub(super) fn grab_lock(&self) -> Option<Lock> {
        self.tools.grab.as_ref().and_then(|g| g.lock)
    }
}

