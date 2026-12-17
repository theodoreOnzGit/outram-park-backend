//! A project folder's section markers, `<!-- kovan:section NAME -->`, and
//! the two edits made through them: replace a section's body, and append a
//! block to it (#2095). The text logic of `kovan::project`'s
//! `scan_markdown_sections`, `write_section` and `append_to_section`, moved
//! here unchanged on 2026-12-15 so those writes go through
//! [`crate::command::apply`]; `kovan::project` keeps its error type and
//! the regeneration of the folder's derived `kovan.toml`.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// The six standard sections, in their fixed order (`kovan::project`'s
/// design doc §4.1).
pub const SECTION_ORDER: [&str; 6] = [
    "ai_summary",
    "author_summary",
    "full_text",
    "table_csvs",
    "graph_csvs",
    "annotations",
];

/// Why a document's sections could not be read or edited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SectionError {
    /// A marker names a section not in [`SECTION_ORDER`].
    Unknown { name: String, line: usize },
    /// A section's marker appears twice.
    Duplicate { name: String },
    /// The caller's range is no longer the section's range.
    Stale { name: String },
}

/// Each present section and its inclusive, 1-indexed line range: from its
/// marker through the line before the next marker, or the end of the text.
pub fn scan(text: &str) -> Result<Vec<(&'static str, [usize; 2])>, SectionError> {
    let mut markers: Vec<(&'static str, usize)> = Vec::new();
    let total_lines = text.lines().count();
    for (i, line) in text.lines().enumerate() {
        let line_no = i + 1;
        let Some(name) = parse_marker(line) else {
            continue;
        };
        let Some(&canonical) = SECTION_ORDER.iter().find(|s| **s == name) else {
            return Err(SectionError::Unknown { name: name.to_string(), line: line_no });
        };
        if markers.iter().any(|(n, _)| *n == canonical) {
            return Err(SectionError::Duplicate { name: canonical.to_string() });
        }
        markers.push((canonical, line_no));
    }
    let mut ranges = Vec::with_capacity(markers.len());
    for (idx, (name, start)) in markers.iter().enumerate() {
        let end = match markers.get(idx + 1) {
            Some((_, l)) => l - 1,
            None => total_lines,
        };
        ranges.push((*name, [*start, end]));
    }
    Ok(ranges)
}

/// `NAME` if `line` (trimmed) is exactly a section marker.
pub fn parse_marker(line: &str) -> Option<&str> {
    let line = line.trim();
    let rest = line.strip_prefix("<!-- kovan:section ")?;
    let name = rest.strip_suffix(" -->")?;
    (!name.is_empty()).then_some(name)
}

fn range_of(text: &str, name: &str) -> Result<Option<[usize; 2]>, SectionError> {
    match scan(text) {
        Ok(ranges) => Ok(ranges.iter().find(|(n, _)| *n == name).map(|(_, r)| *r)),
        Err(e) => Err(e),
    }
}

/// `text` with `name`'s body (every line after its heading line through
/// the end of its range) replaced by `new_body`. Refuses with
/// [`SectionError::Stale`] unless `expected_range` is the section's range
/// in `text` now.
pub fn write(text: &str, name: &str, expected_range: [usize; 2], new_body: &str) -> Result<String, SectionError> {
    match range_of(text, name) {
        Ok(Some(r)) if r == expected_range => {}
        Ok(_) => return Err(SectionError::Stale { name: name.to_string() }),
        Err(e) => return Err(e),
    }
    let lines: Vec<&str> = text.lines().collect();
    let [start, end] = expected_range;
    let heading_idx = start;
    let mut spliced: Vec<&str> = Vec::with_capacity(lines.len());
    spliced.extend_from_slice(&lines[..=heading_idx]);
    let body_lines: Vec<&str> = new_body.lines().collect();
    spliced.extend_from_slice(&body_lines);
    spliced.extend_from_slice(&lines[end..]);
    Ok(spliced.join("\n") + "\n")
}

/// The heading a section gets when [`append`] has to create its marker.
pub fn default_heading_for(section_name: &str) -> &'static str {
    match section_name {
        "ai_summary" => "## AI Summary",
        "author_summary" => "## Author's Summary",
        "full_text" => "## Full Text",
        "table_csvs" => "## Digitised Tables",
        "graph_csvs" => "## Digitised Graphs",
        "annotations" => "## Annotations",
        _ => "## Untitled Section",
    }
}

/// `text` with `block` appended to `name`'s body, or, if the section has no
/// marker yet, with the marker, a default heading and `block` added at the
/// end of the text.
pub fn append(text: &str, name: &str, block: &str) -> Result<String, SectionError> {
    let range = match range_of(text, name) {
        Ok(r) => r,
        Err(e) => return Err(e),
    };
    match range {
        Some(range) => {
            let lines: Vec<&str> = text.lines().collect();
            let [start, end] = range;
            let body_start = start + 1;
            let mut body = if body_start < end { lines[body_start..end].join("\n") } else { String::new() };
            if !body.trim().is_empty() {
                body.push_str("\n\n");
            }
            body.push_str(block.trim_end());
            write(text, name, range, &body)
        }
        None => {
            let mut new_text = text.to_string();
            if !new_text.is_empty() && !new_text.ends_with('\n') {
                new_text.push('\n');
            }
            if !new_text.is_empty() {
                new_text.push('\n');
            }
            new_text.push_str(&format!(
                "<!-- kovan:section {name} -->\n{}\n\n{}\n",
                default_heading_for(name),
                block.trim_end()
            ));
            Ok(new_text)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sections_scan_write_and_append() {
        let md = "# T\n<!-- kovan:section ai_summary -->\n## AI Summary\nold\n<!-- kovan:section full_text -->\n## Full Text\n";
        let ranges = scan(md).unwrap();
        assert_eq!(ranges, vec![("ai_summary", [2, 4]), ("full_text", [5, 6])]);
        let w = write(md, "ai_summary", [2, 4], "new").unwrap();
        assert!(w.contains("## AI Summary\nnew\n<!-- kovan:section full_text"));
        assert_eq!(write(md, "ai_summary", [2, 3], "x"), Err(SectionError::Stale { name: "ai_summary".into() }));
        let a = append(md, "ai_summary", "more").unwrap();
        assert!(a.contains("old\n\nmore\n"));
        let created = append(md, "annotations", "note").unwrap();
        assert!(created.ends_with("<!-- kovan:section annotations -->\n## Annotations\n\nnote\n"));
        assert!(matches!(scan("<!-- kovan:section bogus -->"), Err(SectionError::Unknown { .. })));
    }
}
