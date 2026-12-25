// SPDX-License-Identifier: AGPL-3.0-only
// Ported from OpenMC (MIT licence), `score_analog_tally_ce`,
// `score_general_ce_analog` and `score_fission_eout` in
// `src/tallies/tally_scoring.cpp`, v0.16.0 (617d35a). Copyright (c)
// 2011-2025 MIT, UChicago Argonne LLC and OpenMC contributors.

//! **The analog estimator** (gh:#2201): a tally scored from what a collision
//! actually did — the reaction, the outgoing energy and angle, the fission
//! sites it banked — rather than from a cross section along a flight.
//!
//! Scored after the collision, on the particle's weight entering it.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;

use super::filter::{FilterEvent, FilterKind};
use crate::tally::filter::SecondarySite;
use super::history_events::EventHistory;
use super::scoring::{nuclide_bins, ScorePoint};
use super::tally::{ScoreType, Tally};
use crate::particle::particle::ParticleType;

/// One neutron banked by the collision.
#[derive(Debug, Clone, Copy)]
pub(crate) struct BankedNeutron {
    /// Birth energy \[eV\].
    pub energy: f64,
    /// Precursor group, 0-based; `None` for a prompt neutron.
    pub delayed_group: Option<usize>,
    /// Site weight.
    pub weight: f64,
}

/// What a collision did, as the analog estimator reads it.
pub(crate) struct AnalogEvent<'a> {
    /// The reaction scattered the neutron (OpenMC `TallyEvent::SCATTER`).
    pub scatter: bool,
    /// `p.event_mt()`.
    pub mt: i32,
    /// Energy after the collision \[eV\]; the entering energy if absorbed.
    pub energy_out: f64,
    /// Lab cosine between the entering and leaving directions.
    pub mu: f64,
    /// Survival biasing is on.
    pub survival_biasing: bool,
    /// The collided nuclide's index in the run's nuclide list.
    pub nuclide: usize,
    /// Its total, absorption, fission and nu-fission cross sections \[b\].
    pub xs: [f64; 4],
    /// The material's total macroscopic cross section \[1/cm\].
    pub sigma_t: f64,
    /// The neutron speed entering the collision \[cm/s\].
    pub speed: f64,
    /// The multiplication factor the sites were banked with.
    pub k_banking: f64,
    /// The sites this collision banked.
    pub bank: &'a [BankedNeutron],
    /// Every neutron this collision produced, for a particle-production
    /// filter: the fission sites, then the extra `(n,xn)` neutrons.
    pub secondaries: &'a [BankedNeutron],
    /// `Q` of the collided nuclide's fission reaction and its prompt and
    /// recoverable energy release \[eV\].
    pub q: [f64; 3],
    /// `lambda` of each precursor group of the collided nuclide \[1/s\].
    pub decay_constants: &'a [f64],
    /// The collided nuclide's prompt and delayed fission yields at the
    /// entering energy.
    pub yields: [f64; 2],
    /// Neutrons emitted by a scattering reaction (`nu-scatter`'s yield).
    pub scatter_yield: f64,
}

/// Whether the analog estimator here computes `score`.
pub(crate) fn analog_scores(score: &ScoreType) -> bool {
    matches!(
        score,
        ScoreType::Flux
            | ScoreType::Total
            | ScoreType::Scatter
            | ScoreType::NuScatter
            | ScoreType::Absorption
            | ScoreType::Fission
            | ScoreType::NuFission
            | ScoreType::PromptNuFission
            | ScoreType::DelayedNuFission
            | ScoreType::Events
            | ScoreType::InverseVelocity
            | ScoreType::KappaFission
            | ScoreType::FissionQPrompt
            | ScoreType::FissionQRecoverable
            | ScoreType::ScatterN
            | ScoreType::Mt(_)
            | ScoreType::DecayRate
            | ScoreType::NGamma
    )
}

