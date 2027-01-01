//! Shared energy-law types: **ACE Law 3/4**, the [`Emission`] record the ACE
//! builder consumes, and the outgoing-energy pdf/cdf normalisation both MF=5
//! and MF=6 parsers share.
//!
//! Split out of the original flat `energy.rs` (file-size cap, see the crate's
//! `CLAUDE.md`); [`super::mf5`] and [`super::mf6`] hold the ENDF-file-specific
//! parsers that build these types.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use crate::endf::tape::Tape;
use crate::acer::angular::{parse_elastic_angular_newfor, ElasticAngular};

/// eV → MeV.
pub(super) const EMEV: f64 = 1.0e6;

/// Smallest positive pdf value ACE will store; matches `acelf5`'s/`acelf6`'s
/// `rmin`/`small` guard (`1.e-30_kr`) against a rounded-to-zero density.
pub(super) const SMALL: f64 = 1.0e-30;

/// A secondary-neutron energy distribution in ACE law form, ready for the DLW
/// block.
#[derive(Debug, Clone)]
pub enum EnergyLaw {
    /// **ACE Law 3** — discrete two-body level scattering. The outgoing energy is
    /// determined kinematically: `E'_cm = ldat2·(E − ldat1)`, with
    /// `ldat1 = (A+1)/A·|Q|` \[MeV\] and `ldat2 = (A/(A+1))²`.
    Law3 {
        /// `(A+1)/A · |Q|` \[MeV\] — the effective threshold term.
        ldat1_mev: f64,
        /// `(A/(A+1))²` — the CM outgoing-energy slope.
        ldat2: f64,
    },
    /// **ACE Law 4** — continuous tabular outgoing-energy distribution.
    Law4(Law4),
    /// **ACE Law 2** — a discrete photon line.
    ///
    /// Used only by the photon-production blocks (`DLWP`), never by neutrons.
    /// `LP = 0` or `1` is a fixed line at `EG`; `LP = 2` is a *primary* capture
    /// photon whose energy rises with the incident energy as
    /// `EG + E·A/(A+1)`, which the reader applies.
    Law2 {
        /// ENDF `LP`: 0/1 fixed line, 2 primary photon.
        lp: i32,
        /// The photon energy `EG` \[MeV\].
        eg_mev: f64,
    },
    /// A complete DLW entry from [`crate::acer::acelf6`] -- its own yield
    /// table and law header included, so the builder writes it **without**
    /// the generic 9-word header the other variants get.
    Acelf6(crate::acer::acelf6::DlwEntry),
}

impl EnergyLaw {
    /// The ACE law number (`3` or `4`).
    pub fn law_number(&self) -> i32 {
        match self {
            EnergyLaw::Law3 { .. } => 3,
            EnergyLaw::Law4(_) => 4,
            EnergyLaw::Law2 { .. } => 2,
            EnergyLaw::Acelf6(e) => e.law,
        }
    }

    /// Number of XSS words the law *data* occupies (excludes the 9-word
    /// law-validity header the DLW block prepends).
    pub fn data_len(&self) -> i32 {
        match self {
            EnergyLaw::Law3 { .. } => 2,
            EnergyLaw::Law4(l) => l.data_len(),
            EnergyLaw::Law2 { .. } => 2,
            EnergyLaw::Acelf6(e) => e.words.len() as i32,
        }
    }

    /// Serialise the law data as `(value, is_integer)` words. `data_start_rel` is
    /// the DLW-relative 1-based position of the first word — needed so Law 4's
    /// internal per-incident-energy locators (`L`) point correctly.
    pub fn serialize(&self, data_start_rel: i32) -> Vec<(f64, bool)> {
        match self {
            EnergyLaw::Law3 { ldat1_mev, ldat2 } => vec![(*ldat1_mev, false), (*ldat2, false)],
            EnergyLaw::Law4(l) => l.serialize(data_start_rel),
            EnergyLaw::Law2 { lp, eg_mev } => vec![(f64::from(*lp), true), (*eg_mev, false)],
            // For this variant `data_start_rel` is the entry's own first word.
            EnergyLaw::Acelf6(e) => e.resolve(data_start_rel),
        }
    }
}

