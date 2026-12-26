//! GitHub #467: `outrammc::Model::run` returned `k = 0 ± 0` when the fission bank
//! died before the active generations. OpenMC aborts there
//! (`synchronize_bank`, `src/eigenvalue.cpp:122`, `fatal_error("No fission
//! sites banked ...")`); `outrammc::Model::run` now returns `EmptyFissionBank`
//! and `outrammc::Model::run` panics with the same message.
//!
//! Methodology: a 0.3 cm bare HEU sphere (Godiva composition, CORE data),
//! far below the 8.74 cm critical radius, run with 3 histories per
//! generation. Seeds are scanned until one loses its bank before the last
//! generation; that seed must give `Err` and a panic, never a `k`. A control
//! (the 8.74 cm sphere at 200 histories) must give `Ok` and the same `k`,
//! bit for bit, as the reviewed driver `outrammc::Model::run`.
//!
//! Result (2026-11-14): see the issue for the seed found and the numbers.
//!
//! Second part (GitHub #467, remaining entry points): `outrammc::Model::run`,
//! `_par` and `_hybrid` report the same failure on the same tiny sphere, and
//! on the 8.74 cm control return `Ok` with `k` bit-identical to the plain
//! drivers. A bank that empties in the LAST generation (one generation
//! requested) is an error too.

#![cfg(feature = "std")] // needs files, threads or reports (gh:#1605)

use outram_mc_libs::geometry::cell::{inside, outside, CellFill};
use outram_mc_libs::geometry::cell::Cell;
use outram_mc_libs::geometry::geometry::Geometry;
use outram_mc_libs::geometry::position::Position;
use outram_mc_libs::geometry::surface::{BoundaryType, SurfaceKind};
use outram_mc_libs::geometry::universe::Universe;
use outram_mc_libs::material::material::{Material, NuclideComponent};
use outram_mc_libs::material::nuclide::Nuclide;
use outram_mc_libs::physics::keff::KeffSettings;
use outram_mc_libs::physics::compute::ThreadCount;
use outram_mc_libs::physics::transport_csg::{
    SourceBox,
};

fn heu_sphere(r: f64) -> (Geometry, Vec<Material>, Vec<Nuclide>, SourceBox) {
    let nuclides = vec![
        Nuclide::from_core("U234").unwrap(),
        Nuclide::from_core("U235").unwrap(),
        Nuclide::from_core("U238").unwrap(),
    ];
    let heu = Material::from_components(1, "HEU", vec![
            NuclideComponent::new(0, 4.9184e-4),
            NuclideComponent::new(1, 4.4994e-2),
            NuclideComponent::new(2, 2.4984e-3),
        ], 293.6);
    let geom = Geometry::new(vec![SurfaceKind::sphere(0.0, 0.0, 0.0, r, BoundaryType::Vacuum)], vec![Cell::material(
            1,
            inside(0).tokens(),
            0,
            293.6,
        )], vec![Universe::new(0, vec![0])], vec![], 0);
    let h = r / 3f64.sqrt();
    let sb = SourceBox { lower: Position::new(-h, -h, -h), upper: Position::new(h, h, h) };
    (geom, vec![heu], nuclides, sb)
}

#[test]
fn an_empty_fission_bank_is_an_error_not_k_zero() {
    let (geom, mats, nucs, sb) = heu_sphere(0.3);
    let mut found = None;
    for seed in 1..=50_u64 {
        let settings = KeffSettings::new(3, 2, 3).seed(seed);
        if let Err(e) = outram_mc_libs::outrammc::Model::from_parts(&geom, &mats, sb, &settings).run_tallied(&nucs, None) {
            assert!(e.generations_completed < e.generations_requested);
            assert_eq!(e.generations_requested, 5);
            assert!(e.to_string().contains("No fission sites banked"));
            println!(
                "seed {seed}: bank empty after {} of {} generations; partial k_mean {}",
                e.generations_completed, e.generations_requested, e.partial.k_mean
            );
            found = Some(settings);
            break;
        }
    }
    let settings = found.expect("a 0.3 cm HEU sphere at 3 histories keeps its bank for 50 seeds");
    let panicked = std::panic::catch_unwind(|| {
        match outram_mc_libs::outrammc::Model::from_parts(&geom, &mats, sb, &settings).run(&nucs) { Ok(r) => r, Err(e) => panic!("{e}") }
    });
    assert!(panicked.is_err(), "outrammc::Model::run must not return a k for an empty bank");
}

