// PROVENANCE
//   Upstream project: CYCLUS <https://github.com/cyclus/cyclus>
//   Upstream files:   src/toolkit/matl_buy_policy.h, src/toolkit/matl_buy_policy.cc,
//                     src/toolkit/matl_buy_policy.cycpp.h
//   Upstream commit:  d4faab7ce0566ccb8febfcf50915cdeedee59db0
//   Upstream licence: BSD-3-Clause
//   Copyright (c) 2010-2016, University of Wisconsin Computational Nuclear
//   Engineering Research Group. All rights reserved.
//
//   Independent Rust translation, (C) 2026 Theodore Ong and the outram-park
//   contributors, AGPL-3.0-only. Relicensing is ONE-WAY.

//! Semi-automatic buying for one material buffer: upstream `MatlBuyPolicy`.
//!
//! A buy policy keeps a [`ResBuf`] filled through the resource exchange. Each
//! step it posts requests for the space it may fill, on every commodity it was
//! [`set`](MatlBuyPolicy::set) to, and pushes what it receives into the
//! buffer. It supports upstream's inventory policies:
//!
//! - **default**: request the whole available amount every step;
//! - **(s, S)**: request only when the tracked inventory is at or below `s`,
//!   and only up to `S`;
//! - **(R, Q)**: when at or below `R`, post exclusive requests of exactly `Q`;
//! - **cumulative cap**: go dormant for a sampled length after receiving
//!   `cumulative_cap` kilograms in one active cycle;
//! - **active/dormant cycling** and a **request-size fraction**, each drawn
//!   from a distribution.
//!
//! # Differences from upstream, and why
//!
//! - **Not a registered trader.** Upstream's policy registers itself with the
//!   context and is called by the exchange directly; here it is a component
//!   the owning archetype calls from its own
//!   [`Facility`](crate::agents::Facility) methods. The buffer and the total
//!   inventory tracker are passed into each call instead of held as raw
//!   pointers (the workspace forbids borrows in structs).
//! - **Only the deterministic distributions are ported.** `Fixed` lengths and
//!   sizes are reproduced exactly. `Uniform`, `Normal`, `Binomial` and
//!   `FixedWithDisruption` draw from upstream's global `boost::random::mt19937`
//!   stream through boost's own distribution algorithms (the normal one is a
//!   ziggurat with boost's tables) and share that stream with every other
//!   random consumer in the simulation; reproducing them bit for bit is a
//!   separate port. They are refused with [`CyclusError::Value`] rather than
//!   approximated, so a deck that needs them fails loudly instead of running
//!   on a different random sequence.
//! - **No `BuyPolActiveDormant` table.** There is no output database here.
//!
//! All quantities are kilograms; lengths and times are time steps.

use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::agent::AgentId;
use crate::composition::Composition;
use crate::error::{CyclusError, Result};
use crate::exchange::RequestPortfolio;
use crate::limits::{EPS, EPS_RSRC};
use crate::material::Material;
use crate::resource::Resource;
use crate::toolkit::res_buf::ResBuf;

/// An integer distribution, as upstream's `IntDistribution` hierarchy, limited
/// to the deterministic member. See the module docs for why.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntDist {
    /// Upstream `FixedIntDist`: always the same value.
    Fixed(i64),
}

impl IntDist {
    /// Upstream `IntDistribution::sample`.
    #[must_use]
    pub fn sample(&self) -> i64 {
        match self {
            Self::Fixed(v) => *v,
        }
    }
}

/// A real distribution, as upstream's `DoubleDistribution`, limited to the
/// deterministic member.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DoubleDist {
    /// Upstream `FixedDoubleDist`: always the same value.
    Fixed(f64),
}

impl DoubleDist {
    /// Upstream `DoubleDistribution::sample`.
    #[must_use]
    pub fn sample(&self) -> f64 {
        match self {
            Self::Fixed(v) => *v,
        }
    }

    /// Upstream `DoubleDistribution::max`; for a fixed distribution its value.
    #[must_use]
    pub fn max(&self) -> f64 {
        match self {
            Self::Fixed(v) => *v,
        }
    }
}

