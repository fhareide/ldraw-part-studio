//! Flatten a document and its subfiles into triangles and lines for display.
//!
//! Every primitive remembers the line of the top-level document it came from
//! (`source`), so the 3D view can highlight a text line and a click in 3D
//! can find its line. BFC is applied: certified triangles are emitted with
//! counter-clockwise winding in world space, taking `BFC CW/CCW`,
//! `INVERTNEXT` and mirrored matrices into account.

use crate::colours::{Colours, Rgba};
use crate::disk::{FileStamp, stamp};
use crate::library::{Library, locate, next_to, places};
use crate::model::{Colour, Document, Kind, SubfileRef, normalize_name};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub type P3 = [f64; 3];

/// LDraw transform `[a b c x; d e f y; g h i z]`, row-major.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine(pub [f64; 12]);

impl Affine {
    pub const IDENTITY: Affine = Affine([1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0.]);

    pub fn from_ref(r: &SubfileRef) -> Affine {
        let m = r.mat_f();
        let p = r.pos.f();
        Affine([m[0], m[1], m[2], p[0], m[3], m[4], m[5], p[1], m[6], m[7], m[8], p[2]])
    }

    pub fn apply(&self, p: P3) -> P3 {
        let m = &self.0;
        [
            m[0] * p[0] + m[1] * p[1] + m[2] * p[2] + m[3],
            m[4] * p[0] + m[5] * p[1] + m[6] * p[2] + m[7],
            m[8] * p[0] + m[9] * p[1] + m[10] * p[2] + m[11],
        ]
    }

    /// `self * other`: apply `other` first.
    pub fn mul(&self, o: &Affine) -> Affine {
        let a = &self.0;
        let b = &o.0;
        let mut r = [0.0; 12];
        for row in 0..3 {
            for col in 0..4 {
                let mut v = a[row * 4] * b[col] + a[row * 4 + 1] * b[4 + col] + a[row * 4 + 2] * b[8 + col];
                if col == 3 {
                    v += a[row * 4 + 3];
                }
                r[row * 4 + col] = v;
            }
        }
        Affine(r)
    }

    /// The inverse transform, or None for a singular matrix.
    pub fn inverse(&self) -> Option<Affine> {
        let d = self.det();
        if d.abs() < 1e-12 {
            return None;
        }
        let m = &self.0;
        let (a, b, c, e, f, g, h, i, j) = (m[0], m[1], m[2], m[4], m[5], m[6], m[8], m[9], m[10]);
        let r = [
            (f * j - g * i) / d,
            (c * i - b * j) / d,
            (b * g - c * f) / d,
            (g * h - e * j) / d,
            (a * j - c * h) / d,
            (c * e - a * g) / d,
            (e * i - f * h) / d,
            (b * h - a * i) / d,
            (a * f - b * e) / d,
        ];
        let t = [m[3], m[7], m[11]];
        let tx = |row: usize| -(r[row * 3] * t[0] + r[row * 3 + 1] * t[1] + r[row * 3 + 2] * t[2]);
        Some(Affine([r[0], r[1], r[2], tx(0), r[3], r[4], r[5], tx(1), r[6], r[7], r[8], tx(2)]))
    }

