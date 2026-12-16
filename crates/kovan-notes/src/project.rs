//! The "kovan folder" project format — `kovan.toml` generation and
//! maintenance (op-b1y5), implementing the design in
//! `docs/kovan-folder-format.md` (op-63u0). See that document for the full
//! rationale; this module implements §3 (schema), §4.1 (section markers)
//! and §5 (regeneration algorithm) of it.
//!
//! ## What belongs here
//!
//! - [`ProjectIndex`]/[`DocumentEntry`]/[`SectionRanges`] — the `kovan.toml`
//!   schema, `serde`-derived for `toml` (de)serialisation.
//! - [`scan_markdown_sections`] — the marker scanner (design doc §5, steps
//!   1–3): finds `<!-- kovan:section NAME -->` lines and computes each
//!   section's inclusive 1-indexed line range.
//! - [`regenerate`]/[`write_index`]/[`regenerate_and_write`] — rescan a
//!   project folder and (re)write its `kovan.toml`, atomically.
//!
//! ## What does not belong here (design doc §3/§7 — read before extending)
//!
//! **`kovan.toml` is generated, never hand-authored, and never read back as
//! an input to anything but a locate-by-line-number lookup** — this module
//! must never grow a "merge my hand edits back in" path; every regeneration
//! fully replaces the file from a fresh scan (design doc §5 step 4),
//! deliberately, so a stale or hand-edited copy can never silently survive.
//!
//! **Join key (closed 2026-08-23, op-vi1n):** the design doc says
//! `document.id` must equal the `.bib` entry's cite key. [`regenerate`] now
//! parses the project's one `.bib` file with
//! [`kovan_literature::parse_bib_entries`] and drives the document list from
//! its cite keys — a document exists only when a `.bib` entry's cite key
//! *and* a matching `pdf/<key>.pdf` *and* a matching `markdown/<key>.md` all
//! exist; `id` is that cite key. This is the join the design doc specifies,
//! not a lookalike: it requires the PDF and markdown files to actually be
//! *named* after the cite key (the natural outcome of an ingest flow that
//! names its outputs after the document it processed), which is the only
//! association this module has any way to make without a further,
//! not-yet-designed "which file goes with which bib entry" mapping. A `.bib`
//! entry whose PDF/markdown pair isn't present yet (not fully ingested), or
//! a `pdf/<stem>.pdf`+`markdown/<stem>.md` pair whose stem matches no cite
//! key, is silently skipped — both are normal, expected in-progress states,
//! not errors. (Previously this module joined by shared filename stem alone,
//! with no reference to the `.bib` file at all — see git history / op-b1y5
//! if that v1 shape is needed for comparison.)

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use kovan_core::command::{ApplyError, ResearchCommand, SectionCommand};
use kovan_core::research::sections::{self, SectionError};
use kovan_core::workspace::DocKey;

use crate::research_store::{self, StoreError};

/// Current `kovan.toml` schema version (design doc §3). Bumped 1 -> 2 on
/// 2026-08-24 when `annotations` was added to [`SECTION_ORDER`] — a
/// backward-compatible addition (see the design doc's "Schema v2 addition"
/// note), not a breaking change, so a v1 file still parses under this crate.
pub const PROJECT_SCHEMA_VERSION: u32 = 2;

/// The six standard markdown sections, in their fixed order (design doc
/// §4.1) — every generated markdown file contains every marker in this
/// order, even when a section's body is empty. `annotations` (schema v2)
/// holds PDF-reader annotations — see [`append_to_section`].
///
/// Defined in `kovan_core::research::sections` since 2026-12-15 (#2095),
/// with the scanner and the section edits; re-exported here unchanged.
pub use kovan_core::research::sections::SECTION_ORDER;

/// Errors from scanning a project folder or reading/writing `kovan.toml`.
#[derive(Debug)]
pub enum ProjectError {
    /// An I/O failure reading/writing a file, with the path it happened on.
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    /// `toml` (de)serialisation failed.
    Toml(String),
    /// A `<!-- kovan:section NAME -->` marker named something outside
    /// [`SECTION_ORDER`] — design doc §5 step 1: "an unknown name is a
    /// parse error, not a silently-ignored line."
    UnknownSection {
        markdown: PathBuf,
        name: String,
        line: usize,
    },
    /// The same section marker appeared twice in one file.
    DuplicateSection { markdown: PathBuf, name: String },
    /// The project root has no `.bib` file, or more than one — design doc
    /// §1 says exactly one (the user-named main bibliography file).
    AmbiguousOrMissingBibFile { root: PathBuf, found: Vec<PathBuf> },
    /// The project's `.bib` file could not be parsed
    /// ([`kovan_literature::BibParseError`]).
    Bib {
        path: PathBuf,
        source: kovan_literature::BibParseError,
    },
    /// [`write_section`]'s caller-supplied range no longer matches a fresh
    /// scan — the file changed on disk since it was read for editing.
    StaleSectionRange { markdown: PathBuf, name: String },
}

