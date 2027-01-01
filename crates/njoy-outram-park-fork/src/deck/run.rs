// Translated from NJOY2016.80 `src/main.f90` (the module loop) and the unit
// handling at the top of each module (`moder`, `reconr`, `broadr`, `heatr`).
// NJOY2016 is under a modified BSD 3-Clause (LANL/DOE) licence, GPL-compatible;
// this derivative file is distributed under AGPL-3.0-only. This is a modified,
// non-LANL version, not endorsed by LANL/DOE. See crate root LICENSE.njoy + NOTICE.

//! The deck driver: `program njoy`'s module loop, and the modules it can run.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
#[cfg(feature = "std")]
use std::path::PathBuf;

use crate::broadr::broadn::BroadnTolerances;
use crate::broadr::joint::{broadr_joint_pairs, lrf7_pair_mts};
use crate::deck::cards::CardReader;
use crate::acer::AceDeck;
use crate::deck::modules::{
    read_acer, read_broadr, read_gaspr, read_groupr, read_heatr, read_moder, read_purr, read_reconr, read_thermr,
    read_unresr, read_viewr, AcerCards, BroadrCards, ModerCards, PurrCards, ReconrCards, UnresrCards,
};
use crate::deck::tapes::{PendfMeta, TapeUnits, Unit};
use crate::endf::tape::{Section, Tape};
use crate::heatr::{pendf_for_heatr, HeatrInput};
use crate::moder::{select_materials, MaterialSelection};
use crate::reconr::{ReconrConfig, ReconrResult};
use crate::NjoyError;

/// How to run a deck.
#[derive(Debug, Clone, Default)]
pub struct DeckOptions {
    /// Directory holding `tape<n>` input files (e.g. `tape20`) and receiving
    /// the coded output units. `None`: memory only.
    #[cfg(feature = "std")]
    pub workdir: Option<PathBuf>,
    /// Read the cards of every module but run none (checks the card stream).
    pub parse_only: bool,
    /// The date `dater` (`util.f90:72-94`) returns for this run, as its eight
    /// characters `mm/dd/yy`. `None`: the clock's date at each call, as upstream
    /// (ACER and DTFR call `dater` when they write). A comparison against an
    /// NJOY2016 run gives NJOY's date here, so a run that crosses midnight
    /// stamps both sides alike (gh:#1549).
    pub run_date: Option<String>,
    /// Whether a second `heatr` block inherits the first's `izap`, as
    /// NJOY2016.80 does ([`crate::heatr::HeatrIzapCarry`]). Off by default.
    pub heatr_izap_carry: crate::heatr::HeatrIzapCarry,
}

/// What a deck run produced.
#[derive(Debug)]
pub struct DeckRun {
    /// The tape units at the end of the run.
    pub units: TapeUnits,
    /// Modules run (or, with `parse_only`, parsed), in order.
    pub modules: Vec<String>,
    /// The first module that could not run, with the reason, if the run
    /// stopped there. Its cards were read; the rest of the deck was not.
    pub blocked: Option<(String, String)>,
    /// HEATR listings, in the order run.
    pub listing: String,
    /// What a module did not do that its NJOY counterpart does (a tape section
    /// not written, a file not produced), in the order met.
    pub notes: Vec<String>,
    /// What ACER `iopt = 1` assembled its table from, kept for
    /// [`crate::process::NuclearCrossSections::from_deck`].
    pub(crate) neutron: Option<alloc::sync::Arc<NeutronAce>>,
    /// What RECONR, BROADR and GASPR did, for a caller continuing the run.
    pub(crate) trace: Option<DeckTrace>,
}

/// What RECONR, BROADR and ACER saw in one neutron deck run.
#[derive(Debug, Clone, Default)]
pub(crate) struct DeckTrace {
    /// RECONR's tolerance.
    pub(crate) reconr_tolerance: Option<f64>,
    /// BROADR's thinning tolerance.
    pub(crate) broadr_tolerance: Option<f64>,
    /// RECONR's 0 K pointwise result (its elastic is what DBRC reads).
    pub(crate) reconr_0k: Option<alloc::sync::Arc<ReconrResult>>,
    /// Whether the last HEATR asked for partial kermas.
    pub(crate) heatr_partials: bool,
    /// Whether GASPR ran.
    pub(crate) gaspr: bool,
}

/// Everything ACER `iopt = 1` assembled one neutron table from.
#[derive(Debug, Clone)]
pub(crate) struct NeutronAce {
    /// The evaluation on ACER's ENDF unit.
    pub(crate) endf: alloc::sync::Arc<Tape>,
    /// The request ACER made.
    pub(crate) request: NeutronRequest,
    /// The PENDF block and the modules' results.
    pub(crate) inputs: NeutronInputs,
    /// The card text and date written into the table.
    pub(crate) comment: String,
    /// `dater`'s string for the table.
    pub(crate) date: String,
    /// What the deck's other modules saw.
    pub(crate) trace: DeckTrace,
}

/// ACER's neutron card values, which with the PENDF decide the table.
#[derive(Debug, Clone)]
pub(crate) struct NeutronRequest {
    pub(crate) matd: i32,
    pub(crate) tempd: f64,
    pub(crate) suffix: u32,
    pub(crate) suff: f64,
    pub(crate) izaopt: i32,
    pub(crate) newfor: i32,
    pub(crate) iopp: bool,
    pub(crate) ismooth: bool,
    /// `npend < 0`.
    pub(crate) pendf_binary: bool,
    /// `nendf < 0`.
    pub(crate) endf_binary: bool,
    /// PURR's `(nbin, nladr, samples, nunx)`, when the chain ran it.
    pub(crate) purr: Option<(usize, usize, usize, usize)>,
    /// HEATR's card-2 `ed`, when damage energy was asked for.
    pub(crate) displacement_energy: Option<f64>,
    /// `gamout`'s photon matrix from ACER's `ngend`.
    pub(crate) photon_matrix: Option<Vec<f64>>,
}

/// What [`neutron_inputs`] reads off a PENDF unit.
#[derive(Debug, Clone)]
pub(crate) struct NeutronInputs {
    /// The block ACER reads, through ENDF text when the unit is coded.
    pub(crate) pendf: ReconrResult,
    /// PURR's tables, HEATR's kermas and GASPR's pairs.
    pub(crate) modules: crate::acer::DeckModules,
    /// `is` (LISO) from `first`, for `NXS(9)` and `izaopt`.
    pub(crate) isomer: i32,
}

impl NeutronInputs {
    /// ACER's table from these inputs ([`crate::acer::assemble`] plus what
    /// `acelod` takes from `first`).
    pub(crate) fn table(&self, endf: &Tape, q: &NeutronRequest) -> Result<crate::acer::AceTable, NjoyError> {
        let kt_mev = crate::common::phys::ace_kt_mev(q.tempd);
        let mut table = crate::acer::assemble(endf, q.matd, &self.pendf, kt_mev, q.suffix, &self.modules)?;
        apply_acelod_isomer(&mut table, self.isomer, q.suff, q.izaopt);
        Ok(table)
    }
}

