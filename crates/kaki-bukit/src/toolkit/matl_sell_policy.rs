// PROVENANCE
//   Upstream project: CYCLUS <https://github.com/cyclus/cyclus>
//   Upstream files:   src/toolkit/matl_sell_policy.h, src/toolkit/matl_sell_policy.cc,
//                     src/toolkit/matl_sell_policy.cycpp.h, src/package.cc
//                     (Package::GetFillMass, TransportUnit::MaxShippablePackages
//                     for the default package and transport unit)
//   Upstream commit:  d4faab7ce0566ccb8febfcf50915cdeedee59db0
//   Upstream licence: BSD-3-Clause
//   Copyright (c) 2010-2016, University of Wisconsin Computational Nuclear
//   Engineering Research Group. All rights reserved.
//
//   Independent Rust translation, (C) 2026 Theodore Ong and the outram-park
//   contributors, AGPL-3.0-only. Relicensing is ONE-WAY.

//! Semi-automatic selling from one material buffer: upstream
//! `MatlSellPolicy`.
//!
//! Each step the policy bids the buffer's contents, up to a throughput, on
//! every request for the commodities it was [`set`](MatlSellPolicy::set) to;
//! when it wins, it pops the matched quantity from the buffer. With a positive
//! `quantize` the bids are exclusive and integral multiples of it.
//!
//! # Differences from upstream
//!
//! - **A component, not a registered trader**, exactly as for
//!   [`MatlBuyPolicy`](super::matl_buy_policy::MatlBuyPolicy).
//! - **Packaging and transport units are not ported** (`docs/port-notes.md`).
//!   Only upstream's defaults — package `"unpackaged"`, transport unit
//!   `"unrestricted"` — are accepted; any other name is refused at
//!   [`init`](MatlSellPolicy::init). Under those defaults upstream's
//!   `GetFillMass(qty)` is the single bid `[qty]` and every bid is shippable,
//!   which is what this port does.
//! - Upstream always returns its bid portfolio, even when no bid was added to
//!   it; an empty portfolio carries no arcs, so this port omits it.
//!
//! Quantities are kilograms.

use alloc::collections::BTreeSet;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::agent::AgentId;
use crate::comp_math;
use crate::composition::AtomicMasses;
use crate::error::{CyclusError, Result};
use crate::exchange::{BidPortfolio, CapacityConstraint};
use crate::limits::{EPS, EPS_RSRC};
use crate::material::Material;
use crate::resource::Resource;
use crate::toolkit::res_buf::{squash_all, ResBuf};

use crate::agents::{CommodRequests, Order};

/// Upstream `Package::unpackaged_name()`.
pub const UNPACKAGED: &str = "unpackaged";
/// Upstream `TransportUnit::unrestricted_name()`.
pub const UNRESTRICTED: &str = "unrestricted";

/// A sell policy for one material buffer. Upstream `MatlSellPolicy`.
#[derive(Debug, Clone, PartialEq)]
pub struct MatlSellPolicy {
    commods: BTreeSet<String>,
    quantize: f64,
    throughput: f64,
    ignore_comp: bool,
}

impl Default for MatlSellPolicy {
    fn default() -> Self {
        Self::new()
    }
}

impl MatlSellPolicy {
    /// Upstream's constructor defaults: no quantize, unbounded throughput,
    /// offer the buffer's own composition.
    #[must_use]
    pub fn new() -> Self {
        Self {
            commods: BTreeSet::new(),
            quantize: 0.0,
            throughput: f64::MAX,
            ignore_comp: false,
        }
    }

