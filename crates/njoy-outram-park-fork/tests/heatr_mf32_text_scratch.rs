// SPDX-License-Identifier: AGPL-3.0-only

//! HEATR's text round trip of its working tape keeps MF=32's INTG cards.
//!
//! # Methodology
//!
//! `process::cross_sections_at` on ENDF/B-VIII.0 Cu63, which carries MF=32
//! INTG cards and runs HEATR's text-scratch conversion. It must give an ACE
//! table. NJOY2016 is the reference only in that it processes this tape.
//!
//! # Results (2026-12-22)
//!
//! Passes. Before the fix it stopped at "line 56016 (MAT 2925 MF 32 MT 151):
//! INTG (NDIGIT=2) integer 1 is not an integer".

use njoy_outram_park_fork::endf::tape::Tape;
use njoy_outram_park_fork::process::{self, CrossSectionSettings};
use njoy_outram_park_fork::units::Temperature;
use std::path::Path;
use uom::si::thermodynamic_temperature::kelvin;

#[test]
#[cfg_attr(not(feature = "long-tests"), ignore = "processes Cu63 from ENDF")]
fn cu63_processes_to_ace_with_its_mf32_intg_cards() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference-data/endf/n-029_Cu_063-ENDF8.0.endf");
    let tape = match Tape::read_file(&path) {
        Ok(t) => t,
        Err(e) => panic!("{e}"),
    };
    let settings = CrossSectionSettings::default().with_reconr_tolerance(1.0e-3);
    let recon = match process::reconstruct(&tape, &settings) {
        Ok(r) => r,
        Err(e) => panic!("RECONR: {e}"),
    };
    let hot = Temperature::new::<kelvin>(293.6);
    if let Err(e) = process::cross_sections_at(&recon, hot, &settings).and_then(|x| x.to_ace()) {
        panic!("ACER: {e}");
    }
}
