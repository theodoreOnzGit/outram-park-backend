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
    /// A caret line and text not followed yet, and when it first showed.
    changed: Option<((usize, String), std::time::Instant)>,
}

/// How long the caret and text must rest before the preview follows
/// (2026-12-21: "the syncing feels abit jittery"; a 500 ms throttle the
/// same day was "slightly better"): it moves once typing pauses, as
/// markdown-preview.nvim does, never in the middle of a burst.
pub(crate) const FOLLOW_AFTER: std::time::Duration = std::time::Duration::from_millis(300);

/// Whether a change first seen at `since` has rested long enough at
/// `now`; otherwise how long is left.
pub(crate) fn follow_due(since: std::time::Instant, now: std::time::Instant) -> Result<(), std::time::Duration> {
    let rested = now.saturating_duration_since(since);
    if rested >= FOLLOW_AFTER { Ok(()) } else { Err(FOLLOW_AFTER - rested) }
}

impl EquationEditor {
    /// An editor of `id` (or a new equation) named `name`, holding `body`;
    /// a new one starts in Insert mode, ready to type.
    pub(crate) fn new(id: Option<String>, name: String, body: &str) -> Self {
        let mut kvim = KvimEditorState::default();
        // Line numbers, zz, "+y, f hop, scrolloff (2026-12-21).
        kvim.enable_vim_extras();
        // LaTeX commands and environments, offered as typed (gh:#2163).
        kvim.enable_latex_completion();
        kvim.load_text(body);
        if id.is_none() {
            kvim.begin_insert();
        } else {
            // The keyboard is the editor's from the first frame, so keys
            // work without clicking into it first.
            kvim.request_focus();
        }
        Self { id, name, kvim, preview: EquationPreview::default(), note: String::new(), cancel_armed: false, followed: None, changed: None }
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
        // Follow once the caret and text have rested FOLLOW_AFTER.
        let caret = self.kvim.caret_line();
        let mut follow = false;
        if self.followed.as_ref().map(|(l, t)| (*l, t.as_str())) != Some((caret, text.as_str())) {
            let now = std::time::Instant::now();
            let same = self.changed.as_ref().map(|((l, t), _)| (*l, t.as_str())) == Some((caret, text.as_str()));
            if !same {
                self.changed = Some(((caret, text.clone()), now));
            }
            let since = self.changed.as_ref().map(|(_, t)| *t).unwrap_or(now);
            match follow_due(since, now) {
                // A paragraph still typesetting has no height yet: wait.
                Ok(()) if self.preview.busy() => ui.ctx().request_repaint_after(FOLLOW_AFTER),
                Ok(()) => {
                    follow = true;
                    self.followed = Some((caret, text.clone()));
                    self.changed = None;
                }
                Err(wait) => ui.ctx().request_repaint_after(wait),
            }
        }
        let clicked = egui::ScrollArea::vertical()
            .id_salt("equation-editor-preview")
            .auto_shrink([false, false])
            .max_height(view)
            .show(ui, |ui| self.preview.ui_following(ui, &text, Some((caret, follow))))
            .inner;
        // A click on a paragraph takes the editor to its line (2026-12-21).
        if let Some(line) = clicked {
            self.kvim.jump_to_line(line + 1);
            self.kvim.request_focus();
        }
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
const CREDITS: [(&str, &str, &str, &str); 4] = [
    ("texlab 5.26.0 (LaTeX completion)", "Eric Förster, Patrick Förster and the texlab contributors", "GPL-3.0; command lists and providers ported", "https://github.com/latex-lsp/texlab"),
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

        // Scroll past the end (2026-12-21, "the last equations are still at
        // the bottom of the screen"): `G` then `zz` brings the last line to
        // mid-window, with no blank lines typed below it.
        let long: String = (1..=60).map(|i| format!("line {i}\n")).collect();
        let mut ed = EquationEditor::new(Some("e".into()), "E".into(), &long);
        let mut last = egui::Rect::NOTHING;
        for step in 0..30 {
            if step == 2 {
                ed.kvim.vim_feed_for_test("G");
            }
            if step == 4 {
                ed.kvim.vim_feed_for_test("zz");
            }
            let out = shots.frame_with_events(&ctx, size, Vec::new(), |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let _ = ed.ui(ui, "hint", "back");
                });
            });
            if let Some(r) = out.shapes.iter().find_map(|c| match &c.shape {
                egui::Shape::Text(t) if t.galley.job.text == "line 60" => Some(t.galley.rect.translate(t.pos.to_vec2())),
                _ => None,
            }) {
                last = r;
            }
            if step == 29 {
                if let Some(d) = std::env::var_os("KOVAN_SHOT_DIR") {
                    shots.save(&ctx, out, size, ctx.global_style().visuals.panel_fill, &std::path::PathBuf::from(d).join("equation-editor-zz-at-end.png"));
                }
            }
        }
        assert!(last.center().y > 0.3 * size.y && last.center().y < 0.7 * size.y, "the last line mid-window: {last:?}");
    }

    /// The preview follows once the caret has rested 0.3 s (2026-12-21,
    /// "the syncing feels abit jittery"), saying how long is left before.
    #[test]
    fn the_preview_follows_once_typing_pauses() {
        let t = std::time::Instant::now();
        assert_eq!(FOLLOW_AFTER, std::time::Duration::from_millis(300));
        assert_eq!(follow_due(t, t + std::time::Duration::from_millis(100)), Err(std::time::Duration::from_millis(200)));
        assert_eq!(follow_due(t, t + FOLLOW_AFTER), Ok(()));
    }

    /// The preview moves only when it must (2026-12-21, after "the
    /// syncing feels abit jittery"): a paragraph inside the middle 60 % of
    /// the window leaves it still; one outside, or off screen, is centred;
    /// a paragraph taller than 60 % of the window is followed by the
    /// caret's line in it. Paragraphs map to their source lines, and a
    /// blank line takes the paragraph above.
    #[test]
    fn the_preview_moves_only_when_the_caret_paragraph_leaves_the_middle() {
        use super::super::equation_render::{block_spans, follow_target, paragraph_of};
        let body = "a\nb\n\n% only a comment\n\n$$x$$\n";
        let spans: Vec<(usize, usize)> = block_spans(body).into_iter().map(|(_, l)| l).collect();
        assert_eq!(spans, [(0, 1), (5, 5)]);
        assert_eq!(paragraph_of(body, 2), Some((0, 0.75)), "a blank line: the paragraph above, its last line");
        assert_eq!(paragraph_of(body, 5), Some((1, 0.5)));
        let view = (0.0, 1000.0); // middle 60 %: 200 to 800
        assert_eq!(follow_target((300.0, 400.0), 0.5, view), None, "comfortably in view: still");
        assert_eq!(follow_target((750.0, 850.0), 0.5, view), Some(800.0), "near the bottom: centred");
        assert_eq!(follow_target((1500.0, 1600.0), 0.5, view), Some(1550.0), "off screen: centred");
        assert_eq!(follow_target((0.0, 2000.0), 0.25, view), None, "a tall paragraph, caret line at 500: still");
        assert_eq!(follow_target((0.0, 2000.0), 0.75, view), Some(1500.0), "its caret line off screen: that line centred");
    }

    /// Methodology (maintainer, 2026-12-21: "clicking on any equation in
    /// the preview should also bring us to the right line in kvim editor").
    /// A body of prose, a displayed equation and a four-line `align` is
    /// typeset and drawn headless; clicks land on the second paragraph and
    /// near the top and bottom of the third.
    /// Pass: the caret goes to the displayed equation's line, and to the
    /// first and last lines of the `align`; `line_at` maps a click's
    /// height to the line at the same fraction of the paragraph.
    ///
    /// Result (2026-12-21): passes.
    #[test]
    fn clicking_a_paragraph_in_the_preview_moves_the_caret_to_its_line() {
        use super::super::equation_render::line_at;
        assert_eq!(line_at((4, 7), (100.0, 200.0), 101.0), 4);
        assert_eq!(line_at((4, 7), (100.0, 200.0), 160.0), 6);
        assert_eq!(line_at((4, 7), (100.0, 200.0), 260.0), 7, "below: the last line");
        assert_eq!(line_at((2, 2), (0.0, 50.0), 25.0), 2);

        let body = "Heat flows down the gradient.\n\n$$q = -k \\nabla T$$\n\n\\begin{align}\na &= b \\\\\nc &= d\n\\end{align}\n";
        let mut ed = EquationEditor::new(Some("e".into()), "E".into(), body);
        let ctx = egui::Context::default();
        bugis::style::install_fonts(&ctx);
        bugis::Theme::GruvboxDark.apply(&ctx);
        let size = egui::vec2(1200.0, 700.0);
        let mut shots = crate::app::headless_shot::Shooter::default();
        let mut frame = |ed: &mut EquationEditor, events: Vec<egui::Event>| {
            let _ = shots.frame_with_events(&ctx, size, events, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let _ = ed.ui(ui, "hint", "back");
                });
            });
        };
        // Typeset all three paragraphs.
        for _ in 0..2000 {
            frame(&mut ed, Vec::new());
            let drawn = (0..3).all(|i| ed.preview.paragraph_rect(i).is_some_and(|r| r.height() > 4.0));
            if drawn && !ed.preview.busy() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        frame(&mut ed, Vec::new());
        let click = |at: egui::Pos2| -> Vec<Vec<egui::Event>> {
            [true, false]
                .iter()
                .map(|pressed| {
                    vec![
                        egui::Event::PointerMoved(at),
                        egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: *pressed, modifiers: Default::default() },
                    ]
                })
                .collect()
        };
        let mut click_at = |ed: &mut EquationEditor, i: usize, fraction: f32| {
            let r = ed.preview.paragraph_rect(i).unwrap_or_else(|| panic!("paragraph {i} drawn"));
            for events in click(egui::pos2(r.center().x, r.top() + fraction * r.height())) {
                frame(ed, events);
            }
            // Wait out egui's double-click window between clicks.
            for _ in 0..40 {
                frame(ed, Vec::new());
            }
            ed.kvim.caret_line()
        };
        assert_eq!(click_at(&mut ed, 1, 0.5), 2, "the displayed equation's line");
        assert_eq!(click_at(&mut ed, 2, 0.05), 4, "the align's first line");
        assert_eq!(click_at(&mut ed, 2, 0.95), 7, "the align's last line");
        assert_eq!(click_at(&mut ed, 0, 0.5), 0, "the prose");
    }

    /// Methodology (maintainer, 2026-12-21: "my search and substitute
    /// keybinds don't work in visual mode, they should"). Keys are fed
    /// through the equation editor's kvim.
    /// Pass: `:` in Visual opens `:{first},{last}` for the selected lines,
    /// so `s///g` substitutes only there, in V and v; `/` and `?` extend
    /// the selection to the match (Esc leaves it as it was); `n` and `*`
    /// extend it too; the selection's mode is kept.
    ///
    /// Result (2026-12-21): passes.
    #[test]
    fn search_and_substitute_work_in_visual_mode() {
        let body = "a one\na two\na three\na four\n";
        let fresh = || EquationEditor::new(Some("e".into()), "E".into(), body);

        let mut ed = fresh();
        ed.kvim.vim_feed_for_test("jVj:");
        assert_eq!(ed.kvim.command_line_text().as_deref(), Some("2,3"), "the selection as a range");
        ed.kvim.vim_feed_for_test("s/a/X/g<CR>");
        assert_eq!(ed.kvim.text(), "a one\nX two\nX three\na four\n");

        let mut ed = fresh();
        ed.kvim.vim_feed_for_test("jvj:s/a/X/<CR>");
        assert_eq!(ed.kvim.text(), "a one\nX two\nX three\na four\n", "charwise: its lines");

        let mut ed = fresh();
        ed.kvim.vim_feed_for_test("v/thr<CR>");
        assert_eq!(ed.kvim.mode_label(), "VISUAL");
        ed.kvim.vim_feed_for_test("d");
        assert_eq!(ed.kvim.text(), "hree\na four\n", "v/thr then d: up to and on the match");

        let mut ed = fresh();
        ed.kvim.vim_feed_for_test("3jV?two<CR>d");
        assert_eq!(ed.kvim.text(), "a one\n", "V?two: the lines back to the match");

        let mut ed = fresh();
        ed.kvim.vim_feed_for_test("Vj/fou<Esc>d");
        assert_eq!(ed.kvim.text(), "a three\na four\n", "Esc leaves the selection as it was");

        let mut ed = fresh();
        ed.kvim.vim_feed_for_test("/o<CR>ggvn");
        assert_eq!(ed.kvim.mode_label(), "VISUAL");
        ed.kvim.vim_feed_for_test("d");
        assert_eq!(ed.kvim.text(), "ne\na two\na three\na four\n", "n extends the selection");
    }

    /// Methodology (maintainer, 2027-01-01: "my numbered hjkl commands don't
    /// work in visual mode eg. 6k doesn't move me up 6 lines"). Keys are fed
    /// through the equation editor's kvim on a twelve-line body.
    /// Pass: in `v` and `V`, `6k`, `10j`, `3l`, `5G` and `2gg` move as in
    /// Vim, the selection following; a count does not carry over; `0` alone
    /// still goes to the line's start; Normal mode's counts are unchanged.
    #[test]
    fn counts_work_in_visual_mode() {
        let body: String = (1..=12).map(|i| format!("line {i}\n")).collect();
        let mut ed = EquationEditor::new(Some("e".into()), "E".into(), &body);
        let mut at = |keys: &str| {
            ed.kvim.vim_feed_for_test(keys);
            ed.kvim.caret_line() + 1
        };
        assert_eq!(at("8G"), 8, "Normal mode");
        assert_eq!(at("V6k"), 2);
        assert_eq!(at("10j"), 12);
        assert_eq!(at("k"), 11, "the count does not carry over");
        assert_eq!(at("5G"), 5);
        assert_eq!(at("2gg"), 2);
        assert_eq!(at("<Esc>v6j"), 8);

        let mut ed = EquationEditor::new(Some("e".into()), "E".into(), "abcdef\n");
        ed.kvim.vim_feed_for_test("v3ld");
        assert_eq!(ed.text(), "ef\n", "v3l selects four characters");
        let mut ed = EquationEditor::new(Some("e".into()), "E".into(), "abcdef\n");
        ed.kvim.vim_feed_for_test("3lv0d");
        assert_eq!(ed.text(), "ef\n", "0 alone is the line's start");
    }

    /// Methodology (maintainer, 2027-01-01: "file issues to have the
    /// equation editor have proper vim motions", then "fix em"): keys are
    /// typed into the equation editor's kvim on a fixed body; the expected
    /// text is what Neovim 0.13.0 (`--clean`) gave for the same keys.
    /// Pass: identical text. Covers gh:#2256 (Ctrl chords in Visual),
    /// gh:#2257 and gh:#2258.
    ///
    /// Result (2027-01-01): passes. Known differences left are gh:#2259.
    #[test]
    fn visual_mode_matches_neovim() {
        let body = "alpha beta gamma\ndelta (eps, zeta) eta\n\ntheta iota\nmu nu";
        let rest = "\n\ntheta iota\nmu nu";
        let two = |a: &str, b: &str| format!("{a}\n{b}{rest}");
        let (a, b) = ("alpha beta gamma", "delta (eps, zeta) eta");
        let cases: [(&str, String); 22] = [
            ("v<C-d>", body.to_string()),
            ("verx", two("xxxxx beta gamma", b)),
            ("Vrx", two("xxxxxxxxxxxxxxxx", b)),
            ("vjerx", two("xxxxxxxxxxxxxxxx", "xxxxx (eps, zeta) eta")),
            ("vjJ", format!("{a} {b}{rest}")),
            ("vjgJ", format!("{a}{b}{rest}")),
            ("veD", format!("{b}{rest}")),
            ("veX", format!("{b}{rest}")),
            ("veC!<Esc>", format!("!\n{b}{rest}")),
            ("veS!<Esc>", format!("!\n{b}{rest}")),
            ("VjC!<Esc>", format!("!{rest}")),
            ("S!<Esc>", format!("!\n{b}{rest}")),
            ("cc!<Esc>", format!("!\n{b}{rest}")),
            ("jf", body.to_string()),
            ("<C-v>jlrx", two("xxpha beta gamma", "xxlta (eps, zeta) eta")),
            ("<C-v>jlld", two("ha beta gamma", "ta (eps, zeta) eta")),
            ("<C-v>jllId <Esc>", two("d alpha beta gamma", "d delta (eps, zeta) eta")),
            ("<C-v>jllA!<Esc>", two("alp!ha beta gamma", "del!ta (eps, zeta) eta")),
            ("<C-v>j$A!<Esc>", two("alpha beta gamma!", "delta (eps, zeta) eta!")),
            ("<C-q>jllc_<Esc>", two("_ha beta gamma", "_ta (eps, zeta) eta")),
            ("v2wd", "amma\ndelta (eps, zeta) eta\n\ntheta iota\nmu nu".to_string()),
            ("Vzzjd", format!("\ntheta iota\nmu nu")),
        ];
        for (keys, want) in cases {
            let mut ed = EquationEditor::new(Some("e".into()), "E".into(), body);
            ed.kvim.vim_feed_for_test(keys);
            assert_eq!(ed.text().trim_end_matches('\n'), want, "{keys}");
        }
    }

    /// gh:#2166, by real events: `\\fr` then Enter gives `\\frac{}{}` with
    /// the caret in the first brace; `\\begin{al` gives `aligned` with its
    /// `\\end`; Esc shuts the list; Enter after a whole command is a new line.
    #[test]
    fn latex_is_completed_as_it_is_typed() {
        let ctx = egui::Context::default();
        bugis::style::install_fonts(&ctx);
        bugis::Theme::GruvboxDark.apply(&ctx);
        // `KOVAN_SHOT_WIDTH` draws it narrow for a phone-width picture.
        let width = std::env::var("KOVAN_SHOT_WIDTH").ok().and_then(|w| w.parse().ok()).unwrap_or(1200.0);
        let size = egui::vec2(width, 700.0);
        let mut shots = crate::app::headless_shot::Shooter::default();
        let mut ed = EquationEditor::new(None, "E".into(), "");
        let mut frame = |ed: &mut EquationEditor, events: Vec<egui::Event>, shot: Option<&str>| {
            let out = shots.frame_with_events(&ctx, size, events, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let _ = ed.ui(ui, "hint", "back");
                });
            });
            if let (Some(name), Some(d)) = (shot, std::env::var_os("KOVAN_SHOT_DIR")) {
                shots.save(&ctx, out, size, ctx.global_style().visuals.panel_fill, &std::path::PathBuf::from(d).join(name));
            }
        };
        // One event a character, as a keyboard sends them.
        let text = |t: &str| t.chars().map(|c| egui::Event::Text(c.to_string())).collect::<Vec<_>>();
        let key = |k| vec![egui::Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }];
        for _ in 0..3 {
            frame(&mut ed, Vec::new(), None);
        }
        frame(&mut ed, text("$$\\fr"), None);
        for _ in 0..12 {
            frame(&mut ed, Vec::new(), None);
        }
        frame(&mut ed, Vec::new(), Some("latex-popup.png"));
        frame(&mut ed, key(egui::Key::Enter), None);
        assert_eq!(ed.text(), "$$\\frac{}{}");
        frame(&mut ed, text("a"), None);
        assert_eq!(ed.text(), "$$\\frac{a}{}", "the caret is in the first brace");

        let mut ed = EquationEditor::new(None, "E".into(), "");
        for _ in 0..3 {
            frame(&mut ed, Vec::new(), None);
        }
        frame(&mut ed, text("$$\\begin{al"), None);
        frame(&mut ed, Vec::new(), None);
        frame(&mut ed, key(egui::Key::Enter), None);
        assert_eq!(ed.text(), "$$\\begin{aligned}\n\n\\end{aligned}");
        frame(&mut ed, text("x \\alpha"), None);
        frame(&mut ed, Vec::new(), None);
        frame(&mut ed, key(egui::Key::Enter), None);
        assert_eq!(ed.text(), "$$\\begin{aligned}\nx \\alpha\n\n\\end{aligned}", "a whole command: Enter is a new line");
        frame(&mut ed, text("\\be"), None);
        frame(&mut ed, Vec::new(), None);
        frame(&mut ed, key(egui::Key::Escape), None);
        assert!(!ed.text().contains("\\beta"), "Esc completes nothing");

        // `\begin` brings both pairs of braces; the name, typed or accepted,
        // lands in both. Sections bring their braces.
        let mut ed = EquationEditor::new(None, "E".into(), "");
        for _ in 0..3 {
            frame(&mut ed, Vec::new(), None);
        }
        let mut step = |ed: &mut EquationEditor, events| {
            frame(ed, events, None);
            frame(ed, Vec::new(), None);
        };
        step(&mut ed, text("\\beg"));
        step(&mut ed, key(egui::Key::Enter));
        assert_eq!(ed.text(), "\\begin{}\n\n\\end{}");
        for c in ["p", "m"] {
            step(&mut ed, text(c));
        }
        assert_eq!(ed.text(), "\\begin{pm}\n\n\\end{pm}", "typing fills both");
        step(&mut ed, key(egui::Key::Enter));
        assert_eq!(ed.text(), "\\begin{pmatrix}\n\n\\end{pmatrix}", "accepting fills both");
        step(&mut ed, text("a\n\\subsec"));
        step(&mut ed, key(egui::Key::Enter));
        step(&mut ed, text("T"));
        assert!(ed.text().starts_with("\\begin{pmatrix}\na"), "{}", ed.text());
        assert!(ed.text().contains("\\subsection{T}"), "{}", ed.text());
    }
}
