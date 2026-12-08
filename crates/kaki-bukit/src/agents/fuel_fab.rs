// PROVENANCE
//   Upstream project: CYCAMORE <https://github.com/cyclus/cycamore>
//   Upstream file:    src/fuel_fab.h, src/fuel_fab.cc
//   Upstream commit:  fee8c80190e0b91dafccae6b1a3129dc544441e8
//   Upstream licence: BSD-3-Clause
//   Copyright (c) 2010-2016, University of Wisconsin Computational Nuclear
//   Engineering Research Group. All rights reserved.
//
//   Independent Rust translation, (C) 2026 Theodore Ong and the outram-park
//   contributors, AGPL-3.0-only. Relicensing is ONE-WAY.

//! A fuel fabrication facility: blends a fissile stream with a filler stream
//! (or a top-up stream with the fissile one) to match the neutronic
//! *equivalence weight* of whatever fuel is requested.
//!
//! # The method (upstream's class comment, restated)
//!
//! Every composition gets a weight
//!
//! ```text
//! w = Σ_i N_i (p_i - p_U238) / (p_Pu239 - p_U238),   p = ν σ_f - σ_a
//! ```
//!
//! with `N_i` the **atom** fraction of nuclide `i`, so pure U-238 weighs 0
//! and pure Pu-239 weighs 1 (Baker and Ross, 1963, via COSI). A request of
//! weight `w_tgt` between the filler weight `w_fill` and the fissile weight
//! `w_fiss` is met by the atom-fraction blend `(w_tgt - w_fill)/(w_fiss -
//! w_fill)` of fissile, converted to a mass fraction for mixing. If the
//! target is heavier than the fissile stream, the fissile stream plays
//! filler and the top-up stream plays fissile.
//!
//! # Nuclear data is a parameter, as everywhere in this crate
//!
//! Upstream reads `σ_f` and `σ_a` from PyNE's `simple_xs` table
//! (`pyne::simple_xs(nuc, "fission" | "absorption", spectrum)`) and atomic
//! masses from `pyne::atomic_mass`. Both are nuclear data, so here they are
//! caller-supplied: a [`SimpleXs`] table for the chosen [`Spectrum`] and an
//! [`AtomicMasses`] table. The ν values (2.85/2.5/2.43 thermal,
//! 3.1/2.63/2.58 fast) are **upstream code constants** in `CosiWeight`, not a
//! data table, and are translated as such in [`Spectrum::nu`].
//!
//! # Divergences from upstream, all explicit
//!
//! * **Atomic masses are held by the facility.** The bid phase
//!   ([`Facility::material_bids`]) is not handed the simulation's mass table,
//!   but blending needs one; the fab keeps its own and refuses
//!   ([`CyclusError::Value`]) a respond/accept call whose table differs.
//! * **A commodity may feed only one stream.** Upstream routes a delivery by
//!   the request pointer it answers; here a delivery is routed by commodity,
//!   so the constructor rejects a commodity named by two streams.
//! * **An unknown spectrum is rejected at construction** ([`Spectrum::from_upstream`]),
//!   where upstream throws `InvalidSimpleXS` at the first weight.
//! * Upstream's "weights do not span the request" warning is not emitted
//!   (this kernel has no warning channel); the bid is skipped as upstream.
//! * Positions are not ported. ~~Packaging … not ported.~~ **CORRECTED
//!   2026-12-01 (gh:#2017):** packaging is ported (`crate::package`);
//!   CYCAMORE `FuelFab` at `fee8c80` has no package parameter, so its trades
//!   are unpackaged there as here.

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use alloc::collections::BTreeMap;

use crate::agent::AgentId;
use crate::comp_math::{self, CompMap};
use crate::composition::{AtomicMasses, Composition};
use crate::context::Context;
use crate::error::{CyclusError, Result};
use crate::exchange::{
    Bid, BidPortfolio, CapacityConstraint, Converter, RequestPortfolio, DEFAULT_PREF,
};
use crate::limits::{abs, CY_LARGE_DOUBLE, CY_NEAR_ZERO, EPS_RSRC};
use crate::material::Material;
use crate::nuclide::Nuc;
use crate::resource::Resource;
use crate::toolkit::res_buf::{squash_all, ResBuf};

use super::{CommodRequests, Delivery, Facility, Order};

const U233: Nuc = Nuc::new(922330000);
const U235: Nuc = Nuc::new(922350000);
const U238: Nuc = Nuc::new(922380000);
const PU239: Nuc = Nuc::new(942390000);
const PU241: Nuc = Nuc::new(942410000);

/// The PyNE `simple_xs` energy group the weights are computed in. Upstream's
/// `spectrum` string.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spectrum {
    /// `"thermal"`: thermal ν values.
    Thermal,
    /// `"thermal_maxwell_ave"`.
    ThermalMaxwellAve,
    /// `"fission_spectrum_ave"`: the fast-reactor choice.
    FissionSpectrumAve,
    /// `"resonance_integral"`.
    ResonanceIntegral,
    /// `"fourteen_MeV"`.
    FourteenMeV,
}

impl Spectrum {
    /// Parses upstream's spectrum string: the five `simple_xs` groups
    /// `pyne::simple_xs` accepts.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] for any other string (upstream: an uncaught
    /// `InvalidSimpleXS` at the first weight).
    pub fn from_upstream(name: &str) -> Result<Self> {
        match name {
            "thermal" => Ok(Self::Thermal),
            "thermal_maxwell_ave" => Ok(Self::ThermalMaxwellAve),
            "fission_spectrum_ave" => Ok(Self::FissionSpectrumAve),
            "resonance_integral" => Ok(Self::ResonanceIntegral),
            "fourteen_MeV" => Ok(Self::FourteenMeV),
            _ => Err(CyclusError::Value("not a valid simple_xs energy group")),
        }
    }

    /// Average neutrons per fission, dimensionless: upstream `CosiWeight`'s
    /// constants (`fuel_fab.cc`). `"thermal"` uses U-235 2.43, U-233 2.5,
    /// Pu-239 and Pu-241 2.85; every other group uses upstream's fast set,
    /// U-235 2.58, U-233 2.63, Pu-239 and Pu-241 3.1. Every other nuclide,
    /// U-238 included, is 0.
    #[must_use]
    pub fn nu(self, nuc: Nuc) -> f64 {
        let (nu_pu239, nu_u233, nu_u235) = match self {
            Self::Thermal => (2.85, 2.5, 2.43),
            Self::ThermalMaxwellAve
            | Self::FissionSpectrumAve
            | Self::ResonanceIntegral
            | Self::FourteenMeV => (3.1, 2.63, 2.58),
        };
        // Upstream's if-chain, in its order; nu_pu241 = nu_pu239.
        if nuc == U235 {
            nu_u235
        } else if nuc == U233 {
            nu_u233
        } else if nuc == PU239 {
            nu_pu239
        } else if nuc == PU241 {
            nu_pu239
        } else {
            0.0
        }
    }
}

