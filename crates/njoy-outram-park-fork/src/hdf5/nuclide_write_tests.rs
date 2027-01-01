// SPDX-License-Identifier: AGPL-3.0-only
//! Tests of [`super`], split out to keep it under the file cap.

use petir::mathf::RealMath;
use super::*;
use crate::hdf5::nuclide_laws::{AngleEnergy, EnergyDist, Function1D};

fn grid() -> Vec<f64> {
    (0..64)
        .map(|i| {
            let lo = 1.0e-5_f64.r_ln();
            let hi = 2.0e7_f64.r_ln();
            (lo + (hi - lo) * i as f64 / 63.0).r_exp()
        })
        .collect()
}

fn nuclide() -> NuclideData {
    let e = grid();
    let n = e.len();
    let (lo, hi) = (e[0], e[n - 1]);
    NuclideData {
        name: "Syn1".into(),
        z: 1,
        a: 1,
        metastable: 0,
        atomic_weight_ratio: 0.999_167,
        temperature: "294K".into(),
        kt_ev: 2.5301e-2,
        energy: e.clone(),
        reactions: vec![
            ReactionData::elastic(
                vec![2.0; n],
                AngleDistribution::isotropic(vec![lo, hi]),
                lo,
                hi,
            )
            .unwrap(),
            // 1/v capture, normalised to 1 barn at 1 eV.
            ReactionData::capture(2.2e6, e.iter().map(|&x| (1.0 / x).sqrt()).collect()),
        ],
        total_nu: None,
        urr: vec![],
    }
}

/// A fissile nuclide: fission with an evaluated **Watt** spectrum, ν̄, and
/// a discrete inelastic **level** — the three things #304 said could not
/// be written.
///
/// **Every cross section is flat on purpose, because that buys an analytic
/// gate.** With energy-independent cross sections the infinite-medium
/// multiplication factor is
///
/// ```text
/// k_inf = nu * Sigma_f / Sigma_a = 2.5 * 2 / (2 + 0.5) = 2.0
/// ```
///
/// **exactly**, and independently of the fission spectrum, the scattering
/// law, the level threshold, the temperature and the grid — every one of
/// which cancels when the cross sections do not depend on energy. So a code
/// reading this file must return 2.0 under a reflective boundary or it has
/// mis-read nu-bar, the fission cross section or the capture cross section,
/// and the discrepancy says which. A tuned or fitted reference could not do
/// that; this one is arithmetic.
fn fissile() -> NuclideData {
    let mut d = nuclide();
    let e = d.energy.clone();
    let n = e.len();
    let (lo, hi) = (e[0], e[n - 1]);
    d.name = "SynF".into();
    // Flat elastic and capture, replacing the 2 barn / 1-over-root-E pair
    // that `nuclide()` supplies, so the analytic k_inf above holds.
    d.reactions[0].xs = vec![4.0; n];
    d.reactions[1].xs = vec![0.5; n];
    d.z = 92;
    d.a = 235;
    d.atomic_weight_ratio = 233.0248;

    // MT=18, chi as a Watt law (ENDF MF=5 LF=11), isotropic in the lab.
    d.reactions.push(ReactionData {
        mt: 18,
        q_value: 0.0,
        center_of_mass: false,
        xs: vec![2.0; n],
        threshold_idx: 0,
        redundant: false,
        products: vec![Product::prompt_neutron(
            AngleEnergy::Uncorrelated {
                angle: Some(AngleDistribution::isotropic(vec![lo, hi])),
                energy: Some(EnergyDist::Watt {
                    u: 0.0,
                    a: Tabulated1D::constant(9.88e5, lo, hi).unwrap(),
                    b: Tabulated1D::constant(2.249e-6, lo, hi).unwrap(),
                }),
            },
            lo,
            hi,
        )
        .unwrap()],
    });

    // MT=51, a discrete level: `level` energy law plus an AND cosine.
    //
    // **The threshold is inserted INTO the grid**, which is what upstream's
    // own files do and what stops OpenMC interpolating a non-zero cross
    // section below the level's kinematic threshold -- see the check in
    // `write_nuclide`. Splicing it in here rather than snapping the
    // threshold to the nearest grid point keeps the physics exact: the
    // threshold is set by Q and the mass ratio, not by where the grid
    // happens to have a point.
    let q = -4.0e4_f64;
    let awr = d.atomic_weight_ratio;
    let level_threshold = q.abs() * (awr + 1.0) / awr;
    let thr_idx = e.iter().position(|&x| x > level_threshold).unwrap();
    let mut e: Vec<f64> = e.clone();
    e.insert(thr_idx, level_threshold);
    let n = e.len();
    let hi = e[n - 1];
    // Every cross section already written above is on the OLD grid, so each
    // gains the spliced point. They are flat, so the inserted value is the
    // same constant -- but doing it by length rather than by value keeps
    // this honest if a fixture ever stops being flat.
    for r in d.reactions.iter_mut() {
        let v = r.xs[0];
        r.xs = vec![v; n];
    }
    d.energy = e.clone();
    // Zero AT the threshold and rising above it, matching upstream's own
    // files -- see the check in `write_nuclide`. A step here segfaults
    // OpenMC, which is how that invariant was found.
    let mut xs = vec![0.0; n];
    for (i, v) in xs.iter_mut().enumerate().skip(thr_idx + 1) {
        *v = (i - thr_idx) as f64 * 0.1;
    }
    d.reactions.push(ReactionData::from_full_grid(
        51,
        q,
        true,
        &xs,
        vec![Product::prompt_neutron(
            AngleEnergy::Uncorrelated {
                angle: Some(AngleDistribution::isotropic(vec![e[thr_idx], hi])),
                energy: Some(EnergyDist::Level {
                    threshold: level_threshold,
                    mass_ratio: (awr / (awr + 1.0)).r_powi(2),
                }),
            },
            e[thr_idx],
            hi,
        )
        .unwrap()],
    ));

    d.total_nu = Some(Product {
        particle: "neutron".into(),
        emission_mode: EmissionMode::Total,
        decay_rate: 0.0,
        yield_: Function1D::Tabulated(Tabulated1D::constant(2.5, lo, hi).unwrap()),
        distribution: vec![AngleEnergy::Uncorrelated {
            angle: Some(AngleDistribution::isotropic(vec![lo, hi])),
            energy: None,
        }],
        applicability: vec![],
    });
    d
}

