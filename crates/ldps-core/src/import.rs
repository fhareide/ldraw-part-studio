//! Build an LDraw part from a mesh handed over by tex2ldraw (LEGO's own geometry).
//!
//! The hand-over is an OBJ in LDU and LDraw axes with one object per colour
//! region of the mould (`Shell`, `Exp_ColorChange_1`, ...), each with a
//! `usemtl ldraw_<code>`, plus `Studs` (generated studs) and `VME_*`
//! decoration layers. From it this makes:
//!
//! - the corners welded and degenerate triangles dropped;
//! - studs as `stud.dat` references;
//! - regions of the same colour as one body; with several colours, a
//!   subpart per colour, referenced in that colour (the main one as 16);
//! - flat triangle pairs joined into quads;
//! - edge and conditional lines by fold angle, and edge lines where two
//!   moulded colours meet (open borders of each colour's subpart);
//! - faces wound counter-clockwise seen from outside, whichever way the
//!   hand-over winds them (`outward`).

use crate::edit::polygon_text;
use crate::geometry::{V3, cross, len, sub};
use crate::model::Document;
use crate::round::Precision;
use crate::tools::{EdgerOptions, RectifierOptions, Surroundings, edger, new_vertex, rectify};
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Debug, Default)]
pub struct ObjObject {
    pub name: String,
    /// LDraw colour code from `usemtl ldraw_<code>`, 16 when none.
    pub colour: u32,
    pub tris: Vec<[V3; 3]>,
}

/// The objects of an OBJ, in file order. Faces with more than three corners
/// are fanned into triangles.
pub fn parse_obj(text: &str) -> Vec<ObjObject> {
    let mut verts: Vec<V3> = vec![];
    let mut objs: Vec<ObjObject> = vec![];
    for line in text.lines() {
        let mut it = line.split_whitespace();
        match it.next() {
            Some("v") => {
                let p: Vec<f64> = it.take(3).filter_map(|s| s.parse().ok()).collect();
                if p.len() == 3 {
                    verts.push([p[0], p[1], p[2]]);
                }
            }
            Some("o") | Some("g") => {
                objs.push(ObjObject { name: it.collect::<Vec<_>>().join(" "), colour: 16, tris: vec![] });
            }
            Some("usemtl") => {
                let code = it.next().and_then(|m| m.strip_prefix("ldraw_")).and_then(|c| c.parse().ok());
                if objs.is_empty() {
                    objs.push(ObjObject { name: "Shell".into(), colour: 16, tris: vec![] });
                }
                if let (Some(o), Some(c)) = (objs.last_mut(), code) {
                    o.colour = c;
                }
            }
            Some("f") => {
                let idx: Vec<usize> = it
                    .filter_map(|s| s.split('/').next()?.parse::<i64>().ok())
                    .filter_map(|i| if i > 0 { Some(i as usize - 1) } else { verts.len().checked_sub((-i) as usize) })
                    .collect();
                if objs.is_empty() {
                    objs.push(ObjObject { name: "Shell".into(), colour: 16, tris: vec![] });
                }
                let o = objs.last_mut().unwrap();
                for k in 1..idx.len().saturating_sub(1) {
                    if let (Some(&a), Some(&b), Some(&c)) = (verts.get(idx[0]), verts.get(idx[k]), verts.get(idx[k + 1])) {
                        o.tris.push([a, b, c]);
                    }
                }
            }
            _ => {}
        }
    }
    objs.retain(|o| !o.tris.is_empty());
    objs
}

#[derive(Clone, Copy, Debug)]
pub struct ImportOptions {
    /// Corners closer than this (LDU) become one.
    pub weld: f64,
    /// Join flat triangle pairs into quads.
    pub quads: bool,
    /// Replace the generated studs with `stud.dat`. Off: each stud stays as
    /// geometry, a block of lines of its own at the end of the main file,
    /// listed in [`ImportStats::stud_blocks`] so it can be offered as a
    /// replacement.
    pub stud_primitives: bool,
    /// Edge lines where two moulded colours meet.
    pub colour_edges: bool,
    pub edges: EdgerOptions,
    pub precision: Precision,
    /// Moves the mesh before anything else (row-major 3x3 then translation).
    pub transform: Option<[f64; 12]>,
}