impl Law4 {
    /// Number of `(NR, NBT/INT…)` header words for the incident-energy interp.
    fn nr_words(&self) -> i32 {
        if self.e_in_interp.is_empty() {
            1
        } else {
            1 + 2 * self.e_in_interp.len() as i32
        }
    }

    /// Number of XSS words this Law-4 data occupies.
    pub fn data_len(&self) -> i32 {
        let ne = self.incident.len() as i32;
        let dists: i32 = self
            .incident
            .iter()
            .map(|d| 2 + 3 * d.e_out_mev.len() as i32)
            .sum();
        self.nr_words() + 1 + ne + ne + dists
    }

    /// Serialise to `(value, is_integer)` words, with per-incident-energy `L`
    /// locators computed relative to `data_start_rel` (DLW-relative, 1-based).
    pub fn serialize(&self, data_start_rel: i32) -> Vec<(f64, bool)> {
        let mut w: Vec<(f64, bool)> = Vec::new();
        // NR + (NBT, INT) incident-energy interpolation.
        if self.e_in_interp.is_empty() {
            w.push((0.0, true));
        } else {
            w.push((self.e_in_interp.len() as f64, true));
            for &(nbt, intl) in &self.e_in_interp {
                w.push((nbt as f64, true));
                w.push((intl as f64, true));
            }
        }
        let ne = self.incident.len() as i32;
        w.push((ne as f64, true)); // NE
        for d in &self.incident {
            w.push((d.e_in_mev, false)); // E_in grid
        }
        // L(j): locator of each incident energy's distribution block.
        let dists_start = data_start_rel + self.nr_words() + 1 + ne + ne;
        let mut off = 0i32;
        for d in &self.incident {
            w.push(((dists_start + off) as f64, true));
            off += 2 + 3 * d.e_out_mev.len() as i32;
        }
        // The distribution blocks: [INTT, NP, E_out(NP), pdf(NP), cdf(NP)].
        for d in &self.incident {
            w.push((d.intt as f64, true));
            w.push((d.e_out_mev.len() as f64, true));
            for &e in &d.e_out_mev {
                w.push((e, false));
            }
            for &p in &d.pdf {
                w.push((p, false));
            }
            for &c in &d.cdf {
                w.push((c, false));
            }
        }
        w
    }
}

/// One neutron-producing reaction's secondary emission: the ACE TYR (yield with
/// frame sign) and its energy-distribution law. Assembled by [`build_emissions`]
/// and consumed by the ACE builder to fill the TYR / LDLW / DLW blocks.
#[derive(Debug, Clone)]
pub struct Emission {
    /// ENDF MT of the reaction.
    pub mt: i32,
    /// ACE TYR: neutron yield, negative in the centre-of-mass frame.
    pub tyr: i32,
    /// The secondary-neutron energy-distribution law.
    pub law: EnergyLaw,
    /// The secondary-neutron **angular** distribution for the ACE AND block, when
    /// it is given *separately* from the energy (MF=4, two-body discrete levels).
    /// `None` ⇒ isotropic in the emission frame, or -- for an
    /// [`EnergyLaw::Acelf6`] entry marked `correlated` -- carried by the DLW
    /// law itself (ACE laws 44/61/66, `LAND = -1`).
    pub angular: Option<ElasticAngular>,
}

/// Build an ACE Law 3 for a discrete two-body level reaction from its Q-value.
///
/// `qi_ev` is the reaction Q \[eV\] (negative for endothermic levels); `awr` the
/// atomic weight ratio. Ports the inline Law-3 branch of `acelod`.
pub fn law3_discrete_level(qi_ev: f64, awr: f64) -> EnergyLaw {
    use crate::mixr::mix::sigfig;
    let x = (awr + 1.0) / awr;
    // `q` is the stored LQR value, `sigfig(Q/1e6, 7)`; both words are
    // rounded as `acelod` stores them (`acefc.f90:5931-5932`).
    let q_mev = sigfig(qi_ev / EMEV, 7, 0);
    EnergyLaw::Law3 {
        ldat1_mev: sigfig(x * (-q_mev), 7, 0),
        ldat2: sigfig(1.0 / (x * x), 7, 0),
    }
}

