//! The Primitives panel: describe a circular shape (what, where, how big, how
//! much of a circle) and get the primitive lines that draw it, with the file
//! names, scaling and splitting worked out by `ldps_core::primitives`.

use super::App;
use eframe::egui;
use egui::{Color32, RichText};
use ldps_core::model::TextEdit;
use ldps_core::primitives::{Family, GENERATED, Resolution, Shape, Suggestion, circle_through, generate, suggest};

type V3 = [f64; 3];

/// The six directions an axis can snap to.
const AXES: [(&str, V3); 6] = [
    ("+X", [1.0, 0.0, 0.0]),
    ("-X", [-1.0, 0.0, 0.0]),
    ("+Y", [0.0, 1.0, 0.0]),
    ("-Y", [0.0, -1.0, 0.0]),
    ("+Z", [0.0, 0.0, 1.0]),
    ("-Z", [0.0, 0.0, -1.0]),
];

/// Where 0° is for an axis: +X, or +Z for the X axis.
fn default_start(axis: V3) -> V3 {
    if axis[0].abs() > 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] }
}

pub struct PrimState {
    pub shape: Shape,
    /// None: automatic.
    resolution: Option<Resolution>,
    colour: String,
    result: Option<Result<Suggestion, String>>,
    /// What the result was made from, to remake it only when something changes.
    key: String,
    /// The Primgen section is open.
    pub show_primgen: bool,
    gen_family: Family,
    gen_res: Resolution,
    gen_n: u32,
    gen_k: u32,
    pub find: super::findprims::FindState,
}

impl Default for PrimState {
    fn default() -> Self {
        let axis = [0.0, 1.0, 0.0];
        PrimState {
            shape: Shape {
                family: Family::Cylinder,
                resolution: None,
                centre: [0.0; 3],
                axis,
                start_dir: default_start(axis),
                start_deg: 0.0,
                sweep_deg: 360.0,
                outer: 10.0,
                inner: 6.0,
                height: 4.0,
            },
            resolution: None,
            colour: "16".into(),
            result: None,
            key: String::new(),
            show_primgen: false,
            gen_family: Family::Cylinder,
            gen_res: Resolution::Standard,
            gen_n: 4,
            gen_k: 1,
            find: Default::default(),
        }
    }
}

fn v3(a: V3, b: V3, f: impl Fn(f64, f64) -> f64) -> V3 {
    [f(a[0], b[0]), f(a[1], b[1]), f(a[2], b[2])]
}
fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn norm(a: V3) -> V3 {
    let l = dot(a, a).sqrt().max(1e-12);
    [a[0] / l, a[1] / l, a[2] / l]
}

/// Angle of `p` around `centre`, in the frame of `axis` and `start_dir`,
/// in degrees 0..360 the way an arc sweeps.
fn angle_of(p: V3, centre: V3, axis: V3, start_dir: V3) -> f64 {
    let d = v3(p, centre, |a, b| a - b);
    let v = cross(start_dir, axis);
    dot(d, v).atan2(dot(d, start_dir)).to_degrees().rem_euclid(360.0)
}

/// Round to a multiple of 7.5° when within a hair of one.
fn tidy(deg: f64) -> f64 {
    let r = (deg / 7.5).round() * 7.5;
    if (deg - r).abs() < 1e-3 { r } else { deg }
}

