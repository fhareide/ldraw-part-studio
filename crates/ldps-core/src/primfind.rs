//! Finding primitives in plain geometry.
//!
//! Imported and drawn parts arrive as triangles, quads and lines. This finds
//! the pieces of them that a library primitive draws, and offers to replace
//! those lines with type 1 lines:
//!
//! 1. **Circles.** It looks for chains of equal sides that turn by the same
//!    angle at every vertex. The sides come from faces and type 2 lines.
//! 2. **Candidates.** Each circle, or pair of circles, suggests shapes:
//!    - one circle suggests an edge, a disc, a negative disc or a chord;
//!    - two circles on one axis suggest a cylinder, a cone or a ring;
//!    - a circle of the right size suggests a stud.
//!
//!    [`primitives::suggest`] names and places the files.
//! 3. **Check.** Each candidate is expanded from the library and compared
//!    with the geometry:
//!    - every face it claims must lie on the primitive, and together the
//!      claimed faces must cover it;
//!    - every edge line the primitive draws must already be there;
//!    - conditional lines it adds are allowed.
//! 4. **Choice.** The candidates that claim the most lines win, and no two
//!    claims share a line.
//!
//! When a circle has a segment count with no primitive (24, 32, ...), it is
//! still found if [`FindOptions::odd_counts`] is set. It is drawn at the
//! nearest resolution and marked as changing the shape.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::f64::consts::{PI, TAU};
use std::sync::Arc;

use crate::geometry::{V3, cross, dot, len, sub};
use crate::mesh::Affine;
use crate::model::{Document, Kind, TextEdit, normalize_name};
use crate::primitives::{self, Family, Placed, Resolution, Shape, circle_through};
use crate::round::Precision;
use crate::tools::Scope;

/// Reads a library file by its reference name (`48/1-4cyli.dat`, `stud.dat`).
pub type Loader<'a> = &'a dyn Fn(&str) -> Option<Arc<Document>>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FindOptions {
    /// How far, in LDU, the geometry may be from the primitive.
    pub tolerance: f64,
    /// Also find circles whose segment count has no primitive (they change shape).
    pub odd_counts: bool,
    /// Look for studs and other composite primitives.
    pub studs: bool,
}

impl Default for FindOptions {
    fn default() -> Self {
        FindOptions { tolerance: 0.05, odd_counts: true, studs: true }
    }
}

/// Composite primitives that are found as a whole, matched on their circles.
pub const COMPOSITES: [&str; 10] =
    ["stud.dat", "stud2.dat", "stud2a.dat", "stud3.dat", "stud4.dat", "stud4a.dat", "stud6.dat", "stud6a.dat", "stud10.dat", "stud4o.dat"];

/// One primitive (or a few pieces of one) found in the geometry.
#[derive(Clone, Debug, PartialEq)]
pub struct Find {
    /// What it is: `Cylinder r 6, h 4`.
    pub label: String,
    /// The files it uses: `4-4cyli.dat`.
    pub files: Vec<String>,
    /// The colour the type 1 lines get (the faces' colour, or 16 for edges only).
    pub colour: String,
    pub placed: Vec<Placed>,
    /// The faces were wound the other way: each line gets `0 BFC INVERTNEXT`.
    pub invert: bool,
    /// The lines it replaces (0-based, sorted).
    pub removes: Vec<usize>,
    /// How far the replaced geometry is from the primitive, in LDU.
    pub deviation: f64,
    /// The segment count changes (24 sides become 16, ...).
    pub changes_shape: bool,
    pub notes: Vec<String>,
    /// For showing it: where it is and how big.
    pub centre: V3,
    pub radius: f64,
}

impl Find {
    /// The text lines that replace the geometry.
    pub fn lines(&self, p: Precision) -> Vec<String> {
        let mut out = vec![];
        for pl in &self.placed {
            if self.invert {
                out.push("0 BFC INVERTNEXT".to_string());
            }
            out.push(pl.line(&self.colour, p));
        }
        out
    }
}

/// The edits that apply `finds`: each one's lines go where its first replaced
/// line was, and its other lines are deleted. The finds must not overlap
/// (the ones [`find`] returns never do).
pub fn apply(finds: &[&Find], p: Precision) -> Vec<TextEdit> {
    let mut edits = vec![];
    for f in finds {
        let Some((&first, rest)) = f.removes.split_first() else { continue };
        edits.push(TextEdit { line: first, remove: 1, insert: f.lines(p) });
        edits.extend(rest.iter().map(|&i| TextEdit::delete(i)));
    }
    edits
}

