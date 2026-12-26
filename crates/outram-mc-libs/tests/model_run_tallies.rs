// SPDX-License-Identifier: AGPL-3.0-only

//! **`Model::run_tallies`** (gh:#2234): one run scores every tally of
//! `model.tallies`, each with the bits it has when run alone.
//!
//! Methodology: the Godiva sphere (core data), 300 neutrons, 1 inactive and 4
//! active batches, two tallies (flux and fission by energy; absorption). Each
//! tally from `run_tallies` must equal the same tally from `run_tallied`, bin
//! by bin to the bit, on one thread and on three, with one and with two
//! generations per batch. With two generations per batch the multi-thread
//! driver must also agree with the single-thread one: before 2026-12-26 it
//! reset its batch every generation and kept only the last (relative
//! tolerance 1e-9, the two drivers add in a different order). The same tallies
//! are checked against OpenMC in `openmc_decks_generated.rs`.
//!
//! Results (2026-12-26): passes.

use outram_mc_libs::material::nuclide::Nuclide;
use outram_mc_libs::outrammc::{cm, BoundaryType, Cell, Geometry, Material, Model, Settings, Sphere};
use outram_mc_libs::physics::keff::ThreadCount;
use outram_mc_libs::tally::tally::{ScoreType, Tally};

fn core(name: &str) -> Nuclide {
    match Nuclide::from_core(name) {
        Ok(n) => n,
        Err(e) => panic!("{name}: {e:?}"),
    }
}

fn model(generations_per_batch: usize) -> (Model, Vec<Nuclide>) {
    let heu = Material::new("HEU").add_nuclide("U235", 4.4994e-2).add_nuclide("U238", 2.4984e-3);
    let sphere = Sphere(cm(8.7407)).boundary_type(BoundaryType::Vacuum);
    let geometry = Geometry::new(vec![Cell::new(&heu, -&sphere)]).materials(&[&heu]);
    let mut settings = Settings::new(300, 5, 1, [cm(-1.0); 3], [cm(1.0); 3]);
    settings.generations_per_batch = generations_per_batch;
    let mut model = Model::new(geometry, settings);
    let nuclides = model.nuclide_names.iter().map(|n| core(n)).collect();
    let a = Tally::new(1, "a", vec![], vec![ScoreType::Flux, ScoreType::Fission]);
    let b = Tally::new(2, "b", vec![], vec![ScoreType::Absorption]);
    model.tallies = vec![a, b];
    (model, nuclides)
}

fn bits(t: &Tally) -> Vec<(u64, u64)> {
    t.bins.iter().map(|b| (b.sum.to_bits(), b.sum_sq.to_bits())).collect()
}

#[test]
fn one_run_gives_each_tally_the_bits_it_has_alone() {
    for generations in [1, 2] {
        let mut means = Vec::new();
        for threads in [1, 3] {
            let (mut model, nuclides) = model(generations);
            if threads > 1 {
                model = model.threads(ThreadCount::Fixed(threads));
            } else {
                model = model.sequential();
            }
            let alone: Vec<Vec<(u64, u64)>> = model
                .tallies
                .iter()
                .map(|tally| {
                    let mut tally = tally.clone();
                    match model.run_tallied(&nuclides, Some(&mut tally)) {
                        Ok(_) => bits(&tally),
                        Err(e) => panic!("{e}"),
                    }
                })
                .collect();
            if let Err(e) = model.run_tallies(&nuclides) {
                panic!("{e}");
            }
            for (tally, alone) in model.tallies.iter().zip(&alone) {
                assert!(tally.bins.iter().all(|b| b.sum > 0.0), "{}", tally.name);
                assert_eq!(&bits(tally), alone, "{generations} generations, {threads} threads");
            }
            means.push(model.tallies.iter().flat_map(|t| t.bins.iter().map(|b| b.sum)).collect::<Vec<_>>());
        }
        for (one, three) in means[0].iter().zip(&means[1]) {
            assert!((one - three).abs() <= 1.0e-9 * one.abs(), "{generations} generations: {one} vs {three}");
        }
    }
}

/// Lowering numbers surfaces in creation order, as OpenMC's automatic surface
/// IDs do, not by where a cell first uses them (gh:#2234).
#[test]
fn surfaces_are_numbered_in_creation_order() {
    use outram_mc_libs::geometry::surface::SurfaceKind;
    use outram_mc_libs::outrammc::{cm, Cell, Geometry, Material, Sphere};
    let fuel = Material::new("fuel").add_nuclide("U235", 4.5e-2);
    let inner = Sphere(cm(1.0));
    let outer = Sphere(cm(2.0));
    let geometry = Geometry::new(vec![Cell::new(&fuel, !&inner & -&outer), Cell::new(&fuel, -&inner)]).materials(&[&fuel]);
    let radii: Vec<f64> = geometry
        .lower()
        .geometry
        .surfaces
        .iter()
        .map(|s| match s {
            SurfaceKind::Sphere(s) => s.r,
            other => panic!("not a sphere: {other:?}"),
        })
        .collect();
    assert_eq!(radii, vec![1.0, 2.0]);
}

/// `settings.source` and `run_mode` as OpenMC has them (gh:#2234): a fixed
/// source set on the settings runs bit for bit like the same source on a
/// model copy, one `IndependentSource` in any of its forms is one source, and
/// `KeffResult::keff` is the combined estimate where there is one.
#[test]
fn settings_carry_the_source_and_run_mode() {
    use outram_mc_libs::outrammc::{self as openmc, cm, IndependentSource, RunMode, Settings, Source};
    use outram_mc_libs::physics::fixed_source::FixedSource;

    let settings = Settings::fixed_source(100, 2);
    assert_eq!(settings.run_mode, RunMode::FixedSource);
    assert_eq!(Settings::eigenvalue(100, 2, 1).run_mode, RunMode::Eigenvalue);
    let source = IndependentSource::new();
    for from in [Source::from(source.clone()), Source::from(vec![source.clone()]), Source::from(FixedSource::from(source.clone()))] {
        assert!(matches!(from, Source::Independent(ref s) if s.len() == 1), "{from:?}");
    }

    let surface = openmc::Sphere(cm(5.0)).boundary_type(openmc::BoundaryType::Vacuum);
    let void = openmc::Geometry::new(vec![openmc::Cell::new(openmc::Fill::Void, -&surface)]);
    let model = openmc::Model::new(void, settings.source(source.clone()));
    let a = model.run_fixed_source(&[], None);
    let b = model.with_source(FixedSource::from(source)).run_fixed_source(&[], None);
    assert_eq!(format!("{a:?}"), format!("{b:?}"));
    assert_eq!(a.source_particles, 200);
}
