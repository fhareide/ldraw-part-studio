//! Lengths and angles of the selection, for the Selection panel and for
//! Measure (I).

use super::App;
use super::selection_ui::plain;
use glam::DVec3;
use ldps_core::model::Kind;

/// One thing measured: its name and its numbers, the parts of three with the
/// letters of their axis or plane. `None`: there is no such angle.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Measure {
    pub name: &'static str,
    pub values: Vec<(&'static str, Option<f64>)>,
    /// "°" for angles.
    pub unit: &'static str,
    pub tip: &'static str,
}

fn angle(a: DVec3, b: DVec3) -> Option<f64> {
    (a.length() > 1e-9 && b.length() > 1e-9).then(|| a.angle_between(b).to_degrees())
}

/// How long and how far along each axis.
fn length(name: &'static str, d: DVec3) -> Vec<Measure> {
    vec![
        Measure { name, values: vec![("", Some(d.length()))], unit: "", tip: "In LDU" },
        Measure { name: "Along", values: vec![("X", Some(d.x)), ("Y", Some(d.y)), ("Z", Some(d.z))], unit: "", tip: "How far along each axis" },
    ]
}

/// The angle between two directions, and as seen along each axis.
fn corner(name: &'static str, a: DVec3, b: DVec3) -> Vec<Measure> {
    let flat = |k: DVec3| angle(a * (DVec3::ONE - k), b * (DVec3::ONE - k));
    vec![
        Measure { name, values: vec![("", angle(a, b))], unit: "°", tip: "" },
        Measure {
            name: "Projected",
            values: vec![("XY", flat(DVec3::Z)), ("XZ", flat(DVec3::Y)), ("YZ", flat(DVec3::X))],
            unit: "°",
            tip: "The same angle flattened onto each plane",
        },
    ]
}

/// The angle between the two faces beside an edge from `a` to `b`, one with
/// the corner `c` and the other with `d`: 180° when they lie flat.
fn dihedral(a: DVec3, b: DVec3, c: DVec3, d: DVec3) -> Option<f64> {
    let e = (b - a).try_normalize()?;
    let across = |p: DVec3| (p - a) - e * (p - a).dot(e);
    angle(across(c), across(d))
}

/// Two lines: from the end they share, or else whichever way makes the
/// smaller angle, as they have no direction of their own.
fn between(s: [DVec3; 2], t: [DVec3; 2]) -> Vec<Measure> {
    let same = |a: DVec3, b: DVec3| a.distance(b) < 1e-3;
    let (d, e) = (s[1] - s[0], t[1] - t[0]);
    for (d, p) in [(d, s[0]), (-d, s[1])] {
        for (e, q) in [(e, t[0]), (-e, t[1])] {
            if same(p, q) {
                return corner("Angle", d, e);
            }
        }
    }
    corner("Angle", d, if d.dot(e) < 0.0 { -e } else { e })
}

pub(super) fn of_points(p: &[DVec3]) -> Vec<Measure> {
    match *p {
        [a, b] => length("Distance", b - a),
        // At the vertex picked second.
        [a, b, c] => corner("Angle", a - b, c - b),
        _ => vec![],
    }
}

pub(super) fn of_lines(lines: &[&Kind]) -> Vec<Measure> {
    let ends = |k: &Kind| match k {
        Kind::Line([a, b]) | Kind::Cond([a, b, _, _]) => Some([a, b].map(|v| DVec3::from(v.f()))),
        _ => None,
    };
    let Some(segs) = lines.iter().map(|k| ends(k)).collect::<Option<Vec<_>>>() else { return vec![] };
    match segs[..] {
        [[a, b]] => {
            let mut out = length("Length", b - a);
            if let Kind::Cond([_, _, c, d]) = lines[0] {
                let v = dihedral(a, b, DVec3::from(c.f()), DVec3::from(d.f()));
                out.push(Measure { name: "Dihedral", values: vec![("", v)], unit: "°", tip: "Between the faces its control points are on: 180° is flat" });
            }
            out
        }
        [s, t] => between(s, t),
        _ => vec![],
    }
}

