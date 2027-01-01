//! **Delta-tracking audit, 2026-10-06** (gh:#599): one test per suspected
//! defect, each written so that it can fail.
//!
//! Every test compares delta tracking with the unbiased reference it must
//! reproduce: surface tracking on the identical geometry (OpenMC's method), or
//! an exact invariance. The model is small and uses LOW-tier
//! (`Nuclide::from_core`, windowed multipole) data so the whole file runs in
//! seconds; LOW-tier data is also the tier whose cross sections depend on the
//! material temperature, which two of the tests need.
//!
//! Methodology, predictions and results are in each test's doc comment.

#![cfg(feature = "std")] // needs files, threads or reports (gh:#1605)

#[path = "common/named_material.rs"]
mod named_material;
use named_material::named_material_in;
use outram_mc_libs::outrammc as openmc;
use petir::mathf::RealMath;
use std::time::Instant;

use outram_mc_libs::geometry::geometry::Geometry;
use outram_mc_libs::geometry::position::Position;
use outram_mc_libs::material::cell_temperature::REBOUND_MAJORANT_MARGIN;
use outram_mc_libs::material::material::Material;
use outram_mc_libs::material::nuclide::Nuclide;
use outram_mc_libs::pebble_beds::delta_tracking::Majorant;
use outram_mc_libs::pebble_beds::keff_delta::{run_keff_delta_in, DeltaDomain};
use outram_mc_libs::physics::keff::{ComputeType, KeffResult, KeffSettings};
use outram_mc_libs::physics::transport_csg::{SourceBox};
use outram_mc_libs::tally::filter::FilterKind;
use outram_mc_libs::tally::tally::{ScoreType, Tally, TallyBin};

const T_COLD: f64 = 293.6;
const T_HOT: f64 = 1200.0;

fn nuclides() -> Vec<Nuclide> {
    ["U235", "U238", "C0"]
        .iter()
        .map(|n| Nuclide::from_core(n).expect("embedded evaluation"))
        .collect()
}

/// Fuel (LEU in graphite), graphite, dilute graphite "gas".
fn materials(t: f64) -> Vec<Material> {
    vec![
        named_material_in(&["U235", "U238", "C0"], 1, "fuel", &[("U235", 4.0e-4), ("U238", 4.0e-3), ("C0", 5.0e-2)], t),
        named_material_in(&["U235", "U238", "C0"], 2, "graphite", &[("C0", 8.0e-2)], t),
        named_material_in(&["U235", "U238", "C0"], 3, "dilute gas", &[("C0", 1.0e-5)], t),
    ]
}

fn log_grid(n: usize) -> Vec<f64> {
    let (lo, hi) = (1.0e-5_f64, 2.0e7_f64);
    (0..n)
        .map(|i| (lo.r_ln() + (hi.r_ln() - lo.r_ln()) * i as f64 / (n - 1) as f64).r_exp())
        .collect()
}

/// What fills the middle shell of [`shells`].
#[derive(Clone, Copy)]
enum Middle {
    Graphite,
    Void,
}

/// A reflective sphere of radius `r_out` holding three concentric zones:
/// fuel (r < 2), the `middle` shell (2 < r < 3), dilute gas (3 < r < r_out).
/// `delta` decides whether the root cell declares delta tracking against
/// majorant 0; the geometry is otherwise identical.
fn shells(r_out: f64, middle: Middle, delta: bool, fills: &[openmc::Material]) -> openmc::Geometry {
    shells_at(r_out, middle, delta, None, fills)
}

/// [`shells`] with every material cell declaring `cell_t` (`None`: unset).
fn shells_at(r_out: f64, middle: Middle, delta: bool, cell_t: Option<f64>, fills: &[openmc::Material]) -> openmc::Geometry {
    // Cell temperatures are unset (`None`) unless given: every test here sets
    // the temperature on the MATERIAL. Since GitHub #313 a declared cell
    // temperature overrides the material's, so the former literal 293.6 K
    // turned the hot-material runs cold while the majorant was still built over
    // the hot materials (2432 violations, 2026-11-14).
    let outer = openmc::Sphere(openmc::cm_exact(r_out)).reflective();
    let inner = openmc::Sphere(openmc::cm_exact(2.0));
    let mid = openmc::Sphere(openmc::cm_exact(3.0));
    let declared = |cell: openmc::Cell| match cell_t {
        Some(t) => cell.temperature(openmc::at_kelvin(t)),
        None => cell,
    };
    let shell = !&inner & -&mid;
    let middle_cell = match middle {
        Middle::Graphite => declared(openmc::Cell::new(&fills[1], shell).id(11)),
        Middle::Void => openmc::Cell::new(openmc::Fill::Void, shell).id(11),
    };
    let universe = openmc::Universe::new(vec![
        declared(openmc::Cell::new(&fills[0], -&inner).id(10)),
        middle_cell,
        declared(openmc::Cell::new(&fills[2], !&mid).id(12)),
    ])
    .id(1);
    // Id 13 so that, in id order, the root comes after the leaves: the cell
    // filters below name the leaves 0, 1, 2 and the root 3.
    let mut root = openmc::Cell::new(&universe, -&outer).id(13);
    if delta {
        root = root.delta_tracked(0);
    }
    openmc::Geometry::new(vec![root]).materials(&[&fills[0], &fills[1], &fills[2]]).in_id_order()
}

