// SPDX-License-Identifier: AGPL-3.0-only
//! Choosing a connection's relation kind in the reader's connection windows
//! (GitHub #2093, #2094).
//!
//! - **Add connection…** (#2093): each target row offers **Supports** and
//!   **Contradicts**, so the researcher states their reasoning rather than
//!   adding a bare edge. Every other kind stays one click away under
//!   **more…**. New connections are never made `related_to` by default; the
//!   existing `related_to` records are read and shown unchanged (maintainer
//!   decision on #2093, 2026-12-15: option 1, UI only).
//! - **Connections** (#2094): each relation's kind is a dropdown in place of
//!   a button that cycled through all nine kinds, one write per click. The
//!   dropdown groups the common kinds with separators, and lists every other
//!   kind under "Other", so a record of any kind is shown as itself and can
//!   be kept.
//!
//! The choices are plain data and functions; the two `*_ui` functions only
//! draw them.

use eframe::egui;
use kovan_notes::autocomplete::{CandidateKind, LibraryCandidate};

use crate::relation::RelationKind;

/// The two kinds each Add-connection row offers as buttons (#2093).
pub(super) const ADD_BUTTONS: [RelationKind; 2] = [RelationKind::Supports, RelationKind::Contradicts];

/// The kinds behind a row's "more…" menu: every kind but [`ADD_BUTTONS`],
/// in [`RelationKind::ALL`]'s order.
pub(super) fn more_kinds() -> Vec<RelationKind> {
    RelationKind::ALL.into_iter().filter(|k| !ADD_BUTTONS.contains(k)).collect()
}

/// The Connections dropdown's groups, drawn with a separator between them
/// (#2094; the same grouping #2104 asks for). Visual only: no new kinds.
pub(super) const MENU_GROUPS: [&[RelationKind]; 3] = [
    &[RelationKind::Supports],
    &[RelationKind::Validates, RelationKind::VerifiedAgainst],
    &[RelationKind::Contradicts],
];

/// The kinds in no [`MENU_GROUPS`] group, listed under "Other" so a record
/// of any kind can be shown and kept.
pub(super) fn other_kinds() -> Vec<RelationKind> {
    RelationKind::ALL
        .into_iter()
        .filter(|k| !MENU_GROUPS.iter().any(|g| g.contains(k)))
        .collect()
}

/// A kind's name in these menus. `verified_against` reads as "verifies"
/// in the issue's wording (#2094, #2104), with the stored kind beside it so
/// the menu never hides what is written.
pub(super) fn menu_label(kind: RelationKind) -> &'static str {
    match kind {
        RelationKind::VerifiedAgainst => "verifies (verified against)",
        other => other.label(),
    }
}

/// The write a dropdown choice asks for: the chosen kind when it differs
/// from the current one, and nothing otherwise. Opening the menu, or
/// choosing the kind already stored, never writes.
pub(super) fn kind_change(current: RelationKind, chosen: Option<RelationKind>) -> Option<RelationKind> {
    match chosen {
        Some(kind) if kind != current => Some(kind),
        Some(_) | None => None,
    }
}

/// Whether a candidate is a concept (a topic or a project).
fn is_concept(c: &LibraryCandidate) -> bool {
    matches!(c.kind, CandidateKind::Topic | CandidateKind::Project)
}

/// The Add-connection target list, shorter (#2093): with nothing typed,
/// only concepts (topics and projects); once the user types, concepts
/// first, then papers and artifacts, each in their ranked order.
pub(super) fn shortlist(candidates: Vec<LibraryCandidate>, query: &str) -> Vec<LibraryCandidate> {
    let (concepts, rest): (Vec<_>, Vec<_>) = candidates.into_iter().partition(is_concept);
    match query.trim().is_empty() {
        true => concepts,
        false => concepts.into_iter().chain(rest).collect(),
    }
}

/// The heading the target list shows before `cur` (maintainer, 2026-12-17:
/// "separate the mindmap notes from other annotations with a horizontal
/// line"): a group's name where a group starts, `None` inside one. The
/// list is concepts first ([`shortlist`]), so there are at most two.
pub(super) fn group_heading(prev: Option<&LibraryCandidate>, cur: &LibraryCandidate) -> Option<&'static str> {
    let name = match is_concept(cur) {
        true => "Mind map concepts",
        false => "Papers and annotations",
    };
    match prev {
        Some(p) if is_concept(p) == is_concept(cur) => None,
        Some(_) | None => Some(name),
    }
}

/// A relation's kind as a grouped dropdown showing the current kind
/// (#2094). Returns the kind chosen this frame, if any; the caller writes
/// it only through [`kind_change`]. GUI drawing.
pub(super) fn grouped_kind_menu_ui(
    ui: &mut egui::Ui,
    id: &str,
    current: RelationKind,
) -> Option<RelationKind> {
    grouped_kind_choice_ui(ui, id, Some(current))
}

