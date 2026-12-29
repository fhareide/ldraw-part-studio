//! The geometry tools window: edger, unificator, rectifier, slicer,
//! intersector and the building tools in `construct` from `ldps_core::tools`, each applied as one undo step.

use super::App;
use eframe::egui;
use ldps_core::edit::centre;
use ldps_core::flatten::{self, Cylinder, FlattenOptions, Points, RoundOptions, Shape, Tilt};
use ldps_core::model::{Kind, Vertex};
use ldps_core::subdiv::{self, Method, SmoothOptions, SubdivOptions};
use ldps_core::tjunction::{self, Around, TOptions};
use ldps_core::tools::{self, EdgerOptions, IntersectOptions, Plane, RectifierOptions, Surroundings, ToolResult};
use std::collections::BTreeSet;

pub struct GeoState {
    /// Act on the selection only; otherwise on the whole file.
    pub selection_only: bool,
    pub edger: EdgerOptions,
    pub unify_tolerance: f64,
    /// Vertices closer than this, but not the same, are marked in the 3D view.
    pub near_miss: f64,
    pub rectifier: RectifierOptions,
    pub slice_axis: usize,
    pub slice_at: f64,
    pub intersect: IntersectOptions,
    /// Options of the building tools (Ytruder, PathTruder, ...).
    pub build: super::construct::BuildState,
    /// The tool run last from a menu or shortcut, and the undo depth its
    /// step left and whether it made one, for the "adjust last tool" box in
    /// the 3D view.
    pub last: Option<(crate::actions::Action, usize, bool)>,
    pub last_open: bool,
    /// Split edges: how many new points on each edge.
    pub split_cuts: usize,
    pub subdiv: SubdivOptions,
    pub smooth: SmoothOptions,
    pub flatten: FlattenOptions,
    pub round: RoundOptions,
    /// What the last flatten or make round used and what came of it, for its
    /// box.
    pub plane: Option<Tilt>,
    /// `None` for a minifig head.
    pub cylinder: Option<Cylinder>,
    evened: String,
    /// What the last split, subdivide or smooth acted on, so adjusting it
    /// afterwards acts on the same geometry.
    pub mesh_input: Option<MeshInput>,
    /// Running the last tool again from its box.
    rerun: bool,
    near_cache: Option<NearCache>,
    /// A tool just added conditional lines: the file's version and the
    /// selection then.
    new_conds: Option<(u64, super::tools::Selection)>,
}

/// The pairs of vertices that almost meet, and what they were found for: the
/// file's version, the decimals in Settings and the two distances.
type NearCache = ((u64, [u64; 3]), Vec<[[f64; 3]; 2]>);

/// What subfiles draw: see [`Surroundings`].
pub(super) struct SubGeometry {
    lines: tools::Segments,
    conds: tools::CondLines,
    pub faces: tools::Triangles,
    owners: Vec<u32>,
}

impl SubGeometry {
    fn get(&self) -> Surroundings<'_> {
        Surroundings { lines: &self.lines, conds: &self.conds, faces: &self.faces, owners: &self.owners }
    }
}

const SUB_OPTION: &str = "Also on open edges of subfiles";
const SUB_HOVER: &str = "Shows where a subfile or primitive is not joined to anything: a gap, or a T-junction.";
const NEAR_HOVER: &str = "Orange rings in the 3D view where two vertices are this close without being the same. Gaps that come only from rounding to the decimals the part uses do not count. The ends of one edge do not count.";

fn match_field(ui: &mut egui::Ui, v: &mut f64) -> bool {
    ui.add(egui::DragValue::new(v).range(0.0001..=0.1).speed(0.0002).max_decimals(4).suffix(" LDU"))
        .on_hover_text("Vertices closer than this count as one. Larger: small gaps are taken as joined. Smaller: they get edge lines as open boundaries.")
        .changed()
}

const AXES: [&str; 3] = ["X", "Y", "Z"];

/// A choice of axis, or none; `none` names that.
fn axis_choice(ui: &mut egui::Ui, id: &str, none: &str, now: &mut Option<usize>) -> bool {
    let name = |a: Option<usize>| a.map_or(none, |k| AXES[k]).to_string();
    egui::ComboBox::from_id_salt(id)
        .selected_text(name(*now))
        .show_ui(ui, |ui| [None, Some(0), Some(1), Some(2)].into_iter().fold(false, |c, a| ui.selectable_value(now, a, name(a)).changed() | c))
        .inner
        .unwrap_or(false)
}

/// The rows Flatten and Make round share.
fn even_rows(ui: &mut egui::Ui, move_border: &mut bool, limit: &mut f64, note: &str) -> bool {
    ui.label("Move at most");
    let mut changed = ui
        .add(egui::DragValue::new(limit).range(0.0..=1000.0).speed(0.01).max_decimals(3).suffix(" LDU"))
        .on_hover_text("Points farther off than this stay where they are")
        .changed();
    ui.end_row();
    ui.label("");
    changed |= ui
        .checkbox(move_border, "Move the border too")
        .on_hover_text("Points shared with faces that are not selected. Those faces follow. Points on a subfile always stay")
        .changed();
    ui.end_row();
    ui.label("");
    ui.add(egui::Label::new(egui::RichText::new(note).weak()).wrap());
    ui.end_row();
    changed
}