/// The angular distribution of a fission reaction when the evaluation gives one
/// in MF=4 (`acelod`'s angular loop reads MF=4 for MT=18 as for any other
/// reaction, `acefc.f90:5782-5791`; an all-isotropic one writes LAND `0`).
/// ENDF/B-VIII evaluations carry none, so nothing changes for them; Pu-238
/// ENDF/B-IV (deck test 10) gives MT=18 a two-energy table that NJOY stores as
/// a 21-word AND segment (gh:#1369).
fn fission_angular(tape: &Tape, mat: i32, mt: i32, newfor: i32) -> Option<ElasticAngular> {
    tape.section(mat, 4, mt)
        .and_then(|s| parse_elastic_angular_newfor(s, newfor).ok())
        .filter(|a| !a.is_all_isotropic())
}

/// The base neutron multiplicity of a producing reaction, or `None` if the
/// reaction emits no neutron (capture, charged-particle absorption, …).
///
/// Fission (MT=18) is deliberately excluded: its secondaries are governed by the
/// ν̄ (NU) block, which is a separate increment.
/// The fission MTs that carry secondary neutrons: total fission and the four
/// partial chances. Exactly one of the two representations is ever stored (see
/// `acer::build`'s `role_of`), so this never double-counts.
const FISSION_MTS: [i32; 5] = [18, 19, 20, 21, 38];

/// ACE `TYR` for a fission reaction.
///
/// Not a multiplicity: `19` is the flag telling the reader that the neutron
/// yield comes from the **NU block** (ν̄(E)), because fission multiplicity is
/// energy-dependent and shared across the fission MTs. Positive, so the
/// distribution is laboratory-frame — fission neutrons are emitted from a
/// moving, fragmenting system and ACE stores them in the lab.
///
/// Verified against NJOY2016's own tables on 2026-09-20: `TYR = 19` for MT=18
/// (U-235, U-238) and for each of MT=19/20/21/38 (U-234).
const TYR_FISSION: i32 = 19;

/// The neutron multiplicity ACER writes to TYR for a reaction with angular
/// data, from its MT alone: `acelod`'s table, `acefc.f90:5859-5868`, for
/// every `MT <= 91` but elastic. **CORRECTED 2026-10-14:** the table here had
/// drifted from upstream's (MT=24 and 41 are 2, MT=25 and 42 are 3, MT=11 and
/// 26 are 2, and every other `MT <= 91` is 1, not "no neutron"). Fission
/// (19 in upstream's table) is handled before this is asked.
fn neutron_yield(mt: i32) -> Option<u32> {
    match mt {
        6..=9 | 16 | 24 | 26 | 46..=49 | 11 | 41 => Some(2),
        17 | 25 | 42 => Some(3),
        37 => Some(4),
        2 => None,
        1..=91 => Some(1),
        _ => None,
    }
}

/// Identify the neutron-producing reactions among `partials` and build their ACE
/// emissions (TYR + energy law).
///
/// - Discrete inelastic levels (MT=51–90) become **Law 3** from their Q-value
///   (two-body kinematics), centre-of-mass frame.
/// - Continuum / multi-neutron reactions (MT=91, 16, 17, 37, (n,n'+particle), 5)
///   become **Law 4** from their MF=6 neutron spectrum, with the TYR sign set by
///   the MF=6 frame (LCT). ~~Reactions whose MF=6 is absent or not yet
///   parseable are skipped (they simply carry no secondary in this table).~~
///   **CORRECTED 2026-10-14:** with no MF=6 but MF=4 + MF=5, they take
///   `acelf5`'s law and MF=4's angles, as upstream does; only a reaction with
///   neither is skipped.
/// - **Fission** (MT=18, or the partial chances MT=19/20/21/38 when those are
///   the stored representation) becomes **Law 4 from MF=5**, laboratory frame,
///   with `TYR = 19` — the ACE flag meaning *the neutron yield for this
///   reaction comes from the NU block*. See [`TYR_FISSION`].
///
/// `partials` are `(MT, Q [eV])` pairs, in MTR order.
pub fn build_emissions(tape: &Tape, mat: i32, awr: f64, partials: &[(i32, f64)]) -> Vec<Emission> {
    build_emissions_newfor(tape, mat, awr, partials, 1)
}

