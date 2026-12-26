// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 OUTRAM PARK contributors
//
// Ported from OpenMC (MIT License, Copyright (c) 2011-2026 Massachusetts
// Institute of Technology, UChicago Argonne LLC, and OpenMC contributors):
//   Upstream: https://github.com/openmc-dev/openmc
//   Upstream commit: e4febe929b210865af51d6bcf9beded7956af8ac
//   Upstream files: openmc/deplete/coupled_operator.py (CoupledOperator.__call__,
//     reaction_rate_mode = "flux"), openmc/deplete/openmc_operator.py
//     (_calculate_reaction_rates), openmc/deplete/helpers.py
//     (FluxCollapseHelper.get_material_rates, ChainFissionHelper,
//     SourceRateHelper)
//
// An OUTRAM PARK translation for research, education and V&V only.

//! **OpenMC's `CoupledOperator` in flux-collapse mode, on this crate's
//! transport** (gh:#1626 arm 2).
//!
//! Each evaluation writes the depletable materials' atoms into the transport
//! materials, runs one k-eigenvalue calculation with a `Material × Energy`
//! flux tally (upstream `FluxCollapseHelper.generate_tallies`), and for every
//! chain nuclide with data collapses each reaction on that group flux
//! (`Nuclide.collapse_rate`, [`super::microxs::nuclide_collapse_rate`]).
//! The rates are then normalised as `_calculate_reaction_rates` does:
//! divided by `1e24 V`, times the helper's factor (`fission-q`: power over
//! the chain-Q fission energy; `source-rate`: the source rate).
//!
//! It implements PETIR's [`TransportOperator`], so every integrator drives
//! it, as upstream's integrators drive `CoupledOperator`.
//!
//! # Departures
//!
//! 1. **Flux mode by default.** ~~Flux mode only.~~ **CORRECTED 2026-12-24**:
//!    upstream's default `reaction_rate_mode="direct"` is
//!    [`CoupledOperator::with_direct_rates`]. Without it this collapses the
//!    group flux, which is upstream's `"flux"` mode: run OpenMC in `"flux"`
//!    mode with the same group bounds to compare like with like.
//! 2. **Reactions:** `(n,gamma)`, `fission` and `(n,2n)` (MT 102, 18, 16),
//!    the three channels [`MicroRate`] carries. A chain reaction outside
//!    these is not tallied.
//! 3. **Seeds:** by default each transport call uses
//!    `settings.seed + call index`, so successive evaluations are independent
//!    draws. ~~Upstream reuses its settings seed~~ **CORRECTED 2026-12-24**:
//!    upstream keeps the seed but carries `total_gen` and `k` on between
//!    calls, which [`CoupledOperator::with_upstream_seed`] does.
//! 4. **Nuclides without data** keep their chain atoms and get no rates, as
//!    upstream; the caller says which transport nuclide carries each chain
//!    nuclide.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;

use crate::physics::fixed_source::FixedSource;

use alloc::sync::Arc;

use super::chain::DepletionChain;
use super::helpers::{chain_fission_energy, energy_normalization_factor, source_rate_factor};
use super::integrators::{AverageRates, Keff, OperatorResult, TransportOperator};
use super::matrix::DepletionMatrix;
use super::microxs::{nuclide_collapse_rate, NuclideReaction};
use super::{MicroRate, ReactionRates};
use crate::tally::filter::NuclideFilter;
use crate::prelude::{FilterKind, Geometry, KeffSettings, Material, NuclideComponent, Nuclide, ScoreType, SourceBox, Tally};

/// Upstream's normalisation helpers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoupledNormalization {
    /// `ChainFissionHelper`: the source rate is a power \[W\], fission
    /// energy from the chain's fission Q.
    FissionQ,
    /// `SourceRateHelper`: the source rate is neutrons per second.
    SourceRate,
}

/// One chain nuclide's data as the operator needs it.
#[derive(Debug, Clone, Default)]
pub struct ChainNuclideData {
    /// Index of the transport nuclide carrying it, or `None` (no data).
    pub transport: Option<usize>,
    /// `(n,gamma)` (MT 102), fission (MT 18), `(n,2n)` (MT 16) tables, each
    /// `None` where the nuclide has no such reaction (rate 0, as upstream).
    pub gamma: Option<NuclideReaction>,
    /// Fission (MT 18).
    pub fission: Option<NuclideReaction>,
    /// `(n,2n)` (MT 16).
    pub n2n: Option<NuclideReaction>,
    /// Chain fission Q \[eV\] (`ChainFissionHelper.prepare`), 0 if none.
    pub fission_q: f64,
}

