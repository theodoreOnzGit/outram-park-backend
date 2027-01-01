// SPDX-License-Identifier: AGPL-3.0-only

//! `IncidentNeutron::from_njoy` and `ThermalData::use_endf_data` against
//! OpenMC's `from_njoy` (gh:#2253, gh:#2254).
//!
//! Methodology and results:
//! `verification_and_validation/hdf5_from_njoy/README.md`.

#![cfg(feature = "long-tests")]

use njoy_outram_park_fork::acer::read;
use njoy_outram_park_fork::deck::{run_deck, DeckOptions};
use njoy_outram_park_fork::endf::tape::Tape;
use njoy_outram_park_fork::hdf5::from_njoy::{sum_functions, FissionEnergyRelease, IncidentNeutron, NjoyTapes};
use njoy_outram_park_fork::hdf5::function1d::{Function1D, Polynomial, Tabulated1D};
use njoy_outram_park_fork::hdf5::thermal_from_ace::{write_thermal, Elastic, Inelastic, ThermalData};
use njoy_outram_park_fork::reference_data::reference_endf_or_skip;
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

fn tape(path: &Path) -> Tape {
    let bytes = must(std::fs::read(path), "reading a tape");
    must(Tape::from_bytes(&bytes), "parsing a tape")
}

/// (items, FNV-1a) of the file **OpenMC 617d35a's**
/// `IncidentNeutron.from_njoy(U234, temperatures=[293.6])` writes with
/// NJOY2016.80.
const OPENMC_U234: (usize, u64) = (2170, 541938382503740950);

#[test]
fn u234_from_njoy_is_openmcs_file() {
    let Some(endf) = reference_endf_or_skip("n-092_U_234-ENDF8.0.endf", "U234 from_njoy") else {
        return;
    };
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join("from_njoy_u234");
    must(std::fs::create_dir_all(&work), "work directory");
    must(std::fs::copy(&endf, work.join("tape20")), "tape20");
    let deck = include_str!("../verification_and_validation/hdf5_from_njoy/u234_293p6K.deck");
    let options = DeckOptions { workdir: Some(work.clone()), ..DeckOptions::default() };
    must(run_deck(deck, &options), "the NJOY deck");
    let tapes = NjoyTapes {
        endf: tape(&endf),
        pendf: tape(&work.join("tape21")),
        heatr: tape(&work.join("tape24")),
        heatr_local: tape(&work.join("tape23")),
    };
    let ace = must(read::read(&work.join("tape27")), "the ACE table");
    let data = must(IncidentNeutron::from_njoy(&ace, &tapes), "from_njoy");
    let out = work.join("U234.h5");
    must(data.export_to_hdf5(&out), "export_to_hdf5");
    assert_eq!(digest(must(std::fs::read(&out), "U234.h5")), OPENMC_U234);
}

/// `openmc.data.sum_functions`: union grid for tables, coefficients otherwise.
#[test]
fn sum_functions_follows_openmc() {
    let table = |x: Vec<f64>, y: Vec<f64>| Function1D::Tabulated(must(Tabulated1D::lin_lin(x, y), "table"));
    let poly = |coef: Vec<f64>| Function1D::Polynomial(Polynomial { coef });
    let sum = must(sum_functions(&[&poly(vec![1.0, 2.0]), &poly(vec![3.0])]), "polynomials");
    assert_eq!(sum, poly(vec![4.0, 2.0]));
    let a = table(vec![1.0, 3.0], vec![10.0, 30.0]);
    let b = table(vec![2.0, 3.0], vec![1.0, 1.0]);
    // `b` is zero below its first point, as `Tabulated1D.__call__` is.
    let sum = must(sum_functions(&[&a, &b]), "tables");
    assert_eq!(sum, table(vec![1.0, 2.0, 3.0], vec![10.0, 21.0, 31.0]));
}

/// One ENDF line: six 11-column fields, then MAT, MF, MT.
fn line(fields: [f64; 6], mf: i32, mt: i32) -> String {
    let mut out = String::new();
    for f in fields {
        out.push_str(&format!("{:>11}", format!("{f:.4e}")));
    }
    out.push_str(&format!("{:4}{:2}{:3}    1\n", 125, mf, mt));
    out
}

