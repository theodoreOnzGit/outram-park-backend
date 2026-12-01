// PROVENANCE
//   Upstream project: CYCAMORE <https://github.com/cyclus/cycamore>
//   Upstream file:    src/mixer.h, src/mixer.cc
//   Upstream commit:  fee8c80190e0b91dafccae6b1a3129dc544441e8
//   Upstream licence: BSD-3-Clause
//   Copyright (c) 2010-2016, University of Wisconsin Computational Nuclear
//   Engineering Research Group. All rights reserved.
//
//   Independent Rust translation, (C) 2026 Theodore Ong and the outram-park
//   contributors, AGPL-3.0-only. Relicensing is ONE-WAY.

//! A mixer: blends N input streams in fixed mass ratios into one output.
//!
//! Upstream `cycamore::Mixer`. Each stream has a mixing ratio, an input buffer
//! of a given size and one or more commodities (each with a preference) that
//! fill it. Every [`tick`](Facility::tick) the mixer blends as much as the
//! output space, the stream buffers (`content / ratio`) and the throughput
//! allow; the output is sold by a default [`MatlSellPolicy`].
//!
//! # How a delivery finds its stream
//!
//! Upstream remembers which stream each `Request*` was made for
//! (`req_inventories_`). Requests here are identified by
//! [`RequestId`](crate::exchange::RequestId), whose portfolio index is
//! assigned by the driver, so the mixer records the stream of every portfolio
//! it posts and the driver tells it the index of the first one through
//! [`Facility::requests_posted`]. That keeps two streams that request the same
//! commodity apart, as upstream does.

use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::agent::AgentId;
use crate::comp_math::CompMap;
use crate::composition::{AtomicMasses, Composition};
use crate::context::Context;
use crate::error::{CyclusError, Result};
use crate::exchange::{BidPortfolio, RequestPortfolio};
use crate::limits::{CY_LARGE_DOUBLE, EPS_RSRC};
use crate::material::Material;
use crate::resource::Resource;
use crate::toolkit::matl_sell_policy::{MatlSellPolicy, UNPACKAGED, UNRESTRICTED};
use crate::toolkit::res_buf::{squash_all, ResBuf};

use super::{CommodRequests, Delivery, Facility, Order};

/// One input stream: upstream's `((mixing_ratio, buf_size), {commodity: pref})`.
#[derive(Debug, Clone, PartialEq)]
pub struct MixerStream {
    /// Mass ratio of this stream in the blend (renormalised over all streams).
    pub mixing_ratio: f64,
    /// Buffer size in kg; negative means unbounded.
    pub buf_size: f64,
    /// Commodities that fill the stream, with their request preferences.
    pub commodities: BTreeMap<String, f64>,
}

/// Upstream `cycamore::Mixer`.
#[derive(Debug, Clone, PartialEq)]
pub struct Mixer {
    streams: Vec<MixerStream>,
    mixing_ratios: Vec<f64>,
    streambufs: Vec<ResBuf>,
    out_commod: String,
    output: ResBuf,
    throughput: f64,
    sell: MatlSellPolicy,
    posted: Vec<usize>,
    first_portfolio: usize,
    entered: bool,
}

/// Upstream `std::min(a, b)`: `a` unless `b < a`.
fn cmin(a: f64, b: f64) -> f64 {
    if b < a {
        b
    } else {
        a
    }
}

impl Mixer {
    /// A mixer of `streams` into `out_commod`, with upstream's defaults for
    /// the output buffer size and throughput (`CY_LARGE_DOUBLE`).
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if there are no streams, a stream has no
    /// commodities, or the output commodity is empty.
    pub fn new(streams: Vec<MixerStream>, out_commod: &str) -> Result<Self> {
        if streams.is_empty() || streams.iter().any(|s| s.commodities.is_empty()) || out_commod.is_empty() {
            return Err(CyclusError::Value(
                "a mixer needs streams with commodities and an output commodity",
            ));
        }
        let output = match ResBuf::with_capacity(CY_LARGE_DOUBLE) {
            Ok(b) => b,
            Err(e) => return Err(e),
        };
        Ok(Self {
            streams,
            mixing_ratios: Vec::new(),
            streambufs: Vec::new(),
            out_commod: out_commod.to_string(),
            output,
            throughput: CY_LARGE_DOUBLE,
            sell: MatlSellPolicy::new(),
            posted: Vec::new(),
            first_portfolio: 0,
            entered: false,
        })
    }