    /// Upstream `Init(manager, buf, name, throughput, ignore_comp, quantize,
    /// package, transport_unit)`.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if `quantize` or `throughput` is negative, or if
    /// a package or transport unit other than the defaults is named.
    pub fn init(
        &mut self,
        throughput: f64,
        ignore_comp: bool,
        quantize: f64,
        package: &str,
        transport_unit: &str,
    ) -> Result<()> {
        if quantize < 0.0 {
            return Err(CyclusError::Value("sell policy quantize cannot be negative"));
        }
        if throughput < 0.0 {
            return Err(CyclusError::Value("sell policy throughput cannot be negative"));
        }
        if package != UNPACKAGED {
            return Err(CyclusError::Value(
                "packages are not ported; only the default 'unpackaged' is accepted",
            ));
        }
        if transport_unit != UNRESTRICTED {
            return Err(CyclusError::Value(
                "transport units are not ported; only the default 'unrestricted' is accepted",
            ));
        }
        self.quantize = quantize;
        self.throughput = throughput;
        self.ignore_comp = ignore_comp;
        Ok(())
    }

    /// Adds a commodity to bid on. Upstream `Set`.
    pub fn set(&mut self, commod: &str) {
        self.commods.insert(commod.to_string());
    }

    /// Whether bids are exclusive. Upstream `Excl`.
    #[must_use]
    pub fn excl(&self) -> bool {
        self.quantize > 0.0
    }

    /// The most that may be offered this step, in kg. Upstream `Limit`.
    #[must_use]
    pub fn limit(&self, buf: &ResBuf) -> f64 {
        let bcap = buf.quantity();
        #[allow(clippy::cast_possible_truncation)]
        let limit = if self.excl() {
            // quantize_ * static_cast<int>(std::floor(bcap / quantize_)); the
            // operand is non-negative, so truncation is the floor.
            self.quantize * f64::from((bcap / self.quantize) as i32)
        } else {
            bcap
        };
        if limit < self.throughput {
            limit
        } else {
            self.throughput
        }
    }

    /// The bids for this step. Upstream `GetMatlBids`.
    ///
    /// # Errors
    ///
    /// Whatever building a material or bid rejects.
    pub fn bids(
        &self,
        me: AgentId,
        buf: &ResBuf,
        commod_requests: &CommodRequests,
    ) -> Result<Option<BidPortfolio>> {
        let limit = self.limit(buf);
        if buf.is_empty() || buf.quantity() < EPS || limit < EPS {
            return Ok(None);
        }
        let mut port = BidPortfolio::new();
        let excl = self.excl();
        for commod in &self.commods {
            let Some(requests) = commod_requests.get(commod) else {
                continue;
            };
            for (rid, req) in requests {
                let rq = req.quantity();
                let qty = if limit < rq { limit } else { rq };
                let mut bids: Vec<f64> = Vec::new();
                if excl {
                    #[allow(clippy::cast_possible_truncation)]
                    let n_full = (qty / self.quantize) as i32;
                    for _ in 0..n_full {
                        bids.push(self.quantize);
                    }
                } else if qty > 0.0 {
                    // Package::GetFillMass under the default package
                    // (fill_min 0, fill_max DBL_MAX, "first"): one package of
                    // the whole quantity.
                    bids.push(qty);
                }
                let peek_comp = match buf.peek() {
                    Ok(r) => match r.as_material() {
                        Some(m) => m.comp().clone(),
                        None => {
                            return Err(CyclusError::Value(
                                "a material sell policy's buffer holds a product",
                            ));
                        }
                    },
                    Err(e) => return Err(e),
                };
                for b in bids {
                    let comp = if self.ignore_comp {
                        match req.target().as_material() {
                            Some(m) => m.comp().clone(),
                            None => {
                                return Err(CyclusError::Value(
                                    "a material sell policy cannot answer a product request",
                                ));
                            }
                        }
                    } else {
                        peek_comp.clone()
                    };
                    let offer = match Material::new(b, comp) {
                        Ok(m) => Resource::from(m),
                        Err(e) => return Err(e),
                    };
                    match port.bid(*rid, offer, me, excl) {
                        Ok(_) => {}
                        Err(e) => return Err(e),
                    }
                }
            }
        }
        if port.bids().is_empty() {
            return Ok(None);
        }
        match CapacityConstraint::new(limit) {
            Ok(c) => port.add_constraint(c),
            Err(e) => return Err(e),
        }
        Ok(Some(port))
    }

