// PROVENANCE
//   Upstream project: CYCAMORE <https://github.com/cyclus/cycamore>, with the
//                     buffer and material arithmetic it calls from CYCLUS
//                     <https://github.com/cyclus/cyclus>
//   Upstream files:   cycamore src/separations.h, src/separations.cc;
//                     cyclus src/toolkit/res_buf.h (ResBuf<Material>),
//                     src/toolkit/res_manip.cc (Squash), src/material.cc
//                     (Absorb, ExtractComp)
//   Upstream commits: fee8c80190e0b91dafccae6b1a3129dc544441e8 (cycamore),
//                     d4faab7ce0566ccb8febfcf50915cdeedee59db0 (cyclus)
//   Upstream licence: BSD-3-Clause
//   Copyright (c) 2010-2016, University of Wisconsin Computational Nuclear
//   Engineering Research Group. All rights reserved.
//
//   Independent Rust translation, (C) 2026 Theodore Ong and the outram-park
//   contributors, AGPL-3.0-only. Relicensing is ONE-WAY.

//! A separations plant: splits feed material into element- or
//! nuclide-specific output streams by mass-based efficiencies.
//!
//! Upstream `cycamore::Separations`. Each time step the facility pops up to
//! `throughput` kilograms of feed, computes for every stream the material
//! that stream's efficiencies would take ([`sep_material`], upstream
//! `SepMaterial`), scales every stream down by the same fraction if any
//! stream buffer lacks the room, extracts the streams, pushes any unprocessed
//! feed back, and sends whatever no stream took to the **leftover** buffer.
//! Every buffer is traded on its own commodity.
//!
//! # Efficiencies: element or nuclide keys
//!
//! A stream's efficiency map is keyed by PyNE id. A **nuclide** key
//! (`942390000`, Pu-239) applies to that nuclide; an **element** key
//! (`940000000`, Pu) applies to every nuclide of that element that has no
//! nuclide key of its own *in the same stream*. The element of a nuclide id
//! is found exactly as upstream does it, by integer arithmetic,
//! `(nuc / 10000000) * 10000000`, so a metastable state also falls under its
//! element. Upstream's deck reader turns the text `U` or `Pu239` into these
//! ids with `pyne::nucname::id`; this port has no deck reader, so the caller
//! passes the ids (see [`Nuc`]).
//!
//! # Composition identity, and why this module keeps its own buffer
//!
//! Upstream `Material::Absorb` and `Material::ExtractComp` decide whether to
//! re-derive a composition by comparing `Composition::Ptr` **pointers**. The
//! kernel's [`Material`] compares compositions by **value**. The two disagree
//! whenever two materials carry value-equal but separately built
//! compositions, which is the normal case here: a steady feed separates into
//! the same composition every step, but each step's is a new object
//! upstream, so squashing two steps' output does the add-and-renormalise
//! arithmetic upstream and skips it under a value comparison. The results can
//! differ in the last bit.
//!
//! To reproduce upstream exactly, this module holds its inventories in a
//! private buffer that is a line-by-line translation of
//! `cyclus::toolkit::ResBuf<Material>` and tags every material with a
//! composition-identity number standing in for the pointer. A new tag is
//! minted wherever upstream builds a new `Composition` object; a split
//! (`ExtractQty`) keeps the tag, as upstream shares the pointer.
//!
//! Material **received** from a trade has no pointer to carry, so its tag is
//! decided from where upstream's pointer would have come from. Upstream
//! shares one composition object across deliveries only when it comes from
//! `Context::GetRecipe` (a CYCAMORE `Source` with an `outrecipe`, or one
//! answering a recipe request); every other composition a supplier ships
//! (a squash, a separation, `NewBlankMaterial`) is a new object. So a
//! received composition value-equal to a registered recipe takes that
//! recipe's tag, and any other takes a new tag. This is an inference, not a
//! translation: a supplier that rebuilt a recipe-equal composition from
//! scratch would be mistaken for one sharing the recipe. The differential
//! (`tests/cycamore_differential_separations.rs`, case s11) chains two
//! Separations to test the non-recipe branch.
//!
//! # Not ported
//!
//! - **The end-of-life feed cut-off.** Upstream stops requesting feed once
//!   `feed.quantity() >= (exit_time - t) * throughput`. The kernel's
//!   facilities are not told their exit time, so this port always requests
//!   (identical for a facility that never retires, the only case the
//!   kernel's driver builds).
//! - **Output-table records.** `SeparationEvents` is kept in memory
//!   ([`Separations::events`]); the `TimeSeries*` supply/demand records are
//!   not kept, as nothing reads them back.
//! - **Snapshots** (`SnapshotInv`/`InitInv`): this kernel has no restart.

use alloc::collections::{BTreeMap, VecDeque};
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::agent::AgentId;
use crate::comp_math::{self, CompMap};
use crate::composition::{AtomicMasses, Composition};
use crate::context::Context;
use crate::error::{CyclusError, Result};
use crate::exchange::{BidPortfolio, CapacityConstraint, RequestPortfolio, DEFAULT_PREF};
use crate::limits::{CY_LARGE_DOUBLE, EPS_RSRC};
use crate::material::Material;
use crate::nuclide::Nuc;
use crate::resource::Resource;

use super::{CommodRequests, Delivery, Facility, Order};

/// Upstream's default `leftover_commod`.
pub const DEFAULT_LEFTOVER_COMMOD: &str = "default-waste-stream";

/// One output stream: its buffer size and its efficiencies.
///
/// Upstream's `std::pair<double, std::map<int, double>>` value of
/// `streams_`.
#[derive(Debug, Clone, PartialEq)]
pub struct Stream {
    /// Buffer capacity in kilograms; negative means unlimited (upstream sets
    /// the capacity only when `buf_size >= 0`).
    pub buf_size: f64,
    /// Mass fraction of each component (element or nuclide id) separated into
    /// this stream, dimensionless.
    pub effs: BTreeMap<Nuc, f64>,
}