fn flatten_rows(ui: &mut egui::Ui, g: &mut GeoState) -> bool {
    let mut changed = false;
    let o = &mut g.flatten;
    ui.label("Plane");
    let square = |k: usize| format!("Square to {}", AXES[k]);
    let now = match o.plane {
        None => "Worked out".to_string(),
        Some(t) if t == Tilt::square(t.facing) => square(t.facing),
        Some(_) => "Typed".to_string(),
    };
    egui::ComboBox::from_id_salt("flatten-plane").selected_text(now).show_ui(ui, |ui| {
        let all = [None, Some(0), Some(1), Some(2)].map(|k| (k.map(Tilt::square), k.map_or("Worked out".to_string(), square)));
        for (p, name) in all {
            changed |= ui.selectable_value(&mut o.plane, p, name).changed();
        }
    });
    ui.end_row();
    if let Some(shown) = o.plane.or(g.plane) {
        for k in shown.about() {
            ui.label(format!("Turned about {}", AXES[k]));
            let mut t = shown;
            let field = egui::DragValue::new(&mut t.turned[k]).range(-89.0..=89.0).speed(0.1).max_decimals(3).suffix("°");
            if ui.add(field).on_hover_text(format!("From facing {} straight", AXES[shown.facing])).changed() {
                o.plane = Some(t);
                changed = true;
            }
            ui.end_row();
        }
    }
    ui.label("Move points");
    changed |= axis_choice(ui, "flatten-along", "The shortest way", &mut o.along);
    ui.end_row();
    changed | even_rows(ui, &mut o.move_border, &mut o.limit, &g.evened)
}

fn round_rows(ui: &mut egui::Ui, g: &mut GeoState) -> bool {
    let mut changed = false;
    let o = &mut g.round;
    ui.label("Shape");
    let name = |s: Shape| if s == Shape::Head { "Minifig head" } else { "Cylinder" };
    let now = if g.cylinder.is_some() { Shape::Cylinder } else { Shape::Head };
    let shown = o.shape.map_or_else(|| format!("Worked out: {}", name(now).to_lowercase()), |s| name(s).to_string());
    egui::ComboBox::from_id_salt("round-shape").selected_text(shown).show_ui(ui, |ui| {
        for (s, n) in [(None, "Worked out"), (Some(Shape::Cylinder), name(Shape::Cylinder)), (Some(Shape::Head), name(Shape::Head))] {
            changed |= ui.selectable_value(&mut o.shape, s, n).changed();
        }
    });
    ui.end_row();
    if g.cylinder.is_none() {
        // A head is where it is, and as big.
        return changed | even_rows(ui, &mut o.move_border, &mut o.limit, &g.evened);
    }
    ui.label("Axis");
    let mut axis = o.axis;
    let worked_out = g.cylinder.filter(|_| o.axis.is_none()).map_or("Worked out".to_string(), |c| format!("Worked out: {}", AXES[c.axis]));
    if axis_choice(ui, "round-axis", &worked_out, &mut axis) {
        // Another cylinder altogether.
        *o = RoundOptions { axis, middle: None, radius: None, ..*o };
        changed = true;
    }
    ui.end_row();
    if let Some(c) = g.cylinder.filter(|_| !changed) {
        ui.label("Middle");
        ui.horizontal(|ui| {
            let mut m = o.middle.unwrap_or(c.middle);
            let mut moved = false;
            for k in (0..3).filter(|k| *k != c.axis) {
                moved |= ui.add(egui::DragValue::new(&mut m[k]).speed(0.05).max_decimals(4).prefix(format!("{} ", AXES[k]))).changed();
            }
            if moved {
                (o.axis, o.middle) = (Some(c.axis), Some(m));
                changed = true;
            }
        });
        ui.end_row();
        ui.label("Radius");
        let mut r = o.radius.unwrap_or(c.radius);
        if ui
            .add(egui::DragValue::new(&mut r).range(0.01..=10000.0).speed(0.05).max_decimals(4))
            .on_hover_text("To the corners, as the scale of a primitive")
            .changed()
        {
            // The axis and middle it was seen with stay.
            (o.axis, o.middle, o.radius) = (Some(c.axis), Some(o.middle.unwrap_or(c.middle)), Some(r));
            changed = true;
        }
        ui.end_row();
    }
    ui.label("Sides");
    egui::ComboBox::from_id_salt("round-sides").selected_text(o.sides.to_string()).show_ui(ui, |ui| {
        for n in [8, 16, 32, 48] {
            changed |= ui.selectable_value(&mut o.sides, n, n.to_string()).changed();
        }
    });
    ui.end_row();
    changed | even_rows(ui, &mut o.move_border, &mut o.limit, &g.evened)
}

/// The geometry a split, subdivide, smooth, flatten or make round acts on.
#[derive(Clone, Debug)]
pub enum MeshInput {
    Edges(Vec<(Vertex, Vertex)>),
    /// Document lines of triangles and quads.
    Faces(BTreeSet<usize>),
    Verts(Vec<Vertex>),
    /// Flatten and make round.
    Points(Box<Points>),
}

const HEAD_OPTION: &str = "Conditional lines as on the plain head";
const HEAD_HOVER: &str = "This file is a minifig head: conditional lines go only where the plain head folds, not on the folds of the print.";

