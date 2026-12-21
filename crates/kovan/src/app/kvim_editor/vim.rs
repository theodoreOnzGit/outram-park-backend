// SPDX-License-Identifier: AGPL-3.0-only
//! Neovim behaviours for the equation editor (maintainer, 2026-12-21: "i
//! want relative line numbers, line numbers, and all my other neovim key
//! bindings to work, eg zz, "+y ... f to start the hop keybindings in
//! normal mode"; "i want the vim.opt.scrolloff to work, about 10 lines";
//! "for this equation editor").
//!
//! Switched on per editor by [`KvimEditorState::enable_vim_extras`]; the
//! PDF reader's notes and every other kvim surface are unchanged.
//!
//! # What the engine already does, and what this adds
//!
//! `kopitiam-neovim` parses all of these; its terminal front end carries
//! them out, and kovan's egui adapter did not. Nothing here reimplements
//! the engine:
//!
//! - **`zz` `zt` `zb` `<C-e>` `<C-y>`** come back as
//!   [`EditorResponse::Scroll`]; the adapter moves its `ScrollArea`.
//! - **`scrolloff`** (10 lines, capped at half the window as in Neovim) is
//!   the margin the caret-follow keeps above and below the caret.
//! - **`f` hop** uses the engine's own label algorithm
//!   ([`kopitiam_neovim::plugins::hop`], the port of hop.nvim the
//!   maintainer's `keymaps.lua` binds to `f`); this module only shows the
//!   labels and takes the typed ones.
//! - **`"+` / `"*`.** The engine copies them through a terminal escape
//!   (OSC-52) or `xclip`/`wl-copy`/`pbcopy`, and pastes through the same
//!   tools: no path on Windows, and none in a GUI window. Its clipboard
//!   provider is private, so this module takes the register prefix itself:
//!   the operator runs on the unnamed register (which `"+y` fills too, as
//!   in Vim), and the text is read back through a scratch buffer and handed
//!   to egui's clipboard, which works on every platform. `"+p` asks egui
//!   for the clipboard (`ViewportCommand::RequestPaste`), loads it into the
//!   unnamed register the same way, then puts. One difference from Vim:
//!   `"+p` leaves the clipboard text in the unnamed register. In Visual
//!   mode `"+p` is the engine's own.
//! - **Line numbers**: `number` + `relativenumber`, the engine's defaults
//!   (`Config::default`): the caret's line absolute, the others counted
//!   from it.

use eframe::egui::{self, Color32, FontId, Pos2, Rect, Vec2};
use kopitiam_neovim::core::{Mode, Position, ViewportScroll};
use kopitiam_neovim::editor::key::{Key, KeyCode};
use kopitiam_neovim::editor::EditorResponse;
use kopitiam_neovim::plugins::hop::{self, Hint, HopResult};

use super::{KvimEditorState, CHAR_SIZE, LINE_SPACING};

/// `vim.opt.scrolloff` (maintainer, 2026-12-21: "about 10 lines from top
/// and bottom").
pub(super) const SCROLLOFF: usize = 10;

/// Keys after which `"` or `f` is an argument, not a command (`t"`, `r"`,
/// `m"`, `""`, …): those pass to the engine untouched. Not `g` or `z`:
/// `gg"+yy` is common, so `gf` and `zf` are hop here.
const TAKES_AN_ARGUMENT: [char; 11] = ['f', 'F', 't', 'T', 'r', 'm', '\'', '`', 'q', '@', '"'];

/// The extras' state, held on [`KvimEditorState::vim`].
#[derive(Debug, Default)]
pub(super) struct VimExtras {
    /// `"` typed in Normal or Visual: is a `+` or `*` next?
    quote: bool,
    /// `"+` or `"*` named: the next yank, delete or put is the clipboard's.
    clip: bool,
    /// An operator was typed under [`Self::clip`].
    clip_op: bool,
    /// `"+p`/`"+P` waiting for the clipboard's text (an `Event::Paste`).
    paste_wait: Option<char>,
    /// Ask egui for the clipboard's text this frame.
    pub(super) request_paste: bool,
    /// Text to put on the system clipboard this frame.
    pub(super) copy_out: Option<String>,
    /// The hop labels showing, and what has been typed of one.
    hop: Option<(Vec<Hint>, String)>,
    /// A `zz`-family request from this frame's keys.
    pub(super) scroll: Option<ViewportScroll>,
    /// The plain character typed before this key in Normal or Visual mode.
    prev: Option<char>,
    /// Lines the window shows, as last painted.
    pub(super) view_lines: usize,
    /// A Visual-mode search running on the command line: the selection to
    /// restore around its result.
    detour: Option<VisualDetour>,
}

