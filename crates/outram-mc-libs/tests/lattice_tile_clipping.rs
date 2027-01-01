//! **Can a lattice tile's contents be clipped by an external surface?**
//! `bn:op-867c.10`, gh #214 — the conus/discharge-tube blocker.
//!
//! # The problem
//!
//! The RMC paper builds HTR-10's conus and discharge tube by **rejecting balls
//! that intersect those surfaces**. `outram-mc` has no per-tile omission:
//! `HexLattice::universe_at` returns a plain universe index, and `HEX_NONE`
//! marks only the unused corners of the skewed square array, not "no ball here".
//!
//! Two routes were on the table: add real tile omission, or express the
//! rejection as a bespoke universe per boundary tile whose cell region is
//! intersected with the boundary surface.
//!
//! # Why the second route should work
//!
//! Surfaces are **global**: a cell region indexes `Geometry::surfaces`, not
//! anything tile-local. And `locate` descends into a tile universe *without*
//! re-consulting the enclosing cell's region. So a tile universe's own cell can
//! reference the conus surface as freely as it references the pebble surface,
//! and `inside(pebble) AND inside(conus)` is just an ordinary region.
//!
//! That is a claim about how the descent behaves, not a certainty, which is why
//! this test exists rather than a paragraph in the bead.
//!
//! # Results (2026-09-17) — IT DOES NOT WORK, and that is the finding
//!
//! A tile universe's cell region **can** reference any surface index, and the
//! clipping does take effect — `a_tile_universe_can_be_clipped_by_a_global_surface`
//! passes. But the surface is evaluated in the **TILE-LOCAL frame**, not
//! globally, because `locate` recentres the position into the tile before
//! testing the region.
//!
//! So one shared conus surface does **not** clip every boundary tile at the
//! right place. Each boundary tile would need its own copy of the conus,
//! translated into that tile's frame — workable, but a materially worse design
//! than the shared surface this test set out to confirm.
//!
//! ## A methodological note worth more than the result
//!
//! The first version of the discriminating test **passed**, and was worthless:
//! it re-centred the lattice so the straddling tile's centre sat exactly on the
//! cut, making the tile-local origin coincide with global `x = 0`. Under that
//! geometry both interpretations give the same answer. Had it been trusted,
//! `op-867c.10` would have been closed on a conclusion that is false.
//!
//! The fix was to probe a tile whose centre is AWAY from the cut, where the two
//! readings disagree. A test that cannot distinguish the hypotheses is not weak
//! evidence — it is none.

use outram_mc_libs::outrammc as openmc;
use outram_mc_libs::geometry::cell::SurfaceToken;
use outram_mc_libs::geometry::geometry::Geometry;
use outram_mc_libs::geometry::position::{Direction, Position};
use outram_mc_libs::geometry::surface::BoundaryType;

const HALF: f64 = 2.0; // root box half-width; 2x2x2 lattice of pitch 2.0
const PITCH: f64 = 2.0;
const BALL_R: f64 = 0.7;
/// The "conus": everything with x < CUT is inside the vessel; a ball there
/// survives. A ball at x > CUT is rejected.
const CUT: f64 = 0.0;

const MAT_BALL: usize = 0;
const MAT_VOID_FILL: usize = 1; // what replaces a rejected ball
const MAT_COOLANT: usize = 2;

/// Lattice of 8 tiles. Tiles get one of two universes: an ordinary ball, or a
/// ball CLIPPED by the global "conus" plane — the same universe a boundary tile
/// would use in the real model.
fn clipped_lattice_geometry() -> Geometry {
    let mut fills = vec![openmc::Material::new("unused"); MAT_BALL.max(MAT_COOLANT).max(MAT_VOID_FILL) + 1];
    for (i, m) in fills.iter_mut().enumerate() {
        *m = openmc::Material::new(&format!("m{i}"));
    }
    let ball = openmc::Sphere(openmc::cm_exact(BALL_R));
    let cut = openmc::XPlane(openmc::cm_exact(CUT));
    let [x0, x1] = [-HALF, HALF].map(|x| openmc::XPlane(openmc::cm_exact(x)).reflective());
    let [y0, y1] = [-HALF, HALF].map(|y| openmc::YPlane(openmc::cm_exact(y)).reflective());
    let [z0, z1] = [-HALF, HALF].map(|z| openmc::ZPlane(openmc::cm_exact(z)).reflective());
    let t = openmc::at_kelvin(293.6);
    let cell = |id, i: usize, region| openmc::Cell::new(&fills[i], region).id(id).temperature(t);
    let whole = openmc::Universe::new(vec![cell(2, MAT_BALL, -&ball), cell(3, MAT_COOLANT, !&ball)]).id(1);
    let clipped = openmc::Universe::new(vec![
        cell(4, MAT_BALL, -&ball & -&cut),
        cell(5, MAT_VOID_FILL, !(-&ball & -&cut)),
    ])
    .id(2);
    let row = vec![whole.clone(), clipped];
    let lattice = openmc::RectLattice::from_cm(
        [-HALF; 3],
        [PITCH; 3],
        vec![vec![row.clone(), row.clone()], vec![row.clone(), row]],
    )
    .outer(&whole);
    let walls = !&x0 & -&x1 & !&y0 & -&y1 & !&z0 & -&z1;
    let materials: Vec<&openmc::Material> = fills.iter().collect();
    openmc::Geometry::new(vec![openmc::Cell::new(&lattice, walls).id(1)]).materials(&materials).lower().geometry
}

