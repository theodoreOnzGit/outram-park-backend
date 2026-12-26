// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 OUTRAM PARK contributors.

//! Surface normals, reflection and region distances against OpenMC, bit for
//! bit (gh:#2205, gh:#2213, parent gh:#2201). Research, education and V&V only.
//!
//! # Methodology
//!
//! Every surface and region is written with the Python-like API
//! (`outrammc`), lowered with `Geometry::lower`, and the kernel routines are
//! called on the lowered surfaces and cells.
//!//!
//! `verification_and_validation/surface_tracking_vs_openmc/openmc_inputs/
//! driver.cpp` calls `libopenmc.so` (v0.16.0 `617d35a`) with PETIR's maths
//! shim: `Surface::normal`, `reflect` and `diffuse_reflect` for all 15 surface
//! kinds (200 random points and directions each), and `Region::distance` for
//! seven regions (600 rays each, plus a second flight from the point reached,
//! straight on and reflected, carrying the surface token). Pass: every number
//! bit for bit. `evaluate`, surface `distance` and `sense` are compared in
//! `surface_distance_vs_openmc_code_to_code`.
//!
//! The two OpenMC C++ cases `Find boundary after virtual surface crossings` and
//! `Ignore roundoff-scale virtual surface crossings`
//! (`tests/cpp_unit_tests/test_region.cpp`) are ported below with OpenMC's own
//! expected values.

use outram_mc_libs::outrammc::lib::{HalfSpaceSense, SurfaceToken};
use outram_mc_libs::outrammc::lib::SurfaceKindExt;
use outram_mc_libs::outrammc::{Direction, Position};
use outram_mc_libs::outrammc::surfaces::SurfaceKind;
use outram_mc_libs::outrammc::{self, cm, Cell, Fill, Lowered, Region, Surface};

const REFERENCE: &str =
    include_str!("../verification_and_validation/surface_tracking_vs_openmc/reference.txt");
const BC: outrammc::BoundaryType = outrammc::BoundaryType::Transmissive;

fn hex(t: &str) -> f64 {
    match u64::from_str_radix(t, 16) {
        Ok(b) => f64::from_bits(b),
        Err(e) => panic!("bad hex {t}: {e}"),
    }
}

fn int(t: &str) -> i64 {
    match t.parse() {
        Ok(v) => v,
        Err(e) => panic!("bad integer {t}: {e}"),
    }
}

fn surface(kind: &str, c: &[f64]) -> Surface {
    let raw = |k: SurfaceKind| Surface::from(k);
    match kind {
        "x-plane" => outrammc::XPlane(cm(c[0])),
        "y-plane" => outrammc::YPlane(cm(c[0])),
        "z-plane" => outrammc::ZPlane(cm(c[0])),
        "plane" => raw(SurfaceKind::Plane(outrammc::surfaces::Plane { a: c[0], b: c[1], c: c[2], d: c[3], bc: BC })),
        "x-cylinder" => raw(SurfaceKind::XCylinder(outrammc::surfaces::XCylinder { y0: c[0], z0: c[1], r: c[2], bc: BC })),
        "y-cylinder" => raw(SurfaceKind::YCylinder(outrammc::surfaces::YCylinder { x0: c[0], z0: c[1], r: c[2], bc: BC })),
        "z-cylinder" => outrammc::ZCylinderAt(cm(c[0]), cm(c[1]), cm(c[2])),
        "sphere" => outrammc::SphereAt([cm(c[0]), cm(c[1]), cm(c[2])], cm(c[3])),
        "x-cone" => raw(SurfaceKind::XCone(outrammc::surfaces::XCone { x0: c[0], y0: c[1], z0: c[2], r_sq: c[3], bc: BC })),
        "y-cone" => raw(SurfaceKind::YCone(outrammc::surfaces::YCone { x0: c[0], y0: c[1], z0: c[2], r_sq: c[3], bc: BC })),
        "z-cone" => raw(SurfaceKind::ZCone(outrammc::surfaces::ZCone { x0: c[0], y0: c[1], z0: c[2], r_sq: c[3], bc: BC })),
        "quadric" => quadric([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7], c[8], c[9]]),
        "x-torus" => raw(SurfaceKind::XTorus(outrammc::surfaces::XTorus { x0: c[0], y0: c[1], z0: c[2], a: c[3], b: c[4], c: c[5], bc: BC })),
        "y-torus" => raw(SurfaceKind::YTorus(outrammc::surfaces::YTorus { x0: c[0], y0: c[1], z0: c[2], a: c[3], b: c[4], c: c[5], bc: BC })),
        "z-torus" => raw(SurfaceKind::ZTorus(outrammc::surfaces::ZTorus { x0: c[0], y0: c[1], z0: c[2], a: c[3], b: c[4], c: c[5], bc: BC })),
        other => panic!("unknown surface kind {other}"),
    }
}

