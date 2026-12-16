// SPDX-License-Identifier: AGPL-3.0-only
//! The Craft Report page (#2103): the stages of writing a report from a
//! Kovan library, in order. None is built yet, so each says "coming soon"
//! (maintainer, 2026-12-16: "U can show a coming soon"); the Bibliography,
//! which exists, is one click away.

/// The report-writing stages, in the order the page lists them (#2103).
pub(super) const STAGES: [&str; 7] = [
    "1. Dump Results",
    "2a. Craft Narrative",
    "2b. Literature Review",
    "3. Results & Discussion",
    "4. Final Framing",
    "5. Respond to Peer Review",
    "Give Peer Review",
];

/// Draws the page; true when the user asked for the Bibliography.
///
/// GUI drawing code, exempt from the reaching-test rule: it only lays out
/// [`STAGES`] and one button.
pub(super) fn craft_report_ui(ui: &mut egui::Ui) -> bool {
    ui.heading("Craft Report");
    ui.label("Write a report from this library, stage by stage.");
    ui.add_space(8.0);
    for stage in STAGES {
        ui.horizontal_wrapped(|ui| {
            ui.strong(stage);
            ui.weak("coming soon");
        });
    }
    ui.add_space(12.0);
    ui.button("Open the Bibliography").clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stages_are_listed_in_order() {
        assert_eq!(STAGES.len(), 7);
        assert_eq!(STAGES[0], "1. Dump Results");
        assert_eq!(STAGES[6], "Give Peer Review");
    }
}