/// The part of ACER `iopt = 1` between reading its cards and writing the
/// table: pick the PENDF block at `tempd` and gather what HEATR, PURR and
/// GASPR left for it. The deck driver and
/// [`crate::process::cross_sections`] both go through here (gh:#2250).
pub(crate) fn neutron_inputs(endf: &Tape, pend: &Unit, q: &NeutronRequest) -> Result<NeutronInputs, NjoyError> {
    // `first`: the temperature block within `ttol = 1` K of `tempd`.
    let Some((_, res)) = pend.meta.blocks.iter().find(|(t, _)| (t - q.tempd).abs() < 1.0) else {
        return Err(NjoyError::InvalidInput("acer: desired temperature not found.".into()));
    };
    let mut deck = AceDeck::default();
    if !pend.meta.heatr {
        deck = deck.without_heatr();
    }
    deck = deck
        .with_heatr_partials(pend.meta.heatr_partials)
        .with_purr_binary(pend.meta.purr_binary)
        .with_heatr_binary(pend.meta.heatr_binary)
        .with_newfor(q.newfor)
        .with_iopp(q.iopp)
        .with_ismooth(q.ismooth)
        .with_pendf_binary(q.pendf_binary)
        .with_endf_binary(q.endf_binary)
        .with_displacement_energy(q.displacement_energy);
    // rows[0] is the HEAD, rows[1] the TAB1 record (NR, NP), then the
    // interpolation table (three pairs a row), then the points.
    let tab1_pairs = |mt: i32| -> Option<Vec<(f64, f64)>> {
        let sec = pend.tape.section(q.matd, 3, mt)?;
        let nr = sec.rows.get(1).map_or(0, |r| r[4] as usize);
        let np = sec.rows.get(1).map_or(0, |r| r[5] as usize);
        let start = 2 + nr.div_ceil(3);
        let mut pairs = Vec::with_capacity(np);
        'rows: for r in sec.rows.iter().skip(start) {
            for k in 0..3 {
                if pairs.len() == np {
                    break 'rows;
                }
                pairs.push((r[2 * k], r[2 * k + 1]));
            }
        }
        (pairs.len() == np).then_some(pairs)
    };
    // GASPR's MT=203-207 are reactions of the table (`unionx`).
    let gas: Vec<(i32, Vec<(f64, f64)>)> = (203..=207).filter_map(|mt| tab1_pairs(mt).map(|p| (mt, p))).collect();
    if !gas.is_empty() {
        deck = deck.with_gas_pairs(gas);
    }
    if pend.meta.heatr {
        if let Some(pairs) = tab1_pairs(301) {
            deck = deck.with_esz_kerma_pairs(pairs);
        }
        // MT=444 (damage energy) is a stored reaction in ACER (`unionx`,
        // `acefc.f90:1767`); 443 is skipped.
        if let Some(pairs) = tab1_pairs(444) {
            deck = deck.with_mt444_pairs(pairs);
        }
    }
    if let Some((nbin, nladr, samples, nunx)) = q.purr {
        deck = deck.with_purr(nbin, nladr, samples).with_purr_nunx(nunx).with_temperature(q.tempd);
    }
    deck = deck.with_photon_matrix(q.photon_matrix.clone());
    // ACER reads its cross sections from a PENDF tape: text when coded.
    let block = |r: &ReconrResult| if q.pendf_binary { r.clone() } else { r.through_pendf_text() };
    let pendf = block(res);
    let kt_mev = crate::common::phys::ace_kt_mev(q.tempd);
    let mut modules = crate::acer::deck_modules(endf, q.matd, &pendf, kt_mev, &deck)?;
    // GPD's MF=3 may come from another block of the tape (`gamsum`).
    modules.gamsum_pendf = gamsum_block(&pend.meta, &pend.tape, q.matd, q.tempd).map(|other| {
        // The text rounding follows the unit's sign, as for the block itself.
        if q.pendf_binary { other } else { other.through_pendf_text() }
    });
    Ok(NeutronInputs { pendf, modules, isomer: liso(endf, &pend.tape, q.matd) })
}

/// Run an NJOY input deck: `program njoy` (`main.f90`).
///
/// Reads module names until `stop`; a module name of `--` is a comment card.
/// Each module's cards are read by its reader in [`crate::deck::modules`] and
/// the module is run on the tape units. A module this crate has no tape-level
/// driver for ([`NjoyError::NotPorted`]) stops the run **with its cards read**
/// and is reported in [`DeckRun::blocked`]; any other failure is an `Err`.
///
/// # Errors
/// A malformed card, an unknown module name (`illegal module name`), a tape
/// unit error, or a module's own failure.
pub fn run_deck(text: &str, opts: &DeckOptions) -> Result<DeckRun, NjoyError> {
    #[cfg(feature = "std")]
    let mut units = TapeUnits::new(opts.workdir.clone());
    // No work directory without `std`: memory only, as `new(None)`.
    #[cfg(not(feature = "std"))]
    let mut units = TapeUnits::default();
    if let Some(d) = &opts.run_date {
        units.set_run_date(d)?;
    }
    run_deck_on(text, opts, units, DeckTrace::default())
}

/// [`run_deck`] on units that already hold tapes, continuing `trace`.
pub(crate) fn run_deck_on(
    text: &str,
    opts: &DeckOptions,
    mut units: TapeUnits,
    mut trace: DeckTrace,
) -> Result<DeckRun, NjoyError> {
    let mut r = CardReader::new(text);
    let mut neutron = None;
    let mut modules = Vec::new();
    let mut listing = String::new();
    let mut notes: Vec<String> = Vec::new();
    let mut blocked = None;
    // VIEWR's module variables live as long as the process (`drawh` remembers its last line width).
    let mut viewr_state = crate::viewr::ViewrState::default();
    // As do HEATR's: the second `heatr` block starts from the first's.
    let mut heatr_carry = crate::heatr::HeatrCarry::default();
    loop {
        let name = r.read_string(6)?;
        if name == "stop" {
            break;
        }
        if name == "--" {
            continue;
        }
        let outcome = match name.as_str() {
            "moder" => {
                let c = read_moder(&mut r)?;
                if opts.parse_only { Ok(()) } else { run_moder(&c, &mut units) }
            }
            "reconr" => {
                let c = read_reconr(&mut r)?;
                if opts.parse_only {
                    Ok(())
                } else {
                    let run = run_reconr(&c, &mut units);
                    trace.reconr_tolerance = c.materials.first().map(|m| m.err);
                    trace.reconr_0k = units.get(c.npend).ok().and_then(|u| u.pointwise.as_ref()).map(|(_, r)| alloc::sync::Arc::new(r.clone()));
                    run
                }
            }
            "broadr" => {
                let c = read_broadr(&mut r)?;
                trace.broadr_tolerance = c.materials.first().map(|m| m.errthn);
                if opts.parse_only { Ok(()) } else { run_broadr(&c, &mut units) }
            }
            "heatr" => {
                let c = read_heatr(&mut r)?;
                if opts.heatr_izap_carry == crate::heatr::HeatrIzapCarry::Clean {
                    heatr_carry = crate::heatr::HeatrCarry::default();
                }
                trace.heatr_partials = !c.partial_kermas.is_empty();
                if opts.parse_only { Ok(()) } else { run_heatr(&c, &mut units, &mut listing, &mut heatr_carry) }
            }
            "thermr" => {
                let c = read_thermr(&mut r)?;
                if opts.parse_only { Ok(()) } else { crate::deck::thermr::run_thermr(&c, &mut units) }
            }
            "groupr" => {
                let job = read_groupr(&mut r)?;
                if opts.parse_only { Ok(()) } else { crate::deck::groupr::run_groupr(&job, &mut units, &mut notes) }
            }
            "gaspr" => {
                let c = read_gaspr(&mut r)?;
                trace.gaspr = true;
                if opts.parse_only { Ok(()) } else { run_gaspr(c, &mut units) }
            }
            "unresr" => {
                let c = read_unresr(&mut r)?;
                if opts.parse_only { Ok(()) } else { run_unresr(&c, &mut units, &mut notes) }
            }
            "purr" => {
                let c = read_purr(&mut r)?;
                if opts.parse_only { Ok(()) } else { run_purr(&c, &mut units, &mut notes) }
            }
            "acer" => {
                let c = read_acer(&mut r)?;
                if opts.parse_only {
                    Ok(())
                } else {
                    run_acer(&c, &mut units, &mut notes, &trace).map(|captured| neutron = captured.or(neutron.take()))
                }
            }
            "leapr" => {
                let c = crate::deck::leapr::read_leapr(&mut r)?;
                if opts.parse_only { Ok(()) } else { crate::deck::leapr::run_leapr(&c, &mut units) }
            }
            "viewr" => {
                let c = read_viewr(&mut r)?;
                if opts.parse_only { Ok(()) } else { run_viewr(c, &mut units, &mut viewr_state) }
            }
            "errorr" => crate::deck::errorr::run_errorr(&mut r, &mut units, opts.parse_only),
            "covr" => crate::deck::covr::run_covr(&mut r, &mut units, opts.parse_only),
            "wimsr" => {
                let c = crate::deck::wimsr::read_wimsr(&mut r)?;
                if opts.parse_only { Ok(()) } else { crate::deck::wimsr::run_wimsr(&c, &mut units) }
            }
            "ccccr" => {
                let c = crate::deck::ccccr::read_ccccr(&mut r)?;
                if opts.parse_only { Ok(()) } else { crate::deck::ccccr::run_ccccr_deck(&c, &mut units, &mut notes) }
            }
            "plotr" => crate::deck::plotr::run_plotr(&mut r, &mut units, opts.parse_only),
            "gaminr" => {
                let c = crate::deck::gaminr::read_gaminr(&mut r)?;
                if opts.parse_only { Ok(()) } else { crate::deck::gaminr::run_gaminr(&c, &mut units) }
            }
            "dtfr" => {
                let c = crate::dtfr::deck::read_dtfr(&mut r)?;
                if opts.parse_only { Ok(()) } else { crate::dtfr::deck::run_dtfr(&c, &mut units) }
            }
            "matxsr" => {
                let c = crate::matxsr::read_matxsr(&mut r)?;
                if opts.parse_only { Ok(()) } else { crate::matxsr::run_matxsr_deck(&c, &mut units) }
            }
            "powr" => crate::deck::powr::run_powr_deck(&mut r, &mut units, opts.parse_only),
            "resxsr" | "mixr" => {
                // The card readers of these modules are a later part of gh:#1369.
                blocked = Some((name.clone(), "card reader not yet translated".to_string()));
                break;
            }
            other => return Err(NjoyError::InvalidInput(format!("njoy: illegal module name---{other}"))),
        };
        modules.push(name.clone());
        if let Err(e) = outcome {
            if matches!(e, NjoyError::NotPorted(_)) {
                blocked = Some((name, e.to_string()));
                if !opts.parse_only {
                    break;
                }
            } else {
                return Err(e);
            }
        }
    }
    #[cfg(feature = "std")]
    if opts.workdir.is_some() && !opts.parse_only {
        units.write_coded_files()?;
    }
    Ok(DeckRun { units, modules, blocked, listing, notes, neutron, trace: Some(trace) })
}