    /// Upstream `out_buf_size`, kg.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if negative.
    pub fn with_out_buf_size(mut self, kg: f64) -> Result<Self> {
        match self.output.set_capacity(kg) {
            Ok(()) => Ok(self),
            Err(e) => Err(e),
        }
    }

    /// Upstream `throughput`, kg mixed per step.
    #[must_use]
    pub fn with_throughput(mut self, kg: f64) -> Self {
        self.throughput = kg;
        self
    }

    /// The renormalised mixing ratios (empty before the mixer enters).
    #[must_use]
    pub fn mixing_ratios(&self) -> &[f64] {
        &self.mixing_ratios
    }

    /// Upstream `EnterNotify`.
    fn enter(&mut self) -> Result<()> {
        self.mixing_ratios.clear();
        self.streambufs.clear();
        for s in &self.streams {
            self.mixing_ratios.push(s.mixing_ratio);
            let mut b = ResBuf::new();
            if s.buf_size >= 0.0 {
                match b.set_capacity(s.buf_size) {
                    Ok(()) => {}
                    Err(e) => return Err(e),
                }
            }
            self.streambufs.push(b);
        }
        let mut frac_sum = 0.0;
        for r in &self.mixing_ratios {
            frac_sum += *r;
        }
        if frac_sum != 0.0 {
            let k = 1.0 / frac_sum;
            for r in &mut self.mixing_ratios {
                *r *= k;
            }
        } else {
            #[allow(clippy::cast_precision_loss)]
            let n = self.mixing_ratios.len() as f64;
            for r in &mut self.mixing_ratios {
                *r = 1.0 / n;
            }
        }
        match self.sell.init(f64::MAX, false, 0.0, UNPACKAGED, UNRESTRICTED) {
            Ok(()) => {}
            Err(e) => return Err(e),
        }
        self.sell.set(&self.out_commod);
        self.entered = true;
        Ok(())
    }

    /// Upstream `Tick`'s mixing step.
    fn mix(&mut self, masses: &AtomicMasses) -> Result<()> {
        if !(self.output.quantity() < self.output.capacity()) {
            return Ok(());
        }
        let mut tgt_qty = self.output.space();
        for (b, r) in self.streambufs.iter().zip(&self.mixing_ratios) {
            tgt_qty = cmin(tgt_qty, b.quantity() / *r);
        }
        tgt_qty = cmin(tgt_qty, self.throughput);
        if !(tgt_qty > 0.0) {
            return Ok(());
        }
        let mut acc: Option<Material> = None;
        for i in 0..self.streambufs.len() {
            let pop_qty = self.mixing_ratios[i] * tgt_qty;
            let pieces = match self.streambufs[i].pop_qty_eps(pop_qty, EPS_RSRC) {
                Ok(v) => v,
                Err(e) => return Err(e),
            };
            let m = match squash_all(pieces, masses) {
                Ok(r) => match r.into_material() {
                    Ok(m) => m,
                    Err(e) => return Err(e),
                },
                Err(e) => return Err(e),
            };
            match acc.as_mut() {
                None => acc = Some(m),
                Some(a) => match a.absorb(m, masses) {
                    Ok(()) => {}
                    Err(e) => return Err(e),
                },
            }
        }
        match acc {
            Some(m) => match self.output.push(Resource::from(m)) {
                Ok(()) => Ok(()),
                Err(rej) => Err(CyclusError::from(rej)),
            },
            None => Ok(()),
        }
    }
}

impl Facility for Mixer {
    /// Upstream `Tick`: mix (after `EnterNotify` on the first call).
    fn tick(&mut self, _ctx: &mut Context) -> Result<()> {
        if !self.entered {
            match self.enter() {
                Ok(()) => {}
                Err(e) => return Err(e),
            }
        }
        // Absorb needs masses only for the atom basis; the mass fractions it
        // produces do not depend on them.
        self.mix(&AtomicMasses::MassNumber)
    }

