// SPDX-License-Identifier: AGPL-3.0-only
//! **OpenMC's `microxs` regression test**
//! (`tests/regression_tests/microxs/test.py`, v0.16.0 `617d35a`) on
//! `outrammc` (gh:#2201), `reaction_rate_mode = "direct"`.
//!
//! **Methodology.** A bare 10 cm UO2 sphere, 1000 particles, 5 + 5 batches,
//! one-group (n,gamma) and fission cross sections of U235, O16 and Xe135 (the
//! last not in the material) by material and by a one-element mesh. The
//! reference is OpenMC itself on the same ENDF/B-VIII.0 HDF5 library with
//! PETIR's maths preloaded
//! (`verification_and_validation/microxs_vs_openmc/`); upstream's own CSV
//! values are ENDF/B-VII.1. Flux and every cross section are compared bit for
//! bit (upstream allows 1e-11).
//!
//! **Results (2026-12-24):** identical, both domains.
//!
//! Not ported: the "flux" and "hybrid" modes (CASMO-40 flux collapse).

use std::path::PathBuf;

use outram_mc_libs::depletion::microxs_transport::get_microxs_and_flux_direct;
use outram_mc_libs::geometry::cell::inside;
use outram_mc_libs::outrammc::{MaterialFilter, MeshFilter, RegularMesh};
use outram_mc_libs::prelude::*;
use outram_mc_libs::tally::mesh::MeshKind;
use njoy_outram_park_fork::hdf5::nuclide_read::read_nuclide_selected;

fn nuclide(name: &str) -> Nuclide {
    let library = match std::env::var("OUTRAM_ICSBEP_XS") {
        Ok(dir) => PathBuf::from(dir),
        Err(e) => panic!("OUTRAM_ICSBEP_XS: {e}"),
    };
    let path = library.join("neutron").join(format!("{name}.h5"));
    let read = match read_nuclide_selected(&path, Some("294K"), &[]) {
        Ok(read) => read,
        Err(e) => panic!("{}: {e}", path.display()),
    };
    match Nuclide::from_hdf5(&read, name) {
        Ok(built) => built,
        Err(e) => panic!("{name}: {e}"),
    }
}

#[test]
#[ignore = "needs the ENDF/B-VIII.0 HDF5 library (OUTRAM_ICSBEP_XS)"]
fn microxs_direct_matches_openmc() {
    let nuclides = vec![nuclide("U235"), nuclide("O16"), nuclide("Xe135")];
    let geometry = Geometry::new(
        vec![SurfaceKind::sphere(0.0, 0.0, 0.0, 10.0, BoundaryType::Vacuum)],
        vec![Cell::material(1, inside(0).tokens(), 0, 293.6)],
        vec![Universe::new(0, vec![0])],
        vec![],
        0,
    );
    let materials = vec![Material::new(1, "uo2", vec![NuclideComponent::new(0, 0.023454061374079464), NuclideComponent::new(1, 0.04690812274815893)], 293.6)];
    // OpenMC's default source: isotropic, Watt, at the origin.
    let source = SourceBox { lower: Position::default(), upper: Position::default() };
    let settings = KeffSettings { temperature_k: 293.6, source_only_fissionable: false, ..KeffSettings::new(1000, 5, 5) };
    let mesh = MeshKind::Regular(RegularMesh { lower_left: [-10.0, -10.0, -1.0e300], upper_right: [10.0, 10.0, 1.0e300], dimension: [1, 1, 1] });
    let domains: [(FilterKind, u64, [[u64; 2]; 3]); 2] = [
        (FilterKind::Material(MaterialFilter { material_indices: vec![0] }), 0x4022c52b2dc42e3f, [[0x3fc2b2285c5e94e6, 0x3ff40e414df517a8], [0x3f135763cd7aed26, 0x0000000000000000], [0x3f8e4438f4a05e21, 0x0000000000000000]]),
        (FilterKind::Mesh(MeshFilter { mesh }), 0x4022c52b2dc42e3f, [[0x3fc2b2285c5e94e6, 0x3ff40e414df517a8], [0x3f135763cd7aed26, 0x0000000000000000], [0x3f8e4438f4a05e21, 0x0000000000000000]]),
    ];
    for (domain, flux, expected) in domains {
        let out = match get_microxs_and_flux_direct(&geometry, &materials, &nuclides, source, &settings, domain, &[0, 1, 2], &[ScoreType::NGamma, ScoreType::Fission]) {
            Ok(out) => out,
            Err(e) => panic!("{e}"),
        };
        assert_eq!(out.len(), 1);
        let ours: Vec<Vec<f64>> = out[0].micro.clone();
        let theirs: Vec<Vec<f64>> = expected.iter().map(|row| row.iter().map(|b| f64::from_bits(*b)).collect()).collect();
        assert_eq!(ours, theirs, "one-group cross sections");
        assert_eq!(out[0].flux.to_bits(), flux, "flux {}", out[0].flux);
    }
}
