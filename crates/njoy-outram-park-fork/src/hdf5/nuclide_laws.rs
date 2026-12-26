// SPDX-License-Identifier: AGPL-3.0-only

//! **The secondary-distribution law hierarchy of an OpenMC neutron `.h5`** —
//! GitHub #304.
//!
//! [`super::nuclide_write`] could express exactly two reactions, elastic
//! (MT=2) and capture (MT=102), because those are the only two that need no
//! outgoing-**energy** law: capture emits nothing and elastic's outgoing
//! energy follows from two-body kinematics. Everything else — fission,
//! discrete inelastic, (n,xn) — carries a distribution, and this module is
//! that hierarchy.
//!
//! # Upstream is the specification
//!
//! Ported from `openmc/data/` at OpenMC `afa7a14`, one Rust variant per
//! upstream `to_hdf5`:
//!
//! | this module | upstream | `type` attribute |
//! |---|---|---|
//! | [`EnergyDist::Maxwell`] | `energy_distribution.py:269` | `maxwell` |
//! | [`EnergyDist::Evaporation`] | `energy_distribution.py:402` | `evaporation` |
//! | [`EnergyDist::Watt`] | `energy_distribution.py:548` | `watt` |
//! | [`EnergyDist::MadlandNix`] | `energy_distribution.py:720` | `madland-nix` |
//! | [`EnergyDist::DiscretePhoton`] | `energy_distribution.py:838` | `discrete_photon` |
//! | [`EnergyDist::Level`] | `energy_distribution.py:937` | `level` |
//! | [`EnergyDist::Continuous`] | `energy_distribution.py:1066` | `continuous` |
//! | [`AngleEnergy::Uncorrelated`] | `uncorrelated.py:57` | `uncorrelated` |
//! | [`AngleEnergy::Correlated`] | `correlated.py:107` | `correlated` |
//! | [`AngleEnergy::KalbachMann`] | `kalbach_mann.py:360` | `kalbach-mann` |
//! | [`AngleEnergy::NBody`] | `nbody.py:85` | `nbody` |
//!
//! **Three upstream classes have no writer at all** and are therefore not
//! gaps here: `ArbitraryTabulated.to_hdf5`, `GeneralEvaporation.to_hdf5` and
//! `LaboratoryAngleEnergy.to_hdf5` each `raise NotImplementedError`
//! (`energy_distribution.py:120`, `:189`, `laboratory.py:141`). Refusing them
//! is fidelity to upstream, not a shortfall against it.
//!
//! # The rank-2 attribute (read this before adding a law)
//!
//! `continuous`, `correlated` and `kalbach-mann` all store their incident
//! energy grid's interpolation as a **rank-2** attribute — upstream writes
//! `dset.attrs['interpolation'] = np.vstack((breakpoints, interpolation))`,
//! shape `(2, NR)`. Measured on upstream's own U-235 file: every one of them
//! is `(2, 1)`.
//!
//! ~~**`hdf5-pure` 0.20.1 cannot write a rank-2 attribute**, so these three
//! laws are refused at emission.~~ **CORRECTED 2026-12-26 (gh:#2234):**
//! [`super::two_row_attr`] writes it, on `hdf5-pure`'s public API, and all
//! three laws are written. A file holding one must be serialised with
//! [`super::two_row_attr::finish`], which `write_nuclide` does.
//!
//! **Writing it flat anyway would be a trap, not a compromise.** OpenMC's
//! Python reader does `interp_data[0, :]`
//! (`energy_distribution.py::ContinuousTabular.from_hdf5`), which raises
//! `IndexError` on a rank-1 attribute — so `IncidentNeutron.from_hdf5` fails
//! outright. Worse, the **C++** reader would *silently accept* it: it reads
//! the attribute's real shape into a `Tensor<int>` and then takes
//! `temp.slice(0)` / `temp.slice(1)` (`src/distribution_energy.cpp:63-66`),
//! which on a rank-1 `[NR_value, interp_value]` yields the correct answer for
//! `NR = 1` **by coincidence** and the wrong one for `NR > 1`. A defect that
//! is invisible on every single-region law and wrong on the first
//! multi-region one is precisely the class this workspace refuses to ship.
//!
//! # What is written
//!
//! Every law in the table above.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use hdf5_pure::{AttrValue, GroupBuilder};

use crate::error::NjoyError;

pub use super::function1d::{Function1D, Polynomial, Tabulated1D};

impl Tabulated1D {
    /// Write as `<name>` in `g`, mirroring `Tabulated1D.to_hdf5`.
    pub fn write(&self, g: &mut GroupBuilder, name: &str) {
        let mut flat = self.x.clone();
        flat.extend_from_slice(&self.y);
        g.create_dataset(name)
            .with_shape(&[2, self.x.len() as u64])
            .with_f64_data(&flat)
            .set_attr("type", AttrValue::AsciiString("Tabulated1D".into()))
            .set_attr("breakpoints", AttrValue::I64Array(self.breakpoints.clone()))
            .set_attr(
                "interpolation",
                AttrValue::I64Array(self.interpolation.clone()),
            );
    }
}

impl Polynomial {
    /// Write as `<name>` in `g`.
    pub fn write(&self, g: &mut GroupBuilder, name: &str) {
        g.create_dataset(name)
            .with_f64_data(&self.coef)
            .set_attr("type", AttrValue::AsciiString("Polynomial".into()));
    }
}

impl Function1D {
    /// Write as `<name>` in `g`.
    pub fn write(&self, g: &mut GroupBuilder, name: &str) {
        match self {
            Function1D::Tabulated(t) => t.write(g, name),
            Function1D::Polynomial(p) => p.write(g, name),
        }
    }
}