impl App {
    /// Fill the shape from the selected vertices (or the selected lines'
    /// vertices): centre, radius and axis from a circle through them, and the
    /// arc from how far round they go.
    fn prims_from_selection(&mut self) {
        let mut pts: Vec<V3> = self.sel.verts.iter().map(|v| v.f()).collect();
        if pts.is_empty() {
            for &i in &self.sel.lines {
                if let Some(l) = self.doc.lines.get(i) {
                    // Conditional lines: only their end points are on the circle.
                    let n = if matches!(l.kind, ldps_core::model::Kind::Cond(_)) { 2 } else { 4 };
                    pts.extend(l.kind.vertices().iter().take(n).map(|v| v.f()));
                }
            }
        }
        pts.dedup_by(|a, b| v3(*a, *b, |x, y| x - y).iter().all(|d| d.abs() < 1e-9));
        let mut uniq: Vec<V3> = vec![];
        for p in pts {
            if !uniq.iter().any(|q| v3(p, *q, |x, y| x - y).iter().all(|d| d.abs() < 1e-9)) {
                uniq.push(p);
            }
        }
        if uniq.len() == 1 {
            self.panes.prims.shape.centre = uniq[0];
            self.set_status("Primitive centred on the selected vertex");
            return;
        }
        // Three points far enough apart to define the circle.
        let fit = (2..uniq.len()).find_map(|k| circle_through(uniq[0], uniq[1], uniq[k]));
        let Some((centre, radius, normal)) = fit else {
            self.set_status("Select one vertex (centre) or three or more on a circle");
            return;
        };
        let off: f64 = uniq
            .iter()
            .map(|p| (dot(v3(*p, centre, |a, b| a - b), v3(*p, centre, |a, b| a - b)).sqrt() - radius).abs())
            .fold(0.0, f64::max);
        // Points right on a circle give it exactly; rounded ones do not.
        let k = 10f64.powi(if off < 1e-7 { self.building().coords } else { 4 } as i32);
        let s = &mut self.panes.prims.shape;
        // Snap the axis to X, Y or Z when it is one; keep its sign if it matches.
        let mut axis = AXES.iter().map(|a| a.1).find(|a| dot(*a, normal) > 0.9999).unwrap_or(normal);
        if dot(axis, s.axis) < 0.0 && AXES.iter().any(|a| dot(a.1, axis) > 0.9999) {
            axis = axis.map(|x| -x);
        }
        let start_dir =
            if AXES.iter().any(|a| dot(a.1, axis) > 0.9999) { default_start(axis) } else { norm(v3(uniq[0], centre, |a, b| a - b)) };
        // The arc: everything except the biggest gap between the points.
        let mut angles: Vec<f64> = uniq.iter().map(|p| angle_of(*p, centre, axis, start_dir)).collect();
        angles.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let n = angles.len();
        let (gap_at, gap) =
            (0..n).map(|i| (i, (angles[(i + 1) % n] - angles[i]).rem_euclid(360.0))).max_by(|a, b| a.1.partial_cmp(&b.1).unwrap()).unwrap();
        // Points spread evenly all the way round make a full circle.
        let full = gap <= 360.0 / n as f64 + 1e-6 && n >= 8;
        s.centre = centre.map(|c| (c * k).round() / k);
        s.axis = axis;
        s.start_dir = start_dir;
        s.outer = (radius * k).round() / k;
        if s.family.has_inner() && s.inner >= s.outer {
            s.inner = 0.0;
        }
        if full {
            s.start_deg = 0.0;
            s.sweep_deg = 360.0;
        } else {
            s.start_deg = tidy(angles[(gap_at + 1) % n]);
            s.sweep_deg = tidy(360.0 - gap);
        }
        let msg = if off > 1e-3 {
            format!("Fitted a circle of radius {:.4}; some points are up to {off:.4} off it", radius)
        } else {
            format!("Fitted a circle of radius {:.4} through {} points", radius, uniq.len())
        };
        self.set_status(msg);
    }

    /// Turn the shape round: the axis the other way (the same arc).
    fn prims_flip_axis(&mut self) {
        let s = &mut self.panes.prims.shape;
        s.axis = s.axis.map(|x| -x);
        // Mirroring the frame reverses the sweep: the arc now starts at its old end.
        s.start_deg = (-(s.start_deg + s.sweep_deg)).rem_euclid(360.0);
        if AXES.iter().any(|a| dot(a.1, s.axis) > 0.9999) {
            let old = s.start_dir;
            s.start_dir = default_start(s.axis);
            if dot(old, s.start_dir) < 0.9999 {
                s.start_deg = 0.0;
            }
        }
    }

    fn prims_result(&mut self) {
        let p = &mut self.panes.prims;
        p.shape.resolution = p.resolution;
        let key = format!("{:?}", p.shape);
        if key == p.key && p.result.is_some() {
            return;
        }
        p.key = key;
        let lib = self.library.clone();
        p.result = Some(match lib {
            Some(l) => suggest(&p.shape, |n| l.resolve(n).is_some()),
            None => Err("No LDraw library: set it in Settings > Library and import".into()),
        });
    }