/// One `SeparationEvents` row (upstream `Separations::Record`).
#[derive(Debug, Clone, PartialEq)]
pub struct SeparationEvent {
    /// The time step.
    pub time: i64,
    /// `"Separating"` (feed popped in a Tick) or `"Separated"` (mass pushed
    /// into a stream).
    pub event: &'static str,
    /// The mass, in kilograms.
    pub value: f64,
    /// `"feed"` for a `Separating` event, else the stream's commodity.
    pub kind: String,
}

/// A material and the identity of its composition object (see the module
/// documentation, "Composition identity").
#[derive(Debug, Clone, PartialEq)]
struct Tagged {
    mat: Material,
    tag: u64,
}

/// `cyclus::toolkit::ResBuf<Material>` (non-bulk, unpackaged), translated
/// line by line, holding tagged materials. Kept private to this archetype; it
/// differs from [`crate::toolkit::res_buf::ResBuf`] only in carrying the tag
/// and in reproducing upstream's unchecked negative pop (an empty vector).
#[derive(Debug, Clone, PartialEq)]
struct MatBuf {
    qty: f64,
    cap: f64,
    rs: VecDeque<Tagged>,
}

impl MatBuf {
    /// Upstream `ResBuf()`: empty, capacity `INFINITY`.
    fn new() -> Self {
        Self {
            qty: 0.0,
            cap: f64::INFINITY,
            rs: VecDeque::new(),
        }
    }

    /// Upstream `capacity(double)`.
    fn set_capacity(&mut self, cap: f64) -> Result<()> {
        if cap < 0.0 {
            return Err(CyclusError::Value("capacity must not be negative"));
        }
        if self.qty - cap > EPS_RSRC {
            return Err(CyclusError::Value("new capacity lower than existing quantity"));
        }
        self.cap = cap;
        Ok(())
    }

    fn count(&self) -> usize {
        self.rs.len()
    }

    fn quantity(&self) -> f64 {
        self.qty
    }

    /// Upstream `std::max(0.0, cap_ - qty_)`, which is `0.0` for a NaN.
    fn space(&self) -> f64 {
        let s = self.cap - self.qty;
        if 0.0 < s {
            s
        } else {
            0.0
        }
    }

    /// Upstream `UpdateQty`.
    fn update_qty(&mut self) {
        match self.rs.len() {
            0 => self.qty = 0.0,
            1 => self.qty = self.rs[0].mat.quantity(),
            _ => {}
        }
    }

    /// Upstream `Push(Resource::Ptr)`.
    fn push(&mut self, r: Tagged) -> Result<()> {
        if r.mat.quantity() - self.space() > EPS_RSRC {
            return Err(CyclusError::Value("resource pushing breaks capacity limit"));
        }
        let q = r.mat.quantity();
        self.rs.push_back(r);
        self.qty += q;
        self.update_qty();
        Ok(())
    }

    /// Upstream `Push(std::vector<B>)`: the total is added in one step and
    /// `UpdateQty` is **not** called, exactly as upstream.
    fn push_all(&mut self, rs: Vec<Tagged>) -> Result<()> {
        let mut tot_qty = 0.0;
        for r in &rs {
            tot_qty += r.mat.quantity();
        }
        if tot_qty - self.space() > EPS_RSRC {
            return Err(CyclusError::Value("resource pushing breaks capacity limit"));
        }
        for r in rs {
            self.rs.push_back(r);
        }
        self.qty += tot_qty;
        Ok(())
    }

    /// Upstream `PopN(int)`.
    fn pop_n(&mut self, n: usize) -> Result<Vec<Tagged>> {
        if self.count() < n {
            return Err(CyclusError::Value("remove count larger than buff count"));
        }
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            match self.rs.pop_front() {
                Some(r) => {
                    self.qty -= r.mat.quantity();
                    out.push(r);
                }
                None => return Err(CyclusError::State("buffer emptied during PopN")),
            }
        }
        self.update_qty();
        Ok(out)
    }

    /// Upstream `PopVector(double)`. A negative `qty` returns an empty
    /// vector, as upstream's `while (left > 0)` does.
    fn pop_vector(&mut self, qty: f64) -> Result<Vec<Tagged>> {
        if qty > self.qty {
            return Err(CyclusError::Value("removal quantity larger than buff quantity"));
        }
        let mut out = Vec::new();
        let mut left = qty;
        while left > 0.0 && self.count() > 0 {
            let mut r = match self.rs.pop_front() {
                Some(r) => r,
                None => return Err(CyclusError::State("buffer emptied during PopVector")),
            };
            let quan = r.mat.quantity();
            if quan > left {
                // Too big: split. Upstream `ExtractRes` -> `ExtractQty` ->
                // `ExtractComp(qty, comp_)`, which shares the composition
                // pointer, so the piece keeps the tag and no composition
                // arithmetic happens: `Material::extract_qty` is that.
                let piece = match r.mat.extract_qty(left) {
                    Ok(p) => p,
                    Err(e) => return Err(e),
                };
                let tag = r.tag;
                self.rs.push_front(r);
                r = Tagged { mat: piece, tag };
            }
            self.qty -= r.mat.quantity();
            out.push(r);
            left -= quan;
        }
        self.update_qty();
        Ok(out)
    }

    /// Upstream `Pop(double qty, double eps)`, which squashes the popped
    /// materials into one.
    fn pop(&mut self, qty: f64, eps: f64, ids: &mut TagSource, masses: &AtomicMasses) -> Result<Tagged> {
        if qty > self.qty + eps {
            return Err(CyclusError::Value("removal quantity larger than buff quantity"));
        }
        let popped = if qty >= self.qty {
            self.pop_n(self.count())
        } else {
            self.pop_vector(qty)
        };
        match popped {
            Ok(v) => squash(v, ids, masses),
            Err(e) => Err(e),
        }
    }
}