/// VIEWR (`viewr.f90`): the plot-command text on unit `infile` becomes the
/// PostScript file on unit `nps` ([`crate::viewr`]).
fn run_viewr(c: [i32; 2], units: &mut TapeUnits, state: &mut crate::viewr::ViewrState) -> Result<(), NjoyError> {
    let [infile, nps] = c;
    let plot = units
        .text_or_file(infile)
        .ok_or_else(|| NjoyError::InvalidInput(format!("viewr: unit {infile} holds no plot-command file")))?;
    let ps = state.viewr(&plot)?;
    units.put_text(nps, ps);
    Ok(())
}

/// MODER (`moder.f90`): mode change or material selection.
fn run_moder(c: &ModerCards, units: &mut TapeUnits) -> Result<(), NjoyError> {
    match c {
        ModerCards::Convert { nin, nout } => {
            // A GENDF unit is kept as text (`deck::groupr`); converting it is a copy.
            if let Some(t) = units.text(*nin).map(str::to_string) {
                // binary to binary keeps the full-precision GENDF records (gh:#1369)
                match units.binary_gendf(*nin).filter(|_| *nout < 0) {
                    Some(g) => units.put_gendf(*nout, t, g),
                    None => units.put_text(*nout, t),
                }
                return Ok(());
            }
            units.openz(*nout, 1)?;
            if nin.abs() >= 20 {
                units.openz(*nin, 0)?;
            }
            let mut u = units.get(*nin)?.clone();
            u.tape.clear_copied_closers();
            units.store(*nout, u.tape, u.pointwise)?;
            units.set_meta(*nout, u.meta);
            Ok(())
        }
        ModerCards::Select { nout, nin_flag, tpid, picks } if nin_flag.abs() == 2 && picks.iter().all(|(n, _)| units.text(*n).is_some()) => {
            // GENDF units are kept as text here (`deck::groupr`); `nin = 2` copies each
            // material's records as read (`moder.f90:289-330`, labels 700-750).
            let texts: Vec<(&str, i32)> = picks.iter().map(|&(n, m)| (units.text(n).unwrap_or(""), m)).collect();
            let out = select_gendf_text(tpid, &texts);
            units.put_text(*nout, out);
            Ok(())
        }
        ModerCards::Select { nout, tpid, picks, .. } => {
            units.openz(*nout, 1)?;
            let mut order: Vec<i32> = Vec::new();
            let mut inputs: Vec<Tape> = Vec::new();
            let mut sels = Vec::new();
            for &(nin, matd) in picks {
                let idx = match order.iter().position(|&n| n == nin) {
                    Some(i) => i,
                    None => {
                        units.openz(nin, 0)?;
                        inputs.push(units.get(nin)?.tape.clone());
                        order.push(nin);
                        order.len() - 1
                    }
                };
                sels.push(MaterialSelection { tape_index: idx, mat: matd });
            }
            let out = select_materials(&inputs, tpid, &sels)?;
            units.store(*nout, out, None)
        }
    }
}

/// MODER's selection loop on text GENDF tapes (`nin = 2`, `moder.f90:110-205`,
/// `:289-330`): the tape label (`tpidio`, the card-2 text with `MAT = 1`), then for
/// each `(text, matd)` pick, in deck order, the material's records from its first
/// MF=1/MT=451 head through its MEND, every temperature of it (label 740 goes on
/// while the next head is `matd` or a MEND), copied as read; then TEND. A `matd` not
/// on its tape is skipped, as upstream's "not found on gendf tape" message does.
fn select_gendf_text(tpid: &str, picks: &[(&str, i32)]) -> String {
    let mat_of = |l: &str| l.get(66..70).and_then(|s| s.trim().parse::<i32>().ok());
    let mut out = format!("{:<66}{:>4}{:>2}{:>3}{:>5}\n", tpid.get(..tpid.len().min(66)).unwrap_or(tpid), 1, 0, 0, 0);
    for &(text, matd) in picks {
        let lines: Vec<&str> = text.lines().collect();
        let Some(start) = lines.iter().position(|l| mat_of(l) == Some(matd)) else { continue };
        for l in &lines[start..] {
            match mat_of(l) {
                Some(m) if m == matd || m == 0 => {
                    out.push_str(l);
                    out.push('\n');
                }
                _ => break,
            }
        }
    }
    out.push_str(&format!("{:>66}{:>4}{:>2}{:>3}{:>5}\n", "", -1, 0, 0, 0));
    out
}