    fn prims_insert(&mut self) {
        let Some(Ok(r)) = &self.panes.prims.result else { return };
        let colour = self.panes.prims.colour.trim().to_string();
        let lines: Vec<String> =
            r.lines.iter().map(|l| l.line(if colour.is_empty() { "16" } else { &colour }, self.building())).collect();
        let at = self.sel.lines.iter().next_back().map_or(self.doc.lines.len(), |l| l + 1).min(self.doc.lines.len());
        let n = lines.len();
        let edit = TextEdit { line: at, remove: 0, insert: lines };
        self.commit_edits(&[edit], "Insert primitive");
        self.sel.lines = (at..at + n).collect();
        self.sel.verts.clear();
        self.jump = Some((at, at + n - 1, false));
    }

    pub(super) fn prims_pane(&mut self, ui: &mut egui::Ui) {
        let places = self.building().coords.max(4) as usize;
        let drag = |ui: &mut egui::Ui, v: &mut f64, speed: f64| ui.add(egui::DragValue::new(v).speed(speed).max_decimals(places)).changed();
        ui.horizontal_wrapped(|ui| {
            if ui.button("From selection").on_hover_text("Centre, radius, axis and arc from the selected vertices or lines").clicked() {
                self.prims_from_selection();
            }
            let p = &mut self.panes.prims;
            super::viewheader::wrap_for(ui, 110.0);
            egui::ComboBox::from_id_salt("prim-family").selected_text(p.shape.family.label()).show_ui(ui, |ui| {
                for f in Family::ALL {
                    ui.selectable_value(&mut p.shape.family, f, f.label());
                }
            });
        });
        let cursor = self.cursor3d;
        let p = &mut self.panes.prims;
        egui::Grid::new("prim-grid").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
            ui.label("Centre");
            ui.horizontal_wrapped(|ui| {
                for c in &mut p.shape.centre {
                    drag(ui, c, 0.1);
                }
                if ui.small_button("Cursor").on_hover_text("The 3D cursor (Shift+right-click in the 3D view); moving the cursor sets it too").clicked() {
                    p.shape.centre = cursor;
                }
            });
            ui.end_row();
            ui.label("Axis").on_hover_text("Cylinders and cones extend this way; flat ones face it. LDraw's down is +Y.");
            ui.horizontal_wrapped(|ui| {
                for (name, a) in AXES {
                    if ui.add(egui::Button::selectable(dot(a, p.shape.axis) > 0.9999, name)).clicked() {
                        p.shape.axis = a;
                        p.shape.start_dir = default_start(a);
                    }
                }
            });
            ui.end_row();
            ui.label("Radius");
            ui.horizontal_wrapped(|ui| {
                if p.shape.family.has_inner() {
                    ui.label("inner");
                    drag(ui, &mut p.shape.inner, 0.1);
                    ui.label("outer");
                }
                drag(ui, &mut p.shape.outer, 0.1);
            });
            ui.end_row();
            if p.shape.family.has_height() {
                ui.label("Height");
                drag(ui, &mut p.shape.height, 0.1);
                ui.end_row();
            }
            ui.label("Arc");
            ui.horizontal_wrapped(|ui| {
                for (label, deg) in [("¼", 90.0), ("½", 180.0), ("¾", 270.0), ("full", 360.0)] {
                    if ui.add(egui::Button::selectable((p.shape.sweep_deg - deg).abs() < 1e-9, label)).clicked() {
                        p.shape.sweep_deg = deg;
                    }
                }
                drag(ui, &mut p.shape.sweep_deg, 7.5);
                ui.label("°");
            });
            ui.end_row();
            ui.label("Start at");
            ui.horizontal_wrapped(|ui| {
                for deg in [0.0, 90.0, 180.0, 270.0] {
                    if ui.add(egui::Button::selectable((p.shape.start_deg - deg).abs() < 1e-9, format!("{deg}°"))).clicked() {
                        p.shape.start_deg = deg;
                    }
                }
                drag(ui, &mut p.shape.start_deg, 7.5);
            });
            ui.end_row();
            ui.label("Resolution");
            egui::ComboBox::from_id_salt("prim-res").selected_text(p.resolution.map_or("Automatic", |r| r.label())).show_ui(ui, |ui| {
                ui.selectable_value(&mut p.resolution, None, "Automatic");
                for r in [Resolution::Standard, Resolution::High, Resolution::Low] {
                    ui.selectable_value(&mut p.resolution, Some(r), r.label());
                }
            });
            ui.end_row();
            ui.label("Colour");
            ui.add(egui::TextEdit::singleline(&mut p.colour).desired_width(60.0));
            ui.end_row();
        });
        if ui.small_button("Flip axis").on_hover_text("Point the axis the other way, keeping the same arc").clicked() {
            self.prims_flip_axis();
        }
        ui.separator();
        self.prims_result();
        let mut insert = false;
        match &self.panes.prims.result {
            Some(Ok(r)) => {
                let colour = self.panes.prims.colour.clone();
                for l in &r.lines {
                    ui.label(RichText::new(l.line(&colour, self.building())).monospace().size(11.0));
                }
                for n in &r.notes {
                    ui.label(RichText::new(n).color(ui.visuals().warn_fg_color));
                }
                let label = if r.lines.len() == 1 { "Insert".to_string() } else { format!("Insert {} lines", r.lines.len()) };
                insert = ui.button(label).on_hover_text("Insert after the selection, as one undo step").clicked();
            }
            Some(Err(e)) => {
                ui.label(RichText::new(e).color(Color32::from_rgb(230, 90, 90)));
            }
            None => {}
        }
        if insert {
            self.prims_insert();
        }
        ui.separator();
        egui::CollapsingHeader::new("Find primitives").default_open(true).show(ui, |ui| self.find_ui(ui));
        ui.separator();
        let open = egui::CollapsingHeader::new("New primitive (Primgen)")
            .open(self.panes.prims.show_primgen.then_some(true))
            .show(ui, |ui| self.primgen_ui(ui));
        if open.header_response.clicked() || self.panes.prims.show_primgen {
            self.panes.prims.show_primgen = false;
        }
    }

    /// Write a new primitive file (for a fraction or ring the library lacks)
    /// and open it in a tab.
    fn primgen_ui(&mut self, ui: &mut egui::Ui) {
        let p = &mut self.panes.prims;
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("gen-family").selected_text(p.gen_family.label()).show_ui(ui, |ui| {
                for f in GENERATED {
                    ui.selectable_value(&mut p.gen_family, f, f.label());
                }
            });
            super::viewheader::wrap_for(ui, 110.0);
            egui::ComboBox::from_id_salt("gen-res").selected_text(p.gen_res.label()).show_ui(ui, |ui| {
                for r in [Resolution::Standard, Resolution::High, Resolution::Low] {
                    ui.selectable_value(&mut p.gen_res, r, r.label());
                }
            });
        });
        let seg = p.gen_res.segments();
        p.gen_n = p.gen_n.clamp(1, seg);
        ui.horizontal_wrapped(|ui| {
            ui.add(egui::DragValue::new(&mut p.gen_n).range(1..=seg));
            ui.label(format!("of {seg} segments"));
            if p.gen_family.has_inner() {
                ui.label(if p.gen_family == Family::Ring { "ring" } else { "cone" });
                ui.add(egui::DragValue::new(&mut p.gen_k).range(if p.gen_family == Family::Cone { 0..=200 } else { 1..=200 }));
            }
        });
        let (family, n, res, k) = (p.gen_family, p.gen_n, p.gen_res, p.gen_k);
        let made = generate(family, n, res, k, &self.settings.author_line(), &self.settings.default_license);
        match made {
            Ok((name, text)) => {
                let exists = self.library.as_ref().is_some_and(|l| l.resolve(&name).is_some());
                ui.label(RichText::new(&name).monospace());
                if exists {
                    ui.label(RichText::new("The library already has this file").color(ui.visuals().warn_fg_color));
                }
                if ui.button("Create").on_hover_text("Open it in a new tab, ready to save").clicked() {
                    self.new_tab();
                    self.text = text;
                    self.rebuild();
                    self.last_text = self.text.clone();
                    self.saved_text = String::new();
                    self.set_status(format!("Generated {name}: save it in your unofficial p folder"));
                }
            }
            Err(e) => {
                ui.label(RichText::new(e).color(Color32::from_rgb(230, 90, 90)));
            }
        }
    }
}
