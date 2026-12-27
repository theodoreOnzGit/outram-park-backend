// SPDX-License-Identifier: AGPL-3.0-only

//! **A fissile nuclide written by this workspace's own `.h5` writer, converted
//! and transported** — GitHub #303.
//!
//! The nuclide `Syn` is invented (flat elastic 5 b, capture 1 b, fission 2 b,
//! a 0.5 b `level` channel opening at 1 MeV, nu = 2.5, a Watt spectrum with
//! `a = 0.988 MeV`, `b = 2.249 /MeV`, `U = -20 MeV`). It exists because a real
//! U-235 cannot be written (the writer refuses the rank-2 attributes the
//! continuum laws need) and cannot be converted (those laws are not decoded);
//! `Syn` uses only laws both halves handle, so the whole chain
//! write -> read -> `Nuclide::from_hdf5` -> `run_keff` runs.
//!
//! # Predictions, written before the run
//!
//! - thermal `nu*sigma_f = 2.5 * 2 = 5.0 b` exactly, total 8.0 b;
//! - mean fission energy `3a/2 + a^2 b/4 = 2.031 MeV`, within 3 sigma of 20 000
//!   draws (the restriction `E' <= E - U` does not bite at `U = -20 MeV`);
//! - a fixed-seed short bare-sphere run reproduces `k` bit for bit.
//!
//! # What this does not show
//!
//! It does not compare against another code, and `k` of this invented nuclide
//! is not a benchmark. It shows the converted nuclide's channels and transport
//! plumbing work; the cross-section parity against the ACE route is
//! `nuclide_from_hdf5.rs`.

#![cfg(feature = "std")] // needs files, threads or reports (gh:#1605)

#[path = "common/named_material.rs"]
mod named_material;
use named_material::named_material_in;
use njoy_outram_park_fork::hdf5::nuclide_laws::{
    AngleDistribution, AngleEnergy, EmissionMode, EnergyDist, Function1D, Product, Tabulated1D,
};
use njoy_outram_park_fork::hdf5::nuclide_read::{read_nuclide, ReadDistribution};
use njoy_outram_park_fork::hdf5::nuclide_write::{write_nuclide, NuclideData, ReactionData};
use outram_mc_libs::material::material::Material;
use petir::mathf::RealMath;
use outram_mc_libs::material::nuclide::Nuclide;
use outram_mc_libs::physics::keff::{KeffSettings};
use outram_mc_libs::rng::lcg::prn;

