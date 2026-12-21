// SPDX-License-Identifier: AGPL-3.0-only
//! The one equation editor (maintainer, 2026-12-21: "Refactor the
//! kvim/typst/mitex interface so both the mindmap version and the craft
//! report version use the same code and schema"): Kvim on the left, the
//! live Typst + MiTeX preview on the right ([`super::equation_render`]),
//! **Save and go back** at the top left with the name beside it. Craft
//! Report's Dump Results and the mind map's equations both draw this; the
//! caller saves where its equation lives (a report's `data/<name>.tex`,
//! or `equations/<slug>/<slug>.tex`), both in the one `.tex` format of
//! `kovan_core::research::equation`.

use super::equation_render::EquationPreview;
use super::kvim_editor::{EditorSignal, KvimEditorState};
use super::theme;

/// Below this width the editor stacks the preview under Kvim.
pub(crate) const EDITOR_COLUMNS_MIN: f32 = 700.0;

/// What the researcher asked for this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct EditorIntent {
    /// Save the buffer (Save and go back, `:w`, `:wq`).
    pub save: bool,
    /// Leave the editor (after the save, if one was asked for and it went
    /// through; at once for `:q` and `:q!`).
    pub back: bool,
    /// Delete the equation (the caller confirms first; offered only when
    /// the caller asks for it and the equation has been saved).
    pub delete: bool,
}

/// An equation open in the editor.
pub(crate) struct EquationEditor {
    /// Where it is saved: a report's dataset id or an equation's slug;
    /// `None` until its first save.
    pub id: Option<String>,
    /// Its name.
    pub name: String,
    /// The Kvim buffer holding the LaTeX body.
    pub kvim: KvimEditorState,
    /// The live preview of the buffer.
    pub preview: EquationPreview,
    /// Why the last save or `:q` did not go through.
    pub note: String,
    /// Cancel was pressed once with unsaved changes: the next press
    /// discards them (2026-12-21).
    cancel_armed: bool,
}

impl EquationEditor {
    /// An editor of `id` (or a new equation) named `name`, holding `body`;
    /// a new one starts in Insert mode, ready to type.
    pub(crate) fn new(id: Option<String>, name: String, body: &str) -> Self {
        let mut kvim = KvimEditorState::default();
        kvim.load_text(body);
        if id.is_none() {
            kvim.begin_insert();
        }
        Self { id, name, kvim, preview: EquationPreview::default(), note: String::new(), cancel_armed: false }
    }

    /// The buffer's text.
    pub(crate) fn text(&self) -> String {
        self.kvim.text()
    }

    /// The name to save under: the typed one, or "Equation".
    pub(crate) fn name_to_save(&self) -> String {
        if self.name.trim().is_empty() {
            "Equation".to_string()
        } else {
            self.name.trim().to_string()
        }
    }

    /// The save went through: the buffer is clean and the note cleared.
    pub(crate) fn saved(&mut self) {
        self.note.clear();
        self.kvim.mark_saved();
    }

    /// The save failed for `reason`, shown above the editor.
    pub(crate) fn failed(&mut self, reason: &str) {
        self.note = format!("Not saved: {reason}");
    }

    /// Whether the preview is still typesetting (tests and screenshots).
    #[cfg(test)]
    pub(crate) fn busy(&self) -> bool {
        self.preview.busy()
    }

    /// Draw the editor: **Save and go back** and the name on top, `hint`
    /// (where it is saved) under them, then Kvim and the preview side by
    /// side (stacked when narrow), and say what was asked for. `:q` with
    /// unsaved changes stays, with a note.
    ///
    /// GUI drawing code, exempt from the reaching-test rule; drawn by
    /// `craft_report`'s `write_equation_saves_a_tex_dataset_and_goes_back`
    /// and `mindmap`'s `add_equation_here_opens_the_editor_and_saves_a_folder`.
    pub(crate) fn ui(&mut self, ui: &mut egui::Ui, hint: &str, back_hover: &str) -> EditorIntent {
        self.ui_with_delete(ui, hint, back_hover, false)
    }

