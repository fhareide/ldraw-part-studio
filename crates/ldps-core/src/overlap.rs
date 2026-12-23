//! Overlapping coplanar faces, as the LDraw.org Parts Tracker finds them.
//!
//! The method and the tolerances follow the tracker's own checker
//! (`PolygonOverlapFinder` in `ldraw-org/ldraworg-library`, MIT license): two
//! valid faces overlap when they lie in one plane (normals within the
//! coplanar warning angle, either way round, and corners within
//! [`PLANE_DISTANCE`] of the other's plane) and no edge of either separates
//! them by more than [`OVERLAP_DEPTH`]. See `docs/overlap-tjunction-decisions.md`.

use crate::check::CheckConfig;
use crate::geometry::{QuadShape, V3, corner_angle, cross, dot, min_triangle_angle, quad_shape, quad_warp_deg, sub};
use crate::model::{Document, Kind, Line, Vertex};

/// Furthest, in LDU, a corner may be from the other face's plane.
pub const PLANE_DISTANCE: f64 = 0.001;
/// Depth, in LDU, up to which an overlap is ignored: rounded coordinates
/// cause slight ones.
pub const OVERLAP_DEPTH: f64 = 0.01;
/// About this many faces to a grid cell.
const FACES_PER_CELL: f64 = 8.0;

/// A triangle or quad that takes part in the search.
struct Face {
    line: usize,
    /// The corners; a triangle repeats its last one.
    corners: [V3; 4],
    n: usize,
    vertices: [Vertex; 4],
    normal: V3,
    /// min x, y, z, max x, y, z
    bounds: [f64; 6],
    /// Texmap block: `n` in a block's textured section, `-n` in its
    /// fallback, 0 elsewhere. The two are never drawn together.
    section: i64,
}

impl Face {
    fn points(&self) -> &[V3] {
        &self.corners[..self.n]
    }

    /// The same corners in any order: an exact copy, left to the duplicate check.
    fn same_corners(&self, o: &Face) -> bool {
        let key = |f: &Face| {
            let mut k: Vec<[i64; 3]> = f.vertices[..f.n].iter().map(crate::check::quantise).collect();
            k.sort();
            k
        };
        self.n == o.n && key(self) == key(o)
    }
}

/// A face's corners in the plane, without repeats, collinear corners or
/// bends, so the overlap test can trust its shape.
fn valid(v: &[Vertex], f: &[V3], cfg: &CheckConfig) -> bool {
    for i in 0..v.len() {
        if v[i + 1..].contains(&v[i]) {
            return false;
        }
    }
    match f.len() {
        3 => min_triangle_angle([f[0], f[1], f[2]]) >= cfg.collinear_deg,
        4 => {
            let q = [f[0], f[1], f[2], f[3]];
            (0..4).all(|k| {
                let a = corner_angle(f, k);
                a >= cfg.collinear_deg && a <= 180.0 - cfg.collinear_deg
            }) && quad_shape(q) == QuadShape::Convex
                && quad_warp_deg(q) <= cfg.coplanar_error_deg
        }
        _ => false,
    }
}

/// The unit normal from the diagonals (for a triangle: its two sides), the
/// way the winding faces.
fn normal(p: &[V3]) -> V3 {
    let n = cross(sub(p[2], p[0]), sub(*p.get(3).unwrap_or(&p[0]), p[1]));
    let l = dot(n, n).sqrt();
    n.map(|x| x / l)
}