    pub fn det(&self) -> f64 {
        let m = &self.0;
        m[0] * (m[5] * m[10] - m[6] * m[9]) - m[1] * (m[4] * m[10] - m[6] * m[8]) + m[2] * (m[4] * m[9] - m[5] * m[8])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Winding {
    /// BFC certified: the triangle is counter-clockwise seen from its front.
    Ccw,
    /// Not certified: either side may be the front.
    Unknown,
}

#[derive(Clone, Copy, Debug)]
pub struct MeshTri {
    pub p: [P3; 3],
    pub colour: Rgba,
    pub winding: Winding,
    pub source: u32,
    /// The editable file it belongs to (see [`Owner`]).
    pub owner: OwnerRef,
}

#[derive(Clone, Copy, Debug)]
pub struct MeshLine {
    pub p: [P3; 2],
    pub colour: Rgba,
    /// The file gives it a colour other than 24, the edge colour.
    pub coloured: bool,
    pub source: u32,
    pub owner: OwnerRef,
}

/// A conditional line: drawn only when both control points are on the same
/// side of the line as seen from the camera.
#[derive(Clone, Copy, Debug)]
pub struct MeshCond {
    pub p: [P3; 4],
    pub colour: Rgba,
    /// As for [`MeshLine`].
    pub coloured: bool,
    pub source: u32,
    pub owner: OwnerRef,
}

/// `source` of primitives that only give context: they belong to the file
/// around the one being edited (see [`Focus`]).
pub const CONTEXT: u32 = u32::MAX;

/// Edit one subfile in the context of the part that uses it. The part is
/// built as usual, but the subfile's primitives get its own line numbers as
/// `source`, everything else gets [`CONTEXT`], and the whole mesh is moved
/// into the coordinates of one copy of the subfile, so that edits to the
/// subfile's text line up with what is drawn.
#[derive(Clone, Debug)]
pub struct Focus {
    /// The subfile, as a normalised reference name (`s/3001s01.dat`).
    pub name: String,
    /// Draw around this copy (an index into [`Mesh::instances`]) ...
    pub index: Option<usize>,
    /// ... or else the first copy that comes from this line of the top file.
    pub root_line: Option<u32>,
    /// ... or first of all the copy placed exactly here (from an [`Owner`]).
    pub xf: Option<Affine>,
}

/// A file whose lines can be edited in place: the file the mesh is built
/// from (`file` None), or a subfile that is open in the editor or lies next
/// to the part (not a library file). Library files and primitives belong to
/// the editable file that references them.
#[derive(Clone, Debug, PartialEq)]
pub struct Owner {
    /// Normalised reference name, or None for the file the mesh is built from.
    pub file: Option<String>,
    /// The file's coordinates to the top file's coordinates (also with a
    /// [`Focus`], where the mesh itself is moved).
    pub xf: Affine,
    /// The line of the top file this copy comes from (None for the top file).
    pub root_line: Option<u32>,
}

/// Which [`Owner`] a primitive belongs to, and its line in that file (for
/// primitives from library files: the line that references them).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OwnerRef {
    pub owner: u32,
    pub line: u32,
}

/// One place where the focused subfile is used.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Instance {
    /// Subfile coordinates to top-file coordinates.
    pub xf: Affine,
    /// The line of the top file it comes from.
    pub root_line: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub tris: Vec<MeshTri>,
    pub lines: Vec<MeshLine>,
    pub conds: Vec<MeshCond>,
    /// The sides of every triangle and quad (not the diagonal a quad is split
    /// along), in the face's colour: what a wireframe view draws.
    pub outlines: Vec<MeshLine>,
    /// Referenced files that could not be found.
    pub missing: Vec<String>,
    /// With a [`Focus`]: every copy of the subfile, and which one the mesh
    /// is drawn around (None when the subfile is not used at all).
    pub instances: Vec<Instance>,
    pub active_instance: Option<usize>,
    /// The editable files primitives belong to; the first is the top file.
    pub owners: Vec<Owner>,
    /// The owner being edited: the top file, or with a [`Focus`] the copy
    /// of the subfile the mesh is drawn around.
    pub active_owner: Option<u32>,
}

impl Mesh {
    pub fn bounds(&self) -> Option<(P3, P3)> {
        self.bounds_of(|_| true)
    }