/// RECONR (`reconr.f90`): one pointwise PENDF per material.
fn run_reconr(c: &ReconrCards, units: &mut TapeUnits) -> Result<(), NjoyError> {
    units.openz(c.nendf, 0)?;
    units.openz(c.npend, 1)?;
    let endf = units.get(c.nendf)?.tape.clone();
    // A photo-atomic evaluation (MF=23) takes `anlyzd`'s `igam` path
    // ([`crate::deck::pendf_photon`], gh:#1369 decks 03 and 30).
    let photo: Vec<bool> = c.materials.iter().map(|m| crate::deck::pendf_photon::is_photoatomic(&endf, m.mat)).collect();
    if photo.iter().any(|&p| p) {
        if !photo.iter().all(|&p| p) {
            return Err(NjoyError::NotPorted("RECONR: photo-atomic and other materials in one run"));
        }
        if c.materials.iter().any(|m| !m.enode.is_empty()) {
            return Err(NjoyError::NotPorted("RECONR user grid energies enode (card 6)"));
        }
        let mats: Vec<(i32, Vec<String>, f64, f64)> = c.materials.iter().map(|m| (m.mat, m.cards.clone(), m.err, m.tempr)).collect();
        let tape = crate::deck::pendf_photon::photon_tape(&endf, &mats, &c.label, c.npend)?;
        return units.store(c.npend, tape, None);
    }
    let mut sections: Vec<Section> = Vec::new();
    let mut last: Option<(i32, ReconrResult)> = None;
    for m in &c.materials {
        // ruina: errmax/errint default from err; the port's RECONR has only `err`.
        let errmax = if m.errmax <= 0.0 { 10.0 * m.err } else { m.errmax }.max(m.err);
        let errint = if m.errint <= 0.0 { m.err / 20000.0 } else { m.errint };
        if !m.enode.is_empty() {
            return Err(NjoyError::NotPorted("RECONR user grid energies enode (card 6)"));
        }
        let res = crate::reconr::reconr_for_deck(&endf, &ReconrConfig { mat: m.mat, tolerance: m.err, temperature: m.tempr }, errmax, errint, c.npend)?;
        if c.materials.len() == 1 {
            let tape = crate::deck::pendf::reconr_tape(&endf, m.mat, &res, &c.label, &m.cards, m.err, m.tempr, c.npend)?;
            let meta = PendfMeta { blocks: vec![(res.temperature_k, res.clone())], ..PendfMeta::default() };
            units.store(c.npend, tape, Some((m.mat, res)))?;
            units.set_meta(c.npend, meta);
            return Ok(());
        }
        let tape = pendf_for_heatr(&endf, m.mat, &res);
        sections.extend(tape.sections().iter().cloned());
        last = Some((m.mat, res));
    }
    let pointwise = if c.materials.len() == 1 { last } else { None };
    units.store(c.npend, Tape::from_sections(c.label.clone(), sections), pointwise)
}

/// BROADR (`broadr.f90`), single final temperature from a RECONR pointwise tape.
///
/// **Mode matters** (`broadr.f90`'s tapes): with coded units BROADR reads and
/// writes ENDF text, so its input is rounded to 11 columns and its output is
/// too; with blocked-binary units both stay at full precision.
fn run_broadr(c: &BroadrCards, units: &mut TapeUnits) -> Result<(), NjoyError> {
    if (c.nin < 0 && c.nout > 0) || (c.nin > 0 && c.nout < 0) {
        return Err(NjoyError::InvalidInput("broadr: nin and nout must be same mode.".into()));
    }
    units.openz(c.nin, 0)?;
    units.openz(c.nendf, 0)?;
    units.openz(c.nout, 1)?;
    let input = units.get(c.nin)?.clone();
    if c.materials.len() != 1 {
        return Err(NjoyError::NotPorted("BROADR with more than one material in one run"));
    }
    for m in &c.materials {
        if m.istart != 0 {
            return Err(NjoyError::NotPorted("BROADR restart (card 2 istart = 1)"));
        }
        // `temp1` (card 2): BROADR takes the block of `mat1` at `temp1`, within
        // `1 + temp1/1000` K (`broadr.f90:334-412`), and broadens it by
        // `tempef = temp - temp1` (`:605-610`). Upstream test 60: RECONR wrote
        // the evaluation's 293.6 K and the card says `temp1 = 293.6`.
        let tape_temp = input
            .tape
            .section(m.mat, 1, 451)
            .and_then(|s| {
                let thead = match crate::moder::layout::iverf_from_mf1(&s.rows) {
                    4 => 1,
                    5 => 2,
                    _ => 3,
                };
                s.rows.get(thead).map(|r| r[0])
            })
            .unwrap_or(0.0);
        // Only for a non-zero `temp1`: the default 0 keeps this driver's
        // earlier behaviour (broaden from the input result's own temperature).
        if m.temp1 != 0.0 && (tape_temp - m.temp1).abs() > 1.0 + m.temp1 / 1000.0 {
            return Err(NjoyError::InvalidInput("broadr: desired mat and temp not on tape".into()));
        }
        let Some((mat, res)) = &input.pointwise else {
            return Err(NjoyError::NotPorted(
                "BROADR on a PENDF tape not made by RECONR in this run (no PENDF reader into pointwise form)",
            ));
        };
        if *mat != m.mat {
            return Err(NjoyError::InvalidInput(format!("broadr: material {} not on the input tape (has {mat})", m.mat)));
        }
        let text_mode = c.nin > 0;
        let mut src = if text_mode { res.through_pendf_text() } else { res.clone() };
        // `tempin = temp1` (`broadr.f90:605`).
        if m.temp1 != 0.0 {
            src.temperature_k = m.temp1;
        }
        // `nppmt`: the LRF=7 particle-pair MTs, from the ENDF tape on `nendf`
        // (`broadr.f90:292-330`), forced into the broadened set (gh:#618).
        let nppmt = lrf7_pair_mts(&units.get(c.nendf)?.tape, m.mat);
        // BROADR's `awr` is the HEAD of the PENDF's second MF=3 section
        // (MT=2), not MF=1's (`broadr.f90:439-444`): `recout` writes the first
        // evaluation section's there, and O-18's differs from MF=1's in the
        // 6th figure (gh:#2249). The tables keep MF=1's afterwards.
        let mf1_awr = src.material.awr;
        if let Some(head) = input.tape.section(m.mat, 3, 2).and_then(|s| s.rows.first()) {
            src.material.awr = head[1];
        }
        let mut all: Vec<Section> = Vec::new();
        let mut final_out = None;
        let mut meta = input.meta.clone();
        meta.blocks.clear();
        for &temp in &m.temps {
            // `broadr.f90:204-209`: a zero `errmax` is `10 errthn`, a zero
            // `errint` is `errthn / 20000`; `thnmx` goes to `broadr_joint`
            // (which `sigfig`s it and applies `eresh`, `emax` and the sign).
            let mut tol = BroadnTolerances::with_errthn(m.errthn);
            if m.errmax != 0.0 {
                tol.errmax = m.errmax;
            }
            if m.errint != 0.0 {
                tol.errint = m.errint;
            }
            // `tempef <= 0`: upstream only thins (`thinb`, `broadr.f90:1218-1222`).
            // ~~not ported (gh:#619); refused~~ Ported 2026-11-13 (gh:#619, deck 43):
            // `broadr::joint::broadr_joint_thinb`.
            let thin_only = temp - src.temperature_k <= 0.0;
            if thin_only && m.istrap != 0 {
                return Err(NjoyError::NotPorted("BROADR thinb with istrap (the bootstrap scratch tape of a thinned pass)"));
            }
            let joint = if thin_only {
                crate::broadr::joint::broadr_joint_thinb_pairs(&src, temp, &tol, m.thnmx, &nppmt)?
            } else {
                broadr_joint_pairs(&src, temp, &tol, m.thnmx, true, &nppmt)
            };
            let mut out = match joint {
                Some(b) if text_mode => b.through_pendf_text(),
                Some(b) => b,
                None => src.clone(),
            };
            out.material.awr = mf1_awr;
            let t = crate::deck::pendf::broadr_tape(&input.tape, m.mat, &out, temp)?;
            all.extend(t.sections().iter().cloned());
            // `istrap`: the next temperature broadens from this one
            // (`broadr.f90:1004-1011`); otherwise from the input's.
            if m.istrap != 0 {
                src = broadr_joint_pairs(&src, temp, &tol, m.thnmx, false, &nppmt).unwrap_or_else(|| out.clone());
            }
            meta.blocks.push((temp, out.clone()));
            final_out = Some(out);
        }
        let mut tape = Tape::from_sections(input.tape.tpid.clone(), all);
        tape.copy_raw_mf32_from(&input.tape);
        let copied = crate::deck::pendf::broadr_copied_closers(&tape, m.mat);
        tape.set_copied_closers(copied);
        units.store(c.nout, tape, final_out.map(|o| (m.mat, o)))?;
        units.set_meta(c.nout, meta);
        return Ok(());
    }
    Err(NjoyError::InvalidInput("broadr: no material card".into()))
}

