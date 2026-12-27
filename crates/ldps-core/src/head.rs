//! The conditional lines of a minifig head (3626, 28621).
//!
//! A printed head is a head cut up into the shapes of its print. Its
//! conditional lines still belong only on the folds of the plain head: 16
//! segments round, a cylinder with a quarter torus above and below. Going by
//! the angle between faces also finds the print's own folds, which are only
//! rounding. So this goes by where the plain head has its folds.

use crate::geometry::{V3, dot, len, sub};
use crate::model::{Document, Kind, TextEdit, Vertex, format_kind};
use crate::round::Precision;
use crate::tools::{Scope, Surroundings, ToolResult, insert_point, new_vertex};
use std::f64::consts::PI;
use std::sync::LazyLock;

/// How far a face edge may be from a fold and still count as along it.
const TOL: f64 = 0.02;
/// How far a face's corners may be from the plain head and still count as on
/// it: a print drawn on the round head instead of its flat facets is up to
/// 0.25 off.
const NEAR: f64 = 0.3;
/// The shortest line worth adding.
const SHORTEST: f64 = 0.05;
const SEGMENTS: usize = 16;

/// A part or subpart of a minifig head, by its file name: 3626bp01.dat,
/// s\28621s01.dat, but not 362626.dat.
pub fn is_head_name(name: &str) -> bool {
    let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
    ["3626", "28621"].iter().any(|n| name.strip_prefix(n).is_some_and(|r| !r.starts_with(|c: char| c.is_ascii_digit())))
}

/// The file draws a printed head, going by its shape: nearly all of its own
/// faces lie on the plain head, most of them on its round part. For files not
/// named as a head yet (new, imported, or under a working name).
pub fn is_head_shape(doc: &Document) -> bool {
    // A sample is enough of a big file: this is asked while drawing the panels.
    const SAMPLE: usize = 1000;
    let faces: Vec<&[Vertex]> = doc.lines.iter().filter(|l| matches!(l.kind, Kind::Tri(_) | Kind::Quad(_))).map(|l| l.kind.vertices()).collect();
    let sample = || faces.iter().step_by(faces.len().div_ceil(SAMPLE).max(1));
    let n = sample().count();
    let mut off = 0;
    let mut round = 0;
    for f in sample() {
        if on_head_surface(f) {
            round += f.iter().any(|p| (1.0..=20.0).contains(&p.f()[1])) as usize;
        } else {
            off += 1;
            if off * 20 > n {
                return false;
            }
        }
    }
    round * 2 > n
}

static RINGS: LazyLock<[(f64, f64); 10]> = LazyLock::new(plain_rings);

/// Height and radius of the plain head's rings, from the top.
pub(crate) fn rings() -> [(f64, f64); 10] {
    *RINGS
}

fn plain_rings() -> [(f64, f64); 10] {
    std::array::from_fn(|i| {
        // A quarter torus of 4 steps at each end: 8 + 5 across, 4 high.
        let t = |k: usize| (k as f64 * PI / 8.0).sin_cos();
        if i < 5 {
            let (s, c) = t(4 - i);
            (4.0 - 4.0 * s, 8.0 + 5.0 * c)
        } else {
            let (s, c) = t(i - 5);
            (17.0 + 4.0 * s, 8.0 + 5.0 * c)
        }
    })
}

fn at(k: usize, (y, r): (f64, f64)) -> V3 {
    let (s, c) = ((k % SEGMENTS) as f64 * 2.0 * PI / SEGMENTS as f64).sin_cos();
    [r * s, y, -r * c]
}

/// The point is on the plain head: on one of its facets, or on the flat
/// ring round the stud or the neck.
fn on_head(p: V3) -> bool {
    let half = PI / SEGMENTS as f64;
    let a = p[0].atan2(-p[2]).rem_euclid(2.0 * half) - half;
    // The radius of the corners of the ring through the point.
    let r = p[0].hypot(p[2]) * a.cos() / half.cos();
    let rings = rings();
    let (first, last) = (rings[0], rings[9]);
    if r < first.1 + NEAR && ((p[1] - first.0).abs() < NEAR || (p[1] - last.0).abs() < NEAR) {
        return true;
    }
    rings.windows(2).any(|w| {
        let ((y0, r0), (y1, r1)) = (w[0], w[1]);
        let (dy, dr) = (y1 - y0, r1 - r0);
        let l = dy.hypot(dr);
        let along = ((p[1] - y0) * dy + (r - r0) * dr) / l;
        let off = ((r - r0) * dy - (p[1] - y0) * dr) / l;
        off.abs() < NEAR && along > -NEAR && along < l + NEAR
    })
}

