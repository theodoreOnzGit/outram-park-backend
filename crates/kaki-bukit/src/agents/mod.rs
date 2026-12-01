// PROVENANCE
//   Upstream project: CYCLUS <https://github.com/cyclus/cyclus> (the
//                     Agent/Facility/Trader interfaces and Timer::RunSim's
//                     phase loop) and CYCAMORE
//                     <https://github.com/cyclus/cycamore> (the archetypes).
//   Upstream files:   cyclus/src/{agent,facility,trader,trader_management,
//                     timer,exchange_manager}.h, cycamore/src/*.{h,cc}
//   Upstream commits: d4faab7ce0566ccb8febfcf50915cdeedee59db0 (cyclus),
//                     fee8c80190e0b91dafccae6b1a3129dc544441e8 (cycamore)
//   Upstream licence: BSD-3-Clause
//   Copyright (c) 2010-2016, University of Wisconsin Computational Nuclear
//   Engineering Research Group. All rights reserved.
//
//   Independent Rust translation, (C) 2026 Theodore Ong and the outram-park
//   contributors, GPL-3.0-only. Relicensing is ONE-WAY.

//! Fuel-cycle facility agents, and the driver that runs a simulation of them.
//!
//! # The trading protocol, in the order it happens
//!
//! Every time step, [`Simulation::step`] runs the six phases of
//! [`Phase`](crate::sim::Phase). The middle one is the dynamic resource
//! exchange, and it is worth following once end to end because every agent in
//! this module is written against it:
//!
//! 1. **Requests.** Each agent returns [`RequestPortfolio`]s saying what it
//!    wants — a commodity, a quantity, a target composition, and a preference
//!    for each supplier. ([`Facility::material_requests`])
//! 2. **Bids.** Each agent is shown every request, grouped by commodity, and
//!    answers with [`BidPortfolio`]s. A bid names the request it answers and
//!    the resource it would supply, and its portfolio carries the supplier's
//!    capacity constraints. ([`Facility::material_bids`])
//! 3. **Solve.** The portfolios are translated into an
//!    [`ExchangeGraph`](crate::exchange::graph::ExchangeGraph) and matched by
//!    the [`GreedySolver`], which respects every constraint and prefers
//!    higher-preference arcs.
//! 4. **Respond.** Each winning supplier is told how much of what it must
//!    produce, and hands over real resources.
//!    ([`Facility::respond_to_trades`])
//! 5. **Accept.** Each requester receives them. ([`Facility::accept_trades`])
//!
//! Nothing moves outside that protocol. An agent cannot push material at
//! another agent, and cannot reach into the simulation — it is handed
//! `&Context` for the duration of a call and returns what it wants, which the
//! driver applies. See [`context`](crate::context) for why.
//!
//! # A trait for the contract, an enum for the dispatch
//!
//! [`Facility`] is a trait, so the compiler checks that every archetype
//! implements the whole protocol. It is **not** used for dispatch — the
//! workspace forbids trait objects. [`AgentKind`] is an enum over the concrete
//! archetypes and every call site matches on it.
//!
//! The payoff is not just rule compliance. Upstream resolves archetypes at run
//! time by loading shared libraries (`dynamic_module.cc`), so a typo in an
//! input deck's `spec` string is a run-time failure and adding a new
//! interface method silently breaks any archetype that does not override it.
//! Here, adding a variant to [`AgentKind`] makes the compiler point at every
//! `match` that must handle it.
//!
//! # What is implemented
//!
//! | Archetype | Status |
//! |---|---|
//! | [`Source`] | implemented; packaged bids and trades (gh:#2017) in the 19-case differential `verification_and_validation/cycamore_differential/packaging.md` |
//! | [`Sink`] | implemented |
//! | [`Reactor`] | implemented; differential vs CYCLUS/CYCAMORE at the pins in `tests/cycamore_differential_reactor.rs` (gh:#2006) |
//! | [`Separations`] | implemented; differential against the pinned CYCAMORE build in `tests/cycamore_differential_separations.rs` (gh:#2009) |
//! | [`Enrichment`] | implemented; 16-case differential against the pinned build, `verification_and_validation/cycamore_differential/enrichment.md` (gh:#2007) |
//! | [`Storage`] | implemented (gh:#2005); 18-case differential, `verification_and_validation/cycamore_differential/storage.md`; ~~random buy-policy distributions refused~~ random buy-policy distributions ported 2026-12-01 (gh:#2016), 18-case differential `storage_random.md` |
//! | [`Mixer`] | implemented (gh:#2010); 10-case differential, `mixer.md` beside it |
//! | [`Conversion`] | implemented (gh:#2011); 9-case differential, `conversion.md` beside it |
//! | [`FuelFab`] | implemented; differential vs CYCAMORE `fee8c80`: `verification_and_validation/cycamore_differential/fuelfab.md` (gh:#2008) |
//! | [`DeployInst`], [`ManagerInst`], [`GrowthRegion`] | implemented as [`Hierarchy`] behaviour (not `AgentKind` variants), with the build/decommission kernel they need; differentials vs CYCLUS/CYCAMORE at the pins in `tests/cycamore_differential_{deployinst,managerinst,growthregion}.rs` (gh:#2012) |
//!
//! The unported archetypes are absent rather than stubbed: a stub that
//! silently trades nothing is worse than a missing variant, because a
//! simulation built on it runs and produces a plausible, wrong answer.
//!
//! # ~~Not ported:~~ Trade packaging
//!
//! ~~Recent upstream splits a trade into `Package`-sized units … Agents here
//! trade the matched quantity in one piece.~~ **CORRECTED 2026-12-01
//! (gh:#2017):** packaging is ported ([`package`](crate::package)): `Source`
//! and the sell policy (`Storage`) bid and ship in packages limited by a
//! transport unit, and `Sink`/`Reactor` honour `keep_packaging`. A supplier
//! may therefore answer only a prefix of its orders, and an empty response
//! is delivered but not recorded, as upstream's trade executor does.
//! Differential: `verification_and_validation/cycamore_differential/packaging.md`.
//! The random package strategies wait on the RNG (gh:#2016).

use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::agent::{AgentId, AgentInfo, AgentRole, Lifetime};
use crate::composition::AtomicMasses;
use crate::context::Context;
use crate::error::{CyclusError, Result};
use crate::exchange::{
    BidId, BidPortfolio, ExchangeContext, GreedySolver, Request, RequestId, RequestPortfolio,
    Trade,
};
use crate::resource::Resource;
use crate::sim::Phase;
use crate::toolkit::building_manager::{make_build_decision, BuildColumn};
use crate::toolkit::commodity::{Commodity, CommodityProducer};