impl std::fmt::Display for ProjectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io { path, source } => write!(f, "{}: {source}", path.display()),
            Self::Toml(m) => write!(f, "toml error: {m}"),
            Self::UnknownSection {
                markdown,
                name,
                line,
            } => write!(
                f,
                "{}:{line}: unknown section marker {name:?} (expected one of {SECTION_ORDER:?})",
                markdown.display()
            ),
            Self::DuplicateSection { markdown, name } => {
                write!(
                    f,
                    "{}: duplicate section marker {name:?}",
                    markdown.display()
                )
            }
            Self::AmbiguousOrMissingBibFile { root, found } => {
                if found.is_empty() {
                    write!(
                        f,
                        "{}: no .bib file found (need exactly one)",
                        root.display()
                    )
                } else {
                    write!(
                        f,
                        "{}: {} .bib files found, need exactly one: {found:?}",
                        root.display(),
                        found.len()
                    )
                }
            }
            Self::Bib { path, source } => write!(f, "{}: {source}", path.display()),
            Self::StaleSectionRange { markdown, name } => write!(
                f,
                "{}: section {name:?} changed on disk since it was opened for editing \
                 — reload and try again",
                markdown.display()
            ),
        }
    }
}

impl std::error::Error for ProjectError {}

/// One document's line-range pointer into its markdown file, per standard
/// section (design doc §3) — `None` for a section whose marker is absent
/// (no digitised tables/plots yet, an author summary not written yet, …),
/// never a fabricated `[0, 0]` (this workspace's data-honesty convention).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SectionRanges {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ai_summary: Option<[usize; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author_summary: Option<[usize; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub full_text: Option<[usize; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub table_csvs: Option<[usize; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub graph_csvs: Option<[usize; 2]>,
    /// PDF-reader annotations (schema v2, op-96am) — absent on a v1 file or
    /// any document with no annotations saved yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub annotations: Option<[usize; 2]>,
}

impl SectionRanges {
    fn set(&mut self, name: &str, range: [usize; 2]) {
        match name {
            "ai_summary" => self.ai_summary = Some(range),
            "author_summary" => self.author_summary = Some(range),
            "full_text" => self.full_text = Some(range),
            "table_csvs" => self.table_csvs = Some(range),
            "graph_csvs" => self.graph_csvs = Some(range),
            "annotations" => self.annotations = Some(range),
            _ => unreachable!("caller already validated against SECTION_ORDER"),
        }
    }

    /// The range for `name` (one of [`SECTION_ORDER`]), if that section's
    /// marker is present. Used by [`write_section`] to check for a stale
    /// caller-held range before splicing.
    pub fn get(&self, name: &str) -> Option<[usize; 2]> {
        match name {
            "ai_summary" => self.ai_summary,
            "author_summary" => self.author_summary,
            "full_text" => self.full_text,
            "table_csvs" => self.table_csvs,
            "graph_csvs" => self.graph_csvs,
            "annotations" => self.annotations,
            _ => None,
        }
    }

    fn is_empty(&self) -> bool {
        self.ai_summary.is_none()
            && self.author_summary.is_none()
            && self.full_text.is_none()
            && self.table_csvs.is_none()
            && self.graph_csvs.is_none()
            && self.annotations.is_none()
    }
}

/// One document's entry in `kovan.toml` (design doc §3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentEntry {
    /// Join key across the `.bib`/PDF/markdown files — the `.bib` entry's
    /// cite key (see this module's doc comment).
    pub id: String,
    /// Path to the PDF, relative to `kovan.toml`'s own directory.
    pub pdf: String,
    /// Path to the markdown file, relative to `kovan.toml`'s own directory.
    pub markdown: String,
    /// Line-range pointers into `markdown`, one per standard section.
    #[serde(default, skip_serializing_if = "SectionRanges::is_empty")]
    pub sections: SectionRanges,
}

