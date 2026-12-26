// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 OUTRAM PARK contributors.
//
// Translation of the operator arithmetic of OpenMC v0.16.0 (617d35a):
// openmc/deplete/independent_operator.py, openmc_operator.py
// (_calculate_reaction_rates) and helpers.py (ChainFissionHelper,
// SourceRateHelper, ConstantFissionYieldHelper). Copyright (c) 2011-2025
// Massachusetts Institute of Technology, UChicago Argonne LLC and OpenMC
// contributors; MIT licence.

//! `openmc.deplete.IndependentOperator` and its integrators: depletion with
//! fluxes and microscopic cross sections given, no transport. Research,
//! education and V&V only.
//!
//! Written the way the Python is (`outrammc::deplete`):
//!
//! ```
//! use outram_mc_libs::outrammc::{self, deplete};
//! use uom::si::f64::{Time, Volume};
//! use uom::si::{time::second, volume::cubic_centimeter};
//!
//! let chain = outram_mc_libs::depletion::chain::DepletionChain::simple();
//! let micro = deplete::MicroXS::from_csv(
//!     "nuclides,reactions,groups,xs\nU235,fission,1,48.4\n",
//! )?;
//! let fuel = outrammc::Material::new("1")
//!     .add_nuclide("U235", 1.0e-3)
//!     .volume(Volume::new::<cubic_centimeter>(0.55));
//! let op = deplete::IndependentOperator::new(&[fuel], vec![vec![6.4e14]], vec![micro], chain)?
//!     .normalization_mode(deplete::NormalizationMode::SourceRate);
//! let results = deplete::PredictorIntegrator(op, &[Time::new::<second>(360.0)])
//!     .source_rates(1.0)
//!     .integrate()?;
//! let (_time, u235) = results.get_atoms("1", "U235")?;
//! assert!(u235[1] < u235[0]);
//! # Ok::<(), String>(())
//! ```
//!
//! # Scope
//!
//! Predictor to SI-LE/QI with CRAM-48, constant fission yields, `fission-q`
//! and `source-rate` normalisation. No results file, restart, transfer rates
//! or redox here.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;

use core::convert::Infallible;

use uom::si::f64::{Power, Time};
use uom::si::power::watt;
use uom::si::time::second;

use crate::depletion::chain::DepletionChain;
use crate::depletion::coupled_operator::MaterialRates;
use crate::depletion::helpers::{chain_fission_energy, energy_normalization_factor, source_rate_factor};
use crate::depletion::integrators::{
    CramSolver, DepletionIntegrator, Integrator, Keff, OperatorResult, TransportOperator,
};
use crate::depletion::matrix::DepletionMatrix;
use crate::depletion::microxs::MultigroupMicroXs;
use crate::depletion::{MicroRate, ReactionRates};
use crate::pyapi::Material;

/// `normalization_mode`: how the reaction rates are scaled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NormalizationMode {
    /// `'fission-q'`: the source rate is a power, from the chain's fission Q.
    FissionQ,
    /// `'source-rate'`: the source rate multiplies the rates directly.
    SourceRate,
}

/// `openmc.deplete.IndependentOperator`.
#[derive(Debug, Clone)]
pub struct IndependentOperator {
    chain: DepletionChain,
    names: Vec<String>,
    materials: Vec<String>,
    volumes: Vec<f64>,
    /// Atoms per material, in chain order.
    initial: Vec<Vec<f64>>,
    fluxes: Vec<Vec<f64>>,
    micros: Vec<MultigroupMicroXs>,
    mode: NormalizationMode,
}

impl IndependentOperator {
    /// `IndependentOperator(materials, fluxes, micros, chain_file)`. A flux
    /// is one value per group, in n-cm per source particle. Nuclides the
    /// chain does not list are not tracked. The normalisation is `fission-q`,
    /// as upstream's default.
    ///
    /// # Errors
    /// Lists of different lengths, a material without a volume, or a flux
    /// whose length is not the cross sections' group count.
    pub fn new(
        materials: &[Material],
        fluxes: Vec<Vec<f64>>,
        micros: Vec<MultigroupMicroXs>,
        chain: DepletionChain,
    ) -> Result<Self, String> {
        if materials.len() != fluxes.len() || materials.len() != micros.len() {
            return Err(format!(
                "{} materials, {} fluxes and {} cross-section sets",
                materials.len(),
                fluxes.len(),
                micros.len()
            ));
        }
        for (flux, micro) in fluxes.iter().zip(&micros) {
            // A `MicroXS` of no nuclides multiplies no flux: upstream takes
            // it with any flux (`test_deplete_decay.py`, gh:#2201).
            if !micro.nuclides().is_empty() && flux.len() != micro.groups() {
                return Err(format!("a flux of {} groups for cross sections of {}", flux.len(), micro.groups()));
            }
        }
        let names: Vec<String> = chain.nuclide_names().iter().map(|s| (*s).into()).collect();
        let mut volumes = Vec::new();
        let mut initial = Vec::new();
        for material in materials {
            let Some(volume) = material.volume_cm3() else {
                return Err(format!("material {} has no volume", material.name()));
            };
            let mut atoms = vec![0.0; names.len()];
            for (nuclide, atom_per_bcm) in material.atom_densities() {
                if let Some(i) = chain.index_of(&nuclide) {
                    // `_set_number_from_mat`: per cm^3, then times the volume.
                    atoms[i] = (atom_per_bcm * 1.0e24) * volume;
                }
            }
            volumes.push(volume);
            initial.push(atoms);
        }
        Ok(IndependentOperator {
            materials: materials.iter().map(|m| m.name().into()).collect(),
            chain,
            names,
            volumes,
            initial,
            fluxes,
            micros,
            mode: NormalizationMode::FissionQ,
        })
    }

