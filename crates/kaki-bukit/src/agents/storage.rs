// PROVENANCE
//   Upstream project: CYCAMORE <https://github.com/cyclus/cycamore>
//   Upstream file:    src/storage.h, src/storage.cc
//   Upstream commit:  fee8c80190e0b91dafccae6b1a3129dc544441e8
//   Upstream licence: BSD-3-Clause
//   Copyright (c) 2010-2016, University of Wisconsin Computational Nuclear
//   Engineering Research Group. All rights reserved.
//
//   Independent Rust translation, (C) 2026 Theodore Ong and the outram-park
//   contributors, AGPL-3.0-only. Relicensing is ONE-WAY.

//! A storage facility: holds material for a residence time, then resells it.
//!
//! Upstream `cycamore::Storage`. Material bought on any of `in_commods`
//! passes through four buffers — `inventory` (received this step),
//! `processing` (waiting out `residence_time`), `ready`, and `stocks` (on
//! offer as `out_commod`) — with at most `throughput` kilograms moved from
//! ready to stocks per step and at most `max_inv_size` kilograms across all
//! four. Buying is a [`MatlBuyPolicy`] on `inventory` and selling a
//! [`MatlSellPolicy`] on `stocks`, configured as upstream's `EnterNotify`
//! does.
//!
//! The policies are initialised at the agent's first [`tick`](Facility::tick)
//! — the step it enters the simulation, which is when upstream's
//! `EnterNotify` runs — because that is the first moment the port sees the
//! simulation clock.

use alloc::collections::VecDeque;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::agent::AgentId;
use crate::comp_math::CompMap;
use crate::composition::{AtomicMasses, Composition};
use crate::context::Context;
use crate::error::{CyclusError, Result};
use crate::exchange::{BidPortfolio, RequestPortfolio, DEFAULT_PREF};
use crate::limits::{CY_LARGE_DOUBLE, EPS_RSRC};
use crate::resource::Resource;
use crate::toolkit::matl_buy_policy::{
    init_buy_policy_parameters, BuyPolicyParams, InvPolicy, MatlBuyPolicy,
};
use crate::toolkit::matl_sell_policy::{MatlSellPolicy, UNPACKAGED, UNRESTRICTED};
use crate::toolkit::res_buf::{squash_all, ResBuf};
use crate::toolkit::total_inv_tracker::TotalInvTracker;

use super::{CommodRequests, Delivery, Facility, Order};

/// Upstream `cycamore::Storage`.
#[derive(Debug, Clone, PartialEq)]
pub struct Storage {
    in_commods: Vec<String>,
    in_commod_prefs: Vec<f64>,
    out_commod: String,
    in_recipe: Option<String>,
    residence_time: i64,
    throughput: f64,
    max_inv_size: f64,
    discrete_handling: bool,
    sell_quantity: f64,
    reorder_point: f64,
    reorder_quantity: f64,
    cumulative_cap: f64,
    buy_params: BuyPolicyParams,
    package: String,
    transport_unit: String,
    inventory: ResBuf,
    processing: ResBuf,
    ready: ResBuf,
    stocks: ResBuf,
    entry_times: VecDeque<i64>,
    tracker: TotalInvTracker,
    buy: MatlBuyPolicy,
    sell: MatlSellPolicy,
    entered: bool,
}

