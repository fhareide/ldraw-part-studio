//! Faces and lines inside subfiles, selected one by one without changing the
//! subfile: to copy them into the part, or to run Isecalc on just those.
//!
//! In the select modes that do not pick subfiles whole (Faces, Edge lines,
//! Conditional lines) a click on what a subfile draws selects that face or
//! line. They are kept by the subfile's line in this file and their place in
//! what it draws, at any depth, put where the subfile draws them.

use super::App;
use super::occlude::{Occluder, lerp};
use super::tools::{BoxOp, Selection, T_CONDS, T_FACES, T_LINES, T_REFS, polygon_touches_rect, type_mask};
use crate::viewport::{ViewResult, project, ray};
use eframe::egui::{Pos2, Rect};
use ldps_core::construct;
use ldps_core::mesh::CONTEXT;
use ldps_core::model::{Document, Kind, Line, TextEdit, Vertex};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

/// The part of a [`Selection`] inside subfiles.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Inner {
    /// By the line of the subfile: its text, and which of its faces and lines.
    refs: BTreeMap<usize, (String, BTreeSet<usize>)>,
    /// The rest of the selection when this was picked. Once something else
    /// is selected, this no longer counts.
    with: (BTreeSet<usize>, Vec<Vertex>),
}

impl Inner {
    pub fn is_empty(&self) -> bool {
        self.refs.is_empty()
    }
}

/// What subfiles draw, worked out when needed and kept while the file is the
/// same.
#[derive(Default)]
pub struct InnerCache {
    version: u64,
    files: HashMap<String, Option<Rc<Document>>>,
    drawn: HashMap<usize, Rc<Vec<Line>>>,
    /// What the 3D view lights up now.
    lit: Option<(u64, Inner)>,
}

impl App {
    /// The faces and lines the subfile on this line draws.
    fn drawn_by(&mut self, line: usize) -> Rc<Vec<Line>> {
        if self.tools.inner.version != self.version {
            self.tools.inner = InnerCache { version: self.version, lit: self.tools.inner.lit.take(), ..Default::default() };
        }
        if let Some(d) = self.tools.inner.drawn.get(&line) {
            return d.clone();
        }
        let mut files = std::mem::take(&mut self.tools.inner.files);
        let mut get = |name: &str| files.entry(name.to_string()).or_insert_with(|| self.subfile_document(name).map(Rc::new)).clone();
        let d = Rc::new(construct::drawn_lines(&self.doc, line, &mut get, self.config.precision));
        self.tools.inner.files = files;
        self.tools.inner.drawn.insert(line, d.clone());
        d
    }

    /// Drop what is selected inside subfiles once the rest of the selection
    /// changed without it, or the subfile's line did.
    pub(super) fn tidy_inner(&mut self) {
        let Selection { lines, verts, inner } = &mut self.sel;
        if inner.is_empty() {
            return;
        }
        if inner.with.0 != *lines || inner.with.1 != *verts {
            *inner = Inner::default();
            return;
        }
        inner.refs.retain(|&l, (raw, _)| self.doc.lines.get(l).is_some_and(|x| x.raw == *raw));
        if inner.is_empty() {
            *inner = Inner::default();
        }
    }

    /// The rest of the selection was changed on purpose beside it.
    pub(super) fn keep_inner(&mut self) {
        if self.sel.inner.is_empty() {
            self.sel.inner = Inner::default();
        } else {
            self.sel.inner.with = (self.sel.lines.clone(), self.sel.verts.clone());
        }
    }

    /// The selected faces and lines inside subfiles, by the subfile's line.
    pub(super) fn inner_selected(&mut self) -> Vec<(usize, Vec<Line>)> {
        self.tidy_inner();
        let refs: Vec<(usize, BTreeSet<usize>)> = self.sel.inner.refs.iter().map(|(l, (_, k))| (*l, k.clone())).collect();
        refs.into_iter()
            .map(|(l, ks)| {
                let d = self.drawn_by(l);
                (l, ks.iter().filter_map(|&k| d.get(k).cloned()).collect())
            })
            .collect()
    }