/// `partials` replaces MT=18 by MT=19 (1 b) and MT=20 (1 b and 9 b on
/// alternate grid points), MT=18 staying as their redundant sum.
fn synthetic_fissile_file(partials: bool, tag: &str) -> std::path::PathBuf {
    let n = 60usize;
    let mut energy: Vec<f64> = (0..n)
        .map(|i| 1.0e-5 * (2.0e7_f64 / 1.0e-5).r_powf(i as f64 / (n - 1) as f64))
        .collect();
    let awr = 233.0248;
    let q = -1.0e6;
    let thr = (awr + 1.0) / awr * (-q);
    energy.push(thr);
    energy.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let ti = energy.iter().position(|&e| e == thr).unwrap();
    let (lo, hi) = (energy[0], *energy.last().unwrap());
    let m = energy.len();
    let level_xs: Vec<f64> = (ti..m).map(|i| if i == ti { 0.0 } else { 0.5 }).collect();
    let watt = Product::prompt_neutron(
        AngleEnergy::Uncorrelated {
            angle: None,
            energy: Some(EnergyDist::Watt {
                u: -2.0e7,
                a: Tabulated1D::constant(0.988e6, lo, hi).unwrap(),
                b: Tabulated1D::constant(2.249e-6, lo, hi).unwrap(),
            }),
        },
        lo,
        hi,
    )
    .unwrap();
    let level = Product::prompt_neutron(
        AngleEnergy::Uncorrelated {
            angle: Some(AngleDistribution::isotropic(vec![thr, hi])),
            energy: Some(EnergyDist::Level {
                threshold: thr,
                mass_ratio: (awr / (awr + 1.0)).r_powi(2),
            }),
        },
        thr,
        hi,
    )
    .unwrap();
    let total: Vec<f64> = (0..m)
        .map(|i| 5.0 + 1.0 + 2.0 + if i >= ti { level_xs[i - ti] } else { 0.0 })
        .collect();
    let nu = Product {
        particle: "neutron".into(),
        emission_mode: EmissionMode::Total,
        decay_rate: 0.0,
        yield_: Function1D::Tabulated(Tabulated1D::constant(2.5, lo, hi).unwrap()),
        distribution: vec![AngleEnergy::Uncorrelated {
            angle: Some(AngleDistribution::isotropic(vec![lo, hi])),
            energy: None,
        }],
        applicability: vec![],
    };
    let mut data = NuclideData {
        name: "Syn".into(),
        z: 92,
        a: 233,
        metastable: 0,
        atomic_weight_ratio: awr,
        temperature: "294K".into(),
        kt_ev: 2.53e-2,
        energy: energy.clone(),
        reactions: vec![
            ReactionData {
                mt: 1,
                q_value: 0.0,
                center_of_mass: false,
                xs: total,
                threshold_idx: 0,
                redundant: false,
                products: vec![],
            },
            ReactionData::elastic(
                vec![5.0; m],
                AngleDistribution::isotropic(vec![lo, hi]),
                lo,
                hi,
            )
            .unwrap(),
            ReactionData {
                mt: 51,
                q_value: q,
                center_of_mass: true,
                xs: level_xs,
                threshold_idx: ti as i64,
                redundant: false,
                products: vec![level],
            },
            ReactionData::capture(6.0e6, vec![1.0; m]),
            ReactionData {
                mt: 18,
                q_value: 2.0e8,
                center_of_mass: false,
                xs: vec![2.0; m],
                threshold_idx: 0,
                redundant: false,
                products: vec![watt],
            },
        ],
        total_nu: Some(nu),
        urr: vec![],
    };
    if partials {
        let ramp: Vec<f64> = (0..m).map(partial_20).collect();
        let sum: Vec<f64> = ramp.iter().map(|x| 1.0 + x).collect();
        for r in &mut data.reactions {
            if r.mt == 1 {
                for (t, x) in r.xs.iter_mut().zip(&sum) {
                    *t += x - 2.0;
                }
            }
        }
        if let Some(r) = data.reactions.iter_mut().find(|r| r.mt == 18) {
            let products = std::mem::take(&mut r.products);
            r.redundant = true;
            r.xs = sum;
            for (mt, xs) in [(19, vec![1.0; m]), (20, ramp)] {
                data.reactions.push(ReactionData {
                    mt,
                    q_value: 2.0e8,
                    center_of_mass: false,
                    xs,
                    threshold_idx: 0,
                    redundant: false,
                    products: products.clone(),
                });
            }
        }
    }
    let p = std::env::temp_dir().join(format!("syn_fissile_from_hdf5_{tag}.h5"));
    write_nuclide(&p, &data).expect("write synthetic fissile nuclide");
    p
}

/// Cross sections, nu, the Watt spectrum, and a fixed-seed run.
///
/// # Results (2026-11-14)
///
/// Printed by the test.
#[test]
fn a_fissile_nuclide_from_the_writer_converts_and_transports() {
    let p = synthetic_fissile_file(false, "a");
    let read = read_nuclide(&p).expect("read");
    let _ = std::fs::remove_file(&p);
    let n = Nuclide::from_hdf5(&read, "Syn").expect("from_hdf5");

    let x = n.xs_at_energy(2.53e-2, 293.6);
    assert_eq!((x.elastic, x.fission), (5.0, 2.0));
    assert!((x.total - 8.0).abs() < 1e-12, "total {}", x.total);
    assert!((x.nu_fission - 5.0).abs() < 1e-12, "nu_fission {}", x.nu_fission);
    let y = n.xs_at_energy(2.0e6, 293.6);
    assert!((y.inelastic - 0.5).abs() < 1e-12, "inelastic {}", y.inelastic);

    let mut seed = 12_345_u64;
    let m = 20_000usize;
    let (mut s, mut s2) = (0.0, 0.0);
    for _ in 0..m {
        let e = n.sample_fission_energy(2.53e-2, &mut seed);
        s += e;
        s2 += e * e;
    }
    let mean = s / m as f64;
    let sem = ((s2 / m as f64 - mean * mean) / m as f64).sqrt();
    let expect = 1.5 * 0.988e6 + 0.988e6 * 0.988e6 * 2.249e-6 / 4.0;
    println!("Watt mean {mean:.0} +- {sem:.0} eV, expected {expect:.0}");
    assert!((mean - expect).abs() < 3.0 * sem, "mean {mean} vs {expect}");

    let material = named_material_in(&["Syn"], 1, "syn", &[("Syn", 0.04)], 293.6);
    let run = |seed: u64| {
        let settings = KeffSettings { temperature_k: 293.6, ..KeffSettings::new(400, 5, 10).seed(seed) };
        outram_mc_libs::outrammc::BareSphere::new(12.0, &material, &settings).run(std::slice::from_ref(&n)).k_mean
    };
    let (k1, k2) = (run(7), run(7));
    println!("short bare-sphere run, seed 7: k = {k1:.5}");
    assert!(k1.is_finite() && k1 > 0.3 && k1 < 3.0, "k = {k1}");
    assert_eq!(k1.to_bits(), k2.to_bits(), "a fixed seed must reproduce k exactly");
}