/// `Model::new` with the nuclides numbered as `nucs` lists them. No cell
/// temperature is declared unless a test gives one, so the default is the
/// materials' own.
fn run_model(
    geometry: openmc::Geometry,
    nucs: &[Nuclide],
    source: SourceBox,
    settings: &KeffSettings,
) -> openmc::Model {
    let names: Vec<&str> = nucs.iter().map(|n| n.name.as_str()).collect();
    let mut run = openmc::Settings::from_keff(settings, source);
    let geometry = geometry.nuclide_order(&names);
    run.temperature.default_kelvin = geometry.clone().lower().materials[0].temperature_kelvin;
    openmc::Model::new(geometry, run)
}

fn settings(n: usize, inactive: usize, active: usize, run_t: f64, seed: u64) -> KeffSettings {
    KeffSettings {
        temperature_k: run_t,
        compute: ComputeType::CpuSingleThread,
        // The pins were recorded with the source restricted to fissionable
        // material, the default until 2026-12-23 (now OpenMC's: unrestricted).
        source_only_fissionable: true,
        ..KeffSettings::new(n, inactive, active).seed(seed)
    }
}

fn cube(h: f64) -> SourceBox {
    SourceBox {
        lower: Position::new(-h, -h, -h),
        upper: Position::new(h, h, h),
    }
}

fn z(a: &KeffResult, b: &KeffResult) -> (f64, f64) {
    let dk = (a.k_mean - b.k_mean) * 1.0e5;
    let s = (a.k_std.r_powi(2) + b.k_std.r_powi(2)).sqrt() * 1.0e5;
    (dk, dk.abs() / s.max(1.0e-12))
}

/// **D1: `keff_delta` must not read the run temperature.**
///
/// Since GitHub #313 (2026-09-30) the CSG drivers take every temperature from
/// the MATERIAL: the cross sections of a multipole nuclide are broadened at
/// it, and its free-gas target moves at it (`transport_csg.rs`, "THE
/// COLLISION MATERIAL'S OWN TEMPERATURE"). `KeffSettings::temperature_k` is
/// read by nothing (`tests/temperature_precedence.rs`).
///
/// Methodology: an infinite medium of the fuel material at 1200 K
/// (reflective sphere, r = 10 cm, LOW-tier U-235/U-238/C), delta-tracked by
/// `run_keff_delta_in`, 1000 × [5 + 20], seed 7. Two arms differ ONLY in
/// `KeffSettings::temperature_k` (1200 K and 293.6 K). Pass: bit-identical
/// `k`. The flight already uses the material's temperature
/// (`macro_xs_total_urr`), so before the fix the flight and the collision
/// partition disagreed whenever the two temperatures differed.
///
/// Prediction (before running): FAILS on the pre-audit kernel, which passed
/// the run temperature to `xs_at_energy` and `free_gas_kt` at the collision;
/// the 293.6 K arm should read a higher `k` (less Doppler capture in the
/// partition) by O(1000) pcm.
///
/// Results (2026-10-06, release, i9-13900K; gh:#720): before the fix the
/// arms differed in the bits (1200 K run 0.917517 ± 0.009973, 293.6 K run
/// 0.915830 ± 0.011633); the worth, measured by
/// [`keff_delta_run_temperature_worth`] at 8 seeds per arm, was
/// **+1053 ± 131 pcm (8.0 σ)**, the cold run higher, as predicted. After the
/// fix: bit-identical, k = 0.917517 ± 0.009973 in both.
#[test]
fn keff_delta_ignores_the_run_temperature() {
    let nucs = nuclides();
    let mats = materials(T_HOT);
    let maj = Majorant::from_materials(&mats[..1], &nucs, &log_grid(1024), 0.1);
    let domain = DeltaDomain::Sphere { radius: 10.0 };
    let fuel = |_p: Position| Some(0_usize);
    let hot = run_keff_delta_in(domain, &mats, &nucs, &maj, fuel, &outram_mc_libs::physics::keff::KeffSettings { compute: outram_mc_libs::physics::compute::ComputeType::CpuSingleThread, ..settings(1000, 5, 20, T_HOT, 7).clone() });
    let cold = run_keff_delta_in(domain, &mats, &nucs, &maj, fuel, &outram_mc_libs::physics::keff::KeffSettings { compute: outram_mc_libs::physics::compute::ComputeType::CpuSingleThread, ..settings(1000, 5, 20, T_COLD, 7).clone() });
    let (dk, zz) = z(&cold, &hot);
    println!(
        "keff_delta, materials at {T_HOT} K: run T {T_HOT} K k = {:.6} ± {:.6}; run T {T_COLD} K k = {:.6} ± {:.6}; {dk:+.0} pcm ({zz:.1} σ)",
        hot.k_mean, hot.k_std, cold.k_mean, cold.k_std
    );
    assert_eq!(
        hot.k_mean.to_bits(),
        cold.k_mean.to_bits(),
        "the run temperature moved keff_delta's k by {dk:+.0} pcm: the collision \
         must use the material's temperature, as the CSG drivers do (GitHub #313)"
    );
}