pub mod conversion;
pub mod deploy_inst;
pub mod enrichment;
pub mod growth_region;
pub mod hierarchy;
pub mod manager_inst;
pub mod mixer;
pub mod prototype;
pub mod reactor;
pub mod separations;
pub mod sink;
pub mod source;
pub mod storage;
pub mod fuel_fab;

pub use conversion::Conversion;
pub use deploy_inst::DeployInst;
pub use enrichment::Enrichment;
pub use growth_region::GrowthRegion;
pub use hierarchy::Hierarchy;
pub use manager_inst::ManagerInst;
pub use mixer::{Mixer, MixerStream};
pub use prototype::{Prototype, Prototypes};
pub use reactor::Reactor;
pub use sink::Sink;
pub use source::Source;
pub use fuel_fab::FuelFab;
pub use separations::Separations;
pub use storage::Storage;

/// One requester's arc preferences, as upstream's `PrefMap<T>::type`: for
/// each of its requests, every bid answering it with the preference its arc
/// will carry.
///
/// Upstream keys the inner map on `Bid*`, so it iterates in heap-address
/// order; here the bids are listed in creation order (bid portfolio, then bid
/// index), which is the order upstream's allocator usually, but not
/// necessarily, produces. Only an adjustment that depends on that order for
/// equal keys can tell the two apart (see
/// [`Enrichment`]'s preference ordering).
pub type PrefMap = BTreeMap<RequestId, Vec<(BidId, f64)>>;

/// Every request in a time step, grouped by the commodity it asks for.
///
/// Upstream `cyclus::CommodMap<Material>::type`, which is
/// `std::map<std::string, std::vector<Request<Material>*>>`. Bidders are shown
/// this and answer the requests they can serve.
///
/// A `BTreeMap` rather than a hash map, so bidders see commodities in the same
/// order on every run and every platform — the same reproducibility argument
/// as [`CompMap`](crate::comp_math::CompMap).
pub type CommodRequests = BTreeMap<String, Vec<(RequestId, Request)>>;

/// One order a supplier has won and must now fill.
///
/// Upstream passes `std::vector<Trade<Material>>` and expects the supplier to
/// push `(trade, material)` pairs into an out-parameter. Returning the
/// resources is clearer and makes the "responded to the wrong trade" mistake
/// impossible, so [`Facility::respond_to_trades`] returns them in the same
/// order it was given the orders.
#[derive(Debug, Clone, PartialEq)]
pub struct Order {
    /// The matched trade: which request, which bid, how much.
    pub trade: Trade,
    /// The commodity being supplied, for an agent that sells more than one.
    pub commodity: String,
    /// The composition the requester asked for, so a supplier that offers
    /// "whatever is requested" knows what to make.
    pub target: Resource,
}

/// One delivery a requester has received.
#[derive(Debug, Clone, PartialEq)]
pub struct Delivery {
    /// The trade this fills.
    pub trade: Trade,
    /// The commodity delivered.
    pub commodity: String,
    /// The resource itself.
    pub resource: Resource,
}

/// The contract every facility archetype satisfies.
///
/// A compiler-enforced interface, **not** a dispatch mechanism — see the
/// module documentation. Every method has a default that does nothing, so an
/// archetype implements only the phases it participates in; a pure consumer
/// never writes a `material_bids`, and a pure producer never writes a
/// `material_requests`.
///
/// Every method is handed the context rather than holding one. An agent
/// therefore cannot reshape the simulation from inside a phase — it returns
/// what it wants and the driver applies it. The phases that may draw random
/// numbers (`tick`, `material_requests`, `material_bids`,
/// `respond_to_trades`, `accept_trades`) take `&mut Context`, because the
/// one random stream is owned state there (gh:#2016; `context` module docs).
pub trait Facility {
    /// Update internal state at the start of a time step, before any trading.
    /// Upstream `Facility::Tick`.
    ///
    /// # Errors
    ///
    /// Archetype-specific; a misconfigured facility reports it here.
    fn tick(&mut self, _ctx: &mut Context) -> Result<()> {
        Ok(())
    }

    /// Process whatever was received, after trading. Upstream
    /// `Facility::Tock`.
    ///
    /// # Errors
    ///
    /// Archetype-specific.
    fn tock(&mut self, _ctx: &Context) -> Result<()> {
        Ok(())
    }

    /// Say what this agent wants this step. Upstream
    /// `Trader::GetMatlRequests`.
    ///
    /// # Errors
    ///
    /// Archetype-specific.
    fn material_requests(&mut self, _ctx: &mut Context, _me: AgentId) -> Result<Vec<RequestPortfolio>> {
        Ok(Vec::new())
    }

    /// Answer the requests this agent can serve. Upstream
    /// `Trader::GetMatlBids`.
    ///
    /// `commod_requests` holds every request in the step, grouped by
    /// commodity. An agent should ignore commodities it does not supply.
    ///
    /// # Errors
    ///
    /// Archetype-specific.
    fn material_bids(
        &mut self,
        _ctx: &mut Context,
        _me: AgentId,
        _commod_requests: &CommodRequests,
    ) -> Result<Vec<BidPortfolio>> {
        Ok(Vec::new())
    }

    /// Produce the resources for the orders this agent won. Upstream
    /// `Trader::GetMatlTrades`.
    ///
    /// Must return exactly one resource per order, in the same order.
    ///
    /// # Errors
    ///
    /// Archetype-specific — typically an inventory that cannot cover a matched
    /// order, which indicates a constraint the agent failed to declare.
    fn respond_to_trades(
        &mut self,
        _ctx: &mut Context,
        _orders: &[Order],
        _masses: &AtomicMasses,
    ) -> Result<Vec<Resource>> {
        Ok(Vec::new())
    }

    /// Rewrite the preferences of the arcs leading to this agent's own
    /// requests, after every bid is in. Upstream `Trader::AdjustMatlPrefs`,
    /// called by `ResourceExchange::AdjustAll`.
    ///
    /// The default leaves them alone. Upstream also offers each requester's
    /// institution and region the same map; neither the base `Region` /
    /// `Institution` nor any CYCAMORE archetype at `fee8c80` changes it, so
    /// [`AgentKind::Inert`] parents are not called.
    ///
    /// # Errors
    ///
    /// Archetype-specific.
    fn adjust_matl_prefs(
        &mut self,
        _ctx: &Context,
        _xctx: &ExchangeContext,
        _prefs: &mut PrefMap,
    ) -> Result<()> {
        Ok(())
    }