    /// `normalization_mode=...`.
    #[must_use]
    pub fn normalization_mode(mut self, mode: NormalizationMode) -> Self {
        self.mode = mode;
        self
    }
}

impl TransportOperator for IndependentOperator {
    type Rates = MaterialRates;
    type Error = Infallible;

    fn evaluate(&mut self, n: &[Vec<f64>], source_rate: f64) -> Result<OperatorResult<MaterialRates>, Infallible> {
        if source_rate == 0.0 {
            return Ok(OperatorResult {
                k: Keff { value: 0.0, std_dev: 0.0 },
                rates: MaterialRates(self.volumes.iter().map(|_| ReactionRates::zero()).collect()),
            });
        }
        let mut energy = 0.0;
        // [material][nuclide] (gamma, fission, n2n), per atom and source particle.
        let mut per_atom: Vec<Vec<[f64; 3]>> = Vec::new();
        for (m, micro) in self.micros.iter().enumerate() {
            let volume_b_cm = 1e24 * self.volumes[m];
            let tally: Vec<[f64; 3]> = self
                .names
                .iter()
                .map(|name| {
                    ["(n,gamma)", "fission", "(n,2n)"].map(|reaction| {
                        let mut sum = 0.0;
                        for (g, flux) in self.fluxes[m].iter().enumerate() {
                            sum += micro.get(name, reaction, g).unwrap_or(0.0) * flux;
                        }
                        sum
                    })
                })
                .collect();
            if self.mode == NormalizationMode::FissionQ {
                let fission: Vec<f64> = tally.iter().zip(&n[m]).map(|(t, number)| t[1] * (number / volume_b_cm)).collect();
                let q: Vec<f64> = self.chain.nuclides().iter().map(|x| x.fission_q_ev.unwrap_or(0.0)).collect();
                energy = chain_fission_energy(energy, &fission, &q);
            }
            per_atom.push(tally.iter().map(|t| t.map(|x| x / volume_b_cm)).collect());
        }
        let factor = match self.mode {
            NormalizationMode::SourceRate => source_rate_factor(source_rate),
            // No fissile material left gives no finite factor.
            NormalizationMode::FissionQ => energy_normalization_factor(source_rate, energy).unwrap_or(0.0),
        };
        let rates = per_atom
            .iter()
            .map(|material| {
                let mut rates = ReactionRates::zero();
                for (name, r) in self.names.iter().zip(material) {
                    rates.set(name, MicroRate { gamma: r[0] * factor, fission: r[1] * factor, n2n: r[2] * factor });
                }
                rates
            })
            .collect();
        Ok(OperatorResult { k: Keff { value: 1.0, std_dev: 0.0 }, rates: MaterialRates(rates) })
    }

    fn form_matrix(&self, rates: &MaterialRates, material: usize) -> Result<DepletionMatrix, Infallible> {
        Ok(self.chain.build_matrix(&rates.0[material]))
    }
}

/// An operator with its integration method and time steps.
#[derive(Debug, Clone)]
pub struct Depletion {
    op: IndependentOperator,
    method: Integrator,
    timesteps: Vec<f64>,
    source_rate: f64,
}

impl Depletion {
    fn with(method: Integrator, op: IndependentOperator, timesteps: &[Time]) -> Self {
        Depletion { op, method, timesteps: timesteps.iter().map(|t| t.get::<second>()).collect(), source_rate: 0.0 }
    }

    /// `power=...`, for `fission-q`.
    #[must_use]
    pub fn power(mut self, power: Power) -> Self {
        self.source_rate = power.get::<watt>();
        self
    }

    /// `source_rates=...` (also the flux level for `source-rate`).
    #[must_use]
    pub fn source_rates(mut self, source_rate: f64) -> Self {
        self.source_rate = source_rate;
        self
    }

    /// `integrate()`, final solve included.
    ///
    /// # Errors
    /// No time steps, or a failed matrix solve.
    pub fn integrate(mut self) -> Result<Results, String> {
        let rates = vec![self.source_rate; self.timesteps.len()];
        let mut integrator = match DepletionIntegrator::new(self.method, CramSolver::Cram48, self.timesteps, rates) {
            Ok(integrator) => integrator,
            Err(e) => return Err(format!("{e}")),
        };
        let initial = self.op.initial.clone();
        let records = match integrator.integrate(&mut self.op, initial, true) {
            Ok(records) => records,
            Err(e) => return Err(format!("{e:?}")),
        };
        let steps = records
            .into_iter()
            .map(|r| StepResult { time: r.time[0], number: r.n, rates: r.rates.0 })
            .collect();
        Ok(Results { materials: self.op.materials, nuclides: self.op.names, steps })
    }
}

