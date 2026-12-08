// PROVENANCE
//   Upstream project: CYCAMORE <https://github.com/cyclus/cycamore>
//   Upstream file:    src/conversion.h, src/conversion.cc
//   Upstream commit:  fee8c80190e0b91dafccae6b1a3129dc544441e8
//   Upstream licence: BSD-3-Clause
//   Copyright (c) 2010-2016, University of Wisconsin Computational Nuclear
//   Engineering Research Group. All rights reserved.
//
//   Independent Rust translation, (C) 2026 Theodore Ong and the outram-park
//   contributors, AGPL-3.0-only. Relicensing is ONE-WAY.

//! A conversion facility: moves a fixed throughput per step from an input
//! buffer to an output buffer and offers it as another commodity.
//!
//! Upstream `cycamore::Conversion`. The composition is passed through
//! unchanged — upstream converts the commodity name, not the material. Both
//! buffers are **bulk** buffers (`ResBuf<Material>(true)`): every push into a
//! non-empty one is absorbed into the single object it holds, so every
//! delivery blends into what is already there
//! ([`ResBuf::push_bulk`](crate::toolkit::res_buf::ResBuf::push_bulk)).
//!
//! An upstream quirk reproduced on purpose: with a throughput of 0, `Convert`
//! pops 0 kg from a non-empty input, and `Squash` of the empty result throws
//! "cannot squash zero resources together", which aborts CYCLUS. The port
//! fails the same step with an error rather than running on.

use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::agent::AgentId;
use crate::comp_math::CompMap;
use crate::composition::{AtomicMasses, Composition};
use crate::context::Context;
use crate::error::{CyclusError, Result};
use crate::exchange::{BidPortfolio, CapacityConstraint, RequestPortfolio, DEFAULT_PREF};
use crate::limits::CY_LARGE_DOUBLE;
use crate::material::Material;
use crate::resource::Resource;
use crate::toolkit::res_buf::{squash_all, ResBuf};

use super::{CommodRequests, Delivery, Facility, Order};

/// Upstream `cycamore::Conversion`.
#[derive(Debug, Clone, PartialEq)]
pub struct Conversion {
    incommods: Vec<String>,
    outcommod: String,
    throughput: f64,
    input: ResBuf,
    output: ResBuf,
}

impl Conversion {
    /// A conversion of `incommods` into `outcommod` with upstream's defaults
    /// (throughput and input capacity `CY_LARGE_DOUBLE`).
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if a commodity list or name is empty.
    pub fn new(incommods: &[&str], outcommod: &str) -> Result<Self> {
        if incommods.is_empty() || incommods.iter().any(|c| c.is_empty()) || outcommod.is_empty() {
            return Err(CyclusError::Value(
                "a conversion needs input commodities and an output commodity",
            ));
        }
        let input = match ResBuf::with_capacity(CY_LARGE_DOUBLE) {
            Ok(b) => b,
            Err(e) => return Err(e),
        };
        Ok(Self {
            incommods: incommods.iter().map(|s| (*s).to_string()).collect(),
            outcommod: outcommod.to_string(),
            throughput: CY_LARGE_DOUBLE,
            input,
            output: ResBuf::new(),
        })
    }

    /// Upstream `throughput`, kg converted per step.
    #[must_use]
    pub fn with_throughput(mut self, kg: f64) -> Self {
        self.throughput = kg;
        self
    }

    /// Upstream `input_capacity`, kg.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if negative.
    pub fn with_input_capacity(mut self, kg: f64) -> Result<Self> {
        match self.input.set_capacity(kg) {
            Ok(()) => Ok(self),
            Err(e) => Err(e),
        }
    }

    /// Kilograms waiting in the input buffer.
    #[must_use]
    pub fn input_quantity(&self) -> f64 {
        self.input.quantity()
    }

    /// Upstream `AvailableFeedstockCapacity`.
    #[must_use]
    pub fn available_feedstock_capacity(&self) -> f64 {
        self.input.capacity() - self.input.quantity()
    }

    /// Upstream `Convert`.
    fn convert(&mut self, masses: &AtomicMasses) -> Result<()> {
        if !(self.input.quantity() > 0.0) {
            return Ok(());
        }
        let iq = self.input.quantity();
        let qty = if self.throughput < iq { self.throughput } else { iq };
        let pieces = match self.input.pop_qty(qty) {
            Ok(v) => v,
            Err(e) => return Err(e),
        };
        let m = match squash_all(pieces, masses) {
            Ok(r) => r,
            Err(_) => return Err(CyclusError::Generic("cannot squash zero resources together")),
        };
        match self.output.push_bulk(m, masses) {
            Ok(()) => Ok(()),
            Err(rej) => Err(CyclusError::from(rej)),
        }
    }
}

impl Facility for Conversion {
    /// Upstream `Tick`: convert.
    fn tick(&mut self, _ctx: &mut Context) -> Result<()> {
        // Absorb needs masses only for the atom basis.
        self.convert(&AtomicMasses::MassNumber)
    }