/// The `kovan.toml` index — see this module's doc comment: generated only,
/// never hand-authored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectIndex {
    pub schema_version: u32,
    /// The project's one bibliography file, relative to `kovan.toml`'s own
    /// directory (design doc §1: "a main bibliography file wherein the
    /// user can choose to name it whatever").
    pub bib_file: String,
    #[serde(rename = "document", default)]
    pub documents: Vec<DocumentEntry>,
}

/// Header comment written above the serialised TOML body — makes the
/// generated-not-authoritative rule (design doc §2) visible to anyone who
/// opens the file, the same way the generated `docs/<crate>-api.md` API
/// mirrors said so until they were retired (2026-12-15, GitHub #2120).
const GENERATED_HEADER: &str = "\
# GENERATED FILE — do not edit by hand.
# Regenerated by `kovan` (kopi-beans op-b1y5) from the project's PDF/markdown
# files whenever a markdown file changes, or on explicit
# `kovan-cli project regen`. Edits made here are overwritten without warning.
# See crates/kovan/docs/kovan-folder-format.md for the schema.
";

/// Scan `markdown_text` for `<!-- kovan:section NAME -->` marker lines and
/// compute each present section's inclusive, 1-indexed line range: from the
/// marker line itself through the line before the next marker (or end of
/// file for the last section) — design doc §5 steps 1–3.
///
/// `markdown_path` is used only to attribute errors to a file; it need not
/// exist on disk (callers with an in-memory string, e.g. tests, can pass any
/// path).
pub fn scan_markdown_sections(
    markdown_path: &Path,
    markdown_text: &str,
) -> Result<SectionRanges, ProjectError> {
    // The scanner is `kovan_core::research::sections::scan` since
    // 2026-12-15 (#2095), so the one writer's section edits and this
    // index agree on every range.
    match sections::scan(markdown_text) {
        Ok(found) => {
            let mut ranges = SectionRanges::default();
            for (name, range) in found {
                ranges.set(name, range);
            }
            Ok(ranges)
        }
        Err(e) => Err(section_error(markdown_path, e)),
    }
}

/// [`ProjectError`] for a core section error in `markdown`.
fn section_error(markdown: &Path, e: SectionError) -> ProjectError {
    match e {
        SectionError::Unknown { name, line } => ProjectError::UnknownSection {
            markdown: markdown.to_path_buf(),
            name,
            line,
        },
        SectionError::Duplicate { name } => ProjectError::DuplicateSection {
            markdown: markdown.to_path_buf(),
            name,
        },
        SectionError::Stale { name } => ProjectError::StaleSectionRange {
            markdown: markdown.to_path_buf(),
            name,
        },
    }
}

/// Run a section command on `markdown_rel` through the one writer
/// ([`crate::research_store::run_in_folder`], #2095), then regenerate the
/// folder's derived `kovan.toml`.
fn run_section(root: &Path, markdown_rel: &str, command: SectionCommand) -> Result<ProjectIndex, ProjectError> {
    let markdown_path = root.join(markdown_rel);
    match research_store::run_in_folder(root, &ResearchCommand::Section(command)) {
        Ok(_) => regenerate_and_write(root),
        Err(StoreError::Apply(ApplyError::Section(e))) => Err(section_error(&markdown_path, e)),
        Err(StoreError::Apply(ApplyError::NotFound(_))) => Err(io_err(
            &markdown_path,
            std::io::Error::new(std::io::ErrorKind::NotFound, "no such file"),
        )),
        Err(StoreError::Io { path, source, .. }) => Err(io_err(&path, source)),
        Err(other) => Err(io_err(&markdown_path, std::io::Error::other(other.to_string()))),
    }
}

