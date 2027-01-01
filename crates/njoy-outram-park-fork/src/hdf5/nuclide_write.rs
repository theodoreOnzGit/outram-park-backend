// SPDX-License-Identifier: AGPL-3.0-only

//! **Nuclide `.h5` writer** — GitHub #270 scope item 3.
//!
//! Ported from `IncidentNeutron.export_to_hdf5`, `Reaction.to_hdf5`,
//! `Product.to_hdf5`, `UncorrelatedAngleEnergy.to_hdf5`,
//! `AngleDistribution.to_hdf5` and `Tabulated1D.to_hdf5` in
//! `openmc/data/` at OpenMC `afa7a14`.
//!
//! # Why writing this is worth the format surface
//!
//! It turns every code-to-code comparison from "two codes, two data
//! pipelines" into "two codes, one library". The largest confound in the
//! cross-code studies this workspace already runs is that OpenMC reads an
//! ACE library built by NJOY while this crate reconstructs from ENDF
//! in-process — so a residual could be the transport or could be the data,
//! and telling them apart costs a separate study every time.
//!
//! # SCOPE: what this writer covers, and what it does not
//!
//! ~~This writes a **complete, transportable** file for a nuclide whose
//! reactions are **elastic scattering (MT=2) and capture (MT=102)**.~~
//! **CORRECTED 2026-09-24 (GitHub #304).** That restriction was real and is
//! gone: the writer now takes an arbitrary MT with arbitrary products, through
//! the law hierarchy in [`super::nuclide_laws`].
//!
//! **Why the old limit was invisible.** It was verified against `Syn1`, a
//! *synthetic* nuclide, which has whatever reactions its test gives it — so a
//! writer that could express only two of them was correct for everything it
//! was ever asked to write, and unable to express U-235. That is the same
//! shape as the SiC free-gas defect: a component that passes every check it
//! has, because the check was built around what it does rather than what it
//! is for.
//!
//! **What is expressible now:** any reaction whose products use `level`,
//! `watt`, `maxwell`, `evaporation`, `madland-nix`, `discrete_photon`,
//! `nbody`, or an `uncorrelated` angle distribution — so fission with an
//! evaluated Watt or Maxwell spectrum, the 39 discrete inelastic levels, and
//! elastic and capture as before. Plus ν̄ (`total_nu`) and the unresolved
//! resonance probability tables (`urr`).
//!
//! # TWO THINGS A THRESHOLD SCATTERING LAW DEMANDS OF THE CALLER
//!
//! **Never emit a finite cross section AT a `level` threshold** (enforced
//! below), and **let the energy grid reach thermal** (documented, not
//! enforced). Both come from the same upstream defect, GitHub #306.
//!
//! A finite cross section at the threshold is the dangerous one. OpenMC
//! interpolates between grid points, so it makes the MT non-zero *below* the
//! kinematic threshold; `LevelInelastic::sample` then returns a **negative**
//! centre-of-mass energy unclamped, the CM→lab conversion takes
//! `std::sqrt(E_in * E_cm)` of a negative product (`src/physics.cpp:1170`) and
//! yields **NaN**, and `Nuclide::calculate_xs` guards its energy range with
//! `<` and `>` — which **NaN fails on both sides** — so it falls through to a
//! binary search that indexes the log grid with `int(log(NaN))`. Measured
//! 2026-09-24: **SIGSEGV**, confirmed by gdb, and confirmed again by a
//! lab-frame control that skips the `sqrt` and exits 0 on the same file.
//!
//! A grid that stops above thermal is the milder one: a `level` law emits
//! arbitrarily close to zero just above its threshold, and OpenMC transports
//! such a particle by **extrapolating** below the table with a negative
//! interpolation factor rather than refusing. Measured on a 1 keV–20 MeV grid,
//! **4.9 % of the flux** fell below the library minimum and was transported
//! that way. With flat cross sections that extrapolation is exact, so it was
//! not an error there — but on a structured cross section it would not be
//! defensible, and nothing warns. It is documented rather than enforced
//! because the crisp invariant (the emission range lies inside the grid) is
//! unsatisfiable for a `level` law at *any* positive grid minimum, and a fuzzy
//! "probably low enough" check would be worse than saying so plainly.
//!
//! Production ENDF-derived libraries trip neither: they are exactly zero at
//! every threshold and reach 1e-5 eV.
//!
//! # ~~ACCEPTED LIMITATION: this writer is NOT at parity with OpenMC~~ (2026-09-24)
//!
//! ~~**Maintainer decision.** The rank-2 attribute limit is left standing, so
//! `continuous`, `correlated` and `kalbach-mann` are refused and a real U-235
//! cannot be written.~~ **CORRECTED 2026-12-26** (maintainer, gh:#2234, HDF5
//! parity): all three are written, through [`super::two_row_attr`].
//! Parity with OpenMC's `export_to_hdf5` is still **not established**: no
//! whole nuclide has been compared group by group.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use std::path::Path;