/// [`build_emissions`] for ACER's `newfor`: `0` stores every angular
/// distribution as the old format's 32 equally probable bins (gh:#1449).
pub fn build_emissions_newfor(tape: &Tape, mat: i32, awr: f64, partials: &[(i32, f64)], newfor: i32) -> Vec<Emission> {
    build_emissions_mode(tape, mat, awr, partials, newfor, true)
}

/// [`build_emissions_newfor`] with `topfil`'s scratch tape coded (`text`) or
/// binary, as the sign of ACER's PENDF unit sets it (gh:#1492).
pub fn build_emissions_mode(tape: &Tape, mat: i32, awr: f64, partials: &[(i32, f64)], newfor: i32, text: bool) -> Vec<Emission> {
    build_emissions_smooth(tape, mat, awr, partials, newfor, text, true)
}

/// [`build_emissions_mode`] with ACER card 6's `ismooth` (`acer.f90:163-171`):
/// `acelod` passes it to `acelf5` (the MT=18 tail above 10 MeV,
/// `acefc.f90:6816`) and `acelf6` (the LANG=2 low-energy `sqrt(E)`
/// extensions, `:7555`, `:7596`) (upstream test 28's third ACER, gh:#1369).
pub fn build_emissions_smooth(tape: &Tape, mat: i32, awr: f64, partials: &[(i32, f64)], newfor: i32, text: bool, ismooth: bool) -> Vec<Emission> {
    let mut out = Vec::new();
    for &(mt, qi) in partials {
        // FISSION FIRST, and deliberately from MF=5 rather than MF=6.
        //
        // U-235 and U-238 carry BOTH an MF=5 and an MF=6 for MT=18, and
        // upstream uses the MF=5: `acefc.f90:4398` reads
        // `call tosend(...) !skip past mf6/mt18 (for now)`. Taking MF=6 here
        // because it happens to parse would silently disagree with NJOY on the
        // fission spectrum of every major actinide.
        //
        // Handled before `neutron_yield`, which returns None for fission: the
        // yield is not a fixed multiplicity at all, it is ν̄(E) from the NU
        // block, which is exactly what TYR=19 tells the reader.
        if FISSION_MTS.contains(&mt) {
            if let Some(sec) = tape.section(mat, 5, mt) {
                // NJOY's own `acelf5`: the subsection's p(E) header, rounded
                // outgoing energies, and the MT=18 tail supplement. See
                // `crate::acer::acelf5`.
                let q_mev = crate::mixr::mix::sigfig(qi / EMEV, 7, 0);
                if let Ok(Some(entry)) = crate::acer::acelf5::acelf5(sec, mt, q_mev, TYR_FISSION, ismooth) {
                    out.push(Emission {
                        mt,
                        tyr: TYR_FISSION,
                        law: EnergyLaw::Acelf6(entry),
                        angular: fission_angular(tape, mat, mt, newfor),
                    });
                    continue;
                }
                if let Ok(law4) = super::mf5::parse_mf5_law4(sec) {
                    out.push(Emission {
                        mt,
                        tyr: TYR_FISSION,
                        law: EnergyLaw::Law4(law4),
                        angular: fission_angular(tape, mat, mt, newfor),
                    });
                }
            } else if let Some(sec) = tape.section(mat, 6, mt) {
                // No MF=5: upstream takes MF=6 for MT=18 (`acefc.f90:5916`),
                // in the laboratory system with TYR = 19 (`:7276-7277`).
                // Th-232 and Pa-233 (gh:#2249): they were written with no
                // fission law at all.
                let iza = sec.rows.first().map_or(0, |r| r[0].round() as i32);
                let q_mev = crate::mixr::mix::sigfig(qi / EMEV, 7, 0);
                if let Ok(Some(entry)) = crate::acer::acelf6::acelf6_mode(sec, mt, q_mev, iza, ismooth, text) {
                    out.push(Emission {
                        mt,
                        tyr: TYR_FISSION,
                        law: EnergyLaw::Acelf6(entry),
                        angular: fission_angular(tape, mat, mt, newfor),
                    });
                }
            }
            continue;
        }
        let Some(y) = neutron_yield(mt) else { continue };
        if (51..=90).contains(&mt) {
            // Two-body discrete level → Law 3 (CM frame ⇒ negative TYR). Its
            // angular distribution is given separately in MF=4 (→ AND block).
            // With no MF=4, a level given in MF=6 as a two-body (`LAW = 2`)
            // neutron carries its angles there; upstream reads them as a
            // regular angular distribution (`acefc.f90:5851-5876`). GitHub
            // #872: Al-27 and Si-28/29/30 give every level this way.
            let angular = match tape.section(mat, 4, mt) {
                Some(s) => parse_elastic_angular_newfor(s, newfor).ok().filter(|a| !a.is_all_isotropic()),
                None => tape
                    .section(mat, 6, mt)
                    .and_then(|s| crate::acer::acensd::parse_mf6_law2_for_acer(s).ok().flatten()),
            };
            out.push(Emission {
                mt,
                tyr: -(y as i32),
                law: law3_discrete_level(qi, awr),
                angular,
            });
        } else if let Some(sec) = tape.section(mat, 6, mt) {
            // Continuum / (n,xn): NJOY's own `acelf6` -- law 44 or 61 with the
            // evaluation's yield table and correlated angle (see
            // `crate::acer::acelf6`). `q` is the stored LQR value; the ZA
            // comes off the section's own HEAD record.
            let iza = sec.rows.first().map_or(0, |r| r[0].round() as i32);
            let q_mev = crate::mixr::mix::sigfig(qi / EMEV, 7, 0);
            if newfor == 0 {
                // Old format: `topfil` converts LAW=1 lab/CM to law 7 (gh:#1449).
                if let Ok(Some(o)) = crate::acer::acelf6::acelf6_old_format(sec, mt, q_mev, iza, ismooth) {
                    let tyr = match o.entry.tyr {
                        crate::acer::acelf6::Acelf6Tyr::Fixed(t) => t,
                        crate::acer::acelf6::Acelf6Tyr::Generalized { sign } => sign,
                    };
                    out.push(Emission { mt, tyr, law: EnergyLaw::Acelf6(o.entry), angular: Some(o.angular) });
                    continue;
                }
            }
            if let Ok(Some(entry)) = crate::acer::acelf6::acelf6_mode(sec, mt, q_mev, iza, ismooth, text) {
                let tyr = match entry.tyr {
                    crate::acer::acelf6::Acelf6Tyr::Fixed(t) => t,
                    // Placeholder sign; the builder fills in `100 + L` once
                    // the DLW layout is known.
                    crate::acer::acelf6::Acelf6Tyr::Generalized { sign } => sign,
                };
                out.push(Emission {
                    mt,
                    tyr,
                    law: EnergyLaw::Acelf6(entry),
                    angular: None,
                });
                continue;
            }
            // Fallback when `acelf6` returns nothing: the previous
            // energy-only Law 4. (~~a LAW=7 neutron subsection~~: read by
            // `acelf6` since 2026-11-09, gh:#1309.)
            if let Ok(n) = super::mf6::parse_mf6_law1_neutron(sec) {
                // A negative ACE TYR marks a centre-of-mass distribution.
                // `>= 2` because ENDF-6's LCT = 3 (first two particles in the
                // CM) also puts the emitted neutron in the CM: NJOY collapses it
                // the same way at `acefc.f90:7187` (`if (lct.gt.2) lct=2`) and
                // signs on `lct.ge.2` at `acefc.f90:5869`. **MT=18 is forced to
                // the laboratory** regardless, per `acefc.f90:7277`
                // (`if (mth.eq.18) lct=1`) — fission neutrons are emitted from a
                // moving, fragmenting system and ACE stores them lab-frame.
                let cm = n.lct >= 2 && mt != 18;
                let sign = if cm { -1 } else { 1 };
                out.push(Emission {
                    mt,
                    tyr: sign * y as i32,
                    law: EnergyLaw::Law4(n.law4),
                    angular: None,
                });
            }
        } else if let (Some(s4), Some(s5)) = (tape.section(mat, 4, mt), tape.section(mat, 5, mt)) {
            // No MF=6: angles in MF=4, energies in MF=5 (Mg-24's MT=16, 22,
            // 28 and 91 in ENDF/B-VIII.0). Upstream writes these like any
            // other reaction: TYR is the MT's multiplicity signed by MF=4's
            // own LCT (`acefc.f90:5859-5870`), the angles go to AND
            // (`acensd`), and the energy law is `acelf5` (`:5924`).
            // **ADDED 2026-10-14:** before this they were skipped, written
            // with TYR = 0, so the table emitted no neutron from them and
            // OpenMC crashed on its DLW layout.
            let ang = parse_elastic_angular_newfor(s4, newfor).ok();
            let lct = ang.as_ref().map_or(1, |a| a.lct);
            let tyr = if lct >= 2 { -(y as i32) } else { y as i32 };
            let q_mev = crate::mixr::mix::sigfig(qi / EMEV, 7, 0);
            if let Ok(Some(entry)) = crate::acer::acelf5::acelf5(s5, mt, q_mev, tyr, ismooth) {
                out.push(Emission {
                    mt,
                    tyr,
                    law: EnergyLaw::Acelf6(entry),
                    angular: ang.filter(|a| !a.is_all_isotropic()),
                });
            }
        }
    }
    // `acelod`'s inline Law 3 uses `x = (awr+1)/awr` with `awr` whatever the
    // angular loop last read (`awr=c2h`, `acefc.f90:5806`): the HEAD AWR of
    // the last producer, in MTR order, carrying MF=4 or MF=6 -- not MF=1's.
    // Evaluations differ here (U-234 ENDF/B-VIII.0: 232.0304 in MF=1/3/4,
    // 232.0300 in MF=6), and on U-234 one level's `ldat1` sits on a
    // 7th-figure rounding boundary that the difference decides. This is an
    // upstream quirk reproduced for table parity, not a physics choice; the
    // difference in the kinematics is 2e-6 relative.
    let awr_last = out
        .iter()
        .rev()
        .find_map(|e| {
            let sec = if e.mt == 18 {
                tape.section(mat, 4, 18).or_else(|| tape.section(mat, 6, 18))
            } else {
                tape.section(mat, 4, e.mt).or_else(|| tape.section(mat, 6, e.mt))
            };
            sec.and_then(|s| s.rows.first()).map(|r| r[1])
        })
        .or_else(|| tape.section(mat, 4, 2).and_then(|s| s.rows.first()).map(|r| r[1]))
        .unwrap_or(awr);
    for e in &mut out {
        if let EnergyLaw::Law3 { .. } = e.law {
            let qi = partials.iter().find(|p| p.0 == e.mt).map_or(0.0, |p| p.1);
            e.law = law3_discrete_level(qi, awr_last);
        }
    }
    out
}

