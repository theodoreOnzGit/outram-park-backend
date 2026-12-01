// PROVENANCE
//   Upstream project: CYCAMORE <https://github.com/cyclus/cycamore>
//   Upstream file:    src/enrichment.h, src/enrichment.cc
//   Upstream commit:  fee8c80190e0b91dafccae6b1a3129dc544441e8
//   Upstream licence: BSD-3-Clause
//   Copyright (c) 2010-2016, University of Wisconsin Computational Nuclear
//   Engineering Research Group. All rights reserved.
//
//   Independent Rust translation, (C) 2026 Theodore Ong and the outram-park
//   contributors, AGPL-3.0-only. Relicensing is ONE-WAY.

//! A uranium enrichment plant.
//!
//! It buys a feed commodity (natural uranium, by its feed recipe), sells an
//! enriched product at whatever U-235 assay each requester asks for, and sells
//! the depleted tails it accumulates. Every enrichment is the two-isotope
//! cascade arithmetic of [`toolkit::enrichment`](crate::toolkit::enrichment):
//! the feed and separative work for `P` kg of product at assay `xp` are
//! `F = P (xp - xt) / (xf - xt)` and
//! `SWU = P V(xp) + T V(xt) - F V(xf)`, with every assay a U-235 **mass**
//! fraction of the uranium.
//!
//! # What limits a step's product
//!
//! The product bid portfolio carries two constraints, upstream's
//! `SWUConverter` and `NatUConverter`
//! ([`Converter::Swu`], [`Converter::NatU`]):
//!
//! - **separative work**: `swu_capacity` kg-SWU per step (unlimited by
//!   default, [`CY_LARGE_DOUBLE`]);
//! - **feed**: the feed inventory held at bid time.
//!
//! Feed is bought each step up to `max_feed_inventory` (unlimited by
//! default), and a step's purchases arrive *after* that step's bids, so a plant
//! that starts empty sells nothing on its first step.
//!
//! # Feed preference ordering
//!
//! With `order_prefs` on (the default) the plant ranks the feed bids it
//! receives by U-235 mass fraction, giving preference `1, 2, ..., n` from
//! leanest to richest and `-1` (arc dropped) to any bid with no U-235 at all.
//! That is upstream's `AdjustMatlPrefs`, the only preference adjustment in
//! CYCAMORE at `fee8c80`; see [`Facility::adjust_matl_prefs`].
//!
//! # Upstream behaviours kept as they are
//!
//! - **The SWU constraint uses `swu_capacity`, not what is left of it.**
//!   `current_swu_capacity` is decremented per enrichment and only checked
//!   for going negative afterwards.
//! - **Reading the feed assay re-squashes the feed inventory.** Upstream's
//!   `FeedAssay()` pops the whole inventory, merges it into one material and
//!   pushes it back. That changes later arithmetic (one blended material
//!   instead of several), so it is reproduced call for call.
//! - **A tails trade pops from the front of the tails buffer**, whichever
//!   tails piece the matched bid offered.
//! - **Non-uranium nuclides and U-234/U-236 go to tails**: product is
//!   extracted with the requested U-235/U-238 composition and the remainder,
//!   whatever it holds, becomes tails. Upstream also logs a warning; this
//!   crate has no warning channel.
//!
//! ~~Packaging is not ported (`docs/port-notes.md`).~~ **CORRECTED 2026-12-01
//! (gh:#2017):** packaging is ported (`crate::package`); CYCAMORE
//! `Enrichment` at `fee8c80` has no package parameter, so every trade is
//! unpackaged there as here.

use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::agent::AgentId;
use crate::comp_math::CompMap;
use crate::composition::{AtomicMasses, Composition};
use crate::context::Context;
use crate::error::{CyclusError, Result};
use crate::exchange::{BidId, BidPortfolio, CapacityConstraint, Converter, ExchangeContext, RequestPortfolio, DEFAULT_PREF};
use crate::limits::{almost_eq, is_negative, CY_LARGE_DOUBLE, EPS_RSRC};
use crate::material::{Material, DEFAULT_THRESHOLD};
use crate::nuclide::nuc;
use crate::resource::Resource;
use crate::toolkit::enrichment::{feed_qty, swu_required, uranium_assay_mass, Assays};
use crate::toolkit::mat_query;
use crate::toolkit::res_buf::{squash_all, ResBuf};