/// **D2: a void cell inside a delta-tracked region must be crossed, not lost.**
///
/// Methodology: the three-shell reflective sphere (r = 5 cm) with the middle
/// shell (2 < r < 3) a VOID cell (`CellFill::Void`). Surface tracking (the
/// reference) against the hybrid driver with the whole sphere delta-tracked,
/// 1000 × [5 + 20], seed 11. Pass: `|Δk| < 4 σ` combined, and the hybrid
/// arm's `k` must not be catastrophically low.
///
/// Prediction (before running): FAILS on the pre-audit kernel. Its
/// `material_at` closure maps a void cell to `None`, which
/// `bounded_delta_flight_visiting` reports as `Exhausted`, and the driver
/// scores that as a leak: every neutron with a tentative site in the shell is
/// silently killed in a reflective (leak-free) model.
///
/// Results (2026-10-06, gh:#719): before the fix surface 0.956113 ± 0.007873,
/// hybrid **0.018987 ± 0.000990** (−93 713 pcm, 118 σ) — the prediction held.
/// After: hybrid 0.979272 ± 0.009189 (+2316 pcm, 1.9 σ), passes.
#[test]
fn a_void_cell_inside_a_delta_region_is_crossed() {
    let nucs = nuclides();
    let mats = materials(T_COLD);
    let maj = Majorant::over_indices(&mats, &[0, 2], &nucs, &log_grid(1024), 0.1);
    let s = settings(1000, 5, 20, T_COLD, 11);
    let surf = match run_model(shells(5.0, Middle::Void, false, &mats), &nucs, cube(5.0), &s).run(&nucs) { Ok(r) => r, Err(e) => panic!("{e}") };
    let hyb = match run_model(shells(5.0, Middle::Void, true, &mats), &nucs, cube(5.0), &s).majorants(std::slice::from_ref(&maj)).run(&nucs) { Ok(r) => r, Err(e) => panic!("{e}") };
    let (dk, zz) = z(&hyb, &surf);
    println!(
        "void shell: surface k = {:.6} ± {:.6}, hybrid k = {:.6} ± {:.6}, {dk:+.0} pcm ({zz:.1} σ); hybrid virtual {}",
        surf.k_mean, surf.k_std, hyb.k_mean, hyb.k_std, hyb.virtual_collisions
    );
    assert!(
        hyb.virtual_collisions > 0,
        "the delta region was never entered"
    );
    assert!(
        zz < 4.0,
        "a void cell inside a delta region changed k by {dk:+.0} pcm ({zz:.1} σ)"
    );
}

/// **D3: a majorant built at one temperature is not a bound at another.**
///
/// Methodology: LOW-tier (multipole) fuel, whose `Σ_t` is Doppler-broadened
/// at the material temperature. `Majorant::bounding` (the construction that
/// is a bound by construction on pointwise data, gh:#585) over the fuel at
/// 293.6 K, 4096 bins × 16 subsamples, margin 0.05. The SAME majorant is then
/// audited (`Majorant::audit`, 200 001 log energies + breakpoints) against
/// the fuel at 293.6 K and at 1200 K.
///
/// Prediction (before running): at 293.6 K the worst ratio is ≤ 1; at 1200 K
/// Doppler broadening raises the resonance wings above the cold majorant, so
/// the worst ratio exceeds 1. That is a silent bias for any caller that
/// changes a material temperature after building the majorant (nee_soon's
/// `DirectCoupling::with_majorants` does exactly that each outer iteration),
/// which is why the transport must COUNT such sites rather than clamp them.
///
/// Results (2026-10-06, gh:#721): cold fuel worst 0.9893 at 1.598e4 eV;
/// fuel at 1200 K worst **1.3425 at 6.47 eV** (the U-238 6.67 eV wing). The
/// prediction held.
#[test]
fn a_cold_majorant_does_not_bound_hot_multipole_data() {
    let nucs = nuclides();
    let cold = materials(T_COLD);
    let hot = materials(T_HOT);
    let maj = Majorant::bounding(&cold[..1], &nucs, 1.0e-5, 2.0e7, 4096, 16, 0.05);
    let a_cold = maj.audit(&cold[..1], &nucs, 1.0e-5, 2.0e7, 200_000);
    let a_hot = maj.audit(&hot[..1], &nucs, 1.0e-5, 2.0e7, 200_000);
    println!(
        "cold majorant vs cold fuel: worst Σ_t/Σ_maj {:.4} at {:.4e} eV; vs fuel at {T_HOT} K: worst {:.4} at {:.4e} eV",
        a_cold.worst_ratio, a_cold.energy_ev, a_hot.worst_ratio, a_hot.energy_ev
    );
    assert!(
        a_cold.worst_ratio <= 1.0,
        "the cold majorant must bound the cold fuel"
    );
    assert!(
        a_hot.worst_ratio > 1.0,
        "expected the cold majorant to under-bound the hot fuel somewhere; if it \
         bounds it everywhere, the temperature hazard this test documents is not \
         real for this data"
    );
}

