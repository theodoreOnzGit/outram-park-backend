// SPDX-License-Identifier: AGPL-3.0-only
//! Craft Report storage (#2105): where reports live in a library, and the
//! file operations around [`kovan_core::research::report`], whose
//! [`ReportCommand`]s make every change through the one writer
//! ([`crate::research_store::run`]).
//!
//! # Layout (#2105 compatibility review, 2026-12-16)
//!
//! ```text
//! <library>/reports/<slug>/kovan.toml      kind = "project", name = the title
//! <library>/reports/<slug>/report.md       the report document
//! <library>/reports/<slug>/data/<name>.csv stage 1 datasets (authoritative)
//! <library>/reports/<slug>/review/round-<n>/<file>   reviewer documents, unchanged
//! <library>/reports/<slug>/archive/archive_version_<name>_<date>/...  pre-revision copies
//! ```
//!
//! - **No schema change.** The folder's `kovan.toml` is an ordinary
//!   project entity ([`EntityConfig::project`]); the document is ordinary
//!   artifacts. `reports/` is a new folder that no older build reads, so a
//!   library with reports still opens in one.
//! - **Not under `projects/`**: the knowledge index scans `projects/` into
//!   the concept map, and a report enters the map only when the researcher
//!   asks (#2109's Save to Concept Map).
//! - **The folder is named once**, from the working title, and never
//!   renamed: retitling changes the heading only, so every `#id` and path
//!   stays valid.
//!
//! Give Peer Review (#2118) keeps its document, `review.md`, in a folder
//! of the researcher's choosing outside the library
//! ([`create_peer_review`]), so the manuscript and the comments never enter
//! the library or its concept map.

use std::path::{Path, PathBuf};

use kovan_core::command::{Reply, ResearchCommand};
use kovan_core::research::report::{self, Preset, Report, ReportCommand, PEER_REVIEW_DOC, REPORT_DOC};
use kovan_core::workspace::{BinaryChange, ChangeSet, DocKey, FileChange};

use crate::entity::{EntityConfig, ENTITY_MARKER};
use crate::research_store::{self, StoreError};
use crate::root::KovanRoot;

/// The library folder that holds reports.
pub const REPORTS_DIR: &str = "reports";

/// One report found in a library.
#[derive(Debug, Clone, PartialEq)]
pub struct ReportEntry {
    /// Its folder name, which never changes.
    pub slug: String,
    /// Its current title.
    pub title: String,
    /// Its preset.
    pub preset: Preset,
}

/// Why a report operation failed.
#[derive(Debug)]
pub enum ReportStoreError {
    /// The writer refused or failed.
    Store(StoreError),
    /// Reading a file failed.
    Io(PathBuf, std::io::Error),
    /// The document is not a report, or cannot be read.
    Report(report::ReportError),
    /// The folder's project entity could not be written.
    Entity(String),
}

impl std::fmt::Display for ReportStoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Store(e) => write!(f, "{e}"),
            Self::Io(p, e) => write!(f, "{}: {e}", p.display()),
            Self::Report(e) => write!(f, "{e}"),
            Self::Entity(m) => write!(f, "{m}"),
        }
    }
}

/// The library's reports folder.
pub fn reports_dir(root: &KovanRoot) -> PathBuf {
    root.path().join(REPORTS_DIR)
}

/// The document key of report `slug`, relative to the library.
pub fn doc_key(slug: &str) -> DocKey {
    DocKey::File(format!("{REPORTS_DIR}/{slug}/{REPORT_DOC}"))
}

/// The folder of report `slug`.
pub fn report_dir(root: &KovanRoot, slug: &str) -> PathBuf {
    reports_dir(root).join(slug)
}

/// Every report in the library, by title. A folder whose document cannot
/// be read is left out (it is still on disk, untouched).
pub fn list(root: &KovanRoot) -> Vec<ReportEntry> {
    let dir = reports_dir(root);
    let entries = match std::fs::read_dir(&dir) {
        Ok(e) => e,
        Err(_) => return Vec::new(),
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let slug = entry.file_name().to_string_lossy().to_string();
        match load(root, &slug) {
            Ok(r) => out.push(ReportEntry { slug, title: r.title().to_string(), preset: r.preset() }),
            Err(_) => {}
        }
    }
    out.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
    out
}