use super::{CommodRequests, Delivery, Facility, Order, PrefMap};

/// One enrichment performed: upstream's `Enrichments` output table row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EnrichmentRecord {
    /// The time step it happened on.
    pub time: i64,
    /// Feed consumed, in kilograms (upstream column `Natural_Uranium`).
    pub natural_uranium: f64,
    /// Separative work spent, in kg-SWU (upstream column `SWU`).
    pub swu: f64,
}

/// A uranium enrichment facility. Upstream `cycamore::Enrichment`.
///
/// Built with [`Enrichment::new`] and the `with_*` setters, then
/// [`build`](Enrichment::build) once before it enters a simulation (upstream
/// `Build`, which loads the initial feed and tails).
#[derive(Debug, Clone, PartialEq)]
pub struct Enrichment {
    feed_commod: String,
    feed_recipe: String,
    product_commod: String,
    tails_commod: String,
    tails_assay: f64,
    initial_feed: f64,
    initial_tails: f64,
    max_feed_inventory: f64,
    max_enrich: f64,
    order_prefs: bool,
    swu_capacity: f64,
    current_swu_capacity: f64,
    inventory: ResBuf,
    tails: ResBuf,
    intra_timestep_swu: f64,
    intra_timestep_feed: f64,
    built: bool,
    masses: AtomicMasses,
    records: Vec<EnrichmentRecord>,
}

impl Enrichment {
    /// A plant buying `feed_commod` (requested with recipe `feed_recipe`),
    /// selling `product_commod` and `tails_commod`, with upstream's defaults:
    /// tails assay 0.003, no initial feed or tails, unlimited feed inventory
    /// and SWU ([`CY_LARGE_DOUBLE`]), `max_enrich` 1.0, `order_prefs` on.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if any name is empty.
    pub fn new(
        feed_commod: &str,
        feed_recipe: &str,
        product_commod: &str,
        tails_commod: &str,
    ) -> Result<Self> {
        if feed_commod.is_empty()
            || feed_recipe.is_empty()
            || product_commod.is_empty()
            || tails_commod.is_empty()
        {
            return Err(CyclusError::Value(
                "an enrichment facility needs feed, recipe, product and tails names",
            ));
        }
        let mut inventory = ResBuf::new();
        match inventory.set_capacity(CY_LARGE_DOUBLE) {
            Ok(()) => {}
            Err(e) => return Err(e),
        }
        Ok(Self {
            feed_commod: feed_commod.to_string(),
            feed_recipe: feed_recipe.to_string(),
            product_commod: product_commod.to_string(),
            tails_commod: tails_commod.to_string(),
            tails_assay: 0.003,
            initial_feed: 0.0,
            initial_tails: 0.0,
            max_feed_inventory: CY_LARGE_DOUBLE,
            max_enrich: 1.0,
            order_prefs: true,
            swu_capacity: CY_LARGE_DOUBLE,
            current_swu_capacity: CY_LARGE_DOUBLE,
            inventory,
            tails: ResBuf::new(),
            intra_timestep_swu: 0.0,
            intra_timestep_feed: 0.0,
            built: false,
            masses: AtomicMasses::MassNumber,
            records: Vec::new(),
        })
    }

    /// Sets the tails assay, a U-235 mass fraction (upstream input range
    /// `[0, 0.003]`, not enforced upstream and not here).
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if outside `[0, 1)`.
    pub fn with_tails_assay(mut self, assay: f64) -> Result<Self> {
        if !(0.0..1.0).contains(&assay) {
            return Err(CyclusError::Value("tails assay must be in [0, 1)"));
        }
        self.tails_assay = assay;
        Ok(self)
    }

    /// Sets the feed held at the start, in kilograms of the feed recipe.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if negative.
    pub fn with_initial_feed(mut self, kg: f64) -> Result<Self> {
        if kg < 0.0 {
            return Err(CyclusError::Value("initial feed cannot be negative"));
        }
        self.initial_feed = kg;
        Ok(self)
    }

    /// Sets the tails held at the start, in kilograms, at the tails assay
    /// (upstream builds it in the **atom** basis from `tails_assay`).
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if negative.
    pub fn with_initial_tails(mut self, kg: f64) -> Result<Self> {
        if kg < 0.0 {
            return Err(CyclusError::Value("initial tails cannot be negative"));
        }
        self.initial_tails = kg;
        Ok(self)
    }

