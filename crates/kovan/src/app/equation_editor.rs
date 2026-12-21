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
    /// The caret line and text the preview last followed: it scrolls only
    /// when either changes, so it can be scrolled by hand between.
    followed: Option<(usize, String)>,
    /// When the preview last moved to follow the caret.
    last_follow: Option<std::time::Instant>,
}

/// How often, at most, the preview moves to follow the caret (maintainer,
/// 2026-12-21: "the syncing feels abit jittery ... maybe 0.5s"). Moving on
/// every keystroke jumped the preview about while typing.
pub(crate) const FOLLOW_EVERY: std::time::Duration = std::time::Duration::from_millis(500);

/// Whether the preview may follow again at `now`, having last followed at
/// `last`: at once the first time, then once [`FOLLOW_EVERY`] has passed;
/// otherwise how long is left to wait.
pub(crate) fn follow_due(last: Option<std::time::Instant>, now: std::time::Instant) -> Result<(), std::time::Duration> {
    match last {
        None => Ok(()),
        Some(t) => {
            let since = now.saturating_duration_since(t);
            if since >= FOLLOW_EVERY { Ok(()) } else { Err(FOLLOW_EVERY - since) }
        }
    }
}

impl EquationEditor {
    /// An editor of `id` (or a new equation) named `name`, holding `body`;
    /// a new one starts in Insert mode, ready to type.
    pub(crate) fn new(id: Option<String>, name: String, body: &str) -> Self {
        let mut kvim = KvimEditorState::default();
        // Line numbers, zz, "+y, f hop, scrolloff (2026-12-21).
        kvim.enable_vim_extras();
        kvim.load_text(body);
        if id.is_none() {
            kvim.begin_insert();
        } else {
            // The keyboard is the editor's from the first frame, so keys
            // work without clicking into it first.
            kvim.request_focus();
        }
        Self { id, name, kvim, preview: EquationPreview::default(), note: String::new(), cancel_armed: false, followed: None, last_follow: None }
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
            if ui.add(theme::button("Copy LaTeX")).on_hover_text("Copy the whole LaTeX source to the clipboard").clicked() {
                ui.ctx().copy_text(self.kvim.text());
                self.note = "LaTeX copied to the clipboard.".to_string();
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
        let view = ui.available_height() - 40.0;
        let mut area = egui::ScrollArea::vertical()
            .id_salt("equation-editor-preview")
            .auto_shrink([false, false])
            .max_height(view);
        // Follow the caret: its line at the same height as in the editor.
        let caret = self.kvim.caret_line();
        // At most every FOLLOW_EVERY; a change in between waits for it.
        if self.followed.as_ref().map(|(l, t)| (*l, t.as_str())) != Some((caret, text.as_str())) {
            let now = std::time::Instant::now();
            match follow_due(self.last_follow, now) {
                Ok(()) => {
                    if let Some(offset) = self.preview.offset_for(&text, caret, self.kvim.caret_fraction(), view) {
                        area = area.vertical_scroll_offset(offset);
                        self.followed = Some((caret, text.clone()));
                        self.last_follow = Some(now);
                    }
                }
                Err(wait) => ui.ctx().request_repaint_after(wait),
            }
        }
        area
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

    /// Methodology (maintainer, 2026-12-21: "relative line numbers, line
    /// numbers, and all my other neovim key bindings ... zz, "+y ... f to
    /// start the hop keybindings"; "vim.opt.scrolloff ... about 10 lines";
    /// "for this equation editor"). The equation editor's kvim is driven
    /// key by key through the extras, and drawn headless.
    /// Pass: `zz` asks for a scroll and leaves the text; `"+yy` hands the
    /// line to the clipboard, leaves the text, the caret and `.` alone;
    /// `"+p` asks for the clipboard and puts what arrives; `f` shows hop
    /// labels and a label jumps; `f` after an operator and `"` in Insert
    /// are Vim's own; the gutter shows the caret's line absolute and the
    /// rest relative; the mode is at the bottom left; Copy LaTeX is there.
    ///
    /// Result (2026-12-21): passes.
    #[test]
    fn vim_extras_in_the_equation_editor() {
        use kopitiam_neovim::editor::EditorResponse;
        let body = "first line\nsecond line\nthird line\n";
        let mut ed = EquationEditor::new(Some("e".into()), "E".into(), body);
        let k = &mut ed.kvim;

        assert!(matches!(k.vim_feed_for_test("zz").last(), Some(EditorResponse::Scroll(_))));
        assert_eq!(k.text(), body);

        k.vim_feed_for_test("j\"+yy");
        assert_eq!(k.take_copy_for_test().as_deref(), Some("second line\n"), "\"+yy copies the line");
        assert_eq!((k.text().as_str(), k.caret_line()), (body, 1), "and changes nothing");
        k.vim_feed_for_test(".");
        assert_eq!(k.text(), body, "the hidden read leaves nothing for . to repeat");

        k.vim_feed_for_test("\"+p");
        assert!(k.paste_requested_for_test(), "\"+p asks egui for the clipboard");
        assert!(k.vim_paste("pasted\n"));
        assert_eq!(k.text(), "first line\nsecond line\npasted\nthird line\n", "and puts it linewise");
        assert!(!k.vim_paste("again"), "only the one waiting paste is taken");

        k.vim_feed_for_test("gg\"+yiw");
        assert_eq!(k.take_copy_for_test().as_deref(), Some("first"), "a charwise yank");

        // f hops: labels on the visible words; typing one jumps there.
        k.vim_feed_for_test("f");
        let labels = k.hop_labels();
        assert_eq!(labels.len(), 7, "a label per word (first line second line pasted third line): {labels:?}");
        let third = labels[5].clone(); // "third"
        k.vim_feed_for_test(&third);
        assert!(k.hop_labels().is_empty());
        assert_eq!(k.caret_line(), 3, "jumped to the third line's first word");
        // After an operator, f is Vim's find-char.
        k.vim_feed_for_test("0dfl");
        assert_eq!(k.text().lines().nth(3), Some("ine"));
        // In Insert mode `"` and `f` are typed.
        k.vim_feed_for_test("i\"f<Esc>");
        assert_eq!(k.text().lines().nth(3), Some("\"fine"));

        // Drawn: gutter, mode at the bottom left, Copy LaTeX.
        let mut ed = EquationEditor::new(Some("e".into()), "E".into(), body);
        ed.kvim.vim_feed_for_test("j");
        let ctx = egui::Context::default();
        bugis::style::install_fonts(&ctx);
        bugis::Theme::GruvboxDark.apply(&ctx);
        let size = egui::vec2(1200.0, 700.0);
        let mut shots = crate::app::headless_shot::Shooter::default();
        let mut texts = Vec::new();
        for _ in 0..3 {
            let out = shots.frame_with_events(&ctx, size, Vec::new(), |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let _ = ed.ui(ui, "hint", "back");
                });
            });
            texts = out
                .shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) => Some((t.galley.job.text.clone(), t.galley.rect.translate(t.pos.to_vec2()))),
                    _ => None,
                })
                .collect::<Vec<(String, egui::Rect)>>();
            if let Some(d) = std::env::var_os("KOVAN_SHOT_DIR") {
                shots.save(&ctx, out, size, ctx.global_style().visuals.panel_fill, &std::path::PathBuf::from(d).join("equation-editor-vim.png"));
            }
        }
        let at = |t: &str| texts.iter().find(|(s, _)| s == t).map(|(_, r)| *r).unwrap_or_else(|| panic!("{t}: {texts:?}"));
        let (one_above, current, one_below) = (at("1"), at("2"), at("first line"));
        assert!(one_above.max.x <= one_below.min.x, "the gutter is left of the text");
        assert!((current.center().y - at("second line").center().y).abs() < 2.0, "the caret's line shows 2, absolute");
        let mode = at("NORMAL");
        assert!(mode.min.y > at("third line").max.y && mode.min.x < 40.0, "the mode is at the bottom left: {mode:?}");
        at("Copy LaTeX");

        // The hop labels are drawn over the words.
        ed.kvim.vim_feed_for_test("f");
        let out = shots.frame_with_events(&ctx, size, Vec::new(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = ed.ui(ui, "hint", "back");
            });
        });
        if let Some(d) = std::env::var_os("KOVAN_SHOT_DIR") {
            shots.save(&ctx, out.clone(), size, ctx.global_style().visuals.panel_fill, &std::path::PathBuf::from(d).join("equation-editor-hop.png"));
        }
        let drawn: Vec<String> = out.shapes.iter().filter_map(|c| match &c.shape {
            egui::Shape::Text(t) => Some(t.galley.job.text.clone()),
            _ => None,
        }).collect();
        for label in ed.kvim.hop_labels() {
            assert!(drawn.contains(&label), "label {label} drawn: {drawn:?}");
        }
    }

    /// The preview follows at most every 0.5 s (2026-12-21, "the syncing
    /// feels abit jittery"): at once the first time, then not again until
    /// FOLLOW_EVERY has passed, saying how long is left.
    #[test]
    fn the_preview_follows_at_most_every_half_second() {
        let t = std::time::Instant::now();
        assert_eq!(FOLLOW_EVERY, std::time::Duration::from_millis(500));
        assert_eq!(follow_due(None, t), Ok(()));
        assert_eq!(follow_due(Some(t), t + std::time::Duration::from_millis(200)), Err(std::time::Duration::from_millis(300)));
        assert_eq!(follow_due(Some(t), t + FOLLOW_EVERY), Ok(()));
    }

    /// The preview follows the caret: its paragraph's line sits at the
    /// caret's height in the editor (2026-12-21). Paragraphs map to their
    /// source lines; a caret on a blank line takes the paragraph above.
    #[test]
    fn the_preview_offset_follows_the_caret() {
        use super::super::equation_render::block_spans;
        let body = "a\nb\n\n% only a comment\n\n$$x$$\n";
        let spans: Vec<(usize, usize)> = block_spans(body).into_iter().map(|(_, l)| l).collect();
        assert_eq!(spans, [(0, 1), (5, 5)]);
        let mut p = EquationPreview::default();
        p.set_placed_for_test(vec![(0.0, 100.0), (500.0, 600.0)]);
        assert_eq!(p.offset_for(body, 5, 0.0, 300.0), Some(550.0), "the caret's paragraph at the top");
        assert_eq!(p.offset_for(body, 5, 0.5, 300.0), Some(400.0), "or mid-window");
        assert_eq!(p.offset_for(body, 2, 0.0, 300.0), Some(75.0), "a blank line: the paragraph above, at its last line");
        assert_eq!(p.offset_for(body, 0, 0.5, 300.0), Some(0.0), "never above the top");
    }
}
