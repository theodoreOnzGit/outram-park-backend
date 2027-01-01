// SPDX-License-Identifier: AGPL-3.0-only

//! **The Şeker bed's two versions** (gh:#2234, maintainer 2026-12-27: "a
//! surface track version requiring bit parity and a delta track version with
//! dh universe").
//!
//! Methodology: build one layer both ways, through `seker::bed` (delta) and
//! `seker::bed_surface_tracked`. Pass: both hold the same material at 20 000
//! random points and the surface-tracked one is written as OpenMC `model.xml`.
//! The delta-tracked one needs no XML parity (maintainer 2026-12-27).
//!
//! Results (2026-12-27): passes. **Transport parity of the surface-tracked
//! version with OpenMC has not been run yet.** Research, education and V&V
//! only.

#[path = "../examples/common/seker_bed_model.rs"]
mod old;

use outram_mc_libs::geometry::cell::SurfaceToken;
use outram_mc_libs::geometry::position::{Direction, Position};
use outram_mc_libs::outrammc::{model_xml, Settings};
use outram_mc_libs::pebble_beds::htr10::seker::{self, BedMaterials};

#[test]
fn both_versions_are_the_same_bed_and_the_surface_tracked_one_exports() {
    let recipes = old::materials(old::T_K);
    let reflector = old::reflector_materials();
    let data = match outram_mc_libs::outrammc::assembly::prelude::NuclearData::workspace_reference() {
        Ok(d) => d,
        Err(e) => panic!("the workspace's ENDF tapes are tracked: {e:?}"),
    };
    let materials = match BedMaterials::from_recipes(&recipes, &reflector, &data.atomic_masses(), old::T_K) {
        Ok(m) => m,
        Err(e) => panic!("{e}"),
    };
    let build = |f: fn(&BedMaterials, &_, usize) -> _| match f(&materials, &recipes, 1) {
        Ok(b) => b,
        Err(e) => panic!("{e}"),
    };
    let delta = build(seker::bed);
    let surface = build(seker::bed_surface_tracked);
    let (a, b) = (delta.geometry.lower().geometry, surface.geometry.lower().geometry);

    let mut seed = 7_u64;
    let mut prn = move || {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((seed >> 11) as f64) / ((1u64 << 53) as f64)
    };
    let mut fuelled = 0;
    for _ in 0..20_000 {
        let p = Position::new((2.0 * prn() - 1.0) * 91.0, (2.0 * prn() - 1.0) * 91.0, -40.0 + 60.0 * prn());
        let at = |g: &outram_mc_libs::geometry::geometry::Geometry| {
            g.locate(p, Direction::new(0.0, 0.0, 1.0), SurfaceToken::NONE).and_then(|q| q.material)
        };
        assert_eq!(at(&a), at(&b), "material at {p:?}");
        fuelled += usize::from(at(&a) == Some(4));
    }
    assert!(fuelled > 0, "no point fell in fuel-zone matrix, so the particles were not sampled");

    let mut settings = Settings::eigenvalue(100, 2, 1);
    settings.source = outram_mc_libs::outrammc::SourceBox {
        lower: Position::new(surface.source_lower[0], surface.source_lower[1], surface.source_lower[2]),
        upper: Position::new(surface.source_upper[0], surface.source_upper[1], surface.source_upper[2]),
    }
    .into();
    if let Err(e) = model_xml(&surface.geometry, &settings) {
        panic!("the surface-tracked bed must be written: {e}");
    }
}
