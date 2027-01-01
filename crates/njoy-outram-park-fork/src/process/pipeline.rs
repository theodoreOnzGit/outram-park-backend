// SPDX-License-Identifier: AGPL-3.0-only
//! The typed route's stages: **the deck driver's own modules**, run on
//! in-memory tape units (gh:#2250), so a fix to one route is a fix to both.
//!
//! The decks written here are OpenMC 0.16.0's `make_ace`
//! (`reconr → broadr → heatr → gaspr → purr → acer`). PURR and ACER are not
//! run as cards: [`neutron_inputs`] computes their tables and the table's
//! inputs from the PENDF unit, exactly as the deck's ACER does.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;

use super::CrossSectionSettings;
use crate::deck::run::{neutron_inputs, run_deck_on, DeckOptions, DeckTrace, NeutronInputs, NeutronRequest};
use crate::deck::tapes::TapeUnits;
use crate::endf::tape::Tape;
use crate::heatr::HeatrIzapCarry;
use crate::reconr::ReconrResult;
use crate::NjoyError;

/// The unit the evaluation is put on.
const ENDF_UNIT: i32 = 20;
/// RECONR's output unit.
const RECONR_UNIT: i32 = 21;

/// What RECONR leaves: its tape units and what it saw.
#[derive(Debug, Clone)]
pub(super) struct Reconstructed {
    units: TapeUnits,
    trace: DeckTrace,
}

/// Run a piece of a deck and insist every module ran.
fn run(deck: &str, units: TapeUnits, trace: DeckTrace, carry: HeatrIzapCarry) -> Result<(TapeUnits, DeckTrace), NjoyError> {
    let options = DeckOptions { heatr_izap_carry: carry, ..DeckOptions::default() };
    let trace_in = trace.clone();
    let done = run_deck_on(deck, &options, units, trace)?;
    if let Some((module, why)) = done.blocked {
        return Err(NjoyError::InvalidInput(format!("{module} did not run: {why}")));
    }
    Ok((done.units, done.trace.unwrap_or(trace_in)))
}

/// RECONR on the evaluation, material `mat`.
pub(super) fn reconstruct(endf: &Tape, mat: i32, tolerance: f64) -> Result<Reconstructed, NjoyError> {
    let mut units = TapeUnits::default();
    units.put_input(ENDF_UNIT, endf.clone());
    let deck = format!("reconr\n{ENDF_UNIT} {RECONR_UNIT}\n'pendf'/\n{mat} 0/\n{tolerance}/\n0/\nstop\n");
    let (units, trace) = run(&deck, units, DeckTrace::default(), HeatrIzapCarry::Clean)?;
    Ok(Reconstructed { units, trace })
}

impl Reconstructed {
    /// RECONR's pointwise result for `mat`.
    pub(super) fn pointwise(&mut self, mat: i32) -> Result<ReconrResult, NjoyError> {
        match self.units.get(RECONR_UNIT)?.pointwise.as_ref() {
            Some((m, r)) if *m == mat => Ok(r.clone()),
            _ => Err(NjoyError::InvalidInput(format!("RECONR left no pointwise result for material {mat}"))),
        }
    }

    /// BROADR, HEATR and GASPR at `t_k`, then what ACER would read.
    pub(super) fn at_temperature(
        &self,
        endf: &Tape,
        mat: i32,
        t_k: f64,
        settings: &CrossSectionSettings,
    ) -> Result<(NeutronInputs, NeutronRequest), NjoyError> {
        let mut deck = String::new();
        let mut pendf = RECONR_UNIT;
        if t_k > 0.0 {
            let tol = settings.broadr_tolerance;
            deck.push_str(&format!("broadr\n{ENDF_UNIT} {pendf} 22\n{mat} 1 0 0 0. /\n{tol}/\n{t_k}\n0/\n"));
            pendf = 22;
        }
        if settings.heatr {
            let ed = settings.displacement_energy.unwrap_or(0.0);
            let (npk, partials) = match (settings.heatr_partials, settings.displacement_energy) {
                (true, _) => (4, "302 318 402 444 /\n"),
                (false, Some(_)) => (1, "444 /\n"),
                (false, None) => (0, ""),
            };
            // The local-photon run's output is not read again; it is here only
            // when its `izap` is to reach the second run, as in NJOY2016.80.
            if settings.heatr_izap_carry == HeatrIzapCarry::Njoy201680Bug {
                deck.push_str(&format!("heatr\n{ENDF_UNIT} {pendf} 23 /\n{mat} {npk} 0 0 1 0 {ed}/\n{partials}"));
            }
            deck.push_str(&format!("heatr\n{ENDF_UNIT} {pendf} 24 /\n{mat} {npk} 0 0 0 0 {ed}/\n{partials}"));
            pendf = 24;
        }
        if settings.gaspr {
            deck.push_str(&format!("gaspr\n{ENDF_UNIT} {pendf} 25 /\n"));
            pendf = 25;
        }
        deck.push_str("stop\n");
        let (mut units, _) = run(&deck, self.units.clone(), self.trace.clone(), settings.heatr_izap_carry)?;
        let purr = match settings.purr {
            Some(p) if t_k > 0.0 => Some((p.bands, p.ladders, p.samples, 0)),
            _ => None,
        };
        let request = NeutronRequest {
            matd: mat,
            tempd: t_k,
            suffix: settings.ace_suffix,
            suff: f64::from(settings.ace_suffix) / 100.0,
            izaopt: 0,
            newfor: 1,
            iopp: true,
            ismooth: true,
            pendf_binary: false,
            endf_binary: false,
            purr,
            displacement_energy: settings.displacement_energy,
            photon_matrix: None,
        };
        let unit = units.get(pendf)?;
        let mut inputs = neutron_inputs(endf, unit, &request)?;
        // With the plain card the table carries no MT=444, whatever `ed` put
        // on HEATR's tape for `damage_energy`.
        if !settings.heatr_partials {
            inputs.modules.mt444 = None;
        }
        Ok((inputs, request))
    }
}