impl Default for ImportOptions {
    fn default() -> Self {
        ImportOptions {
            weld: 0.01,
            quads: true,
            stud_primitives: true,
            colour_edges: true,
            edges: EdgerOptions { hard_deg: 35.0, ..EdgerOptions::default() },
            precision: Precision { coords: 3, matrix: 5 },
            transform: None,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct PartInfo {
    /// File name of the part, for example `112021.dat`.
    pub name: String,
    pub title: String,
    pub author: String,
    /// Extra header lines (`0 !KEYWORDS ...`, `0 // ...`).
    pub extra: Vec<String>,
    /// `0 !HISTORY ...` lines, for the part and its subparts.
    pub history: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct BuiltFile {
    /// Reference name: `112021.dat` or `s\112021s01.dat`.
    pub name: String,
    pub text: String,
}

#[derive(Clone, Debug, Default)]
pub struct ImportStats {
    pub triangles_in: usize,
    pub triangles: usize,
    pub quads: usize,
    pub edges: usize,
    pub conds: usize,
    pub studs: usize,
    pub colours: usize,
    /// With `stud_primitives` off: where each stud stands (for `stud.dat`),
    /// its colour as written, and its lines in the main file (0-based).
    pub stud_blocks: Vec<StudBlock>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StudBlock {
    pub at: V3,
    pub colour: String,
    pub lines: Vec<usize>,
}

/// The length one unit of an OBJ file stands for, to bring it to LDU
/// (1 LDU = 0.4 mm).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjUnits {
    Ldu,
    Millimetres,
    Centimetres,
    Metres,
    Inches,
}

impl ObjUnits {
    pub const ALL: [ObjUnits; 5] = [ObjUnits::Ldu, ObjUnits::Millimetres, ObjUnits::Centimetres, ObjUnits::Metres, ObjUnits::Inches];

    /// LDU per unit.
    pub fn scale(self) -> f64 {
        match self {
            ObjUnits::Ldu => 1.0,
            ObjUnits::Millimetres => 2.5,
            ObjUnits::Centimetres => 25.0,
            ObjUnits::Metres => 2500.0,
            ObjUnits::Inches => 63.5,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ObjUnits::Ldu => "LDU",
            ObjUnits::Millimetres => "millimetres",
            ObjUnits::Centimetres => "centimetres",
            ObjUnits::Metres => "metres",
            ObjUnits::Inches => "inches",
        }
    }
}

/// Which axis of the OBJ file points up. LDraw's up is -Y; most programs
/// write +Y up, CAD programs (and Blender without its conversion) +Z.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjUp {
    LDraw,
    PlusY,
    PlusZ,
}

impl ObjUp {
    pub const ALL: [ObjUp; 3] = [ObjUp::LDraw, ObjUp::PlusY, ObjUp::PlusZ];

    pub fn label(self) -> &'static str {
        match self {
            ObjUp::LDraw => "-Y (LDraw)",
            ObjUp::PlusY => "+Y (most programs)",
            ObjUp::PlusZ => "+Z (CAD, Blender)",
        }
    }

    /// The rotation to LDraw axes (row-major). Each is a proper rotation,
    /// so faces keep their winding.
    fn rotation(self) -> [f64; 9] {
        match self {
            ObjUp::LDraw => [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
            // (x, y, z) -> (x, -y, -z): half a turn about X.
            ObjUp::PlusY => [1.0, 0.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, -1.0],
            // (x, y, z) -> (x, -z, y): a quarter turn about X.
            ObjUp::PlusZ => [1.0, 0.0, 0.0, 0.0, 0.0, -1.0, 0.0, 1.0, 0.0],
        }
    }
}

/// How an OBJ made elsewhere is brought into LDraw's units and axes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ObjPlacement {
    /// LDU per unit of the file (see [`ObjUnits::scale`]).
    pub scale: f64,
    pub up: ObjUp,
    /// Centre the mesh on the Y axis and stand it on Y = 0.
    pub to_origin: bool,
}

impl Default for ObjPlacement {
    fn default() -> Self {
        ObjPlacement { scale: 1.0, up: ObjUp::LDraw, to_origin: false }
    }
}

/// The corners of the box around the objects (without decoration layers),
/// moved by `m`; `None` for no faces.
pub fn obj_bounds(objs: &[ObjObject], m: Option<&[f64; 12]>) -> Option<(V3, V3)> {
    let mut b: Option<(V3, V3)> = None;
    for p in objs.iter().filter(|o| !o.name.starts_with("VME_")).flat_map(|o| o.tris.iter().flatten()) {
        let p = m.map_or(*p, |m| apply_xf(m, *p));
        let (lo, hi) = b.get_or_insert((p, p));
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    b
}

/// The transform for [`ImportOptions::transform`] that places `objs` as
/// `pl` says; `None` when it would change nothing.
pub fn obj_transform(objs: &[ObjObject], pl: &ObjPlacement) -> Option<[f64; 12]> {
    let r = pl.up.rotation();
    let mut m = [0.0; 12];
    for k in 0..9 {
        m[k] = r[k] * pl.scale;
    }
    if pl.to_origin
        && let Some((lo, hi)) = obj_bounds(objs, Some(&m))
    {
        // Centred in X and Z, the bottom (largest Y) on Y = 0.
        m[9] = -(lo[0] + hi[0]) / 2.0;
        m[10] = -hi[1];
        m[11] = -(lo[2] + hi[2]) / 2.0;
    }
    let identity = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0];
    (m != identity).then_some(m)
}

/// Whether the OBJ came from tex2ldraw (colours as `usemtl ldraw_<code>`):
/// those are in LDU and LDraw axes already.
pub fn obj_is_ldraw(text: &str) -> bool {
    text.lines().any(|l| l.trim_start().starts_with("usemtl ldraw_"))
}

fn apply_xf(m: &[f64; 12], p: V3) -> V3 {
    [
        m[0] * p[0] + m[1] * p[1] + m[2] * p[2] + m[9],
        m[3] * p[0] + m[4] * p[1] + m[5] * p[2] + m[10],
        m[6] * p[0] + m[7] * p[1] + m[8] * p[2] + m[11],
    ]
}

/// Welds corners: every point is replaced by the first point seen within
/// `tol` of it (looked up in a grid of `tol`-sized cells).
struct Welder {
    tol: f64,
    cells: HashMap<[i64; 3], Vec<V3>>,
}

impl Welder {
    fn get(&mut self, p: V3) -> V3 {
        let c = p.map(|v| (v / self.tol).floor() as i64);
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    if let Some(list) = self.cells.get(&[c[0] + dx, c[1] + dy, c[2] + dz]) {
                        for q in list {
                            if len(sub(*q, p)) <= self.tol {
                                return *q;
                            }
                        }
                    }
                }
            }
        }
        self.cells.entry(c).or_default().push(p);
        p
    }
}

