//! The Markdown half of the artifact reader: find each `#` heading that is
//! immediately followed by a `toml` fence holding `[kovan]`, and hand the
//! fence to a reader closure. The rules are documented on
//! `kovan_common::artifact`, where this lived until 2026-12-15 (moved by
//! GitHub #2119, PR 4, behaviour unchanged; re-exported there).
//!
//! [`has_kovan_table`] is `no_std`. The scanner needs the `std` feature: it
//! is built on `pulldown-cmark`, which has no `no_std` build (0.12.2 and
//! 0.13.6 checked 2026-12-15). Replacing it is design question 7 on #2119.

#[cfg(feature = "std")]
use super::{line_of, Scan, ScannedBlock, UnparseableFence, ARTIFACT_LEVEL};
#[cfg(feature = "std")]
use alloc::string::{String, ToString};
#[cfg(feature = "std")]
use alloc::vec::Vec;

/// Whether `toml_text` parses as TOML and holds a top-level `kovan` key
/// (checked structurally, so a string value that mentions `[kovan]` is not
/// mistaken for one).
pub fn has_kovan_table(toml_text: &str) -> bool {
    toml_nostd::from_str::<toml_nostd::Value>(toml_text)
        .ok()
        .and_then(|v| v.get("kovan").cloned())
        .is_some()
}

/// Scan `markdown` for artifact blocks (module doc). For each `#` heading
/// immediately followed by a `toml` fence holding `[kovan]`, `read` is called
/// with the heading, its 1-based line and the fence's TOML text; `Ok` keeps
/// the block, `Err` records a problem and skips it.
///
/// Never fails as a whole and never panics.
#[cfg(feature = "std")]
pub fn scan_blocks<T, E>(
    markdown: &str,
    read: impl FnMut(&str, usize, &str) -> Result<T, E>,
) -> Scan<T, E> {
    scan_blocks_with(markdown, UnparseableFence::Ignore, read)
}

/// [`scan_blocks`] with the choice of what to do with an unparseable fence.
#[cfg(feature = "std")]
pub fn scan_blocks_with<T, E>(
    markdown: &str,
    unparseable: UnparseableFence,
    mut read: impl FnMut(&str, usize, &str) -> Result<T, E>,
) -> Scan<T, E> {
    use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

    let mut out = Scan {
        blocks: Vec::new(),
        problems: Vec::new(),
    };

    // (heading text, level, byte offset of the heading)
    let mut pending: Option<(String, u8, usize)> = None;
    let mut heading_text = String::new();
    let mut in_heading = false;
    let mut heading_start = 0usize;
    let mut heading_level = 1u8;

    // Set while inside a fenced `toml` block that directly follows a heading.
    let mut toml_buf: Option<String> = None;
    let mut fence_end = 0usize;

    let parser = Parser::new_ext(
        markdown,
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH,
    );
    for (event, range) in parser.into_offset_iter() {
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                // Only a level-1 heading closes the previous artifact.
                if level as u8 == ARTIFACT_LEVEL {
                    if let Some(a) = out.blocks.last_mut() {
                        if a.body.is_empty() && fence_end > 0 && fence_end <= range.start {
                            a.body = markdown[fence_end..range.start].trim().to_string();
                        }
                    }
                }
                in_heading = true;
                heading_text.clear();
                heading_start = range.start;
                heading_level = level as u8;
            }
            Event::Text(t) | Event::Code(t) if in_heading => heading_text.push_str(&t),
            Event::End(TagEnd::Heading(_)) => {
                in_heading = false;
                pending = (heading_level == ARTIFACT_LEVEL).then(|| {
                    (
                        heading_text.trim().to_string(),
                        heading_level,
                        heading_start,
                    )
                });
            }
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(lang)))
                if pending.is_some() && lang.split(',').next().unwrap_or("").trim() == "toml" =>
            {
                toml_buf = Some(String::new());
            }
            Event::Text(t) if toml_buf.is_some() => {
                if let Some(buf) = toml_buf.as_mut() {
                    buf.push_str(&t);
                }
            }
            Event::End(TagEnd::CodeBlock) => {
                if let (Some(buf), Some((heading, level, offset))) =
                    (toml_buf.take(), pending.take())
                {
                    let candidate = has_kovan_table(&buf)
                        || (unparseable == UnparseableFence::Report
                            && toml_nostd::from_str::<toml_nostd::Value>(&buf).is_err());
                    if candidate {
                        let line = line_of(markdown, offset);
                        match read(&heading, line, &buf) {
                            Ok(payload) => {
                                fence_end = range.end;
                                out.blocks.push(ScannedBlock {
                                    heading,
                                    level,
                                    line,
                                    payload,
                                    body: String::new(),
                                });
                            }
                            Err(e) => out.problems.push(e),
                        }
                    }
                }
            }
            // Any other block between a heading and a fence breaks the
            // "immediately followed by" rule.
            Event::Start(Tag::Paragraph)
            | Event::Start(Tag::BlockQuote(_))
            | Event::Start(Tag::List(_))
            | Event::Start(Tag::Table(_))
                if toml_buf.is_none() =>
            {
                pending = None;
            }
            _ => {}
        }
    }

    // The final artifact's body runs to the end of the document.
    if let Some(a) = out.blocks.last_mut() {
        if a.body.is_empty() && fence_end > 0 && fence_end <= markdown.len() {
            a.body = markdown[fence_end..].trim().to_string();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Methodology: `has_kovan_table` on a `[kovan]` table, on a string
    /// that only mentions `[kovan]`, and on text that is not TOML. The
    /// scanner's own tests stay in `kovan_common::artifact`, which
    /// re-exports it.
    ///
    /// Result (2026-12-15): passes.
    #[test]
    fn has_kovan_table_is_structural() {
        assert!(has_kovan_table("[kovan]\nid = \"a\"\n"));
        assert!(!has_kovan_table("x = \"[kovan]\"\n"));
        assert!(!has_kovan_table("not = = toml"));
    }
}
