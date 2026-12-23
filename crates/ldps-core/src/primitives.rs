//! Choosing and placing LDraw circular primitives.
//!
//! Circular primitives are unit-sized: radius 1 in the x-z plane, centred on
//! the origin, starting at +x and sweeping towards +z. Cylinders run from
//! y = 0 to y = 1. Rings (`ringN`) and cones (`conN`) span radius N to N + 1;
//! a cone's outer edge is at y = 0 and its inner edge at y = 1. A fraction
//! prefix (`1-4`, `3-16`, `7-48`) says how much of the circle is drawn.
//! Standard primitives have 16 segments (fractions in 16ths), hi-res ones in
//! `48/` have 48 (fractions in 48ths), low-res ones in `8/` have 8.
//! (LDraw wiki, Primitives Reference; ldraw.org article 512.)
//!
//! [`suggest`] turns a shape (what, where, how big, how much of a circle) into
//! the type 1 lines that draw it, with the right file names. When no single
//! primitive fits (a ring whose radii have no matching `ringN`, or a fraction
//! that does not exist) it splits the shape into pieces that do exist.

use crate::decimal::Dec;
use crate::round::Precision;

/// How many segments a full circle has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolution {
    /// `8/`: 8 segments.
    Low,
    /// 16 segments, in `p/` itself.
    Standard,
    /// `48/`: 48 segments, for large circles and angles that are not 22.5°.
    High,
}

impl Resolution {
    pub fn segments(self) -> u32 {
        match self {
            Resolution::Low => 8,
            Resolution::Standard => 16,
            Resolution::High => 48,
        }
    }

    pub fn folder(self) -> &'static str {
        match self {
            Resolution::Low => "8/",
            Resolution::Standard => "",
            Resolution::High => "48/",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Resolution::Low => "Low (8)",
            Resolution::Standard => "Standard (16)",
            Resolution::High => "Hi-res (48)",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    /// `edge`: the circle line itself (type 2 lines).
    Edge,
    /// `disc`: a filled sector.
    Disc,
    /// `ndis`: fills from the circle out to its bounding square.
    NegDisc,
    /// `chrd`: the area between the arc and its chord.
    Chord,
    /// `cyli`: a cylinder wall with conditional lines (the usual one).
    Cylinder,
    /// `cylo`: a cylinder wall with edge lines on both ends.
    CylinderOpen,
    /// `cylc`: a cylinder with a closed top.
    CylinderClosed,
    /// `ringN`: a flat ring from radius N to N + 1.
    Ring,
    /// `conN`: a cone wall from radius N + 1 (at y = 0) to N (at y = 1).
    Cone,
    /// `sphe`: a dome (the half of a sphere on the axis side), in quarters
    /// round the axis: `1-8sphe` is one octant, `4-8sphe` the whole dome.
    Sphere,
}

impl Family {
    pub const ALL: [Family; 10] = [
        Family::Edge,
        Family::Disc,
        Family::NegDisc,
        Family::Chord,
        Family::Ring,
        Family::Cylinder,
        Family::CylinderOpen,
        Family::CylinderClosed,
        Family::Cone,
        Family::Sphere,
    ];

    pub fn suffix(self) -> &'static str {
        match self {
            Family::Edge => "edge",
            Family::Disc => "disc",
            Family::NegDisc => "ndis",
            Family::Chord => "chrd",
            Family::Cylinder => "cyli",
            Family::CylinderOpen => "cylo",
            Family::CylinderClosed => "cylc",
            Family::Ring => "ring",
            Family::Cone => "con",
            Family::Sphere => "sphe",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Family::Edge => "Circle (edge)",
            Family::Disc => "Disc",
            Family::NegDisc => "Negative disc",
            Family::Chord => "Chord",
            Family::Cylinder => "Cylinder",
            Family::CylinderOpen => "Cylinder, open",
            Family::CylinderClosed => "Cylinder, closed",
            Family::Ring => "Ring",
            Family::Cone => "Cone",
            Family::Sphere => "Sphere",
        }
    }

    /// Has a height (along the axis).
    pub fn has_height(self) -> bool {
        matches!(self, Family::Cylinder | Family::CylinderOpen | Family::CylinderClosed | Family::Cone)
    }

    /// Has an inner radius as well as an outer one.
    pub fn has_inner(self) -> bool {
        matches!(self, Family::Ring | Family::Cone)
    }
}

/// A shape to draw with primitives.
#[derive(Clone, Debug)]
pub struct Shape {
    pub family: Family,
    /// None: the lowest resolution the angles allow.
    pub resolution: Option<Resolution>,
    pub centre: [f64; 3],
    /// Unit vector: the way cylinders and cones extend, the normal of flat ones.
    pub axis: [f64; 3],
    /// Unit vector square to `axis`: where 0° is.
    pub start_dir: [f64; 3],
    /// Where the arc starts, in degrees from `start_dir`, turning the way the arc sweeps (see [`frame`]).
    pub start_deg: f64,
    /// How much of the circle, in degrees.
    pub sweep_deg: f64,
    pub outer: f64,
    /// Rings and cones only; 0 for a full disc or cone.
    pub inner: f64,
    /// Cylinders and cones only.
    pub height: f64,
}

