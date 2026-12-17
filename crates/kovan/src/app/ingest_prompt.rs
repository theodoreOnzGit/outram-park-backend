// SPDX-License-Identifier: AGPL-3.0-only
//! The "Ingest this PDF?" prompt (op-9sc7, GitHub #35 2026-09-01: "opening
//! new pdfs, kovan should ask if you want to ingest it"), as its own view
//! (GitHub #2097). Moved out of `app/mod.rs` on 2026-12-16.
//!
//! The prompt holds only the PDF it asks about. Like the setup dialog's
//! `SetupRequest`, it does not act on the answer: [`IngestPrompt::ui`]
//! returns an [`IngestPromptRequest`], and `DigitiseApp::handle_ingest_prompt`
//! carries it out.

use eframe::egui;

/// What the user answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum IngestPromptRequest {
    /// Ingest this PDF, through the usual "+ Ingest Literature…" form.
    Ingest(String),
    /// Leave it out of the library.
    Skip,
}

/// A just-opened PDF that is not yet part of the open Kovan library,
/// awaiting an Ingest/Skip decision.
#[derive(Debug, Default)]
pub(super) struct IngestPrompt {
    /// Absolute path, as a `String` to match `FileDialogTarget`'s own
    /// picked-path convention. `None` when nothing is asked.
    pub(super) path: Option<String>,
}

impl IngestPrompt {
    /// Ask about `path`, replacing any earlier question.
    pub(super) fn offer(&mut self, path: &str) {
        self.path = Some(path.to_string());
    }

    /// Drop the question unanswered (no library is open to ingest into).
    pub(super) fn dismiss(&mut self) {
        self.path = None;
    }

    /// Close the prompt with an answer: `ingest` true for "Ingest…", false
    /// for "Skip". `None` when nothing was asked.
    pub(super) fn answer(&mut self, ingest: bool) -> Option<IngestPromptRequest> {
        match self.path.take() {
            Some(path) if ingest => Some(IngestPromptRequest::Ingest(path)),
            Some(_) => Some(IngestPromptRequest::Skip),
            None => None,
        }
    }

    /// Draw the prompt, if one is pending, and return the answer the frame
    /// it is given. `auto_ingest` is the app's "Always ingest opened PDFs
    /// automatically" setting, which the prompt's checkbox edits. GUI
    /// drawing: reached headlessly through [`Self::answer`].
    pub(super) fn ui(
        &mut self,
        ctx: &egui::Context,
        auto_ingest: &mut bool,
    ) -> Option<IngestPromptRequest> {
        let path = match &self.path {
            Some(path) => path.clone(),
            None => return None,
        };
        let mut clicked: Option<bool> = None;
        egui::Window::new("Ingest this PDF?")
            .collapsible(false)
            .resizable(false)
            // #281: centred, like "Set up Kovan" — a prompt appears where the
            // user is looking, not in the top-left corner.
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(format!("{path} is not in your Kovan library yet."));
                ui.checkbox(auto_ingest, "Always ingest opened PDFs automatically");
                ui.horizontal(|ui| {
                    if ui.button("Ingest…").clicked() {
                        clicked = Some(true);
                    }
                    if ui.button("Skip").clicked() {
                        clicked = Some(false);
                    }
                });
            });
        match clicked {
            Some(ingest) => self.answer(ingest),
            None => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_closes_the_prompt_and_says_what_to_do() {
        let mut prompt = IngestPrompt::default();
        assert_eq!(prompt.answer(true), None, "nothing asked, nothing to do");
        prompt.offer("/a.pdf");
        assert_eq!(prompt.answer(true), Some(IngestPromptRequest::Ingest("/a.pdf".into())));
        assert_eq!(prompt.path, None);
        prompt.offer("/b.pdf");
        assert_eq!(prompt.answer(false), Some(IngestPromptRequest::Skip));
        assert_eq!(prompt.path, None);
        prompt.offer("/c.pdf");
        prompt.dismiss();
        assert_eq!(prompt.path, None);
    }
}