/// The selection a Visual-mode search leaves and returns to: its fixed
/// end, the caret before the search, and which Visual mode.
#[derive(Debug, Clone, Copy)]
struct VisualDetour {
    anchor: Position,
    caret: Position,
    mode: Mode,
}

/// The key that enters `mode` from Normal.
fn visual_key(mode: Mode) -> Key {
    match mode {
        Mode::VisualLine => Key::char('V'),
        Mode::VisualBlock => Key::ctrl('v'),
        _ => Key::char('v'),
    }
}

/// The character a key types, when it is a plain one.
fn plain(key: &Key) -> Option<char> {
    match key.code {
        KeyCode::Char(c) if !key.mods.ctrl && !key.mods.alt => Some(c),
        _ => None,
    }
}

fn normal_or_visual(mode: Mode) -> bool {
    matches!(mode, Mode::Normal | Mode::Visual | Mode::VisualLine | Mode::VisualBlock)
}

/// `scrolloff` for a window of `view_lines`: never more than half of it,
/// as in Neovim, so the caret can still move.
pub(super) fn scrolloff_for(view_lines: usize) -> usize {
    SCROLLOFF.min(view_lines.saturating_sub(1) / 2)
}

impl KvimEditorState {
    /// Switch on the Neovim extras this module describes (the equation
    /// editor, 2026-12-21). Survives [`Self::load_text`].
    pub fn enable_vim_extras(&mut self) {
        self.vim = Some(VimExtras::default());
    }

    /// Take the keyboard on the next frame, in whatever mode the editor is
    /// (the equation editor opening a saved equation in Normal mode).
    pub fn request_focus(&mut self) {
        self.pending_focus = true;
    }

    /// Whether [`Self::enable_vim_extras`] was called.
    pub(super) fn vim_extras_on(&self) -> bool {
        self.vim.is_some()
    }

    /// The caret's 0-based line.
    pub fn caret_line(&self) -> usize {
        self.editor.cursor().line
    }

    /// Feed one typed key through the extras, then the engine; the
    /// engine's responses, in order.
    pub(super) fn vim_key(&mut self, key: Key) -> Vec<Result<EditorResponse, kopitiam_neovim::Error>> {
        let Some(mut v) = self.vim.take() else {
            return vec![self.editor.handle_key(key)];
        };
        // A paste that never came (an empty clipboard) is forgotten.
        v.paste_wait = None;
        let mode = self.editor.mode();
        let (out, took) = self.vim_key_with(&mut v, key, mode);
        v.prev = match (took, plain(&key)) {
            (false, Some(c)) if normal_or_visual(mode) => Some(c),
            _ => None,
        };
        self.vim = Some(v);
        out
    }