/// One incident-energy outgoing-energy distribution (one row of an ACE Law 4).
#[derive(Debug, Clone)]
pub struct OutgoingEnergy {
    /// Incident neutron energy \[MeV\].
    pub e_in_mev: f64,
    /// Outgoing-energy interpolation, ACE-encoded: normally `1` (histogram) or
    /// `2` (lin-lin). When the source LIST carried leading **discrete lines**
    /// (`ND>0`, MF=6 LAW=1), this instead carries the composite ACE convention
    /// `INTT = LEP + 10·ND` (`acelf6`'s `xss(nexd)=lep+10*nd`) — use
    /// [`Self::lep`] / [`Self::nd`] rather than comparing `intt` directly when a
    /// table might have discrete lines.
    pub intt: u32,
    /// Outgoing-energy grid \[MeV\], ascending. When [`Self::nd`] `> 0` the first
    /// `nd` entries are discrete-line energies.
    pub e_out_mev: Vec<f64>,
    /// Probability on `e_out_mev`, normalised so the table integrates to 1. For
    /// `i < nd` this is a plain (dimensionless) line probability; for `i >= nd`
    /// it is a density \[1/MeV\].
    pub pdf: Vec<f64>,
    /// Cumulative distribution: `cdf[0] = 0` (implicitly, via the discrete-line
    /// sum) up to `cdf[last] = 1`.
    pub cdf: Vec<f64>,
}