/// The rates of every depletable material, in depletable order.
#[derive(Debug, Clone, Default)]
pub struct MaterialRates(pub Vec<ReactionRates>);

impl AverageRates for MaterialRates {
    fn weighted_sum(a: f64, x: &Self, b: f64, y: &Self) -> Self {
        MaterialRates(x.0.iter().zip(&y.0).map(|(p, q)| <ReactionRates as AverageRates>::weighted_sum(a, p, b, q)).collect())
    }
}

/// OpenMC's `CoupledOperator` (flux mode) on a CSG model.
#[derive(Debug, Clone)]
pub struct CoupledOperator {
    geom: Arc<Geometry>,
    nuclides: Arc<Vec<Nuclide>>,
    /// The transport materials; the depletable ones are rewritten each call.
    pub materials: Vec<Material>,
    source: SourceBox,
    settings: KeffSettings,
    /// Indices of the depletable materials in [`Self::materials`].
    depletable: Vec<usize>,
    /// Their volumes \[cm^3\] (an area for a 2-D model, as upstream).
    volumes: Vec<f64>,
    chain: DepletionChain,
    names: Vec<String>,
    data: Vec<ChainNuclideData>,
    energies: Vec<f64>,
    normalization: CoupledNormalization,
    /// `reaction_rate_mode = "direct"` ([`Self::with_direct_rates`]).
    direct: bool,
    /// `operator.round_number` ([`Self::with_round_number`]).
    round_number: bool,
    /// Calls follow on as OpenMC's do ([`Self::with_upstream_seed`]).
    same_seed: bool,
    /// Components of each depletable material that no chain nuclide carries,
    /// as given (direct mode).
    others: Vec<Vec<NuclideComponent>>,
    /// `run_mode = "fixed source"` ([`Self::with_fixed_source`]).
    fixed_source: Option<FixedSource>,
    /// Transport calls made so far, search evaluations included.
    pub calls: u64,
    /// Generations those calls ran (OpenMC `simulation::total_gen`).
    generations_run: i64,
    /// `k` of the last call, the next one's starting guess (upstream seed).
    last_k: f64,
    /// Group flux of each depletable material from the last call.
    pub last_group_flux: Vec<Vec<f64>>,
}