impl Default for GeoState {
    fn default() -> Self {
        GeoState {
            selection_only: false,
            edger: EdgerOptions { head: true, ..Default::default() },
            unify_tolerance: 0.001,
            near_miss: 0.01,
            rectifier: RectifierOptions::default(),
            slice_axis: 0,
            slice_at: 0.0,
            intersect: IntersectOptions::default(),
            build: Default::default(),
            last: None,
            last_open: true,
            split_cuts: 1,
            subdiv: SubdivOptions::default(),
            smooth: SmoothOptions::default(),
            flatten: FlattenOptions::default(),
            round: RoundOptions::default(),
            plane: None,
            cylinder: None,
            evened: String::new(),
            mesh_input: None,
            rerun: false,
            near_cache: None,
            new_conds: None,
        }
    }
}

impl App {
    /// The lines a tool should act on, or `Err` with a message when the
    /// selection is required but empty.
    fn geo_scope(&self) -> Result<Option<BTreeSet<usize>>, String> {
        if !self.geo.selection_only {
            return Ok(None);
        }
        let lines = self.target_lines();
        if lines.is_empty() { Err("Select some lines first, or untick \"Selection only\"".into()) } else { Ok(Some(lines)) }
    }

    fn run_tool(&mut self, label: &str, make: impl FnOnce(&Self, Option<&BTreeSet<usize>>) -> ToolResult) {
        let scope = match self.geo_scope() {
            Ok(s) => s,
            Err(e) => {
                self.status = e;
                return;
            }
        };
        let r = make(self, scope.as_ref());
        self.commit_edits(&r.edits, label);
        self.status = r.summary;
    }

    /// The file is a minifig head by its name (3626..., 28621...) or shape.
    fn is_head(&self) -> bool {
        ldps_core::head::is_head_name(&self.file_name()) || ldps_core::head::is_head_shape(&self.doc)
    }

    /// The Edger's options for this file: the ones for heads only on a head.
    pub(super) fn edger_options(&self) -> EdgerOptions {
        EdgerOptions { head: self.geo.edger.head && self.is_head(), ..self.geo.edger }
    }

    /// What referenced subfiles draw, so the edger sees primitives as
    /// neighbours and does not repeat their lines.
    pub(super) fn surroundings(&self) -> SubGeometry {
        let from_ref = |s: u32| matches!(self.doc.lines.get(s as usize).map(|l| &l.kind), Some(Kind::Ref(_)));
        let lines = self.mesh.lines.iter().filter(|l| from_ref(l.source)).map(|l| l.p).collect();
        let conds = self.mesh.conds.iter().filter(|c| from_ref(c.source)).map(|c| c.p).collect();
        let (faces, owners) = self.mesh.tris.iter().filter(|t| from_ref(t.source)).map(|t| (t.p, t.source)).unzip();
        SubGeometry { lines, conds, faces, owners }
    }

    /// Turn the selected edge lines into conditional lines, or the other way
    /// round. In vertex and edge mode: the lines with both ends selected.
    pub(super) fn convert_lines(&mut self, to_conds: bool) {
        let mut lines = self.sel.lines.clone();
        let ends = |v: &[ldps_core::model::Vertex]| v[..2].iter().all(|x| self.sel.verts.contains(x));
        lines.extend(self.doc.lines.iter().enumerate().filter(|(_, l)| matches!(&l.kind, Kind::Line(_) | Kind::Cond(_)) && ends(l.kind.vertices())).map(|(i, _)| i));
        let wanted = |k: &Kind| if to_conds { matches!(k, Kind::Line(_)) } else { matches!(k, Kind::Cond(_)) };
        lines.retain(|&i| self.doc.lines.get(i).is_some_and(|l| wanted(&l.kind)));
        let (from, to) = if to_conds { ("edge", "conditional") } else { ("conditional", "edge") };
        if lines.is_empty() {
            self.status = format!("Select the {from} lines to turn into {to} lines first");
            return;
        }
        let r = if to_conds {
            tools::edges_to_conds(&self.doc, &lines, &self.surroundings().faces, self.geo.edger.match_dist, self.building())
        } else {
            tools::conds_to_edges(&self.doc, &lines)
        };
        let version = self.version;
        if !r.edits.is_empty() {
            let selected = super::tools::lines_after(&self.sel.lines, &r.edits);
            self.commit_edits(&r.edits, if to_conds { "Edge to conditional lines" } else { "Conditional to edge lines" });
            if self.version == version {
                return; // Refused; the status says why.
            }
            self.sel.lines = selected;
            // As after the Edger: show the new ones until something else is done.
            self.geo.new_conds = (to_conds && r.changed > 0).then(|| (self.version, self.sel.clone()));
        }
        let mut s = format!("{} {from} line(s) turned into {to} lines", r.changed);
        for (n, why) in [
            (r.already, "removed, as there was one there already"),
            (r.border, "left: no two faces meet there"),
            (r.crowded, "left: more than two faces meet there"),
            (r.flat, "left: the faces are flat there"),
        ] {
            if n > 0 {
                s += &format!("; {n} {why}");
            }
        }
        self.status = s;
    }

    fn run_edger(&mut self) {
        let around = self.surroundings();
        let (opts, p) = (self.edger_options(), self.building());
        self.run_tool("Edger", |app, scope| tools::edger(&app.doc, scope, around.get(), opts, p));
    }

    fn run_unificator(&mut self) {
        let (tol, p) = (self.geo.unify_tolerance, self.building());
        let (fixed, _) = self.tjunction_around();
        self.run_tool("Unificator", |app, scope| tools::unify(&app.doc, scope, &fixed, tol, p));
    }

