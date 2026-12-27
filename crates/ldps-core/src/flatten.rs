//! Even out bumps: put points on one plane ([`flatten`]), or on a cylinder
//! with flat sides, as LDraw's primitives have, or the plain minifig head
//! ([`make_round`]).
//!
//! What stays put: points on a subfile (it cannot follow), points farther
//! off than a limit, and, for selected faces, the border: points shared with
//! faces that are not selected. The plane or cylinder is worked out from the
//! points that stay when they fit one, so a bump cannot tilt it; otherwise
//! from all points. See `docs/flatten-decisions.md`.

use crate::decimal::Dec;
use crate::edit::map_vertices;
use crate::geometry::{V3, cross, dot, len, sub};
use crate::model::{Document, Kind, TextEdit, Vertex};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::f64::consts::{PI, TAU};

/// Points this far off a plane or cylinder are still on it: what rounding
/// to three decimals and a little more can do.
const FITS: f64 = 0.01;

/// What to act on.
#[derive(Clone, Debug, Default)]
pub struct Points {
    /// The points asked for, each once.
    pub picked: Vec<Vertex>,
    /// Those of them shared with faces that are not selected.
    pub border: HashSet<Vertex>,
    /// Those of them on a subfile.
    pub fixed: HashSet<Vertex>,
    /// Points that are not picked, on the faces around picked vertices.
    pub around: Vec<Vertex>,
    /// Document lines of the faces the points are on.
    pub faces: Vec<usize>,
}

fn corners(k: &Kind) -> Option<&[Vertex]> {
    matches!(k, Kind::Tri(_) | Kind::Quad(_)).then(|| k.vertices())
}

impl Points {
    /// The corners of `faces`; `subfiles` are the triangles subfiles draw.
    pub fn of_faces(doc: &Document, faces: &BTreeSet<usize>, subfiles: &[[V3; 3]]) -> Points {
        let mut p = Points::default();
        let mut seen = HashSet::new();
        for &i in faces {
            if let Some(v) = doc.lines.get(i).and_then(|l| corners(&l.kind)) {
                p.faces.push(i);
                p.picked.extend(v.iter().filter(|v| seen.insert(**v)));
            }
        }
        let others = doc.lines.iter().enumerate().filter(|(i, _)| !faces.contains(i)).filter_map(|(_, l)| corners(&l.kind));
        p.border = others.flatten().filter(|v| seen.contains(*v)).copied().collect();
        p.hold(subfiles);
        p
    }

    /// Vertices picked one by one: they have no border, the points around
    /// them do its work.
    pub fn of_vertices(doc: &Document, verts: &[Vertex], subfiles: &[[V3; 3]]) -> Points {
        let mut p = Points::default();
        let mut seen = HashSet::new();
        p.picked = verts.iter().filter(|v| seen.insert(**v)).copied().collect();
        let mut near = HashSet::new();
        for (i, l) in doc.lines.iter().enumerate() {
            if let Some(v) = corners(&l.kind).filter(|v| v.iter().any(|x| seen.contains(x))) {
                p.faces.push(i);
                p.around.extend(v.iter().filter(|x| !seen.contains(*x) && near.insert(**x)));
            }
        }
        p.hold(subfiles);
        p
    }

    /// Find the picked points on a corner or side of a subfile's triangles.
    fn hold(&mut self, subfiles: &[[V3; 3]]) {
        const ON: f64 = 0.001;
        let ps: Vec<V3> = self.picked.iter().map(Vertex::f).collect();
        let Some((lo, hi)) = bounds(&ps) else { return };
        let boxed = |t: &[V3; 3]| bounds(t).unwrap();
        let near: Vec<([V3; 3], V3, V3)> = subfiles
            .iter()
            .map(|t| (*t, boxed(t).0, boxed(t).1))
            .filter(|(_, a, b)| (0..3).all(|k| a[k] <= hi[k] + ON && b[k] >= lo[k] - ON))
            .collect();
        for (v, p) in self.picked.iter().zip(&ps) {
            let on = near.iter().any(|(t, a, b)| {
                (0..3).all(|k| p[k] >= a[k] - ON && p[k] <= b[k] + ON) && (0..3).any(|k| off_segment(*p, t[k], t[(k + 1) % 3]) < ON)
            });
            if on {
                self.fixed.insert(*v);
            }
        }
    }

    fn stays(&self, v: &Vertex, move_border: bool) -> bool {
        self.fixed.contains(v) || (!move_border && self.border.contains(v))
    }

    /// The points that stay and those around, then all of them.
    fn guides(&self, move_border: bool) -> (Vec<V3>, Vec<V3>) {
        let around = self.around.iter().map(Vertex::f);
        let stay = self.picked.iter().filter(|v| self.stays(v, move_border)).map(Vertex::f).chain(around.clone()).collect();
        (stay, self.picked.iter().map(Vertex::f).collect())
    }
}

fn bounds(ps: &[V3]) -> Option<(V3, V3)> {
    let first = *ps.first()?;
    Some(ps.iter().fold((first, first), |(lo, hi), p| {
        (std::array::from_fn(|k| lo[k].min(p[k])), std::array::from_fn(|k| hi[k].max(p[k])))
    }))
}

fn add(a: V3, b: V3, k: f64) -> V3 {
    std::array::from_fn(|i| a[i] + b[i] * k)
}

fn off_segment(p: V3, a: V3, b: V3) -> f64 {
    let d = sub(b, a);
    let l = dot(d, d);
    let t = if l > 0.0 { (dot(sub(p, a), d) / l).clamp(0.0, 1.0) } else { 0.0 };
    len(sub(p, add(a, d, t)))
}

fn mean(ps: &[V3]) -> V3 {
    ps.iter().fold([0.0; 3], |s, p| add(s, *p, 1.0 / ps.len().max(1) as f64))
}

/// What came of it.
#[derive(Clone, Debug, Default)]
pub struct Evened {
    pub edits: Vec<TextEdit>,
    /// Where the picked points are now, in the order given.
    pub verts: Vec<Vertex>,
    pub moved: usize,
    pub on_border: usize,
    pub on_subfiles: usize,
    pub too_far: usize,
    /// Faces that reach across a corner of the round shape.
    pub across: usize,
}