impl Storage {
    /// A storage facility buying `in_commods` and selling `out_commod`, every
    /// other parameter at upstream's default (residence 0, throughput and
    /// maximum inventory `CY_LARGE_DOUBLE`, continuous handling, unquantized
    /// selling, default buy policy).
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if `in_commods` is empty or a name is empty.
    pub fn new(in_commods: &[&str], out_commod: &str) -> Result<Self> {
        if in_commods.is_empty() || in_commods.iter().any(|c| c.is_empty()) || out_commod.is_empty() {
            return Err(CyclusError::Value(
                "a storage needs non-empty input and output commodities",
            ));
        }
        Ok(Self {
            in_commods: in_commods.iter().map(|s| (*s).to_string()).collect(),
            in_commod_prefs: Vec::new(),
            out_commod: out_commod.to_string(),
            in_recipe: None,
            residence_time: 0,
            throughput: CY_LARGE_DOUBLE,
            max_inv_size: CY_LARGE_DOUBLE,
            discrete_handling: false,
            sell_quantity: 0.0,
            reorder_point: -1.0,
            reorder_quantity: -1.0,
            cumulative_cap: -1.0,
            buy_params: BuyPolicyParams::default(),
            package: UNPACKAGED.to_string(),
            transport_unit: UNRESTRICTED.to_string(),
            inventory: ResBuf::new(),
            processing: ResBuf::new(),
            ready: ResBuf::new(),
            stocks: ResBuf::new(),
            entry_times: VecDeque::new(),
            tracker: TotalInvTracker::new(),
            buy: MatlBuyPolicy::new(),
            sell: MatlSellPolicy::new(),
            entered: false,
        })
    }

    /// Upstream `in_commod_prefs`, one per input commodity (checked at entry).
    #[must_use]
    pub fn with_prefs(mut self, prefs: &[f64]) -> Self {
        self.in_commod_prefs = prefs.to_vec();
        self
    }

    /// Upstream `in_recipe`: the composition requested.
    #[must_use]
    pub fn with_in_recipe(mut self, recipe: &str) -> Self {
        self.in_recipe = Some(recipe.to_string());
        self
    }

    /// Upstream `residence_time`, in time steps.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if negative.
    pub fn with_residence_time(mut self, steps: i64) -> Result<Self> {
        if steps < 0 {
            return Err(CyclusError::Value("residence time cannot be negative"));
        }
        self.residence_time = steps;
        Ok(self)
    }

    /// Upstream `throughput`, kg per step (buying and ready→stocks).
    #[must_use]
    pub fn with_throughput(mut self, kg: f64) -> Self {
        self.throughput = kg;
        self
    }

    /// Upstream `max_inv_size`, kg across all four buffers.
    #[must_use]
    pub fn with_max_inv_size(mut self, kg: f64) -> Self {
        self.max_inv_size = kg;
        self
    }

    /// Upstream `discrete_handling`: move whole batches only.
    #[must_use]
    pub fn with_discrete_handling(mut self, on: bool) -> Self {
        self.discrete_handling = on;
        self
    }

    /// Upstream `sell_quantity` (from `matl_sell_policy.cycpp.h`), kg.
    #[must_use]
    pub fn with_sell_quantity(mut self, kg: f64) -> Self {
        self.sell_quantity = kg;
        self
    }

    /// Upstream `reorder_point` and `reorder_quantity` (−1 = unset).
    #[must_use]
    pub fn with_reorder(mut self, point: f64, quantity: f64) -> Self {
        self.reorder_point = point;
        self.reorder_quantity = quantity;
        self
    }

    /// Upstream `cumulative_cap`, kg (−1 = unset).
    #[must_use]
    pub fn with_cumulative_cap(mut self, kg: f64) -> Self {
        self.cumulative_cap = kg;
        self
    }

    /// The active/dormant/size buy-policy parameters.
    #[must_use]
    pub fn with_buy_params(mut self, p: BuyPolicyParams) -> Self {
        self.buy_params = p;
        self
    }

    /// Upstream `package` and `transport_unit`, looked up on the context at
    /// entry (gh:#2017; ~~only the defaults are accepted~~ CORRECTED
    /// 2026-12-01: any registered package and transport unit).
    ///
    #[must_use]
    pub fn with_packaging(mut self, package: &str, transport_unit: &str) -> Self {
        self.package = package.to_string();
        self.transport_unit = transport_unit.to_string();
        self
    }

    /// The four buffers, in upstream's tracker order: inventory, stocks,
    /// ready, processing.
    fn bufs(&self) -> [&ResBuf; 4] {
        [&self.inventory, &self.stocks, &self.ready, &self.processing]
    }