/// Flux and total by the three leaf cells × 2 groups.
fn cell_tally() -> Tally {
    Tally::new(7, "cells", vec![
            FilterKind::cell(vec![0, 1, 2]),
            FilterKind::energy(vec![1.0e-5, 0.625, 2.0e7]),
        ], vec![ScoreType::Flux, ScoreType::Total])
}

/// **D7: a `Cell` filter inside a delta region bins each tentative site in
/// the cell that holds it** — or, equivalently, every scored site lies in the
/// flight's starting cell.
///
/// gh:#598 left "the tentative estimator bins a `Cell` filter by the flight's
/// starting cell" as not done. Whether that is a defect depends on whether a
/// scored site can lie outside that cell. The hybrid driver scores only sites
/// before `d_bound`, the nearest surface over EVERY coordinate level, so no
/// scored site can leave the starting leaf cell. This test makes that claim
/// falsifiable.
///
/// Methodology: the three-shell reflective sphere (r = 5 cm, graphite middle
/// shell), 2000 × [5 + 20], seed 3. Surface tracking with track-length
/// tallies (the OpenMC estimator) against the hybrid driver with the
/// tentative-collision estimator, per cell and group: flux per source
/// neutron and `Σ_t = total/flux`. Pass: every flux within 4 σ and every
/// `Σ_t` within 4 σ (σ of the ratio taken as the quadrature sum, ignoring
/// the positive flux/rate correlation, so conservative).
///
/// Prediction (before running): passes. A defect would show as flux moved
/// from the graphite and gas shells into the fuel (the starting cell of a
/// fission-born flight) and as each cell's `Σ_t` drifting toward its
/// neighbours'.
///
/// Results (2026-10-06): passes; all six cell × group fluxes within 1.7 σ
/// and every `Σ_t` within 0.3 σ of surface track length (k surface
/// 1.153553 ± 0.006071, hybrid 1.150624 ± 0.005819). Not a defect today; it
/// would become one if gh:#722 lets flights run past the nearest surface.
#[test]
fn cell_filter_in_a_delta_region_matches_surface_track_length() {
    let nucs = nuclides();
    let mats = materials(T_COLD);
    let maj = Majorant::over_indices(&mats, &[0, 1, 2], &nucs, &log_grid(1024), 0.1);
    let s = settings(2000, 5, 20, T_COLD, 3);
    let n = 20_u64;
    let mut t_surf = cell_tally();
    let surf = match run_model(shells(5.0, Middle::Graphite, false, &mats), &nucs, cube(5.0), &s).run_tallied(&nucs, Some(&mut t_surf)) { Ok(r) => r, Err(e) => panic!("{e}") };
    let mut t_hyb = cell_tally();
    let hyb = match run_model(shells(5.0, Middle::Graphite, true, &mats), &nucs, cube(5.0), &s).majorants(std::slice::from_ref(&maj)).run_tallied(&nucs, Some(&mut t_hyb)) { Ok(r) => r, Err(e) => panic!("{e}") };
    println!(
        "k: surface {:.6} ± {:.6}, hybrid {:.6} ± {:.6}",
        surf.k_mean, surf.k_std, hyb.k_mean, hyb.k_std
    );
    for c in 0..3 {
        for g in 0..2 {
            let i = (c * 2 + g) * 2;
            let (fs, fh) = (&t_surf.bins[i], &t_hyb.bins[i]);
            let (xs, xh) = (&t_surf.bins[i + 1], &t_hyb.bins[i + 1]);
            let sf = (fs.mean(n), fs.mean(n) * fs.rel_std_dev(n));
            let hf = (fh.mean(n), fh.mean(n) * fh.rel_std_dev(n));
            let zf = (hf.0 - sf.0).abs() / (sf.1.r_hypot(hf.1)).max(1.0e-300);
            let sig = |f: &TallyBin, x: &TallyBin| {
                let v = x.mean(n) / f.mean(n);
                (v, v * f.rel_std_dev(n).r_hypot(x.rel_std_dev(n)))
            };
            let (ss, hs) = (sig(fs, xs), sig(fh, xh));
            let zs = (hs.0 - ss.0).abs() / (ss.1.r_hypot(hs.1)).max(1.0e-300);
            println!(
                "cell {c} group {g}: flux surface {:.5e} hybrid {:.5e} ({zf:.2} σ) | Σ_t surface {:.5} hybrid {:.5} ({zs:.2} σ)",
                sf.0, hf.0, ss.0, hs.0
            );
            assert!(zf < 4.0, "cell {c} group {g}: flux {zf:.2} σ apart");
            assert!(zs < 4.0, "cell {c} group {g}: Σ_t {zs:.2} σ apart");
        }
    }
}