    /// Bounds of the primitives whose `source` passes `keep`.
    pub fn bounds_of(&self, keep: impl Fn(u32) -> bool) -> Option<(P3, P3)> {
        let pts = self
            .tris
            .iter()
            .filter(|t| keep(t.source))
            .flat_map(|t| t.p)
            .chain(self.lines.iter().filter(|l| keep(l.source)).flat_map(|l| l.p))
            .chain(self.conds.iter().filter(|c| keep(c.source)).flat_map(|c| [c.p[0], c.p[1]]));
        let mut b: Option<(P3, P3)> = None;
        for p in pts {
            let (lo, hi) = b.get_or_insert((p, p));
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        b
    }

    /// Moved as a whole.
    pub fn transformed(mut self, xf: &Affine) -> Mesh {
        move_mesh(&mut self, xf);
        self
    }

    /// Add what another mesh draws (not its owners and copies).
    pub fn append(&mut self, o: Mesh) {
        self.tris.extend(o.tris);
        self.lines.extend(o.lines);
        self.conds.extend(o.conds);
        self.outlines.extend(o.outlines);
    }

    /// The nearest triangle hit by a ray: its source line and distance.
    pub fn pick(&self, origin: P3, dir: P3) -> Option<(u32, f64)> {
        let mut best: Option<(u32, f64)> = None;
        for t in self.tris.iter().filter(|t| t.source != CONTEXT) {
            if let Some(d) = ray_triangle(origin, dir, &t.p)
                && best.is_none_or(|(_, b)| d < b)
            {
                best = Some((t.source, d));
            }
        }
        best
    }
}

fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn cross(a: P3, b: P3) -> P3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Möller–Trumbore, both sides.
pub fn ray_triangle(o: P3, d: P3, t: &[P3; 3]) -> Option<f64> {
    let e1 = sub(t[1], t[0]);
    let e2 = sub(t[2], t[0]);
    let p = cross(d, e2);
    let det = dot(e1, p);
    if det.abs() < 1e-12 {
        return None;
    }
    let inv = 1.0 / det;
    let s = sub(o, t[0]);
    let u = dot(s, p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = cross(s, e1);
    let v = dot(d, q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let dist = dot(e2, q) * inv;
    (dist > 1e-9).then_some(dist)
}

/// Parsed subfiles, kept between rebuilds so editing the top file is fast.
#[derive(Default)]
pub struct SubfileCache {
    docs: HashMap<(Option<PathBuf>, String), Option<Arc<Document>>>,
    /// Each file read, how it was on disk then, whether it is the user's own
    /// (not in the library), and the entries made from it.
    read: HashMap<PathBuf, (Option<FileStamp>, bool, Vec<CacheKey>)>,
    /// Subfiles not found, and everywhere they are looked for.
    missing: Vec<(CacheKey, Vec<PathBuf>)>,
}

/// The reference name, with the file's path for one next to the part, the
/// folder of the part for one found around it (or not at all), and None for
/// one in the library.
type CacheKey = (Option<PathBuf>, String);

/// A parsed subfile, and whether it is the user's own (not in the library).
type Found = (Arc<Document>, bool);

impl SubfileCache {
    pub fn clear(&mut self) {
        self.docs.clear();
        self.read.clear();
        self.missing.clear();
    }

    fn get(&mut self, lib: Option<&Library>, base_dir: Option<&Path>, name: &str) -> Option<Found> {
        let key = normalize_name(name);
        // Files next to the edited file take priority over the library.
        let near = next_to(base_dir, &key);
        let near_key = near.map(|p| (Some(p), key.clone()));
        let lib_key = (None, key.clone());
        // Found around the part, or not at all: that depends on its folder.
        let own_key = (Some(base_dir.unwrap_or(Path::new("")).to_path_buf()), key.clone());
        if let Some(k) = &near_key {
            if let Some(d) = self.docs.get(k) {
                return d.clone().map(|d| (d, true));
            }
        } else if let Some(Some(d)) = self.docs.get(&lib_key) {
            return Some((d.clone(), false));
        } else if let Some(d) = self.docs.get(&own_key) {
            return d.clone().map(|d| (d, true));
        }
        let read = locate(lib, base_dir, &key).and_then(|l| {
            let st = stamp(&l.path);
            Some((Arc::new(Document::from_bytes(&crate::files::read(&l.path).ok()?)), st, l))
        });
        let Some((doc, st, at)) = read else {
            let k = near_key.unwrap_or(own_key);
            self.missing.push((k.clone(), places(lib, base_dir, &key)));
            self.docs.insert(k, None);
            return None;
        };
        let k = near_key.unwrap_or(if at.own { own_key } else { lib_key });
        self.read.entry(at.path).or_insert((st, at.own, vec![])).2.push(k.clone());
        self.docs.insert(k, Some(doc.clone()));
        Some((doc, at.own))
    }

    /// Forget the subfiles changed or deleted on disk since they were read,
    /// so the next build reads them again; returns how many there were.
    /// `library` also looks at the library's files (there are many more).
    pub fn forget_changed(&mut self, library: bool) -> usize {
        let changed: Vec<PathBuf> = self
            .read
            .iter()
            .filter(|(p, (st, local, _))| (library || *local) && stamp(p) != *st)
            .map(|(p, _)| p.clone())
            .collect();
        // A missing subfile that is now where the part looks for it.
        let mut found = 0;
        self.missing.retain(|(k, places)| {
            let now = places.iter().any(|p| p.is_file());
            if now {
                self.docs.remove(k);
                found += 1;
            }
            !now
        });
        for p in &changed {
            if let Some((_, _, keys)) = self.read.remove(p) {
                for k in keys {
                    self.docs.remove(&k);
                }
            }
        }
        changed.len() + found
    }
}

/// Sections of a multi-part document: name to line range. The first section
/// (or the whole file without `0 FILE` lines) is the main one.
fn sections(doc: &Document) -> (std::ops::Range<usize>, HashMap<String, std::ops::Range<usize>>) {
    let starts: Vec<(usize, String)> = doc
        .lines
        .iter()
        .enumerate()
        .filter_map(|(i, l)| match l.kind.meta() {
            Some(("FILE", n)) => Some((i, normalize_name(n))),
            _ => None,
        })
        .collect();
    if starts.is_empty() {
        return (0..doc.lines.len(), HashMap::new());
    }
    let mut map = HashMap::new();
    let mut main = 0..doc.lines.len();
    for (k, (start, name)) in starts.iter().enumerate() {
        let end = starts.get(k + 1).map_or(doc.lines.len(), |s| s.0);
        // A NOFILE line ends a section early.
        let end = (start + 1..end).find(|&i| matches!(doc.lines[i].kind.meta(), Some(("NOFILE", _)))).unwrap_or(end);
        if k == 0 {
            main = *start..end;
        }
        map.entry(name.clone()).or_insert(*start..end);
    }
    (main, map)
}

pub struct MeshBuilder<'a> {
    pub library: Option<&'a Library>,
    pub colours: &'a Colours,
    pub base_dir: Option<&'a Path>,
    /// The colour that 16 means at the top level.
    pub main_colour: Colour,
    pub cache: &'a mut SubfileCache,
    /// Files open in the editor, by normalised reference name: these are used
    /// instead of the copies on disk, so unsaved edits show everywhere.
    pub open: Option<&'a HashMap<String, &'a Document>>,
    pub focus: Option<Focus>,
}

struct Frame<'d> {
    doc: &'d Document,
    range: std::ops::Range<usize>,
    xf: Affine,
    main: Colour,
    invert: bool,
    parent_certified: bool,
    /// The top-level line everything in this frame belongs to (None at the top).
    source: Option<u32>,
    depth: u32,
    /// Inside the focused subfile (or there is no focus).
    in_focus: bool,
    /// The top-file line this frame comes from.
    root_line: Option<u32>,
    /// The editable file this frame belongs to, and the line in it when the
    /// frame is a library file referenced from there.
    owner: u32,
    owner_line: Option<u32>,
}

const MAX_DEPTH: u32 = 48;

impl MeshBuilder<'_> {
    pub fn build(&mut self, doc: &Document) -> Mesh {
        let mut mesh = Mesh::default();
        let (main, embedded) = sections(doc);
        let focused = self.focus.is_some();
        let frame = Frame {
            doc,
            range: main,
            xf: Affine::IDENTITY,
            main: self.main_colour,
            invert: false,
            parent_certified: true,
            source: focused.then_some(CONTEXT),
            depth: 0,
            in_focus: !focused,
            root_line: None,
            owner: 0,
            owner_line: None,
        };
        mesh.owners.push(Owner { file: None, xf: Affine::IDENTITY, root_line: None });
        self.expand(&frame, &embedded, &mut mesh);
        mesh.missing.sort();
        mesh.missing.dedup();
        mesh.active_owner = (!focused).then_some(0);
        if let Some(focus) = &self.focus {
            let pick = focus
                .xf
                .and_then(|x| mesh.instances.iter().position(|i| i.xf == x))
                .or(focus.index.filter(|&i| i < mesh.instances.len()))
                .or_else(|| mesh.instances.iter().position(|i| Some(i.root_line) == focus.root_line));
            mesh.active_instance = pick.or((!mesh.instances.is_empty()).then_some(0));
            mesh.active_owner = mesh.active_instance.and_then(|k| {
                let x = mesh.instances[k].xf;
                mesh.owners.iter().position(|o| o.file.as_deref() == Some(focus.name.as_str()) && o.xf == x).map(|i| i as u32)
            });
            if let Some(inv) = mesh.active_instance.and_then(|k| mesh.instances[k].xf.inverse()) {
                move_mesh(&mut mesh, &inv);
            }
        }
        mesh
    }