/// The same grouped dropdown with possibly nothing chosen yet (#2104: the
/// annotation form's relation, which the researcher must choose; there is
/// no default). Reads "choose relation…" until one is chosen. GUI drawing.
pub(super) fn grouped_kind_choice_ui(
    ui: &mut egui::Ui,
    id: &str,
    current: Option<RelationKind>,
) -> Option<RelationKind> {
    let mut chosen = None;
    let shown = match current {
        Some(k) => menu_label(k),
        None => "choose relation\u{2026}",
    };
    egui::ComboBox::from_id_salt(("relation-kind", id))
        .selected_text(shown)
        .show_ui(ui, |ui| {
            for (i, group) in MENU_GROUPS.iter().enumerate() {
                if i > 0 {
                    ui.separator();
                }
                for kind in group.iter() {
                    if ui.selectable_label(current == Some(*kind), menu_label(*kind)).clicked() {
                        chosen = Some(*kind);
                    }
                }
            }
            ui.separator();
            ui.weak("Other");
            for kind in other_kinds() {
                if ui.selectable_label(current == Some(kind), menu_label(kind)).clicked() {
                    chosen = Some(kind);
                }
            }
        });
    chosen
}

/// One Add-connection row's buttons: Supports, Contradicts and "more…"
/// (#2093). Returns the kind clicked this frame, if any. GUI drawing.
pub(super) fn add_buttons_ui(ui: &mut egui::Ui) -> Option<RelationKind> {
    let mut chosen = None;
    for kind in ADD_BUTTONS {
        if ui.button(kind.label()).clicked() {
            chosen = Some(kind);
        }
    }
    ui.menu_button("more\u{2026}", |ui| {
        for kind in more_kinds() {
            if ui.button(menu_label(kind)).clicked() {
                chosen = Some(kind);
                ui.close();
            }
        }
    });
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;
    use kovan_notes::autocomplete::Candidate;

    #[test]
    fn every_kind_is_reachable_from_both_windows_and_none_twice() {
        let mut add: Vec<RelationKind> = ADD_BUTTONS.to_vec();
        add.extend(more_kinds());
        assert_eq!(add.len(), RelationKind::ALL.len());
        assert!(RelationKind::ALL.iter().all(|k| add.contains(k)));

        let mut menu: Vec<RelationKind> = MENU_GROUPS.iter().flat_map(|g| g.iter().copied()).collect();
        menu.extend(other_kinds());
        assert_eq!(menu.len(), RelationKind::ALL.len());
        assert!(RelationKind::ALL.iter().all(|k| menu.contains(k)));
        assert!(other_kinds().contains(&RelationKind::RelatedTo), "related_to is shown as itself");
        assert_eq!(menu_label(RelationKind::RelatedTo), "related to");
    }

    #[test]
    fn only_a_different_choice_writes() {
        use RelationKind as K;
        assert_eq!(kind_change(K::Supports, Some(K::Contradicts)), Some(K::Contradicts));
        assert_eq!(kind_change(K::RelatedTo, None), None, "opening the menu writes nothing");
        assert_eq!(kind_change(K::RelatedTo, Some(K::RelatedTo)), None, "keeping the kind writes nothing");
        assert_eq!(kind_change(K::UsesDataFrom, Some(K::VerifiedAgainst)), Some(K::VerifiedAgainst));
    }

    #[test]
    fn the_target_list_shows_concepts_until_the_user_types() {
        let c = |kind: CandidateKind, node: &str| LibraryCandidate {
            kind,
            node: node.to_string(),
            candidate: Candidate { label: node.to_string(), detail: String::new(), insert_text: node.to_string() },
        };
        let all = || vec![c(CandidateKind::Paper, "paper:p"), c(CandidateKind::Topic, "collection:t"), c(CandidateKind::Artifact, "artifact:p#a"), c(CandidateKind::Project, "collection:j")];
        let nodes = |v: Vec<LibraryCandidate>| v.into_iter().map(|c| c.node).collect::<Vec<_>>();
        assert_eq!(nodes(shortlist(all(), "")), vec!["collection:t", "collection:j"]);
        assert_eq!(
            nodes(shortlist(all(), "p")),
            vec!["collection:t", "collection:j", "paper:p", "artifact:p#a"]
        );
        // A heading where each group starts, none inside a group.
        let list = shortlist(all(), "p");
        let headings: Vec<_> = (0..list.len()).map(|i| group_heading(i.checked_sub(1).map(|j| &list[j]), &list[i])).collect();
        assert_eq!(headings, vec![Some("Mind map concepts"), None, Some("Papers and annotations"), None]);
        let only_papers = vec![c(CandidateKind::Paper, "paper:p")];
        assert_eq!(group_heading(None, &only_papers[0]), Some("Papers and annotations"));
    }
}