impl Evened {
    pub fn summary(&self) -> String {
        let mut s = format!("{} point{} moved", self.moved, if self.moved == 1 { "" } else { "s" });
        let stayed = [(self.on_border, "on the border"), (self.on_subfiles, "on subfiles"), (self.too_far, "too far off")];
        let list: Vec<String> = stayed.iter().filter(|x| x.0 > 0).map(|(n, w)| format!("{n} {w}")).collect();
        if !list.is_empty() {
            s += &format!("; stayed: {}", list.join(", "));
        }
        if self.across > 0 {
            s += &format!("; {} face{} across a fold", self.across, if self.across == 1 { " reaches" } else { "s reach" });
        }
        s
    }
}

/// Move the points that may to where `to` puts them.
fn put(doc: &Document, p: &Points, move_border: bool, limit: f64, places: u32, to: impl Fn(V3) -> Option<V3>) -> Evened {
    let mut out = Evened::default();
    let mut map: HashMap<Vertex, Vertex> = HashMap::new();
    // Closer than this is there already: rounded to three decimals, as in most
    // parts, a point is up to 0.0009 off. Moving it would only change digits.
    let there = 10f64.powi(-(places as i32)).max(0.0015);
    let half = 10f64.powi(-(places as i32)) / 2.0;
    for v in &p.picked {
        let at = v.f();
        let target = to(at);
        let off = target.map_or(f64::INFINITY, |t| len(sub(t, at)));
        if off <= there {
            continue;
        }
        if p.fixed.contains(v) {
            out.on_subfiles += 1;
        } else if p.stays(v, move_border) {
            out.on_border += 1;
        } else if off > limit {
            out.too_far += 1;
        } else if let Some(t) = target {
            let d = |x: f64| Dec::from_f64(x, places).unwrap_or(Dec::ZERO);
            // A coordinate that does not change keeps its text.
            let c = |new: f64, old: f64, dec: Dec| if (new - old).abs() < half { dec } else { d(new) };
            let n = Vertex::new(c(t[0], at[0], v.x), c(t[1], at[1], v.y), c(t[2], at[2], v.z));
            if n != *v {
                map.insert(*v, n);
            }
        }
    }
    out.moved = map.len();
    out.edits = map_vertices(doc, |v| map.get(v).copied());
    out.verts = p.picked.iter().map(|v| *map.get(v).unwrap_or(v)).collect();
    out
}

// ------------------------------------------------------------------- plane

/// A plane through `at`, facing the axis `facing` but turned from it about
/// the two other axes (`turned[k]` in degrees, about axis `k`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tilt {
    pub facing: usize,
    pub turned: V3,
}

impl Tilt {
    pub fn square(facing: usize) -> Tilt {
        Tilt { facing, turned: [0.0; 3] }
    }

    /// The two axes it can turn about.
    pub fn about(&self) -> [usize; 2] {
        let [a, b] = [(self.facing + 1) % 3, (self.facing + 2) % 3];
        [a.min(b), a.max(b)]
    }

    pub fn of_normal(n: V3) -> Tilt {
        // The first axis wins a tie, also one that rounding broke.
        let d = (0..3).fold(0, |m, k| if n[k].abs() > n[m].abs() + 1e-6 { k } else { m });
        let (a, b) = ((d + 1) % 3, (d + 2) % 3);
        // Turning about `a` takes `d` towards minus `b`, about `b` towards `a`.
        let mut turned = [0.0; 3];
        turned[a] = (-n[b] / n[d]).atan().to_degrees();
        turned[b] = (n[a] / n[d]).atan().to_degrees();
        Tilt { facing: d, turned }
    }