/// HEATR (`heatr.f90`): kerma and damage onto the PENDF.
fn run_heatr(
    input: &HeatrInput,
    units: &mut TapeUnits,
    listing: &mut String,
    carry: &mut crate::heatr::HeatrCarry,
) -> Result<(), NjoyError> {
    let u = input.units;
    units.openz(u.nendf, 0)?;
    units.openz(u.nin, 0)?;
    units.openz(u.nout, 1)?;
    if (u.nin < 0 && u.nout > 0) || (u.nin > 0 && u.nout < 0) {
        return Err(NjoyError::InvalidInput("heatr: mode conversion not allowed between nin and nout.".into()));
    }
    let endf = units.get(u.nendf)?.tape.clone();
    let pendf = units.get(u.nin)?.clone();
    let out = match crate::heatr::heatr_continuing(&endf, &pendf.tape, input, carry) {
        Ok(out) => out,
        Err(e) => return Err(e),
    };
    listing.push_str(&out.listing);
    // `nplot != 0`: HEATR's `viewr` plot commands go on that unit
    // (`heatr.f90:157`, written by the plot block from `:6035`), which a later VIEWR reads (upstream test 24's
    // `viewr 26 36`, gh:#1369).
    if u.nplot != 0 {
        if let Some(p) = out.plot {
            units.put_text(u.nplot, p);
        }
    }
    // HEATR leaves the pointwise cross sections as they were; MF=3 additions
    // ride on the tape only. On a coded unit every closer is a copy and keeps
    // the running count (gh:#1369, upstream test 21).
    let mut tape = out.tape;
    if u.nout > 0 {
        let copied = crate::deck::pendf::heatr_copied_closers(&tape);
        tape.set_copied_closers(copied);
    }
    units.store(u.nout, tape, pendf.pointwise)?;
    let mut meta = pendf.meta;
    meta.heatr = true;
    meta.heatr_binary = u.nout < 0;
    meta.heatr_partials = [302, 318, 402].map(|mt| input.partial_kermas.contains(&mt));
    units.set_meta(u.nout, meta);
    Ok(())
}

/// GASPR (`gaspr.f90`): MT=203-207 onto the PENDF ([`crate::gaspr::gaspr_tape`]).
fn run_gaspr(c: [i32; 3], units: &mut TapeUnits) -> Result<(), NjoyError> {
    let [nendf, npend, noutp] = c;
    if npend * noutp < 0 {
        return Err(NjoyError::InvalidInput("gaspr: npend and noutp must both be binary or both be coded".into()));
    }
    units.openz(nendf, 0)?;
    units.openz(npend, 0)?;
    units.openz(noutp, 1)?;
    let endf = units.get(nendf)?.tape.clone();
    let pend = units.get(npend)?.clone();
    let mut tape = crate::gaspr::gaspr_tape(&endf, &pend.tape)?;
    // A coded GASPR output carries sequence number 1 on its TPID line (measured
    // on test 12 against NJOY2016.80: RECONR and BROADR write 0 there; a MODER
    // conversion rewrites it as 0 again, so a binary unit is unaffected).
    if noutp > 0 && tape.tpid.len() >= 75 && tape.tpid.is_char_boundary(tape.tpid.len() - 5) {
        let n = tape.tpid.len();
        tape.tpid.replace_range(n - 5..n, "    1");
    }
    units.store(noutp, tape, pend.pointwise)?;
    units.set_meta(noutp, pend.meta);
    Ok(())
}

/// Copy a PENDF unit to the output unit of a module whose tape writer is not
/// ported, recording what the module did in its [`PendfMeta`].
fn pass_through(nin: i32, nout: i32, units: &mut TapeUnits, edit: impl FnOnce(&mut PendfMeta)) -> Result<(), NjoyError> {
    if (nin < 0 && nout > 0) || (nin > 0 && nout < 0) {
        return Err(NjoyError::InvalidInput("mode conversion between nin and nout not allowed.".into()));
    }
    let u = units.get(nin)?.clone();
    units.store(nout, u.tape, u.pointwise)?;
    let mut meta = u.meta;
    edit(&mut meta);
    units.set_meta(nout, meta);
    Ok(())
}

/// UNRESR (`unresr.f90`). ~~**Cards read, tape passed through.** UNRESR's
/// self-shielded MF=2/MT=152 is not written onto the PENDF; ACER does not read
/// it.~~ **CORRECTED 2026-11-13 (gh:#1369 round 4):** each temperature's
/// MF=2/MT=152 is rewritten with UNRESR's table
/// ([`crate::unresr::tape::unresr_tape`]), which GROUPR's `stounr` reads for
/// `nsigz > 1`. Everything else on the tape passes through.
fn run_unresr(c: &UnresrCards, units: &mut TapeUnits, _notes: &mut Vec<String>) -> Result<(), NjoyError> {
    units.openz(c.nendf, 0)?;
    units.openz(c.nin, 0)?;
    units.openz(c.nout, 1)?;
    pass_through(c.nin, c.nout, units, |m| m.unresr = true)?;
    let endf = units.get(c.nendf)?.tape.clone();
    let mut u = units.get(c.nout)?.clone();
    for m in &c.materials {
        u.tape = crate::unresr::tape::unresr_tape(&endf, &u.tape, m.mat, &m.temps, &m.sigz)?;
    }
    units.store(c.nout, u.tape, u.pointwise)?;
    units.set_meta(c.nout, u.meta);
    Ok(())
}