    fn set_inner(&mut self, line: usize, k: usize, on: bool) {
        let Some(raw) = self.doc.lines.get(line).map(|l| l.raw.clone()) else { return };
        let refs = &mut self.sel.inner.refs;
        let e = refs.entry(line).or_insert_with(|| (raw, BTreeSet::new()));
        if on {
            e.1.insert(k);
        } else {
            e.1.remove(&k);
        }
        if e.1.is_empty() {
            refs.remove(&line);
        }
    }

    /// A click on a face or line inside a subfile.
    pub(super) fn click_inner(&mut self, line: usize, k: usize, add: bool) {
        self.tidy_inner();
        let on = !add || !self.sel.inner.refs.get(&line).is_some_and(|(_, ks)| ks.contains(&k));
        if !add {
            self.sel = Selection::default();
            self.text_deselect = true;
        }
        self.set_inner(line, k, on);
        self.keep_inner();
        if let Some(Kind::Ref(r)) = self.doc.lines.get(line).map(|l| &l.kind) {
            self.status = format!("Inside {} (line {}): copy it, or use it with Isecalc", r.file, line + 1);
        }
    }

    /// L on a face or line inside a subfile: all of its kind there.
    pub(super) fn all_inner(&mut self, line: usize, k: usize) {
        self.tidy_inner();
        let d = self.drawn_by(line);
        let Some(mask) = d.get(k).map(|l| type_mask(&l.kind)) else { return };
        for (i, l) in d.iter().enumerate() {
            if type_mask(&l.kind) == mask {
                self.set_inner(line, i, true);
            }
        }
        self.keep_inner();
    }

    /// Whether clicks look inside the subfile on this line, for `mask` types.
    pub(super) fn picks_inside(&self, line: u32, mask: u8) -> bool {
        let t = self.tools.types;
        t & T_REFS == 0 && t & mask != 0 && matches!(self.doc.lines.get(line as usize).map(|l| &l.kind), Some(Kind::Ref(_)))
    }

    /// Which of the subfile's faces or lines has these corners in the mesh.
    pub(super) fn inner_with(&mut self, line: usize, corners: &[[f64; 3]], mask: u8) -> Option<usize> {
        let near = self.near();
        self.drawn_by(line).iter().position(|l| type_mask(&l.kind) == mask && has_corners(l, corners, near))
    }

    /// How far rounding moves a coordinate.
    fn near(&self) -> f64 {
        0.6 * 0.1f64.powi(self.config.precision.coords as i32)
    }

    /// Select (or let go of) what the box holds inside subfiles.
    pub(super) fn box_inner(&mut self, v: &ViewResult, r: Rect, op: &BoxOp, touching: bool) {
        let at = |p: [f64; 3]| project(&v.view_proj, v.rect, p);
        // The subfiles that draw something in the box.
        let mut refs: BTreeSet<u32> = BTreeSet::new();
        let tris = self.mesh.tris.iter().map(|t| (t.source, &t.p[..], T_FACES));
        let lines = self.mesh.lines.iter().map(|l| (l.source, &l.p[..], T_LINES));
        let conds = self.mesh.conds.iter().map(|c| (c.source, &c.p[..2], T_CONDS));
        for (source, p, mask) in tris.chain(lines).chain(conds) {
            if source == CONTEXT || refs.contains(&source) || self.hidden_idx.contains(&(source as usize)) || !self.picks_inside(source, mask) {
                continue;
            }
            let mut b = Rect::NOTHING;
            p.iter().filter_map(|q| at(*q)).for_each(|q| b.extend_with(q));
            if b.intersects(r) {
                refs.insert(source);
            }
        }
        let drawn: Vec<(usize, Rc<Vec<Line>>)> = refs.into_iter().map(|l| (l as usize, self.drawn_by(l as usize))).collect();
        let occ = (!self.settings.xray).then(|| Occluder::with_context(&self.mesh, v, self.settings.part_around.solid()));
        let inside = |p: [f64; 3]| at(p).is_some_and(|s| r.contains(s));
        let (eye, dir) = ray(&v.view_proj, v.rect, r.center());
        let mut hits = vec![];
        for (line, d) in &drawn {
            for (k, l) in d.iter().enumerate().filter(|(_, l)| type_mask(&l.kind) & self.tools.types != 0) {
                let pts: Vec<[f64; 3]> = l.kind.vertices().iter().map(|x| x.f()).collect();
                let hit = match &l.kind {
                    Kind::Line(_) | Kind::Cond(_) => {
                        let (a, b) = (pts[0], pts[1]);
                        (if touching { inside(a) || inside(b) } else { inside(a) && inside(b) }) && occ.as_ref().is_none_or(|o| o.segment_visible(a, b))
                    }
                    _ => {
                        // As for the file's own faces: any part of it that shows in the box.
                        let sp: Vec<Pos2> = pts.iter().filter_map(|p| at(*p)).collect();
                        let n = pts.len() as f64;
                        let c = pts.iter().fold([0.0; 3], |s, p| [s[0] + p[0] / n, s[1] + p[1] / n, s[2] + p[2] / n]);
                        let mid = (2..pts.len()).find_map(|i| ldps_core::mesh::ray_triangle(eye.into(), dir.into(), &[pts[0], pts[i - 1], pts[i]]));
                        let samples = [0.1, 0.4, 0.7].into_iter().flat_map(|t| pts.iter().map(move |p| lerp(*p, c, t))).chain([c]);
                        sp.len() == pts.len()
                            && polygon_touches_rect(&sp, r)
                            && occ.as_ref().is_none_or(|o| {
                                samples.chain(mid.map(|t| (eye + dir * t).into())).any(|p| inside(p) && o.visible(p))
                            })
                    }
                };
                if hit {
                    hits.push((*line, k));
                }
            }
        }
        for (line, k) in hits {
            self.set_inner(line, k, !matches!(op, BoxOp::Remove));
        }
    }

