// SPDX-License-Identifier: AGPL-3.0-only
//
// Ported from OpenMC (MIT, Massachusetts Institute of Technology, UChicago
// Argonne LLC and OpenMC contributors), commit 617d35a: openmc/data/neutron.py
// (`IncidentNeutron.from_njoy`), fission_energy.py (`from_endf`, `to_hdf5`),
// function.py (`sum_functions`, `Tabulated1D.__call__`) and thermal.py
// (`ThermalScattering.from_njoy`, `from_endf`).

//! **What `from_njoy` adds to `from_ace`** (gh:#2253, gh:#2254).
//!
//! OpenMC's `from_njoy` runs NJOY, converts the ACE tables with `from_ace`,
//! then reads the other tapes. Here running NJOY is the caller's step
//! ([`crate::deck::run_deck`], on the deck `openmc.data.njoy.make_ace`
//! writes), so the entry points take the ACE table and those tapes:
//!
//! - [`IncidentNeutron::from_njoy`]: 0 K elastic from the PENDF, the fission
//!   energy release from ENDF MF=1/MT=458, MT=301 with NJOY's fission KERMA
//!   replaced, and MT=901 (local heating) from the first HEATR run.
//! - [`ThermalData::use_endf_data`]: incoherent and mixed elastic from the
//!   ENDF file in place of the ACE table's discrete form.
//!
//! One temperature per file, as one ACE table holds.

use crate::acer::read::RawAceTable;
use crate::endf::records::SectionCursor;
use crate::endf::tape::Tape;
use crate::hdf5::from_ace::{nuclide_from_ace, ATOMIC_SYMBOL};
use crate::hdf5::function1d::{Function1D, Polynomial, Tabulated1D};
use crate::hdf5::nuclide_laws::EmissionMode;
use crate::hdf5::nuclide_write::{write_as_openmc_with, NuclideData, ReactionData};
use crate::hdf5::thermal_from_ace::{Coherent, Elastic, IncoherentAnalytic, ThermalData};
use crate::NjoyError;
use hdf5_pure::GroupBuilder;
use petir::mathf::RealMath;
use std::path::Path;

fn error(message: impl Into<String>) -> NjoyError {
    NjoyError::Hdf5(message.into())
}

// ── Function1D arithmetic (`function.py`) ───────────────────────────────────

/// `np.isclose(x, end, atol=1e-14)`, whose `rtol` defaults to `1e-5`.
fn is_close(x: f64, end: f64) -> bool {
    (x - end).abs() <= 1.0e-14 + 1.0e-5 * end.abs()
}

/// `Tabulated1D.__call__` on an array element: zero outside the table, the end
/// values within `np.isclose` of the ends.
fn tabulated_value(t: &Tabulated1D, x: f64) -> f64 {
    let n = t.x.len();
    if n == 0 {
        return 0.0;
    }
    if is_close(x, t.x[n - 1]) {
        return t.y[n - 1];
    }
    if is_close(x, t.x[0]) {
        return t.y[0];
    }
    let above = t.x.partition_point(|&v| v <= x);
    if above == 0 || above >= n {
        return 0.0;
    }
    let i = above - 1;
    let law = t
        .breakpoints
        .iter()
        .zip(&t.interpolation)
        .find(|(&b, _)| (i as i64) < b - 1)
        .map_or(2, |(_, &law)| law);
    let (xi, xi1, yi, yi1) = (t.x[i], t.x[i + 1], t.y[i], t.y[i + 1]);
    match law {
        1 => yi,
        3 => yi + (x / xi).r_ln() / (xi1 / xi).r_ln() * (yi1 - yi),
        4 => yi * ((x - xi) / (xi1 - xi) * (yi1 / yi).r_ln()).r_exp(),
        5 => yi * ((x / xi).r_ln() / (xi1 / xi).r_ln() * (yi1 / yi).r_ln()).r_exp(),
        _ => yi + (x - xi) / (xi1 - xi) * (yi1 - yi),
    }
}