/// Read report `slug`.
///
/// # Errors
///
/// [`ReportStoreError::Io`] or [`ReportStoreError::Report`].
pub fn load(root: &KovanRoot, slug: &str) -> Result<Report, ReportStoreError> {
    let path = report_dir(root, slug).join(REPORT_DOC);
    match std::fs::read_to_string(&path) {
        Ok(text) => match report::read(&text) {
            Ok(r) => Ok(r),
            Err(e) => Err(ReportStoreError::Report(e)),
        },
        Err(e) => Err(ReportStoreError::Io(path, e)),
    }
}

/// Create a report from its working title and preset; its slug.
///
/// The folder is named from the title, with `-2`, `-3`, … if taken, and
/// holds a project `kovan.toml` and `report.md`, written as one change set.
///
/// # Errors
///
/// [`ReportStoreError::Entity`] or [`ReportStoreError::Store`].
pub fn create(root: &KovanRoot, title: &str, preset: Preset, now: &str) -> Result<String, ReportStoreError> {
    let base = report::slug(title);
    let mut slug = base.clone();
    let mut n = 2;
    while report_dir(root, &slug).exists() {
        slug = format!("{base}-{n}");
        n += 1;
    }
    let title = if title.trim().is_empty() { "Untitled report" } else { title.trim() };
    let marker = match EntityConfig::project(slug.clone(), title).to_toml() {
        Ok(t) => t,
        Err(e) => return Err(ReportStoreError::Entity(e)),
    };
    let command = ReportCommand::Create {
        doc: doc_key(&slug),
        title: title.to_string(),
        preset,
        extra: vec![(DocKey::File(format!("{REPORTS_DIR}/{slug}/{ENTITY_MARKER}")), marker)],
        now: now.to_string(),
    };
    match research_store::run(root, &ResearchCommand::Report(command)) {
        Ok(_) => Ok(slug),
        Err(e) => Err(ReportStoreError::Store(e)),
    }
}

/// Apply `command` to a report through the one writer; the id of the
/// item it added, if one.
///
/// # Errors
///
/// [`ReportStoreError::Store`].
pub fn apply(root: &KovanRoot, command: ReportCommand) -> Result<Option<String>, ReportStoreError> {
    match research_store::run(root, &ResearchCommand::Report(command)) {
        Ok(applied) => match applied.reply {
            Reply::Report(added) => Ok(added),
            _ => Ok(None),
        },
        Err(e) => Err(ReportStoreError::Store(e)),
    }
}

/// Every file under `dir`, relative to `base`, skipping `skip` (a folder
/// name at any depth).
fn files_under(dir: &Path, base: &Path, skip: &str, out: &mut Vec<PathBuf>) {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let path = e.path();
        if path.is_dir() {
            if e.file_name() != skip {
                files_under(&path, base, skip, out);
            }
        } else if let Ok(rel) = path.strip_prefix(base) {
            out.push(rel.to_path_buf());
        }
    }
}

