// PROVENANCE
//   Upstream project: CYCAMORE <https://github.com/cyclus/cycamore>
//   Upstream file:    src/source.h, src/source.cc
//   Upstream commit:  fee8c80190e0b91dafccae6b1a3129dc544441e8
//   Upstream licence: BSD-3-Clause
//   Copyright (c) 2010-2016, University of Wisconsin Computational Nuclear
//   Engineering Research Group. All rights reserved.
//
//   Independent Rust translation, (C) 2026 Theodore Ong and the outram-park
//   contributors, GPL-3.0-only. Relicensing is ONE-WAY.

//! A material source: the upstream end of a fuel cycle.
//!
//! A mine, or anything else that supplies material without consuming any. It
//! offers a single commodity, limited by a per-time-step **throughput** and a
//! lifetime **inventory**, both of which default to unbounded.

use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::agent::AgentId;
use crate::comp_math::CompMap;
use crate::composition::{AtomicMasses, Composition};
use crate::context::Context;
use crate::error::{CyclusError, Result};
use crate::exchange::{BidPortfolio, CapacityConstraint};
use crate::limits::UNLIMITED;
use crate::material::Material;
use crate::package::{count_as_i32, UNPACKAGED, UNRESTRICTED};
use crate::resource::Resource;
use crate::toolkit::res_buf::{squash_all, ResBuf};
use crate::toolkit::commodity::{CommodInfo, Commodity, CommodityProducer};

use super::{CommodRequests, Delivery, Facility, Order};

/// A facility that supplies one commodity and requests nothing.
///
/// # Composition behaviour
///
/// Upstream: if `outrecipe` is set the source supplies that composition; if it
/// is empty the source supplies **exactly the composition the requester asked
/// for**. Both are reproduced. The second is what makes a `Source` usable as a
/// generic "material appears here" stub in a test deck.
#[derive(Debug, Clone, PartialEq)]
pub struct Source {
    outcommod: String,
    outrecipe: Option<String>,
    throughput: f64,
    inventory_size: f64,
    supplied: f64,
    /// Upstream `inventory`: one material of `inventory_size` pushed at
    /// `Build`, popped per trade, with unpackageable remainders pushed back
    /// (gh:#2017). Its composition is irrelevant to every output (responses
    /// take the recipe or the requested composition), so it is empty.
    inventory: ResBuf,
    /// Upstream `package` (default `"unpackaged"`).
    package: String,
    /// Upstream `transport_unit` (default `"unrestricted"`).
    transport_unit: String,
}

/// A buffer holding one material of `kg`: upstream `Build`'s inventory.
fn full_inventory(kg: f64) -> Result<ResBuf> {
    let blank = match Composition::from_mass(CompMap::new(), &AtomicMasses::MassNumber) {
        Ok(c) => c,
        Err(e) => return Err(e),
    };
    let m = match Material::new(kg, blank) {
        Ok(m) => m,
        Err(e) => return Err(e),
    };
    let mut buf = ResBuf::new();
    match buf.push(Resource::from(m)) {
        Ok(()) => Ok(buf),
        Err(rejected) => Err(CyclusError::from(rejected)),
    }
}

impl Source {
    /// A source of `outcommod` with unbounded throughput and inventory.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if `outcommod` is empty.
    pub fn new(outcommod: &str) -> Result<Self> {
        if outcommod.is_empty() {
            return Err(CyclusError::Value("a source needs an output commodity"));
        }
        let inventory = match full_inventory(UNLIMITED) {
            Ok(b) => b,
            Err(e) => return Err(e),
        };
        Ok(Self {
            outcommod: outcommod.to_string(),
            outrecipe: None,
            throughput: UNLIMITED,
            inventory_size: UNLIMITED,
            supplied: 0.0,
            inventory,
            package: UNPACKAGED.to_string(),
            transport_unit: UNRESTRICTED.to_string(),
        })
    }

    /// Sets the maximum mass supplied per time step, in kilograms.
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

    /// Sets the total mass this source can ever supply, in kilograms.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if negative.
    pub fn with_inventory(mut self, kg: f64) -> Result<Self> {
        if kg < 0.0 {
            return Err(CyclusError::Value("inventory size cannot be negative"));
        }
        self.inventory_size = kg;
        self.inventory = match full_inventory(kg) {
            Ok(b) => b,
            Err(e) => return Err(e),
        };
        Ok(self)
    }

    /// Offers and ships in packages of `package`, at most as many as
    /// `transport_unit` allows per step: upstream's `package` and
    /// `transport_unit` parameters. Both are looked up on the [`Context`] at
    /// each bid and trade, as upstream does (gh:#2017).
    #[must_use]
    pub fn with_packaging(mut self, package: &str, transport_unit: &str) -> Self {
        self.package = package.to_string();
        self.transport_unit = transport_unit.to_string();
        self
    }

