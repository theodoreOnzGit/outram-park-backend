// SPDX-License-Identifier: AGPL-3.0-only
//
// Ported from OpenMC (MIT, Massachusetts Institute of Technology, UChicago
// Argonne LLC and OpenMC contributors), commit 617d35a: openmc/data/neutron.py
// (`from_ace`, `get_reaction_components`, `_get_redundant_reaction`),
// reaction.py (`from_ace`, `_get_photon_products_ace`), angle_energy.py,
// angle_distribution.py, energy_distribution.py, correlated.py,
// kalbach_mann.py, nbody.py, function.py (`Tabulated1D`) and ace.py
// (`get_metadata`).

//! **A continuous-energy neutron ACE table as OpenMC converts it** to the
//! data of its HDF5 file (gh:#2234).
//!
//! `write_nuclide(path, &nuclide_from_ace(&table)?)` is the counterpart of
//! `openmc.data.IncidentNeutron.from_ace(t).export_to_hdf5(path)`.
//!
//! The `XSS` words are read here in upstream's order and with upstream's unit
//! conversions, not through [`crate::acer::ce_laws`], whose decoders convert
//! into this crate's own shapes: a bit-for-bit comparison needs upstream's
//! arithmetic.
//!
//! **Not ported:** photon-atomic and other classes. A tabulated ν̄ or
//! delayed-group probability that is neither histogram nor lin-lin, where it
//! has to be evaluated, is refused.

use crate::acer::read::RawAceTable;
use crate::hdf5::function1d::{Function1D, Polynomial, Tabulated1D};
use crate::hdf5::nuclide_laws::{
    AngleDistribution, AngleEnergy, CosineRow, EmissionMode, EnergyDist, EnergyOutRow, Product,
    TabulatedEnergyOut, UrrTables,
};
use crate::hdf5::nuclide_write::{NuclideData, ReactionData};
use crate::NjoyError;
use petir::mathf::RealMath;
use std::cell::RefCell;
use std::collections::BTreeMap;

pub(super) const EV_PER_MEV: f64 = 1.0e6;
/// `openmc.data.K_BOLTZMANN` \[eV/K\].
pub(super) const K_BOLTZMANN: f64 = 8.617333262e-05;

pub(super) const ATOMIC_SYMBOL: [&str; 119] = [
    "n", "H", "He", "Li", "Be", "B", "C", "N", "O", "F", "Ne", "Na", "Mg", "Al", "Si", "P", "S",
    "Cl", "Ar", "K", "Ca", "Sc", "Ti", "V", "Cr", "Mn", "Fe", "Co", "Ni", "Cu", "Zn", "Ga", "Ge",
    "As", "Se", "Br", "Kr", "Rb", "Sr", "Y", "Zr", "Nb", "Mo", "Tc", "Ru", "Rh", "Pd", "Ag", "Cd",
    "In", "Sn", "Sb", "Te", "I", "Xe", "Cs", "Ba", "La", "Ce", "Pr", "Nd", "Pm", "Sm", "Eu", "Gd",
    "Tb", "Dy", "Ho", "Er", "Tm", "Yb", "Lu", "Hf", "Ta", "W", "Re", "Os", "Ir", "Pt", "Au", "Hg",
    "Tl", "Pb", "Bi", "Po", "At", "Rn", "Fr", "Ra", "Ac", "Th", "Pa", "U", "Np", "Pu", "Am", "Cm",
    "Bk", "Cf", "Es", "Fm", "Md", "No", "Lr", "Rf", "Db", "Sg", "Bh", "Hs", "Mt", "Ds", "Rg",
    "Cn", "Nh", "Fl", "Mc", "Lv", "Ts", "Og",
];

/// The table, addressed as upstream addresses it: 1-based `NXS`, `JXS` and
/// `XSS`. Every reader returns `None` on a word outside the table or on
/// something not ported, and records why.
pub(super) struct Ace {
    pub(super) t: RawAceTable,
    why: RefCell<Option<String>>,
}

impl Ace {
    pub(super) fn new(t: &RawAceTable) -> Self {
        Ace { t: t.clone(), why: RefCell::new(None) }
    }

    /// The error for a conversion that returned `None`.
    pub(super) fn error(self) -> NjoyError {
        NjoyError::Hdf5(format!(
            "converting ACE {}: {}",
            self.t.header.zaid,
            self.why.into_inner().unwrap_or_else(|| "a locator or count is inconsistent".into())
        ))
    }

    /// Record why the conversion stops (the first reason is kept).
    pub(super) fn refuse<T>(&self, message: String) -> Option<T> {
        self.why.borrow_mut().get_or_insert(message);
        None
    }