/// PURR (`purr.f90`). The probability tables are made where ACER needs them
/// ([`build_deck`]), from the evaluation, with PURR's random sequence from its
/// start. ~~PURR's own MT=152/153 writer is not ported, so the tape carries no
/// MT=153.~~ **CORRECTED 2026-11-12 (gh:#1498):** for one temperature, one
/// `sigma_0` and no HEATR on the input, the tape gets PURR's MT=152 and MT=153
/// ([`crate::deck::pendf::purr_tape`]; unit 34 of upstream tests 35, 36 and
/// 38-42 is identical), on the `nunx` energies card 2 asks for (`purr.f90:283-292`;
/// ~~`nunx = 0` only~~ any `nunx` since 2026-11-12, test 63). ~~Other decks pass
/// the tape through, as before.~~ **EXTENDED 2026-11-13 (gh:#1369):** with HEATR
/// on the input too (one temperature: [`purr_tables_after_heatr`], test 21),
/// and for several temperatures or sigma-zeros
/// ([`crate::purr::tables::multi`], [`crate::deck::pendf::purr_tape_multi`],
/// with `rdheat`'s heating per temperature: tests 10 and 19). A coded output
/// unit keeps PURR's running sequence numbers
/// ([`crate::deck::pendf::purr_copied_closers`]). Only a material whose
/// PENDF has fewer blocks than temperatures, or no unresolved range, still
/// passes the tape through with a note.
fn run_purr(c: &PurrCards, units: &mut TapeUnits, notes: &mut Vec<String>) -> Result<(), NjoyError> {
    units.openz(c.nendf, 0)?;
    units.openz(c.nin, 0)?;
    units.openz(c.nout, 1)?;
    if c.materials.len() != 1 {
        return Err(NjoyError::NotPorted("PURR with more than one material in one run"));
    }
    let m = &c.materials[0];
    let prev = units.get(c.nin)?.clone();
    // PURR's MT=152/153 writer (gh:#1498) covers the common deck: one
    // temperature, one `sigma_0`, the `nunx` energies PURR keeps, and no
    // HEATR on the input (`ihave = 0`, a zero heating column). Others keep the
    // pass-through and say so.
    // **EXTENDED 2026-11-13 (gh:#1369, upstream test 21):** HEATR on the input
    // (`ihave = 1/2`) too; the heating column comes from [`purr_tables_after_heatr`].
    let writable = m.temps.len() == 1 && m.sigz.len() == 1 && prev.meta.blocks.len() == 1;
    if writable {
        let endf = units.get(c.nendf)?.tape.clone();
        let tables = if prev.meta.heatr {
            purr_tables_after_heatr(&endf, &prev.meta, c, m)?
        } else {
            let heating = crate::purr::PurrHeating { binary: c.nout < 0, ..Default::default() };
            crate::purr::UrrProbabilityTables::from_endf_with_heating_nunx(&endf, m.mat, m.temps[0], m.nbin as usize, m.nladr as usize, 10_000, &heating, m.nunx.max(0) as usize)?
        };
        if let (Some(t), Some(mf1)) = (tables, endf.section(m.mat, 1, 451)) {
            let (za, awr) = (mf1.rows[0][0], mf1.rows[0][1]);
            let mut tape = crate::deck::pendf::purr_tape(&prev.tape, m.mat, &t, za, awr, m.temps[0], m.sigz[0])?;
            if c.nout > 0 {
                tape.set_copied_closers(crate::deck::pendf::purr_copied_closers(&tape, m.mat));
            }
            units.store(c.nout, tape, prev.pointwise.clone())?;
            let mut meta = prev.meta.clone();
            meta.purr = Some((m.nbin as usize, m.nladr as usize, m.temps.clone()));
            meta.purr_binary = c.nout < 0;
            meta.purr_nunx = m.nunx.max(0) as usize;
            units.set_meta(c.nout, meta);
            return Ok(());
        }
    }
    // Several temperatures or sigma-zeros, no HEATR on the input (gh:#1369,
    // upstream test 10): every temperature's MT=152/153 from one `unrest` run
    // per energy over all of them ([`crate::purr::tables::multi`]).
    // With HEATR on the input too (upstream test 19): `rdheat` reads each
    // temperature's MT=301/302/318/402 from PURR's input tape.
    if !writable && prev.meta.blocks.len() >= m.temps.len() {
        let endf = units.get(c.nendf)?.tape.clone();
        let heat = heating_per_temperature(&prev.tape, m.mat, m.temps.len())?;
        let multi = crate::purr::tables::multi::purr_pendf_multi(&endf, m.mat, &m.temps, &m.sigz, m.nbin as usize, m.nladr as usize, 10_000, m.nunx.max(0) as usize, &heat)?;
        if let (Some(p), Some(mf1)) = (multi, endf.section(m.mat, 1, 451)) {
            let (za, awr) = (mf1.rows[0][0], mf1.rows[0][1]);
            let mut tape = crate::deck::pendf::purr_tape_multi(&prev.tape, m.mat, &p, za, awr, &m.temps, &m.sigz)?;
            if c.nout > 0 {
                tape.set_copied_closers(crate::deck::pendf::purr_copied_closers(&tape, m.mat));
            }
            units.store(c.nout, tape, prev.pointwise.clone())?;
            let mut meta = prev.meta.clone();
            meta.purr = Some((m.nbin as usize, m.nladr as usize, m.temps.clone()));
            meta.purr_binary = c.nout < 0;
            meta.purr_nunx = m.nunx.max(0) as usize;
            units.set_meta(c.nout, meta);
            return Ok(());
        }
    }
    notes.push("purr: MF=2/MT=153 (probability tables) not written (tape writer not ported for this deck)".into());
    pass_through(c.nin, c.nout, units, |meta| {
        meta.purr = Some((m.nbin as usize, m.nladr as usize, m.temps.clone()));
        meta.purr_binary = c.nout < 0;
        meta.purr_nunx = m.nunx.max(0) as usize;
    })
}

/// `rdheat`'s reads (`purr.f90:1237-1289`): for each of the first `ntemp`
/// occurrences of `mat` on PURR's input tape, the MF=3 TAB1 of MT=301, 302, 318
/// and 402 (`None` when absent). Empty sections everywhere is `ihave = 0`.
///
/// # Errors
/// A malformed MF=3 section.
fn heating_per_temperature(tape: &Tape, mat: i32, ntemp: usize) -> Result<Vec<[Option<crate::endf::records::Tab1>; 4]>, NjoyError> {
    let mut out: Vec<[Option<crate::endf::records::Tab1>; 4]> = Vec::new();
    for s in tape.sections().iter().filter(|s| s.key.mat == mat) {
        if s.key.mf == 1 && s.key.mt == 451 {
            if out.len() == ntemp {
                break;
            }
            out.push([None, None, None, None]);
            continue;
        }
        let ix = match (s.key.mf, s.key.mt) {
            (3, 301) => 0,
            (3, 302) => 1,
            (3, 318) => 2,
            (3, 402) => 3,
            _ => continue,
        };
        if let Some(slot) = out.last_mut() {
            let mut cur = crate::endf::records::SectionCursor::new(&s.rows);
            let _ = cur.read_cont()?;
            slot[ix] = Some(cur.read_tab1()?);
        }
    }
    Ok(out)
}

/// PURR's tables when HEATR ran on its input PENDF (`rdheat`, `purr.f90:267-279`:
/// `ihave = 1` with MT=301 alone, `2` with the partials 302/318/402). They are
/// the tables ACER builds for the same chain ([`crate::acer::deck_modules`]: HEATR
/// on the PENDF block, then PURR with its MT=301 and partials), so the PENDF's
/// MT=153 and the ACE's UNR block come from one computation. `rdheat` reads
/// MT=301 from PURR's input unit: text rounding when it is coded.
fn purr_tables_after_heatr(
    endf: &Tape,
    meta: &PendfMeta,
    c: &PurrCards,
    m: &crate::deck::modules::PurrMaterial,
) -> Result<Option<crate::purr::UrrProbabilityTables>, NjoyError> {
    let Some((_, res)) = meta.blocks.first() else {
        return Ok(None);
    };
    let deck = AceDeck::default()
        .with_heatr_partials(meta.heatr_partials)
        .with_heatr_binary(meta.heatr_binary)
        .with_purr_binary(c.nout < 0)
        .with_endf_binary(c.nendf < 0)
        .with_pendf_binary(c.nin < 0)
        .with_purr(m.nbin as usize, m.nladr as usize, 10_000)
        .with_purr_nunx(m.nunx.max(0) as usize)
        .with_temperature(m.temps[0]);
    let kt_mev = crate::common::phys::ace_kt_mev(m.temps[0]);
    Ok(crate::acer::deck_modules(endf, m.mat, res, kt_mev, &deck)?.urr)
}

/// The PENDF block whose MF=3 `gamsum` multiplies into GPD, when it is not the
/// table's own (gh:#1369, upstream test 75).
///
/// `gamsum` finds each MF=3 section on `npend` with `findf`
/// (`acefc.f90:3652`) from where `unionx` left the tape: just past MF=3's FEND
/// of the block `first` selected (`:1720-1840`). When MF=3 is that block's last
/// file, the next record is its MEND; `findf` skips it (`math = 0`,
/// `endf.f90:1504`), reads the next temperature's MF=1 (`mfh < 3`, so it searches
/// **forward**, `:1516-1517`) and finds the section in that block. With a file
/// after MF=3 it searches backward into its own block, and with no block after
/// (`math = -1`) backward too. `None` keeps the table's own block.
///
/// Measured on upstream test 75 (Ag-109, BROADR at 293.6 and 600 K, MF=1-3
/// only): NJOY2016's 293.6 K GPD differs from its own one-temperature run in all
/// 50 590 GPD words and equals this port's with the 600 K block's MF=3.
fn gamsum_block(meta: &PendfMeta, tape: &Tape, mat: i32, tempd: f64) -> Option<ReconrResult> {
    let sel = meta.blocks.iter().position(|(t, _)| (t - tempd).abs() < 1.0)?;
    let next = meta.blocks.get(sel + 1).map(|(_, r)| r.clone())?;
    // The selected occurrence of `mat` on the tape: the sections from its
    // `sel`-th MF=1/MT=451 to the next one.
    let mut occurrence = 0usize;
    let mut after_mf3 = false;
    for s in tape.sections().iter().filter(|s| s.key.mat == mat) {
        if s.key.mf == 1 && s.key.mt == 451 {
            if occurrence == sel + 1 {
                break;
            }
            occurrence += 1;
            continue;
        }
        if occurrence == sel + 1 && s.key.mf > 3 {
            after_mf3 = true;
        }
    }
    (!after_mf3).then_some(next)
}