#[test]
fn a_surviving_bank_is_unchanged_bit_for_bit() {
    let (geom, mats, nucs, sb) = heu_sphere(8.74);
    let settings = KeffSettings::new(200, 2, 3).seed(3);
    let ok = outram_mc_libs::outrammc::Model::from_parts(&geom, &mats, sb, &settings).run_tallied(&nucs, None).expect("bank survives");
    let reference = match outram_mc_libs::outrammc::Model::from_parts(&geom, &mats, sb, &settings).sequential().run(&nucs) { Ok(r) => r, Err(e) => panic!("{e}") };
    assert_eq!(ok.k_by_generation, reference.k_by_generation);
    assert_eq!(ok.k_mean.to_bits(), reference.k_mean.to_bits());
}

fn tiny(seed: u64) -> KeffSettings {
    KeffSettings::new(3, 2, 3).seed(seed)
}

fn control() -> KeffSettings {
    KeffSettings::new(200, 2, 3).seed(3)
}

#[test]
fn seq_reports_the_empty_bank_like_try_run_keff_csg() {
    let (geom, mats, nucs, sb) = heu_sphere(0.3);
    let mut errs = 0;
    for seed in 1..=50_u64 {
        let s = tiny(seed);
        let a = outram_mc_libs::outrammc::Model::from_parts(&geom, &mats, sb, &s).sequential().run_tallied(&nucs, None);
        let b = outram_mc_libs::outrammc::Model::from_parts(&geom, &mats, sb, &s).run_tallied(&nucs, None);
        // Same run (single thread), so same verdict, same generation count.
        match (a, b) {
            (Err(a), Err(b)) => {
                assert_eq!(a.generations_completed, b.generations_completed);
                assert!(a.to_string().contains("No fission sites banked"));
                errs += 1;
            }
            (Ok(a), Ok(b)) => assert_eq!(a.k_mean.to_bits(), b.k_mean.to_bits()),
            _ => panic!("seed {seed}: seq and outrammc::Model::run disagree"),
        }
    }
    assert!(errs > 0, "no seed of 50 lost its bank");
}

#[test]
fn par_reports_the_empty_bank() {
    let (geom, mats, nucs, sb) = heu_sphere(0.3);
    let tc = ThreadCount::Fixed(2);
    let err = (1..=50_u64)
        .find_map(|seed| {
            outram_mc_libs::outrammc::Model::from_parts(&geom, &mats, sb, &tiny(seed)).threads(tc).run_tallied(&nucs, None)
                .err()
        })
        .expect("a 0.3 cm sphere at 3 histories loses its bank under the parallel driver");
    assert!(err.generations_completed < err.generations_requested);
    assert!(err.to_string().contains("No fission sites banked"));

    let (geom, mats, nucs, sb) = heu_sphere(8.74);
    let ok = outram_mc_libs::outrammc::Model::from_parts(&geom, &mats, sb, &control()).threads(tc).run_tallied(&nucs, None)
        .expect("bank survives");
    let plain = match outram_mc_libs::outrammc::Model::from_parts(&geom, &mats, sb, &control()).threads(tc).run(&nucs) { Ok(r) => r, Err(e) => panic!("{e}") };
    assert_eq!(ok.k_by_generation, plain.k_by_generation);
    assert_eq!(ok.k_mean.to_bits(), plain.k_mean.to_bits());
}

#[test]
fn hybrid_reports_the_empty_bank() {
    let (geom, mats, nucs, sb) = heu_sphere(0.3);
    let err = (1..=50_u64)
        .find_map(|seed| {
            outram_mc_libs::outrammc::Model::from_parts(&geom, &mats, sb, &tiny(seed)).run_tallied(&nucs, None).err()
        })
        .expect("a 0.3 cm sphere at 3 histories loses its bank under the hybrid driver");
    assert!(err.to_string().contains("No fission sites banked"));

    let (geom, mats, nucs, sb) = heu_sphere(8.74);
    let ok = outram_mc_libs::outrammc::Model::from_parts(&geom, &mats, sb, &control()).run_tallied(&nucs, None)
        .expect("bank survives");
    let plain = match outram_mc_libs::outrammc::Model::from_parts(&geom, &mats, sb, &control()).run(&nucs) { Ok(r) => r, Err(e) => panic!("{e}") };
    assert_eq!(ok.k_by_generation, plain.k_by_generation);
    assert_eq!(ok.k_mean.to_bits(), plain.k_mean.to_bits());
}