    /// Upstream `GetMatlRequests`: one portfolio per stream with space.
    fn material_requests(&mut self, _ctx: &mut Context, me: AgentId) -> Result<Vec<RequestPortfolio>> {
        self.posted.clear();
        let mut ports = Vec::new();
        for (i, s) in self.streams.iter().enumerate() {
            let space = self.streambufs[i].space();
            if !(space > EPS_RSRC) {
                continue;
            }
            let blank = match Composition::from_mass(CompMap::new(), &AtomicMasses::MassNumber) {
                Ok(c) => c,
                Err(e) => return Err(e),
            };
            let m = match Material::new(space, blank) {
                Ok(m) => Resource::from(m),
                Err(e) => return Err(e),
            };
            let mut port = RequestPortfolio::new();
            let mut idx = Vec::new();
            for (commod, pref) in &s.commodities {
                match port.request(m.clone(), me, commod, *pref, false) {
                    Ok(k) => idx.push(k),
                    Err(e) => return Err(e),
                }
            }
            match port.add_mutual_reqs(&idx) {
                Ok(()) => {}
                Err(e) => return Err(e),
            }
            ports.push(port);
            self.posted.push(i);
        }
        Ok(ports)
    }

    fn requests_posted(&mut self, first_portfolio: usize) {
        self.first_portfolio = first_portfolio;
    }

    fn material_bids(
        &mut self,
        ctx: &mut Context,
        me: AgentId,
        commod_requests: &CommodRequests,
    ) -> Result<Vec<BidPortfolio>> {
        match self.sell.bids(ctx.rng_mut(), me, &self.output, commod_requests) {
            Ok(Some(p)) => Ok(alloc::vec![p]),
            Ok(None) => Ok(Vec::new()),
            Err(e) => Err(e),
        }
    }

    fn respond_to_trades(
        &mut self,
        ctx: &mut Context,
        orders: &[Order],
        masses: &AtomicMasses,
    ) -> Result<Vec<Resource>> {
        self.sell.trades(ctx.rng_mut(), &mut self.output, orders, masses)
    }

    /// Upstream `AcceptMatlTrades`: each delivery goes to the stream its
    /// request was made for.
    fn accept_trades(
        &mut self,
        _ctx: &mut Context,
        deliveries: Vec<Delivery>,
        _masses: &AtomicMasses,
    ) -> Result<()> {
        for d in deliveries {
            let p = d.trade.request.portfolio;
            let k = match p.checked_sub(self.first_portfolio) {
                Some(k) => k,
                None => return Err(CyclusError::Value("cycamore::Mixer was overmatched on requests")),
            };
            let stream = match self.posted.get(k) {
                Some(s) => *s,
                None => return Err(CyclusError::Value("cycamore::Mixer was overmatched on requests")),
            };
            match self.streambufs[stream].push(d.resource) {
                Ok(()) => {}
                Err(rej) => return Err(CyclusError::from(rej)),
            }
        }
        Ok(())
    }

    fn summary(&self) -> String {
        let mut s = String::from("Mixer producing ");
        s.push_str(&self.out_commod);
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(r: f64, b: f64, c: &str) -> MixerStream {
        let mut m = BTreeMap::new();
        m.insert(c.to_string(), 1.0);
        MixerStream {
            mixing_ratio: r,
            buf_size: b,
            commodities: m,
        }
    }

    #[test]
    fn ratios_are_renormalised_and_zero_sums_split_evenly() {
        let mut a = match Mixer::new(alloc::vec![stream(1.0, 1.0, "a"), stream(3.0, 1.0, "b")], "m") {
            Ok(m) => m,
            Err(e) => panic!("{e:?}"),
        };
        match a.enter() {
            Ok(()) => {}
            Err(e) => panic!("{e:?}"),
        }
        assert_eq!(a.mixing_ratios(), &[0.25, 0.75]);
        let mut z = match Mixer::new(alloc::vec![stream(0.0, 1.0, "a"), stream(0.0, 1.0, "b")], "m") {
            Ok(m) => m,
            Err(e) => panic!("{e:?}"),
        };
        match z.enter() {
            Ok(()) => {}
            Err(e) => panic!("{e:?}"),
        }
        assert_eq!(z.mixing_ratios(), &[0.5, 0.5]);
        assert!(Mixer::new(Vec::new(), "m").is_err());
    }
}
