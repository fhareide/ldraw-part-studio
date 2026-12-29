//! The Merge menu (M), as Blender's: at the first, last or average of the
//! selected vertices, or each vertex to the nearest vertex, edge or face.
//! The geometry is in `ldps_core::merge`; see `docs/merge-decisions.md`.

use super::App;
use eframe::egui::{self, Pos2};
use ldps_core::merge::{FixedTargets, MergeAt, MergeTo, merge_at, merge_nearest};
use ldps_core::model::Kind;

impl App {
    /// The M menu at the pointer.
    pub(super) fn merge_popup(&mut self, ui: &egui::Ui, view: egui::Rect) {
        let Some(at) = self.tools.merge_menu else { return };
        let at: Pos2 = if view.contains(at) { at } else { view.center() };
        let shown = egui::Area::new(egui::Id::unique("ldps-merge-menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(at)
            .constrain_to(view)
            .show(ui.ctx(), |ui| {
                egui::Frame::menu(ui.style()).show(ui, |ui| {
                    ui.set_min_width(200.0);
                    ui.strong("Merge");
                    ui.separator();
                    self.merge_menu_items(ui);
                })
            });
        let picked = !self.queued.is_empty();
        let away = ui.input(|i| i.key_pressed(egui::Key::Escape) || (i.pointer.any_pressed() && !shown.response.contains_pointer()));
        if picked || away {
            self.tools.merge_menu = None;
        }
    }

    pub(super) fn merge_menu_items(&mut self, ui: &mut egui::Ui) {
        use crate::actions::Action::*;
        for a in [Merge, MergeLast, MergeAverage] {
            self.menu_item(ui, a);
        }
        ui.separator();
        for a in [MergeNearestVertex, MergeNearestEdge, MergeNearestEdgeSplit, MergeNearestFace] {
            self.menu_item(ui, a);
        }
    }

    pub(super) fn merge_at(&mut self, at: MergeAt) {
        if self.sel.verts.len() < 2 {
            self.status = "Merge: select two or more vertices".into();
            return;
        }
        let label = match at {
            MergeAt::First => "Merge at first",
            MergeAt::Last => "Merge at last",
            MergeAt::Average => "Merge at average",
        };
        let (edits, to) = merge_at(&self.doc, &self.sel.verts, at, self.config.precision);
        let before = self.version;
        let tidied = self.commit_moved(&edits, label);
        if self.version != before {
            self.sel.verts = vec![to];
            self.drop_gone_verts();
            self.status += &tidied;
        }
    }

    /// What subfiles draw, which own vertices can merge onto.
    fn subfile_targets(&mut self) -> FixedTargets {
        let verts = self.sub_vertices().iter().map(|(v, _)| v.f()).collect();
        let lines = &self.doc.lines;
        let is_ref = |s: u32| s != ldps_core::mesh::CONTEXT && matches!(lines.get(s as usize).map(|l| &l.kind), Some(Kind::Ref(_)));
        let mesh = &self.mesh;
        let edges = mesh.lines.iter().chain(&mesh.outlines).filter(|l| is_ref(l.source)).map(|l| l.p).collect();
        let tris = mesh.tris.iter().filter(|t| is_ref(t.source)).map(|t| t.p).collect();
        FixedTargets { verts, edges, tris }
    }

    pub(super) fn merge_nearest(&mut self, to: MergeTo) {
        if self.sel.verts.is_empty() {
            self.status = "Merge: select the vertices to move".into();
            return;
        }
        let label = match to {
            MergeTo::Vertex => "Merge to nearest vertex",
            MergeTo::Edge { split: false } => "Merge to nearest edge",
            MergeTo::Edge { split: true } => "Merge to nearest edge and split",
            MergeTo::Face => "Merge to nearest face",
        };
        let fixed = self.subfile_targets();
        let limit = self.settings.merge_limit;
        let r = merge_nearest(&self.doc, &self.sel.verts, to, limit, &fixed, self.config.precision);
        let before = self.sel.verts.clone();
        let tidied = self.commit_moved(&r.edits, label);
        // The commit drops vertices that are gone; follow them instead.
        self.sel.verts = before.iter().map(|v| r.moved.get(v).copied().unwrap_or(*v)).collect();
        let mut seen = std::collections::HashSet::new();
        self.sel.verts.retain(|v| seen.insert(*v));
        if !tidied.is_empty() {
            self.drop_gone_verts();
        }
        let mut status = format!("{label}: moved {} vertex(es)", r.moved.len());
        if r.split > 0 {
            status += &format!(", split {} line(s)", r.split);
        }
        if r.stayed > 0 {
            let reach = if limit > 0.0 { format!("within {limit} LDU") } else { "at all".into() };
            status += &format!("; {} had nothing {reach}", r.stayed);
        }
        self.status = status + &tidied;
    }
}
