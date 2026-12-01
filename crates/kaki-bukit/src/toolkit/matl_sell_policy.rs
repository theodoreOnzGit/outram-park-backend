// PROVENANCE
//   Upstream project: CYCLUS <https://github.com/cyclus/cyclus>
//   Upstream files:   src/toolkit/matl_sell_policy.h, src/toolkit/matl_sell_policy.cc,
//                     src/toolkit/matl_sell_policy.cycpp.h (packaging, gh:#2017,
//                     through crate::package, the port of src/package.cc)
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
//! - ~~**Packaging and transport units are not ported** (`docs/port-notes.md`).
//!   Only upstream's defaults … are accepted; any other name is refused at
//!   [`init`](MatlSellPolicy::init).~~ **CORRECTED 2026-12-01 (gh:#2017):**
//!   packaging is ported. [`init_in_context`](MatlSellPolicy::init_in_context)
//!   looks the package and transport unit up on the [`Context`] (upstream
//!   `set_package` and `set_transport_unit`, with their quantize checks);
//!   bids are `Package::GetFillMass` pieces cut to `MaxShippablePackages`,
//!   and trades are packaged with the unpackageable remainder pushed back.
//!   [`init`](MatlSellPolicy::init), which has no context, still accepts only
//!   the default names (upstream, without a manager, silently keeps the
//!   defaults; refusing is a hardening).
//! - Upstream ships only the **first** package of a trade (`mat_pkgd[0]`) and
//!   drops any further ones, so that mass leaves the simulation. Bids are
//!   package-sized, so a trade is normally one package; the quirk is
//!   reproduced, not fixed.
//! - `GetMatlTrades` answers trades only while `MaxShippablePackages` of the
//!   trade count lasts; the rest get no response (nothing moves, no
//!   transaction), so [`trades`](MatlSellPolicy::trades) may return fewer
//!   resources than orders — always a prefix.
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
use crate::context::Context;
use crate::error::{CyclusError, Result};
use crate::exchange::{BidPortfolio, CapacityConstraint};
use crate::limits::{EPS, EPS_RSRC};
use crate::material::Material;
use crate::package::{count_as_i32, Package, PackageStrategy, TransportUnit};
use crate::random::RandomNumberGenerator;
use crate::resource::Resource;
use crate::toolkit::res_buf::{squash_all, ResBuf};

use crate::agents::{CommodRequests, Order};

/// Re-exported from [`package`](crate::package), where they now live.
pub use crate::package::{UNPACKAGED, UNRESTRICTED};

/// A sell policy for one material buffer. Upstream `MatlSellPolicy`.
#[derive(Debug, Clone, PartialEq)]
pub struct MatlSellPolicy {
    commods: BTreeSet<String>,
    quantize: f64,
    throughput: f64,
    ignore_comp: bool,
    package: Package,
    transport_unit: TransportUnit,
}

impl Default for MatlSellPolicy {
    fn default() -> Self {
        Self::new()
    }
}

impl MatlSellPolicy {
    /// Upstream's constructor defaults: no quantize, unbounded throughput,
    /// offer the buffer's own composition, unpackaged, unrestricted.
    #[must_use]
    pub fn new() -> Self {
        Self {
            commods: BTreeSet::new(),
            quantize: 0.0,
            throughput: f64::MAX,
            ignore_comp: false,
            package: Package::unpackaged(),
            transport_unit: TransportUnit::unrestricted(),
        }
    }