/// **D4: does the hybrid driver's delta tracking skip internal surfaces?**
///
/// The point of delta tracking is to stream through internal surfaces
/// without stopping at them (`TrackingMethod`, `distance_out_of_level`). The
/// hybrid driver bounds every flight by `d_bound`, the nearest surface over
/// EVERY level, so it stops at each internal surface just as surface tracking
/// does and pays the virtual collisions on top.
///
/// Methodology: the three-shell reflective sphere, 2000 × [5 + 20], seed 5,
/// one thread; wall time of surface tracking and of the hybrid driver with
/// the whole sphere delta-tracked; the number of real collisions in each.
/// Reported, not gated on time (a timing gate is host-dependent); the gate is
/// only that `k` agrees within 4 σ.
///
/// Prediction (before running): the hybrid arm is SLOWER than surface
/// tracking, not faster, on a model whose internal surfaces it should skip.
///
/// Results (2026-10-06, gh:#722; Intel i9-13900K, 16 logical cores, 62.5 GiB,
/// Linux, CPU only, 1 thread, machine loaded by a parallel test suite):
/// surface 8.97 s, hybrid 22.29 s (2.48x); a second run 7.00 s / 16.14 s
/// (2.31x). Equal real collisions (3 668 614 vs 3 667 458), 39.4 M virtual;
/// k 1.155194 ± 0.007045 vs 1.150512 ± 0.005564 (0.5 σ).
#[test]
fn hybrid_cost_against_surface_tracking() {
    let nucs = nuclides();
    let mats = materials(T_COLD);
    let maj = Majorant::over_indices(&mats, &[0, 1, 2], &nucs, &log_grid(1024), 0.1);
    let s = settings(2000, 5, 20, T_COLD, 5);
    let t0 = Instant::now();
    let surf = match run_model(shells(5.0, Middle::Graphite, false, &mats), &nucs, cube(5.0), &s).run(&nucs) { Ok(r) => r, Err(e) => panic!("{e}") };
    let t_surf = t0.elapsed().as_secs_f64();
    let t0 = Instant::now();
    let hyb = match run_model(shells(5.0, Middle::Graphite, true, &mats), &nucs, cube(5.0), &s).majorants(std::slice::from_ref(&maj)).run(&nucs) { Ok(r) => r, Err(e) => panic!("{e}") };
    let t_hyb = t0.elapsed().as_secs_f64();
    let (dk, zz) = z(&hyb, &surf);
    println!(
        "hardware: {}",
        outram_mc_libs::perf_report::HardwareInfo::detect().headline()
    );
    println!(
        "surface: {t_surf:.2} s, k {:.6} ± {:.6}, {} collisions | hybrid: {t_hyb:.2} s, k {:.6} ± {:.6}, {} collisions, {} virtual | {dk:+.0} pcm ({zz:.1} σ) | time ratio hybrid/surface {:.2}",
        surf.k_mean, surf.k_std, surf.collisions, hyb.k_mean, hyb.k_std, hyb.collisions, hyb.virtual_collisions, t_hyb / t_surf
    );
    assert!(
        zz < 4.0,
        "hybrid and surface disagree: {dk:+.0} pcm ({zz:.1} σ)"
    );
}

/// **D1 worth, measured before the fix** (ignored: a measurement, ~5 min).
///
/// Methodology: as [`keff_delta_ignores_the_run_temperature`] at
/// 4000 × [10 + 40], 8 seeds per arm (seeds 1..=8), materials at 1200 K; arm
/// A run temperature 1200 K, arm B 293.6 K. Reports the pooled mean of each
/// arm and the difference with its standard error (seed-to-seed sd /√8 per
/// arm, combined in quadrature). After the fix the difference is exactly
/// zero by construction (the test above pins bit identity), so this only
/// prices the defect on the pre-fix kernel.
#[test]
#[ignore]
fn keff_delta_run_temperature_worth() {
    let nucs = nuclides();
    let mats = materials(T_HOT);
    let maj = Majorant::from_materials(&mats[..1], &nucs, &log_grid(1024), 0.1);
    let domain = DeltaDomain::Sphere { radius: 10.0 };
    let fuel = |_p: Position| Some(0_usize);
    let arm = |run_t: f64| -> Vec<f64> {
        (1..=8)
            .map(|seed| {
                run_keff_delta_in(domain, &mats, &nucs, &maj, fuel, &outram_mc_libs::physics::keff::KeffSettings { compute: outram_mc_libs::physics::compute::ComputeType::CpuSingleThread, ..settings(4000, 10, 40, run_t, seed).clone() })
                .k_mean
            })
            .collect()
    };
    let stats = |v: &[f64]| {
        let n = v.len() as f64;
        let m = v.iter().sum::<f64>() / n;
        let sd = (v.iter().map(|x| (x - m).r_powi(2)).sum::<f64>() / (n - 1.0)).sqrt();
        (m, sd / n.sqrt())
    };
    let (a, b) = (arm(T_HOT), arm(T_COLD));
    let ((ma, sa), (mb, sb)) = (stats(&a), stats(&b));
    let d = (mb - ma) * 1.0e5;
    let s = sa.r_hypot(sb) * 1.0e5;
    println!(
        "run T {T_HOT} K: k = {ma:.6} ± {sa:.6}; run T {T_COLD} K: k = {mb:.6} ± {sb:.6}; difference {d:+.0} ± {s:.0} pcm ({:.1} σ)",
        d.abs() / s
    );
}