/// `openmc.deplete.PredictorIntegrator(operator, timesteps)`.
#[must_use]
#[allow(non_snake_case)]
pub fn PredictorIntegrator(op: IndependentOperator, timesteps: &[Time]) -> Depletion {
    Depletion::with(Integrator::Predictor, op, timesteps)
}

/// `openmc.deplete.CECMIntegrator(operator, timesteps)`.
#[must_use]
#[allow(non_snake_case)]
pub fn CECMIntegrator(op: IndependentOperator, timesteps: &[Time]) -> Depletion {
    Depletion::with(Integrator::CeCm, op, timesteps)
}

/// `openmc.deplete.CF4Integrator(operator, timesteps)`.
#[must_use]
#[allow(non_snake_case)]
pub fn CF4Integrator(op: IndependentOperator, timesteps: &[Time]) -> Depletion {
    Depletion::with(Integrator::Cf4, op, timesteps)
}

/// `openmc.deplete.CELIIntegrator(operator, timesteps)`.
#[must_use]
#[allow(non_snake_case)]
pub fn CELIIntegrator(op: IndependentOperator, timesteps: &[Time]) -> Depletion {
    Depletion::with(Integrator::CeLi, op, timesteps)
}

/// `openmc.deplete.EPCRK4Integrator(operator, timesteps)`.
#[must_use]
#[allow(non_snake_case)]
pub fn EPCRK4Integrator(op: IndependentOperator, timesteps: &[Time]) -> Depletion {
    Depletion::with(Integrator::EpcRk4, op, timesteps)
}

/// `openmc.deplete.LEQIIntegrator(operator, timesteps)`.
#[must_use]
#[allow(non_snake_case)]
pub fn LEQIIntegrator(op: IndependentOperator, timesteps: &[Time]) -> Depletion {
    Depletion::with(Integrator::LeQi, op, timesteps)
}

/// `openmc.deplete.SICELIIntegrator(operator, timesteps)`.
#[must_use]
#[allow(non_snake_case)]
pub fn SICELIIntegrator(op: IndependentOperator, timesteps: &[Time]) -> Depletion {
    Depletion::with(Integrator::SiCeLi, op, timesteps)
}

/// `openmc.deplete.SILEQIIntegrator(operator, timesteps)`.
#[must_use]
#[allow(non_snake_case)]
pub fn SILEQIIntegrator(op: IndependentOperator, timesteps: &[Time]) -> Depletion {
    Depletion::with(Integrator::SiLeQi, op, timesteps)
}

/// One saved step.
#[derive(Debug, Clone)]
pub struct StepResult {
    /// Time from the start \[s\].
    pub time: f64,
    /// Atoms per material, in [`Results::nuclides`] order.
    pub number: Vec<Vec<f64>>,
    /// Reaction rates per atom \[1/s\] per material.
    pub rates: Vec<ReactionRates>,
}

/// `openmc.deplete.Results`, in memory.
#[derive(Debug, Clone)]
pub struct Results {
    /// Material names.
    pub materials: Vec<String>,
    /// Nuclide names, in the order of every `number` vector.
    pub nuclides: Vec<String>,
    /// The steps, the initial one first.
    pub steps: Vec<StepResult>,
}

impl Results {
    fn place(&self, material: &str, nuclide: &str) -> Result<(usize, usize), String> {
        let m = self.materials.iter().position(|x| x == material);
        let n = self.nuclides.iter().position(|x| x == nuclide);
        match (m, n) {
            (Some(m), Some(n)) => Ok((m, n)),
            _ => Err(format!("no material {material} with nuclide {nuclide} in these results")),
        }
    }

    /// `get_atoms(mat, nuc)`: times \[s\] and atoms.
    ///
    /// # Errors
    /// An unknown material or nuclide.
    pub fn get_atoms(&self, material: &str, nuclide: &str) -> Result<(Vec<f64>, Vec<f64>), String> {
        let (m, n) = self.place(material, nuclide)?;
        Ok((self.steps.iter().map(|s| s.time).collect(), self.steps.iter().map(|s| s.number[m][n]).collect()))
    }

    /// The `(n,gamma)`, fission and `(n,2n)` rates per atom \[1/s\] at each step.
    ///
    /// # Errors
    /// An unknown material or nuclide.
    pub fn get_rates_per_atom(&self, material: &str, nuclide: &str) -> Result<Vec<MicroRate>, String> {
        let (m, _) = self.place(material, nuclide)?;
        Ok(self.steps.iter().map(|s| s.rates[m].rate_for(nuclide)).collect())
    }
}