/// The faces of the file, with texmap geometry (`0 !:` lines) and sections.
fn faces(doc: &Document, cfg: &CheckConfig, known: Option<&dyn Fn(usize) -> bool>) -> Vec<Face> {
    let (mut blocks, mut section, mut textured_next) = (0i64, 0i64, false);
    let mut out = vec![];
    for (i, l) in doc.lines.iter().enumerate() {
        let textured = std::mem::take(&mut textured_next);
        let parsed;
        let mut texmap_line = false;
        let kind = match l.kind.meta() {
            Some(("!TEXMAP", rest)) => {
                match rest.split_whitespace().next() {
                    Some("START") => {
                        blocks += 1;
                        section = blocks;
                    }
                    Some("NEXT") => textured_next = true,
                    Some("FALLBACK") => section = -blocks,
                    Some("END") => section = 0,
                    _ => {}
                }
                continue;
            }
            Some(("!:", rest)) => {
                parsed = Line::parse(rest);
                texmap_line = true;
                &parsed.kind
            }
            _ => &l.kind,
        };
        let v: &[Vertex] = match kind {
            Kind::Tri(v) => v,
            Kind::Quad(v) => v,
            _ => continue,
        };
        let n = v.len();
        let corners = [0, 1, 2, 3].map(|k| v[k.min(n - 1)].f());
        let ok = match known {
            Some(k) if !texmap_line => k(i),
            _ => valid(v, &corners[..n], cfg),
        };
        if !ok {
            continue;
        }
        let mut bounds = [f64::INFINITY, f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
        for p in &corners {
            for k in 0..3 {
                bounds[k] = bounds[k].min(p[k]);
                bounds[k + 3] = bounds[k + 3].max(p[k]);
            }
        }
        out.push(Face {
            line: i,
            normal: normal(&corners[..n]),
            corners,
            n,
            vertices: [0, 1, 2, 3].map(|k| v[k.min(n - 1)]),
            bounds,
            section: if textured { 0 } else { section },
        });
    }
    out
}

fn bounds_meet(a: &[f64; 6], b: &[f64; 6]) -> bool {
    (0..3).all(|k| a[k] <= b[k + 3] + PLANE_DISTANCE && b[k] <= a[k + 3] + PLANE_DISTANCE)
}

fn in_plane(points: &[V3], origin: V3, normal: V3) -> bool {
    points.iter().all(|p| dot(sub(*p, origin), normal).abs() <= PLANE_DISTANCE)
}

/// Some edge of `points` has none of `other` more than the overlap depth
/// inside it.
fn separated_by_edge(points: &[V3], normal: V3, other: &[V3]) -> bool {
    let n = points.len();
    (0..n).any(|i| {
        let from = points[i];
        let edge = sub(points[(i + 1) % n], from);
        let inward = cross(normal, edge);
        let threshold = OVERLAP_DEPTH * dot(edge, edge).sqrt();
        other.iter().all(|p| dot(sub(*p, from), inward) <= threshold)
    })
}

fn overlaps(a: &Face, b: &Face, min_cos: f64) -> bool {
    let (p, q) = (a.points(), b.points());
    dot(a.normal, b.normal).abs() >= min_cos
        && (in_plane(p, q[0], b.normal) || in_plane(q, p[0], a.normal))
        && !separated_by_edge(p, a.normal, q)
        && !separated_by_edge(q, b.normal, p)
}

/// Each face that overlaps an earlier one, with the first such earlier face:
/// `(line, earlier line)`, 0-based, in line order. Exact copies are left to
/// the duplicate check.
pub fn find(doc: &Document, cfg: &CheckConfig) -> Vec<(usize, usize)> {
    find_with(doc, cfg, None)
}

/// [`find`], told by `known` which of the file's own triangles and quads are
/// valid (the check has already looked at them).
pub fn find_with(doc: &Document, cfg: &CheckConfig, known: Option<&dyn Fn(usize) -> bool>) -> Vec<(usize, usize)> {
    let faces = faces(doc, cfg, known);
    if faces.len() < 2 {
        return vec![];
    }
    let min_cos = cfg.coplanar_warn_deg.to_radians().cos();

    // The grid covers the two longest axes.
    let mut start = [0.0; 3];
    let mut length = [0.0; 3];
    for k in 0..3 {
        start[k] = faces.iter().map(|f| f.bounds[k]).fold(f64::INFINITY, f64::min);
        length[k] = faces.iter().map(|f| f.bounds[k + 3]).fold(f64::NEG_INFINITY, f64::max) - start[k];
    }
    let mut axes = [0, 1, 2];
    axes.sort_by(|&a, &b| length[b].total_cmp(&length[a]));
    let [across, up, _] = axes;
    let columns = ((faces.len() as f64 / FACES_PER_CELL).sqrt() as usize).max(1);
    let width = (length[across] / columns as f64).max(PLANE_DISTANCE);
    let height = (length[up] / columns as f64).max(PLANE_DISTANCE);
    let cell = |v: f64, axis: usize, size: f64| (((v - start[axis]) / size).max(0.0) as usize).min(columns - 1);

    let mut grid: Vec<Vec<usize>> = vec![vec![]; columns * columns];
    let mut found = vec![];
    let mut checked = vec![usize::MAX; faces.len()];
    for (id, f) in faces.iter().enumerate() {
        let (c0, c1) = (cell(f.bounds[across], across, width), cell(f.bounds[across + 3], across, width));
        let (r0, r1) = (cell(f.bounds[up], up, height), cell(f.bounds[up + 3], up, height));
        let mut hit = None;
        for c in c0..=c1 {
            for r in r0..=r1 {
                let slot = c * columns + r;
                if hit.is_none() {
                    for &other in &grid[slot] {
                        if checked[other] == id {
                            continue;
                        }
                        checked[other] = id;
                        let o = &faces[other];
                        if !bounds_meet(&f.bounds, &o.bounds) || (f.section != 0 && f.section == -o.section) {
                            continue;
                        }
                        if overlaps(f, o, min_cos) && !f.same_corners(o) {
                            // The earliest line, whichever cell it came from.
                            hit = Some(hit.map_or(other, |h: usize| h.min(other)));
                        }
                    }
                }
                grid[slot].push(id);
            }
        }
        if let Some(other) = hit {
            found.push((f.line, faces[other].line));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str) -> Vec<(usize, usize)> {
        let doc = Document::parse(text);
        find(&doc, &CheckConfig::default())
    }

    /// The tracker's own test cases.
    #[test]
    fn tracker_cases() {
        let yes = |t: &str| assert_eq!(run(t).len(), 1, "{t}");
        let no = |t: &str| assert!(run(t).is_empty(), "{t}");
        yes("4 16 0 0 0 2 0 0 2 2 0 0 2 0\n3 16 1 1 0 3 1 0 3 3 0"); // partial overlap
        yes("4 16 0 0 0 4 0 0 4 4 0 0 4 0\n4 4 1 1 0 2 1 0 2 2 0 1 2 0"); // different colours
        yes("4 16 0 0 0 2 0 2 2 2 2 0 2 0\n3 16 1 1 1 3 1 3 3 3 3"); // slanted plane
        no("4 16 0 0 0 1 0 0 1 1 0 0 1 0\n4 16 1 0 0 2 0 0 2 1 0 1 1 0"); // shared edge
        no("3 16 0 0 0 2 0 0 0 2 0\n3 16 2 2 0 0 2 0 2 0 0"); // shared corner
        no("4 16 0 0 0 1.005 0 0 1.005 1 0 0 1 0\n4 16 1 0 0 2 0 0 2 1 0 1 1 0"); // rounding
        no("4 16 0 0 0 1 0 0 1 1 0 0 1 0\n4 16 0 0 0.01 1 0 0.01 1 1 0.01 0 1 0.01"); // parallel planes
        no("4 16 0 0 0 2 0 0 2 2 0 0 2 0\n4 16 1 0 -1 1 0 1 1 2 1 1 2 -1"); // crossing planes
        // Back to back: an exact copy is left to the duplicate check, so shift it.
        yes("4 16 0 0 0 1 0 0 1 1 0 0 1 0\n4 16 0 1 0 1 1 0 1 0.5 0 0 0.5 0");
        no(
            "0 !TEXMAP START PLANAR 0 0 0 1 0 0 0 1 0 t.png\n0 !: 4 16 0 0 0 1 0 0 1 1 0 0 1 0\n0 !TEXMAP FALLBACK\n4 16 0 0 0 1 0 0 1 1 0 0 1 0.0001\n0 !TEXMAP END",
        );
        yes(
            "0 !TEXMAP START PLANAR 0 0 0 1 0 0 0 1 0 t.png\n0 !TEXMAP FALLBACK\n4 16 0 0 0 1 0 0 1 1 0 0 1 0\n3 16 0 0 0 1 0 0 1 1 0\n0 !TEXMAP END",
        );
        yes("4 16 0 0 0 1 0 0 1 1 0 0 1 0\n0 !TEXMAP START PLANAR 0 0 0 1 0 0 0 1 0 t.png\n0 !: 3 16 0 0 0 1 0 0 1 1 0\n0 !TEXMAP END");
        no("4 16 0 0 0 1 1 0 1 0 0 0 1 0\n4 16 0 0 0 1 0 0 1 1 0 0 1 0\n3 16 0 0 0 0 0 0 1 1 0"); // invalid faces
    }

    #[test]
    fn exact_copies_are_left_to_the_duplicate_check() {
        assert!(run("4 16 0 0 0 1 0 0 1 1 0 0 1 0\n4 16 1 0 0 1 1 0 0 1 0 0 0 0").is_empty());
        // Shifted a little: an overlap, not a duplicate.
        assert_eq!(run("4 16 0 0 0 1 0 0 1 1 0 0 1 0\n4 16 0.1 0 0 1 0 0 1 1 0 0 1 0"), [(1, 0)]);
    }

    #[test]
    fn each_face_reports_the_first_it_overlaps() {
        let q = "4 16 0 0 0 1 0 0 1 1 0 0 1 0\n";
        let t = "3 16 0 0 0 1 0 0 1 1 0\n";
        assert_eq!(run(&format!("{q}{t}{t}")), [(1, 0), (2, 0)]);
    }

    #[test]
    fn many_faces_in_a_grid() {
        // A 40 x 40 grid of unit squares: neighbours share edges only.
        let mut text = String::new();
        for x in 0..40 {
            for y in 0..40 {
                let (a, b) = (x as f64, y as f64);
                text += &format!("4 16 {a} {b} 0 {} {b} 0 {} {} 0 {a} {} 0\n", a + 1.0, a + 1.0, b + 1.0, b + 1.0);
            }
        }
        assert!(run(&text).is_empty());
        text += "3 16 39.5 39.5 0 40 39.5 0 40 40 0\n";
        assert_eq!(run(&text), [(1600, 1599)]);
    }

    /// Counts overlaps in the official parts:
    /// `LDPS_LIBRARY=C:\Users\FGH\Documents\LDraw cargo test --release -p ldps-core library_survey -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn library_survey() {
        let Ok(root) = std::env::var("LDPS_LIBRARY") else { return };
        let root = std::path::PathBuf::from(root);
        let cfg = CheckConfig::default();
        let started = std::time::Instant::now();
        let (mut files, mut with, mut total) = (0, 0, 0);
        let mut worst: Vec<(usize, String)> = vec![];
        for dir in ["parts", "p"] {
            for f in crate::library::ldraw_files(&root.join(dir)) {
                let Ok(bytes) = crate::files::read(&f) else { continue };
                let doc = Document::from_bytes(&bytes);
                let n = find(&doc, &cfg).len();
                files += 1;
                if n > 0 {
                    with += 1;
                    total += n;
                    worst.push((n, f.strip_prefix(&root).unwrap_or(&f).display().to_string()));
                }
            }
        }
        worst.sort_by(|a, b| b.cmp(a));
        println!("{files} files, {with} with overlaps, {total} overlapping faces, {:.1} s", started.elapsed().as_secs_f64());
        for (n, f) in worst.iter().take(40) {
            println!("{n:6} {f}");
        }
    }
}
