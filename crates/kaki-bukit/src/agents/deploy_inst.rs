// PROVENANCE
//   Upstream project: CYCAMORE <https://github.com/cyclus/cycamore>
//   Upstream file:    src/deploy_inst.h, src/deploy_inst.cc,
//                     src/deploy_inst_tests.cc
//   Upstream commit:  fee8c80190e0b91dafccae6b1a3129dc544441e8
//   Upstream licence: BSD-3-Clause
//   Copyright (c) 2010-2016, University of Wisconsin Computational Nuclear
//   Engineering Research Group. All rights reserved.
//
//   Independent Rust translation, (C) 2026 Theodore Ong and the outram-park
//   contributors, AGPL-3.0-only. Relicensing is ONE-WAY.

//! An institution that deploys facilities on a fixed schedule.
//!
//! The deck lists prototypes with a build time and a count each, and
//! optionally a lifetime each that overrides the prototype's. Everything
//! happens once, when the institution is built: [`DeployInst::build`]
//! schedules every deployment. Built facilities that produce a commodity are
//! registered as supply for a parent `GrowthRegion`.
//!
//! # Upstream behaviour reproduced, including the odd parts
//!
//! All checked against CYCLUS at the pins (`tests/cycamore_differential_deployinst.rs`):
//!
//! - **A build time of 0 is an error.** The deck is loaded with the clock at
//!   0 and `Timer::SchedBuild` refuses `t <= time` (`d08`), unless that entry
//!   builds 0 (`d16`: the scheduling loop never runs).
//! - **`deployyear`** shifts every build time by
//!   `deployyear * 12 - (12 * y0 + m0)` (`d07`), with `m0` 1-based, so the
//!   shift from 2000-03 to 2001 is 9, not 10. A shifted time below 0 is an
//!   error (`d09`); one at or past the end is scheduled and never happens
//!   (`d10`, upstream only warns).
//! - **A lifetime override** registers a new prototype `<name>_life_<n>`
//!   (`_life_forever` for -1) when it differs from the prototype's own, once
//!   per institution. A second `DeployInst` asking for the same name fails,
//!   because `AddPrototype` refuses to overwrite (`d13`). Built agents keep
//!   the original prototype name (`d04`, `d06`). Lifetimes of 0 or below
//!   other than -1 are accepted and retire the agent on its entry step
//!   (`d05`).
//! - **Initial facilities are not registered as producers.** Upstream
//!   registers them while the deck loads, on objects `SimInit` then replaces;
//!   the replacement's `EnterNotify`, unlike `ManagerInst`'s, does not
//!   re-register children (`m09`).
//! - **A missing prototype** is found only when the build comes due
//!   (`d14`), unless `lifetimes` makes `build` look it up first.
//!
//! # Not ported
//!
//! `latitude`/`longitude` (`toolkit::Position`) only feed upstream's
//! `AgentPosition` output table; nothing in the simulation reads them.

use alloc::collections::BTreeSet;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::agent::{AgentId, Lifetime};
use crate::context::Context;
use crate::error::{CyclusError, Result};
use crate::toolkit::building_manager::CommodityProducerManager;

use super::prototype::{Prototype, Prototypes};

/// A fixed deployment schedule. Upstream `cycamore::DeployInst`.
#[derive(Debug, Clone, PartialEq)]
pub struct DeployInst {
    prototypes: Vec<String>,
    build_times: Vec<i64>,
    n_build: Vec<i64>,
    deployyear: i64,
    lifetimes: Vec<i64>,
    manager: CommodityProducerManager,
}

impl DeployInst {
    /// A schedule: build `n_build[i]` of `prototypes[i]` at `build_times[i]`.
    /// The three lists are checked against each other by
    /// [`validate`](Self::validate) when the institution enters, as
    /// upstream's `EnterNotify` does.
    #[must_use]
    pub fn new(prototypes: &[&str], build_times: &[i64], n_build: &[i64]) -> Self {
        Self {
            prototypes: prototypes.iter().map(|p| p.to_string()).collect(),
            build_times: build_times.to_vec(),
            n_build: n_build.to_vec(),
            deployyear: -1,
            lifetimes: Vec::new(),
            manager: CommodityProducerManager::new(),
        }
    }

