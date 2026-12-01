// PROVENANCE
//   Upstream project: CYCLUS <https://github.com/cyclus/cyclus>
//   Upstream file:    src/toolkit/commodity_producer_manager.{h,cc},
//                     src/toolkit/builder.h,
//                     src/toolkit/building_manager.{h,cc}
//   Upstream commit:  d4faab7ce0566ccb8febfcf50915cdeedee59db0
//   Upstream licence: BSD-3-Clause
//   Copyright (c) 2010-2016, University of Wisconsin Computational Nuclear
//   Engineering Research Group. All rights reserved.
//
//   Independent Rust translation, (C) 2026 Theodore Ong and the outram-park
//   contributors, AGPL-3.0-only. Relicensing is ONE-WAY.

//! Who produces what, who can build what, and how many to build.
//!
//! Three upstream toolkit pieces that the CYCAMORE hierarchy archetypes
//! (`DeployInst`, `ManagerInst`, `GrowthRegion`) are made of:
//!
//! | Here | Upstream | Holds |
//! |---|---|---|
//! | [`CommodityProducerManager`] | `CommodityProducerManager` | the facilities (by [`AgentId`]) whose production capacity counts as supply |
//! | [`Builder`] | `Builder` | the prototypes an institution can build, each with its production profile |
//! | [`make_build_decision`] | `BuildingManager::MakeBuildDecision` | the cheapest integer number of each buildable prototype that covers an unmet demand |
//!
//! # Pointers become ids, sets become insertion-ordered lists
//!
//! Upstream keeps `std::set<CommodityProducer*>`: ordered by **heap
//! address**. That order decides the summation order of
//! `TotalCapacity` and the column order of the build problem, and it carries
//! no meaning (`cycamore_differential` cases `g06`/`m03` show CYCLUS building
//! the second-listed prototype first). Here the lists keep registration
//! order, with set semantics (no duplicates by id). Supply sums therefore
//! agree bit for bit whenever capacities add exactly (all differential
//! cases but `g01`/`g13`, which agree too, see their docs), and same-step
//! build order is compared as a multiset.
//!
//! # The build decision is solved exactly, not by Cbc
//!
//! Upstream poses an integer program to COIN-OR Cbc: minimise
//! `sum(cost_i * n_i)` subject to `sum(capacity_i * n_i) >= demand`,
//! `n_i >= 0` integer, one column per (builder, buildable prototype) pair
//! that produces the commodity. [`make_build_decision`] solves the same
//! problem exactly by depth-first branch and bound. Two differences are
//! inherent and documented rather than hidden:
//!
//! - **Ties.** When several integer solutions share the optimal cost, Cbc
//!   returns whichever its search reaches; this solver returns the first it
//!   finds (columns in order, larger counts first) and replaces it only on a
//!   strictly lower cost. `cycamore_differential` case
//!   `g07_tie_between_prototypes` is such a tie, and the two differ there.
//! - **Tolerances.** Cbc accepts a row activity within its primal tolerance
//!   of the bound; here feasibility is exact (`>=`). The differential decks
//!   keep every unmet demand well away from a build boundary (smallest margin
//!   0.04, `g13`).

use alloc::string::String;
use alloc::vec::Vec;

use crate::agent::AgentId;
use crate::error::{CyclusError, Result};
use crate::toolkit::commodity::CommodityProducer;

/// The producers an agent manages. Upstream `CommodityProducerManager`.
///
/// `DeployInst` and `ManagerInst` register the facilities they build (and
/// `ManagerInst` its initial ones); a `GrowthRegion` sums their capacity as
/// supply.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CommodityProducerManager {
    producers: Vec<AgentId>,
}

impl CommodityProducerManager {
    /// An empty manager.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers `producer`; a second registration is a no-op, as inserting
    /// into upstream's `std::set` is. Upstream `Register`.
    pub fn register(&mut self, producer: AgentId) {
        if !self.producers.contains(&producer) {
            self.producers.push(producer);
        }
    }

    /// Unregisters `producer` if registered. Upstream `Unregister`.
    pub fn unregister(&mut self, producer: AgentId) {
        self.producers.retain(|p| *p != producer);
    }

    /// The registered producers, in registration order.
    #[must_use]
    pub fn producers(&self) -> &[AgentId] {
        &self.producers
    }

    /// Forgets every registration.
    pub fn clear(&mut self) {
        self.producers.clear();
    }
}