fn tmp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join("njoy_nuclide_write_test");
    std::fs::create_dir_all(&d).unwrap();
    d.join(name)
}

/// A scattering-plus-capture nuclide writes.
#[test]
fn a_scattering_plus_capture_nuclide_writes() {
    let p = tmp("Syn1.h5");
    write_nuclide(&p, &nuclide()).unwrap();
    let n = std::fs::metadata(&p).unwrap().len();
    println!("wrote {} ({n} bytes)", p.display());
    assert!(n > 3000, "suspiciously small nuclide file: {n} bytes");
}

/// **THE #304 GATE: a fissile nuclide writes.**
///
/// Fission with a Watt spectrum, a discrete inelastic level, and total ν̄ —
/// every one of which the MT=2/102 writer refused. `Syn1` could not have
/// caught the old limit because a synthetic nuclide has whatever reactions
/// its test gives it; this one deliberately has the reactions a criticality
/// calculation needs.
#[test]
fn a_fissile_nuclide_writes() {
    let p = tmp("SynF.h5");
    write_nuclide(&p, &fissile()).unwrap();
    let n = std::fs::metadata(&p).unwrap().len();
    println!("wrote {} ({n} bytes)", p.display());
    assert!(n > 4000, "suspiciously small fissile nuclide: {n} bytes");
}

/// **A fissionable nuclide with no ν̄ is refused.**
///
/// It would read back, transport, fission, and emit nothing — `k` silently
/// wrong rather than absent, which is the worst available failure.
#[test]
fn a_fissionable_nuclide_without_total_nu_is_refused() {
    let mut d = fissile();
    d.total_nu = None;
    let msg = format!("{}", write_nuclide(tmp("bad_nu.h5"), &d).unwrap_err());
    assert!(msg.contains("total_nu"), "{msg}");
    assert!(msg.contains("k is silently wrong"), "{msg}");
}