/// **D3 fix: the transport COUNTS sites where the majorant fails to bound
/// `Σ_t`** (`KeffResult::majorant_violations`, gh:#721) instead of clamping
/// them silently.
///
/// Methodology: the three-shell reflective sphere with every material at
/// 1200 K (LOW-tier, Doppler-broadened at the material temperature), hybrid
/// driver, 500 × [2 + 5], seed 13. Arm A: majorant built over the 1200 K
/// materials. Arm B: majorant built over the same materials at 293.6 K, then
/// the materials heated (the `DirectCoupling::with_majorants` pattern).
/// Pass: A reports 0 violations and 0 delta-lost histories; B reports > 0
/// violations. Counting draws no random number, so neither arm's history
/// changes because of it.
///
/// Results (2026-10-06): hot majorant 0 violations, 0 delta-lost (k 1.076684
/// ± 0.035910); cold majorant on the hot materials **94 502 violations**,
/// 0 delta-lost (k 1.069428 ± 0.029139; the bias is not resolved at this
/// size, which is why the count, not k, is the instrument).
#[test]
fn majorant_violations_are_counted_not_hidden() {
    let nucs = nuclides();
    let hot = materials(T_HOT);
    let cold = materials(T_COLD);
    let s = settings(500, 2, 5, T_HOT, 13);
    let run = |maj: Majorant| {
        match run_model(shells(5.0, Middle::Graphite, true, &hot), &nucs, cube(5.0), &s).majorants(std::slice::from_ref(&maj)).run(&nucs) { Ok(r) => r, Err(e) => panic!("{e}") }
    };
    let a = run(Majorant::over_indices(
        &hot,
        &[0, 1, 2],
        &nucs,
        &log_grid(1024),
        0.1,
    ));
    let b = run(Majorant::over_indices(
        &cold,
        &[0, 1, 2],
        &nucs,
        &log_grid(1024),
        0.0,
    ));
    println!(
        "hot majorant: k {:.6} ± {:.6}, {} violations, {} delta-lost, {} virtual | cold majorant on hot materials: k {:.6} ± {:.6}, {} violations, {} delta-lost",
        a.k_mean, a.k_std, a.majorant_violations, a.delta_lost, a.virtual_collisions,
        b.k_mean, b.k_std, b.majorant_violations, b.delta_lost
    );
    assert_eq!(
        a.majorant_violations, 0,
        "a majorant built on the run's materials was violated"
    );
    assert_eq!(a.delta_lost, 0);
    assert!(
        b.majorant_violations > 0,
        "a cold majorant on hot multipole materials should be violated somewhere"
    );
}

