// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 OUTRAM PARK contributors.
//
// Ported from OpenMC v0.16.0 (617d35a), MIT licence:
// tests/unit_tests/test_deplete_chain.py.

//! OpenMC's depletion-chain unit tests on the Python-like `outrammc.deplete`
//! API (gh:#2201). Research, education and V&V only.
//!
//! Methodology: upstream's test chain and rates; matrices compared with
//! `np.allclose` (relative 1e-5, absolute 1e-8), as there.
//! `Chain.from_xml` is `Chain::from_chain_xml_with_branches`.
//!
//! Results, 2026-12-24: all pass.
//!
//! Not ported: tests of the chain as an editable object (`export_to_xml`,
//! `set_fiss_q`, `get/set_branch_ratios`, `reduce`, `validate`, decay
//! sources, `from_endf` counting 3820 nuclides).
#![cfg(feature = "std")]

use njoy_outram_park_fork::hdf5::depletion_chain_xml::DepletionChainXml;
use outram_mc_libs::outrammc::deplete;
use deplete::abc::DepletionMatrix;

/// `_TEST_CHAIN`.
const CHAIN: &str = r#"<depletion_chain>
  <nuclide name="H1" reactions="0"/>
  <nuclide name="A" half_life="23652.0" decay_modes="2" decay_energy="0.0" reactions="2">
    <decay type="beta1" target="B" branching_ratio="0.6"/>
    <decay type="beta2" target="C" branching_ratio="0.4"/>
    <reaction type="(n,gamma)" Q="0.0" target="C"/>
    <reaction type="(n,p)" Q="0.0" target="B"/>
  </nuclide>
  <nuclide name="B" half_life="32904.0" decay_modes="1" decay_energy="0.0" reactions="2">
    <decay type="beta" target="A" branching_ratio="1.0"/>
    <reaction type="(n,gamma)" Q="0.0" target="C"/>
    <reaction type="(n,d)" Q="0.0" target="A"/>
  </nuclide>
  <nuclide name="C" reactions="3">
    <reaction type="fission" Q="200000000.0"/>
    <reaction type="(n,gamma)" Q="0.0" target="A" branching_ratio="0.7"/>
    <reaction type="(n,gamma)" Q="0.0" target="B" branching_ratio="0.3"/>
    <neutron_fission_yields>
      <energies>0.0253</energies>
      <fission_yields energy="0.0253">
        <products>A B</products>
        <data>0.0292737 0.002566345</data>
      </fission_yields>
    </neutron_fission_yields>
  </nuclide>
</depletion_chain>
"#;

fn chain() -> deplete::Chain {
    let xml = match DepletionChainXml::parse(CHAIN) {
        Ok(xml) => xml,
        Err(e) => panic!("chain: {e}"),
    };
    match deplete::Chain::from_chain_xml_with_branches(&xml, 0.0253) {
        Ok(chain) => chain,
        Err(e) => panic!("chain: {e}"),
    }
}

#[track_caller]
fn allclose(a: &DepletionMatrix, expected: &[[f64; 4]; 4]) {
    for (i, row) in expected.iter().enumerate() {
        for (j, &want) in row.iter().enumerate() {
            let ours = a.get(i, j);
            assert!((ours - want).abs() <= 1e-8 + 1e-5 * want.abs(), "[{i}][{j}] {ours} != {want}");
        }
    }
}

/// `test_len`, `test_getitem`, `test_from_xml` (names, half-lives) and
/// `test_stable_nuclides` / `test_unstable_nuclides`.
#[test]
fn the_chain_reads() {
    let chain = chain();
    assert_eq!(chain.nuclide_names(), ["H1", "A", "B", "C"]);
    let half_life = |n: &str| chain.nuclide(n).and_then(|n| n.half_life_seconds);
    assert_eq!(half_life("H1"), None);
    assert_eq!(half_life("A"), Some(2.36520E+04));
    assert_eq!(half_life("B"), Some(3.29040E+04));
    assert_eq!(half_life("C"), None);
}

/// `test_form_matrix`.
#[test]
fn form_matrix_is_openmc_s() {
    let mut rates = deplete::ReactionRates::zero();
    let micro = |gamma, fission| deplete::transfer_rates::MicroRate { gamma, fission, n2n: 0.0 };
    rates.set("C", micro(4.0, 1.0));
    rates.set("A", micro(2.0, 0.0));
    rates.set("B", micro(3.0, 0.0));
    rates.set_other("A", "(n,p)", 0.1);
    rates.set_other("B", "(n,d)", 0.2);

    let a = 2.0_f64.ln() / 2.36520E+04;
    let b = 2.0_f64.ln() / 3.29040E+04;
    let expected = [
        [0.0, 0.1, 0.0, 0.0],
        [0.0, -a - 2.1, b + 0.2, 0.0292737 * 1.0 + 4.0 * 0.7],
        [0.0, a * 0.6 + 0.1, -b - 3.2, 0.002566345 * 1.0 + 4.0 * 0.3],
        [0.0, a * 0.4 + 2.0, 3.0, -1.0 - 4.0],
    ];
    allclose(&chain().build_matrix(&rates), &expected);
}

/// `test_decay_matrix`.
#[test]
fn decay_matrix_has_only_decay() {
    let a = 2.0_f64.ln() / 2.36520E+04;
    let b = 2.0_f64.ln() / 3.29040E+04;
    let expected = [[0.0; 4], [0.0, -a, b, 0.0], [0.0, a * 0.6, -b, 0.0], [0.0, a * 0.4, 0.0, 0.0]];
    allclose(&chain().decay_matrix(), &expected);
}