/// ν̄ carrying the wrong emission mode is refused.
#[test]
fn total_nu_must_be_the_total_not_the_prompt() {
    let mut d = fissile();
    if let Some(t) = d.total_nu.as_mut() {
        t.emission_mode = EmissionMode::Prompt;
    }
    let msg = format!("{}", write_nuclide(tmp("bad_nu2.h5"), &d).unwrap_err());
    assert!(msg.contains("emission_mode = total"), "{msg}");
}

/// **An inexpressible law is refused, not skipped**, and the error names
/// the reaction so the caller knows which one.
#[test]
fn a_tabulated_law_writes_and_a_broken_one_names_its_mt() {
    use crate::hdf5::nuclide_laws::{EnergyOutRow, TabulatedEnergyOut};
    let mut d = fissile();
    let (lo, hi) = (d.energy[0], *d.energy.last().unwrap());
    let law = TabulatedEnergyOut {
        energy: vec![lo, hi],
        breakpoints: vec![2],
        interpolation: vec![2],
        rows: vec![
            EnergyOutRow {
                e_out: vec![0.0, hi],
                p: vec![0.0, 1.0 / hi],
                c: vec![0.0, 1.0],
                interpolation: 2,
                n_discrete_lines: 0,
                kalbach_r: vec![],
                kalbach_a: vec![],
                cosines: vec![],
            };
            2
        ],
    };
    d.reactions.push(ReactionData {
        mt: 91,
        q_value: -1.0e6,
        center_of_mass: true,
        xs: vec![0.5; d.energy.len()],
        threshold_idx: 0,
        redundant: false,
        products: vec![Product::prompt_neutron(
            AngleEnergy::Uncorrelated {
                angle: None,
                energy: Some(EnergyDist::Continuous(law)),
            },
            lo,
            hi,
        )
        .unwrap()],
    });
    // ~~Refused for the rank-2 attribute~~ written since 2026-12-26
    // (gh:#2234).
    let path = tmp("continuum91.h5");
    write_nuclide(&path, &d).unwrap();
    let file = hdf5_pure::File::from_bytes(std::fs::read(&path).unwrap()).unwrap();
    // Upstream writes every integer attribute as `int64` (h5py on its own
    // Li7 file, 2026-12-26).
    let mt = file.group(&format!("{}/reactions/reaction_091", d.name)).unwrap().attrs().unwrap();
    assert_eq!(mt.get("mt"), Some(&hdf5_pure::AttrValue::I64(91)));
    let energy = format!("{}/reactions/reaction_091/product_0/distribution_0/energy/energy", d.name);
    let attrs = file.dataset(&energy).unwrap().attrs().unwrap();
    assert!(attrs.contains_key("interpolation"));

    // A law that cannot be written is still refused, naming its MT.
    if let AngleEnergy::Uncorrelated { energy: Some(EnergyDist::Continuous(t)), .. } =
        &mut d.reactions.last_mut().unwrap().products[0].distribution[0]
    {
        t.rows.pop();
    }
    let msg = format!("{}", write_nuclide(tmp("bad91.h5"), &d).unwrap_err());
    assert!(msg.contains("MT=91"), "the error must name the MT: {msg}");
    assert!(msg.contains("incident energies"), "and the reason: {msg}");
}

/// Elastic without an angle distribution is refused — OpenMC would have no
/// way to sample the outgoing direction.
#[test]
fn elastic_without_an_angle_distribution_is_refused() {
    let mut d = nuclide();
    d.reactions[0].products.clear();
    let err = write_nuclide(tmp("bad2.h5"), &d).unwrap_err();
    assert!(format!("{err}").contains("angle distribution"), "{err}");
}