impl OutgoingEnergy {
    /// The outgoing-energy interpolation law (`1` histogram, `2` lin-lin),
    /// decoded from the composite ACE `INTT = LEP + 10·ND` convention.
    pub fn lep(&self) -> u32 {
        self.intt % 10
    }

    /// Number of leading discrete lines in [`Self::e_out_mev`]/[`Self::pdf`],
    /// decoded from the composite ACE `INTT = LEP + 10·ND` convention. `0` for
    /// an ordinary continuum table.
    pub fn nd(&self) -> u32 {
        self.intt / 10
    }
}

/// An ACE **Law 4** (continuous tabular) secondary energy distribution.
///
/// Built by [`super::mf5::parse_mf5_law4`]. Holds, per incident energy, the
/// outgoing-energy pdf/cdf the transport code samples.
#[derive(Debug, Clone)]
pub struct Law4 {
    /// Incident-energy interpolation regions `(NBT, INT)` (1-based NBT). Empty ⇒
    /// a single lin-lin region (the common case; ACE stores NR=0).
    pub e_in_interp: Vec<(u32, u32)>,
    /// Per-incident-energy outgoing distributions, ascending in `e_in_mev`.
    pub incident: Vec<OutgoingEnergy>,
}

/// Build one outgoing-energy distribution from a plain (no discrete lines)
/// `(E_out, f)` LIST/TAB1: convert eV→MeV, scale the pdf to /MeV, accumulate the
/// CDF (per `intt`), and renormalise to unit total. Mirrors the per-incident-
/// energy loop in `acelf5`/`acelf6`'s `ND=0` case.
pub(super) fn build_outgoing(e_in_ev: f64, intt: u32, pairs: &[(f64, f64)]) -> OutgoingEnergy {
    let (e_out_mev, pdf, cdf) = normalize_pdf_cdf(intt, pairs);
    OutgoingEnergy {
        e_in_mev: e_in_ev / EMEV,
        intt,
        e_out_mev,
        pdf,
        cdf,
    }
}