    /// How many faces and lines inside subfiles are selected.
    pub(super) fn inner_count(&self) -> usize {
        self.sel.inner.refs.values().map(|(_, k)| k.len()).sum()
    }

    /// Light them up in the 3D view.
    pub(super) fn light_inner(&mut self) {
        self.tidy_inner();
        if self.tools.inner.lit.as_ref().is_some_and(|(v, i)| *v == self.version && *i == self.sel.inner) {
            return;
        }
        let lit = self.inner_lit();
        self.viewport.set_lit(lit);
        self.tools.inner.lit = Some((self.version, self.sel.inner.clone()));
    }

    /// What of the mesh they are: triangles, edge lines and conditional
    /// lines, by their place in it.
    pub(super) fn inner_lit(&mut self) -> [HashSet<usize>; 3] {
        let mut out: [HashSet<usize>; 3] = Default::default();
        let near = self.near();
        for (line, sel) in self.inner_selected() {
            let mine = |source: u32| source as usize == line;
            let lit = |p: &[[f64; 3]], mask: u8| sel.iter().any(|l| type_mask(&l.kind) == mask && has_corners(l, p, near));
            out[0].extend(self.mesh.tris.iter().enumerate().filter(|(_, t)| mine(t.source) && lit(&t.p, T_FACES)).map(|x| x.0));
            out[1].extend(self.mesh.lines.iter().enumerate().filter(|(_, l)| mine(l.source) && lit(&l.p, T_LINES)).map(|x| x.0));
            out[2].extend(self.mesh.conds.iter().enumerate().filter(|(_, c)| mine(c.source) && lit(&c.p[..2], T_CONDS)).map(|x| x.0));
        }
        out
    }

    /// Put copies of them in this file, after the last subfile they are
    /// from, and select the copies.
    pub(super) fn copy_inner_here(&mut self) {
        let inner = self.inner_selected();
        let Some(&(last, _)) = inner.last() else { return };
        let insert: Vec<String> = inner.into_iter().flat_map(|(_, l)| l).map(|l| l.raw).collect();
        let n = insert.len();
        self.commit_edits(&[TextEdit { line: last + 1, remove: 0, insert }], "Copy from subfile");
        self.sel = Selection { lines: (last + 1..last + 1 + n).collect(), ..Default::default() };
        self.status = format!("Copied {n} line(s) from inside subfiles into the part");
    }
}

/// Whether every one of these mesh corners is a corner of the line.
fn has_corners(l: &Line, corners: &[[f64; 3]], near: f64) -> bool {
    let own = l.kind.vertices();
    let own = if matches!(l.kind, Kind::Cond(_)) { &own[..2] } else { own };
    corners.iter().all(|c| own.iter().any(|v| v.f().iter().zip(c).all(|(a, b)| (a - b).abs() <= near)))
}