impl CoupledOperator {
    /// An operator over `chain` (whose nuclides `data` describes, in chain
    /// order) on the transport model, with flux-collapse group bounds
    /// `energies` \[eV\].
    ///
    /// # Errors
    /// Mismatched lengths, fewer than two group bounds, or a depletable index
    /// out of range.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        geom: Arc<Geometry>,
        nuclides: Arc<Vec<Nuclide>>,
        materials: Vec<Material>,
        source: SourceBox,
        settings: KeffSettings,
        depletable: Vec<usize>,
        volumes: Vec<f64>,
        chain: DepletionChain,
        data: Vec<ChainNuclideData>,
        energies: Vec<f64>,
        normalization: CoupledNormalization,
    ) -> Result<Self, String> {
        let names: Vec<String> = chain.nuclide_names().iter().map(|s| (*s).to_owned()).collect();
        if data.len() != names.len() {
            return Err(format!("{} chain nuclides but {} data entries", names.len(), data.len()));
        }
        if depletable.len() != volumes.len() {
            return Err(format!("{} depletable materials but {} volumes", depletable.len(), volumes.len()));
        }
        if energies.len() < 2 {
            return Err("need at least one energy group".into());
        }
        if let Some(&m) = depletable.iter().find(|&&m| m >= materials.len()) {
            return Err(format!("depletable material {m} out of range"));
        }
        let groups = energies.len() - 1;
        Ok(Self {
            last_group_flux: vec![vec![0.0; groups]; depletable.len()],
            geom,
            nuclides,
            materials,
            source,
            settings,
            depletable,
            volumes,
            chain,
            names,
            data,
            energies,
            normalization,
            direct: false,
            round_number: false,
            same_seed: false,
            others: Vec::new(),
            fixed_source: None,
            calls: 0,
            generations_run: 0,
            last_k: 1.0,
        })
    }

    /// Upstream's default `reaction_rate_mode = "direct"`
    /// (`DirectReactionRateHelper`): each chain nuclide's `(n,gamma)` and
    /// fission rates are tallied at unit atom density, by material, instead of
    /// being collapsed from a group flux. Also as upstream, each call writes a
    /// depletable material as the chain nuclides with data and a positive
    /// density, in chain order, then its other nuclides
    /// (`_update_materials`). `(n,2n)` is not tallied; `energies`, the
    /// reaction tables and [`Self::last_group_flux`] are not used.
    ///
    /// The transport nuclides must be in the order OpenMC loads them.
    #[must_use]
    pub fn with_direct_rates(mut self) -> Self {
        self.direct = true;
        let carried = |i: usize| self.data.iter().any(|nd| nd.transport == Some(i));
        self.others = self
            .depletable
            .iter()
            .map(|&m| self.materials[m].components.iter().filter(|c| !carried(c.nuclide_idx)).cloned().collect())
            .collect();
        self
    }

    /// `operator.round_number = True`: densities written to transport are
    /// rounded to eight decimals of their mantissa (direct mode).
    #[must_use]
    pub fn with_round_number(mut self) -> Self {
        self.round_number = true;
        self
    }

    /// Successive transport calls as OpenMC's `openmc.lib.reset` and
    /// `openmc.lib.run` leave them (departure 3 otherwise): the same
    /// `settings.seed`, the generation counter `total_gen` carried on (so each
    /// call draws new streams), and the first fission sites normalised with
    /// the previous call's `k`.
    #[must_use]
    pub fn with_upstream_seed(mut self) -> Self {
        self.same_seed = true;
        self
    }

    /// The settings of the next transport call, which it counts.
    fn next_settings(&mut self, n_active: usize) -> KeffSettings {
        let mut settings = self.settings.clone();
        settings.n_active = n_active;
        if self.same_seed {
            settings.seeding.total_gen += self.generations_run;
            if self.calls > 0 {
                settings.initial_k = self.last_k;
            }
        } else {
            settings.seed = self.settings.seed.wrapping_add(self.calls);
        }
        self.generations_run += (settings.n_inactive + settings.n_active) as i64;
        self.calls += 1;
        settings
    }

    /// Replace the geometry of the next transport calls, as moving a cell
    /// through `openmc.lib` does.
    pub fn set_geometry(&mut self, geom: Arc<Geometry>) {
        self.geom = geom;
    }

    /// Replace the loaded nuclides of the next transport calls. OpenMC's
    /// library grows when the operator's tallies load the chain's nuclides,
    /// and the probability-table stream advances by the number loaded, so a
    /// search run before the first operator call sees fewer.
    pub fn set_nuclides(&mut self, nuclides: Arc<Vec<Nuclide>>) {
        self.nuclides = nuclides;
    }

    /// One transport solve of the current geometry and materials with
    /// `n_active` active batches, in the operator's own session: a keff search
    /// evaluation (`openmc.lib.reset` + `run` inside
    /// `openmc.lib.TemporarySession`, which is a no-op once the operator has
    /// initialised the library). `k_mean`/`k_std` of the result are the
    /// combined estimator, `openmc.lib.keff()`, when there is one.
    ///
    /// # Errors
    ///
    /// Whatever transport reports.
    pub fn run_in_session(&mut self, n_active: usize) -> Result<crate::physics::keff::KeffResult, String> {
        let settings = self.next_settings(n_active);
        let mut res = crate::outrammc::Model::from_parts(&self.geom, &self.materials, self.source, &settings)
            .run_tallied(&self.nuclides, None)
            .map_err(|e| e.to_string())?;
        self.last_k = res.k_mean;
        if let Some((value, std_dev)) = res.k_combined {
            (res.k_mean, res.k_std) = (value, std_dev);
        }
        Ok(res)
    }

    /// OpenMC's `_KeffSearchControl._update_vec`
    /// (`openmc/deplete/keff_search_control.py`, v0.16.0): the atom vectors
    /// after a search, taken from the materials, with `number` (the atoms of
    /// the last transport call) for chain nuclides a material does not hold.
    ///
    /// **Upstream's `run` does not push the depleted vectors into the materials
    /// first**, so this returns the composition of the last transport call and
    /// the step's burnup is discarded. Reproduced for parity (gh:#2201); it is
    /// what upstream's `deplete_with_keff_search_control` reference holds.
    #[must_use]
    pub fn atoms_from_materials(&self, number: &[Vec<f64>]) -> Vec<Vec<f64>> {
        self.depletable
            .iter()
            .zip(&self.volumes)
            .zip(number)
            .map(|((&m, &volume), held)| {
                self.data
                    .iter()
                    .zip(held)
                    .map(|(nd, &atoms)| {
                        let found = nd.transport.and_then(|t| self.materials[m].components.iter().find(|c| c.nuclide_idx == t));
                        found.map_or(atoms, |c| 1e24 * c.atom_density * volume)
                    })
                    .collect()
            })
            .collect()
    }

    /// Transport with this external source instead of a k-eigenvalue run, as
    /// `settings.run_mode = "fixed source"`: `n_particles` per batch and
    /// `n_active` batches from the settings, and `k` reported as zero. Use
    /// [`CoupledNormalization::SourceRate`].
    #[must_use]
    pub fn with_fixed_source(mut self, source: FixedSource) -> Self {
        self.fixed_source = Some(source);
        self.settings.n_inactive = 0;
        self
    }

    /// `_update_materials`, direct mode.
    fn rewrite_material(&mut self, d: usize, atoms: &[f64]) {
        let v = self.volumes[d];
        let round = |value: f64| {
            if !self.round_number {
                return value;
            }
            let magnitude = petir::real::log10(value).floor();
            let scale = petir::real::powf(10.0, magnitude);
            // Correctly rounded decimal, as Python's `round(x, 8)`.
            match alloc::format!("{:.8}", value / scale).parse::<f64>() {
                Ok(rounded) => rounded * scale,
                Err(e) => panic!("a formatted float does not parse: {e}"),
            }
        };
        let chain = self.data.iter().zip(atoms).filter_map(|(nd, a)| Some((nd.transport?, 1.0e-24 * (a / v))));
        let others = self.others[d].iter().map(|c| (c.nuclide_idx, c.atom_density));
        let mut components: Vec<NuclideComponent> = chain.chain(others).filter(|&(_, val)| val > 0.0).map(|(t, val)| NuclideComponent::new(t, round(val))).collect();
        // `openmc_material_set_densities` ends in `set_density(sum,
        // "atom/b-cm")`, which normalises by the sum and multiplies back
        // (`material.cpp`): some densities move by one rounding step, and the
        // particle tracks with them.
        let sum = components.iter().fold(0.0, |total, c| total + c.atom_density);
        for c in &mut components {
            c.atom_density = c.atom_density / sum * sum;
        }
        self.materials[self.depletable[d]].components = components;
    }

    /// The direct-mode reaction-rate tally.
    fn rate_tally(&self) -> Tally {
        let nuclides = self.data.iter().filter_map(|nd| nd.transport).map(Some).collect();
        let mut tally = Tally::new(1, "depletion rates", vec![
                FilterKind::material(self.depletable.clone()),
                FilterKind::Nuclide(NuclideFilter { nuclides, multiply_density: false }),
            ], vec![ScoreType::NGamma, ScoreType::Fission]);
        // `DirectReactionRateHelper`: `openmc.lib.settings.need_depletion_rx`.
        tally.depletion_rx = true;
        tally
    }

    /// Chain nuclide names, the order of every atom vector.
    pub fn names(&self) -> &[String] {
        &self.names
    }

    /// Write `atoms` of depletable material `d` into its transport material:
    /// each chain nuclide with data at `atoms / (1e24 V)` atoms/(b cm)
    /// (upstream `_update_materials`), other components unchanged.
    fn write_atoms(&mut self, d: usize, atoms: &[f64]) {
        let m = self.depletable[d];
        let v = self.volumes[d];
        for (j, nd) in self.data.iter().enumerate() {
            let Some(t) = nd.transport else { continue };
            let density = atoms[j] / v * 1.0e-24;
            let comps = &mut self.materials[m].components;
            match comps.iter_mut().find(|c| c.nuclide_idx == t) {
                Some(c) => c.atom_density = density,
                None => comps.push(NuclideComponent::new(t, density)),
            }
        }
    }
}