/// Archive report `slug` before a revision (#2117 §9.3): copy its folder
/// (not earlier archives) to `archive/archive_version_<slug>_<yyyymmdd>`,
/// with `_2`, `_3`, … when that name is taken, as one change set of new
/// files; the archive's name. The copies never follow later edits, and no
/// archive is ever overwritten. Committing it is the library's ordinary
/// Save, so Git holds it too.
///
/// # Errors
///
/// [`ReportStoreError::Io`] or [`ReportStoreError::Store`].
pub fn archive(root: &KovanRoot, slug: &str, yyyymmdd: &str) -> Result<String, ReportStoreError> {
    let dir = report_dir(root, slug);
    let archive_dir = dir.join("archive");
    let taken: Vec<String> = match std::fs::read_dir(&archive_dir) {
        Ok(e) => e.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect(),
        Err(_) => Vec::new(),
    };
    let name = report::archive_name(slug, yyyymmdd, &taken);
    let mut files = Vec::new();
    files_under(&dir, &dir, "archive", &mut files);
    let mut set = ChangeSet::of(Vec::new());
    for rel in files {
        let rel_s = rel.to_string_lossy().replace('\\', "/");
        let target = format!("{REPORTS_DIR}/{slug}/archive/{name}/{rel_s}");
        let src = dir.join(&rel);
        match std::fs::read(&src) {
            Ok(bytes) => match String::from_utf8(bytes) {
                Ok(text) => set.changes.push(FileChange { key: DocKey::File(target), base: None, new_text: text }),
                Err(e) => set.binaries.push(BinaryChange { path: target, base: None, bytes: e.into_bytes() }),
            },
            Err(e) => return Err(ReportStoreError::Io(src, e)),
        }
    }
    match research_store::run(root, &ResearchCommand::Rewrite(set)) {
        Ok(_) => Ok(name),
        Err(e) => Err(ReportStoreError::Store(e)),
    }
}

/// The archives of report `slug`, oldest name first.
pub fn archives(root: &KovanRoot, slug: &str) -> Vec<String> {
    let mut out: Vec<String> = match std::fs::read_dir(report_dir(root, slug).join("archive")) {
        Ok(e) => e.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect(),
        Err(_) => Vec::new(),
    };
    out.sort();
    out
}

/// Keep a reviewer document exactly as received (#2117 §9.1), in
/// `review/round-<n>/<file name>`; its path relative to the report. Never
/// overwrites: a second copy of the same name in a round is refused.
///
/// Nothing is sent anywhere: the bytes go from the file the researcher
/// picked to the report folder.
///
/// # Errors
///
/// [`ReportStoreError::Io`] (an unreadable or unnamed file) or
/// [`ReportStoreError::Store`].
pub fn keep_reviewer_document(root: &KovanRoot, slug: &str, round: u32, file: &Path) -> Result<String, ReportStoreError> {
    let name = match file.file_name() {
        Some(n) => n.to_string_lossy().to_string(),
        None => {
            return Err(ReportStoreError::Io(
                file.to_path_buf(),
                std::io::Error::new(std::io::ErrorKind::InvalidInput, "no file name"),
            ))
        }
    };
    let bytes = match std::fs::read(file) {
        Ok(b) => b,
        Err(e) => return Err(ReportStoreError::Io(file.to_path_buf(), e)),
    };
    let rel = format!("review/round-{round}/{name}");
    let mut set = ChangeSet::of(Vec::new());
    set.binaries.push(BinaryChange { path: format!("{REPORTS_DIR}/{slug}/{rel}"), base: None, bytes });
    match research_store::run(root, &ResearchCommand::Rewrite(set)) {
        Ok(_) => Ok(rel),
        Err(e) => Err(ReportStoreError::Store(e)),
    }
}

/// Split pasted or extracted reviewer text into comments: one per
/// paragraph (a blank line between). The researcher checks and edits the
/// split before anything is saved; nothing is classified.
pub fn split_comments(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            if !cur.trim().is_empty() {
                out.push(cur.trim_end().to_string());
            }
            cur.clear();
        } else {
            if !cur.is_empty() {
                cur.push('\n');
            }
            cur.push_str(line);
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim_end().to_string());
    }
    out
}

/// Read a dataset's CSV, relative to its report.
///
/// # Errors
///
/// [`ReportStoreError::Io`].
pub fn read_dataset(root: &KovanRoot, slug: &str, file: &str) -> Result<String, ReportStoreError> {
    let path = report_dir(root, slug).join(file);
    match std::fs::read_to_string(&path) {
        Ok(t) => Ok(t),
        Err(e) => Err(ReportStoreError::Io(path, e)),
    }
}