impl App {
    /// Two vertices, three, or one or two lines, also those inside subfiles.
    pub(super) fn measures(&mut self) -> Vec<Measure> {
        if !self.sel.verts.is_empty() {
            return of_points(&self.sel.verts.iter().map(|v| DVec3::from(v.f())).collect::<Vec<_>>());
        }
        let inner = self.inner_selected();
        let own = self.sel.lines.iter().filter_map(|&i| self.doc.lines.get(i)).filter(|l| l.kind.is_geometry());
        let lines: Vec<&Kind> = own.chain(inner.iter().flat_map(|(_, l)| l)).map(|l| &l.kind).collect();
        of_lines(&lines)
    }

    pub(super) fn measure(&mut self) {
        let all = self.measures();
        let places = self.building().coords as usize;
        self.status = if all.is_empty() {
            "Measure: select 2 vertices (distance), 3 (angle at the second) or 1-2 edge lines".into()
        } else {
            all.iter().map(|m| m.text(places)).collect::<Vec<_>>().join(" · ")
        };
    }
}

impl Measure {
    /// A number as it is shown and copied: lengths with `places` decimals.
    pub(super) fn shown(&self, v: Option<f64>, places: usize) -> String {
        v.map_or("–".into(), |v| plain(v, if self.unit == "°" { 4 } else { places }))
    }

    fn text(&self, places: usize) -> String {
        let v: Vec<String> = self.values.iter().map(|(k, v)| format!("{k} {}{}", self.shown(*v, places), if v.is_some() { self.unit } else { "" })).collect();
        format!("{} {}", self.name, v.join(", ").trim_start())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ldps_core::Document;

    fn text(m: &[Measure]) -> String {
        m.iter().map(|m| m.text(4)).collect::<Vec<_>>().join("; ")
    }

    fn lines(t: &str) -> String {
        let doc = Document::parse(t);
        text(&of_lines(&doc.lines.iter().map(|l| &l.kind).filter(|k| k.is_geometry()).collect::<Vec<_>>()))
    }

    #[test]
    fn points() {
        let p = [DVec3::new(3.0, 0.0, 0.0), DVec3::ZERO, DVec3::new(0.0, 4.0, 4.0)];
        assert_eq!(text(&of_points(&p[..2])), "Distance 3; Along X -3, Y 0, Z 0");
        assert_eq!(text(&of_points(&p)), "Angle 90°; Projected XY 90°, XZ 90°, YZ –");
        assert!(of_points(&p[..1]).is_empty());
    }

    #[test]
    fn edge_lines() {
        assert_eq!(lines("2 24 0 0 0 3 0 4"), "Length 5; Along X 3, Y 0, Z 4");
        // From the corner they share, whichever way they run.
        for t in ["2 24 0 0 0 5 0 0\n2 24 0 0 0 -5 5 0", "2 24 5 0 0 0 0 0\n2 24 0 0 0 -5 5 0", "2 24 5 0 0 0 0 0\n2 24 -5 5 0 0 0 0"] {
            assert!(lines(t).starts_with("Angle 135°; Projected XY 135°, XZ 180°"), "{t}: {}", lines(t));
        }
        // Apart: they have no direction, so never over 90.
        assert!(lines("2 24 0 0 0 5 0 0\n2 24 0 0 9 -5 5 9").starts_with("Angle 45°"));
        assert_eq!(lines("2 24 0 0 0 5 0 0\n3 16 0 0 0 1 0 0 0 1 0"), "");
    }

    #[test]
    fn conditional_line() {
        // A right angle, and flat; the control points are not square to the line.
        assert!(lines("5 24 0 0 0 0 10 0 5 3 0 0 8 5").ends_with("Dihedral 90°"));
        assert!(lines("5 24 0 0 0 0 10 0 5 3 0 -5 8 0").ends_with("Dihedral 180°"));
    }
}