#[test]
fn seq_control_is_bit_identical() {
    let (geom, mats, nucs, sb) = heu_sphere(8.74);
    let ok = outram_mc_libs::outrammc::Model::from_parts(&geom, &mats, sb, &control()).sequential().run_tallied(&nucs, None)
        .expect("bank survives");
    let plain = match outram_mc_libs::outrammc::Model::from_parts(&geom, &mats, sb, &control()).sequential().run(&nucs) { Ok(r) => r, Err(e) => panic!("{e}") };
    assert_eq!(ok.k_by_generation, plain.k_by_generation);
    assert_eq!(ok.k_mean.to_bits(), plain.k_mean.to_bits());
}

/// One generation requested: the bank of the only (= last) generation is
/// empty, the driver ends "normally" with `k = 0`, and that is an error.
///
/// **CHANGED 2026-12-19:** ~~seed 1~~ the first seed in 1..=50 whose single
/// generation banks nothing, as the other tests here pick theirs. Seed 1
/// banked nothing under the deleted Outram seeding; under OpenMC's (the only
/// one now) it gives `k = 0.152`. Only the setup moved; the assertion did not.
///
/// **CHANGED 2026-12-23:** `run` itself now returns the error (the
/// `outrammc::Model` refactor), so the lenient `k = [0.0]` result it used to
/// give is gone; both entry points are asserted to fail alike.
#[test]
fn a_bank_that_dies_in_the_last_generation_is_an_error() {
    let (geom, mats, nucs, sb) = heu_sphere(0.3);
    let one_gen = |seed: u64| KeffSettings::new(3, 0, 1).seed(seed);
    let s = match (1..=50_u64).find(|&seed| {
        outram_mc_libs::outrammc::Model::from_parts(&geom, &mats, sb, &one_gen(seed)).sequential().run(&nucs).is_err()
    }) {
        Some(seed) => one_gen(seed),
        None => panic!("setup: no seed of 50 banks nothing in a 0.3 cm sphere at 3 histories"),
    };
    let plain = outram_mc_libs::outrammc::Model::from_parts(&geom, &mats, sb, &s).sequential().run(&nucs).unwrap_err();
    assert_eq!((plain.generations_completed, plain.generations_requested), (0, 1));
    let e = outram_mc_libs::outrammc::Model::from_parts(&geom, &mats, sb, &s).run_tallied(&nucs, None).unwrap_err();
    assert_eq!((e.generations_completed, e.generations_requested), (0, 1));
}

/// gh:#2197: `source_only_fissionable: false` places sites where OpenMC's
/// unrestricted `box` source does, fuel or not. The box here lies wholly in the
/// void around a fuel sphere, so the default keeps no point and the
/// unrestricted source keeps them all.
#[test]
fn an_unrestricted_source_keeps_points_outside_the_fuel() {
    use outram_mc_libs::physics::transport_csg::CsgPowerIteration;
    let (_, mats, nucs, _) = heu_sphere(8.74);
    let void = Geometry::new(
        vec![
            SurfaceKind::sphere(0.0, 0.0, 0.0, 8.74, BoundaryType::Transmissive),
            SurfaceKind::sphere(0.0, 0.0, 0.0, 20.0, BoundaryType::Vacuum),
        ],
        vec![
            Cell::material(1, inside(0).tokens(), 0, 293.6),
            Cell { fill: CellFill::Void, ..Cell::material(2, (outside(0) & inside(1)).tokens(), 0, 293.6) },
        ],
        vec![Universe::new(0, vec![0, 1])],
        vec![],
        0,
    );
    let in_void = SourceBox { lower: Position::new(10.0, 0.0, 0.0), upper: Position::new(11.0, 1.0, 1.0) };
    let sites = |only| {
        let settings = KeffSettings { n_particles: 5, source_only_fissionable: only, ..KeffSettings::default() };
        CsgPowerIteration::new(&void, &mats, &nucs, in_void, &settings).source_sites().len()
    };
    assert_eq!((sites(true), sites(false)), (0, 5));
}