    /// Sets the largest feed inventory, in kilograms.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if negative or NaN.
    pub fn with_max_feed_inventory(mut self, kg: f64) -> Result<Self> {
        match self.inventory.set_capacity(kg) {
            Ok(()) => {}
            Err(e) => return Err(e),
        }
        self.max_feed_inventory = kg;
        Ok(self)
    }

    /// Sets the largest product assay served, a U-235 mass fraction in
    /// `[0, 1]`. A request at exactly this assay (within
    /// [`EPS`](crate::limits::EPS)) is served.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if outside `[0, 1]`.
    pub fn with_max_enrich(mut self, assay: f64) -> Result<Self> {
        if !(0.0..=1.0).contains(&assay) {
            return Err(CyclusError::Value("max_enrich must be in [0, 1]"));
        }
        self.max_enrich = assay;
        Ok(self)
    }

    /// Turns feed preference ordering by U-235 content on or off.
    #[must_use]
    pub fn with_order_prefs(mut self, on: bool) -> Self {
        self.order_prefs = on;
        self
    }

    /// Sets the separative-work capacity, in kg-SWU per time step.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if negative. Zero is accepted here, as upstream
    /// accepts it as input, and then fails at the first product bid, where
    /// upstream's `CapacityConstraint` rejects a non-positive capacity.
    pub fn with_swu_capacity(mut self, swu: f64) -> Result<Self> {
        if swu < 0.0 {
            return Err(CyclusError::Value("SWU capacity cannot be negative"));
        }
        self.swu_capacity = swu;
        self.current_swu_capacity = swu;
        Ok(self)
    }

    /// Loads the initial feed and tails. Upstream `Enrichment::Build`.
    ///
    /// Initial feed has the feed recipe; initial tails is
    /// `{U-235: tails_assay, U-238: 1 - tails_assay}` in the atom basis,
    /// converted with `masses`. Calling it twice is an error.
    ///
    /// `masses` is also kept for the bidding phase, where upstream's
    /// `FeedAssay()` blends the feed inventory (a mass-basis sum whose atom
    /// basis needs atomic masses) and the driver hands an agent no masses.
    /// Pass the same table the [`Simulation`](super::Simulation) was built
    /// with; upstream reads one global PyNE table everywhere.
    ///
    /// # Errors
    ///
    /// [`CyclusError::State`] if already built; [`CyclusError::Key`] if the
    /// feed recipe is unknown and initial feed was asked for; a buffer error
    /// if the initial feed exceeds `max_feed_inventory`.
    pub fn build(mut self, ctx: &Context, masses: &AtomicMasses) -> Result<Self> {
        if self.built {
            return Err(CyclusError::State("enrichment facility built twice"));
        }
        self.built = true;
        self.masses = masses.clone();
        if self.initial_feed > 0.0 {
            let comp = match ctx.recipe(&self.feed_recipe) {
                Ok(c) => c.clone(),
                Err(e) => return Err(e),
            };
            let m = match Material::new(self.initial_feed, comp) {
                Ok(m) => m,
                Err(e) => return Err(e),
            };
            match self.inventory.push(Resource::from(m)) {
                Ok(()) => {}
                Err(rej) => return Err(CyclusError::from(rej)),
            }
        }
        if self.initial_tails > 0.0 {
            let mut v = CompMap::new();
            v.insert(nuc::U235, self.tails_assay);
            v.insert(nuc::U238, 1.0 - self.tails_assay);
            let comp = match Composition::from_atom(v, masses) {
                Ok(c) => c,
                Err(e) => return Err(e),
            };
            let m = match Material::new(self.initial_tails, comp) {
                Ok(m) => m,
                Err(e) => return Err(e),
            };
            match self.tails.push(Resource::from(m)) {
                Ok(()) => {}
                Err(rej) => return Err(CyclusError::from(rej)),
            }
        }
        Ok(self)
    }

    /// The feed inventory, in kilograms.
    #[must_use]
    pub fn feed_inventory(&self) -> f64 {
        self.inventory.quantity()
    }

    /// The tails inventory, in kilograms.
    #[must_use]
    pub fn tails_inventory(&self) -> f64 {
        self.tails.quantity()
    }

    /// Every enrichment performed so far, in order: upstream's
    /// `Enrichments` table for this facility.
    #[must_use]
    pub fn records(&self) -> &[EnrichmentRecord] {
        &self.records
    }

