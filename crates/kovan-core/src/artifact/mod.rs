//! The **kovan Markdown artifact** model's parser-free half: the block and
//! scan result types, the relation (anchor) records, and the pure text
//! functions that write a block and find its extent (GitHub #2119, PR 3);
//! since PR 4 also the scanner ([`scan`]) and the literature schema,
//! reader and writer ([`literature`], formerly `kovan::artifact`).
//!
//! Moved here on 2026-12-15 from `kovan_common::artifact`, which re-exports
//! every item, so `kovan_common::artifact::{ScannedBlock, render_block, ..}`
//! and `kovan_common::artifact::relation::*` keep working and no on-disk
//! byte changes. ~~**The scanner (`scan_blocks`, `has_kovan_table`) stays in
//! `kovan-common`**~~ **CORRECTED 2026-12-15 (PR 4):** the scanner moved
//! here too, behind the `std` feature: it is built on `pulldown-cmark`,
//! which has no `no_std` build (checked 2026-12-15: 0.12.2, the pinned
//! version, and 0.13.6, the latest, both require `std`). A `no_std` build
//! of it needs a `no_std` Markdown parser shown to find the same blocks
//! (design question 7 on #2119).
//!
//! What an artifact is, and the scanner's rules, are documented on
//! `kovan_common::artifact`.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

pub mod literature;
pub mod relation;
pub mod scan;

pub use scan::has_kovan_table;
#[cfg(feature = "std")]
pub use scan::{scan_blocks, scan_blocks_with};

/// The Markdown heading depth that delimits one artifact from the next: a
/// single `#` (maintainer direction, GitHub #35, 2026-09-08).
pub const ARTIFACT_LEVEL: u8 = 1;

/// One block the reader accepted.
#[derive(Debug, Clone, PartialEq)]
pub struct ScannedBlock<T> {
    /// The heading text, trimmed, exactly as written otherwise.
    pub heading: String,
    /// Heading depth (always [`ARTIFACT_LEVEL`] today).
    pub level: u8,
    /// 1-based line of the heading.
    pub line: usize,
    /// What the reader made of the TOML block.
    pub payload: T,
    /// Everything after the fence up to the next `#` heading, trimmed.
    pub body: String,
}

/// The result of `kovan_common::artifact::scan_blocks`: accepted blocks in document order, and the
/// reader's errors for the rest.
#[derive(Debug, Clone, PartialEq)]
pub struct Scan<T, E> {
    pub blocks: Vec<ScannedBlock<T>>,
    pub problems: Vec<E>,
}

/// 1-based line number of `byte_offset` within `text`.
pub fn line_of(text: &str, byte_offset: usize) -> usize {
    text[..byte_offset.min(text.len())]
        .bytes()
        .filter(|b| *b == b'\n')
        .count()
        + 1
}

/// What to do with a `toml` fence right after a `#` heading whose text is
/// not TOML at all (so it cannot be known whether it holds `[kovan]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnparseableFence {
    /// Treat it as an ordinary code example (the literature rule, §13).
    Ignore,
    /// Hand it to the reader, which reports it. `review.md` uses this: a
    /// broken review entry must show as unreadable, never vanish
    /// (maintainer, #739, 2026-10-07).
    Report,
}

/// One artifact block as Markdown: `{#…} {heading}`, a blank line, the
/// ```` ```toml ```` fence holding `toml_text`, and the body when non-empty.
/// `level` is clamped to 1..=6. The inverse of `kovan_common::artifact::scan_blocks`.
pub fn render_block(level: u8, heading: &str, toml_text: &str, body: &str) -> String {
    let level = level.clamp(1, 6);
    let hashes = "#".repeat(level as usize);
    let mut toml_text = toml_text.to_string();
    if !toml_text.ends_with('\n') {
        toml_text.push('\n');
    }
    let mut out = format!("{hashes} {heading}\n\n```toml\n{toml_text}```\n");
    let body = body.trim();
    if !body.is_empty() {
        out.push('\n');
        out.push_str(body);
        out.push('\n');
    }
    out
}

