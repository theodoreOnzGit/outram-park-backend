// SPDX-License-Identifier: AGPL-3.0-only
//! **Material composition as `openmc.Material` computes it**: percents of
//! atoms or of weight, a density in OpenMC's units, and element expansion.
//!
//! Ported from OpenMC v0.16.0 (`617d35a`, MIT, `LICENSE.openmc`):
//! `openmc/material.py` (`average_molar_mass`, `get_nuclide_atom_densities`)
//! and `openmc/element.py` (`Element.expand`). The order of every operation
//! follows the Python, including numpy's pairwise `np.sum` and the
//! compensated `sum()` of CPython 3.12 and later, so that the atom densities
//! are OpenMC's bit for bit (`tests/material_composition_vs_openmc.rs`).
//!
//! **One difference.** `Element.expand` here expands every natural isotope,
//! which is what OpenMC does with no `cross_sections.xml` configured. With one
//! configured, OpenMC folds isotopes its library lacks (O17, O18, ...) into
//! others; a material does not know the library here, so add those nuclides
//! yourself.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;

use super::atomic_mass::atomic_mass;
use crate::plotter::endf_tables::{natural_isotopes, zam};

/// `openmc.data.AVOGADRO`.
const AVOGADRO: f64 = 6.02214076e23;

/// `percent_type`: atom percent (`'ao'`, OpenMC's default) or weight percent
/// (`'wo'`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PercentType {
    #[default]
    Ao,
    Wo,
}

/// The `units` of `Material.set_density`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DensityUnits {
    /// `'g/cm3'` or `'g/cc'`.
    GramPerCm3,
    /// `'kg/m3'`.
    KilogramPerM3,
    /// `'atom/b-cm'`.
    AtomPerBarnCm,
    /// `'atom/cm3'` or `'atom/cc'`.
    AtomPerCm3,
    /// `'sum'`: the percents are atom densities in atom/b-cm; the value given
    /// with it is ignored.
    Sum,
}

/// numpy's `pairwise_sum` (`umath/loops_utils.h.src`), which `np.sum` of a
/// contiguous float64 array uses.
fn np_sum(a: &[f64]) -> f64 {
    let n = a.len();
    if n < 8 {
        a.iter().fold(0.0, |s, x| s + x)
    } else if n <= 128 {
        let mut r = [0.0; 8];
        r.copy_from_slice(&a[..8]);
        let whole = n - n % 8;
        for i in (8..whole).step_by(8) {
            for j in 0..8 {
                r[j] += a[i + j];
            }
        }
        let head = ((r[0] + r[1]) + (r[2] + r[3])) + ((r[4] + r[5]) + (r[6] + r[7]));
        a[whole..].iter().fold(head, |s, x| s + x)
    } else {
        let half = n / 2 - (n / 2) % 8;
        np_sum(&a[..half]) + np_sum(&a[half..])
    }
}

/// CPython 3.12+'s `sum()` of floats (Neumaier's compensated summation).
fn py_sum(a: impl IntoIterator<Item = f64>) -> f64 {
    let (mut total, mut compensation) = (0.0_f64, 0.0_f64);
    for x in a {
        let t = total + x;
        if total.abs() >= x.abs() {
            compensation += (total - t) + x;
        } else {
            compensation += (x - t) + total;
        }
        total = t;
    }
    if compensation != 0.0 && compensation.is_finite() {
        total + compensation
    } else {
        total
    }
}

fn mass_of(nuclide: &str) -> Result<f64, String> {
    atomic_mass(nuclide).ok_or_else(|| format!("no atomic mass for '{nuclide}'"))
}

/// `Material.get_nuclide_atom_densities()` in atom/b-cm, in the order given.
///
/// # Errors
///
/// A nuclide with no atomic mass, where one is needed, or no nuclides.
pub fn nuclide_atom_densities(
    nuclides: &[(String, f64, PercentType)],
    units: DensityUnits,
    value: f64,
) -> Result<Vec<(String, f64)>, String> {
    let mut percents: Vec<f64> = nuclides.iter().map(|n| n.1).collect();
    // Negative: a mass density in g/cm3, still to be converted.
    let mut density = match units {
        DensityUnits::Sum => np_sum(&percents),
        DensityUnits::GramPerCm3 => -value,
        DensityUnits::KilogramPerM3 => -0.001 * value,
        DensityUnits::AtomPerBarnCm => value,
        DensityUnits::AtomPerCm3 => 1.0e-24 * value,
    };
    let all_atom = nuclides.iter().all(|n| n.2 == PercentType::Ao);
    let density_in_atom = density > 0.0;
    let mut molar_mass = None;
    if !all_atom || !density_in_atom {
        let (mut mass, mut moles) = (0.0_f64, 0.0_f64);
        for (name, percent, percent_type) in nuclides {
            let am = match mass_of(name) {
                Ok(am) => am,
                Err(e) => return Err(e),
            };
            match percent_type {
                PercentType::Ao => {
                    mass += percent * am;
                    moles += percent;
                }
                PercentType::Wo => {
                    moles += percent / am;
                    mass += percent;
                }
            }
        }
        if moles == 0.0 {
            return Err(String::from("Material has no nuclides; cannot compute molar mass"));
        }
        molar_mass = Some(mass / moles);
    }
    if let (false, Some(average)) = (all_atom, molar_mass) {
        for (p, (name, _, _)) in percents.iter_mut().zip(nuclides) {
            let am = match mass_of(name) {
                Ok(am) => am,
                Err(e) => return Err(e),
            };
            *p *= average / am;
        }
    }
    let total = np_sum(&percents);
    if let (false, Some(average)) = (density_in_atom, molar_mass) {
        density = -density / average * 1.0e-24 * AVOGADRO;
    }
    Ok(nuclides.iter().zip(percents).map(|(n, p)| (n.0.clone(), density * (p / total))).collect())
}

