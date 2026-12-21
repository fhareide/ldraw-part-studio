//! File > Import OBJ: bring a mesh made in another program (Blender, a CAD
//! program, a scan) in as a new part. A small window asks for the file's
//! units and up axis, showing the size the part will have, then the mesh is
//! built as Import from LEGO instructions builds tex2ldraw's (welded, edges,
//! quads, a subpart per colour).

use super::App;
use eframe::egui;
use ldps_core::import::{ObjObject, ObjPlacement, ObjUnits, ObjUp, obj_bounds, obj_is_ldraw, obj_transform, parse_obj};
use std::path::{Path, PathBuf};

/// The OBJ waiting in the import window.
pub(super) struct ObjImport {
    pub path: PathBuf,
    pub text: String,
    pub objs: Vec<ObjObject>,
    /// The unit picked last, to tell a typed scale from a picked one.
    pub units: Option<ObjUnits>,
    pub place: ObjPlacement,
    /// File name of the new part, without `.dat`.
    pub name: String,
}

impl ObjImport {
    /// Read an OBJ and guess how to place it: tex2ldraw's are in LDU and
    /// LDraw axes already; others are taken as millimetres, +Y up, the way
    /// most programs and 3D-print meshes write them.
    pub fn read(path: &Path) -> Result<ObjImport, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("Could not read {}: {e}", path.display()))?;
        let objs = parse_obj(&text);
        if objs.is_empty() {
            return Err(format!("{} has no faces", path.display()));
        }
        let (units, place) = if obj_is_ldraw(&text) {
            (ObjUnits::Ldu, ObjPlacement::default())
        } else {
            (ObjUnits::Millimetres, ObjPlacement { scale: ObjUnits::Millimetres.scale(), up: ObjUp::PlusY, to_origin: true })
        };
        let name = path.file_stem().map_or("imported".into(), |s| s.to_string_lossy().to_string());
        Ok(ObjImport { path: path.to_path_buf(), text, objs, units: Some(units), place, name })
    }

    pub fn transform(&self) -> Option<[f64; 12]> {
        obj_transform(&self.objs, &self.place)
    }
}

impl App {
    /// File > Import OBJ...: pick a file, then ask how to place it.
    pub(super) fn pick_obj_import(&mut self) {
        if let Some(p) = rfd::FileDialog::new().add_filter("Wavefront OBJ", &["obj"]).pick_file() {
            self.ask_obj_import(&p);
        }
    }

    /// Open the import window for an OBJ (picked or dropped on the window).
    pub(super) fn ask_obj_import(&mut self, path: &Path) {
        match ObjImport::read(path) {
            Ok(o) => self.obj_import = Some(o),
            Err(e) => self.set_status(e),
        }
    }

    /// Build the part from the OBJ in the import window and open it.
    pub(super) fn finish_obj_import(&mut self) {
        let Some(o) = self.obj_import.take() else { return };
        let file = o.path.file_name().map_or(String::new(), |s| s.to_string_lossy().to_string());
        let name = if o.name.trim().is_empty() { "imported".to_string() } else { o.name.trim().trim_end_matches(".dat").to_string() };
        let transform = o.transform();
        self.import_obj_text(&o.text, &name, &file, transform);
    }

    pub(super) fn obj_import_dialog(&mut self, ctx: &egui::Context) {
        let Some(o) = &mut self.obj_import else { return };
        let mut open = true;
        let mut go = false;
        let mut cancel = false;
        egui::Window::new("Import OBJ").open(&mut open).collapsible(false).resizable(false).default_width(380.0).show(ctx, |ui| {
            let tris: usize = o.objs.iter().map(|b| b.tris.len()).sum();
            ui.label(format!(
                "{}: {} object{}, {tris} triangles",
                o.path.file_name().map_or(String::new(), |s| s.to_string_lossy().to_string()),
                o.objs.len(),
                if o.objs.len() == 1 { "" } else { "s" }
            ));
            ui.add_space(6.0);
            egui::Grid::new("ldps-obj-import").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                ui.label("Part name");
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut o.name).desired_width(160.0));
                    ui.label(".dat");
                });
                ui.end_row();

                ui.label("One unit is");
                ui.horizontal(|ui| {
                    let shown = o.units.map_or("custom", ObjUnits::label);
                    egui::ComboBox::from_id_salt("ldps-obj-units").selected_text(shown).show_ui(ui, |ui| {
                        for u in ObjUnits::ALL {
                            if ui.selectable_label(o.units == Some(u), u.label()).clicked() {
                                o.units = Some(u);
                                o.place.scale = u.scale();
                            }
                        }
                    });
                    let r = ui.add(egui::DragValue::new(&mut o.place.scale).speed(0.01).range(1e-6..=1e6).suffix(" LDU"));
                    if r.changed() {
                        o.units = ObjUnits::ALL.into_iter().find(|u| u.scale() == o.place.scale);
                    }
                });
                ui.end_row();

                ui.label("Up is");
                egui::ComboBox::from_id_salt("ldps-obj-up").selected_text(o.place.up.label()).show_ui(ui, |ui| {
                    for u in ObjUp::ALL {
                        ui.selectable_value(&mut o.place.up, u, u.label());
                    }
                });
                ui.end_row();

                ui.label("");
                ui.checkbox(&mut o.place.to_origin, "Centre on the origin, bottom on Y = 0");
                ui.end_row();
            });
            ui.add_space(6.0);
            let m = o.transform();
            if let Some((lo, hi)) = obj_bounds(&o.objs, m.as_ref()) {
                let size = [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]];
                ui.label(format!(
                    "Size: {} x {} x {} LDU (width, height, depth), about {:.1} x {:.1} studs wide and deep.",
                    fmt(size[0]),
                    fmt(size[1]),
                    fmt(size[2]),
                    size[0] / 20.0,
                    size[2] / 20.0
                ));
            }
            ui.weak("A brick is 20 LDU wide and 24 high; a plate 8 high.");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Import").clicked() {
                    go = true;
                }
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }
            });
        });
        if go {
            self.finish_obj_import();
        } else if !open || cancel {
            self.obj_import = None;
        }
    }
}

fn fmt(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}