use hdf5_pure::{AttrValue, FileBuilder};

use crate::error::NjoyError;
use crate::hdf5::nuclide_laws::{reaction_label, EmissionMode, Product, UrrTables};

// Re-exported rather than redefined: two copies of a tabulated function or an
// angle distribution in one crate is how the two silently drift apart.
pub use crate::hdf5::nuclide_laws::{AngleDistribution, Tabulated1D};

/// OpenMC's `HDF5_VERSION` for neutron data.
pub const HDF5_VERSION: [i64; 2] = [3, 0];

/// One reaction to write.
///
/// Ported from `Reaction.to_hdf5`, `reaction.py:922`.
#[derive(Debug, Clone, PartialEq)]
pub struct ReactionData {
    /// MT number. Any MT is accepted; whether it can be *expressed* depends on
    /// its products' laws — see the module docs.
    pub mt: i32,
    /// Q value \[eV\].
    pub q_value: f64,
    /// Whether the secondary distribution is in the centre-of-mass frame.
    pub center_of_mass: bool,
    /// Cross section \[barn\] on the nuclide's energy grid.
    pub xs: Vec<f64>,
    /// Index of the first non-zero point — OpenMC's `threshold_idx`.
    pub threshold_idx: i64,
    /// Whether this reaction is a redundant sum of others.
    pub redundant: bool,
    /// The reaction's products, in upstream's `product_<i>` order.
    pub products: Vec<Product>,
}

impl ReactionData {
    /// Elastic scattering (MT=2) with a tabulated outgoing cosine.
    ///
    /// Elastic needs an angle and **no** energy law: the outgoing energy
    /// follows from two-body kinematics, which is why this was one of the two
    /// reactions the writer could express before #304.
    pub fn elastic(
        xs: Vec<f64>,
        angle: AngleDistribution,
        e_min: f64,
        e_max: f64,
    ) -> Result<Self, NjoyError> {
        Ok(Self {
            mt: 2,
            q_value: 0.0,
            center_of_mass: true,
            xs,
            threshold_idx: 0,
            redundant: false,
            products: vec![Product::prompt_neutron(
                crate::hdf5::nuclide_laws::AngleEnergy::Uncorrelated {
                    angle: Some(angle),
                    energy: None,
                },
                e_min,
                e_max,
            )?],
        })
    }