    pub(super) fn nxs(&self, k: usize) -> usize {
        usize::try_from(self.t.nxs[k - 1]).unwrap_or(0)
    }

    pub(super) fn jxs(&self, k: usize) -> usize {
        usize::try_from(self.t.jxs[k - 1]).unwrap_or(0)
    }

    pub(super) fn span(&self, at: usize, n: usize) -> Option<Vec<f64>> {
        match at.checked_sub(1).and_then(|lo| self.t.xss.get(lo..lo.checked_add(n)?)) {
            Some(words) => Some(words.to_vec()),
            None => self.refuse(format!("{n} words at XSS({at}) run past the table")),
        }
    }

    pub(super) fn x(&self, at: usize) -> Option<f64> {
        self.span(at, 1).map(|w| w[0])
    }

    pub(super) fn int(&self, at: usize) -> Option<i64> {
        self.x(at).map(|v| v as i64)
    }

    /// A locator or count: a non-negative integer word.
    pub(super) fn uint(&self, at: usize) -> Option<usize> {
        let v = self.int(at)?;
        match usize::try_from(v) {
            Ok(u) => Some(u),
            Err(_) => self.refuse(format!("XSS({at}) is negative: {v}")),
        }
    }

    /// `n` words at `at`, MeV converted to eV.
    pub(super) fn ev(&self, at: usize, n: usize) -> Option<Vec<f64>> {
        let mut words = self.span(at, n)?;
        for w in &mut words {
            *w *= EV_PER_MEV;
        }
        Some(words)
    }

    fn ints(&self, at: usize, n: usize) -> Option<Vec<i64>> {
        Some(self.span(at, n)?.iter().map(|&v| v as i64).collect())
    }

    /// `Tabulated1D.from_ace`, returning also the index after it. `x` is
    /// converted to eV; `y` is as stored.
    pub(super) fn tab1(&self, at: usize) -> Option<(Tabulated1D, usize)> {
        let n_regions = self.uint(at)?;
        let n_pairs = self.uint(at + 1 + 2 * n_regions)?;
        let (breakpoints, interpolation) = if n_regions > 0 {
            (self.ints(at + 1, n_regions)?, self.ints(at + 1 + n_regions, n_regions)?)
        } else {
            (vec![n_pairs as i64], vec![2])
        };
        let base = at + 2 + 2 * n_regions;
        let x = self.ev(base, n_pairs)?;
        let y = self.span(base + n_pairs, n_pairs)?;
        Some((Tabulated1D { x, y, breakpoints, interpolation }, base + 2 * n_pairs))
    }

    /// `AngleDistribution.from_ace`.
    fn angle(&self, block: usize, start: usize) -> Option<AngleDistribution> {
        let mut at = block + start - 1;
        let n = self.uint(at)?;
        at += 1;
        let energy = self.ev(at, n)?;
        let locators = self.ints(at + n, n)?;
        let mut out = AngleDistribution { energy, mu: vec![], p: vec![], c: vec![], interpolation: vec![] };
        for lc in locators {
            let at = block + usize::try_from(lc.unsigned_abs()).ok()?;
            if lc > 0 {
                // 32 equiprobable bins.
                let cos = self.span(at - 1, 33)?;
                let mut pdf: Vec<f64> = cos.windows(2).map(|w| 1.0 / (32.0 * (w[1] - w[0]))).collect();
                pdf.push(0.0);
                out.mu.push(cos);
                out.p.push(pdf);
                out.c.push((0..33).map(|i| f64::from(i) / 32.0).collect());
                out.interpolation.push(1);
            } else if lc < 0 {
                let intt = self.int(at - 1)?;
                let points = self.uint(at)?;
                out.mu.push(self.span(at + 1, points)?);
                out.p.push(self.span(at + 1 + points, points)?);
                out.c.push(self.span(at + 1 + 2 * points, points)?);
                out.interpolation.push(if intt == 1 { 1 } else { 2 });
            } else {
                push_isotropic(&mut out);
            }
        }
        Some(out)
    }

    /// The incident-grid header the three tabulated laws share: interpolation
    /// regions, incident energies and each one's locator.
    fn incident(&self, at: usize) -> Option<(TabulatedEnergyOut, Vec<usize>)> {
        let n_regions = self.uint(at)?;
        let n = self.uint(at + 1 + 2 * n_regions)?;
        let (breakpoints, interpolation) = if n_regions > 0 {
            (self.ints(at + 1, n_regions)?, self.ints(at + 1 + n_regions, n_regions)?)
        } else {
            (vec![n as i64], vec![2])
        };
        let base = at + 2 + 2 * n_regions;
        let energy = self.ev(base, n)?;
        let locators = self.ints(base + n, n)?.iter().map(|&l| usize::try_from(l).ok()).collect::<Option<Vec<_>>>()?;
        Some((TabulatedEnergyOut { energy, breakpoints, interpolation, rows: vec![] }, locators))
    }

