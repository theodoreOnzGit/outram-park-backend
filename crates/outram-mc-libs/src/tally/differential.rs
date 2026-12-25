// SPDX-License-Identifier: AGPL-3.0-only
//! **Differential tallies in the transport loop** (gh:#2201): OpenMC's
//! `src/tallies/derivative.cpp` (v0.16.0, MIT). The history carries the
//! logarithmic flux derivative `(1/phi) d phi/dp`; a score of a tally with a
//! [`TallyDerivative`] is multiplied by it plus the score's own explicit
//! dependence on `p`.
//!
//! [`super::derivative`] is the separate analog driver, which differentiates
//! with respect to the **atom** density. This follows upstream, whose density
//! variable is the material's **mass** density \[g/cm^3\].

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use crate::material::material::{MacroXs, Material, NuclideXsCache};
use crate::material::nuclide::Nuclide;
use crate::tally::derivative::{DerivativeVariable, TallyDerivative};
use crate::tally::tally::ScoreType;
use njoy_outram_park_fork::wmp::WmpXs;

/// A history's flux derivatives, one per distinct [`TallyDerivative`] of the
/// run's tallies. Zeroed at each particle's birth (`zero_flux_derivs`), and
/// empty, with no allocation, for a run without derivative tallies.
#[derive(Debug, Clone, Default)]
pub(crate) struct FluxDerivs(pub Vec<(TallyDerivative, f64)>);

impl FluxDerivs {
    /// Track `t`'s derivative, if it has one not yet tracked.
    pub(crate) fn declare(&mut self, t: &crate::tally::tally::Tally) {
        if let Some(d) = t.derivative {
            if !self.0.iter().any(|(known, _)| *known == d) {
                self.0.push((d, 0.0));
            }
        }
    }

    /// The flux derivative of `t`'s variable; zero without one.
    pub(crate) fn of(&self, t: &crate::tally::tally::Tally) -> f64 {
        t.derivative.and_then(|d| self.0.iter().find(|(known, _)| *known == d)).map_or(0.0, |x| x.1)
    }
}

/// The material and energy a derivative term is evaluated at.
pub(crate) struct At<'a> {
    pub material_idx: usize,
    pub material: &'a Material,
    pub nuclides: &'a [Nuclide],
    /// The energy before the collision, or in flight \[eV\].
    pub energy: f64,
    pub urr_seed: u64,
}

/// `material.density_gpcc_` (`src/material.cpp`), summed in component order.
fn density_gpcc(at: &At) -> f64 {
    const MASS_NEUTRON: f64 = 1.008_664_915_95;
    const N_AVOGADRO: f64 = 0.602_214_076;
    let mut density = 0.0;
    for c in &at.material.components {
        density += c.atom_density * at.nuclides[c.nuclide_idx].awr * MASS_NEUTRON / N_AVOGADRO;
    }
    density
}

fn atom_density(at: &At, nuclide: usize) -> Option<f64> {
    at.material.components.iter().find(|c| c.nuclide_idx == nuclide).map(|c| c.atom_density)
}

/// `evaluate_deriv` of nuclide `i`, or `None` outside its multipole range
/// (`multipole_in_range`).
fn multipole_deriv(at: &At, i: usize) -> Option<WmpXs> {
    let w = at.nuclides[i].multipole()?;
    (at.energy >= w.e_min && at.energy <= w.e_max).then(|| w.evaluate_deriv(at.energy, at.material.temperature_kelvin))
}

/// `score_track_derivative`: add a flight of `distance` \[cm\] to `flux`.
pub(crate) fn track(d: &TallyDerivative, flux: &mut f64, at: &At, distance: f64, cache: &mut NuclideXsCache) {
    if at.material_idx != d.material_idx {
        return;
    }
    let t = at.material.temperature_kelvin;
    match d.variable {
        DerivativeVariable::Density => {
            let total = at.material.macro_xs_total_urr(at.energy, at.nuclides, at.urr_seed, cache);
            *flux -= distance * total / density_gpcc(at);
        }
        DerivativeVariable::NuclideDensity { nuclide_idx } => {
            *flux -= distance * cache.micro(&at.nuclides[nuclide_idx], nuclide_idx, at.energy, t, at.urr_seed).total;
        }
        DerivativeVariable::Temperature => {
            for c in &at.material.components {
                if let Some(x) = multipole_deriv(at, c.nuclide_idx) {
                    *flux -= distance * (x.scatter + x.absorption) * c.atom_density;
                }
            }
        }
    }
}

/// `score_collision_derivative`: add a collision on `event_nuclide` to `flux`.
pub(crate) fn collision(d: &TallyDerivative, flux: &mut f64, at: &At, event_nuclide: usize, cache: &mut NuclideXsCache) {
    if at.material_idx != d.material_idx {
        return;
    }
    match d.variable {
        DerivativeVariable::Density => *flux += 1.0 / density_gpcc(at),
        DerivativeVariable::NuclideDensity { nuclide_idx } => {
            if event_nuclide == nuclide_idx {
                if let Some(n) = atom_density(at, nuclide_idx) {
                    *flux += 1.0 / n;
                }
            }
        }
        DerivativeVariable::Temperature => {
            if atom_density(at, event_nuclide).is_some() {
                if let Some(x) = multipole_deriv(at, event_nuclide) {
                    let micro = cache.micro(&at.nuclides[event_nuclide], event_nuclide, at.energy, at.material.temperature_kelvin, at.urr_seed);
                    *flux += x.scatter / (micro.total - micro.absorption);
                }
            }
        }
    }
}