/// Upstream's `active_buying_frequency_type` / `dormant_buying_frequency_type`
/// options (`matl_buy_policy.cycpp.h`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrequencyType {
    /// `"Fixed"` — the only one this port samples.
    Fixed,
    /// `"Uniform"` — random, refused.
    Uniform,
    /// `"Normal"` — random, refused.
    Normal,
    /// `"Binomial"` — random, refused.
    Binomial,
    /// `"FixedWithDisruption"` — random (a Bernoulli draw per cycle), refused.
    FixedWithDisruption,
}

/// Upstream's `buying_size_type` options.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SizeType {
    /// `"Fixed"`.
    Fixed,
    /// `"Uniform"` — random, refused.
    Uniform,
    /// `"Normal"` — random, refused.
    Normal,
}

/// The buy-policy input parameters an archetype injects with
/// `matl_buy_policy.cycpp.h`, with upstream's defaults.
///
/// Only the fields [`init_buy_policy_parameters`] reads are here; the
/// reorder point, reorder quantity and cumulative cap are the archetype's to
/// interpret (see [`Storage`](crate::agents::Storage)).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BuyPolicyParams {
    /// Upstream `active_buying_frequency_type`, default `Fixed`.
    pub active_type: FrequencyType,
    /// Upstream `active_buying_val`, default −1.
    pub active_val: i64,
    /// Upstream `active_buying_min`, default −1.
    pub active_min: i64,
    /// Upstream `active_buying_max`, default −1.
    pub active_max: i64,
    /// Upstream `dormant_buying_frequency_type`, default `Fixed`.
    pub dormant_type: FrequencyType,
    /// Upstream `dormant_buying_val`, default −1 (never dormant).
    pub dormant_val: i64,
    /// Upstream `dormant_buying_min`, default −1.
    pub dormant_min: i64,
    /// Upstream `dormant_buying_max`, default −1.
    pub dormant_max: i64,
    /// Upstream `buying_size_type`, default `Fixed`.
    pub size_type: SizeType,
    /// Upstream `buying_size_val`, default 1.0 (a fraction, dimensionless).
    pub size_val: f64,
    /// Upstream `buying_size_min`, default −1.0.
    pub size_min: f64,
    /// Upstream `buying_size_max`, default −1.0.
    pub size_max: f64,
}

impl Default for BuyPolicyParams {
    fn default() -> Self {
        Self {
            active_type: FrequencyType::Fixed,
            active_val: -1,
            active_min: -1,
            active_max: -1,
            dormant_type: FrequencyType::Fixed,
            dormant_val: -1,
            dormant_min: -1,
            dormant_max: -1,
            size_type: SizeType::Fixed,
            size_val: 1.0,
            size_min: -1.0,
            size_max: -1.0,
        }
    }
}

/// Upstream `InitBuyPolicyParameters()`: validates the parameters and builds
/// the active, dormant and size distributions.
///
/// # Errors
///
/// [`CyclusError::Value`] for upstream's own checks (a min above its max),
/// and for any random distribution type, which this port does not sample.
pub fn init_buy_policy_parameters(p: &BuyPolicyParams) -> Result<(IntDist, IntDist, DoubleDist)> {
    if p.active_min > p.active_max {
        return Err(CyclusError::Value("Active min larger than max."));
    }
    if p.dormant_min > p.dormant_max {
        return Err(CyclusError::Value("Dormant min larger than max."));
    }
    if p.size_min > p.size_max {
        return Err(CyclusError::Value("Buying size min larger than max."));
    }
    let active = match p.active_type {
        FrequencyType::Fixed => IntDist::Fixed(p.active_val),
        FrequencyType::Uniform
        | FrequencyType::Normal
        | FrequencyType::Binomial
        | FrequencyType::FixedWithDisruption => {
            return Err(CyclusError::Value(
                "random active buying distributions (boost mt19937 stream) are not ported",
            ));
        }
    };
    let dormant = match p.dormant_type {
        FrequencyType::Fixed => IntDist::Fixed(p.dormant_val),
        FrequencyType::Uniform
        | FrequencyType::Normal
        | FrequencyType::Binomial
        | FrequencyType::FixedWithDisruption => {
            return Err(CyclusError::Value(
                "random dormant buying distributions (boost mt19937 stream) are not ported",
            ));
        }
    };
    let size = match p.size_type {
        SizeType::Fixed => DoubleDist::Fixed(p.size_val),
        SizeType::Uniform | SizeType::Normal => {
            return Err(CyclusError::Value(
                "random buying size distributions (boost mt19937 stream) are not ported",
            ));
        }
    };
    Ok((active, dormant, size))
}