    /// One incident energy's outgoing table: `columns` rows of `n` words,
    /// whose first three are energy, density and cumulative. Returns the row
    /// and the columns after the third.
    fn outgoing(&self, at: usize, columns: usize) -> Option<(EnergyOutRow, Vec<Vec<f64>>)> {
        let code = self.int(at)?;
        let discrete = code / 10;
        let mut intt = code % 10;
        if intt != 1 && intt != 2 {
            intt = 2;
        }
        let n = self.uint(at + 1)?;
        let base = at + 2;
        let e_out = self.ev(base, n)?;
        let mut p = self.span(base + n, n)?;
        let c = self.span(base + 2 * n, n)?;
        // Only the continuous part's density is per MeV.
        for v in p.iter_mut().skip(usize::try_from(discrete).ok()?) {
            *v /= EV_PER_MEV;
        }
        // An all-discrete table is written as histogram.
        let interpolation = if discrete > 0 && discrete as usize == n { 1 } else { intt };
        let mut rest = Vec::new();
        for column in 3..columns {
            rest.push(self.span(base + column * n, n)?);
        }
        let row = EnergyOutRow {
            e_out,
            p,
            c,
            interpolation,
            n_discrete_lines: discrete,
            kalbach_r: vec![],
            kalbach_a: vec![],
            cosines: vec![],
        };
        Some((row, rest))
    }

    /// `AngleEnergy.from_ace`: the law whose header is at `start` of `block`.
    fn law(&self, block: usize, start: usize, q_value: f64) -> Option<AngleEnergy> {
        let header = block + start - 1;
        let law = self.int(header + 1)?;
        let data = self.uint(header + 2)?;
        let at = block + data - 1;
        let energy_only = |energy| Some(AngleEnergy::Uncorrelated { angle: None, energy: Some(energy) });
        match law {
            2 => energy_only(EnergyDist::DiscretePhoton {
                primary_flag: i32::try_from(self.int(at)?).ok()?,
                energy: self.x(at + 1)? * EV_PER_MEV,
                atomic_weight_ratio: self.t.header.awr,
            }),
            3 | 33 => energy_only(EnergyDist::Level {
                threshold: self.x(at)? * EV_PER_MEV,
                mass_ratio: self.x(at + 1)?,
            }),
            4 => {
                let (mut table, locators) = self.incident(at)?;
                for l in locators {
                    table.rows.push(self.outgoing(block + l - 1, 3)?.0);
                }
                energy_only(EnergyDist::Continuous(table))
            }
            7 | 9 => {
                let (mut theta, next) = self.tab1(at)?;
                for y in &mut theta.y {
                    *y *= EV_PER_MEV;
                }
                let u = self.x(next)? * EV_PER_MEV;
                energy_only(if law == 7 {
                    EnergyDist::Maxwell { u, theta }
                } else {
                    EnergyDist::Evaporation { u, theta }
                })
            }
            11 => {
                let (mut a, next) = self.tab1(at)?;
                for y in &mut a.y {
                    *y *= EV_PER_MEV;
                }
                let (mut b, next) = self.tab1(next)?;
                for y in &mut b.y {
                    *y /= EV_PER_MEV;
                }
                energy_only(EnergyDist::Watt { u: self.x(next)? * EV_PER_MEV, a, b })
            }
            44 => {
                let (mut table, locators) = self.incident(at)?;
                for l in locators {
                    let (mut row, mut rest) = self.outgoing(block + l - 1, 5)?;
                    row.kalbach_a = rest.pop()?;
                    row.kalbach_r = rest.pop()?;
                    table.rows.push(row);
                }
                Some(AngleEnergy::KalbachMann(table))
            }
            61 => {
                let (mut table, locators) = self.incident(at)?;
                for l in locators {
                    let (mut row, mut rest) = self.outgoing(block + l - 1, 4)?;
                    for lc in rest.pop()? {
                        let lc = lc as i64;
                        row.cosines.push(if lc > 0 {
                            let at = block + usize::try_from(lc).ok()? - 1;
                            let intt = self.int(at)?;
                            let n = self.uint(at + 1)?;
                            CosineRow {
                                mu: self.span(at + 2, n)?,
                                p: self.span(at + 2 + n, n)?,
                                c: self.span(at + 2 + 2 * n, n)?,
                                interpolation: if intt == 1 { 1 } else { 2 },
                            }
                        } else {
                            CosineRow { mu: vec![-1.0, 1.0], p: vec![0.5, 0.5], c: vec![0.0, 1.0], interpolation: 1 }
                        });
                    }
                    table.rows.push(row);
                }
                Some(AngleEnergy::Correlated(table))
            }
            66 => Some(AngleEnergy::NBody {
                n_particles: i32::try_from(self.int(at)?).ok()?,
                total_mass: self.x(at + 1)?,
                atomic_weight_ratio: self.t.header.awr,
                q_value,
            }),
            other => self.refuse(format!("unsupported ACE secondary energy distribution law {other}")),
        }
    }

