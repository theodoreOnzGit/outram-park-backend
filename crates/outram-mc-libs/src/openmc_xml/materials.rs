// SPDX-License-Identifier: AGPL-3.0-only

//! `materials.xml`: `Material::Material(pugi::xml_node)` and
//! `Material::normalize_density` (`src/material.cpp`).

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use super::tree::Node;
use super::{number, XmlError};

/// `N_AVOGADRO`, 10^24/mol (`include/openmc/constants.h`).
const N_AVOGADRO: f64 = 0.602214076;
/// `MASS_NEUTRON`, amu (`include/openmc/constants.h`).
const MASS_NEUTRON: f64 = 1.00866491595;

/// How a material's nuclide fractions were given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Percent {
    /// `ao`.
    Atom,
    /// `wo`.
    Weight,
}

/// `<density units="...">`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DensityUnits {
    /// `sum`: the fractions are atoms/b-cm.
    Sum,
    /// `atom/b-cm`, or `atom/cm3` already converted.
    AtomPerBarnCm(f64),
    /// `g/cm3`, `g/cc`, or `kg/m3` already converted.
    GramPerCm3(f64),
}

/// One `<material>`.
#[derive(Debug, Clone, PartialEq)]
pub struct MaterialCard {
    pub id: i32,
    pub name: String,
    pub density: DensityUnits,
    pub percent: Percent,
    /// `(nuclide, fraction)` in file order, all positive.
    pub nuclides: Vec<(String, f64)>,
    /// `(table, fraction)` of each S(alpha, beta) table, as OpenMC's
    /// `Material::add_s_alpha_beta`; the fraction defaults to 1.
    pub sab: Vec<(String, f64)>,
    /// `<isotropic>`: nuclides that scatter isotropically in the laboratory
    /// frame.
    pub isotropic: Vec<String>,
    /// `<temperature>` \[K\].
    pub temperature: Option<f64>,
}

/// Natural carbon's isotopes, for libraries with no `C0` evaluation.
const CARBON: [(&str, f64); 2] = [("C12", 0.9893), ("C13", 0.0107)];

impl MaterialCard {
    /// Replace `C0` by C12 and C13, appended at the **end** of the material.
    /// The order matters to bit parity: it sets each nuclide's index, which
    /// keys its URR random stream (OpenMC `future_prn(index_, ..)`).
    pub fn split_natural_carbon(&mut self) {
        let mut split = Vec::new();
        self.nuclides.retain(|(name, fraction)| {
            let natural = name == "C0";
            if natural {
                for (isotope, abundance) in CARBON {
                    split.push((isotope.to_string(), fraction * abundance));
                }
            }
            !natural
        });
        self.nuclides.append(&mut split);
    }

    /// `(nuclide, atoms/b-cm)` as OpenMC computes them, in its order of
    /// operations. `awr` gives a nuclide's atomic weight ratio from its data;
    /// it is asked only for weight fractions or a mass density.
    pub fn atom_densities(
        &self,
        awr: impl Fn(&str) -> Option<f64>,
    ) -> Result<Vec<(String, f64)>, XmlError> {
        let weight = self.percent == Percent::Weight;
        let needed = weight || matches!(self.density, DensityUnits::GramPerCm3(_));
        let mut ratios = Vec::new();
        if needed {
            for (name, _) in &self.nuclides {
                match awr(name) {
                    Some(ratio) => ratios.push(ratio),
                    None => {
                        return Err(XmlError::Invalid(format!("no atomic weight ratio for {name}")))
                    }
                }
            }
        }
        // `sum` takes the raw fractions' sum before they are normalised.
        let raw: f64 = self.nuclides.iter().fold(0.0, |s, (_, a)| s + a);
        let mut x: Vec<f64> = self.nuclides.iter().map(|(_, a)| *a).collect();
        if weight {
            for (value, ratio) in x.iter_mut().zip(&ratios) {
                *value /= ratio;
            }
        }
        let total: f64 = x.iter().fold(0.0, |s, a| s + a);
        for value in &mut x {
            *value /= total;
        }
        let density = match self.density {
            DensityUnits::Sum => raw,
            DensityUnits::AtomPerBarnCm(d) => d,
            DensityUnits::GramPerCm3(grams) => {
                let mean: f64 = x.iter().zip(&ratios).fold(0.0, |s, (a, r)| s + a * r);
                grams * N_AVOGADRO / MASS_NEUTRON * (1.0 / mean)
            }
        };
        Ok(self
            .nuclides
            .iter()
            .zip(x)
            .map(|((name, _), a)| (name.clone(), a * density))
            .collect())
    }
}

