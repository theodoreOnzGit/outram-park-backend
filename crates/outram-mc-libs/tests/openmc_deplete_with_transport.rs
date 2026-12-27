// SPDX-License-Identifier: AGPL-3.0-only
//! **OpenMC's `deplete_with_transport` regression test**
//! (`tests/regression_tests/deplete_with_transport`, v0.16.0 `617d35a`) on
//! `outrammc` (gh:#2201).
//!
//! **Methodology.** The test's 3 x 3 array of segmented UO2 and UO2-Gd2O3
//! pins (72 depletable materials), 100 particles, 10 active batches,
//! `CoupledOperator` with direct reaction rates and rounded densities,
//! Predictor/CRAM48, three 15-day steps on `chain_simple.xml`. The reference
//! is OpenMC itself on ENDF/B-VIII.0 with PETIR's maths preloaded
//! (`verification_and_validation/deplete_with_transport_vs_openmc/`).
//! Every `k`, atom count and reaction rate is compared **bit for bit**.
//! The reference preloads reference-order BLAS (`ref_blas.c`, `ref_ddot.c`)
//! with NumPy's SIMD off, because OpenBLAS's kernels add in a CPU-dependent
//! order.
//!
//! **Against stock OpenMC** (the same build with no shim, its own OpenBLAS and
//! NumPy SIMD on; `openmc_outputs/reference_stock.txt`, one machine: 4-core
//! Intel Xeon @ 2.10 GHz, so its last bits are that machine's): worst relative
//! difference `k` 1.62e-10, atoms 1.16e-8, rates 3.80e-8. All of it comes from
//! the maths library: the shimmed and stock runs of OpenMC differ from each
//! other by the same amounts, and pinning only the BLAS and SIMD moves them by
//! at most 3.9e-15. The differences start in the last bit of `sin`, `cos` and
//! the like (`petir/tests/openmc_shim_vs_platform_libm.rs`) and grow as tracks
//! carry them. For scale, one step's `k` from 1000 histories has a statistical
//! uncertainty of order 1e-2.
//!
//! The geometry below is written by `gen_deck.py` from the test's model.
//!
//! **Results (2026-12-26):** all 4 `k`, 2592 atom counts and 5184 reaction
//! rates identical to the last bit. ~~2026-12-24: atoms within 5.5e-15,
//! rates within 1.2e-15~~ (dense CRAM solve, OpenBLAS in the reference, and
//! capture taken as absorption - fission under probability tables).
#![allow(clippy::excessive_precision)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use outram_mc_libs::outrammc::cm_exact;
use outram_mc_libs::outrammc::data::read_nuclide_selected;
use outram_mc_libs::outrammc::data::read_thermal_selected;
use outram_mc_libs::outrammc::deplete::Chain as DepletionChain;
use outram_mc_libs::outrammc::deplete::ChainNuclideData;
use outram_mc_libs::outrammc::deplete::CoupledNormalization;
use outram_mc_libs::outrammc::deplete::CoupledOperator;
use outram_mc_libs::outrammc::data::{Nuclide, ThermalScattering};
use outram_mc_libs::outrammc::lib::KeffSettings;
use outram_mc_libs::outrammc::surfaces::SurfaceKind;
use outram_mc_libs::outrammc::{self, cm, BoundaryType::Reflective, Cell, Geometry, Position, RectLattice, SourceBox, Universe};
use outram_mc_libs::outrammc::deplete::abc::{DepletionIntegrator, Integrator};
use outram_mc_libs::outrammc::deplete::cram::IPFCramSolver as CramSolver;
use uom::si::f64::ThermodynamicTemperature;
use uom::si::thermodynamic_temperature::kelvin;

fn library() -> PathBuf {
    match std::env::var("OUTRAM_ICSBEP_XS") {
        Ok(dir) => PathBuf::from(dir),
        Err(e) => panic!("OUTRAM_ICSBEP_XS: {e}"),
    }
}