    /// A ν̄ at `at`: `LNU = 1` polynomial or `LNU = 2` table.
    fn nu(&self, at: usize) -> Option<Function1D> {
        match self.int(at)? {
            1 => {
                let n = self.uint(at + 1)?;
                let mut coef = self.span(at + 2, n)?;
                for (i, c) in coef.iter_mut().enumerate() {
                    *c *= EV_PER_MEV.r_powf(-(i as f64));
                }
                Some(Function1D::Polynomial(Polynomial { coef }))
            }
            2 => Some(Function1D::Tabulated(self.tab1(at + 1)?.0)),
            other => self.refuse(format!("unknown LNU {other}")),
        }
    }

    /// `_get_fission_products_ace`: the prompt (or total) neutron, then the
    /// delayed groups; and the derived total neutron, if the table has both.
    fn fission_products(&self) -> Option<(Vec<Product>, Option<Product>)> {
        let at = self.jxs(2);
        if at == 0 {
            return self.refuse("a fission reaction but no NU block".into());
        }
        let delayed_at = self.jxs(24);
        let nu_product = |mode, yield_| {
            let mut p = neutron_product(yield_);
            p.emission_mode = mode;
            p
        };
        let first = self.x(at)?;
        let (prompt, total) = if first > 0.0 {
            let mode = if delayed_at > 0 { EmissionMode::Prompt } else { EmissionMode::Total };
            (nu_product(mode, self.nu(at)?), None)
        } else if first < 0.0 {
            let prompt = nu_product(EmissionMode::Prompt, self.nu(at + 1)?);
            let second = at + first.abs() as usize + 1;
            (prompt, Some(nu_product(EmissionMode::Total, self.nu(second)?)))
        } else {
            return self.refuse("an empty NU block".into());
        };
        let mut products = vec![prompt];
        if delayed_at == 0 {
            return Some((products, total));
        }
        let delayed = self.tab1(delayed_at + 1)?.0;
        let mut at = self.jxs(25);
        let mut total_probability = 0.0;
        for group in 0..self.nxs(8) {
            let decay_rate = self.x(at)? * 1.0e8;
            let probability = self.tab1(at + 1)?.0;
            let y0 = *probability.y.first()?;
            let yield_ = if probability.y.iter().all(|&y| y == y0) {
                let mut t = delayed.clone();
                for y in &mut t.y {
                    *y *= y0;
                }
                total_probability += y0;
                t
            } else {
                // The union grid, within both functions' range.
                let max = delayed.x.last()?.min(*probability.x.last()?);
                let mut x: Vec<f64> = delayed.x.iter().chain(&probability.x).copied().filter(|&e| e <= max).collect();
                x.sort_by(f64::total_cmp);
                x.dedup();
                let mut y = Vec::with_capacity(x.len());
                for &e in &x {
                    y.push(self.eval(&delayed, e)? * self.eval(&probability, e)?);
                }
                let n = x.len() as i64;
                Tabulated1D { x, y, breakpoints: vec![n], interpolation: vec![2] }
            };
            let n_regions = self.uint(at + 1)?;
            let n_points = self.uint(at + 2 + 2 * n_regions)?;
            at += 3 + 2 * n_regions + 2 * n_points;
            let start = self.uint(self.jxs(26) + group)?;
            let mut product = nu_product(EmissionMode::Delayed, Function1D::Tabulated(yield_));
            product.decay_rate = decay_rate;
            product.distribution.push(self.law(self.jxs(27), start, 0.0)?);
            products.push(product);
        }
        // The ACE group probabilities do not sum to exactly one.
        if total_probability > 0.0 {
            for p in products.iter_mut().skip(1) {
                match &mut p.yield_ {
                    Function1D::Tabulated(t) => {
                        for y in &mut t.y {
                            *y /= total_probability;
                        }
                    }
                    Function1D::Polynomial(_) => return self.refuse("a polynomial delayed yield".into()),
                }
            }
        }
        Some((products, total))
    }