/// `f(x)`; a polynomial as `numpy.polynomial.polyval` evaluates it.
fn value(f: &Function1D, x: f64) -> f64 {
    match f {
        Function1D::Tabulated(t) => tabulated_value(t, x),
        Function1D::Polynomial(p) => p.coef.iter().rev().fold(0.0, |acc, c| c + acc * x),
    }
}

/// `openmc.data.sum_functions`.
///
/// # Errors
/// A tabulated term that is not lin-lin.
pub fn sum_functions(funcs: &[&Function1D]) -> Result<Function1D, NjoyError> {
    let mut x: Vec<f64> = Vec::new();
    let mut tabulated = false;
    for f in funcs {
        if let Function1D::Tabulated(t) = f {
            if t.interpolation.iter().any(|&law| law != 2) {
                return Err(error("only linear-linear tabulated functions can be combined"));
            }
            tabulated = true;
            x.extend_from_slice(&t.x);
        }
    }
    if tabulated {
        x.sort_by(f64::total_cmp);
        x.dedup();
        let y: Vec<f64> = x.iter().map(|&e| funcs.iter().fold(0.0, |acc, f| acc + value(f, e))).collect();
        let n = x.len() as i64;
        return Ok(Function1D::Tabulated(Tabulated1D { x, y, breakpoints: vec![n], interpolation: vec![2] }));
    }
    let order = funcs.iter().map(|f| match f {
        Function1D::Polynomial(p) => p.coef.len(),
        Function1D::Tabulated(_) => 0,
    });
    let mut coef = vec![0.0; order.max().unwrap_or(0)];
    for f in funcs {
        if let Function1D::Polynomial(p) = f {
            for (sum, c) in coef.iter_mut().zip(&p.coef) {
                *sum += c;
            }
        }
    }
    Ok(Function1D::Polynomial(Polynomial { coef }))
}

// ── fission energy release (`fission_energy.py`) ────────────────────────────

/// `openmc.data.FissionEnergyRelease` \[eV\], each a function of the incident
/// energy \[eV\].
#[derive(Debug, Clone, PartialEq)]
pub struct FissionEnergyRelease {
    pub fragments: Function1D,
    pub prompt_neutrons: Function1D,
    pub delayed_neutrons: Function1D,
    pub prompt_photons: Function1D,
    pub delayed_photons: Function1D,
    pub betas: Function1D,
    pub neutrinos: Function1D,
}

/// The evaluation's target: `(Z, A, LISO, LFI)` from MF=1/MT=451.
fn target(tape: &Tape, mat: i32) -> Result<(i32, i32, i32, bool), NjoyError> {
    let rows = match tape.section(mat, 1, 451) {
        Some(s) if s.rows.len() >= 2 => &s.rows,
        _ => return Err(error("the ENDF evaluation has no MF=1/MT=451")),
    };
    let za = rows[0][0].round() as i32;
    Ok((za / 1000, za % 1000, rows[1][3] as i32, rows[0][3] as i32 != 0))
}

/// The prompt (or total) neutron yield Sher-Beck's formula needs.
fn fission_nu(data: &NuclideData) -> Result<&Function1D, NjoyError> {
    let find = |mt: i32| data.reactions.iter().find(|r| r.mt == mt);
    let Some(fission) = find(18).filter(|r| !r.redundant).or_else(|| find(19)) else {
        return Err(error("IncidentNeutron data has no fission reaction"));
    };
    let mut nu = fission.products.iter().filter(|p| {
        p.particle == "neutron" && matches!(p.emission_mode, EmissionMode::Prompt | EmissionMode::Total)
    });
    match (nu.next(), nu.next()) {
        (Some(p), None) => Ok(&p.yield_),
        (None, _) => Err(error("nu data is needed for the Sher-Beck format")),
        _ => Err(error("ambiguous prompt/total nu value")),
    }
}