/// One type 1 line of a suggestion.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub file: String,
    pub pos: [f64; 3],
    /// Row-major 3x3.
    pub matrix: [f64; 9],
}

impl Placed {
    pub fn line(&self, colour: &str, p: Precision) -> String {
        let n = |v: f64, places: u32| Dec::from_f64(v, places).unwrap_or(Dec::ZERO).to_string();
        let pos: Vec<String> = self.pos.iter().map(|&v| n(v, p.coords)).collect();
        let m: Vec<String> = self.matrix.iter().map(|&v| n(v, p.matrix)).collect();
        format!("1 {colour} {} {} {}", pos.join(" "), m.join(" "), self.file)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Suggestion {
    pub lines: Vec<Placed>,
    /// Things the author should know (a split, a rotation that is not a right angle, ...).
    pub notes: Vec<String>,
}

type V3 = [f64; 3];

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn scale(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// The primitive's x, y and z axes in the part for an arc starting at
/// `start_deg`: x points at the start, y along the axis, z = x × y, so the
/// sweep (from +x towards +z) runs from `start_dir` towards `start_dir × axis`.
pub fn frame(axis: V3, start_dir: V3, start_deg: f64) -> (V3, V3, V3) {
    let v = cross(start_dir, axis);
    let (s, c) = start_deg.to_radians().sin_cos();
    let x = add(scale(start_dir, c), scale(v, s));
    (x, axis, cross(x, axis))
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// The LDraw fraction prefix for `n` segments out of `of`: halves are written
/// `2-4` and a whole circle `4-4`.
pub fn fraction_name(n: u32, of: u32) -> String {
    let g = gcd(n, of);
    let (n, d) = (n / g, of / g);
    match d {
        1 => "4-4".into(),
        2 => "2-4".into(),
        _ => format!("{n}-{d}"),
    }
}

/// `angle` as a whole number of segments of a `segments`-gon, if it is one.
fn steps(angle: f64, segments: u32) -> Option<u32> {
    let step = 360.0 / segments as f64;
    let k = angle / step;
    ((k - k.round()).abs() < 1e-6 && k.round() >= 0.0).then_some(k.round() as u32)
}

fn file(res: Resolution, n: u32, family: Family, param: &str) -> String {
    format!("{}{}{}{}.dat", res.folder(), fraction_name(n, res.segments()), family.suffix(), param)
}

/// Split `n` segments into pieces that exist, largest first.
fn split_sweep(n: u32, res: Resolution, family: Family, param: &str, has: &impl Fn(&str) -> bool) -> Option<Vec<u32>> {
    let mut left = n;
    let mut out = vec![];
    while left > 0 {
        let k = (1..=left).rev().find(|&k| has(&file(res, k, family, param)))?;
        out.push(k);
        left -= k;
    }
    Some(out)
}

/// For rings and cones: split inner..outer into bands a..b that each have a
/// primitive (a / (b - a) is a whole number with a file), fewest bands first.
fn split_band(inner: f64, outer: f64, has_k: &impl Fn(u32) -> bool) -> Option<Vec<(f64, f64, u32)>> {
    let whole = |a: f64, b: f64| -> Option<u32> {
        let k = a / (b - a);
        let r = k.round();
        ((k - r).abs() < 1e-6 && r >= 1.0 && has_k(r as u32)).then_some(r as u32)
    };
    // Breadth first: a band from a ends at a·(k + 1)/k for a primitive k.
    let ks: Vec<u32> = (1..=200).filter(|&k| has_k(k)).collect();
    let mut level: Vec<Vec<(f64, f64, u32)>> = vec![vec![]];
    for _ in 0..4 {
        let mut next = vec![];
        for path in &level {
            let a = path.last().map_or(inner, |p| p.1);
            if let Some(k) = whole(a, outer) {
                let mut done = path.clone();
                done.push((a, outer, k));
                return Some(done);
            }
            for &k in &ks {
                let b = a * (k as f64 + 1.0) / k as f64;
                // Band edges must be numbers a part file can hold (4 decimals).
                let round = ((b * 1e4).round() - b * 1e4).abs() < 1e-6;
                if b < outer - 1e-9 && round {
                    let mut p = path.clone();
                    p.push((a, b, k));
                    next.push(p);
                }
            }
        }
        // Keep the search small: the paths that got furthest.
        next.sort_by(|x, y| y.last().unwrap().1.partial_cmp(&x.last().unwrap().1).unwrap());
        next.truncate(400);
        level = next;
    }
    None
}

/// The type 1 lines that draw `s`; `has` says whether a library file exists
/// (`"48/1-4cyli.dat"`).
pub fn suggest(s: &Shape, has: impl Fn(&str) -> bool) -> Result<Suggestion, String> {
    let mut notes = vec![];
    if s.outer <= 0.0 {
        return Err("The outer radius must be more than 0".into());
    }
    if s.family.has_inner() && !(0.0..s.outer).contains(&s.inner) {
        return Err("The inner radius must be at least 0 and less than the outer radius".into());
    }
    if s.family.has_height() && s.height == 0.0 {
        return Err("The height must not be 0".into());
    }
    if !(0.0..=360.0).contains(&s.sweep_deg) || s.sweep_deg == 0.0 {
        return Err("The arc must be more than 0° and at most 360°".into());
    }
    if s.family == Family::Sphere {
        return sphere(s, &has);
    }
    if s.family == Family::Chord && s.sweep_deg > 180.0 {
        return Err("A chord covers at most half a circle; use a disc".into());
    }
    // The resolution: whatever was asked, or the lowest the angles allow.
    let res = match s.resolution {
        Some(r) => r,
        None if steps(s.sweep_deg, 16).is_some() && steps(s.start_deg.rem_euclid(360.0), 16).is_some() => Resolution::Standard,
        None if steps(s.sweep_deg, 48).is_some() && steps(s.start_deg.rem_euclid(360.0), 48).is_some() => {
            notes.push("Uses hi-res (48) primitives: the angles are not multiples of 22.5°".into());
            Resolution::High
        }
        None => return Err("Angles must be multiples of 22.5° (or of 7.5° with hi-res primitives)".into()),
    };
    let seg = res.segments();
    let step = 360.0 / seg as f64;
    let Some(n) = steps(s.sweep_deg, seg) else {
        return Err(format!("With {} segments the arc must be a multiple of {step}°", seg));
    };
    if steps(s.start_deg.rem_euclid(90.0), seg).is_none() {
        return Err(format!("With {} segments the start must be a multiple of {step}°", seg));
    }
    if s.start_deg.rem_euclid(90.0).abs() > 1e-9 {
        notes.push("The start is not a multiple of 90°: LDraw prefers an existing fraction to a rotated one".into());
    }

    // Bands across the radius: (inner, outer, ring/cone number); one band of
    // the whole radius for everything else.
    let bands: Vec<(f64, f64, Option<u32>)> = match s.family {
        Family::Ring | Family::Cone if s.inner > 0.0 => {
            // A ring or cone number only counts if this arc can be made with it.
            let has_k = |k: u32| split_sweep(n, res, s.family, &k.to_string(), &has).is_some();
            let split = split_band(s.inner, s.outer, &has_k).ok_or_else(|| {
                format!(
                    "No {} primitives fit radius {} to {} (each piece needs inner / width to be a whole number with a file)",
                    s.family.suffix(),
                    s.inner,
                    s.outer
                )
            })?;
            if split.len() > 1 {
                let names: Vec<String> = split.iter().map(|b| format!("{}{} ({}–{})", s.family.suffix(), b.2, b.0, b.1)).collect();
                notes.push(format!("No single {} fits: split into {}", s.family.suffix(), names.join(", ")));
            }
            split.into_iter().map(|(a, b, k)| (a, b, Some(k))).collect()
        }
        // A ring from 0 is a disc; a cone from 0 is con0.
        Family::Ring => vec![(0.0, s.outer, None)],
        Family::Cone => vec![(0.0, s.outer, Some(0))],
        _ => vec![(0.0, s.outer, None)],
    };
    let family_for = |band: &(f64, f64, Option<u32>)| match (s.family, band.2) {
        (Family::Ring, None) => (Family::Disc, String::new()),
        (f, Some(k)) => (f, k.to_string()),
        (f, None) => (f, String::new()),
    };
    if s.family == Family::Ring && s.inner == 0.0 {
        notes.push("A ring from radius 0 is a disc".into());
    }

    let mut lines = vec![];
    for band in &bands {
        let (family, param) = family_for(band);
        let pieces = split_sweep(n, res, family, &param, &has)
            .ok_or_else(|| format!("There is no {} primitive for this arc ({})", family.suffix(), file(res, n, family, &param)))?;
        if pieces.len() > 1 && lines.is_empty() {
            let names: Vec<String> = pieces.iter().map(|&k| fraction_name(k, seg)).collect();
            notes.push(format!("No {} for the whole arc: made of {}", fraction_name(n, seg), names.join(" + ")));
        }
        let (a, b, _) = *band;
        let width = b - a;
        let mut at = 0u32;
        for k in pieces {
            let (x, y, z) = frame(s.axis, s.start_dir, s.start_deg + at as f64 * step);
            at += k;
            let (r, h, offset) = match (s.family, band.2) {
                // A cone band: its outer edge sits where the whole cone has that radius.
                (Family::Cone, _) => {
                    let total = s.outer - s.inner;
                    (width, s.height * width / total, s.height * (s.outer - b) / total)
                }
                (Family::Ring, Some(_)) => (width, 1.0, 0.0),
                _ if family.has_height() => (b, s.height, 0.0),
                _ => (b, 1.0, 0.0),
            };
            let (sx, sy, sz) = (scale(x, r), scale(y, h), scale(z, r));
            lines.push(Placed {
                file: file(res, k, family, &param),
                pos: add(s.centre, scale(s.axis, offset)),
                matrix: [sx[0], sy[0], sz[0], sx[1], sy[1], sz[1], sx[2], sy[2], sz[2]],
            });
        }
    }
    Ok(Suggestion { lines, notes })
}

/// Spheres come in octants: `k-8sphe` is k quarter turns of the dome on the
/// +y side (1, 2 or 4), and `8-8sphe` is the whole sphere.
fn sphere(s: &Shape, has: &impl Fn(&str) -> bool) -> Result<Suggestion, String> {
    let res = s.resolution.unwrap_or(Resolution::Standard);
    let quarter = |a: f64| steps(a.rem_euclid(360.0), 4);
    let (Some(n), Some(_)) = (steps(s.sweep_deg, 4), quarter(s.start_deg)) else {
        return Err("Sphere pieces are octants: the arc and start must be multiples of 90°".into());
    };
    let name = |k: u32| format!("{}{k}-8sphe.dat", res.folder());
    let mut notes =
        vec!["A sphere primitive is a dome on the axis side; add a second with the axis flipped for the other half".to_string()];
    let mut left = n;
    let mut pieces = vec![];
    while left > 0 {
        let k = [4, 2, 1].into_iter().find(|&k| k <= left && has(&name(k))).ok_or_else(|| format!("There is no {}", name(1)))?;
        pieces.push(k);
        left -= k;
    }
    if pieces.len() > 1 {
        notes.push(format!("Made of {}", pieces.iter().map(|k| format!("{k}-8sphe")).collect::<Vec<_>>().join(" + ")));
    }
    let mut lines = vec![];
    let mut at = 0u32;
    for k in pieces {
        let (x, y, z) = frame(s.axis, s.start_dir, s.start_deg + at as f64 * 90.0);
        at += k;
        let (sx, sy, sz) = (scale(x, s.outer), scale(y, s.outer), scale(z, s.outer));
        lines.push(Placed { file: name(k), pos: s.centre, matrix: [sx[0], sy[0], sz[0], sx[1], sy[1], sz[1], sx[2], sy[2], sz[2]] });
    }
    Ok(Suggestion { lines, notes })
}

// ---------------------------------------------------------------- primgen

/// Families [`generate`] can write.
pub const GENERATED: [Family; 7] =
    [Family::Edge, Family::Disc, Family::NegDisc, Family::Chord, Family::Cylinder, Family::Ring, Family::Cone];

/// Write a primitive file: `n` of `res`'s segments of `family`, with ring or
/// cone number `k`. Returns the library name (`48\3-16cyli.dat`) and the
/// text, laid out like the official primitives: 4 decimals, conditional lines
/// on cylinders and cones with tangent controls at open ends, and a header.
pub fn generate(family: Family, n: u32, res: Resolution, k: u32, author: &str, license: &str) -> Result<(String, String), String> {
    let seg = res.segments();
    if n == 0 || n > seg {
        return Err(format!("The arc must be 1 to {seg} segments"));
    }
    if !GENERATED.contains(&family) {
        return Err(format!("{} files are not generated yet", family.label()));
    }
    if family == Family::Chord && n * 2 > seg {
        return Err("A chord covers at most half a circle".into());
    }
    let param = if family.has_inner() { k.to_string() } else { String::new() };
    let file = format!("{}{}{}.dat", fraction_name(n, seg), family.suffix(), param);
    let name = format!("{}{}", res.folder().replace('/', "\\"), file);
    let full = n == seg;
    let ang = |i: u32| std::f64::consts::TAU * i as f64 / seg as f64;
    // Like the official files: the unit circle is rounded first, then scaled
    // (ring 3's outer point is 4 x 0.9239 = 3.6956).
    let r4 = |v: f64| (v * 1e4).round() / 1e4;
    let pt = |i: u32, r: f64, y: f64| -> V3 {
        let (s, c) = ang(i).sin_cos();
        [r4(c) * r, y, r4(s) * r]
    };
    // Where a conditional line's control points go next to point i.
    let ctrl = |i: u32, step: i32, r: f64, y: f64| -> V3 {
        let j = i as i64 + step as i64;
        if full || (0..=n as i64).contains(&j) {
            pt(j.rem_euclid(seg as i64) as u32, r, y)
        } else {
            // Past an open end: along the tangent.
            let (s, c) = ang(i).sin_cos();
            let p = pt(i, r, y);
            let t = [-s * step as f64, 0.0, c * step as f64];
            add(p, scale(t, r))
        }
    };
    let f = |v: f64| {
        let d = Dec::from_f64(v, 4).unwrap_or(Dec::ZERO);
        let t = d.to_string();
        if t == "-0" { "0".to_string() } else { t }
    };
    let pts = |ps: &[V3]| ps.iter().flat_map(|p| p.iter().map(|&v| f(v))).collect::<Vec<_>>().join(" ");
    let kf = k as f64;
    let ends = if full { n } else { n + 1 };
    let mut body = vec![];
    match family {
        Family::Edge => (0..n).for_each(|i| body.push(format!("2 24 {}", pts(&[pt(i, 1.0, 0.0), pt(i + 1, 1.0, 0.0)])))),
        Family::Disc => (0..n).for_each(|i| body.push(format!("3 16 {}", pts(&[[0.0; 3], pt(i, 1.0, 0.0), pt(i + 1, 1.0, 0.0)])))),
        Family::Chord => {
            // A strip of quads from both ends inwards, then a triangle if one
            // point is left: no long thin slivers.
            let p = |i: u32| pt(i, 1.0, 0.0);
            let (mut a, mut b) = (0, n);
            while a + 1 < b - 1 {
                body.push(format!("4 16 {}", pts(&[p(a), p(a + 1), p(b - 1), p(b)])));
                (a, b) = (a + 1, b - 1);
            }
            if a + 2 == b {
                body.push(format!("3 16 {}", pts(&[p(a), p(a + 1), p(b)])));
            }
        }
        Family::NegDisc => {
            for i in 0..n {
                // The corner of the square in this segment's quarter.
                let mid = (ang(i) + ang(i + 1)) / 2.0;
                let corner = [mid.cos().signum(), 0.0, mid.sin().signum()];
                body.push(format!("3 16 {}", pts(&[pt(i + 1, 1.0, 0.0), pt(i, 1.0, 0.0), corner])));
            }
        }
        Family::Cylinder => {
            for i in 0..n {
                body.push(format!("4 16 {}", pts(&[pt(i, 1.0, 1.0), pt(i + 1, 1.0, 1.0), pt(i + 1, 1.0, 0.0), pt(i, 1.0, 0.0)])));
            }
            for i in 0..ends {
                body.push(format!("5 24 {}", pts(&[pt(i, 1.0, 0.0), pt(i, 1.0, 1.0), ctrl(i, 1, 1.0, 0.0), ctrl(i, -1, 1.0, 0.0)])));
            }
        }
        Family::Ring => {
            for i in 0..n {
                body.push(format!("4 16 {}", pts(&[pt(i + 1, kf + 1.0, 0.0), pt(i + 1, kf, 0.0), pt(i, kf, 0.0), pt(i, kf + 1.0, 0.0)])));
            }
        }
        Family::Cone => {
            for i in 0..n {
                let quad = [pt(i, kf, 1.0), pt(i + 1, kf, 1.0), pt(i + 1, kf + 1.0, 0.0), pt(i, kf + 1.0, 0.0)];
                if k == 0 {
                    body.push(format!("3 16 {}", pts(&[quad[0], quad[2], quad[3]])));
                } else {
                    body.push(format!("4 16 {}", pts(&quad)));
                }
            }
            for i in 0..ends {
                // Controls on the inner ring, like the library (on the outer
                // ring for a pointed cone, whose inner ring is one point).
                let o = kf + 1.0;
                let (cr, cy) = if k == 0 { (o, 0.0) } else { (kf, 1.0) };
                body.push(format!("5 24 {}", pts(&[pt(i, kf, 1.0), pt(i, o, 0.0), ctrl(i, -1, cr, cy), ctrl(i, 1, cr, cy)])));
            }
        }
        _ => unreachable!(),
    }
    let amount = {
        let v = n as f64 / seg as f64;
        if full { "1.0".to_string() } else { f(v) }
    };
    let what = match family {
        Family::Edge => "Circle".to_string(),
        Family::Disc => "Disc".to_string(),
        Family::NegDisc => "Disc Negative".to_string(),
        Family::Chord => "Chord".to_string(),
        Family::Cylinder => "Cylinder".to_string(),
        Family::Ring => format!("Ring {k:>2} x"),
        Family::Cone => format!("Cone {k:>2} x"),
        _ => unreachable!(),
    };
    let (hi, kind) = match res {
        Resolution::High => ("Hi-Res ", "Unofficial_48_Primitive"),
        Resolution::Low => ("", "Unofficial_8_Primitive"),
        Resolution::Standard => ("", "Unofficial_Primitive"),
    };
    let mut out = vec![
        format!("0 {hi}{what} {amount}"),
        format!("0 Name: {name}"),
        format!("0 Author: {author}"),
        format!("0 !LDRAW_ORG {kind}"),
        format!("0 !LICENSE {license}"),
        String::new(),
        "0 BFC CERTIFY CCW".to_string(),
        String::new(),
    ];
    out.extend(body);
    out.push(String::new());
    Ok((name, out.join("\r\n")))
}

/// The circle through three points: centre, radius and unit normal.
pub fn circle_through(a: V3, b: V3, c: V3) -> Option<(V3, f64, V3)> {
    let sub = |p: V3, q: V3| [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
    let dot = |p: V3, q: V3| p[0] * q[0] + p[1] * q[1] + p[2] * q[2];
    let (ab, ac) = (sub(b, a), sub(c, a));
    let n = cross(ab, ac);
    let nn = dot(n, n);
    if nn < 1e-12 {
        return None;
    }
    // Circumcentre: a + (|ac|² (n × ab) + |ab|² (ac × n)) / (2 |n|²).
    let t = add(scale(cross(n, ab), dot(ac, ac)), scale(cross(ac, n), dot(ab, ab)));
    let centre = add(a, scale(t, 1.0 / (2.0 * nn)));
    let d = sub(a, centre);
    let normal = scale(n, 1.0 / nn.sqrt());
    Some((centre, dot(d, d).sqrt(), normal))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    /// A small library: the standard and hi-res fractions that exist for
    /// cyli, plus some rings and cones.
    fn lib() -> HashSet<String> {
        let mut s: HashSet<String> = [
            "1-16cyli",
            "1-8cyli",
            "3-16cyli",
            "1-4cyli",
            "5-16cyli",
            "3-8cyli",
            "2-4cyli",
            "3-4cyli",
            "4-4cyli",
            "1-4disc",
            "4-4disc",
            "4-4edge",
            "1-4edge",
            "4-4ring1",
            "4-4ring2",
            "4-4ring3",
            "4-4ring4",
            "1-4ring3",
            "4-4con0",
            "4-4con2",
            "4-4con3",
            "48/1-48cyli",
            "48/1-4cyli",
            "48/5-48cyli",
        ]
        .iter()
        .map(|n| format!("{n}.dat"))
        .collect();
        s.insert("48/4-4cyli.dat".into());
        s
    }

    fn shape(family: Family) -> Shape {
        Shape {
            family,
            resolution: None,
            centre: [0.0; 3],
            axis: [0.0, 1.0, 0.0],
            start_dir: [1.0, 0.0, 0.0],
            start_deg: 0.0,
            sweep_deg: 360.0,
            outer: 1.0,
            inner: 0.0,
            height: 1.0,
        }
    }

    fn run(s: &Shape) -> Result<Suggestion, String> {
        let l = lib();
        suggest(s, |n| l.contains(n))
    }

    #[test]
    fn fraction_names_follow_ldraw() {
        assert_eq!(fraction_name(4, 16), "1-4");
        assert_eq!(fraction_name(8, 16), "2-4");
        assert_eq!(fraction_name(16, 16), "4-4");
        assert_eq!(fraction_name(3, 16), "3-16");
        assert_eq!(fraction_name(6, 48), "1-8");
        assert_eq!(fraction_name(16, 48), "1-3");
    }

    #[test]
    fn default_frame_is_the_identity() {
        let mut s = shape(Family::Cylinder);
        s.centre = [10.0, 4.0, 0.0];
        s.outer = 6.0;
        s.height = 8.0;
        let r = run(&s).unwrap();
        assert_eq!(r.lines.len(), 1);
        assert_eq!(r.lines[0].file, "4-4cyli.dat");
        assert_eq!(r.lines[0].line("16", Precision::default()), "1 16 10 4 0 6 0 0 0 8 0 0 0 6 4-4cyli.dat");
    }

    #[test]
    fn rings_use_the_matching_number_or_split() {
        let mut s = shape(Family::Ring);
        s.inner = 6.0;
        s.outer = 8.0; // 6 / 2 = 3: ring3 scaled by 2
        let r = run(&s).unwrap();
        assert_eq!(r.lines.len(), 1);
        assert_eq!(r.lines[0].file, "4-4ring3.dat");
        assert_eq!(r.lines[0].matrix, [2.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 2.0]);
        // 2..5: no ring fits in one; 2..4 is ring1 (scale 2), 4..5 is ring4.
        s.inner = 2.0;
        s.outer = 5.0;
        let r = run(&s).unwrap();
        let files: Vec<&str> = r.lines.iter().map(|l| l.file.as_str()).collect();
        assert_eq!(files.len(), 2, "{files:?}");
        assert!(r.notes.iter().any(|n| n.contains("split")));
        // From radius 0 it is a disc.
        s.inner = 0.0;
        assert_eq!(run(&s).unwrap().lines[0].file, "4-4disc.dat");
    }

    #[test]
    fn cones_put_each_band_at_its_height() {
        let mut s = shape(Family::Cone);
        s.inner = 4.0;
        s.outer = 6.0; // 4 / 2 = 2: con2 scaled by 2
        s.height = 10.0;
        let r = run(&s).unwrap();
        assert_eq!(r.lines[0].file, "4-4con2.dat");
        assert_eq!(r.lines[0].matrix, [2.0, 0.0, 0.0, 0.0, 10.0, 0.0, 0.0, 0.0, 2.0]);
        assert_eq!(r.lines[0].pos, [0.0, 0.0, 0.0]);
    }

    #[test]
    fn arcs_pick_resolution_and_split_missing_fractions() {
        let mut s = shape(Family::Cylinder);
        s.sweep_deg = 37.5; // 5/48: hi-res only
        let r = run(&s).unwrap();
        assert_eq!(r.lines[0].file, "48/5-48cyli.dat");
        // 7/16 has no file here: 3-8 + 1-16, the second rotated by 135°.
        s.sweep_deg = 157.5;
        let r = run(&s).unwrap();
        let files: Vec<&str> = r.lines.iter().map(|l| l.file.as_str()).collect();
        assert_eq!(files, ["3-8cyli.dat", "1-16cyli.dat"]);
        let x = [r.lines[1].matrix[0], r.lines[1].matrix[3], r.lines[1].matrix[6]];
        let a = 135f64.to_radians();
        assert!((x[0] - a.cos()).abs() < 1e-9 && (x[2] - a.sin()).abs() < 1e-9, "{x:?}");
        s.sweep_deg = 10.0;
        assert!(run(&s).is_err());
    }

    #[test]
    fn frames_stay_right_handed_for_every_axis() {
        for axis in [[1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0]] {
            let start = if axis[0] != 0.0 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
            let (x, y, z) = frame(axis, start, 90.0);
            let det = x[0] * (y[1] * z[2] - y[2] * z[1]) - y[0] * (x[1] * z[2] - x[2] * z[1]) + z[0] * (x[1] * y[2] - x[2] * y[1]);
            assert!((det - 1.0).abs() < 1e-9, "{axis:?}: {det}");
        }
    }

    #[test]
    fn generated_primitives_match_the_official_layout() {
        let (name, t) =
            generate(Family::Cylinder, 4, Resolution::Standard, 0, "Me", "Licensed under CC BY 4.0 : see CAreadme.txt").unwrap();
        assert_eq!(name, "1-4cyli.dat");
        assert!(t.starts_with("0 Cylinder 0.25\r\n0 Name: 1-4cyli.dat\r\n"), "{t}");
        assert!(t.contains("4 16 1 1 0 0.9239 1 0.3827 0.9239 0 0.3827 1 0 0"), "{t}");
        assert!(t.contains("5 24 1 0 0 1 1 0 0.9239 0 0.3827 1 0 -1"), "{t}");
        assert!(t.contains("5 24 0 0 1 0 1 1 -1 0 1 0.3827 0 0.9239"), "{t}");
        assert_eq!(t.lines().filter(|l| l.starts_with("5 ")).count(), 5);
        let (_, t) = generate(Family::Ring, 16, Resolution::Standard, 3, "Me", "L").unwrap();
        assert!(t.starts_with("0 Ring  3 x 1.0"), "{t}");
        assert!(t.contains("4 16 -1.5308 0 3.6956 -1.1481 0 2.7717 0 0 3 0 0 4"), "{t}");
        let (_, t) = generate(Family::Cone, 4, Resolution::Standard, 2, "Me", "L").unwrap();
        assert!(t.contains("4 16 2 1 0 1.8478 1 0.7654 2.7717 0 1.1481 3 0 0"), "{t}");
        let (_, t) = generate(Family::NegDisc, 4, Resolution::Standard, 0, "Me", "L").unwrap();
        assert!(t.contains("3 16 0.9239 0 0.3827 1 0 0 1 0 1"), "{t}");
        let (name, t) = generate(Family::Edge, 5, Resolution::High, 0, "Me", "L").unwrap();
        assert_eq!(name, "48\\5-48edge.dat");
        assert!(t.starts_with("0 Hi-Res Circle 0.1042"), "{t}");
        assert!(t.contains("Unofficial_48_Primitive"));
    }

    #[test]
    fn circle_through_three_points() {
        let (c, r, n) = circle_through([5.0, 2.0, 0.0], [3.0, 2.0, 2.0], [1.0, 2.0, 0.0]).unwrap();
        assert!((c[0] - 3.0).abs() < 1e-9 && (c[1] - 2.0).abs() < 1e-9 && c[2].abs() < 1e-9);
        assert!((r - 2.0).abs() < 1e-9);
        assert!((n[1].abs() - 1.0).abs() < 1e-9);
        assert!(circle_through([0.0; 3], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]).is_none());
    }
}

#[cfg(test)]
mod library_tests {
    use super::*;
    use crate::library::{Library, find_library};

    /// Against the installed LDraw library, when there is one.
    #[test]
    fn suggestions_resolve_in_the_real_library() {
        let Some(root) = find_library() else { return };
        let Ok(lib) = Library::open(&root) else { return };
        let mut s = Shape {
            family: Family::Ring,
            resolution: None,
            centre: [0.0; 3],
            axis: [0.0, -1.0, 0.0],
            start_dir: [1.0, 0.0, 0.0],
            start_deg: 0.0,
            sweep_deg: 360.0,
            outer: 10.0,
            inner: 6.0,
            height: 4.0,
        };
        let mut cases = vec![];
        for family in Family::ALL {
            for (sweep, inner, outer) in [(360.0, 6.0, 10.0), (90.0, 4.0, 6.0), (157.5, 7.0, 9.0), (37.5, 2.0, 6.0)] {
                s.family = family;
                s.sweep_deg = sweep;
                s.inner = inner;
                s.outer = outer;
                let r = suggest(&s, |n| lib.resolve(n).is_some());
                if let Ok(r) = &r {
                    for l in &r.lines {
                        assert!(lib.resolve(&l.file).is_some(), "{}", l.file);
                    }
                }
                cases.push(format!(
                    "{:?} {sweep}° {inner}-{outer}: {}",
                    family,
                    match r {
                        Ok(r) => r.lines.iter().map(|l| l.file.clone()).collect::<Vec<_>>().join(" ") + &format!("  {:?}", r.notes),
                        Err(e) => format!("ERR {e}"),
                    }
                ));
            }
        }
        println!("{}", cases.join("\n"));
    }
}

#[cfg(test)]
mod generate_tests {
    use super::*;
    use crate::library::{Library, find_library};
    use std::collections::BTreeSet;

    /// Compare generated files with the library's, line by line (geometry only).
    #[test]
    fn generated_files_match_the_library() {
        let Some(root) = find_library() else { return };
        let Ok(lib) = Library::open(&root) else { return };
        // Each line as its shape: faces from their smallest corner (winding
        // kept), edge and conditional lines with ends and controls unordered.
        let geometry = |t: &str| -> BTreeSet<Vec<String>> {
            t.lines()
                .filter_map(|l| {
                    let w: Vec<&str> = l.split_whitespace().collect();
                    let ty = *w.first()?;
                    if !matches!(ty, "2" | "3" | "4" | "5") {
                        return None;
                    }
                    let num = |t: &str| {
                        let v: f64 = t.parse().unwrap_or(f64::NAN);
                        let s = format!("{:.4}", v);
                        if s == "-0.0000" { "0.0000".to_string() } else { s }
                    };
                    let v: Vec<String> = w[2..].chunks(3).map(|c| c.iter().map(|t| num(t)).collect::<Vec<_>>().join(" ")).collect();
                    let mut key = vec![ty.to_string()];
                    match ty {
                        "3" | "4" => {
                            let m = (0..v.len()).min_by_key(|&i| &v[i]).unwrap();
                            key.extend((0..v.len()).map(|i| v[(m + i) % v.len()].clone()));
                        }
                        _ => {
                            let mut ends = v[..2].to_vec();
                            ends.sort();
                            key.extend(ends);
                            let mut ctrl = v[2..].to_vec();
                            ctrl.sort();
                            key.extend(ctrl);
                        }
                    }
                    Some(key)
                })
                .collect()
        };
        let (mut same, mut differ, mut total) = (0, vec![], 0);
        for res in [Resolution::Standard, Resolution::High] {
            for family in GENERATED {
                let ks: Vec<u32> = if family.has_inner() { (1..=6).collect() } else { vec![0] };
                for k in ks {
                    for n in 1..=res.segments() {
                        let Ok((name, text)) = generate(family, n, res, k, "x", "x") else { continue };
                        let Some(path) = lib.resolve(&name) else { continue };
                        let Ok(official) = crate::files::read_to_string(path) else { continue };
                        if official.lines().any(|l| l.starts_with("1 ")) {
                            continue; // built from other primitives
                        }
                        total += 1;
                        if geometry(&text) == geometry(&official) {
                            same += 1;
                        } else {
                            differ.push(name);
                        }
                    }
                }
            }
        }
        println!("{same} of {total} identical; differ: {differ:?}");
        // Most differences are the library's own variations (where control
        // points sit); a drop here means the generator changed.
        assert!(total == 0 || same * 3 >= total * 2, "{same} of {total}");
    }
}
