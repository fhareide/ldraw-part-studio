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
//!   moulded colours meet (open borders of each colour's subpart).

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
    /// Replace the generated studs with `stud.dat`.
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

/// `stud.dat` placements for the generated studs: each piece about 12 LDU
/// across and 4 high becomes a stud standing on its lowest point (LDraw's Y
/// points down, so that is its largest Y). Pieces that do not look like a
/// stud are returned as triangles.
fn studs(tris: &[[V3; 3]]) -> (Vec<V3>, Vec<[V3; 3]>) {
    let mut at = vec![];
    let mut rest = vec![];
    for g in components(tris) {
        let pts: Vec<V3> = g.iter().flat_map(|&i| tris[i]).collect();
        let lo = (0..3).map(|k| pts.iter().map(|p| p[k]).fold(f64::MAX, f64::min)).collect::<Vec<_>>();
        let hi = (0..3).map(|k| pts.iter().map(|p| p[k]).fold(f64::MIN, f64::max)).collect::<Vec<_>>();
        let (w, h, d) = (hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]);
        if (w - 12.0).abs() < 1.0 && (d - 12.0).abs() < 1.0 && (h - 4.0).abs() < 1.5 {
            at.push([(lo[0] + hi[0]) / 2.0, hi[1], (lo[2] + hi[2]) / 2.0]);
        } else {
            rest.extend(g.iter().map(|&i| tris[i]));
        }
    }
    (at, rest)
}

fn area(t: &[V3; 3]) -> f64 {
    len(cross(sub(t[1], t[0]), sub(t[2], t[0]))) / 2.0
}

fn header(name: &str, title: &str, author: &str, org: &str, extra: &[String]) -> Vec<String> {
    let mut h = vec![
        format!("0 {title}"),
        format!("0 Name: {name}"),
        format!("0 Author: {author}"),
        format!("0 !LDRAW_ORG {org}"),
        "0 !LICENSE Licensed under CC BY 4.0 : see CAreadme.txt".to_string(),
        String::new(),
        "0 BFC CERTIFY CCW".to_string(),
        String::new(),
    ];
    h.splice(4..4, extra.iter().cloned());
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
    let r = edger(&doc, None, Surroundings { lines: before, faces: around }, o.edges, p);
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
pub fn build_part(objs: &[ObjObject], info: &PartInfo, o: &ImportOptions) -> (Vec<BuiltFile>, ImportStats) {
    let mut st = ImportStats::default();
    let mut weld = Welder { tol: o.weld.max(1e-6), cells: HashMap::new() };
    let mut by_colour: BTreeMap<u32, Vec<[V3; 3]>> = BTreeMap::new();
    let mut order: Vec<u32> = vec![];
    let mut stud_at = vec![];
    for obj in objs {
        if obj.name.starts_with("VME_") {
            continue; // decoration layers: the print comes separately
        }
        st.triangles_in += obj.tris.len();
        let moved: Vec<[V3; 3]> = obj
            .tris
            .iter()
            .map(|t| t.map(|p| o.transform.map_or(p, |m| apply_xf(&m, p))))
            .collect();
        let tris = if obj.name == "Studs" && o.stud_primitives {
            let (at, rest) = studs(&moved);
            stud_at.extend(at);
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
            let mut text = header(&sub, &format!("~{} {what}", info.title), &info.author, "Unofficial_Subpart", &[]);
            text.append(&mut b);
            files.push(BuiltFile { name: sub.clone(), text: text.join("\n") + "\n" });
            let c = if *colour == main { 16 } else { *colour };
            refs.push(format!("1 {c} 0 0 0 1 0 0 0 1 0 0 0 1 {sub}"));
        }
    }
    for s in &stud_at {
        let v = new_vertex(*s, o.precision.coords);
        refs.push(format!("1 16 {} {} {} 1 0 0 0 1 0 0 0 1 stud.dat", v.x, v.y, v.z));
    }
    let mut text = header(&info.name, &info.title, &info.author, "Unofficial_Part", &info.extra);
    text.extend(refs);
    files.insert(0, BuiltFile { name: info.name.clone(), text: text.join("\n") + "\n" });
    (files, st)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let info = PartInfo { name: "99999.dat".into(), title: "Test".into(), author: "A".into(), extra: vec![] };
        let (files, st) = build_part(&parse_obj(CUBE_HALF), &info, &ImportOptions::default());
        assert_eq!(files.len(), 3);
        assert!(files[0].text.contains("1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\99999s01.dat"));
        assert!(files[0].text.contains("1 4 0 0 0 1 0 0 0 1 0 0 0 1 s\\99999s02.dat"));
        assert_eq!(st.quads, 2);
        // The shared border (0,0,0)-(10,0,0) is drawn once, by the first colour.
        let border = |t: &str| t.lines().filter(|l| *l == "2 24 0 0 0 10 0 0" || *l == "2 24 10 0 0 0 0 0").count();
        assert_eq!(border(&files[1].text) + border(&files[2].text), 1, "{}\n{}", files[1].text, files[2].text);
    }

    #[test]
    fn studs_become_primitives() {
        // A 12 x 4 x 12 box standing on y = 0.
        let mut obj = ObjObject { name: "Studs".into(), colour: 16, tris: vec![] };
        let (a, b) = ([-6.0, -4.0, -6.0], [6.0, 0.0, 6.0]);
        obj.tris.push([a, [b[0], a[1], a[2]], [b[0], b[1], b[2]]]);
        obj.tris.push([a, [b[0], b[1], b[2]], [a[0], b[1], b[2]]]);
        let info = PartInfo { name: "1.dat".into(), title: "T".into(), author: "A".into(), extra: vec![] };
        let (files, st) = build_part(&[obj], &info, &ImportOptions::default());
        assert_eq!(st.studs, 1);
        assert!(files[0].text.contains("1 16 0 0 0 1 0 0 0 1 0 0 0 1 stud.dat"));
    }
}
