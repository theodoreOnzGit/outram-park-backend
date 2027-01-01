// SPDX-License-Identifier: AGPL-3.0-only
//! Building [`UrrProbabilityTables`] from an evaluation: PURR's energy loop
//! at `sigma_0 = 1e10`, one temperature of its list. Translated from
//! NJOY2016.80 `src/purr.f90` (BSD-3-Clause, LANL/DOE; see crate root
//! `LICENSE.njoy` and `NOTICE`). Moved out of `tables.rs` 2027-01-01.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use crate::endf::tape::Tape;
use crate::unresr::mf2::{self, UnresolvedCase};
use crate::NjoyError;

use super::super::wfun::DopplerTable;
use super::super::{infinite_dilution_reference, probability_table, Rng};
use super::{
    competition_flags, lssf_reduced_background, nunx_indices, urr_energy_grid, PurrHeating,
    PurrPendf, UrrPoint, UrrProbabilityTables, PURR_SEED,
};

impl UrrProbabilityTables {
    /// [`Self::from_endf_with_heating`] with PURR card 2's `nunx`, the number
    /// of unresolved energies to process (`0`: all). PURR keeps every
    /// `nstep = nunr/(nunx-1)`-th energy of its grid, then the last
    /// (`purr.f90:283-292`, `nunx_indices`), and samples ladders at those
    /// energies only, so the random sequence is drawn for them alone. The
    /// tables, MT=152/153 and ACER's UNR block then carry `nunx` energies
    /// (upstream test 63: `nunx = 2`, gh:#1498).
    #[allow(clippy::too_many_arguments)]
    pub fn from_endf_with_heating_nunx(
        tape: &Tape,
        mat: i32,
        temperature_k: f64,
        nbin: usize,
        nladr: usize,
        nsamp: usize,
        heating_in: &PurrHeating,
        nunx: usize,
    ) -> Result<Option<Self>, NjoyError> {
        Self::from_endf_after_temperature(tape, mat, None, temperature_k, nbin, nladr, nsamp, heating_in, nunx)
    }

