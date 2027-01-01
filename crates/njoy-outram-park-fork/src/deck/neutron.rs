// Translated from NJOY2016.80 `src/acefc.f90` (what `acetop` reads off its tapes
// before `acelod`) and the `izaopt` naming of `acelod`.
// NJOY2016 is under a modified BSD 3-Clause (LANL/DOE) licence, GPL-compatible;
// this derivative file is distributed under AGPL-3.0-only. This is a modified,
// non-LANL version, not endorsed by LANL/DOE. See crate root LICENSE.njoy + NOTICE.

//! What ACER `iopt = 1` assembles one neutron table from, shared by the deck
//! driver ([`super::run`]) and [`crate::process`] (gh:#2250).

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;

use crate::acer::AceDeck;
use crate::deck::tapes::{PendfMeta, Unit};
use crate::endf::tape::Tape;
use crate::reconr::ReconrResult;
use crate::NjoyError;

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
    /// PURR's first temperature, when `tempd` is a later one (gh:#2255).
    pub(crate) purr_first_temperature: Option<f64>,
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
    let Some((index, (_, res))) = pend.meta.blocks.iter().enumerate().find(|(_, (t, _))| (t - q.tempd).abs() < 1.0) else {
        return Err(NjoyError::InvalidInput("acer: desired temperature not found.".into()));
    };
    let tape = temperature_block(&pend.tape, q.matd, index);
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
        let sec = tape.section(q.matd, 3, mt)?;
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
        deck = deck.with_purr_first_temperature(q.purr_first_temperature);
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

/// The sections of the `index`-th temperature of `mat` on a PENDF tape (its
/// `index`-th MF=1/MT=451 up to the next). [`Tape::section`] alone returns the
/// first temperature's (gh:#2255). A tape with one block comes back whole.
fn temperature_block(tape: &Tape, mat: i32, index: usize) -> alloc::borrow::Cow<'_, Tape> {
    let mine = || tape.sections().iter().filter(|s| s.key.mat == mat);
    if mine().filter(|s| s.key.mf == 1 && s.key.mt == 451).count() < 2 {
        return alloc::borrow::Cow::Borrowed(tape);
    }
    let mut seen = 0usize;
    let block = mine()
        .filter(|s| {
            seen += usize::from(s.key.mf == 1 && s.key.mt == 451);
            seen == index + 1
        })
        .cloned()
        .collect();
    alloc::borrow::Cow::Owned(Tape::from_sections(tape.tpid.clone(), block))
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
pub(super) fn liso(endf: &Tape, pendf: &Tape, matd: i32) -> i32 {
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
pub(super) fn apply_acelod_isomer(table: &mut crate::acer::AceTable, is: i32, suff: f64, izaopt: i32) {
    table.nxs[crate::acer::nxs::S] = is;
    if izaopt != 1 || table.zaid.len() < 9 {
        return;
    }
    let Ok(num) = table.zaid[..9].trim().parse::<f64>() else { return };
    let izaid = (num - suff).round() as i32;
    let z = izaopt_zaid(izaid, is, suff, izaopt);
    table.zaid = format!("{z:9.2}{}", &table.zaid[9..]);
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
