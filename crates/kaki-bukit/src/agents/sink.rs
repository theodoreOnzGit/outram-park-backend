// PROVENANCE
//   Upstream project: CYCAMORE <https://github.com/cyclus/cycamore>
//   Upstream file:    src/sink.h, src/sink.cc
//   Upstream commit:  fee8c80190e0b91dafccae6b1a3129dc544441e8
//   Upstream licence: BSD-3-Clause
//   Copyright (c) 2010-2016, University of Wisconsin Computational Nuclear
//   Engineering Research Group. All rights reserved.
//
//   Independent Rust translation, (C) 2026 Theodore Ong and the outram-park
//   contributors, GPL-3.0-only. Relicensing is ONE-WAY.

//! A material sink: the downstream end of a fuel cycle.
//!
//! A repository, or any other terminus that accepts material and never
//! releases it. It requests one or more commodities, limited by a
//! per-time-step **capacity** and a total **inventory size**.

use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::agent::AgentId;
use crate::composition::{AtomicMasses, Composition};
use crate::context::Context;
use crate::error::{CyclusError, Result};
use crate::exchange::RequestPortfolio;
use crate::limits::UNLIMITED;
use crate::material::Material;
use crate::resource::Resource;
use crate::toolkit::res_buf::ResBuf;

use super::{Delivery, Facility, Order};

/// A facility that accepts one or more commodities and supplies nothing.
///
/// # What it asks for
///
/// If `inrecipe` is set the sink requests that composition; otherwise it
/// requests a placeholder composition, since the exchange needs a target
/// resource to size the request even when the requester does not care what it
/// receives. ~~Upstream does the same, using a single unit of a nuclide as the
/// placeholder.~~ **CORRECTED 2026-12-01 (gh:#1432 differential):** upstream
/// requests `NewBlankMaterial`, an empty composition, and so does this port
/// now; the old single-nuclide placeholder leaked into every recipe-less
/// Source's offer.
#[derive(Debug, Clone, PartialEq)]
pub struct Sink {
    in_commods: Vec<String>,
    inrecipe: Option<String>,
    capacity: f64,
    inventory: ResBuf,
    /// One preference per entry of `in_commods`; empty means every request
    /// carries the default preference. Upstream `in_commod_prefs`.
    prefs: Vec<f64>,
    /// Upstream `keep_packaging`, default `true`: received resources keep
    /// their package in the inventory (gh:#2017).
    keep_packaging: bool,
}

impl Sink {
    /// A sink accepting `in_commods`, with unbounded capacity and inventory.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if `in_commods` is empty or contains an empty
    /// name.
    pub fn new(in_commods: &[&str]) -> Result<Self> {
        if in_commods.is_empty() {
            return Err(CyclusError::Value("a sink needs at least one in-commodity"));
        }
        if in_commods.iter().any(|c| c.is_empty()) {
            return Err(CyclusError::Value("an in-commodity name cannot be empty"));
        }
        let mut inventory = ResBuf::new();
        inventory.set_keep_packaging(true);
        Ok(Self {
            in_commods: in_commods.iter().map(|s| (*s).to_string()).collect(),
            inrecipe: None,
            capacity: UNLIMITED,
            inventory,
            prefs: Vec::new(),
            keep_packaging: true,
        })
    }

    /// Sets the maximum mass accepted per time step, in kilograms.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if negative.
    pub fn with_capacity(mut self, kg_per_step: f64) -> Result<Self> {
        if kg_per_step < 0.0 {
            return Err(CyclusError::Value("capacity cannot be negative"));
        }
        self.capacity = kg_per_step;
        Ok(self)
    }

    /// Sets the total mass this sink can ever hold, in kilograms.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if negative.
    pub fn with_max_inventory(mut self, kg: f64) -> Result<Self> {
        self.inventory = ResBuf::with_capacity(kg)?;
        self.inventory.set_keep_packaging(self.keep_packaging);
        Ok(self)
    }

    /// Whether received resources keep their package (default `true`).
    /// Upstream `keep_packaging`, applied to the inventory in `EnterNotify`;
    /// a sink never sells, so it changes no trade.
    #[must_use]
    pub fn with_keep_packaging(mut self, keep: bool) -> Self {
        self.keep_packaging = keep;
        self.inventory.set_keep_packaging(keep);
        self
    }