    /// Build from a **full-grid** cross section, trimming to the threshold.
    ///
    /// Callers reconstructing from ENDF or decoding ACE naturally hold a
    /// zero-padded array on the whole nuclide grid, but that is not what the
    /// file stores (see [`write_nuclide`]'s threshold check). This finds the
    /// first non-zero point, records it as `threshold_idx`, and keeps the tail
    /// -- so the conversion happens in one place rather than at every call
    /// site, where getting it wrong is silent.
    ///
    /// An all-zero cross section keeps `threshold_idx = 0` and the whole grid:
    /// a reaction that never occurs is still a reaction the file may list, and
    /// trimming it to nothing would write an empty dataset.
    ///
    /// **`threshold_idx` is the LAST ZERO, not the first non-zero.** Measured on
    /// upstream's own U-235: MT=51's stored cross section begins `0.0`, then
    /// `6.693e-11`, and `energy[threshold_idx]` equals the level law's threshold
    /// exactly. So the retained array keeps one zero at the front, which is
    /// also what the `level` check in [`write_nuclide`] requires — trimming to
    /// the first non-zero instead shifts the whole reaction one grid point up
    /// and puts a finite cross section AT the threshold, which segfaults
    /// OpenMC.
    pub fn from_full_grid(
        mt: i32,
        q_value: f64,
        center_of_mass: bool,
        full: &[f64],
        products: Vec<Product>,
    ) -> Self {
        let first = full
            .iter()
            .position(|&v| v != 0.0)
            .map(|i| i.saturating_sub(1))
            .unwrap_or(0);
        Self {
            mt,
            q_value,
            center_of_mass,
            xs: full[first..].to_vec(),
            threshold_idx: first as i64,
            redundant: false,
            products,
        }
    }

    /// Radiative capture (MT=102): a cross section and no neutron product.
    pub fn capture(q_value: f64, xs: Vec<f64>) -> Self {
        Self {
            mt: 102,
            q_value,
            center_of_mass: false,
            xs,
            threshold_idx: 0,
            redundant: false,
            products: vec![],
        }
    }

    /// Whether upstream would skip this reaction when exporting.
    ///
    /// Mirrors `IncidentNeutron.export_to_hdf5` (`neutron.py`): a redundant
    /// reaction is written only if it has a photon product or its MT is in
    /// upstream's `keep_mts`. Skipping the same ones matters because MT=4 is
    /// "sometimes needed for probability tables" in upstream's own words, so a
    /// writer that dropped it would produce a file OpenMC reads differently.
    pub fn skipped_by_upstream(&self) -> bool {
        if !self.redundant {
            return false;
        }
        const KEEP_MTS: [i32; 15] = [
            4, 16, 103, 104, 105, 106, 107, 203, 204, 205, 206, 207, 301, 444, 901,
        ];
        let has_photon = self.products.iter().any(|p| p.particle == "photon");
        !(has_photon || KEEP_MTS.contains(&self.mt))
    }
}

use super::from_njoy::NjoyExtras;

/// Everything a nuclide file carries.
#[derive(Debug, Clone, PartialEq)]
pub struct NuclideData {
    /// GND-style name, e.g. `"H1"`.
    pub name: String,
    /// Atomic number.
    pub z: i32,
    /// Mass number.
    pub a: i32,
    /// Metastable state, 0 for ground.
    pub metastable: i32,
    /// Target mass / neutron mass.
    pub atomic_weight_ratio: f64,
    /// Temperature label, e.g. `"294K"`.
    pub temperature: String,
    /// `kT` at that temperature \[eV\].
    pub kt_ev: f64,
    /// Energy grid \[eV\], ascending.
    pub energy: Vec<f64>,
    /// Reactions.
    pub reactions: Vec<ReactionData>,
    /// Total ν̄, written to the top-level `total_nu` group.
    ///
    /// Upstream writes this from a fission reaction's `derived_products[0]`,
    /// i.e. as a `Product` with `emission_mode = total`. **Without it OpenMC
    /// has no total neutron yield and a fissile nuclide cannot go critical**,
    /// so a fissionable nuclide missing it is refused rather than written.
    pub total_nu: Option<Product>,
    /// Unresolved-resonance probability tables, per temperature label.
    pub urr: Vec<(String, UrrTables)>,
}