    /// [`Self::vim_key`]'s body; the bool says the extras took the key
    /// whole (so it is no argument for the next).
    fn vim_key_with(&mut self, v: &mut VimExtras, key: Key, mode: Mode) -> (Vec<Result<EditorResponse, kopitiam_neovim::Error>>, bool) {
        let ch = plain(&key);
        // Hop labels take every key while they show; any other key cancels.
        if let Some((hints, mut typed)) = v.hop.take() {
            if let Some(c) = ch {
                typed.push(c);
                match hop::resolve(&hints, &typed) {
                    HopResult::Jump(p) => self.editor.move_cursor(p),
                    HopResult::Narrow(_) => v.hop = Some((hints, typed)),
                    HopResult::NoMatch => {}
                }
            }
            return (Vec::new(), true);
        }
        // A Visual-mode search on the command line: back to the selection,
        // extended to the match, once it ends.
        if let Some(d) = v.detour {
            let r = self.editor.handle_key(key);
            if self.editor.mode() != Mode::Command {
                v.detour = None;
                let to = if key.code == KeyCode::Esc { d.caret } else { self.editor.cursor() };
                self.reselect(d, to);
            }
            return (vec![r], true);
        }
        if v.quote {
            v.quote = false;
            if matches!(ch, Some('+') | Some('*')) {
                v.clip = true;
                v.clip_op = false;
                return (Vec::new(), true);
            }
            let first = self.editor.handle_key(Key::char('"'));
            return (vec![first, self.editor.handle_key(key)], false);
        }
        let free = normal_or_visual(mode) && !v.prev.is_some_and(|p| TAKES_AN_ARGUMENT.contains(&p));
        if v.clip {
            if key.code == KeyCode::Esc {
                v.clip = false;
                v.clip_op = false;
                return (vec![self.editor.handle_key(key)], false);
            }
            if !v.clip_op && matches!(ch, Some('p') | Some('P')) {
                v.clip = false;
                if mode == Mode::Normal {
                    v.paste_wait = ch;
                    v.request_paste = true;
                    return (Vec::new(), true);
                }
                // Visual: the engine's own clipboard put.
                let a = self.editor.handle_key(Key::char('"'));
                let b = self.editor.handle_key(Key::char('+'));
                return (vec![a, b, self.editor.handle_key(key)], false);
            }
            if !v.clip_op && matches!(ch, Some('y' | 'd' | 'c' | 'x' | 'X' | 's' | 'S' | 'Y' | 'D' | 'C')) {
                v.clip_op = true;
            }
            let r = self.editor.handle_key(key);
            // Done once the engine is back in Normal (after an Insert, for `c`).
            if v.clip_op && self.editor.mode() == Mode::Normal {
                v.clip = false;
                v.clip_op = false;
                v.copy_out = self.unnamed_register();
            }
            return (vec![r], false);
        }
        // Search and ex commands in Visual mode (maintainer, 2026-12-21: "my
        // search and substitute keybinds don't work in visual mode"); the
        // engine's Visual mode has neither.
        if free && mode != Mode::Normal && !v.clip {
            match ch {
                Some(':') => {
                    // `:'<,'>` as line numbers, which the engine's ranges read.
                    let (from, to) = self.editor.selection().unwrap_or((self.editor.cursor(), self.editor.cursor()));
                    let _ = self.editor.handle_key(Key::esc());
                    let mut out = vec![self.editor.handle_key(Key::char(':'))];
                    for c in format!("{},{}", from.line.min(to.line) + 1, from.line.max(to.line) + 1).chars() {
                        out.push(self.editor.handle_key(Key::char(c)));
                    }
                    return (out, true);
                }
                Some('/' | '?' | 'n' | 'N' | '*' | '#') => {
                    let d = self.visual_detour(mode);
                    let _ = self.editor.handle_key(Key::esc());
                    let r = self.editor.handle_key(key);
                    if self.editor.mode() == Mode::Command {
                        v.detour = Some(d);
                    } else {
                        let to = self.editor.cursor();
                        self.reselect(d, to);
                    }
                    return (vec![r], true);
                }
                _ => {}
            }
        }
        if free && ch == Some('"') {
            v.quote = true;
            return (Vec::new(), false);
        }
        if free && ch == Some('f') {
            // Before the first paint, the engine's own default window.
            let lines = if v.view_lines == 0 { kopitiam_neovim::editor::DEFAULT_VIEWPORT_LINES } else { v.view_lines };
            v.hop = self.hop_hints(lines).map(|h| (h, String::new()));
            return (Vec::new(), true);
        }
        (vec![self.editor.handle_key(key)], false)
    }

    /// The selection now, to come back to after a search.
    fn visual_detour(&self, mode: Mode) -> VisualDetour {
        let caret = self.editor.cursor();
        let anchor = match self.editor.selection() {
            Some((a, b)) if a == caret => b,
            Some((a, b)) if b == caret => a,
            // Linewise selections report whole lines: keep the far line.
            Some((a, b)) => if a.line == caret.line { b } else { a },
            None => caret,
        };
        VisualDetour { anchor, caret, mode }
    }

    /// Select again from `d`'s anchor, in `d`'s Visual mode, to `to`.
    fn reselect(&mut self, d: VisualDetour, to: Position) {
        if self.editor.mode() != Mode::Normal {
            let _ = self.editor.handle_key(Key::esc());
        }
        self.editor.move_cursor(d.anchor);
        let _ = self.editor.handle_key(visual_key(d.mode));
        self.editor.move_cursor(to);
    }

    /// The hop targets on the `view_lines` lines from the top of the
    /// window; `None` when there are none.
    fn hop_hints(&self, view_lines: usize) -> Option<Vec<Hint>> {
        let buffer = self.editor.buffer();
        let first = self.top_line.min(buffer.line_count().saturating_sub(1));
        let last = (first + view_lines.max(1)).min(buffer.line_count());
        let lines: Vec<String> = (first..last).map(|i| buffer.line(i).unwrap_or_default()).collect();
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        let hints = hop::hint_words(&refs, first);
        if hints.is_empty() { None } else { Some(hints) }
    }

    /// The unnamed register's text, read by putting it into a scratch
    /// buffer (`:normal!`, so `.` and macros never see it) and dropping
    /// the buffer; the caret and buffer are as they were.
    fn unnamed_register(&mut self) -> Option<String> {
        let here = self.editor.buffer_id();
        let at = self.editor.cursor();
        self.editor.new_buffer();
        let _ = self.editor.execute_ex("normal! P");
        let text = self.editor.buffer().text();
        let _ = self.editor.delete_buffer(true, true);
        self.editor.set_active(here, at);
        if text.is_empty() { None } else { Some(text) }
    }

