// PROVENANCE
//   Upstream project: CYCAMORE <https://github.com/cyclus/cycamore>
//                     (and CYCLUS <https://github.com/cyclus/cyclus> for the
//                     supply/demand manager)
//   Upstream file:    cycamore src/growth_region.h, src/growth_region.cc;
//                     cyclus src/toolkit/supply_demand_manager.{h,cc}
//   Upstream commits: fee8c80190e0b91dafccae6b1a3129dc544441e8 (cycamore),
//                     d4faab7ce0566ccb8febfcf50915cdeedee59db0 (cyclus)
//   Upstream licence: BSD-3-Clause
//   Copyright (c) 2010-2016, University of Wisconsin Computational Nuclear
//   Engineering Research Group. All rights reserved.
//
//   Independent Rust translation, (C) 2026 Theodore Ong and the outram-park
//   contributors, AGPL-3.0-only. Relicensing is ONE-WAY.

//! A region that builds capacity to meet a demand curve.
//!
//! Each Tick, for every commodity with a demand curve (in name order), the
//! region evaluates the demand at the current step, subtracts the capacity
//! its institutions report (the **supply**, upstream
//! `SupplyDemandManager::Supply`), and if anything is unmet asks its
//! `ManagerInst`s for the cheapest set of builds that covers it
//! ([`make_build_decision`](crate::toolkit::building_manager::make_build_decision)).
//! The builds land on the next step. The Tick itself is driven by
//! [`Simulation`](super::Simulation), which owns the agents whose capacity
//! is summed; this type holds the configuration and registrations.
//!
//! Demand curves are given as upstream's input: per commodity, a list of
//! `(start, type, params)` pieces, assembled into one continuous piecewise
//! function by [`basic_function`] and
//! [`PiecewiseFunction::add_function`] (only the first piece is not joined
//! continuously).
//!
//! # Upstream requires COIN
//!
//! Upstream throws in the constructor unless CYCLUS and CYCAMORE were built
//! with COIN-OR (`CYCLUS_HAS_COIN`). The differential reference is the
//! pinned commits rebuilt with `-DDEFAULT_ALLOW_MILPS=TRUE`
//! (`verification_and_validation/cycamore_differential/growthregion.md`).

use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::agent::AgentId;
use crate::error::Result;
use crate::toolkit::symbolic::{basic_function, PiecewiseFunction, SymFunction};


/// Upstream `cycamore::GrowthRegion`.
#[derive(Debug, Clone, PartialEq)]
pub struct GrowthRegion {
    demands: BTreeMap<String, SymFunction>,
    managers: Vec<AgentId>,
    builders: Vec<AgentId>,
}

impl GrowthRegion {
    /// A region with the demand curve `pieces` for each commodity. Upstream
    /// `AddCommodityDemand_` for each `commodity_demand` entry.
    ///
    /// # Errors
    ///
    /// An unknown function type, a malformed parameter, or a piece starting
    /// at or before the previous one (see [`basic_function`] and
    /// [`PiecewiseFunction::add_function`]); upstream throws the same at
    /// deck load (`cycamore_differential` cases `g11`, `g12`).
    pub fn new(commodity_demand: &[(&str, &[(i64, &str, &str)])]) -> Result<Self> {
        let mut demands = BTreeMap::new();
        for (commod, pieces) in commodity_demand {
            let mut f = PiecewiseFunction::new();
            let mut continuous = false;
            for (start, kind, params) in pieces.iter() {
                let piece = match basic_function(kind, params) {
                    Ok(p) => p,
                    Err(e) => return Err(e),
                };
                // Upstream passes the int start time as a double.
                #[allow(clippy::cast_precision_loss)]
                let x = *start as f64;
                match f.add_function(piece, x, continuous) {
                    Ok(()) => {}
                    Err(e) => return Err(e),
                }
                continuous = true;
            }
            // std::map insert: the first registration of a name wins.
            demands
                .entry(commod.to_string())
                .or_insert(SymFunction::Piecewise(f));
        }
        Ok(Self {
            demands,
            managers: Vec::new(),
            builders: Vec::new(),
        })
    }

    /// The demand curves, by commodity name.
    #[must_use]
    pub fn demands(&self) -> &BTreeMap<String, SymFunction> {
        &self.demands
    }

    /// The demand for `commodity` at step `time`, or `None` if the region
    /// has no curve for it. Upstream `SupplyDemandManager::Demand`.
    #[must_use]
    pub fn demand(&self, commodity: &str, time: i64) -> Option<f64> {
        #[allow(clippy::cast_precision_loss)]
        let x = time as f64;
        self.demands.get(commodity).map(|f| f.value(x))
    }

    /// The institutions whose producers count as supply, in registration
    /// order.
    #[must_use]
    pub fn managers(&self) -> &[AgentId] {
        &self.managers
    }

    /// The institutions builds can be ordered from, in registration order.
    #[must_use]
    pub fn builders(&self) -> &[AgentId] {
        &self.builders
    }

    /// Upstream `Register_` for one child: a producer manager joins the
    /// supply, a builder the build decision; either registration is a
    /// no-op if repeated.
    pub fn register(&mut self, child: AgentId, is_manager: bool, is_builder: bool) {
        if is_manager && !self.managers.contains(&child) {
            self.managers.push(child);
        }
        if is_builder && !self.builders.contains(&child) {
            self.builders.push(child);
        }
    }

    /// Upstream `Unregister_` (from `DecomNotify`).
    pub fn unregister(&mut self, child: AgentId) {
        self.managers.retain(|m| *m != child);
        self.builders.retain(|b| *b != child);
    }

    /// Forgets every registration.
    pub fn clear(&mut self) {
        self.managers.clear();
        self.builders.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demand_curves_parse_and_registrations_have_set_semantics() {
        let lin: &[(i64, &str, &str)] = &[(0, "linear", "1 2")];
        let late: &[(i64, &str, &str)] = &[(1, "linear", "0 3")];
        let mut g = match GrowthRegion::new(&[("commodity1", lin), ("commodity2", late)]) {
            Ok(g) => g,
            Err(e) => panic!("{e:?}"),
        };
        assert_eq!(g.demand("commodity1", 3), Some(5.0));
        assert_eq!(g.demand("commodity2", 0), Some(0.0), "before its first piece");
        assert_eq!(g.demand("commodity2", 4), Some(3.0));
        assert_eq!(g.demand("other", 4), None);
        assert_eq!(g.demands().len(), 2);
        g.register(AgentId(1), true, true);
        g.register(AgentId(2), true, false);
        g.register(AgentId(1), true, true);
        assert_eq!(g.managers(), &[AgentId(1), AgentId(2)]);
        assert_eq!(g.builders(), &[AgentId(1)]);
        g.unregister(AgentId(1));
        assert_eq!(g.managers(), &[AgentId(2)]);
        assert!(g.builders().is_empty());
        g.clear();
        assert!(g.managers().is_empty());
        let bad: &[(i64, &str, &str)] = &[(0, "quadratic", "1 2 3")];
        assert!(GrowthRegion::new(&[("c", bad)]).is_err());
    }
}