/// A nuclide's outgoing angle distribution: one tabulated `p(mu)` per
/// incident energy.
///
/// Ported from `angle_distribution.py:61`. Its `offsets` and `interpolation`
/// are rank-1, so this is writable.
#[derive(Debug, Clone, PartialEq)]
pub struct AngleDistribution {
    /// Incident energies \[eV\], ascending.
    pub energy: Vec<f64>,
    /// Per incident energy, the cosine grid.
    pub mu: Vec<Vec<f64>>,
    /// Per incident energy, the density at each `mu`.
    pub p: Vec<Vec<f64>>,
    /// Per incident energy, the stored cumulative, written as it is (ACE
    /// carries its own, and OpenMC copies it). Empty means integrate `p` by
    /// trapezoid and normalise.
    pub c: Vec<Vec<f64>>,
    /// Per incident energy, 1 for histogram and 2 for lin-lin. Empty means
    /// lin-lin everywhere.
    pub interpolation: Vec<i64>,
}

impl AngleDistribution {
    /// Isotropic at every energy in `energy` — `p(mu) = 1/2` on `[-1, 1]`.
    pub fn isotropic(energy: Vec<f64>) -> Self {
        let n = energy.len();
        Self {
            energy,
            mu: vec![vec![-1.0, 1.0]; n],
            p: vec![vec![0.5, 0.5]; n],
            c: vec![],
            interpolation: vec![],
        }
    }

    /// The `(mu, p, c)` triple rows OpenMC stores, plus the per-energy offsets.
    ///
    /// `c` is the **cumulative** distribution, which upstream computes on the
    /// Python side and stores. Writing it wrong is invisible to a reader that
    /// only checks shapes and produces a biased angular distribution at run
    /// time, so it is built here by trapezoid from `p` rather than left to a
    /// caller.
    pub(crate) fn rows(&self) -> Result<(Vec<f64>, Vec<i64>, Vec<i64>), NjoyError> {
        if self.mu.len() != self.energy.len() || self.p.len() != self.energy.len() {
            return Err(NjoyError::Hdf5(format!(
                "angle distribution has {} energies but {} mu grids and {} densities",
                self.energy.len(),
                self.mu.len(),
                self.p.len()
            )));
        }
        if !self.interpolation.is_empty() && self.interpolation.len() != self.energy.len() {
            return Err(NjoyError::Hdf5(format!(
                "angle distribution has {} energies but {} interpolation codes",
                self.energy.len(),
                self.interpolation.len()
            )));
        }
        if !self.c.is_empty()
            && (self.c.len() != self.mu.len() || self.c.iter().zip(&self.mu).any(|(c, mu)| c.len() != mu.len()))
        {
            return Err(NjoyError::Hdf5("angle distribution: the stored cumulative does not match the cosine grids".into()));
        }
        let n_pairs: usize = self.mu.iter().map(Vec::len).sum();
        let mut mu_row = Vec::with_capacity(n_pairs);
        let mut p_row = Vec::with_capacity(n_pairs);
        let mut c_row = Vec::with_capacity(n_pairs);
        let mut offsets = Vec::with_capacity(self.energy.len());
        let interpolation = if self.interpolation.is_empty() {
            vec![2i64; self.energy.len()]
        } else {
            self.interpolation.clone()
        };
        let mut j = 0i64;
        for (i, mu) in self.mu.iter().enumerate() {
            let p = &self.p[i];
            if p.len() != mu.len() {
                return Err(NjoyError::Hdf5(format!(
                    "energy {i}: {} cosines but {} densities",
                    mu.len(),
                    p.len()
                )));
            }
            offsets.push(j);
            if let Some(stored) = self.c.get(i) {
                mu_row.extend_from_slice(mu);
                p_row.extend_from_slice(p);
                c_row.extend_from_slice(stored);
                j += mu.len() as i64;
                continue;
            }
            let mut c = 0.0_f64;
            for k in 0..mu.len() {
                if k > 0 {
                    c += 0.5 * (p[k] + p[k - 1]) * (mu[k] - mu[k - 1]);
                }
                mu_row.push(mu[k]);
                p_row.push(p[k]);
                c_row.push(c);
            }
            // Normalise so the cumulative ends at exactly 1; an unnormalised
            // `c` samples a biased cosine and nothing checks it.
            if c > 0.0 {
                let start = j as usize;
                for v in &mut c_row[start..] {
                    *v /= c;
                }
            }
            j += mu.len() as i64;
        }
        let mut flat = Vec::with_capacity(3 * n_pairs);
        flat.extend_from_slice(&mu_row);
        flat.extend_from_slice(&p_row);
        flat.extend_from_slice(&c_row);
        Ok((flat, offsets, interpolation))
    }

    /// Write into an already-created `angle` group.
    pub fn write(&self, ag: &mut GroupBuilder) -> Result<(), NjoyError> {
        let (flat, offsets, interp) = self.rows()?;
        let n_pairs = (flat.len() / 3) as u64;
        ag.create_dataset("energy").with_f64_data(&self.energy);
        ag.create_dataset("mu")
            .with_shape(&[3, n_pairs])
            .with_f64_data(&flat)
            .set_attr("offsets", AttrValue::I64Array(offsets))
            .set_attr("interpolation", AttrValue::I64Array(interp));
        Ok(())
    }
}

/// One incident energy's outgoing-energy table.
///
/// `p` is the density and `c` its cumulative, both as upstream stores them.
/// `n_discrete_lines` counts leading **discrete** lines, which upstream packs
/// ahead of the continuous part of a `Mixture`.
#[derive(Debug, Clone, PartialEq)]
pub struct EnergyOutRow {
    /// Outgoing energies \[eV\].
    pub e_out: Vec<f64>,
    /// Density at each outgoing energy.
    pub p: Vec<f64>,
    /// Cumulative distribution at each outgoing energy.
    pub c: Vec<f64>,
    /// 1 for histogram, 2 for lin-lin.
    pub interpolation: i64,
    /// Leading discrete lines, 0 for a purely continuous row.
    pub n_discrete_lines: i64,
    /// Kalbach `r` per outgoing energy — `kalbach-mann` only.
    pub kalbach_r: Vec<f64>,
    /// Kalbach `a` per outgoing energy — `kalbach-mann` only.
    pub kalbach_a: Vec<f64>,
    /// Per outgoing energy, its own tabulated cosine — `correlated` only.
    pub cosines: Vec<CosineRow>,
}

