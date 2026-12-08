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
//! - ~~**Only the deterministic distributions are ported.** `Fixed` lengths and
//!   sizes are reproduced exactly. `Uniform`, `Normal`, `Binomial` and
//!   `FixedWithDisruption` draw from upstream's global `boost::random::mt19937`
//!   stream [...] They are refused with [`CyclusError::Value`] rather than
//!   approximated~~ **CORRECTED 2026-12-01 (gh:#2016):** every distribution
//!   type is ported. The random ones draw from the simulation's one stream,
//!   [`RandomNumberGenerator`] (held by the
//!   [`Context`](crate::context::Context)), through translations of Boost
//!   1.85's algorithms, bit-identical to the pinned libcyclus
//!   (`tests/cyclus_random_differential.rs`,
//!   `tests/cycamore_differential_storage_random.rs`). The methods that
//!   sample therefore take the generator.
//! - **No `BuyPolActiveDormant` table.** There is no output database here;
//!   the same records are kept in memory ([`MatlBuyPolicy::active_dormant_log`]).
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
use crate::random::RandomNumberGenerator;
use crate::resource::Resource;
use crate::toolkit::res_buf::ResBuf;

pub use crate::random::{DoubleDist, IntDist};

/// Upstream's `active_buying_frequency_type` / `dormant_buying_frequency_type`
/// options (`matl_buy_policy.cycpp.h`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrequencyType {
    /// `"Fixed"`: `FixedIntDist(val)`.
    Fixed,
    /// `"Uniform"`: `UniformIntDist(min, max)`.
    Uniform,
    /// `"Normal"`: `NormalIntDist(mean, stddev, min, max)`.
    Normal,
    /// `"Binomial"`: `NegativeBinomialIntDist(1, end_probability)`.
    Binomial,
    /// `"FixedWithDisruption"`: `BinaryIntDist(disruption_probability,
    /// disruption, val)`.
    FixedWithDisruption,
}

/// Upstream's `buying_size_type` options.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SizeType {
    /// `"Fixed"`: `FixedDoubleDist(val)`.
    Fixed,
    /// `"Uniform"`: `UniformDoubleDist(min, max)`.
    Uniform,
    /// `"Normal"`: `NormalDoubleDist(mean, stddev, min, max)`.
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
    /// Upstream `active_buying_mean`, default −1.
    pub active_mean: f64,
    /// Upstream `active_buying_stddev`, default −1.
    pub active_stddev: f64,
    /// Upstream `active_buying_end_probability`, default 0.
    pub active_end_probability: f64,
    /// Upstream `active_buying_disruption_probability`, default 0.
    pub active_disruption_probability: f64,
    /// Upstream `active_buying_disruption`, default −1.
    pub active_disruption: i64,
    /// Upstream `dormant_buying_frequency_type`, default `Fixed`.
    pub dormant_type: FrequencyType,
    /// Upstream `dormant_buying_val`, default −1 (never dormant).
    pub dormant_val: i64,
    /// Upstream `dormant_buying_min`, default −1.
    pub dormant_min: i64,
    /// Upstream `dormant_buying_max`, default −1.
    pub dormant_max: i64,
    /// Upstream `dormant_buying_mean`, default −1.
    pub dormant_mean: f64,
    /// Upstream `dormant_buying_stddev`, default −1.
    pub dormant_stddev: f64,
    /// Upstream `dormant_buying_end_probability`, default 0.
    pub dormant_end_probability: f64,
    /// Upstream `dormant_buying_disruption_probability`, default 0.
    pub dormant_disruption_probability: f64,
    /// Upstream `dormant_buying_disruption`, default −1.
    pub dormant_disruption: i64,
    /// Upstream `buying_size_type`, default `Fixed`.
    pub size_type: SizeType,
    /// Upstream `buying_size_val`, default 1.0 (a fraction, dimensionless).
    pub size_val: f64,
    /// Upstream `buying_size_min`, default −1.0.
    pub size_min: f64,
    /// Upstream `buying_size_max`, default −1.0.
    pub size_max: f64,
    /// Upstream `buying_size_mean`, default −1.0.
    pub size_mean: f64,
    /// Upstream `buying_size_stddev`, default −1.0.
    pub size_stddev: f64,
}

