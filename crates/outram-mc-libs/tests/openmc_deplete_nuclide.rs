//! SPDX-License-Identifier: AGPL-3.0-only
//! OpenMC's `tests/unit_tests/test_deplete_nuclide.py` (v0.16.0, gh:#2201),
//! on the depletion chain reader
//! ([`njoy_outram_park_fork::hdf5::depletion_chain_xml`]).
//!
//! # Methodology
//!
//! Upstream's XML and expected values, read through our parser. Upstream reads
//! one `<nuclide>` element; ours reads a chain, so it is wrapped in one.
//!
//! Not ported, as the features are not in this workspace: `to_xml_element`
//! (we write no chain files), `validate`, `FissionYieldDistribution`'s
//! operators and `restrict_products`, and `deepcopy`.
//!
//! # Results (2026-12-24)
//!
//! `n_decay_modes`, `n_reaction_paths`, `from_xml` and `fpy_parent` pass,
//! values compared exactly, with **one difference**: upstream's XML declares
//! `reactions="2"` over five `<reaction>` elements and upstream never reads
//! the attribute; our reader refuses such a file by design (pinned below), so
//! the count here is 5.

use njoy_outram_park_fork::hdf5::depletion_chain_xml::DepletionChainXml;

const U235: &str = r#"
<nuclide name="U235" reactions="5">
  <decay type="sf" target="U235" branching_ratio="7.2e-11"/>
  <decay type="alpha" target="Th231" branching_ratio="0.999999999928"/>
  <reaction type="(n,2n)" target="U234" Q="-5297781.0"/>
  <reaction type="(n,3n)" target="U233" Q="-12142300.0"/>
  <reaction type="(n,4n)" target="U232" Q="-17885600.0"/>
  <reaction type="(n,gamma)" target="U236" Q="6545200.0"/>
  <reaction type="fission" Q="193405400.0"/>
  <neutron_fission_yields>
    <energies>0.0253</energies>
    <fission_yields energy="0.0253">
      <products>Te134 Zr100 Xe138</products>
      <data>0.062155 0.0497641 0.0481413</data>
    </fission_yields>
  </neutron_fission_yields>
</nuclide>"#;

fn chain(body: &str) -> Result<DepletionChainXml, String> {
    DepletionChainXml::parse(&format!("<depletion_chain>{body}</depletion_chain>")).map_err(|e| e.to_string())
}

fn parsed(body: &str) -> DepletionChainXml {
    match chain(body) {
        Ok(c) => c,
        Err(e) => panic!("{e}"),
    }
}

#[test]
fn from_xml_reads_decays_reactions_and_yields() {
    let c = parsed(U235);
    let Some(u) = c.get("U235") else { panic!("no U235") };
    // upstream `n_decay_modes` and `n_reaction_paths`.
    assert_eq!(u.decays.len(), 2);
    assert_eq!(u.reactions.len(), 5);
    let decays: Vec<(&str, Option<&str>, f64)> = u.decays.iter().map(|d| (d.mode.as_str(), d.target.as_deref(), d.branching_ratio)).collect();
    assert_eq!(decays, vec![("sf", Some("U235"), 7.2e-11), ("alpha", Some("Th231"), 1.0 - 7.2e-11)]);
    let reactions: Vec<(&str, Option<&str>, f64, f64)> =
        u.reactions.iter().map(|r| (r.kind.as_str(), r.target.as_deref(), r.q_ev, r.branching_ratio)).collect();
    assert_eq!(
        reactions,
        vec![
            ("(n,2n)", Some("U234"), -5297781.0, 1.0),
            ("(n,3n)", Some("U233"), -12142300.0, 1.0),
            ("(n,4n)", Some("U232"), -17885600.0, 1.0),
            ("(n,gamma)", Some("U236"), 6545200.0, 1.0),
            ("fission", None, 193405400.0, 1.0),
        ]
    );
    let energies: Vec<f64> = u.fission_yields.iter().map(|y| y.energy_ev).collect();
    assert_eq!(energies, vec![0.0253]);
    let mut yields = u.fission_yields[0].yields.clone();
    yields.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(yields, vec![("Te134".to_owned(), 0.062155), ("Xe138".to_owned(), 0.0481413), ("Zr100".to_owned(), 0.0497641)]);
}

#[test]
fn a_wrong_reaction_count_is_refused() {
    let refused = chain(&U235.replace("reactions=\"5\"", "reactions=\"2\""));
    assert!(refused.is_err_and(|e| e.contains("reactions")));
}

#[test]
fn fpy_parent_borrows_the_yields() {
    let u238 = r#"<nuclide name="U238" reactions="1"><reaction type="fission" Q="200.0e6"/><neutron_fission_yields parent="U235"/></nuclide>"#;
    let c = parsed(&format!("{U235}{u238}"));
    let (Some(five), Some(eight)) = (c.get("U235"), c.get("U238")) else { panic!("missing nuclide") };
    assert_eq!(eight.fission_yields, five.fission_yields);
    assert_eq!(eight.fission_yield_parent.as_deref(), Some("U235"));
    // A parent without yields is refused.
    let bare = r#"<nuclide name="U235" reactions="1"><reaction type="fission" Q="193405400.0"/></nuclide>"#;
    let refused = chain(&format!("{bare}{u238}"));
    assert!(refused.is_err_and(|e| e.contains("yield")));
}
