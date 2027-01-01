//! Turn the edge between two triangles: the same four corners, split along
//! the other diagonal. For a badly split warped quad (a big triangle and a
//! needle), or to follow the shape of a surface better.

use crate::geometry::{V3, dot, len, sub, tri_normal};
use crate::model::{Document, Kind, TextEdit, Vertex, format_kind};
use crate::topo::Topo;
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// Why an edge was left as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Left {
    /// Not between two triangles of the file.
    NoTriangles,
    /// A quad is on it: it has to be split first.
    Quad,
    Colours,
    /// The other diagonal would fold the two triangles over each other.
    Shape,
    /// The other diagonal is a side of other faces already.
    Taken,
    /// One of its triangles was turned with another edge.
    Busy,
}

impl Left {
    pub fn why(self) -> &'static str {
        match self {
            Left::NoTriangles => "no two triangles of this file meet there",
            Left::Quad => "a quad is there (split it first)",
            Left::Colours => "the triangles have different colours",
            Left::Shape => "the new triangles would overlap or be flat",
            Left::Taken => "other faces already meet along the new edge",
            Left::Busy => "next to one that was flipped",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Flipped {
    /// Each puts one line in place of one: line numbers stay.
    pub edits: Vec<TextEdit>,
    /// The lines of the triangles turned.
    pub faces: BTreeSet<usize>,
    /// The new edges.
    pub edges: Vec<[Vertex; 2]>,
    pub left: Vec<Left>,
}

/// The edges to turn for these selected triangles: those between two of them,
/// each triangle once, the longest first. One triangle on its own (a needle)
/// is turned with the one on its longest side.
pub fn edges_between(doc: &Document, lines: &BTreeSet<usize>) -> Vec<[Vertex; 2]> {
    let t = Topo::new(doc);
    let is_tri = |f: usize| t.faces[f].verts.len() == 3;
    let chosen: HashSet<usize> = lines.iter().filter_map(|l| t.face_of_line.get(l).copied()).filter(|&f| is_tri(f)).collect();
    let need = if chosen.len() == 1 { 1 } else { 2 };
    let mut edges: Vec<usize> = (0..t.edges.len())
        .filter(|&e| {
            let f = &t.edges[e].faces;
            f.len() == 2 && f.iter().all(|&f| is_tri(f)) && f.iter().filter(|f| chosen.contains(f)).count() == need
        })
        .collect();
    edges.sort_by(|&a, &b| t.edge_len(b).total_cmp(&t.edge_len(a)));
    let mut used = HashSet::new();
    edges.retain(|&e| {
        let free = t.edges[e].faces.iter().all(|f| !used.contains(f));
        if free {
            used.extend(t.edges[e].faces.iter().copied());
        }
        free
    });
    edges.iter().map(|&e| [t.verts[t.edges[e].a], t.verts[t.edges[e].b]]).collect()
}

/// Turn each of `edges`. Lines along it go to the new edge, and the
/// conditional lines round the two triangles get the new corners as their
/// control points where they had the old ones.
pub fn flip_edges(doc: &Document, edges: &[[Vertex; 2]]) -> Flipped {
    let t = Topo::new(doc);
    let mut out = Flipped::default();
    let mut new: BTreeMap<usize, Kind> = BTreeMap::new();
    let mut corners = HashSet::new();
    for [x, y] in edges {
        match turn(doc, &t, (x, y), &out.faces, &corners) {
            Err(why) => out.left.push(why),
            Ok(q) => {
                let [a, b, c, d] = q.corners;
                out.faces.extend(q.lines);
                corners.insert(pair(c, d));
                out.edges.push([c, d]);
                new.insert(q.lines[0], Kind::Tri([c, a, d]));
                new.insert(q.lines[1], Kind::Tri([d, b, c]));
                let along = |p: &Vertex, r: &Vertex| t.edge(p, r).map(|e| t.edges[e].lines.as_slice()).unwrap_or(&[]);
                for &l in along(&a, &b) {
                    let k = if matches!(doc.lines[l].kind, Kind::Cond(_)) { Kind::Cond([c, d, a, b]) } else { Kind::Line([c, d]) };
                    new.insert(l, k);
                }
                // Each outer side, the corner across from it, and the new one.
                for (p, r, old, now) in [(b, c, a, d), (c, a, b, d), (a, d, b, c), (d, b, a, c)] {
                    for &l in along(&p, &r) {
                        let k = new.get(&l).unwrap_or(&doc.lines[l].kind);
                        if let Kind::Cond([e0, e1, c0, c1]) = *k {
                            // One of the two: both are the same on a flat fold.
                            let (c0, c1) = if c0 == old { (now, c1) } else if c1 == old { (c0, now) } else { continue };
                            new.insert(l, Kind::Cond([e0, e1, c0, c1]));
                        }
                    }
                }
            }
        }
    }
    out.edits = new.into_iter().map(|(l, k)| TextEdit::replace(l, format_kind(&doc.lines[l].colour_raw, &k))).collect();
    out
}

struct Turn {
    /// The edge a-b, and the other two corners: the first triangle is a, b, c
    /// in its own winding, and d is across.
    corners: [Vertex; 4],
    lines: [usize; 2],
}

fn pair(a: Vertex, b: Vertex) -> [Vertex; 2] {
    if format!("{a:?}") <= format!("{b:?}") { [a, b] } else { [b, a] }
}

fn turn(doc: &Document, t: &Topo, (x, y): (&Vertex, &Vertex), done: &BTreeSet<usize>, made: &HashSet<[Vertex; 2]>) -> Result<Turn, Left> {
    let e = t.edge(x, y).ok_or(Left::NoTriangles)?;
    let &[f, g] = t.edges[e].faces.as_slice() else { return Err(Left::NoTriangles) };
    let (f, g) = (&t.faces[f], &t.faces[g]);
    if f.verts.len() != 3 || g.verts.len() != 3 {
        return Err(Left::Quad);
    }
    if f.edges.len() != 3 || g.edges.len() != 3 {
        return Err(Left::Shape);
    }
    if done.contains(&f.line) || done.contains(&g.line) {
        return Err(Left::Busy);
    }
    if doc.lines[f.line].colour_raw != doc.lines[g.line].colour_raw {
        return Err(Left::Colours);
    }
    let on = |v: usize| v == t.edges[e].a || v == t.edges[e].b;
    let k = (0..3).find(|&k| !on(f.verts[k])).ok_or(Left::Shape)?;
    let (c, a, b) = (f.verts[k], f.verts[(k + 1) % 3], f.verts[(k + 2) % 3]);
    let d = g.verts.iter().copied().find(|&v| !on(v)).ok_or(Left::Shape)?;
    let p = |v: usize| t.pos[v];
    // Both new ones must face the way the old two do together.
    let unit = |n: V3| {
        let l = len(n);
        (l > 1e-12).then(|| n.map(|x| x / l))
    };
    let old = [unit(tri_normal(p(a), p(b), p(c))), unit(tri_normal(p(b), p(a), p(d)))];
    let way = old.iter().flatten().fold([0.0; 3], |s, n| [s[0] + n[0], s[1] + n[1], s[2] + n[2]]);
    for v in [[c, a, d], [d, b, c]] {
        let n = tri_normal(p(v[0]), p(v[1]), p(v[2]));
        let long = (0..3).map(|i| len(sub(p(v[i]), p(v[(i + 1) % 3])))).fold(0.0, f64::max);
        // A height under a thousandth of its length is no triangle.
        if crate::geometry::min_triangle_angle(v.map(p)) < 0.05 || long < 1e-9 || dot(unit(n).ok_or(Left::Shape)?, way) <= 1e-6 {
            return Err(Left::Shape);
        }
    }
    let v = |i: usize| t.verts[i];
    if t.edge(&v(c), &v(d)).is_some_and(|e| !t.edges[e].faces.is_empty()) || made.contains(&pair(v(c), v(d))) {
        return Err(Left::Taken);
    }
    Ok(Turn { corners: [v(a), v(b), v(c), v(d)], lines: [f.line, g.line] })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(text: &str, lines: &[usize]) -> (String, Flipped) {
        let mut doc = Document::parse(text);
        let edges = edges_between(&doc, &lines.iter().copied().collect());
        let r = flip_edges(&doc, &edges);
        doc.apply(&r.edits);
        (doc.to_text(), r)
    }

    #[test]
    fn two_triangles_get_the_other_diagonal_and_back() {
        let text = "3 16 0 0 0 10 0 0 10 0 10\n3 16 0 0 0 10 0 10 0 0 10\n";
        let (once, r) = after(text, &[0, 1]);
        assert_eq!(r.edges.len(), 1);
        assert!(r.left.is_empty());
        // The new edge is 10 0 0 - 0 0 10, and the way they face is kept.
        for l in once.lines() {
            assert!(l.contains("10 0 0") && l.contains("0 0 10"), "{l}");
        }
        let way = |s: &str| {
            let d = Document::parse(s);
            let t = Topo::new(&d);
            (t.normal(0)[1], t.normal(1)[1], t.area(0) + t.area(1))
        };
        assert_eq!(way(text), way(&once));
        let (twice, _) = after(&once, &[0, 1]);
        let corners = |s: &str| -> BTreeSet<String> { s.lines().map(|l| {
            let d = Document::parse(l);
            let mut v: Vec<String> = d.lines[0].kind.vertices().iter().map(|v| format!("{:?}", v.f())).collect();
            v.sort();
            v.join(" ")
        }).collect() };
        assert_eq!(corners(&twice), corners(text));
    }

    #[test]
    fn a_needle_alone_is_turned_with_its_longest_side() {
        // A warped quad split into a big triangle and a needle.
        let (_, r) = after("3 16 0 0 0 20 1 0 10 0 10\n3 16 0 0 0 10 0 -0.5 20 1 0\n", &[1]);
        assert_eq!(r.faces, [0, 1].into());
    }

    #[test]
    fn lines_follow_the_new_edge() {
        let text = "3 16 0 0 0 10 0 0 10 1 10\n3 16 0 0 0 10 1 10 0 0 10\n\
                    5 24 0 0 0 10 1 10 10 0 0 0 0 10\n5 24 0 0 0 10 0 0 10 1 10 5 5 -5\n2 24 10 0 0 10 1 10\n";
        let (out, _) = after(text, &[0, 1]);
        let l: Vec<&str> = out.lines().collect();
        assert_eq!(l[2], "5 24 10 0 0 0 0 10 10 1 10 0 0 0");
        assert_eq!(l[3], "5 24 0 0 0 10 0 0 0 0 10 5 5 -5", "its control point was a corner that is across no more");
        assert_eq!(l[4], "2 24 10 0 0 10 1 10", "an edge line beside it stays");
    }

    #[test]
    fn what_cannot_be_turned_is_left() {
        let edge = |t: &str, a: usize, i: usize, j: usize| {
            let d = Document::parse(t);
            let v = d.lines[a].kind.vertices().to_vec();
            flip_edges(&d, &[[v[i], v[j]]])
        };
        // A dent: the other diagonal is outside.
        let dent = edge("3 16 0 0 0 10 0 0 2 0 2\n3 16 0 0 0 2 0 2 0 0 10\n", 0, 0, 2);
        assert_eq!((dent.left, dent.edits.len()), (vec![Left::Shape], 0));
        assert_eq!(edge("3 16 0 0 0 10 0 0 10 0 10\n3 4 0 0 0 10 0 10 0 0 10\n", 0, 0, 2).left, [Left::Colours]);
        assert_eq!(edge("3 16 0 0 0 10 0 0 10 0 10\n4 16 0 0 0 10 0 10 5 0 15 0 0 10\n", 0, 0, 2).left, [Left::Quad]);
        assert_eq!(edge("3 16 0 0 0 10 0 0 10 0 10\n", 0, 0, 2).left, [Left::NoTriangles]);
    }
}