/// The value of `score` for this collision, `weight` entering it; `None` when
/// the event does not contribute.
fn value(score: &ScoreType, weight: f64, ev: &AnalogEvent) -> Option<f64> {
    let [total, absorption, fission, nu_fission] = ev.xs;
    let absorbed = if ev.survival_biasing { weight * absorption / total } else { 0.0 };
    // Fission reactions that banked (`p.fission()`), analog only.
    let fissioned = !ev.survival_biasing && !ev.bank.is_empty();
    let banked_weight: f64 = ev.bank.iter().map(|s| s.weight).sum();
    match score {
        ScoreType::Flux => Some(weight / ev.sigma_t),
        ScoreType::Total => Some(weight),
        ScoreType::InverseVelocity => Some(weight / (ev.sigma_t * ev.speed)),
        ScoreType::Events => Some(1.0),
        ScoreType::ScatterN => (ev.mt == 2).then_some(weight - absorbed),
        ScoreType::Mt(mt) => (ev.mt == *mt).then_some(weight - absorbed),
        // An absorption is MT=101 to `event_mt`, so this never matches, as upstream.
        ScoreType::NGamma => (ev.mt == 102).then_some(weight - absorbed),
        ScoreType::KappaFission | ScoreType::FissionQPrompt | ScoreType::FissionQRecoverable => {
            let q = match score {
                ScoreType::KappaFission => ev.q[0],
                ScoreType::FissionQPrompt => ev.q[1],
                _ => ev.q[2],
            };
            if ev.survival_biasing {
                (total > 0.0).then_some(weight * q * fission / total)
            } else {
                (!ev.scatter && absorption > 0.0).then_some(weight * q * fission / absorption)
            }
        }
        ScoreType::DecayRate => fissioned.then(|| {
            ev.bank
                .iter()
                .filter_map(|s| s.delayed_group.and_then(|g| ev.decay_constants.get(g)).map(|&l| ev.k_banking * s.weight * l))
                .sum()
        }),
        ScoreType::Scatter => ev.scatter.then_some(weight - absorbed),
        ScoreType::NuScatter => ev.scatter.then_some((weight - absorbed) * ev.scatter_yield),
        ScoreType::Absorption => {
            if ev.survival_biasing {
                Some(absorbed)
            } else {
                (!ev.scatter).then_some(weight)
            }
        }
        ScoreType::Fission => {
            if ev.survival_biasing {
                (total > 0.0).then_some(weight * fission / total)
            } else {
                (!ev.scatter && absorption > 0.0).then_some(weight * fission / absorption)
            }
        }
        ScoreType::NuFission => {
            if ev.survival_biasing {
                (total > 0.0).then_some(weight * nu_fission / total)
            } else {
                fissioned.then_some(ev.k_banking * banked_weight)
            }
        }
        ScoreType::PromptNuFission if ev.survival_biasing => (total > 0.0).then(|| weight * fission * ev.yields[0] / total),
        ScoreType::DelayedNuFission if ev.survival_biasing => (total > 0.0).then(|| weight * fission * ev.yields[1] / total),
        ScoreType::PromptNuFission => {
            let delayed = ev.bank.iter().filter(|s| s.delayed_group.is_some()).count();
            fissioned.then(|| ev.k_banking * banked_weight * (1.0 - delayed as f64 / ev.bank.len() as f64))
        }
        ScoreType::DelayedNuFission => {
            let delayed = ev.bank.iter().filter(|s| s.delayed_group.is_some()).count();
            fissioned.then(|| ev.k_banking * banked_weight / ev.bank.len() as f64 * delayed as f64)
        }
        _ => None,
    }
}

/// The filter state of a collision: the entering state at the collision site,
/// with the leaving energy and the scattering cosine.
fn filter_event(point: &ScorePoint, ev: &AnalogEvent, hist: &EventHistory) -> FilterEvent {
    let current = core::array::from_fn(|l| hist.levels[l].0);
    FilterEvent {
        cell_idx: point.cell_idx,
        material_idx: point.material_idx,
        universe_idx: point.universe_idx,
        cell_instance: point.cell_instance,
        energy: point.energy,
        energy_out: Some(ev.energy_out),
        mu: ev.mu,
        event_mt: ev.mt,
        surface_idx: usize::MAX,
        position: point.position,
        direction: point.direction,
        time: point.time,
        weight: point.weight,
        particle: ParticleType::Neutron,
        cell_levels: current,
        level_instances: hist.level_instances,
        universe_levels: core::array::from_fn(|l| hist.levels[l].1),
        n_levels: hist.n_levels,
        cell_born: hist.cell_born,
        position_born: hist.position_born,
        n_collision: hist.n_collision,
        levels_last: if hist.n_levels_last > 0 { hist.levels_last } else { current },
        n_levels_last: if hist.n_levels_last > 0 { hist.n_levels_last } else { hist.n_levels },
        ..Default::default()
    }
}

/// The filters' `(bin, weight)` for one event: an expansion filter alone gives
/// one pair per moment, any other set of filters at most one pair.
fn bins(tally: &Tally, event: &FilterEvent) -> Vec<(usize, f64)> {
    if tally.filters.len() == 1 {
        if let Some(moments) = tally.filters[0].expansion_moments(event) {
            return moments.into_iter().enumerate().collect();
        }
    }
    let mut all = vec![(0usize, 1.0)];
    for filter in &tally.filters {
        // Cell and universe filters give a bin per matching level.
        let (matched, weight): (Vec<usize>, f64) = match filter {
            FilterKind::Cell(c) => (c.matching_bins(event).collect(), 1.0),
            FilterKind::Universe(u) => (u.matching_bins(event).collect(), 1.0),
            FilterKind::EnergyFunction(f) => match f.response(event.energy) {
                Some(w) => (vec![0], w),
                None => return Vec::new(),
            },
            // One match per neutron produced, at that neutron's weight.
            FilterKind::ParticleProduction(f) => {
                let matched = f.matches(event);
                let mut next = Vec::with_capacity(all.len() * matched.len());
                for &(bin, w) in &all {
                    for &(b, secondary) in &matched {
                        next.push((bin * filter.n_bins() + b, w * secondary));
                    }
                }
                all = next;
                continue;
            }
            _ => (filter.get_bin(event).into_iter().collect(), 1.0),
        };
        let mut next = Vec::with_capacity(all.len() * matched.len());
        for &(bin, w) in &all {
            for &b in &matched {
                next.push((bin * filter.n_bins() + b, w * weight));
            }
        }
        all = next;
    }
    all
}