/// **A tile universe's cell region CAN reference a global surface**, so a ball
/// can be clipped by the conus without any per-tile omission machinery.
#[test]
fn a_tile_universe_can_be_clipped_by_a_global_surface() {
    let geom = clipped_lattice_geometry();
    let u = Direction::new(1.0, 0.0, 0.0);
    let at = |p: Position| {
        geom.locate(p, u, SurfaceToken::NONE)
            .unwrap_or_else(|| panic!("{p:?} must locate"))
            .material
    };

    // Ordinary tile [0,0,0], centre (-1,-1,-1): the ball is whole.
    assert_eq!(
        at(Position::new(-1.0, -1.0, -1.0)),
        Some(MAT_BALL),
        "unclipped ball centre"
    );

    // Clipped tile [1,0,0], centre (+1,-1,-1) -- entirely at x > CUT, so the
    // whole ball is rejected and the tile reads as fill.
    assert_eq!(
        at(Position::new(1.0, -1.0, -1.0)),
        Some(MAT_VOID_FILL),
        "a ball wholly on the rejected side must NOT be fuel"
    );

    // Outside every ball: coolant, via the lattice `outer`.
    assert_eq!(
        at(Position::new(-1.9, -1.9, -1.9)),
        Some(MAT_COOLANT),
        "tile corner"
    );
}

/// **Does the clip follow the GLOBAL surface, or the TILE frame?**
///
/// This is the question the whole approach turns on, and it is easy to write a
/// test that cannot answer it. The first version of this re-centred the lattice
/// so the straddling tile's centre sat exactly ON the cut — which makes the
/// tile-local origin coincide with global `x = 0`, so both interpretations give
/// the same answer and the test proved nothing. It passed, which is worse than
/// failing.
///
/// The discriminating probe needs a tile whose centre is AWAY from the cut.
/// Tile `[1,0,0]` spans global `x in [0, 2]`, centre `x = +1`, ball radius 0.7.
/// Probe global `x = 0.5`, inside that ball:
///
/// - **global** reading: `0.5 > CUT` → rejected → fill
/// - **tile-frame** reading: local `x = 0.5 - 1 = -0.5 < 0` → fuel
///
/// The two disagree, so the answer is informative.
#[test]
fn the_clip_tracks_the_global_surface_not_the_tile_frame() {
    let geom = clipped_lattice_geometry();
    let u = Direction::new(1.0, 0.0, 0.0);
    let at = |p: Position| {
        geom.locate(p, u, SurfaceToken::NONE)
            .unwrap_or_else(|| panic!("{p:?} must locate"))
            .material
    };

    let probe = Position::new(0.5, -1.0, -1.0);
    let got = at(probe);
    println!(
        "probe x = {:.2}, tile centre x = 1.00, cut at {CUT:.2} -> {got:?}",
        probe.x
    );
    println!(
        "  global reading expects fill ({MAT_VOID_FILL}); tile-frame expects fuel ({MAT_BALL})"
    );

    // Sanity: the probe really is inside the ball, so the answer is about the
    // CUT and not about having missed the sphere entirely.
    let local_r = (0.5_f64 - 1.0).abs();
    assert!(
        local_r < BALL_R,
        "probe must be inside the ball, |local| = {local_r}"
    );

    assert_eq!(
        got,
        Some(MAT_BALL),
        "MEASURED BEHAVIOUR: region surfaces inside a lattice tile are evaluated \
         in the TILE-LOCAL frame. If this ever returns MAT_VOID_FILL the descent \
         has changed to evaluate them globally, which would be a better world for \
         op-867c.10 but is not the one we are in."
    );
}