    /// Take delivery. Upstream `Trader::AcceptMatlTrades`.
    ///
    /// # Errors
    ///
    /// Archetype-specific — typically a buffer that cannot hold the delivery,
    /// which again means an undeclared constraint.
    fn accept_trades(
        &mut self,
        _ctx: &mut Context,
        _deliveries: Vec<Delivery>,
        _masses: &AtomicMasses,
    ) -> Result<()> {
        Ok(())
    }

    /// Told, right after this agent's request portfolios were added to the
    /// exchange, the index the first of them received; the rest follow
    /// consecutively. Not an upstream method: upstream identifies a request by
    /// its `Request*`, which an agent keeps from `GetMatlRequests` to
    /// `AcceptMatlTrades` (CYCAMORE `Mixer`'s `req_inventories_`); here a
    /// delivery names its request by [`RequestId`], whose portfolio index the
    /// driver assigns. Default: ignore it.
    fn requests_posted(&mut self, _first_portfolio: usize) {}

    /// Whether this agent decommissions **itself** at the end of this step,
    /// whatever its lifetime: an archetype that calls `SchedDecom` on
    /// itself upstream (a retired `Reactor` once empty). The driver
    /// consults it every step.
    ///
    /// ~~Upstream `Facility::CheckDecommissionCondition`.~~ **CORRECTED
    /// 2026-12-01 (gh:#2012):** that is
    /// [`decommission_condition`](Self::decommission_condition), consulted
    /// only once the lifetime is over. Treating it as this method retired
    /// any facility whose condition held at any step (an idle `Separations`
    /// at t=0; an exhausted `Source`, which upstream never retires:
    /// `cycamore_differential` case `d15`).
    fn check_decommission(&self, _ctx: &Context) -> bool {
        false
    }

    /// Whether this facility may be decommissioned now that its lifetime is
    /// over. Upstream `Facility::CheckDecommissionCondition`, default
    /// `true`, consulted by `Institution::Tock` only for a child whose exit
    /// time has been reached; while it is `false` the facility keeps
    /// operating and is asked again next step.
    fn decommission_condition(&self, _ctx: &Context) -> bool {
        true
    }

    /// Told the finite lifetime, in time steps, that the kernel gave this
    /// facility when it was built from a prototype (upstream: `lifetime_` is
    /// an `Agent` member every archetype reads through `exit_time()` and
    /// `retired()`). The default ignores it; an archetype whose behaviour
    /// depends on its own exit time (upstream `Reactor`) keeps it.
    ///
    /// # Errors
    ///
    /// Archetype-specific: a lifetime that conflicts with one the archetype
    /// was already given.
    fn adopt_lifetime(&mut self, _steps: i64) -> Result<()> {
        Ok(())
    }

    /// A one-line human-readable state summary, for diagnostics. Upstream
    /// `Agent::str`.
    fn summary(&self) -> String;
}

/// The concrete archetypes, dispatched by `match` rather than by `dyn`.
///
/// Upstream resolves these at run time from shared libraries; here they are
/// resolved at compile time, so an unknown archetype cannot reach a running
/// simulation.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum AgentKind {
    /// A fixed-throughput material source. See [`Source`].
    Source(Source),
    /// A fixed-throughput material sink. See [`Sink`].
    Sink(Sink),
    /// A storage facility. See [`Storage`].
    Storage(Storage),
    /// A stream mixer. See [`Mixer`].
    Mixer(Mixer),
    /// A conversion facility. See [`Conversion`].
    Conversion(Conversion),
    /// An agent with no behaviour of its own.
    ///
    /// This is what a [`Region`](crate::agent::AgentRole::Region) or
    /// [`Institution`](crate::agent::AgentRole::Institution) is until the
    /// CYCAMORE archetypes that give them behaviour — `GrowthRegion`,
    /// `DeployInst`, `ManagerInst` — are ported. It holds a place in the
    /// hierarchy and does nothing else.
    ///
    /// This is **not** a stub standing in for an unported facility. A
    /// facility that silently trades nothing would make a simulation run and
    /// produce a plausible wrong answer, which is why the unported facility
    /// archetypes are absent rather than inert. Upstream's own base `Region`
    /// and `Institution` genuinely do almost nothing beyond the hierarchy, so
    /// this variant is a faithful translation rather than a placeholder.
    Inert,
    /// A batch-loaded recipe-burnup reactor. See [`Reactor`].
    Reactor(Reactor),
    /// A separations plant. See [`Separations`].
    Separations(Separations),
    /// A uranium enrichment plant. See [`Enrichment`].
    Enrichment(Enrichment),
    /// A fuel fabrication facility. See [`FuelFab`].
    FuelFab(FuelFab),
}

/// Forwards every [`Facility`] method to the active variant.
///
/// This is the whole cost of enum dispatch, and it is paid once here rather
/// than at every call site. Adding a variant makes each of these `match`
/// expressions a compile error until it is handled, which is precisely the
/// property `dyn` cannot give.
impl Facility for AgentKind {
    fn tick(&mut self, ctx: &mut Context) -> Result<()> {
        match self {
            Self::Source(a) => a.tick(ctx),
            Self::Sink(a) => a.tick(ctx),
            Self::Storage(a) => a.tick(ctx),
            Self::Mixer(a) => a.tick(ctx),
            Self::Conversion(a) => a.tick(ctx),
            Self::Inert => Ok(()),
            Self::Reactor(a) => a.tick(ctx),
            Self::Separations(a) => a.tick(ctx),
            Self::Enrichment(a) => a.tick(ctx),
            Self::FuelFab(a) => a.tick(ctx),
        }
    }

    fn tock(&mut self, ctx: &Context) -> Result<()> {
        match self {
            Self::Source(a) => a.tock(ctx),
            Self::Sink(a) => a.tock(ctx),
            Self::Storage(a) => a.tock(ctx),
            Self::Mixer(a) => a.tock(ctx),
            Self::Conversion(a) => a.tock(ctx),
            Self::Inert => Ok(()),
            Self::Reactor(a) => a.tock(ctx),
            Self::Separations(a) => a.tock(ctx),
            Self::Enrichment(a) => a.tock(ctx),
            Self::FuelFab(a) => a.tock(ctx),
        }
    }