    fn face(&self, c: Colour, main: Colour) -> Rgba {
        match c {
            Colour::Code(16) => self.colours.face_rgba(main),
            Colour::Code(24) => self.colours.edge_rgba(main),
            c => self.colours.face_rgba(c),
        }
    }

    /// The colour of a type 2 or 5 line, and whether it is one of its own.
    /// Such a line is drawn solid, also in a see-through colour.
    fn line(&self, c: Option<Colour>, main: Colour) -> (Rgba, bool) {
        let c = c.unwrap_or(Colour::EDGE);
        let coloured = c != Colour::EDGE;
        let mut rgba = self.face(c, main);
        if coloured {
            rgba[3] = 255;
        }
        (rgba, coloured)
    }

    fn expand(&mut self, f: &Frame, embedded: &HashMap<String, std::ops::Range<usize>>, mesh: &mut Mesh) {
        let lines = &f.doc.lines[f.range.clone()];
        // A file is certified if it says so before its first geometry line.
        let mut certified = false;
        let mut ccw = true;
        for l in lines {
            if l.kind.is_geometry() {
                break;
            }
            if let Some(("BFC", rest)) = l.kind.meta()
                && rest.starts_with("CERTIFY")
            {
                certified = true;
                ccw = !rest.ends_with("CW") || rest.ends_with("CCW");
            }
        }
        let certified = certified && f.parent_certified;
        let mut clip = true;
        let mut invert_next = false;
        let mirrored = f.xf.det() < 0.0;

        for (k, l) in lines.iter().enumerate() {
            let source = f.source.unwrap_or((f.range.start + k) as u32);
            let owner = OwnerRef { owner: f.owner, line: f.owner_line.unwrap_or((f.range.start + k) as u32) };
            match &l.kind {
                Kind::Comment(_) => {
                    let Some(("BFC", rest)) = l.kind.meta() else { continue };
                    for w in rest.split_whitespace() {
                        match w {
                            "CW" => ccw = false,
                            "CCW" => ccw = true,
                            "CLIP" => clip = true,
                            "NOCLIP" => clip = false,
                            "INVERTNEXT" => invert_next = true,
                            _ => {}
                        }
                    }
                }
                Kind::Ref(r) => {
                    let child_invert = f.invert ^ invert_next;
                    invert_next = false;
                    if f.depth >= MAX_DEPTH {
                        continue;
                    }
                    let c = l.colour.unwrap_or(Colour::MAIN);
                    let child_main = if c == Colour::MAIN || c == Colour::EDGE { f.main } else { c };
                    let key = normalize_name(&r.file);
                    let xf = f.xf.mul(&Affine::from_ref(r));
                    let root_line = f.root_line.unwrap_or((f.range.start + k) as u32);
                    // Entering the focused subfile: its lines are the ones being edited.
                    let enters = !f.in_focus && self.focus.as_ref().is_some_and(|fc| fc.name == key);
                    if enters {
                        mesh.instances.push(Instance { xf, root_line });
                    }
                    // An editable subfile (open in the editor, or next to the part)
                    // becomes the owner of what it draws; a library file belongs
                    // to the line that references it.
                    let own = |mesh: &mut Mesh, editable: bool| {
                        if editable {
                            mesh.owners.push(Owner { file: Some(key.clone()), xf, root_line: Some(root_line) });
                            ((mesh.owners.len() - 1) as u32, None)
                        } else {
                            (owner.owner, Some(owner.line))
                        }
                    };
                    let child = |doc, range, (owner, owner_line): (u32, Option<u32>)| Frame {
                        doc,
                        range,
                        xf,
                        main: child_main,
                        invert: child_invert,
                        parent_certified: certified && clip,
                        source: if enters { None } else { Some(source) },
                        depth: f.depth + 1,
                        in_focus: f.in_focus || enters,
                        root_line: Some(root_line),
                        owner,
                        owner_line,
                    };
                    if let Some(doc) = self.open.and_then(|o| o.get(&key)).copied() {
                        let (main, embedded) = sections(doc);
                        let o = own(mesh, true);
                        self.expand(&child(doc, main, o), &embedded, mesh);
                    } else if let Some(range) = embedded.get(&key) {
                        let o = own(mesh, false);
                        self.expand(&child(f.doc, range.clone(), o), embedded, mesh);
                    } else if let Some((sub, local)) = self.cache.get(self.library, self.base_dir, &r.file) {
                        let (main, _) = sections(&sub);
                        let o = own(mesh, local);
                        self.expand(&child(&sub, main, o), &HashMap::new(), mesh);
                    } else {
                        mesh.missing.push(r.file.clone());
                    }
                }
                Kind::Tri(_) | Kind::Quad(_) => {
                    let c = l.colour.unwrap_or(Colour::MAIN);
                    let colour = self.face(c, f.main);
                    let v: Vec<P3> = l.kind.vertices().iter().map(|v| f.xf.apply(v.f())).collect();
                    let known = certified && clip;
                    let flip = known && (!ccw ^ f.invert ^ mirrored);
                    let winding = if known { Winding::Ccw } else { Winding::Unknown };
                    let mut push = |a: P3, b: P3, c: P3| {
                        let p = if flip { [a, c, b] } else { [a, b, c] };
                        mesh.tris.push(MeshTri { p, colour, winding, source, owner });
                    };
                    push(v[0], v[1], v[2]);
                    if v.len() == 4 {
                        push(v[2], v[3], v[0]);
                    }
                    for k in 0..v.len() {
                        mesh.outlines.push(MeshLine { p: [v[k], v[(k + 1) % v.len()]], colour, coloured: false, source, owner });
                    }
                }
                Kind::Line(v) => {
                    let (colour, coloured) = self.line(l.colour, f.main);
                    mesh.lines.push(MeshLine { p: [f.xf.apply(v[0].f()), f.xf.apply(v[1].f())], colour, coloured, source, owner });
                }
                Kind::Cond(v) => {
                    let (colour, coloured) = self.line(l.colour, f.main);
                    mesh.conds.push(MeshCond { p: v.map(|x| f.xf.apply(x.f())), colour, coloured, source, owner });
                }
                Kind::Empty | Kind::Invalid(_) | Kind::Helper(_) => {}
            }
        }
    }
}