    /// Total mass held, kg. Upstream `inventory_tracker.quantity()`.
    ///
    /// # Errors
    ///
    /// Never in practice (the buffer set is fixed and non-empty).
    pub fn total_quantity(&self) -> Result<f64> {
        self.tracker.quantity(&self.bufs())
    }

    /// The kilograms currently on offer. Upstream `stocks.quantity()`.
    #[must_use]
    pub fn stocks_quantity(&self) -> f64 {
        self.stocks.quantity()
    }

    /// The buy policy on `inventory` (for its
    /// [`active_dormant_log`](MatlBuyPolicy::active_dormant_log)).
    #[must_use]
    pub fn buy_policy(&self) -> &MatlBuyPolicy {
        &self.buy
    }

    /// Upstream `EnterNotify`, run at the first tick.
    fn enter(&mut self, ctx: &Context) -> Result<()> {
        let now = ctx.time();
        // Constructor: Init(bufs, CY_LARGE_DOUBLE); EnterNotify:
        // set_capacity(max_inv_size).
        self.tracker = match TotalInvTracker::with_max(CY_LARGE_DOUBLE) {
            Ok(t) => t,
            Err(e) => return Err(e),
        };
        let bufs = [&self.inventory, &self.stocks, &self.ready, &self.processing];
        match self.tracker.set_capacity(self.max_inv_size, &bufs) {
            Ok(()) => {}
            Err(e) => return Err(e),
        }
        let cap = self.inventory.capacity();
        // The buy policy's distributions draw from the simulation's stream.
        let mut rng = match ctx.rng_mut() {
            Ok(g) => g,
            Err(e) => return Err(e),
        };
        let r = if self.reorder_point < 0.0 && self.cumulative_cap <= 0.0 {
            match init_buy_policy_parameters(&self.buy_params) {
                Ok((a, d, s)) => self.buy.init_with_dists(&mut rng, now, self.throughput, Some(a), Some(d), Some(s)),
                Err(e) => Err(e),
            }
        } else if self.cumulative_cap > 0.0 {
            match init_buy_policy_parameters(&self.buy_params) {
                Ok((_, d, _)) => {
                    self.buy
                        .init_cumulative(&mut rng, now, cap, self.throughput, self.cumulative_cap, Some(d))
                }
                Err(e) => Err(e),
            }
        } else if self.reorder_quantity > 0.0 {
            if self.reorder_point + self.reorder_quantity > self.max_inv_size {
                return Err(CyclusError::Value(
                    "reorder_point + reorder_quantity must be less than or equal to max_inv_size",
                ));
            }
            self.buy.init_inv_policy(
                &mut rng,
                now,
                cap,
                self.throughput,
                InvPolicy::RQ,
                self.reorder_quantity,
                self.reorder_point,
            )
        } else {
            self.buy.init_inv_policy(
                &mut rng,
                now,
                cap,
                self.throughput,
                InvPolicy::SS,
                self.max_inv_size,
                self.reorder_point,
            )
        };
        drop(rng);
        match r {
            Ok(()) => {}
            Err(e) => return Err(e),
        }

        // Dummy composition (CreateFromAtom of an empty map) unless a recipe
        // is given.
        let comp = match &self.in_recipe {
            Some(name) => match ctx.recipe(name) {
                Ok(c) => c.clone(),
                Err(e) => return Err(e),
            },
            None => match Composition::from_atom(CompMap::new(), &AtomicMasses::MassNumber) {
                Ok(c) => c,
                Err(e) => return Err(e),
            },
        };
        if self.in_commod_prefs.is_empty() {
            for _ in 0..self.in_commods.len() {
                self.in_commod_prefs.push(DEFAULT_PREF);
            }
        } else if self.in_commod_prefs.len() != self.in_commods.len() {
            return Err(CyclusError::Value(
                "in_commod_prefs must have one value per in_commod",
            ));
        }
        for (c, p) in self.in_commods.iter().zip(&self.in_commod_prefs) {
            self.buy.set(c, comp.clone(), *p);
        }
        match self.sell.init_in_context(
            ctx,
            CY_LARGE_DOUBLE,
            false,
            self.sell_quantity,
            &self.package,
            &self.transport_unit,
        ) {
            Ok(()) => {}
            Err(e) => return Err(e),
        }
        self.sell.set(&self.out_commod);
        self.entered = true;
        Ok(())
    }