    /// Pairs of vertices that nearly meet: farther apart than rounding to the
    /// decimals the file uses explains, but closer than the distance set in Geometry
    /// tools. Not only those the Edger tells apart: a smaller gap is still one
    /// that shows close up (issue 27).
    pub(super) fn near_misses(&mut self) -> &[[[f64; 3]; 2]] {
        let from = self.geo.edger.match_dist;
        let key = (self.version, [f64::from(self.config.precision.coords), from, self.geo.near_miss].map(f64::to_bits));
        if self.geo.near_cache.as_ref().is_none_or(|c| c.0 != key) {
            let mut points: Vec<([f64; 3], Option<u32>)> = self.vertices().iter().map(|v| (v.f(), None)).collect();
            let from_ref = |s: u32| matches!(self.doc.lines.get(s as usize).map(|l| &l.kind), Some(Kind::Ref(_)));
            let mut seen = std::collections::HashSet::new();
            let corners = self.mesh.tris.iter().filter(|t| from_ref(t.source)).flat_map(|t| t.p.map(|p| (p, Some(t.source))));
            points.extend(corners.filter(|(p, s)| seen.insert((p.map(f64::to_bits), *s))));
            let rounding = self.rounding();
            let found = tools::near_misses(&self.doc, &points, rounding, from, self.geo.near_miss);
            self.geo.near_cache = Some((key, found));
        }
        &self.geo.near_cache.as_ref().unwrap().1
    }

    /// The most that rounding moves a coordinate, with as many decimals as
    /// this file uses, up to the final ones in Settings: what lies closer
    /// is the same point once the part is rounded.
    fn rounding(&mut self) -> f64 {
        let used = self.vertices().iter().flat_map(|v| [v.x, v.y, v.z]).map(|d| d.decimals()).max().unwrap_or(0);
        0.5 * 10f64.powi(-(used.min(self.config.precision.coords) as i32))
    }

    /// Mark the vertices that almost meet: the switch, and how many there are.
    fn near_miss_row(&mut self, ui: &mut egui::Ui) {
        let n = if self.settings.show_near_misses { self.near_misses().len() } else { 0 };
        let text = if self.settings.show_near_misses { format!("Mark vertices that almost meet ({n})") } else { "Mark vertices that almost meet".into() };
        ui.horizontal_wrapped(|ui| {
            if ui.checkbox(&mut self.settings.show_near_misses, text).on_hover_text(NEAR_HOVER).changed() {
                self.save_settings();
            }
        });
        if self.settings.show_near_misses {
            ui.horizontal_wrapped(|ui| {
                ui.label("Up to");
                let from = 0.0001;
                ui.add(egui::DragValue::new(&mut self.geo.near_miss).range(from..=1.0).speed(0.001).max_decimals(4).suffix(" LDU")).on_hover_text(NEAR_HOVER);
            });
        }
    }

    /// What referenced subfiles draw, for the T-junction tools: their
    /// vertices, and their edge lines (which hide a crack).
    pub(super) fn tjunction_around(&self) -> (Vec<[f64; 3]>, tools::Segments) {
        let from_ref = |s: u32| matches!(self.doc.lines.get(s as usize).map(|l| &l.kind), Some(Kind::Ref(_)));
        let mut points: Vec<[f64; 3]> = vec![];
        for t in self.mesh.tris.iter().filter(|t| from_ref(t.source)) {
            points.extend(t.p);
        }
        let mut lines = vec![];
        for l in self.mesh.lines.iter().filter(|l| from_ref(l.source)) {
            points.extend(l.p);
            lines.push(l.p);
        }
        (points, lines)
    }

    fn tjunction_options(&self, all: bool) -> TOptions {
        TOptions { all, ..Default::default() }
    }

    /// Select the faces with risky T-junctions and say how many there are.
    pub(super) fn find_tjunctions(&mut self) {
        let scope = match self.geo_scope() {
            Ok(s) => s,
            Err(e) => {
                self.status = e;
                return;
            }
        };
        let (points, lines) = self.tjunction_around();
        let around = Around { points: &points, lines: &lines };
        let p = self.building().coords;
        let all = tjunction::find(&self.doc, scope.as_ref(), around, self.tjunction_options(true), p);
        let risky: BTreeSet<usize> = all.iter().filter(|t| t.risky()).map(|t| t.line).collect();
        let n = all.iter().filter(|t| t.risky()).count();
        self.status = if all.is_empty() {
            "T-junctions: none found".into()
        } else {
            format!(
                "T-junctions: {n} just off an edge on {} face(s), selected; {} more exactly on an edge or along an edge line",
                risky.len(),
                all.len() - n
            )
        };
        if !risky.is_empty() {
            self.sel.lines = risky;
            self.sel.verts.clear();
        }
    }

    fn selection_centre(&self) -> Option<[f64; 3]> {
        let mut pts: Vec<[f64; 3]> = self.sel.verts.iter().map(|v| v.f()).collect();
        for &i in &self.target_lines() {
            pts.extend(self.doc.lines[i].kind.vertices().iter().map(|v| v.f()));
        }
        centre(pts)
    }