impl TransportOperator for CoupledOperator {
    type Rates = MaterialRates;
    type Error = String;

    fn evaluate(&mut self, n: &[Vec<f64>], source_rate: f64) -> Result<OperatorResult<MaterialRates>, String> {
        if n.len() != self.depletable.len() {
            return Err(format!("{} atom vectors for {} depletable materials", n.len(), self.depletable.len()));
        }
        // CoupledOperator.__call__: zero source, zero rates, no transport.
        if source_rate == 0.0 {
            return Ok(OperatorResult {
                k: Keff { value: 0.0, std_dev: 0.0 },
                rates: MaterialRates(vec![ReactionRates::zero(); n.len()]),
            });
        }
        for (d, atoms) in n.iter().enumerate() {
            if self.direct {
                self.rewrite_material(d, atoms);
            } else {
                self.write_atoms(d, atoms);
            }
        }
        let groups = self.energies.len() - 1;
        let mut tally = if self.direct {
            self.rate_tally()
        } else {
            Tally::new(1, "depletion flux", vec![
                    FilterKind::material(self.depletable.clone()),
                    FilterKind::energy(self.energies.clone()),
                ], vec![ScoreType::Flux])
        };
        let settings = self.next_settings(self.settings.n_active);
        let model = crate::outrammc::Model::from_parts(&self.geom, &self.materials, self.source, &settings);
        let eigenvalue = match &self.fixed_source {
            Some(source) => {
                let _ = model.with_source(source.clone()).run_fixed_source(&self.nuclides, Some(&mut tally));
                None
            }
            None => Some(model.run_tallied(&self.nuclides, Some(&mut tally)).map_err(|e| e.to_string())?),
        };
        let n_active = settings.n_active as u64;

        // Per material: tally rates [reactions/src * b-cm/atom], fission
        // energy, then rates / (1e24 V) and the factor.
        let mut energy = 0.0;
        let mut tallied: Vec<Vec<(f64, f64, f64)>> = Vec::with_capacity(n.len());
        for (d, atoms) in n.iter().enumerate() {
            let flux: Vec<f64> = if self.direct { Vec::new() } else { (0..groups).map(|g| tally.bins[d * groups + g].mean(n_active)).collect() };
            let collapse = |rx: &Option<NuclideReaction>| rx.as_ref().map_or(0.0, |r| nuclide_collapse_rate(r, &self.energies, &flux));
            let rated = self.data.iter().filter(|nd| nd.transport.is_some()).count();
            let mut slot = 0;
            let rates: Vec<(f64, f64, f64)> = self
                .data
                .iter()
                .map(|nd| {
                    if nd.transport.is_none() {
                        (0.0, 0.0, 0.0)
                    } else if self.direct {
                        let at = |score: usize| tally.bins[(d * rated + slot) * 2 + score].mean(n_active);
                        let pair = (at(0), at(1), 0.0);
                        slot += 1;
                        pair
                    } else {
                        (collapse(&nd.gamma), collapse(&nd.fission), collapse(&nd.n2n))
                    }
                })
                .collect();
            let volume_b_cm = 1e24 * self.volumes[d];
            let fission_rates: Vec<f64> = rates.iter().zip(atoms).map(|(r, a)| r.1 * (a / volume_b_cm)).collect();
            let q: Vec<f64> = self.data.iter().map(|nd| nd.fission_q).collect();
            energy = chain_fission_energy(energy, &fission_rates, &q);
            if !self.direct {
                self.last_group_flux[d] = flux;
            }
            tallied.push(rates);
        }
        let factor = match self.normalization {
            CoupledNormalization::SourceRate => source_rate_factor(source_rate),
            CoupledNormalization::FissionQ => energy_normalization_factor(source_rate, energy)?,
        };
        let mut out = Vec::with_capacity(n.len());
        for (d, rates) in tallied.iter().enumerate() {
            let volume_b_cm = 1e24 * self.volumes[d];
            let mut rr = ReactionRates::zero();
            for (name, r) in self.names.iter().zip(rates) {
                rr.set(name, MicroRate { gamma: r.0 / volume_b_cm * factor, fission: r.1 / volume_b_cm * factor, n2n: r.2 / volume_b_cm * factor });
            }
            out.push(rr);
        }
        let k = match eigenvalue {
            Some(res) => {
                self.last_k = res.k_mean;
                // Direct mode reports `openmc.lib.keff()`, the combined estimator.
                match res.k_combined {
                    Some((value, std_dev)) if self.direct => Keff { value, std_dev },
                    _ => Keff { value: res.k_mean, std_dev: res.k_std },
                }
            }
            None => Keff { value: 0.0, std_dev: 0.0 },
        };
        Ok(OperatorResult { k, rates: MaterialRates(out) })
    }