    /// Supplies this named recipe instead of the requested composition.
    #[must_use]
    pub fn with_recipe(mut self, recipe: &str) -> Self {
        self.outrecipe = Some(recipe.to_string());
        self
    }

    /// The commodity supplied.
    #[must_use]
    pub fn outcommod(&self) -> &str {
        &self.outcommod
    }

    /// Total mass shipped so far, in kilograms (not an upstream member).
    #[must_use]
    pub fn supplied(&self) -> f64 {
        self.supplied
    }

    /// Mass still available over the source's lifetime, in kilograms:
    /// upstream `inventory.quantity()`.
    ///
    /// ~~`inventory_size − supplied`, with [`UNLIMITED`] special-cased.~~
    /// **CORRECTED 2026-12-01 (gh:#2017):** the running total of upstream's
    /// inventory buffer, which packaging remainders are pushed back onto; the
    /// subtraction order is upstream's, so it agrees bit for bit. An
    /// [`UNLIMITED`] inventory stays [`UNLIMITED`] because `f64::MAX - q`
    /// rounds back to `f64::MAX` for any trade-sized `q`.
    #[must_use]
    pub fn remaining(&self) -> f64 {
        self.inventory.quantity()
    }

    /// The most this source may supply this step: upstream's
    /// `max_qty = std::min(throughput, inventory.quantity())`.
    #[must_use]
    pub fn max_qty(&self) -> f64 {
        let r = self.remaining();
        if r < self.throughput {
            r
        } else {
            self.throughput
        }
    }

    /// What this source produces, for a `CommodityProducerManager` or a
    /// `Builder` (`DeployInst`, `ManagerInst`, `GrowthRegion`). Upstream
    /// `Source::InitFrom` registers `outcommod` with
    /// `CommodInfo(throughput, throughput)`: the capacity **and the cost**
    /// are both the throughput, in kilograms per step.
    #[must_use]
    pub fn commodity_producer(&self) -> CommodityProducer {
        let mut p = CommodityProducer::new();
        p.add_with(
            &Commodity::new(&self.outcommod),
            CommodInfo::new(self.throughput, self.throughput),
        );
        p
    }

    /// The composition to offer against a request for `target`.
    fn offer_comp(&self, ctx: &Context, target: &Resource) -> Result<Composition> {
        match &self.outrecipe {
            Some(name) => Ok(ctx.recipe(name)?.clone()),
            None => target
                .as_material()
                .map(|m| m.comp().clone())
                .ok_or(CyclusError::Value(
                    "a source with no recipe can only answer material requests",
                )),
        }
    }
}

impl Facility for Source {
    /// Bids on every request for [`outcommod`](Source::outcommod), up to
    /// [`max_qty`](Source::max_qty).
    ///
    /// The portfolio carries one [`CapacityConstraint`] at `max_qty`, which is
    /// what stops the solver from matching more than this step's throughput
    /// across several requesters — the bids themselves are each sized to their
    /// own request, so without the constraint they could sum above it. That is
    /// upstream's arrangement exactly.
    fn material_bids(
        &mut self,
        ctx: &mut Context,
        me: AgentId,
        commod_requests: &CommodRequests,
    ) -> Result<Vec<BidPortfolio>> {
        let max_qty = self.max_qty();
        if max_qty < ctx.sim_info().eps {
            return Ok(Vec::new());
        }
        let Some(requests) = commod_requests.get(&self.outcommod) else {
            return Ok(Vec::new());
        };

        // Owned copies: a random package then draws from `ctx`'s stream.
        let package = match ctx.package(&self.package) {
            Ok(p) => p.clone(),
            Err(e) => return Err(e),
        };
        let tu = match ctx.transport_unit(&self.transport_unit) {
            Ok(t) => t.clone(),
            Err(e) => return Err(e),
        };
        let mut port = BidPortfolio::new();
        for (rid, req) in requests {
            let qty = if max_qty < req.quantity() {
                max_qty
            } else {
                req.quantity()
            };
            // ~~`if qty < EPS { continue; }`, then one bid of `qty`.~~
            // CORRECTED 2026-12-01 (gh:#2017): upstream has no such skip; it
            // bids the package fills of `qty`, cut to what the transport unit
            // can ship.
            let mut bids = match package.get_fill_mass(qty, ctx.rng_mut()) {
                Ok(b) => b,
                Err(e) => return Err(e),
            };
            let shippable = match tu.max_shippable_packages(count_as_i32(bids.len())) {
                Ok(n) => n,
                Err(e) => return Err(e),
            };
            if let Ok(n) = usize::try_from(shippable) {
                if n < bids.len() {
                    bids.truncate(n);
                }
            }
            for b in bids {
                let comp = match self.offer_comp(ctx, req.target()) {
                    Ok(c) => c,
                    Err(e) => return Err(e),
                };
                let offer = match Material::new(b, comp) {
                    Ok(m) => Resource::from(m),
                    Err(e) => return Err(e),
                };
                match port.bid(*rid, offer, me, false) {
                    Ok(_) => {}
                    Err(e) => return Err(e),
                }
            }
        }
        if port.bids().is_empty() {
            return Ok(Vec::new());
        }
        port.add_constraint(CapacityConstraint::new(max_qty)?);
        Ok(alloc::vec![port])
    }

