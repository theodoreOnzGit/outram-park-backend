// PROVENANCE
//   Upstream project: CYCAMORE <https://github.com/cyclus/cycamore>
//   Upstream file:    src/reactor.h, src/reactor.cc
//   Upstream commit:  fee8c80190e0b91dafccae6b1a3129dc544441e8
//   Upstream licence: BSD-3-Clause
//   Copyright (c) 2010-2016, University of Wisconsin Computational Nuclear
//   Engineering Research Group. All rights reserved.
//
//   Independent Rust translation, (C) 2026 Theodore Ong and the outram-park
//   contributors, AGPL-3.0-only. Relicensing is ONE-WAY.

//! A batch-loaded reactor with recipe-based burnup: CYCAMORE's `Reactor`.
//!
//! Fuel arrives as discrete **assemblies** of `assem_size` kg, never split or
//! combined. The core holds `n_assem_core` of them; at the end of each
//! `cycle_time`-step cycle the oldest `n_assem_batch` are **transmuted**
//! instantly from their fresh recipe to their spent recipe and discharged to
//! the spent inventory, which is offered for trade. After `refuel_time` steps
//! the next cycle starts *if* the core is full again. There is no burnup
//! calculation: compositions only ever change by recipe substitution.
//!
//! # Translated faithfully, including these upstream behaviours
//!
//! - **Fuel index, not recipe name, follows an assembly.** Upstream keeps
//!   `res_indexes[obj_id] = i` (the position of the in-commodity it arrived
//!   on) and looks the out-recipe up *at transmute time*. So a
//!   `recipe_change` also changes the burnt recipe of fuel already loaded.
//! - **Initial-inventory assemblies have fuel index 0.** They are never
//!   indexed, and `std::map::operator[]` returns a default `0` for them: they
//!   transmute to `fuel_outrecipes[0]` and are offered on
//!   `fuel_outcommods[0]`, whatever recipe they were built from.
//! - **Peek is not free.** Upstream's `PeekSpent` pops and re-pushes the whole
//!   spent buffer, which re-derives the buffer's running mass total. It is
//!   called at the same points here (once per out-commodity in
//!   `Discharge`, once per requested commodity in `GetMatlBids`) so the
//!   running total — and so `space()` — has the same bits.
//! - **`PushSpent` reorders the spent buffer** by out-commodity name after a
//!   trade; reproduced.
//! - **Retirement** (`time > exit_time`): half the core (rounded up), or all
//!   of it with `decom_transmute_all`, is transmuted once; the rest leaves
//!   with its fresh composition. The core and fresh inventory are emptied
//!   into spent as space allows, and the reactor keeps trading until spent is
//!   empty, then decommissions.
//!
//! # Where the port differs, and why it is equivalent
//!
//! - **Lifetime is held by the reactor**, through [`Reactor::with_lifetime`],
//!   not by [`AgentInfo`](crate::agent::AgentInfo). The kernel's
//!   `AgentInfo::alive` drops an agent from its exit step onward, whereas an
//!   upstream reactor keeps ticking and trading past its exit time until its
//!   spent fuel is gone. The reactor's `check_decommission`
//!   answers upstream's two decommission
//!   routes at once: `Institution::Tock` (time ≥ exit time and an empty core
//!   and spent buffer) and the reactor's own `SchedDecom` in a retired `Tick`
//!   (same state; nothing can enter or leave between that Tick and the
//!   decision phase, since a retired reactor neither requests nor, with an
//!   empty spent buffer, bids).
//!   **CORRECTED 2026-12-01 (gh:#2012 kernel lifetimes):** the kernel no
//!   longer drops an agent at its exit step, and a reactor built from a
//!   prototype by an institution now takes the kernel's lifetime
//!   ([`Reactor::adopt_lifetime`], called by the driver) and answers the
//!   kernel's `Institution::Tock` route through
//!   [`Reactor::decommission_condition`]. `with_lifetime` remains for a
//!   reactor added directly (no prototype); setting both to different values
//!   is an error. Compared against CYCLUS in
//!   `tests/cycamore_differential_reactor_deployed.rs` (DeployInst and
//!   prototype lifetimes, 4 decks, bit-identical).
//! - **The enter step is taken from the first `tick`.** Upstream's `Build`
//!   (which loads the initial inventory) runs in `DoBuild`, immediately before
//!   the same step's `DoTick`, so loading it at the first tick is the same
//!   point in the step.
//! - **A negative fuel preference omits that request** from the mutual
//!   portfolio. Upstream keeps the request and drops its arcs during
//!   translation; because every request in the set is one assembly of the
//!   same mass, the mutual average and mass coefficients are unchanged, so
//!   the matching is the same. A zero preference is an error, as upstream's
//!   translator throws on it.
//! - **Not ported:** `CommodityProducer` registration (only build decisions
//!   read it), the `demand*`/`supply*` time series, the inventory-overflow
//!   warning in `LoadInitial` and position. None changes a trade.
//!   ~~Packaging (`keep_packaging`; this kernel does not package trades).~~
//!   **CORRECTED 2026-12-01 (gh:#2017):** `keep_packaging` is ported
//!   ([`Reactor::with_keep_packaging`], default `true`); it decides the
//!   package name of discharged assemblies, not their quantities.

use alloc::collections::{BTreeMap, BTreeSet, VecDeque};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::agent::AgentId;
use crate::composition::AtomicMasses;
use crate::context::Context;
use crate::error::{CyclusError, Result};
use crate::exchange::{BidPortfolio, CapacityConstraint, RequestPortfolio, DEFAULT_PREF};
use crate::material::Material;
use crate::resource::Resource;
use crate::toolkit::res_buf::ResBuf;

use super::{CommodRequests, Delivery, Facility, Order};

/// One fuel type: what it arrives as and what it leaves as.
///
/// One entry each of upstream's parallel lists `fuel_incommods`,
/// `fuel_inrecipes`, `fuel_outcommods` and `fuel_outrecipes`.
#[derive(Debug, Clone, PartialEq)]
pub struct Fuel {
    /// The commodity fresh fuel is requested on.
    pub incommod: String,
    /// The recipe fresh fuel is requested with.
    pub inrecipe: String,
    /// The commodity spent fuel is offered on.
    pub outcommod: String,
    /// The recipe fuel is transmuted to when its cycle ends.
    pub outrecipe: String,
}