/// `dater` (`util.f90:72-94`): `'  mm/dd/yy'` of today (UTC). Upstream's is the
/// local date (`date_and_time`); this crate has no time-zone source, so the two
/// differ outside UTC between the two midnights (gh:#1549). A comparison fixes
/// the date through [`DeckOptions::run_date`].
///
/// Without `std` there is no clock: the date is 1970-01-01 (`01/01/70`) unless
/// the run fixes one through [`DeckOptions::run_date`] (gh:#1592).
pub(crate) fn dater() -> String {
    #[cfg(feature = "std")]
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    #[cfg(not(feature = "std"))]
    let secs: i64 = 0;
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("  {m:02}/{d:02}/{:02}", y % 100)
}

/// ACER `iopt = 7` (`acer.f90:485-536`, `acefix`): the ACE file on `npend` is
/// read, its ZAID, comment and `(iz, aw)` list edited by cards 2-4, and written
/// to `nace` with the directory line on `ndir` ([`crate::acer::acefix`]).
/// `ngend != 0` asks for the plot file (`aplots`), written to that unit.
fn run_acer_fix(c: &AcerCards, units: &mut TapeUnits) -> Result<(), NjoyError> {
    // `itype=iopt-6` (`acer.f90:486`): for `iopt = 7` the input and output
    // files are Type 1 whatever card 2's `itype` says (decks 13 and 14 give
    // `7 1 2`); card 2's value is only echoed in the listing (`:313`). The
    // caller sends only `iopt = 7` here; Type-2 input (`iopt = 8`) has no
    // reader in this driver.
    if c.mcnpx || c.iopt - 6 != 1 {
        return Err(NjoyError::NotPorted("ACER iopt = 8 (Type-2 input) or mcnpx formats"));
    }
    // The ACE file is a module's text output in this run, or an input file
    // `tape<npend>` in the work directory (upstream test 61 checks a thermal
    // ACE file supplied as `tape61`).
    let text = units
        .text_or_file(c.npend)
        .ok_or_else(|| NjoyError::InvalidInput(format!("acer: unit {} holds no ACE file", c.npend)))?;
    let req = crate::acer::acefix::AcefixRequest { suff: c.suff, hk: c.hk.clone(), nxtra: c.nxtra, plot: c.ngend != 0 };
    // `acer.f90:508-535`: the class letter of the ZAID picks the fix routine.
    let class = text.lines().next().and_then(|l| l.chars().nth(9));
    let out = match class {
        Some('t') => crate::acer::thrfix::thrfix_type1(&text, &req)?,
        Some('u') => crate::acer::phnfix::phnfix_type1(&text, &req)?,
        _ => crate::acer::acefix::acefix_type1(&text, &req)?,
    };
    if c.nace > 0 {
        units.put_text(c.nace, out.ace);
        if c.ndir != 0 {
            units.put_text(c.ndir, out.xsdir);
        }
    }
    // `phnfix` writes the table (`phnout`) before it plots (`phnplo`,
    // `acepn.f90:1955-1956`); ~~the plot is not ported, so the deck stops here~~
    // **CORRECTED 2026-11-13 (gh:#1369):** `phnplo` is ported
    // (`acer::phnplo`) and its text goes to `ngend` below like the others.
    if c.ngend != 0 {
        if let Some(p) = out.plot {
            units.put_text(c.ngend, p);
        }
    }
    Ok(())
}

/// ACER (`acer.f90`, `acefc.f90`), `iopt = 1` (fast data) with the options this
/// crate has: `newfor = 1` (or 0: the old equally probable angular bins, MF=4
/// only, gh:#1449), ~~`iopp = 1`, `ismooth = 1`~~ `iopp` and `ismooth` 0 or 1
/// (gh:#1369, upstream test 28), no thinning, ZAID rule 0,
/// Type 1 output. The table is [`build_deck`] on the PENDF's pointwise block
/// for `tempd` (`first`: the block within 1 K), HEATR and PURR as the chain ran
/// them. The ACE text goes to unit `nace`; ~~the directory unit `ndir` is not
/// written~~ **CORRECTED 2026-11-12:** the directory line goes to `ndir`
/// ([`write_directory`]).
fn run_acer(
    c: &AcerCards,
    units: &mut TapeUnits,
    notes: &mut Vec<String>,
    trace: &DeckTrace,
) -> Result<Option<alloc::sync::Arc<NeutronAce>>, NjoyError> {
    if c.iopt == 7 {
        return run_acer_fix(c, units).map(|()| None);
    }
    if c.iopt == 2 {
        let date = units.dater();
        return crate::deck::acer_thermal::run_acer_thermal(c, units, date).map(|()| None);
    }
    if c.iopt == 4 || c.iopt == 5 {
        let date = units.dater();
        return crate::deck::acer_photon::run_acer_photon(c, units, date).map(|()| None);
    }
    if c.iopt != 1 {
        return Err(NjoyError::NotPorted("ACER iopt 3 or 8 from a deck (typed API exists: acer::dosimetry)"));
    }
    if c.newfor != 1 && c.newfor != 0 {
        return Err(NjoyError::InvalidInput(format!("acer: newfor = {} is not 0 or 1", c.newfor)));
    }
    if c.izaopt != 0 && c.izaopt != 1 {
        return Err(NjoyError::InvalidInput("acer: illegal izaopt.".into()));
    }
    // Type 2 (binary) is written for incident-neutron tables only (gh:#2249).
    let type2 = c.itype == 2 && c.iopt == 1;
    if c.thin != [0.0; 3] || c.mcnpx || (c.itype != 1 && !type2) || c.nxtra != 0 {
        return Err(NjoyError::NotPorted("ACER thin/mcnpx/itype/nxtra other than the defaults"));
    }
    units.openz(c.nendf, 0)?;
    units.openz(c.npend, 0)?;
    units.openz(c.nace, 1)?;
    let endf = units.get(c.nendf)?.tape.clone();
    let pend = units.get(c.npend)?.clone();
    // A PENDF unit that no RECONR/BROADR in this run made (decks 14, 50-54, 62,
    // 71 hand ACER the raw evaluation `epn14`/..., an incident-charged-particle
    // ENDF tape with MF=6 charged-particle data, as both ENDF and PENDF) has no
    // pointwise block. Upstream's `first` reads on (`acefc.f90:288-299`) and
    // builds the charged-particle table (`izai != 1`): `acer::charged`
    // (gh:#1485, parent #1369).
    if pend.meta.blocks.is_empty() && pend.pointwise.is_none() {
        if crate::acer::charged::incident_particle(&endf, c.matd) == 1 {
            return Err(NjoyError::NotPorted("ACER from a PENDF unit no module in this run wrote (incident neutron)"));
        }
        let kt_mev = crate::common::phys::ace_kt_mev(c.tempd);
        let suffix = (c.suff * 100.0).round() as u32;
        let mut table = crate::acer::charged::build_charged(&endf, c.matd, kt_mev, suffix, c.npend > 0, c.nendf > 0)?;
        table.comment = c.hk.clone();
        table.date = units.dater();
        apply_acelod_isomer(&mut table, liso(&endf, &pend.tape, c.matd), c.suff, c.izaopt);
        // `aceout` prints XSS through `change` (`acefc.f90:13024`) for a
        // charged-particle table too; `acelcp`'s rewrite before an HPD block
        // (`acefc.f90:9376-9384`) leaves integer words the builder flagged as
        // reals (upstream test 14, 5 lines of tape31).
        let ace = crate::acer::acefix_change::type1_text(&table)?;
        write_directory(c, &ace, units, notes);
        units.put_text(c.nace, ace);
        return Ok(None);
    }
    let purr = match &pend.meta.purr {
        Some((nbin, nladr, temps)) => {
            // PURR draws one random sequence over all its temperatures in
            // order; the table for the first is what a run at that temperature
            // alone gives.
            if temps.first().is_none_or(|t| (t - c.tempd).abs() >= 1.0) {
                return Err(NjoyError::NotPorted("ACER at a PURR temperature other than PURR's first"));
            }
            Some((*nbin, *nladr, 10_000, pend.meta.purr_nunx))
        }
        None => None,
    };
    // `ngend`: the GROUPR photon-production GENDF, `gamout` (gh:#1481).
    let photon_matrix = if c.ngend != 0 {
        let text = units.text(c.ngend).ok_or_else(|| NjoyError::InvalidInput(format!("acer: ngend unit {} holds no GENDF", c.ngend)))?;
        Some(crate::acer::gamout::photon_spectra(text, c.matd)?)
    } else {
        None
    };
    let request = NeutronRequest {
        matd: c.matd,
        tempd: c.tempd,
        suffix: (c.suff * 100.0).round() as u32,
        suff: c.suff,
        izaopt: c.izaopt,
        newfor: c.newfor,
        iopp: c.iopp != 0,
        ismooth: c.ismooth > 0,
        pendf_binary: c.npend < 0,
        endf_binary: c.nendf < 0,
        purr,
        displacement_energy: None,
        photon_matrix,
    };
    let inputs = neutron_inputs(&endf, &pend, &request)?;
    let mut table = inputs.table(&endf, &request)?;
    table.comment = c.hk.clone();
    table.date = units.dater();
    let captured = Some(alloc::sync::Arc::new(NeutronAce {
        endf: alloc::sync::Arc::new(endf),
        request,
        inputs,
        comment: table.comment.clone(),
        date: table.date.clone(),
        trace: trace.clone(),
    }));
    if c.itype == 2 {
        // `aceout`'s Type 2 holds the doubles as they are (gh:#2249). The
        // directory line is not written for it.
        units.put_bytes(c.nace, table.to_type2_bytes()?);
        notes.push("acer: directory unit not written (Type 2)".into());
        return Ok(captured);
    }
    // `aceout` prints XSS through `change` (`acefc.f90:13024`), gh:#1498.
    let ace = crate::acer::acefix_change::type1_text(&table)?;
    write_directory(c, &ace, units, notes);
    units.put_text(c.nace, ace);
    Ok(captured)
}