    pub(super) fn geo_ui(&mut self, ui: &mut egui::Ui) {
        {
            {
                ui.checkbox(&mut self.geo.selection_only, "Selection only")
                    .on_hover_text("Act on the selected lines (and lines using selected vertices). Otherwise: the whole file.");
                ui.separator();

                ui.strong("Edger");
                ui.horizontal_wrapped(|ui| {
                    ui.label("Hard edge from");
                    ui.add(egui::DragValue::new(&mut self.geo.edger.hard_deg).range(1.0..=179.0).speed(0.5).suffix("°"));
                })
                .response
                .on_hover_text("Faces folding by more than this get an edge line; softer folds get conditional lines.");
                ui.checkbox(&mut self.geo.edger.conditional, "Conditional lines on softer folds");
                ui.checkbox(&mut self.geo.edger.boundary, "Edge lines on open boundaries");
                if self.is_head() {
                    ui.checkbox(&mut self.geo.edger.head, HEAD_OPTION).on_hover_text(HEAD_HOVER);
                    if ui.button("Add only the head's conditional lines").on_hover_text(HEAD_HOVER).clicked() {
                        self.run_geo_now(crate::actions::Action::HeadLines);
                    }
                }
                ui.add_enabled(self.geo.edger.boundary, egui::Checkbox::new(&mut self.geo.edger.sub_boundary, SUB_OPTION)).on_hover_text(SUB_HOVER);
                ui.horizontal_wrapped(|ui| {
                    ui.label("Same vertex within");
                    match_field(ui, &mut self.geo.edger.match_dist);
                });
                if ui.button("Add missing edges").clicked() {
                    self.run_edger();
                }
                ui.separator();

                ui.strong("Unificator");
                ui.horizontal_wrapped(|ui| {
                    ui.label("Merge vertices closer than");
                    ui.add(egui::DragValue::new(&mut self.geo.unify_tolerance).range(0.0001..=1.0).speed(0.001).max_decimals(4));
                });
                if ui
                    .button("Merge close vertices")
                    .on_hover_text("Vertices near one of a subfile, or of a line that is not selected, move onto it; the others onto the cleanest of each group")
                    .clicked()
                {
                    self.run_unificator();
                }
                self.near_miss_row(ui);
                ui.separator();

                ui.strong("Rectifier");
                ui.horizontal_wrapped(|ui| {
                    ui.label("Flat within");
                    ui.add(egui::DragValue::new(&mut self.geo.rectifier.coplanar_deg).range(0.0..=10.0).speed(0.05).suffix("°"));
                });
                if ui.button("Join triangles into quads").clicked() {
                    let opts = self.geo.rectifier;
                    self.run_tool("Rectifier", |app, scope| tools::rectify(&app.doc, scope, opts));
                }
                ui.separator();

                ui.strong("Slice");
                ui.horizontal_wrapped(|ui| {
                    for (k, n) in ["X", "Y", "Z"].iter().enumerate() {
                        ui.selectable_value(&mut self.geo.slice_axis, k, *n);
                    }
                    ui.label("=");
                    let places = self.building().coords;
                    ui.add(egui::DragValue::new(&mut self.geo.slice_at).speed(0.1).max_decimals(places as usize));
                    if ui.small_button("centre").on_hover_text("Use the centre of the selection").clicked()
                        && let Some(c) = self.selection_centre()
                    {
                        let k = 10f64.powi(places as i32);
                        self.geo.slice_at = (c[self.geo.slice_axis] * k).round() / k;
                    }
                });
                if ui.button("Split along the plane").clicked() {
                    let plane = Plane::axis(self.geo.slice_axis, self.geo.slice_at);
                    let p = self.building();
                    self.run_tool("Slice", |app, scope| tools::slice(&app.doc, scope, plane, p));
                }
                ui.separator();

                ui.strong("Intersector");
                ui.label("Cuts the selected faces where they pass through other faces.");
                ui.checkbox(&mut self.geo.intersect.both_ways, "Cut the other faces too");
                ui.checkbox(&mut self.geo.intersect.edge_lines, "Edge line along each intersection");
                if ui.button("Intersect selection").clicked() {
                    let lines = self.target_lines();
                    if lines.is_empty() {
                        self.status = "Intersector: select the faces to cut first".into();
                    } else {
                        let r = tools::intersect(&self.doc, &lines, self.geo.intersect, self.building());
                        self.commit_edits(&r.edits, "Intersector");
                        self.status = r.summary;
                    }
                }
                ui.separator();

                ui.strong("T-junctions");
                ui.label("Vertices just off another face's edge, where a crack can show.");
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Find").on_hover_text("Select the faces to split").clicked() {
                        self.find_tjunctions();
                    }
                    if ui.button("Fix").on_hover_text("Split the faces at vertices just off a soft edge").clicked() {
                        self.run_geo_now(crate::actions::Action::FixTJunctions);
                    }
                    if ui.button("Fix all").on_hover_text("Also vertices exactly on an edge, and along edge lines").clicked() {
                        self.run_geo_now(crate::actions::Action::FixAllTJunctions);
                    }
                });
                self.construct_ui(ui);
            }
        }
    }

    /// Run a geometry tool from a menu or shortcut, with the current options,
    /// and offer its options in the 3D view to adjust it afterwards.
    pub(super) fn run_geo(&mut self, a: crate::actions::Action) {
        let before = self.history.undo_labels().len();
        self.run_geo_now(a);
        let after = self.history.undo_labels().len();
        self.geo.last = Some((a, after, after > before));
    }

    /// The "adjust last tool" box: the last tool's options, over the bottom
    /// left of the 3D view. Changing one runs the tool again in place of
    /// its last step.
    pub(super) fn last_tool_box(&mut self, ui: &egui::Ui, view: egui::Rect) {
        use crate::actions::Action;
        let Some((a, depth, stepped)) = self.geo.last else { return };
        if self.history.undo_labels().len() != depth || (stepped && self.history.undo_label() != Some(a.label())) {
            self.geo.last = None; // something else happened since
            return;
        }
        let mut changed = false;
        let mut close = false;
        egui::Area::new(egui::Id::unique("ldps-last-tool"))
            .pivot(egui::Align2::LEFT_BOTTOM)
            .fixed_pos(self.box_corner(view))
            .constrain_to(view)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(260.0);
                    ui.horizontal(|ui| {
                        let arrow = if self.geo.last_open { "⏷" } else { "⏵" };
                        if ui.add(egui::Button::new(egui::RichText::new(format!("{arrow} {}", a.label())).strong()).frame(false)).clicked()
                        {
                            self.geo.last_open ^= true;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            close = ui.add(egui::Button::new("🗙").frame(false)).on_hover_text("Done").clicked();
                        });
                    });
                    if !self.geo.last_open {
                        return;
                    }
                    let head = self.is_head();
                    let g = &mut self.geo;
                    let deg = |ui: &mut egui::Ui, v: &mut f64, r: std::ops::RangeInclusive<f64>| {
                        ui.add(egui::DragValue::new(v).range(r).speed(0.1).suffix("°")).changed()
                    };
                    egui::Grid::new("last-tool").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
                        match a {
                            Action::Edger => {
                                ui.label("Hard edge above");
                                changed |= deg(ui, &mut g.edger.hard_deg, 1.0..=179.0);
                                ui.end_row();
                                ui.label("Flat below");
                                changed |= deg(ui, &mut g.edger.flat_deg, 0.0..=30.0);
                                ui.end_row();
                                ui.label("");
                                changed |= ui.checkbox(&mut g.edger.conditional, "Conditional lines").changed();
                                ui.end_row();
                                ui.label("");
                                changed |= ui.checkbox(&mut g.edger.boundary, "Border lines").changed();
                                ui.end_row();
                                ui.label("");
                                changed |= ui
                                    .add_enabled(g.edger.boundary, egui::Checkbox::new(&mut g.edger.sub_boundary, "Also of subfiles"))
                                    .on_hover_text(SUB_HOVER)
                                    .changed();
                                ui.end_row();
                                ui.label("Same vertex within");
                                changed |= match_field(ui, &mut g.edger.match_dist);
                                ui.end_row();
                                if head {
                                    ui.label("");
                                    changed |= ui.checkbox(&mut g.edger.head, HEAD_OPTION).on_hover_text(HEAD_HOVER).changed();
                                    ui.end_row();
                                }
                            }
                            Action::Unificator => {
                                ui.label("Merge closer than");
                                changed |= ui
                                    .add(egui::DragValue::new(&mut g.unify_tolerance).range(0.0001..=1.0).speed(0.001).max_decimals(4))
                                    .changed();
                                ui.end_row();
                            }
                            Action::Rectifier => {
                                ui.label("Flat within");
                                changed |= deg(ui, &mut g.rectifier.coplanar_deg, 0.0..=10.0);
                                ui.end_row();
                            }
                            Action::Slice => {
                                ui.label("Axis");
                                ui.horizontal(|ui| {
                                    for (k, n) in ["X", "Y", "Z"].iter().enumerate() {
                                        changed |= ui.selectable_value(&mut g.slice_axis, k, *n).changed();
                                    }
                                });
                                ui.end_row();
                                ui.label("At");
                                changed |= ui.add(egui::DragValue::new(&mut g.slice_at).speed(0.1).max_decimals(4)).changed();
                                ui.end_row();
                            }
                            Action::Intersector => {
                                ui.label("");
                                changed |= ui.checkbox(&mut g.intersect.both_ways, "Cut the other faces too").changed();
                                ui.end_row();
                                ui.label("");
                                changed |= ui.checkbox(&mut g.intersect.edge_lines, "Edge line along cuts").changed();
                                ui.end_row();
                            }
                            Action::SplitEdges => {
                                ui.label("Cuts");
                                changed |= ui.add(egui::DragValue::new(&mut g.split_cuts).range(1..=32).speed(0.1)).changed();
                                ui.end_row();
                            }
                            Action::Subdivide => {
                                ui.label("Method");
                                changed |= egui::ComboBox::from_id_salt("last-subdiv-method")
                                    .selected_text(g.subdiv.method.label())
                                    .show_ui(ui, |ui| {
                                        Method::ALL
                                            .iter()
                                            .fold(false, |c, m| ui.selectable_value(&mut g.subdiv.method, *m, m.label()).changed() | c)
                                    })
                                    .inner
                                    .unwrap_or(false);
                                ui.end_row();
                                ui.label("Levels");
                                changed |= ui.add(egui::DragValue::new(&mut g.subdiv.levels).range(1..=4).speed(0.05)).changed();
                                ui.end_row();
                                ui.label("");
                                changed |= ui
                                    .checkbox(&mut g.subdiv.add_lines, "Lines on new edges")
                                    .on_hover_text("Run the Edger on the new faces: conditional lines on soft folds, edge lines on hard ones")
                                    .changed();
                                ui.end_row();
                            }
                            Action::SmoothVertices => {
                                ui.label("Factor");
                                changed |= ui.add(egui::Slider::new(&mut g.smooth.factor, 0.0..=1.0).step_by(0.01)).changed();
                                ui.end_row();
                                ui.label("Repeat");
                                changed |= ui.add(egui::DragValue::new(&mut g.smooth.iterations).range(1..=100).speed(0.1)).changed();
                                ui.end_row();
                            }
                            Action::Flatten => changed |= flatten_rows(ui, g),
                            Action::MakeRound => changed |= round_rows(ui, g),
                            _ => {}
                        }
                        if matches!(a, Action::SplitEdges | Action::Subdivide | Action::SmoothVertices | Action::Flatten | Action::MakeRound) {
                            return;
                        }
                        ui.label("Scope");
                        changed |= egui::ComboBox::from_id_salt("last-scope")
                            .selected_text(if g.selection_only { "Selection" } else { "Whole file" })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut g.selection_only, false, "Whole file").changed()
                                    | ui.selectable_value(&mut g.selection_only, true, "Selection").changed()
                            })
                            .inner
                            .unwrap_or(false);
                        ui.end_row();
                    });
                });
            });
        if close {
            self.geo.last = None;
            self.geo.new_conds = None;
        } else if changed {
            self.adjust_last_tool();
        }
    }

    /// Run the last tool again, with its options as they are now, in place
    /// of its last step (and on the same geometry for split, subdivide and
    /// smooth).
    pub(super) fn adjust_last_tool(&mut self) {
        let Some((a, _, stepped)) = self.geo.last else { return };
        if stepped {
            self.undo();
        }
        self.geo.rerun = true;
        self.run_geo(a);
        self.geo.rerun = false;
    }

    fn cond_count(&self) -> usize {
        self.doc.lines.iter().filter(|l| matches!(l.kind, Kind::Cond(_))).count()
    }

    /// Is the user adding conditional lines by hand, or did a tool just add
    /// some (until the next edit or selection)? The view then shows them all.
    pub(super) fn adding_conds(&self) -> bool {
        let d = &self.tools.draw;
        (d.on && d.add == Some(super::add::AddKind::Cond)) || self.geo.new_conds.as_ref().is_some_and(|(v, s)| *v == self.version && *s == self.sel)
    }

    fn run_geo_now(&mut self, a: crate::actions::Action) {
        let before = self.cond_count();
        self.run_geo_tool(a);
        self.geo.new_conds = (self.cond_count() > before).then(|| (self.version, self.sel.clone()));
    }

    fn run_geo_tool(&mut self, a: crate::actions::Action) {
        use crate::actions::Action;
        match a {
            Action::Edger => {
                self.run_edger();
            }
            Action::HeadLines => {
                let around = self.surroundings();
                let p = self.building();
                self.run_tool("Head lines", |app, scope| ldps_core::head::head_lines(&app.doc, scope, around.get(), p));
            }
            Action::Unificator => {
                self.run_unificator();
            }
            Action::Rectifier => {
                let opts = self.geo.rectifier;
                self.run_tool("Rectifier", |app, scope| tools::rectify(&app.doc, scope, opts));
            }
            Action::Slice => {
                let plane = Plane::axis(self.geo.slice_axis, self.geo.slice_at);
                let p = self.building();
                self.run_tool("Slice", |app, scope| tools::slice(&app.doc, scope, plane, p));
            }
            Action::Intersector => {
                let lines = self.target_lines();
                if lines.is_empty() {
                    self.status = "Intersector: select the faces to cut first".into();
                } else {
                    let r = tools::intersect(&self.doc, &lines, self.geo.intersect, self.building());
                    self.commit_edits(&r.edits, "Intersector");
                    self.status = r.summary;
                }
            }
            Action::FixTJunctions | Action::FixAllTJunctions => {
                let (points, lines) = self.tjunction_around();
                let opts = self.tjunction_options(a == Action::FixAllTJunctions);
                let p = self.building().coords;
                self.run_tool(a.label(), |app, scope| {
                    tjunction::fix(&app.doc, scope, Around { points: &points, lines: &lines }, opts, p)
                });
            }
            Action::SplitEdges | Action::Subdivide | Action::SmoothVertices => self.run_mesh_tool(a),
            Action::Flatten | Action::MakeRound => self.run_even(a),
            _ => {}
        }
    }

    /// What a split, subdivide or smooth acts on: the selection, or (when
    /// adjusting it) what it acted on before.
    fn mesh_input(&mut self, a: crate::actions::Action) -> MeshInput {
        use crate::actions::Action;
        if self.geo.rerun
            && let Some(i) = &self.geo.mesh_input
        {
            return i.clone();
        }
        let t = self.topo();
        let input = match a {
            Action::SplitEdges => {
                let mut es: Vec<(Vertex, Vertex)> =
                    self.sel_edges(&t).into_iter().map(|e| (t.verts[t.edges[e].a], t.verts[t.edges[e].b])).collect();
                es.sort_by(|x, y| (x.0.f(), x.1.f()).partial_cmp(&(y.0.f(), y.1.f())).unwrap_or(std::cmp::Ordering::Equal));
                MeshInput::Edges(es)
            }
            Action::Subdivide => {
                let faces: BTreeSet<usize> = self.sel_faces(&t).into_iter().map(|f| t.faces[f].line).collect();
                self.geo.subdiv.method = subdiv::auto_method(&self.doc, &faces);
                MeshInput::Faces(faces)
            }
            Action::Flatten | Action::MakeRound => {
                let around = self.surroundings();
                let faces: BTreeSet<usize> =
                    self.sel.lines.iter().copied().filter(|&i| matches!(self.doc.lines.get(i).map(|l| &l.kind), Some(Kind::Tri(_) | Kind::Quad(_)))).collect();
                MeshInput::Points(Box::new(if self.sel.verts.is_empty() && !faces.is_empty() {
                    Points::of_faces(&self.doc, &faces, &around.faces)
                } else {
                    let mut vs = self.sel.verts.clone();
                    // Lines: their ends, not a conditional line's control points.
                    for l in self.sel.lines.iter().filter_map(|&i| self.doc.lines.get(i)) {
                        if let Kind::Line(_) | Kind::Cond(_) = l.kind {
                            vs.extend(&l.kind.vertices()[..2]);
                        }
                    }
                    Points::of_vertices(&self.doc, &vs, &around.faces)
                }))
            }
            _ => {
                let mut vs = self.sel.verts.clone();
                if vs.is_empty() {
                    for &i in &self.target_lines() {
                        for v in self.doc.lines[i].kind.vertices() {
                            if !vs.contains(v) {
                                vs.push(*v);
                            }
                        }
                    }
                }
                MeshInput::Verts(vs)
            }
        };
        self.geo.mesh_input = Some(input.clone());
        input
    }

    /// Flatten or make round, as one undo step. Everything but how far
    /// points may go and the number of sides is worked out anew each time.
    fn run_even(&mut self, a: crate::actions::Action) {
        let label = a.label();
        let places = self.building().coords;
        if !self.geo.rerun {
            let is_head = self.is_head();
            let g = &mut self.geo;
            g.flatten = FlattenOptions { limit: g.flatten.limit, ..Default::default() };
            g.round = RoundOptions { limit: g.round.limit, sides: g.round.sides, is_head, ..Default::default() };
            (g.plane, g.cylinder) = (None, None);
        }
        let MeshInput::Points(p) = self.mesh_input(a) else { return };
        if p.picked.is_empty() {
            self.geo.evened = "Select faces or vertices first".into();
            self.status = format!("{label}: select faces or vertices first");
            return;
        }
        let made = if a == crate::actions::Action::Flatten {
            flatten::flatten(&self.doc, &p, self.geo.flatten, places).map(|(e, t)| {
                self.geo.plane = Some(t);
                e
            })
        } else {
            flatten::make_round(&self.doc, &p, self.geo.round, places).map(|(e, c)| {
                self.geo.cylinder = c;
                e
            })
        };
        let text = match &made {
            Ok(e) => e.summary(),
            Err(e) => e.clone(),
        };
        self.status = format!("{label}: {text}");
        self.geo.evened = text;
        let Ok(e) = made else { return };
        if e.edits.is_empty() {
            return;
        }
        let status = std::mem::take(&mut self.status);
        // The lines stay the same lines, so selected faces stay selected.
        let mut sel = self.sel.clone();
        if !sel.verts.is_empty() {
            sel.verts = e.verts;
        }
        self.commit_edits(&e.edits, label);
        self.sel = sel;
        self.status = status;
    }

    /// Split edges, subdivide or smooth, as one undo step; the result is selected.
    fn run_mesh_tool(&mut self, a: crate::actions::Action) {
        let label = a.label();
        let places = self.building().coords;
        let (edits, verts, summary) = match self.mesh_input(a) {
            MeshInput::Edges(es) if es.is_empty() => {
                self.status = format!("{label}: select edges first");
                return;
            }
            MeshInput::Edges(es) => {
                let r = subdiv::split_edges(&self.doc, &es, self.geo.split_cuts, places);
                (r.edits, r.verts, format!("{label}: {} edge(s), {} new point(s)", es.len(), r.made))
            }
            MeshInput::Faces(fs) => match subdiv::subdivide(&self.doc, &fs, self.geo.subdiv, self.building()) {
                Ok(r) => {
                    let s = format!("{label}: {} face(s) into {} ({})", fs.len(), r.faces, self.geo.subdiv.method.label());
                    (r.edits, r.verts, s)
                }
                Err(e) => {
                    self.status = e;
                    return;
                }
            },
            MeshInput::Points(_) => return, // `run_even` does those
            MeshInput::Verts(vs) if vs.is_empty() => {
                self.status = format!("{label}: select vertices first");
                return;
            }
            MeshInput::Verts(vs) => {
                let r = subdiv::smooth(&self.doc, &vs, self.geo.smooth, places);
                (r.edits, r.verts, format!("{label}: {} vertex(es)", vs.len()))
            }
        };
        if edits.is_empty() {
            self.status = format!("{label}: nothing to change");
            return;
        }
        self.commit_edits(&edits, label);
        self.status = summary;
        // Select the result: its vertices, or in line mode the lines made of them.
        let set: std::collections::HashSet<Vertex> = verts.iter().copied().collect();
        if self.tools.mode == super::tools::EditMode::Primitives {
            let lines = (0..self.doc.lines.len()).filter(|&i| {
                let l = &self.doc.lines[i];
                matches!(l.kind, Kind::Tri(_) | Kind::Quad(_) | Kind::Line(_)) && l.kind.vertices().iter().all(|v| set.contains(v))
            });
            self.sel = super::tools::Selection { lines: lines.collect(), ..Default::default() };
        } else {
            self.sel = super::tools::Selection { verts, ..Default::default() };
        }
    }
}