    /// The separative work spent in the last trading step, in kg-SWU.
    #[must_use]
    pub fn last_step_swu(&self) -> f64 {
        self.intra_timestep_swu
    }

    /// The feed consumed in the last trading step, in kilograms.
    #[must_use]
    pub fn last_step_feed(&self) -> f64 {
        self.intra_timestep_feed
    }

    /// Pops the whole feed inventory as one squashed material and pushes it
    /// back: upstream `inventory.Pop(inventory.quantity(), eps_rsrc())`
    /// followed by `inventory.Push(...)`, which both `FeedAssay` and
    /// `Enrich_` do. Returns a copy of the blended material.
    fn squash_inventory(&mut self, masses: &AtomicMasses) -> Result<Material> {
        let pop_qty = self.inventory.quantity();
        let popped = match self.inventory.pop_qty_eps(pop_qty, EPS_RSRC) {
            Ok(v) => v,
            Err(e) => return Err(e),
        };
        let one = match squash_all(popped, masses) {
            Ok(r) => r,
            Err(e) => return Err(e),
        };
        let mat = match one.as_material() {
            Some(m) => m.clone(),
            None => return Err(CyclusError::State("enrichment feed inventory holds a product")),
        };
        match self.inventory.push(one) {
            Ok(()) => {}
            Err(rej) => return Err(CyclusError::from(rej)),
        }
        Ok(mat)
    }

    /// The U-235 mass fraction of the feed inventory, `0` when empty.
    /// Upstream `FeedAssay`, including its side effect of squashing the
    /// inventory into one material.
    fn feed_assay(&mut self, masses: &AtomicMasses) -> Result<f64> {
        if self.inventory.is_empty() {
            return Ok(0.0);
        }
        match self.squash_inventory(masses) {
            Ok(m) => Ok(uranium_assay_mass(&m)),
            Err(e) => Err(e),
        }
    }

    /// Whether a product request can be served at all: it holds U-238 and its
    /// U-235 **atom** fraction of the uranium exceeds the tails assay.
    /// Upstream `ValidReq`.
    #[must_use]
    pub fn valid_req(&self, mat: &Material) -> bool {
        let u235 = mat_query::atom_frac(mat, nuc::U235);
        let u238 = mat_query::atom_frac(mat, nuc::U238);
        u238 > 0.0 && u235 / (u235 + u238) > self.tails_assay
    }

    /// The bids this plant places; `masses` builds offer and blend
    /// compositions.
    fn bids(
        &mut self,
        me: AgentId,
        commod_requests: &CommodRequests,
        masses: &AtomicMasses,
    ) -> Result<Vec<BidPortfolio>> {
        let mut ports = Vec::new();

        if let Some(tails_requests) = commod_requests.get(&self.tails_commod) {
            if self.tails.quantity() > 0.0 {
                let mut port = BidPortfolio::new();
                for (rid, _req) in tails_requests {
                    // Upstream pops every piece and pushes them back, which
                    // re-sums the buffer quantity; the bids keep the pieces
                    // discrete to preserve their compositions.
                    let n = self.tails.count();
                    let mats = match self.tails.pop_n(n) {
                        Ok(v) => v,
                        Err(e) => return Err(e),
                    };
                    let offers = mats.clone();
                    match self.tails.push_all(mats) {
                        Ok(()) => {}
                        Err(rej) => return Err(CyclusError::from(rej)),
                    }
                    for m in offers {
                        match port.bid(*rid, m, me, false) {
                            Ok(_) => {}
                            Err(e) => return Err(e),
                        }
                    }
                }
                match CapacityConstraint::new(self.tails.quantity()) {
                    Ok(c) => port.add_constraint(c),
                    Err(e) => return Err(e),
                }
                ports.push(port);
            }
        }

        if let Some(product_requests) = commod_requests.get(&self.product_commod) {
            if self.inventory.quantity() > 0.0 {
                let mut port = BidPortfolio::new();
                for (rid, req) in product_requests {
                    let Some(mat) = req.target().as_material() else {
                        continue;
                    };
                    let request_enrich = uranium_assay_mass(mat);
                    if self.valid_req(mat)
                        && (request_enrich < self.max_enrich
                            || almost_eq(request_enrich, self.max_enrich))
                    {
                        let offer = match offer_for(mat, masses) {
                            Ok(m) => m,
                            Err(e) => return Err(e),
                        };
                        match port.bid(*rid, Resource::from(offer), me, false) {
                            Ok(_) => {}
                            Err(e) => return Err(e),
                        }
                    }
                }
                // Two FeedAssay calls, in upstream's order: SWU, then NatU.
                let feed_swu = match self.feed_assay(masses) {
                    Ok(a) => a,
                    Err(e) => return Err(e),
                };
                let feed_natu = match self.feed_assay(masses) {
                    Ok(a) => a,
                    Err(e) => return Err(e),
                };
                let swu = match CapacityConstraint::with_converter(
                    self.swu_capacity,
                    Converter::Swu {
                        feed: feed_swu,
                        tails: self.tails_assay,
                    },
                ) {
                    Ok(c) => c,
                    Err(e) => return Err(e),
                };
                let natu = match CapacityConstraint::with_converter(
                    self.inventory.quantity(),
                    Converter::NatU {
                        feed: feed_natu,
                        tails: self.tails_assay,
                    },
                ) {
                    Ok(c) => c,
                    Err(e) => return Err(e),
                };
                port.add_constraint(swu);
                port.add_constraint(natu);
                // Upstream inserts the portfolio even when it holds no bids.
                ports.push(port);
            }
        }
        Ok(ports)
    }