fn quadric(c: [f64; 10]) -> Surface {
    let [a, b, cc, d, e, f, g, h, j, k] = c;
    Surface::from(SurfaceKind::Quadric(outrammc::surfaces::Quadric { a, b, c: cc, d, e, f, g, h, j, k, bc: BC }))
}

/// One void cell per region, after a first cell naming every surface so that
/// the lowered surface indices are the positions in `surfaces`.
fn lower(surfaces: &[Surface], regions: Vec<Region>) -> Lowered {
    let mut all = -&surfaces[0];
    for s in &surfaces[1..] {
        all = all & -s;
    }
    let cells = std::iter::once(all).chain(regions).map(|r| Cell::new(Fill::Void, r)).collect();
    outrammc::Geometry::new(cells).lower()
}

fn surfaces() -> (Vec<Surface>, Vec<String>) {
    let mut s = Vec::new();
    let mut names = Vec::new();
    for line in REFERENCE.lines().filter(|l| l.starts_with("S ")) {
        let t: Vec<&str> = line.split_whitespace().collect();
        let c: Vec<f64> = t[3..].iter().map(|v| hex(v)).collect();
        s.push(surface(t[2], &c));
        names.push(t[2].to_string());
    }
    (s, names)
}

fn position(t: &[&str]) -> Position {
    Position::new(hex(t[0]), hex(t[1]), hex(t[2]))
}

fn direction(t: &[&str]) -> Direction {
    Direction { u: hex(t[0]), v: hex(t[1]), w: hex(t[2]) }
}

fn bits(v: [f64; 3]) -> [u64; 3] {
    v.map(f64::to_bits)
}

/// Fail with every surface kind (or region) that differs, not just the first.
fn report(what: &str, bad: &std::collections::BTreeMap<String, (usize, usize)>) {
    let failed: Vec<String> = bad
        .iter()
        .filter(|(_, (n, _))| *n > 0)
        .map(|(k, (n, total))| format!("{k}: {n} of {total}"))
        .collect();
    assert!(failed.is_empty(), "{what} differs from OpenMC: {failed:?}");
}

fn normal_records(check: impl Fn(&SurfaceKind, Position, Direction, &[&str]) -> bool, what: &str) {
    let (defined, names) = surfaces();
    let s = lower(&defined, Vec::new()).geometry.surfaces;
    assert_eq!(s.len(), defined.len());
    let mut bad = std::collections::BTreeMap::new();
    let mut n = 0;
    for line in REFERENCE.lines().filter(|l| l.starts_with("N ")) {
        let t: Vec<&str> = line.split_whitespace().collect();
        let i = int(t[1]) as usize;
        let entry: &mut (usize, usize) = bad.entry(names[i].clone()).or_default();
        entry.1 += 1;
        if !check(&s[i], position(&t[2..5]), direction(&t[5..8]), &t) {
            entry.0 += 1;
        }
        n += 1;
    }
    assert_eq!(n, 3000);
    report(what, &bad);
}

#[test]
fn normal_matches_openmc() {
    normal_records(
        |s, r, _, t| bits(s.normal_unnormalised(r)) == bits([hex(t[8]), hex(t[9]), hex(t[10])]),
        "normal",
    );
}

#[test]
fn specular_reflection_matches_openmc() {
    normal_records(
        |s, r, u, t| {
            let v = s.reflect(r, u);
            bits([v.u, v.v, v.w]) == bits([hex(t[11]), hex(t[12]), hex(t[13])])
        },
        "reflect",
    );
}

#[test]
fn white_reflection_matches_openmc() {
    normal_records(
        |s, r, u, t| {
            let mut seed = int(t[14]) as u64;
            let v = s.diffuse_reflect(r, u, &mut seed);
            bits([v.u, v.v, v.w]) == bits([hex(t[15]), hex(t[16]), hex(t[17])])
                && seed.to_string() == t[18]
        },
        "diffuse_reflect",
    );
}

