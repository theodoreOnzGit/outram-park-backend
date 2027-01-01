//! **V&V: `Majorant::bounding` bounds `Sigma_t` on ENDF/B-VIII.0 data**
//! (GitHub #585).
//!
//! # Why this exists
//!
//! Delta tracking accepts a collision with probability `Sigma_t / Sigma_maj`.
//! Where `Sigma_t > Sigma_maj` the excess collisions are never sampled. The run
//! completes and nothing errors, so an under-bound majorant is a **silent**
//! bias. On 2026-10-05 (#528) the old bin-sampled `Majorant::bounding`
//! (4096 log bins x 32 samples, margin 0.1) left the true `Sigma_t` of the
//! HTR-10 UO2 kernel at **1.18x** the majorant at 1.689 MeV, on ENDF/B-VIII.0.
//! #585 rebuilt `bounding` on the union of every nuclide's own breakpoints.
//! That makes it a bound by construction on pointwise and S(alpha,beta) data,
//! because those are linear or convex between their nodes.
//!
//! # Methodology
//!
//! Each case builds `Majorant::bounding` exactly as its caller does, then runs
//! `Majorant::audit`. The audit scans 2 000 001 log-spaced energies over
//! 1e-5 eV to 20 MeV, every breakpoint of every nuclide in use with its
//! one-ulp neighbours, and the midpoint of every interval between
//! breakpoints. Each energy is checked against each material's
//! `macro_xs_total_upper_bound`, which takes the largest URR band.
//!
//! **Pass:** worst `Sigma_t / Sigma_maj <= 1` for the new construction. The
//! HTR-10 case also audits the old construction
//! (`Majorant::bounding_without_breakpoints`) and requires it to **fail**.
//! That second check shows this instrument can see the defect it guards
//! against.
//!
//! - **HTR-10 fuel zone:** the `examples/htr10_fuel_zone_kinf.rs` kernel and
//!   matrix (IAEA-TECDOC-1382 Table 4-38 densities, as that example cites),
//!   ENDF/B-VIII.0 through this workspace's NJOY port at 293.15 K, tolerance
//!   1e-3. URR tables and DBRC are on by the constructor. Bound graphite
//!   S(alpha,beta) (`tsl-reactor-graphite-30P`, MAT 32) is on C-12 and C-13.
//!   Margin 0.1, `[1e-4, 2e7]` eV, 4096 x 32.
//! - **Godiva HEU metal:** `examples/godiva_kinf_vs_openmc.rs`'s U-234/235/238
//!   at 293.6 K. Margin 0.1, `[1e-5, 2e7]` eV, 4000 x 24.
//!
//! # Results (2026-10-05, ENDF/B-VIII.0, release build)
//!
//! Measured with `--test-threads=2` on cores 2-3 of a 2.1 GHz Xeon (KVM).
//!
//! | case | construction | nodes | worst `Sigma_t/Sigma_maj` | at | energies |
//! |---|---|---|---|---|---|
//! | HTR-10 kernel + matrix | `bounding` (union grid) | 363 755 | **0.9092** | 9.863e-5 eV, kernel | 2 947 800 |
//! | HTR-10 kernel + matrix | ablation, pre-#585 | 4 097 | **1.1839** | 1.68934 MeV, kernel | 2 947 800 |
//! | Godiva HEU | `bounding` (union grid) | 346 988 | **0.9091** | 20 MeV | 3 019 956 |
//! | Godiva HEU | ablation, pre-#585 | 4 001 | 0.9678 | 17.02 keV (URR) | 3 019 956 |
//! | HTR-10 kernel + matrix | `from_materials`, 4096 log points + breakpoints, margin 0.3 (#589) | 240 874 | **0.7693** | 9.863e-5 eV, kernel | 2 947 800 |
//! | HTR-10 kernel + matrix | ablation `from_materials_without_breakpoints` (pre-#589, nee_soon `bed_majorant`; **removed 2026-11-26 (gh:#1819)**, see below) | 4 096 | **14.1820** | 661.2 eV, kernel | 2 947 800 |
//! | TRISO notebook (LOW) | `bounding`, ~~133 808 nodes, 0.9436 at 15.05 keV~~ with WMP pole nodes (2026-10-05, second commit) | 143 266 | 0.9250 | 10.88 keV | 465 164 |
//! | TRISO notebook (LOW) | `bounding` at 1024 x 16 (the TUI preset; 1.62 without pole nodes) | 31 650 | 0.9575 | 513 eV | 465 164 |
//!
//! **Interpretation.** The new construction bounds both ENDF sets. Its worst
//! ratio is `1/1.1 = 0.9091`, the margin alone: `Sigma_t` touches the
//! tabulated value at a node and is nowhere above it. The ablation
//! reproduces the #528 defect, 18.4 % short at 1.689 MeV. Godiva was
//! **bounded by the old construction too** (0.9678). Its pointwise structure
//! at 4000 x 24 happens to stay inside the 10 % margin, so the Godiva
//! records were not measured on an under-bound majorant. The never-below
//! check passes at 400 001 energies, so the new majorant is at least the old
//! one everywhere.
//!
//! **The pre-#589 ablation was removed on 2026-11-26 (gh:#1819)** (maintainer: "it's
//! wasting space"), with `Majorant::from_materials_without_breakpoints`,
//! `over_indices_without_breakpoints` and `nee_soon`'s
//! `OUTRAM_HTR10_MAJORANT_WITHOUT_BREAKPOINTS` control. It existed only to
//! reproduce records taken before #589. Its 14.1820 row above is kept as the
//! record, measured 2026-10-05 and no longer re-runnable on this code; check
//! out a commit before the removal to rerun it. `from_materials` itself is
//! still audited below, and the pre-#585 ablation still shows the instrument
//! can see an under-bound.
//!
//! Cost: 391 s for the file, dominated by the U-235/U-238 reconstructions with
//! URR tables (~70 s each) and the 3 M-energy audits. The two ENDF tests are
//! therefore behind `long-tests`.
#![cfg(feature = "std")] // needs files, threads or reports (gh:#1605)