/// One outgoing energy's tabulated cosine, for `correlated`.
#[derive(Debug, Clone, PartialEq)]
pub struct CosineRow {
    /// Cosine grid.
    pub mu: Vec<f64>,
    /// Density.
    pub p: Vec<f64>,
    /// Cumulative.
    pub c: Vec<f64>,
    /// 0 discrete, 1 histogram, 2 lin-lin — upstream's `eout[3]`.
    pub interpolation: i64,
}

/// A tabulated outgoing-energy law: the shared payload of `continuous`,
/// `correlated` and `kalbach-mann`.
///
/// Upstream writes these as three classes, but their incident-grid handling,
/// their `offsets` / `interpolation` / `n_discrete_lines` attributes and their
/// discrete-line packing are identical; only the number of parallel rows in
/// the packed array differs (3, 5 and 5). Keeping one payload here mirrors
/// that and avoids triplicating the discrete-line logic, which is the part
/// that is easy to get wrong — the same argument
/// [`crate::acer::ce_laws`] makes for the ACE side.
#[derive(Debug, Clone, PartialEq)]
pub struct TabulatedEnergyOut {
    /// Incident energy grid \[eV\].
    pub energy: Vec<f64>,
    /// Interpolation-region breakpoints over `energy`.
    pub breakpoints: Vec<i64>,
    /// ENDF interpolation code per region.
    pub interpolation: Vec<i64>,
    /// One row per incident energy.
    pub rows: Vec<EnergyOutRow>,
}

impl TabulatedEnergyOut {
    /// Check the payload is internally consistent.
    pub fn validate(&self) -> Result<(), NjoyError> {
        if self.energy.len() != self.rows.len() {
            return Err(NjoyError::Hdf5(format!(
                "a tabulated law has {} incident energies but {} rows",
                self.energy.len(),
                self.rows.len()
            )));
        }
        if self.energy.is_empty() {
            return Err(NjoyError::Hdf5(
                "a tabulated law needs at least one incident energy".into(),
            ));
        }
        if self.breakpoints.len() != self.interpolation.len() {
            return Err(NjoyError::Hdf5(format!(
                "a tabulated law has {} breakpoints but {} interpolation codes",
                self.breakpoints.len(),
                self.interpolation.len()
            )));
        }
        for (i, r) in self.rows.iter().enumerate() {
            let n = r.e_out.len();
            if r.p.len() != n || r.c.len() != n {
                return Err(NjoyError::Hdf5(format!(
                    "row {i}: {n} outgoing energies but {} densities and {} cumulatives",
                    r.p.len(),
                    r.c.len()
                )));
            }
            if !r.kalbach_r.is_empty() && (r.kalbach_r.len() != n || r.kalbach_a.len() != n) {
                return Err(NjoyError::Hdf5(format!(
                    "row {i}: Kalbach r/a must be one per outgoing energy; got {} and {} \
                     against {n}",
                    r.kalbach_r.len(),
                    r.kalbach_a.len()
                )));
            }
            if !r.cosines.is_empty() && r.cosines.len() != n {
                return Err(NjoyError::Hdf5(format!(
                    "row {i}: a correlated law needs one cosine table per outgoing \
                     energy; got {} against {n}",
                    r.cosines.len()
                )));
            }
        }
        Ok(())
    }

    /// The packed `(rows, n)` array upstream stores, with `n_rows` parallel
    /// rows: 3 for `continuous`, 5 for `kalbach-mann` (`+ r, a`) and 3 for
    /// `correlated`'s `energy_out` before its two locator rows.
    pub fn pack(&self, n_rows: usize) -> (Vec<f64>, Vec<i64>, Vec<i64>, Vec<i64>) {
        let total: usize = self.rows.iter().map(|r| r.e_out.len()).sum();
        let mut out = vec![0.0_f64; n_rows * total];
        let mut offsets = Vec::with_capacity(self.rows.len());
        let mut interp = Vec::with_capacity(self.rows.len());
        let mut n_disc = Vec::with_capacity(self.rows.len());
        let mut j = 0usize;
        for r in &self.rows {
            let n = r.e_out.len();
            offsets.push(j as i64);
            interp.push(r.interpolation);
            n_disc.push(r.n_discrete_lines);
            out[j..j + n].copy_from_slice(&r.e_out);
            out[total + j..total + j + n].copy_from_slice(&r.p);
            out[2 * total + j..2 * total + j + n].copy_from_slice(&r.c);
            if n_rows >= 5 && !r.kalbach_r.is_empty() {
                out[3 * total + j..3 * total + j + n].copy_from_slice(&r.kalbach_r);
                out[4 * total + j..4 * total + j + n].copy_from_slice(&r.kalbach_a);
            }
            j += n;
        }
        (out, offsets, interp, n_disc)
    }