    /// Makes `qty` kg of product with composition `mat`'s. Upstream
    /// `Enrich_`.
    fn enrich(&mut self, ctx: &Context, mat: &Material, qty: f64, masses: &AtomicMasses) -> Result<Material> {
        let feed = match self.feed_assay(masses) {
            Ok(a) => a,
            Err(e) => return Err(e),
        };
        let assays = Assays::new(feed, uranium_assay_mass(mat), self.tails_assay);
        let swu_req = match swu_required(qty, &assays) {
            Ok(s) => s,
            Err(e) => return Err(e),
        };
        let natu_req = feed_qty(qty, &assays);

        let natu_matl = match self.squash_inventory(masses) {
            Ok(m) => m,
            Err(e) => return Err(e),
        };
        let natu_frac = mat_query::mass_frac_of(&natu_matl, &[nuc::U235, nuc::U238]);
        let feed_req = natu_req / natu_frac;

        let popped = if almost_eq(feed_req, self.inventory.quantity()) {
            let n = self.inventory.count();
            self.inventory.pop_n(n)
        } else {
            self.inventory.pop_qty_eps(feed_req, EPS_RSRC)
        };
        let popped = match popped {
            Ok(v) => v,
            Err(_) => {
                return Err(CyclusError::Value(
                    "enrichment tried to remove more feed than its inventory holds",
                ))
            }
        };
        let mut r = match squash_all(popped, masses) {
            Ok(Resource::Material(m)) => m,
            Ok(Resource::Product(_)) => {
                return Err(CyclusError::State("enrichment feed inventory holds a product"))
            }
            Err(e) => return Err(e),
        };

        let response = match r.extract_comp(qty, mat.comp(), DEFAULT_THRESHOLD, masses) {
            Ok(m) => m,
            Err(e) => return Err(e),
        };
        match self.tails.push(Resource::from(r)) {
            Ok(()) => {}
            Err(rej) => return Err(CyclusError::from(rej)),
        }

        self.current_swu_capacity -= swu_req;
        self.intra_timestep_swu += swu_req;
        self.intra_timestep_feed += feed_req;
        self.records.push(EnrichmentRecord {
            time: ctx.time(),
            natural_uranium: feed_req,
            swu: swu_req,
        });
        Ok(response)
    }
}

/// The product offered against a request for `mat`: the request's quantity,
/// with only its U-235 and U-238, as **atom** fractions of the whole
/// material. Upstream `Offer_`.
fn offer_for(mat: &Material, masses: &AtomicMasses) -> Result<Material> {
    let mut v = CompMap::new();
    v.insert(nuc::U235, mat_query::atom_frac(mat, nuc::U235));
    v.insert(nuc::U238, mat_query::atom_frac(mat, nuc::U238));
    match Composition::from_atom(v, masses) {
        Ok(c) => Material::new(mat.quantity(), c),
        Err(e) => Err(e),
    }
}