/// `acelod`'s ZAID under card 2's `izaoption` (`acefc.f90:4951-4961`):
/// `izaid + suff`, or with `izaopt = 1` and a metastable target (`is > 0`)
/// `izaid + 300 + 100 is + suff`; Am-242 (`95242`) swaps the two, its ground
/// state taking `+400` and its first isomer the plain ZA.
pub(crate) fn izaopt_zaid(izaid: i32, is: i32, suff: f64, izaopt: i32) -> f64 {
    let mut zaid = f64::from(izaid) + suff;
    if izaopt == 1 && is > 0 {
        zaid = f64::from(izaid + 300 + 100 * is) + suff;
    }
    if izaopt == 1 && izaid == 95242 {
        if is == 0 {
            zaid = f64::from(izaid + 400) + suff;
        } else if is == 1 {
            zaid = f64::from(izaid) + suff;
        }
    }
    zaid
}

/// `is` as `first` reads it (`acefc.f90:304-309`): LISO, the `L2` of the
/// second record of the PENDF's MF=1/MT=451, when the ENDF tape's format
/// (`iverf`, from its first material, `:155-167`) is 5 or 6; else 0.
fn liso(endf: &Tape, pendf: &Tape, matd: i32) -> i32 {
    let first = endf.sections().iter().find(|s| s.key.mf == 1 && s.key.mt == 451);
    let iverf = first.map_or(6, |s| crate::moder::layout::iverf_from_mf1(&s.rows));
    if iverf < 5 {
        return 0;
    }
    pendf.section(matd, 1, 451).and_then(|s| s.rows.get(1)).map_or(0, |r| r[3].round() as i32)
}

/// What `acelod` takes from `first`'s `is` (LISO): `NXS(9)`, which `aceout`
/// writes as `is` (`acefc.f90:13019`) and the builder leaves 0, and, under
/// card 2's `izaopt = 1`, the `f9.2` ZAID field (the class letter after it is
/// kept).
fn apply_acelod_isomer(table: &mut crate::acer::AceTable, is: i32, suff: f64, izaopt: i32) {
    table.nxs[crate::acer::nxs::S] = is;
    if izaopt != 1 || table.zaid.len() < 9 {
        return;
    }
    let Ok(num) = table.zaid[..9].trim().parse::<f64>() else { return };
    let izaid = (num - suff).round() as i32;
    let z = izaopt_zaid(izaid, is, suff, izaopt);
    table.zaid = format!("{z:9.2}{}", &table.zaid[9..]);
}

/// `aceout`'s directory line on `ndir` for the Type 1 table just written
/// (`acefc.f90:13052-13086`); the line is derived by reading the table back
/// through [`crate::acer::acefix`] with nothing to edit.
fn write_directory(c: &AcerCards, ace: &str, units: &mut TapeUnits, notes: &mut Vec<String>) {
    if c.ndir == 0 {
        return;
    }
    let keep = crate::acer::acefix::AcefixRequest { suff: -1.0, hk: String::new(), nxtra: 0, plot: false };
    match crate::acer::acefix::acefix_type1(ace, &keep) {
        Ok(out) if c.itype == 1 && !c.mcnpx => units.put_text(c.ndir, out.xsdir),
        _ => notes.push("acer: directory unit not written".into()),
    }
}

#[cfg(test)]
mod izaopt_tests {
    use super::izaopt_zaid;

    /// `acelod`'s four cases (`acefc.f90:4951-4961`), the ZAIDs upstream test
    /// 82's comments name.
    #[test]
    fn izaopt_follows_acelod() {
        assert_eq!(format!("{:9.2}", izaopt_zaid(27058, 1, 0.01, 0)), " 27058.01");
        assert_eq!(format!("{:9.2}", izaopt_zaid(27058, 1, 0.01, 1)), " 27458.01");
        assert_eq!(format!("{:9.2}", izaopt_zaid(27058, 0, 0.01, 1)), " 27058.01");
        assert_eq!(format!("{:9.2}", izaopt_zaid(95242, 0, 0.01, 1)), " 95642.01");
        assert_eq!(format!("{:9.2}", izaopt_zaid(95242, 1, 0.01, 1)), " 95242.01");
        assert_eq!(format!("{:9.2}", izaopt_zaid(95242, 1, 0.01, 0)), " 95242.01");
    }
}

#[cfg(test)]
mod moder_gendf_tests {
    use super::select_gendf_text;

    fn line(mat: i32, mf: i32, mt: i32) -> String {
        format!("{:>66}{:>4}{:>2}{:>3}{:>5}", "x", mat, mf, mt, 1)
    }

    /// MODER `nin = 2`: the label with `MAT = 1`, each pick's records (both
    /// temperatures of MAT 9237, MENDs kept), the next material excluded, then TEND;
    /// a material not on its tape is skipped.
    #[test]
    fn gendf_selection_copies_each_material_through_its_mend() {
        let mend = format!("{:>66}{:>4}{:>2}{:>3}{:>5}", "", 0, 0, 0, 0);
        let a = [line(9237, 1, 451), line(9237, 3, 1), mend.clone(), line(9237, 1, 451), mend.clone(), line(9999, 1, 451)].join("\n");
        let b = [line(9228, 1, 451), mend.clone()].join("\n");
        let out = select_gendf_text("merged", &[(&b, 9228), (&a, 9237), (&a, 1111)]);
        let l: Vec<&str> = out.lines().collect();
        assert_eq!(l.len(), 1 + 2 + 5 + 1);
        assert!(l[0].starts_with("merged") && l[0].ends_with("   1 0  0    0"));
        assert_eq!(l[1], line(9228, 1, 451));
        assert_eq!(l[7], mend);
        assert!(l[8].ends_with("  -1 0  0    0"));
    }
}