/// Mints composition-identity tags and interns received recipe
/// compositions.
#[derive(Debug, Clone, Default, PartialEq)]
struct TagSource {
    next: u64,
    /// Recipe name -> tag: one tag per recipe object, as upstream's
    /// `Context::GetRecipe` hands every caller the same pointer.
    recipes: BTreeMap<String, u64>,
}

impl TagSource {
    fn fresh(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// The tag for a received composition (module documentation,
    /// "Composition identity"): the recipe's tag if `c` is value-equal to a
    /// recipe registered in `ctx` (the first in name order), else a new tag.
    fn received(&mut self, c: &Composition, ctx: &Context) -> u64 {
        for name in ctx.recipe_names() {
            let same = match ctx.recipe(name) {
                Ok(r) => r == c,
                Err(_) => false,
            };
            if same {
                if let Some(tag) = self.recipes.get(name) {
                    return *tag;
                }
                let tag = self.fresh();
                self.recipes.insert(name.to_string(), tag);
                return tag;
            }
        }
        self.fresh()
    }
}

/// Upstream `res_manip::Squash(std::vector<Material::Ptr>)`: absorbs every
/// material into the first.
fn squash(ms: Vec<Tagged>, ids: &mut TagSource, masses: &AtomicMasses) -> Result<Tagged> {
    let mut it = ms.into_iter();
    let mut acc = match it.next() {
        Some(m) => m,
        None => return Err(CyclusError::Generic("cannot squash zero resources together")),
    };
    for m in it {
        acc = match absorb(acc, m, ids, masses) {
            Ok(a) => a,
            Err(e) => return Err(e),
        };
    }
    Ok(acc)
}

/// Upstream `Material::Absorb` for two tracked materials in the default
/// (`"manual"`) decay mode, comparing compositions by identity tag as
/// upstream compares pointers.
fn absorb(acc: Tagged, other: Tagged, ids: &mut TagSource, masses: &AtomicMasses) -> Result<Tagged> {
    let q0 = acc.mat.quantity();
    let q1 = other.mat.quantity();
    let (comp, tag) = if acc.tag != other.tag {
        let mut v = acc.mat.comp().mass().clone();
        comp_math::normalize(&mut v, q0);
        let mut otherv = other.mat.comp().mass().clone();
        comp_math::normalize(&mut otherv, q1);
        match Composition::from_mass(comp_math::add(&v, &otherv), masses) {
            Ok(c) => (c, ids.fresh()),
            Err(e) => return Err(e),
        }
    } else {
        (acc.mat.comp().clone(), acc.tag)
    };
    let tot_mass = q0 + q1;
    let avg_unit_value =
        (q0 * acc.mat.unit_value() + q1 * other.mat.unit_value()) / tot_mass;
    let mut m = match Material::new(tot_mass, comp) {
        Ok(m) => m,
        Err(e) => return Err(e),
    };
    m.set_unit_value(avg_unit_value);
    m.set_prev_decay_time(acc.mat.prev_decay_time());
    Ok(Tagged { mat: m, tag })
}

/// Upstream `Material::ExtractComp(qty, c, eps_rsrc())` on the branch where
/// `c` is a different composition object from the material's own — always
/// the case in `Separations::Tick`, where `c` was just built by
/// `SepMaterial`. Note the threshold is upstream's default `eps_rsrc()`
/// (1e-6 kg), not [`crate::material::DEFAULT_THRESHOLD`]: a nuclide left with
/// 1e-6 kg (1 mg) or less is dropped from the remainder.
///
/// Returns the extracted material; `mat` keeps the remainder under a new tag.
fn extract_comp_distinct(
    mat: &mut Tagged,
    qty: f64,
    c: &Composition,
    ids: &mut TagSource,
    masses: &AtomicMasses,
) -> Result<Material> {
    let have = mat.mat.quantity();
    if have < qty {
        return Err(CyclusError::Value("mass extraction causes negative quantity"));
    }
    let mut v = mat.mat.comp().mass().clone();
    comp_math::normalize(&mut v, have);
    let mut otherv = c.mass().clone();
    comp_math::normalize(&mut otherv, qty);
    let mut newv = comp_math::sub(&v, &otherv);
    match comp_math::apply_threshold(&mut newv, EPS_RSRC) {
        Ok(()) => {}
        Err(e) => return Err(e),
    }
    // Upstream `Composition::CreateFromMass` throws "negative quantity in
    // CompMap" here when a stream asked for more of a nuclide than is left.
    let newcomp = match Composition::from_mass(newv, masses) {
        Ok(nc) => nc,
        Err(e) => return Err(e),
    };
    let uv = mat.mat.unit_value();
    let decay_t = mat.mat.prev_decay_time();
    let mut rest = match Material::new(have - qty, newcomp) {
        Ok(m) => m,
        Err(e) => return Err(e),
    };
    rest.set_unit_value(uv);
    rest.set_prev_decay_time(decay_t);
    mat.mat = rest;
    mat.tag = ids.fresh();
    let mut out = match Material::new(qty, c.clone()) {
        Ok(m) => m,
        Err(e) => return Err(e),
    };
    out.set_unit_value(uv);
    out.set_prev_decay_time(decay_t);
    Ok(out)
}

/// `std::min(a, b)`: `b` if `b < a`, else `a`.
fn std_min(a: f64, b: f64) -> f64 {
    if b < a {
        b
    } else {
        a
    }
}

/// The material a stream with efficiencies `effs` would take from `mat`.
/// Upstream free function `cycamore::SepMaterial`.
///
/// For every nuclide in `mat`, in nuclide order: its mass (the composition
/// normalised to `mat`'s quantity) times the efficiency of its nuclide key,
/// else of its element key (`(nuc / 10000000) * 10000000`), else it is
/// skipped. The total is the plain running sum of those products.
///
/// # Errors
///
/// [`CyclusError::Value`] if an efficiency is negative (upstream's
/// `CreateFromMass` rejects the negative quantity), or whatever
/// [`Composition::from_mass`] reports for `masses`.
pub fn sep_material(effs: &BTreeMap<Nuc, f64>, mat: &Material, masses: &AtomicMasses) -> Result<Material> {
    let mut cm = mat.comp().mass().clone();
    comp_math::normalize(&mut cm, mat.quantity());
    let mut tot_qty = 0.0;
    let mut sepcomp = CompMap::new();
    for (nuc, qty) in &cm {
        let elem = Nuc::new((nuc.raw() / 10_000_000) * 10_000_000);
        let eff = match effs.get(nuc) {
            Some(e) => *e,
            None => match effs.get(&elem) {
                Some(e) => *e,
                None => continue,
            },
        };
        let sepqty = qty * eff;
        sepcomp.insert(*nuc, sepqty);
        tot_qty += sepqty;
    }
    match Composition::from_mass(sepcomp, masses) {
        Ok(c) => Material::new(tot_qty, c),
        Err(e) => Err(e),
    }
}

/// A separations facility. Upstream `cycamore::Separations`.
///
/// Build with [`Separations::new`] and the `with_*` methods, one per
/// upstream input parameter; defaults are upstream's.
#[derive(Debug, Clone, PartialEq)]
pub struct Separations {
    feed_commods: Vec<String>,
    feed_commod_prefs: Vec<f64>,
    feed_recipe: Option<String>,
    feed: MatBuf,
    throughput: f64,
    leftover_commod: String,
    leftover: MatBuf,
    streams: BTreeMap<String, Stream>,
    streambufs: BTreeMap<String, MatBuf>,
    entered: bool,
    masses: AtomicMasses,
    ids: TagSource,
    events: Vec<SeparationEvent>,
}

impl Separations {
    /// A facility requesting feed on `feed_commods` (in order) into a feed
    /// buffer of `feedbuf_size` kilograms (upstream `feedbuf_size`, required).
    ///
    /// Defaults, as upstream: `throughput` `CY_LARGE_DOUBLE` (1e299 kg per
    /// step), `leftover_commod` `"default-waste-stream"`, `leftoverbuf_size`
    /// `CY_LARGE_DOUBLE`, no feed recipe (blank request), preference 1.0 on
    /// every feed commodity, and no streams (add them with
    /// [`with_stream`](Self::with_stream); upstream's schema requires one).
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if `feed_commods` is empty or `feedbuf_size`
    /// is negative (upstream's `ResBuf::capacity` check).
    pub fn new(feed_commods: &[&str], feedbuf_size: f64) -> Result<Self> {
        if feed_commods.is_empty() {
            return Err(CyclusError::Value("separations needs at least one feed commodity"));
        }
        let mut feed = MatBuf::new();
        match feed.set_capacity(feedbuf_size) {
            Ok(()) => {}
            Err(e) => return Err(e),
        }
        let mut leftover = MatBuf::new();
        match leftover.set_capacity(CY_LARGE_DOUBLE) {
            Ok(()) => {}
            Err(e) => return Err(e),
        }
        Ok(Self {
            feed_commods: feed_commods.iter().map(|s| (*s).to_string()).collect(),
            feed_commod_prefs: Vec::new(),
            feed_recipe: None,
            feed,
            throughput: CY_LARGE_DOUBLE,
            leftover_commod: DEFAULT_LEFTOVER_COMMOD.to_string(),
            leftover,
            streams: BTreeMap::new(),
            streambufs: BTreeMap::new(),
            entered: false,
            masses: AtomicMasses::MassNumber,
            ids: TagSource::default(),
            events: Vec::new(),
        })
    }

