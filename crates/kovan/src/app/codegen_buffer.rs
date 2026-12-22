//! A Kvim buffer bound to a Codegen project's shared session (gh:#2184 step 2).
//!
//! For a file of a Codegen project, Kvim's `u` and `Ctrl-R` in Normal mode
//! undo and redo through the project's one
//! [`kovan_codegen::project::session::CodegenSession`] history instead of
//! the kopitiam-neovim engine's own stack, so a graphical edit and a Kvim
//! edit undo in the order they were made. Kvim's edits are recorded into the
//! session whenever the editor is out of Insert mode, so a whole Insert run
//! is one undo step, as in Vim. Every other Kvim buffer is untouched: it
//! does not go through this type.
//!
//! After an undo or redo the editor is reloaded from the session text, so
//! the caret goes back to the top of the file (`KvimEditorState::load_text`).

use eframe::egui;
use kovan_core::source_transaction::{Transaction, TxError};
use kovan_codegen::project::session::{CodegenSession, SwitchRefused};

use super::kvim_editor::{CompletionSource, EditorSignal, KvimEditorState};

/// What a key meant to the shared history.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HistoryKey {
    Undo,
    Redo,
}

fn history_key(event: &egui::Event) -> Option<HistoryKey> {
    match event {
        egui::Event::Text(t) if t == "u" => Some(HistoryKey::Undo),
        egui::Event::Key { key: egui::Key::U, pressed: true, modifiers, .. } if modifiers.is_none() => Some(HistoryKey::Undo),
        egui::Event::Key { key: egui::Key::R, pressed: true, modifiers, .. } if modifiers.ctrl && !modifiers.alt && !modifiers.shift => {
            Some(HistoryKey::Redo)
        }
        _ => None,
    }
}

/// One open file of a Codegen project, edited in Kvim.
pub struct CodegenBuffer {
    session: CodegenSession,
    path: String,
    /// The text last shared between editor and session; anything else in the
    /// editor was typed there and is not yet recorded.
    shown: String,
    /// The last message from the shared history (a refused undo).
    pub message: Option<String>,
}

impl CodegenBuffer {
    /// Bind `editor` to `path` in `session`, loading the session's text.
    pub fn open(session: CodegenSession, path: &str, editor: &mut KvimEditorState) -> Self {
        let shown = session.text(path).unwrap_or("").to_string();
        editor.load_text(&shown);
        Self { session, path: path.to_string(), shown, message: None }
    }

    pub fn session(&self) -> &CodegenSession {
        &self.session
    }

    /// For the graphical editor, which writes through the same session.
    pub fn session_mut(&mut self) -> &mut CodegenSession {
        &mut self.session
    }

    fn record(&mut self, editor: &KvimEditorState) {
        if editor.mode_label() == "INSERT" {
            return;
        }
        self.commit(editor);
    }

    /// Record what was typed in the editor, in any mode: before anything
    /// that would reload or replace its text.
    pub fn commit(&mut self, editor: &KvimEditorState) {
        let text = editor.text();
        if text == self.shown {
            return;
        }
        match self.session.edit_text(&self.path, &text) {
            Ok(()) => self.shown = text,
            Err(e) => self.message = Some(format!("not recorded: {e:?}")),
        }
    }

    fn load(&mut self, editor: &mut KvimEditorState) {
        self.shown = self.session.text(&self.path).unwrap_or("").to_string();
        editor.load_text(&self.shown);
    }

    fn step(&mut self, key: HistoryKey, editor: &mut KvimEditorState) {
        // Anything typed since the last record is a change of its own first.
        self.commit(editor);
        let result = match key {
            HistoryKey::Undo => self.session.undo(),
            HistoryKey::Redo => self.session.redo(),
        };
        match result {
            Ok(true) => {
                self.load(editor);
                self.message = None;
            }
            Ok(false) => {
                self.message = Some(match key {
                    HistoryKey::Undo => "Already at oldest change".to_string(),
                    HistoryKey::Redo => "Already at newest change".to_string(),
                })
            }
            Err(e) => self.message = Some(format!("undo refused: {e:?}")),
        }
    }

    /// A graphical edit: anything typed is recorded first, then `tx` is
    /// applied and shown, in any editor mode.
    pub fn apply(&mut self, tx: &Transaction, editor: &mut KvimEditorState) -> Result<(), TxError> {
        self.commit(editor);
        match self.session.apply(tx) {
            Ok(()) => {
                self.load(editor);
                Ok(())
            }
            Err(e) => Err(e),
        }
    }

    /// The toolbar's Undo, on the history both editors share.
    pub fn undo(&mut self, editor: &mut KvimEditorState) {
        self.step(HistoryKey::Undo, editor);
    }

    pub fn redo(&mut self, editor: &mut KvimEditorState) {
        self.step(HistoryKey::Redo, editor);
    }

    /// Draw the editor. In Normal mode, **and only while it has the
    /// keyboard**, `u` / `Ctrl-R` are taken out of the input before the
    /// engine sees them and run on the shared history.
    pub fn ui(&mut self, ui: &mut egui::Ui, editor: &mut KvimEditorState, completion: Option<CompletionSource<'_>>) -> Option<EditorSignal> {
        // A graphical edit may have changed this file since the last frame.
        if editor.mode_label() != "INSERT" && editor.text() != self.session.text(&self.path).unwrap_or("") {
            self.load(editor);
        }
        if editor.mode_label() == "NORMAL" && editor.has_focus(ui.ctx()) {
            let keys: Vec<HistoryKey> = ui.input_mut(|i| {
                let mut found = Vec::new();
                i.events.retain(|e| match history_key(e) {
                    Some(k) => {
                        found.push(k);
                        false
                    }
                    None => true,
                });
                found
            });
            for k in keys {
                self.step(k, editor);
            }
        }
        let signal = editor.ui(ui, completion);
        self.record(editor);
        signal
    }