/// Write a nuclide `.h5`.
///
/// # Errors
///
/// A malformed energy grid, a cross-section array that does not match it, an
/// elastic reaction with no angle distribution, a fissionable nuclide with no
/// `total_nu`, a product whose law cannot yet be expressed (see
/// [`super::nuclide_laws`]), or an I/O failure.
///
/// **An inexpressible law is refused, not skipped.** A file silently missing a
/// reaction or a distribution transports a different nuclide from the one the
/// caller described, and the resulting `k` is wrong by an amount nothing
/// reports.
pub fn write_nuclide<P: AsRef<Path>>(path: P, n: &NuclideData) -> Result<(), NjoyError> {
    write_checked(path.as_ref(), n, LevelThresholds::Refuse, None)
}

/// [`write_nuclide`] without the `level`-law threshold check and without the
/// total-ν̄ check (a prompt-only table has no `total_nu` group, in OpenMC's
/// file too): the file OpenMC's
/// `export_to_hdf5` would write for the same data, **even where transport from
/// it may crash** (see the check's comment below). For reproducing OpenMC's
/// files from an ACE table (gh:#2234); anything else wants [`write_nuclide`].
///
/// # Errors
///
/// As [`write_nuclide`], those two checks apart.
pub fn write_nuclide_as_openmc<P: AsRef<Path>>(path: P, n: &NuclideData) -> Result<(), NjoyError> {
    write_checked(path.as_ref(), n, LevelThresholds::AsGiven, None)
}

/// [`write_nuclide_as_openmc`] with what `IncidentNeutron.from_njoy` adds
/// beside the reactions ([`super::from_njoy`]).
pub(super) fn write_as_openmc_with(
    path: &Path,
    n: &NuclideData,
    extras: &NjoyExtras,
) -> Result<(), NjoyError> {
    write_checked(path, n, LevelThresholds::AsGiven, Some(extras))
}

/// What to do where the file OpenMC would write is one it should not transport:
/// a `level` law whose threshold the grid does not carry, or a fissionable
/// nuclide with no total ν̄.
#[derive(Clone, Copy, PartialEq, Eq)]
enum LevelThresholds {
    Refuse,
    AsGiven,
}

