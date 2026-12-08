// PROVENANCE
//   Upstream project: CYCLUS <https://github.com/cyclus/cyclus>
//   Upstream files:   src/toolkit/commodity_recipe_context.{h,cc},
//                     src/cyc_std.h (map_compare)
//   Upstream commit:  d4faab7ce0566ccb8febfcf50915cdeedee59db0
//   Upstream licence: BSD-3-Clause, GPLv3-compatible.
//   Copyright (c) 2010-2016, University of Wisconsin Computational Nuclear
//   Engineering Research Group.
//
//   Independent Rust translation, (C) 2026 Theodore Ong and the outram-park
//   contributors, AGPL-3.0-only. Relicensing is ONE-WAY.

//! Which commodity and recipe go with which: upstream
//! `toolkit::CommodityRecipeContext`.
//!
//! A facility that turns input commodities into output commodities (a
//! reactor taking `fresh_fuel` with recipe `uox` and returning `spent_fuel`
//! with recipe `spent_uox`) keeps these relations, plus which commodity each
//! resource it holds arrived as.
//!
//! # Translation notes
//!
//! - **Resources are named by object id.** Upstream keys the resource map on
//!   `Resource::Ptr::obj_id()`; this port's resources carry no id, so
//!   [`add_rsrc`](CommodityRecipeContext::add_rsrc) and its siblings take the
//!   id the caller tracks.
//! - **Reading inserts.** Upstream's readers (`out_commod`, `in_recipe`,
//!   `out_recipe`, `commod`) use `std::map::operator[]`, which inserts an
//!   empty string for a missing key; the inserted entry then counts in
//!   `==`. Reproduced: those readers take `&mut self`.
//! - **`==` compares the two commodity sets by size only**, then the four
//!   maps entry by entry (`map_compare`). Reproduced.
//! - Not ported: `InfileToDb`, `InitFrom`, `Snapshot` and `schema` (the
//!   `StateWrangler` database interface; this kernel has no database).
//!
//! # Verification
//!
//! Compared against libcyclus at the pin over 200 random sequences of 40
//! operations on two contexts, every query answer and every `==`/`!=`:
//! `verification_and_validation/cyclus_kernel_differential/` (row G7).

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::String;

/// Upstream `toolkit::CommodityRecipeContext`. See the [module docs](self).
#[derive(Debug, Clone, Default)]
pub struct CommodityRecipeContext {
    in_commods: BTreeSet<String>,
    out_commods: BTreeSet<String>,
    out_commod_map: BTreeMap<String, String>,
    in_recipes: BTreeMap<String, String>,
    out_recipes: BTreeMap<String, String>,
    rsrc_commod_map: BTreeMap<i32, String>,
}

impl CommodityRecipeContext {
    /// An empty context.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds an input commodity, its recipe, and the output commodity and
    /// recipe it becomes. Upstream `AddInCommod`.
    pub fn add_in_commod(&mut self, in_commod: &str, in_recipe: &str, out_commod: &str, out_recipe: &str) {
        self.in_commods.insert(in_commod.into());
        self.out_commods.insert(out_commod.into());
        self.out_commod_map.insert(in_commod.into(), out_commod.into());
        self.in_recipes.insert(in_commod.into(), in_recipe.into());
        self.out_recipes.insert(in_commod.into(), out_recipe.into());
    }

    /// Records that resource `obj_id` arrived as `commod`. Upstream
    /// `AddRsrc`.
    pub fn add_rsrc(&mut self, commod: &str, obj_id: i32) {
        self.rsrc_commod_map.insert(obj_id, commod.into());
    }

    /// Upstream `UpdateRsrc`, identical to [`add_rsrc`](Self::add_rsrc).
    pub fn update_rsrc(&mut self, commod: &str, obj_id: i32) {
        self.rsrc_commod_map.insert(obj_id, commod.into());
    }

    /// Forgets resource `obj_id`. Upstream `RemoveRsrc`.
    pub fn remove_rsrc(&mut self, obj_id: i32) {
        self.rsrc_commod_map.remove(&obj_id);
    }

    /// Replaces the recipe of an input commodity (adding the commodity to
    /// the recipe map, but not to [`in_commods`](Self::in_commods), if it was
    /// absent). Upstream `UpdateInRec`.
    pub fn update_in_rec(&mut self, in_commod: &str, recipe: &str) {
        self.in_recipes.insert(in_commod.into(), recipe.into());
    }

    /// The input commodities. Upstream `in_commods()`.
    #[must_use]
    pub fn in_commods(&self) -> &BTreeSet<String> {
        &self.in_commods
    }

    /// The output commodities. Upstream `out_commods()`.
    #[must_use]
    pub fn out_commods(&self) -> &BTreeSet<String> {
        &self.out_commods
    }

    /// The output commodity of `in_commod`, empty if unknown (and then
    /// inserted as empty, as upstream's `operator[]` does). Upstream
    /// `out_commod`.
    pub fn out_commod(&mut self, in_commod: &str) -> String {
        self.out_commod_map.entry(in_commod.into()).or_default().clone()
    }

    /// The input recipe of `in_commod`; inserts like
    /// [`out_commod`](Self::out_commod). Upstream `in_recipe`.
    pub fn in_recipe(&mut self, in_commod: &str) -> String {
        self.in_recipes.entry(in_commod.into()).or_default().clone()
    }

    /// The output recipe of `in_commod`; inserts like
    /// [`out_commod`](Self::out_commod). Upstream `out_recipe`.
    pub fn out_recipe(&mut self, in_commod: &str) -> String {
        self.out_recipes.entry(in_commod.into()).or_default().clone()
    }

    /// The commodity resource `obj_id` arrived as, empty if unknown (and
    /// then inserted). Upstream `commod`.
    pub fn commod(&mut self, obj_id: i32) -> String {
        self.rsrc_commod_map.entry(obj_id).or_default().clone()
    }
}

/// Upstream `operator==`: the commodity sets by **size** only, the four maps
/// by content.
impl PartialEq for CommodityRecipeContext {
    fn eq(&self, other: &Self) -> bool {
        self.in_commods.len() == other.in_commods.len()
            && self.out_commods.len() == other.out_commods.len()
            && self.out_commod_map == other.out_commod_map
            && self.in_recipes == other.in_recipes
            && self.out_recipes == other.out_recipes
            && self.rsrc_commod_map == other.rsrc_commod_map
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relations_round_trip_and_reads_insert() {
        let mut a = CommodityRecipeContext::new();
        a.add_in_commod("fresh", "uox", "spent", "spent_uox");
        a.add_rsrc("fresh", 7);
        a.update_rsrc("other", 7);
        assert_eq!(a.commod(7), "other");
        a.remove_rsrc(7);
        a.update_in_rec("fresh", "mox");
        assert_eq!(a.in_recipe("fresh"), "mox");
        assert_eq!(a.out_recipe("fresh"), "spent_uox");
        assert_eq!(a.out_commod("fresh"), "spent");
        assert_eq!(a.in_commods().len(), 1);
        assert_eq!(a.out_commods().len(), 1);
        let b = a.clone();
        assert!(a == b);
        // A read of a missing key inserts it, which changes equality.
        assert_eq!(a.commod(9), "");
        assert!(a != b);
    }

    #[test]
    fn equality_compares_commodity_sets_by_size_only() {
        let mut a = CommodityRecipeContext::new();
        let mut b = CommodityRecipeContext::new();
        a.add_in_commod("x", "r", "y", "s");
        b.add_in_commod("x", "r", "y", "s");
        a.in_commods.clear();
        a.in_commods.insert("other".into());
        assert!(a == b);
    }
}