/// One prototype a [`Builder`] can build.
#[derive(Debug, Clone, PartialEq)]
pub struct BuildableProducer {
    /// The prototype name a build order is placed under: upstream's
    /// `agentcast->prototype()` of the registered prototype clone.
    pub prototype: String,
    /// What one instance would produce.
    pub producer: CommodityProducer,
}

/// The prototypes an institution can build. Upstream `Builder`.
///
/// Upstream registers a fresh clone of each listed prototype, so a
/// prototype listed twice is two producers (two columns of the build
/// problem). That is kept: entries are not deduplicated.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Builder {
    producers: Vec<BuildableProducer>,
}

impl Builder {
    /// An empty builder.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a buildable prototype. Upstream `Builder::Register`.
    pub fn register(&mut self, producer: BuildableProducer) {
        self.producers.push(producer);
    }

    /// The buildable prototypes, in registration order. Upstream
    /// `producers()`.
    #[must_use]
    pub fn producers(&self) -> &[BuildableProducer] {
        &self.producers
    }

    /// Forgets every registration.
    pub fn clear(&mut self) {
        self.producers.clear();
    }
}

/// One column of the build problem: what one more instance costs and adds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BuildColumn {
    /// Cost of one instance (upstream `CommodityProducer::Cost`).
    pub cost: f64,
    /// Capacity one instance adds (upstream `CommodityProducer::Capacity`),
    /// in the commodity's units per time step.
    pub capacity: f64,
}

/// An order to build `number` of column `column`. Upstream `BuildOrder`,
/// with the builder and producer pointers replaced by the column index the
/// caller resolves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuildOrder {
    /// Index into the columns passed to [`make_build_decision`].
    pub column: usize,
    /// How many to build; always positive.
    pub number: i64,
}

/// The cheapest integer combination of `columns` whose capacity covers
/// `demand`. Upstream `BuildingManager::MakeBuildDecision`.
///
/// Returns one order per column with a positive count, in column order (the
/// order upstream reads Cbc's solution vector). No columns, or a demand that
/// is not positive, gives no orders: upstream skips the solve for the
/// latter, and for the former its empty problem has nothing to return
/// (`cycamore_differential` case `g09_no_builder`).
///
/// # Errors
///
/// [`CyclusError::Value`] if a column's cost or capacity is not finite and
/// positive. Cbc would accept such a column and return an unbounded or
/// degenerate answer; no upstream archetype produces one (a `Source`'s
/// capacity and cost are both its throughput), so it is refused rather than
/// guessed at.
pub fn make_build_decision(columns: &[BuildColumn], demand: f64) -> Result<Vec<BuildOrder>> {
    let mut orders = Vec::new();
    if !(demand > 0.0) || columns.is_empty() {
        return Ok(orders);
    }
    for c in columns {
        if !(c.cost > 0.0 && c.cost < f64::INFINITY && c.capacity > 0.0 && c.capacity < f64::INFINITY) {
            return Err(CyclusError::Value(
                "a build column needs a finite positive cost and capacity",
            ));
        }
    }
    let mut search = Search {
        columns: columns.to_vec(),
        demand,
        counts: alloc::vec![0; columns.len()],
        best: None,
    };
    search.descend(0, 0.0, 0.0);
    match search.best {
        Some((_, counts)) => {
            for (column, n) in counts.into_iter().enumerate() {
                if n > 0 {
                    orders.push(BuildOrder { column, number: n });
                }
            }
            Ok(orders)
        }
        None => Err(CyclusError::State(
            "the build problem had no feasible solution",
        )),
    }
}

/// Depth-first branch and bound over the columns.
struct Search {
    columns: Vec<BuildColumn>,
    demand: f64,
    counts: Vec<i64>,
    best: Option<(f64, Vec<i64>)>,
}