/// A one-coefficient (Sher-Beck) MF=1/MT=458, which no held evaluation has.
#[test]
fn sher_beck_release_follows_openmc() {
    // Values and uncertainties of the nine components, in `_NAMES` order.
    let values = [100.0, 5.0, 0.0, 7.0, 6.0, 4.0, 9.0, 0.0, 0.0];
    let mut text = String::from("\n");
    text += &line([92235.0, 233.0248, 1.0, 1.0, 0.0, 0.0], 1, 451);
    text += &line([0.0, 0.0, 0.0, 0.0, 0.0, 6.0], 1, 451);
    text += &line([92235.0, 233.0248, 0.0, 0.0, 0.0, 0.0], 1, 458);
    text += &line([0.0, 0.0, 0.0, 0.0, 18.0, 9.0], 1, 458);
    for three in values.chunks(3) {
        text += &line([three[0], 0.0, three[1], 0.0, three[2], 0.0], 1, 458);
    }
    let tape = must(Tape::from_bytes(text.as_bytes()), "synthetic tape");
    let data = njoy_outram_park_fork::hdf5::nuclide_write::NuclideData {
        name: "U235".into(),
        z: 92,
        a: 235,
        metastable: 0,
        atomic_weight_ratio: 233.0248,
        temperature: "294K".into(),
        kt_ev: 0.0253,
        energy: vec![1.0e-5, 2.0e7],
        reactions: vec![njoy_outram_park_fork::hdf5::nuclide_write::ReactionData {
            mt: 18,
            q_value: 0.0,
            center_of_mass: false,
            xs: vec![1.0, 1.0],
            threshold_idx: 0,
            redundant: false,
            products: vec![njoy_outram_park_fork::hdf5::nuclide_laws::Product {
                particle: "neutron".into(),
                emission_mode: njoy_outram_park_fork::hdf5::nuclide_laws::EmissionMode::Prompt,
                decay_rate: 0.0,
                yield_: Function1D::Polynomial(Polynomial { coef: vec![2.4, 1.0e-7] }),
                distribution: vec![],
                applicability: vec![],
            }],
        }],
        total_nu: None,
        urr: vec![],
    };
    let f = must(FissionEnergyRelease::from_endf(&tape, 125, &data), "from_endf");
    let coef = |f: &Function1D| match f {
        Function1D::Polynomial(p) => p.coef.clone(),
        Function1D::Tabulated(_) => Vec::new(),
    };
    assert_eq!(coef(&f.fragments), [100.0]);
    assert_eq!(coef(&f.prompt_neutrons), [5.0, 1.307 - 8.07e6 * 1.0e-7]);
    assert_eq!(coef(&f.delayed_photons), [6.0, -0.075]);
    assert_eq!(coef(&f.betas), [4.0, -0.075]);
    assert_eq!(coef(&f.neutrinos), [9.0, -0.105]);
    assert_eq!(coef(&must(f.q_prompt(), "q_prompt")), [112.0, 1.307 - 8.07e6 * 1.0e-7 - 1.0]);
    // 100 + 5 + 0 + 7 + 6 + 4, the prompt neutrons' slope, -0.075 twice, -1.
    let q = coef(&must(f.q_recoverable(), "q_recoverable"));
    assert_eq!(q[0], 122.0);
    assert!((q[1] - (1.307 - 0.807 - 0.15 - 1.0)).abs() < 1e-12, "{q:?}");
}

/// ZrH's incoherent elastic from MF=7, against OpenMC 617d35a's
/// `ThermalScattering.from_endf` on the same evaluation.
#[test]
fn zrh_incoherent_elastic_comes_from_the_evaluation() {
    let Some(endf) = reference_endf_or_skip("tsl-HinZrH-ENDF8.0.endf", "ZrH elastic") else {
        return;
    };
    let table = must(Tabulated1D::lin_lin(vec![1.0e-5, 4.0], vec![1.0, 1.0]), "table");
    let mut data = ThermalData {
        name: "c_H_in_ZrH".into(),
        atomic_weight_ratio: 0.999167,
        energy_max: 4.0,
        kt_ev: 0.0255,
        temperature: "296K".into(),
        nuclides: vec!["H1".into()],
        inelastic_xs: table,
        inelastic: Inelastic::Discrete { energy_out: vec![1.0], mu_out: vec![0.0], shape: [1, 1, 1], skewed: false },
        elastic: None,
    };
    let evaluation = tape(&endf);
    must(data.use_endf_data(&evaluation, false), "use_endf_data");
    let Some(Elastic::IncoherentEndf(a)) = data.elastic.clone() else {
        panic!("ZrH is LTHR=2: analytic incoherent elastic expected");
    };
    assert_eq!((a.bound_xs, a.debye_waller), (81.98006, 8.486993));
    let out = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("c_H_in_ZrH_endf.h5");
    must(write_thermal(&out, &data), "write_thermal");
    let items = contents(must(std::fs::read(out), "thermal file"));
    assert!(items["/c_H_in_ZrH/296K/elastic/distribution @type"].contains("incoherent_elastic"));
    assert!(items.contains_key("/c_H_in_ZrH/296K/elastic/distribution/debye_waller"));
}