#[path = "common/named_material.rs"]
mod named_material;
use named_material::named_material_in;

use petir::mathf::RealMath;
use njoy_outram_park_fork::reference_data::reference_endf;
use outram_mc_libs::material::material::Material;
use outram_mc_libs::material::material_sab::{assign_material_sab, MaterialSab};
use outram_mc_libs::material::nuclide::Nuclide;
use outram_mc_libs::material::thermal::ThermalScattering;
use outram_mc_libs::pebble_beds::delta_tracking::{Majorant, MajorantAudit};
use outram_mc_libs::pebble_beds::htr10::{
    C12_ATOM_FRACTION_OF_NATURAL_C, C13_ATOM_FRACTION_OF_NATURAL_C,
};

/// The audit's scan: 2 000 000 log intervals over the full transport range.
const AUDIT_LO: f64 = 1.0e-5;
const AUDIT_HI: f64 = 2.0e7;
const AUDIT_N: usize = 2_000_000;

fn load(file: &str, name: &str, temp_k: f64) -> Option<Nuclide> {
    let p = reference_endf(file)?;
    Some(
        Nuclide::from_endf_file(&p, name, uom::si::f64::ThermodynamicTemperature::new::<uom::si::thermodynamic_temperature::kelvin>(temp_k), 1.0e-3)
            .unwrap_or_else(|e| panic!("from_endf_file({file}): {e}")),
    )
}


fn report(label: &str, m: &Majorant, a: &MajorantAudit, mats: &[Material]) {
    println!(
        "{label}: {} nodes; worst Sigma_t/Sigma_maj = {:.4} at {:.5e} eV in '{}' \
         ({} energies)",
        m.len(),
        a.worst_ratio,
        a.energy_ev,
        mats[a.material].name,
        a.energies_checked
    );
}