impl Fuel {
    /// A fuel entry from its four names.
    #[must_use]
    pub fn new(incommod: &str, inrecipe: &str, outcommod: &str, outrecipe: &str) -> Self {
        Self {
            incommod: incommod.to_string(),
            inrecipe: inrecipe.to_string(),
            outcommod: outcommod.to_string(),
            outrecipe: outrecipe.to_string(),
        }
    }
}

/// One row of upstream's `ReactorEvents` table.
#[derive(Debug, Clone, PartialEq)]
pub struct ReactorEvent {
    /// The time step it happened on.
    pub time: i64,
    /// `LOAD`, `CYCLE_START`, `TRANSMUTE`, `CYCLE_END`, `DISCHARGE` or
    /// `RETIRED`.
    pub event: &'static str,
    /// Upstream's note: `"<n> assemblies"`, `"failed"` or empty.
    pub value: String,
}

#[derive(Debug, Clone, PartialEq)]
struct RecipeChange {
    time: i64,
    commod: String,
    inrecipe: String,
    outrecipe: String,
}

#[derive(Debug, Clone, PartialEq)]
struct PrefChange {
    time: i64,
    commod: String,
    value: f64,
}

/// An assembly with the fuel index upstream keys by object id.
type Assembly = (Material, usize);

/// A [`ResBuf`] of assemblies, with the fuel index of each held alongside in
/// the same order: upstream's `ResBuf<Material>` plus `res_indexes`.
#[derive(Debug, Clone, PartialEq)]
struct Assemblies {
    buf: ResBuf,
    idx: VecDeque<usize>,
}

impl Assemblies {
    fn with_capacity(cap: f64) -> Result<Self> {
        match ResBuf::with_capacity(cap) {
            Ok(buf) => Ok(Self {
                buf,
                idx: VecDeque::new(),
            }),
            Err(e) => Err(e),
        }
    }

    fn count(&self) -> i64 {
        // A buffer count always fits an i64.
        #[allow(clippy::cast_possible_wrap)]
        let n = self.buf.count() as i64;
        n
    }

    fn space(&self) -> f64 {
        self.buf.space()
    }

    fn push(&mut self, a: Assembly) -> Result<()> {
        let (m, i) = a;
        match self.buf.push(Resource::from(m)) {
            Ok(()) => {
                self.idx.push_back(i);
                Ok(())
            }
            Err(rejected) => Err(CyclusError::from(rejected)),
        }
    }

    fn push_all(&mut self, v: Vec<Assembly>) -> Result<()> {
        let mut rs = Vec::with_capacity(v.len());
        let mut is = Vec::with_capacity(v.len());
        for (m, i) in v {
            rs.push(Resource::from(m));
            is.push(i);
        }
        match self.buf.push_all(rs) {
            Ok(()) => {
                self.idx.extend(is);
                Ok(())
            }
            Err(rejected) => Err(CyclusError::from(rejected)),
        }
    }

    fn pop_n(&mut self, n: i64) -> Result<Vec<Assembly>> {
        let n = match usize::try_from(n) {
            Ok(n) => n,
            Err(_) => return Err(CyclusError::Value("cannot pop a negative count")),
        };
        let rs = match self.buf.pop_n(n) {
            Ok(rs) => rs,
            Err(e) => return Err(e),
        };
        let mut out = Vec::with_capacity(n);
        for r in rs {
            let i = match self.idx.pop_front() {
                Some(i) => i,
                None => return Err(CyclusError::State("assembly index out of step with buffer")),
            };
            match r.into_material() {
                Ok(m) => out.push((m, i)),
                Err(e) => return Err(e),
            }
        }
        Ok(out)
    }

    fn pop(&mut self) -> Result<Assembly> {
        let r = match self.buf.pop() {
            Ok(r) => r,
            Err(e) => return Err(e),
        };
        let i = match self.idx.pop_front() {
            Some(i) => i,
            None => return Err(CyclusError::State("assembly index out of step with buffer")),
        };
        match r.into_material() {
            Ok(m) => Ok((m, i)),
            Err(e) => Err(e),
        }
    }
}

/// CYCAMORE's `Reactor`. See the [module documentation](self).
#[derive(Debug, Clone, PartialEq)]
pub struct Reactor {
    // Fuel specification.
    fuel_incommods: Vec<String>,
    fuel_inrecipes: Vec<String>,
    fuel_prefs: Vec<f64>,
    fuel_outcommods: Vec<String>,
    fuel_outrecipes: Vec<String>,
    recipe_changes: Vec<RecipeChange>,
    pref_changes: Vec<PrefChange>,
    // Inventory and core.
    assem_size: f64,
    n_assem_batch: i64,
    n_assem_core: i64,
    n_assem_fresh: i64,
    n_assem_spent: i64,
    initial_core: Vec<(String, i64)>,
    initial_fresh: Vec<(String, i64)>,
    initial_spent: Vec<(String, i64)>,
    // Cycle.
    cycle_time: i64,
    refuel_time: i64,
    cycle_step: i64,
    // Power and side products.
    power_cap: f64,
    power_name: String,
    side_products: Vec<(String, f64)>,
    decom_transmute_all: bool,
    lifetime: Option<i64>,
    // State.
    /// Upstream `keep_packaging` (default `true`, gh:#2017).
    keep_packaging: bool,
    fresh: Assemblies,
    core: Assemblies,
    spent: Assemblies,
    discharged: bool,
    enter_time: Option<i64>,
    events: Vec<ReactorEvent>,
    power: Vec<(i64, f64)>,
    side_log: Vec<(i64, String, f64)>,
}