impl Search {
    /// Fixes the count of column `i` and recurses; `cost` and `cap` are the
    /// totals of the columns fixed so far.
    fn descend(&mut self, i: usize, cost: f64, cap: f64) {
        if cap >= self.demand {
            // Feasible: every later column stays at zero.
            let better = match &self.best {
                None => true,
                Some((b, _)) => cost < *b,
            };
            if better {
                let mut counts = self.counts.clone();
                for c in counts.iter_mut().skip(i) {
                    *c = 0;
                }
                self.best = Some((cost, counts));
            }
            return;
        }
        if i == self.columns.len() {
            return;
        }
        // Lower bound: the remaining demand at the best cost per unit of
        // capacity among the columns still free (the LP relaxation).
        let mut ratio = f64::INFINITY;
        for c in &self.columns[i..] {
            let r = c.cost / c.capacity;
            if r < ratio {
                ratio = r;
            }
        }
        if let Some((b, _)) = &self.best {
            if cost + (self.demand - cap) * ratio >= *b {
                return;
            }
        }
        let col = self.columns[i];
        // Enough of this column alone to cover what remains; more is never
        // cheaper because every cost is positive.
        let mut n_max: i64 = 0;
        let mut c_acc = cap;
        while c_acc < self.demand {
            c_acc += col.capacity;
            n_max += 1;
        }
        let mut n = n_max;
        while n >= 0 {
            let mut c_cost = cost;
            let mut c_cap = cap;
            for _ in 0..n {
                c_cost += col.cost;
                c_cap += col.capacity;
            }
            self.counts[i] = n;
            self.descend(i + 1, c_cost, c_cap);
            n -= 1;
        }
        self.counts[i] = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn col(c: f64) -> BuildColumn {
        BuildColumn { cost: c, capacity: c }
    }

    fn run(cols: &[BuildColumn], d: f64) -> Vec<(usize, i64)> {
        match make_build_decision(cols, d) {
            Ok(o) => o.into_iter().map(|x| (x.column, x.number)).collect(),
            Err(e) => panic!("{e:?}"),
        }
    }

    #[test]
    fn the_cheapest_covering_combination_is_chosen() {
        // Upstream TestGrowth1's three decisions: unmet 2, 1, 0.9 with
        // capacities [1.1, 2].
        assert_eq!(run(&[col(1.1), col(2.0)], 2.0), alloc::vec![(1, 1)]);
        assert_eq!(run(&[col(1.1), col(2.0)], 1.0), alloc::vec![(0, 1)]);
        assert_eq!(run(&[col(1.1), col(2.0)], 0.9), alloc::vec![(0, 1)]);
        // [3, 5]: 7 -> 3 + 5; 4 -> 5; 6 -> 3 + 3.
        assert_eq!(run(&[col(3.0), col(5.0)], 7.0), alloc::vec![(0, 1), (1, 1)]);
        assert_eq!(run(&[col(3.0), col(5.0)], 4.0), alloc::vec![(1, 1)]);
        assert_eq!(run(&[col(3.0), col(5.0)], 6.0), alloc::vec![(0, 2)]);
        // A cheap-per-capacity column wins even when it overshoots.
        let cols = [BuildColumn { cost: 10.0, capacity: 1.0 }, BuildColumn { cost: 1.0, capacity: 100.0 }];
        assert_eq!(run(&cols, 2.0), alloc::vec![(1, 1)]);
    }

    #[test]
    fn a_tie_keeps_the_first_optimum_found() {
        // {A, A} and {B} both cost 2; the search tries A's larger counts first.
        assert_eq!(run(&[col(1.0), col(2.0)], 2.0), alloc::vec![(0, 2)]);
    }

    #[test]
    fn no_demand_or_no_columns_orders_nothing_and_bad_columns_are_refused() {
        assert!(run(&[col(1.0)], 0.0).is_empty());
        assert!(run(&[col(1.0)], -3.0).is_empty());
        assert!(run(&[], 5.0).is_empty());
        assert!(make_build_decision(&[col(0.0)], 1.0).is_err());
        assert!(make_build_decision(&[col(f64::MAX), BuildColumn { cost: 1.0, capacity: f64::INFINITY }], 1.0).is_err());
    }

    #[test]
    fn managers_and_builders_keep_registration_order_with_set_semantics() {
        let mut m = CommodityProducerManager::new();
        m.register(AgentId(5));
        m.register(AgentId(2));
        m.register(AgentId(5));
        assert_eq!(m.producers(), &[AgentId(5), AgentId(2)]);
        m.unregister(AgentId(5));
        assert_eq!(m.producers(), &[AgentId(2)]);
        m.clear();
        assert!(m.producers().is_empty());

        let mut b = Builder::new();
        let p = BuildableProducer { prototype: String::from("A"), producer: CommodityProducer::new() };
        b.register(p.clone());
        b.register(p);
        assert_eq!(b.producers().len(), 2, "a prototype listed twice is two columns");
        b.clear();
        assert!(b.producers().is_empty());
    }
}