/// The regions of `driver.cpp`, in its order. Surface `n` there is `s[n-1]`.
fn regions(s: &[Surface]) -> Vec<Region> {
    let inside = |i: usize| -&s[i];
    let outside = |i: usize| !&s[i];
    vec![
        inside(7),
        inside(7) & outside(0) & inside(6),
        inside(0) | inside(7),
        inside(7) & (outside(0) | inside(5)),
        !(inside(7) & outside(6)),
        (inside(12) | inside(4)) & outside(2),
        inside(11) | (inside(10) & inside(7)),
    ]
}

/// OpenMC's signed surface number: positive means the particle is on the
/// positive side.
fn token(i: i64) -> SurfaceToken {
    let idx = i.unsigned_abs() as usize;
    match i {
        0 => SurfaceToken::NONE,
        i if i > 0 => SurfaceToken::on(idx - 1, HalfSpaceSense::Outside),
        _ => SurfaceToken::on(idx - 1, HalfSpaceSense::Inside),
    }
}

#[test]
fn region_distance_matches_openmc() {
    let (defined, _) = surfaces();
    let built = lower(&defined, regions(&defined)).geometry;
    assert_eq!(built.surfaces.len(), defined.len());
    let (s, cells) = (&built.surfaces, &built.cells[1..]);
    let mut bad = std::collections::BTreeMap::new();
    for line in REFERENCE.lines().filter(|l| l.starts_with("R ")) {
        let t: Vec<&str> = line.split_whitespace().collect();
        let g = int(t[1]) as usize;
        let entry: &mut (usize, usize) = bad.entry(format!("region {g}")).or_default();
        entry.1 += 1;
        let (d, i) = cells[g].distance_to_boundary(position(&t[2..5]), direction(&t[5..8]), s, token(int(t[8])));
        let (want_d, want_i) = (hex(t[9]), int(t[10]));
        let same = if want_i == i64::from(i32::MAX) {
            // OpenMC's "no hit" is INFTY = DBL_MAX; ours is infinity.
            i == usize::MAX
        } else {
            d.to_bits() == want_d.to_bits() && i == want_i.unsigned_abs() as usize - 1
        };
        if !same {
            entry.0 += 1;
        }
    }
    report("Region::distance", &bad);
}

/// OpenMC `test_region.cpp`, "Find boundary after virtual surface crossings":
/// region `-1 | -2`, plane x = 5 and a unit sphere at (5, 0, 0).
#[test]
fn boundary_is_found_after_virtual_crossings() {
    let plane = outrammc::XPlane(cm(5.0));
    let sphere = outrammc::SphereAt([cm(5.0), cm(0.0), cm(0.0)], cm(1.0));
    let built = outrammc::Geometry::new(vec![Cell::new(Fill::Void, -&plane | -&sphere)]).lower().geometry;
    let (s, cell) = (&built.surfaces, &built.cells[0]);
    let x = |u| Direction { u, v: 0.0, w: 0.0 };
    for (r, u, on, want) in [
        (Position::new(1.0, 0.0, 0.0), x(1.0), 0, 5.0),
        (Position::new(7.0, 0.0, 0.0), x(-1.0), 0, 1.0),
        (Position::new(4.2, 0.6, 0.0), x(1.0), -2, 1.6),
    ] {
        let (d, i) = cell.distance_to_boundary(r, u, s, token(on));
        assert!((d - want).abs() <= want * 1.2e-5, "{d} != {want}");
        assert_eq!(i, 1);
    }
}

/// OpenMC `test_region.cpp`, "Ignore roundoff-scale virtual surface crossings":
/// a cylinder and a quadric that describe it to roundoff, region `1 | -2`.
#[test]
fn roundoff_scale_virtual_crossings_are_ignored() {
    let cylinder = outrammc::ZCylinder(cm(499.0000001));
    let tilted = quadric([
        1.0,
        1.0,
        7.498798913309288e-33,
        -7.498798913309288e-33,
        -1.2246467991473532e-16,
        -1.2246467991473532e-16,
        0.0,
        0.0,
        0.0,
        -249001.00009980003,
    ]);
    let built = outrammc::Geometry::new(vec![Cell::new(Fill::Void, !&cylinder | -&tilted)]).lower().geometry;
    let (s, cell) = (&built.surfaces, &built.cells[0]);
    let (d, i) = cell.distance_to_boundary(
        Position::new(-427.64056354508085, -257.1469395319449, -20.851278766740666),
        Direction { u: 0.8131471271523302, v: -0.39377148555937275, w: 0.4286441026822566 },
        s,
        token(-1),
    );
    let want = 603.9161175466262;
    assert!((d - want).abs() <= want * 1.2e-5, "{d} != {want}");
    assert_eq!(i, 0);
}
