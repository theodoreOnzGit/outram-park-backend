// PROVENANCE
//   Upstream project: CYCAMORE <https://github.com/cyclus/cycamore>
//   Upstream file:    src/manager_inst.h, src/manager_inst.cc,
//                     src/manager_inst_tests.cc
//   Upstream commit:  fee8c80190e0b91dafccae6b1a3129dc544441e8
//   Upstream licence: BSD-3-Clause
//   Copyright (c) 2010-2016, University of Wisconsin Computational Nuclear
//   Engineering Research Group. All rights reserved.
//
//   Independent Rust translation, (C) 2026 Theodore Ong and the outram-park
//   contributors, AGPL-3.0-only. Relicensing is ONE-WAY.

//! An institution that a `GrowthRegion` can order facilities from.
//!
//! A `ManagerInst` does nothing on its own. It is two registries:
//!
//! - a **`CommodityProducerManager`** of the facilities it owns that produce
//!   something (its initial facilities, registered when it enters, and every
//!   facility built under it afterwards), whose capacity is the region's
//!   supply; and
//! - a **`Builder`** of the listed prototypes that produce something, which
//!   are the columns of the region's build decision.
//!
//! A listed prototype that produces nothing (a `Sink`) is skipped, as
//! upstream's `dynamic_cast<CommodityProducer*>` skips it
//! (`cycamore_differential` case `m01`). An unknown prototype name fails when
//! the institution enters (`m06`).
//!
//! `latitude`/`longitude` are not ported (see `deploy_inst`).

use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::agent::AgentId;
use crate::error::Result;
use crate::toolkit::building_manager::{BuildableProducer, Builder, CommodityProducerManager};
use crate::toolkit::commodity::CommodityProducer;

use super::prototype::Prototypes;

/// Upstream `cycamore::ManagerInst`.
#[derive(Debug, Clone, PartialEq)]
pub struct ManagerInst {
    prototypes: Vec<String>,
    manager: CommodityProducerManager,
    builder: Builder,
}

impl ManagerInst {
    /// A manager able to build `prototypes`.
    #[must_use]
    pub fn new(prototypes: &[&str]) -> Self {
        Self {
            prototypes: prototypes.iter().map(|p| p.to_string()).collect(),
            manager: CommodityProducerManager::new(),
            builder: Builder::new(),
        }
    }

    /// The producing facilities registered so far.
    #[must_use]
    pub fn manager(&self) -> &CommodityProducerManager {
        &self.manager
    }

    pub(crate) fn manager_mut(&mut self) -> &mut CommodityProducerManager {
        &mut self.manager
    }

    /// The buildable prototypes registered at entry.
    #[must_use]
    pub fn builder(&self) -> &Builder {
        &self.builder
    }

    pub(crate) fn builder_mut(&mut self) -> &mut Builder {
        &mut self.builder
    }

    /// Upstream `ManagerInst::EnterNotify`: registers every child that is a
    /// producer, then every listed prototype that is one.
    ///
    /// `children` is each child's id with its production profile, if it has
    /// one.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Key`](crate::error::CyclusError::Key) for a listed
    /// prototype that is not registered (upstream `CreateAgent`).
    pub fn enter(
        &mut self,
        children: &[(AgentId, Option<CommodityProducer>)],
        protos: &Prototypes,
    ) -> Result<()> {
        for (id, producer) in children {
            if producer.is_some() {
                self.manager.register(*id);
            }
        }
        for key in &self.prototypes {
            let p = match protos.get(key) {
                Ok(p) => p,
                Err(e) => return Err(e),
            };
            if let Some(producer) = p.kind.commodity_producer() {
                self.builder.register(BuildableProducer {
                    prototype: p.name.clone(),
                    producer,
                });
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::Lifetime;
    use crate::agents::prototype::Prototype;
    use crate::agents::{AgentKind, Sink, Source};
    use crate::toolkit::commodity::Commodity;

    #[test]
    fn producers_register_and_non_producers_are_skipped() {
        // manager_inst_tests.cc productioncapacity, and upstream's
        // dynamic_cast filter.
        let src = match Source::new("c") {
            Ok(s) => match s.with_throughput(5.0) {
                Ok(s) => s,
                Err(e) => panic!("{e:?}"),
            },
            Err(e) => panic!("{e:?}"),
        };
        let snk = match Sink::new(&["c"]) {
            Ok(s) => s,
            Err(e) => panic!("{e:?}"),
        };
        let mut r = Prototypes::new();
        for (k, kind) in [("A", AgentKind::Source(src.clone())), ("K", AgentKind::Sink(snk))] {
            match r.add(k, Prototype::new(k, ":x", Lifetime::Forever, kind)) {
                Ok(()) => {}
                Err(e) => panic!("{e:?}"),
            }
        }
        let mut m = ManagerInst::new(&["K", "A"]);
        let children = [(AgentId(3), None), (AgentId(4), Some(src.commodity_producer()))];
        match m.enter(&children, &r) {
            Ok(()) => {}
            Err(e) => panic!("{e:?}"),
        }
        assert_eq!(m.manager().producers(), &[AgentId(4)]);
        assert_eq!(m.builder().producers().len(), 1);
        assert_eq!(m.builder().producers()[0].prototype, "A");
        assert_eq!(m.builder().producers()[0].producer.capacity(&Commodity::new("c")), 5.0);
        assert!(ManagerInst::new(&["X"]).enter(&[], &r).is_err());
    }
}