impl FissionEnergyRelease {
    /// `FissionEnergyRelease.from_endf(ev, incident_neutron)`.
    ///
    /// # Errors
    /// An evaluation for another nuclide, not fissionable, or without a
    /// readable MF=1/MT=458.
    pub fn from_endf(tape: &Tape, mat: i32, data: &NuclideData) -> Result<Self, NjoyError> {
        let (z, a, isomer, fissionable) = match target(tape, mat) {
            Ok(t) => t,
            Err(e) => return Err(e),
        };
        if (z, a, isomer) != (data.z, data.a, data.metastable) {
            return Err(error("the ENDF evaluation does not match the given IncidentNeutron"));
        }
        if !fissionable {
            return Err(error("the ENDF evaluation is not fissionable"));
        }
        let Some(section) = tape.section(mat, 1, 458) else {
            return Err(error("the ENDF evaluation does not have MF=1/MT=458"));
        };
        let mut cursor = SectionCursor::new(&section.rows);
        let head = match cursor.read_cont() {
            Ok(h) => h,
            Err(e) => return Err(e),
        };
        let (lfc, nfc) = (head.l2, head.n2);
        let list = match cursor.read_list() {
            Ok(l) => l,
            Err(e) => return Err(e),
        };
        let npoly = list.head.l2;
        let mut functions = Vec::with_capacity(7);
        // `_NAMES` order; 'recoverable' and 'total' (8th, 9th) are recomputed.
        for i in 0..7usize {
            let mut coef: Vec<f64> = list.data.iter().skip(2 * i).step_by(18).copied().collect();
            let Some(&zeroth) = coef.first() else {
                return Err(error("MF=1/MT=458 holds too few components"));
            };
            // ENDF/B-VII.1's second-order terms left in MeV.
            if npoly == 2 && coef.len() > 2 && coef[2].abs() * (5.0e6 * 5.0e6) > 1.0e8 {
                coef[2] /= 1.0e6;
            }
            let poly = |coef: Vec<f64>| Function1D::Polynomial(Polynomial { coef });
            let f = if npoly > 0 {
                poly(coef)
            } else {
                // Sher-Beck.
                match i {
                    4 | 5 => poly(vec![zeroth, -0.075]),
                    6 => poly(vec![zeroth, -0.105]),
                    1 => match fission_nu(data) {
                        Err(e) => return Err(e),
                        Ok(Function1D::Tabulated(nu)) => {
                            let mut f = nu.clone();
                            let first = nu.y.first().copied().unwrap_or(0.0);
                            f.y = nu
                                .x
                                .iter()
                                .zip(&nu.y)
                                .map(|(&x, &y)| zeroth + 1.307 * x - 8.07e6 * (y - first))
                                .collect();
                            Function1D::Tabulated(f)
                        }
                        Ok(Function1D::Polynomial(nu)) => {
                            let mut c = vec![zeroth, 1.307];
                            if nu.coef.len() > 1 {
                                c[1] = 1.307 - 8.07e6 * nu.coef[1];
                                c.extend(nu.coef[2..].iter().map(|c| -8.07e6 * c));
                            }
                            poly(c)
                        }
                    },
                    _ => poly(coef),
                }
            };
            functions.push(f);
        }
        if lfc == 1 {
            for _ in 0..nfc {
                let tab = match cursor.read_tab1() {
                    Ok(t) => t,
                    Err(e) => return Err(e),
                };
                let component = tab.head.l2 as usize;
                let tabulated = Function1D::Tabulated(Tabulated1D {
                    x: tab.pairs.iter().map(|p| p.0).collect(),
                    y: tab.pairs.iter().map(|p| p.1).collect(),
                    breakpoints: tab.interp.iter().map(|r| i64::from(r.0)).collect(),
                    interpolation: tab.interp.iter().map(|r| i64::from(r.1)).collect(),
                });
                // Components 8 and 9 are recomputed, not stored.
                if let Some(slot) = component.checked_sub(1).and_then(|c| functions.get_mut(c)) {
                    *slot = tabulated;
                }
            }
        }
        let mut next = functions.into_iter();
        let mut take = || next.next().ok_or_else(|| error("MF=1/MT=458 is short of components"));
        let (a, b, c, d, e, f, g) = (take(), take(), take(), take(), take(), take(), take());
        match (a, b, c, d, e, f, g) {
            (Ok(fragments), Ok(prompt_neutrons), Ok(delayed_neutrons), Ok(prompt_photons), Ok(delayed_photons), Ok(betas), Ok(neutrinos)) => {
                Ok(Self { fragments, prompt_neutrons, delayed_neutrons, prompt_photons, delayed_photons, betas, neutrinos })
            }
            _ => Err(error("MF=1/MT=458 is short of components")),
        }
    }