/// Create a Give Peer Review folder (#2118) at `dir`, outside any library:
/// `review.md` and nothing else. The manuscript is not copied in.
///
/// # Errors
///
/// [`ReportStoreError::Store`].
pub fn create_peer_review(dir: &Path, title: &str, now: &str) -> Result<(), ReportStoreError> {
    let command = ReportCommand::CreatePeerReview {
        doc: DocKey::File(PEER_REVIEW_DOC.to_string()),
        title: if title.trim().is_empty() { "Manuscript under review".to_string() } else { title.trim().to_string() },
        extra: Vec::new(),
        now: now.to_string(),
    };
    match research_store::run_in_folder(dir, &ResearchCommand::Report(command)) {
        Ok(_) => Ok(()),
        Err(e) => Err(ReportStoreError::Store(e)),
    }
}

/// Apply a Give Peer Review command in its folder `dir`.
///
/// # Errors
///
/// [`ReportStoreError::Store`].
pub fn apply_in_folder(dir: &Path, command: ReportCommand) -> Result<Option<String>, ReportStoreError> {
    match research_store::run_in_folder(dir, &ResearchCommand::Report(command)) {
        Ok(applied) => match applied.reply {
            Reply::Report(added) => Ok(added),
            _ => Ok(None),
        },
        Err(e) => Err(ReportStoreError::Store(e)),
    }
}

/// Read the Give Peer Review document in `dir`.
///
/// # Errors
///
/// [`ReportStoreError::Io`] or [`ReportStoreError::Report`].
pub fn load_peer_review(dir: &Path) -> Result<Report, ReportStoreError> {
    let path = dir.join(PEER_REVIEW_DOC);
    match std::fs::read_to_string(&path) {
        Ok(text) => match report::read(&text) {
            Ok(r) => Ok(r),
            Err(e) => Err(ReportStoreError::Report(e)),
        },
        Err(e) => Err(ReportStoreError::Io(path, e)),
    }
}