/// One-group microscopic cross sections for one [`Spectrum`]: PyNE's
/// `simple_xs` `"fission"` (`sigma_f`) and `"absorption"` (`sigma_a`)
/// columns, in barns. **Caller-supplied nuclear data**; this crate ships none.
///
/// A nuclide absent from the table has zero cross sections, which is what
/// upstream's `catch (pyne::InvalidSimpleXS)` does — except U-238 and
/// Pu-239, which upstream looks up outside the `try` and which are therefore
/// required ([`cosi_weight`] fails without them).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SimpleXs {
    table: BTreeMap<Nuc, (f64, f64)>,
}

impl SimpleXs {
    /// Builds a table from `(nuclide, sigma_f, sigma_a)` triples in barns.
    #[must_use]
    pub fn from_triples(rows: &[(Nuc, f64, f64)]) -> Self {
        let mut table = BTreeMap::new();
        for &(n, f, a) in rows {
            table.insert(n, (f, a));
        }
        Self { table }
    }

    /// `(sigma_f, sigma_a)` for `nuc`, in barns, if tabulated.
    #[must_use]
    pub fn get(&self, nuc: Nuc) -> Option<(f64, f64)> {
        self.table.get(&nuc).copied()
    }
}

/// `p = ν σ_f - σ_a` for a nuclide that must be tabulated (U-238, Pu-239).
fn reference_p(nuc: Nuc, spectrum: Spectrum, xs: &SimpleXs) -> Result<f64> {
    match xs.get(nuc) {
        Some((fiss, absorb)) => Ok(spectrum.nu(nuc) * fiss - absorb),
        None => Err(CyclusError::Key(
            "simple_xs table lacks U-238 or Pu-239, which every weight needs",
        )),
    }
}

/// The COSI equivalence weight of `c`, dimensionless. Upstream `CosiWeight`.
///
/// Uses `c`'s **atom** basis, normalised to 1, and sums in nuclide order with
/// upstream's operation order, `N * (p - p_u238) / (p_pu239 - p_u238)`.
///
/// # Errors
///
/// [`CyclusError::Key`] if `xs` lacks U-238 or Pu-239.
pub fn cosi_weight(c: &Composition, spectrum: Spectrum, xs: &SimpleXs) -> Result<f64> {
    let mut cm: CompMap = c.atom().clone();
    comp_math::normalize(&mut cm, 1.0);
    let p_u238 = match reference_p(U238, spectrum, xs) {
        Ok(p) => p,
        Err(e) => return Err(e),
    };
    let p_pu239 = match reference_p(PU239, spectrum, xs) {
        Ok(p) => p,
        Err(e) => return Err(e),
    };
    let mut w = 0.0;
    for (&nuc, &frac) in &cm {
        let nu = spectrum.nu(nuc);
        let (fiss, absorb) = match xs.get(nuc) {
            Some(pair) => pair,
            None => (0.0, 0.0),
        };
        let p = nu * fiss - absorb;
        w += frac * (p - p_u238) / (p_pu239 - p_u238);
    }
    Ok(w)
}

/// `true` if `w_target` lies in `[w_low, w_high]`, so a blend of the two
/// streams can reach it. Upstream `ValidWeights`.
#[must_use]
pub fn valid_weights(w_low: f64, w_target: f64, w_high: f64) -> bool {
    w_low <= w_target && w_target <= w_high
}

/// The atom fraction of the high-weight stream in the blend that hits
/// `w_target`, snapped to 0 or 1 within `eps`. Upstream `HighFrac`.
///
/// # Errors
///
/// [`CyclusError::Value`] if the weights do not span the target.
pub fn high_frac(w_low: f64, w_target: f64, w_high: f64, eps: f64) -> Result<f64> {
    if !valid_weights(w_low, w_target, w_high) {
        return Err(CyclusError::Value("low and high weights cannot meet target"));
    } else if w_low == w_high && w_target == w_low {
        return Ok(1.0);
    }
    let f = abs((w_target - w_low) / (w_high - w_low));
    if 1.0 - f < eps {
        return Ok(1.0);
    } else if f < eps {
        return Ok(0.0);
    }
    Ok(f)
}

/// `1 - high_frac(..)`: the low-weight stream's atom fraction. Upstream
/// `LowFrac`.
///
/// # Errors
///
/// As [`high_frac`].
pub fn low_frac(w_low: f64, w_target: f64, w_high: f64, eps: f64) -> Result<f64> {
    match high_frac(w_low, w_target, w_high, eps) {
        Ok(f) => Ok(1.0 - f),
        Err(e) => Err(e),
    }
}

/// Converts the atom fraction `n1/(n1+n2)` of stream `c1` in a `c1`+`c2`
/// blend to its mass fraction `m1/(m1+m2)`. Upstream `AtomToMassFrac`.
///
/// # Errors
///
/// Whatever [`AtomicMasses::mass_of`] reports.
pub fn atom_to_mass_frac(
    atomfrac: f64,
    c1: &Composition,
    c2: &Composition,
    masses: &AtomicMasses,
) -> Result<f64> {
    let mut n1 = c1.atom().clone();
    let mut n2 = c2.atom().clone();
    comp_math::normalize(&mut n1, atomfrac);
    comp_math::normalize(&mut n2, 1.0 - atomfrac);
    let mut mass1 = 0.0;
    for (&nuc, &n) in &n1 {
        match masses.mass_of(nuc) {
            Ok(m) => mass1 += n * m,
            Err(e) => return Err(e),
        }
    }
    let mut mass2 = 0.0;
    for (&nuc, &n) in &n2 {
        match masses.mass_of(nuc) {
            Ok(m) => mass2 += n * m,
            Err(e) => return Err(e),
        }
    }
    Ok(mass1 / (mass1 + mass2))
}

/// `std::min(a, b)`: `b` only if strictly less.
fn cmin(a: f64, b: f64) -> f64 {
    if b < a {
        b
    } else {
        a
    }
}

/// `std::max(a, b)`: `b` only if `a` is strictly less.
fn cmax(a: f64, b: f64) -> f64 {
    if a < b {
        b
    } else {
        a
    }
}

/// Which of upstream's three converters (`fuel_fab.cc`) to evaluate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stream {
    Fill,
    Fiss,
    Topup,
}

/// The state upstream's `FissConverter`/`FillConverter`/`TopupConverter`
/// capture at construction: three compositions and their weights.
struct StreamConverters {
    c_fill: Composition,
    c_fiss: Composition,
    c_topup: Composition,
    w_fill: f64,
    w_fiss: f64,
    w_topup: f64,
}