    /// Lifetimes overriding each prototype's, same order (upstream
    /// `lifetimes`, `-1` for forever). Empty, the default, keeps the
    /// prototypes' own.
    #[must_use]
    pub fn with_lifetimes(mut self, lifetimes: &[i64]) -> Self {
        self.lifetimes = lifetimes.to_vec();
        self
    }

    /// The calendar year the build times count from (upstream
    /// `deployyear`, default -1: from the simulation start).
    #[must_use]
    pub fn with_deploy_year(mut self, year: i64) -> Self {
        self.deployyear = year;
        self
    }

    /// The producers registered so far (upstream's
    /// `CommodityProducerManager` base).
    #[must_use]
    pub fn manager(&self) -> &CommodityProducerManager {
        &self.manager
    }

    pub(crate) fn manager_mut(&mut self) -> &mut CommodityProducerManager {
        &mut self.manager
    }

    /// The list-length checks of upstream `DeployInst::EnterNotify`.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if `build_times` or `n_build` differ in length
    /// from `prototypes`, or `lifetimes` is non-empty and does too.
    pub fn validate(&self) -> Result<()> {
        let n = self.prototypes.len();
        if self.build_times.len() != n {
            return Err(CyclusError::Value(
                "DeployInst: build_times must have one value per prototype",
            ));
        }
        if self.n_build.len() != n {
            return Err(CyclusError::Value(
                "DeployInst: n_build must have one value per prototype",
            ));
        }
        if !self.lifetimes.is_empty() && self.lifetimes.len() != n {
            return Err(CyclusError::Value(
                "DeployInst: lifetimes must have one value per prototype",
            ));
        }
        Ok(())
    }