    /// `Tabulated1D.__call__` for histogram and lin-lin regions.
    fn eval(&self, f: &Tabulated1D, e: f64) -> Option<f64> {
        let above = f.x.partition_point(|&v| v <= e);
        let mut y = 0.0;
        if above > 0 && above < f.x.len() {
            let i = above - 1;
            let region = f.breakpoints.iter().position(|&b| (i as i64) < b - 1)?;
            y = match *f.interpolation.get(region)? {
                1 => f.y[i],
                2 => f.y[i] + (e - f.x[i]) / (f.x[i + 1] - f.x[i]) * (f.y[i + 1] - f.y[i]),
                other => return self.refuse(format!("evaluating interpolation law {other} is not ported")),
            };
        }
        let close = |b: f64| (e - b).abs() <= 1e-14 + 1e-5 * b.abs();
        if close(*f.x.first()?) {
            y = *f.y.first()?;
        }
        if close(*f.x.last()?) {
            y = *f.y.last()?;
        }
        Some(y)
    }

    /// `_get_photon_products_ace`.
    fn photons(&self, mt: i32, xs: &Xs, grid: &[f64]) -> Option<Vec<Product>> {
        let mut out = Vec::new();
        for i in 0..self.nxs(6) {
            let mtrp = self.int(self.jxs(13) + i)?;
            if mtrp / 1000 != i64::from(mt) {
                continue;
            }
            let loca = self.uint(self.jxs(14) + i)?;
            let at = self.jxs(15) + loca - 1;
            let yield_ = match self.int(at)? {
                12 | 16 => self.tab1(at + 2)?.0,
                13 => {
                    let first = self.uint(at + 1)?.checked_sub(1)?;
                    let n = self.uint(at + 2)?;
                    let energy = grid.get(first..first + n)?.to_vec();
                    let production = self.span(at + 3, n)?;
                    let mut y = vec![0.0; n];
                    for ((y, &e), p) in y.iter_mut().zip(&energy).zip(production) {
                        let neutron = xs.at(grid, e);
                        if neutron > 0.0 {
                            *y = p / neutron;
                        }
                    }
                    Tabulated1D { x: energy, y, breakpoints: vec![n as i64], interpolation: vec![2] }
                }
                other => return self.refuse(format!("photon MFTYPE must be 12, 13, 16, got {other}")),
            };
            let start = self.uint(self.jxs(18) + i)?;
            let mut distribution = self.law(self.jxs(19), start, 0.0)?;
            let loc = self.uint(self.jxs(16) + i)?;
            let angle = if loc == 0 {
                let mut a = AngleDistribution {
                    energy: vec![*yield_.x.first()?, *yield_.x.last()?],
                    mu: vec![],
                    p: vec![],
                    c: vec![],
                    interpolation: vec![],
                };
                push_isotropic(&mut a);
                push_isotropic(&mut a);
                a
            } else {
                self.angle(self.jxs(17), loc)?
            };
            match &mut distribution {
                AngleEnergy::Uncorrelated { angle: slot, .. } => *slot = Some(angle),
                AngleEnergy::Correlated(_) | AngleEnergy::KalbachMann(_) | AngleEnergy::NBody { .. } => {
                    return self.refuse(format!("a photon of MT={mt} has a correlated distribution"));
                }
            }
            out.push(Product {
                particle: "photon".into(),
                emission_mode: EmissionMode::Prompt,
                decay_rate: 0.0,
                yield_: Function1D::Tabulated(yield_),
                distribution: vec![distribution],
                applicability: vec![],
            });
        }
        Some(out)
    }

