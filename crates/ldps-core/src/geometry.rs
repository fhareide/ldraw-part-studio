//! Small vector helpers and polygon measures used by the checks.

pub type V3 = [f64; 3];

pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

pub fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn len(a: V3) -> f64 {
    dot(a, a).sqrt()
}

/// Angle between two vectors in degrees, stable for tiny angles.
pub fn angle_deg(a: V3, b: V3) -> f64 {
    len(cross(a, b)).atan2(dot(a, b)).to_degrees()
}

/// Interior angle at `v[i]` of a polygon, in degrees (0..=180).
pub fn corner_angle(v: &[V3], i: usize) -> f64 {
    let n = v.len();
    let prev = v[(i + n - 1) % n];
    let next = v[(i + 1) % n];
    angle_deg(sub(prev, v[i]), sub(next, v[i]))
}

/// Smallest interior angle of a triangle, in degrees.
pub fn min_triangle_angle(v: [V3; 3]) -> f64 {
    (0..3).map(|i| corner_angle(&v, i)).fold(f64::INFINITY, f64::min)
}

/// Normal of triangle `a b c` (not unit length).
pub fn tri_normal(a: V3, b: V3, c: V3) -> V3 {
    cross(sub(b, a), sub(c, a))
}

/// How far a quad is from flat: the larger of the angles between the two
/// triangle normals, for either diagonal, in degrees.
pub fn quad_warp_deg(v: [V3; 4]) -> f64 {
    let a = angle_deg(tri_normal(v[0], v[1], v[2]), tri_normal(v[2], v[3], v[0]));
    let b = angle_deg(tri_normal(v[1], v[2], v[3]), tri_normal(v[3], v[0], v[1]));
    a.max(b)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuadShape {
    Convex,
    /// Concave, with the reflex corner.
    Concave(usize),
    /// Self-intersecting: the vertices are in the wrong order.
    Bowtie,
    /// A corner has no area, so the shape cannot be judged.
    Degenerate,
}

pub fn quad_shape(v: [V3; 4]) -> QuadShape {
    let normals: Vec<V3> = (0..4)
        .map(|i| cross(sub(v[(i + 1) % 4], v[i]), sub(v[(i + 3) % 4], v[i])))
        .collect();
    if normals.iter().any(|n| len(*n) < 1e-12) {
        return QuadShape::Degenerate;
    }
    let flipped: Vec<usize> = (1..4).filter(|&i| dot(normals[0], normals[i]) < 0.0).collect();
    match flipped.len() {
        0 => QuadShape::Convex,
        1 => QuadShape::Concave(flipped[0]),
        3 => QuadShape::Concave(0),
        _ => QuadShape::Bowtie,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quad_shapes() {
        let sq = [[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]];
        assert_eq!(quad_shape(sq), QuadShape::Convex);
        let bow = [[0., 0., 0.], [1., 1., 0.], [1., 0., 0.], [0., 1., 0.]];
        assert_eq!(quad_shape(bow), QuadShape::Bowtie);
        let dart = [[0., 0., 0.], [2., 0., 0.], [0.5, 0.5, 0.], [0., 2., 0.]];
        assert_eq!(quad_shape(dart), QuadShape::Concave(2));
        assert!(quad_warp_deg(sq) < 1e-9);
        let warped = [[0., 0., 0.], [1., 0., 0.], [1., 1., 0.1], [0., 1., 0.]];
        assert!(quad_warp_deg(warped) > 5.0);
    }

    #[test]
    fn angles() {
        let t = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]];
        assert!((min_triangle_angle(t) - 45.0).abs() < 1e-9);
        let flat = [[0., 0., 0.], [1., 0., 0.], [2., 1e-9, 0.]];
        assert!(min_triangle_angle(flat) < 1e-6);
    }
}