/// Core of [`build_outgoing`], shared with `acelf6`'s LAW=7 per-cosine energy
/// tables ([`super::mf6::Law7MuTable`]): eV→MeV, pdf scaled to /MeV, CDF built
/// per `intt` (`1` histogram, `2` lin-lin), then renormalised to integrate to 1.
pub(super) fn normalize_pdf_cdf(intt: u32, pairs: &[(f64, f64)]) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let (e, p, c, _w) = normalize_pdf_cdf_weighted(intt, pairs);
    (e, p, c)
}

/// [`normalize_pdf_cdf`], additionally returning the **integral it divided
/// out** — the table's own area before renormalisation.
///
/// For a distribution that is one slice of a larger one (MF=6 LAW=7's per-cosine
/// tables), that integral is the slice's relative weight and is the only place
/// the outer variable's distribution is recorded. Discarding it silently
/// flattens that outer distribution to uniform.
pub(super) fn normalize_pdf_cdf_weighted(
    intt: u32,
    pairs: &[(f64, f64)],
) -> (Vec<f64>, Vec<f64>, Vec<f64>, f64) {
    let n = pairs.len();
    let e_out_mev: Vec<f64> = pairs.iter().map(|&(e, _)| e / EMEV).collect();
    // ENDF f is per eV; ACE wants per MeV → ×1e6.
    let mut pdf: Vec<f64> = pairs.iter().map(|&(_, f)| (f * EMEV).max(0.0)).collect();

    // CDF in E_out (still in MeV); histogram (intt=1) vs trapezoid (intt=2).
    let mut cdf = vec![0.0f64; n];
    for i in 1..n {
        let de = e_out_mev[i] - e_out_mev[i - 1];
        cdf[i] = cdf[i - 1]
            + if intt == 1 {
                pdf[i - 1] * de
            } else {
                0.5 * (pdf[i] + pdf[i - 1]) * de
            };
    }
    let area = cdf.last().copied().unwrap_or(0.0);
    // Renormalise so the distribution integrates to 1.
    if let Some(&total) = cdf.last() {
        if total > 0.0 {
            for v in &mut pdf {
                *v /= total;
            }
            for v in &mut cdf {
                *v /= total;
            }
        }
    }
    (e_out_mev, pdf, cdf, area)
}