/// Upstream's inventory-policy names for `set_inv_policy`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvPolicy {
    /// `"sS"`: order up to `fill` whenever at or below `req_at`.
    SS,
    /// `"RQ"` (or `"QR"`): order exactly `fill` (exclusive) whenever at or
    /// below `req_at`.
    RQ,
}

/// What the policy requests for one commodity. Upstream `CommodDetail`.
#[derive(Debug, Clone, PartialEq)]
struct CommodDetail {
    comp: Composition,
    pref: f64,
}

/// Upstream `std::min(a, b)`: `a` unless `b < a`.
fn cmin(a: f64, b: f64) -> f64 {
    if b < a {
        b
    } else {
        a
    }
}

/// A buy policy for one material buffer. Upstream `MatlBuyPolicy`.
#[derive(Debug, Clone, PartialEq)]
pub struct MatlBuyPolicy {
    throughput: f64,
    quantize: f64,
    fill_to: f64,
    req_at: f64,
    cumulative_cap: f64,
    cycle_total_inv: f64,
    next_active_end: i64,
    next_dormant_end: i64,
    active: Option<IntDist>,
    dormant: Option<IntDist>,
    size: Option<DoubleDist>,
    commods: BTreeMap<String, CommodDetail>,
}

impl Default for MatlBuyPolicy {
    fn default() -> Self {
        Self::new()
    }
}

impl MatlBuyPolicy {
    /// An uninitialised policy with upstream's constructor defaults: unbounded
    /// throughput, fill-to and request-at, no quantize, no cumulative cap.
    #[must_use]
    pub fn new() -> Self {
        Self {
            throughput: f64::MAX,
            quantize: -1.0,
            fill_to: f64::MAX,
            req_at: f64::MAX,
            cumulative_cap: -1.0,
            cycle_total_inv: 0.0,
            next_active_end: 0,
            next_dormant_end: 0,
            active: None,
            dormant: None,
            size: None,
            commods: BTreeMap::new(),
        }
    }

    /// Upstream `Init(manager, buf, name, tracker)`: default behaviour.
    ///
    /// `now` is the time step the owning agent enters the simulation.
    ///
    /// # Errors
    ///
    /// As [`init_with_dists`](Self::init_with_dists).
    pub fn init(&mut self, now: i64) -> Result<()> {
        self.init_active_dormant(now)
    }

    /// Upstream `Init(..., throughput, active_dist, dormant_dist, size_dist)`.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if `throughput` is negative or the size
    /// distribution's maximum exceeds 1 (upstream's check).
    pub fn init_with_dists(
        &mut self,
        now: i64,
        throughput: f64,
        active: Option<IntDist>,
        dormant: Option<IntDist>,
        size: Option<DoubleDist>,
    ) -> Result<()> {
        self.set_throughput(throughput)?;
        self.active = active;
        self.dormant = dormant;
        self.size = size;
        self.init_active_dormant(now)
    }

    /// Upstream `Init(..., throughput, quantize)`.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if `throughput` is negative or `quantize` is 0.
    pub fn init_quantized(&mut self, now: i64, throughput: f64, quantize: f64) -> Result<()> {
        self.set_throughput(throughput)?;
        self.set_quantize(quantize)?;
        self.init_active_dormant(now)
    }

    /// Upstream `Init(..., throughput, inv_policy, fill_behav, req_at)`.
    ///
    /// `buf_capacity` is the managed buffer's capacity, which upstream reads
    /// through its buffer pointer to clamp `fill` and `req_at`.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] for a negative throughput or `req_at`, a
    /// non-positive `fill`, or a zero (R,Q) quantity.
    pub fn init_inv_policy(
        &mut self,
        now: i64,
        buf_capacity: f64,
        throughput: f64,
        policy: InvPolicy,
        fill: f64,
        req_at: f64,
    ) -> Result<()> {
        self.set_inv_policy(buf_capacity, policy, fill, req_at)?;
        self.set_throughput(throughput)?;
        self.init_active_dormant(now)
    }