    /// Upstream `Init(manager, buf, name, throughput, ignore_comp, quantize,
    /// package, transport_unit)` for the default package and transport unit.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if `quantize` or `throughput` is negative, or if
    /// a package or transport unit other than the defaults is named (that
    /// needs [`init_in_context`](MatlSellPolicy::init_in_context)).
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
        if package != UNPACKAGED || transport_unit != UNRESTRICTED {
            return Err(CyclusError::Value(
                "a named package or transport unit needs the context: use init_in_context",
            ));
        }
        self.quantize = quantize;
        self.throughput = throughput;
        self.ignore_comp = ignore_comp;
        Ok(())
    }

    /// Upstream `Init(manager, buf, name, throughput, ignore_comp, quantize,
    /// package_name, transport_unit_name)` with a manager, so the package and
    /// transport unit are looked up on `ctx`. Upstream's order: quantize,
    /// throughput, ignore_comp, package, transport unit.
    ///
    /// # Errors
    ///
    /// As [`init`](MatlSellPolicy::init) for the numbers; then whatever
    /// [`set_package`](MatlSellPolicy::set_package) and
    /// [`set_transport_unit`](MatlSellPolicy::set_transport_unit) refuse.
    pub fn init_in_context(
        &mut self,
        ctx: &Context,
        throughput: f64,
        ignore_comp: bool,
        quantize: f64,
        package: &str,
        transport_unit: &str,
    ) -> Result<()> {
        if quantize < 0.0 {
            return Err(CyclusError::Value("sell policy quantize cannot be negative"));
        }
        self.quantize = quantize;
        if throughput < 0.0 {
            return Err(CyclusError::Value("sell policy throughput cannot be negative"));
        }
        self.throughput = throughput;
        self.ignore_comp = ignore_comp;
        match self.set_package(ctx, package) {
            Ok(()) => {}
            Err(e) => return Err(e),
        }
        self.set_transport_unit(ctx, transport_unit)
    }

    /// Upstream `set_package`: with a positive quantize and a named package,
    /// one quantize must fill exactly one package (`first`/`equal`), and the
    /// random strategies are refused.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Key`] for an unknown package; [`CyclusError::Value`] if
    /// the quantize is not one package. Upstream reads `fill.front()` of an
    /// empty fill list when the quantize is below `fill_min`, which is
    /// undefined behaviour; this port refuses it.
    pub fn set_package(&mut self, ctx: &Context, name: &str) -> Result<()> {
        let pkg = match ctx.package(name) {
            Ok(p) => p.clone(),
            Err(e) => return Err(e),
        };
        if self.quantize > 0.0 && pkg.name() != UNPACKAGED {
            match pkg.strategy() {
                PackageStrategy::First | PackageStrategy::Equal => {
                    let fill = match pkg.get_fill_mass_deterministic(self.quantize) {
                        Ok(f) => f,
                        Err(e) => return Err(e),
                    };
                    if fill.len() > 1 {
                        return Err(CyclusError::Value(
                            "quantize is not fully packagable based on fill min/max values",
                        ));
                    }
                    let front = match fill.first() {
                        Some(f) => *f,
                        None => {
                            return Err(CyclusError::Value(
                                "quantize is below the package fill_min (upstream reads an empty fill list)",
                            ));
                        }
                    };
                    // std::fmod; Rust's `%` on f64 is the same exact remainder.
                    if front % self.quantize > 0.0 {
                        return Err(CyclusError::Value(
                            "quantize is not fully packagable based on fill min/max values",
                        ));
                    }
                }
                PackageStrategy::Uniform | PackageStrategy::Normal => {
                    return Err(CyclusError::Value(
                        "random package strategies are not allowed for sell policies with quantize",
                    ));
                }
            }
        }
        self.package = pkg;
        Ok(())
    }

    /// Upstream `set_transport_unit`: with a positive quantize and a named
    /// unit, every package of one quantize must be shippable.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Key`] for an unknown unit; [`CyclusError::Value`] if the
    /// quantize's packages cannot all ship.
    pub fn set_transport_unit(&mut self, ctx: &Context, name: &str) -> Result<()> {
        let tu = match ctx.transport_unit(name) {
            Ok(t) => t.clone(),
            Err(e) => return Err(e),
        };
        if self.quantize > 0.0 && tu.name() != UNRESTRICTED {
            // set_package refused a random strategy under quantize, so
            // this never draws.
            let fill = match self.package.get_fill_mass_deterministic(self.quantize) {
                Ok(f) => f,
                Err(e) => return Err(e),
            };
            let num_pkgs = count_as_i32(fill.len());
            let max_shippable = match tu.max_shippable_packages(num_pkgs) {
                Ok(n) => n,
                Err(e) => return Err(e),
            };
            if max_shippable != num_pkgs {
                return Err(CyclusError::Value(
                    "quantize packages cannot be shipped according to transport unit fill min/max values",
                ));
            }
        }
        self.transport_unit = tu;
        Ok(())
    }

    /// The package bids and trades are made in.
    #[must_use]
    pub fn package(&self) -> &Package {
        &self.package
    }

    /// The transport unit limiting how many packages ship.
    #[must_use]
    pub fn transport_unit(&self) -> &TransportUnit {
        &self.transport_unit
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
    /// Whatever building a material or bid rejects, and whatever
    /// [`Package::get_fill_mass`] or
    /// [`TransportUnit::max_shippable_packages`] reports.
    pub fn bids(
        &self,
        rng: &mut RandomNumberGenerator,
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
                } else {
                    // ~~Under the default package: one bid of the whole
                    // quantity when it is positive.~~ CORRECTED 2026-12-01
                    // (gh:#2017): upstream `package_->GetFillMass(qty)`. For
                    // the default package that is `[qty]`, and an error for a
                    // zero quantity, as upstream throws there.
                    bids = match self.package.get_fill_mass(qty, rng) {
                        Ok(b) => b,
                        Err(e) => return Err(e),
                    };
                }
                // check transportability: pop the bids that cannot ship
                let shippable = match self
                    .transport_unit
                    .max_shippable_packages(count_as_i32(bids.len()))
                {
                    Ok(n) => n,
                    Err(e) => return Err(e),
                };
                if let Ok(n) = usize::try_from(shippable) {
                    if n < bids.len() {
                        bids.truncate(n);
                    }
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
    /// popped pieces into one unpackaged material (hence `masses`). Under a
    /// named package that material is packaged: the first package ships, any
    /// unpackageable remainder above `eps_rsrc` is pushed back onto `buf`, and
    /// if nothing could be packaged an empty material ships instead. Orders
    /// are answered only while `MaxShippablePackages(orders)` lasts, so the
    /// result can be a prefix of `orders`.
    ///
    /// # Errors
    ///
    /// Whatever the buffer pop, the squash or the packaging reports.
    pub fn trades(
        &self,
        rng: &mut RandomNumberGenerator,
        buf: &mut ResBuf,
        orders: &[Order],
        masses: &AtomicMasses,
    ) -> Result<Vec<Resource>> {
        let mut out = Vec::with_capacity(orders.len());
        // confirm that trades are within transport unit limits
        let mut shippable_pkgs = match self
            .transport_unit
            .max_shippable_packages(count_as_i32(orders.len()))
        {
            Ok(n) => n,
            Err(e) => return Err(e),
        };
        for o in orders {
            if shippable_pkgs <= 0 {
                continue;
            }
            let pieces = match buf.pop_qty_eps(o.trade.amt, EPS_RSRC) {
                Ok(v) => v,
                Err(e) => return Err(e),
            };
            let popped = match squash_all(pieces, masses) {
                Ok(r) => r,
                Err(e) => return Err(e),
            };
            let mut mat = if self.package.name() == popped.package_name() {
                // no packaging needed
                popped
            } else {
                let mut left = popped;
                let comp = match left.as_material() {
                    Some(m) => m.comp().clone(),
                    None => {
                        return Err(CyclusError::Value(
                            "a material sell policy's buffer holds a product",
                        ));
                    }
                };
                let pkgd = match left.package(&self.package, rng) {
                    Ok(v) => v,
                    Err(e) => return Err(e),
                };
                if left.quantity() > EPS_RSRC {
                    // push any extra material that couldn't be packaged back
                    match buf.push(left) {
                        Ok(()) => {}
                        Err(rejected) => return Err(CyclusError::from(rejected)),
                    }
                }
                match pkgd.into_iter().next() {
                    Some(first) => {
                        shippable_pkgs -= 1;
                        first
                    }
                    // packaging failed: ship an empty trade
                    None => match Material::new(0.0, comp) {
                        Ok(m) => Resource::from(m),
                        Err(e) => return Err(e),
                    },
                }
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
    use crate::exchange::{BidId, Request, RequestId, Trade};
    use crate::nuclide::nuc;
    use crate::sim::SimInfo;

    fn comp() -> Composition {
        let m: CompMap = [(nuc::U235, 0.04), (nuc::U238, 0.96)].into_iter().collect();
        match Composition::from_mass(m, &AtomicMasses::MassNumber) {
            Ok(c) => c,
            Err(e) => panic!("{e:?}"),
        }
    }

    fn mat(q: f64) -> Resource {
        Resource::from(match Material::new(q, comp()) {
            Ok(m) => m,
            Err(e) => panic!("{e:?}"),
        })
    }

    fn reqs(q: f64) -> CommodRequests {
        let req = match Request::simple(mat(q), AgentId(1), "s") {
            Ok(r) => r,
            Err(e) => panic!("{e:?}"),
        };
        let mut reqs = CommodRequests::new();
        reqs.insert("s".to_string(), alloc::vec![(RequestId { portfolio: 0, index: 0 }, req)]);
        reqs
    }

    fn buf_of(q: f64) -> ResBuf {
        let mut buf = ResBuf::new();
        match buf.push(mat(q)) {
            Ok(()) => {}
            Err(e) => panic!("{e:?}"),
        }
        buf
    }

    fn ctx() -> Context {
        let mut c = match Context::new(SimInfo::new(2)) {
            Ok(c) => c,
            Err(e) => panic!("{e:?}"),
        };
        for (n, lo, hi) in [("crate", 2.0, 7.0), ("five", 1.0, 5.0)] {
            match c.add_package(n, lo, hi, "first") {
                Ok(()) => {}
                Err(e) => panic!("{e:?}"),
            }
        }
        match c.add_package("rand", 1.0, 5.0, "uniform") {
            Ok(()) => {}
            Err(e) => panic!("{e:?}"),
        }
        match c.add_transport_unit("truck", 1, 3, "first") {
            Ok(()) => {}
            Err(e) => panic!("{e:?}"),
        }
        c
    }

    fn order(amt: f64) -> Order {
        Order {
            trade: Trade::new(RequestId { portfolio: 0, index: 0 }, BidId { portfolio: 0, index: 0 }, amt),
            commodity: "s".to_string(),
            target: mat(amt),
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
        let buf = buf_of(7.0);
        assert_eq!(p.limit(&buf), 6.0);
        let port = match p.bids(&mut RandomNumberGenerator::new(), AgentId(0), &buf, &reqs(10.0)) {
            Ok(Some(p)) => p,
            Ok(None) => panic!("expected bids"),
            Err(e) => panic!("{e:?}"),
        };
        assert_eq!(port.bids().len(), 2);
        assert!(port.bids()[0].exclusive());
        assert_eq!(port.bids()[0].quantity(), 3.0);
    }

    #[test]
    fn a_named_package_needs_the_context() {
        let mut p = MatlSellPolicy::new();
        assert!(p.init(1.0, false, 0.0, "crate", UNRESTRICTED).is_err());
        assert!(p.init(1.0, false, 0.0, UNPACKAGED, "truck").is_err());
        let c = ctx();
        assert!(p.init_in_context(&c, 1.0, false, 0.0, "nope", UNRESTRICTED).is_err());
        // quantize 10 into packages of at most 7: two packages, refused
        assert!(p.init_in_context(&c, 1.0, false, 10.0, "crate", UNRESTRICTED).is_err());
        // quantize 1 below fill_min 2: upstream UB, refused
        assert!(p.init_in_context(&c, 1.0, false, 1.0, "crate", UNRESTRICTED).is_err());
        assert!(p.init_in_context(&c, 1.0, false, 3.0, "rand", UNRESTRICTED).is_err());
        // quantize 5 is one package of "five", but a 1-package lot cannot
        // fill a truck of "first" [1, 3]: (1/3)*3 = 0
        assert!(p.init_in_context(&c, 1.0, false, 5.0, "five", "truck").is_err());
        match p.init_in_context(&c, 1.0, false, 5.0, "five", UNRESTRICTED) {
            Ok(()) => {}
            Err(e) => panic!("{e:?}"),
        }
        assert_eq!(p.package().name(), "five");
        assert_eq!(p.transport_unit().name(), UNRESTRICTED);
    }

    /// 10 kg into packages of [2, 7]: bids [7, 3]; a 1.5 kg trade cannot be
    /// packaged and ships empty, its 1.5 kg pushed back.
    #[test]
    fn packaged_bids_and_trades_follow_upstream() {
        let c = ctx();
        let mut p = MatlSellPolicy::new();
        match p.init_in_context(&c, f64::MAX, false, 0.0, "crate", UNRESTRICTED) {
            Ok(()) => {}
            Err(e) => panic!("{e:?}"),
        }
        p.set("s");
        let mut buf = buf_of(10.0);
        let port = match p.bids(&mut RandomNumberGenerator::new(), AgentId(0), &buf, &reqs(20.0)) {
            Ok(Some(p)) => p,
            Ok(None) => panic!("expected bids"),
            Err(e) => panic!("{e:?}"),
        };
        let q: Vec<f64> = port.bids().iter().map(|b| b.quantity()).collect();
        assert_eq!(q, alloc::vec![7.0, 3.0]);
        let got = match p.trades(&mut RandomNumberGenerator::new(), &mut buf, &[order(7.0), order(1.5)], &AtomicMasses::MassNumber) {
            Ok(v) => v,
            Err(e) => panic!("{e:?}"),
        };
        assert_eq!(got.len(), 2);
        assert_eq!((got[0].quantity(), got[0].package_name()), (7.0, "crate"));
        assert_eq!((got[1].quantity(), got[1].package_name()), (0.0, UNPACKAGED));
        assert_eq!(buf.quantity(), 3.0);
        assert_eq!(buf.count(), 2);
    }

    /// Truck "first" [1, 3]: 5 orders, 3 answered.
    #[test]
    fn a_transport_unit_cuts_bids_and_trades() {
        let c = ctx();
        let mut p = MatlSellPolicy::new();
        match p.init_in_context(&c, f64::MAX, false, 0.0, "five", "truck") {
            Ok(()) => {}
            Err(e) => panic!("{e:?}"),
        }
        p.set("s");
        let mut buf = buf_of(40.0);
        let port = match p.bids(&mut RandomNumberGenerator::new(), AgentId(0), &buf, &reqs(22.0)) {
            Ok(Some(p)) => p,
            Ok(None) => panic!("expected bids"),
            Err(e) => panic!("{e:?}"),
        };
        // [5, 5, 5, 5, 2] → (5/3)*3 = 3 bids
        assert_eq!(port.bids().len(), 3);
        let orders = [order(5.0), order(5.0), order(5.0), order(5.0), order(5.0)];
        let got = match p.trades(&mut RandomNumberGenerator::new(), &mut buf, &orders, &AtomicMasses::MassNumber) {
            Ok(v) => v,
            Err(e) => panic!("{e:?}"),
        };
        assert_eq!(got.len(), 3);
        assert_eq!(buf.quantity(), 25.0);
    }
}