    /// Sets one request preference per accepted commodity, in the order given
    /// to [`Sink::new`]. Larger is more preferred; dimensionless.
    ///
    /// Upstream `Sink::in_commod_prefs` (`cycamore/src/sink.cc`, `EnterNotify`
    /// requires one preference per commodity), passed to
    /// `RequestPortfolio::AddRequest`.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if the count differs from the number of
    /// commodities, or a preference is not finite and strictly positive.
    pub fn with_preferences(mut self, prefs: &[f64]) -> Result<Self> {
        if prefs.len() != self.in_commods.len() {
            return Err(CyclusError::Value(
                "a sink needs exactly one preference per in-commodity",
            ));
        }
        if prefs.iter().any(|p| !(*p > 0.0) || !p.is_finite()) {
            return Err(CyclusError::Value(
                "a preference must be finite and strictly positive",
            ));
        }
        self.prefs = prefs.to_vec();
        Ok(self)
    }

    /// Requests this named recipe rather than a placeholder composition.
    #[must_use]
    pub fn with_recipe(mut self, recipe: &str) -> Self {
        self.inrecipe = Some(recipe.to_string());
        self
    }

    /// The commodities accepted.
    #[must_use]
    pub fn in_commods(&self) -> &[String] {
        &self.in_commods
    }

    /// The mass currently held, in kilograms.
    #[must_use]
    pub fn quantity(&self) -> f64 {
        self.inventory.quantity()
    }

    /// Remaining room, in kilograms.
    #[must_use]
    pub fn space(&self) -> f64 {
        self.inventory.space()
    }

    /// The inventory buffer, for inspection.
    #[must_use]
    pub fn inventory(&self) -> &ResBuf {
        &self.inventory
    }

    /// The most this sink will take this step: the lesser of its per-step
    /// capacity and its remaining room. Upstream's `RequestAmt`.
    #[must_use]
    pub fn request_amt(&self) -> f64 {
        let space = self.inventory.space();
        if self.capacity < space {
            self.capacity
        } else {
            space
        }
    }

    /// The composition to request.
    fn request_comp(&self, ctx: &Context, masses: &AtomicMasses) -> Result<Composition> {
        match &self.inrecipe {
            Some(name) => Ok(ctx.recipe(name)?.clone()),
            // Upstream requests `cyclus::NewBlankMaterial(requestAmt)`, a
            // material with an EMPTY composition (`sink.cc`,
            // `GetMatlRequests`). An earlier version of this port requested
            // pure U-238 and said upstream did; the gh:#1432 differential
            // (composition column) showed every Source/Sink transaction
            // carrying U-238 where CYCLUS's carried no nuclides, because a
            // recipe-less Source supplies the requested composition.
            None => Composition::from_mass(crate::comp_math::CompMap::new(), masses),
        }
    }
}

impl Facility for Sink {
    /// Requests [`request_amt`](Sink::request_amt) of each accepted commodity.
    ///
    /// ~~All the requests share one portfolio carrying a single
    /// `CapacityConstraint` at `request_amt`. … Upstream arranges it the
    /// same way.~~ **CORRECTED 2026-12-01 (gh:#2005 differential, case
    /// s15):** upstream (`sink.cc`, `GetMatlRequests`) declares the requests
    /// **mutual** (`AddMutualReqs`) and adds no capacity constraint. The
    /// constraint did not bind in the greedy solver, which takes the *largest*
    /// request-side capacity (`GreedySolver::Capacity`, "the largest value
    /// must be met"), so a two-commodity sink took 9 kg against a capacity of
    /// 8 where CYCLUS's took 8. Mutual requests make the portfolio's quantity
    /// the average of the requests, which is what caps it.
    fn material_requests(&mut self, ctx: &mut Context, me: AgentId) -> Result<Vec<RequestPortfolio>> {
        let amt = self.request_amt();
        if amt < ctx.sim_info().eps {
            return Ok(Vec::new());
        }
        // Requests are sized in kg, and the placeholder composition only
        // has to be *a* composition; MassNumber is adequate and needs no data.
        let comp = self.request_comp(ctx, &AtomicMasses::MassNumber)?;
        let mut port = RequestPortfolio::new();
        let mut mutuals = Vec::with_capacity(self.in_commods.len());
        for (i, commod) in self.in_commods.iter().enumerate() {
            let target = Resource::from(Material::new(amt, comp.clone())?);
            let pref = self
                .prefs
                .get(i)
                .copied()
                .unwrap_or(crate::exchange::DEFAULT_PREF);
            mutuals.push(port.request(target, me, commod, pref, false)?);
        }
        match port.add_mutual_reqs(&mutuals) {
            Ok(()) => {}
            Err(e) => return Err(e),
        }
        Ok(alloc::vec![port])
    }