impl Reactor {
    /// A reactor burning `fuels`, with assemblies of `assem_size` kg and
    /// `n_assem_batch` assemblies discharged per cycle. Every other parameter
    /// takes upstream's default: core of 3, no fresh inventory, a spent
    /// inventory of 10^9 assemblies, an 18-step cycle and a 1-step refuel,
    /// `cycle_step` 0, no power, preference 1.0 for every fuel.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if `fuels` is empty or has an empty name,
    /// `assem_size` is not finite and positive, or `n_assem_batch` is
    /// negative.
    pub fn new(fuels: &[Fuel], assem_size: f64, n_assem_batch: i64) -> Result<Self> {
        if fuels.is_empty() {
            return Err(CyclusError::Value("a reactor needs at least one fuel"));
        }
        if fuels.iter().any(|f| {
            f.incommod.is_empty()
                || f.inrecipe.is_empty()
                || f.outcommod.is_empty()
                || f.outrecipe.is_empty()
        }) {
            return Err(CyclusError::Value("a fuel commodity or recipe name is empty"));
        }
        if !(assem_size > 0.0) || !assem_size.is_finite() {
            return Err(CyclusError::Value("assem_size must be finite and positive"));
        }
        if n_assem_batch < 0 {
            return Err(CyclusError::Value("n_assem_batch cannot be negative"));
        }
        let n_assem_core = 3;
        let n_assem_fresh = 0;
        let n_assem_spent = 1_000_000_000;
        let mut r = Self {
            fuel_incommods: fuels.iter().map(|f| f.incommod.clone()).collect(),
            fuel_inrecipes: fuels.iter().map(|f| f.inrecipe.clone()).collect(),
            // Upstream EnterNotify: omitted prefs become kDefaultPref each.
            fuel_prefs: fuels.iter().map(|_| DEFAULT_PREF).collect(),
            fuel_outcommods: fuels.iter().map(|f| f.outcommod.clone()).collect(),
            fuel_outrecipes: fuels.iter().map(|f| f.outrecipe.clone()).collect(),
            recipe_changes: Vec::new(),
            pref_changes: Vec::new(),
            assem_size,
            n_assem_batch,
            n_assem_core,
            n_assem_fresh,
            n_assem_spent,
            initial_core: Vec::new(),
            initial_fresh: Vec::new(),
            initial_spent: Vec::new(),
            cycle_time: 18,
            refuel_time: 1,
            cycle_step: 0,
            power_cap: 0.0,
            power_name: String::from("power"),
            side_products: Vec::new(),
            decom_transmute_all: false,
            lifetime: None,
            keep_packaging: true,
            fresh: match Assemblies::with_capacity(0.0) {
                Ok(b) => b,
                Err(e) => return Err(e),
            },
            core: match Assemblies::with_capacity(0.0) {
                Ok(b) => b,
                Err(e) => return Err(e),
            },
            spent: match Assemblies::with_capacity(0.0) {
                Ok(b) => b,
                Err(e) => return Err(e),
            },
            discharged: false,
            enter_time: None,
            events: Vec::new(),
            power: Vec::new(),
            side_log: Vec::new(),
        };
        match r.resize_buffers() {
            Ok(()) => Ok(r),
            Err(e) => Err(e),
        }
    }

    /// Re-derives the three buffer capacities, `n * assem_size` each, as
    /// upstream's `"capacity"` annotations do (`int * double`).
    #[allow(clippy::cast_precision_loss)]
    fn resize_buffers(&mut self) -> Result<()> {
        let f = self.n_assem_fresh as f64 * self.assem_size;
        let c = self.n_assem_core as f64 * self.assem_size;
        let s = self.n_assem_spent as f64 * self.assem_size;
        match Assemblies::with_capacity(f) {
            Ok(b) => self.fresh = b,
            Err(e) => return Err(e),
        }
        match Assemblies::with_capacity(c) {
            Ok(b) => self.core = b,
            Err(e) => return Err(e),
        }
        match Assemblies::with_capacity(s) {
            Ok(b) => self.spent = b,
            Err(e) => return Err(e),
        }
        self.apply_keep_packaging();
        Ok(())
    }

    /// Upstream `EnterNotify`: `fresh`, `core` and `spent` take the
    /// reactor's `keep_packaging`.
    fn apply_keep_packaging(&mut self) {
        self.fresh.buf.set_keep_packaging(self.keep_packaging);
        self.core.buf.set_keep_packaging(self.keep_packaging);
        self.spent.buf.set_keep_packaging(self.keep_packaging);
    }

    /// Whether assemblies keep their package through the fresh, core and
    /// spent buffers (default `true`). Upstream `keep_packaging` (gh:#2017):
    /// with `false` every push strips the package, so spent fuel ships
    /// `"unpackaged"`.
    #[must_use]
    pub fn with_keep_packaging(mut self, keep: bool) -> Self {
        self.keep_packaging = keep;
        self.apply_keep_packaging();
        self
    }

    /// Sets one request preference per fuel, in `fuels` order. Larger is more
    /// preferred; a negative value means "do not request this fuel".
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if the count differs from the number of fuels
    /// (upstream indexes past the end) or a value is not finite.
    pub fn with_preferences(mut self, prefs: &[f64]) -> Result<Self> {
        if prefs.len() != self.fuel_incommods.len() {
            return Err(CyclusError::Value("a reactor needs exactly one preference per fuel"));
        }
        if prefs.iter().any(|p| !p.is_finite()) {
            return Err(CyclusError::Value("a preference must be finite"));
        }
        self.fuel_prefs = prefs.to_vec();
        Ok(self)
    }

    /// Sets the core size and the fresh and spent inventory sizes, in
    /// assemblies (upstream `n_assem_core`, `n_assem_fresh`, `n_assem_spent`).
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if `core` is below 1 or a size is negative, or
    /// if called after initial inventory was set.
    pub fn with_inventories(mut self, core: i64, fresh: i64, spent: i64) -> Result<Self> {
        if core < 1 || fresh < 0 || spent < 0 {
            return Err(CyclusError::Value(
                "n_assem_core must be at least 1 and inventory sizes non-negative",
            ));
        }
        self.n_assem_core = core;
        self.n_assem_fresh = fresh;
        self.n_assem_spent = spent;
        match self.resize_buffers() {
            Ok(()) => Ok(self),
            Err(e) => Err(e),
        }
    }