    /// [`Self::ui`], with a **Delete equation** button beside the name
    /// when `offer_delete` and the equation has been saved (the mind map's
    /// equations, 2026-12-21; Craft Report deletes its datasets its own way).
    ///
    /// GUI drawing code, exempt from the reaching-test rule; drawn by the
    /// tests named on [`Self::ui`].
    pub(crate) fn ui_with_delete(&mut self, ui: &mut egui::Ui, hint: &str, back_hover: &str, offer_delete: bool) -> EditorIntent {
        let mut intent = EditorIntent::default();
        ui.horizontal_wrapped(|ui| {
            if ui.add(theme::primary_button(ui, "Save and go back")).on_hover_text(back_hover).clicked() {
                intent = EditorIntent { save: true, back: true, delete: false };
            }
            // Leave without saving (maintainer, 2026-12-21: a discard
            // button in both the mind map and Craft Report). With unsaved
            // changes the first press warns and the second discards them:
            // losing work keeps an explicit confirmation (UI rule 5).
            if ui.add(theme::button("Cancel")).on_hover_text("Leave without saving; unsaved changes are discarded (asks first)").clicked() {
                match self.cancel_intent() {
                    Some(i) => intent = i,
                    None => {}
                }
            }
            ui.label(theme::prominent("Name"));
            ui.add(egui::TextEdit::singleline(&mut self.name).hint_text("equation name").desired_width(260.0));
            if self.kvim.is_modified() {
                ui.label(theme::metadata("unsaved"));
            }
            if offer_delete && self.id.is_some() && ui.add(theme::button("Delete equation")).on_hover_text("Delete this equation's folder and its connections (asks first)").clicked() {
                intent.delete = true;
            }
        });
        ui.add(egui::Label::new(theme::supporting(hint)).wrap());
        if !self.note.is_empty() {
            ui.add(egui::Label::new(egui::RichText::new(&self.note).color(ui.visuals().warn_fg_color)).wrap());
        }
        ui.separator();
        let signal = if ui.available_width() >= EDITOR_COLUMNS_MIN {
            let mut signal = None;
            ui.columns(2, |cols| {
                signal = self.kvim.ui(&mut cols[0], None);
                self.preview_column(&mut cols[1]);
            });
            signal
        } else {
            let h = (ui.available_height() * 0.5).max(240.0);
            let signal = ui.allocate_ui(egui::vec2(ui.available_width(), h), |ui| self.kvim.ui(ui, None)).inner;
            ui.separator();
            self.preview_column(ui);
            signal
        };
        match signal {
            Some(EditorSignal::Write) => intent.save = true,
            Some(EditorSignal::WriteThenQuit) => intent = EditorIntent { save: true, back: true, delete: false },
            Some(EditorSignal::Quit) => intent = EditorIntent { save: false, back: true, delete: false },
            Some(EditorSignal::QuitUnsaved) => {
                self.note = "Unsaved changes: Save and go back keeps them, :q! leaves without saving.".to_string();
            }
            None => {}
        }
        intent
    }

    /// What a press of **Cancel** asks for: leave at once when nothing is
    /// unsaved, or on the second press; otherwise arm it and say so.
    pub(crate) fn cancel_intent(&mut self) -> Option<EditorIntent> {
        if !self.kvim.is_modified() || self.cancel_armed {
            self.cancel_armed = false;
            return Some(EditorIntent { save: false, back: true, delete: false });
        }
        self.cancel_armed = true;
        self.note = "Unsaved changes will be lost: press Cancel again to discard them, or Save and go back to keep them.".to_string();
        None
    }

    /// The preview column: the typeset buffer, scrolling, and the credit.
    ///
    /// GUI drawing code, exempt from the reaching-test rule; drawn by the
    /// tests named on [`Self::ui`].
    fn preview_column(&mut self, ui: &mut egui::Ui) {
        ui.label(theme::prominent("Preview"));
        let text = self.kvim.text();
        egui::ScrollArea::vertical()
            .id_salt("equation-editor-preview")
            .auto_shrink([false, false])
            .max_height(ui.available_height() - 40.0)
            .show(ui, |ui| {
                self.preview.ui(ui, &text);
            });
        credits(ui);
    }
}

/// The credit for the equation preview (maintainer, 2026-12-21: "be sure
/// to credit them properly in KOVAN"): each project, its authors, licence
/// and home page. `NOTICE` holds the same, with the licence texts.
///
/// GUI drawing code, exempt from the reaching-test rule; drawn by the
/// tests named on [`EquationEditor::ui`].
fn credits(ui: &mut egui::Ui) {
    egui::CollapsingHeader::new(theme::metadata("Typeset live by Typst and MiTeX, in STIX Two. Credits"))
        .id_salt("equation-editor-credits")
        .show(ui, |ui| {
            for (name, who, licence, url) in CREDITS {
                ui.horizontal_wrapped(|ui| {
                    ui.hyperlink_to(theme::supporting(name), url);
                    ui.label(theme::metadata(format!("{who}. {licence}.")));
                });
            }
            ui.add(egui::Label::new(theme::metadata(
                "The preview is MiTeX's reading of the LaTeX; the saved .tex, compiled by LaTeX, is the authority.",
            )).wrap());
        });
}

/// `(project, authors, licence, home page)` for [`credits`].
const CREDITS: [(&str, &str, &str, &str); 3] = [
    ("Typst 0.15.1", "The Typst Project Developers", "Apache-2.0", "https://github.com/typst/typst"),
    ("MiTeX 0.2.4", "Myriad-Dreamin, OrangeX4, Enter-tainer and the MiTeX contributors", "Apache-2.0; its Typst scope vendored and adapted to Typst 0.15", "https://github.com/mitex-rs/mitex"),
    ("STIX Two Math and Text 2.13", "The STIX Fonts Project Authors; STIX Fonts is a trademark of the IEEE", "SIL Open Font License 1.1", "https://github.com/stipub/stixfonts"),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// Methodology (maintainer, 2026-12-21: a discard button in both the
    /// mind map and Craft Report): **Cancel** leaves at once when nothing
    /// is unsaved; with unsaved changes the first press warns and leaves
    /// nothing, the second leaves without saving. Pass: as stated.
    ///
    /// Result (2026-12-21): passes.
    #[test]
    fn cancel_discards_unsaved_changes_on_the_second_press() {
        let left = Some(EditorIntent { save: false, back: true, delete: false });
        let mut clean = EquationEditor::new(None, "E".into(), "$$a$$");
        assert_eq!(clean.cancel_intent(), left, "nothing unsaved: leave at once");

        let mut dirty = EquationEditor::new(None, "E".into(), "$$a$$");
        dirty.kvim.paste("x");
        assert!(dirty.kvim.is_modified());
        assert_eq!(dirty.cancel_intent(), None, "first press only warns");
        assert!(dirty.note.contains("press Cancel again"));
        assert_eq!(dirty.cancel_intent(), left, "second press discards");
    }
}