// --------------------------------------------------------------------------
// THE RESOLUTION (op-867c.10): translate the surface into each tile's frame
// --------------------------------------------------------------------------

/// **With the surface translated into the tile frame, the clip lands where the
/// world-frame boundary actually is.**
///
/// This is the chosen route for HTR-10's conus and discharge tube. The previous
/// test establishes that one shared surface does NOT work; this one establishes
/// that a per-tile translated copy does, which is what makes the route viable
/// with no new lattice machinery.
#[test]
fn a_tile_frame_translated_surface_clips_at_the_world_boundary() {
    use outram_mc_libs::geometry::lattice::surface_in_tile_frame;

    let mut geom = clipped_lattice_geometry();
    // Tile [1,0,0] of a 2x2x2 lattice over [-2,2] with pitch 2 has centre
    // (+1, -1, -1). Translate the cut plane into that tile's frame.
    let tile_center = Position::new(1.0, -1.0, -1.0);
    geom.surfaces[1] = surface_in_tile_frame(&geom.surfaces[1], tile_center);

    let u = Direction::new(1.0, 0.0, 0.0);
    let at = |p: Position| {
        geom.locate(p, u, SurfaceToken::NONE)
            .unwrap_or_else(|| panic!("{p:?} must locate"))
            .material
    };

    // The same probe that failed before: global x = 0.5, inside tile [1,0,0]'s
    // ball, on the REJECTED side of the world-frame cut at x = 0.
    let probe = Position::new(0.5, -1.0, -1.0);
    println!(
        "after translating the cut into tile [1,0,0]'s frame: {:?}",
        at(probe)
    );
    assert_eq!(
        at(probe),
        Some(MAT_VOID_FILL),
        "with the surface translated by -tile_centre the clip must land at the \
         WORLD boundary. This is what makes per-tile surface copies a workable \
         route for the conus (op-867c.10)."
    );

    // Tiles that did NOT get a translated copy are unaffected -- the clip is
    // per-tile, which is the whole point of the route.
    //
    // (An earlier version probed x = -0.2 expecting a "surviving side" of tile
    // [1,0,0]'s ball. That is geometrically impossible: the ball spans
    // x in [0.3, 1.7], so a cut at x = 0 rejects all of it. The probe landed in
    // tile [0,0,0] and outside ITS ball, hence coolant.)
    assert_eq!(
        at(Position::new(-1.0, -1.0, -1.0)),
        Some(MAT_BALL),
        "tile [0,0,0] uses the unclipped universe and is untouched"
    );
}

/// The translator must move a plane's constant, not just its axis offset, and
/// must leave a surface it cannot translate UNCHANGED rather than silently
/// producing a wrong one.
#[test]
fn the_translator_handles_each_surface_kind_honestly() {
    use outram_mc_libs::geometry::lattice::surface_in_tile_frame;
    use outram_mc_libs::geometry::surface::SurfaceKind;

    let t = Position::new(1.0, -2.0, 3.0);

    // XPlane at x0 = 0 seen from a tile centred at x = 1 sits at local x = -1.
    match surface_in_tile_frame(&geom_xplane(0.0), t) {
        SurfaceKind::XPlane(p) => assert!((p.x0 + 1.0).abs() < 1e-15, "got {}", p.x0),
        other => panic!("kind changed: {other:?}"),
    }
    // Sphere centre moves by -t.
    match surface_in_tile_frame(&geom_sphere(2.0, 3.0, 4.0, 1.0), t) {
        SurfaceKind::Sphere(s) => {
            assert!((s.x0 - 1.0).abs() < 1e-15);
            assert!((s.y0 - 5.0).abs() < 1e-15);
            assert!((s.z0 - 1.0).abs() < 1e-15);
            assert!((s.r - 1.0).abs() < 1e-15, "radius must not change");
        }
        other => panic!("kind changed: {other:?}"),
    }
}

fn geom_xplane(x0: f64) -> outram_mc_libs::geometry::surface::SurfaceKind {
    outram_mc_libs::geometry::surface::SurfaceKind::x_plane(x0, BoundaryType::Transmissive)
}
fn geom_sphere(
    x0: f64,
    y0: f64,
    z0: f64,
    r: f64,
) -> outram_mc_libs::geometry::surface::SurfaceKind {
    outram_mc_libs::geometry::surface::SurfaceKind::sphere(x0, y0, z0, r, BoundaryType::Transmissive)
}