fn write_checked(
    path: &Path,
    n: &NuclideData,
    levels: LevelThresholds,
    extras: Option<&NjoyExtras>,
) -> Result<(), NjoyError> {
    if n.energy.len() < 2 {
        return Err(NjoyError::Hdf5(
            "a nuclide needs an energy grid of at least two points".into(),
        ));
    }
    if !n.energy.windows(2).all(|w| w[1] > w[0]) {
        return Err(NjoyError::Hdf5(
            "the energy grid must be strictly ascending".into(),
        ));
    }
    for r in &n.reactions {
        // **The xs array starts AT the threshold, it is not zero-padded.**
        // Upstream writes `data=self.xs[T].y`, whose first point is the
        // threshold, and records where that is in `threshold_idx`. Measured on
        // upstream's own U-235: MT=2 is 76027 points at threshold_idx 0, but
        // MT=52 is **697 points at threshold_idx 75330** -- and 697 + 75330 =
        // 76027. So the invariant is `len(xs) + threshold_idx == len(energy)`.
        //
        // This check used to demand the FULL grid length, which is the same
        // thing only when `threshold_idx == 0`. Both of `Syn1`'s reactions have
        // a zero threshold, so the writer passed every test it had while being
        // unable to express any threshold reaction -- the same shape of defect
        // as the MT restriction #304 was filed for. A zero-padded array is read
        // by OpenMC as though it began at the threshold, which shifts the cross
        // section instead of failing: on a fissile nuclide that produced a
        // runaway source and a run that never finished a batch.
        if r.xs.len() + r.threshold_idx as usize != n.energy.len() {
            return Err(NjoyError::Hdf5(format!(
                "MT={}: {} cross-section points at threshold_idx {} against a \
                 {}-point energy grid. OpenMC stores xs FROM the threshold \
                 onward, so len(xs) + threshold_idx must equal len(energy) \
                 (it needs {}). A zero-padded full-grid array is not refused by \
                 OpenMC -- it is read as though it started at the threshold, \
                 which shifts the cross section silently. Use \
                 ReactionData::from_full_grid to trim.",
                r.mt,
                r.xs.len(),
                r.threshold_idx,
                n.energy.len(),
                n.energy.len() - r.threshold_idx as usize
            )));
        }
        if r.mt == 2
            && !r.products.iter().any(|p| {
                matches!(
                    p.distribution.first(),
                    Some(crate::hdf5::nuclide_laws::AngleEnergy::Uncorrelated {
                        angle: Some(_),
                        ..
                    })
                )
            })
        {
            return Err(NjoyError::Hdf5(
                "elastic scattering needs an angle distribution; without one OpenMC has \
                 no way to sample the outgoing direction"
                    .into(),
            ));
        }
    }

    // **A `level` law needs a grid point AT its threshold.** Measured on
    // upstream's own U-235 (`xs_ref/U235.h5`, produced by
    // `IncidentNeutron.from_ace(...).export_to_hdf5(...)`): for MT=51/52/53 the
    // grid point at `threshold_idx` equals the level's own `threshold`
    // attribute to 1.3e-4, 7.6e-7 and 2.2e-7 relative, with the point below it
    // strictly under the threshold, and the product's angle grid starting
    // exactly at the threshold.
    //
    // That is not cosmetic. OpenMC interpolates the cross section between grid
    // points, so if the first non-zero point sits ABOVE the threshold, every
    // energy in the interval below it carries a non-zero interpolated MT, and a
    // collision sampled there enters `LevelInelastic::sample` with
    // `E < threshold`. The outgoing energy `mass_ratio * (E - threshold)` is
    // then NEGATIVE, and the subsequent grid lookup runs off the bottom of the
    // array: measured 2026-09-24, OpenMC **segfaults** rather than reporting
    // anything. A file that crashes the consumer is worse than one it rejects,
    // and nothing in this crate could have found it -- the file is entirely
    // self-consistent.
    let checked: &[ReactionData] = if levels == LevelThresholds::Refuse { &n.reactions } else { &[] };
    for r in checked {
        for (pi, prod) in r.products.iter().enumerate() {
            for d in &prod.distribution {
                let crate::hdf5::nuclide_laws::AngleEnergy::Uncorrelated {
                    energy: Some(crate::hdf5::nuclide_laws::EnergyDist::Level { threshold, .. }),
                    ..
                } = d
                else {
                    continue;
                };
                let ti = r.threshold_idx as usize;
                let e_thr = n.energy.get(ti).copied().unwrap_or(0.0);
                // **And the cross section must be ZERO at that point.** Measured
                // on upstream's U-235: MT=51/52/53/91 all carry exactly 0.0 at
                // their threshold index, rising from there (MT=51's next point
                // is 6.7e-11 barn). That is what makes a near-threshold
                // collision improbable, and it is load-bearing: a cross section
                // that STEPS from 0 to a finite value at the threshold makes
                // `mass_ratio * (E - threshold)` land arbitrarily close to zero
                // at a finite rate, and OpenMC has no guard for a particle
                // below the library's minimum energy -- `material.cpp:833`
                // computes `log(E / energy_min) / log_spacing` as a grid index,
                // which goes NEGATIVE and indexes out of bounds. Measured
                // 2026-09-24: a flat 1 barn step at the threshold segfaults
                // OpenMC after a few generations, with the threshold sitting
                // exactly on a grid point.
                if r.xs.first().copied().unwrap_or(0.0) != 0.0 {
                    return Err(NjoyError::Hdf5(format!(
                        "MT={} product_{pi}: the cross section is {:e} barn AT the \
                         `level` law's threshold, but it must be exactly zero there \
                         and rise above it, as upstream's own files do (U-235 \
                         MT=51/52/53/91 are all 0.0 at their threshold index). A step \
                         makes the outgoing energy `mass_ratio * (E - threshold)` land \
                         arbitrarily near zero at a finite rate, and OpenMC has NO \
                         guard for a particle below the library minimum -- it computes \
                         a logarithmic grid index that goes negative and reads out of \
                         bounds. Measured 2026-09-24: this SEGFAULTS rather than \
                         reporting anything.",
                        r.mt,
                        r.xs.first().copied().unwrap_or(0.0)
                    )));
                }
                if *threshold > 0.0 && (e_thr - *threshold).abs() / *threshold > 1.0e-3 {
                    return Err(NjoyError::Hdf5(format!(
                        "MT={} product_{pi}: the `level` law's threshold is {threshold:e} eV \
                         but the energy grid's first non-zero point (index {ti}) is \
                         {e_thr:e} eV. The grid must carry a point AT the threshold, as \
                         upstream's own files do, because OpenMC interpolates the cross \
                         section: a first point above the threshold makes every energy in \
                         the interval below it carry a non-zero MT, and a collision \
                         sampled there gives the level law E < threshold, hence a \
                         NEGATIVE outgoing energy. OpenMC SEGFAULTS on that rather than \
                         reporting it. Insert the threshold into the energy grid.",
                        r.mt
                    )));
                }
            }
        }
    }

    // A fissionable nuclide with no total nu-bar reads back with no neutron
    // yield at all, so it cannot go critical -- and nothing in the file says
    // so. Refuse rather than write it.
    let fissionable = n
        .reactions
        .iter()
        .any(|r| matches!(r.mt, 18 | 19 | 20 | 21 | 38));
    // A table with only a total nu-bar carries it on the fission reaction's
    // own product and has no `total_nu` group, as upstream writes it.
    let has_total = n.reactions.iter().any(|r| r.products.iter().any(|p| p.emission_mode == EmissionMode::Total));
    if fissionable && n.total_nu.is_none() && !has_total && levels == LevelThresholds::Refuse {
        return Err(NjoyError::Hdf5(
            "this nuclide has a fission reaction but no total_nu. OpenMC reads the \
             total neutron yield from the top-level `total_nu` group; without it the \
             nuclide fissions and emits nothing, so k is silently wrong rather than \
             absent. Set NuclideData::total_nu."
                .into(),
        ));
    }
    if let Some(t) = &n.total_nu {
        if t.emission_mode != EmissionMode::Total {
            return Err(NjoyError::Hdf5(format!(
                "total_nu must carry emission_mode = total, not {}; upstream writes it \
                 from a fission reaction's derived_products[0]",
                t.emission_mode.as_str()
            )));
        }
    }

    let mut b = FileBuilder::new();
    b.set_attr("filetype", AttrValue::AsciiString("data_neutron".into()));
    b.set_attr("version", AttrValue::I64Array(HDF5_VERSION.to_vec()));

    let mut g = b.create_group(&n.name);
    g.set_attr("Z", AttrValue::I64(i64::from(n.z)));
    g.set_attr("A", AttrValue::I64(i64::from(n.a)));
    g.set_attr("metastable", AttrValue::I64(i64::from(n.metastable)));
    g.set_attr(
        "atomic_weight_ratio",
        AttrValue::F64(n.atomic_weight_ratio),
    );

    {
        let mut kts = g.create_group("kTs");
        // **SCALAR, not a 1-element array.** Upstream writes
        // `ktg.create_dataset(temperature, data=self.kTs[i])` with a Python
        // float, so the dataset has rank 0. Writing shape `[1]` instead makes
        // `IncidentNeutron.temperatures` fail with
        // `TypeError: type numpy.ndarray doesn't define __round__` - which is
        // a confusing error a long way from its cause, and exactly the class
        // of defect a round trip through this crate's own reader could not
        // have found.
        kts.create_dataset(&n.temperature)
            .with_shape(&[])
            .with_f64_data(&[n.kt_ev]);
        g.add_group(kts.finish());
    }
    {
        let mut eg = g.create_group("energy");
        eg.create_dataset(&n.temperature).with_f64_data(&n.energy);
        if let Some((energy, _)) = extras.and_then(|x| x.elastic_0k.as_ref()) {
            eg.create_dataset("0K").with_f64_data(energy);
        }
        g.add_group(eg.finish());
    }

    let mut rxs = g.create_group("reactions");
    for r in &n.reactions {
        if r.skipped_by_upstream() {
            continue;
        }
        let mut rg = rxs.create_group(&format!("reaction_{:03}", r.mt));
        rg.set_attr("mt", AttrValue::I64(i64::from(r.mt)));
        rg.set_attr("label", AttrValue::AsciiString(reaction_label(r.mt)));
        rg.set_attr("Q_value", AttrValue::F64(r.q_value));
        rg.set_attr(
            "center_of_mass",
            AttrValue::I64(i64::from(r.center_of_mass)),
        );
        rg.set_attr("redundant", AttrValue::I64(i64::from(r.redundant)));

        {
            let mut tg = rg.create_group(&n.temperature);
            tg.create_dataset("xs")
                .with_f64_data(&r.xs)
                .set_attr("threshold_idx", AttrValue::I64(r.threshold_idx));
            rg.add_group(tg.finish());
        }
        if let Some((_, xs)) = extras.and_then(|x| x.elastic_0k.as_ref()).filter(|_| r.mt == 2) {
            let mut tg = rg.create_group("0K");
            tg.create_dataset("xs").with_f64_data(xs).set_attr("threshold_idx", AttrValue::I64(0));
            rg.add_group(tg.finish());
        }

        for (i, prod) in r.products.iter().enumerate() {
            let mut pg = rg.create_group(&format!("product_{i}"));
            prod.write(&mut pg).map_err(|e| {
                NjoyError::Hdf5(format!("MT={} product_{i}: {e}", r.mt))
            })?;
            rg.add_group(pg.finish());
        }
        rxs.add_group(rg.finish());
    }
    g.add_group(rxs.finish());

    if let Some(t) = &n.total_nu {
        let mut tg = g.create_group("total_nu");
        t.write(&mut tg)
            .map_err(|e| NjoyError::Hdf5(format!("total_nu: {e}")))?;
        g.add_group(tg.finish());
    }

    if !n.urr.is_empty() {
        let mut ug = g.create_group("urr");
        for (temp, tables) in &n.urr {
            let mut tg = ug.create_group(temp);
            tables
                .write(&mut tg)
                .map_err(|e| NjoyError::Hdf5(format!("urr/{temp}: {e}")))?;
            ug.add_group(tg.finish());
        }
        g.add_group(ug.finish());
    }

    if let Some(release) = extras.and_then(|x| x.fission_energy.as_ref()) {
        let mut fg = g.create_group("fission_energy_release");
        match release.write(&mut fg) {
            Ok(()) => {}
            Err(e) => return Err(e),
        }
        g.add_group(fg.finish());
    }

    b.add_group(g.finish());

    // `finish` rather than `FileBuilder::write`: the tabulated laws carry a
    // two-row attribute that is shaped on the serialised bytes.
    let bytes = match crate::hdf5::two_row_attr::finish(b) {
        Ok(bytes) => bytes,
        Err(e) => return Err(NjoyError::Hdf5(format!("writing nuclide {}: {e}", n.name))),
    };
    match std::fs::write(path, bytes) {
        Ok(()) => Ok(()),
        Err(e) => Err(NjoyError::Hdf5(format!("writing nuclide {}: {e}", n.name))),
    }
}

#[cfg(test)]
#[path = "nuclide_write_tests.rs"]
mod tests;