    /// Upstream `GetMatlRequests`: one blank-composition request per input
    /// commodity for the free input capacity, under a capacity constraint of
    /// the same size.
    fn material_requests(&mut self, _ctx: &mut Context, me: AgentId) -> Result<Vec<RequestPortfolio>> {
        let available = self.available_feedstock_capacity();
        if available <= 0.0 {
            return Ok(Vec::new());
        }
        let blank = match Composition::from_mass(CompMap::new(), &AtomicMasses::MassNumber) {
            Ok(c) => c,
            Err(e) => return Err(e),
        };
        let mat = match Material::new(available, blank) {
            Ok(m) => Resource::from(m),
            Err(e) => return Err(e),
        };
        let mut port = RequestPortfolio::new();
        for c in &self.incommods {
            match port.request(mat.clone(), me, c, DEFAULT_PREF, false) {
                Ok(_) => {}
                Err(e) => return Err(e),
            }
        }
        match CapacityConstraint::new(available) {
            Ok(cc) => port.add_constraint(cc),
            Err(e) => return Err(e),
        }
        Ok(alloc::vec![port])
    }

    /// Upstream `GetMatlBids`: `min(output, requested)` per request, under a
    /// constraint of the output quantity.
    fn material_bids(
        &mut self,
        _ctx: &mut Context,
        me: AgentId,
        commod_requests: &CommodRequests,
    ) -> Result<Vec<BidPortfolio>> {
        if self.output.quantity() <= 0.0 {
            return Ok(Vec::new());
        }
        let Some(requests) = commod_requests.get(&self.outcommod) else {
            return Ok(Vec::new());
        };
        let comp = match self.output.peek() {
            Ok(r) => match r.as_material() {
                Some(m) => m.comp().clone(),
                None => return Err(CyclusError::Value("conversion output holds a product")),
            },
            Err(e) => return Err(e),
        };
        let mut port = BidPortfolio::new();
        for (rid, req) in requests {
            let available = self.output.quantity();
            let requested = req.quantity();
            let offer_qty = if requested < available { requested } else { available };
            if offer_qty > 0.0 {
                let offer = match Material::new(offer_qty, comp.clone()) {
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
        match CapacityConstraint::new(self.output.quantity()) {
            Ok(cc) => port.add_constraint(cc),
            Err(e) => return Err(e),
        }
        Ok(alloc::vec![port])
    }

    /// Upstream `GetMatlTrades`: `output.Pop(amt)` per trade (no tolerance).
    fn respond_to_trades(
        &mut self,
        _ctx: &mut Context,
        orders: &[Order],
        masses: &AtomicMasses,
    ) -> Result<Vec<Resource>> {
        let mut out = Vec::with_capacity(orders.len());
        for o in orders {
            let pieces = match self.output.pop_qty(o.trade.amt) {
                Ok(v) => v,
                Err(e) => return Err(e),
            };
            match squash_all(pieces, masses) {
                Ok(r) => out.push(r),
                Err(e) => return Err(e),
            }
        }
        Ok(out)
    }

    /// Upstream `AcceptMatlTrades`: bulk push into the input.
    fn accept_trades(
        &mut self,
        _ctx: &mut Context,
        deliveries: Vec<Delivery>,
        masses: &AtomicMasses,
    ) -> Result<()> {
        for d in deliveries {
            match self.input.push_bulk(d.resource, masses) {
                Ok(()) => {}
                Err(rej) => return Err(CyclusError::from(rej)),
            }
        }
        Ok(())
    }

    fn summary(&self) -> String {
        let mut s = String::from("Conversion into ");
        s.push_str(&self.outcommod);
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::SimInfo;

    #[test]
    fn zero_throughput_fails_like_upstream_squash() {
        let mut ctx = match Context::new(SimInfo::new(3)) {
            Ok(c) => c,
            Err(e) => panic!("{e:?}"),
        };
        let mut c = match Conversion::new(&["u"], "v") {
            Ok(c) => c.with_throughput(0.0),
            Err(e) => panic!("{e:?}"),
        };
        // An empty input converts nothing and is fine.
        assert!(c.tick(&mut ctx).is_ok());
        let blank = match Composition::from_mass(CompMap::new(), &AtomicMasses::MassNumber) {
            Ok(b) => b,
            Err(e) => panic!("{e:?}"),
        };
        let m = match Material::new(5.0, blank) {
            Ok(m) => Resource::from(m),
            Err(e) => panic!("{e:?}"),
        };
        match c.input.push_bulk(m, &AtomicMasses::MassNumber) {
            Ok(()) => {}
            Err(e) => panic!("{e:?}"),
        }
        assert_eq!(
            c.tick(&mut ctx),
            Err(CyclusError::Generic("cannot squash zero resources together"))
        );
        assert!(Conversion::new(&[], "v").is_err());
    }
}