/// HTR-10 UO2 kernel + graphite matrix on ENDF/B-VIII.0 with 30P graphite
/// S(alpha,beta): the case that measured 1.18 at 1.689 MeV.
#[test]
#[cfg_attr(
    not(feature = "long-tests"),
    ignore = "reconstructs 7 ENDF nuclides + audits 3M energies (~6.5 min on 2 cores); skipped under --no-default-features"
)]
fn htr10_kernel_and_matrix_are_bounded_on_endf() {
    let t = 293.15;
    let Some(u235) = load("n-092_U_235-ENDF8.0.endf", "U235", t) else {
        eprintln!("SKIP: reference-data/endf/ not present");
        return;
    };
    let sab = ThermalScattering::from_endf_file(
        reference_endf("tsl-reactor-graphite-30P.endf")
            .expect("tsl-reactor-graphite-30P.endf")
            .to_str()
            .expect("utf-8 path"),
        32,
        t,
        "c_Graphite",
    )
    .expect("graphite S(alpha,beta)");
    let nuclides = vec![
        u235,
        load("n-092_U_238.endf", "U238", t).expect("U-238 tape"),
        load("n-008_O_016-ENDF8.0.endf", "O16", t).expect("O-16 tape"),
        load("n-006_C_012-ENDF8.0.endf", "C12", t).expect("C-12 tape"),
        load("n-006_C_013-ENDF8.0.endf", "C13", t).expect("C-13 tape"),
        load("n-005_B_010-ENDF8.0.endf", "B10", t).expect("B-10 tape"),
        load("n-005_B_011-ENDF8.0.endf", "B11", t).expect("B-11 tape"),
    ];
    // Densities [atoms/b-cm]: examples/htr10_fuel_zone_kinf.rs.
    let mc = 8.674169e-2;
    const HTR10: [&str; 7] = ["U235", "U238", "O16", "C12", "C13", "B10", "B11"];
    let mats = vec![
        named_material_in(
            &HTR10,
            1,
            "HTR-10 UO2 kernel",
            &[
                ("U235", 3.992067e-3),
                ("U238", 1.924449e-2),
                ("O16", 4.647329e-2),
                ("B10", 1.849637e-8),
                ("B11", 7.445022e-8),
            ],
            t,
        ),
        named_material_in(
            &HTR10,
            2,
            "HTR-10 graphite matrix",
            &[
                ("C12", mc * C12_ATOM_FRACTION_OF_NATURAL_C),
                ("C13", mc * C13_ATOM_FRACTION_OF_NATURAL_C),
                ("B10", 2.244010e-8),
                ("B11", 9.032424e-8),
            ],
            t,
        ),
    ];
    // gh:#1581 / #1635: S(alpha,beta) per material. C-12 (slot 3) and C-13
    // (slot 4) are free in the array; the graphite matrix, the only material
    // that references them, gets bound copies appended after the free slots.
    let mut sab_entries = MaterialSab::for_materials_containing(&mats, 3, 0, &[]);
    sab_entries.extend(MaterialSab::for_materials_containing(&mats, 4, 0, &[]));
    let (mats, nuclides) = assign_material_sab(&mats, &nuclides, &[sab], &sab_entries)
        .expect("S(alpha,beta) per material");

    let new = Majorant::bounding(&mats, &nuclides, 1.0e-4, 2.0e7, 4096, 32, 0.1);
    let a_new = new.audit(&mats, &nuclides, AUDIT_LO, AUDIT_HI, AUDIT_N);
    report("HTR-10 bounding (union grid)", &new, &a_new, &mats);

    let old = Majorant::bounding_without_breakpoints(&mats, &nuclides, 1.0e-4, 2.0e7, 4096, 32, 0.1);
    let a_old = old.audit(&mats, &nuclides, AUDIT_LO, AUDIT_HI, AUDIT_N);
    report("HTR-10 ABLATION bounding_without_breakpoints", &old, &a_old, &mats);

    assert!(
        a_new.worst_ratio <= 1.0,
        "Majorant::bounding UNDER-BOUNDS Sigma_t by {:.3} % at {:.5e} eV in '{}'",
        (a_new.worst_ratio - 1.0) * 100.0,
        a_new.energy_ev,
        mats[a_new.material].name
    );
    assert!(
        a_old.worst_ratio > 1.0,
        "the audit no longer sees the pre-#585 under-bound ({:.4}); either the \
         data changed or the instrument went blind",
        a_old.worst_ratio
    );

    // GitHub #589: `from_materials` / `over_indices` on a plain 4096-point log
    // grid with margin 0.3, as `nee_soon`'s HTR-10 `bed_majorant` builds it.
    let log_grid: Vec<f64> = (0..4096)
        .map(|i| (1.0e-4_f64.r_ln() + (2.0e7_f64.r_ln() - 1.0e-4_f64.r_ln()) * i as f64 / 4095.0).r_exp())
        .collect();
    let fm = Majorant::from_materials(&mats, &nuclides, &log_grid, 0.3);
    let a_fm = fm.audit(&mats, &nuclides, AUDIT_LO, AUDIT_HI, AUDIT_N);
    report("HTR-10 from_materials (log grid + breakpoints)", &fm, &a_fm, &mats);
    assert!(
        a_fm.worst_ratio <= 1.0,
        "Majorant::from_materials UNDER-BOUNDS Sigma_t by {:.3} % at {:.5e} eV",
        (a_fm.worst_ratio - 1.0) * 100.0,
        a_fm.energy_ev
    );
}