/// Rescan `root` (a "kovan folder" — design doc §1: `kovan.toml`, one
/// `.bib` file, `pdf/`, `markdown/`) and build a fresh [`ProjectIndex`] —
/// design doc §5's regeneration algorithm, minus the write (see
/// [`write_index`]/[`regenerate_and_write`]).
///
/// Joins by cite key (design doc §3): for each entry in the project's
/// `.bib` file whose cite key has a matching `pdf/<key>.pdf` *and*
/// `markdown/<key>.md`, emits one [`DocumentEntry`] with `id` set to that
/// cite key. A `.bib` entry missing its PDF or markdown counterpart is
/// silently skipped — not every reference has been fully ingested yet, and
/// that is a normal, expected state, not an error. A `pdf`/`markdown`
/// filename-stem pair with no matching cite key is likewise skipped (see
/// this module's doc comment for why that's the only association available).
pub fn regenerate(root: &Path) -> Result<ProjectIndex, ProjectError> {
    let bib_file = find_bib_file(root)?;
    let bib_path = root.join(&bib_file);
    let bib_text = read_to_string(&bib_path)?;
    let bib_entries =
        kovan_literature::parse_bib_entries(&bib_text).map_err(|source| ProjectError::Bib {
            path: bib_path.clone(),
            source,
        })?;

    let pdf_dir = root.join("pdf");
    let markdown_dir = root.join("markdown");
    let pdf_stems = list_stems(&pdf_dir, "pdf")?;
    let markdown_stems = list_stems(&markdown_dir, "md")?;

    let mut documents = Vec::new();
    for entry in &bib_entries {
        let key = &entry.cite_key;
        if !pdf_stems.contains(key) || !markdown_stems.contains(key) {
            continue;
        }
        let markdown_path = markdown_dir.join(format!("{key}.md"));
        let text = read_to_string(&markdown_path)?;
        let sections = scan_markdown_sections(&markdown_path, &text)?;
        documents.push(DocumentEntry {
            id: key.clone(),
            pdf: format!("pdf/{key}.pdf"),
            markdown: format!("markdown/{key}.md"),
            sections,
        });
    }
    documents.sort_by(|a, b| a.id.cmp(&b.id));

    Ok(ProjectIndex {
        schema_version: PROJECT_SCHEMA_VERSION,
        bib_file,
        documents,
    })
}

/// Serialise `index` and write it to `root/kovan.toml` atomically (temp
/// file + rename — design doc §5 step 5), preceded by
/// `GENERATED_HEADER` (the "do not edit by hand" comment block).
pub fn write_index(root: &Path, index: &ProjectIndex) -> Result<(), ProjectError> {
    let body = toml::to_string_pretty(index).map_err(|e| ProjectError::Toml(e.to_string()))?;
    let full = format!("{GENERATED_HEADER}\n{body}");
    let final_path = root.join("kovan.toml");
    let tmp_path = root.join("kovan.toml.tmp");
    fs::write(&tmp_path, full).map_err(|e| io_err(&tmp_path, e))?;
    fs::rename(&tmp_path, &final_path).map_err(|e| io_err(&final_path, e))?;
    Ok(())
}

/// Convenience: [`regenerate`] then [`write_index`] — what `kovan-cli
/// project regen` and a future markdown-write-triggered call both run.
pub fn regenerate_and_write(root: &Path) -> Result<ProjectIndex, ProjectError> {
    let index = regenerate(root)?;
    write_index(root, &index)?;
    Ok(index)
}

/// One section's content, split into its read-only heading (design doc
/// §4.2: the marker line plus the heading line immediately following it —
/// structure, never shown as editable text) and its editable body (every
/// line after the heading through the end of the section's range).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SectionContent {
    /// The `<!-- kovan:section NAME -->` marker line, verbatim.
    pub marker_line: String,
    /// The line immediately after the marker (normally the `##` heading).
    pub heading_line: String,
    /// Everything from the line after `heading_line` through the end of the
    /// section's range — the part a GUI editor (op-wr08) may change.
    pub body: String,
}

/// Read one document's section content for editing (op-wr08's GUI editor
/// surface) — the marker+heading (read-only) and the body (editable), split
/// out of `markdown_path` at `range` (a `[start, end]` pair as recorded in
/// `kovan.toml`, 1-indexed inclusive, `start` = the marker's own line).
pub fn read_section(
    markdown_path: &Path,
    range: [usize; 2],
) -> Result<SectionContent, ProjectError> {
    let text = read_to_string(markdown_path)?;
    let lines: Vec<&str> = text.lines().collect();
    let [start, end] = range;
    if start == 0 || end < start || end > lines.len() {
        return Err(ProjectError::Toml(format!(
            "{}: section range {range:?} is out of bounds for a {}-line file",
            markdown_path.display(),
            lines.len()
        )));
    }
    let marker_line = lines[start - 1].to_string();
    let heading_line = lines.get(start).copied().unwrap_or("").to_string();
    // Body: lines after the heading (0-indexed `start + 1`) through `end`
    // (0-indexed exclusive, since `end` is already the 1-indexed inclusive
    // last line).
    let body_start = start + 1;
    let body = if body_start < end {
        lines[body_start..end].join("\n")
    } else {
        String::new()
    };
    Ok(SectionContent {
        marker_line,
        heading_line,
        body,
    })
}

