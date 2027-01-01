//! **k is bit-identical on every CPU route with the union-grid lookup**
//! (gh:#1295).
//!
//! # Methodology
//!
//! HIGH-tier Godiva (ENDF/B-VIII.0 U-234, U-235, U-238 from
//! `reference-data/endf/`, RECONR/BROADR at 0.001, 293.6 K, ICSBEP atom
//! densities from `vv::godiva`) is run twice per route at one seed, with the
//! nuclides at `SpeedTier::Fast` (the union-grid lookup, `material::log_grid`)
//! and at `SpeedTier::Standard` (the per-reaction search, the oracle). The
//! routes are the ones the issue names, which all read cross sections through
//! the same `Nuclide` lookup:
//!
//! - `run_keff` on `CpuSingleThread` (`run_keff_cpu_single`) and on
//!   `CpuMultiThread(3)` (`run_keff_cpu_multi`);
//! - `outrammc::Model::run` (3 threads) on a vacuum sphere of the same radius;
//! - `run_keff_delta_in` (3 threads) on a sphere of the same radius,
//!   delta tracking against a majorant built from each tier's own nuclides.
//!   `DeltaDomain::Sphere` is **reflective**, so this route's k is near
//!   Godiva's `k_inf` (~2.27), not its `k_eff`; it is here for the lookup, not
//!   the benchmark.
//!
//! Pass: `k_mean` and `k_std` bit-identical between the tiers on each route.
//! 400 histories x [4 inactive + 6 active]: enough collisions to reach every
//! lookup path many thousands of times; the k value itself is not judged.
//!
//! # Results
//!
//! 2026-11-24 (Intel Xeon @ 2.10 GHz, 4 logical cores, 15 GB, Linux 6.18, CPU
//! only): all four routes bit-identical, `Fast` = `Standard`:
//!
//! | route | k_mean +- k_std |
//! |---|---|
//! | `run_keff` single | 0.992178 +- 0.013743 |
//! | `run_keff` multi(3) | 1.033633 +- 0.020705 |
//! | `outrammc::Model::run`(3) | 1.033160 +- 0.024461 |
//! | `run_keff_delta_in`(3), reflective | 2.280468 +- 0.037692 |
//!
//! (400 histories: the values are noisy and are not a benchmark result.) The
//! timing on the full 5000 x [40 + 120] run is in
//! `docs/profiling/log_grid_index_1295.md`.
#![cfg(feature = "std")] // reads ENDF tapes, threads (gh:#1605)

use outram_mc_libs::outrammc as openmc;
use njoy_outram_park_fork::reference_data::reference_endf;
use outram_mc_libs::geometry::geometry::Geometry;
use outram_mc_libs::geometry::position::Position;
use outram_mc_libs::geometry::surface::BoundaryType;
use outram_mc_libs::material::nuclide::Nuclide;
use outram_mc_libs::material::speed::SpeedTier;
use outram_mc_libs::pebble_beds::delta_tracking::Majorant;
use outram_mc_libs::pebble_beds::keff_delta::{run_keff_delta_in, DeltaDomain};
use outram_mc_libs::physics::keff::{ComputeType, KeffResult, KeffSettings, ThreadCount};
use outram_mc_libs::physics::transport_csg::{SourceBox};
use outram_mc_libs::vv::godiva;
use petir::mathf::RealMath;

/// `Model::new` with the nuclides numbered as `nuclides` lists them.
fn model(
    geometry: openmc::Geometry,
    nuclides: &[outram_mc_libs::material::nuclide::Nuclide],
    source: outram_mc_libs::physics::transport_csg::SourceBox,
    settings: &outram_mc_libs::physics::keff::KeffSettings,
) -> openmc::Model {
    let names: Vec<&str> = nuclides.iter().map(|n| n.name.as_str()).collect();
    openmc::Model::new(geometry.nuclide_order(&names), openmc::Settings::from_keff(settings, source))
}

