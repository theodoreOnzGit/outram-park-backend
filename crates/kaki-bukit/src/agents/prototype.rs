// PROVENANCE
//   Upstream project: CYCLUS <https://github.com/cyclus/cyclus>
//   Upstream file:    src/context.h, src/context.cc (AddPrototype,
//                     CreateAgent)
//   Upstream commit:  d4faab7ce0566ccb8febfcf50915cdeedee59db0
//   Upstream licence: BSD-3-Clause
//   Copyright (c) 2010-2016, University of Wisconsin Computational Nuclear
//   Engineering Research Group. All rights reserved.
//
//   Independent Rust translation, (C) 2026 Theodore Ong and the outram-park
//   contributors, AGPL-3.0-only. Relicensing is ONE-WAY.

//! The prototype registry: named facility templates that can be built
//! during a simulation.
//!
//! Upstream `Context` keeps `std::map<std::string, Agent*> protos_`;
//! `AddPrototype` registers a configured agent under a name and
//! `CreateAgent` clones it. Here a [`Prototype`] is the configured
//! [`AgentKind`] plus the agent-level settings (prototype name, spec,
//! lifetime), and building one is cloning it — the same thing, without the
//! dynamic cast.
//!
//! The registry key and the prototype's own [`name`](Prototype::name) can
//! differ, exactly as upstream: `DeployInst` registers a copy of `S` with a
//! different lifetime under the key `S_life_2`, and the agents built from it
//! are still called `S`.

use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};

use crate::agent::Lifetime;
use crate::error::{CyclusError, Result};

use super::AgentKind;

/// A buildable facility template. Upstream a prototype `Agent*` in
/// `Context::protos_`.
#[derive(Debug, Clone, PartialEq)]
pub struct Prototype {
    /// The prototype name every agent built from this carries (upstream
    /// `Agent::prototype()`).
    pub name: String,
    /// The archetype spec, e.g. `":cycamore:Source"`.
    pub spec: String,
    /// The lifetime every agent built from this starts with.
    pub lifetime: Lifetime,
    /// The configured archetype, cloned at each build.
    pub kind: AgentKind,
}

impl Prototype {
    /// A prototype named `name`.
    #[must_use]
    pub fn new(name: &str, spec: &str, lifetime: Lifetime, kind: AgentKind) -> Self {
        Self {
            name: name.to_string(),
            spec: spec.to_string(),
            lifetime,
            kind,
        }
    }
}

/// The registry. Upstream `Context::protos_` with `AddPrototype` and the
/// lookup half of `CreateAgent`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Prototypes {
    protos: BTreeMap<String, Prototype>,
}

impl Prototypes {
    /// An empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers `proto` under `key`. Upstream `Context::AddPrototype(name,
    /// p)` (no overwrite).
    ///
    /// # Errors
    ///
    /// [`CyclusError::Key`] if `key` is already registered: upstream's
    /// `Prototype name ... has already been added and cannot be
    /// overwritten.` (`cycamore_differential` case
    /// `d13_two_insts_same_lifetime_proto`).
    pub fn add(&mut self, key: &str, proto: Prototype) -> Result<()> {
        if self.protos.contains_key(key) {
            return Err(CyclusError::Key(
                "Prototype name has already been added and cannot be overwritten.",
            ));
        }
        self.protos.insert(key.to_string(), proto);
        Ok(())
    }

    /// The prototype registered under `key`. Upstream `CreateAgent`'s
    /// lookup.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Key`], upstream's `Invalid prototype name`.
    pub fn get(&self, key: &str) -> Result<&Prototype> {
        match self.protos.get(key) {
            Some(p) => Ok(p),
            None => Err(CyclusError::Key("Invalid prototype name")),
        }
    }

    /// `true` if `key` is registered.
    #[must_use]
    pub fn contains(&self, key: &str) -> bool {
        self.protos.contains_key(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_registers_once_and_unknown_names_are_key_errors() {
        let mut r = Prototypes::new();
        let p = Prototype::new("S", ":cycamore:Source", Lifetime::Forever, AgentKind::Inert);
        assert!(r.add("S", p.clone()).is_ok());
        assert!(r.contains("S"));
        assert!(r.add("S", p.clone()).is_err());
        assert!(r.add("S_life_2", p).is_ok());
        match r.get("S_life_2") {
            Ok(q) => assert_eq!(q.name, "S"),
            Err(e) => panic!("{e:?}"),
        }
        assert_eq!(r.get("X"), Err(CyclusError::Key("Invalid prototype name")));
    }
}
