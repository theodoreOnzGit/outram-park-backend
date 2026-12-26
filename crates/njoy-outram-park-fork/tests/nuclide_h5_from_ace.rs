// SPDX-License-Identifier: AGPL-3.0-only

//! `write_nuclide(nuclide_from_ace(table))` against OpenMC's
//! `IncidentNeutron.from_ace(table).export_to_hdf5` (gh:#2234).
//!
//! Methodology and results:
//! `verification_and_validation/hdf5_from_ace/README.md`.

#![cfg(feature = "long-tests")]

use njoy_outram_park_fork::acer::read::{self, inflate_gzip};
use njoy_outram_park_fork::hdf5::from_ace::nuclide_from_ace;
use njoy_outram_park_fork::hdf5::nuclide_write::write_nuclide;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Every group, dataset and attribute of a file, as comparable text. Floats
/// are compared by their bytes (datasets) or their debug form, which round
/// trips (attributes).
fn contents(file: &hdf5_pure::File) -> BTreeMap<String, String> {
    fn walk(file: &hdf5_pure::File, path: &str, group: hdf5_pure::Group<'_>, out: &mut BTreeMap<String, String>) {
        for (name, value) in group.attrs().unwrap() {
            out.insert(format!("{path} @{name}"), format!("{value:?}"));
        }
        for name in group.datasets().unwrap() {
            let child = format!("{path}/{name}");
            let d = file.dataset(&child).unwrap();
            for (name, value) in d.attrs().unwrap() {
                out.insert(format!("{child} @{name}"), format!("{value:?}"));
            }
            let data = format!("{:?} {:?} {:?}", d.dtype().unwrap(), d.shape().unwrap(), d.read_raw().unwrap());
            out.insert(child, data);
        }
        for name in group.groups().unwrap() {
            let child = format!("{path}/{name}");
            out.insert(format!("{child}/"), String::new());
            walk(file, &child, file.group(&child).unwrap(), out);
        }
    }
    let mut out = BTreeMap::new();
    walk(file, "", file.root(), &mut out);
    out
}

fn here(parts: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(parts)
}

fn converted(name: &str) -> Vec<u8> {
    let table = read::read(&here(&format!("../../reference-data/ace/reference-njoy/endf-b-viii.0/900K/{name}.ace.gz"))).unwrap();
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("njoy_{name}.h5"));
    write_nuclide(&out, &nuclide_from_ace(&table).unwrap()).unwrap();
    std::fs::read(out).unwrap()
}

#[test]
fn light_nuclides_are_bit_identical_to_openmc() {
    for name in ["Li6", "Li7", "Be9"] {
        let path = here(&format!("verification_and_validation/hdf5_from_ace/openmc_outputs/{name}.h5.gz"));
        let openmc = inflate_gzip(&std::fs::read(&path).unwrap(), &path).unwrap();
        let openmc = contents(&hdf5_pure::File::from_bytes(openmc).unwrap());
        let ours = contents(&hdf5_pure::File::from_bytes(converted(name)).unwrap());
        assert!(openmc.len() > 400, "{name}: only {} items read", openmc.len());
        let differ: Vec<&String> = openmc
            .keys()
            .chain(ours.keys())
            .filter(|k| openmc.get(*k) != ours.get(*k))
            .collect();
        assert!(differ.is_empty(), "{name}: {} differ, first {:?}", differ.len(), &differ[..differ.len().min(10)]);
    }
}

/// F19 and Zr are compared by `compare.py` only (file size); here they must
/// at least convert. A fissionable table is refused by name.
#[test]
fn what_converts_and_what_is_refused() {
    for name in ["F19", "Zr090", "Zr091", "Zr092", "Zr094", "Zr096"] {
        assert!(!converted(name).is_empty(), "{name}");
    }
    let table = read::read(&here("../../reference-data/ace/reference-njoy/endf-b-viii.0/293.6K/U234.ace.gz")).unwrap();
    let refusal = nuclide_from_ace(&table).unwrap_err().to_string();
    assert!(refusal.contains("fission"), "{refusal}");
}