/// Score one collision into an analog tally's batch.
pub(crate) fn score_analog(batch: &mut [f64], tally: &Tally, point: &ScorePoint, ev: &AnalogEvent, hist: &EventHistory, scale: &[f64]) {
    let n_scores = tally.scores.len();
    // A nuclide filter is the last one: its bins are the event nuclide and
    // the material total.
    let nuclides: Vec<Option<usize>> = match nuclide_bins(tally) {
        Some(split) => split
            .iter()
            .enumerate()
            .filter(|(_, n)| n.is_none_or(|i| i == ev.nuclide))
            .map(|(bin, _)| Some(bin))
            .collect(),
        None => vec![None],
    };
    for nuclide_bin in nuclides {
        let mut event = filter_event(point, ev, hist);
        event.nuclide_bin = nuclide_bin;
        if tally.filters.iter().any(|f| matches!(f, FilterKind::ParticleProduction(_))) {
            event.secondaries = ev
                .secondaries
                .iter()
                .map(|s| SecondarySite { particle: ParticleType::Neutron, energy: s.energy, weight: s.weight })
                .collect();
        }
        let has_energy_out = tally.filters.iter().any(|f| matches!(f, FilterKind::EnergyOut(_)));
        for (s, score) in tally.scores.iter().enumerate() {
            // With an outgoing-energy filter a production score is binned
            // site by site, at each banked neutron's energy.
            let production = matches!(score, ScoreType::NuFission | ScoreType::PromptNuFission | ScoreType::DelayedNuFission);
            if production && has_energy_out && (ev.survival_biasing || !ev.bank.is_empty()) {
                for site in ev.bank {
                    let counts = match score {
                        ScoreType::PromptNuFission => site.delayed_group.is_none(),
                        ScoreType::DelayedNuFission => site.delayed_group.is_some(),
                        _ => true,
                    };
                    if !counts {
                        continue;
                    }
                    event.energy_out = Some(site.energy);
                    for (bin, weight) in bins(tally, &event) {
                        // The derivative factor multiplies the score before the
                        // filter weight (`scale` is empty without one).
                        let v = ev.k_banking * site.weight;
                        batch[bin * n_scores + s] += scale.get(s).map_or(v, |f| v * f) * weight;
                    }
                }
                event.energy_out = Some(ev.energy_out);
                continue;
            }
            let Some(v) = value(score, point.weight, ev) else { continue };
            let v = scale.get(s).map_or(v, |f| v * f);
            for (bin, weight) in bins(tally, &event) {
                batch[bin * n_scores + s] += v * weight;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::position::Direction;

    #[test]
    fn a_scatter_and_a_fission_score_their_own_quantities() {
        let tally = Tally::new(1, "", vec![], vec![ScoreType::Total, ScoreType::NuScatter, ScoreType::Absorption, ScoreType::NuFission]);
        let point = ScorePoint { cell_idx: 0, material_idx: 0, universe_idx: 0, cell_instance: None, energy: 1.0, position: Default::default(), direction: Direction::new(0.0, 0.0, 1.0), time: 0.0, weight: 0.5 };
        let hist = EventHistory::default();
        let mut ev = AnalogEvent { scatter: true, mt: 16, energy_out: 0.5, mu: 0.0, survival_biasing: false, nuclide: 0, xs: [10.0, 2.0, 1.0, 2.5], sigma_t: 1.0, speed: 1.0, k_banking: 1.1, bank: &[], secondaries: &[], scatter_yield: 2.0, q: [0.0; 3], decay_constants: &[], yields: [0.0; 2] };
        let mut batch = vec![0.0; 4];
        score_analog(&mut batch, &tally, &point, &ev, &hist, &[]);
        assert_eq!(batch, [0.5, 1.0, 0.0, 0.0]);
        let bank = [BankedNeutron { energy: 2.0e6, delayed_group: None, weight: 1.0 }; 2];
        ev.scatter = false;
        ev.bank = &bank;
        batch = vec![0.0; 4];
        score_analog(&mut batch, &tally, &point, &ev, &hist, &[]);
        assert_eq!(batch, [0.5, 0.0, 0.5, 2.2]);
    }
}