/// Triangles grouped into pieces that share corners.
fn components(tris: &[[V3; 3]]) -> Vec<Vec<usize>> {
    let key = |p: V3| p.map(|v| (v * 1000.0).round() as i64);
    let mut parent: Vec<usize> = (0..tris.len()).collect();
    fn find(p: &mut [usize], i: usize) -> usize {
        let mut r = i;
        while p[r] != r {
            r = p[r];
        }
        let mut j = i;
        while p[j] != r {
            let n = p[j];
            p[j] = r;
            j = n;
        }
        r
    }
    let mut first: HashMap<[i64; 3], usize> = HashMap::new();
    for (i, t) in tris.iter().enumerate() {
        for &p in t {
            let k = key(p);
            match first.get(&k) {
                Some(&j) => {
                    let (a, b) = (find(&mut parent, i), find(&mut parent, j));
                    parent[a] = b;
                }
                None => {
                    first.insert(k, i);
                }
            }
        }
    }
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..tris.len() {
        let r = find(&mut parent, i);
        groups.entry(r).or_default().push(i);
    }
    groups.into_values().collect()
}

/// A stud found in the mesh: where `stud.dat` goes, and its triangles.
type Stud = (V3, Vec<[V3; 3]>);

/// `stud.dat` placements for the generated studs: each piece about 12 LDU
/// across and 4 high becomes a stud standing on its lowest point (LDraw's Y
/// points down, so that is its largest Y). Pieces that do not look like a
/// stud are returned as triangles.
fn studs(tris: &[[V3; 3]]) -> (Vec<Stud>, Vec<[V3; 3]>) {
    let mut at = vec![];
    let mut rest = vec![];
    for g in components(tris) {
        let pts: Vec<V3> = g.iter().flat_map(|&i| tris[i]).collect();
        let lo = (0..3).map(|k| pts.iter().map(|p| p[k]).fold(f64::MAX, f64::min)).collect::<Vec<_>>();
        let hi = (0..3).map(|k| pts.iter().map(|p| p[k]).fold(f64::MIN, f64::max)).collect::<Vec<_>>();
        let (w, h, d) = (hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]);
        if (w - 12.0).abs() < 1.0 && (d - 12.0).abs() < 1.0 && (h - 4.0).abs() < 1.5 {
            at.push(([(lo[0] + hi[0]) / 2.0, hi[1], (lo[2] + hi[2]) / 2.0], g.iter().map(|&i| tris[i]).collect()));
        } else {
            rest.extend(g.iter().map(|&i| tris[i]));
        }
    }
    (at, rest)
}