    fn material_requests(&mut self, ctx: &mut Context, me: AgentId) -> Result<Vec<RequestPortfolio>> {
        match self {
            Self::Source(a) => a.material_requests(ctx, me),
            Self::Sink(a) => a.material_requests(ctx, me),
            Self::Storage(a) => a.material_requests(ctx, me),
            Self::Mixer(a) => a.material_requests(ctx, me),
            Self::Conversion(a) => a.material_requests(ctx, me),
            Self::Inert => Ok(Vec::new()),
            Self::Reactor(a) => a.material_requests(ctx, me),
            Self::Separations(a) => a.material_requests(ctx, me),
            Self::Enrichment(a) => a.material_requests(ctx, me),
            Self::FuelFab(a) => a.material_requests(ctx, me),
        }
    }

    fn material_bids(
        &mut self,
        ctx: &mut Context,
        me: AgentId,
        commod_requests: &CommodRequests,
    ) -> Result<Vec<BidPortfolio>> {
        match self {
            Self::Source(a) => a.material_bids(ctx, me, commod_requests),
            Self::Sink(a) => a.material_bids(ctx, me, commod_requests),
            Self::Storage(a) => a.material_bids(ctx, me, commod_requests),
            Self::Mixer(a) => a.material_bids(ctx, me, commod_requests),
            Self::Conversion(a) => a.material_bids(ctx, me, commod_requests),
            Self::Inert => Ok(Vec::new()),
            Self::Reactor(a) => a.material_bids(ctx, me, commod_requests),
            Self::Separations(a) => a.material_bids(ctx, me, commod_requests),
            Self::Enrichment(a) => a.material_bids(ctx, me, commod_requests),
            Self::FuelFab(a) => a.material_bids(ctx, me, commod_requests),
        }
    }

    fn respond_to_trades(
        &mut self,
        ctx: &mut Context,
        orders: &[Order],
        masses: &AtomicMasses,
    ) -> Result<Vec<Resource>> {
        match self {
            Self::Source(a) => a.respond_to_trades(ctx, orders, masses),
            Self::Sink(a) => a.respond_to_trades(ctx, orders, masses),
            Self::Storage(a) => a.respond_to_trades(ctx, orders, masses),
            Self::Mixer(a) => a.respond_to_trades(ctx, orders, masses),
            Self::Conversion(a) => a.respond_to_trades(ctx, orders, masses),
            Self::Inert => Ok(Vec::new()),
            Self::Reactor(a) => a.respond_to_trades(ctx, orders, masses),
            Self::Separations(a) => a.respond_to_trades(ctx, orders, masses),
            Self::Enrichment(a) => a.respond_to_trades(ctx, orders, masses),
            Self::FuelFab(a) => a.respond_to_trades(ctx, orders, masses),
        }
    }

    /// Only [`Enrichment`] overrides this upstream (`grep AdjustMatlPrefs
    /// cycamore/src` at `fee8c80`), so every other variant takes the default
    /// through the wildcard arm; a new archetype that does adjust adds its
    /// own arm.
    fn adjust_matl_prefs(
        &mut self,
        ctx: &Context,
        xctx: &ExchangeContext,
        prefs: &mut PrefMap,
    ) -> Result<()> {
        match self {
            Self::Enrichment(a) => a.adjust_matl_prefs(ctx, xctx, prefs),
            _ => Ok(()),
        }
    }

    fn accept_trades(
        &mut self,
        ctx: &mut Context,
        deliveries: Vec<Delivery>,
        masses: &AtomicMasses,
    ) -> Result<()> {
        match self {
            Self::Source(a) => a.accept_trades(ctx, deliveries, masses),
            Self::Sink(a) => a.accept_trades(ctx, deliveries, masses),
            Self::Storage(a) => a.accept_trades(ctx, deliveries, masses),
            Self::Mixer(a) => a.accept_trades(ctx, deliveries, masses),
            Self::Conversion(a) => a.accept_trades(ctx, deliveries, masses),
            Self::Inert => Ok(()),
            Self::Reactor(a) => a.accept_trades(ctx, deliveries, masses),
            Self::Separations(a) => a.accept_trades(ctx, deliveries, masses),
            Self::Enrichment(a) => a.accept_trades(ctx, deliveries, masses),
            Self::FuelFab(a) => a.accept_trades(ctx, deliveries, masses),
        }
    }

    fn adopt_lifetime(&mut self, steps: i64) -> Result<()> {
        match self {
            Self::Reactor(a) => a.adopt_lifetime(steps),
            // Every other archetype ignores it (the trait default).
            _ => Ok(()),
        }
    }

    fn requests_posted(&mut self, first_portfolio: usize) {
        match self {
            Self::Mixer(a) => a.requests_posted(first_portfolio),
            // Every other archetype ignores it (the trait default).
            _ => {}
        }
    }

    fn check_decommission(&self, ctx: &Context) -> bool {
        match self {
            Self::Source(a) => a.check_decommission(ctx),
            Self::Sink(a) => a.check_decommission(ctx),
            Self::Storage(a) => a.check_decommission(ctx),
            Self::Mixer(a) => a.check_decommission(ctx),
            Self::Conversion(a) => a.check_decommission(ctx),
            Self::Inert => false,
            Self::Reactor(a) => a.check_decommission(ctx),
            Self::Separations(a) => a.check_decommission(ctx),
            Self::Enrichment(a) => a.check_decommission(ctx),
            Self::FuelFab(a) => a.check_decommission(ctx),
        }
    }

    /// Upstream `CheckDecommissionCondition` per archetype. The wildcard is
    /// deliberate (gh:#2012): upstream's default is `true`, so a facility
    /// archetype that does not override it needs no arm here, and adding a
    /// facility variant does not touch this `match`. An archetype that does
    /// override it upstream adds its arm.
    fn decommission_condition(&self, ctx: &Context) -> bool {
        match self {
            // Upstream Separations: idle (empty feed and leftover buffers).
            Self::Separations(a) => a.decommission_condition(),
            // Upstream Reactor: core and spent inventories empty
            // (`reactor.cc` `CheckDecommissionCondition`). Consulted when the
            // reactor's lifetime came from the kernel (a prototype built by
            // an institution, `adopt_lifetime`).
            Self::Reactor(a) => a.decommission_condition(),
            _ => {
                let _ = ctx;
                true
            }
        }
    }