    /// Fragments + prompt neutrons + prompt photons − incident energy.
    ///
    /// # Errors
    /// As [`sum_functions`].
    pub fn q_prompt(&self) -> Result<Function1D, NjoyError> {
        let minus = Function1D::Polynomial(Polynomial { coef: vec![0.0, -1.0] });
        sum_functions(&[&self.fragments, &self.prompt_neutrons, &self.prompt_photons, &minus])
    }

    /// Everything but the neutrinos.
    ///
    /// # Errors
    /// As [`sum_functions`].
    pub fn recoverable(&self) -> Result<Function1D, NjoyError> {
        sum_functions(&[
            &self.fragments,
            &self.prompt_neutrons,
            &self.delayed_neutrons,
            &self.prompt_photons,
            &self.delayed_photons,
            &self.betas,
        ])
    }

    /// [`Self::recoverable`] − incident energy.
    ///
    /// # Errors
    /// As [`sum_functions`].
    pub fn q_recoverable(&self) -> Result<Function1D, NjoyError> {
        let minus = Function1D::Polynomial(Polynomial { coef: vec![0.0, -1.0] });
        match self.recoverable() {
            Ok(r) => sum_functions(&[&r, &minus]),
            Err(e) => Err(e),
        }
    }

    /// `to_hdf5`: the seven components and the two Q values.
    ///
    /// # Errors
    /// As [`sum_functions`].
    pub fn write(&self, g: &mut GroupBuilder) -> Result<(), NjoyError> {
        self.fragments.write(g, "fragments");
        self.prompt_neutrons.write(g, "prompt_neutrons");
        self.delayed_neutrons.write(g, "delayed_neutrons");
        self.prompt_photons.write(g, "prompt_photons");
        self.delayed_photons.write(g, "delayed_photons");
        self.betas.write(g, "betas");
        self.neutrinos.write(g, "neutrinos");
        match (self.q_prompt(), self.q_recoverable()) {
            (Ok(p), Ok(r)) => {
                p.write(g, "q_prompt");
                r.write(g, "q_recoverable");
                Ok(())
            }
            (Err(e), _) | (_, Err(e)) => Err(e),
        }
    }
}

// ── IncidentNeutron.from_njoy ───────────────────────────────────────────────

/// What the file holds beside `from_ace`'s reactions.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NjoyExtras {
    /// `energy["0K"]` and `reactions[2].xs["0K"]`.
    pub elastic_0k: Option<(Vec<f64>, Vec<f64>)>,
    /// `fission_energy`.
    pub fission_energy: Option<FissionEnergyRelease>,
}

/// The tapes `openmc.data.njoy.make_ace`'s deck leaves behind.
#[derive(Debug, Clone)]
pub struct NjoyTapes {
    /// The evaluation (`tape20`).
    pub endf: Tape,
    /// RECONR's 0 K output (`tape21`).
    pub pendf: Tape,
    /// The second HEATR run, whose fission KERMA is replaced in MT=301.
    pub heatr: Tape,
    /// The first HEATR run (photons deposited locally).
    pub heatr_local: Tape,
}

/// `openmc.data.IncidentNeutron`, as far as its HDF5 file needs.
#[derive(Debug, Clone, PartialEq)]
pub struct IncidentNeutron {
    /// What `from_ace` read, with MT=301 corrected and MT=901 added.
    pub data: NuclideData,
    /// What NJOY's other tapes and the evaluation add.
    pub extras: NjoyExtras,
}