    /// Feed request preferences, one per feed commodity in order (upstream
    /// `feed_commod_prefs`).
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if the count differs from the number of feed
    /// commodities. Upstream reads past the end of the vector there
    /// (undefined behaviour); this port refuses it.
    pub fn with_feed_commod_prefs(mut self, prefs: &[f64]) -> Result<Self> {
        if prefs.len() != self.feed_commods.len() {
            return Err(CyclusError::Value(
                "separations needs exactly one preference per feed commodity",
            ));
        }
        self.feed_commod_prefs = prefs.to_vec();
        Ok(self)
    }

    /// Requests feed of this recipe (upstream `feed_recipe`); an empty name
    /// means a blank request, as upstream's `feed_recipe.empty()`.
    #[must_use]
    pub fn with_feed_recipe(mut self, recipe: &str) -> Self {
        self.feed_recipe = if recipe.is_empty() {
            None
        } else {
            Some(recipe.to_string())
        };
        self
    }

    /// Maximum feed processed per time step, in kilograms (upstream
    /// `throughput`). Not range-checked, as upstream does not check it at run
    /// time: a zero (or negative) throughput makes the first Tick with feed
    /// fail exactly as upstream's does, squashing an empty pop.
    #[must_use]
    pub fn with_throughput(mut self, kg_per_step: f64) -> Self {
        self.throughput = kg_per_step;
        self
    }

    /// The commodity the leftover buffer trades on (upstream
    /// `leftover_commod`).
    #[must_use]
    pub fn with_leftover_commod(mut self, commod: &str) -> Self {
        self.leftover_commod = commod.to_string();
        self
    }

    /// Leftover buffer capacity, in kilograms (upstream `leftoverbuf_size`).
    ///
    /// Upstream's documentation says a full leftover buffer halts the
    /// facility; its code does not: the leftover push in `Tick` throws. This
    /// port reproduces the code (an error from [`Facility::tick`]).
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if negative.
    pub fn with_leftoverbuf_size(mut self, kg: f64) -> Result<Self> {
        match self.leftover.set_capacity(kg) {
            Ok(()) => Ok(self),
            Err(e) => Err(e),
        }
    }

    /// Adds an output stream traded on `commod`, with buffer `buf_size` kg
    /// (negative: unlimited) and `(component, efficiency)` pairs.
    ///
    /// A repeated `commod` **replaces** the earlier stream, and a repeated
    /// component replaces the earlier efficiency: upstream's deck reader
    /// assigns into `std::map`s, so the last entry wins.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if `commod` is empty.
    pub fn with_stream(mut self, commod: &str, buf_size: f64, effs: &[(Nuc, f64)]) -> Result<Self> {
        if commod.is_empty() {
            return Err(CyclusError::Value("a stream commodity cannot be empty"));
        }
        let mut m = BTreeMap::new();
        for (nuc, eff) in effs {
            m.insert(*nuc, *eff);
        }
        self.streams.insert(
            commod.to_string(),
            Stream {
                buf_size,
                effs: m,
            },
        );
        Ok(self)
    }

