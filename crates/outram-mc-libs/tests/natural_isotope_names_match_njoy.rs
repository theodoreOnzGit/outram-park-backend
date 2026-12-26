// SPDX-License-Identifier: AGPL-3.0-only

//! njoy's thermal converter keeps its own list of natural isotope names
//! (it cannot depend on this crate); this holds it to the abundance table
//! here.

use njoy_outram_park_fork::hdf5::thermal_from_ace::natural_isotope_names;
use outram_mc_libs::prelude::api::outrammc::data::Element;

#[test]
fn njoys_natural_isotope_names_match_the_abundance_table() {
    for z in 1..=118_u8 {
        let Some(element) = Element::from_z(z) else {
            continue;
        };
        let mut here: Vec<String> = element.natural_abundance().iter().map(|(i, _)| i.name()).collect();
        let mut there: Vec<String> = natural_isotope_names(element.symbol()).iter().map(|n| n.to_string()).collect();
        here.sort();
        there.sort();
        assert_eq!(here, there, "Z = {z}");
    }
}