    pub fn normal(&self) -> V3 {
        let d = self.facing;
        let (a, b) = ((d + 1) % 3, (d + 2) % 3);
        let mut n = [0.0; 3];
        n[d] = 1.0;
        n[b] = -self.turned[a].to_radians().tan();
        n[a] = self.turned[b].to_radians().tan();
        add([0.0; 3], n, 1.0 / len(n))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlattenOptions {
    /// Work the plane out (`None`), or this one.
    pub plane: Option<Tilt>,
    /// Move along an axis, or the shortest way.
    pub along: Option<usize>,
    pub move_border: bool,
    /// Points farther off stay.
    pub limit: f64,
}

impl Default for FlattenOptions {
    fn default() -> Self {
        FlattenOptions { plane: None, along: None, move_border: false, limit: 1.0 }
    }
}

/// The plane closest to the points: its normal and a point on it. `None`
/// when they are all on a line.
fn fit_plane(ps: &[V3]) -> Option<(V3, V3)> {
    fit_weighed(ps, |_| 1.0)
}

/// The plane more than half of the points are on already, when there is one.
fn common_plane(ps: &[V3]) -> Option<(V3, V3)> {
    let mut now = fit_plane(ps)?;
    let off = |p: &V3, (n, c): (V3, V3)| dot(sub(*p, c), n).abs();
    // Points far off count less and less, so the rest settles on its own plane.
    let mut soft = ps.iter().map(|p| off(p, now)).fold(0.0, f64::max).max(FITS);
    while soft > FITS / 10.0 {
        for _ in 0..4 {
            now = fit_weighed(ps, |p| (soft * soft / (soft * soft + off(p, now).powi(2))).powi(2))?;
        }
        soft /= 2.0;
    }
    let on: Vec<V3> = ps.iter().filter(|p| off(p, now) <= FITS).copied().collect();
    // Any three points share a plane, so three out of more say nothing.
    let enough = on.len() == ps.len() || (on.len() >= 4 && on.len() * 2 > ps.len());
    enough.then(|| fit_plane(&on)).flatten()
}

fn fit_weighed(ps: &[V3], weigh: impl Fn(&V3) -> f64) -> Option<(V3, V3)> {
    let w: Vec<f64> = ps.iter().map(weigh).collect();
    let sum = w.iter().sum::<f64>().max(1e-300);
    let c = ps.iter().zip(&w).fold([0.0; 3], |s, (p, w)| add(s, *p, w / sum));
    let mut m = [[0.0f64; 3]; 3];
    for (p, w) in ps.iter().zip(&w) {
        let d = sub(*p, c);
        for i in 0..3 {
            for j in 0..3 {
                m[i][j] += w * d[i] * d[j];
            }
        }
    }
    let (values, axes) = eigen(m);
    let mut order = [0, 1, 2];
    order.sort_by(|a, b| values[*a].total_cmp(&values[*b]));
    if values[order[1]] <= 1e-8 * values[order[2]].max(1e-6) {
        return None;
    }
    Some((std::array::from_fn(|i| axes[i][order[0]]), c))
}

/// Eigenvalues and eigenvectors (columns) of a symmetric matrix, by Jacobi
/// rotations.
fn eigen(mut m: [[f64; 3]; 3]) -> (V3, [[f64; 3]; 3]) {
    let mut v = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for _ in 0..30 {
        for (p, q) in [(0, 1), (0, 2), (1, 2)] {
            if m[p][q].abs() < 1e-300 {
                continue;
            }
            let (s, c) = (0.5 * (2.0 * m[p][q]).atan2(m[q][q] - m[p][p])).sin_cos();
            for row in &mut m {
                (row[p], row[q]) = (c * row[p] - s * row[q], s * row[p] + c * row[q]);
            }
            let (x, y) = (m[p], m[q]);
            m[p] = std::array::from_fn(|k| c * x[k] - s * y[k]);
            m[q] = std::array::from_fn(|k| s * x[k] + c * y[k]);
            for row in &mut v {
                (row[p], row[q]) = (c * row[p] - s * row[q], s * row[p] + c * row[q]);
            }
        }
    }
    ([m[0][0], m[1][1], m[2][2]], v)
}

/// Put the points on a plane; also returns the plane.
pub fn flatten(doc: &Document, p: &Points, o: FlattenOptions, places: u32) -> Result<(Evened, Tilt), String> {
    let (stay, all) = p.guides(o.move_border);
    // The plane the points that stay are on, else one that most are on, else
    // the closest to what is picked (with what is around when that is too
    // little).
    let guide = common_plane(&stay).or_else(|| common_plane(&all)).or_else(|| fit_plane(&all)).or_else(|| {
        fit_plane(&stay.iter().chain(&all).copied().collect::<Vec<_>>())
    });
    let (tilt, normal, at) = match (o.plane, guide) {
        (Some(t), g) => (t, t.normal(), g.map_or_else(|| mean(&all), |g| g.1)),
        (None, Some((n, at))) => (Tilt::of_normal(n), n, at),
        (None, None) => return Err("the points are on one line: any plane fits. Pick more".into()),
    };
    let dir = o.along.map_or(normal, |k| std::array::from_fn(|i| if i == k { 1.0 } else { 0.0 }));
    let slope = dot(dir, normal);
    if slope.abs() < 0.02 {
        return Err("the plane runs along that axis, so points cannot reach it. Choose another direction".into());
    }
    let to = |v: V3| Some(add(v, dir, -dot(sub(v, at), normal) / slope));
    Ok((put(doc, p, o.move_border, o.limit, places, to), tilt))
}

// ---------------------------------------------------------------- cylinder

/// A cylinder along an axis, with flat sides: a corner on the next axis, as
/// LDraw's primitives have.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cylinder {
    pub axis: usize,
    /// Its middle on the two other axes; the one on `axis` is 0.
    pub middle: V3,
    /// To the corners, as the scale of a primitive.
    pub radius: f64,
    pub sides: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Cylinder,
    /// The plain minifig head, rounded ends and all, where it always is.
    Head,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoundOptions {
    /// What is `None` is worked out. The next three are for a cylinder.
    pub shape: Option<Shape>,
    /// The file is known to be a head: then that is the shape.
    pub is_head: bool,
    pub axis: Option<usize>,
    pub middle: Option<V3>,
    pub radius: Option<f64>,
    pub sides: usize,
    pub move_border: bool,
    pub limit: f64,
}

impl Default for RoundOptions {
    fn default() -> Self {
        RoundOptions { shape: None, is_head: false, axis: None, middle: None, radius: None, sides: 16, move_border: false, limit: 1.0 }
    }
}

type V2 = [f64; 2];

fn flat(p: V3, axis: usize) -> V2 {
    [p[(axis + 1) % 3], p[(axis + 2) % 3]]
}

fn unflat(c: V2, axis: usize) -> V3 {
    let mut m = [0.0; 3];
    (m[(axis + 1) % 3], m[(axis + 2) % 3]) = (c[0], c[1]);
    m
}

/// The radius of the cylinder with `sides` around `c` that `p` is on.
fn corner_radius(p: V2, c: V2, sides: usize) -> f64 {
    let m = side_normal(p, c, sides);
    (m[0] * (p[0] - c[0]) + m[1] * (p[1] - c[1])) / (PI / sides as f64).cos()
}

/// The way the flat side towards `p` faces.
fn side_normal(p: V2, c: V2, sides: usize) -> V2 {
    let step = TAU / sides as f64;
    let a = (p[1] - c[1]).atan2(p[0] - c[0]).rem_euclid(TAU);
    let mid = ((a / step).floor() + 0.5) * step;
    [mid.cos(), mid.sin()]
}

/// How badly a cylinder fits, 0 to 1. A point far off counts little more
/// than one half a unit off, so bumps and other parts of the shape do not
/// pull it.
fn misfit(ps: &[V2], c: V2, r: f64, sides: usize) -> f64 {
    ps.iter().map(|p| corner_radius(*p, c, sides) - r).map(|e| e * e / (e * e + 0.09)).sum::<f64>() / ps.len().max(1) as f64
}

/// Improve a circle: least squares, points far off weighing little. With
/// `hold` only the radius changes.
fn improve(ps: &[V2], mut c: V2, mut r: f64, sides: usize, hold: bool) -> (V2, f64) {
    let k = 1.0 / (PI / sides as f64).cos();
    for _ in 0..40 {
        // Unknowns: the middle and the radius; a side's equation is
        // `k m.(p - c) = r`. The small number keeps what the points do not
        // tell where it was.
        let mut a = [[0.0f64; 4]; 3];
        for (i, row) in a.iter_mut().enumerate() {
            row[i] = if i < 2 { 1e-6 * ps.len() as f64 } else { 1e-12 };
        }
        for p in ps {
            let m = side_normal(*p, c, sides);
            let e = corner_radius(*p, c, sides) - r;
            let w = (0.09 / (e * e + 0.09)).powi(2);
            let row = if hold { [0.0, 0.0, 1.0] } else { [k * m[0], k * m[1], 1.0] };
            for i in 0..3 {
                for j in 0..3 {
                    a[i][j] += w * row[i] * row[j];
                }
                a[i][3] += w * row[i] * e;
            }
        }
        let d = solve(a);
        (c, r) = ([c[0] + d[0], c[1] + d[1]], r + d[2]);
        if d.iter().all(|x| x.abs() < 1e-9) {
            break;
        }
    }
    (c, r)
}

fn solve(mut a: [[f64; 4]; 3]) -> V3 {
    for i in 0..3 {
        let p = (i..3).max_by(|x, y| a[*x][i].abs().total_cmp(&a[*y][i].abs())).unwrap();
        a.swap(i, p);
        if a[i][i].abs() < 1e-12 {
            return [0.0; 3];
        }
        for j in 0..3 {
            if j != i {
                let f = a[j][i] / a[i][i];
                let row = a[i];
                a[j] = std::array::from_fn(|k| a[j][k] - f * row[k]);
            }
        }
    }
    std::array::from_fn(|i| a[i][3] / a[i][i])
}

/// The best cylinder along one axis, and how badly it fits.
fn fit_along(ps: &[V3], axis: usize, o: &RoundOptions) -> (Cylinder, f64) {
    let n = o.sides;
    let ps: Vec<V2> = ps.iter().map(|p| flat(*p, axis)).collect();
    let radius_at = |c: V2| {
        let mut rs: Vec<f64> = ps.iter().map(|p| corner_radius(*p, c, n)).collect();
        rs.sort_by(f64::total_cmp);
        // From several starts, as half the points may be bumps or a lid.
        let starts = [0.25, 0.5, 0.75, 1.0].map(|q| rs[((rs.len() - 1) as f64 * q) as usize]);
        let tries = starts.map(|r| improve(&ps, c, r, n, true).1);
        tries.into_iter().min_by(|a, b| misfit(&ps, c, *a, n).total_cmp(&misfit(&ps, c, *b, n))).unwrap()
    };
    // The better of two, but a tidy one may fit a little worse.
    let as_good = |tidy: f64, best: f64| tidy <= best * 1.05 + 0.002;
    const TIDY: [f64; 6] = [1.0, 0.5, 0.25, 0.1, 0.05, 0.01];
    let c = o.middle.map(|m| flat(m, axis)).unwrap_or_else(|| {
        let zero = ([0.0; 2], radius_at([0.0; 2]));
        let mid = std::array::from_fn(|k| ps.iter().map(|p| p[k]).sum::<f64>() / ps.len() as f64);
        let mut starts = vec![improve(&ps, zero.0, zero.1, n, false), improve(&ps, mid, radius_at(mid), n, false)];
        starts.extend(circle(&ps).map(|(c, r)| improve(&ps, c, r, n, false)));
        starts.retain(|(c, r)| c.iter().chain([r]).all(|x| x.is_finite()) && *r > 0.0);
        let cost = |s: &(V2, f64)| misfit(&ps, s.0, s.1, n);
        let best = starts.into_iter().min_by(|a, b| cost(a).total_cmp(&cost(b))).unwrap_or(zero);
        let tidy = TIDY.iter().map(|g| best.0.map(|x| (x / g).round() * g));
        std::iter::once([0.0; 2]).chain(tidy).find(|c| as_good(misfit(&ps, *c, radius_at(*c), n), cost(&best))).unwrap_or(best.0)
    });
    let radius = o.radius.unwrap_or_else(|| {
        if let Some(r) = common_radius(&ps, c, n) {
            return TIDY.iter().map(|g| (r / g).round() * g).find(|t| (t - r).abs() <= FITS / 2.0).unwrap_or(r);
        }
        let r = radius_at(c);
        let best = misfit(&ps, c, r, n);
        TIDY.iter().map(|g| (r / g).round() * g).find(|r| *r > 0.0 && as_good(misfit(&ps, c, *r, n), best)).unwrap_or(r)
    });
    (Cylinder { axis, middle: unflat(c, axis), radius, sides: n }, misfit(&ps, c, radius, n))
}

/// The radius many points have exactly, when no other has nearly as many:
/// bumps scatter, points nobody moved do not.
fn common_radius(ps: &[V2], c: V2, sides: usize) -> Option<f64> {
    let mut rs: Vec<f64> = ps.iter().map(|p| corner_radius(*p, c, sides)).collect();
    rs.sort_by(f64::total_cmp);
    let within = |r: f64| rs.partition_point(|x| *x <= r + FITS) - rs.partition_point(|x| *x < r);
    let (r, most) = rs.iter().map(|r| (*r, within(*r))).max_by_key(|x| x.1)?;
    let second = rs.iter().filter(|x| **x > r + FITS || **x + FITS < r).map(|x| within(*x)).max().unwrap_or(0);
    let from = rs.partition_point(|x| *x < r);
    (most >= 6 && most >= 2 * second).then(|| rs[from + most / 2])
}

/// The circle closest to the points (Kåsa), to start from.
fn circle(ps: &[V2]) -> Option<(V2, f64)> {
    let mut a = [[0.0f64; 4]; 3];
    for p in ps {
        let row = [p[0], p[1], 1.0];
        let z = p[0] * p[0] + p[1] * p[1];
        for i in 0..3 {
            for j in 0..3 {
                a[i][j] += row[i] * row[j];
            }
            a[i][3] += row[i] * z;
        }
    }
    let s = solve(a);
    let c = [s[0] / 2.0, s[1] / 2.0];
    let r2 = s[2] + c[0] * c[0] + c[1] * c[1];
    (r2 > 0.0).then(|| (c, r2.sqrt()))
}

/// How much faces face each axis: a cylinder's sides face away from its own.
fn facing(doc: &Document, faces: &[usize]) -> V3 {
    let mut sum = [0.0; 3];
    let mut area = 0.0;
    for v in faces.iter().filter_map(|&i| corners(&doc.lines[i].kind)) {
        let p: Vec<V3> = v.iter().map(Vertex::f).collect();
        let n = if p.len() == 4 { cross(sub(p[2], p[0]), sub(p[3], p[1])) } else { cross(sub(p[1], p[0]), sub(p[2], p[0])) };
        area += len(n);
        for k in 0..3 {
            sum[k] += n[k].abs();
        }
    }
    sum.map(|s| if area > 0.0 { s / area } else { 0.0 })
}

/// Work out the cylinder for these points.
fn find(doc: &Document, p: &Points, o: &RoundOptions) -> Result<Cylinder, String> {
    let (stay, all) = p.guides(o.move_border);
    let away = facing(doc, &p.faces);
    let least = away.iter().copied().fold(f64::INFINITY, f64::min);
    // Y first: most parts are round about it.
    let axes: Vec<usize> = match o.axis {
        Some(k) => vec![k],
        None => [1, 0, 2].into_iter().filter(|&k| away[k] <= least + 0.05).collect(),
    };
    let best = |ps: &[V3]| {
        axes.iter().map(|&k| fit_along(ps, k, o)).reduce(|a, b| if b.1 < a.1 - 0.02 { b } else { a })
    };
    // When most of the points that stay are on one cylinder, that is it.
    if let Some((c, _)) = (stay.len() >= 4).then(|| best(&stay)).flatten() {
        let m = flat(c.middle, c.axis);
        let on = stay.iter().filter(|p| (corner_radius(flat(**p, c.axis), m, c.sides) - c.radius).abs() <= FITS).count();
        if on >= 4 && on * 2 > stay.len() {
            return Ok(c);
        }
    }
    let ps: Vec<V3> = if all.len() >= 4 { all } else { stay.into_iter().chain(all).collect() };
    if ps.len() < 3 {
        return Err("too few points to tell the cylinder: pick more".into());
    }
    Ok(best(&ps).unwrap().0)
}

/// A round shape with flat sides about an axis: corners at these radii at
/// these places along it.
struct Turned {
    axis: usize,
    middle: V2,
    sides: usize,
    /// Place along the axis and corner radius, in order.
    profile: Vec<V2>,
}

impl Turned {
    /// Longer than any part.
    const LONG: f64 = 1e6;

    fn cylinder(c: &Cylinder) -> Turned {
        Turned { axis: c.axis, middle: flat(c.middle, c.axis), sides: c.sides, profile: vec![[-Self::LONG, c.radius], [Self::LONG, c.radius]] }
    }

    fn head() -> Turned {
        let rings = crate::head::rings();
        // Closed by the flat rings round the stud and the neck.
        let ends = [[rings[0].0, 0.0], [rings[9].0, 0.0]];
        let profile = std::iter::once(ends[0]).chain(rings.iter().map(|r| [r.0, r.1])).chain([ends[1]]).collect();
        Turned { axis: 1, middle: [0.0; 2], sides: 16, profile }
    }

    /// The nearest place on the shape: each part of the profile gives a flat
    /// face on every side.
    fn nearest(&self, p: V3) -> Option<V3> {
        let q = flat(p, self.axis);
        let r = corner_radius(q, self.middle, self.sides);
        if r <= 0.01 {
            return None;
        }
        // Across a side's middle, where distances are true ones.
        let k = (PI / self.sides as f64).cos();
        let at = [p[self.axis], r * k];
        let near = |w: &[V2]| {
            let (a, b) = ([w[0][0], w[0][1] * k], [w[1][0], w[1][1] * k]);
            let d = [b[0] - a[0], b[1] - a[1]];
            // By hand: a cylinder's place along its axis must not change.
            let t = (((at[0] - a[0]) * d[0] + (at[1] - a[1]) * d[1]) / (d[0] * d[0] + d[1] * d[1])).clamp(0.0, 1.0);
            let n = if d[1] == 0.0 && (a[0]..=b[0]).contains(&at[0]) { [at[0], a[1]] } else { [a[0] + d[0] * t, a[1] + d[1] * t] };
            (n, (n[0] - at[0]).hypot(n[1] - at[1]))
        };
        let (mut n, off) = self.profile.windows(2).map(near).min_by(|a, b| a.1.total_cmp(&b.1))?;
        // Straight towards the axis when that is not much farther: the point
        // keeps its height, so a print keeps its look.
        let level = self.profile.windows(2).filter(|w| w[1][0] > w[0][0] && (w[0][0]..=w[1][0]).contains(&at[0]));
        let level = level.map(|w| (w[0][1] + (w[1][1] - w[0][1]) * (at[0] - w[0][0]) / (w[1][0] - w[0][0])) * k);
        if let Some(r) = level.min_by(|a, b| (a - at[1]).abs().total_cmp(&(b - at[1]).abs()))
            && (r - at[1]).abs() <= 1.5 * off
        {
            n = [at[0], r];
        }
        let f = n[1] / at[1];
        let mut out = p;
        out[self.axis] = n[0];
        out[(self.axis + 1) % 3] = self.middle[0] + (q[0] - self.middle[0]) * f;
        out[(self.axis + 2) % 3] = self.middle[1] + (q[1] - self.middle[1]) * f;
        Some(out)
    }

    /// The flat faces a point is on: which side, and which part of the
    /// profile. On a fold it is on more than one.
    fn faces(&self, p: V3) -> Vec<(usize, usize)> {
        let q = flat(p, self.axis);
        let q = [q[0] - self.middle[0], q[1] - self.middle[1]];
        let half = PI / self.sides as f64;
        let mut out = vec![];
        for s in 0..self.sides {
            let (sin, cos) = ((2 * s + 1) as f64 * half).sin_cos();
            let (front, along) = (q[0] * cos + q[1] * sin, q[1] * cos - q[0] * sin);
            if front < 0.0 || along.abs() > front * half.tan() + FITS {
                continue;
            }
            for (i, w) in self.profile.windows(2).enumerate() {
                let (a, b) = ([w[0][0], w[0][1] * half.cos()], [w[1][0], w[1][1] * half.cos()]);
                if off_segment([p[self.axis], front, 0.0], [a[0], a[1], 0.0], [b[0], b[1], 0.0]) < FITS {
                    out.push((s, i));
                }
            }
        }
        out
    }

    /// How badly the points fit, as [`misfit`], and how many are within 1.
    fn misfit(&self, ps: &[V3]) -> (f64, usize) {
        let off = ps.iter().map(|p| self.nearest(*p).map_or(f64::INFINITY, |n| len(sub(n, *p))));
        let (mut sum, mut near) = (0.0, 0);
        for e in off {
            sum += if e.is_finite() { e * e / (e * e + 0.09) } else { 1.0 };
            near += (e <= 1.0) as usize;
        }
        (sum / ps.len().max(1) as f64, near)
    }
}

/// The points are those of a minifig head rather than of this cylinder.
/// The straight part alone cannot tell.
fn looks_like_head(p: &Points, c: &Cylinder) -> bool {
    let ps: Vec<V3> = p.picked.iter().chain(&p.around).map(Vertex::f).collect();
    let rounded = ps.iter().filter(|p| !(4.0..=17.0).contains(&p[1])).count();
    let (head, near) = Turned::head().misfit(&ps);
    rounded >= 4 && near * 10 >= ps.len() * 9 && head <= Turned::cylinder(c).misfit(&ps).0
}

/// Put the points on a round shape with flat sides: on a cylinder straight
/// towards or away from its axis, on a minifig head the shortest way. Also
/// returns the cylinder, or `None` for a head.
pub fn make_round(doc: &Document, p: &Points, o: RoundOptions, places: u32) -> Result<(Evened, Option<Cylinder>), String> {
    let o = RoundOptions { sides: o.sides.max(3), ..o };
    if p.picked.is_empty() {
        return Err("no points".into());
    }
    let cylinder = if o.shape == Some(Shape::Head) || (o.shape.is_none() && o.is_head) {
        None
    } else {
        let c = find(doc, p, &o)?;
        (o.shape.is_some() || !looks_like_head(p, &c)).then_some(c)
    };
    let shape = cylinder.as_ref().map_or_else(Turned::head, Turned::cylinder);
    let mut out = put(doc, p, o.move_border, o.limit, places, |v| shape.nearest(v));
    let now: HashMap<Vertex, Vertex> = p.picked.iter().copied().zip(out.verts.iter().copied()).collect();
    out.across = p.faces.iter().filter_map(|&i| corners(&doc.lines[i].kind)).filter(|v| {
        let on: Vec<Vec<(usize, usize)>> = v.iter().map(|v| shape.faces(now.get(v).unwrap_or(v).f())).collect();
        on.iter().all(|f| !f.is_empty()) && !on[0].iter().any(|f| on.iter().all(|o| o.contains(f)))
    }).count();
    Ok((out, cylinder))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(p: &[V3]) -> String {
        let c: Vec<String> = p.iter().map(|p| format!("{:.4} {:.4} {:.4}", p[0], p[1], p[2])).collect();
        format!("{} 16 {}\n", p.len(), c.join(" "))
    }

    /// A grid of quads, `n` each way; `at` gives a point's place.
    fn grid(nu: i32, nv: i32, at: impl Fn(i32, i32) -> V3) -> Document {
        let mut t = String::new();
        for u in 0..nu {
            for v in 0..nv {
                t += &line(&[at(u, v), at(u + 1, v), at(u + 1, v + 1), at(u, v + 1)]);
            }
        }
        Document::parse(&t)
    }

    fn all(d: &Document) -> BTreeSet<usize> {
        (0..d.lines.len()).filter(|&i| corners(&d.lines[i].kind).is_some()).collect()
    }

    fn points(d: &Document) -> Vec<V3> {
        d.lines.iter().flat_map(|l| l.kind.vertices().iter().map(Vertex::f)).collect()
    }

    fn after(d: &Document, e: &Evened) -> Document {
        let mut n = d.clone();
        n.apply(&e.edits);
        n
    }

    /// Tilted by 22.5 degrees about Y, with a lopsided bump inside.
    fn tilted(u: i32, v: i32) -> V3 {
        let (s, c) = 22.5f64.to_radians().sin_cos();
        let h = match (u, v) {
            (1, 1) => 0.8,
            (2, 1) => -0.3,
            _ => 0.0,
        };
        let x = u as f64 * 5.0;
        [x * c + h * s, v as f64 * 5.0, -x * s + h * c]
    }

    fn off_tilted(p: V3) -> f64 {
        let (s, c) = 22.5f64.to_radians().sin_cos();
        (p[0] * s + p[2] * c).abs()
    }

    #[test]
    fn a_bump_on_a_tilted_face_goes_and_the_border_sets_the_plane() {
        // The 2 x 2 x 1 middle of a 4 x 3 grid is picked with a ring around.
        let d = grid(5, 4, tilted);
        let inner: BTreeSet<usize> = (0..20).filter(|i| (0..=3).contains(&(i / 4)) && (0..=2).contains(&(i % 4))).collect();
        let p = Points::of_faces(&d, &inner, &[]);
        let (e, tilt) = flatten(&d, &p, FlattenOptions::default(), 4).unwrap();
        assert_eq!(e.moved, 2, "{}", e.summary());
        assert!(points(&after(&d, &e)).iter().all(|p| off_tilted(*p) < 0.0002));
        assert_eq!(tilt.facing, 2);
        assert!((tilt.turned[1] - 22.5).abs() < 0.01 && tilt.turned[0].abs() < 0.01, "{tilt:?}");
        // No other line's text changed.
        let same = after(&d, &e).lines.iter().zip(&d.lines).filter(|(a, b)| a.kind == b.kind).count();
        assert_eq!(same, 20 - 6);
    }

    #[test]
    fn a_dent_does_not_move_what_is_flat_already() {
        // Everything picked, so nothing has to stay.
        let d = grid(5, 4, tilted);
        let (e, tilt) = flatten(&d, &Points::of_faces(&d, &all(&d), &[]), FlattenOptions::default(), 4).unwrap();
        assert_eq!(e.moved, 2, "{}", e.summary());
        assert!((tilt.turned[1] - 22.5).abs() < 0.01, "{tilt:?}");
        // Nothing flat in it: the closest plane.
        let wavy = grid(5, 4, |u, v| [u as f64 * 5.0, v as f64 * 5.0, ((u * 5 + v * 3) % 7) as f64 * 0.1]);
        let (e, _) = flatten(&wavy, &Points::of_faces(&wavy, &all(&wavy), &[]), FlattenOptions::default(), 4).unwrap();
        assert!(e.moved > 20, "{}", e.summary());
    }

    #[test]
    fn exact_points_that_stay_outvote_many_bumps() {
        // Nearly every point bumped outwards or in; the bottom row and a few
        // points off the shape are on subfiles.
        let at = |u: i32, v: i32| match v {
            0 => on(u, 0.0, 13.0, [0.0; 2], 0.0),
            4 => on(u, 12.0, 9.0, [0.0; 2], 0.0),
            _ => on(u, v as f64 * 3.0, 13.0, [0.0; 2], bump(u, v) - 0.3),
        };
        let d = grid(32, 4, at);
        let mut sub: Vec<[V3; 3]> = (0..32).map(|u| [at(u, 0), at(u + 1, 0), on(u, -3.0, 13.0, [0.0; 2], 0.0)]).collect();
        sub.extend((0..10).map(|u| [at(u, 4), at(u + 1, 4), on(u, 15.0, 9.0, [0.0; 2], 0.0)]));
        let (e, Some(cyl)) = make_round(&d, &Points::of_faces(&d, &all(&d), &sub), RoundOptions::default(), 4).unwrap() else { panic!("a head") };
        assert_eq!((cyl.axis, cyl.radius, cyl.middle), (1, 13.0, [0.0; 3]), "{}", e.summary());
    }

    #[test]
    fn a_few_untouched_points_tell_the_radius() {
        // Four in five points are off by all sorts of amounts, mostly inwards.
        let off = |u: i32, v: i32| {
            let x = (((u * 31 + v * 17) as f64 * 0.618_034).fract() - 0.7) * 0.9;
            if (u + 2 * v) % 5 == 0 { 0.0 } else { x }
        };
        let d = grid(31, 5, |u, v| on(u, v as f64 * 3.0, 13.0, [0.0; 2], off(u, v)));
        let (e, Some(cyl)) = make_round(&d, &Points::of_faces(&d, &all(&d), &[]), RoundOptions::default(), 4).unwrap() else { panic!("a head") };
        assert_eq!((cyl.axis, cyl.radius, cyl.middle), (1, 13.0, [0.0; 3]), "{}", e.summary());
    }

    #[test]
    fn a_tilt_and_its_normal_agree() {
        for n in [[0.0, 0.0, 1.0], [0.3, -0.2, 0.9], [-0.9, 0.1, 0.4], [0.2, 0.8, -0.5]] {
            let l = len(n);
            let back = Tilt::of_normal(n).normal();
            assert!(len(cross(back, n)) / l < 1e-12, "{n:?} {back:?}");
        }
        // The same turn as the Rotate tool's.
        let turn = crate::mesh::Affine::rotation(crate::edit::Axis::Y, 22.5, [0.0; 3]);
        let n = turn.apply([0.0, 0.0, 1.0]);
        assert!((Tilt::of_normal(n).turned[1] - 22.5).abs() < 1e-9);
    }

    #[test]
    fn one_picked_vertex_goes_to_the_plane_of_its_neighbours() {
        let d = grid(3, 3, |u, v| if (u, v) == (1, 1) { [5.0, 0.6, 5.0] } else { [u as f64 * 5.0, 0.0, v as f64 * 5.0] });
        let bump = *d.lines[0].kind.vertices().iter().find(|v| v.f()[1] > 0.5).unwrap();
        let p = Points::of_vertices(&d, &[bump], &[]);
        let (e, _) = flatten(&d, &p, FlattenOptions::default(), 4).unwrap();
        assert_eq!(e.moved, 1);
        assert!(points(&after(&d, &e)).iter().all(|p| p[1] == 0.0));
    }

    #[test]
    fn the_border_subfiles_and_far_points_stay() {
        let bumpy = |u: i32, v: i32| [u as f64 * 5.0, if (u, v) == (1, 1) { 0.5 } else if (u, v) == (2, 1) { 3.0 } else { 0.0 }, v as f64 * 5.0];
        let d = grid(4, 3, bumpy);
        let mut faces = all(&d);
        let sub = [[[5.0, 0.5, 5.0], [6.0, 9.0, 5.0], [5.0, 9.0, 6.0]]];
        let p = Points::of_faces(&d, &faces, &sub);
        let square = FlattenOptions { plane: Some(Tilt::square(1)), ..Default::default() };
        let (e, _) = flatten(&d, &p, square, 4).unwrap();
        assert_eq!((e.on_subfiles, e.too_far), (1, 1), "{}", e.summary());
        // One face fewer: the point it shares is on the border.
        faces.remove(&0);
        let p = Points::of_faces(&d, &faces, &[]);
        let (e, _) = flatten(&d, &p, FlattenOptions { limit: 9.0, ..square }, 4).unwrap();
        assert!(e.on_border > 0 && e.moved > 0);
        let (e, _) = flatten(&d, &p, FlattenOptions { limit: 9.0, move_border: true, ..square }, 4).unwrap();
        assert_eq!(e.on_border, 0);
    }

    #[test]
    fn along_an_axis_only_that_coordinate_changes() {
        let d = grid(5, 4, tilted);
        let p = Points::of_faces(&d, &all(&d), &[]);
        let o = FlattenOptions { along: Some(2), ..Default::default() };
        let (e, _) = flatten(&d, &p, o, 4).unwrap();
        assert!(e.moved > 0);
        for (a, b) in points(&after(&d, &e)).iter().zip(points(&d)) {
            assert_eq!(a[..2], b[..2]);
        }
        let o = FlattenOptions { along: Some(1), ..Default::default() };
        assert!(flatten(&d, &p, o, 4).is_err(), "the plane runs along Y");
    }

    #[test]
    fn lines_follow_with_their_control_points() {
        let mut t = grid(2, 2, |u, v| [u as f64, if (u, v) == (1, 1) { 0.5 } else { 0.0 }, v as f64]).to_text();
        t += "2 24 1 0.5 1 2 0 1\n5 24 0 0 0 1 0 0 1 0.5 1 0 9 0\n";
        let d = Document::parse(&t);
        let p = Points::of_faces(&d, &all(&d), &[]);
        let (e, _) = flatten(&d, &p, FlattenOptions { plane: Some(Tilt::square(1)), ..Default::default() }, 4).unwrap();
        assert!(!after(&d, &e).to_text().contains("0.5"), "{}", after(&d, &e).to_text());
    }

    /// A point on a 16-sided cylinder about Y; `u` in quarters of a side.
    fn on(u: i32, y: f64, r: f64, c: V2, out: f64) -> V3 {
        let step = TAU / 16.0;
        let k = u.div_euclid(4) as f64;
        let f = u.rem_euclid(4) as f64 / 4.0;
        let (a, b) = ((k * step).sin_cos(), ((k + 1.0) * step).sin_cos());
        let p = [r * (a.1 + (b.1 - a.1) * f), r * (a.0 + (b.0 - a.0) * f)];
        let g = 1.0 + out / r;
        // (z, x) are the plane's two axes for Y.
        [c[1] + p[1] * g, y, c[0] + p[0] * g]
    }

    /// Bumps up to 0.6 at most inner points.
    fn bump(u: i32, v: i32) -> f64 {
        ((u * 7 + v * 13) % 11 - 5) as f64 * 0.12
    }

    #[test]
    fn bumps_on_a_head_go_back_to_its_sides() {
        for (r, c, first, wide) in [(13.0, [0.0, 0.0], 0, 32), (13.0, [0.0, 0.0], -6, 12), (12.5, [20.0, -7.5], 3, 20)] {
            let at = |u: i32, v: i32| {
                let edge = u == 0 || u == wide || v == 0 || v == 5;
                on(first + u, v as f64 * 3.0, r, c, if edge { 0.0 } else { bump(u, v) })
            };
            // A ring of faces around that is not picked.
            let d = grid(wide, 5, at);
            let inner: BTreeSet<usize> = (0..d.lines.len()).filter(|i| corners(&d.lines[*i].kind).is_some()).collect();
            let mut t = d.to_text();
            for u in 0..wide {
                t += &line(&[at(u, 0), at(u + 1, 0), on(first + u, -3.0, r, c, 0.0)]);
                t += &line(&[at(u, 5), at(u + 1, 5), on(first + u, 18.0, r, c, 0.0)]);
            }
            for v in 0..5 {
                t += &line(&[at(0, v), at(0, v + 1), on(first - 1, v as f64, r, c, 0.0)]);
                t += &line(&[at(wide, v), at(wide, v + 1), on(first + wide + 1, v as f64, r, c, 0.0)]);
            }
            let d = Document::parse(&t);
            let p = Points::of_faces(&d, &inner, &[]);
            let (e, Some(cyl)) = make_round(&d, &p, RoundOptions::default(), 4).unwrap() else { panic!("a head") };
            assert_eq!((cyl.axis, cyl.radius), (1, r), "{cyl:?}");
            assert!((cyl.middle[2] - c[0]).abs() < 1e-9 && (cyl.middle[0] - c[1]).abs() < 1e-9, "{cyl:?}");
            assert_eq!((e.on_border, e.too_far, e.across), (0, 0, 0), "{}", e.summary());
            for q in points(&after(&d, &e)) {
                let off = corner_radius(flat(q, 1), c, 16) - r;
                assert!(off.abs() < 0.0002, "{q:?} {off}");
            }
            // Again: nothing left to do.
            let d = after(&d, &e);
            let (e, _) = make_round(&d, &Points::of_faces(&d, &inner, &[]), RoundOptions::default(), 4).unwrap();
            assert_eq!(e.moved, 0);
        }
    }

    #[test]
    fn the_cylinder_is_found_with_everything_picked() {
        // Bumps, and a lid that is not part of the round.
        let at = |u: i32, v: i32| match v {
            6 => on(u, 15.0, 8.0, [0.0; 2], 0.0),
            _ => on(u, v as f64 * 2.0, 13.0, [0.0; 2], if (u + v) % 3 == 0 { 0.4 } else { 0.0 }),
        };
        for turn in 0..3 {
            let d = grid(64, 6, |u, v| {
                let p = at(u, v);
                std::array::from_fn(|k| p[(k + turn) % 3])
            });
            let p = Points::of_faces(&d, &all(&d), &[]);
            let (e, Some(cyl)) = make_round(&d, &p, RoundOptions::default(), 4).unwrap() else { panic!("a head") };
            assert_eq!((cyl.axis, cyl.radius, cyl.middle), ((4 - turn) % 3, 13.0, [0.0; 3]), "turn {turn}: {}", e.summary());
            assert_eq!(e.too_far, 64, "the lid stays");
        }
    }

    #[test]
    fn a_face_across_a_corner_is_counted() {
        // Whole sides fit, a face from the middle of one to the next not.
        let d = grid(3, 1, |u, v| on(u * 4, v as f64 * 5.0, 10.0, [0.0; 2], 0.0));
        let o = RoundOptions { axis: Some(1), middle: Some([0.0; 3]), radius: Some(10.0), ..Default::default() };
        let round = |d: &Document| make_round(d, &Points::of_faces(d, &all(d), &[]), o, 4).unwrap().0;
        assert_eq!(round(&d).across, 0);
        let d = grid(3, 1, |u, v| on(u * 4 + 2, v as f64 * 5.0, 10.0, [0.0; 2], 0.0));
        assert_eq!(round(&d).across, 3);
    }

    /// A point of the plain head: `u` in quarters of a side, `v` in quarters
    /// of the steps between its rings.
    fn head_at(u: i32, v: i32, out: f64) -> V3 {
        let rings = crate::head::rings();
        let (i, f) = ((v.div_euclid(4) as usize).min(8), v as f64 / 4.0 - (v.div_euclid(4) as usize).min(8) as f64);
        let (a, b) = (rings[i], rings[i + 1]);
        on(u, a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f, [0.0; 2], out)
    }

    #[test]
    fn a_head_is_known_and_its_rounded_ends_keep_their_shape() {
        // Bumps on the straight part; the rounded ends are as they should be.
        let at = |u: i32, v: i32| head_at(u, v, if (17..20).contains(&v) { bump(u, v) } else { 0.0 });
        let d = grid(32, 36, at);
        let p = Points::of_faces(&d, &all(&d), &[]);
        let (e, cyl) = make_round(&d, &p, RoundOptions::default(), 4).unwrap();
        assert_eq!(cyl, None, "a head");
        assert_eq!((e.too_far, e.across), (0, 0), "{}", e.summary());
        assert!(e.moved <= 33 * 3, "only the bumps: {}", e.summary());
        let want = grid(32, 36, |u, v| head_at(u, v, 0.0));
        for (a, b) in points(&after(&d, &e)).iter().zip(points(&want)) {
            assert!(len(sub(*a, b)) < 0.0003, "{a:?} {b:?}");
        }
        // Bumps on the rounded ends go too, onto the nearest place.
        let d = grid(32, 36, |u, v| head_at(u, v, bump(u, v) * 0.5));
        let (e, cyl) = make_round(&d, &Points::of_faces(&d, &all(&d), &[]), RoundOptions::default(), 4).unwrap();
        assert_eq!(cyl, None);
        for q in points(&after(&d, &e)) {
            assert!(len(sub(Turned::head().nearest(q).unwrap(), q)) < 0.0003, "{q:?}");
        }
    }

    #[test]
    fn a_cylinder_as_wide_as_a_head_stays_a_cylinder() {
        let d = grid(32, 7, |u, v| on(u, v as f64 * 3.0, 13.0, [0.0; 2], bump(u, v)));
        let p = Points::of_faces(&d, &all(&d), &[]);
        assert!(make_round(&d, &p, RoundOptions::default(), 4).unwrap().1.is_some());
        // Unless the file is a head, or that is chosen.
        assert!(make_round(&d, &p, RoundOptions { is_head: true, ..Default::default() }, 4).unwrap().1.is_none());
        let o = RoundOptions { is_head: true, shape: Some(Shape::Cylinder), ..Default::default() };
        assert!(make_round(&d, &p, o, 4).unwrap().1.is_some());
    }
}
