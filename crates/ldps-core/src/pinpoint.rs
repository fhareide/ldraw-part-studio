//! Where exactly a problem is and what to do about it, for the editor to point
//! at: the outlines of the lines it is about, the spot that is wrong, and a
//! sentence of advice.

use crate::check::{CheckConfig, Issue};
use crate::geometry::{V3, corner_angle, cross, dot, quad_shape, sub, QuadShape};
use crate::model::{Document, Kind, Line, Vertex};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pinpoint {
    /// What the line draws, as outlines (closed for a face).
    pub line: Vec<[V3; 2]>,
    /// The same for the other line, if there is one.
    pub other: Vec<[V3; 2]>,
    /// The part of a face that is wrong: the area drawn twice.
    pub area: Vec<V3>,
    /// The points that are wrong.
    pub points: Vec<V3>,
    /// Lines that show it: where to split a face.
    pub cuts: Vec<[V3; 2]>,
    /// The way the face looks (its winding), if it is one.
    pub normal: Option<V3>,
    pub advice: String,
}

impl Pinpoint {
    /// The points to look at: what is wrong, or else the whole line.
    pub fn spot(&self) -> Vec<V3> {
        if !self.area.is_empty() {
            self.area.clone()
        } else if !self.points.is_empty() {
            self.points.clone()
        } else {
            self.line.iter().flatten().copied().collect()
        }
    }
}

/// The corners of a line that draws, also of texmap geometry (`0 !:`).
fn corners(doc: &Document, line: usize) -> Vec<Vertex> {
    let Some(l) = doc.lines.get(line) else { return vec![] };
    match l.kind.meta() {
        Some(("!:", rest)) => Line::parse(rest).kind.vertices().to_vec(),
        _ => l.kind.vertices().to_vec(),
    }
}

fn outline(k: &Kind, v: &[V3]) -> Vec<[V3; 2]> {
    match (k, v.len()) {
        // The line itself, and to its control points.
        (Kind::Cond(_), 4) => vec![[v[0], v[1]]],
        (_, 0 | 1) => vec![],
        (_, 2) => vec![[v[0], v[1]]],
        (_, n) => (0..n).map(|i| [v[i], v[(i + 1) % n]]).collect(),
    }
}

/// The unit normal from the diagonals, the way the winding faces.
fn normal(p: &[V3]) -> Option<V3> {
    if p.len() < 3 {
        return None;
    }
    let n = cross(sub(p[2], p[0]), sub(*p.get(3).unwrap_or(&p[0]), p[1]));
    let l = dot(n, n).sqrt();
    (l > 1e-12).then(|| n.map(|x| x / l))
}

/// The part of the convex polygon `p` inside the convex polygon `q`, seen
/// along the normal of `q`.
fn common(p: &[V3], q: &[V3]) -> Vec<V3> {
    let Some(n) = normal(q) else { return vec![] };
    let mut out = p.to_vec();
    for i in 0..q.len() {
        let inward = cross(n, sub(q[(i + 1) % q.len()], q[i]));
        let side = |x: V3| dot(sub(x, q[i]), inward);
        let from = std::mem::take(&mut out);
        for (k, &a) in from.iter().enumerate() {
            let b = from[(k + 1) % from.len()];
            let (da, db) = (side(a), side(b));
            if da >= 0.0 {
                out.push(a);
            }
            if (da >= 0.0) != (db >= 0.0) {
                let t = da / (da - db);
                out.push([0, 1, 2].map(|j| a[j] + (b[j] - a[j]) * t));
            }
        }
    }
    out
}

/// How wide a flat convex polygon is where it is narrowest.
fn width(p: &[V3]) -> f64 {
    let far = |a: V3, b: V3| {
        let d = sub(b, a);
        let l = dot(d, d).sqrt();
        (l > 1e-9).then(|| p.iter().map(|x| dot(cross(sub(*x, a), d), cross(sub(*x, a), d)).sqrt() / l).fold(0.0, f64::max))
    };
    (0..p.len()).filter_map(|i| far(p[i], p[(i + 1) % p.len()])).fold(f64::INFINITY, f64::min)
}

/// Corners that are the same as another one.
fn repeated(v: &[Vertex]) -> Vec<V3> {
    let mut out: Vec<V3> = vec![];
    for (i, a) in v.iter().enumerate() {
        if v[..i].contains(a) && !out.contains(&a.f()) {
            out.push(a.f());
        }
    }
    out
}