    /// The tab bar's gate.
    pub fn may_switch_tab(&self) -> Result<(), SwitchRefused> {
        self.session.may_switch_tab()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kovan_core::source_transaction::FileEdit;

    #[test]
    fn toolbar_undo_records_unfinished_typing_first_and_redo_restores_it() {
        let session = CodegenSession::open(&[("src/lib.rs".to_string(), "fn a() {}\n".to_string())]);
        let mut editor = KvimEditorState::default();
        let mut buffer = CodegenBuffer::open(session, "src/lib.rs", &mut editor);
        editor.feed_for_test("ix");
        assert_eq!(editor.mode_label(), "INSERT");
        buffer.undo(&mut editor);
        assert_eq!(editor.text(), "fn a() {}\n");
        buffer.redo(&mut editor);
        assert_eq!(editor.text(), "xfn a() {}\n", "the typing was kept, not lost");
    }

    fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
    }

    fn drive(ctx: &egui::Context, buf: &mut CodegenBuffer, editor: &mut KvimEditorState, frames: Vec<Vec<egui::Event>>) {
        for (n, events) in frames.into_iter().enumerate() {
            let input = egui::RawInput {
                time: Some(n as f64 * 0.1),
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))),
                events,
                ..Default::default()
            };
            let _ = ctx.run_ui(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = buf.ui(ui, editor, None);
                });
            });
        }
    }

    /// The ADR 04 rule end to end in the editor: a Kvim edit, then a
    /// graphical one; `u` undoes the graphical edit first, then the Kvim
    /// edit; `Ctrl-R` redoes. Capable of failing: with the engine's own
    /// stack, the first `u` would undo the typed text and leave the
    /// graphical edit in place.
    #[test]
    fn kvim_u_and_ctrl_r_walk_the_shared_history() {
        let mut editor = KvimEditorState::default();
        let session = CodegenSession::open(&[("src/a.rs".to_string(), "fn a() {}\n".to_string())]);
        let mut buf = CodegenBuffer::open(session, "src/a.rs", &mut editor);
        editor.begin_insert();
        let ctx = egui::Context::default();
        drive(&ctx, &mut buf, &mut editor, vec![Vec::new(), Vec::new(), vec![egui::Event::Text("X".into())], vec![key(egui::Key::Escape, egui::Modifiers::NONE)]]);
        assert_eq!(buf.session().text("src/a.rs"), Some("Xfn a() {}\n"), "the Insert run was recorded");

        let tx = Transaction::new("Wire", vec![FileEdit::new("src/a.rs", Some("Xfn a() {}\n"), Some("Xfn a() { b() }\n"))]);
        match buf.session_mut().apply(&tx) {
            Ok(()) => {}
            Err(e) => panic!("graphical edit refused: {e:?}"),
        }
        drive(&ctx, &mut buf, &mut editor, vec![Vec::new()]);
        assert_eq!(editor.text(), "Xfn a() { b() }\n", "the editor shows the graphical edit");

        drive(&ctx, &mut buf, &mut editor, vec![vec![egui::Event::Text("u".into())]]);
        assert_eq!(editor.text(), "Xfn a() {}\n", "graphical edit undone first");
        drive(&ctx, &mut buf, &mut editor, vec![vec![egui::Event::Text("u".into())]]);
        assert_eq!(editor.text(), "fn a() {}\n", "then the Kvim edit");
        drive(&ctx, &mut buf, &mut editor, vec![vec![key(egui::Key::R, egui::Modifiers::CTRL)], vec![key(egui::Key::R, egui::Modifiers::CTRL)]]);
        assert_eq!(editor.text(), "Xfn a() { b() }\n", "Ctrl-R redoes both");
        assert!(buf.may_switch_tab().is_err(), "unsaved changes block a tab switch");
    }

    /// `u` belongs to whatever has the keyboard: with Kvim in Normal mode
    /// but not focused, a search box beside it still receives the letter.
    #[test]
    fn u_reaches_a_text_box_when_kvim_is_not_focused() {
        let mut editor = KvimEditorState::default();
        let session = CodegenSession::open(&[("src/a.rs".to_string(), "fn a() {}\n".to_string())]);
        let mut buf = CodegenBuffer::open(session, "src/a.rs", &mut editor);
        let ctx = egui::Context::default();
        let mut typed = String::new();
        let search = egui::Id::new("search");
        for (n, events) in [Vec::new(), vec![egui::Event::Text("u".into())], vec![egui::Event::Text("o".into())]].into_iter().enumerate() {
            let input = egui::RawInput {
                time: Some(n as f64 * 0.1),
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))),
                events,
                ..Default::default()
            };
            let _ = ctx.run_ui(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    // Kvim first, as the codegen tab draws its panels.
                    let _ = buf.ui(ui, &mut editor, None);
                    ui.add(egui::TextEdit::singleline(&mut typed).id(search)).request_focus();
                });
            });
        }
        assert_eq!(typed, "uo");
        assert_eq!(editor.text(), "fn a() {}\n");
    }

    #[test]
    fn u_in_insert_mode_is_typed_not_undone() {
        let mut editor = KvimEditorState::default();
        let session = CodegenSession::open(&[("src/a.rs".to_string(), "".to_string())]);
        let mut buf = CodegenBuffer::open(session, "src/a.rs", &mut editor);
        editor.begin_insert();
        let ctx = egui::Context::default();
        drive(&ctx, &mut buf, &mut editor, vec![Vec::new(), Vec::new(), vec![egui::Event::Text("u".into())]]);
        assert_eq!(editor.text(), "u");
    }
}
