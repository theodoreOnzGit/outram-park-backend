// SPDX-License-Identifier: AGPL-3.0-only

//! The path that skips HDF5 against the path through it, bit for bit
//! (gh:#2234, phase 4). Research, education and V&V only.
//!
//! **Methodology.** The same three NJOY2016 ACE tables (U234, U235, U238 at
//! 293.6 K) become nuclides twice: directly (`Nuclide::from_ace`), and by
//! `nuclide_from_ace` + `write_nuclide` + `read_nuclide` + `Nuclide::from_hdf5`.
//! Each set runs the same bare uranium sphere (r = 8.7407 cm, 2000 particles,
//! 5 inactive of 20 batches). Pass criterion: `k` of every generation, the
//! combined `k` and a tally (flux, total, absorption, fission, nu-fission)
//! have the same bits.
//!
//! **Results**: `verification_and_validation/openmc_xml_export/README.md`.

#![cfg(all(feature = "std", feature = "long-tests"))]

use njoy_outram_park_fork::acer::read::{self, RawAceTable};
use njoy_outram_park_fork::hdf5::from_ace::nuclide_from_ace;
use njoy_outram_park_fork::hdf5::nuclide_read::read_nuclide;
use njoy_outram_park_fork::hdf5::nuclide_write::write_nuclide;
use outram_mc_libs::outrammc::data::Nuclide;
use outram_mc_libs::outrammc::{
    self as openmc, cm, FilterKind, MaterialFilter, ScoreType, Tally,
};
use std::path::Path;

/// Unwrap, naming what failed.
fn must<T, E: std::fmt::Debug>(result: Result<T, E>, what: &str) -> T {
    match result {
        Ok(v) => v,
        Err(e) => panic!("{what}: {e:?}; the comparison cannot run without it"),
    }
}

fn table(name: &str) -> RawAceTable {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../reference-data/ace/reference-njoy/endf-b-viii.0/293.6K/{name}.ace.gz"));
    must(read::read(&path), name)
}

fn direct(name: &str) -> Nuclide {
    must(Nuclide::from_ace(&table(name), name), name)
}

fn through_hdf5(name: &str) -> Nuclide {
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("phase4_{name}.h5"));
    must(write_nuclide(&out, &must(nuclide_from_ace(&table(name)), name)), name);
    must(Nuclide::from_hdf5(&must(read_nuclide(&out), name), name), name)
}

/// `k` by generation, the combined `k` and the tally bins, as bits.
type Bits = (Vec<u64>, Option<(u64, u64)>, Vec<(u64, u64)>);

fn run(load: fn(&str) -> Nuclide) -> Bits {
    let uranium = openmc::Material::new("u")
        .add_nuclide("U234", 4.9e-4)
        .add_nuclide("U235", 4.5e-2)
        .add_nuclide("U238", 2.93e-3);
    let sphere = openmc::Sphere(cm(8.7407)).vacuum();
    let ball = openmc::Cell::new(&uranium, -&sphere);
    let settings = openmc::Settings::new(2000, 20, 5, [cm(-5.0); 3], [cm(5.0); 3]);
    let model = openmc::Model::new(openmc::Geometry::new(vec![ball]), settings);
    let nuclides: Vec<Nuclide> = model.nuclide_names.iter().map(|n| load(n)).collect();
    let mut tally = Tally::new(
        1,
        "material",
        vec![FilterKind::Material(MaterialFilter { material_indices: vec![0] })],
        vec![ScoreType::Flux, ScoreType::Total, ScoreType::Absorption, ScoreType::Fission, ScoreType::NuFission],
    );
    let result = must(model.run_tallied(&nuclides, Some(&mut tally)), "transport");
    (
        result.k_by_generation.iter().map(|k| k.to_bits()).collect(),
        result.k_combined.map(|(k, s)| (k.to_bits(), s.to_bits())),
        tally.bins.iter().map(|b| (b.sum.to_bits(), b.sum_sq.to_bits())).collect(),
    )
}

#[test]
fn a_bare_uranium_sphere_is_the_same_with_and_without_hdf5() {
    let (without, with) = (run(direct), run(through_hdf5));
    assert_eq!(without.0.len(), 20, "generations run");
    let k = |b: &Bits| b.1.map(|(k, _)| f64::from_bits(k));
    println!("combined k: direct {:?}, through HDF5 {:?}", k(&without), k(&with));
    let differing = without.0.iter().zip(&with.0).filter(|(a, b)| a != b).count();
    assert_eq!(differing, 0, "generations differing in k");
    assert_eq!(without.1, with.1, "combined k");
    assert_eq!(without.2, with.2, "tally bins");
}