/// **A delta-tracked cell that declares a temperature is bounded by its
/// majorant** (gh:#1577). Since gh:#313 the drivers transport a rebound copy
/// of the material at the cell's temperature; a majorant built by the caller
/// over the ORIGINAL materials need not bound it.
///
/// Methodology: the three-shell reflective sphere, materials at 1200 K
/// (LOW-tier), every material cell declaring 293.6 K, the whole sphere
/// delta-tracked against `Majorant::over_indices` over the 1200 K materials
/// (1024 log points, margin 0.1: the reproducer of the issue). Part 1 audits
/// that majorant (`Majorant::audit`, 200 001 energies + breakpoints) against
/// the 293.6 K copies, with and without `Majorant::widened_over`. Part 2 runs
/// the hybrid driver and the surface-tracking driver on the same geometry,
/// 1000 x [5 + 20], seeds 31..=35 (5 seeds), and compares k per seed and
/// pooled. Pass: widened audit <= 1 and the original's > 1 (the hazard is
/// real); 0 violations and 0 delta-lost on every seed; pooled |z| <= 2.
///
/// Prediction (before running): original majorant under-bounds the cold copy
/// (Doppler peaks are higher cold); widened 0 violations, 0 delta-lost, and
/// k agreeing with surface tracking, ~68 % of seeds within 1 sigma, pooled
/// |z| < 2. Before the fix: 2432 violations on the issue's 500 x [2 + 5] run.
///
/// Results: see the gh:#1577 comment (printed by this test).
#[test]
fn declared_cell_temperature_is_bounded_by_the_majorant() {
    let nucs = nuclides();
    let hot = materials(T_HOT);
    let cold = materials(T_COLD);
    let maj = Majorant::over_indices(&hot, &[0, 1, 2], &nucs, &log_grid(1024), 0.1);
    let wide = maj.widened_over(&cold, &nucs, REBOUND_MAJORANT_MARGIN);
    let a_orig = maj.audit(&cold, &nucs, 1.0e-5, 2.0e7, 200_000);
    let a_wide = wide.audit(&cold, &nucs, 1.0e-5, 2.0e7, 200_000);
    let a_hot = wide.audit(&hot, &nucs, 1.0e-5, 2.0e7, 200_000);
    println!(
        "audit vs 293.6 K copies: original worst {:.4} at {:.4e} eV; widened worst {:.4}; widened vs the 1200 K originals worst {:.4}",
        a_orig.worst_ratio, a_orig.energy_ev, a_wide.worst_ratio, a_hot.worst_ratio
    );
    assert!(
        a_orig.worst_ratio > 1.0,
        "the 1200 K majorant should under-bound the 293.6 K copies somewhere"
    );
    assert!(a_wide.worst_ratio <= 1.0, "widened majorant under-bounds the copies");
    assert!(a_hot.worst_ratio <= 1.0, "widening lowered the original bound");

    let (mut within1, mut within2) = (0, 0);
    let (mut dk_sum, mut var_sum) = (0.0, 0.0);
    for seed in 31..=35_u64 {
        let s = settings(1000, 5, 20, T_HOT, seed);
        let surf = match hot_materials_cold_cells(false, &hot, &nucs, &s).run(&nucs) { Ok(r) => r, Err(e) => panic!("{e}") };
        let hyb = match hot_materials_cold_cells(true, &hot, &nucs, &s).majorants(std::slice::from_ref(&maj)).run(&nucs) { Ok(r) => r, Err(e) => panic!("{e}") };
        let (dk, zz) = z(&hyb, &surf);
        println!(
            "seed {seed}: surface k = {:.6} ± {:.6}; hybrid k = {:.6} ± {:.6}; {dk:+.0} pcm ({zz:.2} σ); {} violations, {} delta-lost, {} virtual",
            surf.k_mean, surf.k_std, hyb.k_mean, hyb.k_std,
            hyb.majorant_violations, hyb.delta_lost, hyb.virtual_collisions
        );
        assert_eq!(hyb.majorant_violations, 0, "seed {seed}");
        assert_eq!(hyb.delta_lost, 0, "seed {seed}");
        assert!(hyb.virtual_collisions > 0, "the delta region was never entered");
        within1 += usize::from(zz <= 1.0);
        within2 += usize::from(zz <= 2.0);
        dk_sum += dk;
        var_sum += (surf.k_std.r_powi(2) + hyb.k_std.r_powi(2)) * 1.0e10;
    }
    let pooled = (dk_sum / 5.0).abs() / (var_sum.sqrt() / 5.0);
    println!("5 seeds: |z| <= 1 on {within1}, <= 2 on {within2}; pooled |z| = {pooled:.2}");
    assert!(pooled <= 2.0, "pooled |z| = {pooled:.2}");
}

/// The case of gh:#1577: cells at [`T_COLD`] over the materials in `hot`.
/// `Model::new` takes a material's temperature from its cells, so the hot
/// materials are put back afterwards.
fn hot_materials_cold_cells(
    delta: bool,
    hot: &[openmc::Material],
    nucs: &[Nuclide],
    settings: &KeffSettings,
) -> openmc::Model {
    let geometry = shells_at(5.0, Middle::Graphite, delta, Some(T_COLD), hot);
    let mut model = run_model(geometry, nucs, cube(5.0), settings);
    model.materials = hot.to_vec();
    model
}

/// **No cell declares a temperature: the driver is bit for bit what it was**
/// (gh:#1577). Methodology: the delta-tracked three-shell sphere at 1200 K,
/// cells unset (`None`) or declaring 1200 K (equal to the material, so the
/// binding returns `None` too), hybrid driver, 500 x [2 + 5], seed 13,
/// majorant over the 1200 K materials. Pass: the two arms are bit-identical
/// and equal the k recorded from the pre-fix build (`PRE_FIX_K_BITS`).
///
/// **RE-PINNED 2026-12-19.** The two-arm equality is unchanged; the recorded
/// value moved twice, causes separated by running with only the first applied:
/// `46cc01d9f` (OpenMC seeding is the only seeding, maintainer direction)
/// took k `0x3ff10a447f99fca8` (1.065007), 1 894 512 virtual collisions, to
/// `0x3ff15e302735d2d3` (1.085495), 1 796 021; then `bcc63cfc0` /
/// `5694a3c2f` (OpenMC track parity: no nudge on a transmissive crossing,
/// the S(alpha,beta) draw) to `0x3ff10c7fd61f5138` (1.065552), 2 084 393.
/// The test prints no k_std, so the size of the moves in sigma is not stated.
///
/// **RE-PINNED 2026-12-24 (gh:#2201):** no absorption variate when the
/// absorption cross section is zero (`0b457a2b9`; putting the old draw back
/// returns the old values): k `0x3ff10a93b5da5d5a` (1.065082), 1 687 741
/// virtual, to `0x3ff18101f3627443` (1.093996), 2 549 356. A 64-seed study of
/// the same kind of run (`delta_tracking_bit_identity.rs`) finds no bias.
#[test]
fn unbound_cells_leave_the_delta_driver_bit_identical() {
    let nucs = nuclides();
    let hot = materials(T_HOT);
    let maj = Majorant::over_indices(&hot, &[0, 1, 2], &nucs, &log_grid(1024), 0.1);
    let s = settings(500, 2, 5, T_HOT, 13);
    let run = |cell_t: Option<f64>| {
        match run_model(shells_at(5.0, Middle::Graphite, true, cell_t, &hot), &nucs, cube(5.0), &s).majorants(std::slice::from_ref(&maj)).run(&nucs) { Ok(r) => r, Err(e) => panic!("{e}") }
    };
    let (a, b) = (run(None), run(Some(T_HOT)));
    println!(
        "k bits: unset {:#018x} ({:.6}), 1200 K {:#018x}; virtual {} / {}",
        a.k_mean.to_bits(), a.k_mean, b.k_mean.to_bits(), a.virtual_collisions, b.virtual_collisions
    );
    assert_eq!(a.k_mean.to_bits(), b.k_mean.to_bits());
    assert_eq!(a.virtual_collisions, b.virtual_collisions);
    assert_eq!(a.k_mean.to_bits(), PRE_FIX_K_BITS, "k moved from the pre-#1577 build");
    assert_eq!(a.virtual_collisions, PRE_FIX_VIRTUAL);
}