impl StreamConverters {
    /// Upstream `<X>Converter::convert(m)`: the kilograms of stream `s` that
    /// supplying `m` would use, `0` if `s` is not in the blend, or
    /// [`CY_LARGE_DOUBLE`] if `m` cannot be blended at all.
    fn convert(&self, s: Stream, m: &Material, fab: &FuelFab) -> Result<f64> {
        let w_tgt = match cosi_weight(m.comp(), fab.spectrum, &fab.xs) {
            Ok(w) => w,
            Err(e) => return Err(e),
        };
        let first = valid_weights(self.w_fill, w_tgt, self.w_fiss);
        let second = valid_weights(self.w_fiss, w_tgt, self.w_topup);
        let (frac, c1, c2) = match (s, first, second) {
            (Stream::Fiss, true, _) => (high_frac(self.w_fill, w_tgt, self.w_fiss, CY_NEAR_ZERO), &self.c_fiss, &self.c_fill),
            (Stream::Fiss, false, true) => (low_frac(self.w_fiss, w_tgt, self.w_topup, CY_NEAR_ZERO), &self.c_fiss, &self.c_topup),
            (Stream::Fill, true, _) => (low_frac(self.w_fill, w_tgt, self.w_fiss, CY_NEAR_ZERO), &self.c_fill, &self.c_fiss),
            (Stream::Fill, false, true) | (Stream::Topup, true, _) => return Ok(0.0),
            (Stream::Topup, false, true) => (high_frac(self.w_fiss, w_tgt, self.w_topup, CY_NEAR_ZERO), &self.c_topup, &self.c_fiss),
            (_, false, false) => return Ok(CY_LARGE_DOUBLE),
        };
        let frac = match frac {
            Ok(f) => f,
            Err(e) => return Err(e),
        };
        match atom_to_mass_frac(frac, c1, c2, &fab.masses) {
            Ok(mf) => Ok(mf * m.quantity()),
            Err(e) => Err(e),
        }
    }
}

/// A fuel fabrication facility. Upstream `cycamore::FuelFab`.
///
/// Three input buffers — filler, fissile and an optional top-up — each kept
/// as a single homogeneous material (squashed after every delivery), and one
/// output commodity supplied as an equivalence-weight blend, limited by the
/// buffers and a per-step throughput in kilograms.
#[derive(Debug, Clone, PartialEq)]
pub struct FuelFab {
    fill_commods: Vec<String>,
    fill_commod_prefs: Vec<f64>,
    fill_recipe: String,
    fill: ResBuf,
    fiss_commods: Vec<String>,
    fiss_commod_prefs: Vec<f64>,
    fiss_recipe: Option<String>,
    fiss: ResBuf,
    topup_commod: String,
    topup_pref: f64,
    topup_recipe: Option<String>,
    topup: ResBuf,
    outcommod: String,
    throughput: f64,
    spectrum: Spectrum,
    xs: SimpleXs,
    masses: AtomicMasses,
}

fn to_strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| (*s).to_string()).collect()
}

fn buffer(size: f64) -> Result<ResBuf> {
    ResBuf::with_capacity(size)
}

