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
use crate::deck::tapes::{PendfMeta, TapeUnits};
use crate::endf::tape::Tape;
use crate::heatr::HeatrIzapCarry;
use crate::reconr::ReconrResult;
use crate::NjoyError;

/// The unit the evaluation is put on.
const ENDF_UNIT: i32 = 20;
/// RECONR's output unit.
const RECONR_UNIT: i32 = 21;

/// Run a piece of a deck and insist every module ran.
fn run(deck: &str, units: TapeUnits, carry: HeatrIzapCarry) -> Result<TapeUnits, NjoyError> {
    let options = DeckOptions { heatr_izap_carry: carry, ..DeckOptions::default() };
    let done = run_deck_on(deck, &options, units, DeckTrace::default())?;
    if let Some((module, why)) = done.blocked {
        return Err(NjoyError::InvalidInput(format!("{module} did not run: {why}")));
    }
    Ok(done.units)
}

/// The units RECONR's deck module leaves: the evaluation, and the 0 K PENDF
/// of `reconr` (written through ENDF text, as on a coded unit). Built from
/// the caller's [`ReconrResult`], so a reconstruction made or cached
/// elsewhere goes through the same stages.
fn reconr_units(endf: &Tape, mat: i32, tolerance: f64, reconr: &ReconrResult) -> Result<TapeUnits, NjoyError> {
    let mut units = TapeUnits::default();
    units.put_input(ENDF_UNIT, endf.clone());
    let tape = crate::deck::pendf::reconr_tape(endf, mat, reconr, "pendf", &[], tolerance, 0.0, RECONR_UNIT)?;
    let meta = PendfMeta { blocks: vec![(reconr.temperature_k, reconr.clone())], ..PendfMeta::default() };
    units.store(RECONR_UNIT, tape, Some((mat, reconr.clone())))?;
    units.set_meta(RECONR_UNIT, meta);
    Ok(units)
}

/// BROADR, HEATR and GASPR at `t_k` on `reconr`, then what ACER would read.
pub(super) fn at_temperature(
    endf: &Tape,
    mat: i32,
    reconr: &ReconrResult,
    reconr_tolerance: f64,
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
    let units = reconr_units(endf, mat, reconr_tolerance, reconr)?;
    let mut units = run(&deck, units, settings.heatr_izap_carry)?;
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
        purr_first_temperature: None,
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