    /// Upstream `Init(..., throughput, cumulative_cap, dormant_dist)`.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] for a negative throughput or a non-positive cap.
    pub fn init_cumulative(
        &mut self,
        now: i64,
        buf_capacity: f64,
        throughput: f64,
        cumulative_cap: f64,
        dormant: Option<IntDist>,
    ) -> Result<()> {
        self.set_throughput(throughput)?;
        if !(cumulative_cap > 0.0) {
            return Err(CyclusError::Value("cumulative cap must be positive"));
        }
        self.cumulative_cap = cmin(cumulative_cap, buf_capacity);
        self.dormant = dormant;
        self.init_active_dormant(now)
    }

    fn set_throughput(&mut self, x: f64) -> Result<()> {
        if x < 0.0 {
            return Err(CyclusError::Value("buy policy throughput cannot be negative"));
        }
        self.throughput = x;
        Ok(())
    }

    fn set_quantize(&mut self, x: f64) -> Result<()> {
        if x == 0.0 {
            return Err(CyclusError::Value("buy policy quantize cannot be zero"));
        }
        self.quantize = x;
        Ok(())
    }

    /// Upstream `set_inv_policy`: `req_at` first, then the fill behaviour.
    fn set_inv_policy(&mut self, cap: f64, policy: InvPolicy, fill: f64, req_at: f64) -> Result<()> {
        if req_at < 0.0 {
            return Err(CyclusError::Value("reorder point cannot be negative"));
        }
        self.req_at = cmin(req_at, cap);
        let fill_to = match policy {
            InvPolicy::SS => fill,
            InvPolicy::RQ => {
                self.set_quantize(fill)?;
                // "maximum amount that an RQ policy could achieve is req_at + fill"
                req_at + fill
            }
        };
        if !(fill_to > 0.0) {
            return Err(CyclusError::Value("fill-to level must be positive"));
        }
        self.fill_to = cmin(fill_to, cap);
        Ok(())
    }

    /// Upstream `init_active_dormant`.
    fn init_active_dormant(&mut self, now: i64) -> Result<()> {
        if self.active.is_none() {
            self.active = Some(IntDist::Fixed(1));
        }
        if self.dormant.is_none() {
            self.dormant = Some(IntDist::Fixed(-1));
        }
        if self.size.is_none() {
            self.size = Some(DoubleDist::Fixed(1.0));
        }
        if self.size_dist().max() > 1.0 {
            return Err(CyclusError::Value(
                "Size distribution cannot have a max greater than 1.",
            ));
        }
        self.set_next_active_time(now);
        if self.dormant_dist().sample() < 0 || self.use_cumulative_capacity() {
            self.next_dormant_end = -1;
        } else {
            self.set_next_dormant_time(now);
        }
        Ok(())
    }

    fn active_dist(&self) -> IntDist {
        match self.active {
            Some(d) => d,
            None => IntDist::Fixed(1),
        }
    }

    fn dormant_dist(&self) -> IntDist {
        match self.dormant {
            Some(d) => d,
            None => IntDist::Fixed(-1),
        }
    }

    fn size_dist(&self) -> DoubleDist {
        match self.size {
            Some(d) => d,
            None => DoubleDist::Fixed(1.0),
        }
    }

    /// Requests `commod` with composition `comp` at preference `pref`.
    /// Upstream `Set(commod, c, pref)`; re-setting a commodity replaces it.
    pub fn set(&mut self, commod: &str, comp: Composition, pref: f64) {
        self.commods
            .insert(commod.to_string(), CommodDetail { comp, pref });
    }

    /// Stops requesting `commod`. Upstream `Unset`.
    pub fn unset(&mut self, commod: &str) {
        self.commods.remove(commod);
    }

    /// Whether a cumulative capacity is in force. Upstream
    /// `use_cumulative_capacity`.
    #[must_use]
    pub fn use_cumulative_capacity(&self) -> bool {
        self.cumulative_cap > 0.0
    }