/// A face edge that lies on the head, with the faces' other corners on it
/// too: whether it is a fold is for [`head_lines`] to say.
pub(crate) fn on_head_surface(points: &[Vertex]) -> bool {
    points.iter().all(|p| on_head(p.f()))
}

/// One fold of the plain head, and its control points.
struct Fold {
    a: V3,
    b: V3,
    c: [V3; 2],
}

fn folds() -> Vec<Fold> {
    let rings = rings();
    let mut out = vec![];
    for k in 0..SEGMENTS {
        for w in rings.windows(2) {
            out.push(Fold { a: at(k, w[0]), b: at(k, w[1]), c: [at(k + 15, w[0]), at(k + 1, w[0])] });
        }
        for (i, r) in rings.iter().enumerate() {
            // Inside the first and last ring the head is flat.
            let above = if i == 0 { [0.0, r.0, 0.0] } else { at(k, rings[i - 1]) };
            let below = if i == 9 { [0.0, r.0, 0.0] } else { at(k, rings[i + 1]) };
            out.push(Fold { a: at(k, *r), b: at(k + 1, *r), c: [above, below] });
        }
    }
    out
}

/// The part of the fold that the segment lies along, as distances from its
/// start, with which end of the segment is at each.
fn along(f: &Fold, s: [V3; 2]) -> Option<(f64, f64, bool)> {
    let d = sub(f.b, f.a);
    let l = len(d);
    let u = d.map(|x| x / l);
    let t = |p: V3| {
        let w = sub(p, f.a);
        let t = dot(w, u);
        (len(sub(w, u.map(|x| x * t))) < TOL && t > -TOL && t < l + TOL).then_some(t)
    };
    let (a, b) = (t(s[0])?, t(s[1])?);
    ((a - b).abs() > TOL).then_some(if a < b { (a, b, false) } else { (b, a, true) })
}

/// A face edge along a fold.
struct Side {
    from: f64,
    to: f64,
    /// Which of the fold's two sides the face is on.
    side: usize,
    wanted: bool,
}

/// Which of a fold's two sides a conditional line along it covers.
///
/// A line shows while both its control points are on the same side of it, so
/// it has to reach to the face on each side. The last line of a curved
/// primitive reaches only halfway: its outer control point is on the curve's
/// tangent, as the next primitive would have a line for the other half. With
/// plain faces beside the primitive that half is missing. Any other control
/// point is taken as good, also one that is somewhat off its face.
fn covered(f: &Fold, controls: [V3; 2]) -> [bool; 2] {
    let d = sub(f.b, f.a);
    // The direction away from the fold, straight across it.
    let across = |p: V3| {
        let w = sub(p, f.a);
        let t = dot(w, d) / dot(d, d);
        let w: V3 = std::array::from_fn(|k| w[k] - d[k] * t);
        let l = len(w);
        (l > 1e-6).then(|| w.map(|x| x / l))
    };
    let [Some(s0), Some(s1)] = f.c.map(across) else { return [true; 2] };
    let out: V3 = std::array::from_fn(|k| -s0[k] - s1[k]);
    let l = len(out);
    let height = |w: V3| (dot(w, out) / l).clamp(-1.0, 1.0).asin();
    // The faces are this far below the tangent.
    let drop = -height(s0);
    let mut covered = [true; 2];
    for w in controls.into_iter().filter_map(across) {
        let side = (dot(w, s1) > dot(w, s0)) as usize;
        covered[side] &= height(w).abs() > drop / 2.0;
    }
    covered
}