// ------------------------------------------------------------------ vectors

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn scale(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn unit(a: V3) -> V3 {
    let l = len(a);
    if l < 1e-12 { a } else { scale(a, 1.0 / l) }
}
fn dist(a: V3, b: V3) -> f64 {
    len(sub(a, b))
}

fn seg_dist(p: V3, a: V3, b: V3) -> f64 {
    let ab = sub(b, a);
    let l2 = dot(ab, ab);
    let t = if l2 < 1e-18 { 0.0 } else { (dot(sub(p, a), ab) / l2).clamp(0.0, 1.0) };
    dist(p, add(a, scale(ab, t)))
}

/// Distance from `p` to triangle `t` (closest point, Ericson 5.1.5).
fn tri_dist(p: V3, t: &[V3; 3]) -> f64 {
    let [a, b, c] = *t;
    let (ab, ac, ap) = (sub(b, a), sub(c, a), sub(p, a));
    let (d1, d2) = (dot(ab, ap), dot(ac, ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return dist(p, a);
    }
    let bp = sub(p, b);
    let (d3, d4) = (dot(ab, bp), dot(ac, bp));
    if d3 >= 0.0 && d4 <= d3 {
        return dist(p, b);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return dist(p, add(a, scale(ab, d1 / (d1 - d3))));
    }
    let cp = sub(p, c);
    let (d5, d6) = (dot(ab, cp), dot(ac, cp));
    if d6 >= 0.0 && d5 <= d6 {
        return dist(p, c);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return dist(p, add(a, scale(ac, d2 / (d2 - d6))));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return dist(p, add(b, scale(sub(c, b), w)));
    }
    let denom = 1.0 / (va + vb + vc);
    let (v, w) = (vb * denom, vc * denom);
    dist(p, add(a, add(scale(ab, v), scale(ac, w))))
}

fn tri_area(t: &[V3; 3]) -> f64 {
    len(cross(sub(t[1], t[0]), sub(t[2], t[0]))) / 2.0
}

fn fan(poly: &[V3]) -> Vec<[V3; 3]> {
    (1..poly.len().saturating_sub(1)).map(|i| [poly[0], poly[i], poly[i + 1]]).collect()
}

fn bounds(pts: impl IntoIterator<Item = V3>) -> (V3, V3) {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in pts {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    (lo, hi)
}

fn inside(lo: V3, hi: V3, olo: V3, ohi: V3, pad: f64) -> bool {
    (0..3).all(|k| lo[k] >= olo[k] - pad && hi[k] <= ohi[k] + pad)
}

/// The roundest number near `v`: a whole number, a half, ... down to a
/// thousandth, each only when `v` is close to it for that grid (and within
/// a fifth of the tolerance).
fn snap(v: f64, tol: f64) -> f64 {
    for grid in [1.0, 0.5, 0.25, 0.1, 0.01, 0.001] {
        let r = (v / grid).round() * grid;
        if (v - r).abs() <= (tol / 5.0).min(grid / 20.0).max(2e-4) {
            return if r == 0.0 { 0.0 } else { r };
        }
    }
    v
}

/// A unit vector with components that are nearly 0 or ±1 made exact.
fn snap_dir(v: V3) -> V3 {
    let u = unit(v);
    unit(u.map(|x| {
        let r = x.round();
        if (x - r).abs() < 1e-3 { r } else { x }
    }))
}

/// A number for a label: at most 3 decimals, no trailing zeros.
fn num(v: f64) -> String {
    let s = format!("{:.3}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

// ----------------------------------------------------------------- elements

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ek {
    Face,
    Line,
    Cond,
}

/// A geometry line: a face (wound front-side counter-clockwise when the file
/// is certified), an edge line, or a conditional line's two end points.
#[derive(Clone, Debug)]
struct Elem {
    line: usize,
    kind: Ek,
    colour: String,
    pts: Vec<V3>,
    lo: V3,
    hi: V3,
}

impl Elem {
    fn new(line: usize, kind: Ek, colour: &str, pts: Vec<V3>) -> Elem {
        let (lo, hi) = bounds(pts.iter().copied());
        Elem { line, kind, colour: colour.to_string(), pts, lo, hi }
    }
}

/// The lines of the main section (up to the second `0 FILE`).
fn main_range(doc: &Document) -> std::ops::Range<usize> {
    let files: Vec<usize> = doc.lines.iter().enumerate().filter(|(_, l)| matches!(l.kind.meta(), Some(("FILE", _)))).map(|(i, _)| i).collect();
    match files.as_slice() {
        [] => 0..doc.lines.len(),
        [a] => *a..doc.lines.len(),
        [a, b, ..] => *a..*b,
    }
}

/// The geometry in scope, and whether the file is BFC certified.
fn elements(doc: &Document, scope: Scope) -> (Vec<Elem>, bool) {
    let mut out = vec![];
    let mut certified = false;
    let mut seen_geometry = false;
    let mut ccw = true;
    for i in main_range(doc) {
        let l = &doc.lines[i];
        if let Some(("BFC", rest)) = l.kind.meta() {
            for w in rest.split_whitespace() {
                match w {
                    "CERTIFY" if !seen_geometry => certified = true,
                    "CW" => ccw = false,
                    "CCW" => ccw = true,
                    _ => {}
                }
            }
            continue;
        }
        if l.kind.is_geometry() {
            seen_geometry = true;
        }
        if scope.is_some_and(|s| !s.contains(&i)) {
            continue;
        }
        let pts: Vec<V3> = l.kind.vertices().iter().map(|v| v.f()).collect();
        match &l.kind {
            Kind::Tri(_) | Kind::Quad(_) => {
                let mut pts = pts;
                if !ccw {
                    pts.reverse();
                }
                out.push(Elem::new(i, Ek::Face, &l.colour_raw, pts));
            }
            Kind::Line(_) => out.push(Elem::new(i, Ek::Line, &l.colour_raw, pts)),
            Kind::Cond(_) => out.push(Elem::new(i, Ek::Cond, &l.colour_raw, pts[..2].to_vec())),
            _ => {}
        }
    }
    (out, certified)
}

// ------------------------------------------------------------------ circles

/// A regular polygon (or part of one) found in the geometry.
#[derive(Clone, Debug)]
struct Circle {
    centre: V3,
    /// Unit normal: the points run counter-clockwise about it.
    normal: V3,
    radius: f64,
    pts: Vec<V3>,
    closed: bool,
    /// Segments in a whole circle.
    n: u32,
    /// Centre and radius snapped to round numbers (see [`snapped`]).
    nice: bool,
}

/// `c` with its centre, radius and normal snapped to round numbers, when
/// that changes anything and its points still fit.
fn snapped(c: &Circle, tol: f64) -> Option<Circle> {
    let centre = c.centre.map(|v| snap(v, tol));
    let radius = snap(c.radius, tol);
    let normal = snap_dir(c.normal);
    if centre == c.centre && radius == c.radius && normal == c.normal {
        return None;
    }
    let fits = c.pts.iter().all(|&p| (dist(p, centre) - radius).abs() <= tol && dot(sub(p, centre), normal).abs() <= tol);
    fits.then(|| Circle { centre, radius, normal, nice: true, ..c.clone() })
}

impl Circle {
    fn segments(&self) -> usize {
        if self.closed { self.pts.len() } else { self.pts.len() - 1 }
    }
    fn standard(&self) -> bool {
        matches!(self.n, 8 | 16 | 48)
    }
    fn sweep_deg(&self) -> f64 {
        self.segments() as f64 * 360.0 / self.n as f64
    }
    /// The same circle run the other way (the start stays when it is whole).
    fn reversed(&self) -> Circle {
        let mut pts = self.pts.clone();
        if self.closed {
            pts[1..].reverse();
        } else {
            pts.reverse();
        }
        Circle { pts, normal: scale(self.normal, -1.0), ..self.clone() }
    }

    fn start_dir(&self) -> V3 {
        snap_dir(sub(self.pts[0], self.centre))
    }
}

struct Graph {
    pts: Vec<V3>,
    adj: Vec<Vec<usize>>,
}

fn graph(elems: &[Elem]) -> Graph {
    let mut ids: HashMap<[i64; 3], usize> = HashMap::new();
    let mut g = Graph { pts: vec![], adj: vec![] };
    let mut id = |p: V3, g: &mut Graph| -> usize {
        let k = p.map(|v| (v * 1000.0).round() as i64);
        *ids.entry(k).or_insert_with(|| {
            g.pts.push(p);
            g.adj.push(vec![]);
            g.pts.len() - 1
        })
    };
    let link = |a: usize, b: usize, g: &mut Graph| {
        if a != b && !g.adj[a].contains(&b) {
            g.adj[a].push(b);
            g.adj[b].push(a);
        }
    };
    for e in elems {
        let n = e.pts.len();
        let v: Vec<usize> = e.pts.iter().map(|&p| id(p, &mut g)).collect();
        match e.kind {
            Ek::Face => (0..n).for_each(|i| link(v[i], v[(i + 1) % n], &mut g)),
            Ek::Line => link(v[0], v[1], &mut g),
            Ek::Cond => {}
        }
    }
    g
}

/// The turn, in radians, going a → b → c.
fn turn(a: V3, b: V3, c: V3) -> f64 {
    let (u, v) = (sub(b, a), sub(c, b));
    len(cross(u, v)).atan2(dot(u, v))
}

struct Seed {
    chord: f64,
    turn: f64,
    normal: V3,
}

impl Graph {
    /// The next point of the chain after `prev → cur`, turning the same way.
    fn next(&self, prev: usize, cur: usize, s: &Seed, sign: f64, tol: f64) -> Option<usize> {
        let (p, c) = (self.pts[prev], self.pts[cur]);
        let fits = |d: usize| -> Option<f64> {
            if d == prev {
                return None;
            }
            let q = self.pts[d];
            let chord = dist(c, q);
            let t = turn(p, c, q);
            // Only local tests here: a centre from three rounded points is
            // too rough to measure against. The whole chain is fitted later.
            ((chord - s.chord).abs() <= tol.max(0.02 * s.chord)
                && dot(unit(sub(q, c)), s.normal).abs() <= 0.05
                && (t - s.turn).abs() <= (2f64.to_radians()).max(0.1 * s.turn) + 3.0 * tol / s.chord
                && sign * dot(cross(sub(c, p), sub(q, c)), s.normal) > 0.0)
                .then(|| (chord - s.chord).abs() / s.chord + (t - s.turn).abs())
        };
        // The best fit, not the first: a nudged copy of a point may also fit.
        self.adj[cur].iter().filter_map(|&d| fits(d).map(|e| (d, e))).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(d, _)| d)
    }
}

fn find_circles(elems: &[Elem], tol: f64) -> Vec<Circle> {
    let g = graph(elems);
    let mut used: HashSet<(usize, usize, usize)> = HashSet::new();
    let key = |a: usize, v: usize, c: usize| (a.min(c), v, a.max(c));
    let mut out = vec![];
    for v in 0..g.pts.len() {
        let nb = g.adj[v].clone();
        for i in 0..nb.len() {
            for j in i + 1..nb.len() {
                let (a, c) = (nb[i], nb[j]);
                if used.contains(&key(a, v, c)) {
                    continue;
                }
                let (pa, pv, pc) = (g.pts[a], g.pts[v], g.pts[c]);
                let (l1, l2) = (dist(pa, pv), dist(pv, pc));
                if l1 < 1e-6 || (l1 - l2).abs() > tol.max(0.02 * l1) {
                    continue;
                }
                let t = turn(pa, pv, pc);
                if !(0.5f64.to_radians()..=61f64.to_radians()).contains(&t) {
                    continue;
                }
                let Some((_, radius, normal)) = circle_through(pa, pv, pc) else { continue };
                if radius > 5000.0 {
                    continue;
                }
                let seed = Seed { chord: (l1 + l2) / 2.0, turn: t, normal };
                let mut chain = vec![a, v, c];
                let mut closed = false;
                while chain.len() < 400 {
                    let n = chain.len();
                    match g.next(chain[n - 2], chain[n - 1], &seed, 1.0, tol) {
                        Some(d) if d == chain[0] => {
                            closed = true;
                            break;
                        }
                        Some(d) if !chain.contains(&d) => chain.push(d),
                        _ => break,
                    }
                }
                if !closed {
                    let mut back = vec![];
                    let (mut prev, mut cur) = (v, a);
                    while chain.len() + back.len() < 400 {
                        match g.next(prev, cur, &seed, -1.0, tol) {
                            Some(d) if !chain.contains(&d) && !back.contains(&d) => {
                                back.push(d);
                                (prev, cur) = (cur, d);
                            }
                            _ => break,
                        }
                    }
                    back.reverse();
                    back.extend(chain);
                    chain = back;
                }
                let n = chain.len();
                let m = if closed { n } else { n - 2 };
                for k in 0..m {
                    used.insert(key(chain[k], chain[(k + 1) % n], chain[(k + 2) % n]));
                }
                if let Some(c) = make_circle(chain.iter().map(|&k| g.pts[k]).collect(), closed, tol) {
                    out.push(c);
                }
            }
        }
    }
    out
}

fn make_circle(pts: Vec<V3>, closed: bool, tol: f64) -> Option<Circle> {
    let segs = if closed { pts.len() } else { pts.len() - 1 };
    if (closed && segs < 6) || (!closed && segs < 2) {
        return None;
    }
    let (centre, normal) = if closed {
        let c = scale(pts.iter().fold([0.0; 3], |s, &p| add(s, p)), 1.0 / pts.len() as f64);
        // Newell's normal follows the order of the points.
        let mut n = [0.0; 3];
        for i in 0..pts.len() {
            n = add(n, cross(sub(pts[i], c), sub(pts[(i + 1) % pts.len()], c)));
        }
        (c, unit(n))
    } else {
        let (c, _, n) = circle_through(pts[0], pts[pts.len() / 2], pts[pts.len() - 1])?;
        let n = if dot(cross(sub(pts[1], pts[0]), sub(pts[2.min(pts.len() - 1)], pts[1])), n) < 0.0 || pts.len() == 2 {
            scale(n, -1.0)
        } else {
            n
        };
        (c, n)
    };
    let radius = pts.iter().map(|&p| dist(p, centre)).sum::<f64>() / pts.len() as f64;
    if pts.iter().any(|&p| (dist(p, centre) - radius).abs() > tol || dot(sub(p, centre), normal).abs() > tol) {
        return None;
    }
    // Angles between neighbours: all the same, and counter-clockwise.
    let ang = |a: V3, b: V3| {
        let (u, v) = (sub(a, centre), sub(b, centre));
        dot(cross(u, v), normal).atan2(dot(u, v))
    };
    let steps: Vec<f64> = (0..segs).map(|i| ang(pts[i], pts[(i + 1) % pts.len()])).collect();
    let step = steps.iter().sum::<f64>() / segs as f64;
    if step <= 0.0 || steps.iter().any(|s| (s - step).abs() > 1.5f64.to_radians()) {
        return None;
    }
    let full = TAU / step;
    let n = full.round() as u32;
    if n < 6 || (full - n as f64).abs() > 0.02 * n as f64 || (closed && n as usize != segs) {
        return None;
    }
    // Start where the matrix will be plain: at the point nearest an axis.
    let axial = |p: V3| unit(sub(p, centre)).iter().fold(0f64, |m, x| m.max(x.abs()));
    let (mut pts, mut normal) = (pts, normal);
    if closed {
        // Among points on an axis, +X first, then +Z, then the others.
        let rank = |p: V3| {
            let u = unit(sub(p, centre));
            ((axial(p) * 1e3).round(), (u[0] * 1e3).round(), (u[2] * 1e3).round())
        };
        let best = (0..pts.len())
            .max_by(|&a, &b| {
                let (x, y) = (rank(pts[a]), rank(pts[b]));
                x.0.total_cmp(&y.0).then(x.1.total_cmp(&y.1)).then(x.2.total_cmp(&y.2)).then(b.cmp(&a))
            })
            .unwrap_or(0);
        pts.rotate_left(best);
    } else if axial(pts[pts.len() - 1]) > axial(pts[0]) + 1e-9 {
        pts.reverse();
        normal = scale(normal, -1.0);
    }
    let c = Circle { centre, normal, radius, pts, closed, n, nice: false };
    // Two segments alone are too easily a coincidence.
    if segs == 2 && !c.standard() {
        return None;
    }
    Some(c)
}

// ---------------------------------------------------------------- templates

/// A library file's geometry, in the part's coordinates.
#[derive(Clone, Debug, Default)]
struct Template {
    tris: Vec<[V3; 3]>,
    lines: Vec<[V3; 2]>,
    conds: Vec<[V3; 2]>,
    /// The faces as polygons, for finding a composite's circles.
    faces: Vec<Vec<V3>>,
}

struct Lib<'a> {
    load: Loader<'a>,
    cache: RefCell<HashMap<String, Option<Arc<Document>>>>,
}

impl Lib<'_> {
    fn get(&self, name: &str) -> Option<Arc<Document>> {
        let key = normalize_name(name);
        if let Some(d) = self.cache.borrow().get(&key) {
            return d.clone();
        }
        let d = (self.load)(&key);
        self.cache.borrow_mut().insert(key, d.clone());
        d
    }

    fn has(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    fn template(&self, placed: &[Placed]) -> Option<Template> {
        let mut t = Template::default();
        for p in placed {
            let m = p.matrix;
            let xf = Affine([m[0], m[1], m[2], p.pos[0], m[3], m[4], m[5], p.pos[1], m[6], m[7], m[8], p.pos[2]]);
            self.expand(&p.file, &xf, false, 0, &mut t)?;
        }
        Some(t)
    }

    fn expand(&self, name: &str, xf: &Affine, invert: bool, depth: u32, t: &mut Template) -> Option<()> {
        if depth > 16 {
            return Some(());
        }
        let doc = self.get(name)?;
        let flip_xf = xf.det() < 0.0;
        let mut ccw = true;
        let mut invert_next = false;
        for l in &doc.lines {
            match &l.kind {
                Kind::Comment(_) => {
                    if let Some(("BFC", rest)) = l.kind.meta() {
                        for w in rest.split_whitespace() {
                            match w {
                                "CW" => ccw = false,
                                "CCW" => ccw = true,
                                "INVERTNEXT" => invert_next = true,
                                _ => {}
                            }
                        }
                    }
                }
                Kind::Ref(r) => {
                    let child = xf.mul(&Affine::from_ref(r));
                    self.expand(&r.file, &child, invert ^ invert_next, depth + 1, t)?;
                    invert_next = false;
                }
                Kind::Tri(_) | Kind::Quad(_) => {
                    let mut pts: Vec<V3> = l.kind.vertices().iter().map(|v| xf.apply(v.f())).collect();
                    if !ccw ^ flip_xf ^ invert {
                        pts.reverse();
                    }
                    t.tris.extend(fan(&pts));
                    t.faces.push(pts);
                }
                Kind::Line(v) => t.lines.push([xf.apply(v[0].f()), xf.apply(v[1].f())]),
                Kind::Cond(v) => t.conds.push([xf.apply(v[0].f()), xf.apply(v[1].f())]),
                _ => {}
            }
        }
        Some(())
    }
}

impl Template {
    fn bounds(&self) -> (V3, V3) {
        bounds(self.tris.iter().flatten().chain(self.lines.iter().flatten()).chain(self.conds.iter().flatten()).copied())
    }
    fn surface_dist(&self, p: V3) -> f64 {
        self.tris.iter().map(|t| tri_dist(p, t)).fold(f64::INFINITY, f64::min)
    }
    fn line_dist(&self, p: V3) -> f64 {
        self.lines.iter().map(|l| seg_dist(p, l[0], l[1])).fold(f64::INFINITY, f64::min)
    }
    /// The template tri nearest to `p`.
    fn nearest_tri(&self, p: V3) -> Option<&[V3; 3]> {
        self.tris.iter().min_by(|a, b| tri_dist(p, a).total_cmp(&tri_dist(p, b)))
    }
    fn elems(&self) -> Vec<Elem> {
        let faces = self.faces.iter().map(|f| Elem::new(0, Ek::Face, "16", f.clone()));
        faces.chain(self.lines.iter().map(|l| Elem::new(0, Ek::Line, "24", l.to_vec()))).collect()
    }
}

// --------------------------------------------------------------- candidates

struct Cand {
    label: String,
    placed: Vec<Placed>,
    notes: Vec<String>,
    centre: V3,
    radius: f64,
    changes_shape: bool,
    composite: bool,
    /// Drawn on snapped circles.
    nice: bool,
    /// Extra distance allowed: the shape change of a re-tessellated circle.
    relax: f64,
}

/// The resolution a circle is drawn at, and whether that changes its shape.
fn resolution(c: &Circle) -> (Resolution, bool) {
    match c.n {
        8 => (Resolution::Low, false),
        16 => (Resolution::Standard, false),
        48 => (Resolution::High, false),
        n if n < 32 => (Resolution::Standard, true),
        _ => (Resolution::High, true),
    }
}

/// How far a regular `n`-gon's sides lie inside its circle.
fn sag(r: f64, n: u32) -> f64 {
    r * (1.0 - (PI / n as f64).cos())
}

struct Ctx<'a> {
    lib: Lib<'a>,
    tol: f64,
}

impl Ctx<'_> {
    /// A shape drawn on circle `c`, or None when no primitive fits.
    fn shape(&self, c: &Circle, family: Family, outer: f64, inner: f64, height: f64, label: String) -> Option<Cand> {
        let (res, changes) = resolution(c);
        let step = 360.0 / res.segments() as f64;
        let sweep = if c.closed { 360.0 } else { (c.sweep_deg() / step).round() * step };
        if sweep <= 0.0 || (sweep - c.sweep_deg()).abs() > 1.0 {
            return None;
        }
        let s = Shape {
            family,
            resolution: Some(res),
            centre: c.centre,
            axis: scale(c.normal, -1.0),
            start_dir: c.start_dir(),
            start_deg: 0.0,
            sweep_deg: sweep,
            outer,
            inner,
            height,
        };
        let sug = primitives::suggest(&s, |n| self.lib.has(n)).ok()?;
        let relax = if changes { sag(outer, c.n.min(res.segments())) } else { 0.0 };
        let mut notes = sug.notes;
        if changes {
            notes.push(format!("{} sides become {}", c.n, res.segments()));
        }
        Some(Cand { label, placed: sug.lines, notes, centre: c.centre, radius: outer, changes_shape: changes, composite: false, nice: c.nice, relax })
    }

    fn candidates(&self, circles: &[Circle], studs: bool) -> Vec<Cand> {
        let mut out = vec![];
        let fraction = |c: &Circle| if c.closed { String::new() } else { format!(" ({}°)", num(c.sweep_deg())) };
        // Flat shapes either way up: the plainer matrix wins later.
        let both: Vec<Circle> = circles.iter().flat_map(|c| [c.clone(), c.reversed()]).collect();
        for c in &both {
            let r = c.radius;
            let f = fraction(c);
            out.extend(self.shape(c, Family::Edge, r, 0.0, 0.0, format!("Circle r {}{f}", num(r))));
            out.extend(self.shape(c, Family::Disc, r, 0.0, 0.0, format!("Disc r {}{f}", num(r))));
            out.extend(self.shape(c, Family::NegDisc, r, 0.0, 0.0, format!("Negative disc r {}{f}", num(r))));
            if !c.closed && c.sweep_deg() <= 180.0 + 1e-6 {
                out.extend(self.shape(c, Family::Chord, r, 0.0, 0.0, format!("Chord r {}{f}", num(r))));
            }
        }
        for (i, a) in circles.iter().enumerate() {
            for (j, b) in circles.iter().enumerate() {
                if i == j || a.n != b.n || a.closed != b.closed || a.segments() != b.segments() || dot(a.normal, b.normal).abs() < 0.999 {
                    continue;
                }
                let d = sub(b.centre, a.centre);
                let h = dot(d, a.normal);
                if len(sub(d, scale(a.normal, h))) > self.tol {
                    continue;
                }
                let f = fraction(a);
                let (ra, rb) = (a.radius, b.radius);
                let same_r = (ra - rb).abs() <= self.tol;
                // The primitive's axis is -normal; a negative height would
                // mirror the matrix, so run the circle the other way instead.
                let flipped;
                let (a, height) = if h > self.tol {
                    flipped = a.reversed();
                    (&flipped, h)
                } else {
                    (a, -h)
                };
                if h.abs() <= self.tol {
                    if ra > rb + self.tol {
                        out.extend(self.shape(a, Family::Ring, ra, rb, 0.0, format!("Ring r {} to {}{f}", num(rb), num(ra))));
                    }
                } else if same_r {
                    for (fam, what) in [(Family::Cylinder, "Cylinder"), (Family::CylinderOpen, "Cylinder, open"), (Family::CylinderClosed, "Cylinder, closed")] {
                        out.extend(self.shape(a, fam, ra, 0.0, height, format!("{what} r {}, h {}{f}", num(ra), num(h.abs()))));
                    }
                } else if ra > rb {
                    out.extend(self.shape(a, Family::Cone, ra, rb, height, format!("Cone r {} to {}, h {}{f}", num(ra), num(rb), num(h.abs()))));
                }
            }
        }
        if studs {
            out.extend(self.composites(circles));
        }
        out
    }

    /// Composite primitives placed on matching circles: the composite's own
    /// circles are found the same way, and each is laid on each doc circle of
    /// the same size, both ways up.
    fn composites(&self, circles: &[Circle]) -> Vec<Cand> {
        let mut out = vec![];
        for name in COMPOSITES {
            let id = Placed { file: name.to_string(), pos: [0.0; 3], matrix: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0] };
            let Some(t) = self.lib.template(std::slice::from_ref(&id)) else { continue };
            let anchors: Vec<Circle> = find_circles(&t.elems(), 1e-3).into_iter().filter(|c| c.closed).collect();
            let Some(anchor) = anchors.iter().max_by(|a, b| a.radius.total_cmp(&b.radius)) else { continue };
            // The file's title (`Stud Open`), else its name.
            let title = self.lib.get(name).and_then(|d| match d.lines.first().map(|l| &l.kind) {
                Some(Kind::Comment(t)) if !t.is_empty() => Some(t.clone()),
                _ => None,
            });
            let label = format!("{} ({name})", title.unwrap_or_else(|| name.to_string()));
            for c in circles.iter().filter(|c| c.closed && c.n == anchor.n && (c.radius - anchor.radius).abs() <= self.tol) {
                for s in [1.0, -1.0] {
                    let (ax, an) = (anchor.start_dir(), anchor.normal);
                    let az = cross(ax, an);
                    let (dx, dn) = (c.start_dir(), scale(c.normal, s));
                    let dz = cross(dx, dn);
                    // R = D·Aᵀ, with the frames as columns.
                    let mut m = [0.0; 9];
                    for row in 0..3 {
                        for col in 0..3 {
                            m[row * 3 + col] = dx[row] * ax[col] + dn[row] * an[col] + dz[row] * az[col];
                        }
                    }
                    let rc = [
                        m[0] * anchor.centre[0] + m[1] * anchor.centre[1] + m[2] * anchor.centre[2],
                        m[3] * anchor.centre[0] + m[4] * anchor.centre[1] + m[5] * anchor.centre[2],
                        m[6] * anchor.centre[0] + m[7] * anchor.centre[1] + m[8] * anchor.centre[2],
                    ];
                    let m = m.map(|v| if v.abs() < 1e-9 { 0.0 } else { v });
                    let placed = Placed { file: name.to_string(), pos: sub(c.centre, rc), matrix: m };
                    out.push(Cand {
                        label: label.clone(),
                        placed: vec![placed],
                        notes: vec![],
                        centre: c.centre,
                        radius: c.radius,
                        changes_shape: false,
                        composite: true,
                        nice: c.nice,
                        relax: 0.0,
                    });
                }
            }
        }
        out
    }

    /// What `cand` would replace, or None when it does not fit.
    fn verify(&self, cand: &Cand, elems: &[Elem], certified: bool) -> Option<Find> {
        let t = self.lib.template(&cand.placed)?;
        let tol = self.tol + cand.relax;
        let (lo, hi) = t.bounds();
        let near: Vec<&Elem> = elems.iter().filter(|e| inside(e.lo, e.hi, lo, hi, tol)).collect();

        let mut removes = vec![];
        let mut deviation: f64 = 0.0;

        // Faces: every point on the primitive's surface; together they cover it.
        let mut colours: BTreeSet<&str> = BTreeSet::new();
        let mut faces: Vec<&Elem> = vec![];
        if !t.tris.is_empty() {
            for e in near.iter().filter(|e| e.kind == Ek::Face) {
                let mid = scale(e.pts.iter().fold([0.0; 3], |s, &p| add(s, p)), 1.0 / e.pts.len() as f64);
                let n = e.pts.len();
                let probes = e.pts.iter().copied().chain([mid]).chain((0..n).map(|i| scale(add(e.pts[i], e.pts[(i + 1) % n]), 0.5)));
                let worst = probes.map(|p| t.surface_dist(p)).fold(0.0, f64::max);
                if worst <= tol {
                    deviation = deviation.max(e.pts.iter().map(|&p| t.surface_dist(p)).fold(0.0, f64::max));
                    faces.push(e);
                    colours.insert(&e.colour);
                }
            }
            if faces.is_empty() || colours.len() > 1 {
                return None;
            }
            let area: f64 = faces.iter().flat_map(|e| fan(&e.pts)).map(|t| tri_area(&t)).sum();
            let want: f64 = t.tris.iter().map(tri_area).sum();
            let slack = if cand.changes_shape { 0.03 } else { 0.01 };
            if (area - want).abs() > slack * want + 0.01 {
                return None;
            }
            // No holes: the middle of every primitive triangle is on a claimed face.
            let face_tris: Vec<[V3; 3]> = faces.iter().flat_map(|e| fan(&e.pts)).collect();
            for tt in &t.tris {
                let c = scale(add(add(tt[0], tt[1]), tt[2]), 1.0 / 3.0);
                if face_tris.iter().map(|f| tri_dist(c, f)).fold(f64::INFINITY, f64::min) > tol {
                    return None;
                }
            }
            removes.extend(faces.iter().map(|e| e.line));
        }

        // Edge lines: those on the primitive's lines are claimed, and every
        // line the primitive draws must already be there.
        let lines: Vec<&Elem> = near
            .iter()
            .filter(|e| e.kind == Ek::Line && e.colour == "24")
            .filter(|e| [e.pts[0], e.pts[1], scale(add(e.pts[0], e.pts[1]), 0.5)].iter().all(|&p| t.line_dist(p) <= tol))
            .copied()
            .collect();
        for tl in &t.lines {
            let probes = [tl[0], tl[1], scale(add(tl[0], tl[1]), 0.5)];
            let covered = probes.iter().all(|&p| lines.iter().any(|e| seg_dist(p, e.pts[0], e.pts[1]) <= tol));
            if !covered {
                return None;
            }
        }
        for e in &lines {
            deviation = deviation.max(e.pts.iter().map(|&p| t.line_dist(p)).fold(0.0, f64::max));
        }
        if t.tris.is_empty() && lines.is_empty() {
            return None;
        }
        removes.extend(lines.iter().map(|e| e.line));

        // Conditional lines: those the primitive draws itself. When the
        // circle changes shape the old ones are not where the new ones go, so
        // any on the surface go, except along its edges, where they may
        // belong to the surface next door.
        let mut claimed_conds = 0usize;
        if !t.tris.is_empty() {
            let conds: Vec<&Elem> = near.iter().filter(|e| e.kind == Ek::Cond).copied().collect();
            if cand.changes_shape {
                for e in conds {
                    let m = scale(add(e.pts[0], e.pts[1]), 0.5);
                    if [e.pts[0], e.pts[1], m].iter().all(|&p| t.surface_dist(p) <= tol) && t.line_dist(m) > tol {
                        removes.push(e.line);
                        claimed_conds += 1;
                    }
                }
            } else {
                // One each: a second line in the same place belongs to the
                // surface on the other side.
                let mut taken: HashSet<usize> = HashSet::new();
                for c in &t.conds {
                    let same = |e: &&Elem| {
                        (dist(c[0], e.pts[0]) <= tol && dist(c[1], e.pts[1]) <= tol) || (dist(c[0], e.pts[1]) <= tol && dist(c[1], e.pts[0]) <= tol)
                    };
                    if let Some(e) = conds.iter().find(|e| !taken.contains(&e.line) && same(e)) {
                        taken.insert(e.line);
                        removes.push(e.line);
                        claimed_conds += 1;
                    }
                }
            }
        }

        // Which way the faces point, when the file says.
        let mut invert = false;
        if certified && !faces.is_empty() {
            let (mut agree, mut disagree) = (0.0, 0.0);
            for e in &faces {
                for ft in fan(&e.pts) {
                    let c = scale(add(add(ft[0], ft[1]), ft[2]), 1.0 / 3.0);
                    let Some(tt) = t.nearest_tri(c) else { continue };
                    let a = tri_area(&ft);
                    let (fnrm, tnrm) = (cross(sub(ft[1], ft[0]), sub(ft[2], ft[0])), cross(sub(tt[1], tt[0]), sub(tt[2], tt[0])));
                    if dot(fnrm, tnrm) >= 0.0 { agree += a } else { disagree += a }
                }
            }
            invert = disagree > agree;
        }

        let mut notes = cand.notes.clone();
        let added = t.conds.len().saturating_sub(claimed_conds);
        if added > 0 {
            notes.push(format!("Adds {added} conditional line{}", if added == 1 { "" } else { "s" }));
        }
        removes.sort_unstable();
        removes.dedup();
        let colour = colours.into_iter().next().unwrap_or("16").to_string();
        let files: Vec<String> = cand.placed.iter().map(|p| p.file.clone()).collect();
        Some(Find {
            label: cand.label.clone(),
            files,
            colour,
            placed: cand.placed.clone(),
            invert,
            removes,
            deviation,
            changes_shape: cand.changes_shape,
            notes,
            centre: cand.centre,
            radius: cand.radius,
        })
    }
}