pub fn pinpoint(doc: &Document, issue: &Issue, cfg: &CheckConfig) -> Pinpoint {
    let mut out = Pinpoint { points: issue.at.clone(), ..Default::default() };
    let Some(line) = issue.line else { return out };
    let kind_of = |l: usize| doc.lines.get(l).map(|x| x.kind.clone()).unwrap_or(Kind::Empty);
    let kind = kind_of(line);
    let vs = corners(doc, line);
    let v: Vec<V3> = vs.iter().map(|x| x.f()).collect();
    out.line = outline(&kind, &v);
    out.normal = if matches!(kind, Kind::Cond(_)) { None } else { normal(&v) };
    let other: Vec<V3> = issue.other.map(|o| corners(doc, o).iter().map(|x| x.f()).collect()).unwrap_or_default();
    if let Some(o) = issue.other {
        out.other = outline(&kind_of(o), &other);
    }
    let split = "Split it into two triangles along the red line.";
    let n = v.len();
    out.advice = match issue.code {
        "overlap" => {
            out.area = common(&v, &other);
            let w = if out.area.len() > 2 { width(&out.area) } else { f64::INFINITY };
            if w < 0.1 {
                format!(
                    "The red part is drawn by both faces. It is only {} LDU wide, so a corner is probably a little off: move it onto the other face's edge, or delete the face that is not needed.",
                    short(w)
                )
            } else {
                "The red part is drawn by both faces. Delete the one that is not needed, or move their corners so they only share an edge.".into()
            }
        }
        "duplicate" => "Both lines draw the same thing. Delete one of them.".into(),
        "identical-vertices" => {
            out.points = repeated(&vs);
            "Two of its corners are in the same place (red). Move one of them, or use the fix.".into()
        }
        "cond-controls-identical" if n == 4 => {
            out.points = vec![v[2]];
            "Both control points are at the red one. Move one of them to the other side's face.".into()
        }
        "invisible-condline" if n == 4 => {
            out.points = v[2..].to_vec();
            out.cuts = vec![[v[0], v[2]], [v[0], v[3]]];
            "The faces on its two sides (red points) lie in one plane, so it never shows. Delete it.".into()
        }
        "collinear" => match kind {
            Kind::Cond(_) => {
                out.points = v[2..].to_vec();
                "A control point (red) is on the line itself. Move it to a corner of the face beside the line.".into()
            }
            _ if n == 3 => {
                // The corner between the other two.
                let mid = (0..3).max_by(|&a, &b| corner_angle(&v, a).total_cmp(&corner_angle(&v, b)));
                out.points = mid.map(|k| v[k]).into_iter().collect();
                "Its three corners are in one line, so it has no area. Delete it, or move the red corner.".into()
            }
            _ if n == 4 => {
                let bad = (0..4).find(|&k| {
                    let a = corner_angle(&v, k);
                    a > 180.0 - cfg.collinear_deg || a < cfg.collinear_deg
                });
                out.points = bad.map(|k| v[k]).into_iter().collect();
                "The red corner is in line with the ones beside it. Leave it out, or move it.".into()
            }
            _ => String::new(),
        },
        "concave" if n == 4 => {
            if let QuadShape::Concave(k) = quad_shape([v[0], v[1], v[2], v[3]]) {
                out.points = vec![v[k]];
                out.cuts = vec![[v[k], v[(k + 2) % 4]]];
            }
            format!("The red corner points inwards. {split}")
        }
        "bowtie" => "Its corners are in the wrong order, so its edges cross. Put them in order round the face.".into(),
        "not-coplanar" if n == 4 => {
            out.cuts = vec![[v[0], v[2]]];
            format!("Its four corners are not in one plane. {split} Or move a corner into the plane of the others.")
        }
        "t-junction" => "The red points lie just off an edge of this face, which can show as a gap. Split the face there, or move them onto the edge.".into(),
        _ => String::new(),
    };
    out
}

fn short(w: f64) -> String {
    let s = format!("{w:.3}");
    if s == "0.000" { "less than 0.001".into() } else { s }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::{Context, check};

    fn of(body: &str, code: &str) -> Pinpoint {
        let doc = Document::parse(body);
        let cfg = CheckConfig::default();
        let all = check(&doc, &Context::default(), &cfg);
        pinpoint(&doc, all.iter().find(|i| i.code == code).unwrap_or_else(|| panic!("{code}: {all:?}")), &cfg)
    }

    #[test]
    fn an_overlap_shows_the_part_drawn_twice() {
        let p = of("4 16 0 0 0 10 0 0 10 0 10 0 0 10\n4 16 6 0 2 16 0 2 16 0 8 6 0 8\n", "overlap");
        assert_eq!((p.line.len(), p.other.len(), p.area.len()), (4, 4, 4));
        for c in [[6.0, 0.0, 2.0], [10.0, 0.0, 2.0], [10.0, 0.0, 8.0], [6.0, 0.0, 8.0]] {
            assert!(p.area.iter().any(|a| dot(sub(*a, c), sub(*a, c)) < 1e-18), "{c:?} in {:?}", p.area);
        }
        assert!(p.advice.contains("Delete the one"));
        assert_eq!(p.spot(), p.area);
        // Also with the other face wound the other way.
        let p = of("4 16 0 0 10 10 0 10 10 0 0 0 0 0\n4 16 6 0 2 16 0 2 16 0 8 6 0 8\n", "overlap");
        assert_eq!(p.area.len(), 4);
        // A sliver: a corner a little off.
        let p = of("4 16 0 0 0 10 0 0 10 0 10 0 0 10\n4 16 9.97 0 0 16 0 0 16 0 10 9.97 0 10\n", "overlap");
        assert!(p.advice.contains("0.030 LDU wide"), "{}", p.advice);
    }

    #[test]
    fn a_bad_corner_is_pointed_out() {
        assert_eq!(of("3 16 0 0 0 10 0 0 4 0 0\n", "collinear").points, [[4.0, 0.0, 0.0]]);
        assert_eq!(of("3 16 0 0 0 10 0 0 10 0 0\n", "identical-vertices").points, [[10.0, 0.0, 0.0]]);
        let p = of("4 16 0 0 0 10 0 0 2 0 2 0 0 10\n", "concave");
        assert_eq!((p.points, p.cuts), (vec![[2.0, 0.0, 2.0]], vec![[[2.0, 0.0, 2.0], [0.0, 0.0, 0.0]]]));
        let p = of("4 16 0 0 0 10 0 0 10 3 10 0 0 10\n", "not-coplanar");
        assert!(p.points.is_empty() && p.cuts.len() == 1 && p.normal.is_some());
        let p = of("2 24 0 0 0 1 0 0\n2 24 0 0 0 1 0 0\n", "duplicate");
        assert_eq!((p.line.len(), p.other.len()), (1, 1));
        // Nothing to point at.
        let p = pinpoint(&Document::parse(""), &Issue { line: None, severity: crate::Severity::Error, code: "x", message: String::new(), fix: None, other: None, at: vec![] }, &CheckConfig::default());
        assert_eq!(p, Pinpoint::default());
    }
}