    /// Whether `time` falls in a dormant period. Upstream `dormant`.
    #[must_use]
    pub fn dormant(&self, time: i64) -> bool {
        time >= self.next_active_end && time < self.next_dormant_end
    }

    /// Whether the tracked inventory `tracker_qty` (kg) is low enough to
    /// request. Upstream `MakeReq`.
    #[must_use]
    pub fn make_req(&self, tracker_qty: f64) -> bool {
        tracker_qty <= self.req_at
    }

    /// Whether requests are exclusive (a positive quantize). Upstream `Excl`.
    #[must_use]
    pub fn excl(&self) -> bool {
        self.quantize > 0.0
    }

    /// The amount that may be requested now, in kg. Upstream
    /// `TotalAvailable`: the least of the throughput, `fill_to` less the
    /// buffer's quantity, the buffer's space and the tracker's space.
    #[must_use]
    pub fn total_available(&self, buf: &ResBuf, tracker_space: f64) -> f64 {
        let mut m = self.throughput;
        m = cmin(m, self.fill_to - buf.quantity());
        m = cmin(m, buf.space());
        cmin(m, tracker_space)
    }

    /// Upstream `SetNextActiveTime`.
    fn set_next_active_time(&mut self, now: i64) {
        let active_length = self.active_dist().sample();
        self.next_active_end = active_length + now;
    }

    /// Upstream `SetNextDormantTime`.
    fn set_next_dormant_time(&mut self, now: i64) {
        let (dormant_length, dormant_start) = if self.use_cumulative_capacity() {
            // Cumulative-cap dormancy starts after the step the cap was hit.
            (self.dormant_dist().sample(), now + 1)
        } else if self.next_dormant_end >= 0 {
            let start = if self.next_active_end > 1 {
                self.next_active_end
            } else {
                1
            };
            (self.dormant_dist().sample(), start)
        } else {
            return;
        };
        self.next_dormant_end = dormant_length + dormant_start;
    }

    /// Upstream `CheckActiveDormantCumulativeTimes`.
    fn check_active_dormant_cumulative_times(&mut self, now: i64) {
        if now == self.next_dormant_end {
            if self.use_cumulative_capacity() {
                self.next_dormant_end = -1;
            } else {
                self.set_next_active_time(now);
                self.set_next_dormant_time(now);
            }
        }
    }

    /// The requests for this step. Upstream `GetMatlRequests`.
    ///
    /// `buf` is the managed buffer; `tracker_qty` and `tracker_space` (kg)
    /// are the facility-wide tracker's `quantity()` and `space()`.
    ///
    /// One portfolio per request; each portfolio holds one request per set
    /// commodity, declared mutual.
    ///
    /// # Errors
    ///
    /// Whatever building a material or request rejects.
    pub fn material_requests(
        &mut self,
        now: i64,
        me: AgentId,
        buf: &ResBuf,
        tracker_qty: f64,
        tracker_space: f64,
    ) -> Result<Vec<RequestPortfolio>> {
        let mut ports = Vec::new();
        let mut amt = 0.0;
        let max_request_amt = if self.use_cumulative_capacity() {
            self.cumulative_cap - self.cycle_total_inv
        } else {
            f64::MAX
        };
        if self.make_req(tracker_qty) && !self.dormant(now) {
            amt = cmin(
                self.total_available(buf, tracker_space) * self.size_dist().sample(),
                max_request_amt,
            );
        }
        self.check_active_dormant_cumulative_times(now);
        if amt < EPS {
            return Ok(ports);
        }
        let excl = self.excl();
        let req_amt = if excl { self.quantize } else { amt };
        #[allow(clippy::cast_possible_truncation)]
        let n_req: i64 = if excl {
            // static_cast<int>(amt / quantize_): truncation toward zero.
            (amt / self.quantize) as i64
        } else {
            1
        };
        for _ in 0..n_req {
            let mut port = RequestPortfolio::new();
            let mut idx = Vec::with_capacity(self.commods.len());
            for (commod, d) in &self.commods {
                let m = match Material::new(req_amt, d.comp.clone()) {
                    Ok(m) => m,
                    Err(e) => return Err(e),
                };
                match port.request(Resource::from(m), me, commod, d.pref, excl) {
                    Ok(i) => idx.push(i),
                    Err(e) => return Err(e),
                }
            }
            if idx.is_empty() {
                return Err(CyclusError::State("a buy policy has no commodities set"));
            }
            match port.add_mutual_reqs(&idx) {
                Ok(()) => {}
                Err(e) => return Err(e),
            }
            ports.push(port);
        }
        Ok(ports)
    }

