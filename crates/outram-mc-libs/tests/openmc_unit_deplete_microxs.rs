// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 OUTRAM PARK contributors.
//
// Ported from OpenMC v0.16.0 (617d35a), MIT licence:
// tests/unit_tests/test_deplete_microxs.py.

//! OpenMC's `MicroXS` unit tests on the Python-like `outrammc.deplete` API
//! (gh:#2201). Research, education and V&V only.
//!
//! Methodology: upstream's arrays and expected values (`pytest.approx`,
//! relative 1e-6). The port's `MicroXS` is one flat
//! `[nuclide][reaction][group]` array with its group count.
//!
//! Results, 2026-12-24: all pass.
//!
//! Not ported: `test_from_multigroup_flux` / `_same` / `_zero_flux` (they
//! need pointwise data for a chain's nuclides through OpenMC's library;
//! `microxs_on_reconr_data` covers the collapse), and the tests of
//! `get_microxs_and_flux`'s tally set-up.
#![cfg(feature = "std")]

use outram_mc_libs::outrammc::deplete::MicroXS;

fn micro(nuclides: &[&str], reactions: &[&str], data: &[f64]) -> MicroXS {
    let own = |v: &[&str]| v.iter().map(|s| s.to_string()).collect();
    match MicroXS::new(data.to_vec(), own(nuclides), own(reactions), 1) {
        Ok(m) => m,
        Err(e) => panic!("{e}"),
    }
}

#[track_caller]
fn entry(m: &MicroXS, nuclide: &str, reaction: &str, expected: f64) {
    let ours = m.get(nuclide, reaction, 0).unwrap_or(f64::NAN);
    assert!((ours - expected).abs() <= (1e-6 * expected.abs()).max(1e-12), "{nuclide} {reaction}: {ours} != {expected}");
}

fn merged(a: &MicroXS, b: &MicroXS, prefer_other: bool) -> MicroXS {
    match a.merge(b, prefer_other) {
        Ok(m) => m,
        Err(e) => panic!("{e}"),
    }
}

/// `test_from_array`; an array that does not fit its labels is refused.
#[test]
fn from_array() {
    let nuclides = ["U234", "U235", "U238", "U236", "O16", "O17", "I135", "Xe135", "Xe136", "Cs135", "Gd157", "Gd156"];
    let data = [
        0.1, 0.0, 0.1, 0.0, 0.9, 0.0, 0.4, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.1, 0.0, 0.9, 0.0, 0.0, 0.0, 0.0, 0.0, 0.1, 0.0, 0.1,
    ];
    let m = micro(&nuclides, &["fission", "(n,gamma)"], &data);
    entry(&m, "Xe135", "(n,gamma)", 0.9);
    let own = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert!(MicroXS::new(data[..23].to_vec(), own(&nuclides), own(&["fission", "(n,gamma)"]), 1).is_err());
}

/// `test_csv`, read side: upstream's `micro_xs_simple.csv` (the port has no
/// `to_csv`).
#[test]
fn csv_reads() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../upstream/openmc/tests/micro_xs_simple.csv");
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) => panic!("{path}: {e}"),
    };
    let m = match MicroXS::from_csv(&text) {
        Ok(m) => m,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(m.groups(), 1);
    for line in text.lines().skip(1).filter(|l| !l.trim().is_empty()) {
        let f: Vec<&str> = line.split(',').collect();
        let (nuclide, reaction) = (f[0], line.trim_start_matches(f[0]).trim_start_matches(','));
        let (reaction, value) = match reaction.strip_prefix('"').and_then(|r| r.split_once('"')) {
            Some((r, rest)) => (r, rest.rsplit(',').next()),
            None => (f[1], f.last().copied()),
        };
        let value: f64 = value.and_then(|v| v.trim().parse().ok()).unwrap_or(f64::NAN);
        assert_eq!(m.get(nuclide, reaction, 0), Some(value), "{line}");
    }
}

/// `test_merge_disjoint`.
#[test]
fn merge_disjoint() {
    let a = micro(&["U235", "U238"], &["fission", "(n,gamma)"], &[1.0, 2.0, 3.0, 4.0]);
    let b = micro(&["Pu239"], &["(n,2n)"], &[5.0]);
    let m = merged(&a, &b, true);
    assert_eq!(m.nuclides(), ["U235", "U238", "Pu239"]);
    assert_eq!(m.reactions(), ["fission", "(n,gamma)", "(n,2n)"]);
    entry(&m, "U235", "fission", 1.0);
    entry(&m, "U238", "(n,gamma)", 4.0);
    entry(&m, "Pu239", "(n,2n)", 5.0);
    entry(&m, "U235", "(n,2n)", 0.0);
    entry(&m, "Pu239", "fission", 0.0);
}

/// `test_merge_prefer_other` and `test_merge_prefer_self`.
#[test]
fn merge_overlapping() {
    let a = micro(&["U235", "U238"], &["fission", "(n,gamma)"], &[1.0, 2.0, 3.0, 4.0]);
    let b = micro(&["U235"], &["fission", "(n,2n)"], &[9.0, 5.0]);
    for (prefer_other, fission) in [(true, 9.0), (false, 1.0)] {
        let m = merged(&a, &b, prefer_other);
        assert_eq!(m.nuclides(), ["U235", "U238"]);
        assert_eq!(m.reactions(), ["fission", "(n,gamma)", "(n,2n)"]);
        entry(&m, "U235", "fission", fission);
        entry(&m, "U235", "(n,gamma)", 2.0);
        entry(&m, "U235", "(n,2n)", 5.0);
        entry(&m, "U238", "fission", 3.0);
        entry(&m, "U238", "(n,gamma)", 4.0);
        entry(&m, "U238", "(n,2n)", 0.0);
    }
}