/// Add the conditional lines that a minifig head lacks: only those on the
/// folds of the plain head, whatever is printed on it, each as long as it
/// can be. Lines that are there already, also as edge lines or in subfiles,
/// are not repeated, unless they cover only one side of the fold (see
/// [`covered`]). A fold needs a face on both sides, at least one of them in
/// scope.
pub fn head_lines(doc: &Document, scope: Scope, around: Surroundings, p: Precision) -> ToolResult {
    let folds = folds();
    let mut sides: Vec<Vec<Side>> = folds.iter().map(|_| vec![]).collect();
    // Where a new line may end: the faces' own corners, to meet them exactly.
    let mut ends: Vec<Vec<(f64, Vertex)>> = folds.iter().map(|_| vec![]).collect();
    // The faces' corners at the plain head's, for control points that match them.
    let mut corners: Vec<Vertex> = vec![];
    let mut on_it = 0;
    {
        let mut face = |v: &[Vertex], wanted: bool| {
            if !v.iter().all(|x| on_head(x.f())) {
                return;
            }
            on_it += wanted as usize;
            corners.extend_from_slice(v);
            let n = v.len();
            let centre: V3 = std::array::from_fn(|k| v.iter().map(|x| x.f()[k]).sum::<f64>() / n as f64);
            for i in 0..n {
                let (a, b) = (v[i], v[(i + 1) % n]);
                for (j, f) in folds.iter().enumerate() {
                    let Some((from, to, turned)) = along(f, [a.f(), b.f()]) else { continue };
                    let mid: V3 = std::array::from_fn(|k| (a.f()[k] + b.f()[k]) / 2.0);
                    let toward = |c: V3| {
                        let d = sub(c, f.a);
                        dot(sub(centre, mid), d) / len(d)
                    };
                    let side = (toward(f.c[1]) > toward(f.c[0])) as usize;
                    sides[j].push(Side { from, to, side, wanted });
                    let (a, b) = if turned { (b, a) } else { (a, b) };
                    ends[j].extend([(from, a), (to, b)]);
                }
            }
        };
        for (i, l) in doc.lines.iter().enumerate() {
            let wanted = scope.is_none_or(|s| s.contains(&i));
            match &l.kind {
                Kind::Tri(v) => face(v, wanted),
                Kind::Quad(v) => face(v, wanted),
                _ => {}
            }
        }
        for t in around.faces {
            face(&t.map(|x| new_vertex(x, p.coords)), scope.is_none());
        }
    }

    let own = doc.lines.iter().filter_map(|l| match &l.kind {
        Kind::Line([a, b]) => Some(([a.f(), b.f()], None)),
        Kind::Cond([a, b, c, d]) => Some(([a.f(), b.f()], Some([c.f(), d.f()]))),
        _ => None,
    });
    let subfiles = around.lines.iter().map(|s| (*s, None)).chain(around.conds.iter().map(|&[a, b, c, d]| ([a, b], Some([c, d]))));
    // From where to where each line runs, and the sides it covers.
    let mut have: Vec<Vec<(f64, f64, [bool; 2])>> = folds.iter().map(|_| vec![]).collect();
    for (s, controls) in subfiles.chain(own) {
        for (j, f) in folds.iter().enumerate() {
            if let Some((from, to, _)) = along(f, s) {
                have[j].push((from, to, controls.map_or([true; 2], |c| covered(f, c))));
            }
        }
    }

    let mut lines = vec![];
    for (j, f) in folds.iter().enumerate() {
        if !sides[j].iter().any(|s| s.wanted) {
            continue;
        }
        let mut stops: Vec<f64> = sides[j].iter().flat_map(|s| [s.from, s.to]).collect();
        stops.extend(have[j].iter().flat_map(|h| [h.0, h.1]));
        stops.sort_by(f64::total_cmp);
        let mut runs: Vec<(f64, f64)> = vec![];
        for w in stops.windows(2) {
            let m = (w[0] + w[1]) / 2.0;
            let here = || sides[j].iter().filter(|s| s.from < m && m < s.to);
            let missing = (0..2).all(|k| here().any(|s| s.side == k))
                && here().any(|s| s.wanted)
                && (0..2).any(|k| !have[j].iter().any(|h| h.0 < m && m < h.1 && h.2[k]));
            // Gaps smaller than the tolerance are rounding, not gaps.
            match runs.last_mut() {
                Some(r) if missing && w[0] - r.1 < TOL => r.1 = w[1],
                _ if missing => runs.push((w[0], w[1])),
                _ => {}
            }
        }
        for (from, to) in runs {
            if to - from < SHORTEST {
                continue;
            }
            let near = |t: f64| {
                let best = ends[j].iter().min_by(|x, y| (x.0 - t).abs().total_cmp(&(y.0 - t).abs()));
                best.filter(|e| (e.0 - t).abs() < TOL).map(|e| e.1)
            };
            let l = len(sub(f.b, f.a));
            let point = |t: f64| near(t).unwrap_or_else(|| new_vertex(std::array::from_fn(|k| f.a[k] + (f.b[k] - f.a[k]) * t / l), p.coords));
            let [c, d] = f.c.map(|c| {
                let at = corners.iter().map(|v| (len(sub(v.f(), c)), v)).min_by(|x, y| x.0.total_cmp(&y.0));
                at.filter(|x| x.0 < TOL).map_or_else(|| new_vertex(c, p.coords), |x| *x.1)
            });
            lines.push(format_kind("24", &Kind::Cond([point(from), point(to), c, d])));
        }
    }
    let summary = if on_it == 0 {
        "Head lines: no faces on a minifig head's surface here (its top is at the origin)".into()
    } else if lines.is_empty() {
        "Head lines: none missing".into()
    } else {
        format!("Head lines: {} conditional line(s) added", lines.len())
    };
    let edits = if lines.is_empty() { vec![] } else { vec![TextEdit { line: insert_point(doc, scope), remove: 0, insert: lines }] };
    ToolResult { edits, summary }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::{EdgerOptions, edger};

    /// The plain head's faces between two rings, over a few segments. With
    /// `print`, each is cut across, off its plane by the rounding.
    fn patch(rows: std::ops::Range<usize>, cols: std::ops::Range<usize>, print: bool) -> String {
        let r = rings();
        let f = |v: &[V3]| {
            let c: Vec<String> = v.iter().flatten().map(|x| format!("{x:.3}")).collect();
            format!("{} 16 {}\n", v.len(), c.join(" "))
        };
        let mut out = String::new();
        for i in rows {
            for k in cols.clone() {
                let q = [at(k, r[i]), at(k + 1, r[i]), at(k + 1, r[i + 1]), at(k, r[i + 1])];
                if print {
                    let m = |a: V3, b: V3| std::array::from_fn(|n| (a[n] + b[n]) / 2.0);
                    let (l, mut c, e) = (m(q[0], q[3]), m(q[0], q[2]), m(q[1], q[2]));
                    c = [c[0] * 1.01, c[1], c[2] * 1.01];
                    out += &f(&[q[0], q[1], c]);
                    out += &f(&[q[1], e, c]);
                    out += &f(&[e, q[2], c]);
                    out += &f(&[q[2], q[3], c]);
                    out += &f(&[q[3], l, c]);
                    out += &f(&[l, q[0], c]);
                } else {
                    out += &f(&q);
                }
            }
        }
        out
    }

    fn conds(text: &str) -> Vec<&str> {
        text.lines().filter(|l| l.starts_with("5 ")).collect()
    }

    fn run(text: &str, around: Surroundings) -> String {
        let mut d = Document::parse(text);
        let r = head_lines(&d, None, around, Precision::default());
        d.apply(&r.edits);
        d.to_text()
    }

    #[test]
    fn names() {
        for n in ["3626bp01.dat", "3626.dat", "28621p0e.dat", "s\\3626cp01s01.dat", "parts/3626b.dat", "3626-4t.dat"] {
            assert!(is_head_name(n), "{n}");
        }
        for n in ["362626.dat", "973.dat", "untitled.dat", "286210.dat", "x3626.dat"] {
            assert!(!is_head_name(n), "{n}");
        }
    }

    #[test]
    fn a_head_by_its_shape() {
        let is = |t: &str| is_head_shape(&Document::parse(t));
        assert!(is(&patch(4..5, 0..3, true)) && is(&patch(0..9, 0..16, false)));
        // One stray face in many is no matter; a quarter of them is.
        let stray = "3 16 0 0 0 100 0 0 0 0 100\n";
        assert!(is(&(patch(0..9, 0..16, false) + stray)));
        assert!(!is(&(patch(4..5, 0..3, false) + stray)));
        // Nothing, a flat print at the height of the head's top, a box.
        assert!(!is("") && !is("1 16 0 0 0 1 0 0 0 1 0 0 0 1 3626.dat\n"));
        assert!(!is("4 16 -5 0 -5 5 0 -5 5 0 5 -5 0 5\n"));
        assert!(!is("4 16 -13 4 -13 13 4 -13 13 17 -13 -13 17 -13\n4 16 -13 4 13 13 4 13 13 17 13 -13 17 13\n"));
    }

    #[test]
    fn only_the_heads_own_folds() {
        // 2 rows by 3 segments: 2 folds up in each row, 3 along the ring.
        for print in [false, true] {
            let text = patch(3..5, 0..3, print);
            let out = run(&text, Surroundings::default());
            assert_eq!(conds(&out).len(), 7, "{out}");
            // Whole lines, though the print has corners halfway.
            assert_eq!(run(&out, Surroundings::default()), out);
        }
        let text = patch(4..5, 0..2, true);
        let out = run(&text, Surroundings::default());
        let l: Vec<f64> = conds(&out)[0].split(' ').skip(2).map(|x| x.parse().unwrap()).collect();
        assert_eq!((l[1] - l[4]).abs(), 13.0, "{out}");
    }

    #[test]
    fn keeps_what_is_there() {
        let text = patch(4..5, 0..2, false);
        let [a, b] = [at(1, rings()[4]), at(1, rings()[5])];
        // An edge line in a subfile covers it all, or half of it.
        assert!(conds(&run(&text, Surroundings { lines: &[[a, b]], conds: &[], faces: &[], owners: &[] })).is_empty());
        let half = [a[0], 10.0, a[2]];
        let out = run(&text, Surroundings { lines: &[[a, half]], conds: &[], faces: &[], owners: &[] });
        assert_eq!(conds(&out).len(), 1);
        assert!(conds(&out)[0].contains(" 10 ") && conds(&out)[0].contains(" 17 "), "{out}");
    }

    #[test]
    fn a_primitives_last_line_covers_one_side() {
        // Issue 11: plain faces beside a 1-8cyli, whose own last line has a
        // control point on the tangent, (.4142, 1) for the corner at 45.
        let r = rings();
        let [a, b] = [at(2, r[4]), at(2, r[5])];
        let t = 0.4142 * 13.0;
        let [left, right] = [[t, r[4].0, -13.0], [13.0, r[4].0, -t]];
        let text = patch(4..5, 1..3, false);
        let count = |conds: &[[V3; 4]]| {
            let out = run(&text, Surroundings { conds, ..Default::default() });
            assert_eq!(run(&out, Surroundings { conds, ..Default::default() }), out, "a second run adds nothing");
            self::conds(&out).len()
        };
        let (from_left, from_right) = ([a, b, at(1, r[4]), right], [a, b, at(3, r[4]), left]);
        assert_eq!(count(&[from_left]), 1);
        assert_eq!(count(&[from_right]), 1);
        // Two primitives side by side cover it together, a full line alone.
        assert_eq!(count(&[from_left, from_right]), 0);
        assert_eq!(count(&[[b, a, at(3, r[4]), at(1, r[4])]]), 0);
    }

    #[test]
    fn a_subfile_is_a_neighbour_and_scope_limits() {
        let text = patch(4..5, 0..1, false);
        assert!(conds(&run(&text, Surroundings::default())).is_empty());
        let r = rings();
        let tri = [at(1, r[4]), at(2, r[4]), at(1, r[5])];
        assert_eq!(conds(&run(&text, Surroundings { lines: &[], conds: &[], faces: &[tri], owners: &[] })).len(), 1);
        let d = Document::parse(&patch(4..5, 0..4, false));
        let r = head_lines(&d, Some(&[0].into()), Surroundings::default(), Precision::default());
        assert_eq!(r.edits[0].insert.len(), 1);
    }

    #[test]
    fn edger_on_a_head() {
        let text = patch(4..5, 0..3, true);
        let d = Document::parse(&text);
        let count = |head| {
            let o = EdgerOptions { head, boundary: false, flat_deg: 0.01, ..Default::default() };
            edger(&d, None, Surroundings::default(), o, Precision::default()).edits.iter().map(|e| e.insert.len()).sum::<usize>()
        };
        assert!(count(false) > 2);
        assert_eq!(count(true), 2);
    }

    #[test]
    fn just_below_the_flat_top_is_on_the_head() {
        let [a, b] = [at(3, rings()[0]), at(3, rings()[1])];
        for t in [0.0, 0.05, 0.5, 1.0] {
            assert!(on_head(std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t)), "{t}");
        }
        assert!(on_head([0.0, 0.0, -6.0]) && !on_head([0.0, 0.0, -11.0]) && !on_head([0.0, 10.0, -12.0]));
    }

    #[test]
    fn other_parts_are_left_alone() {
        let t = "3 16 0 0 0 100 0 0 0 0 100\n3 16 100 0 0 0 10 -100 0 0 0\n";
        assert_eq!(run(t, Surroundings::default()), t);
    }
}