    /// A sink never supplies anything.
    ///
    /// # Errors
    ///
    /// [`CyclusError::State`] if given orders, which cannot happen through the
    /// protocol since it never bids.
    fn respond_to_trades(
        &mut self,
        _ctx: &mut Context,
        orders: &[Order],
        _masses: &AtomicMasses,
    ) -> Result<Vec<Resource>> {
        if orders.is_empty() {
            Ok(Vec::new())
        } else {
            Err(CyclusError::State("a sink cannot supply material"))
        }
    }

    /// Stores everything received.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if a delivery overruns the inventory capacity,
    /// which means the constraint declared in
    /// [`material_requests`](Sink::material_requests) failed to bind.
    ///
    /// Note the resource is **moved** into the buffer, so a rejected push
    /// would destroy it; [`ResBuf::push`] hands it back in the error instead,
    /// and the mass is lost only when that `Rejected` is converted into a
    /// plain [`CyclusError`]. That conversion happens here, at the end of the
    /// line for this material, which is the one place it is harmless.
    fn accept_trades(
        &mut self,
        _ctx: &mut Context,
        deliveries: Vec<Delivery>,
        _masses: &AtomicMasses,
    ) -> Result<()> {
        for d in deliveries {
            self.inventory.push(d.resource)?;
        }
        Ok(())
    }