    /// `Reaction.from_ace`; `i = 0` is elastic scattering.
    fn reaction(&self, i: usize, grid: &[f64]) -> Option<(i32, Reaction, Option<Product>)> {
        let n_grid = grid.len();
        let has_neutron = i < self.nxs(5) + 1;
        let mut derived = None;
        let mut delayed_groups = Vec::new();
        let (mt, mut rx, neutron) = if i > 0 {
            let mt = i32::try_from(self.int(self.jxs(3) + i - 1)?).ok()?;
            let q_value = self.x(self.jxs(4) + i - 1)? * EV_PER_MEV;
            let loc = self.uint(self.jxs(6) + i - 1)?;
            let first = self.uint(self.jxs(7) + loc - 1)?.checked_sub(1)?;
            let n = self.uint(self.jxs(7) + loc)?;
            if first + n > n_grid {
                return self.refuse(format!("MT={mt} runs past the energy grid"));
            }
            let mut y = self.span(self.jxs(7) + loc + 1, n)?;
            if mt == 444 {
                for v in &mut y {
                    *v *= EV_PER_MEV;
                }
            }
            clip_negative(&mut y);
            let ty = self.int(self.jxs(5) + i - 1)?;
            let rx = Reaction { q_value, center_of_mass: ty < 0, redundant: false, xs: Xs { first, y }, products: vec![] };
            let mut neutron = None;
            if has_neutron {
                // The laws below belong to the first product; delayed groups
                // carry their own.
                let (mut others, mut product) = if ty == 19 {
                    let (mut products, total) = self.fission_products()?;
                    derived = total;
                    let first = products.remove(0);
                    (products, first)
                } else {
                    let yield_ = if ty.unsigned_abs() > 100 {
                        let at = self.jxs(11) + usize::try_from(ty.unsigned_abs()).ok()? - 101;
                        Function1D::Tabulated(self.tab1(at)?.0)
                    } else {
                        Function1D::Polynomial(Polynomial { coef: vec![ty.unsigned_abs() as f64] })
                    };
                    (vec![], neutron_product(yield_))
                };
                let mut lnw = self.uint(self.jxs(10) + i - 1)?;
                while lnw > 0 {
                    product.applicability.push(self.tab1(self.jxs(11) + lnw + 2)?.0);
                    product.distribution.push(self.law(self.jxs(11), lnw, q_value)?);
                    lnw = self.uint(self.jxs(11) + lnw - 1)?;
                }
                neutron = Some(product);
                delayed_groups.append(&mut others);
            }
            (mt, rx, neutron)
        } else {
            let mut y = self.span(self.jxs(1) + 3 * n_grid, n_grid)?;
            clip_negative(&mut y);
            let mut product = neutron_product(Function1D::Polynomial(Polynomial { coef: vec![1.0] }));
            product.distribution.push(AngleEnergy::Uncorrelated { angle: None, energy: None });
            let rx = Reaction { q_value: 0.0, center_of_mass: true, redundant: false, xs: Xs { first: 0, y }, products: vec![] };
            (2, rx, Some(product))
        };
        if let Some(mut product) = neutron {
            let loc = self.int(self.jxs(8) + i)?;
            // Negative: the angle is part of the product's own law.
            let angle = if loc < 0 {
                None
            } else if loc == 0 {
                let mut a = AngleDistribution {
                    energy: vec![0.0, *grid.last()?],
                    mu: vec![],
                    p: vec![],
                    c: vec![],
                    interpolation: vec![],
                };
                push_isotropic(&mut a);
                push_isotropic(&mut a);
                Some(a)
            } else {
                Some(self.angle(self.jxs(9), usize::try_from(loc).ok()?)?)
            };
            if let Some(angle) = angle {
                for d in &mut product.distribution {
                    if let AngleEnergy::Uncorrelated { angle: slot, .. } = d {
                        *slot = Some(angle.clone());
                    }
                }
            }
            rx.products.push(product);
        }
        rx.products.append(&mut delayed_groups);
        rx.products.extend(self.photons(mt, &rx.xs, grid)?);
        Some((mt, rx, derived))
    }

