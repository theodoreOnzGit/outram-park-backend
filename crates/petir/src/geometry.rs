// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 OUTRAM PARK contributors
//
// This file is part of PETIR, a component of OUTRAM PARK.

//! Small computational-geometry primitives that several crates shared as
//! byte-identical copies (gh:#2083).
//!
//! # Lineage: moved in, not ported
//!
//! [`closest_point_on_triangle`] is the published algorithm of C. Ericson,
//! *Real-Time Collision Detection* (Morgan Kaufmann, 2005), §5.1.5
//! (`ClosestPtPointTriangle`). It is **not** a port of a library's source:
//! four crates carried the same independent implementation of the textbook
//! listing (`outram-blender`, `outram-park-fork-cfmesh`,
//! `outram-park-fork-liggghts`, `outram-foam-mesh`), and the maintainer
//! directed that one copy live here (gh:#2080: "move to PETIR"). Its
//! arithmetic is kept exactly as those copies wrote it, so each caller gets
//! the same bits it got before.
//!
//! OpenFOAM's `triangle::nearestPointClassify` is the same algorithm **plus**
//! `ROOTVSMALL` guards for degenerate triangles; its port in
//! `outram_foam_basic_lib::mesh::face_area_weight_ami` (`tri_nearest_distance`)
//! is pinned bit-identical to OpenFOAM and deliberately stays separate.
//!
//! # Units
//!
//! Whatever length unit the caller's points carry; the result is in the same.

/// `a - b`, component by component.
fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    let [ax, ay, az] = a;
    let [bx, by, bz] = b;
    [ax - bx, ay - by, az - bz]
}

/// `a + b`, component by component.
fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    let [ax, ay, az] = a;
    let [bx, by, bz] = b;
    [ax + bx, ay + by, az + bz]
}

/// `a * s`, component by component.
fn scale(a: [f64; 3], s: f64) -> [f64; 3] {
    let [ax, ay, az] = a;
    [ax * s, ay * s, az * s]
}

/// `a . b`, summed left to right (`x*x + y*y + z*z`, no fused multiply-add),
/// as every former copy's vector type does.
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    let [ax, ay, az] = a;
    let [bx, by, bz] = b;
    ax * bx + ay * by + az * bz
}

/// The point of the filled triangle `abc` closest to `p` (Ericson 2005,
/// §5.1.5).
///
/// Classifies `p` against the triangle's three vertex, three edge and one
/// face Voronoi regions with signed dot products and returns the vertex, the
/// projection on the edge, or the foot on the face. Not specific to a
/// winding. A degenerate (zero-area) triangle is not guarded: the face branch
/// then divides by zero, as the textbook listing does.
#[must_use]
pub fn closest_point_on_triangle(p: [f64; 3], a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> [f64; 3] {
    let ab = sub(b, a);
    let ac = sub(c, a);
    let ap = sub(p, a);
    let d1 = dot(ab, ap);
    let d2 = dot(ac, ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a; // vertex region a
    }

    let bp = sub(p, b);
    let d3 = dot(ab, bp);
    let d4 = dot(ac, bp);
    if d3 >= 0.0 && d4 <= d3 {
        return b; // vertex region b
    }

    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return add(a, scale(ab, v)); // edge region ab
    }

    let cp = sub(p, c);
    let d5 = dot(ab, cp);
    let d6 = dot(ac, cp);
    if d6 >= 0.0 && d5 <= d6 {
        return c; // vertex region c
    }

    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return add(a, scale(ac, w)); // edge region ac
    }

    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return add(b, scale(sub(c, b), w)); // edge region bc
    }

    // Face region: barycentric foot on the plane.
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    add(add(a, scale(ab, v)), scale(ac, w))
}

#[cfg(test)]
mod tests {
    use super::closest_point_on_triangle;

    /// Every one of the seven Voronoi regions of the unit right triangle in
    /// `z = 0`, with the answer worked by hand.
    #[test]
    fn each_voronoi_region_gives_its_hand_worked_point() {
        let a = [0.0, 0.0, 0.0];
        let b = [1.0, 0.0, 0.0];
        let c = [0.0, 1.0, 0.0];
        let cases = [
            ([-1.0, -1.0, 0.0], [0.0, 0.0, 0.0]),  // vertex a
            ([2.0, -0.5, 0.0], [1.0, 0.0, 0.0]),   // vertex b
            ([-0.5, 2.0, 0.0], [0.0, 1.0, 0.0]),   // vertex c
            ([0.5, -1.0, 0.0], [0.5, 0.0, 0.0]),   // edge ab
            ([-1.0, 0.25, 0.0], [0.0, 0.25, 0.0]), // edge ac
            ([1.0, 1.0, 0.0], [0.5, 0.5, 0.0]),    // edge bc
            ([0.25, 0.25, 3.0], [0.25, 0.25, 0.0]), // face
        ];
        for (p, want) in cases {
            assert_eq!(closest_point_on_triangle(p, a, b, c), want, "p = {p:?}");
        }
    }
}