    /// Sets the cycle length and refuelling outage, in time steps.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if `cycle_time` is below 1 or `refuel_time` is
    /// negative. (Upstream accepts a zero cycle; with a zero refuel too it
    /// divides by zero when ordering near retirement.)
    pub fn with_cycle(mut self, cycle_time: i64, refuel_time: i64) -> Result<Self> {
        if cycle_time < 1 || refuel_time < 0 {
            return Err(CyclusError::Value(
                "cycle_time must be at least 1 and refuel_time non-negative",
            ));
        }
        self.cycle_time = cycle_time;
        self.refuel_time = refuel_time;
        Ok(self)
    }

    /// Sets the time since the start of the last cycle (upstream
    /// `cycle_step`; "only set this if you know what you are doing").
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if negative.
    pub fn with_cycle_step(mut self, cycle_step: i64) -> Result<Self> {
        if cycle_step < 0 {
            return Err(CyclusError::Value("cycle_step cannot be negative"));
        }
        self.cycle_step = cycle_step;
        Ok(self)
    }

    /// Sets the nominal power (MWe) and its commodity name.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if `power_cap` is negative or not finite.
    pub fn with_power(mut self, power_cap: f64, power_name: &str) -> Result<Self> {
        if !(power_cap >= 0.0) || !power_cap.is_finite() {
            return Err(CyclusError::Value("power_cap must be finite and non-negative"));
        }
        self.power_cap = power_cap;
        self.power_name = power_name.to_string();
        Ok(self)
    }

    /// Sets side products and the quantity of each produced per operating
    /// step (upstream `side_products`, `side_product_quantity`).
    #[must_use]
    pub fn with_side_products(mut self, products: &[(&str, f64)]) -> Self {
        self.side_products = products.iter().map(|(n, q)| ((*n).to_string(), *q)).collect();
        self
    }

    /// Transmute the whole core at retirement rather than half of it.
    #[must_use]
    pub fn with_decom_transmute_all(mut self, all: bool) -> Self {
        self.decom_transmute_all = all;
        self
    }

    /// Gives the reactor a lifetime of `steps` time steps from the step it
    /// enters (its exit time is `enter + steps - 1`, upstream's convention).
    /// See the module documentation for why the reactor, not
    /// `AgentInfo`, holds this.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if `steps` is below 1.
    pub fn with_lifetime(mut self, steps: i64) -> Result<Self> {
        if steps < 1 {
            return Err(CyclusError::Value("lifetime must be at least one step"));
        }
        self.lifetime = Some(steps);
        Ok(self)
    }

    /// Upstream `CheckDecommissionCondition`: the core and the spent
    /// inventory are both empty (`reactor.cc`).
    #[must_use]
    pub fn decommission_condition(&self) -> bool {
        self.core.count() == 0 && self.spent.count() == 0
    }

    /// Takes the lifetime the kernel gave this reactor when an institution
    /// built it from a prototype ([`Facility::adopt_lifetime`]). Upstream
    /// has one lifetime per agent, so a reactor already given a different
    /// one through [`with_lifetime`](Self::with_lifetime) is an error rather
    /// than a silent choice; the same value is accepted. Values below 1 are
    /// accepted here, as upstream accepts them on the prototype (the
    /// reactor then retires on its entry step: `exit = enter + steps - 1`).
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if a different lifetime was already set.
    pub fn adopt_lifetime(&mut self, steps: i64) -> Result<()> {
        match self.lifetime {
            None => {
                self.lifetime = Some(steps);
                Ok(())
            }
            Some(l) if l == steps => Ok(()),
            Some(_) => Err(CyclusError::Value(
                "reactor lifetime set both on the reactor and on its prototype",
            )),
        }
    }

    /// From step `time` on, fuel on `commod` is requested as `inrecipe` and
    /// burns to `outrecipe` (upstream `recipe_change_*`).
    #[must_use]
    pub fn with_recipe_change(mut self, time: i64, commod: &str, inrecipe: &str, outrecipe: &str) -> Self {
        self.recipe_changes.push(RecipeChange {
            time,
            commod: commod.to_string(),
            inrecipe: inrecipe.to_string(),
            outrecipe: outrecipe.to_string(),
        });
        self
    }

    /// From step `time` on, fuel on `commod` is requested at preference
    /// `value` (upstream `pref_change_*`).
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if `value` is not finite.
    pub fn with_pref_change(mut self, time: i64, commod: &str, value: f64) -> Result<Self> {
        if !value.is_finite() {
            return Err(CyclusError::Value("a preference must be finite"));
        }
        self.pref_changes.push(PrefChange {
            time,
            commod: commod.to_string(),
            value,
        });
        Ok(self)
    }

    /// Initial core assemblies, as `(recipe, count)` (upstream
    /// `initial_core_recipes`, `initial_core_amt`).
    ///
    /// # Errors
    ///
    /// [`CyclusError::Key`] if a recipe is not one of the fuels' in-recipes
    /// (upstream `ValidateInitialRecipes`), [`CyclusError::Value`] for a
    /// negative count.
    pub fn with_initial_core(mut self, inv: &[(&str, i64)]) -> Result<Self> {
        match validate_initial(inv, &self.fuel_inrecipes) {
            Ok(v) => self.initial_core = v,
            Err(e) => return Err(e),
        }
        Ok(self)
    }

    /// Initial fresh-inventory assemblies; as [`with_initial_core`](Self::with_initial_core).
    ///
    /// # Errors
    ///
    /// As [`with_initial_core`](Self::with_initial_core).
    pub fn with_initial_fresh(mut self, inv: &[(&str, i64)]) -> Result<Self> {
        match validate_initial(inv, &self.fuel_inrecipes) {
            Ok(v) => self.initial_fresh = v,
            Err(e) => return Err(e),
        }
        Ok(self)
    }

    /// Initial spent-inventory assemblies; recipes must be out-recipes.
    ///
    /// # Errors
    ///
    /// As [`with_initial_core`](Self::with_initial_core), against the
    /// out-recipes.
    pub fn with_initial_spent(mut self, inv: &[(&str, i64)]) -> Result<Self> {
        match validate_initial(inv, &self.fuel_outrecipes) {
            Ok(v) => self.initial_spent = v,
            Err(e) => return Err(e),
        }
        Ok(self)
    }