impl Default for BuyPolicyParams {
    fn default() -> Self {
        Self {
            active_type: FrequencyType::Fixed,
            active_val: -1,
            active_min: -1,
            active_max: -1,
            active_mean: -1.0,
            active_stddev: -1.0,
            active_end_probability: 0.0,
            active_disruption_probability: 0.0,
            active_disruption: -1,
            dormant_type: FrequencyType::Fixed,
            dormant_val: -1,
            dormant_min: -1,
            dormant_max: -1,
            dormant_mean: -1.0,
            dormant_stddev: -1.0,
            dormant_end_probability: 0.0,
            dormant_disruption_probability: 0.0,
            dormant_disruption: -1,
            size_type: SizeType::Fixed,
            size_val: 1.0,
            size_min: -1.0,
            size_max: -1.0,
            size_mean: -1.0,
            size_stddev: -1.0,
        }
    }
}

/// Upstream `InitBuyPolicyParameters()`: validates the parameters and builds
/// the active, dormant and size distributions (`matl_buy_policy.cycpp.h`).
///
/// Constructing a distribution draws nothing; the draws happen when the
/// policy samples them.
///
/// # Errors
///
/// [`CyclusError::Value`] for upstream's own checks: a min above its max, a
/// Uniform type without both bounds, a Normal type without mean and standard
/// deviation, an end probability outside `[0, 1]`, a negative disruption,
/// and the distribution constructors' checks (equal Normal bounds, ...).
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
    let active = match length_dist(&LengthParams {
        ty: p.active_type,
        val: p.active_val,
        min: p.active_min,
        max: p.active_max,
        mean: p.active_mean,
        stddev: p.active_stddev,
        end_probability: p.active_end_probability,
        disruption_probability: p.active_disruption_probability,
        disruption: p.active_disruption,
        msg: &ACTIVE_MESSAGES,
    }) {
        Ok(d) => d,
        Err(e) => return Err(e),
    };
    let dormant = match length_dist(&LengthParams {
        ty: p.dormant_type,
        val: p.dormant_val,
        min: p.dormant_min,
        max: p.dormant_max,
        mean: p.dormant_mean,
        stddev: p.dormant_stddev,
        end_probability: p.dormant_end_probability,
        disruption_probability: p.dormant_disruption_probability,
        disruption: p.dormant_disruption,
        msg: &DORMANT_MESSAGES,
    }) {
        Ok(d) => d,
        Err(e) => return Err(e),
    };
    let size = match p.size_type {
        SizeType::Fixed => DoubleDist::Fixed(p.size_val),
        SizeType::Uniform => {
            if p.size_min == -1.0 || p.size_max == -1.0 {
                return Err(CyclusError::Value(
                    "Invalid buying size range. Please provide both a min and max value.",
                ));
            }
            DoubleDist::uniform(p.size_min, p.size_max)
        }
        SizeType::Normal => {
            if p.size_mean == -1.0 || p.size_stddev == -1.0 {
                return Err(CyclusError::Value(
                    "Invalid buying size range. Please provide both a mean and standard deviation value.",
                ));
            }
            let min = if p.size_min == -1.0 { 0.0 } else { p.size_min };
            let max = if p.size_max == -1.0 { 1.0 } else { p.size_max };
            match DoubleDist::normal(p.size_mean, p.size_stddev, min, max) {
                Ok(d) => d,
                Err(e) => return Err(e),
            }
        }
    };
    Ok((active, dormant, size))
}

/// Upstream's error messages for one half (active or dormant) of
/// `InitBuyPolicyParameters`.
struct LengthMessages {
    range: &'static str,
    normal: &'static str,
    end_probability: &'static str,
}

const ACTIVE_MESSAGES: LengthMessages = LengthMessages {
    range: "Invalid active buying frequency range. Please provide both a min and max value.",
    normal: "Invalid active buying frequency range. Please provide both a mean and standard deviation value.",
    end_probability: "Active buying end probability must be between 0 and 1",
};

const DORMANT_MESSAGES: LengthMessages = LengthMessages {
    range: "Invalid dormant buying frequency range. Please provide both a min and max value.",
    normal: "Invalid dormant buying frequency range. Please provide both a mean and standard deviation value.",
    end_probability: "Dormant buying end probability must be between 0 and 1",
};

/// The parameters of one half (active or dormant).
struct LengthParams {
    ty: FrequencyType,
    val: i64,
    min: i64,
    max: i64,
    mean: f64,
    stddev: f64,
    end_probability: f64,
    disruption_probability: f64,
    disruption: i64,
    msg: &'static LengthMessages,
}

