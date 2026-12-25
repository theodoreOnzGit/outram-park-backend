// SPDX-License-Identifier: AGPL-3.0-only

//! OpenMC's `<materials>` block for the HTR-10 material set, so OpenMC and
//! OutramMC run one `model.xml` (gh:#2231). Research, education and V&V only.
//! Moved 2026-12-25 from the full-core exporter so the cell exporter shares it.

use super::data::{Htr10NuclideLayout, ThermalLaw};
#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use core::fmt::Write as _;
use outram_mc_libs::material::material::Material;
use alloc::collections::BTreeSet;

/// The library's table for a thermal law.
fn table(law: ThermalLaw) -> Result<&'static str, String> {
    Ok(match law {
        ThermalLaw::Graphite { mat: 30, .. } => "c_Graphite",
        ThermalLaw::Graphite { mat: 31, .. } => "c_Graphite_10p",
        ThermalLaw::Graphite { mat: 32, .. } => "c_Graphite_30p",
        ThermalLaw::Graphite { file, mat } => return Err(format!("graphite law {file} MAT {mat}")),
        ThermalLaw::CInSiC => "c_C_in_SiC",
        ThermalLaw::SiInSiC => "c_Si_in_SiC",
        ThermalLaw::UInUO2 => "c_U_in_UO2",
        ThermalLaw::OInUO2 => "c_O_in_UO2",
        ThermalLaw::IronMetal => "c_Fe56",
        ThermalLaw::AluminumMetal => "c_Al27",
    })
}

/// The XML prologue and `<materials>` block for the materials `used` (indices
/// into `materials`; XML id = index + 1). The caller appends the geometry,
/// settings, tallies and `</model>`.
///
/// # Errors
/// A material with no nuclide, or a thermal law the library has no table for.
pub fn materials_xml(
    used: &BTreeSet<usize>,
    materials: &[Material],
    layout: &Htr10NuclideLayout,
) -> Result<String, String> {
    let mut xml = String::from("<?xml version='1.0' encoding='utf-8'?>\n<model>\n<materials>\n");
    for &m in used {
        let material = &materials[m];
        let mut nuclides: Vec<(&str, f64)> = Vec::new();
        let mut tables: Vec<&str> = Vec::new();
        for component in &material.components {
            if component.atom_density <= 0.0 {
                continue;
            }
            let slot = &layout.slots[component.nuclide_idx];
            match nuclides.iter_mut().find(|(name, _)| *name == slot.name) {
                Some(entry) => entry.1 += component.atom_density,
                None => nuclides.push((slot.name, component.atom_density)),
            }
            if let Some(law) = slot.thermal {
                let table = match table(law) {
                    Ok(table) => table,
                    Err(e) => return Err(e),
                };
                if !tables.contains(&table) {
                    tables.push(table);
                }
            }
        }
        if nuclides.is_empty() {
            return Err(format!("material {} is empty", material.name));
        }
        let name = material.name.replace('&', "&amp;").replace('<', "&lt;");
        let _ = writeln!(xml, "<material id=\"{}\" name=\"{name}\">", m + 1);
        xml.push_str("<density units=\"sum\"/>\n");
        for (nuclide, density) in nuclides {
            let _ = writeln!(xml, "<nuclide name=\"{nuclide}\" ao=\"{density}\"/>");
        }
        for t in tables {
            let _ = writeln!(xml, "<sab name=\"{t}\"/>");
        }
        xml.push_str("</material>\n");
    }
    xml.push_str("</materials>\n");
    Ok(xml)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::htr10_rmc::data::Htr10DataConfig;
    use crate::htr10_rmc::materials::{htr10_material_set, Htr10MaterialConfig};
    use outram_mc_libs::pebble_beds::htr10::BoronReading;

    #[test]
    fn graphite_is_written_with_its_nuclides_and_thermal_table() {
        let layout = match Htr10NuclideLayout::plan(&Htr10DataConfig::default()) {
            Ok(layout) => layout,
            Err(e) => panic!("the default data choices must plan: {e}"),
        };
        let materials = htr10_material_set(
            &layout,
            Htr10MaterialConfig {
                temperature_k: 300.15,
                boron: BoronReading::Natural,
                reflector_zone: 22,
                reflector_carbon_scale: 1.0,
            },
        );
        let used = BTreeSet::from([crate::htr10_rmc::core_model::mat::GRAPHITE]);
        let xml = match materials_xml(&used, &materials, &layout) {
            Ok(xml) => xml,
            Err(e) => panic!("matrix graphite must write: {e}"),
        };
        for wanted in ["name=\"C12\"", "name=\"C13\"", "name=\"B10\"", "<sab name=\"c_Graphite_30p\"/>"] {
            assert!(xml.contains(wanted), "missing {wanted} in {xml}");
        }
        assert_eq!(xml.matches("<material id=").count(), 1);
    }
}