    /// `IncidentNeutron.from_ace`.
    fn nuclide(&self) -> Option<NuclideData> {
        let t = &self.t;
        let zaid = &t.header.zaid;
        let (number, class) = zaid.split_once('.')?;
        if !class.ends_with('c') {
            return self.refuse(format!("{zaid} is not a continuous-energy neutron table"));
        }
        let zaid: i64 = match number.parse() {
            Ok(v) => v,
            Err(e) => return self.refuse(format!("ZAID {number}: {e}")),
        };
        // `get_metadata`, the NNDC scheme.
        let z = zaid / 1000;
        let mut a = zaid % 1000;
        let metastable = i32::from(a > 300);
        while a > 3 * z {
            a -= 100;
        }
        let symbol = ATOMIC_SYMBOL.get(usize::try_from(z).ok()?)?;
        let name = if metastable > 0 { format!("{symbol}{a}_m{metastable}") } else { format!("{symbol}{a}") };
        let n = self.nxs(3);
        let at = self.jxs(1);
        let energy = self.ev(at, n)?;
        let total = self.span(at + n, n)?;
        let absorption = self.span(at + 2 * n, n)?;
        let heating = self.ev(at + 4 * n, n)?;

        let redundant = |y: Vec<f64>| Reaction {
            q_value: 0.0,
            center_of_mass: true,
            redundant: true,
            xs: Xs { first: 0, y },
            products: vec![],
        };
        let mut reactions: BTreeMap<i32, Reaction> = BTreeMap::new();
        reactions.insert(1, redundant(total.clone()));
        if absorption.iter().any(|&v| v != 0.0) {
            reactions.insert(101, redundant(absorption));
        }
        reactions.insert(301, redundant(heating.iter().zip(&total).map(|(h, t)| h * t).collect()));
        let mut derived = BTreeMap::new();
        for i in 0..self.nxs(4) + 1 {
            let (mt, rx, total) = self.reaction(i, &energy)?;
            if let Some(total) = total {
                derived.insert(mt, total);
            }
            reactions.insert(mt, rx);
        }

        // Photon production assigned to an MT with no cross section.
        let mut photon_mts = Vec::new();
        for i in 0..self.nxs(6) {
            photon_mts.push(i32::try_from(self.int(self.jxs(13) + i)? / 1000).ok()?);
        }
        photon_mts.sort_unstable();
        photon_mts.dedup();
        for mt in photon_mts {
            if reactions.contains_key(&mt) || sum_rules(mt).is_empty() {
                continue;
            }
            let parts = components(&reactions, mt);
            if parts.is_empty() {
                continue;
            }
            let mut rx = sum_of(&reactions, &parts, &energy)?;
            rx.products = self.photons(mt, &rx.xs, &energy)?;
            reactions.insert(mt, rx);
        }
        for mt in [16, 103, 104, 105, 106, 107] {
            if !reactions.contains_key(&mt) {
                let parts = components(&reactions, mt);
                if !parts.is_empty() {
                    let rx = sum_of(&reactions, &parts, &energy)?;
                    reactions.insert(mt, rx);
                }
            }
        }
        let marked: Vec<i32> = reactions
            .keys()
            .copied()
            .filter(|&mt| components(&reactions, mt) != [mt] || matches!(mt, 203..=207 | 444))
            .collect();
        for mt in marked {
            reactions.get_mut(&mt)?.redundant = true;
        }

        // Written from the first fission reaction that is itself written: a
        // redundant one with no photons is skipped.
        let total_nu = derived.into_iter().find_map(|(mt, total)| {
            let rx = reactions.get(&mt)?;
            (!rx.redundant || rx.products.iter().any(|p| p.particle == "photon")).then_some(total)
        });
        let kt_ev = t.header.kt_mev * EV_PER_MEV;
        let temperature = format!("{}K", (kt_ev / K_BOLTZMANN).round_ties_even() as i64);
        let urr = self.urr()?.map(|u| (temperature.clone(), u)).into_iter().collect();
        Some(NuclideData {
            name,
            z: i32::try_from(z).ok()?,
            a: i32::try_from(a).ok()?,
            metastable,
            atomic_weight_ratio: t.header.awr,
            temperature,
            kt_ev,
            energy,
            reactions: reactions
                .into_iter()
                .map(|(mt, r)| ReactionData {
                    mt,
                    q_value: r.q_value,
                    center_of_mass: r.center_of_mass,
                    threshold_idx: r.xs.first as i64,
                    xs: r.xs.y,
                    redundant: r.redundant,
                    products: r.products,
                })
                .collect(),
            total_nu,
            urr,
        })
    }

    /// `ProbabilityTables.from_ace`, if the table has one.
    fn urr(&self) -> Option<Option<UrrTables>> {
        let at = self.jxs(23);
        if at == 0 {
            return Some(None);
        }
        let n = self.uint(at)?;
        let n_bands = self.uint(at + 1)?;
        let energy = self.ev(at + 6, n)?;
        let mut table = self.span(at + 6 + n, n * 6 * n_bands)?;
        // Column 5, heating, is in MeV.
        for row in table.chunks_exact_mut((6 * n_bands).max(1)) {
            for v in &mut row[5 * n_bands..] {
                *v *= EV_PER_MEV;
            }
        }
        Some(Some(UrrTables {
            interpolation: i32::try_from(self.int(at + 2)?).ok()?,
            inelastic_flag: i32::try_from(self.int(at + 3)?).ok()?,
            absorption_flag: i32::try_from(self.int(at + 4)?).ok()?,
            multiply_smooth: self.int(at + 5)? == 1,
            energy,
            table,
            n_bands,
        }))
    }
}

/// A cross section from grid index `first`.
struct Xs {
    first: usize,
    y: Vec<f64>,
}