    /// Every `ReactorEvents` row this reactor has recorded, in order.
    #[must_use]
    pub fn events(&self) -> &[ReactorEvent] {
        &self.events
    }

    /// The `TimeSeriesPower` record: `(time, MWe)` once per operating step.
    #[must_use]
    pub fn power(&self) -> &[(i64, f64)] {
        &self.power
    }

    /// The power commodity name.
    #[must_use]
    pub fn power_name(&self) -> &str {
        &self.power_name
    }

    /// The `ReactorSideProducts` record: `(time, product, quantity)`.
    #[must_use]
    pub fn side_products_log(&self) -> &[(i64, String, f64)] {
        &self.side_log
    }

    /// Assemblies in the core, fresh and spent inventories.
    #[must_use]
    pub fn counts(&self) -> (i64, i64, i64) {
        (self.core.count(), self.fresh.count(), self.spent.count())
    }

    /// Steps since the start of the current cycle.
    #[must_use]
    pub fn cycle_step(&self) -> i64 {
        self.cycle_step
    }

    fn exit_time(&self) -> Option<i64> {
        match (self.enter_time, self.lifetime) {
            (Some(e), Some(l)) => Some(e + l - 1),
            _ => None,
        }
    }

    /// Upstream `retired()`: strictly past the exit time.
    fn retired(&self, t: i64) -> bool {
        match self.exit_time() {
            Some(x) => t > x,
            None => false,
        }
    }

    fn record(&mut self, t: i64, event: &'static str, value: String) {
        self.events.push(ReactorEvent { time: t, event, value });
    }

    /// Upstream `LoadInitial`, into the buffer `which` (0 fresh, 1 core,
    /// 2 spent).
    fn load_initial(&mut self, ctx: &Context, which: u8) -> Result<()> {
        let list = match which {
            0 => self.initial_fresh.clone(),
            1 => self.initial_core.clone(),
            _ => self.initial_spent.clone(),
        };
        let space = match which {
            0 => self.fresh.space(),
            1 => self.core.space(),
            _ => self.spent.space(),
        };
        // `int(buffer.space()/assem_size)`: truncation toward zero.
        #[allow(clippy::cast_possible_truncation)]
        let mut avail = (space / self.assem_size) as i64;
        let mut idx = 0;
        while idx < list.len() && avail > 0 {
            let (name, amt) = &list[idx];
            let n = if *amt < avail { *amt } else { avail };
            let comp = match ctx.recipe(name) {
                Ok(c) => c.clone(),
                Err(e) => return Err(e),
            };
            for _ in 0..n {
                let m = match Material::new(self.assem_size, comp.clone()) {
                    Ok(m) => m,
                    Err(e) => return Err(e),
                };
                // Never indexed upstream: operator[] gives 0.
                let pushed = match which {
                    0 => self.fresh.push((m, 0)),
                    1 => self.core.push((m, 0)),
                    _ => self.spent.push((m, 0)),
                };
                match pushed {
                    Ok(()) => {}
                    Err(e) => return Err(e),
                }
            }
            avail -= n;
            idx += 1;
        }
        Ok(())
    }

    /// Upstream `Transmute(int)`.
    fn transmute(&mut self, ctx: &Context, t: i64, n_assem: i64) -> Result<()> {
        let n = if n_assem < self.core.count() { n_assem } else { self.core.count() };
        let mut old = match self.core.pop_n(n) {
            Ok(v) => v,
            Err(e) => return Err(e),
        };
        let n_old = old.len();
        // Upstream pushes the popped (still untransmuted) materials back and
        // rotates the rest behind them; the objects are shared pointers, so
        // transmuting `old` afterwards changes the ones in the buffer. Here
        // the buffer owns its materials, so transmute first and push after;
        // the buffer sees the same sequence of quantities.
        for (m, i) in &mut old {
            let name = match self.fuel_outrecipes.get(*i) {
                Some(n) => n.clone(),
                None => return Err(CyclusError::Key("no outrecipe for material object")),
            };
            let comp = match ctx.recipe(&name) {
                Ok(c) => c.clone(),
                Err(e) => return Err(e),
            };
            m.transmute(comp, t);
        }
        match self.core.push_all(old) {
            Ok(()) => {}
            Err(e) => return Err(e),
        }
        #[allow(clippy::cast_possible_wrap)]
        let n_old_i = n_old as i64;
        if self.core.count() > n_old_i {
            let rest = match self.core.pop_n(self.core.count() - n_old_i) {
                Ok(v) => v,
                Err(e) => return Err(e),
            };
            match self.core.push_all(rest) {
                Ok(()) => {}
                Err(e) => return Err(e),
            }
        }
        self.record(t, "TRANSMUTE", format!("{n_old} assemblies"));
        Ok(())
    }

    /// Upstream `PeekSpent`: pops and re-pushes the whole spent buffer and
    /// groups it by out-commodity, oldest first.
    fn peek_spent(&mut self) -> Result<BTreeMap<String, Vec<Assembly>>> {
        let mats = match self.spent.pop_n(self.spent.count()) {
            Ok(v) => v,
            Err(e) => return Err(e),
        };
        match self.spent.push_all(mats.clone()) {
            Ok(()) => {}
            Err(e) => return Err(e),
        }
        let mut mapped: BTreeMap<String, Vec<Assembly>> = BTreeMap::new();
        for a in mats {
            let commod = match self.fuel_outcommods.get(a.1) {
                Some(c) => c.clone(),
                None => return Err(CyclusError::Key("no outcommod for material object")),
            };
            mapped.entry(commod).or_default().push(a);
        }
        Ok(mapped)
    }