/// The first material's MF=3 `mt` as a TAB1.
fn file3(tape: &Tape, mt: i32) -> Result<Tabulated1D, NjoyError> {
    let Some(section) = tape.materials().first().and_then(|&mat| tape.section(mat, 3, mt)) else {
        return Err(error(format!("a tape has no MF=3/MT={mt}")));
    };
    let mut cursor = SectionCursor::new(&section.rows);
    match cursor.read_cont().and_then(|_| cursor.read_tab1()) {
        Ok(tab) => Ok(Tabulated1D {
            x: tab.pairs.iter().map(|p| p.0).collect(),
            y: tab.pairs.iter().map(|p| p.1).collect(),
            breakpoints: tab.interp.iter().map(|r| i64::from(r.0)).collect(),
            interpolation: tab.interp.iter().map(|r| i64::from(r.1)).collect(),
        }),
        Err(e) => Err(e),
    }
}

/// A reaction's cross section as a function of energy (`xs[T]`).
fn xs_of(data: &NuclideData, mt: i32) -> Result<Tabulated1D, NjoyError> {
    let found = data.reactions.iter().find(|r| r.mt == mt);
    let Some((r, x)) = found.and_then(|r| data.energy.get(r.threshold_idx as usize..).map(|x| (r, x))) else {
        return Err(error(format!("no MT={mt} in the ACE data")));
    };
    let n = x.len() as i64;
    Ok(Tabulated1D { x: x.to_vec(), y: r.xs.clone(), breakpoints: vec![n], interpolation: vec![2] })
}