impl FuelFab {
    /// A fuel fab with upstream's defaults for every optional parameter:
    /// preference 1.0 on every commodity, no fissile recipe (a blank
    /// request), no top-up stream (size 0), unlimited throughput
    /// ([`CY_LARGE_DOUBLE`] kg/step).
    ///
    /// * `fill_commods`, `fill_recipe`, `fill_size` — filler stream
    ///   commodities, request recipe, buffer size in kg.
    /// * `fiss_commods`, `fiss_size` — fissile stream commodities, buffer kg.
    /// * `outcommod` — the fuel commodity supplied.
    /// * `spectrum`, `xs` — the weight group and its cross sections.
    /// * `masses` — atomic masses in u for every atom/mass conversion.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if a commodity list is empty (upstream
    /// `oneormore`), a size is negative, or a commodity feeds two streams.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        fill_commods: &[&str],
        fill_recipe: &str,
        fill_size: f64,
        fiss_commods: &[&str],
        fiss_size: f64,
        outcommod: &str,
        spectrum: Spectrum,
        xs: SimpleXs,
        masses: AtomicMasses,
    ) -> Result<Self> {
        if fill_commods.is_empty() || fiss_commods.is_empty() {
            return Err(CyclusError::Value("fill and fiss commodity lists need one or more entries"));
        }
        let fill = match buffer(fill_size) {
            Ok(b) => b,
            Err(e) => return Err(e),
        };
        let fiss = match buffer(fiss_size) {
            Ok(b) => b,
            Err(e) => return Err(e),
        };
        let topup = match buffer(0.0) {
            Ok(b) => b,
            Err(e) => return Err(e),
        };
        let fab = Self {
            fill_commods: to_strings(fill_commods),
            fill_commod_prefs: alloc::vec![DEFAULT_PREF; fill_commods.len()],
            fill_recipe: fill_recipe.to_string(),
            fill,
            fiss_commods: to_strings(fiss_commods),
            fiss_commod_prefs: alloc::vec![DEFAULT_PREF; fiss_commods.len()],
            fiss_recipe: None,
            fiss,
            topup_commod: String::new(),
            topup_pref: 1.0,
            topup_recipe: None,
            topup,
            outcommod: outcommod.to_string(),
            throughput: CY_LARGE_DOUBLE,
            spectrum,
            xs,
            masses,
        };
        match fab.check_streams() {
            Ok(()) => Ok(fab),
            Err(e) => Err(e),
        }
    }

    /// Rejects a commodity named by two streams (see the module docs).
    fn check_streams(&self) -> Result<()> {
        for c in &self.fill_commods {
            if self.fiss_commods.contains(c) || *c == self.topup_commod {
                return Err(CyclusError::Value("a commodity may feed only one FuelFab stream"));
            }
        }
        if self.fiss_commods.contains(&self.topup_commod) {
            return Err(CyclusError::Value("a commodity may feed only one FuelFab stream"));
        }
        Ok(())
    }

    /// Per-commodity filler request preferences. Upstream
    /// `fill_commod_prefs`.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if the count differs from the commodities'
    /// (upstream's `EnterNotify` `ValidationError`).
    pub fn with_fill_prefs(mut self, prefs: &[f64]) -> Result<Self> {
        if prefs.len() != self.fill_commods.len() {
            return Err(CyclusError::Value("fill_commod_prefs and fill_commods differ in length"));
        }
        self.fill_commod_prefs = prefs.to_vec();
        Ok(self)
    }

    /// Per-commodity fissile request preferences. Upstream
    /// `fiss_commod_prefs`.
    ///
    /// # Errors
    ///
    /// As [`with_fill_prefs`](Self::with_fill_prefs).
    pub fn with_fiss_prefs(mut self, prefs: &[f64]) -> Result<Self> {
        if prefs.len() != self.fiss_commods.len() {
            return Err(CyclusError::Value("fiss_commod_prefs and fiss_commods differ in length"));
        }
        self.fiss_commod_prefs = prefs.to_vec();
        Ok(self)
    }

    /// Requests fissile material of this recipe rather than a blank
    /// composition. Upstream `fiss_recipe`.
    #[must_use]
    pub fn with_fiss_recipe(mut self, recipe: &str) -> Self {
        self.fiss_recipe = Some(recipe.to_string());
        self
    }

    /// Adds the top-up stream: `size` kg of `recipe`, bought on `commod`.
    /// Upstream `topup_commod`, `topup_recipe`, `topup_size`.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if `size` is negative or `commod` already
    /// feeds another stream.
    pub fn with_topup(mut self, commod: &str, recipe: &str, size: f64) -> Result<Self> {
        self.topup = match buffer(size) {
            Ok(b) => b,
            Err(e) => return Err(e),
        };
        self.topup_commod = commod.to_string();
        self.topup_recipe = if recipe.is_empty() { None } else { Some(recipe.to_string()) };
        match self.check_streams() {
            Ok(()) => Ok(self),
            Err(e) => Err(e),
        }
    }

    /// The top-up request preference (default 1.0). Upstream `topup_pref`.
    #[must_use]
    pub fn with_topup_pref(mut self, pref: f64) -> Self {
        self.topup_pref = pref;
        self
    }

    /// Kilograms of fuel suppliable per time step. Upstream `throughput`;
    /// `0` turns bidding off.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if negative.
    pub fn with_throughput(mut self, kg_per_step: f64) -> Result<Self> {
        if kg_per_step < 0.0 {
            return Err(CyclusError::Value("throughput cannot be negative"));
        }
        self.throughput = kg_per_step;
        Ok(self)
    }

    /// The fuel commodity supplied.
    #[must_use]
    pub fn outcommod(&self) -> &str {
        &self.outcommod
    }

    /// The filler buffer.
    #[must_use]
    pub fn fill(&self) -> &ResBuf {
        &self.fill
    }

    /// The fissile buffer.
    #[must_use]
    pub fn fiss(&self) -> &ResBuf {
        &self.fiss
    }

    /// The top-up buffer.
    #[must_use]
    pub fn topup(&self) -> &ResBuf {
        &self.topup
    }

    fn weight(&self, c: &Composition) -> Result<f64> {
        cosi_weight(c, self.spectrum, &self.xs)
    }

    fn check_masses(&self, masses: &AtomicMasses) -> Result<()> {
        if *masses == self.masses {
            Ok(())
        } else {
            Err(CyclusError::Value("FuelFab's atomic masses differ from the simulation's"))
        }
    }

    /// The material a stream request asks for: `space` kg of `recipe`, or
    /// of a blank composition (`cyclus::NewBlankMaterial`).
    fn request_target(&self, ctx: &Context, space: f64, recipe: Option<&str>) -> Result<Resource> {
        let comp = match recipe {
            Some(r) => match ctx.recipe(r) {
                Ok(c) => c.clone(),
                Err(e) => return Err(e),
            },
            None => match Composition::from_mass(CompMap::new(), &self.masses) {
                Ok(c) => c,
                Err(e) => return Err(e),
            },
        };
        match Material::new(space, comp) {
            Ok(m) => Ok(Resource::from(m)),
            Err(e) => Err(e),
        }
    }

    /// One mutual-request portfolio over `commods` (upstream builds one per
    /// stream).
    fn stream_portfolio(
        &self,
        ctx: &Context,
        me: AgentId,
        space: f64,
        recipe: Option<&str>,
        commods: &[String],
        prefs: &[f64],
    ) -> Result<RequestPortfolio> {
        let target = match self.request_target(ctx, space, recipe) {
            Ok(t) => t,
            Err(e) => return Err(e),
        };
        let mut port = RequestPortfolio::new();
        let mut idx = Vec::with_capacity(commods.len());
        for (commod, pref) in commods.iter().zip(prefs) {
            match port.request(target.clone(), me, commod, *pref, false) {
                Ok(i) => idx.push(i),
                Err(e) => return Err(e),
            }
        }
        match port.add_mutual_reqs(&idx) {
            Ok(()) => Ok(port),
            Err(e) => Err(e),
        }
    }

    /// Upstream `ResBuf::Pop(qty, eps)`: the popped pieces squashed to one
    /// material (an empty pop is upstream's "cannot squash zero resources"
    /// error).
    fn pop(buf: &mut ResBuf, qty: f64, masses: &AtomicMasses) -> Result<Material> {
        let pieces = match buf.pop_qty_eps(qty, EPS_RSRC) {
            Ok(p) => p,
            Err(e) => return Err(e),
        };
        match squash_all(pieces, masses) {
            Ok(r) => r.into_material(),
            Err(e) => Err(e),
        }
    }

    /// The composition at the front of `buf`.
    fn peek_comp(buf: &ResBuf) -> Result<Composition> {
        match buf.peek() {
            Ok(r) => match r.as_material() {
                Some(m) => Ok(m.comp().clone()),
                None => Err(CyclusError::Value("FuelFab buffers hold only materials")),
            },
            Err(e) => Err(e),
        }
    }

    /// The weight of `buf`'s front material, or 0 for an empty buffer.
    fn buffer_weight(&self, buf: &ResBuf) -> Result<f64> {
        if buf.count() > 0 {
            match Self::peek_comp(buf) {
                Ok(c) => self.weight(&c),
                Err(e) => Err(e),
            }
        } else {
            Ok(0.0)
        }
    }

    /// `qty`, snapped to the buffer quantity when within `eps_rsrc` of it
    /// (upstream's repeated `if (abs(q - buf.quantity()) < eps) q = min(..)`).
    fn snap(q: f64, buf: &ResBuf) -> f64 {
        if abs(q - buf.quantity()) < EPS_RSRC {
            cmin(buf.quantity(), q)
        } else {
            q
        }
    }

    /// One blended order: `frac_hi` of `hi` + the rest of `lo`, both buffers
    /// popped. `pop_second` is upstream's `if (<x>_frac > 0)` guard. The
    /// material popped first is `first` (upstream always pops fiss first).
    fn blend_order(
        first: &mut ResBuf,
        first_qty: f64,
        second: &mut ResBuf,
        second_qty: f64,
        pop_second: bool,
        masses: &AtomicMasses,
    ) -> Result<Material> {
        let mut m = match Self::pop(first, first_qty, masses) {
            Ok(m) => m,
            Err(e) => return Err(e),
        };
        if pop_second {
            let other = match Self::pop(second, second_qty, masses) {
                Ok(o) => o,
                Err(e) => return Err(e),
            };
            match m.absorb(other, masses) {
                Ok(()) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(m)
    }

    /// Upstream `GetMatlTrades`' body for one order.
    #[allow(clippy::too_many_arguments)]
    fn fill_order(
        &mut self,
        tgt: &Material,
        qty: f64,
        w_fill: f64,
        w_fiss: f64,
        w_topup: f64,
    ) -> Result<Material> {
        let masses = self.masses.clone();
        let w_tgt = match self.weight(tgt.comp()) {
            Ok(w) => w,
            Err(e) => return Err(e),
        };
        if self.fiss.count() == 0 {
            // Straight filler.
            let fillqty = Self::snap(qty, &self.fill);
            return Self::pop(&mut self.fill, fillqty, &masses);
        } else if self.fill.count() == 0 && valid_weights(w_fill, w_tgt, w_fiss) {
            // Straight fissile.
            let fissqty = Self::snap(qty, &self.fiss);
            return Self::pop(&mut self.fiss, fissqty, &masses);
        }
        let c_fiss = match Self::peek_comp(&self.fiss) {
            Ok(c) => c,
            Err(e) => return Err(e),
        };
        if valid_weights(w_fill, w_tgt, w_fiss) {
            let c_fill = match Self::peek_comp(&self.fill) {
                Ok(c) => c,
                Err(e) => return Err(e),
            };
            let fiss_frac = match high_frac(w_fill, w_tgt, w_fiss, CY_NEAR_ZERO) {
                Ok(f) => f,
                Err(e) => return Err(e),
            };
            let fill_frac = match low_frac(w_fill, w_tgt, w_fiss, CY_NEAR_ZERO) {
                Ok(f) => f,
                Err(e) => return Err(e),
            };
            let fiss_frac = match atom_to_mass_frac(fiss_frac, &c_fiss, &c_fill, &masses) {
                Ok(f) => f,
                Err(e) => return Err(e),
            };
            let fill_frac = match atom_to_mass_frac(fill_frac, &c_fill, &c_fiss, &masses) {
                Ok(f) => f,
                Err(e) => return Err(e),
            };
            let fissqty = Self::snap(fiss_frac * qty, &self.fiss);
            let fillqty = Self::snap(fill_frac * qty, &self.fill);
            Self::blend_order(&mut self.fiss, fissqty, &mut self.fill, fillqty, fill_frac > 0.0, &masses)
        } else {
            let c_topup = match Self::peek_comp(&self.topup) {
                Ok(c) => c,
                Err(e) => return Err(e),
            };
            let topup_frac = match high_frac(w_fiss, w_tgt, w_topup, CY_NEAR_ZERO) {
                Ok(f) => f,
                Err(e) => return Err(e),
            };
            let fiss_frac = 1.0 - topup_frac;
            let topup_frac = match atom_to_mass_frac(topup_frac, &c_topup, &c_fiss, &masses) {
                Ok(f) => f,
                Err(e) => return Err(e),
            };
            let fiss_frac = match atom_to_mass_frac(fiss_frac, &c_fiss, &c_topup, &masses) {
                Ok(f) => f,
                Err(e) => return Err(e),
            };
            let fissqty = Self::snap(fiss_frac * qty, &self.fiss);
            let topupqty = Self::snap(topup_frac * qty, &self.topup);
            Self::blend_order(&mut self.fiss, fissqty, &mut self.topup, topupqty, topup_frac > 0.0, &masses)
        }
    }

    /// Two-stream offer: `hi_frac` (atom) of `c_hi` blended with `c_lo` for
    /// `tgt_qty` kg; returns upstream's `m1` (the high-weight material
    /// absorbing the low-weight one).
    fn offer(
        &self,
        hi_frac: f64,
        c_hi: &Composition,
        c_lo: &Composition,
        tgt_qty: f64,
    ) -> Result<Material> {
        let lo_frac = 1.0 - hi_frac;
        let hi_mf = match atom_to_mass_frac(hi_frac, c_hi, c_lo, &self.masses) {
            Ok(f) => f,
            Err(e) => return Err(e),
        };
        let lo_mf = match atom_to_mass_frac(lo_frac, c_lo, c_hi, &self.masses) {
            Ok(f) => f,
            Err(e) => return Err(e),
        };
        let hi = match Material::new(hi_mf * tgt_qty, c_hi.clone()) {
            Ok(m) => m,
            Err(e) => return Err(e),
        };
        let lo = match Material::new(lo_mf * tgt_qty, c_lo.clone()) {
            Ok(m) => m,
            Err(e) => return Err(e),
        };
        let mut m1 = hi;
        match m1.absorb(lo, &self.masses) {
            Ok(()) => Ok(m1),
            Err(e) => Err(e),
        }
    }
}

impl Facility for FuelFab {
    /// Upstream `GetMatlRequests`: one mutual portfolio per stream with
    /// room above `eps_rsrc`, in upstream's order fiss, fill, top-up.
    fn material_requests(&mut self, ctx: &mut Context, me: AgentId) -> Result<Vec<RequestPortfolio>> {
        let mut ports = Vec::new();
        if self.fiss.space() > EPS_RSRC {
            match self.stream_portfolio(ctx, me, self.fiss.space(), self.fiss_recipe.as_deref(),
                                        &self.fiss_commods, &self.fiss_commod_prefs) {
                Ok(p) => ports.push(p),
                Err(e) => return Err(e),
            }
        }
        if self.fill.space() > EPS_RSRC {
            match self.stream_portfolio(ctx, me, self.fill.space(), Some(self.fill_recipe.as_str()),
                                        &self.fill_commods, &self.fill_commod_prefs) {
                Ok(p) => ports.push(p),
                Err(e) => return Err(e),
            }
        }
        if self.topup.space() > EPS_RSRC {
            // A single request, no mutual set (upstream).
            let target = match self.request_target(ctx, self.topup.space(), self.topup_recipe.as_deref()) {
                Ok(t) => t,
                Err(e) => return Err(e),
            };
            let mut port = RequestPortfolio::new();
            match port.request(target, me, &self.topup_commod, self.topup_pref, false) {
                Ok(_) => ports.push(port),
                Err(e) => return Err(e),
            }
        }
        Ok(ports)
    }

    /// Upstream `AcceptMatlTrades`: route each delivery to its stream
    /// buffer, then squash each buffer to one homogeneous material.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] for a commodity no stream requests (upstream:
    /// "overmatched on requests") or a buffer overflow.
    fn accept_trades(&mut self, _ctx: &mut Context, deliveries: Vec<Delivery>, masses: &AtomicMasses) -> Result<()> {
        match self.check_masses(masses) {
            Ok(()) => {}
            Err(e) => return Err(e),
        }
        for d in deliveries {
            let buf = if self.fill_commods.contains(&d.commodity) {
                &mut self.fill
            } else if d.commodity == self.topup_commod {
                &mut self.topup
            } else if self.fiss_commods.contains(&d.commodity) {
                &mut self.fiss
            } else {
                return Err(CyclusError::Value("cycamore::FuelFab was overmatched on requests"));
            };
            match buf.push(d.resource) {
                Ok(()) => {}
                Err(rejected) => return Err(rejected.error().clone()),
            }
        }
        for buf in [&mut self.fill, &mut self.fiss, &mut self.topup] {
            match buf.squash(masses) {
                Ok(()) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// Upstream `GetMatlBids`: one blended bid per request on the output
    /// commodity whose weight the streams span, under four constraints in
    /// upstream's order — filler, fissile and top-up inventories (each at
    /// least `CY_NEAR_ZERO` kg, through bid-supplied converter values) and
    /// the throughput.
    fn material_bids(
        &mut self,
        ctx: &mut Context,
        me: AgentId,
        commod_requests: &CommodRequests,
    ) -> Result<Vec<BidPortfolio>> {
        let Some(reqs) = commod_requests.get(&self.outcommod) else {
            return Ok(Vec::new());
        };
        if self.throughput == 0.0 || reqs.is_empty() {
            return Ok(Vec::new());
        }

        let c_fill = if self.fill.count() > 0 {
            Self::peek_comp(&self.fill)
        } else {
            match ctx.recipe(&self.fill_recipe) {
                Ok(c) => Ok(c.clone()),
                Err(e) => Err(e),
            }
        };
        let c_fill = match c_fill {
            Ok(c) => c,
            Err(e) => return Err(e),
        };
        let w_fill = match self.weight(&c_fill) {
            Ok(w) => w,
            Err(e) => return Err(e),
        };

        let mut w_topup = 0.0;
        let mut c_topup = c_fill.clone();
        let topup_src = if self.topup.count() > 0 {
            Some(Self::peek_comp(&self.topup))
        } else {
            match &self.topup_recipe {
                Some(r) => Some(match ctx.recipe(r) {
                    Ok(c) => Ok(c.clone()),
                    Err(e) => Err(e),
                }),
                None => None,
            }
        };
        if let Some(c) = topup_src {
            c_topup = match c {
                Ok(c) => c,
                Err(e) => return Err(e),
            };
            w_topup = match self.weight(&c_topup) {
                Ok(w) => w,
                Err(e) => return Err(e),
            };
        }

        let mut w_fiss = w_fill; // trade straight fill with no fissile
        let mut c_fiss = c_fill.clone();
        let fiss_src = if self.fiss.count() > 0 {
            Some(Self::peek_comp(&self.fiss))
        } else {
            match &self.fiss_recipe {
                Some(r) => Some(match ctx.recipe(r) {
                    Ok(c) => Ok(c.clone()),
                    Err(e) => Err(e),
                }),
                None => None,
            }
        };
        if let Some(c) = fiss_src {
            c_fiss = match c {
                Ok(c) => c,
                Err(e) => return Err(e),
            };
            w_fiss = match self.weight(&c_fiss) {
                Ok(w) => w,
                Err(e) => return Err(e),
            };
        }

        // The converters recompute every weight from the compositions — so
        // with no top-up stream their w_topup is w_fill, not 0.
        let conv_w_fill = w_fill;
        let conv_w_fiss = match self.weight(&c_fiss) {
            Ok(w) => w,
            Err(e) => return Err(e),
        };
        let conv_w_topup = match self.weight(&c_topup) {
            Ok(w) => w,
            Err(e) => return Err(e),
        };
        let conv = StreamConverters {
            c_fill: c_fill.clone(),
            c_fiss: c_fiss.clone(),
            c_topup: c_topup.clone(),
            w_fill: conv_w_fill,
            w_fiss: conv_w_fiss,
            w_topup: conv_w_topup,
        };

        let mut port = BidPortfolio::new();
        for (rid, req) in reqs {
            let Some(tgt) = req.target().as_material() else {
                return Err(CyclusError::Value("FuelFab answers only material requests"));
            };
            let w_tgt = match self.weight(tgt.comp()) {
                Ok(w) => w,
                Err(e) => return Err(e),
            };
            let tgt_qty = tgt.quantity();
            let offer = if valid_weights(w_fill, w_tgt, w_fiss) {
                match high_frac(w_fill, w_tgt, w_fiss, CY_NEAR_ZERO) {
                    Ok(f) => self.offer(f, &c_fiss, &c_fill, tgt_qty),
                    Err(e) => Err(e),
                }
            } else if self.topup.count() > 0 && valid_weights(w_fiss, w_tgt, w_topup) {
                match high_frac(w_fiss, w_tgt, w_topup, CY_NEAR_ZERO) {
                    Ok(f) => self.offer(f, &c_topup, &c_fiss, tgt_qty),
                    Err(e) => Err(e),
                }
            } else {
                // Upstream warns when it has fiss and fill (or top-up)
                // inventory but cannot span the target; either way, no bid.
                continue;
            };
            let m1 = match offer {
                Ok(m) => m,
                Err(e) => return Err(e),
            };
            let mut converted = Vec::with_capacity(3);
            for s in [Stream::Fill, Stream::Fiss, Stream::Topup] {
                match conv.convert(s, &m1, self) {
                    Ok(v) => converted.push(v),
                    Err(e) => return Err(e),
                }
            }
            let bid = match Bid::new(*rid, Resource::from(m1), me, false) {
                Ok(b) => b.with_converted(converted),
                Err(e) => return Err(e),
            };
            match port.add_bid(bid) {
                Ok(_) => {}
                Err(e) => return Err(e),
            }
        }
        if port.bids().is_empty() {
            // Upstream inserts the portfolio anyway; with no bids it has no
            // arcs and changes nothing.
            return Ok(Vec::new());
        }
        let caps = [
            (cmax(self.fill.quantity(), CY_NEAR_ZERO), Converter::BidSupplied(0)),
            (cmax(self.fiss.quantity(), CY_NEAR_ZERO), Converter::BidSupplied(1)),
            (cmax(self.topup.quantity(), CY_NEAR_ZERO), Converter::BidSupplied(2)),
            (self.throughput, Converter::Quantity),
        ];
        for (cap, c) in caps {
            match CapacityConstraint::with_converter(cap, c) {
                Ok(cc) => port.add_constraint(cc),
                Err(e) => return Err(e),
            }
        }
        Ok(alloc::vec![port])
    }

    /// Upstream `GetMatlTrades`: pops and blends each matched order.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if matched above throughput (beyond
    /// `eps_rsrc`), if a buffer cannot cover a pop, or — faithfully — if a
    /// blend pops zero kilograms from a non-empty buffer (upstream's
    /// "cannot squash zero resources together").
    fn respond_to_trades(&mut self, _ctx: &mut Context, orders: &[Order], masses: &AtomicMasses) -> Result<Vec<Resource>> {
        match self.check_masses(masses) {
            Ok(()) => {}
            Err(e) => return Err(e),
        }
        let w_fill = match self.buffer_weight(&self.fill) {
            Ok(w) => w,
            Err(e) => return Err(e),
        };
        let w_topup = match self.buffer_weight(&self.topup) {
            Ok(w) => w,
            Err(e) => return Err(e),
        };
        let w_fiss = match self.buffer_weight(&self.fiss) {
            Ok(w) => w,
            Err(e) => return Err(e),
        };
        let mut out = Vec::with_capacity(orders.len());
        let mut tot = 0.0;
        for o in orders {
            let Some(tgt) = o.target.as_material() else {
                return Err(CyclusError::Value("FuelFab answers only material requests"));
            };
            let qty = o.trade.amt;
            tot += qty;
            if tot > self.throughput + EPS_RSRC {
                return Err(CyclusError::Value("FuelFab was matched above throughput limit"));
            }
            match self.fill_order(tgt, qty, w_fill, w_fiss, w_topup) {
                Ok(m) => out.push(Resource::from(m)),
                Err(e) => return Err(e),
            }
        }
        Ok(out)
    }

    fn summary(&self) -> String {
        let mut s = String::from("FuelFab supplying ");
        s.push_str(&self.outcommod);
        s
    }
}

#[cfg(test)]
mod tests {
    //! Unit tests use a **synthetic** cross-section table (round numbers,
    //! not data); the differential test supplies PyNE's values.
    use super::*;
    use crate::exchange::{Request, RequestId, Trade, BidId};
    use crate::sim::SimInfo;

    fn xs() -> SimpleXs {
        // Synthetic: chosen so weights are easy to reason about.
        SimpleXs::from_triples(&[
            (U238, 0.0, 2.0),
            (PU239, 700.0, 1000.0),
            (U235, 600.0, 700.0),
        ])
    }

    fn masses() -> AtomicMasses {
        AtomicMasses::MassNumber
    }

    fn comp(pairs: &[(Nuc, f64)]) -> Composition {
        let m: CompMap = pairs.iter().copied().collect();
        match Composition::from_mass(m, &masses()) {
            Ok(c) => c,
            Err(e) => panic!("composition: {e:?}"),
        }
    }

    fn ok<T>(r: Result<T>) -> T {
        match r {
            Ok(v) => v,
            Err(e) => panic!("unexpected error: {e:?}"),
        }
    }

    fn ctx() -> Context {
        let mut c = ok(Context::new(SimInfo::new(5)));
        ok(c.add_recipe("natu", comp(&[(U235, 0.007), (U238, 0.993)])));
        ok(c.add_recipe("uox", comp(&[(U235, 0.04), (U238, 0.96)])));
        ok(c.add_recipe("pu", comp(&[(PU239, 1.0)])));
        ok(c.add_recipe("u", comp(&[(U238, 1.0)])));
        c
    }

    fn fab() -> FuelFab {
        ok(FuelFab::new(&["natu"], "natu", 100.0, &["pu"], 100.0, "fuel", Spectrum::Thermal, xs(), masses()))
            .with_fiss_recipe("pu")
    }

    #[test]
    fn reference_nuclides_weigh_zero_and_one() {
        // Upstream CosiWeight test: pure Pu-239 is 1, pure U-238 is 0, and
        // a 50/50 atom mix is 0.5 (weights are atom-based).
        for s in [Spectrum::Thermal, Spectrum::FissionSpectrumAve] {
            assert_eq!(ok(cosi_weight(&comp(&[(PU239, 1.0)]), s, &xs())), 1.0);
            assert_eq!(ok(cosi_weight(&comp(&[(U238, 1.0)]), s, &xs())), 0.0);
            let m: CompMap = [(U238, 1.0), (PU239, 1.0)].into_iter().collect();
            let c = ok(Composition::from_atom(m, &masses()));
            assert_eq!(ok(cosi_weight(&c, s, &xs())), 0.5);
        }
        // An untabulated nuclide has zero cross sections, not an error.
        let w = ok(cosi_weight(&comp(&[(Nuc::new(942440000), 1.0)]), Spectrum::Thermal, &xs()));
        assert_eq!(w, 2.0 / 997.0); // p = 0, p_u238 = -2, p_pu239 = 995
        // Missing a reference nuclide is an error.
        let thin = SimpleXs::from_triples(&[(U238, 0.0, 2.0)]);
        assert!(cosi_weight(&comp(&[(U238, 1.0)]), Spectrum::Thermal, &thin).is_err());
    }

    #[test]
    fn nu_values_and_spectrum_names_follow_upstream() {
        assert_eq!(Spectrum::Thermal.nu(PU241), 2.85);
        assert_eq!(Spectrum::Thermal.nu(U233), 2.5);
        assert_eq!(Spectrum::FissionSpectrumAve.nu(U235), 2.58);
        assert_eq!(Spectrum::FourteenMeV.nu(U238), 0.0);
        for (s, e) in [
            ("thermal", Spectrum::Thermal),
            ("thermal_maxwell_ave", Spectrum::ThermalMaxwellAve),
            ("fission_spectrum_ave", Spectrum::FissionSpectrumAve),
            ("resonance_integral", Spectrum::ResonanceIntegral),
            ("fourteen_MeV", Spectrum::FourteenMeV),
        ] {
            assert_eq!(ok(Spectrum::from_upstream(s)), e);
        }
        assert!(Spectrum::from_upstream("fast").is_err());
    }

    #[test]
    fn fractions_follow_upstreams_high_low_and_valid_rules() {
        // Upstream HighFrac / LowFrac / ValidWeights tests.
        let (lo, t, hi) = (0.1, 0.4, 0.9);
        assert!(valid_weights(lo, t, hi));
        assert!(!valid_weights(hi, t, lo));
        assert!(high_frac(hi, t, lo, CY_NEAR_ZERO).is_err());
        assert!(low_frac(t, lo, hi, CY_NEAR_ZERO).is_err());
        assert_eq!(ok(high_frac(lo, t, hi, CY_NEAR_ZERO)), ((t - lo) / (hi - lo)));
        assert_eq!(ok(low_frac(lo, t, hi, CY_NEAR_ZERO)), 1.0 - (t - lo) / (hi - lo));
        assert_eq!(ok(high_frac(0.5, 0.5, 0.5, CY_NEAR_ZERO)), 1.0);
        assert_eq!(ok(high_frac(0.0, 1e-12, 1.0, CY_NEAR_ZERO)), 0.0);
        assert_eq!(ok(high_frac(0.0, 1.0 - 1e-12, 1.0, CY_NEAR_ZERO)), 1.0);
    }

    #[test]
    fn atom_to_mass_frac_weights_by_atomic_mass() {
        let a = comp(&[(PU239, 1.0)]);
        let b = comp(&[(U238, 1.0)]);
        let f = ok(atom_to_mass_frac(0.5, &a, &b, &masses()));
        assert_eq!(f, 0.5 * 239.0 / (0.5 * 239.0 + 0.5 * 238.0));
        assert_eq!(ok(atom_to_mass_frac(0.0, &a, &b, &masses())), 0.0);
    }

    #[test]
    fn configuration_is_validated() {
        assert!(FuelFab::new(&[], "natu", 1.0, &["pu"], 1.0, "f", Spectrum::Thermal, xs(), masses()).is_err());
        assert!(FuelFab::new(&["a"], "natu", 1.0, &["a"], 1.0, "f", Spectrum::Thermal, xs(), masses()).is_err());
        assert!(FuelFab::new(&["a"], "natu", -1.0, &["b"], 1.0, "f", Spectrum::Thermal, xs(), masses()).is_err());
        let f = fab();
        assert!(f.clone().with_fill_prefs(&[1.0, 2.0]).is_err());
        assert!(f.clone().with_fiss_prefs(&[]).is_err());
        assert!(f.clone().with_topup("pu", "pu", 1.0).is_err());
        assert!(f.clone().with_throughput(-1.0).is_err());
        let f = ok(ok(ok(f.with_fill_prefs(&[2.0])).with_fiss_prefs(&[3.0])).with_topup("t", "", 5.0))
            .with_topup_pref(0.5);
        assert_eq!(f.outcommod(), "fuel");
        assert_eq!(f.topup().capacity(), 5.0);
        assert!(f.summary().contains("fuel"));
    }

    fn fuel_request(c: &Context, qty: f64, recipe: &str) -> CommodRequests {
        let target = Resource::from(ok(Material::new(qty, ok(c.recipe(recipe)).clone())));
        let req = ok(Request::simple(target, AgentId(9), "fuel"));
        let mut m = CommodRequests::new();
        m.insert("fuel".to_string(), alloc::vec![(RequestId { portfolio: 0, index: 0 }, req)]);
        m
    }

    fn deliver(commodity: &str, qty: f64, c: &Context, recipe: &str) -> Delivery {
        Delivery {
            trade: Trade::new(RequestId { portfolio: 0, index: 0 }, BidId { portfolio: 0, index: 0 }, qty),
            commodity: commodity.to_string(),
            resource: Resource::from(ok(Material::new(qty, ok(c.recipe(recipe)).clone()))),
        }
    }

    #[test]
    fn requests_bids_and_blends_one_order() {
        let mut c = ctx();
        let mut f = fab();
        let ports = ok(f.material_requests(&mut c, AgentId(0)));
        assert_eq!(ports.len(), 2); // fiss then fill; no top-up stream
        assert_eq!(ports[0].requests()[0].commodity(), "pu");

        // Empty buffers: still bids (from the recipes), capacity ~1e-8 kg.
        let reqs = fuel_request(&c, 10.0, "uox");
        let bids = ok(f.material_bids(&mut c, AgentId(0), &reqs));
        assert_eq!(bids[0].constraints().len(), 4);

        let got = alloc::vec![deliver("natu", 60.0, &c, "natu"), deliver("natu", 40.0, &c, "natu"),
            deliver("pu", 100.0, &c, "pu")];
        ok(f.accept_trades(&mut c, got, &masses()));
        assert_eq!(f.fill().count(), 1); // squashed
        assert_eq!(f.fill().quantity(), 100.0);

        let reqs = fuel_request(&c, 10.0, "uox");
        let bids = ok(f.material_bids(&mut c, AgentId(0), &reqs));
        let b = &bids[0].bids()[0];
        // Converted amounts: fill and fiss shares summing to the offer, no top-up.
        let (fill_kg, fiss_kg, topup_kg) = (ok(b.converted(0)), ok(b.converted(1)), ok(b.converted(2)));
        assert!(abs(fill_kg + fiss_kg - b.quantity()) < 1e-12);
        assert_eq!(topup_kg, 0.0);

        let order = Order {
            trade: Trade::new(RequestId { portfolio: 0, index: 0 }, BidId { portfolio: 0, index: 0 }, 10.0),
            commodity: "fuel".to_string(),
            target: reqs["fuel"][0].1.target().clone(),
        };
        let out = ok(f.respond_to_trades(&mut c, &[order.clone()], &masses()));
        assert!(abs(out[0].quantity() - 10.0) < 1e-12);
        let got = match out[0].as_material() {
            Some(m) => m.comp().clone(),
            None => panic!("fuel must be a material"),
        };
        let w = ok(cosi_weight(&got, Spectrum::Thermal, &xs()));
        let w_tgt = ok(cosi_weight(ok(c.recipe("uox")), Spectrum::Thermal, &xs()));
        assert!(abs(w - w_tgt) < 1e-12);

        // Over the throughput: refused.
        let mut g = ok(f.clone().with_throughput(5.0));
        assert!(g.respond_to_trades(&mut c, &[order], &masses()).is_err());
        // A foreign mass table is refused.
        assert!(f.respond_to_trades(&mut c, &[], &AtomicMasses::from_pairs(&[])).is_err());
        // An unrequested commodity is an overmatch.
        let zzz = alloc::vec![deliver("zzz", 1.0, &c, "u")];
        assert!(f.accept_trades(&mut c, zzz, &masses()).is_err());
    }

    #[test]
    fn zero_throughput_and_unrelated_commodities_give_no_bids() {
        let mut c = ctx();
        let mut f = ok(fab().with_throughput(0.0));
        let reqs = fuel_request(&c, 10.0, "uox");
        assert!(ok(f.material_bids(&mut c, AgentId(0), &reqs)).is_empty());
        let mut g = fab();
        let mut other = fuel_request(&c, 10.0, "uox");
        match other.remove("fuel") {
            Some(v) => other.insert("other".to_string(), v),
            None => panic!("fuel request missing"),
        };
        assert!(ok(g.material_bids(&mut c, AgentId(0), &other)).is_empty());
        // A target lighter than the filler (pure U-238 below natu): no bid.
        let reqs_u = fuel_request(&c, 10.0, "u");
        assert!(ok(g.material_bids(&mut c, AgentId(0), &reqs_u)).is_empty());
        assert_eq!(xs().get(U238), Some((0.0, 2.0)));
    }

    #[test]
    fn topup_stream_is_requested_and_used_when_fissile_is_too_weak() {
        let mut c = ctx();
        // Fissile = natu, filler = pure U-238, top-up = Pu: a uox target is
        // above natu, so top-up + fiss blend.
        let mut f = ok(ok(FuelFab::new(&["u"], "u", 100.0, &["natu"], 100.0, "fuel", Spectrum::Thermal, xs(), masses()))
            .with_topup("pu", "pu", 100.0));
        let f2 = f.clone().with_fiss_recipe("natu");
        assert_eq!(ok(f.material_requests(&mut c, AgentId(0))).len(), 3);
        let got = alloc::vec![deliver("u", 100.0, &c, "u"), deliver("natu", 100.0, &c, "natu"),
            deliver("pu", 100.0, &c, "pu")];
        ok(f.accept_trades(&mut c, got, &masses()));
        let reqs = fuel_request(&c, 10.0, "uox");
        let bids = ok(f.material_bids(&mut c, AgentId(0), &reqs));
        let b = &bids[0].bids()[0];
        assert_eq!(ok(b.converted(0)), 0.0); // no filler
        assert!(ok(b.converted(2)) > 0.0);
        let order = Order {
            trade: Trade::new(RequestId { portfolio: 0, index: 0 }, BidId { portfolio: 0, index: 0 }, 10.0),
            commodity: "fuel".to_string(),
            target: reqs["fuel"][0].1.target().clone(),
        };
        let out = ok(f.respond_to_trades(&mut c, &[order], &masses()));
        assert!(abs(out[0].quantity() - 10.0) < 1e-9);
        assert_eq!(f.fill().quantity(), 100.0);
        assert!(f.topup().quantity() < 100.0);
        assert!(f2.fiss().is_empty());
    }
}