    /// Pops the matched material for each order. Upstream `GetMatlTrades`.
    ///
    /// Each order pops `Pop(amt, eps_rsrc)` from `buf`, which squashes the
    /// popped pieces into one material (hence `masses`).
    ///
    /// # Errors
    ///
    /// Whatever the buffer pop or the squash reports.
    pub fn trades(
        &self,
        buf: &mut ResBuf,
        orders: &[Order],
        masses: &AtomicMasses,
    ) -> Result<Vec<Resource>> {
        let mut out = Vec::with_capacity(orders.len());
        for o in orders {
            let pieces = match buf.pop_qty_eps(o.trade.amt, EPS_RSRC) {
                Ok(v) => v,
                Err(e) => return Err(e),
            };
            let mut mat = match squash_all(pieces, masses) {
                Ok(r) => r,
                Err(e) => return Err(e),
            };
            if self.ignore_comp {
                if let (Some(target), Some(m)) = (o.target.as_material(), mat.as_material_mut()) {
                    let same = match comp_math::almost_eq(target.comp().mass(), m.comp().mass(), EPS_RSRC) {
                        Ok(b) => b,
                        Err(e) => return Err(e),
                    };
                    if same {
                        let t = m.prev_decay_time();
                        m.transmute(target.comp().clone(), t);
                    }
                }
            }
            out.push(mat);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::comp_math::CompMap;
    use crate::composition::Composition;
    use crate::exchange::{Request, RequestId};
    use crate::nuclide::nuc;

    fn comp() -> Composition {
        let m: CompMap = [(nuc::U235, 0.04), (nuc::U238, 0.96)].into_iter().collect();
        match Composition::from_mass(m, &AtomicMasses::MassNumber) {
            Ok(c) => c,
            Err(e) => panic!("{e:?}"),
        }
    }

    #[test]
    fn quantized_bids_are_integral_and_exclusive() {
        let mut p = MatlSellPolicy::new();
        match p.init(f64::MAX, false, 3.0, UNPACKAGED, UNRESTRICTED) {
            Ok(()) => {}
            Err(e) => panic!("{e:?}"),
        }
        p.set("s");
        let mut buf = ResBuf::new();
        match buf.push(Resource::from(match Material::new(7.0, comp()) {
            Ok(m) => m,
            Err(e) => panic!("{e:?}"),
        })) {
            Ok(()) => {}
            Err(e) => panic!("{e:?}"),
        }
        assert_eq!(p.limit(&buf), 6.0);
        let target = Resource::from(match Material::new(10.0, comp()) {
            Ok(m) => m,
            Err(e) => panic!("{e:?}"),
        });
        let req = match Request::simple(target, AgentId(1), "s") {
            Ok(r) => r,
            Err(e) => panic!("{e:?}"),
        };
        let mut reqs = CommodRequests::new();
        reqs.insert("s".to_string(), alloc::vec![(RequestId { portfolio: 0, index: 0 }, req)]);
        let port = match p.bids(AgentId(0), &buf, &reqs) {
            Ok(Some(p)) => p,
            Ok(None) => panic!("expected bids"),
            Err(e) => panic!("{e:?}"),
        };
        assert_eq!(port.bids().len(), 2);
        assert!(port.bids()[0].exclusive());
        assert_eq!(port.bids()[0].quantity(), 3.0);
    }

    #[test]
    fn a_non_default_package_is_refused() {
        let mut p = MatlSellPolicy::new();
        assert!(p.init(1.0, false, 0.0, "crate", UNRESTRICTED).is_err());
        assert!(p.init(1.0, false, 0.0, UNPACKAGED, "truck").is_err());
    }
}