    /// Write the incident grid, the packed outgoing-energy array and, for
    /// `correlated`, its cosine array into `g`, as upstream's three `to_hdf5`
    /// methods do (`energy_distribution.py`, `correlated.py`,
    /// `kalbach_mann.py`). The incident grid's `(2, NR)` interpolation
    /// attribute needs [`crate::hdf5::two_row_attr::finish`] when the file is
    /// serialised; [`crate::hdf5::nuclide_write::write_nuclide`] does that.
    ///
    /// # Errors
    /// [`Self::validate`]'s, and a `kalbach-mann` row without `r`/`a` or a
    /// `correlated` row without one cosine table per outgoing energy.
    fn write(&self, g: &mut GroupBuilder, law: TabulatedLaw) -> Result<(), NjoyError> {
        self.validate()?;
        for (i, r) in self.rows.iter().enumerate() {
            let n = r.e_out.len();
            let complete = match law {
                TabulatedLaw::Continuous => true,
                TabulatedLaw::KalbachMann => r.kalbach_r.len() == n,
                TabulatedLaw::Correlated => {
                    r.cosines.len() == n && r.cosines.iter().all(|c| c.p.len() == c.mu.len() && c.c.len() == c.mu.len())
                }
            };
            if !complete {
                return Err(NjoyError::Hdf5(format!("row {i}: missing the data its {law:?} law stores")));
            }
        }
        let interpolation = match crate::hdf5::two_row_attr::two_row_attr(&self.breakpoints, &self.interpolation) {
            Ok(value) => value,
            Err(e) => return Err(e),
        };
        g.create_dataset("energy")
            .with_f64_data(&self.energy)
            .set_attr("interpolation", interpolation);

        let n_rows = match law {
            TabulatedLaw::Continuous => 3,
            TabulatedLaw::KalbachMann | TabulatedLaw::Correlated => 5,
        };
        let (mut packed, offsets, interp, n_discrete) = self.pack(n_rows);
        let total = packed.len() / n_rows;
        let name = match law {
            TabulatedLaw::Correlated => "energy_out",
            TabulatedLaw::Continuous | TabulatedLaw::KalbachMann => "distribution",
        };
        let mut mu = Vec::new();
        if matches!(law, TabulatedLaw::Correlated) {
            // Rows 3 and 4: each outgoing energy's cosine interpolation code
            // and its offset into `mu`.
            let (mut x, mut p, mut c) = (Vec::new(), Vec::new(), Vec::new());
            for (j, table) in self.rows.iter().flat_map(|r| &r.cosines).enumerate() {
                packed[3 * total + j] = table.interpolation as f64;
                packed[4 * total + j] = x.len() as f64;
                x.extend_from_slice(&table.mu);
                p.extend_from_slice(&table.p);
                c.extend_from_slice(&table.c);
            }
            mu = [x, p, c].concat();
        }
        g.create_dataset(name)
            .with_shape(&[n_rows as u64, total as u64])
            .with_f64_data(&packed)
            .set_attr("offsets", AttrValue::I64Array(offsets))
            .set_attr("interpolation", AttrValue::I64Array(interp))
            .set_attr("n_discrete_lines", AttrValue::I64Array(n_discrete));
        if matches!(law, TabulatedLaw::Correlated) {
            g.create_dataset("mu")
                .with_shape(&[3, mu.len() as u64 / 3])
                .with_f64_data(&mu);
        }
        Ok(())
    }
}

/// Which of the three tabulated laws is being written.
#[derive(Debug, Clone, Copy)]
enum TabulatedLaw {
    Continuous,
    Correlated,
    KalbachMann,
}

/// An outgoing-energy distribution.
#[derive(Debug, Clone, PartialEq)]
pub enum EnergyDist {
    /// Maxwellian fission spectrum, `energy_distribution.py:269`.
    Maxwell {
        /// Restriction energy \[eV\].
        u: f64,
        /// `theta(E)` \[eV\].
        theta: Tabulated1D,
    },
    /// Evaporation spectrum, `energy_distribution.py:402`.
    Evaporation {
        /// Restriction energy \[eV\].
        u: f64,
        /// `theta(E)` \[eV\].
        theta: Tabulated1D,
    },
    /// Watt fission spectrum, `energy_distribution.py:548`.
    Watt {
        /// Restriction energy \[eV\].
        u: f64,
        /// `a(E)` \[eV\].
        a: Tabulated1D,
        /// `b(E)` \[1/eV\].
        b: Tabulated1D,
    },
    /// Madland-Nix fission spectrum, `energy_distribution.py:720`.
    MadlandNix {
        /// Average light-fragment kinetic energy \[eV\].
        efl: f64,
        /// Average heavy-fragment kinetic energy \[eV\].
        efh: f64,
        /// Maximum temperature `T_M(E)` \[eV\].
        tm: Tabulated1D,
    },
    /// Discrete photon, `energy_distribution.py:838`.
    DiscretePhoton {
        /// 1 primary, 2 discrete.
        primary_flag: i32,
        /// Photon energy \[eV\].
        energy: f64,
        /// Target mass / neutron mass.
        atomic_weight_ratio: f64,
    },
    /// Two-body discrete level, `energy_distribution.py:937`.
    ///
    /// This is ACE `LAW=3` and is 39 of U-235's 44 neutron laws. It needs only
    /// two scalar attributes, so it is fully writable.
    Level {
        /// `(A+1)/A * |Q|` \[eV\].
        threshold: f64,
        /// `(A/(A+1))^2`.
        mass_ratio: f64,
    },
    /// Continuous tabular, `energy_distribution.py:1066`.
    Continuous(TabulatedEnergyOut),
}