/// Upstream's `int` state variable: the value as an `int` would hold it.
#[allow(clippy::cast_possible_truncation)]
fn int(v: i64) -> i32 {
    v as i32
}

/// One half (active or dormant) of `InitBuyPolicyParameters`.
fn length_dist(p: &LengthParams) -> Result<IntDist> {
    match p.ty {
        FrequencyType::Fixed => Ok(IntDist::Fixed(p.val)),
        FrequencyType::Uniform => {
            if p.min == -1 || p.max == -1 {
                return Err(CyclusError::Value(p.msg.range));
            }
            Ok(IntDist::uniform(int(p.min), int(p.max)))
        }
        FrequencyType::Normal => {
            if p.mean == -1.0 || p.stddev == -1.0 {
                return Err(CyclusError::Value(p.msg.normal));
            }
            let lo = if p.min == -1 { 1 } else { int(p.min) };
            let hi = if p.max == -1 { i32::MAX } else { int(p.max) };
            IntDist::normal(p.mean, p.stddev, lo, hi)
        }
        FrequencyType::Binomial => {
            if p.end_probability < 0.0 || p.end_probability > 1.0 {
                return Err(CyclusError::Value(p.msg.end_probability));
            }
            // "only one success is needed to end the ... buying period"
            IntDist::negative_binomial(1, p.end_probability)
        }
        FrequencyType::FixedWithDisruption => {
            if p.disruption < 0 {
                return Err(CyclusError::Value("Disruption must be greater than or equal to 0"));
            }
            IntDist::binary(p.disruption_probability, int(p.disruption), int(p.val))
        }
    }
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

/// One row of upstream's `BuyPolActiveDormant` table, written by
/// `RecordActiveDormantTime`: the step a period starts, its type
/// (`"Active"`, `"CumulativeCap"` or `"Dormant"`) and its sampled length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActiveDormantRecord {
    /// Upstream `Time`: the step the period starts.
    pub time: i64,
    /// Upstream `Type`.
    pub kind: &'static str,
    /// Upstream `Length`, in steps.
    pub length: i64,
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
    log: Vec<ActiveDormantRecord>,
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
            log: Vec::new(),
        }
    }

    /// Upstream `Init(manager, buf, name, tracker)`: default behaviour.
    ///
    /// `now` is the time step the owning agent enters the simulation.
    ///
    /// # Errors
    ///
    /// As [`init_with_dists`](Self::init_with_dists).
    pub fn init(&mut self, rng: &mut RandomNumberGenerator, now: i64) -> Result<()> {
        self.init_active_dormant(rng, now)
    }

    /// Upstream `Init(..., throughput, active_dist, dormant_dist, size_dist)`.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if `throughput` is negative or the size
    /// distribution's maximum exceeds 1 (upstream's check).
    pub fn init_with_dists(
        &mut self,
        rng: &mut RandomNumberGenerator,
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
        self.init_active_dormant(rng, now)
    }

    /// Upstream `Init(..., throughput, quantize)`.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if `throughput` is negative or `quantize` is 0.
    pub fn init_quantized(
        &mut self,
        rng: &mut RandomNumberGenerator,
        now: i64,
        throughput: f64,
        quantize: f64,
    ) -> Result<()> {
        self.set_throughput(throughput)?;
        self.set_quantize(quantize)?;
        self.init_active_dormant(rng, now)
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
        rng: &mut RandomNumberGenerator,
        now: i64,
        buf_capacity: f64,
        throughput: f64,
        policy: InvPolicy,
        fill: f64,
        req_at: f64,
    ) -> Result<()> {
        self.set_inv_policy(buf_capacity, policy, fill, req_at)?;
        self.set_throughput(throughput)?;
        self.init_active_dormant(rng, now)
    }

    /// Upstream `Init(..., throughput, cumulative_cap, dormant_dist)`.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] for a negative throughput or a non-positive cap.
    pub fn init_cumulative(
        &mut self,
        rng: &mut RandomNumberGenerator,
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
        self.init_active_dormant(rng, now)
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

    /// Upstream `init_active_dormant`. Draw order, as upstream: the active
    /// length, then one dormant sample that only decides whether the policy
    /// is ever dormant (and is discarded), then, if it is, the first dormant
    /// length.
    fn init_active_dormant(&mut self, rng: &mut RandomNumberGenerator, now: i64) -> Result<()> {
        if self.active.is_none() {
            self.active = Some(IntDist::Fixed(1));
        }
        if self.dormant.is_none() {
            self.dormant = Some(IntDist::Fixed(-1));
        }
        if self.size.is_none() {
            self.size = Some(DoubleDist::Fixed(1.0));
        }
        let size_max = match self.size_dist().max() {
            Ok(m) => m,
            Err(e) => return Err(e),
        };
        if size_max > 1.0 {
            return Err(CyclusError::Value(
                "Size distribution cannot have a max greater than 1.",
            ));
        }
        self.set_next_active_time(rng, now);
        if self.dormant_dist().sample(rng) < 0 || self.use_cumulative_capacity() {
            self.next_dormant_end = -1;
        } else {
            self.set_next_dormant_time(rng, now);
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

    /// The `BuyPolActiveDormant` rows upstream would have recorded, in order.
    #[must_use]
    pub fn active_dormant_log(&self) -> &[ActiveDormantRecord] {
        &self.log
    }

    /// Upstream `SetNextActiveTime`, with its `RecordActiveDormantTime`.
    fn set_next_active_time(&mut self, rng: &mut RandomNumberGenerator, now: i64) {
        let active_length = self.active_dist().sample(rng);
        self.next_active_end = active_length + now;
        let kind = if self.use_cumulative_capacity() {
            "CumulativeCap"
        } else {
            "Active"
        };
        self.log.push(ActiveDormantRecord {
            time: now,
            kind,
            length: active_length,
        });
    }

    /// Upstream `SetNextDormantTime`, with its `RecordActiveDormantTime`.
    fn set_next_dormant_time(&mut self, rng: &mut RandomNumberGenerator, now: i64) {
        let (dormant_length, dormant_start) = if self.use_cumulative_capacity() {
            // Cumulative-cap dormancy starts after the step the cap was hit.
            (self.dormant_dist().sample(rng), now + 1)
        } else if self.next_dormant_end >= 0 {
            let start = if self.next_active_end > 1 {
                self.next_active_end
            } else {
                1
            };
            (self.dormant_dist().sample(rng), start)
        } else {
            return;
        };
        self.next_dormant_end = dormant_length + dormant_start;
        self.log.push(ActiveDormantRecord {
            time: dormant_start,
            kind: "Dormant",
            length: dormant_length,
        });
    }

    /// Upstream `CheckActiveDormantCumulativeTimes`.
    fn check_active_dormant_cumulative_times(&mut self, rng: &mut RandomNumberGenerator, now: i64) {
        if now == self.next_dormant_end {
            if self.use_cumulative_capacity() {
                self.next_dormant_end = -1;
            } else {
                self.set_next_active_time(rng, now);
                self.set_next_dormant_time(rng, now);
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
        rng: &mut RandomNumberGenerator,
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
                self.total_available(buf, tracker_space) * self.size_dist().sample(rng),
                max_request_amt,
            );
        }
        self.check_active_dormant_cumulative_times(rng, now);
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
    pub fn accept(
        &mut self,
        rng: &mut RandomNumberGenerator,
        now: i64,
        buf: &mut ResBuf,
        received: Vec<Resource>,
    ) -> Result<()> {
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
            self.set_next_dormant_time(rng, now);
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
        let mut rng = RandomNumberGenerator::new();
        match p.init_inv_policy(&mut rng, 0, f64::INFINITY, f64::MAX, InvPolicy::RQ, 4.0, 5.0) {
            Ok(()) => {}
            Err(e) => panic!("init: {e:?}"),
        }
        p.set("u", blank(), 1.0);
        let buf = ResBuf::new();
        // fill_to = 9, so int(9 / 4) = 2 exclusive portfolios of 4 kg.
        let ports = match p.material_requests(&mut rng, 0, AgentId(0), &buf, 0.0, 20.0) {
            Ok(v) => v,
            Err(e) => panic!("requests: {e:?}"),
        };
        assert_eq!(ports.len(), 2);
        assert_eq!(ports[0].requests()[0].quantity(), 4.0);
        assert!(ports[0].requests()[0].exclusive());
        // Above the reorder point: nothing.
        let none = match p.material_requests(&mut rng, 1, AgentId(0), &buf, 6.0, 14.0) {
            Ok(v) => v,
            Err(e) => panic!("requests: {e:?}"),
        };
        assert!(none.is_empty());
    }

    #[test]
    fn cumulative_cap_goes_dormant_for_the_fixed_length() {
        let mut p = MatlBuyPolicy::new();
        let mut rng = RandomNumberGenerator::new();
        match p.init_cumulative(&mut rng, 0, f64::INFINITY, f64::MAX, 10.0, Some(IntDist::Fixed(2))) {
            Ok(()) => {}
            Err(e) => panic!("init: {e:?}"),
        }
        p.set("u", blank(), 1.0);
        let mut buf = ResBuf::new();
        match p.accept(&mut rng, 0, &mut buf, alloc::vec![mat(10.0)]) {
            Ok(()) => {}
            Err(e) => panic!("accept: {e:?}"),
        }
        // Dormant at t 1 and 2, active again at 3.
        assert!(p.dormant(1));
        assert!(p.dormant(2));
        assert!(!p.dormant(3));
    }

    #[test]
    fn init_buy_policy_parameters_checks_and_builds_as_upstream() {
        let mut params = BuyPolicyParams::default();
        params.active_type = FrequencyType::Uniform;
        params.active_min = 1;
        params.active_max = 3;
        assert!(init_buy_policy_parameters(&params).is_ok_and(|(a, _, _)| a == IntDist::uniform(1, 3)));
        // Uniform without both bounds.
        params.active_min = -1;
        assert!(init_buy_policy_parameters(&params).is_err());
        // Normal without mean/stddev; with them, default bounds 0 and 1.
        let mut size = BuyPolicyParams::default();
        size.size_type = SizeType::Normal;
        assert!(init_buy_policy_parameters(&size).is_err());
        size.size_mean = 0.5;
        size.size_stddev = 0.1;
        assert!(init_buy_policy_parameters(&size)
            .is_ok_and(|(_, _, s)| s == DoubleDist::Normal { mean: 0.5, std_dev: 0.1, min: 0.0, max: 1.0 }));
        let mut size_u = BuyPolicyParams::default();
        size_u.size_type = SizeType::Uniform;
        assert!(init_buy_policy_parameters(&size_u).is_err());
        let mut normal = BuyPolicyParams::default();
        normal.dormant_type = FrequencyType::Normal;
        normal.dormant_mean = 2.0;
        assert!(init_buy_policy_parameters(&normal).is_err());
        normal.dormant_stddev = 1.0;
        assert!(init_buy_policy_parameters(&normal)
            .is_ok_and(|(_, d, _)| d == IntDist::Normal { mean: 2.0, std_dev: 1.0, min: 1, max: i32::MAX }));
        let mut binom = BuyPolicyParams::default();
        binom.active_type = FrequencyType::Binomial;
        binom.active_end_probability = 1.5;
        assert_eq!(
            init_buy_policy_parameters(&binom),
            Err(CyclusError::Value("Active buying end probability must be between 0 and 1"))
        );
        binom.active_end_probability = 0.25;
        assert!(init_buy_policy_parameters(&binom)
            .is_ok_and(|(a, _, _)| a == IntDist::NegativeBinomial { successes: 1, p: 0.25 }));
        let mut disr = BuyPolicyParams::default();
        disr.dormant_type = FrequencyType::FixedWithDisruption;
        assert!(init_buy_policy_parameters(&disr).is_err());
        disr.dormant_disruption = 4;
        disr.dormant_val = 1;
        disr.dormant_disruption_probability = 0.5;
        assert!(init_buy_policy_parameters(&disr).is_ok_and(|(_, d, _)| d.max().is_none()));
        let mut bad = BuyPolicyParams::default();
        bad.dormant_min = 3;
        bad.dormant_max = 1;
        assert_eq!(
            init_buy_policy_parameters(&bad),
            Err(CyclusError::Value("Dormant min larger than max."))
        );
    }

    #[test]
    fn a_size_distribution_without_max_is_refused() {
        let mut p = MatlBuyPolicy::new();
        let mut rng = RandomNumberGenerator::new();
        let size = match DoubleDist::exponential(1.0) {
            Ok(d) => d,
            Err(e) => panic!("exponential: {e:?}"),
        };
        assert!(p.init_with_dists(&mut rng, 0, 1.0, None, None, Some(size)).is_err());
    }
}