/// Write a new `body` back into `section_name` of `markdown_rel` (relative
/// to `root`), then regenerate `kovan.toml` (design doc §5: any markdown
/// write triggers regeneration).
///
/// `expected_range` must match the section's *current* range — re-scanned
/// fresh from disk before writing — or the write is rejected with
/// [`ProjectError::StaleSectionRange`] rather than silently overwriting
/// whatever is actually there now (design doc §4.2's conflict rule: the
/// file may have changed since the editor opened it, e.g. a fresh
/// digitisation appended a CSV subsection).
pub fn write_section(
    root: &Path,
    markdown_rel: &str,
    section_name: &str,
    expected_range: [usize; 2],
    new_body: &str,
) -> Result<ProjectIndex, ProjectError> {
    run_section(
        root,
        markdown_rel,
        SectionCommand::Write {
            doc: DocKey::File(markdown_rel.replace('\\', "/")),
            name: section_name.to_string(),
            expected: expected_range,
            body: new_body.to_string(),
        },
    )
}

/// Append `block` (already-formatted markdown, e.g. one `### …` subsection
/// with a fenced CSV or an annotation's metadata bullets + free text) to the
/// end of `section_name`'s current body, then write it back via
/// [`write_section`] — op-96am's "digitiser export lands its CSV in
/// `graph_csvs`/`table_csvs`" and "an annotation lands in `annotations`",
/// design doc §5's "a digitiser export landing its CSV into a section"
/// trigger.
///
/// If `section_name`'s marker doesn't exist in this document yet (an older
/// document from before schema v2 added `annotations`, or simply the first
/// annotation/digitisation ever saved into it), the marker + a default
/// heading (`kovan_core::research::sections::default_heading_for`) are created at the **end of the file**
/// — `scan_markdown_sections` does not require markers to appear in
/// [`SECTION_ORDER`]'s canonical order within the file, only that each name
/// is valid and appears at most once, so this is a safe, non-reordering
/// append rather than a rewrite of the rest of the document.
pub fn append_to_section(
    root: &Path,
    markdown_rel: &str,
    section_name: &str,
    block: &str,
) -> Result<ProjectIndex, ProjectError> {
    run_section(
        root,
        markdown_rel,
        SectionCommand::Append {
            doc: DocKey::File(markdown_rel.replace('\\', "/")),
            name: section_name.to_string(),
            block: block.to_string(),
        },
    )
}

fn find_bib_file(root: &Path) -> Result<String, ProjectError> {
    let mut found = Vec::new();
    let entries = fs::read_dir(root).map_err(|e| io_err(root, e))?;
    for entry in entries {
        let entry = entry.map_err(|e| io_err(root, e))?;
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) == Some("bib") {
            found.push(path);
        }
    }
    if found.len() != 1 {
        return Err(ProjectError::AmbiguousOrMissingBibFile {
            root: root.to_path_buf(),
            found,
        });
    }
    let name = found[0]
        .file_name()
        .expect("read_dir entry always has a file name")
        .to_string_lossy()
        .into_owned();
    Ok(name)
}

/// File stems (without extension) of every `*.<ext>` file directly under
/// `dir`. Returns an empty set (not an error) when `dir` doesn't exist yet
/// — a fresh project may not have a `pdf/` or `markdown/` folder populated
/// yet, which is a normal state, not a failure.
fn list_stems(dir: &Path, ext: &str) -> Result<std::collections::BTreeSet<String>, ProjectError> {
    let mut stems = std::collections::BTreeSet::new();
    if !dir.exists() {
        return Ok(stems);
    }
    for entry in fs::read_dir(dir).map_err(|e| io_err(dir, e))? {
        let entry = entry.map_err(|e| io_err(dir, e))?;
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) == Some(ext) {
            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                stems.insert(stem.to_string());
            }
        }
    }
    Ok(stems)
}

fn read_to_string(path: &Path) -> Result<String, ProjectError> {
    fs::read_to_string(path).map_err(|e| io_err(path, e))
}