fn nuclide(name: &str) -> Nuclide {
    let path = library().join("neutron").join(format!("{name}.h5"));
    let read = match read_nuclide_selected(&path, Some("294K"), &[]) {
        Ok(read) => read,
        Err(e) => panic!("{}: {e}", path.display()),
    };
    match Nuclide::from_hdf5(&read, name) {
        Ok(built) => built,
        Err(e) => panic!("{name}: {e}"),
    }
}

fn thermal(table: &str) -> ThermalScattering {
    let path = library().join("thermal").join(format!("{table}.h5"));
    let mut last = String::new();
    for label in ["294K", "296K"] {
        match read_thermal_selected(&path, None, Some(label)) {
            Ok(read) => return ThermalScattering::from_hdf5_thermal(read),
            Err(e) => last = e.to_string(),
        }
    }
    panic!("{}: {last}", path.display())
}

fn material(name: &str, parts: &[(&str, f64)]) -> outrammc::Material {
    let mut material = outrammc::Material::new(name).temperature(ThermodynamicTemperature::new::<kelvin>(293.6));
    for &(nuclide, density) in parts {
        material = material.add_nuclide(nuclide, density);
    }
    material
}

/// The test's geometry.
fn geometry() -> Geometry {
    let m0 = material("m1", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m1 = material("m2", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m2 = material("m3", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m3 = material("m4", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m4 = material("m5", &[("Gd157", 0.00010815599999999999), ("Gd156", 3.9551699999999996e-14), ("U235", 0.00103579), ("U238", 0.021694299999999996), ("O16", 0.0464035)]);
    let m5 = material("m6", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m6 = material("m7", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m7 = material("m8", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m8 = material("m9", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m9 = material("m10", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m10 = material("m11", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m11 = material("m12", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m12 = material("m13", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m13 = material("m14", &[("Gd157", 0.00010815599999999999), ("Gd156", 3.9551699999999996e-14), ("U235", 0.00103579), ("U238", 0.021694299999999996), ("O16", 0.0464035)]);
    let m14 = material("m15", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m15 = material("m16", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m16 = material("m17", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m17 = material("m18", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m18 = material("m19", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m19 = material("m20", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m20 = material("m21", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m21 = material("m22", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m22 = material("m23", &[("Gd157", 0.00010815599999999999), ("Gd156", 3.9551699999999996e-14), ("U235", 0.00103579), ("U238", 0.021694299999999996), ("O16", 0.0464035)]);
    let m23 = material("m24", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m24 = material("m25", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m25 = material("m26", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m26 = material("m27", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m27 = material("m28", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m28 = material("m29", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m29 = material("m30", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m30 = material("m31", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m31 = material("m32", &[("Gd157", 0.00010815599999999999), ("Gd156", 3.9551699999999996e-14), ("U235", 0.00103579), ("U238", 0.021694299999999996), ("O16", 0.0464035)]);
    let m32 = material("m33", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m33 = material("m34", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m34 = material("m35", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m35 = material("m36", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m36 = material("m37", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m37 = material("m38", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m38 = material("m39", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m39 = material("m40", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m40 = material("m41", &[("Gd157", 0.00010815599999999999), ("Gd156", 3.9551699999999996e-14), ("U235", 0.00103579), ("U238", 0.021694299999999996), ("O16", 0.0464035)]);
    let m41 = material("m42", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m42 = material("m43", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m43 = material("m44", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m44 = material("m45", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m45 = material("m46", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m46 = material("m47", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m47 = material("m48", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m48 = material("m49", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m49 = material("m50", &[("Gd157", 0.00010815599999999999), ("Gd156", 3.9551699999999996e-14), ("U235", 0.00103579), ("U238", 0.021694299999999996), ("O16", 0.0464035)]);
    let m50 = material("m51", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m51 = material("m52", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m52 = material("m53", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m53 = material("m54", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m54 = material("m55", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m55 = material("m56", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m56 = material("m57", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m57 = material("m58", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m58 = material("m59", &[("Gd157", 0.00010815599999999999), ("Gd156", 3.9551699999999996e-14), ("U235", 0.00103579), ("U238", 0.021694299999999996), ("O16", 0.0464035)]);
    let m59 = material("m60", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m60 = material("m61", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m61 = material("m62", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m62 = material("m63", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m63 = material("m64", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m64 = material("m65", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m65 = material("m66", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m66 = material("m67", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m67 = material("m68", &[("Gd157", 0.00010815599999999999), ("Gd156", 3.9551699999999996e-14), ("U235", 0.00103579), ("U238", 0.021694299999999996), ("O16", 0.0464035)]);
    let m68 = material("m69", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m69 = material("m70", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m70 = material("m71", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m71 = material("m72", &[("Xe135", 1e-14), ("Xe136", 1e-14), ("Gd157", 1e-14), ("Gd156", 1e-14), ("U234", 1.00506e-05), ("U235", 0.0010569199999999998), ("U238", 0.022137099999999996), ("O16", 0.046295399999999994), ("O17", 0.00011276839999999999)]);
    let m72 = material("m73", &[("N14", 3.3864599999999994e-05), ("N15", 1.23717e-07), ("O16", 7.86548e-06), ("O17", 2.9954799999999993e-09)]);
    let m73 = material("m74", &[("Cr50", 3.2962000000000003e-06), ("Cr52", 6.35639e-05), ("Cr53", 7.20763e-06), ("Cr54", 1.7941299999999999e-06), ("Fe54", 5.573499999999999e-06), ("Fe56", 8.749209999999999e-05), ("Fe57", 2.0205699999999998e-06), ("Fe58", 2.6890099999999995e-07), ("Ni58", 2.51631e-05), ("Ni60", 9.69278e-06), ("Ni61", 4.21338e-07), ("Ni62", 1.34341e-06), ("Ni64", 3.43127e-07), ("O16", 0.000307427), ("O17", 7.488679999999999e-07), ("Sn112", 4.67352e-06), ("Sn114", 3.1799200000000004e-06), ("Sn115", 1.6381399999999999e-06), ("Sn116", 7.005459999999999e-05), ("Sn117", 3.70027e-05), ("Sn118", 0.00011669399999999999), ("Sn119", 4.1387199999999996e-05), ("Sn120", 0.00015697299999999998), ("Sn122", 2.2307600000000003e-05), ("Sn124", 2.7896599999999996e-05), ("Zr90", 0.021831999999999994), ("Zr91", 0.004761039999999999), ("Zr92", 0.007277339999999999), ("Zr94", 0.007374939999999999), ("Zr96", 0.00118814)]);
    let m74 = material("m75", &[("H1", 0.046806299999999995), ("O16", 0.023342699999999994), ("O17", 8.890859999999999e-06)]).add_s_alpha_beta("c_H_in_H2O");
    let m75 = material("m76", &[("H1", 0.046806299999999995), ("O16", 0.023342699999999994), ("O17", 8.890859999999999e-06)]).add_s_alpha_beta("c_H_in_H2O");
    let s0 = outrammc::ZCylinder(cm(0.2915224482136839));
    let s1 = outrammc::ZCylinderAt(cm(0.0), cm(0.0), cm(0.412275));
    let s2 = outrammc::Surface::from(SurfaceKind::Plane(outrammc::surfaces::Plane { a: 1.0, b: 0.0, c: 0.0, d: 0.0, bc: outrammc::BoundaryType::Transmissive }));
    let s3 = outrammc::Surface::from(SurfaceKind::Plane(outrammc::surfaces::Plane { a: 6.123233995736766e-17, b: 1.0, c: 0.0, d: 0.0, bc: outrammc::BoundaryType::Transmissive }));
    let s4 = outrammc::Surface::from(SurfaceKind::Plane(outrammc::surfaces::Plane { a: -1.0, b: 1.2246467991473532e-16, c: 0.0, d: 0.0, bc: outrammc::BoundaryType::Transmissive }));
    let s5 = outrammc::Surface::from(SurfaceKind::Plane(outrammc::surfaces::Plane { a: -1.8369701987210297e-16, b: -1.0, c: 0.0, d: 0.0, bc: outrammc::BoundaryType::Transmissive }));
    let s6 = outrammc::ZCylinderAt(cm(0.0), cm(0.0), cm(0.418987));
    let s7 = outrammc::ZCylinderAt(cm(0.0), cm(0.0), cm(0.476121));
    let s8 = outrammc::XPlane(cm_exact(-1.8929550000000002)).boundary_type(outrammc::BoundaryType::Reflective);
    let s9 = outrammc::XPlane(cm_exact(1.8929550000000002)).boundary_type(outrammc::BoundaryType::Reflective);
    let s10 = outrammc::YPlane(cm_exact(-1.8929550000000002)).boundary_type(outrammc::BoundaryType::Reflective);
    let s11 = outrammc::YPlane(cm_exact(1.8929550000000002)).boundary_type(outrammc::BoundaryType::Reflective);
    let s12 = outrammc::ZPlane(cm(-10.0)).boundary_type(outrammc::BoundaryType::Reflective);
    let s13 = outrammc::ZPlane(cm(10.0)).boundary_type(outrammc::BoundaryType::Reflective);
    let u2 = Universe::new(vec![Cell::new(&m75, outrammc::Region::all())]);
    let u1_0 = Universe::new(vec![Cell::new(&m0, (-&s0 & !&s2 & -&s3)), Cell::new(&m9, (-&s0 & !&s3 & -&s4)), Cell::new(&m18, (-&s0 & !&s4 & -&s5)), Cell::new(&m27, (-&s0 & !&s5 & -&s2)), Cell::new(&m36, (!&s0 & -&s1 & !&s2 & -&s3)), Cell::new(&m45, (!&s0 & -&s1 & !&s3 & -&s4)), Cell::new(&m54, (!&s0 & -&s1 & !&s4 & -&s5)), Cell::new(&m63, (!&s0 & -&s1 & !&s5 & -&s2)), Cell::new(&m72, (!&s1 & -&s6)), Cell::new(&m73, (!&s6 & -&s7)), Cell::new(&m74, !&s7)]);
    let u1_1 = Universe::new(vec![Cell::new(&m1, (-&s0 & !&s2 & -&s3)), Cell::new(&m10, (-&s0 & !&s3 & -&s4)), Cell::new(&m19, (-&s0 & !&s4 & -&s5)), Cell::new(&m28, (-&s0 & !&s5 & -&s2)), Cell::new(&m37, (!&s0 & -&s1 & !&s2 & -&s3)), Cell::new(&m46, (!&s0 & -&s1 & !&s3 & -&s4)), Cell::new(&m55, (!&s0 & -&s1 & !&s4 & -&s5)), Cell::new(&m64, (!&s0 & -&s1 & !&s5 & -&s2)), Cell::new(&m72, (!&s1 & -&s6)), Cell::new(&m73, (!&s6 & -&s7)), Cell::new(&m74, !&s7)]);
    let u1_2 = Universe::new(vec![Cell::new(&m2, (-&s0 & !&s2 & -&s3)), Cell::new(&m11, (-&s0 & !&s3 & -&s4)), Cell::new(&m20, (-&s0 & !&s4 & -&s5)), Cell::new(&m29, (-&s0 & !&s5 & -&s2)), Cell::new(&m38, (!&s0 & -&s1 & !&s2 & -&s3)), Cell::new(&m47, (!&s0 & -&s1 & !&s3 & -&s4)), Cell::new(&m56, (!&s0 & -&s1 & !&s4 & -&s5)), Cell::new(&m65, (!&s0 & -&s1 & !&s5 & -&s2)), Cell::new(&m72, (!&s1 & -&s6)), Cell::new(&m73, (!&s6 & -&s7)), Cell::new(&m74, !&s7)]);
    let u1_3 = Universe::new(vec![Cell::new(&m3, (-&s0 & !&s2 & -&s3)), Cell::new(&m12, (-&s0 & !&s3 & -&s4)), Cell::new(&m21, (-&s0 & !&s4 & -&s5)), Cell::new(&m30, (-&s0 & !&s5 & -&s2)), Cell::new(&m39, (!&s0 & -&s1 & !&s2 & -&s3)), Cell::new(&m48, (!&s0 & -&s1 & !&s3 & -&s4)), Cell::new(&m57, (!&s0 & -&s1 & !&s4 & -&s5)), Cell::new(&m66, (!&s0 & -&s1 & !&s5 & -&s2)), Cell::new(&m72, (!&s1 & -&s6)), Cell::new(&m73, (!&s6 & -&s7)), Cell::new(&m74, !&s7)]);
    let u1_4 = Universe::new(vec![Cell::new(&m4, (-&s0 & !&s2 & -&s3)), Cell::new(&m13, (-&s0 & !&s3 & -&s4)), Cell::new(&m22, (-&s0 & !&s4 & -&s5)), Cell::new(&m31, (-&s0 & !&s5 & -&s2)), Cell::new(&m40, (!&s0 & -&s1 & !&s2 & -&s3)), Cell::new(&m49, (!&s0 & -&s1 & !&s3 & -&s4)), Cell::new(&m58, (!&s0 & -&s1 & !&s4 & -&s5)), Cell::new(&m67, (!&s0 & -&s1 & !&s5 & -&s2)), Cell::new(&m72, (!&s1 & -&s6)), Cell::new(&m73, (!&s6 & -&s7)), Cell::new(&m74, !&s7)]);
    let u1_5 = Universe::new(vec![Cell::new(&m5, (-&s0 & !&s2 & -&s3)), Cell::new(&m14, (-&s0 & !&s3 & -&s4)), Cell::new(&m23, (-&s0 & !&s4 & -&s5)), Cell::new(&m32, (-&s0 & !&s5 & -&s2)), Cell::new(&m41, (!&s0 & -&s1 & !&s2 & -&s3)), Cell::new(&m50, (!&s0 & -&s1 & !&s3 & -&s4)), Cell::new(&m59, (!&s0 & -&s1 & !&s4 & -&s5)), Cell::new(&m68, (!&s0 & -&s1 & !&s5 & -&s2)), Cell::new(&m72, (!&s1 & -&s6)), Cell::new(&m73, (!&s6 & -&s7)), Cell::new(&m74, !&s7)]);
    let u1_6 = Universe::new(vec![Cell::new(&m6, (-&s0 & !&s2 & -&s3)), Cell::new(&m15, (-&s0 & !&s3 & -&s4)), Cell::new(&m24, (-&s0 & !&s4 & -&s5)), Cell::new(&m33, (-&s0 & !&s5 & -&s2)), Cell::new(&m42, (!&s0 & -&s1 & !&s2 & -&s3)), Cell::new(&m51, (!&s0 & -&s1 & !&s3 & -&s4)), Cell::new(&m60, (!&s0 & -&s1 & !&s4 & -&s5)), Cell::new(&m69, (!&s0 & -&s1 & !&s5 & -&s2)), Cell::new(&m72, (!&s1 & -&s6)), Cell::new(&m73, (!&s6 & -&s7)), Cell::new(&m74, !&s7)]);
    let u1_7 = Universe::new(vec![Cell::new(&m7, (-&s0 & !&s2 & -&s3)), Cell::new(&m16, (-&s0 & !&s3 & -&s4)), Cell::new(&m25, (-&s0 & !&s4 & -&s5)), Cell::new(&m34, (-&s0 & !&s5 & -&s2)), Cell::new(&m43, (!&s0 & -&s1 & !&s2 & -&s3)), Cell::new(&m52, (!&s0 & -&s1 & !&s3 & -&s4)), Cell::new(&m61, (!&s0 & -&s1 & !&s4 & -&s5)), Cell::new(&m70, (!&s0 & -&s1 & !&s5 & -&s2)), Cell::new(&m72, (!&s1 & -&s6)), Cell::new(&m73, (!&s6 & -&s7)), Cell::new(&m74, !&s7)]);
    let u1_8 = Universe::new(vec![Cell::new(&m8, (-&s0 & !&s2 & -&s3)), Cell::new(&m17, (-&s0 & !&s3 & -&s4)), Cell::new(&m26, (-&s0 & !&s4 & -&s5)), Cell::new(&m35, (-&s0 & !&s5 & -&s2)), Cell::new(&m44, (!&s0 & -&s1 & !&s2 & -&s3)), Cell::new(&m53, (!&s0 & -&s1 & !&s3 & -&s4)), Cell::new(&m62, (!&s0 & -&s1 & !&s4 & -&s5)), Cell::new(&m71, (!&s0 & -&s1 & !&s5 & -&s2)), Cell::new(&m72, (!&s1 & -&s6)), Cell::new(&m73, (!&s6 & -&s7)), Cell::new(&m74, !&s7)]);
    let l3 = RectLattice::from_cm([-1.8929550000000002, -1.8929550000000002], [1.26197, 1.26197], vec![vec![u1_6.clone(), u1_7.clone(), u1_8.clone()], vec![u1_3.clone(), u1_4.clone(), u1_5.clone()], vec![u1_0.clone(), u1_1.clone(), u1_2.clone()]]).outer(&u2);
    let u0 = Universe::new(vec![Cell::new(&l3, (!&s8 & -&s9 & !&s10 & -&s11 & !&s12 & -&s13))]);
    let root = Geometry::from_universe(u0).materials(&[&m0, &m1, &m2, &m3, &m4, &m5, &m6, &m7, &m8, &m9, &m10, &m11, &m12, &m13, &m14, &m15, &m16, &m17, &m18, &m19, &m20, &m21, &m22, &m23, &m24, &m25, &m26, &m27, &m28, &m29, &m30, &m31, &m32, &m33, &m34, &m35, &m36, &m37, &m38, &m39, &m40, &m41, &m42, &m43, &m44, &m45, &m46, &m47, &m48, &m49, &m50, &m51, &m52, &m53, &m54, &m55, &m56, &m57, &m58, &m59, &m60, &m61, &m62, &m63, &m64, &m65, &m66, &m67, &m68, &m69, &m70, &m71, &m72, &m73, &m74, &m75]);
    root
}

const JOULE_PER_EV: f64 = 1.602176634e-19;
/// Volume of one fuel segment \[cm^3\] (the model's `volume`).
const VOLUME: f64 = 0.06674732823364922;

/// `(tag, step, material, nuclide, rest)` lines of the reference.
fn reference(file: &str) -> Vec<Vec<String>> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("verification_and_validation/deplete_with_transport_vs_openmc/openmc_outputs").join(file);
    match std::fs::read_to_string(&path) {
        Ok(text) => text.lines().map(|l| l.split_whitespace().map(String::from).collect()).collect(),
        Err(e) => panic!("{}: {e}", path.display()),
    }
}

fn number(word: &str) -> f64 {
    match word.parse() {
        Ok(v) => v,
        Err(e) => panic!("{word}: {e}"),
    }
}

/// Worst relative difference of `ours` from `theirs`, keeping where it was.
fn worst(acc: &mut (f64, String), ours: f64, theirs: f64, at: impl Fn() -> String) {
    let d = if ours == theirs { 0.0 } else { (ours - theirs).abs() / theirs.abs().max(ours.abs()) };
    if d > acc.0 {
        *acc = (d, format!("{}: {ours:e} against {theirs:e}", at()));
    }
}

/// Worst relative differences from **stock** OpenMC as measured on 2026-12-26,
/// rounded up in the third figure: regression gates, set after measuring, not
/// acceptance criteria.
const STOCK_K: f64 = 1.62e-10;
const STOCK_ATOMS: f64 = 1.16e-8;
const STOCK_RATES: f64 = 3.80e-8;

#[test]
#[ignore = "needs the ENDF/B-VIII.0 HDF5 library (OUTRAM_ICSBEP_XS)"]
fn deplete_with_transport_matches_openmc() {
    let settings = KeffSettings {
        temperature_k: 293.6,
        source_only_fissionable: false,
        ..KeffSettings::new(100, 0, 10)
    }
    .seed(1);
    let source = SourceBox { lower: Position::new(-1.8929550000000002, -1.8929550000000002, -10.0), upper: Position::new(1.8929550000000002, 1.8929550000000002, 10.0) };

    // The transport nuclides in OpenMC's load order: the model's materials,
    // then the chain nuclides the first reaction tally adds.
    let mut model = outrammc::Model::new(geometry(), outrammc::Settings::from_keff(&settings, source)).also_load(&["I135", "Cs135"]);
    let nuclides = match model.load_with_thermal::<core::convert::Infallible, core::convert::Infallible>(|name, _, _| Ok(nuclide(name)), |table, _| Ok((thermal(table), vec!["H1".to_string()]))) {
        Ok(nuclides) => nuclides,
        Err(e) => panic!("{e}"),
    };

    let chain_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../upstream/openmc/tests/chain_simple.xml");
    let chain = match DepletionChain::from_chain_xml_file(&chain_path, 0.0253) {
        Ok(chain) => chain,
        Err(e) => panic!("{e}"),
    };
    let names: Vec<String> = chain.nuclide_names().iter().map(|s| (*s).to_owned()).collect();
    let data: Vec<ChainNuclideData> = chain
        .nuclides()
        .iter()
        .map(|n| ChainNuclideData {
            transport: nuclides.iter().position(|t| t.name == n.name),
            fission_q: n.fission_q_ev.unwrap_or(0.0),
            ..ChainNuclideData::default()
        })
        .collect();

    let (geom, materials) = model.parts();
    let depletable: Vec<usize> = (0..72).collect();
    // `Material.get_nuclide_atom_densities() * 1e24 * volume`.
    let n0: Vec<Vec<f64>> = depletable
        .iter()
        .map(|&m| {
            names
                .iter()
                .map(|name| {
                    materials[m].components.iter().find(|c| nuclides[c.nuclide_idx].name == *name).map_or(0.0, |c| c.atom_density * 1.0e24 * VOLUME)
                })
                .collect()
        })
        .collect();

    let log = outram_mc_libs::outrammc::lib::TrackLog::new(5000, 100000);
    let mut settings = settings;
    settings.track_log = Some(log.clone());
    let mut op = match CoupledOperator::new(
        Arc::new(geom.clone()),
        Arc::new(nuclides),
        materials.to_vec(),
        source,
        settings,
        depletable,
        vec![VOLUME; 72],
        chain,
        data,
        vec![1.0e-5, 2.0e7],
        CoupledNormalization::FissionQ,
    ) {
        Ok(op) => op.with_direct_rates().with_round_number().with_upstream_seed(),
        Err(e) => panic!("{e}"),
    };
    let power = 2.337e15 * 4.0 * JOULE_PER_EV * 1e6;
    let mut integrator = match DepletionIntegrator::new(Integrator::Predictor, CramSolver::Cram48, vec![15.0 * 24.0 * 60.0 * 60.0; 3], vec![power; 3]) {
        Ok(integrator) => integrator,
        Err(e) => panic!("{e}"),
    };
    let records = match integrator.integrate(&mut op, n0, true) {
        Ok(records) => records,
        Err(e) => panic!("{e:?}"),
    };
    assert_eq!(records.len(), 4);

    // One reference file against our run: every value compared.
    let compare = |file: &str| {
        let (mut ks, mut atoms, mut rates) = (Vec::new(), (0.0, String::new()), (0.0, String::new()));
        let (mut n_atoms, mut n_rates) = (0, 0);
        let (mut diff_atoms, mut diff_rates) = (0, 0);
        let (mut diff_atoms, mut diff_rates) = (0, 0);
        for line in reference(file) {
            let step = |w: &str| number(w) as usize;
            match line[0].as_str() {
                "K" => ks.push((records[step(&line[1])].k.value, number(&line[2]))),
                "ATOMS" => {
                    let (s, m) = (step(&line[1]), step(&line[2]) - 1);
                    let Some(j) = names.iter().position(|n| *n == line[3]) else { panic!("{} not in the chain", line[3]) };
                    diff_atoms += usize::from(records[s].n[m][j].to_bits() != number(&line[4]).to_bits());
                    diff_atoms += usize::from(records[s].n[m][j].to_bits() != number(&line[4]).to_bits());
                    worst(&mut atoms, records[s].n[m][j], number(&line[4]), || format!("step {s} material {} {}", m + 1, line[3]));
                    n_atoms += 1;
                }
                "RATE" => {
                    let (s, m) = (step(&line[1]), step(&line[2]) - 1);
                    let ours = records[s].rates.0[m].micro_rates.get(&line[3]).map_or(0.0, |r| match line[4].as_str() {
                        "(n,gamma)" => r.gamma,
                        "fission" => r.fission,
                        other => panic!("reaction {other}"),
                    });
                    diff_rates += usize::from(ours.to_bits() != number(&line[5]).to_bits());
                    diff_rates += usize::from(ours.to_bits() != number(&line[5]).to_bits());
                    worst(&mut rates, ours, number(&line[5]), || format!("step {s} material {} {} {}", m + 1, line[3], line[4]));
                    n_rates += 1;
                }
                _ => {}
            }
        }
        println!("{file}: differing bits {diff_atoms} atoms, {diff_rates} rates; {n_atoms} atoms worst {:e} {}; {n_rates} rates worst {:e} {}", atoms.0, atoms.1, rates.0, rates.1);
        assert_eq!(n_atoms, 4 * 72 * names.len());
        assert_eq!(n_rates, 4 * 72 * names.len() * 2);
        assert_eq!(ks.len(), 4);
        (ks, atoms, rates, diff_atoms, diff_rates)
    };

    // PETIR's maths preloaded into OpenMC: bit for bit.
    let (ks, atoms, rates, diff_atoms, diff_rates) = compare("reference.txt");
    for (i, (ours, theirs)) in ks.iter().enumerate() {
        assert_eq!(ours.to_bits(), theirs.to_bits(), "k at step {i}: {ours} against {theirs}");
    }
    assert_eq!(diff_atoms, 0, "atoms not bit-identical; worst {:e} {}", atoms.0, atoms.1);
    assert_eq!(diff_rates, 0, "rates not bit-identical; worst {:e} {}", rates.0, rates.1);

    // Stock OpenMC (glibc, its own BLAS): the size of what the shim removes.
    let (ks, atoms, rates, ..) = compare("reference_stock.txt");
    let k_worst = ks.iter().map(|(ours, theirs)| (ours - theirs).abs() / theirs).fold(0.0_f64, f64::max);
    println!("stock: k worst {k_worst:e}");
    assert!(k_worst <= STOCK_K, "k against stock OpenMC: {k_worst:e}");
    assert!(atoms.0 <= STOCK_ATOMS, "atoms against stock OpenMC: {:e} {}", atoms.0, atoms.1);
    assert!(rates.0 <= STOCK_RATES, "rates against stock OpenMC: {:e} {}", rates.0, rates.1);
}