fn area(t: &[V3; 3]) -> f64 {
    len(cross(sub(t[1], t[0]), sub(t[2], t[0]))) / 2.0
}

fn header(name: &str, title: &str, info: &PartInfo, org: &str, extra: &[String]) -> Vec<String> {
    let mut h = vec![
        format!("0 {title}"),
        format!("0 Name: {name}"),
        format!("0 Author: {}", info.author),
        format!("0 !LDRAW_ORG {org}"),
        "0 !LICENSE Licensed under CC BY 4.0 : see CAreadme.txt".to_string(),
        String::new(),
        "0 BFC CERTIFY CCW".to_string(),
        String::new(),
    ];
    h.splice(4..4, extra.iter().cloned());
    if !info.history.is_empty() {
        h.extend(info.history.iter().cloned());
        h.push(String::new());
    }
    h
}

/// Faces of one colour as a finished body: quads joined, lines added.
/// `before`: lines other bodies already have, so none is drawn twice.
/// `around`: faces next to this body that count as its neighbours.
fn body(tris: &[[V3; 3]], o: &ImportOptions, before: &[[V3; 2]], around: &[[V3; 3]]) -> Vec<String> {
    let p = o.precision;
    let text: Vec<String> = tris
        .iter()
        .filter_map(|t| polygon_text("16", &t.map(|v| new_vertex(v, p.coords))))
        .collect();
    let mut doc = Document::parse(&text.join("\n"));
    if o.quads {
        let r = rectify(&doc, None, RectifierOptions::default());
        doc.apply(&r.edits);
    }
    let r = edger(&doc, None, Surroundings { lines: before, conds: &[], faces: around, owners: &[] }, o.edges, p);
    doc.apply(&r.edits);
    doc.lines.iter().map(|l| l.raw.clone()).filter(|l| !l.trim().is_empty()).collect()
}

fn line_points(lines: &[String]) -> Vec<[V3; 2]> {
    lines
        .iter()
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            if (f.first() == Some(&"2") || f.first() == Some(&"5")) && f.len() >= 8 {
                let n: Vec<f64> = f[2..8].iter().filter_map(|s| s.parse().ok()).collect();
                (n.len() == 6).then(|| [[n[0], n[1], n[2]], [n[3], n[4], n[5]]])
            } else {
                None
            }
        })
        .collect()
}