impl Xs {
    /// `Tabulated1D.__call__` (lin-lin): zero outside the table, except that
    /// an energy `np.isclose` to either end takes that end's value.
    fn at(&self, grid: &[f64], e: f64) -> f64 {
        let x = &grid[self.first..self.first + self.y.len()];
        let (Some(&x0), Some(&xl)) = (x.first(), x.last()) else {
            return 0.0;
        };
        let above = x.partition_point(|&v| v <= e);
        let mut y = 0.0;
        if above > 0 && above < x.len() {
            let i = above - 1;
            y = self.y[i] + (e - x[i]) / (x[i + 1] - x[i]) * (self.y[i + 1] - self.y[i]);
        }
        let close = |b: f64| (e - b).abs() <= 1e-14 + 1e-5 * b.abs();
        if close(x0) {
            y = self.y[0];
        }
        if close(xl) {
            y = self.y[self.y.len() - 1];
        }
        y
    }
}

struct Reaction {
    q_value: f64,
    center_of_mass: bool,
    redundant: bool,
    xs: Xs,
    products: Vec<Product>,
}

fn neutron_product(yield_: Function1D) -> Product {
    Product {
        particle: "neutron".into(),
        emission_mode: EmissionMode::Prompt,
        decay_rate: 0.0,
        yield_,
        distribution: vec![],
        applicability: vec![],
    }
}

/// `Uniform(-1, 1)` as upstream tabulates it.
fn push_isotropic(a: &mut AngleDistribution) {
    a.mu.push(vec![-1.0, 1.0]);
    a.p.push(vec![0.5, 0.5]);
    a.c.push(vec![0.0, 1.0]);
    a.interpolation.push(1);
}

/// "Fix negatives" (`reaction.py`): a negative cross section becomes zero.
fn clip_negative(y: &mut [f64]) {
    for v in y {
        if *v < 0.0 {
            *v = 0.0;
        }
    }
}

/// `openmc.data.neutron.SUM_RULES`, the incident-neutron entries.
fn sum_rules(mt: i32) -> Vec<i32> {
    match mt {
        1 => vec![2, 3],
        3 => [4, 5, 11, 16, 17]
            .into_iter()
            .chain(22..=25)
            .chain(27..=30)
            .chain(32..=37)
            .chain([41, 42, 44, 45])
            .chain([152, 153, 154])
            .chain(156..=181)
            .chain(183..=190)
            .chain([194, 195, 196, 198, 199, 200])
            .collect(),
        4 => (50..=91).collect(),
        16 => (875..=891).collect(),
        18 => vec![19, 20, 21, 38],
        27 => vec![18, 101],
        101 => (102..=109)
            .chain(111..=117)
            .chain([155, 182, 191, 192, 193, 197])
            .collect(),
        103 => (600..=649).collect(),
        104 => (650..=699).collect(),
        105 => (700..=749).collect(),
        106 => (750..=799).collect(),
        107 => (800..=849).collect(),
        _ => vec![],
    }
}

/// `get_reaction_components`.
fn components(reactions: &BTreeMap<i32, Reaction>, mt: i32) -> Vec<i32> {
    let parts: Vec<i32> = sum_rules(mt).into_iter().flat_map(|m| components(reactions, m)).collect();
    if !parts.is_empty() {
        parts
    } else if reactions.contains_key(&mt) {
        vec![mt]
    } else {
        vec![]
    }
}

/// `_get_redundant_reaction`.
fn sum_of(reactions: &BTreeMap<i32, Reaction>, parts: &[i32], grid: &[f64]) -> Option<Reaction> {
    let mut first = grid.len();
    for mt in parts {
        first = first.min(reactions.get(mt)?.xs.first);
    }
    let mut y = vec![0.0; grid.len() - first];
    for mt in parts {
        let xs = &reactions.get(mt)?.xs;
        for (sum, &e) in y.iter_mut().zip(&grid[first..]) {
            *sum += xs.at(grid, e);
        }
    }
    Some(Reaction {
        q_value: 0.0,
        center_of_mass: true,
        redundant: true,
        xs: Xs { first, y },
        products: vec![],
    })
}

/// Convert a continuous-energy neutron ACE table as
/// `openmc.data.IncidentNeutron.from_ace` does.
///
/// # Errors
/// A table that is not continuous-energy neutron data or is truncated, and
/// what the module docs list as not ported.
pub fn nuclide_from_ace(t: &RawAceTable) -> Result<NuclideData, NjoyError> {
    let ace = Ace::new(t);
    match ace.nuclide() {
        Some(n) => Ok(n),
        None => Err(ace.error()),
    }
}