/// Build one outgoing-energy row that mixes `nd` leading **discrete lines**
/// with a continuum tail (MF=6 LAW=1, `ND>0`) — faithful to `acelf6`'s per-`ki`
/// loop (acefc.f90 ~7674–7702) that this port previously refused
/// (`NjoyError::NotPorted("MF=6 LAW=1 with discrete lines (ND>0)")`).
///
/// `lep` is the raw (unclamped) ENDF secondary-energy interpolation law from the
/// subsection's TAB2 (`1` histogram, `2` lin-lin — `acelf6` does not handle
/// `lep∈{3,4,5}` either, in which case the continuum segments silently
/// contribute no cumulative-probability increment, exactly as upstream does).
/// `pairs` is the full `NEP`-row `(E_out [eV], f [1/eV or dimensionless])` list,
/// discrete lines first.
///
/// The discrete-line probabilities are stored as-is (no `/MeV` scaling, since
/// they are plain probabilities, not a density) and their CDF contribution is a
/// straight sum; the continuum tail is scaled to `/MeV` and integrated exactly
/// as [`normalize_pdf_cdf`] does, with **zero** width contribution across the
/// discrete→continuum boundary (`ki=nd+1` in the 1-based Fortran, `i=nd` here) —
/// matching `acelf6`'s `if (nd.gt.0.and.ki.eq.nd+1) xss(...)=xss(...)` carry-over.
/// The resulting [`OutgoingEnergy::intt`] carries the composite `LEP + 10·ND`
/// ACE encoding (see [`OutgoingEnergy::lep`] / [`OutgoingEnergy::nd`]).
pub(super) fn build_outgoing_with_discrete(
    e_in_ev: f64,
    lep: i32,
    nd: usize,
    pairs: &[(f64, f64)],
) -> OutgoingEnergy {
    let n = pairs.len();
    // Same clamp already used for the plain continuum path (acelf6 itself only
    // special-cases lep∈{1,2} in the ki-loop below; higher-order interpolation
    // laws are vanishingly rare here and this keeps ND>0 consistent with ND=0).
    let intt_continuum = if lep >= 2 { 2 } else { 1 };

    let e_out_mev: Vec<f64> = pairs.iter().map(|&(e, _)| e / EMEV).collect();
    let mut pdf = vec![0.0f64; n];
    for (i, slot) in pdf.iter_mut().enumerate() {
        let f0 = pairs[i].1;
        *slot = if i < nd { f0 } else { f0 * EMEV };
        if *slot > 0.0 && *slot < SMALL {
            *slot = SMALL;
        }
    }

    let mut cdf = vec![0.0f64; n];
    for i in 0..n {
        let prev = if i == 0 { 0.0 } else { cdf[i - 1] };
        cdf[i] = if i < nd {
            // Discrete line: a plain probability weight, summed directly.
            prev + pairs[i].1
        } else if i == nd {
            // First continuum point: no width yet, so no increment.
            prev
        } else {
            let de_ev = pairs[i].0 - pairs[i - 1].0;
            prev + if intt_continuum == 1 {
                pairs[i - 1].1 * de_ev
            } else {
                0.5 * (pairs[i - 1].1 + pairs[i].1) * de_ev
            }
        };
    }
    if let Some(&total) = cdf.last() {
        if total > 0.0 {
            for v in &mut pdf {
                *v /= total;
            }
            for v in &mut cdf {
                *v /= total;
            }
        }
    }

    OutgoingEnergy {
        e_in_mev: e_in_ev / EMEV,
        intt: (lep + 10 * nd as i32) as u32,
        e_out_mev,
        pdf,
        cdf,
    }
}

/// Reduce an ENDF interpolation table to the ACE convention: a single lin-lin
/// region (the dominant case) collapses to an empty list (ACE stores NR=0).
pub(super) fn collapse_interp(interp: &[(u32, u32)]) -> Vec<(u32, u32)> {
    if interp.len() == 1 && interp[0].1 == 2 {
        Vec::new()
    } else {
        interp.to_vec()
    }
}

/// Pick the outgoing-energy interpolation flag, clamped to {1 histogram, 2 lin-lin}
/// as ACE Law 4 requires (ENDF higher laws degrade to lin-lin, per `acelf5`).
pub(super) fn collapse_intt(interp: &[(u32, u32)]) -> u32 {
    let raw = interp.first().map(|&(_, i)| i % 10).unwrap_or(2);
    if raw > 2 {
        2
    } else {
        raw.max(1)
    }
}