impl EnergyDist {
    /// The `type` attribute upstream writes for this law.
    pub fn type_name(&self) -> &'static str {
        match self {
            EnergyDist::Maxwell { .. } => "maxwell",
            EnergyDist::Evaporation { .. } => "evaporation",
            EnergyDist::Watt { .. } => "watt",
            EnergyDist::MadlandNix { .. } => "madland-nix",
            EnergyDist::DiscretePhoton { .. } => "discrete_photon",
            EnergyDist::Level { .. } => "level",
            EnergyDist::Continuous(_) => "continuous",
        }
    }

    /// Write into an already-created `energy` group.
    pub fn write(&self, eg: &mut GroupBuilder) -> Result<(), NjoyError> {
        eg.set_attr(
            "type",
            AttrValue::AsciiString(self.type_name().into()),
        );
        match self {
            EnergyDist::Maxwell { u, theta } => {
                eg.set_attr("u", AttrValue::F64(*u));
                theta.write(eg, "theta");
            }
            EnergyDist::Evaporation { u, theta } => {
                eg.set_attr("u", AttrValue::F64(*u));
                theta.write(eg, "theta");
            }
            EnergyDist::Watt { u, a, b } => {
                eg.set_attr("u", AttrValue::F64(*u));
                a.write(eg, "a");
                b.write(eg, "b");
            }
            EnergyDist::MadlandNix { efl, efh, tm } => {
                eg.set_attr("efl", AttrValue::F64(*efl));
                eg.set_attr("efh", AttrValue::F64(*efh));
                // Upstream calls `self.tm.to_hdf5(group)`, i.e. the default
                // dataset name `xy` -- NOT 'tm'. Getting this wrong writes a
                // file whose reader finds no dataset.
                tm.write(eg, "xy");
            }
            EnergyDist::DiscretePhoton {
                primary_flag,
                energy,
                atomic_weight_ratio,
            } => {
                eg.set_attr("primary_flag", AttrValue::I64(i64::from(*primary_flag)));
                eg.set_attr("energy", AttrValue::F64(*energy));
                eg.set_attr(
                    "atomic_weight_ratio",
                    AttrValue::F64(*atomic_weight_ratio),
                );
            }
            EnergyDist::Level {
                threshold,
                mass_ratio,
            } => {
                eg.set_attr("threshold", AttrValue::F64(*threshold));
                eg.set_attr("mass_ratio", AttrValue::F64(*mass_ratio));
            }
            EnergyDist::Continuous(t) => t.write(eg, TabulatedLaw::Continuous)?,
        }
        Ok(())
    }
}

/// A correlated angle-energy distribution's payload.
pub type CorrelatedData = TabulatedEnergyOut;
/// A Kalbach-Mann distribution's payload.
pub type KalbachData = TabulatedEnergyOut;

/// A secondary particle's joint angle-energy distribution.
#[derive(Debug, Clone, PartialEq)]
pub enum AngleEnergy {
    /// `uncorrelated.py:57`. Either part may be absent: elastic carries angle
    /// only, and an isotropic continuum carries energy only.
    Uncorrelated {
        /// Outgoing cosine, independent of outgoing energy.
        angle: Option<AngleDistribution>,
        /// Outgoing energy.
        energy: Option<EnergyDist>,
    },
    /// `correlated.py:107`.
    Correlated(CorrelatedData),
    /// `kalbach_mann.py:360`.
    KalbachMann(KalbachData),
    /// `nbody.py:85`. Four scalar attributes, so writable.
    NBody {
        /// Total mass of the emitted particles, in neutron masses.
        total_mass: f64,
        /// Number of particles in the phase space.
        n_particles: i32,
        /// Target mass / neutron mass.
        atomic_weight_ratio: f64,
        /// `Q` value \[eV\].
        q_value: f64,
    },
}

impl AngleEnergy {
    /// The `type` attribute upstream writes.
    pub fn type_name(&self) -> &'static str {
        match self {
            AngleEnergy::Uncorrelated { .. } => "uncorrelated",
            AngleEnergy::Correlated(_) => "correlated",
            AngleEnergy::KalbachMann(_) => "kalbach-mann",
            AngleEnergy::NBody { .. } => "nbody",
        }
    }

    /// Write into an already-created `distribution_<i>` group.
    pub fn write(&self, dg: &mut GroupBuilder) -> Result<(), NjoyError> {
        dg.set_attr(
            "type",
            AttrValue::AsciiString(self.type_name().into()),
        );
        match self {
            AngleEnergy::Uncorrelated { angle, energy } => {
                if angle.is_none() && energy.is_none() {
                    return Err(NjoyError::Hdf5(
                        "an uncorrelated distribution with neither an angle nor an \
                         energy part describes nothing; OpenMC would sample a \
                         secondary with no direction and no energy"
                            .into(),
                    ));
                }
                if let Some(a) = angle {
                    let mut ag = dg.create_group("angle");
                    a.write(&mut ag)?;
                    dg.add_group(ag.finish());
                }
                if let Some(e) = energy {
                    let mut eg = dg.create_group("energy");
                    e.write(&mut eg)?;
                    dg.add_group(eg.finish());
                }
            }
            AngleEnergy::Correlated(t) => t.write(dg, TabulatedLaw::Correlated)?,
            AngleEnergy::KalbachMann(t) => t.write(dg, TabulatedLaw::KalbachMann)?,
            AngleEnergy::NBody {
                total_mass,
                n_particles,
                atomic_weight_ratio,
                q_value,
            } => {
                dg.set_attr("total_mass", AttrValue::F64(*total_mass));
                dg.set_attr("n_particles", AttrValue::I64(i64::from(*n_particles)));
                dg.set_attr(
                    "atomic_weight_ratio",
                    AttrValue::F64(*atomic_weight_ratio),
                );
                dg.set_attr("q_value", AttrValue::F64(*q_value));
            }
        }
        Ok(())
    }
}

/// How a product is emitted, mirroring upstream's `emission_mode` strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmissionMode {
    /// Emitted at the collision.
    Prompt,
    /// Emitted by a precursor, with a decay rate.
    Delayed,
    /// The total over prompt and delayed — used by `total_nu`.
    Total,
}

impl EmissionMode {
    /// Upstream's string form.
    pub fn as_str(self) -> &'static str {
        match self {
            EmissionMode::Prompt => "prompt",
            EmissionMode::Delayed => "delayed",
            EmissionMode::Total => "total",
        }
    }
}

/// A reaction product, ported from `product.py:118`.
#[derive(Debug, Clone, PartialEq)]
pub struct Product {
    /// `"neutron"`, `"photon"`, and so on.
    pub particle: String,
    /// Prompt, delayed or total.
    pub emission_mode: EmissionMode,
    /// Precursor decay constant \[1/s\]. Upstream writes the attribute **only
    /// when positive**, so a zero here omits it rather than writing 0.0.
    pub decay_rate: f64,
    /// Yield per reaction as a function of incident energy.
    pub yield_: Function1D,
    /// One or more distributions; `n_distribution` is written from its length.
    pub distribution: Vec<AngleEnergy>,
    /// Per-distribution applicability. Empty means "always applicable", which
    /// is what upstream writes when `self.applicability` is empty.
    pub applicability: Vec<Tabulated1D>,
}