    /// Takes delivery into `buf`. Upstream `AcceptMatlTrades`.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if a delivery overruns the buffer, which means
    /// the requests were sized wrongly.
    pub fn accept(&mut self, now: i64, buf: &mut ResBuf, received: Vec<Resource>) -> Result<()> {
        for r in received {
            let q = r.quantity();
            match buf.push(r) {
                Ok(()) => {}
                Err(rej) => return Err(rej.error().clone()),
            }
            if self.use_cumulative_capacity() {
                self.cycle_total_inv += q;
            }
        }
        if self.use_cumulative_capacity() && (self.cumulative_cap - self.cycle_total_inv) < EPS_RSRC {
            self.set_next_dormant_time(now);
            self.cycle_total_inv = 0.0;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::comp_math::CompMap;
    use crate::composition::AtomicMasses;

    fn blank() -> Composition {
        match Composition::from_atom(CompMap::new(), &AtomicMasses::MassNumber) {
            Ok(c) => c,
            Err(e) => panic!("blank composition: {e:?}"),
        }
    }

    fn mat(q: f64) -> Resource {
        match Material::new(q, blank()) {
            Ok(m) => Resource::from(m),
            Err(e) => panic!("material: {e:?}"),
        }
    }

    #[test]
    fn rq_policy_posts_integral_exclusive_portfolios() {
        let mut p = MatlBuyPolicy::new();
        match p.init_inv_policy(0, f64::INFINITY, f64::MAX, InvPolicy::RQ, 4.0, 5.0) {
            Ok(()) => {}
            Err(e) => panic!("init: {e:?}"),
        }
        p.set("u", blank(), 1.0);
        let buf = ResBuf::new();
        // fill_to = 9, so int(9 / 4) = 2 exclusive portfolios of 4 kg.
        let ports = match p.material_requests(0, AgentId(0), &buf, 0.0, 20.0) {
            Ok(v) => v,
            Err(e) => panic!("requests: {e:?}"),
        };
        assert_eq!(ports.len(), 2);
        assert_eq!(ports[0].requests()[0].quantity(), 4.0);
        assert!(ports[0].requests()[0].exclusive());
        // Above the reorder point: nothing.
        let none = match p.material_requests(1, AgentId(0), &buf, 6.0, 14.0) {
            Ok(v) => v,
            Err(e) => panic!("requests: {e:?}"),
        };
        assert!(none.is_empty());
    }

    #[test]
    fn cumulative_cap_goes_dormant_for_the_fixed_length() {
        let mut p = MatlBuyPolicy::new();
        match p.init_cumulative(0, f64::INFINITY, f64::MAX, 10.0, Some(IntDist::Fixed(2))) {
            Ok(()) => {}
            Err(e) => panic!("init: {e:?}"),
        }
        p.set("u", blank(), 1.0);
        let mut buf = ResBuf::new();
        match p.accept(0, &mut buf, alloc::vec![mat(10.0)]) {
            Ok(()) => {}
            Err(e) => panic!("accept: {e:?}"),
        }
        // Dormant at t 1 and 2, active again at 3.
        assert!(p.dormant(1));
        assert!(p.dormant(2));
        assert!(!p.dormant(3));
    }

    #[test]
    fn random_distributions_are_refused() {
        let mut params = BuyPolicyParams::default();
        params.active_type = FrequencyType::Uniform;
        params.active_min = 1;
        params.active_max = 3;
        assert!(init_buy_policy_parameters(&params).is_err());
        let mut size = BuyPolicyParams::default();
        size.size_type = SizeType::Normal;
        assert!(init_buy_policy_parameters(&size).is_err());
        let mut bad = BuyPolicyParams::default();
        bad.dormant_min = 3;
        bad.dormant_max = 1;
        assert_eq!(
            init_buy_policy_parameters(&bad),
            Err(CyclusError::Value("Dormant min larger than max."))
        );
    }
}