/// **Upstream's redundant-reaction skip is mirrored exactly.**
///
/// A redundant MT is dropped unless it has a photon product or sits in
/// upstream's `keep_mts`. MT=4 is in that list because, in upstream's own
/// comment, it "is also sometimes needed for probability tables" — so
/// dropping it would give OpenMC a different nuclide.
#[test]
fn the_redundant_skip_matches_upstream() {
    let plain = |mt: i32, redundant: bool| ReactionData {
        mt,
        q_value: 0.0,
        center_of_mass: false,
        xs: vec![],
        threshold_idx: 0,
        redundant,
        products: vec![],
    };
    // Not redundant -> always written.
    assert!(!plain(18, false).skipped_by_upstream());
    // Redundant and not in keep_mts -> skipped.
    assert!(plain(101, true).skipped_by_upstream());
    assert!(plain(27, true).skipped_by_upstream());
    // Redundant but in keep_mts -> kept.
    for mt in [4, 16, 103, 104, 105, 106, 107, 203, 301, 444, 901] {
        assert!(
            !plain(mt, true).skipped_by_upstream(),
            "MT={mt} is in upstream's keep_mts and must be written"
        );
    }
    // Redundant with a photon product -> kept whatever the MT.
    let mut with_photon = plain(101, true);
    with_photon.products = vec![Product {
        particle: "photon".into(),
        emission_mode: EmissionMode::Prompt,
        decay_rate: 0.0,
        yield_: Function1D::Tabulated(Tabulated1D::constant(1.0, 1.0, 2.0e7).unwrap()),
        distribution: vec![AngleEnergy::Uncorrelated {
            angle: None,
            energy: Some(EnergyDist::DiscretePhoton {
                primary_flag: 2,
                energy: 1.0e6,
                atomic_weight_ratio: 1.0,
            }),
        }],
        applicability: vec![],
    }];
    assert!(!with_photon.skipped_by_upstream());
}

/// **The threshold invariant, pinned to upstream's own U-235 file.**
///
/// `len(xs) + threshold_idx == len(energy)` is not read off the Python
/// source here but measured from `xs_ref/U235.h5`, which was produced by
/// upstream's own `IncidentNeutron.from_ace(...).export_to_hdf5(...)`. A
/// convention taken from a reference implementation's *output* cannot be
/// mis-transcribed the way one taken from its prose can.
///
/// # Results, 2026-09-24
///
/// On that file, 76027 grid points: MT=2 and MT=18 are 76027 points at
/// `threshold_idx = 0`, MT=51 is 66891 at 9136, MT=52 is **697 at 75330**,
/// MT=91 is 125 at 75902. Every one sums to 76027.
#[test]
fn a_zero_padded_threshold_cross_section_is_refused() {
    let mut d = nuclide();
    let n = d.energy.len();
    // A threshold reaction written the WRONG way: full grid, zero-padded,
    // with a non-zero threshold_idx. This is what a caller naturally has.
    d.reactions.push(ReactionData {
        mt: 51,
        q_value: -4.0e4,
        center_of_mass: true,
        xs: vec![0.0; n],
        threshold_idx: 10,
        redundant: false,
        products: vec![],
    });
    let msg = format!("{}", write_nuclide(tmp("bad_thr.h5"), &d).unwrap_err());
    assert!(msg.contains("MT=51"), "{msg}");
    assert!(
        msg.contains("FROM the threshold") && msg.contains("shifts the cross section"),
        "the error must say WHY a zero-padded array is dangerous rather than \
         merely wrong, because OpenMC accepts it silently: {msg}"
    );
}