    fn summary(&self) -> String {
        match self {
            Self::Source(a) => a.summary(),
            Self::Sink(a) => a.summary(),
            Self::Storage(a) => a.summary(),
            Self::Mixer(a) => a.summary(),
            Self::Conversion(a) => a.summary(),
            Self::Inert => String::from("inert hierarchy agent"),
            Self::Reactor(a) => a.summary(),
            Self::Separations(a) => a.summary(),
            Self::Enrichment(a) => a.summary(),
            Self::FuelFab(a) => a.summary(),
        }
    }
}

impl AgentKind {
    /// What this facility produces, if it is an upstream
    /// `toolkit::CommodityProducer` (upstream's
    /// `dynamic_cast<CommodityProducer*>`), for `DeployInst`, `ManagerInst`
    /// and `GrowthRegion` (gh:#2012).
    ///
    /// The wildcard is deliberate: most archetypes are not producers, and a
    /// new facility variant needs no arm unless it is one upstream (CYCAMORE
    /// `Reactor`, for `power`, would add its arm here when it is built by a
    /// `GrowthRegion`).
    #[must_use]
    pub fn commodity_producer(&self) -> Option<CommodityProducer> {
        match self {
            Self::Source(s) => Some(s.commodity_producer()),
            _ => None,
        }
    }
}

/// One cleared trade with its endpoints resolved: one row of upstream's
/// `Transactions` table joined to its `Resources` row, minus the ids.
///
/// `amt` is the quantity of the resource the supplier actually handed over
/// (upstream records `Resources.Quantity`, not the matched trade amount), and
/// `resource` is that resource, so a differential can compare composition as
/// well as mass.
#[derive(Debug, Clone, PartialEq)]
pub struct Transaction {
    /// The time step it cleared on.
    pub time: i64,
    /// The supplier.
    pub sender: AgentId,
    /// The requester.
    pub receiver: AgentId,
    /// The commodity traded (upstream `Transactions.Commodity`).
    pub commodity: String,
    /// The mass moved, in kilograms: the delivered resource's quantity.
    pub amt: f64,
    /// The resource delivered, as the supplier produced it.
    pub resource: Resource,
}

/// A complete simulation: the agent arena, the context, and the phase loop.
///
/// Upstream splits this between `Context` (which owns the agents) and `Timer`
/// (which drives them). Here [`Context`] holds the simulation-global services
/// and `Simulation` holds the agents, so an agent can be handed `&Context`
/// without the aliasing that a `Context` owning it would create.
#[derive(Debug, Clone, PartialEq)]
pub struct Simulation {
    ctx: Context,
    infos: Vec<AgentInfo>,
    agents: Vec<AgentKind>,
    masses: AtomicMasses,
    trade_log: Vec<(i64, Trade)>,
    transactions: Vec<Transaction>,
    /// Buildable facility prototypes (upstream `Context::protos_`).
    protos: Prototypes,
    /// Behaviour of the hierarchy agents that have any, by id.
    hierarchy: BTreeMap<AgentId, Hierarchy>,
    /// Whether the start-of-simulation `EnterNotify` pass has run.
    entered: bool,
}

impl Simulation {
    /// Creates a simulation over `ctx`, converting compositions with `masses`.
    #[must_use]
    pub fn new(ctx: Context, masses: AtomicMasses) -> Self {
        Self {
            ctx,
            infos: Vec::new(),
            agents: Vec::new(),
            masses: masses.clone(),
            trade_log: Vec::new(),
            transactions: Vec::new(),
            protos: Prototypes::new(),
            hierarchy: BTreeMap::new(),
            entered: false,
        }
    }

    /// Registers a buildable facility prototype under `name`. Upstream
    /// `Context::AddPrototype`, for a `<facility>` of the input deck.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Key`] if `name` is already registered.
    pub fn add_prototype(
        &mut self,
        name: &str,
        spec: &str,
        lifetime: Lifetime,
        kind: AgentKind,
    ) -> Result<()> {
        self.protos.add(name, Prototype::new(name, spec, lifetime, kind))
    }

    /// The prototype registry.
    #[must_use]
    pub fn prototypes(&self) -> &Prototypes {
        &self.protos
    }

    /// Builds a facility from the prototype registered under `key`, under
    /// institution `parent`, at the current step. Upstream
    /// `CreateAgent` + `Agent::Build(parent)` + `parent->BuildNotify(agent)`
    /// (`XMLFileLoader::BuildAgent` for an initial facility, `Timer::DoBuild`
    /// for a scheduled one).
    ///
    /// # Errors
    ///
    /// [`CyclusError::Key`] for an unknown prototype (upstream `Invalid
    /// prototype name`); the hierarchy errors of [`add_agent`](Self::add_agent).
    pub fn build_prototype(&mut self, key: &str, parent: AgentId) -> Result<AgentId> {
        let proto = match self.protos.get(key) {
            Ok(p) => p.clone(),
            Err(e) => return Err(e),
        };
        let is_producer = proto.kind.commodity_producer().is_some();
        let id = match self.add_agent(
            AgentRole::Facility,
            &proto.name,
            &proto.spec,
            Some(parent),
            proto.kind,
        ) {
            Ok(id) => id,
            Err(e) => return Err(e),
        };
        self.infos[id.index()].lifetime = proto.lifetime;
        if let Lifetime::Steps(n) = proto.lifetime {
            match self.agents[id.index()].adopt_lifetime(n) {
                Ok(()) => {}
                Err(e) => return Err(e),
            }
        }
        if let Some(h) = self.hierarchy.get_mut(&parent) {
            h.build_notify(id, is_producer);
        }
        Ok(id)
    }

    /// Adds a region or institution with behaviour, and runs its `Build`
    /// hook (a [`DeployInst`] schedules its deployments here, as upstream
    /// does while the deck loads). Its slot in the agent arena is
    /// [`AgentKind::Inert`]: it never trades.
    ///
    /// # Errors
    ///
    /// The hierarchy errors of [`add_agent`](Self::add_agent), and whatever
    /// the `Build` hook reports (see [`DeployInst::build`]).
    pub fn add_hierarchy_agent(
        &mut self,
        prototype: &str,
        spec: &str,
        parent: Option<AgentId>,
        behaviour: Hierarchy,
    ) -> Result<AgentId> {
        let id = match self.add_agent(behaviour.role(), prototype, spec, parent, AgentKind::Inert) {
            Ok(id) => id,
            Err(e) => return Err(e),
        };
        if let Hierarchy::DeployInst(d) = &behaviour {
            match d.build(id, &mut self.ctx, &mut self.protos) {
                Ok(()) => {}
                Err(e) => return Err(e),
            }
        }
        self.hierarchy.insert(id, behaviour);
        Ok(id)
    }