/// The `enrichment` arguments of `Material.add_element`.
#[derive(Debug, Clone, Copy)]
pub enum Enrichment<'a> {
    None,
    /// `enrichment=` alone: U235 weight percent, with OpenMC's correlation for
    /// U234 and U236. Uranium only.
    Uranium(f64),
    /// `enrichment=`, `enrichment_target=`, `enrichment_type=`: for an element
    /// of exactly two natural isotopes.
    Target { percent: f64, nuclide: &'a str, percent_type: PercentType },
}

/// `Element(element).expand(percent, percent_type, enrichment, ...)`: the
/// nuclides `add_element` adds, as `(name, percent)`.
///
/// # Errors
///
/// As OpenMC raises them: an element with no natural isotope, or an enrichment
/// it does not allow.
pub fn expand_element(
    element: &str,
    percent: f64,
    percent_type: PercentType,
    enrichment: Enrichment<'_>,
) -> Result<Vec<(String, f64)>, String> {
    let mut natural = natural_isotopes(element);
    if natural.is_empty() {
        return Err(format!("No naturally occurring isotopes found for {element}."));
    }
    natural.sort_by_key(|(name, _)| zam(name));
    let mut abundances: Vec<(String, f64)> = natural.iter().map(|(n, a)| (String::from(*n), *a)).collect();

    match enrichment {
        Enrichment::None => {}
        Enrichment::Uranium(e) => {
            if element != "U" {
                return Err(format!("Enrichment procedure for Uranium was requested, but the isotope is {element} not U"));
            }
            for (name, value) in [("U234", 0.0089 * e), ("U235", e), ("U236", 0.0046 * e), ("U238", 100.0 - 1.0135 * e)] {
                match abundances.iter_mut().find(|a| a.0 == name) {
                    Some(a) => a.1 = value,
                    None => abundances.push((name.into(), value)),
                }
            }
            for a in &mut abundances {
                a.1 /= match mass_of(&a.0) {
                    Ok(am) => am,
                    Err(e) => return Err(e),
                };
            }
            normalise(&mut abundances);
        }
        Enrichment::Target { percent: e, nuclide, percent_type: enrichment_type } => {
            if nuclide == "U235" {
                return Err(String::from("U235 is enriched with Enrichment::Uranium"));
            }
            if abundances.len() != 2 {
                return Err(format!("Element {element} does not consist of two naturally-occurring isotopes."));
            }
            let Some(target) = abundances.iter().position(|a| a.0 == nuclide) else {
                return Err(format!("The target nuclide {nuclide} is not one of the naturally-occurring isotopes"));
            };
            if enrichment_type == PercentType::Wo {
                let mut products = Vec::with_capacity(2);
                for (name, a) in &abundances {
                    match mass_of(name) {
                        Ok(am) => products.push(am * a),
                        Err(e) => return Err(e),
                    }
                }
                let element_am = py_sum(products);
                for a in &mut abundances {
                    a.1 *= match mass_of(&a.0) {
                        Ok(am) => am / element_am,
                        Err(e) => return Err(e),
                    };
                }
                normalise(&mut abundances);
            }
            let non_enriched = 1.0 - abundances[target].1;
            let tail_fraction = 1.0 - e / 100.0;
            for a in &mut abundances {
                a.1 = tail_fraction * a.1 / non_enriched;
            }
            abundances[target].1 = e / 100.0;
            if enrichment_type == PercentType::Wo {
                for a in &mut abundances {
                    a.1 /= match mass_of(&a.0) {
                        Ok(am) => am,
                        Err(e) => return Err(e),
                    };
                }
                normalise(&mut abundances);
            }
        }
    }

    if percent_type == PercentType::Wo {
        let mut element_am = 0.0_f64;
        for (name, a) in &abundances {
            match mass_of(name) {
                Ok(am) => element_am += am * a,
                Err(e) => return Err(e),
            }
        }
        for a in &mut abundances {
            a.1 *= match mass_of(&a.0) {
                Ok(am) => am / element_am,
                Err(e) => return Err(e),
            };
        }
        normalise(&mut abundances);
    }

    Ok(abundances.into_iter().map(|(n, a)| (n, percent * a)).collect())
}

fn normalise(abundances: &mut [(String, f64)]) {
    let total = py_sum(abundances.iter().map(|a| a.1));
    for a in abundances {
        a.1 /= total;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numpy_and_python_sums_differ_from_a_plain_fold() {
        // Nine terms take numpy's pairwise path; 1.0 then eight halves of an
        // ulp is lost by a fold and kept by both.
        let tiny = f64::EPSILON / 2.0;
        let terms = [1.0, tiny, tiny, tiny, tiny, tiny, tiny, tiny, tiny];
        assert!(np_sum(&terms) > 1.0);
        assert!(py_sum(terms) > 1.0);
    }
}
