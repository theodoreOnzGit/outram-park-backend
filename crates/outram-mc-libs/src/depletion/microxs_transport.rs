// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 OUTRAM PARK contributors
//
// Ported from OpenMC (MIT License, Copyright (c) 2011-2026 Massachusetts
// Institute of Technology, UChicago Argonne LLC, and OpenMC contributors):
//   Upstream commit: e4febe929b210865af51d6bcf9beded7956af8ac
//   Upstream file: openmc/deplete/microxs.py (get_microxs_and_flux,
//   reaction_rate_mode = "flux", material domains)

//! **`get_microxs_and_flux` on this crate's transport** (gh:#1625).
//!
//! As upstream in `reaction_rate_mode = "flux"` with material domains: one
//! k-eigenvalue run with a `MaterialFilter × EnergyFilter` flux tally, then
//! [`MultigroupMicroXs::from_multigroup_flux`] on each material's group
//! flux, and the flux returned **summed over groups** (upstream:
//! `fluxes = [flux.sum(keepdims=True) ...]`). The group fluxes are returned
//! too, which upstream drops.
//!
//! ~~Not here: `reaction_rate_mode = "direct"`~~ **CORRECTED 2026-12-24**:
//! [`get_microxs_and_flux_direct`] (gh:#2201), over any domain filter.
//!
//! Not here: energy groups in direct mode, and the statepoint and input
//! files. Cross sections come from the caller's `lookup`, as in
//! [`super::microxs`]. Flux units are this crate's tally units (per source
//! particle), like upstream's.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;

use super::microxs::{MultigroupMicroXs, NuclideReaction};
use crate::tally::filter::{Filter, NuclideFilter};
use crate::prelude::{FilterKind, Geometry, KeffSettings, Material, Nuclide, ScoreType, SourceBox, Tally};

/// One domain's result.
#[derive(Debug, Clone)]
pub struct DomainMicroXs {
    /// Index of the material in the material array.
    pub material: usize,
    /// Group fluxes (tally mean per source particle), `G` of them.
    pub group_flux: Vec<f64>,
    /// Their sum, which is what upstream returns.
    pub flux: f64,
    /// One-group microscopic cross sections collapsed on `group_flux`.
    pub micro: MultigroupMicroXs,
}

/// Upstream `get_microxs_and_flux(model, materials, nuclides, reactions,
/// energies, reaction_rate_mode="flux")` on a CSG model.
///
/// # Errors
/// Fewer than two group bounds, a transport error, or
/// `from_multigroup_flux`'s.
#[allow(clippy::too_many_arguments)]
pub fn get_microxs_and_flux(
    geom: &Geometry,
    materials: &[Material],
    nuclides: &[Nuclide],
    source: SourceBox,
    settings: &KeffSettings,
    domains: &[usize],
    nuclide_names: &[&str],
    reactions: &[&str],
    energies: &[f64],
    lookup: impl Fn(&str, i32) -> Option<NuclideReaction>,
) -> Result<Vec<DomainMicroXs>, String> {
    if energies.len() < 2 {
        return Err("need at least one energy group".into());
    }
    let groups = energies.len() - 1;
    let mut tally = Tally::new(1, "MicroXS flux 0", vec![
            FilterKind::material(domains.to_vec()),
            FilterKind::energy(energies.to_vec()),
        ], vec![ScoreType::Flux]);
    crate::outrammc::Model::from_parts(geom, materials, source, settings).run_tallied(nuclides, Some(&mut tally))
        .map_err(|e| e.to_string())?;
    let n = settings.n_active as u64;
    let mut out = Vec::with_capacity(domains.len());
    for (d, &m) in domains.iter().enumerate() {
        // Row-major over the filters, the first outermost (`scoring.rs`).
        let group_flux: Vec<f64> = (0..groups).map(|g| tally.bins[d * groups + g].mean(n)).collect();
        let micro = MultigroupMicroXs::from_multigroup_flux(energies, &group_flux, nuclide_names, reactions, &lookup)?;
        let flux = group_flux.iter().sum();
        out.push(DomainMicroXs { material: m, group_flux, flux, micro });
    }
    Ok(out)
}

/// One domain bin's result in `reaction_rate_mode = "direct"`.
#[derive(Debug, Clone)]
pub struct DirectMicroXs {
    /// Flux of the domain bin (tally mean per source particle).
    pub flux: f64,
    /// One-group microscopic cross sections \[b\], `[nuclide][reaction]` in
    /// the order asked for; zero where the flux is zero.
    pub micro: Vec<Vec<f64>>,
}

/// Upstream `get_microxs_and_flux(..., reaction_rate_mode="direct")` without
/// group energies: one k-eigenvalue run tallying, per bin of `domain`, the
/// flux and each nuclide's reaction rates at unit atom density
/// (`multiply_density = False`), and `micro = rate / flux`
/// (`openmc/deplete/microxs.py`).
///
/// `nuclide_indices` index `nuclides`, which must hold them all in the order
/// OpenMC loads them (the URR stream depends on the count and the index).
///
/// # Errors
/// No nuclide or reaction asked for, or a transport error.
#[allow(clippy::too_many_arguments)]
pub fn get_microxs_and_flux_direct(
    geom: &Geometry,
    materials: &[Material],
    nuclides: &[Nuclide],
    source: SourceBox,
    settings: &KeffSettings,
    domain: FilterKind,
    nuclide_indices: &[usize],
    reactions: &[ScoreType],
) -> Result<Vec<DirectMicroXs>, String> {
    if nuclide_indices.is_empty() || reactions.is_empty() {
        return Err("need at least one nuclide and one reaction".into());
    }
    let bins = domain.n_bins();
    let split = FilterKind::Nuclide(NuclideFilter { nuclides: nuclide_indices.iter().map(|&i| Some(i)).collect(), multiply_density: false });
    let scores: Vec<ScoreType> = core::iter::once(ScoreType::Flux).chain(reactions.iter().cloned()).collect();
    let (n_nuclides, n_scores) = (nuclide_indices.len(), scores.len());
    let mut tally = Tally::new(1, "MicroXS flux and rates", vec![domain, split], scores);
    crate::outrammc::Model::from_parts(geom, materials, source, settings)
        .run_tallied(nuclides, Some(&mut tally))
        .map_err(|e| e.to_string())?;
    let n = settings.n_active as u64;
    Ok((0..bins)
        .map(|d| {
            let at = |nuclide: usize, score: usize| tally.bins[(d * n_nuclides + nuclide) * n_scores + score].mean(n);
            // The flux is the same in every nuclide bin.
            let flux = at(0, 0);
            let micro = (0..n_nuclides)
                .map(|i| (1..n_scores).map(|s| if flux > 0.0 { at(i, s) / flux } else { 0.0 }).collect())
                .collect();
            DirectMicroXs { flux, micro }
        })
        .collect())
}