/// `write_nuclide` refuses a `level` law whose threshold the grid does
/// not carry; `write_nuclide_as_openmc` writes it, as OpenMC does.
#[test]
fn an_off_grid_level_threshold_is_written_only_as_openmc_does() {
    use crate::hdf5::nuclide_laws::{AngleEnergy, EnergyDist};
    let mut d = nuclide();
    let n = d.energy.len();
    let mut product = d.reactions[0].products[0].clone();
    product.distribution = vec![AngleEnergy::Uncorrelated {
        angle: None,
        // Far below the grid point the cross section starts at.
        energy: Some(EnergyDist::Level { threshold: d.energy[1] * 0.5, mass_ratio: 0.9 }),
    }];
    d.reactions.push(ReactionData {
        mt: 51,
        q_value: -4.0e4,
        center_of_mass: true,
        xs: vec![1.0; n - 1],
        threshold_idx: 1,
        redundant: false,
        products: vec![product],
    });
    assert!(write_nuclide(tmp("off_grid.h5"), &d).is_err());
    assert!(write_nuclide_as_openmc(tmp("off_grid_openmc.h5"), &d).is_ok());
}

/// `from_full_grid` produces an array satisfying the invariant.
#[test]
fn from_full_grid_trims_to_the_threshold() {
    let full = vec![0.0, 0.0, 0.0, 1.0, 2.0, 3.0];
    let r = ReactionData::from_full_grid(51, -1.0, true, &full, vec![]);
    // The LAST ZERO, index 2 -- not the first non-zero at index 3. See the
    // constructor's docs: upstream's stored array starts with the zero that
    // sits exactly at the threshold.
    assert_eq!(r.threshold_idx, 2);
    assert_eq!(r.xs, vec![0.0, 1.0, 2.0, 3.0]);
    assert_eq!(r.xs.len() + r.threshold_idx as usize, full.len());
    assert_eq!(r.xs[0], 0.0, "the threshold point itself must be zero");

    // An all-zero reaction keeps the whole grid rather than writing an
    // empty dataset.
    let r = ReactionData::from_full_grid(51, -1.0, true, &[0.0; 4], vec![]);
    assert_eq!(r.threshold_idx, 0);
    assert_eq!(r.xs.len(), 4);
}

/// Malformed grids are refused.
#[test]
fn malformed_grids_are_refused() {
    let mut d = nuclide();
    d.energy = vec![1.0];
    assert!(write_nuclide(tmp("b3.h5"), &d).is_err());

    let mut d = nuclide();
    d.energy.swap(0, 1);
    assert!(write_nuclide(tmp("b4.h5"), &d).is_err());

    let mut d = nuclide();
    d.reactions[0].xs.pop();
    assert!(write_nuclide(tmp("b5.h5"), &d).is_err());
}

/// **The cumulative column is normalised to end at exactly 1.**
///
/// An unnormalised `c` samples a biased cosine at run time and is
/// invisible to any reader that only checks shapes.
#[test]
fn the_cumulative_angle_column_ends_at_one() {
    let a = AngleDistribution::isotropic(vec![1.0, 2.0e7]);
    let (flat, offsets, interp) = a.rows().unwrap();
    assert_eq!(offsets, vec![0, 2]);
    assert_eq!(interp, vec![2, 2]);
    let n_pairs = flat.len() / 3;
    assert_eq!(n_pairs, 4);
    let c = &flat[2 * n_pairs..];
    // Two distributions of two points each: c = [0, 1, 0, 1].
    assert_eq!(c, &[0.0, 1.0, 0.0, 1.0]);
    // And the mu/p rows are what was asked for.
    assert_eq!(&flat[..n_pairs], &[-1.0, 1.0, -1.0, 1.0]);
    assert_eq!(&flat[n_pairs..2 * n_pairs], &[0.5, 0.5, 0.5, 0.5]);
}

/// A mismatched angle distribution is refused.
#[test]
fn a_mismatched_angle_distribution_is_refused() {
    let a = AngleDistribution {
        energy: vec![1.0, 2.0],
        mu: vec![vec![-1.0, 1.0]],
        p: vec![vec![0.5, 0.5]],
        c: vec![],
        interpolation: vec![],
    };
    assert!(a.rows().is_err());

    let a = AngleDistribution {
        energy: vec![1.0],
        mu: vec![vec![-1.0, 0.0, 1.0]],
        p: vec![vec![0.5, 0.5]],
        c: vec![],
        interpolation: vec![],
    };
    assert!(a.rows().is_err());
}