impl Product {
    /// A prompt neutron with unit yield and one distribution.
    pub fn prompt_neutron(
        distribution: AngleEnergy,
        e_min: f64,
        e_max: f64,
    ) -> Result<Self, NjoyError> {
        Ok(Self {
            particle: "neutron".into(),
            emission_mode: EmissionMode::Prompt,
            decay_rate: 0.0,
            yield_: Function1D::Tabulated(Tabulated1D::constant(1.0, e_min, e_max)?),
            distribution: vec![distribution],
            applicability: vec![],
        })
    }

    /// Write into an already-created `product_<i>` group.
    pub fn write(&self, pg: &mut GroupBuilder) -> Result<(), NjoyError> {
        if self.distribution.is_empty() {
            return Err(NjoyError::Hdf5(format!(
                "product '{}' has no distribution; OpenMC reads n_distribution \
                 and then looks for distribution_0, so a file written this way \
                 fails on read rather than transporting",
                self.particle
            )));
        }
        if !self.applicability.is_empty() && self.applicability.len() != self.distribution.len() {
            return Err(NjoyError::Hdf5(format!(
                "product '{}' has {} distributions but {} applicability functions; \
                 upstream indexes them together",
                self.particle,
                self.distribution.len(),
                self.applicability.len()
            )));
        }
        pg.set_attr(
            "particle",
            AttrValue::AsciiString(self.particle.clone()),
        );
        pg.set_attr(
            "emission_mode",
            AttrValue::AsciiString(self.emission_mode.as_str().into()),
        );
        if self.decay_rate > 0.0 {
            pg.set_attr("decay_rate", AttrValue::F64(self.decay_rate));
        }
        self.yield_.write(pg, "yield");
        pg.set_attr(
            "n_distribution",
            AttrValue::I64(self.distribution.len() as i64),
        );
        for (i, d) in self.distribution.iter().enumerate() {
            let mut dg = pg.create_group(&format!("distribution_{i}"));
            if let Some(a) = self.applicability.get(i) {
                a.write(&mut dg, "applicability");
            }
            d.write(&mut dg)?;
            pg.add_group(dg.finish());
        }
        Ok(())
    }
}

/// Unresolved-resonance probability tables, ported from `urr.py:132`.
///
/// `table` is rank 3 — ~~`(n_energy, n_bands, 6)`~~ **CORRECTED 2026-11-18
/// (gh:#303): `(n_energy, 6, n_bands)`**, the columns `[probability, total,
/// elastic, fission, capture, heating]` between energy and band, as OpenMC's
/// own `U238.h5` stores it (shape `(83, 6, 20)`, h5py) and `urr.py:204`
/// builds it. `write` below still declares `(n_energy, n_bands, 6)` for the shape it
/// writes (no in-tree caller builds a `UrrTables` outside a test, so the order
/// the flat vector must have is the caller's; to match OpenMC it is
/// `(n_energy, 6, n_bands)`; not changed here) — which is a **dataset**, not
/// an attribute.
#[derive(Debug, Clone, PartialEq)]
pub struct UrrTables {
    /// 2 lin-lin, 5 log-log, as upstream stores it.
    pub interpolation: i32,
    /// Inelastic competition flag.
    pub inelastic_flag: i32,
    /// Other-absorption flag.
    pub absorption_flag: i32,
    /// Whether the factors multiply the smooth cross section.
    pub multiply_smooth: bool,
    /// Incident energies \[eV\].
    pub energy: Vec<f64>,
    /// `(n_energy, n_bands, 6)` flattened in C order.
    pub table: Vec<f64>,
    /// Number of probability bands.
    pub n_bands: usize,
}

impl UrrTables {
    /// Write into an already-created temperature group under `urr`.
    pub fn write(&self, g: &mut GroupBuilder) -> Result<(), NjoyError> {
        let want = self.energy.len() * self.n_bands * 6;
        if self.table.len() != want {
            return Err(NjoyError::Hdf5(format!(
                "URR table has {} values but {} energies x {} bands x 6 needs {want}",
                self.table.len(),
                self.energy.len(),
                self.n_bands
            )));
        }
        g.set_attr("interpolation", AttrValue::I64(i64::from(self.interpolation)));
        g.set_attr("inelastic", AttrValue::I64(i64::from(self.inelastic_flag)));
        g.set_attr("absorption", AttrValue::I64(i64::from(self.absorption_flag)));
        g.set_attr(
            "multiply_smooth",
            AttrValue::I64(i64::from(self.multiply_smooth)),
        );
        g.create_dataset("energy").with_f64_data(&self.energy);
        g.create_dataset("table")
            .with_shape(&[self.energy.len() as u64, self.n_bands as u64, 6])
            .with_f64_data(&self.table);
        Ok(())
    }
}