/// The 0-based, end-exclusive line range from the heading on 1-based `line`
/// up to the next heading of depth `<= level` outside a fence, or the end of
/// the document. Every `#` heading delimits a block, readable or not.
///
/// Fence tracking matters: a `#` at the start of a line inside a ```` ```csv
/// ```` or ```` ```toml ```` block is data or a TOML comment, not a heading
/// (GitHub #35, 2026-09-08).
pub fn heading_span(md: &str, line: usize, level: u8) -> core::ops::Range<usize> {
    let start = line.saturating_sub(1);
    let lines: Vec<&str> = md.lines().collect();
    let mut end = lines.len();
    let mut in_fence = false;
    for (i, line) in lines.iter().enumerate().skip(start + 1) {
        if line.trim_start().starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        let hashes = line.chars().take_while(|c| *c == '#').count();
        if hashes >= 1 && hashes <= level as usize && line.chars().nth(hashes) == Some(' ') {
            end = i;
            break;
        }
    }
    start..end
}

/// `md` with lines `range` (0-indexed, end exclusive) removed; every kept
/// line ends in `\n`.
pub fn remove_lines(md: &str, range: core::ops::Range<usize>) -> String {
    // Moved verbatim from `kovan::classify` on 2026-12-15 (#2095), with the
    // artifact-delete cascade.
    let lines: alloc::vec::Vec<&str> = md.lines().collect();
    let mut out = String::new();
    for (i, line) in lines.iter().enumerate() {
        if i >= range.start && i < range.end {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// Replace lines `range` (0-based, end-exclusive) of `md` with
/// `replacement`, keeping every other line verbatim and the document
/// newline-terminated.
///
/// Moved from `kovan::classify::splice_lines` on 2026-12-15 (GitHub #2119,
/// PR 6), unchanged, so the relation operations in the core and kovan's
/// artifact edits splice the same way; `kovan::classify` calls this one.
pub fn splice_lines(md: &str, range: core::ops::Range<usize>, replacement: &str) -> String {
    let lines: Vec<&str> = md.lines().collect();
    let mut out = String::new();
    for line in &lines[..range.start.min(lines.len())] {
        out.push_str(line);
        out.push('\n');
    }
    out.push_str(replacement.trim_end());
    out.push('\n');
    for line in lines.iter().skip(range.end.min(lines.len())) {
        out.push_str(line);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Methodology: a two-block document written with [`render_block`]
    /// (the second with a CSV fence whose first data line starts with `#`),
    /// then [`heading_span`] and [`line_of`] asked where each block is.
    /// The scanner round trip is tested in `kovan_common::artifact`; this
    /// test reaches the moved functions from their own crate.
    ///
    /// Result (2026-12-15): passes.
    #[test]
    fn rendered_blocks_have_the_expected_spans_and_lines() {
        let a = render_block(ARTIFACT_LEVEL, "A", "[kovan]\nid = \"a\"", "Prose.");
        assert_eq!(a, "# A\n\n```toml\n[kovan]\nid = \"a\"\n```\n\nProse.\n");
        let b = render_block(0, "B", "[kovan]\nid = \"b\"\n", "```csv\n# not a heading\n1,2\n```");
        let md = format!("{a}\n{b}");
        let second = md.find("# B").unwrap_or(0);
        let b_line = line_of(&md, second);
        assert_eq!(b_line, 10);
        assert_eq!(heading_span(&md, 1, ARTIFACT_LEVEL), 0..9);
        assert_eq!(heading_span(&md, b_line, ARTIFACT_LEVEL), 9..md.lines().count());
        assert_eq!(render_block(9, "C", "x = 1", "").lines().next(), Some("###### C"));
    }

    /// Methodology: splice a middle range, an empty replacement and a range
    /// past the end, as `kovan::classify` used it.
    ///
    /// Result (2026-12-15): passes.
    #[test]
    fn splice_lines_replaces_only_the_range() {
        assert_eq!(splice_lines("a\nb\nc\n", 1..2, "X\n\n"), "a\nX\nc\n");
        assert_eq!(splice_lines("a\nb\nc", 1..2, ""), "a\n\nc\n");
        assert_eq!(splice_lines("a\n", 5..9, "z"), "a\nz\n");
    }
}
