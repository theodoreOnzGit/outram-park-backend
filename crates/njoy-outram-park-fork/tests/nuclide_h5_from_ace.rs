// SPDX-License-Identifier: AGPL-3.0-only

//! `write_nuclide(nuclide_from_ace(table))` against OpenMC's
//! `IncidentNeutron.from_ace(table).export_to_hdf5` (gh:#2234).
//!
//! Methodology and results:
//! `verification_and_validation/hdf5_from_ace/README.md`.

#![cfg(feature = "long-tests")]

use njoy_outram_park_fork::acer::read::{self, inflate_gzip};
use njoy_outram_park_fork::hdf5::from_ace::nuclide_from_ace;
use njoy_outram_park_fork::hdf5::nuclide_write::{write_nuclide, write_nuclide_as_openmc, NuclideData};
use njoy_outram_park_fork::hdf5::thermal_from_ace::{thermal_from_ace, write_thermal};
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

/// (temperature, name, items, FNV-1a) of the file **OpenMC** writes for each
/// table of the record, hashed by [`digest`].
const OPENMC_DIGESTS: [(&str, &str, usize, u64); 16] = [
    ("900K", "Li6", 1114, 0xbe6ad4ededd504dd),
    ("900K", "Li7", 1203, 0x9d2590525386cef1),
    ("900K", "Be9", 404, 0xf9142c8caea87c50),
    ("900K", "F19", 7344, 0x81948f455e8b2715),
    ("900K", "Zr090", 3457, 0x6f82c7068019fb13),
    ("900K", "Zr091", 5175, 0x4a9667d89cad0a4b),
    ("900K", "Zr092", 5750, 0x3f7c02cdc28ade5e),
    ("900K", "Zr094", 9061, 0x93b1e55d04e3104c),
    ("900K", "Zr096", 1695, 0xb4659cc841bb8de2),
    ("293.6K", "U234", 2123, 0x435e7d1e13cc81cb),
    ("293.6K", "U235", 13543, 0xcbbc0937e45f3ab7),
    ("293.6K", "U236", 2119, 0xb61ff45f8f388dcd),
    ("293.6K", "U238", 8719, 0xd711eab4b051b495),
    ("thermal", "Al27_tsl_20K_16b_iwt2", 30, 0x678587c23697a660),
    ("thermal", "HinH2O_283.6K_64b_iwt0", 19, 0xa93ab4986feb8c16),
    ("thermal", "HinH2O_283.6K_64b_iwt2", 23, 0xc0f4cae8a839baab),
];

/// FNV-1a over the comparable contents, and their count.
fn digest(bytes: Vec<u8>) -> (usize, u64) {
    let items = contents(bytes);
    let mut h = 0xcbf2_9ce4_8422_2325_u64;
    for (k, v) in &items {
        for b in k.bytes().chain([0]).chain(v.bytes()).chain([0]) {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    (items.len(), h)
}

#[test]
fn every_recorded_table_matches_openmcs_digest() {
    let wrong: Vec<String> = OPENMC_DIGESTS
        .iter()
        .filter_map(|&(dir, name, items, hash)| {
            let bytes = if dir == "thermal" { converted_thermal(name) } else { converted(dir, name, "") };
            let got = digest(bytes);
            (got != (items, hash)).then(|| format!("{name}: {got:?}"))
        })
        .collect();
    assert!(wrong.is_empty(), "differ from OpenMC: {wrong:?}");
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

fn converted_thermal(name: &str) -> Vec<u8> {
    let ace = here(&format!("../../reference-data/ace/reference-njoy/endf-b-viii.0/thermal/{name}.ace.gz"));
    let table = must(read::read(&ace), name);
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("njoy_{name}.h5"));
    must(write_thermal(&out, &must(thermal_from_ace(&table, None), name)), name);
    must(std::fs::read(out), name)
}

/// gh:#2234: a prompt-only nu-bar table. OpenMC writes it without a `total_nu`
/// group; [`write_nuclide`] refuses that file, [`write_nuclide_as_openmc`]
/// writes it. Result (2026-12-27, U235 edited with `edit_ace_laws.py ...
/// prompt`, h5py): identical to OpenMC's file.
#[test]
fn a_prompt_only_nubar_is_written_only_as_openmc() {
    let mut data = converted_data("293.6K", "U236");
    data.total_nu = None;
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join("njoy_U236_prompt_only.h5");
    assert!(write_nuclide(&out, &data).is_err());
    must(write_nuclide_as_openmc(&out, &data), "prompt-only");
    let written = contents(must(std::fs::read(&out), "prompt-only"));
    assert!(!written.keys().any(|k| k.contains("total_nu")));
}