/// U-235 mass over total mass, upstream `SortBids`' key
/// (`mq.mass(922350000) / mq.qty()`).
fn u235_per_kg(offer: &Resource) -> f64 {
    match offer.as_material() {
        Some(m) => mat_query::mass(m, nuc::U235) / mat_query::qty(m),
        None => 0.0,
    }
}

/// libstdc++'s `std::__insertion_sort` with upstream's `SortBids`
/// comparator, `key(i) <= key(j)`.
///
/// `std::sort` runs exactly this for 16 elements or fewer. The `<=` is not a
/// strict weak order, so equal keys come out in an order that depends on the
/// input order (upstream: `Bid*` heap addresses); with distinct keys the
/// result is the ascending order whatever the input.
fn libstdcxx_insertion_sort(v: &mut [(BidId, f64, f64)]) {
    let comp = |a: &(BidId, f64, f64), b: &(BidId, f64, f64)| a.2 <= b.2;
    for i in 1..v.len() {
        if comp(&v[i], &v[0]) {
            let val = v[i];
            let mut k = i;
            while k > 0 {
                v[k] = v[k - 1];
                k -= 1;
            }
            v[0] = val;
        } else {
            let val = v[i];
            let mut last = i;
            while comp(&val, &v[last - 1]) {
                v[last] = v[last - 1];
                last -= 1;
            }
            v[last] = val;
        }
    }
}

impl Facility for Enrichment {
    /// Resets the SWU left this step. Upstream `Tick`.
    fn tick(&mut self, _ctx: &mut Context) -> Result<()> {
        self.current_swu_capacity = self.swu_capacity;
        Ok(())
    }

    /// Requests feed up to the free inventory space, with the feed recipe.
    /// Upstream `GetMatlRequests` / `Request_`.
    fn material_requests(&mut self, ctx: &mut Context, me: AgentId) -> Result<Vec<RequestPortfolio>> {
        let space = self.inventory.capacity() - self.inventory.quantity();
        let qty = if space > 0.0 { space } else { 0.0 };
        if !(qty > EPS_RSRC) {
            return Ok(Vec::new());
        }
        let comp = match ctx.recipe(&self.feed_recipe) {
            Ok(c) => c.clone(),
            Err(e) => return Err(e),
        };
        let target = match Material::new(qty, comp) {
            Ok(m) => Resource::from(m),
            Err(e) => return Err(e),
        };
        let mut port = RequestPortfolio::new();
        match port.request(target, me, &self.feed_commod, DEFAULT_PREF, false) {
            Ok(_) => {}
            Err(e) => return Err(e),
        }
        Ok(alloc::vec![port])
    }

    /// Bids tails pieces on tails requests and enriched product on every
    /// valid product request up to `max_enrich`. Upstream `GetMatlBids`.
    ///
    /// Uses the atomic masses given to [`build`](Enrichment::build).
    fn material_bids(
        &mut self,
        _ctx: &mut Context,
        me: AgentId,
        commod_requests: &CommodRequests,
    ) -> Result<Vec<BidPortfolio>> {
        let masses = self.masses.clone();
        self.bids(me, commod_requests, &masses)
    }

    /// Ranks the feed bids on each of this plant's requests by U-235 mass
    /// fraction. Upstream `AdjustMatlPrefs`.
    fn adjust_matl_prefs(
        &mut self,
        _ctx: &Context,
        xctx: &ExchangeContext,
        prefs: &mut PrefMap,
    ) -> Result<()> {
        if !self.order_prefs {
            return Ok(());
        }
        for entries in prefs.values_mut() {
            if entries.len() > 16 {
                return Err(CyclusError::Value(
                    "more than 16 feed bids on one request: std::sort's introsort path is not ported",
                ));
            }
            let mut keyed: Vec<(BidId, f64, f64)> = Vec::with_capacity(entries.len());
            for (bid, pref) in entries.iter() {
                let key = match xctx.bid(*bid) {
                    Ok(b) => u235_per_kg(b.offer()),
                    Err(e) => return Err(e),
                };
                keyed.push((*bid, *pref, key));
            }
            libstdcxx_insertion_sort(&mut keyed);
            let mut u235_mass = false;
            let mut out = Vec::with_capacity(keyed.len());
            for (k, (bid, _old, _key)) in keyed.iter().enumerate() {
                let mut new_pref = (k + 1) as f64;
                if !u235_mass {
                    let m235 = match xctx.bid(*bid) {
                        Ok(b) => match b.offer().as_material() {
                            Some(m) => mat_query::mass(m, nuc::U235),
                            None => 0.0,
                        },
                        Err(e) => return Err(e),
                    };
                    if m235 == 0.0 {
                        new_pref = -1.0;
                    } else {
                        u235_mass = true;
                    }
                }
                out.push((*bid, new_pref));
            }
            *entries = out;
        }
        Ok(())
    }