/// Move every point of the mesh, keeping faces facing the same way.
fn move_mesh(mesh: &mut Mesh, xf: &Affine) {
    let flip = xf.det() < 0.0;
    for t in &mut mesh.tris {
        t.p = t.p.map(|p| xf.apply(p));
        if flip {
            t.p.swap(1, 2);
        }
    }
    for l in &mut mesh.lines {
        l.p = l.p.map(|p| xf.apply(p));
    }
    for c in &mut mesh.conds {
        c.p = c.p.map(|p| xf.apply(p));
    }
    for l in &mut mesh.outlines {
        l.p = l.p.map(|p| xf.apply(p));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build(text: &str) -> Mesh {
        let colours = Colours::default();
        let mut cache = SubfileCache::default();
        let mut b = MeshBuilder {
            library: None,
            colours: &colours,
            base_dir: None,
            main_colour: Colour::Code(16),
            cache: &mut cache,
            open: None,
            focus: None,
        };
        b.build(&Document::parse(text))
    }

    #[test]
    fn the_cache_forgets_subfiles_changed_on_disk_and_finds_new_ones() {
        let dir = std::env::temp_dir().join(format!("ldps-cache-disk-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("s")).unwrap();
        let sub = dir.join("s").join("a.dat");
        let _ = std::fs::remove_file(dir.join("s").join("b.dat"));
        std::fs::write(&sub, "3 16 0 0 0 1 0 0 0 1 0\n").unwrap();
        let colours = Colours::default();
        let mut cache = SubfileCache::default();
        let part = Document::parse("1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\a.dat\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\b.dat\n");
        let build = |cache: &mut SubfileCache| {
            MeshBuilder {
                library: None,
                colours: &colours,
                base_dir: Some(&dir),
                main_colour: Colour::Code(16),
                cache,
                open: None,
                focus: None,
            }
            .build(&part)
        };
        assert_eq!(build(&mut cache).tris.len(), 1);
        assert_eq!(cache.forget_changed(true), 0, "nothing changed yet");
        // Another program adds a second triangle (the length changes, so the stamp does).
        std::fs::write(&sub, "3 16 0 0 0 1 0 0 0 1 0\n3 16 0 0 0 2 0 0 0 2 0\n").unwrap();
        assert_eq!(cache.forget_changed(false), 1);
        assert_eq!(build(&mut cache).tris.len(), 2);
        // The missing subfile turns up next to the part.
        std::fs::write(dir.join("s").join("b.dat"), "3 16 0 0 0 1 0 0 0 1 0\n").unwrap();
        assert_eq!(cache.forget_changed(false), 1);
        assert_eq!(build(&mut cache).tris.len(), 3);
        std::fs::remove_file(&sub).unwrap();
        assert_eq!(cache.forget_changed(false), 1, "deleted");
        assert_eq!(build(&mut cache).tris.len(), 1);
    }

    fn normal_z(t: &MeshTri) -> f64 {
        cross(sub(t.p[1], t.p[0]), sub(t.p[2], t.p[0]))[2]
    }

    #[test]
    fn quads_become_two_triangles_with_sources() {
        let m = build("0 t\n4 16 0 0 0 1 0 0 1 1 0 0 1 0\n2 24 0 0 0 1 0 0\n");
        assert_eq!(m.tris.len(), 2);
        assert!(m.tris.iter().all(|t| t.source == 1));
        // A wireframe shows the quad's four sides, not its diagonal.
        assert_eq!(m.outlines.len(), 4);
        assert_eq!(m.lines[0].source, 2);
        assert_eq!(m.tris[0].winding, Winding::Unknown);
    }

    #[test]
    fn bfc_cw_is_flipped_to_ccw() {
        let ccw = build("0 BFC CERTIFY CCW\n3 16 0 0 0 1 0 0 0 1 0\n");
        let cw = build("0 BFC CERTIFY CW\n3 16 0 0 0 0 1 0 1 0 0\n");
        assert_eq!(ccw.tris[0].winding, Winding::Ccw);
        assert!(normal_z(&ccw.tris[0]) > 0.0);
        assert!(normal_z(&cw.tris[0]) > 0.0);
    }

    #[test]
    fn invertnext_and_mirroring_flip_subfiles() {
        let sub = "0 FILE sub.dat\n0 BFC CERTIFY CCW\n3 16 0 0 0 1 0 0 0 1 0\n";
        let plain = build(&format!("0 FILE main.ldr\n0 BFC CERTIFY CCW\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 sub.dat\n{sub}"));
        let inv = build(&format!("0 FILE main.ldr\n0 BFC CERTIFY CCW\n0 BFC INVERTNEXT\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 sub.dat\n{sub}"));
        // Mirror in Z only: the triangle stays in the XY plane but its winding must flip.
        let mir = build(&format!("0 FILE main.ldr\n0 BFC CERTIFY CCW\n1 16 0 0 0 1 0 0 0 1 0 0 0 -1 sub.dat\n{sub}"));
        assert_eq!(plain.tris.len(), 1);
        assert_eq!(plain.tris[0].source, 2);
        assert!(normal_z(&plain.tris[0]) > 0.0);
        assert!(normal_z(&inv.tris[0]) < 0.0);
        assert!(normal_z(&mir.tris[0]) < 0.0);
    }

    #[test]
    fn uncertified_parent_makes_children_unknown() {
        let m = build("0 FILE main.ldr\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 sub.dat\n0 FILE sub.dat\n0 BFC CERTIFY CCW\n3 16 0 0 0 1 0 0 0 1 0\n");
        assert_eq!(m.tris[0].winding, Winding::Unknown);
    }

    #[test]
    fn transforms_compose() {
        let a = Affine([0., 0., 1., 10., 0., 1., 0., 0., -1., 0., 0., 0.]); // rotate 90° about Y, move x+10
        let b = Affine([1., 0., 0., 1., 0., 1., 0., 2., 0., 0., 1., 3.]);
        assert_eq!(a.mul(&b).apply([0., 0., 0.]), a.apply(b.apply([0., 0., 0.])));
        assert_eq!(a.mul(&b).apply([1., 1., 1.]), a.apply(b.apply([1., 1., 1.])));
    }

    #[test]
    fn missing_files_and_picking() {
        let m = build("1 16 0 0 0 1 0 0 0 1 0 0 0 1 nope.dat\n4 16 0 0 0 10 0 0 10 10 0 0 10 0\n");
        assert_eq!(m.missing, ["nope.dat"]);
        assert_eq!(m.pick([2., 2., -5.], [0., 0., 1.]).map(|p| p.0), Some(1));
        assert_eq!(m.pick([20., 2., -5.], [0., 0., 1.]), None);
    }

    #[test]
    fn owners_follow_editable_files_only() {
        // sub.dat is open (editable); the part also has a quad of its own and
        // uses a file embedded in it.
        let sub = Document::parse("3 16 0 0 0 1 0 0 0 1 0\n");
        let part = Document::parse(
            "0 FILE part.dat\n1 16 5 0 0 1 0 0 0 1 0 0 0 1 s/sub.dat\n4 16 0 0 9 1 0 9 1 1 9 0 1 9\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 inner.dat\n0 FILE inner.dat\n2 24 0 0 0 1 0 0\n",
        );
        let open: HashMap<String, &Document> = [("s/sub.dat".to_string(), &sub)].into();
        let colours = Colours::default();
        let mut cache = SubfileCache::default();
        let mut b = MeshBuilder {
            library: None,
            colours: &colours,
            base_dir: None,
            main_colour: Colour::Code(16),
            cache: &mut cache,
            open: Some(&open),
            focus: None,
        };
        let m = b.build(&part);
        assert_eq!(m.owners.len(), 2);
        assert_eq!(m.owners[1].file.as_deref(), Some("s/sub.dat"));
        assert_eq!(m.owners[1].xf.apply([0., 0., 0.]), [5., 0., 0.]);
        // The subfile's triangle: owner 1, its line 0. The part's quad: owner 0, line 2.
        let sub_tri = m.tris.iter().find(|t| t.source == 1).unwrap();
        assert_eq!(sub_tri.owner, OwnerRef { owner: 1, line: 0 });
        assert!(m.tris.iter().filter(|t| t.source == 2).all(|t| t.owner == OwnerRef { owner: 0, line: 2 }));
        // inner.dat is embedded in the part, so it is not edited on its own:
        // it belongs to the line of the part that uses it.
        assert_eq!(m.lines.len(), 1);
        assert_eq!(m.lines[0].owner, OwnerRef { owner: 0, line: 3 });
    }

    #[test]
    fn inverse_undoes_a_transform() {
        let a = Affine([0., 0., -2., 5., 0., 1., 0., -3., 1., 0., 0., 7.]);
        let p = [1.5, -2.0, 4.0];
        let q = a.inverse().unwrap().apply(a.apply(p));
        assert!((0..3).all(|k| (q[k] - p[k]).abs() < 1e-9));
        assert!(Affine([0.; 12]).inverse().is_none());
    }

    #[test]
    fn focus_draws_the_part_around_one_copy_of_a_subfile() {
        // The part uses the subfile twice: moved, and mirrored in X.
        let sub = Document::parse("0 BFC CERTIFY CCW\n3 16 0 0 0 1 0 0 0 1 0\n2 24 0 0 0 1 0 0\n");
        let part = Document::parse(
            "0 BFC CERTIFY CCW\n1 16 10 0 0 1 0 0 0 1 0 0 0 1 s/sub.dat\n1 16 -10 0 0 -1 0 0 0 1 0 0 0 1 s/sub.dat\n4 16 0 0 9 1 0 9 1 1 9 0 1 9\n",
        );
        let open: HashMap<String, &Document> = [("s/sub.dat".to_string(), &sub)].into();
        let colours = Colours::default();
        let mut cache = SubfileCache::default();
        let mut build = |root_line| {
            let focus = Some(Focus { name: "s/sub.dat".into(), index: None, root_line, xf: None });
            let mut b = MeshBuilder {
                library: None,
                colours: &colours,
                base_dir: None,
                main_colour: Colour::Code(16),
                cache: &mut cache,
                open: Some(&open),
                focus,
            };
            b.build(&part)
        };
        let m = build(Some(2));
        assert_eq!(m.instances.len(), 2);
        assert_eq!(m.active_instance, Some(1));
        // The subfile's lines keep their own numbers; the rest is context.
        assert_eq!(m.tris.iter().filter(|t| t.source == 1).count(), 2);
        assert_eq!(m.tris.iter().filter(|t| t.source == CONTEXT).count(), 2);
        assert_eq!(m.lines.iter().filter(|l| l.source == 2).count(), 2);
        // Drawn in the mirrored copy's own coordinates, still facing +Z.
        let own = m.tris.iter().find(|t| t.source == 1 && t.p.iter().all(|p| p[0].abs() < 1.5)).unwrap();
        assert_eq!(own.p[0], [0., 0., 0.]);
        assert!(normal_z(own) > 0.0);
        // The context quad was mirrored along with it.
        assert!(m.tris.iter().filter(|t| t.source == CONTEXT).all(|t| t.p.iter().all(|p| p[2] == 9.0 && p[0] <= -10.0)));
        // Without a line to prefer, the first copy is used; context is never picked.
        assert_eq!(build(None).active_instance, Some(0));
        assert_eq!(m.pick([20.5, 0.5, -5.], [0., 0., 1.]), None);
    }
}