    /// Pops each matched quantity from the inventory and ships it packaged.
    /// Upstream `Source::GetMatlTrades`.
    ///
    /// Orders are answered only while `MaxShippablePackages(orders)` lasts
    /// (the rest get no response, so the result may be a prefix of `orders`).
    /// Each popped quantity is packaged; the first package ships, a remainder
    /// above `eps()` goes back onto the inventory, and if nothing could be
    /// packaged an empty material ships (the exchange does not record it).
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if an order exceeds the inventory (upstream
    /// `ResBuf::Pop` throws: the capacity constraint failed to bind), or
    /// whatever the packaging reports.
    fn respond_to_trades(
        &mut self,
        ctx: &mut Context,
        orders: &[Order],
        masses: &AtomicMasses,
    ) -> Result<Vec<Resource>> {
        // Owned copies: a random package then draws from `ctx`'s stream.
        let package = match ctx.package(&self.package) {
            Ok(p) => p.clone(),
            Err(e) => return Err(e),
        };
        let tu = match ctx.transport_unit(&self.transport_unit) {
            Ok(t) => t.clone(),
            Err(e) => return Err(e),
        };
        let mut shippable_trades = match tu.max_shippable_packages(count_as_i32(orders.len())) {
            Ok(n) => n,
            Err(e) => return Err(e),
        };
        let mut out = Vec::with_capacity(orders.len());
        for o in orders {
            if shippable_trades <= 0 {
                continue;
            }
            let pieces = match self.inventory.pop_qty(o.trade.amt) {
                Ok(v) => v,
                Err(e) => return Err(e),
            };
            let mut m = match squash_all(pieces, masses) {
                Ok(r) => r,
                Err(e) => return Err(e),
            };
            let m_pkgd = match m.package(&package, ctx.rng_mut()) {
                Ok(v) => v,
                Err(e) => return Err(e),
            };
            if m.quantity() > ctx.sim_info().eps {
                // return the unpackaged excess to the inventory
                match self.inventory.push(m) {
                    Ok(()) => {}
                    Err(rejected) => return Err(CyclusError::from(rejected)),
                }
            }
            let comp = match self.offer_comp(ctx, &o.target) {
                Ok(c) => c,
                Err(e) => return Err(e),
            };
            let response = match m_pkgd.into_iter().next() {
                Some(first) => {
                    shippable_trades -= 1;
                    let mut first = match first.into_material() {
                        Ok(x) => x,
                        Err(e) => return Err(e),
                    };
                    // The recipe (the inventory's composition upstream) or,
                    // with no recipe, upstream's Transmute to the requested
                    // composition. Inventory pieces are never decayed, so
                    // `now` 0 leaves the decay time where Material::new puts
                    // it.
                    first.transmute(comp, 0);
                    first
                }
                None => match Material::new(0.0, comp) {
                    Ok(x) => x,
                    Err(e) => return Err(e),
                },
            };
            self.supplied += response.quantity();
            out.push(Resource::from(response));
        }
        Ok(out)
    }

    /// A source never receives anything.
    ///
    /// # Errors
    ///
    /// [`CyclusError::State`] if handed a delivery, which would mean the
    /// driver matched it as a requester — it never posts requests, so this
    /// cannot happen through the protocol.
    fn accept_trades(
        &mut self,
        _ctx: &mut Context,
        deliveries: Vec<Delivery>,
        _masses: &AtomicMasses,
    ) -> Result<()> {
        if deliveries.is_empty() {
            Ok(())
        } else {
            Err(CyclusError::State("a source cannot receive material"))
        }
    }

    // ~~`check_decommission`: retires once the lifetime inventory is
    // exhausted.~~ REMOVED 2026-12-01 (gh:#2012): upstream `Source` overrides
    // neither `CheckDecommissionCondition` nor `Decision`, so an exhausted
    // source stays in the simulation, bidding nothing. Checked against CYCLUS
    // at the pins: `cycamore_differential` case `d15_exhausted_source_stays`
    // has no `AgentExit` row for the source. The trait defaults (no
    // self-decommissioning, decommission condition true) are upstream's.

    fn summary(&self) -> String {
        let mut s = String::from("Source supplying ");
        s.push_str(&self.outcommod);
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::comp_math::CompMap;
    use crate::exchange::{Request, RequestId};
    use crate::nuclide::nuc;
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

    fn requests_for(commod: &str, qty: f64) -> CommodRequests {
        let target = Resource::from(Material::new(qty, natural_u()).unwrap());
        let req = Request::simple(target, AgentId(1), commod).unwrap();
        let mut m = CommodRequests::new();
        m.insert(
            commod.to_string(),
            vec![(
                RequestId {
                    portfolio: 0,
                    index: 0,
                },
                req,
            )],
        );
        m
    }

    #[test]
    fn bids_the_requested_quantity_when_unconstrained() {
        let mut s = Source::new("natu").unwrap().with_recipe("natural_u");
        let ports = s
            .material_bids(&mut ctx(), AgentId(0), &requests_for("natu", 100.0))
            .unwrap();
        assert_eq!(ports.len(), 1);
        assert_eq!(ports[0].bids().len(), 1);
        assert_eq!(ports[0].bids()[0].quantity(), 100.0);
    }

    #[test]
    fn throughput_caps_the_bid() {
        let mut s = Source::new("natu")
            .unwrap()
            .with_recipe("natural_u")
            .with_throughput(30.0)
            .unwrap();
        let ports = s
            .material_bids(&mut ctx(), AgentId(0), &requests_for("natu", 100.0))
            .unwrap();
        assert_eq!(ports[0].bids()[0].quantity(), 30.0);
        // And the portfolio constraint binds at the same value.
        assert_eq!(ports[0].constraints().len(), 1);
    }

    #[test]
    fn does_not_bid_on_a_commodity_it_does_not_supply() {
        let mut s = Source::new("natu").unwrap().with_recipe("natural_u");
        let ports = s
            .material_bids(&mut ctx(), AgentId(0), &requests_for("spent_uox", 100.0))
            .unwrap();
        assert!(ports.is_empty());
    }

    #[test]
    fn with_no_recipe_it_supplies_the_requested_composition() {
        let mut s = Source::new("natu").unwrap();
        let mut c = ctx();
        let reqs = requests_for("natu", 10.0);
        let ports = s.material_bids(&mut c, AgentId(0), &reqs).unwrap();
        let offered = ports[0].bids()[0].offer().as_material().unwrap();
        assert!((offered.comp().mass_frac(nuc::U235) - 0.00711).abs() < 1e-12);
    }

    #[test]
    fn a_finite_inventory_depletes_and_then_retires_the_source() {
        let mut c = ctx();
        let mut s = Source::new("natu")
            .unwrap()
            .with_recipe("natural_u")
            .with_inventory(50.0)
            .unwrap();
        assert_eq!(s.max_qty(), 50.0);

        let order = Order {
            trade: crate::exchange::Trade::new(
                RequestId {
                    portfolio: 0,
                    index: 0,
                },
                crate::exchange::BidId {
                    portfolio: 0,
                    index: 0,
                },
                50.0,
            ),
            commodity: "natu".to_string(),
            target: Resource::from(Material::new(50.0, natural_u()).unwrap()),
        };
        let got = s.respond_to_trades(&mut c, &[order], &masses()).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].quantity(), 50.0);

        assert_eq!(s.supplied(), 50.0);
        assert_eq!(s.remaining(), 0.0);
        // ~~assert!(s.check_decommission(&c));~~ CORRECTED 2026-12-01
        // (gh:#2012): upstream never decommissions an exhausted source.
        assert!(!s.check_decommission(&c));

        // And it bids nothing further.
        let ports = s
            .material_bids(&mut c, AgentId(0), &requests_for("natu", 10.0))
            .unwrap();
        assert!(ports.is_empty());
    }

    #[test]
    fn an_unbounded_inventory_never_retires() {
        let c = ctx();
        let s = Source::new("natu").unwrap();
        assert_eq!(s.remaining(), UNLIMITED);
        assert!(!s.check_decommission(&c));
    }

    #[test]
    fn a_source_refuses_a_delivery() {
        let mut c = ctx();
        let mut s = Source::new("natu").unwrap();
        assert!(s.accept_trades(&mut c, vec![], &masses()).is_ok());
        let d = Delivery {
            trade: crate::exchange::Trade::new(
                RequestId {
                    portfolio: 0,
                    index: 0,
                },
                crate::exchange::BidId {
                    portfolio: 0,
                    index: 0,
                },
                1.0,
            ),
            commodity: "natu".to_string(),
            resource: Resource::from(Material::new(1.0, natural_u()).unwrap()),
        };
        assert!(s.accept_trades(&mut c, vec![d], &masses()).is_err());
    }

    #[test]
    fn rejects_an_empty_commodity_and_negative_limits() {
        assert!(Source::new("").is_err());
        assert!(Source::new("natu").unwrap().with_throughput(-1.0).is_err());
        assert!(Source::new("natu").unwrap().with_inventory(-1.0).is_err());
    }
}