    /// Fills the orders: tails from the front of the tails buffer, product by
    /// enriching feed. Upstream `GetMatlTrades`.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if the tails buffer or the SWU left goes
    /// negative (beyond [`EPS`](crate::limits::EPS)), upstream's two checks,
    /// or an enrichment fails.
    fn respond_to_trades(
        &mut self,
        ctx: &mut Context,
        orders: &[Order],
        masses: &AtomicMasses,
    ) -> Result<Vec<Resource>> {
        self.intra_timestep_swu = 0.0;
        self.intra_timestep_feed = 0.0;
        let mut out = Vec::with_capacity(orders.len());
        for o in orders {
            let qty = o.trade.amt;
            if o.commodity == self.tails_commod {
                let have = self.tails.quantity();
                let pop_qty = if qty < have { qty } else { have };
                let popped = match self.tails.pop_qty_eps(pop_qty, EPS_RSRC) {
                    Ok(v) => v,
                    Err(e) => return Err(e),
                };
                match squash_all(popped, masses) {
                    Ok(r) => out.push(r),
                    Err(e) => return Err(e),
                }
            } else {
                let Some(target) = o.target.as_material() else {
                    return Err(CyclusError::Value("enriched product can only be a material"));
                };
                // Upstream enriches to the composition of the bid's offer,
                // which is `Offer_(target)`: rebuilt here from the same input.
                let offer = match offer_for(target, masses) {
                    Ok(m) => m,
                    Err(e) => return Err(e),
                };
                match self.enrich(ctx, &offer, qty, masses) {
                    Ok(m) => out.push(Resource::from(m)),
                    Err(e) => return Err(e),
                }
            }
        }
        if is_negative(self.tails.quantity()) {
            return Err(CyclusError::Value(
                "enrichment is being asked to provide more tails than it holds",
            ));
        }
        if is_negative(self.current_swu_capacity) {
            return Err(CyclusError::Value(
                "enrichment is being asked to provide more than its SWU capacity",
            ));
        }
        Ok(out)
    }

    /// Adds received feed to the inventory. Upstream `AcceptMatlTrades` /
    /// `AddMat_`.
    fn accept_trades(
        &mut self,
        _ctx: &mut Context,
        deliveries: Vec<Delivery>,
        _masses: &AtomicMasses,
    ) -> Result<()> {
        for d in deliveries {
            match self.inventory.push(d.resource) {
                Ok(()) => {}
                Err(rej) => return Err(CyclusError::from(rej)),
            }
        }
        Ok(())
    }

