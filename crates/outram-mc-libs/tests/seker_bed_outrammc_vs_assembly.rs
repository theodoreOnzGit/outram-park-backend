// SPDX-License-Identifier: AGPL-3.0-only

//! **The `outrammc` Şeker bed against the assembly builder's, bit for bit**
//! (gh:#2234: rewrite the bed, "bit parity must stay in before and after").
//!
//! Methodology: build the same bed twice, one Şeker layer with its TRISO fuel
//! balls, through `pebble_beds::htr10::seker::bed` (`outrammc` universes and a
//! `HexLattice`) and through the assembly builder
//! (`examples/common/seker_bed_model.rs`). Both runs use the builder's
//! nuclides, so only the geometry differs. Pass: every material's atom
//! densities equal to the bit, the same material at 200 000 random points, and `k` of every generation equal to the bit
//! (400 neutrons, 2 inactive, 3 active). A different cell, surface, universe
//! or lattice position moves a particle track, and `k` with it.
//!
//! Results (2026-12-26): passes; 9 materials and 5 generations identical.
//!
//! **CHANGED 2026-12-28:** the densities are compared after OpenMC's `"sum"`
//! step. `outrammc` materials store x / S * S, as OpenMC reads them
//! (`eb1e869c8`, gh:#2234); the assembly builder keeps the number as typed,
//! and buffer carbon differed by 1 ulp. The comparison is still to the bit.
//! Passes: 9 materials and 5 generations identical.

#[path = "../examples/common/seker_bed_model.rs"]
mod old;

use outram_mc_libs::outrammc::assembly::prelude::*;
use outram_mc_libs::pebble_beds::htr10::seker::{self, BedMaterials};
use outram_mc_libs::physics::keff::KeffSettings;

#[test]
fn the_outrammc_bed_gives_the_assembly_builders_bits() {
    let data = match NuclearData::workspace_reference() {
        Ok(d) => d,
        Err(e) => panic!("the workspace's ENDF tapes are tracked: {e:?}"),
    };
    let recipes = old::materials(old::T_K);
    let reflector = old::reflector_materials();
    let layers = 1;
    let core = old::build(data, &recipes, &reflector, &old::FuelBall::Triso, layers, old::T_K);
    let assembled = match core.model.assemble() {
        Ok(a) => a,
        Err(e) => panic!("{e}"),
    };
    let nuclides = match assembled.load_nuclides(core.model.data()) {
        Ok(n) => n,
        Err(e) => panic!("{e:?}"),
    };
    let masses = core.model.data().atomic_masses();
    let materials = match BedMaterials::from_recipes(&recipes, &reflector, &masses, old::T_K) {
        Ok(m) => m,
        Err(e) => panic!("{e}"),
    };
    let new = match seker::bed(&materials, &recipes, layers) {
        Ok(b) => b,
        Err(e) => panic!("{e}"),
    };

    let settings = KeffSettings::new(400, 2, 3).seed(1);
    let before = assembled.to_model(&nuclides, &settings);
    let from_parts = outram_mc_libs::outrammc::Model::from_parts(&assembled.geometry, &assembled.materials, assembled.source_box, &settings);
    let lowered = new.geometry.lower();
    assert_eq!(lowered.materials.len(), assembled.materials.len());
    for (ours, theirs) in lowered.materials.iter().zip(&assembled.materials) {
        let bits = |m: &outram_mc_libs::material::material::Material| {
            m.components.iter().map(|c| c.atom_density.to_bits()).collect::<Vec<_>>()
        };
        // The builder's densities as OpenMC stores them: x / S * S.
        let sum: f64 = theirs.components.iter().map(|c| c.atom_density).sum();
        let as_openmc: Vec<u64> = theirs.components.iter().map(|c| (c.atom_density / sum * sum).to_bits()).collect();
        assert_eq!(bits(ours), as_openmc, "{}", theirs.name);
    }
    let mut after = outram_mc_libs::outrammc::Model::new(new.geometry.clone(), from_parts.settings.clone());
    after.materials = assembled.materials.clone();
    assert_eq!(assembled.source_box.lower.x.to_bits(), new.source_lower[0].to_bits());
    assert_eq!(assembled.source_box.lower.z.to_bits(), new.source_lower[2].to_bits());
    assert_eq!(assembled.source_box.upper.z.to_bits(), new.source_upper[2].to_bits());

    {
        use outram_mc_libs::geometry::cell::SurfaceToken;
        use outram_mc_libs::geometry::position::{Direction, Position};
        let mut seed = 7_u64;
        let mut prn = move || {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            ((seed >> 11) as f64) / ((1u64 << 53) as f64)
        };
        let mut bad = 0;
        for _ in 0..200_000 {
            let p = Position::new((2.0 * prn() - 1.0) * 91.0, (2.0 * prn() - 1.0) * 91.0, -40.0 + 60.0 * prn());
            let at = |g: &outram_mc_libs::geometry::geometry::Geometry| {
                g.locate(p, Direction::new(0.0, 0.0, 1.0), SurfaceToken::NONE).and_then(|q| q.material)
            };
            bad += usize::from(at(&before.geometry) != at(&after.geometry));
        }
        assert_eq!(bad, 0, "points where the two geometries hold different materials");
    }
    let run = |m: &outram_mc_libs::outrammc::Model| match m.run(&nuclides) {
        Ok(r) => r.k_by_generation.iter().map(|k| k.to_bits()).collect::<Vec<_>>(),
        Err(e) => panic!("{e:?}"),
    };
    let (a, b) = (run(&before), run(&after));
    assert_eq!(a.len(), 5);
    assert_eq!(a, b, "k by generation");
}
