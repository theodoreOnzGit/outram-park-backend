// SPDX-License-Identifier: AGPL-3.0-only
//! What the editor lights under the text: the Visual selection, search
//! matches, and the matches a half-typed `:s` command would replace
//! (Neovim's `inccommand`). Spans only; [`KvimEditorState::paint`] draws them.

use kopitiam_neovim::core::{Mode, Position};
use kopitiam_neovim::editor::ex::{self, ExCommand};
use kopitiam_neovim::editor::{search, CommandKind};

use super::KvimEditorState;

/// Grapheme columns `from..to` of a line. `to` may be one past the line's
/// end, for the single cell an empty line shows when selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Span {
    pub line: usize,
    pub from: usize,
    pub to: usize,
}

impl KvimEditorState {
    /// The Visual selection: whole lines in Visual Line mode, the column
    /// rectangle in Visual Block, and otherwise from one end to the other,
    /// both characters included.
    pub(super) fn selection_spans(&self) -> Vec<Span> {
        let Some((start, end)) = self.editor.selection() else { return Vec::new() };
        let mode = self.editor.mode();
        let (left, right) = (start.col.min(end.col), start.col.max(end.col));
        (start.line..=end.line)
            .filter_map(|line| {
                let len = self.editor.buffer().line_len(line);
                let (from, to) = match mode {
                    Mode::VisualLine => (0, len),
                    Mode::VisualBlock if left >= len && len > 0 => return None,
                    Mode::VisualBlock => (left.min(len), (right + 1).min(len)),
                    _ => (
                        if line == start.line { start.col } else { 0 },
                        if line == end.line { (end.col + 1).min(len) } else { len },
                    ),
                };
                Some(Span { line, from, to: to.max(from + 1) })
            })
            .collect()
    }

    /// The matches to light on `lines`. While `:s/…` is being typed, what it
    /// would replace (in its range, the first per line without `g`);
    /// otherwise the engine's own `incsearch`/`hlsearch` pattern.
    pub(super) fn match_spans(&self, lines: std::ops::Range<usize>) -> Vec<Span> {
        let buffer = self.editor.buffer();
        let (pattern, lines, all) = match self.substitution() {
            Some((pattern, (first, last), global)) => {
                // Case-sensitive, as the substitution itself is.
                let re = search::build_regex(&pattern, false, false);
                (re, lines.start.max(first)..lines.end.min(last + 1), global)
            }
            None => (self.editor.search_highlight(), lines, true),
        };
        let Some(re) = pattern else { return Vec::new() };
        let mut out = Vec::new();
        for line in lines {
            let Some(text) = buffer.line(line) else { continue };
            let found = search::line_match_cols(&text, &re);
            let shown = if all { found.len() } else { found.len().min(1) };
            out.extend(found.into_iter().take(shown).map(|(from, to)| Span { line, from, to }));
        }
        out
    }

    /// The pattern, 0-based line range and `g` flag of a substitute command
    /// on the command line, if one is being typed.
    fn substitution(&self) -> Option<(String, (usize, usize), bool)> {
        if self.editor.command_line_kind() != Some(CommandKind::Ex) {
            return None;
        }
        match ex::parse(self.editor.command_line()?) {
            ExCommand::Substitute { range, pattern, global, .. } if !pattern.is_empty() => {
                let Position { line, .. } = self.editor.cursor();
                Some((pattern, range.resolve(line, self.editor.buffer().line_count()), global))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor(text: &str, keys: &str) -> KvimEditorState {
        let mut state = KvimEditorState::default();
        state.load_text(text);
        for key in kopitiam_neovim::editor::key::parse(keys) {
            assert!(state.editor.handle_key(key).is_ok());
        }
        state
    }

    fn spans(list: &[Span]) -> Vec<(usize, usize, usize)> {
        list.iter().map(|s| (s.line, s.from, s.to)).collect()
    }

    #[test]
    fn visual_line_lights_the_whole_line_at_the_cursor() {
        let one = editor("alpha\n\ngamma\n", "V");
        assert_eq!(spans(&one.selection_spans()), [(0, 0, 5)]);
        let three = editor("alpha\n\ngamma\n", "Vjj");
        assert_eq!(spans(&three.selection_spans()), [(0, 0, 5), (1, 0, 1), (2, 0, 5)]);
        let up = editor("alpha\n\ngamma\n", "jjllVkk");
        assert_eq!(spans(&up.selection_spans()), [(0, 0, 5), (1, 0, 1), (2, 0, 5)]);
    }

    #[test]
    fn charwise_and_block_selections_include_both_ends() {
        assert_eq!(spans(&editor("abcdef\n", "lllvhh").selection_spans()), [(0, 1, 4)]);
        assert_eq!(spans(&editor("abcdef\nabcdef\n", "l<C-v>jl").selection_spans()), [(0, 1, 3), (1, 1, 3)]);
    }

    #[test]
    fn a_substitution_lights_what_it_would_replace() {
        let text = "foo foo\nbar\nfoo\n";
        let typed = |keys: &str| spans(&editor(text, keys).match_spans(0..3));
        assert_eq!(typed(":s/foo"), [(0, 0, 3)], "the current line, first only");
        assert_eq!(typed(":%s/foo/x"), [(0, 0, 3), (2, 0, 3)]);
        assert_eq!(typed(":%s/foo/x/g"), [(0, 0, 3), (0, 4, 7), (2, 0, 3)]);
        assert_eq!(typed(":2,3s/foo/x/g"), [(2, 0, 3)]);
        assert!(typed(":%s/FOO").is_empty(), "case-sensitive, like the command");
        assert!(typed(":%s/(").is_empty(), "a half-typed pattern");
        assert!(typed(":%s/foo<Esc>").is_empty());
        assert!(typed(":%s/foo/x/g<CR>").is_empty());
    }

    #[test]
    fn searches_light_their_matches() {
        let text = "foo foo\nbar\n";
        let typed = |keys: &str| spans(&editor(text, keys).match_spans(0..2));
        assert_eq!(typed("/ba"), [(1, 0, 2)], "while typing");
        assert_eq!(typed("/foo<CR>"), [(0, 0, 3), (0, 4, 7)], "and afterwards");
        assert!(typed("/foo<CR>:noh<CR>").is_empty());
    }
}