    /// The behaviour of hierarchy agent `id`, if it has any.
    #[must_use]
    pub fn hierarchy(&self, id: AgentId) -> Option<&Hierarchy> {
        self.hierarchy.get(&id)
    }

    /// Adds an agent and returns its handle.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if `parent` does not exist, or if the hierarchy
    /// nesting is wrong — a facility must sit under an institution, an
    /// institution under a region, and a region at the root. Upstream accepts
    /// any parent, so a malformed deck yields a quietly wrong hierarchy.
    pub fn add_agent(
        &mut self,
        role: AgentRole,
        prototype: &str,
        spec: &str,
        parent: Option<AgentId>,
        agent: AgentKind,
    ) -> Result<AgentId> {
        let parent_role = match parent {
            None => None,
            Some(p) => Some(
                self.infos
                    .get(p.index())
                    .ok_or(CyclusError::Value("parent agent does not exist"))?
                    .role,
            ),
        };
        if !role.may_sit_under(parent_role) {
            return Err(CyclusError::Value(
                "agent hierarchy must be Region > Institution > Facility",
            ));
        }

        let id = AgentId(self.infos.len());
        let mut info = AgentInfo::new(id, role, prototype, spec, self.ctx.time());
        if let Some(p) = parent {
            info.parent = Some(p);
            self.infos[p.index()].children.push(id);
        }
        self.infos.push(info);
        self.agents.push(agent);
        Ok(id)
    }

    /// The simulation context.
    #[must_use]
    pub fn context(&self) -> &Context {
        &self.ctx
    }

    /// The bookkeeping for `id`.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Key`] if no such agent exists.
    pub fn info(&self, id: AgentId) -> Result<&AgentInfo> {
        self.infos
            .get(id.index())
            .ok_or(CyclusError::Key("no agent with that id"))
    }

    /// The archetype state for `id`.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Key`] if no such agent exists.
    pub fn agent(&self, id: AgentId) -> Result<&AgentKind> {
        self.agents
            .get(id.index())
            .ok_or(CyclusError::Key("no agent with that id"))
    }

    /// Every trade that has cleared, with the time step it cleared on.
    ///
    /// This is the translation of upstream's `Transactions` output table, kept
    /// in memory because this kernel has no database. It is what a test or a
    /// downstream analysis reads.
    #[must_use]
    pub fn trade_log(&self) -> &[(i64, Trade)] {
        &self.trade_log
    }

    /// Every cleared trade with sender and receiver resolved, in the order the
    /// exchange returned them: upstream's `Transactions` table.
    #[must_use]
    pub fn transactions(&self) -> &[Transaction] {
        &self.transactions
    }

    /// The handles of every agent that trades this step.
    ///
    /// **Only facilities trade.** Upstream, `Trader` is implemented by
    /// `Facility` alone — a `Region` or `Institution` decides what gets
    /// built, never what gets bought and sold. Filtering here rather than
    /// relying on the hierarchy agents to return empty portfolios is what
    /// makes that structural: an institution cannot accidentally enter the
    /// market, whatever archetype it is given.
    #[must_use]
    pub fn trading_agents(&self) -> Vec<AgentId> {
        let now = self.ctx.time();
        self.infos
            .iter()
            .filter(|i| i.alive(now) && i.role == AgentRole::Facility)
            .map(|i| i.id)
            .collect()
    }

    /// The handles of every agent alive at the current time step.
    #[must_use]
    pub fn live_agents(&self) -> Vec<AgentId> {
        let now = self.ctx.time();
        self.infos
            .iter()
            .filter(|i| i.alive(now))
            .map(|i| i.id)
            .collect()
    }

    /// Runs the simulation to completion. Upstream `Timer::RunSim`.
    ///
    /// # Errors
    ///
    /// Whatever any phase reports.
    pub fn run(&mut self) -> Result<()> {
        while self.ctx.timer().running() {
            self.step()?;
            self.ctx.timer_mut().advance();
        }
        Ok(())
    }

    /// Runs one time step, all six phases in order.
    ///
    /// Does **not** advance the clock — [`run`](Self::run) does that, so a
    /// caller driving the loop itself can inspect state between the step and
    /// the tick over.
    ///
    /// # Errors
    ///
    /// Whatever any phase reports.
    pub fn step(&mut self) -> Result<()> {
        if !self.entered {
            match self.enter_all() {
                Ok(()) => {}
                Err(e) => return Err(e),
            }
        }
        for phase in Phase::ORDER {
            match phase {
                Phase::Build => match self.do_build() {
                    Ok(()) => {}
                    Err(e) => return Err(e),
                },
                Phase::Tick => self.do_tick()?,
                Phase::Exchange => self.do_exchange()?,
                Phase::Tock => self.do_tock()?,
                Phase::Decision => self.do_decision(),
                Phase::Decommission => self.do_decommission(),
            }
        }
        Ok(())
    }

    /// The start-of-simulation `EnterNotify` pass of the hierarchy agents.
    ///
    /// Upstream loads the deck once and then re-creates every agent from the
    /// database (`SimInit::Init`), calling `EnterNotify` on each, in id order,
    /// only after the whole hierarchy is connected. Registries are not
    /// state, so what was registered while the deck loaded is dropped first
    /// ([`Hierarchy::reset_registrations`]). Then a `ManagerInst` registers
    /// its producing children and buildable prototypes, and a `GrowthRegion`
    /// its manager and builder institutions. A `DeployInst` registers
    /// nothing: its initial facilities are not counted as supply upstream
    /// (`cycamore_differential` case `m09`).
    fn enter_all(&mut self) -> Result<()> {
        self.entered = true;
        let ids: Vec<AgentId> = self.hierarchy.keys().copied().collect();
        for h in self.hierarchy.values_mut() {
            h.reset_registrations();
        }
        for id in ids {
            let children: Vec<AgentId> = self.infos[id.index()].children.clone();
            let child_info: Vec<(AgentId, Option<CommodityProducer>)> = children
                .iter()
                .map(|c| (*c, self.agents[c.index()].commodity_producer()))
                .collect();
            let flags: Vec<(AgentId, bool, bool)> = children
                .iter()
                .map(|c| match self.hierarchy.get(c) {
                    Some(h) => (*c, h.producer_manager().is_some(), h.builder().is_some()),
                    None => (*c, false, false),
                })
                .collect();
            let protos = &self.protos;
            match self.hierarchy.get_mut(&id) {
                Some(Hierarchy::ManagerInst(m)) => match m.enter(&child_info, protos) {
                    Ok(()) => {}
                    Err(e) => return Err(e),
                },
                Some(Hierarchy::GrowthRegion(g)) => {
                    for (c, is_manager, is_builder) in flags {
                        g.register(c, is_manager, is_builder);
                    }
                }
                Some(Hierarchy::DeployInst(d)) => match d.validate() {
                    Ok(()) => {}
                    Err(e) => return Err(e),
                },
                None => {}
            }
        }
        Ok(())
    }