    fn form_matrix(&self, rates: &MaterialRates, material: usize) -> Result<DepletionMatrix, String> {
        rates.0.get(material).map(|r| self.chain.build_matrix(r)).ok_or_else(|| format!("no rates for depletable material {material}"))
    }
}

/// The `endf` package's `SUM_RULES` (the copy OpenMC `e4febe9` imports in
/// `openmc/data/endf.py`): the components of a redundant MT.
fn sum_rule(mt: i32) -> Option<Vec<i32>> {
    let range = |a: i32, b: i32| (a..=b).collect::<Vec<i32>>();
    Some(match mt {
        1 => vec![2, 3],
        3 => {
            let mut v = vec![4, 5, 11, 16, 17, 22, 23, 24, 25, 27, 28, 29, 30, 32, 33, 34, 35, 36, 37, 41, 42, 44, 45];
            v.extend([152, 153, 154]);
            v.extend(range(156, 181));
            v.extend(range(183, 190));
            v.extend([194, 195, 196, 198, 199, 200]);
            v
        }
        4 => range(50, 91),
        16 => range(875, 891),
        18 => vec![19, 20, 21, 38],
        27 => vec![18, 101],
        101 => {
            let mut v = range(102, 109);
            v.extend(range(111, 117));
            v.extend([155, 182, 191, 192, 193, 197]);
            v
        }
        103 => range(600, 649),
        104 => range(650, 699),
        105 => range(700, 749),
        106 => range(750, 799),
        107 => range(800, 849),
        501 => vec![502, 504, 516, 522],
        516 => vec![515, 517],
        522 => range(534, 572),
        _ => return None,
    })
}