    fn summary(&self) -> String {
        let mut s = String::from("Sink holding ");
        s.push_str(&self.in_commods.join(", "));
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::comp_math::CompMap;
    use crate::nuclide::nuc;
    use crate::exchange::{BidId, RequestId, Trade};
    use crate::sim::SimInfo;
    use alloc::vec;

    fn masses() -> AtomicMasses {
        AtomicMasses::MassNumber
    }

    fn natural_u() -> Composition {
        let m: CompMap = [(nuc::U235, 0.00711), (nuc::U238, 0.99289)]
            .into_iter()
            .collect();
        Composition::from_mass(m, &masses()).unwrap()
    }

    fn ctx() -> Context {
        let mut c = Context::new(SimInfo::new(12)).unwrap();
        c.add_recipe("natural_u", natural_u()).unwrap();
        c
    }

    fn delivery(qty: f64) -> Delivery {
        Delivery {
            trade: Trade::new(
                RequestId {
                    portfolio: 0,
                    index: 0,
                },
                BidId {
                    portfolio: 0,
                    index: 0,
                },
                qty,
            ),
            commodity: "natu".to_string(),
            resource: Resource::from(Material::new(qty, natural_u()).unwrap()),
        }
    }

    #[test]
    fn requests_its_capacity_for_each_commodity_as_mutual_requests() {
        let mut s = Sink::new(&["natu", "spent_uox"])
            .unwrap()
            .with_capacity(50.0)
            .unwrap();
        let ports = s.material_requests(&mut ctx(), AgentId(0)).unwrap();
        assert_eq!(ports.len(), 1);
        assert_eq!(ports[0].requests().len(), 2);
        for r in ports[0].requests() {
            assert_eq!(r.quantity(), 50.0);
        }
        // Mutual requests (upstream AddMutualReqs) are what stop it taking
        // 2 x 50: the portfolio quantity is their average, not their sum.
        assert!(ports[0].constraints().is_empty());
        assert_eq!(ports[0].qty(), 50.0);
    }

    #[test]
    fn capacity_and_remaining_space_both_cap_the_request() {
        let mut c = ctx();
        let mut s = Sink::new(&["natu"])
            .unwrap()
            .with_capacity(50.0)
            .unwrap()
            .with_max_inventory(70.0)
            .unwrap();
        assert_eq!(s.request_amt(), 50.0, "per-step capacity binds first");

        s.accept_trades(&mut c, vec![delivery(40.0)], &masses()).unwrap();
        assert_eq!(s.quantity(), 40.0);
        assert_eq!(s.space(), 30.0);
        assert_eq!(s.request_amt(), 30.0, "remaining space now binds");
    }

    #[test]
    fn a_full_sink_stops_requesting() {
        let mut c = ctx();
        let mut s = Sink::new(&["natu"]).unwrap().with_max_inventory(10.0).unwrap();
        s.accept_trades(&mut c, vec![delivery(10.0)], &masses()).unwrap();
        assert_eq!(s.space(), 0.0);
        assert!(s.material_requests(&mut c, AgentId(0)).unwrap().is_empty());
    }

    #[test]
    fn accepted_material_accumulates_and_conserves_mass() {
        let mut c = ctx();
        let mut s = Sink::new(&["natu"]).unwrap();
        for q in [10.0, 20.5, 3.25] {
            s.accept_trades(&mut c, vec![delivery(q)], &masses()).unwrap();
        }
        assert!((s.quantity() - 33.75).abs() < 1e-12);
        assert_eq!(s.inventory().count(), 3);
    }

    #[test]
    fn an_overrun_delivery_is_refused() {
        let mut c = ctx();
        let mut s = Sink::new(&["natu"]).unwrap().with_max_inventory(5.0).unwrap();
        assert!(s.accept_trades(&mut c, vec![delivery(10.0)], &masses()).is_err());
        assert_eq!(s.quantity(), 0.0);
    }

    #[test]
    fn a_sink_refuses_to_supply() {
        let mut c = ctx();
        let mut s = Sink::new(&["natu"]).unwrap();
        assert!(s.respond_to_trades(&mut c, &[], &masses()).unwrap().is_empty());
        let o = Order {
            trade: Trade::new(
                RequestId {
                    portfolio: 0,
                    index: 0,
                },
                BidId {
                    portfolio: 0,
                    index: 0,
                },
                1.0,
            ),
            commodity: "natu".to_string(),
            target: Resource::from(Material::new(1.0, natural_u()).unwrap()),
        };
        assert!(s.respond_to_trades(&mut c, &[o], &masses()).is_err());
    }

    #[test]
    fn a_recipe_sink_requests_that_composition() {
        let mut s = Sink::new(&["natu"])
            .unwrap()
            .with_capacity(10.0)
            .unwrap()
            .with_recipe("natural_u");
        let ports = s.material_requests(&mut ctx(), AgentId(0)).unwrap();
        let target = ports[0].requests()[0].target().as_material().unwrap();
        assert!((target.comp().mass_frac(nuc::U235) - 0.00711).abs() < 1e-12);
    }

    #[test]
    fn preferences_are_carried_onto_the_requests_and_validated() {
        let mut s = Sink::new(&["a", "b"])
            .unwrap()
            .with_capacity(10.0)
            .unwrap()
            .with_preferences(&[1.0, 2.5])
            .unwrap();
        let ports = s.material_requests(&mut ctx(), AgentId(0)).unwrap();
        let prefs: Vec<f64> = ports[0].requests().iter().map(|r| r.preference()).collect();
        assert_eq!(prefs, vec![1.0, 2.5]);
        assert!(Sink::new(&["a"]).unwrap().with_preferences(&[]).is_err());
        assert!(Sink::new(&["a"]).unwrap().with_preferences(&[0.0]).is_err());
        assert!(Sink::new(&["a"]).unwrap().with_preferences(&[f64::NAN]).is_err());
    }

    #[test]
    fn rejects_an_empty_commodity_list_or_name() {
        assert!(Sink::new(&[]).is_err());
        assert!(Sink::new(&["natu", ""]).is_err());
        assert!(Sink::new(&["natu"]).unwrap().with_capacity(-1.0).is_err());
    }
}