    /// Upstream `PopSpent`: empties the spent buffer, grouped by
    /// out-commodity, each group newest first (so `pop` yields the oldest).
    fn pop_spent(&mut self) -> Result<BTreeMap<String, Vec<Assembly>>> {
        let mats = match self.spent.pop_n(self.spent.count()) {
            Ok(v) => v,
            Err(e) => return Err(e),
        };
        let mut mapped: BTreeMap<String, Vec<Assembly>> = BTreeMap::new();
        for a in mats {
            let commod = match self.fuel_outcommods.get(a.1) {
                Some(c) => c.clone(),
                None => return Err(CyclusError::Key("no outcommod for material object")),
            };
            mapped.entry(commod).or_default().push(a);
        }
        for v in mapped.values_mut() {
            v.reverse();
        }
        Ok(mapped)
    }

    /// Upstream `PushSpent`: returns leftovers, commodity by commodity in
    /// name order, each group back to oldest first.
    fn push_spent(&mut self, leftover: BTreeMap<String, Vec<Assembly>>) -> Result<()> {
        for (_, mut v) in leftover {
            v.reverse();
            match self.spent.push_all(v) {
                Ok(()) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// Upstream `Discharge`.
    fn discharge(&mut self, t: i64) -> Result<bool> {
        let npop = if self.n_assem_batch < self.core.count() {
            self.n_assem_batch
        } else {
            self.core.count()
        };
        if self.n_assem_spent - self.spent.count() < npop {
            self.record(t, "DISCHARGE", String::from("failed"));
            return Ok(false);
        }
        self.record(t, "DISCHARGE", format!("{npop} assemblies"));
        let popped = match self.core.pop_n(npop) {
            Ok(v) => v,
            Err(e) => return Err(e),
        };
        match self.spent.push_all(popped) {
            Ok(()) => {}
            Err(e) => return Err(e),
        }
        // Upstream peeks once per out-commodity to record the supply time
        // series; the peek re-derives the buffer total, so it is kept.
        for _ in 0..self.fuel_outcommods.len() {
            match self.peek_spent() {
                Ok(_) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(true)
    }

    /// Upstream `Load`.
    fn load(&mut self, t: i64) -> Result<()> {
        let room = self.n_assem_core - self.core.count();
        let n = if room < self.fresh.count() { room } else { self.fresh.count() };
        if n == 0 {
            return Ok(());
        }
        self.record(t, "LOAD", format!("{n} assemblies"));
        let v = match self.fresh.pop_n(n) {
            Ok(v) => v,
            Err(e) => return Err(e),
        };
        self.core.push_all(v)
    }

    fn record_side_products(&mut self, t: i64, produce: bool) {
        // Upstream `hybrid_` is false exactly when there are no side products.
        for i in 0..self.side_products.len() {
            let (name, q) = self.side_products[i].clone();
            let value = if produce { q } else { 0.0 };
            self.side_log.push((t, name, value));
        }
    }

    /// Upstream's retired branch of `Tick`.
    fn tick_retired(&mut self, ctx: &Context, t: i64) -> Result<()> {
        self.record(t, "RETIRED", String::new());
        let exit = match self.exit_time() {
            Some(x) => x,
            None => return Err(CyclusError::State("a retired reactor has an exit time")),
        };
        if t == exit + 1 {
            // ceil(n) and ceil(n / 2.0) for a non-negative int.
            let n = if self.decom_transmute_all {
                self.n_assem_core
            } else {
                (self.n_assem_core + 1) / 2
            };
            match self.transmute(ctx, t, n) {
                Ok(()) => {}
                Err(e) => return Err(e),
            }
        }
        while self.core.count() > 0 {
            match self.discharge(t) {
                Ok(true) => {}
                Ok(false) => break,
                Err(e) => return Err(e),
            }
        }
        while self.fresh.count() > 0 && self.spent.space() >= self.assem_size {
            let a = match self.fresh.pop() {
                Ok(a) => a,
                Err(e) => return Err(e),
            };
            match self.spent.push(a) {
                Ok(()) => {}
                Err(e) => return Err(e),
            }
        }
        // Upstream schedules its own decommissioning here when core and
        // spent are empty; `check_decommission` reports the same condition
        // at the decision phase of this step.
        Ok(())
    }

    /// The number of assemblies to order this step (upstream
    /// `GetMatlRequests`'s `n_assem_order`, including the near-retirement
    /// cap).
    fn n_assem_order(&self, t: i64) -> i64 {
        let mut n = self.n_assem_core - self.core.count() + self.n_assem_fresh - self.fresh.count();
        if let Some(exit) = self.exit_time() {
            let t_left = exit - t + 1;
            let t_left_cycle = self.cycle_time + self.refuel_time - self.cycle_step;
            let period = self.cycle_time + self.refuel_time;
            // ceil(double(a) / double(b)) for b > 0, exactly, in integers.
            let a = t_left - t_left_cycle;
            let q = a / period;
            let n_cycles_left = if a % period != 0 && a > 0 { q + 1 } else { q };
            let raw = n_cycles_left * self.n_assem_batch - self.n_assem_fresh + self.n_assem_core
                - self.core.count();
            let n_need = if raw > 0 { raw } else { 0 };
            if n_need < n {
                n = n_need;
            }
        }
        n
    }
}

/// Upstream `ValidateInitialRecipes`, plus a count check.
fn validate_initial(inv: &[(&str, i64)], recipes: &[String]) -> Result<Vec<(String, i64)>> {
    let mut out = Vec::with_capacity(inv.len());
    for (name, amt) in inv {
        if !recipes.iter().any(|r| r == name) {
            return Err(CyclusError::Key(
                "Recipe not associated with an in-commodity or out-commodity",
            ));
        }
        if *amt < 0 {
            return Err(CyclusError::Value("an initial assembly count cannot be negative"));
        }
        out.push(((*name).to_string(), *amt));
    }
    Ok(out)
}

impl Facility for Reactor {
    /// Upstream `Tick` (and, on the first call, `Build`'s initial inventory).
    fn tick(&mut self, ctx: &mut Context) -> Result<()> {
        let t = ctx.time();
        if self.enter_time.is_none() {
            self.enter_time = Some(t);
            // Upstream PushInitialInv: fresh, then core, then spent.
            for which in [0_u8, 1, 2] {
                match self.load_initial(ctx, which) {
                    Ok(()) => {}
                    Err(e) => return Err(e),
                }
            }
        }
        if self.retired(t) {
            return self.tick_retired(ctx, t);
        }

        if self.cycle_step == self.cycle_time {
            match self.transmute(ctx, t, self.n_assem_batch) {
                Ok(()) => {}
                Err(e) => return Err(e),
            }
            self.record(t, "CYCLE_END", String::new());
        }
        if self.cycle_step >= self.cycle_time && !self.discharged {
            match self.discharge(t) {
                Ok(d) => self.discharged = d,
                Err(e) => return Err(e),
            }
        }
        if self.cycle_step >= self.cycle_time {
            match self.load(t) {
                Ok(()) => {}
                Err(e) => return Err(e),
            }
        }

        for c in &self.pref_changes {
            if c.time != t {
                continue;
            }
            if let Some(j) = self.fuel_incommods.iter().position(|x| *x == c.commod) {
                self.fuel_prefs[j] = c.value;
            }
        }
        for c in &self.recipe_changes {
            if c.time != t {
                continue;
            }
            if let Some(j) = self.fuel_incommods.iter().position(|x| *x == c.commod) {
                self.fuel_inrecipes[j] = c.inrecipe.clone();
                self.fuel_outrecipes[j] = c.outrecipe.clone();
            }
        }
        Ok(())
    }

    /// Upstream `GetMatlRequests`: one portfolio per assembly wanted, each
    /// holding one exclusive request per fuel, declared mutual.
    fn material_requests(&mut self, ctx: &mut Context, me: AgentId) -> Result<Vec<RequestPortfolio>> {
        let t = ctx.time();
        let n_order = self.n_assem_order(t);
        if n_order <= 0 || self.retired(t) {
            return Ok(Vec::new());
        }
        let mut ports = Vec::new();
        for _ in 0..n_order {
            let mut port = RequestPortfolio::new();
            let mut mutual = Vec::new();
            for j in 0..self.fuel_incommods.len() {
                let pref = self.fuel_prefs[j];
                if pref == 0.0 {
                    return Err(CyclusError::Value(
                        "0-valued preferences have been deprecated",
                    ));
                }
                if pref < 0.0 {
                    continue;
                }
                let comp = match ctx.recipe(&self.fuel_inrecipes[j]) {
                    Ok(c) => c.clone(),
                    Err(e) => return Err(e),
                };
                let m = match Material::new(self.assem_size, comp) {
                    Ok(m) => m,
                    Err(e) => return Err(e),
                };
                match port.request(Resource::from(m), me, &self.fuel_incommods[j], pref, true) {
                    Ok(i) => mutual.push(i),
                    Err(e) => return Err(e),
                }
            }
            if mutual.is_empty() {
                continue;
            }
            match port.add_mutual_reqs(&mutual) {
                Ok(()) => {}
                Err(e) => return Err(e),
            }
            ports.push(port);
        }
        Ok(ports)
    }

    /// Upstream `GetMatlBids`: one portfolio per out-commodity with
    /// requests, bidding whole spent assemblies (exclusive) until each
    /// request is covered, constrained by the commodity's total spent mass.
    fn material_bids(
        &mut self,
        _ctx: &mut Context,
        me: AgentId,
        commod_requests: &CommodRequests,
    ) -> Result<Vec<BidPortfolio>> {
        let uniq: BTreeSet<String> = self.fuel_outcommods.iter().cloned().collect();
        let mut ports = Vec::new();
        for commod in uniq {
            let reqs = match commod_requests.get(&commod) {
                Some(r) if !r.is_empty() => r,
                _ => continue,
            };
            // Upstream's `gotmats` is never set, so it peeks every time.
            let mut all = match self.peek_spent() {
                Ok(m) => m,
                Err(e) => return Err(e),
            };
            let mats = match all.remove(&commod) {
                Some(v) if !v.is_empty() => v,
                _ => continue,
            };
            let mut port = BidPortfolio::new();
            for (rid, req) in reqs {
                let mut tot_bid = 0.0;
                for (m, _) in &mats {
                    tot_bid += m.quantity();
                    match port.bid(*rid, Resource::from(m.clone()), me, true) {
                        Ok(_) => {}
                        Err(e) => return Err(e),
                    }
                    if tot_bid >= req.target().quantity() {
                        break;
                    }
                }
            }
            let mut tot_qty = 0.0;
            for (m, _) in &mats {
                tot_qty += m.quantity();
            }
            match CapacityConstraint::new(tot_qty) {
                Ok(c) => port.add_constraint(c),
                Err(e) => return Err(e),
            }
            ports.push(port);
        }
        Ok(ports)
    }

    /// Upstream `GetMatlTrades`: hands over the oldest spent assembly of the
    /// ordered commodity for each order, then returns the rest.
    fn respond_to_trades(
        &mut self,
        _ctx: &mut Context,
        orders: &[Order],
        _masses: &AtomicMasses,
    ) -> Result<Vec<Resource>> {
        let mut mats = match self.pop_spent() {
            Ok(m) => m,
            Err(e) => return Err(e),
        };
        let mut out = Vec::with_capacity(orders.len());
        for o in orders {
            let m = match mats.get_mut(&o.commodity).and_then(Vec::pop) {
                Some((m, _)) => m,
                None => {
                    return Err(CyclusError::State(
                        "a reactor was matched for more spent fuel than it holds",
                    ))
                }
            };
            out.push(Resource::from(m));
        }
        match self.push_spent(mats) {
            Ok(()) => Ok(out),
            Err(e) => Err(e),
        }
    }

    /// Upstream `AcceptMatlTrades`: fills the core first, then fresh.
    fn accept_trades(
        &mut self,
        ctx: &mut Context,
        deliveries: Vec<Delivery>,
        _masses: &AtomicMasses,
    ) -> Result<()> {
        let t = ctx.time();
        #[allow(clippy::cast_possible_wrap)]
        let n_resp = deliveries.len() as i64;
        let room = self.n_assem_core - self.core.count();
        let nload = if n_resp < room { n_resp } else { room };
        if nload > 0 {
            self.record(t, "LOAD", format!("{nload} assemblies"));
        }
        for d in deliveries {
            let i = match self.fuel_incommods.iter().position(|c| *c == d.commodity) {
                Some(i) => i,
                None => {
                    return Err(CyclusError::Value(
                        "cycamore::Reactor - received unsupported incommod material",
                    ))
                }
            };
            let m = match d.resource.into_material() {
                Ok(m) => m,
                Err(e) => return Err(e),
            };
            let pushed = if self.core.count() < self.n_assem_core {
                self.core.push((m, i))
            } else {
                self.fresh.push((m, i))
            };
            match pushed {
                Ok(()) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// Upstream `Tock`: starts a cycle when refuelled, records power, and
    /// advances the cycle clock.
    fn tock(&mut self, ctx: &Context) -> Result<()> {
        let t = ctx.time();
        if self.retired(t) {
            return Ok(());
        }
        let full = self.core.count() == self.n_assem_core;
        if self.cycle_step >= self.cycle_time + self.refuel_time && full && self.discharged {
            self.discharged = false;
            self.cycle_step = 0;
        }
        if self.cycle_step == 0 && full {
            self.record(t, "CYCLE_START", String::new());
        }
        if self.cycle_step >= 0 && self.cycle_step < self.cycle_time && full {
            self.power.push((t, self.power_cap));
            self.record_side_products(t, true);
        } else {
            self.power.push((t, 0.0));
            self.record_side_products(t, false);
        }
        if self.cycle_step > 0 || full {
            self.cycle_step += 1;
        }
        Ok(())
    }

    /// At or after the exit time, with an empty core and spent inventory:
    /// upstream's `Institution::Tock` test and the reactor's own retired
    /// `Tick` test, which agree (module documentation).
    fn check_decommission(&self, ctx: &Context) -> bool {
        match self.exit_time() {
            Some(x) => ctx.time() >= x && self.core.count() == 0 && self.spent.count() == 0,
            None => false,
        }
    }

    fn summary(&self) -> String {
        let mut s = String::from("Reactor burning ");
        s.push_str(&self.fuel_incommods.join(", "));
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::comp_math::CompMap;
    use crate::nuclide::nuc;
    use crate::sim::SimInfo;
    use crate::composition::Composition;

    fn ok<T>(r: Result<T>, what: &str) -> T {
        match r {
            Ok(v) => v,
            Err(e) => panic!("{what}: {e:?}"),
        }
    }

    fn ctx() -> Context {
        let mut c = ok(Context::new(SimInfo::new(40)), "context");
        let fresh: CompMap = [(nuc::U235, 0.04), (nuc::U238, 0.96)].into_iter().collect();
        let spent: CompMap = [(nuc::U235, 0.01), (nuc::U238, 0.99)].into_iter().collect();
        let fresh = ok(Composition::from_mass(fresh, &AtomicMasses::MassNumber), "fresh");
        let spent = ok(Composition::from_mass(spent, &AtomicMasses::MassNumber), "spent");
        ok(c.add_recipe("f", fresh), "recipe f");
        ok(c.add_recipe("s", spent), "recipe s");
        c
    }

    fn lwr() -> Reactor {
        let r = ok(Reactor::new(&[Fuel::new("uox", "f", "spent", "s")], 100.0, 1), "new");
        let r = ok(r.with_inventories(3, 1, 1000), "inventories");
        ok(r.with_cycle(2, 1), "cycle")
    }

    /// Unit-level check of the ordering arithmetic: an empty core with one
    /// fresh slot orders 4 assemblies; a lifetime caps that near the end.
    #[test]
    fn orders_core_plus_fresh_and_caps_near_retirement() {
        let mut r = lwr();
        let mut c = ctx();
        ok(r.tick(&mut c), "tick");
        assert_eq!(r.n_assem_order(0), 4);
        let mut short = ok(lwr().with_lifetime(1), "lifetime");
        ok(short.tick(&mut c), "tick");
        // exit 0: t_left 1, t_left_cycle 3, ceil(-2/3) = 0 cycles, so
        // n_need = 0*1 - n_assem_fresh(1) + 3 - 0 = 2 (upstream subtracts the
        // fresh slots even when no further cycle will use them).
        assert_eq!(short.n_assem_order(0), 2);
        let ports = ok(r.material_requests(&mut c, AgentId(0)), "requests");
        assert_eq!(ports.len(), 4);
        assert!(ports.iter().all(|p| p.requests().len() == 1 && p.requests()[0].exclusive()));
    }

    #[test]
    fn rejects_bad_configuration() {
        assert!(Reactor::new(&[], 1.0, 1).is_err());
        assert!(Reactor::new(&[Fuel::new("", "f", "o", "s")], 1.0, 1).is_err());
        assert!(Reactor::new(&[Fuel::new("i", "f", "o", "s")], 0.0, 1).is_err());
        assert!(lwr().with_cycle(0, 1).is_err());
        assert!(lwr().with_inventories(0, 0, 0).is_err());
        assert!(lwr().with_initial_core(&[("s", 1)]).is_err(), "s is not an in-recipe");
        assert!(lwr().with_initial_spent(&[("s", 1)]).is_ok());
        assert!(lwr().with_preferences(&[1.0, 2.0]).is_err());
        assert!(lwr().with_lifetime(0).is_err());
    }

    /// A zero preference is an error, as upstream's translator throws.
    #[test]
    fn zero_preference_is_an_error() {
        let mut r = ok(lwr().with_preferences(&[0.0]), "prefs");
        let mut c = ctx();
        ok(r.tick(&mut c), "tick");
        assert!(r.material_requests(&mut c, AgentId(0)).is_err());
    }

    /// `adopt_lifetime`: taken when none was set, accepted when equal,
    /// refused when the reactor already has a different one.
    #[test]
    fn adopting_a_kernel_lifetime() {
        let mut free = lwr();
        assert!(free.adopt_lifetime(0).is_ok());
        let mut same = ok(lwr().with_lifetime(5), "lifetime");
        assert!(same.adopt_lifetime(5).is_ok());
        let mut other = ok(lwr().with_lifetime(5), "lifetime");
        assert!(other.adopt_lifetime(6).is_err());
        assert!(lwr().decommission_condition());
    }
}