    fn summary(&self) -> String {
        let mut s = String::from("Enrichment of ");
        s.push_str(&self.feed_commod);
        s.push_str(" into ");
        s.push_str(&self.product_commod);
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::SimInfo;

    fn ok<T>(r: Result<T>) -> T {
        match r {
            Ok(v) => v,
            Err(e) => panic!("unexpected error: {e:?}"),
        }
    }

    fn masses() -> AtomicMasses {
        AtomicMasses::MassNumber
    }

    fn natu() -> Composition {
        let v: CompMap = [(nuc::U235, 0.00711), (nuc::U238, 0.99289)].into_iter().collect();
        ok(Composition::from_mass(v, &masses()))
    }

    fn ctx() -> Context {
        let mut c = ok(Context::new(SimInfo::new(4)));
        ok(c.add_recipe("natu", natu()));
        c
    }

    fn mat(u5: f64, u8: f64, qty: f64) -> Material {
        let v: CompMap = [(nuc::U235, u5), (nuc::U238, u8)].into_iter().collect();
        ok(Material::new(qty, ok(Composition::from_mass(v, &masses()))))
    }

    #[test]
    fn setters_validate_and_build_loads_initial_inventories() {
        assert!(Enrichment::new("", "r", "p", "t").is_err());
        let e = ok(Enrichment::new("natu", "natu", "leu", "tails"));
        assert!(e.clone().with_tails_assay(1.0).is_err());
        assert!(e.clone().with_initial_feed(-1.0).is_err());
        assert!(e.clone().with_initial_tails(-1.0).is_err());
        assert!(e.clone().with_max_feed_inventory(-1.0).is_err());
        assert!(e.clone().with_max_enrich(1.5).is_err());
        assert!(e.clone().with_swu_capacity(-1.0).is_err());

        let e = ok(ok(ok(e.with_initial_feed(100.0)).with_initial_tails(50.0))
            .with_max_feed_inventory(200.0))
        .with_order_prefs(false);
        let e = ok(e.build(&ctx(), &masses()));
        assert_eq!(e.feed_inventory(), 100.0);
        assert_eq!(e.tails_inventory(), 50.0);
        assert!(e.records().is_empty());
        assert_eq!(e.last_step_swu(), 0.0);
        assert_eq!(e.last_step_feed(), 0.0);
        assert!(e.summary().contains("leu"));
        assert!(e.build(&ctx(), &masses()).is_err(), "building twice is refused");
    }

    #[test]
    fn valid_req_needs_u238_and_an_assay_above_tails() {
        let e = ok(Enrichment::new("natu", "natu", "leu", "tails"));
        assert!(e.valid_req(&mat(0.045, 0.955, 1.0)));
        assert!(!e.valid_req(&mat(0.002, 0.998, 1.0)), "below the 0.003 tails assay");
        assert!(!e.valid_req(&mat(1.0, 0.0, 1.0)), "no U-238");
    }

    #[test]
    fn enriching_conserves_mass_and_records_feed_and_swu() {
        let mut c = ctx();
        let e = ok(ok(Enrichment::new("natu", "natu", "leu", "tails")).with_initial_feed(1000.0));
        let mut e = ok(e.build(&c, &masses()));
        ok(e.tick(&mut c));
        let product = ok(offer_for(&mat(0.045, 0.955, 10.0), &masses()));
        let out = ok(e.enrich(&c, &product, 10.0, &masses()));
        assert_eq!(out.quantity(), 10.0);
        let r = e.records()[0];
        // Feed in = product out + tails, to round-off.
        assert!(crate::limits::abs(r.natural_uranium - 10.0 - e.tails_inventory()) < 1e-9);
        assert!(crate::limits::abs(1000.0 - r.natural_uranium - e.feed_inventory()) < 1e-9);
        assert!(r.swu > 0.0);
    }

    #[test]
    fn the_insertion_sort_reproduces_libstdcxx_including_tie_reversal() {
        let id = |i| BidId { portfolio: 0, index: i };
        let mut v = alloc::vec![(id(0), 1.0, 0.3), (id(1), 1.0, 0.1), (id(2), 1.0, 0.2)];
        libstdcxx_insertion_sort(&mut v);
        let keys: Vec<f64> = v.iter().map(|x| x.2).collect();
        assert_eq!(keys, alloc::vec![0.1, 0.2, 0.3]);
        // With `<=`, equal keys come out reversed relative to their input.
        let mut t = alloc::vec![(id(0), 1.0, 0.5), (id(1), 1.0, 0.5)];
        libstdcxx_insertion_sort(&mut t);
        assert_eq!(t[0].0, id(1));
        assert_eq!(t[1].0, id(0));
    }

    #[test]
    fn the_enrichment_converters_match_the_toolkit_and_report_failure() {
        let off = Resource::from(mat(0.045, 0.955, 1.0));
        let swu = Converter::Swu { feed: 0.00711, tails: 0.003 };
        let natu = Converter::NatU { feed: 0.00711, tails: 0.003 };
        let a = Assays::new(0.00711, uranium_assay_mass(&mat(0.045, 0.955, 1.0)), 0.003);
        assert_eq!(ok(swu.try_convert(&off, 1.0)), ok(swu_required(1.0, &a)));
        assert_eq!(natu.convert(&off, 1.0), feed_qty(1.0, &a));
        let bad = Converter::Swu { feed: 0.0, tails: 0.003 };
        assert!(bad.try_convert(&off, 1.0).is_err());
        assert!(bad.convert(&off, 1.0).is_nan());
        let prod = Resource::from(ok(crate::product::Product::new(1.0, "x")));
        assert!(natu.try_convert(&prod, 1.0).is_err());
        assert!(swu.try_convert(&prod, 1.0).is_err());
    }
}