    /// Load `text` into the unnamed register: yanked from a scratch buffer,
    /// linewise when it ends in a line break.
    fn load_unnamed(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let here = self.editor.buffer_id();
        let at = self.editor.cursor();
        self.editor.new_buffer();
        let (body, keys) = match text.strip_suffix('\n') {
            Some(lines) => (lines, "normal! ggyG"),
            None => (text, "normal! ggvG$y"),
        };
        self.editor.replace_range(kopitiam_neovim::core::Range::new(Position::ORIGIN, Position::ORIGIN), body);
        self.editor.move_cursor(Position::ORIGIN);
        let _ = self.editor.execute_ex(keys);
        let _ = self.editor.delete_buffer(true, true);
        self.editor.set_active(here, at);
    }

    /// The clipboard's text arrived: when `"+p` was waiting for it, put it
    /// and say so (the caller then drops the event).
    pub(crate) fn vim_paste(&mut self, text: &str) -> bool {
        let key = match self.vim.as_mut().and_then(|v| v.paste_wait.take()) {
            Some(k) => k,
            None => return false,
        };
        self.load_unnamed(text);
        let _ = self.editor.handle_key(Key::char(key));
        true
    }

    /// Record the window this frame painted (`clip`, the visible part of
    /// the text area `rect`) and carry out a `zz`-family request.
    pub(super) fn vim_view(&mut self, ui: &egui::Ui, rect: Rect, line_height: f32) {
        let clip = ui.clip_rect();
        let view_lines = ((clip.height() / line_height.max(1.0)).floor() as usize).max(1);
        self.editor.set_viewport_height(view_lines);
        let caret = self.editor.cursor();
        let so = scrolloff_for(view_lines);
        let line_rect = |first: usize, last: usize| {
            Rect::from_min_max(
                Pos2::new(rect.min.x, rect.min.y + first as f32 * line_height),
                Pos2::new(rect.min.x + 1.0, rect.min.y + (last + 1) as f32 * line_height),
            )
        };
        let last_line = self.editor.buffer().line_count().saturating_sub(1);
        let request = match self.vim.as_mut() {
            Some(v) => {
                v.view_lines = view_lines;
                v.scroll.take()
            }
            None => return,
        };
        match request {
            Some(ViewportScroll::CenterCursor) => ui.scroll_to_rect(line_rect(caret.line, caret.line), Some(egui::Align::Center)),
            Some(ViewportScroll::CursorToTop) => ui.scroll_to_rect(line_rect(caret.line.saturating_sub(so), caret.line), Some(egui::Align::Min)),
            Some(ViewportScroll::CursorToBottom) => ui.scroll_to_rect(line_rect(caret.line, (caret.line + so).min(last_line)), Some(egui::Align::Max)),
            Some(ViewportScroll::LineDown) | Some(ViewportScroll::LineUp) => {
                let down = matches!(request, Some(ViewportScroll::LineDown));
                ui.scroll_with_delta(Vec2::new(0.0, if down { -line_height } else { line_height }));
                // The caret keeps `scrolloff` from the edge the text moves to.
                let top = if down { self.top_line + 1 } else { self.top_line.saturating_sub(1) };
                let bottom = top + view_lines.saturating_sub(1);
                let line = caret.line.max((top + so).min(last_line)).min(bottom.saturating_sub(so).max(top));
                if line != caret.line {
                    self.editor.move_cursor(Position::new(line, caret.col));
                }
            }
            None => {}
        }
        if request.is_some() {
            // The caret-follow must not undo the request.
            self.last_cursor = Some(self.editor.cursor());
        }
    }

    /// The rect the caret-follow keeps in view: the caret's line with
    /// `scrolloff` lines above and below.
    pub(super) fn vim_follow_rect(&self, rect: Rect, line_height: f32, caret_x: f32, char_width: f32) -> Option<Rect> {
        let v = self.vim.as_ref()?;
        let caret = self.editor.cursor();
        let so = scrolloff_for(v.view_lines.max(1));
        let first = caret.line.saturating_sub(so);
        let last = (caret.line + so).min(self.editor.buffer().line_count().saturating_sub(1));
        Some(Rect::from_min_max(
            Pos2::new(rect.min.x + caret_x, rect.min.y + first as f32 * line_height),
            Pos2::new(rect.min.x + caret_x + char_width, rect.min.y + (last + 1) as f32 * line_height),
        ))
    }

