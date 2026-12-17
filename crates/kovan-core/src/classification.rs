//! Which topics and projects a paper or an artifact belongs to (kovan
//! design §7, §16).
//!
//! Moved here from `kovan::entity` on 2026-12-15 (GitHub #2119, PR 4),
//! because the artifact schema ([`crate::artifact::literature`]) embeds it.
//! `kovan::entity` re-exports both items; the serialised form is unchanged.

use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

/// The classification every paper lands in when the user has not chosen one.
///
/// kovan design §7 requires a paper to belong to at least one topic or project, and also
/// requires "an `Unsorted` inbox/classification for rapid ingestion" — this is
/// that inbox. Ingestion should file into it rather than leaving a paper
/// unclassified, so nothing is ever lost by being unfiled.
pub const UNSORTED: &str = "unsorted";

/// Which topics and projects an entity belongs to (§7, §16).
///
/// Values are slash-separated paths within the respective tree, e.g.
/// `"htgrs/materials/graphite-properties"` — matching §16's fine-grained
/// classification syntax exactly, so paper-level and artifact-level
/// classification are written the same way.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(crate = "serde")]
pub struct Classification {
    /// Topic paths, e.g. `"htgrs/thermal-hydraulics"`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub topics: Vec<String>,
    /// Project paths, e.g. `"outram-park"`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub projects: Vec<String>,
}

impl Classification {
    /// The inbox classification for a paper that has not been sorted yet — a
    /// single topic, [`UNSORTED`].
    pub fn unsorted() -> Self {
        Self {
            topics: vec![UNSORTED.to_string()],
            projects: Vec::new(),
        }
    }

    /// Whether this entity belongs to nothing at all.
    ///
    /// §7 forbids this for papers; `kovan::entity::EntityConfig::validate` enforces it.
    pub fn is_empty(&self) -> bool {
        self.topics.is_empty() && self.projects.is_empty()
    }

    /// Total number of classifications, across both trees.
    pub fn len(&self) -> usize {
        self.topics.len() + self.projects.len()
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    /// Methodology: the inbox classification, an empty one, and the count
    /// across both trees, as `kovan::entity` used them before the move.
    ///
    /// Result (2026-12-15): passes.
    #[test]
    fn the_inbox_is_one_topic_and_empty_means_nothing() {
        let u = Classification::unsorted();
        assert_eq!(u.topics, [UNSORTED]);
        assert!(!u.is_empty());
        assert_eq!(u.len(), 1);
        assert!(Classification::default().is_empty());
    }
}