/// Godiva HEU metal (U-234/235/238) on ENDF/B-VIII.0, built exactly as
/// `godiva_kinf_vs_openmc` builds it: a second, fast-spectrum material set
/// with URR tables on every uranium isotope.
#[test]
#[cfg_attr(
    not(feature = "long-tests"),
    ignore = "reconstructs U-234/235/238 from ENDF + audits 3M energies (~6 min); skipped under --no-default-features"
)]
fn godiva_heu_is_bounded_on_endf() {
    let t = 293.6;
    let Some(u234) = load("n-092_U_234-ENDF8.0.endf", "U234", t) else {
        eprintln!("SKIP: reference-data/endf/ not present");
        return;
    };
    let nuclides = vec![
        u234,
        load("n-092_U_235-ENDF8.0.endf", "U235", t).expect("U-235 tape"),
        load("n-092_U_238.endf", "U238", t).expect("U-238 tape"),
    ];
    let godiva = [("U234", 4.9184e-4), ("U235", 4.4994e-2), ("U238", 2.4984e-3)];
    let mats = vec![named_material_in(&["U234", "U235", "U238"], 1, "Godiva HEU", &godiva, t)];
    let new = Majorant::bounding(&mats, &nuclides, 1.0e-5, 2.0e7, 4000, 24, 0.10);
    let a_new = new.audit(&mats, &nuclides, AUDIT_LO, AUDIT_HI, AUDIT_N);
    report("Godiva bounding (union grid)", &new, &a_new, &mats);
    let old = Majorant::bounding_without_breakpoints(&mats, &nuclides, 1.0e-5, 2.0e7, 4000, 24, 0.10);
    let a_old = old.audit(&mats, &nuclides, AUDIT_LO, AUDIT_HI, AUDIT_N);
    report("Godiva ABLATION bounding_without_breakpoints", &old, &a_old, &mats);
    assert!(
        a_new.worst_ratio <= 1.0,
        "Majorant::bounding UNDER-BOUNDS Godiva Sigma_t by {:.3} % at {:.5e} eV",
        (a_new.worst_ratio - 1.0) * 100.0,
        a_new.energy_ev
    );
}

/// The new construction is never below the old one: every energy the old
/// majorant bounded, the new one bounds too. LOW tier, so it is fast and
/// runs without reference data. These are the openmc-notebook TRISO materials
/// (`tests/openmc_notebooks/triso.rs`).
#[test]
fn union_grid_majorant_is_never_below_the_sampled_one() {
    let nuclides: Vec<Nuclide> = ["U234", "U235", "U238", "H1"]
        .iter()
        .map(|n| Nuclide::from_core(n).expect("CORE nuclide"))
        .collect();
    const TRISO: [&str; 4] = ["U234", "U235", "U238", "H1"];
    let kernel = [("U234", 4.9184e-4), ("U235", 4.4994e-2), ("U238", 2.4984e-3)];
    let mats = vec![
        named_material_in(&TRISO, 1, "HEU kernel", &kernel, 293.6),
        named_material_in(&TRISO, 2, "H matrix", &[("H1", 4.0e-2)], 293.6),
    ];
    let new = Majorant::bounding(&mats, &nuclides, 1.0e-4, 2.0e7, 4096, 32, 0.1);
    let old = Majorant::bounding_without_breakpoints(&mats, &nuclides, 1.0e-4, 2.0e7, 4096, 32, 0.1);
    let n = 400_000;
    for i in 0..=n {
        let e = 1.0e-6 * (2.0e13_f64).r_powf(i as f64 / n as f64);
        assert!(
            new.at(e) >= old.at(e),
            "new majorant {} below old {} at {e:e} eV",
            new.at(e),
            old.at(e)
        );
    }
    let a = new.audit(&mats, &nuclides, 1.0e-4, 2.0e7, 400_000);
    report("TRISO notebook (LOW tier) bounding", &new, &a, &mats);
    assert!(a.worst_ratio <= 1.0, "LOW-tier under-bound {:.4} at {:e} eV", a.worst_ratio, a.energy_ev);

    // The `outram-mc-tui` preset's coarse 1024 x 16: the sampled envelope
    // alone under-bounded this by 1.62x. WMP pole nodes are what bound it.
    let coarse = Majorant::bounding(&mats, &nuclides, 1.0e-4, 2.0e7, 1024, 16, 0.1);
    let a = coarse.audit(&mats, &nuclides, 1.0e-4, 2.0e7, 400_000);
    report("TRISO notebook (LOW tier) bounding at 1024 x 16", &coarse, &a, &mats);
    assert!(
        a.worst_ratio <= 1.0,
        "LOW-tier 1024 x 16 under-bound {:.4} at {:e} eV",
        a.worst_ratio,
        a.energy_ev
    );
}