fn sphere_model(r_cm: f64, fill: &openmc::Material) -> openmc::Geometry {
    outram_mc_libs::vv::one_sphere_geometry(r_cm, BoundaryType::Vacuum, Some(fill), Some(godiva::TEMPERATURE_K))
}

fn sphere(r_cm: f64) -> Geometry {
    outram_mc_libs::vv::one_sphere(r_cm, BoundaryType::Vacuum, true, Some(godiva::TEMPERATURE_K))
}

fn grid() -> Vec<f64> {
    let (lo, hi) = (1.0e-5_f64, 2.0e7_f64);
    (0..512).map(|i| (lo.r_ln() + (hi.r_ln() - lo.r_ln()) * i as f64 / 511.0).r_exp()).collect()
}

/// `(k_mean, k_std)` of each route for one tier's nuclides.
fn routes(nucs: &[Nuclide]) -> Vec<(&'static str, KeffResult)> {
    let r = godiva::RADIUS_CM;
    let mat = godiva::material();
    let base = KeffSettings { temperature_k: godiva::TEMPERATURE_K, ..KeffSettings::new(400, 4, 6) };
    let single = KeffSettings { compute: ComputeType::CpuSingleThread, ..base.clone() };
    let multi = KeffSettings { compute: ComputeType::CpuMultiThread(ThreadCount::Fixed(3)), ..base.clone() };
    let src = SourceBox { lower: Position::new(-3.0, -3.0, -3.0), upper: Position::new(3.0, 3.0, 3.0) };
    let mats = [mat.clone()];
    let maj = Majorant::over_indices(&mats, &[0], nucs, &grid(), 0.1);
    let zone = move |p: Position| if p.x * p.x + p.y * p.y + p.z * p.z <= r * r { Some(0) } else { None };
    vec![
        ("run_keff single", outram_mc_libs::outrammc::BareSphere::new(r, &mat, &single).run(nucs)),
        ("run_keff multi(3)", outram_mc_libs::outrammc::BareSphere::new(r, &mat, &multi).run(nucs)),
        ("outrammc::Model::run(3)", match model(sphere_model(r, &godiva::NUCLIDES.iter().fold(openmc::Material::new("Godiva HEU"), |m, &(name, _, n)| m.add_nuclide(name, n))), nucs, src, &base).threads(ThreadCount::Fixed(3)).run(nucs) { Ok(r) => r, Err(e) => panic!("{e}") }),
        (
            "run_keff_delta_in(3)",
            run_keff_delta_in(DeltaDomain::Sphere { radius: r }, &mats, nucs, &maj, zone, &outram_mc_libs::physics::keff::KeffSettings { compute: outram_mc_libs::physics::compute::ComputeType::CpuMultiThread(ThreadCount::Fixed(3)), ..base.clone() }),
        ),
    ]
}

#[test]
fn every_cpu_route_gives_the_same_k_with_the_union_grid_lookup() {
    let mut fast = Vec::new();
    for (name, file, _) in godiva::NUCLIDES.iter() {
        let Some(p) = reference_endf(file) else {
            eprintln!("SKIP: {file} absent");
            return;
        };
        fast.push(Nuclide::from_endf_file_with_speed(&p, name, godiva::TEMPERATURE_K, SpeedTier::Fast).expect("nuclide"));
    }
    let standard: Vec<Nuclide> = fast.iter().cloned().map(|n| n.with_speed(SpeedTier::Standard)).collect();
    for ((name, a), (_, b)) in routes(&fast).into_iter().zip(routes(&standard)) {
        println!("{name}: fast k = {:.6} +- {:.6}, standard k = {:.6} +- {:.6}", a.k_mean, a.k_std, b.k_mean, b.k_std);
        assert_eq!(a.k_mean.to_bits(), b.k_mean.to_bits(), "{name}: k_mean differs");
        assert_eq!(a.k_std.to_bits(), b.k_std.to_bits(), "{name}: k_std differs");
    }
}