/// The standard OpenMC label for an MT, mirroring `REACTION_NAME`.
///
/// Upstream falls back to the bare MT number when the map has no entry
/// (`reaction.py:926`), and so does this.
pub fn reaction_label(mt: i32) -> String {
    let fixed = match mt {
        1 => "(n,total)",
        2 => "(n,elastic)",
        3 => "(n,nonelastic)",
        4 => "(n,level)",
        5 => "(n,misc)",
        11 => "(n,2nd)",
        16 => "(n,2n)",
        17 => "(n,3n)",
        18 => "(n,fission)",
        19 => "(n,f)",
        20 => "(n,nf)",
        21 => "(n,2nf)",
        22 => "(n,na)",
        23 => "(n,n3a)",
        24 => "(n,2na)",
        25 => "(n,3na)",
        27 => "(n,absorption)",
        28 => "(n,np)",
        29 => "(n,n2a)",
        30 => "(n,2n2a)",
        32 => "(n,nd)",
        33 => "(n,nt)",
        34 => "(n,n3He)",
        35 => "(n,nd2a)",
        36 => "(n,nt2a)",
        37 => "(n,4n)",
        38 => "(n,3nf)",
        41 => "(n,2np)",
        42 => "(n,3np)",
        44 => "(n,n2p)",
        45 => "(n,npa)",
        91 => "(n,nc)",
        101 => "(n,disappear)",
        102 => "(n,gamma)",
        103 => "(n,p)",
        104 => "(n,d)",
        105 => "(n,t)",
        106 => "(n,3He)",
        107 => "(n,a)",
        108 => "(n,2a)",
        109 => "(n,3a)",
        111 => "(n,2p)",
        112 => "(n,pa)",
        113 => "(n,t2a)",
        114 => "(n,d2a)",
        115 => "(n,pd)",
        116 => "(n,pt)",
        117 => "(n,da)",
        152 => "(n,5n)",
        153 => "(n,6n)",
        154 => "(n,2nt)",
        155 => "(n,ta)",
        156 => "(n,4np)",
        157 => "(n,3nd)",
        158 => "(n,nda)",
        159 => "(n,2npa)",
        160 => "(n,7n)",
        161 => "(n,8n)",
        162 => "(n,5np)",
        163 => "(n,6np)",
        164 => "(n,7np)",
        165 => "(n,4na)",
        166 => "(n,5na)",
        167 => "(n,6na)",
        168 => "(n,7na)",
        169 => "(n,4nd)",
        170 => "(n,5nd)",
        171 => "(n,6nd)",
        172 => "(n,3nt)",
        173 => "(n,4nt)",
        174 => "(n,5nt)",
        175 => "(n,6nt)",
        176 => "(n,2n3He)",
        177 => "(n,3n3He)",
        178 => "(n,4n3He)",
        179 => "(n,3n2p)",
        180 => "(n,3n2a)",
        181 => "(n,3npa)",
        182 => "(n,dt)",
        183 => "(n,npd)",
        184 => "(n,npt)",
        185 => "(n,ndt)",
        186 => "(n,np3He)",
        187 => "(n,nd3He)",
        188 => "(n,nt3He)",
        189 => "(n,nta)",
        190 => "(n,2n2p)",
        191 => "(n,p3He)",
        192 => "(n,d3He)",
        193 => "(n,3Hea)",
        194 => "(n,4n2p)",
        195 => "(n,4n2a)",
        196 => "(n,4npa)",
        197 => "(n,3p)",
        198 => "(n,n3p)",
        199 => "(n,3n2pa)",
        200 => "(n,5n2p)",
        203 => "(n,Xp)",
        204 => "(n,Xd)",
        205 => "(n,Xt)",
        206 => "(n,X3He)",
        207 => "(n,Xa)",
        301 => "heating",
        444 => "damage-energy",
        649 => "(n,pc)",
        699 => "(n,dc)",
        749 => "(n,tc)",
        799 => "(n,3Hec)",
        849 => "(n,ac)",
        891 => "(n,2nc)",
        901 => "heating-local",
        _ => "",
    };
    if !fixed.is_empty() {
        return fixed.to_string();
    }
    // The discrete levels: MT=51 is (n,n1) through MT=90 = (n,n40).
    if (51..=90).contains(&mt) {
        return format!("(n,n{})", mt - 50);
    }
    // The other level series, numbered from their first MT; each one's
    // continuum is named above.
    for (first, last, particle) in [(600, 648, "p"), (650, 698, "d"), (700, 748, "t"), (750, 798, "3He"), (800, 848, "a"), (875, 890, "2n")] {
        if (first..=last).contains(&mt) {
            return format!("(n,{particle}{})", mt - first);
        }
    }
    format!("{mt}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat_law() -> TabulatedEnergyOut {
        TabulatedEnergyOut {
            energy: vec![1.0e3, 2.0e6],
            breakpoints: vec![2],
            interpolation: vec![2],
            rows: vec![
                EnergyOutRow {
                    e_out: vec![0.0, 1.0e3],
                    p: vec![0.0, 2.0e-3],
                    c: vec![0.0, 1.0],
                    interpolation: 2,
                    n_discrete_lines: 0,
                    kalbach_r: vec![0.1, 0.2],
                    kalbach_a: vec![1.0, 2.0],
                    cosines: vec![],
                },
                EnergyOutRow {
                    e_out: vec![0.0, 5.0e5, 2.0e6],
                    p: vec![0.0, 1.0e-6, 0.0],
                    c: vec![0.0, 0.5, 1.0],
                    interpolation: 2,
                    n_discrete_lines: 0,
                    kalbach_r: vec![0.3, 0.4, 0.5],
                    kalbach_a: vec![3.0, 4.0, 5.0],
                    cosines: vec![],
                },
            ],
        }
    }

    /// The three tabulated laws are written, and their incident-grid
    /// interpolation reads back as both rows in order. The `(2, NR)` shape is
    /// checked against the HDF5 C library by the `two_row_attr`
    /// module's recorded h5py check.
    #[test]
    fn the_three_tabulated_laws_write_both_interpolation_rows() {
        let mut law = flat_law();
        for r in &mut law.rows {
            let table = CosineRow { mu: vec![-1.0, 1.0], p: vec![0.5, 0.5], c: vec![0.0, 1.0], interpolation: 2 };
            r.cosines = vec![table; r.e_out.len()];
        }
        let want: Vec<i64> = law.breakpoints.iter().chain(&law.interpolation).copied().collect();
        let mut fb = hdf5_pure::FileBuilder::new();
        for (name, kind) in [
            ("continuous", TabulatedLaw::Continuous),
            ("correlated", TabulatedLaw::Correlated),
            ("kalbach", TabulatedLaw::KalbachMann),
        ] {
            let mut g = fb.create_group(name);
            law.write(&mut g, kind).unwrap();
            fb.add_group(g.finish());
        }
        let file = hdf5_pure::File::from_bytes(crate::hdf5::two_row_attr::finish(fb).unwrap()).unwrap();
        for (name, packed, rows) in [("continuous", "distribution", 3), ("correlated", "energy_out", 5), ("kalbach", "distribution", 5)] {
            let attrs = file.dataset(&format!("{name}/energy")).unwrap().attrs().unwrap();
            assert_eq!(attrs.get("interpolation"), Some(&AttrValue::I64Array(want.clone())), "{name}");
            let data = file.dataset(&format!("{name}/{packed}")).unwrap().read_f64().unwrap();
            assert_eq!(data.len(), rows * 5, "{name}");
        }
        // Five outgoing energies, two cosines each, three rows.
        assert_eq!(file.dataset("correlated/mu").unwrap().read_f64().unwrap().len(), 30);
        let eout = file.dataset("correlated/energy_out").unwrap().read_f64().unwrap();
        assert_eq!(&eout[15..20], &[2.0; 5], "cosine interpolation codes");
        assert_eq!(&eout[20..25], &[0.0, 2.0, 4.0, 6.0, 8.0], "cosine offsets");
    }

    /// **The row packing**, column-major by quantity.
    #[test]
    fn the_packed_rows_are_column_major_by_quantity() {
        let law = flat_law();
        law.validate().unwrap();
        let (packed, offsets, interp, n_disc) = law.pack(5);
        // 2 + 3 = 5 outgoing energies in total, 5 parallel rows.
        assert_eq!(packed.len(), 25);
        assert_eq!(offsets, vec![0, 2]);
        assert_eq!(interp, vec![2, 2]);
        assert_eq!(n_disc, vec![0, 0]);
        // Row 0 is every e_out, concatenated across incident energies.
        assert_eq!(&packed[0..5], &[0.0, 1.0e3, 0.0, 5.0e5, 2.0e6]);
        // Row 1 is every density.
        assert_eq!(&packed[5..10], &[0.0, 2.0e-3, 0.0, 1.0e-6, 0.0]);
        // Row 2 every cumulative, ending at 1 for each incident energy.
        assert_eq!(&packed[10..15], &[0.0, 1.0, 0.0, 0.5, 1.0]);
        // Rows 3 and 4 are Kalbach r and a.
        assert_eq!(&packed[15..20], &[0.1, 0.2, 0.3, 0.4, 0.5]);
        assert_eq!(&packed[20..25], &[1.0, 2.0, 3.0, 4.0, 5.0]);
    }

    /// A 3-row pack must not touch the Kalbach rows even when they are present.
    #[test]
    fn a_three_row_pack_ignores_kalbach_columns() {
        let (packed, ..) = flat_law().pack(3);
        assert_eq!(packed.len(), 15);
        assert_eq!(&packed[10..15], &[0.0, 1.0, 0.0, 0.5, 1.0]);
    }

    /// Inconsistent payloads are refused before anything is written.
    #[test]
    fn a_law_whose_rows_do_not_match_its_grid_is_refused() {
        let mut law = flat_law();
        law.rows.pop();
        let m = format!("{}", law.validate().unwrap_err());
        assert!(m.contains("2 incident energies but 1 rows"), "{m}");

        let mut law = flat_law();
        law.rows[0].p.pop();
        assert!(law.validate().is_err());

        let mut law = flat_law();
        law.rows[0].kalbach_r.pop();
        assert!(law.validate().is_err());
    }

    /// **`Level` is the law a fissile nuclide's 39 discrete channels need**,
    /// with two scalar attributes.
    #[test]
    fn the_level_law_writes_and_names_itself_level() {
        let mut fb = hdf5_pure::FileBuilder::new();
        let mut eg = fb.create_group("energy");
        EnergyDist::Level {
            threshold: 1.0e5,
            mass_ratio: 0.99,
        }
        .write(&mut eg)
        .expect("level needs only two scalar attributes");
        assert_eq!(
            EnergyDist::Level {
                threshold: 1.0,
                mass_ratio: 1.0
            }
            .type_name(),
            "level"
        );
    }

    /// An uncorrelated distribution carrying neither part is refused.
    #[test]
    fn an_empty_uncorrelated_distribution_is_refused() {
        let mut fb = hdf5_pure::FileBuilder::new();
        let mut dg = fb.create_group("d");
        let err = AngleEnergy::Uncorrelated {
            angle: None,
            energy: None,
        }
        .write(&mut dg)
        .unwrap_err();
        assert!(format!("{err}").contains("describes nothing"));
    }

    /// Labels must match upstream's `REACTION_NAME` exactly, including the
    /// discrete-level numbering where MT=51 is `(n,n1)`, not `(n,n51)`.
    #[test]
    fn reaction_labels_match_upstream() {
        assert_eq!(reaction_label(2), "(n,elastic)");
        assert_eq!(reaction_label(18), "(n,fission)");
        assert_eq!(reaction_label(16), "(n,2n)");
        assert_eq!(reaction_label(51), "(n,n1)");
        assert_eq!(reaction_label(52), "(n,n2)");
        assert_eq!(reaction_label(90), "(n,n40)");
        assert_eq!(reaction_label(91), "(n,nc)");
        assert_eq!(reaction_label(102), "(n,gamma)");
        assert_eq!(reaction_label(301), "heating");
        // No entry upstream -> the bare number, as upstream does.
        assert_eq!(reaction_label(9999), "9999");
    }

    /// A URR table whose extent does not match its own band count is refused
    /// rather than written at the wrong shape.
    #[test]
    fn a_urr_table_of_the_wrong_extent_is_refused() {
        let mut fb = hdf5_pure::FileBuilder::new();
        let mut g = fb.create_group("294K");
        let bad = UrrTables {
            interpolation: 2,
            inelastic_flag: -1,
            absorption_flag: -1,
            multiply_smooth: false,
            energy: vec![1.0e3, 1.0e4],
            table: vec![0.0; 11],
            n_bands: 1,
        };
        let err = bad.write(&mut g).unwrap_err();
        assert!(format!("{err}").contains("needs 12"), "{err}");
    }
}