fn io_err(path: &Path, source: std::io::Error) -> ProjectError {
    ProjectError::Io {
        path: path.to_path_buf(),
        source,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_all_five_sections_in_order() {
        let md = "\
line one before any marker is ignored
<!-- kovan:section ai_summary -->
## AI Summary
body
<!-- kovan:section author_summary -->
## Author's Summary
<!-- kovan:section full_text -->
## Full Text
lots
of
lines
<!-- kovan:section table_csvs -->
## Tables
<!-- kovan:section graph_csvs -->
## Graphs
last line";
        let ranges = scan_markdown_sections(Path::new("doc.md"), md).unwrap();
        assert_eq!(ranges.ai_summary, Some([2, 4]));
        assert_eq!(ranges.author_summary, Some([5, 6]));
        assert_eq!(ranges.full_text, Some([7, 11]));
        assert_eq!(ranges.table_csvs, Some([12, 13]));
        assert_eq!(ranges.graph_csvs, Some([14, 16]));
    }

    #[test]
    fn missing_sections_are_absent_not_zero() {
        let md = "<!-- kovan:section full_text -->\nsome text";
        let ranges = scan_markdown_sections(Path::new("doc.md"), md).unwrap();
        assert_eq!(ranges.full_text, Some([1, 2]));
        assert_eq!(ranges.ai_summary, None);
        assert_eq!(ranges.graph_csvs, None);
        assert!(!ranges.is_empty());
    }

    #[test]
    fn no_markers_at_all_is_not_an_error() {
        let ranges = scan_markdown_sections(Path::new("doc.md"), "just prose\nno markers").unwrap();
        assert!(ranges.is_empty());
    }

    #[test]
    fn unknown_marker_name_is_an_error() {
        let md = "<!-- kovan:section not_a_real_section -->\ntext";
        let err = scan_markdown_sections(Path::new("doc.md"), md).unwrap_err();
        assert!(matches!(err, ProjectError::UnknownSection { .. }), "{err}");
    }

    #[test]
    fn duplicate_marker_is_an_error() {
        let md = "<!-- kovan:section full_text -->\na\n<!-- kovan:section full_text -->\nb";
        let err = scan_markdown_sections(Path::new("doc.md"), md).unwrap_err();
        assert!(
            matches!(err, ProjectError::DuplicateSection { .. }),
            "{err}"
        );
    }

    #[test]
    fn round_trips_through_toml() {
        let index = ProjectIndex {
            schema_version: PROJECT_SCHEMA_VERSION,
            bib_file: "my bibliography.bib".to_string(),
            documents: vec![DocumentEntry {
                id: "anl-7416-supplement-2".to_string(),
                pdf: "pdf/anl-7416-supplement-2.pdf".to_string(),
                markdown: "markdown/anl-7416-supplement-2.md".to_string(),
                sections: SectionRanges {
                    full_text: Some([33, 812]),
                    ..Default::default()
                },
            }],
        };
        let text = toml::to_string_pretty(&index).unwrap();
        let back: ProjectIndex = toml::from_str(&text).unwrap();
        assert_eq!(back, index);
    }

    /// Full end-to-end regenerate() + write_index() over a synthetic
    /// project folder, mirroring this crate's "synthetic self-consistency"
    /// testing style (e.g. the digitiser's `tests/digitiser_synthetic.rs`).
    #[test]
    fn regenerate_and_write_over_a_synthetic_project() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("pdf")).unwrap();
        fs::create_dir_all(root.join("markdown")).unwrap();
        fs::write(
            root.join("my bibliography.bib"),
            "@article{report-a, title={X}}",
        )
        .unwrap();

        fs::write(root.join("pdf/report-a.pdf"), b"%PDF-fake").unwrap();
        fs::write(
            root.join("markdown/report-a.md"),
            "<!-- kovan:section full_text -->\n## Full Text\nhello\n",
        )
        .unwrap();
        // A PDF with no markdown yet — must be skipped, not an error.
        fs::write(root.join("pdf/report-b.pdf"), b"%PDF-fake").unwrap();

        let index = regenerate_and_write(root).unwrap();
        assert_eq!(index.bib_file, "my bibliography.bib");
        assert_eq!(index.documents.len(), 1);
        assert_eq!(index.documents[0].id, "report-a");
        assert_eq!(index.documents[0].sections.full_text, Some([1, 3]));

        let written = fs::read_to_string(root.join("kovan.toml")).unwrap();
        assert!(written.starts_with("# GENERATED FILE"));
        let body: String = written
            .lines()
            .skip_while(|l| l.starts_with('#') || l.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        let reparsed: ProjectIndex = toml::from_str(&body).unwrap();
        assert_eq!(reparsed, index);
    }

    /// op-vi1n: the join is by cite key, not by filename stem alone — a
    /// PDF+markdown pair whose stem has no matching `.bib` entry must be
    /// skipped even though, under the old v1 stem-only join, it would have
    /// been included.
    #[test]
    fn pdf_markdown_pair_with_no_matching_cite_key_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("pdf")).unwrap();
        fs::create_dir_all(root.join("markdown")).unwrap();
        // The .bib file cites "known-doc" only.
        fs::write(root.join("refs.bib"), "@article{known-doc, title={X}}").unwrap();
        // But the actual files on disk are named "unrelated-stem" — same
        // stem for both pdf and markdown, yet no bib entry names it.
        fs::write(root.join("pdf/unrelated-stem.pdf"), b"%PDF-fake").unwrap();
        fs::write(
            root.join("markdown/unrelated-stem.md"),
            "<!-- kovan:section full_text -->\n## Full Text\nhello\n",
        )
        .unwrap();

        let index = regenerate(root).unwrap();
        assert!(index.documents.is_empty(), "{:?}", index.documents);
    }

    /// A `.bib` entry whose cite key has no PDF, or no markdown, on disk
    /// yet is skipped too — not fully ingested, not an error.
    #[test]
    fn bib_entry_with_no_matching_files_yet_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("pdf")).unwrap();
        fs::create_dir_all(root.join("markdown")).unwrap();
        fs::write(
            root.join("refs.bib"),
            "@article{not-ingested-yet, title={X}}",
        )
        .unwrap();

        let index = regenerate(root).unwrap();
        assert!(index.documents.is_empty());
    }

    /// The mainline case: cite key, pdf stem, and markdown stem all agree.
    #[test]
    fn matching_cite_key_pdf_and_markdown_produces_one_document() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("pdf")).unwrap();
        fs::create_dir_all(root.join("markdown")).unwrap();
        fs::write(
            root.join("refs.bib"),
            "@article{argonnecodecenter1977anl7416, title={X}}",
        )
        .unwrap();
        fs::write(
            root.join("pdf/argonnecodecenter1977anl7416.pdf"),
            b"%PDF-fake",
        )
        .unwrap();
        fs::write(
            root.join("markdown/argonnecodecenter1977anl7416.md"),
            "<!-- kovan:section full_text -->\n## Full Text\nhello\n",
        )
        .unwrap();

        let index = regenerate(root).unwrap();
        assert_eq!(index.documents.len(), 1);
        assert_eq!(index.documents[0].id, "argonnecodecenter1977anl7416");
        assert_eq!(
            index.documents[0].pdf,
            "pdf/argonnecodecenter1977anl7416.pdf"
        );
        assert_eq!(
            index.documents[0].markdown,
            "markdown/argonnecodecenter1977anl7416.md"
        );
    }

    #[test]
    fn missing_bib_file_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let err = regenerate(dir.path()).unwrap_err();
        assert!(
            matches!(err, ProjectError::AmbiguousOrMissingBibFile { .. }),
            "{err}"
        );
    }

    #[test]
    fn malformed_bib_file_is_reported_not_panicked() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("pdf")).unwrap();
        fs::create_dir_all(root.join("markdown")).unwrap();
        fs::write(
            root.join("refs.bib"),
            "@article{unterminated, title = {oops",
        )
        .unwrap();

        let err = regenerate(root).unwrap_err();
        assert!(matches!(err, ProjectError::Bib { .. }), "{err}");
    }

    #[test]
    fn read_section_splits_marker_heading_and_body() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("doc.md");
        fs::write(
            &path,
            "<!-- kovan:section full_text -->\n## Full Text\nline a\nline b\n",
        )
        .unwrap();
        let content = read_section(&path, [1, 4]).unwrap();
        assert_eq!(content.marker_line, "<!-- kovan:section full_text -->");
        assert_eq!(content.heading_line, "## Full Text");
        assert_eq!(content.body, "line a\nline b");
    }

    #[test]
    fn read_section_with_no_body_lines_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("doc.md");
        fs::write(&path, "<!-- kovan:section ai_summary -->\n## AI Summary\n").unwrap();
        let content = read_section(&path, [1, 2]).unwrap();
        assert_eq!(content.body, "");
    }

    #[test]
    fn write_section_replaces_body_and_leaves_heading_and_later_sections_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("pdf")).unwrap();
        fs::create_dir_all(root.join("markdown")).unwrap();
        fs::write(root.join("x.bib"), "@article{doc,}").unwrap();
        fs::write(root.join("pdf/doc.pdf"), b"%PDF-fake").unwrap();
        let markdown_path = root.join("markdown/doc.md");
        fs::write(
            &markdown_path,
            "<!-- kovan:section full_text -->\n\
             ## Full Text\n\
             old body\n\
             <!-- kovan:section graph_csvs -->\n\
             ## Graphs\n\
             untouched\n",
        )
        .unwrap();

        let index = write_section(
            root,
            "markdown/doc.md",
            "full_text",
            [1, 3],
            "new body\nline 2",
        )
        .unwrap();

        let written = fs::read_to_string(&markdown_path).unwrap();
        assert_eq!(
            written,
            "<!-- kovan:section full_text -->\n\
             ## Full Text\n\
             new body\n\
             line 2\n\
             <!-- kovan:section graph_csvs -->\n\
             ## Graphs\n\
             untouched\n"
        );
        // kovan.toml was refreshed with the new (longer) range.
        let doc = &index.documents[0];
        assert_eq!(doc.sections.full_text, Some([1, 4]));
        assert_eq!(doc.sections.graph_csvs, Some([5, 7]));
    }

    /// op-96am: appending to an EXISTING section keeps its earlier content
    /// and adds the new block after a blank-line separator.
    #[test]
    fn append_to_section_appends_after_existing_body() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("pdf")).unwrap();
        fs::create_dir_all(root.join("markdown")).unwrap();
        fs::write(root.join("x.bib"), "@article{doc,}").unwrap();
        fs::write(root.join("pdf/doc.pdf"), b"%PDF-fake").unwrap();
        fs::write(
            root.join("markdown/doc.md"),
            "<!-- kovan:section annotations -->\n## Annotations\nfirst note\n",
        )
        .unwrap();

        let index =
            append_to_section(root, "markdown/doc.md", "annotations", "second note").unwrap();

        let written = fs::read_to_string(root.join("markdown/doc.md")).unwrap();
        assert_eq!(
            written,
            "<!-- kovan:section annotations -->\n## Annotations\nfirst note\n\nsecond note\n"
        );
        assert!(index.documents[0].sections.annotations.is_some());
        // #2095: the write went through the one writer, which journals in
        // `.kovan/pending/` and leaves no state behind in a project folder.
        assert!(!root.join(".kovan").exists(), "journal state left in the project folder");
        assert!(!root.join("markdown/doc.md.kovan-tmp").exists());
    }

    /// op-96am: appending to a section whose marker doesn't exist yet
    /// creates it (with a default heading) at the end of the file, without
    /// disturbing sections already present.
    #[test]
    fn append_to_section_creates_a_missing_marker_at_end_of_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("pdf")).unwrap();
        fs::create_dir_all(root.join("markdown")).unwrap();
        fs::write(root.join("x.bib"), "@article{doc,}").unwrap();
        fs::write(root.join("pdf/doc.pdf"), b"%PDF-fake").unwrap();
        fs::write(
            root.join("markdown/doc.md"),
            "<!-- kovan:section full_text -->\n## Full Text\nhello\n",
        )
        .unwrap();

        let index =
            append_to_section(root, "markdown/doc.md", "annotations", "first note").unwrap();

        let written = fs::read_to_string(root.join("markdown/doc.md")).unwrap();
        assert!(written.starts_with("<!-- kovan:section full_text -->\n## Full Text\nhello\n"));
        assert!(
            written.contains("<!-- kovan:section annotations -->\n## Annotations\n\nfirst note\n")
        );
        let doc = &index.documents[0];
        assert!(doc.sections.full_text.is_some());
        assert!(doc.sections.annotations.is_some());
    }

    #[test]
    fn write_section_rejects_a_stale_range() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("pdf")).unwrap();
        fs::create_dir_all(root.join("markdown")).unwrap();
        fs::write(root.join("x.bib"), "@article{doc,}").unwrap();
        fs::write(root.join("pdf/doc.pdf"), b"%PDF-fake").unwrap();
        // On-disk range is [1, 3] already (an extra line was added by
        // someone/something else since the caller last read it).
        fs::write(
            root.join("markdown/doc.md"),
            "<!-- kovan:section full_text -->\n## Full Text\nalready longer\nthan expected\n",
        )
        .unwrap();

        let err =
            write_section(root, "markdown/doc.md", "full_text", [1, 3], "clobber").unwrap_err();
        assert!(
            matches!(err, ProjectError::StaleSectionRange { .. }),
            "{err}"
        );
        // And the file must be untouched.
        let still_there = fs::read_to_string(root.join("markdown/doc.md")).unwrap();
        assert!(still_there.contains("already longer"));
    }
}
