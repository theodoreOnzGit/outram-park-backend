// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.

//! Behaviour for the hierarchy agents: regions and institutions that build.
//!
//! Upstream gives `Region` and `Institution` subclasses virtual hooks
//! (`Build`, `EnterNotify`, `BuildNotify`, `DecomNotify`, `Tick`) and casts
//! between toolkit mix-ins (`CommodityProducerManager`, `Builder`). Here the
//! three CYCAMORE hierarchy archetypes are one enum, [`Hierarchy`], held by
//! [`Simulation`](super::Simulation) beside the agent arena; the agent's own
//! slot stays [`AgentKind::Inert`](super::AgentKind::Inert), so **hierarchy
//! agents never trade** (they are not facilities, and
//! [`Simulation::trading_agents`](super::Simulation::trading_agents) filters
//! on role anyway).
//!
//! A separate enum, rather than more `AgentKind` variants, is deliberate:
//! adding a facility archetype touches no `match` here, and adding a
//! hierarchy archetype touches no facility `match`.

use crate::agent::{AgentId, AgentRole};
use crate::toolkit::building_manager::{Builder, CommodityProducerManager};

use super::{DeployInst, GrowthRegion, ManagerInst};

/// A region or institution with behaviour. A plain `NullRegion`/`NullInst`
/// has none and is not represented here.
#[derive(Debug, Clone, PartialEq)]
pub enum Hierarchy {
    /// See [`DeployInst`].
    DeployInst(DeployInst),
    /// See [`ManagerInst`].
    ManagerInst(ManagerInst),
    /// See [`GrowthRegion`].
    GrowthRegion(GrowthRegion),
}

impl Hierarchy {
    /// The hierarchy level this archetype sits at.
    #[must_use]
    pub fn role(&self) -> AgentRole {
        match self {
            Self::DeployInst(_) | Self::ManagerInst(_) => AgentRole::Institution,
            Self::GrowthRegion(_) => AgentRole::Region,
        }
    }

    /// The `CommodityProducerManager` half, if this archetype has one
    /// (upstream's `dynamic_cast<CommodityProducerManager*>`).
    #[must_use]
    pub fn producer_manager(&self) -> Option<&CommodityProducerManager> {
        match self {
            Self::DeployInst(d) => Some(d.manager()),
            Self::ManagerInst(m) => Some(m.manager()),
            Self::GrowthRegion(_) => None,
        }
    }

    /// The `Builder` half, if any (upstream's `dynamic_cast<Builder*>`).
    #[must_use]
    pub fn builder(&self) -> Option<&Builder> {
        match self {
            Self::ManagerInst(m) => Some(m.builder()),
            Self::DeployInst(_) | Self::GrowthRegion(_) => None,
        }
    }

    /// Upstream `BuildNotify(child)` for a built facility: `DeployInst` and
    /// `ManagerInst` register it if it produces something.
    pub fn build_notify(&mut self, child: AgentId, is_producer: bool) {
        match self {
            Self::DeployInst(d) => {
                if is_producer {
                    d.manager_mut().register(child);
                }
            }
            Self::ManagerInst(m) => {
                if is_producer {
                    m.manager_mut().register(child);
                }
            }
            // Upstream GrowthRegion does not override BuildNotify.
            Self::GrowthRegion(_) => {}
        }
    }

    /// Upstream `DecomNotify(child)`: unregister it.
    pub fn decom_notify(&mut self, child: AgentId) {
        match self {
            Self::DeployInst(d) => d.manager_mut().unregister(child),
            Self::ManagerInst(m) => m.manager_mut().unregister(child),
            Self::GrowthRegion(g) => g.unregister(child),
        }
    }

    /// Drops every registration. Upstream re-creates every agent from its
    /// state variables when the simulation starts (`SimInit::Init`), and the
    /// registries are not state, so what was registered while the deck
    /// loaded is gone; each archetype's `EnterNotify` then registers what it
    /// does.
    pub fn reset_registrations(&mut self) {
        match self {
            Self::DeployInst(d) => d.manager_mut().clear(),
            Self::ManagerInst(m) => {
                m.manager_mut().clear();
                m.builder_mut().clear();
            }
            Self::GrowthRegion(g) => g.clear(),
        }
    }
}