/// How many negative numbers the matrices have: fewer reads plainer
/// (`10 0 0 0 8 0 0 0 10` rather than `10 0 0 0 -8 0 0 0 -10`).
fn negatives(f: &Find) -> usize {
    f.placed.iter().flat_map(|p| p.matrix).filter(|&v| v < -1e-9).count()
}

/// Find primitives in the geometry in `scope` (or the whole main section).
/// The finds never share a line; they are in the order of their first line.
pub fn find(doc: &Document, scope: Scope, opts: FindOptions, load: Loader) -> Vec<Find> {
    let tol = opts.tolerance.max(1e-4);
    let (elems, certified) = elements(doc, scope);
    let ctx = Ctx { lib: Lib { load, cache: RefCell::new(HashMap::new()) }, tol };
    let mut circles = find_circles(&elems, tol);
    if !opts.odd_counts {
        circles.retain(Circle::standard);
    }
    // Try round numbers first; the raw fit stays as a fall-back.
    let nice: Vec<Circle> = circles.iter().filter_map(|c| snapped(c, tol)).collect();
    let mut cands = ctx.candidates(&nice, opts.studs);
    cands.extend(ctx.candidates(&circles, opts.studs));
    let mut finds: Vec<(Find, bool, bool)> =
        cands.iter().filter_map(|c| ctx.verify(c, &elems, certified).map(|f| (f, c.composite, c.nice))).collect();
    // Most lines first; then composites, the same shape, round numbers,
    // fewer pieces, closer fit.
    finds.sort_by(|(a, ac, an), (b, bc, bn)| {
        b.removes
            .len()
            .cmp(&a.removes.len())
            .then(bc.cmp(ac))
            .then(a.changes_shape.cmp(&b.changes_shape))
            .then(bn.cmp(an))
            .then(a.placed.len().cmp(&b.placed.len()))
            .then(a.invert.cmp(&b.invert))
            .then(negatives(a).cmp(&negatives(b)))
            .then(a.deviation.total_cmp(&b.deviation))
    });
    let mut taken: HashSet<usize> = HashSet::new();
    let mut out = vec![];
    for (f, _, _) in finds {
        if f.deviation > tol + 1e-9 && !f.changes_shape {
            continue;
        }
        // One or two lines (a short arc of edge, a single triangle) are
        // as likely chance as a primitive, and replacing them gains little.
        if f.removes.len() < 3 {
            continue;
        }
        if f.removes.iter().any(|l| taken.contains(l)) {
            continue;
        }
        taken.extend(f.removes.iter().copied());
        out.push(f);
    }
    out.sort_by_key(|f| f.removes[0]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitives::generate;

    const STUD: &str = "0 Stud\n0 BFC CERTIFY CCW\n\
        1 16 0 0 0 6 0 0 0 1 0 0 0 6 4-4edge.dat\n\
        1 16 0 -4 0 6 0 0 0 1 0 0 0 6 4-4edge.dat\n\
        1 16 0 0 0 6 0 0 0 -4 0 0 0 6 4-4cyli.dat\n\
        1 16 0 -4 0 6 0 0 0 1 0 0 0 6 4-4disc.dat\n";
    const CYLO: &str = "0 Cylinder Open 1.0\n0 BFC CERTIFY CCW\n\
        1 16 0 0 0 1 0 0 0 1 0 0 0 1 4-4edge.dat\n\
        1 16 0 1 0 1 0 0 0 1 0 0 0 1 4-4edge.dat\n\
        1 16 0 0 0 1 0 0 0 1 0 0 0 1 4-4cyli.dat\n";

    /// A small library: generated circular primitives, plus a stud and cylo.
    fn lib() -> HashMap<String, Arc<Document>> {
        let mut m = HashMap::new();
        let mut put = |name: String, text: &str| {
            m.insert(normalize_name(&name), Arc::new(Document::parse(text)));
        };
        for res in [Resolution::Standard, Resolution::High] {
            let seg = res.segments();
            for fam in [Family::Edge, Family::Disc, Family::NegDisc, Family::Cylinder] {
                for n in [seg / 4, seg / 2, seg] {
                    let (name, text) = generate(fam, n, res, 0, "t", "t").unwrap();
                    put(name, &text);
                }
            }
            let (name, text) = generate(Family::Ring, seg, res, 3, "t", "t").unwrap();
            put(name, &text);
        }
        put("stud.dat".into(), STUD);
        put("4-4cylo.dat".into(), CYLO);
        m
    }

    fn run(body: &str, opts: FindOptions) -> (Document, Vec<Find>) {
        let lib = lib();
        let load = |n: &str| lib.get(&normalize_name(n)).cloned();
        let doc = Document::parse(&format!("0 Test\n0 BFC CERTIFY CCW\n{body}"));
        let f = find(&doc, None, opts, &load);
        (doc, f)
    }

    /// Plain lines for a type 1 line: what an importer would have written.
    fn inline(refs: &str) -> String {
        let lib = lib();
        let load = |n: &str| lib.get(&normalize_name(n)).cloned();
        let l = Lib { load: &load, cache: RefCell::new(HashMap::new()) };
        let mut out = String::new();
        let mut invert = false;
        for line in refs.lines() {
            if line.trim() == "0 BFC INVERTNEXT" {
                invert = true;
                continue;
            }
            let Kind::Ref(r) = Line::parse(line).kind else { panic!("{line}") };
            let mut t = Template::default();
            l.expand(&r.file, &Affine::from_ref(&r), invert, 0, &mut t).unwrap();
            invert = false;
            let f = |p: V3| p.map(|v| format!("{}", (v * 1e4).round() / 1e4)).join(" ");
            for face in &t.faces {
                let k = if face.len() == 3 { 3 } else { 4 };
                out += &format!("{k} 16 {}\n", face.iter().map(|&p| f(p)).collect::<Vec<_>>().join(" "));
            }
            for s in &t.lines {
                out += &format!("2 24 {} {}\n", f(s[0]), f(s[1]));
            }
            for s in &t.conds {
                // Controls do not matter to the finder.
                out += &format!("5 24 {} {} 0 0 0 1 1 1\n", f(s[0]), f(s[1]));
            }
        }
        out
    }

    use crate::model::Line;

    #[test]
    fn finds_a_stud() {
        let body = inline("1 16 10 0 20 1 0 0 0 1 0 0 0 1 stud.dat");
        let (_, f) = run(&body, FindOptions::default());
        assert_eq!(f.len(), 1, "{f:#?}");
        assert_eq!(f[0].files, vec!["stud.dat"]);
        assert!(f[0].deviation < 0.01);
        let pl = &f[0].placed[0];
        assert!(dist(pl.pos, [10.0, 0.0, 20.0]) < 1e-3, "{:?}", pl.pos);
        assert!(!f[0].invert);
    }

    #[test]
    fn finds_an_open_cylinder_with_its_edges() {
        let body = inline("1 16 0 0 0 10 0 0 0 8 0 0 0 10 4-4cylo.dat");
        let (doc, f) = run(&body, FindOptions::default());
        assert_eq!(f.len(), 1, "{f:#?}");
        assert_eq!(f[0].files, vec!["4-4cylo.dat"]);
        // Every geometry line is replaced.
        let geometry = doc.lines.iter().filter(|l| l.kind.is_geometry()).count();
        assert_eq!(f[0].removes.len(), geometry);
    }

    #[test]
    fn finds_a_quarter_cylinder() {
        let body = inline("1 16 0 0 0 10 0 0 0 8 0 0 0 10 1-4cyli.dat");
        let (_, f) = run(&body, FindOptions::default());
        assert_eq!(f.len(), 1, "{f:#?}");
        assert_eq!(f[0].files, vec!["1-4cyli.dat"]);
    }

    #[test]
    fn finds_a_hi_res_disc_and_a_ring() {
        let body = inline("1 16 0 0 0 3 0 0 0 1 0 0 0 3 48/4-4disc.dat\n1 16 0 0 0 2 0 0 0 1 0 0 0 2 4-4ring3.dat");
        let (_, f) = run(&body, FindOptions::default());
        let files: Vec<&str> = f.iter().flat_map(|f| f.files.iter().map(String::as_str)).collect();
        assert!(files.contains(&"48/4-4disc.dat"), "{files:?}");
        assert!(files.contains(&"4-4ring3.dat"), "{files:?}");
    }

    #[test]
    fn an_inward_cylinder_gets_invertnext() {
        let body = inline("0 BFC INVERTNEXT\n1 16 0 0 0 10 0 0 0 8 0 0 0 10 4-4cyli.dat");
        let (_, f) = run(&body, FindOptions::default());
        assert_eq!(f.len(), 1, "{f:#?}");
        assert!(f[0].invert);
        assert_eq!(f[0].lines(Precision::default())[0], "0 BFC INVERTNEXT");
    }

    #[test]
    fn applying_replaces_the_lines() {
        let body = inline("1 16 10 0 20 1 0 0 0 1 0 0 0 1 stud.dat");
        let (mut doc, f) = run(&body, FindOptions::default());
        doc.apply(&apply(&f.iter().collect::<Vec<_>>(), Precision::default()));
        let geometry: Vec<&str> = doc.lines.iter().filter(|l| l.kind.is_geometry()).map(|l| l.raw.as_str()).collect();
        assert_eq!(geometry, vec!["1 16 10 0 20 1 0 0 0 1 0 0 0 1 stud.dat"]);
    }

    /// A 24-sided cylinder wall, radius 10, height 8.
    fn odd_cylinder(n: u32) -> String {
        let p = |i: u32, y: f64| {
            let a = TAU * i as f64 / n as f64;
            format!("{:.4} {y} {:.4}", 10.0 * a.cos(), 10.0 * a.sin())
        };
        (0..n).map(|i| format!("4 16 {} {} {} {}\n", p(i + 1, 8.0), p(i + 1, 0.0), p(i, 0.0), p(i, 8.0))).collect()
    }

    #[test]
    fn odd_counts_change_shape_and_can_be_left_out() {
        let (_, f) = run(&odd_cylinder(24), FindOptions::default());
        assert_eq!(f.len(), 1, "{f:#?}");
        assert!(f[0].changes_shape);
        assert_eq!(f[0].files, vec!["4-4cyli.dat"]);
        let (_, f) = run(&odd_cylinder(24), FindOptions { odd_counts: false, ..Default::default() });
        assert!(f.is_empty());
    }

    #[test]
    fn too_far_off_is_not_found() {
        let body = inline("1 16 0 0 0 10 0 0 0 8 0 0 0 10 4-4cyli.dat");
        // Push the first vertex out by 0.2, everywhere it is used.
        let first: Vec<&str> = body.lines().next().unwrap().split(' ').collect();
        let (x, rest) = (first[2], format!(" {} {}", first[3], first[4]));
        let moved = format!("{}{rest}", x.parse::<f64>().unwrap() + 0.2);
        let body = body.replace(&format!(" {x}{rest}"), &format!(" {moved}"));
        let (_, f) = run(&body, FindOptions::default());
        assert!(f.iter().all(|f| !f.files.iter().any(|n| n.contains("cyli"))), "{f:#?}");
        let (_, f) = run(&body, FindOptions { tolerance: 0.3, ..Default::default() });
        assert!(f.iter().any(|f| f.files.iter().any(|n| n.contains("cyli"))), "{f:#?}");
    }

    #[test]
    fn a_plain_box_has_nothing() {
        let (_, f) = run("4 16 0 0 0 10 0 0 10 0 10 0 0 10\n4 16 0 5 0 10 5 0 10 5 10 0 5 10\n", FindOptions::default());
        assert!(f.is_empty(), "{f:#?}");
    }
}