    /// The table at `temperature_k` of a PURR run whose temperature list
    /// starts at `first_temperature_k` (gh:#2255); `None` is a run that
    /// starts at `temperature_k`, which is
    /// [`Self::from_endf_with_heating_nunx`].
    ///
    /// `unrest`'s random draws do not depend on the temperature list, so a
    /// later temperature samples the ladders a run at it alone would. One
    /// thing is the first temperature's: PURR divides every temperature's
    /// `LSSF = 1` bands, and its heating column, by `sigu(i,1,1)`
    /// (`purr.f90:516-532`).
    #[allow(clippy::too_many_arguments)]
    pub fn from_endf_after_temperature(
        tape: &Tape,
        mat: i32,
        first_temperature_k: Option<f64>,
        temperature_k: f64,
        nbin: usize,
        nladr: usize,
        nsamp: usize,
        heating_in: &PurrHeating,
        nunx: usize,
    ) -> Result<Option<Self>, NjoyError> {
        let (mt301, partial) = (heating_in.total.as_ref(), &heating_in.partial);
        let Some(sec) = tape.section(mat, 2, 151) else {
            return Ok(None);
        };
        if sec.rows.len() < 2 {
            return Ok(None);
        }
        // `parse_lru2_ranges` starts at the per-isotope CONT (`rdunf2:439`),
        // not the section's material CONT.
        let ranges = mf2::parse_lru2_ranges(&sec.rows[1..])?;
        let Some(range) = ranges.into_iter().next() else {
            return Ok(None);
        };

        let energy = urr_energy_grid(&range);
        if energy.is_empty() {
            return Ok(None);
        }

        // MF=3 background on the same grid, reduced by PURR's own LSSF rule.
        let mt_data: Vec<(i32, Vec<(u32, u32)>, Vec<(f64, f64)>)> = [1i32, 2, 18, 102]
            .iter()
            .filter_map(|&mt| {
                let s = tape.section(mat, 3, mt)?;
                let mut c = crate::endf::records::SectionCursor::new(&s.rows);
                let _ = c.read_cont().ok()?;
                let t = c.read_tab1().ok()?;
                Some((mt, t.interp, t.pairs))
            })
            .collect();
        let bkg_all = mf2::background_cross_sections(&energy, &mt_data)?;

        let ranges = [range.clone()];
        let mut rng = Rng::new(PURR_SEED);
        let _warmup = rng.next(); // purr.f90:167
        let dop = DopplerTable::new();

        // `rdf3un` settles the competition flags and `ecomp` BEFORE it reduces
        // the LSSF>0 background, and the reduction depends on both.
        let (inelastic_competition, absorption_competition) =
            competition_flags(tape, mat, &energy, &bkg_all);
        let competes = inelastic_competition >= 0 || absorption_competition >= 0;
        // `icx`: the first energy whose remainder exceeds `small = 1e-5`
        // (`purr.f90:1150-1153`).
        let ecomp = bkg_all
            .iter()
            .position(|b| b[0] - b[1] - b[2] - b[3] > 1.0e-5)
            .map(|i| energy[i]);

        let temps: Vec<f64> = first_temperature_k.into_iter().chain([temperature_k]).collect();

        let mut points = Vec::with_capacity(energy.len());
        let mut pendf_bondarenko: Vec<[f64; 5]> = Vec::with_capacity(energy.len());
        let mut pendf_bands: Vec<Vec<f64>> = Vec::with_capacity(energy.len());
        let selected = nunx_indices(energy.len(), nunx);
        for &k in &selected {
            let e = energy[k];
            let inf = infinite_dilution_reference(&ranges, e)?;
            let bkg = if range.lssf > 0 {
                lssf_reduced_background(bkg_all[k], e, competes, ecomp)
            } else {
                bkg_all[k]
            };
            let res = probability_table(
                &inf.sequences,
                &inf,
                bkg,
                &[1.0e10],
                &temps,
                nbin,
                nladr,
                nsamp,
                &mut rng,
                &dop,
            )?;
            let t = &res.tables[temps.len() - 1];
            // `sigu(i,1,1)`: the first temperature's.
            let sigu11 = res.tables[0].bondarenko[0];

            // PURR hands its tables to ACER through the PENDF tape: MT=153
            // stores `sigfig(tabl, 7, 0)` (`purr.f90:505`, and `:522` after
            // the LSSF=1 division) in 11-column text, and ACER sums the
            // probabilities it reads back (`acefc.f90:5978-5979`). So the
            // cumulative is built from the rounded bin probabilities.
            // ~~Summing the unrounded ones~~ differed from NJOY2016's U-234
            // table in the 7th figure (CORRECTED 2026-09-26).
            let mt153 = |x: f64| {
                use crate::endf::parse::{format_endf_float, parse_endf_float};
                let r = crate::acer::build::sigfig(x, 7);
                parse_endf_float(&format_endf_float(r)).unwrap_or(r)
            };
            let mut cum = Vec::with_capacity(nbin);
            let mut acc = 0.0;
            for p in &t.bin_probability {
                acc += mt153(*p);
                cum.push(acc);
            }
            if let Some(last) = cum.last_mut() {
                *last = 1.0;
            }

            let value: Vec<[f64; 4]> = (0..t.bin_xs.len())
                .map(|j| {
                    let mut v = [0.0f64; 4];
                    for i in 0..4 {
                        let x = crate::acer::build::sigfig(t.bin_xs[j][i], 7);
                        v[i] = mt153(if range.lssf == 1 {
                            let sigu = sigu11[i];
                            if sigu != 0.0 {
                                x / sigu
                            } else {
                                1.0
                            }
                        } else {
                            x
                        });
                    }
                    v
                })
                .collect();

            // Heating: upstream PURR fills this column from HEATR's MT=301
            // (and, for full fluctuations, MT=302/318/402) on the PENDF tape it
            // reads (`rdheat`, `purr.f90:267-279`). Without HEATR it is
            // `ihave = 0`, "ur heating set to zero" (the five-route NJOY2016
            // deck, measured: U-238's column is all zeros). With HEATR's
            // MT=301 alone it is `ihave = 1` (`:526-532`): not `sigfig`'d,
            // but written to MT=153 as text. ~~This builds from an ENDF
            // evaluation, which carries no MT=301, so it is always
            // `ihave = 0`~~ (CORRECTED 2026-10-15: `AceDeck`'s default runs
            // HEATR first, as the deck order does; NJOY2016 with HEATR wrote
            // Zn-70's column as 1 where ours wrote 0).
            let gety = |k: &crate::heatr::Kerma, e: f64| -> f64 {
                use crate::endf::gety1::Gety1;
                let tab = crate::endf::records::Tab1 {
                    head: crate::endf::records::Cont { c1: 0.0, c2: 0.0, l1: 0, l2: 0, n1: 1, n2: k.energy.len() as i32 },
                    interp: vec![(k.energy.len() as u32, 2)],
                    pairs: k.energy.iter().copied().zip(k.h.iter().copied()).collect(),
                };
                let mut g = Gety1::new(&tab);
                let _ = g.get(0.0);
                g.get(e.abs()).y
            };
            // MT=153 goes to ACER through PURR's output unit: text (`a11`,
            // 7-9 figures) for a positive unit, the bare double for a negative
            // (blocked-binary) one. Upstream test 19 reads it through binary.
            let roundtrip = |h: f64| {
                use crate::endf::parse::{format_endf_float, parse_endf_float};
                if heating_in.binary {
                    h
                } else {
                    parse_endf_float(&format_endf_float(h)).unwrap_or(h)
                }
            };
            let heating = match mt301 {
                None => vec![0.0; value.len()],
                Some(_) if range.lssf == 1 && partial.iter().all(Option::is_none) => vec![1.0; value.len()],
                Some(k) if partial.iter().all(Option::is_none) => {
                    let h = gety(k, e) / sigu11[0];
                    vec![roundtrip(h); value.len()]
                }
                Some(k) => {
                    // `ihave = 2` (`purr.f90:533-558`): `heat(1..4)` are MT=301,
                    // 302, 318, 402 by `gety1` at |eunr| (zero for a partial
                    // HEATR did not write); the bands' own columns are the
                    // `sigfig(.,7,0)` of the (LSSF=1: reduced) cross sections.
                    let h1 = gety(k, e);
                    let hp: Vec<f64> = partial.iter().map(|p| p.as_ref().map_or(0.0, |k| gety(k, e))).collect();
                    let sigu = &sigu11;
                    (0..value.len())
                        .map(|j| {
                            let col: Vec<f64> = (0..4)
                                .map(|i| {
                                    let x = crate::acer::build::sigfig(t.bin_xs[j][i], 7);
                                    if range.lssf == 1 {
                                        crate::acer::build::sigfig(if sigu[i] != 0.0 { x / sigu[i] } else { 1.0 }, 7)
                                    } else {
                                        crate::acer::build::sigfig(x, 7)
                                    }
                                })
                                .collect();
                            // a(l)=a(l)+(heat(1)-heat(2)-heat(3)-heat(4)), a(l)=0
                            let mut a = 0.0 + (h1 - hp[0] - hp[1] - hp[2]);
                            for (q, h) in hp.iter().enumerate() {
                                // column i = q + 1 (elastic, fission, capture)
                                let c = col[q + 1];
                                let mut h = *h;
                                if range.lssf == 1 {
                                    h *= c;
                                } else if sigu[q + 1] != 0.0 {
                                    h = h * c / sigu[q + 1];
                                }
                                a += h;
                            }
                            if col[0] != 0.0 {
                                a /= col[0];
                            }
                            if range.lssf == 1 {
                                a /= h1;
                            }
                            roundtrip(a)
                        })
                        .collect()
                }
            };
            // MT=153's words for PENDF (`purr.f90:496-545`), bin by bin in each
            // column; the text writer formats them, which is the round trip
            // `mt153` above already applies, so these equal what is stored.
            let mut words = Vec::with_capacity(6 * nbin);
            words.extend(t.bin_probability.iter().map(|&p| mt153(p)));
            for i in 0..4 {
                words.extend(value.iter().map(|v| v[i]));
            }
            words.extend(heating.iter().copied());
            pendf_bands.push(words);
            let b0 = &t.bondarenko[0];
            pendf_bondarenko.push([0, 1, 2, 3, 4].map(|ix| crate::acer::build::sigfig(b0[ix], 7)));
            points.push(UrrPoint { cum, value, heating });
        }
        // `intunr`: Cases A and B keep `rdf2un`'s 5; Case C is the last J
        // state's `INT` (`purr.f90:946`, overwritten at each J state read).
        let intunr = match &range.case_ {
            UnresolvedCase::CaseC { l_states, .. } => l_states
                .iter()
                .flat_map(|l| l.j_states.iter())
                .last()
                .map_or(5, |j| j.int_),
            _ => 5,
        };

        Ok(Some(UrrProbabilityTables {
            lssf: range.lssf,
            e_low: range.el,
            e_high: range.eh,
            temperature_k,
            interpolation: 2,
            inelastic_competition,
            absorption_competition,
            energy: selected.iter().map(|&k| energy[k]).collect(),
            points,
            pendf: Some(PurrPendf { intunr, nbin, bondarenko: pendf_bondarenko, bands: pendf_bands }),
        }))
    }
}