/// Upstream `IncidentNeutron.get_reaction_components` (`neutron.py:346-368`):
/// the MTs, recursively through [`sum_rule`], that the table carries.
fn reaction_components(ace: &njoy_outram_park_fork::acer::ce_decode::CeNeutronAce, mt: i32) -> Vec<i32> {
    let mut mts = Vec::new();
    if let Some(parts) = sum_rule(mt) {
        for p in parts {
            mts.extend(reaction_components(ace, p));
        }
    }
    if !mts.is_empty() {
        mts
    } else if ace.reactions.iter().any(|r| r.mt == mt) {
        vec![mt]
    } else {
        Vec::new()
    }
}

/// One reaction of a continuous-energy ACE table as upstream holds it in
/// memory after `IncidentNeutron.from_ace` (`neutron.py:571-645`): the
/// nuclide's union grid, the SIG block from its threshold index on
/// (`Reaction.xs`, `threshold_idx`).
///
/// When the table lacks `mt`, upstream builds it as a **redundant**
/// reaction in two cases, and so does this:
/// - `mt` is one of 16, 103..107 and some of its levels are present
///   (`neutron.py:639-645`), or
/// - the photon-production block names `mt` (`MTRP / 1000`), `mt` has a sum
///   rule and some component is present (`neutron.py:612-632`). This is how
///   U-234's MT=18 comes to exist from MT=19/20/21/38.
///
/// The redundant cross section is `_get_redundant_reaction`
/// (`neutron.py:877-906`): from the lowest component threshold, the sum of
/// the components' values on the union grid (each 0 below its own
/// threshold), in component order. Otherwise `None`: upstream's
/// `collapse_rate` then returns 0 (`nuclide.cpp:1052-1054`).
pub fn reaction_from_ace(
    raw: &njoy_outram_park_fork::acer::read::RawAceTable,
    ace: &njoy_outram_park_fork::acer::ce_decode::CeNeutronAce,
    mt: i32,
) -> Option<NuclideReaction> {
    let table = |grid: &[f64], xs: Vec<f64>, threshold: usize| NuclideReaction {
        low: super::microxs::ReactionTable { grid: grid.to_vec(), xs, threshold },
        high: None,
    };
    if let Some(rx) = ace.reactions.iter().find(|r| r.mt == mt) {
        return Some(table(&ace.energy, rx.xs.clone(), rx.threshold_index));
    }
    let photon_mts: Vec<i32> = raw
        .slice_at(raw.jxs[12], raw.nxs[5].max(0) as usize)
        .map(|w| w.iter().map(|x| (*x as i64 / 1000) as i32).collect())
        .unwrap_or_default();
    let by_photons = photon_mts.contains(&mt) && sum_rule(mt).is_some();
    let by_levels = matches!(mt, 16 | 103 | 104 | 105 | 106 | 107);
    if !(by_photons || by_levels) {
        return None;
    }
    let parts = reaction_components(ace, mt);
    if parts.is_empty() {
        return None;
    }
    let rxs: Vec<_> = parts.iter().filter_map(|m| ace.reactions.iter().find(|r| r.mt == *m)).collect();
    let idx = rxs.iter().map(|r| r.threshold_index).min()?;
    let mut xs = vec![0.0; ace.energy.len() - idx];
    for r in &rxs {
        for (k, v) in r.xs.iter().enumerate() {
            xs[r.threshold_index + k - idx] += v;
        }
    }
    Some(table(&ace.energy, xs, idx))
}