    /// Upstream `BeginProcessing_`.
    fn begin_processing(&mut self, now: i64) -> Result<()> {
        while self.inventory.count() > 0 {
            let r = match self.inventory.pop() {
                Ok(r) => r,
                Err(e) => return Err(e),
            };
            match self.processing.push(r) {
                Ok(()) => {}
                Err(rej) => return Err(CyclusError::from(rej)),
            }
            self.entry_times.push_back(now);
        }
        Ok(())
    }

    /// Upstream `ReadyMatl_`.
    fn ready_matl(&mut self, time: i64) -> Result<()> {
        let mut to_ready = 0usize;
        while let Some(&front) = self.entry_times.front() {
            if front > time {
                break;
            }
            self.entry_times.pop_front();
            to_ready += 1;
        }
        let moved = match self.processing.pop_n(to_ready) {
            Ok(v) => v,
            Err(e) => return Err(e),
        };
        match self.ready.push_all(moved) {
            Ok(()) => Ok(()),
            Err(rej) => Err(CyclusError::from(rej)),
        }
    }

    /// Upstream `ProcessMat_`.
    fn process_mat(&mut self, cap: f64, masses: &AtomicMasses) -> Result<()> {
        if self.ready.is_empty() {
            return Ok(());
        }
        let rq = self.ready.quantity();
        let max_pop = if rq < cap { rq } else { cap };
        if self.discrete_handling {
            if max_pop == rq {
                let all = match self.ready.pop_n(self.ready.count()) {
                    Ok(v) => v,
                    Err(e) => return Err(e),
                };
                match self.stocks.push_all(all) {
                    Ok(()) => {}
                    Err(rej) => return Err(CyclusError::from(rej)),
                }
            } else {
                let mut cap_pop = match self.ready.peek() {
                    Ok(r) => r.quantity(),
                    Err(e) => return Err(e),
                };
                while cap_pop <= max_pop && !self.ready.is_empty() {
                    let r = match self.ready.pop() {
                        Ok(r) => r,
                        Err(e) => return Err(e),
                    };
                    match self.stocks.push(r) {
                        Ok(()) => {}
                        Err(rej) => return Err(CyclusError::from(rej)),
                    }
                    cap_pop += match self.ready.peek() {
                        Ok(r) => r.quantity(),
                        Err(_) => 0.0,
                    };
                }
            }
        } else {
            let pieces = match self.ready.pop_qty_eps(max_pop, EPS_RSRC) {
                Ok(v) => v,
                Err(e) => return Err(e),
            };
            let one = match squash_all(pieces, masses) {
                Ok(r) => r,
                Err(e) => return Err(e),
            };
            match self.stocks.push(one) {
                Ok(()) => {}
                Err(rej) => return Err(CyclusError::from(rej)),
            }
        }
        Ok(())
    }
}

impl Facility for Storage {
    /// Upstream `Tick` only logs; the port runs `EnterNotify` here on the
    /// first call.
    fn tick(&mut self, ctx: &Context) -> Result<()> {
        if self.entered {
            Ok(())
        } else {
            self.enter(ctx)
        }
    }