/// `from_njoy`'s two heating reactions: MT=301's `xs` corrected in place, and
/// the returned MT=901.
fn heating(
    data: &mut NuclideData,
    release: Option<&FissionEnergyRelease>,
    heatr: &Tape,
    heatr_local: &Tape,
) -> Result<ReactionData, NjoyError> {
    let kerma = match xs_of(data, 301) {
        Ok(k) => k,
        Err(e) => return Err(e),
    };
    let local = match file3(heatr_local, 301) {
        Ok(t) => t,
        Err(e) => return Err(e),
    };
    let mut local_y: Vec<f64> = kerma.x.iter().map(|&e| tabulated_value(&local, e)).collect();
    if let Some(f) = release {
        let tapes = (xs_of(data, 18), file3(heatr, 318), file3(heatr_local, 318));
        let (fission, kf, kf_local) = match tapes {
            (Ok(a), Ok(b), Ok(c)) => (a, b, c),
            (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => return Err(e),
        };
        let mut corrected = kerma.y.clone();
        for (i, &e) in kerma.x.iter().enumerate() {
            let sigma = tabulated_value(&fission, e);
            let (fragments, betas) = (value(&f.fragments, e), value(&f.betas, e));
            corrected[i] = corrected[i] - tabulated_value(&kf, e) + (fragments + betas) * sigma;
            let deposited = fragments + value(&f.prompt_photons, e) + value(&f.delayed_photons, e) + betas;
            local_y[i] = local_y[i] - tabulated_value(&kf_local, e) + deposited * sigma;
        }
        if let Some(r) = data.reactions.iter_mut().find(|r| r.mt == 301) {
            r.xs = corrected;
        }
    }
    Ok(ReactionData {
        mt: 901,
        q_value: 0.0,
        center_of_mass: true,
        xs: local_y,
        threshold_idx: 0,
        redundant: true,
        products: Vec::new(),
    })
}

impl IncidentNeutron {
    /// `IncidentNeutron.from_njoy`, from the ACE table and the tapes of the
    /// run that made it (see the module documentation).
    ///
    /// # Errors
    /// A table or tape that does not read, or lacks what upstream reads.
    pub fn from_njoy(ace: &RawAceTable, tapes: &NjoyTapes) -> Result<Self, NjoyError> {
        let mut data = match nuclide_from_ace(ace) {
            Ok(d) => d,
            Err(e) => return Err(e),
        };
        let Some(&mat) = tapes.endf.materials().first() else {
            return Err(error("the ENDF tape holds no material"));
        };
        let (z, a, isomer, _) = match target(&tapes.endf, mat) {
            Ok(t) => t,
            Err(e) => return Err(e),
        };
        // `data.name = ev.gnds_name`.
        if let Some(symbol) = usize::try_from(z).ok().and_then(|z| ATOMIC_SYMBOL.get(z)) {
            data.name = if isomer > 0 { format!("{symbol}{a}_m{isomer}") } else { format!("{symbol}{a}") };
        }
        let elastic = match file3(&tapes.pendf, 2) {
            Ok(t) => t,
            Err(e) => return Err(e),
        };
        let fission_energy = if tapes.endf.section(mat, 1, 458).is_some() {
            match FissionEnergyRelease::from_endf(&tapes.endf, mat, &data) {
                Ok(f) => Some(f),
                Err(e) => return Err(e),
            }
        } else {
            None
        };
        let local = match heating(&mut data, fission_energy.as_ref(), &tapes.heatr, &tapes.heatr_local) {
            Ok(r) => r,
            Err(e) => return Err(e),
        };
        data.reactions.push(local);
        let extras = NjoyExtras { elastic_0k: Some((elastic.x, elastic.y)), fission_energy };
        Ok(Self { data, extras })
    }

    /// `export_to_hdf5`.
    ///
    /// # Errors
    /// As [`crate::hdf5::nuclide_write::write_nuclide_as_openmc`].
    pub fn export_to_hdf5<P: AsRef<Path>>(&self, path: P) -> Result<(), NjoyError> {
        write_as_openmc_with(path.as_ref(), &self.data, &self.extras)
    }
}

// ── ThermalScattering.from_njoy(use_endf_data=True) ─────────────────────────

impl ThermalData {
    /// Replace incoherent and mixed elastic with the ENDF file's analytic
    /// form, as `ThermalScattering.from_njoy` does with `use_endf_data=True`
    /// (upstream's default). Coherent-only elastic is left as the ACE table
    /// has it.
    ///
    /// `divide_incoherent_elastic` divides the bound cross section by the
    /// number of principal atoms (upstream's default is `false`; OpenMC's
    /// official ENDF/B-VIII.0 library was made with `true`).
    ///
    /// # Errors
    /// An evaluation whose MF=7 does not read, or has no incoherent elastic
    /// entry at this temperature.
    pub fn use_endf_data(&mut self, tape: &Tape, divide_incoherent_elastic: bool) -> Result<(), NjoyError> {
        let Some(&mat) = tape.materials().first() else {
            return Err(error("the ENDF tape holds no material"));
        };
        if tape.section(mat, 7, 2).is_none() {
            return Ok(());
        }
        let law = match crate::thermr::mf7::parse_mf7(tape, mat) {
            Ok(l) => l,
            Err(e) => return Err(e),
        };
        let Some(incoherent) = law.incoherent_elastic else {
            return Ok(());
        };
        let natom = if divide_incoherent_elastic {
            let Some(section) = tape.section(mat, 7, 4) else {
                return Err(error("no MF=7/MT=4 in the thermal evaluation"));
            };
            let mut cursor = SectionCursor::new(&section.rows);
            match cursor.read_cont().and_then(|_| cursor.read_list()) {
                Ok(list) => match list.data.get(5) {
                    Some(&m) => m,
                    None => return Err(error("MF=7/MT=4 holds no M0")),
                },
                Err(e) => return Err(e),
            }
        } else {
            1.0
        };
        // `xs[_temperature_str(T)]`.
        let label = |t: f64| format!("{}K", t.round_ties_even() as i64);
        let Some(&(_, debye_waller)) = incoherent.wp_of_t.iter().find(|p| label(p.0) == self.temperature) else {
            return Err(error(format!("no incoherent elastic at {}", self.temperature)));
        };
        let analytic = IncoherentAnalytic { bound_xs: incoherent.sb / natom, debye_waller };
        self.elastic = Some(match &law.coherent_elastic {
            None => Elastic::IncoherentEndf(analytic),
            Some(c) => {
                let Some(j) = c.temperatures_k.iter().position(|&t| label(t) == self.temperature) else {
                    return Err(error(format!("no coherent elastic at {}", self.temperature)));
                };
                let coherent = Coherent { bragg_edges: c.bragg_energies_ev.clone(), factors: c.s_tables[j].clone() };
                Elastic::MixedEndf(coherent, analytic)
            }
        });
        Ok(())
    }
}