/// Write an export (a guide, a point-by-point response, numbered review
/// comments) to `path`. Derived output, written plainly: the source is the
/// report, which this never changes.
///
/// # Errors
///
/// [`ReportStoreError::Io`].
pub fn write_export(path: &Path, text: &str) -> Result<(), ReportStoreError> {
    if let Some(parent) = path.parent() {
        if let Err(e) = std::fs::create_dir_all(parent) {
            return Err(ReportStoreError::Io(parent.to_path_buf(), e));
        }
    }
    match std::fs::write(path, text) {
        Ok(()) => Ok(()),
        Err(e) => Err(ReportStoreError::Io(path.to_path_buf(), e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::root::RootConfig;
    use kovan_core::research::report::{Role, Section};

    const NOW: &str = "2026-12-16T00:00:00Z";

    fn root() -> (tempfile::TempDir, KovanRoot) {
        let d = tempfile::tempdir().expect("tempdir");
        let r = match KovanRoot::create(d.path(), RootConfig::new("t", "T"), false) {
            Ok(r) => r,
            Err(e) => panic!("{e:?}"),
        };
        (d, r)
    }

    /// #2105 acceptance: created, listed, reopened, edited; the folder is an
    /// ordinary project entity; a second report of the same title gets its
    /// own folder; the index does not see reports.
    #[test]
    fn reports_are_created_listed_reopened_and_kept_out_of_the_map() {
        let (_d, root) = root();
        let a = create(&root, "TUAS validation", Preset::ScientificJournal, NOW).expect("create");
        let b = create(&root, "TUAS validation", Preset::BusinessManagement, NOW).expect("create");
        assert_eq!((a.as_str(), b.as_str()), ("tuas-validation", "tuas-validation-2"));
        let entity = EntityConfig::load(&report_dir(&root, &a)).expect("entity");
        assert_eq!((entity.kind, entity.name.as_deref()), (crate::entity::EntityKind::Project, Some("TUAS validation")));
        let listed = list(&root);
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[1].preset, Preset::BusinessManagement);
        match apply(&root, ReportCommand::Scaffold { doc: doc_key(&a), section: Section::Narrative, now: NOW.into() }) {
            Ok(_) => {}
            Err(e) => panic!("{e}"),
        }
        let r = load(&root, &a).expect("reopen");
        assert_eq!(r.roots(Section::Narrative).len(), 5);
        // A retitle keeps the folder.
        match apply(&root, ReportCommand::Retitle { doc: doc_key(&a), title: "TUAS natural circulation".into(), now: NOW.into() }) {
            Ok(_) => {}
            Err(e) => panic!("{e}"),
        }
        assert_eq!(load(&root, &a).expect("reopen").title(), "TUAS natural circulation");
        let index = crate::index::KnowledgeIndex::rebuild(&root);
        assert!(index.collections.iter().all(|c| !c.path.contains("tuas")), "reports are not map collections");
    }

    /// #2106 and #2117: a dataset's CSV is written beside the report; an
    /// archive copies the report and its data and never overwrites; a
    /// reviewer document is kept byte for byte.
    #[test]
    fn datasets_archives_and_reviewer_documents_are_kept() {
        let (d, root) = root();
        let slug = create(&root, "TUAS", Preset::ScientificJournal, NOW).expect("create");
        let id = apply(&root, ReportCommand::AddDataset {
            doc: doc_key(&slug), name: "Loop flow".into(), file: "flow.csv".into(), csv: "t,m\n0,1\n".into(), now: NOW.into(),
        }).expect("dataset").expect("id");
        let r = load(&root, &slug).expect("load");
        let file = r.get(&id).and_then(|i| i.fields.file.clone()).expect("file");
        assert_eq!(read_dataset(&root, &slug, &file).expect("csv"), "t,m\n0,1\n");
        assert_eq!(r.of_role(Role::Dataset).len(), 1);

        let pdf = d.path().join("reviews.pdf");
        std::fs::write(&pdf, [0u8, 159, 146, 150]).expect("write");
        let kept = keep_reviewer_document(&root, &slug, 1, &pdf).expect("keep");
        assert_eq!(std::fs::read(report_dir(&root, &slug).join(&kept)).expect("read"), [0u8, 159, 146, 150]);
        assert!(keep_reviewer_document(&root, &slug, 1, &pdf).is_err(), "never overwritten");

        let first = archive(&root, &slug, "20261216").expect("archive");
        let second = archive(&root, &slug, "20261216").expect("archive");
        assert_eq!((first.as_str(), second.as_str()), ("archive_version_tuas_20261216", "archive_version_tuas_20261216_2"));
        let copy = report_dir(&root, &slug).join("archive").join(&first);
        assert!(copy.join(REPORT_DOC).is_file() && copy.join("data/flow.csv").is_file());
        assert_eq!(std::fs::read(copy.join(&kept)).expect("read"), [0u8, 159, 146, 150]);
        assert!(!report_dir(&root, &slug).join("archive").join(&second).join("archive").exists(), "no archive of archives");
        assert_eq!(archives(&root, &slug), vec![first, second]);
    }

    /// #2118: the review folder holds only `review.md`, outside the library.
    #[test]
    fn a_peer_review_folder_holds_only_its_comments() {
        let d = tempfile::tempdir().expect("tempdir");
        create_peer_review(d.path(), "JNE-1234", NOW).expect("create");
        apply_in_folder(d.path(), ReportCommand::AddReviewNote {
            doc: DocKey::File(PEER_REVIEW_DOC.into()), pdf_page: 2, manuscript_page: "4".into(), manuscript_line: "10".into(),
            text: "Define Ri.".into(), now: NOW.into(),
        }).expect("note");
        let r = load_peer_review(d.path()).expect("load");
        assert!(report::numbered_review(&r).contains("1. (page 4, line 10)\nDefine Ri."));
        let names: Vec<String> = std::fs::read_dir(d.path()).expect("dir").flatten()
            .map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| !n.starts_with('.')).collect();
        assert_eq!(names, vec![PEER_REVIEW_DOC.to_string()]);
        let out = d.path().join("out/numbered.txt");
        write_export(&out, &report::numbered_review(&r)).expect("export");
        assert!(out.is_file());
    }

    #[test]
    fn pasted_reviewer_text_splits_at_blank_lines() {
        assert_eq!(split_comments("1. Mesh.\nMore.\n\n\n2. Units.\n"), vec!["1. Mesh.\nMore.", "2. Units."]);
        assert!(split_comments("  \n").is_empty());
    }
}