    /// Upstream `EnterNotify`: sizes the stream buffers and rejects a
    /// component whose efficiencies, summed per key across streams in stream
    /// order, exceed 1. Element and nuclide keys are summed separately, as
    /// upstream does, so `U` 0.7 in one stream and `U235` 0.5 in another
    /// pass here and fail later in `tick`.
    ///
    /// Called once, from the first [`Facility::tick`].
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] for a cumulative efficiency above 1.
    pub fn enter_notify(&mut self) -> Result<()> {
        let mut efficiency: BTreeMap<Nuc, f64> = BTreeMap::new();
        for (name, stream) in &self.streams {
            let buf = self.streambufs.entry(name.clone()).or_insert_with(MatBuf::new);
            if stream.buf_size >= 0.0 {
                match buf.set_capacity(stream.buf_size) {
                    Ok(()) => {}
                    Err(e) => return Err(e),
                }
            }
            for (k, v) in &stream.effs {
                *efficiency.entry(*k).or_insert(0.0) += *v;
            }
        }
        if efficiency.values().any(|v| *v > 1.0) {
            return Err(CyclusError::Value(
                "a component has a cumulative separation efficiency greater than 1",
            ));
        }
        self.entered = true;
        Ok(())
    }

    /// Upstream `CheckDecommissionCondition`: `true` once the leftover and
    /// every stream buffer are empty.
    ///
    /// Upstream consults it only when a facility reaches the end of its
    /// lifetime (`Facility::Decommission`). The kernel's driver instead
    /// decommissions any facility whose [`Facility::check_decommission`]
    /// returns `true` at any step, which would retire an idle separations
    /// plant at `t = 0`; so the trait method returns `false` and the upstream
    /// condition is exposed here.
    #[must_use]
    pub fn decommission_condition(&self) -> bool {
        if self.leftover.count() > 0 {
            return false;
        }
        self.streambufs.values().all(|b| b.count() == 0)
    }

    /// The `SeparationEvents` records so far, in order.
    #[must_use]
    pub fn events(&self) -> &[SeparationEvent] {
        &self.events
    }

    /// The streams, by commodity.
    #[must_use]
    pub fn streams(&self) -> &BTreeMap<String, Stream> {
        &self.streams
    }

    /// Feed held, in kilograms (the buffer's running total, as upstream).
    #[must_use]
    pub fn feed_quantity(&self) -> f64 {
        self.feed.quantity()
    }

    /// Leftover held, in kilograms.
    #[must_use]
    pub fn leftover_quantity(&self) -> f64 {
        self.leftover.quantity()
    }

    /// Mass held in the buffer of stream `commod`, in kilograms; `0.0` for an
    /// unknown stream.
    #[must_use]
    pub fn stream_quantity(&self, commod: &str) -> f64 {
        match self.streambufs.get(commod) {
            Some(b) => b.quantity(),
            None => 0.0,
        }
    }

    fn record(&mut self, time: i64, event: &'static str, value: f64, kind: &str) {
        self.events.push(SeparationEvent {
            time,
            event,
            value,
            kind: kind.to_string(),
        });
    }

    /// The bid portfolio for one buffer, upstream's loop in `GetMatlBids`;
    /// `None` when upstream would `continue` or when no bid was added.
    fn bid_buffer(buf: &mut MatBuf, reqs: &[(crate::exchange::RequestId, crate::exchange::Request)], me: AgentId) -> Result<Option<BidPortfolio>> {
        let mats = match buf.pop_n(buf.count()) {
            Ok(m) => m,
            Err(e) => return Err(e),
        };
        match buf.push_all(mats.clone()) {
            Ok(()) => {}
            Err(e) => return Err(e),
        }
        let mut port = BidPortfolio::new();
        for (rid, req) in reqs {
            let mut tot_bid = 0.0;
            for m in &mats {
                tot_bid += m.mat.quantity();
                // Upstream: "this fix the problem of the cyclus exchange
                // manager which crashes when a bid with a quantity <=0 is
                // offered."
                if m.mat.quantity() > EPS_RSRC {
                    match port.bid(*rid, Resource::from(m.mat.clone()), me, false) {
                        Ok(_) => {}
                        Err(e) => return Err(e),
                    }
                }
                if tot_bid >= req.target().quantity() {
                    break;
                }
            }
        }
        // Upstream inserts the portfolio even with no bids; an empty one can
        // match nothing, so it is dropped here.
        if port.bids().is_empty() {
            return Ok(None);
        }
        match CapacityConstraint::new(buf.quantity()) {
            Ok(cc) => port.add_constraint(cc),
            Err(e) => return Err(e),
        }
        Ok(Some(port))
    }
}