    /// Paint the hop labels over the text in `rect`.
    pub(super) fn paint_hop(&self, ui: &egui::Ui, rect: Rect, line_height: f32) {
        let Some((hints, typed)) = self.vim.as_ref().and_then(|v| v.hop.as_ref()) else { return };
        let font = FontId::monospace(CHAR_SIZE);
        let painter = ui.painter_at(rect);
        for h in hints.iter().filter(|h| h.label.starts_with(typed.as_str())) {
            let at = Pos2::new(rect.min.x + self.x_of(ui, h.position), rect.min.y + h.position.line as f32 * line_height);
            let rest = &h.label[typed.len()..];
            let galley = painter.layout_no_wrap(rest.to_string(), font.clone(), Color32::BLACK);
            painter.rect_filled(Rect::from_min_size(at, Vec2::new(galley.size().x, line_height)), 2.0, Color32::from_rgb(255, 200, 60));
            painter.galley(at, galley, Color32::BLACK);
        }
    }

    /// The line-number gutter (`number` + `relativenumber`) for a text area
    /// of `line_count` lines: its width, to allocate before the text.
    pub(super) fn gutter_width(&self, ui: &egui::Ui) -> f32 {
        let font = FontId::monospace(CHAR_SIZE);
        let char_width = ui.ctx().fonts_mut(|f| f.glyph_width(&font, ' ')).max(1.0);
        let digits = self.editor.buffer().line_count().max(1).to_string().len().max(3);
        (digits + 1) as f32 * char_width
    }

    /// Paint the gutter into `rect`: the caret's line absolute and bright,
    /// the rest relative, right-aligned; only the visible rows.
    ///
    /// GUI drawing code, exempt from the reaching-test rule; drawn by
    /// `vim_extras_in_the_equation_editor`.
    pub(super) fn paint_gutter(&self, ui: &egui::Ui, rect: Rect) {
        let font = FontId::monospace(CHAR_SIZE);
        let line_height = ui.ctx().fonts_mut(|f| f.row_height(&font)) * LINE_SPACING;
        let painter = ui.painter_at(rect);
        let clip = ui.clip_rect();
        let caret = self.editor.cursor().line;
        let count = self.editor.buffer().line_count().max(1);
        let first = (((clip.min.y - rect.min.y) / line_height).floor().max(0.0)) as usize;
        let last = ((((clip.max.y - rect.min.y) / line_height).ceil()) as usize).min(count);
        let weak = ui.visuals().weak_text_color();
        let strong = ui.visuals().strong_text_color();
        for line in first..last {
            let (text, colour) = if line == caret { ((line + 1).to_string(), strong) } else { (line.abs_diff(caret).to_string(), weak) };
            let y = rect.min.y + line as f32 * line_height;
            painter.text(Pos2::new(rect.max.x - line_height * 0.3, y), egui::Align2::RIGHT_TOP, text, font.clone(), colour);
        }
    }

    /// Hop labels showing, for tests.
    #[cfg(test)]
    pub(crate) fn hop_labels(&self) -> Vec<String> {
        match self.vim.as_ref().and_then(|v| v.hop.as_ref()) {
            Some((hints, typed)) => hints.iter().filter(|h| h.label.starts_with(typed.as_str())).map(|h| h.label.clone()).collect(),
            None => Vec::new(),
        }
    }

    /// Feed `keys` through the extras as typed keys, for tests.
    #[cfg(test)]
    pub(crate) fn vim_feed_for_test(&mut self, keys: &str) -> Vec<EditorResponse> {
        let mut out = Vec::new();
        for k in kopitiam_neovim::editor::key::parse(keys) {
            for r in self.vim_key(k) {
                if let Ok(r) = r {
                    if let EditorResponse::Scroll(s) = &r {
                        if let Some(v) = self.vim.as_mut() {
                            v.scroll = Some(*s);
                        }
                    }
                    out.push(r);
                }
            }
        }
        out
    }

    /// The command line's text, for tests.
    #[cfg(test)]
    pub(crate) fn command_line_text(&self) -> Option<String> {
        self.editor.command_line().map(str::to_string)
    }

    /// Take the text `"+y` left for the clipboard, for tests.
    #[cfg(test)]
    pub(crate) fn take_copy_for_test(&mut self) -> Option<String> {
        self.vim.as_mut().and_then(|v| v.copy_out.take())
    }

    /// Whether `"+p` asked for the clipboard, for tests.
    #[cfg(test)]
    pub(crate) fn paste_requested_for_test(&mut self) -> bool {
        self.vim.as_mut().map(|v| std::mem::take(&mut v.request_paste)).unwrap_or(false)
    }
}