    /// Upstream `Timer::DoBuild`: every build scheduled for this step, in
    /// the order it was scheduled, built from its prototype under its
    /// parent, which is then notified.
    ///
    /// ~~Scheduled builds are drained so they do not fire twice. Actually
    /// constructing the agent needs a prototype registry, which this crate
    /// does not have ...~~ **CORRECTED 2026-12-01 (gh:#2012):** there is a
    /// prototype registry now ([`add_prototype`](Self::add_prototype)), and
    /// scheduled builds are built.
    ///
    /// # Errors
    ///
    /// An unknown prototype (upstream `Invalid prototype name`, thrown at the
    /// step the build comes due: `cycamore_differential` case `d14`).
    fn do_build(&mut self) -> Result<()> {
        let t = self.ctx.time();
        for b in self.ctx.take_builds_due(t) {
            match self.build_prototype(&b.prototype, b.parent) {
                Ok(_) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// Upstream `Timer::DoTick`, including a `GrowthRegion`'s Tick.
    fn do_tick(&mut self) -> Result<()> {
        for id in self.live_agents() {
            self.agents[id.index()].tick(&mut self.ctx)?;
            if let Some(Hierarchy::GrowthRegion(_)) = self.hierarchy.get(&id) {
                match self.growth_tick(id) {
                    Ok(()) => {}
                    Err(e) => return Err(e),
                }
            }
        }
        Ok(())
    }

    /// The capacity for `commodity` of the producers `manager` has
    /// registered. Upstream `CommodityProducerManager::TotalCapacity`
    /// (summed in registration order; upstream's is heap-address order).
    fn total_capacity(&self, manager: AgentId, commodity: &Commodity) -> f64 {
        let mut total = 0.0;
        if let Some(m) = self.hierarchy.get(&manager).and_then(Hierarchy::producer_manager) {
            for p in m.producers() {
                if let Some(cp) = self.agents[p.index()].commodity_producer() {
                    if cp.produces(commodity) {
                        total += cp.capacity(commodity);
                    }
                }
            }
        }
        total
    }

    /// Upstream `GrowthRegion::Tick` and `OrderBuilds`: for each commodity
    /// (name order), demand minus supply; if positive, the cheapest builds
    /// covering it are scheduled for the next step.
    fn growth_tick(&mut self, region: AgentId) -> Result<()> {
        let g = match self.hierarchy.get(&region) {
            Some(Hierarchy::GrowthRegion(g)) => g.clone(),
            _ => return Ok(()),
        };
        let time = self.ctx.time();
        for commod in g.demands().keys() {
            let c = Commodity::new(commod);
            let demand = match g.demand(commod, time) {
                Some(d) => d,
                None => continue,
            };
            let mut supply = 0.0;
            for m in g.managers() {
                supply += self.total_capacity(*m, &c);
            }
            let unmet = demand - supply;
            if unmet > 0.0 {
                let mut columns: Vec<BuildColumn> = Vec::new();
                let mut targets: Vec<(AgentId, String)> = Vec::new();
                for b in g.builders() {
                    if let Some(builder) = self.hierarchy.get(b).and_then(Hierarchy::builder) {
                        for p in builder.producers() {
                            if p.producer.produces(&c) {
                                columns.push(BuildColumn {
                                    cost: p.producer.cost(&c),
                                    capacity: p.producer.capacity(&c),
                                });
                                targets.push((*b, p.prototype.clone()));
                            }
                        }
                    }
                }
                let orders = match make_build_decision(&columns, unmet) {
                    Ok(o) => o,
                    Err(e) => return Err(e),
                };
                for o in orders {
                    let (builder, proto) = &targets[o.column];
                    for _ in 0..o.number {
                        match self.ctx.sched_build(*builder, proto, -1) {
                            Ok(()) => {}
                            Err(e) => return Err(e),
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Upstream `Timer::DoTock`, then `Institution::Tock` for every live
    /// institution: a child whose exit time has been reached is scheduled
    /// for decommissioning this step if its
    /// [`decommission_condition`](Facility::decommission_condition) holds.
    fn do_tock(&mut self) -> Result<()> {
        let now = self.ctx.time();
        for id in self.live_agents() {
            self.agents[id.index()].tock(&self.ctx)?;
        }
        for id in self.live_agents() {
            if self.infos[id.index()].role != AgentRole::Institution {
                continue;
            }
            let children = self.infos[id.index()].children.clone();
            for c in children {
                let info = &self.infos[c.index()];
                if !info.alive(now) {
                    continue;
                }
                let expired = match info.exit_time() {
                    Some(x) => now >= x,
                    None => false,
                };
                if expired && self.agents[c.index()].decommission_condition(&self.ctx) {
                    self.ctx.sched_decom(c, now);
                }
            }
        }
        Ok(())
    }

    /// Upstream `Timer::DoDecision`: a facility that decommissions itself
    /// ([`Facility::check_decommission`]) is scheduled for this step.
    ///
    /// ~~... plus its retirement sweep~~ **CORRECTED 2026-12-01
    /// (gh:#2012):** retirement at the end of a lifetime is
    /// `Institution::Tock`'s, in [`do_tock`](Self::do_tock), gated by the
    /// facility's decommission condition.
    fn do_decision(&mut self) {
        let now = self.ctx.time();
        let mut to_decom = Vec::new();
        for id in self.live_agents() {
            if self.agents[id.index()].check_decommission(&self.ctx) {
                to_decom.push(id);
            }
        }
        for id in to_decom {
            self.ctx.sched_decom(id, now);
        }
    }

    /// Upstream `Timer::DoDecom`: the parent is notified
    /// (`DecomNotify`), the agent leaves its parent's children and the
    /// simulation, and its exit step is recorded.
    fn do_decommission(&mut self) {
        let t = self.ctx.time();
        for d in self.ctx.take_decoms_due(t) {
            let parent = match self.infos.get(d.agent.index()) {
                Some(info) if !info.decommissioned => info.parent,
                _ => continue,
            };
            if let Some(p) = parent {
                if let Some(h) = self.hierarchy.get_mut(&p) {
                    h.decom_notify(d.agent);
                }
                self.infos[p.index()].children.retain(|c| *c != d.agent);
            }
            let info = &mut self.infos[d.agent.index()];
            info.decommissioned = true;
            info.decommission_time = Some(t);
        }
    }

    /// The dynamic resource exchange. Upstream `Timer::DoResEx` and
    /// `ExchangeManager<T>::Execute`.
    ///
    /// The five steps are the ones in this module's documentation: gather
    /// requests, gather bids, solve, respond, accept.
    fn do_exchange(&mut self) -> Result<()> {
        let live = self.trading_agents();
        // The agents get the driver's own context, never a copy: a copy
        // would fork the random stream (`context` module docs).
        let mut xctx = ExchangeContext::new();

        // 1. Requests.
        let mut commod_requests: CommodRequests = BTreeMap::new();
        for id in &live {
            let first = xctx.request_portfolios().len();
            self.agents[id.index()].requests_posted(first);
            for portfolio in self.agents[id.index()].material_requests(&mut self.ctx, *id)? {
                let pidx = xctx.add_request_portfolio(portfolio);
                let reqs = xctx.request_portfolios()[pidx].requests().to_vec();
                for (ridx, r) in reqs.into_iter().enumerate() {
                    let rid = RequestId {
                        portfolio: pidx,
                        index: ridx,
                    };
                    commod_requests
                        .entry(r.commodity().to_string())
                        .or_default()
                        .push((rid, r));
                }
            }
        }
        if commod_requests.is_empty() {
            return Ok(());
        }

        // 2. Bids.
        for id in &live {
            for portfolio in self.agents[id.index()].material_bids(&mut self.ctx, *id, &commod_requests)? {
                xctx.add_bid_portfolio(portfolio);
            }
        }

        // 2b. Preference adjustment: upstream ResourceExchange::AdjustAll.
        // Each requester sees the arcs to its own requests and may rewrite
        // them; the rewritten values override the bid/request preference at
        // translation.
        let mut by_requester: BTreeMap<usize, PrefMap> = BTreeMap::new();
        for (q, bp) in xctx.bid_portfolios().iter().enumerate() {
            for (j, b) in bp.bids().iter().enumerate() {
                let requester = match xctx.request(b.request()) {
                    Ok(r) => r.requester(),
                    Err(e) => return Err(e),
                };
                let pref = match xctx.arc_preference(b) {
                    Ok(p) => p,
                    Err(e) => return Err(e),
                };
                by_requester
                    .entry(requester.index())
                    .or_default()
                    .entry(b.request())
                    .or_default()
                    .push((BidId { portfolio: q, index: j }, pref));
            }
        }
        for (requester, mut prefs) in by_requester {
            match self.agents[requester].adjust_matl_prefs(&self.ctx, &xctx, &mut prefs) {
                Ok(()) => {}
                Err(e) => return Err(e),
            }
            for entries in prefs.into_values() {
                for (bid, pref) in entries {
                    xctx.set_adjusted_preference(bid, pref);
                }
            }
        }

        // 3. Solve.
        let mut translation = xctx.translate()?;
        // Upstream's solver reads the global eps() (`<tolerance_generic>`).
        let mut solver = GreedySolver::new().with_eps(self.ctx.sim_info().eps);
        solver.solve(&mut translation.graph)?;
        let trades = translation.back_translate()?;
        if trades.is_empty() {
            return Ok(());
        }

        // 4. Respond: group the winning orders by supplier.
        let mut by_supplier: BTreeMap<usize, Vec<Order>> = BTreeMap::new();
        for t in &trades {
            let bid = xctx.bid(t.bid)?;
            let req = xctx.request(t.request)?;
            by_supplier
                .entry(bid.bidder().index())
                .or_default()
                .push(Order {
                    trade: *t,
                    commodity: req.commodity().to_string(),
                    target: req.target().clone(),
                });
        }

        let mut deliveries: BTreeMap<usize, Vec<Delivery>> = BTreeMap::new();
        let t = self.ctx.time();
        let mut records: Vec<Transaction> = Vec::with_capacity(trades.len());
        for (supplier, orders) in &by_supplier {
            let produced =
                self.agents[*supplier].respond_to_trades(&mut self.ctx, orders, &self.masses)?;
            // ~~Exactly one resource per order.~~ CORRECTED 2026-12-01
            // (gh:#2017): upstream `GetMatlTrades` may answer only a prefix of
            // its trades (a transport unit's `MaxShippablePackages`); the
            // unanswered trades move nothing and record nothing.
            if produced.len() > orders.len() {
                return Err(CyclusError::State(
                    "a supplier returned more resources than it had orders",
                ));
            }
            for (order, resource) in orders.iter().zip(produced) {
                let req = xctx.request(order.trade.request)?;
                // Upstream `RecordTrades` writes a `Transactions` row only
                // for `quantity() > eps_rsrc()`; an empty response (a trade
                // that could not be packaged) is delivered but not recorded.
                // eps_rsrc() is `<tolerance_resource>` (tiny_trades deck).
                if resource.quantity() > self.ctx.sim_info().eps_rsrc {
                    records.push(Transaction {
                        time: t,
                        sender: AgentId(*supplier),
                        receiver: req.requester(),
                        commodity: order.commodity.clone(),
                        amt: resource.quantity(),
                        resource: resource.clone(),
                    });
                }
                deliveries
                    .entry(req.requester().index())
                    .or_default()
                    .push(Delivery {
                        trade: order.trade,
                        commodity: order.commodity.clone(),
                        resource,
                    });
            }
        }

        // 5. Accept.
        for (requester, got) in deliveries {
            self.agents[requester].accept_trades(&mut self.ctx, got, &self.masses)?;
        }

        self.transactions.extend(records);
        self.trade_log.extend(trades.into_iter().map(|tr| (t, tr)));
        Ok(())
    }
}