/// ~~`0x3ff1_0c7f_d61f_5138` (1.0655516)~~ re-pinned 2026-12-20 (gh:#2150):
/// the CSG drivers bank with OpenMC's `keff` and average k as OpenMC does, so
/// the sites, and the mean, moved (1.0655516 -> 1.0384740). Both arms still
/// equal each other, which is what this test is about.
///
/// ~~`0x3ff0_9d96_dccb_1025` (1.0384740), `2_000_022` virtual~~ **RE-PINNED
/// 2026-12-22 (gh:#2150):** the reflective wall now leaves the particle on the
/// surface and reflects as OpenMC does, and the extra-neutron channel draws as
/// OpenMC does, so the random walk differs (k 1.0384740 -> 1.0810556 on this
/// 3 500-history run). Checked at 5000 x [10 + 60], seed 13, cells unset:
/// delta-tracked k = 1.062657 +- 0.002026 after, 1.064002 +- 0.001956 before
/// (-134 +- 282 pcm); surface-tracked 1.064101 +- 0.002654 after. No lost
/// particles, no majorant violations. The move is noise, not a shift.
///
/// ~~`0x3ff1_4c00_e748_5ce8` (1.0810556), `2_175_036` virtual~~ **RE-PINNED
/// 2026-12-23 (gh:#2201):** the initial source samples as OpenMC does (Watt,
/// was a fixed 2 MeV; `cc6ff987d`), so the walk differs: k 1.065082,
/// 1 687 741 virtual on the same 3 500 histories. Both arms still equal each
/// other.
/// **RE-PINNED 2026-12-29 (gh:#2234):** was `0x3ff1_8101_f362_7443`
/// (1.093996), `2_549_356` virtual; now k 1.051871, `2_191_809` virtual.
/// Causes: `9b496b75a` (gh:#722, delta flights stop only at the delta
/// region's boundary), then `ea5398b11` and `6b09ba91d` (windowed
/// multipole follows OpenMC). Both arms still equal each other.
const PRE_FIX_K_BITS: u64 = 0x3ff0_d477_2a63_5ab2;
/// ~~`2_084_393`, `2_000_022`~~ re-pinned 2026-12-22, same cause as the k above.
const PRE_FIX_VIRTUAL: u64 = 2_191_809;

/// **Control for gh:#1577: the violation rate of an ordinary majorant with no
/// rebinding.** Materials at 293.6 K, cells unset, majorant built over those
/// same materials as the caller does (`over_indices`, 1024 log points, margin
/// 0.1), seeds 31..=35, 1000 x [5 + 20]. This is the baseline against which
/// the rebound arm of [`declared_cell_temperature_is_bounded_by_the_majorant`]
/// is read: a violation count the rebinding did not cause is not the
/// rebinding's. Prints only; asserts nothing.
#[test]
fn control_ordinary_majorant_violation_rate() {
    let nucs = nuclides();
    let cold = materials(T_COLD);
    let maj = Majorant::over_indices(&cold, &[0, 1, 2], &nucs, &log_grid(1024), 0.1);
    for seed in 31..=35_u64 {
        let hyb = match run_model(shells_at(5.0, Middle::Graphite, true, None, &cold), &nucs, cube(5.0), &settings(1000, 5, 20, T_COLD, seed)).majorants(std::slice::from_ref(&maj)).run(&nucs) { Ok(r) => r, Err(e) => panic!("{e}") };
        println!(
            "control seed {seed}: k = {:.6} ± {:.6}, {} violations, {} delta-lost, {} virtual",
            hyb.k_mean, hyb.k_std, hyb.majorant_violations, hyb.delta_lost, hyb.virtual_collisions
        );
    }
}