/// The reaction's part of a set of cross sections, or `None` for a score
/// upstream has no derivative of.
fn channel(score: &ScoreType, total: f64, absorption: f64, fission: f64, nu_fission: f64) -> Option<f64> {
    match score {
        ScoreType::Total => Some(total),
        ScoreType::Scatter => Some(total - absorption),
        ScoreType::Absorption => Some(absorption),
        ScoreType::Fission => Some(fission),
        ScoreType::NuFission => Some(nu_fission),
        _ => None,
    }
}

/// The derivative's part of a reaction: `dsig` of one nuclide in the channel.
/// `nu` weights the fission channel for `nu-fission`.
fn deriv_channel(score: &ScoreType, x: &WmpXs, nu: f64) -> f64 {
    match score {
        ScoreType::Total => x.scatter + x.absorption,
        ScoreType::Scatter => x.scatter,
        ScoreType::Absorption => x.absorption,
        ScoreType::Fission => x.fission,
        ScoreType::NuFission => nu * x.fission,
        _ => 0.0,
    }
}

/// The multiplier of a **collision**-estimator score
/// (`apply_derivative_to_score`). `bin` is the tally's nuclide bin (`None` for
/// the material total) and `macro_xs` the material's cross sections.
pub(crate) fn collision_factor(d: &TallyDerivative, flux: f64, score: &ScoreType, bin: Option<usize>, at: &At, macro_xs: Option<&MacroXs>, cache: &mut NuclideXsCache) -> f64 {
    if *score == ScoreType::Flux || at.material_idx != d.material_idx {
        return flux;
    }
    let Some(m) = macro_xs else { return flux };
    let Some(total) = channel(score, m.total, m.absorption, m.fission, m.nu_fission) else { return flux };
    let t = at.material.temperature_kelvin;
    let mut micro = |i: usize| {
        let x = cache.micro(&at.nuclides[i], i, at.energy, t, at.urr_seed);
        (channel(score, x.total, x.absorption, x.fission, x.nu_fission).unwrap_or(0.0), x.total, x.fission, x.nu_fission)
    };
    match d.variable {
        DerivativeVariable::Density => flux + 1.0 / density_gpcc(at),
        DerivativeVariable::NuclideDensity { nuclide_idx } => match bin {
            None if total > 0.0 => flux + micro(nuclide_idx).0 / total,
            Some(i) if i == nuclide_idx && (*score == ScoreType::Scatter || micro(i).0 != 0.0) => {
                flux + atom_density(at, i).map_or(0.0, |n| 1.0 / n)
            }
            _ => flux,
        },
        DerivativeVariable::Temperature => {
            if bin.is_some_and(|i| multipole_deriv(at, i).is_none()) {
                return flux;
            }
            match bin {
                None if total > 0.0 => {
                    let mut sum = 0.0;
                    for c in &at.material.components {
                        if let Some(x) = multipole_deriv(at, c.nuclide_idx) {
                            let (own, _, fission, nu_fission) = micro(c.nuclide_idx);
                            if own != 0.0 {
                                let nu = if fission != 0.0 { nu_fission / fission } else { 0.0 };
                                sum += deriv_channel(score, &x, nu) * c.atom_density;
                            }
                        }
                    }
                    flux + sum / total
                }
                Some(i) => {
                    let (mut own, _, fission, _) = micro(i);
                    // Upstream's one-nuclide `nu-fission` is
                    // `dsig_f / sigma_f`, with no `nu` on either side.
                    if *score == ScoreType::NuFission {
                        own = fission;
                    }
                    match multipole_deriv(at, i) {
                        Some(x) if own != 0.0 => flux + deriv_channel(score, &x, 1.0) / own,
                        _ => flux,
                    }
                }
                None => flux,
            }
        }
    }
}

/// The multiplier of an **analog** score of a collision on `event_nuclide`.
pub(crate) fn analog_factor(d: &TallyDerivative, flux: f64, score: &ScoreType, at: &At, event_nuclide: usize, cache: &mut NuclideXsCache) -> f64 {
    if *score == ScoreType::Flux || at.material_idx != d.material_idx {
        return flux;
    }
    match d.variable {
        DerivativeVariable::Density => flux + 1.0 / density_gpcc(at),
        DerivativeVariable::NuclideDensity { nuclide_idx } => {
            if event_nuclide != nuclide_idx {
                return flux;
            }
            flux + atom_density(at, nuclide_idx).map_or(0.0, |n| 1.0 / n)
        }
        DerivativeVariable::Temperature => {
            let (Some(x), Some(n)) = (multipole_deriv(at, event_nuclide), atom_density(at, event_nuclide)) else {
                return flux;
            };
            let micro = cache.micro(&at.nuclides[event_nuclide], event_nuclide, at.energy, at.material.temperature_kelvin, at.urr_seed);
            let present = channel(score, micro.total, micro.absorption, micro.fission, micro.nu_fission);
            let macro_xs = at.material.macro_xs_urr(at.energy, at.nuclides, at.urr_seed, cache);
            let total = channel(score, macro_xs.total, macro_xs.absorption, macro_xs.fission, macro_xs.nu_fission);
            match (present, total) {
                (Some(own), Some(total)) if own != 0.0 => {
                    let nu = if micro.fission != 0.0 { micro.nu_fission / micro.fission } else { 0.0 };
                    flux + deriv_channel(score, &x, nu) * n / total
                }
                _ => flux,
            }
        }
    }
}