/// The part's files (main file first) from the hand-over's objects.
/// Whether triangles wound as given face outwards (LDraw's CCW: the cross
/// product of the first two sides points to the visible side): true when the
/// mesh's signed volume, about its own middle, is positive. A mesh that
/// encloses next to nothing (a flat sheet) gives no answer and is kept.
fn outward(tris: &[[V3; 3]]) -> bool {
    let n = (tris.len() * 3).max(1) as f64;
    let mid = tris.iter().flatten().fold([0.0; 3], |m, p| [m[0] + p[0] / n, m[1] + p[1] / n, m[2] + p[2] / n]);
    let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
    let mut vol = 0.0;
    for t in tris {
        let [a, b, c] = t.map(|p| sub(p, mid));
        let x = cross(b, c);
        vol += (a[0] * x[0] + a[1] * x[1] + a[2] * x[2]) / 6.0;
        for p in t {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
    }
    let size = len(sub(hi, lo));
    vol >= -1e-3 * size * size * size
}

pub fn build_part(objs: &[ObjObject], info: &PartInfo, o: &ImportOptions) -> (Vec<BuiltFile>, ImportStats) {
    let mut st = ImportStats::default();
    let shapes: Vec<&ObjObject> = objs.iter().filter(|obj| !obj.name.starts_with("VME_")).collect();
    let place = |t: &[V3; 3]| t.map(|p| o.transform.map_or(p, |m| apply_xf(&m, p)));
    // One decision for the whole mesh: its pieces share the hand-over's winding.
    let all: Vec<[V3; 3]> = shapes.iter().flat_map(|obj| obj.tris.iter().map(place)).collect();
    let turn = !outward(&all);
    let mut weld = Welder { tol: o.weld.max(1e-6), cells: HashMap::new() };
    let mut by_colour: BTreeMap<u32, Vec<[V3; 3]>> = BTreeMap::new();
    let mut order: Vec<u32> = vec![];
    let mut stud_at = vec![];
    // Decoration layers (VME_) are left out: the print comes separately.
    for obj in shapes {
        st.triangles_in += obj.tris.len();
        let moved: Vec<[V3; 3]> = obj
            .tris
            .iter()
            .map(|t| {
                let [a, b, c] = place(t);
                if turn { [a, c, b] } else { [a, b, c] }
            })
            .collect();
        let tris = if obj.name == "Studs" {
            let (at, rest) = studs(&moved);
            stud_at.extend(at.into_iter().map(|(p, t)| (p, obj.colour, t)));
            rest
        } else {
            moved
        };
        let welded = tris
            .iter()
            .map(|t| t.map(|p| weld.get(p)))
            .filter(|t| t[0] != t[1] && t[1] != t[2] && t[0] != t[2] && area(t) > 1e-6);
        if !order.contains(&obj.colour) {
            order.push(obj.colour);
        }
        by_colour.entry(obj.colour).or_default().extend(welded);
    }
    st.studs = stud_at.len();
    st.colours = order.len();
    let main = order.first().copied().unwrap_or(16);
    let stem = info.name.trim_end_matches(".dat").to_string();

    let mut files = vec![];
    let mut refs: Vec<String> = vec![];
    let mut lines: Vec<[V3; 2]> = vec![];
    let single = order.len() == 1;
    for (n, colour) in order.iter().enumerate() {
        let tris = &by_colour[colour];
        let around: Vec<[V3; 3]> = if o.colour_edges {
            vec![]
        } else {
            by_colour.iter().filter(|(c, _)| *c != colour).flat_map(|(_, t)| t.iter().copied()).collect()
        };
        let mut b = body(tris, o, &lines, &around);
        lines.extend(line_points(&b));
        st.triangles += b.iter().filter(|l| l.starts_with("3 ")).count();
        st.quads += b.iter().filter(|l| l.starts_with("4 ")).count();
        st.edges += b.iter().filter(|l| l.starts_with("2 ")).count();
        st.conds += b.iter().filter(|l| l.starts_with("5 ")).count();
        if single {
            refs.append(&mut b);
        } else {
            let sub = format!("s\\{stem}s{:02}.dat", n + 1);
            let what = if *colour == main { "Main Colour".to_string() } else { format!("Colour {}", n + 1) };
            let mut text = header(&sub, &format!("~{} {what}", info.title), info, "Unofficial_Subpart", &[]);
            text.append(&mut b);
            files.push(BuiltFile { name: sub.clone(), text: text.join("\n") + "\n" });
            let c = if *colour == main { 16 } else { *colour };
            refs.push(format!("1 {c} 0 0 0 1 0 0 0 1 0 0 0 1 {sub}"));
        }
    }
    let mut blocks = vec![];
    for (s, c, tris) in &stud_at {
        if o.stud_primitives {
            let v = new_vertex(*s, o.precision.coords);
            refs.push(format!("1 16 {} {} {} 1 0 0 0 1 0 0 0 1 stud.dat", v.x, v.y, v.z));
            continue;
        }
        let welded: Vec<[V3; 3]> = tris.iter().map(|t| t.map(|p| weld.get(p))).filter(|t| area(t) > 1e-6).collect();
        let colour = if *c == main { "16".to_string() } else { c.to_string() };
        let mut b = body(&welded, o, &lines, &[]);
        for l in &mut b {
            if l.starts_with("3 16 ") || l.starts_with("4 16 ") {
                l.replace_range(2..4, &colour);
            }
        }
        blocks.push((*s, colour, b));
    }
    let mut text = header(&info.name, &info.title, info, "Unofficial_Part", &info.extra);
    text.extend(refs);
    for (s, colour, b) in blocks {
        let first = text.len();
        text.push("0 // Stud".to_string());
        text.extend(b);
        st.stud_blocks.push(StudBlock { at: s, colour, lines: (first..text.len()).collect() });
    }
    files.insert(0, BuiltFile { name: info.name.clone(), text: text.join("\n") + "\n" });
    (files, st)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_lines_go_in_the_part_and_its_subparts() {
        let obj = "v 0 0 0\nv 10 0 0\nv 10 0 10\nv 0 0 10\no A\nusemtl ldraw_4\nf 1 2 3\no B\nusemtl ldraw_1\nf 1 3 4\n";
        let history = vec!["0 !HISTORY 2026-12-15 {LEGO Instructions App} Original part shape".to_string()];
        let info = PartInfo { name: "1.dat".into(), title: "Test".into(), author: "A [a]".into(), history: history.clone(), ..Default::default() };
        let (files, _) = build_part(&parse_obj(obj), &info, &ImportOptions::default());
        assert_eq!(files.len(), 3);
        for f in &files {
            assert!(f.text.contains(&format!("0 BFC CERTIFY CCW\n\n{}\n\n", history[0])), "{}", f.text);
            let doc = Document::parse(&f.text);
            let mut out = vec![];
            crate::header::check_header(&doc, Some(&f.name), &mut out);
            assert!(!out.iter().any(|i| i.code == "header-history" || i.code == "header-order"), "{out:?}");
        }
    }

    const CUBE_HALF: &str = "o Shell\nusemtl ldraw_14\nv 0 0 0\nv 10 0 0\nv 10 0 10\nv 0 0 10\nf 1 2 3\nf 1 3 4\n\
o Exp_ColorChange_1\nusemtl ldraw_4\nv 0 0 0\nv 0 10 0\nv 10 10 0\nv 10 0 0\nf 5 6 7\nf 5 7 8\n";

    #[test]
    fn parses_objects_and_colours() {
        let o = parse_obj(CUBE_HALF);
        assert_eq!(o.len(), 2);
        assert_eq!((o[0].colour, o[1].colour), (14, 4));
        assert_eq!(o[1].tris.len(), 2);
    }

    #[test]
    fn colours_become_subparts_with_border_edges() {
        let info = PartInfo { name: "99999.dat".into(), title: "Test".into(), author: "A".into(), ..Default::default() };
        let (files, st) = build_part(&parse_obj(CUBE_HALF), &info, &ImportOptions::default());
        assert_eq!(files.len(), 3);
        assert!(files[0].text.contains("1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\99999s01.dat"));
        assert!(files[0].text.contains("1 4 0 0 0 1 0 0 0 1 0 0 0 1 s\\99999s02.dat"));
        assert_eq!(st.quads, 2);
        // The shared border (0,0,0)-(10,0,0) is drawn once, by the first colour.
        let border = |t: &str| t.lines().filter(|l| *l == "2 24 0 0 0 10 0 0" || *l == "2 24 10 0 0 0 0 0").count();
        assert_eq!(border(&files[1].text) + border(&files[2].text), 1, "{}\n{}", files[1].text, files[2].text);
    }

    /// A closed 10 LDU cube, its faces outward (CCW) or inward.
    fn cube(out: bool) -> ObjObject {
        let v = |i: usize| [(i & 1) as f64 * 10.0, (i >> 1 & 1) as f64 * 10.0, (i >> 2 & 1) as f64 * 10.0];
        // Each side's corners counter-clockwise seen from outside, with
        // y down as in LDraw: the cross product points out.
        let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
        let mut tris = vec![];
        for q in quads {
            for t in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
                let t = t.map(v);
                tris.push(if out { t } else { [t[0], t[2], t[1]] });
            }
        }
        ObjObject { name: "Shell".into(), colour: 16, tris }
    }

    /// Signed volume of a part's faces as written (positive: CCW outward).
    fn written_volume(text: &str) -> f64 {
        let mut vol = 0.0;
        for l in text.lines() {
            let t: Vec<f64> = l.split_whitespace().filter_map(|w| w.parse().ok()).collect();
            let corners = match t.first() {
                Some(&k) if k == 3.0 && t.len() == 11 => 3,
                Some(&k) if k == 4.0 && t.len() == 14 => 4,
                _ => continue,
            };
            let p = |i: usize| [t[2 + 3 * i] - 5.0, t[3 + 3 * i] - 5.0, t[4 + 3 * i] - 5.0];
            for k in 1..corners - 1 {
                let x = cross(p(k), p(k + 1));
                vol += (p(0)[0] * x[0] + p(0)[1] * x[1] + p(0)[2] * x[2]) / 6.0;
            }
        }
        vol
    }

    #[test]
    fn the_test_cube_is_wound_as_ldraw_means_ccw() {
        // LDraw's own disc (p/4-4disc.dat, CCW): its first triangle's cross
        // product points up (-Y), the side a stud's top shows.
        let x = cross(sub([1.0, 0.0, 0.0], [0.0; 3]), sub([0.9239, 0.0, 0.3827], [0.0; 3]));
        assert!(x[1] < 0.0);
        assert!(outward(&cube(true).tris));
        assert!(!outward(&cube(false).tris));
    }

    #[test]
    fn faces_come_out_counter_clockwise_seen_from_outside_either_way_they_came() {
        let info = PartInfo { name: "1.dat".into(), title: "T".into(), author: "A".into(), ..Default::default() };
        for out in [true, false] {
            let (files, _) = build_part(&[cube(out)], &info, &ImportOptions::default());
            let vol = written_volume(&files[0].text);
            assert!((vol - 1000.0).abs() < 1.0, "came {}: volume {vol}\n{}", if out { "outward" } else { "inward" }, files[0].text);
        }
    }

    #[test]
    fn a_flat_sheet_keeps_its_winding() {
        let sheet = |up: bool| {
            let (a, b, c) = ([0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 0.0, 10.0]);
            ObjObject { name: "Shell".into(), colour: 16, tris: vec![if up { [a, b, c] } else { [a, c, b] }] }
        };
        assert!(outward(&sheet(true).tris) && outward(&sheet(false).tris));
    }

    #[test]
    fn studs_become_primitives() {
        // A 12 x 4 x 12 box standing on y = 0.
        let mut obj = ObjObject { name: "Studs".into(), colour: 16, tris: vec![] };
        let (a, b) = ([-6.0, -4.0, -6.0], [6.0, 0.0, 6.0]);
        obj.tris.push([a, [b[0], a[1], a[2]], [b[0], b[1], b[2]]]);
        obj.tris.push([a, [b[0], b[1], b[2]], [a[0], b[1], b[2]]]);
        let info = PartInfo { name: "1.dat".into(), title: "T".into(), author: "A".into(), ..Default::default() };
        let (files, st) = build_part(&[obj], &info, &ImportOptions::default());
        assert_eq!(st.studs, 1);
        assert!(files[0].text.contains("1 16 0 0 0 1 0 0 0 1 0 0 0 1 stud.dat"));
        // Off: the stud stays as faces, in a block of its own that says where
        // stud.dat would go.
        let o = ImportOptions { stud_primitives: false, ..ImportOptions::default() };
        let mut red = obj_for_test();
        red.colour = 4;
        let shell = ObjObject { name: "Shell".into(), colour: 14, tris: vec![[[0.0, 0.0, 0.0], [20.0, 0.0, 0.0], [0.0, 0.0, 20.0]]] };
        let (files, st) = build_part(&[shell, red], &info, &o);
        assert!(!files[0].text.contains("stud.dat"));
        assert_eq!(st.stud_blocks.len(), 1);
        let b = &st.stud_blocks[0];
        assert_eq!((b.at, b.colour.as_str()), ([0.0, 0.0, 0.0], "4"));
        let lines: Vec<&str> = files[0].text.lines().collect();
        assert_eq!(lines[b.lines[0]], "0 // Stud");
        assert!(b.lines[1..].iter().any(|&i| lines[i].starts_with("3 4 ") || lines[i].starts_with("4 4 ")), "{lines:?}");
        assert_eq!(*b.lines.last().unwrap(), lines.len() - 1);
    }

    #[test]
    fn placement_brings_a_y_up_mesh_in_millimetres_to_ldraw() {
        // A 8 mm cube standing on y = 0..8, as most programs write it.
        let obj = ObjObject { name: "Cube".into(), colour: 16, tris: vec![[[0.0, 0.0, 0.0], [8.0, 8.0, 0.0], [0.0, 8.0, 8.0]]] };
        let pl = ObjPlacement { scale: ObjUnits::Millimetres.scale(), up: ObjUp::PlusY, to_origin: false };
        let m = obj_transform(std::slice::from_ref(&obj), &pl).unwrap();
        let (lo, hi) = obj_bounds(std::slice::from_ref(&obj), Some(&m)).unwrap();
        assert_eq!((lo, hi), ([0.0, -20.0, -20.0], [20.0, 0.0, 0.0]), "20 LDU, up is -Y");
        // Put on the origin: centred in X and Z, bottom on Y = 0.
        let m = obj_transform(std::slice::from_ref(&obj), &ObjPlacement { to_origin: true, ..pl }).unwrap();
        let (lo, hi) = obj_bounds(std::slice::from_ref(&obj), Some(&m)).unwrap();
        assert_eq!((lo, hi), ([-10.0, -20.0, -10.0], [10.0, 0.0, 10.0]));
        // Z up: what was +Z becomes -Y.
        let m = obj_transform(std::slice::from_ref(&obj), &ObjPlacement { scale: 1.0, up: ObjUp::PlusZ, to_origin: false }).unwrap();
        assert_eq!(apply_xf(&m, [1.0, 2.0, 3.0]), [1.0, -3.0, 2.0]);
        assert!(obj_transform(&[obj], &ObjPlacement::default()).is_none(), "as is");
    }

    #[test]
    fn tex2ldraw_hand_overs_are_recognised() {
        assert!(obj_is_ldraw("o Shell\nusemtl ldraw_4\nv 0 0 0\n"));
        assert!(!obj_is_ldraw("o Cube\nusemtl Material.001\nv 0 0 0\n"));
    }

    fn obj_for_test() -> ObjObject {
        let mut obj = ObjObject { name: "Studs".into(), colour: 16, tris: vec![] };
        let (a, b) = ([-6.0, -4.0, -6.0], [6.0, 0.0, 6.0]);
        obj.tris.push([a, [b[0], a[1], a[2]], [b[0], b[1], b[2]]]);
        obj.tris.push([a, [b[0], b[1], b[2]], [a[0], b[1], b[2]]]);
        obj
    }
}