impl Facility for Separations {
    /// Upstream `Tick`: separate up to `throughput` of feed.
    ///
    /// # Errors
    ///
    /// Every error upstream throws here: a cumulative efficiency above 1
    /// (first call, `EnterNotify`), an empty pop (`throughput` 0), a stream
    /// taking more of a nuclide than is left, a leftover push beyond
    /// `leftoverbuf_size`.
    fn tick(&mut self, ctx: &mut Context) -> Result<()> {
        if !self.entered {
            match self.enter_notify() {
                Ok(()) => {}
                Err(e) => return Err(e),
            }
        }
        if self.feed.count() == 0 {
            return Ok(());
        }
        let t = ctx.time();
        let masses = self.masses.clone();
        let pop_qty = std_min(self.throughput, self.feed.quantity());
        let mut mat = match self.feed.pop(pop_qty, EPS_RSRC, &mut self.ids, &masses) {
            Ok(m) => m,
            Err(e) => return Err(e),
        };
        let orig_qty = mat.mat.quantity();

        let mut maxfrac = 1.0;
        let mut stagedsep: Vec<(String, Material)> = Vec::new();
        self.record(t, "Separating", orig_qty, "feed");
        for (name, stream) in &self.streams {
            let m = match sep_material(&stream.effs, &mat.mat, &masses) {
                Ok(m) => m,
                Err(e) => return Err(e),
            };
            let space = match self.streambufs.get(name) {
                Some(b) => b.space(),
                None => return Err(CyclusError::State("stream buffer missing")),
            };
            let frac = space / m.quantity();
            if frac < maxfrac {
                maxfrac = frac;
            }
            stagedsep.push((name.clone(), m));
        }

        for (name, m) in &stagedsep {
            if m.quantity() > 0.0 {
                let mut qty = m.quantity();
                if m.quantity() > mat.mat.quantity() {
                    qty = mat.mat.quantity();
                }
                let piece = match extract_comp_distinct(&mut mat, qty * maxfrac, m.comp(), &mut self.ids, &masses) {
                    Ok(p) => p,
                    Err(e) => return Err(e),
                };
                // `m->comp()` is a fresh object of SepMaterial's.
                let tag = self.ids.fresh();
                let pushed = match self.streambufs.get_mut(name) {
                    Some(b) => b.push(Tagged { mat: piece, tag }),
                    None => Err(CyclusError::State("stream buffer missing")),
                };
                match pushed {
                    Ok(()) => {}
                    Err(e) => return Err(e),
                }
                self.record(t, "Separated", qty * maxfrac, name);
            }
        }

        if maxfrac == 1.0 {
            if mat.mat.quantity() > 0.0 {
                // unspecified separations fractions go to leftovers
                match self.leftover.push(mat) {
                    Ok(()) => {}
                    Err(e) => return Err(e),
                }
            }
        } else {
            // push back any leftover feed due to separated stream inv size
            // constraints
            let back = match mat.mat.extract_qty((1.0 - maxfrac) * orig_qty) {
                Ok(b) => b,
                Err(e) => return Err(e),
            };
            match self.feed.push(Tagged { mat: back, tag: mat.tag }) {
                Ok(()) => {}
                Err(e) => return Err(e),
            }
            if mat.mat.quantity() > 0.0 {
                match self.leftover.push(mat) {
                    Ok(()) => {}
                    Err(e) => return Err(e),
                }
            }
        }
        Ok(())
    }

    /// Upstream `GetMatlRequests`: one portfolio requesting `feed.space()` on
    /// every feed commodity, the requests declared mutual.
    fn material_requests(&mut self, ctx: &mut Context, me: AgentId) -> Result<Vec<RequestPortfolio>> {
        let space = self.feed.space();
        if space < EPS_RSRC {
            return Ok(Vec::new());
        }
        let comp = match &self.feed_recipe {
            Some(name) => match ctx.recipe(name) {
                Ok(c) => c.clone(),
                Err(e) => return Err(e),
            },
            // `cyclus::NewBlankMaterial`: an empty composition.
            None => match Composition::from_mass(CompMap::new(), &self.masses) {
                Ok(c) => c,
                Err(e) => return Err(e),
            },
        };
        let target = match Material::new(space, comp) {
            Ok(m) => Resource::from(m),
            Err(e) => return Err(e),
        };
        let mut port = RequestPortfolio::new();
        let mut idx = Vec::with_capacity(self.feed_commods.len());
        for (i, commod) in self.feed_commods.iter().enumerate() {
            let pref = match self.feed_commod_prefs.get(i) {
                Some(p) => *p,
                None => DEFAULT_PREF,
            };
            match port.request(target.clone(), me, commod, pref, false) {
                Ok(k) => idx.push(k),
                Err(e) => return Err(e),
            }
        }
        match port.add_mutual_reqs(&idx) {
            Ok(()) => Ok(alloc::vec![port]),
            Err(e) => Err(e),
        }
    }

    /// Upstream `GetMatlBids`: each stream buffer, in commodity order, then
    /// the leftover buffer, bids its materials (oldest first) on its
    /// commodity's requests, capped by one constraint at its quantity.
    fn material_bids(
        &mut self,
        _ctx: &mut Context,
        me: AgentId,
        commod_requests: &CommodRequests,
    ) -> Result<Vec<BidPortfolio>> {
        let mut ports = Vec::new();
        for (commod, buf) in self.streambufs.iter_mut() {
            let reqs = match commod_requests.get(commod) {
                Some(r) => r,
                None => continue,
            };
            if reqs.is_empty() || buf.quantity() < EPS_RSRC {
                continue;
            }
            match Self::bid_buffer(buf, reqs, me) {
                Ok(Some(p)) => ports.push(p),
                Ok(None) => {}
                Err(e) => return Err(e),
            }
        }
        if let Some(reqs) = commod_requests.get(&self.leftover_commod) {
            if !reqs.is_empty() && self.leftover.quantity() >= EPS_RSRC {
                match Self::bid_buffer(&mut self.leftover, reqs, me) {
                    Ok(Some(p)) => ports.push(p),
                    Ok(None) => {}
                    Err(e) => return Err(e),
                }
            }
        }
        Ok(ports)
    }

    /// Upstream `GetMatlTrades`: each order is filled from the leftover
    /// buffer if its commodity is `leftover_commod` (checked first, so a
    /// stream sharing that name is never drawn on), else from its stream.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] for a commodity this facility does not trade,
    /// and upstream's empty-squash error when the answering buffer is empty.
    fn respond_to_trades(
        &mut self,
        _ctx: &mut Context,
        orders: &[Order],
        masses: &AtomicMasses,
    ) -> Result<Vec<Resource>> {
        self.masses = masses.clone();
        let mut out = Vec::with_capacity(orders.len());
        for o in orders {
            let buf = if o.commodity == self.leftover_commod {
                &mut self.leftover
            } else {
                match self.streambufs.get_mut(&o.commodity) {
                    Some(b) => b,
                    None => {
                        return Err(CyclusError::Value(
                            "invalid commodity on trade matched to separations",
                        ))
                    }
                }
            };
            let amt = std_min(buf.quantity(), o.trade.amt);
            match buf.pop(amt, EPS_RSRC, &mut self.ids, masses) {
                Ok(m) => out.push(Resource::from(m.mat)),
                Err(e) => return Err(e),
            }
        }
        Ok(out)
    }