/// Every `<material>`.
pub(super) fn read(root: &Node) -> Result<Vec<MaterialCard>, XmlError> {
    if let Err(e) = root.only(&["material"]) {
        return Err(e);
    }
    root.each("material").map(material).collect()
}

fn material(node: &Node) -> Result<MaterialCard, XmlError> {
    // `depletable` and `volume` do not enter transport.
    let known = ["id", "name", "density", "nuclide", "sab", "temperature", "depletable", "volume", "isotropic"];
    if let Err(e) = node.only(&known) {
        return Err(e);
    }
    let id: i32 = match node.required("id").and_then(|t| number(t, "material id")) {
        Ok(id) => id,
        Err(e) => return Err(e),
    };
    let Some(density) = node.each("density").next() else {
        return Err(XmlError::Invalid(format!("material {id} has no <density>")));
    };
    let value = || density.required("value").and_then(|t| number::<f64>(t, "density"));
    let units = match density.required("units") {
        Ok(units) => units,
        Err(e) => return Err(e),
    };
    let (scale, grams) = match units {
        "sum" => (None, false),
        "g/cm3" | "g/cc" => (Some(1.0), true),
        "kg/m3" => (Some(1.0e-3), true),
        "atom/b-cm" => (Some(1.0), false),
        "atom/cm3" | "atom/cc" => (Some(1.0e-24), false),
        other => return Err(XmlError::Unsupported(format!("density units `{other}`"))),
    };
    let density = match scale {
        None => DensityUnits::Sum,
        Some(scale) => match value() {
            Ok(v) if grams => DensityUnits::GramPerCm3(scale * v),
            Ok(v) => DensityUnits::AtomPerBarnCm(scale * v),
            Err(e) => return Err(e),
        },
    };
    let mut nuclides = Vec::new();
    let mut percent = None;
    for nuclide in node.each("nuclide") {
        if let Err(e) = nuclide.only(&["name", "ao", "wo"]) {
            return Err(e);
        }
        let (given, text) = match (nuclide.field("ao"), nuclide.field("wo")) {
            (Some(text), None) => (Percent::Atom, text),
            (None, Some(text)) => (Percent::Weight, text),
            _ => return Err(XmlError::Invalid(format!("material {id}: one of `ao`, `wo`"))),
        };
        if percent.is_some_and(|p| p != given) {
            return Err(XmlError::Invalid(format!("material {id} mixes `ao` and `wo`")));
        }
        percent = Some(given);
        match (nuclide.required("name"), number::<f64>(text, "nuclide fraction")) {
            (Ok(name), Ok(fraction)) => nuclides.push((name.to_string(), fraction)),
            (Err(e), _) | (_, Err(e)) => return Err(e),
        }
    }
    let Some(percent) = percent else {
        return Err(XmlError::Invalid(format!("material {id} has no nuclides")));
    };
    let mut sab = Vec::new();
    for table in node.each("sab") {
        if let Err(e) = table.only(&["name", "fraction"]) {
            return Err(e);
        }
        let fraction = match table.field("fraction").map(|t| number(t, "sab fraction")) {
            None => 1.0,
            Some(Ok(f)) => f,
            Some(Err(e)) => return Err(e),
        };
        match table.required("name") {
            Ok(name) => sab.push((name.to_string(), fraction)),
            Err(e) => return Err(e),
        }
    }
    let temperature = match node.field("temperature").map(|t| number(t, "temperature")) {
        Some(Ok(t)) => Some(t),
        Some(Err(e)) => return Err(e),
        None => None,
    };
    // `<isotropic>H1 O16</isotropic>`: isotropic-in-lab nuclides.
    let isotropic = node.each("isotropic").flat_map(|n| n.text.split_whitespace().map(|s| s.to_string())).collect();
    Ok(MaterialCard {
        isotropic,
        id,
        name: node.field("name").unwrap_or("").to_string(),
        density,
        percent,
        nuclides,
        sab,
        temperature,
    })
}