/// gh:#2201: the partial fission reaction is picked on the interpolated cross
/// sections, as OpenMC's `sample_fission` (`src/physics.cpp:607-619`), not on
/// interpolated shares.
///
/// # Results (2026-12-23)
///
/// 2000 seeds at a midpoint where the two rules give MT=19 shares of 1/6 and
/// 0.3: every pick matches the cross-section rule.
#[test]
fn partial_fission_is_picked_on_interpolated_cross_sections() {
    let p = synthetic_fissile_file(true, "partials");
    let read = read_nuclide(&p);
    let _ = std::fs::remove_file(&p);
    let read = match read {
        Ok(r) => r,
        Err(e) => panic!("the file just written must read back: {e:?}"),
    };
    let n = match Nuclide::from_hdf5(&read, "Syn") {
        Ok(n) => n,
        Err(e) => panic!("the synthetic nuclide must convert: {e:?}"),
    };
    let grid = read.energy.values().next().cloned().unwrap_or_default();
    let e = 0.5 * (grid[10] + grid[11]);
    let other = 0.5 * (partial_20(10) + partial_20(11));
    let mut first = 0;
    for start in 1..=2000u64 {
        let (mut a, mut b) = (start, start);
        let xi = prn(&mut a);
        let expect = usize::from(xi * (1.0 + other) >= 1.0);
        assert_eq!(n.sample_partial_fission_idx(e, &mut b), Some(expect), "seed {start}, xi {xi}");
        first += usize::from(expect == 0);
    }
    assert!(first > 200 && first < 500, "MT=19 took {first} of 2000");
}

fn partial_20(i: usize) -> f64 {
    if i % 2 == 0 { 1.0 } else { 9.0 }
}

/// gh:#2201: below the grid, nu-fission continues the first interval's line,
/// as OpenMC's `calculate_xs` (`src/nuclide.cpp:719-741`) does.
#[test]
fn nu_fission_extrapolates_below_the_grid() {
    let p = synthetic_fissile_file(true, "below");
    let read = read_nuclide(&p);
    let _ = std::fs::remove_file(&p);
    let read = match read {
        Ok(r) => r,
        Err(e) => panic!("the file just written must read back: {e:?}"),
    };
    let n = match Nuclide::from_hdf5(&read, "Syn") {
        Ok(n) => n,
        Err(e) => panic!("the synthetic nuclide must convert: {e:?}"),
    };
    let grid = read.energy.values().next().cloned().unwrap_or_default();
    let e = 0.5 * grid[0];
    let f = (e - grid[0]) / (grid[1] - grid[0]);
    let col = |i: usize| 2.5 * (1.0 + partial_20(i));
    let expect = (1.0 - f) * col(0) + f * col(1);
    let got = n.xs_at_energy(e, 293.6).nu_fission;
    assert!((got - expect).abs() < 1e-12 * expect.abs(), "{got} vs {expect}");
    // Not the product at `e`, which is what the clamp would give.
    assert!((got - 2.5 * (1.0 + partial_20(0))).abs() > 1e-9);
}

/// A law the converter does not decode is refused by name.
#[test]
fn an_undecoded_law_is_refused_by_name() {
    let p = synthetic_fissile_file(false, "b");
    let mut read = read_nuclide(&p).expect("read");
    let _ = std::fs::remove_file(&p);
    read.reactions.get_mut(&18).unwrap().products[0].distributions =
        vec![ReadDistribution::Undecoded("correlated".into())];
    let err = match Nuclide::from_hdf5(&read, "Syn") {
        Ok(_) => panic!("must refuse"),
        Err(e) => e.to_string(),
    };
    println!("{err}");
    assert!(err.contains("correlated") && err.contains("MT=18"), "{err}");
}

/// URR tables in the file are refused, not silently dropped.
#[test]
fn urr_tables_are_refused() {
    let p = synthetic_fissile_file(false, "c");
    let mut read = read_nuclide(&p).expect("read");
    let _ = std::fs::remove_file(&p);
    read.urr_temperatures = vec!["294K".into()];
    let err = match Nuclide::from_hdf5(&read, "Syn") {
        Ok(_) => panic!("must refuse"),
        Err(e) => e.to_string(),
    };
    assert!(err.contains("unresolved-resonance"), "{err}");
}