    /// Upstream `Tock`: inventory → processing, processing → ready once the
    /// residence time has passed, ready → stocks up to the throughput.
    fn tock(&mut self, ctx: &Context) -> Result<()> {
        let now = ctx.time();
        match self.begin_processing(now) {
            Ok(()) => {}
            Err(e) => return Err(e),
        }
        let ready_time = now - self.residence_time;
        if ready_time >= 0 || (self.residence_time == 0 && !self.inventory.is_empty()) {
            match self.ready_matl(ready_time) {
                Ok(()) => {}
                Err(e) => return Err(e),
            }
        }
        // `Squash` in ProcessMat_ needs masses only for the atom basis; the
        // mass fractions it produces do not depend on them.
        self.process_mat(self.throughput, &AtomicMasses::MassNumber)
    }

    /// The buy policy's requests on `inventory`.
    fn material_requests(&mut self, ctx: &Context, me: AgentId) -> Result<Vec<RequestPortfolio>> {
        let tq = match self.tracker.quantity(&self.bufs()) {
            Ok(v) => v,
            Err(e) => return Err(e),
        };
        let ts = match self.tracker.space(&self.bufs()) {
            Ok(v) => v,
            Err(e) => return Err(e),
        };
        let mut rng = match ctx.rng_mut() {
            Ok(g) => g,
            Err(e) => return Err(e),
        };
        self.buy
            .material_requests(&mut rng, ctx.time(), me, &self.inventory, tq, ts)
    }

    /// The sell policy's bids from `stocks`.
    fn material_bids(
        &mut self,
        _ctx: &Context,
        me: AgentId,
        commod_requests: &CommodRequests,
    ) -> Result<Vec<BidPortfolio>> {
        match self.sell.bids(me, &self.stocks, commod_requests) {
            Ok(Some(p)) => Ok(alloc::vec![p]),
            Ok(None) => Ok(Vec::new()),
            Err(e) => Err(e),
        }
    }

    fn respond_to_trades(
        &mut self,
        _ctx: &Context,
        orders: &[Order],
        masses: &AtomicMasses,
    ) -> Result<Vec<Resource>> {
        self.sell.trades(&mut self.stocks, orders, masses)
    }

    fn accept_trades(
        &mut self,
        ctx: &Context,
        deliveries: Vec<Delivery>,
        _masses: &AtomicMasses,
    ) -> Result<()> {
        let rs = deliveries.into_iter().map(|d| d.resource).collect();
        let mut rng = match ctx.rng_mut() {
            Ok(g) => g,
            Err(e) => return Err(e),
        };
        self.buy.accept(&mut rng, ctx.time(), &mut self.inventory, rs)
    }

    fn summary(&self) -> String {
        let mut s = String::from("Storage selling ");
        s.push_str(&self.out_commod);
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::SimInfo;

    #[test]
    fn rq_beyond_max_inventory_is_refused_at_entry() {
        let ctx = match Context::new(SimInfo::new(2)) {
            Ok(c) => c,
            Err(e) => panic!("{e:?}"),
        };
        let mut s = match Storage::new(&["u"], "s") {
            Ok(s) => s.with_max_inv_size(10.0).with_reorder(5.0, 6.0),
            Err(e) => panic!("{e:?}"),
        };
        assert!(s.tick(&ctx).is_err());
    }

    #[test]
    fn mismatched_prefs_and_packages_are_refused_at_entry() {
        let ctx = match Context::new(SimInfo::new(2)) {
            Ok(c) => c,
            Err(e) => panic!("{e:?}"),
        };
        let mut a = match Storage::new(&["u", "v"], "s") {
            Ok(s) => s.with_prefs(&[1.0]),
            Err(e) => panic!("{e:?}"),
        };
        assert!(a.tick(&ctx).is_err());
        let mut b = match Storage::new(&["u"], "s") {
            Ok(s) => s.with_packaging("crate", UNRESTRICTED),
            Err(e) => panic!("{e:?}"),
        };
        assert!(b.tick(&ctx).is_err());
        assert!(Storage::new(&[], "s").is_err());
        assert!(match Storage::new(&["u"], "s") {
            Ok(s) => s.with_residence_time(-1).is_err(),
            Err(_) => false,
        });
    }
}