    /// Upstream `AcceptMatlTrades`: every delivery goes into the feed buffer.
    fn accept_trades(
        &mut self,
        ctx: &mut Context,
        deliveries: Vec<Delivery>,
        masses: &AtomicMasses,
    ) -> Result<()> {
        self.masses = masses.clone();
        for d in deliveries {
            let mat = match d.resource.into_material() {
                Ok(m) => m,
                Err(e) => return Err(e),
            };
            let tag = self.ids.received(mat.comp(), ctx);
            match self.feed.push(Tagged { mat, tag }) {
                Ok(()) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// Always `false`; see [`Separations::decommission_condition`].
    fn check_decommission(&self, _ctx: &Context) -> bool {
        false
    }

    fn summary(&self) -> String {
        let mut s = String::from("Separations of ");
        s.push_str(&self.feed_commods.join(", "));
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exchange::{BidId, RequestId, Trade};
    use crate::sim::SimInfo;

    fn ok<T>(r: Result<T>, what: &str) -> T {
        match r {
            Ok(v) => v,
            Err(e) => panic!("{what}: {e:?}"),
        }
    }

    fn n(id: i32) -> Nuc {
        Nuc::new(id)
    }

    /// Upstream `SeparationsTests.SepMaterial` (`separations_tests.cc`),
    /// with the same composition and efficiencies: U by element 0.7, Pu by
    /// element 0.4, Am241 by nuclide 0.4, Am242 absent. Upstream asserts
    /// `EXPECT_DOUBLE_EQ` (4 ulp); this asserts the exact product, which is
    /// what the translated arithmetic produces.
    #[test]
    fn sep_material_matches_upstream_unit_test() {
        let m = AtomicMasses::MassNumber;
        let comp: CompMap = [
            (n(922350000), 10.0),
            (n(922380000), 90.0),
            (n(942390000), 1.0),
            (n(942400000), 2.0),
            (n(952410000), 3.0),
            (n(952420000), 2.8),
        ]
        .into_iter()
        .collect();
        let mat = ok(Material::new(100.0, ok(Composition::from_mass(comp, &m), "comp")), "mat");
        let effs: BTreeMap<Nuc, f64> = [(n(920000000), 0.7), (n(940000000), 0.4), (n(952410000), 0.4)]
            .into_iter()
            .collect();
        let sep = ok(sep_material(&effs, &mat, &m), "sep");
        let orig = mat.nuclide_masses();
        let got = sep.nuclide_masses();
        for (nuc, eff) in [(922350000, 0.7), (922380000, 0.7), (942390000, 0.4), (942400000, 0.4), (952410000, 0.4)] {
            let want = eff * orig[&n(nuc)];
            let have = got[&n(nuc)];
            assert!((want - have).abs() <= 4.0 * f64::EPSILON * want, "{nuc}: {want} vs {have}");
        }
        assert!(!got.contains_key(&n(952420000)), "Am242 has no efficiency");
    }

    #[test]
    fn a_nuclide_key_overrides_its_element_key() {
        let m = AtomicMasses::MassNumber;
        let comp: CompMap = [(n(922350000), 1.0), (n(922380000), 3.0)].into_iter().collect();
        let mat = ok(Material::new(4.0, ok(Composition::from_mass(comp, &m), "c")), "m");
        let effs: BTreeMap<Nuc, f64> = [(n(920000000), 0.5), (n(922350000), 1.0)].into_iter().collect();
        let sep = ok(sep_material(&effs, &mat, &m), "sep");
        assert_eq!(sep.quantity(), 1.0 + 1.5);
    }

    /// Upstream `SeparationsTests.SeparationEfficiency[Throwing]`: a sum
    /// at or below 1 passes, above 1 fails; a repeated stream commodity
    /// replaces the earlier one, so three `stream1` items summing to 0.8 for
    /// Pu239 are checked as the last one alone.
    #[test]
    fn cumulative_efficiency_check_follows_upstream() {
        let pu = n(942390000);
        let s = ok(Separations::new(&["feed"], 100.0), "new");
        let s = ok(s.with_stream("a", -1.0, &[(pu, 0.5)]), "a");
        let mut s = ok(s.with_stream("b", -1.0, &[(pu, 0.5)]), "b");
        assert!(s.enter_notify().is_ok());
        let mut s = ok(s.with_stream("c", -1.0, &[(pu, 0.1)]), "c");
        assert!(s.enter_notify().is_err());
        let s = ok(Separations::new(&["feed"], 100.0), "new");
        let s = ok(s.with_stream("stream1", -1.0, &[(pu, 0.7)]), "1");
        let mut s = ok(s.with_stream("stream1", -1.0, &[(pu, 0.8)]), "2");
        assert!(s.enter_notify().is_ok());
        assert_eq!(s.streams()["stream1"].effs[&pu], 0.8);
    }

    #[test]
    fn rejects_bad_configuration() {
        assert!(Separations::new(&[], 10.0).is_err());
        assert!(Separations::new(&["f"], -1.0).is_err());
        let s = ok(Separations::new(&["f", "g"], 10.0), "new");
        assert!(s.clone().with_feed_commod_prefs(&[1.0]).is_err());
        assert!(s.clone().with_leftoverbuf_size(-2.0).is_err());
        assert!(s.with_stream("", 1.0, &[]).is_err());
    }

    /// Feed in, separate one step, trade a stream and the leftover out:
    /// mass is conserved and the decommission condition follows the buffers.
    #[test]
    fn one_cycle_conserves_mass_and_tracks_decommission_condition() {
        let m = AtomicMasses::MassNumber;
        let comp: CompMap = [(n(922380000), 9.0), (n(942390000), 1.0)].into_iter().collect();
        let c = ok(Composition::from_mass(comp, &m), "c");
        let mut ctx = ok(Context::new(SimInfo::new(5)), "ctx");
        ok(ctx.add_recipe("f", c.clone()), "recipe");
        let s = ok(Separations::new(&["f"], 20.0), "new").with_throughput(10.0);
        let mut s = ok(s.with_stream("pu", -1.0, &[(n(940000000), 1.0)]), "stream")
            .with_feed_recipe("f")
            .with_leftover_commod("w");
        assert!(!s.check_decommission(&ctx));
        ok(s.tick(&mut ctx), "tick0");
        assert!(s.decommission_condition());
        let ports = ok(s.material_requests(&mut ctx, AgentId(0)), "req");
        assert_eq!(ports[0].requests()[0].quantity(), 20.0);
        let trade = Trade::new(RequestId { portfolio: 0, index: 0 }, BidId { portfolio: 0, index: 0 }, 10.0);
        let d = Delivery {
            trade,
            commodity: "f".to_string(),
            resource: Resource::from(ok(Material::new(10.0, c), "m")),
        };
        ok(s.accept_trades(&mut ctx, alloc::vec![d], &m), "accept");
        ok(s.tick(&mut ctx), "tick1");
        assert_eq!(s.feed_quantity(), 0.0);
        assert!((s.stream_quantity("pu") - 1.0).abs() < 1e-12);
        assert!((s.leftover_quantity() - 9.0).abs() < 1e-12);
        assert!(!s.decommission_condition());
        assert_eq!(s.events().len(), 2);
        assert_eq!(s.stream_quantity("nope"), 0.0);

        let mut reqs = CommodRequests::new();
        let target = Resource::from(ok(Material::new(100.0, ok(Composition::from_mass(CompMap::new(), &m), "b")), "t"));
        let r = ok(crate::exchange::Request::new(target.clone(), AgentId(1), "pu", 1.0, false), "r");
        reqs.insert("pu".to_string(), alloc::vec![(RequestId { portfolio: 0, index: 0 }, r)]);
        let bids = ok(s.material_bids(&mut ctx, AgentId(0), &reqs), "bids");
        assert_eq!(bids.len(), 1);
        let orders = [
            Order { trade: Trade::new(RequestId { portfolio: 0, index: 0 }, BidId { portfolio: 0, index: 0 }, 1.0), commodity: "pu".to_string(), target: target.clone() },
            Order { trade: Trade::new(RequestId { portfolio: 0, index: 0 }, BidId { portfolio: 0, index: 0 }, 9.0), commodity: "w".to_string(), target: target.clone() },
        ];
        let out = ok(s.respond_to_trades(&mut ctx, &orders, &m), "respond");
        let sent: f64 = out.iter().map(Resource::quantity).sum();
        assert!((sent - 10.0).abs() < 1e-12);
        assert!(s.decommission_condition());
        let bad = [Order { trade: Trade::new(RequestId { portfolio: 0, index: 0 }, BidId { portfolio: 0, index: 0 }, 1.0), commodity: "zz".to_string(), target }];
        assert!(s.respond_to_trades(&mut ctx, &bad, &m).is_err());
        assert!(s.summary().contains('f'));
    }

    /// Differential case s17 in upstream's trade order: with
    /// `leftover_commod` equal to the stream commodity, the trade sized to the
    /// whole leftover buffer is answered first and empties it; the second
    /// trade (sized to the stream buffer's bid) is also answered from the
    /// leftover buffer, pops 0 kg, and the empty squash throws upstream's
    /// "cannot squash zero resources together". In the other order (the
    /// port's exchange order) both are filled.
    #[test]
    fn leftover_shared_with_stream_throws_in_upstream_order() {
        let m = AtomicMasses::MassNumber;
        let comp: CompMap = [(n(922380000), 9.0), (n(942390000), 1.0)].into_iter().collect();
        let c = ok(Composition::from_mass(comp, &m), "c");
        let mut ctx = ok(Context::new(SimInfo::new(5)), "ctx");
        let s = ok(Separations::new(&["f"], 20.0), "new").with_throughput(10.0);
        let mut s = ok(s.with_stream("pu", -1.0, &[(n(940000000), 1.0)]), "stream").with_leftover_commod("pu");
        ok(s.tick(&mut ctx), "enter");
        let trade = Trade::new(RequestId { portfolio: 0, index: 0 }, BidId { portfolio: 0, index: 0 }, 10.0);
        let d = Delivery { trade, commodity: "f".to_string(), resource: Resource::from(ok(Material::new(10.0, c.clone()), "m")) };
        ok(s.accept_trades(&mut ctx, alloc::vec![d], &m), "accept");
        ok(s.tick(&mut ctx), "separate");
        assert!((s.leftover_quantity() - 9.0).abs() < 1e-12);
        let target = Resource::from(ok(Material::new(30.0, c), "t"));
        let order = |amt: f64| Order {
            trade: Trade::new(RequestId { portfolio: 0, index: 0 }, BidId { portfolio: 0, index: 0 }, amt),
            commodity: "pu".to_string(),
            target: target.clone(),
        };
        let leftover_first = [order(s.leftover_quantity()), order(s.stream_quantity("pu"))];
        let mut upstream_order = s.clone();
        assert_eq!(
            upstream_order.respond_to_trades(&mut ctx, &leftover_first, &m),
            Err(CyclusError::Generic("cannot squash zero resources together"))
        );
        let stream_first = [order(s.stream_quantity("pu")), order(s.leftover_quantity())];
        let out = ok(s.respond_to_trades(&mut ctx, &stream_first, &m), "stream first");
        assert_eq!(out.len(), 2);
        assert!((s.stream_quantity("pu") - 1.0).abs() < 1e-12, "stream buffer untouched");
    }
}
