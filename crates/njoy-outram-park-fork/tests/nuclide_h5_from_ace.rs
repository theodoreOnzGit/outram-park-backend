// SPDX-License-Identifier: AGPL-3.0-only

//! `write_nuclide(nuclide_from_ace(table))` against OpenMC's
//! `IncidentNeutron.from_ace(table).export_to_hdf5` (gh:#2234).
//!
//! Methodology and results:
//! `verification_and_validation/hdf5_from_ace/README.md`.

#![cfg(feature = "long-tests")]

use njoy_outram_park_fork::acer::read::{self, inflate_gzip};
use njoy_outram_park_fork::hdf5::from_ace::nuclide_from_ace;
use njoy_outram_park_fork::hdf5::nuclide_write::{write_nuclide, NuclideData};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Unwrap, naming what failed.
fn must<T, E: std::fmt::Display>(result: Result<T, E>, what: &str) -> T {
    match result {
        Ok(v) => v,
        Err(e) => panic!("{what}: {e}; the test cannot compare without it"),
    }
}

/// Every group, dataset and attribute below `group`, as comparable text.
/// Dataset values are compared by their bytes; attribute floats by their
/// debug form, which round trips.
fn walk(file: &hdf5_pure::File, path: &str, group: hdf5_pure::Group<'_>, out: &mut BTreeMap<String, String>) {
    for (name, value) in must(group.attrs(), path) {
        out.insert(format!("{path} @{name}"), format!("{value:?}"));
    }
    for name in must(group.datasets(), path) {
        let child = format!("{path}/{name}");
        let d = must(file.dataset(&child), &child);
        for (name, value) in must(d.attrs(), &child) {
            out.insert(format!("{child} @{name}"), format!("{value:?}"));
        }
        let data = format!("{:?} {:?} {:?}", must(d.dtype(), &child), must(d.shape(), &child), must(d.read_raw(), &child));
        out.insert(child, data);
    }
    for name in must(group.groups(), path) {
        let child = format!("{path}/{name}");
        out.insert(format!("{child}/"), String::new());
        walk(file, &child, must(file.group(&child), &child), out);
    }
}

fn contents(bytes: Vec<u8>) -> BTreeMap<String, String> {
    let file = must(hdf5_pure::File::from_bytes(bytes), "parsing HDF5");
    let mut out = BTreeMap::new();
    walk(&file, "", file.root(), &mut out);
    out
}

fn here(parts: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(parts)
}

fn converted_data(temperature: &str, name: &str) -> NuclideData {
    let ace = here(&format!("../../reference-data/ace/reference-njoy/endf-b-viii.0/{temperature}/{name}.ace.gz"));
    let table = must(read::read(&ace), name);
    must(nuclide_from_ace(&table), name)
}

fn converted(temperature: &str, name: &str, tag: &str) -> Vec<u8> {
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("njoy_{name}{tag}.h5"));
    must(write_nuclide(&out, &converted_data(temperature, name)), name);
    must(std::fs::read(out), name)
}

#[test]
fn committed_nuclides_are_bit_identical_to_openmc() {
    for (temperature, name) in [("900K", "Li6"), ("900K", "Li7"), ("900K", "Be9"), ("293.6K", "U236")] {
        let path = here(&format!("verification_and_validation/hdf5_from_ace/openmc_outputs/{name}.h5.gz"));
        let openmc = must(inflate_gzip(&must(std::fs::read(&path), name), &path), name);
        let openmc = contents(openmc);
        let ours = contents(converted(temperature, name, "_cmp"));
        assert!(openmc.len() > 400, "{name}: only {} items read", openmc.len());
        let differ: Vec<&String> = openmc
            .keys()
            .chain(ours.keys())
            .filter(|k| openmc.get(*k) != ours.get(*k))
            .collect();
        assert!(differ.is_empty(), "{name}: {} differ, first {:?}", differ.len(), &differ[..differ.len().min(10)]);
    }
}

/// The other tables of the record are compared by `compare.py` only (file
/// size); here they must at least convert and write.
#[test]
fn the_other_recorded_tables_convert_and_write() {
    for name in ["F19", "Zr090", "Zr091", "Zr092", "Zr094", "Zr096"] {
        assert!(!converted("900K", name, "").is_empty(), "{name}");
    }
    for name in ["U234", "U235", "U238"] {
        assert!(!converted("293.6K", name, "").is_empty(), "{name}");
    }
}

/// A table that is not continuous-energy neutron data is refused by name.
#[test]
fn a_non_neutron_table_is_refused() {
    let ace = here("../../reference-data/ace/reference-njoy/synthetic/0K/Z6-photonuclear.ace.gz");
    let table = must(read::read(&ace), "photonuclear table");
    match nuclide_from_ace(&table) {
        Ok(_) => panic!("a photonuclear table must not convert"),
        Err(e) => assert!(e.to_string().contains("continuous-energy neutron"), "{e}"),
    }
}
