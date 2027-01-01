// SPDX-License-Identifier: AGPL-3.0-only

//! **The EBR-II and MSRE models as OpenMC `model.xml`** (gh:#2234).
//!
//! Methodology: each model is written by `openmc::model_xml`. With
//! `OPENMC_XML_EXPORT=<dir>` the files are kept, and
//! `outram-mc-libs/verification_and_validation/openmc_xml_export/openmc_inputs/roundtrip.py`
//! has OpenMC v0.16.0 read and write each one again; pass is equal bytes. This
//! test itself only requires that both models can be written. Nothing is
//! transported. Results are in that folder's `README.md`.

#![cfg(feature = "std")]

use nee_soon::ebr2_core::{self, Study};
use nee_soon::msre_n1::{self, Core, Dims, Ends, Shield};
use outram_mc_libs::outrammc as openmc;
use outram_mc_libs::physics::keff::KeffSettings;
use std::path::Path;

fn keep(name: &str, geometry: openmc::Geometry) {
    let settings = openmc::Settings::from_keff(&KeffSettings::new(1000, 2, 3).seed(7), ebr2_core::source_box());
    let xml = match openmc::model_xml(&geometry, &settings) {
        Ok(xml) => xml,
        Err(e) => panic!("{name}: {e}"),
    };
    assert!(xml.ends_with("</model>\n"), "{name}");
    if let Ok(folder) = std::env::var("OPENMC_XML_EXPORT") {
        let path = Path::new(&folder).join(format!("{name}.xml"));
        if let Err(e) = std::fs::write(&path, &xml) {
            panic!("{}: {e}", path.display());
        }
    }
}

#[test]
fn ebr2_is_written() {
    let endf = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../reference-data/endf"));
    let masses = match ebr2_core::library(endf) {
        Ok(data) => data.atomic_masses(),
        Err(e) => panic!("the core's tapes: {e}"),
    };
    let study = Study::default();
    let materials = match study.openmc_materials(&masses) {
        Ok(materials) => materials,
        Err(e) => panic!("{e}"),
    };
    keep("ebr2", study.openmc_geometry(&materials));
}

/// The full thermal shield, rods at 20 in, out and 40 in, salt to 100 cm.
#[test]
fn msre_is_written() {
    let study = msre_n1::Study::default();
    let materials = study.plan().openmc_materials();
    let t_f = msre_n1::REFERENCE_TEMPERATURE_F;
    let t_k = msre_n1::kelvin_from_f(t_f);
    let dims = Dims::at(t_f, t_f);
    let base = msre_n1::materials_with_dims(msre_n1::MoTreatment::Natural, t_f, dims).len();
    let first_rod = base + msre_n1::full_shield_materials().len();
    let core = Core::new(t_k, t_k, dims, Ends::VolumeEquivalent)
        .shield(Shield::Tm0728Full, base)
        .rods_at([Some(20.0), None, Some(40.0)], first_rod)
        .salt_level(100.0);
    keep("msre", core.openmc_geometry(&materials));
}