    /// Schedules every deployment, under `me`. Upstream `DeployInst::Build`
    /// (which first runs `EnterNotify`'s checks through
    /// `Institution::Build`), run while the deck loads.
    ///
    /// # Errors
    ///
    /// The checks of [`validate`](Self::validate); with `lifetimes`, an
    /// unknown prototype ([`CyclusError::Key`]) or a `_life_` prototype
    /// name already registered by someone else ([`CyclusError::Key`]); a
    /// shifted build time below 0 ([`CyclusError::Value`], upstream's `Deploy
    /// year is before simulation start`); a build time at or before the
    /// current step ([`Context::sched_build`]).
    pub fn build(&self, me: AgentId, ctx: &mut Context, protos: &mut Prototypes) -> Result<()> {
        match self.validate() {
            Ok(()) => {}
            Err(e) => return Err(e),
        }
        let info = ctx.timer().info().clone();
        let sim_start = 12 * i64::from(info.y0) + i64::from(info.m0);
        let mut d_t = 0;
        if self.deployyear != -1 {
            d_t += self.deployyear * 12 - sim_start;
        }
        let mut registered: BTreeSet<String> = BTreeSet::new();
        for i in 0..self.prototypes.len() {
            let mut proto = self.prototypes[i].clone();
            if self.lifetimes.len() == self.prototypes.len() {
                let base = match protos.get(&proto) {
                    Ok(p) => p.clone(),
                    Err(e) => return Err(e),
                };
                let want = self.lifetimes[i];
                if base.lifetime.as_upstream_int() != want {
                    let name = if want == -1 {
                        format!("{proto}_life_forever")
                    } else {
                        format!("{proto}_life_{want}")
                    };
                    proto = name;
                    if !registered.contains(&proto) {
                        registered.insert(proto.clone());
                        let copy = Prototype {
                            lifetime: Lifetime::from_upstream_int_unchecked(want),
                            ..base
                        };
                        match protos.add(&proto, copy) {
                            Ok(()) => {}
                            Err(e) => return Err(e),
                        }
                    }
                }
            }
            let t_build = self.build_times[i] + d_t;
            if t_build < 0 {
                return Err(CyclusError::Value(
                    "Deploy year is before simulation start. Adjust deployment time.",
                ));
            }
            // t_build >= duration: upstream warns and schedules anyway; the
            // timer stops before it comes due.
            for _ in 0..self.n_build[i] {
                match ctx.sched_build(me, &proto, t_build) {
                    Ok(()) => {}
                    Err(e) => return Err(e),
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::AgentKind;
    use crate::sim::SimInfo;

    fn ctx(y0: i32, m0: i32) -> Context {
        match Context::new(SimInfo::starting(30, y0, m0)) {
            Ok(c) => c,
            Err(e) => panic!("{e:?}"),
        }
    }

    fn protos() -> Prototypes {
        let mut r = Prototypes::new();
        match r.add("foobar", Prototype::new("foobar", ":x", Lifetime::Forever, AgentKind::Inert)) {
            Ok(()) => r,
            Err(e) => panic!("{e:?}"),
        }
    }

    #[test]
    fn upstream_deploy_year_case_lands_on_step_25() {
        // deploy_inst_tests.cc DeployYear: start 2010-01, deployyear 2012,
        // build time 2 -> 2012*12 - 24121 + 2 = 25.
        let mut c = ctx(2010, 1);
        let mut r = protos();
        let d = DeployInst::new(&["foobar"], &[2], &[3]).with_deploy_year(2012);
        match d.build(AgentId(1), &mut c, &mut r) {
            Ok(()) => {}
            Err(e) => panic!("{e:?}"),
        }
        assert_eq!(c.build_queue().len(), 3);
        assert!(c.build_queue().iter().all(|b| b.time == 25 && b.prototype == "foobar"));
        // DeployYearEarlyError: 2000 is before the start.
        let early = DeployInst::new(&["foobar"], &[2], &[3]).with_deploy_year(2000);
        assert!(early.build(AgentId(1), &mut c, &mut r).is_err());
    }

    #[test]
    fn lifetime_overrides_register_life_prototypes_once_per_institution() {
        // deploy_inst_tests.cc NoDupProtos.
        let mut c = ctx(2000, 1);
        let mut r = protos();
        let d = DeployInst::new(&["foobar", "foobar", "foobar"], &[1, 1, 2], &[1, 7, 3])
            .with_lifetimes(&[1, 1, -1]);
        match d.build(AgentId(1), &mut c, &mut r) {
            Ok(()) => {}
            Err(e) => panic!("{e:?}"),
        }
        assert!(r.contains("foobar_life_1"));
        assert!(!r.contains("foobar_life_forever"), "-1 equals the prototype's own");
        match r.get("foobar_life_1") {
            Ok(p) => {
                assert_eq!(p.name, "foobar");
                assert_eq!(p.lifetime, Lifetime::Steps(1));
            }
            Err(e) => panic!("{e:?}"),
        }
        assert_eq!(c.build_queue().len(), 11);
        // A second institution asking for the same name: upstream KeyError.
        assert!(DeployInst::new(&["foobar"], &[1], &[1]).with_lifetimes(&[1]).build(AgentId(2), &mut c, &mut r).is_err());
    }

    #[test]
    fn mismatched_lists_and_time_zero_are_errors() {
        let mut c = ctx(2000, 1);
        let mut r = protos();
        assert!(DeployInst::new(&["foobar"], &[1, 2], &[1]).validate().is_err());
        assert!(DeployInst::new(&["foobar"], &[1], &[]).validate().is_err());
        assert!(DeployInst::new(&["foobar"], &[1], &[1]).with_lifetimes(&[1, 2]).validate().is_err());
        assert!(DeployInst::new(&["foobar"], &[0], &[1]).build(AgentId(1), &mut c, &mut r).is_err());
        // ... unless nothing is built at 0.
        assert!(DeployInst::new(&["foobar"], &[0], &[0]).build(AgentId(1), &mut c, &mut r).is_ok());
    }
}
