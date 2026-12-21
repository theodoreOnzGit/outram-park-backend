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

use crate::entity::EntityFiles as _;
use std::path::{Path, PathBuf};

use kovan_core::command::{Reply, ResearchCommand};
use kovan_core::research::report::{self, Preset, Report, ReportCommand, PEER_REVIEW_DOC, REPORT_DOC};
use kovan_core::workspace::{BinaryChange, ChangeSet, DeleteChange, DocKey, FileChange};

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
    /// The library's BibTeX file could not be parsed.
    Bibliography(PathBuf, String),
}

impl std::fmt::Display for ReportStoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Store(e) => write!(f, "{e}"),
            Self::Io(p, e) => write!(f, "{}: {e}", p.display()),
            Self::Report(e) => write!(f, "{e}"),
            Self::Entity(m) => write!(f, "{m}"),
            Self::Bibliography(p, m) => write!(f, "{}: {m}", p.display()),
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

/// Every report in the library, by title, and by slug between equal titles,
/// so the order is the same on every file system. A folder whose document
/// cannot be read is left out (it is still on disk, untouched).
///
/// ~~By title only~~ CHANGED 2026-12-17: equal titles came back in
/// `read_dir` order, which differs between file systems; full tests run
/// 50031580109 failed `reports_are_created_listed_reopened_and_kept_out_of_the_map`
/// on Linux CI while it passed locally.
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
    out.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()).then_with(|| a.slug.cmp(&b.slug)));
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

/// The report document's text as it is on disk.
///
/// # Errors
///
/// [`ReportStoreError::Io`].
pub fn report_text(root: &KovanRoot, slug: &str) -> Result<String, ReportStoreError> {
    let path = report_dir(root, slug).join(REPORT_DOC);
    match std::fs::read_to_string(&path) {
        Ok(t) => Ok(t),
        Err(e) => Err(ReportStoreError::Io(path, e)),
    }
}

/// Put `text` back as the report document, through the one writer as a
/// `Rewrite` checked against `current`: refused, writing nothing, when the
/// file no longer holds `current` (an edit elsewhere, a git pull).
///
/// # Errors
///
/// [`ReportStoreError::Store`].
pub fn restore(root: &KovanRoot, slug: &str, current: &str, text: &str) -> Result<(), ReportStoreError> {
    let change = FileChange { key: doc_key(slug), base: Some(kovan_core::document::Revision::of(current.as_bytes())), new_text: text.to_string() };
    match research_store::run(root, &ResearchCommand::Rewrite(ChangeSet::of(vec![change]))) {
        Ok(_) => Ok(()),
        Err(e) => Err(ReportStoreError::Store(e)),
    }
}

/// How many steps Undo keeps.
pub const HISTORY_STEPS: usize = 100;

/// Undo and Redo for one report's document: `(before, after)` texts of
/// each change. Only the document is restored; a dataset file or a
/// concept a step wrote stays (the caller clears the history after a step
/// that changed the concept map, which Undo cannot take back).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct History {
    undo: Vec<(String, String)>,
    redo: Vec<(String, String)>,
}

impl History {
    /// Record a change from `before` to `after`; a new change ends Redo.
    pub fn record(&mut self, before: String, after: String) {
        if before == after {
            return;
        }
        self.undo.push((before, after));
        if self.undo.len() > HISTORY_STEPS {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// Forget every step.
    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }

    /// Whether there is a step to undo.
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Whether there is a step to redo.
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Undo the last step of report `slug`. A refused restore (the file
    /// changed elsewhere) clears the history, since its texts no longer
    /// describe the file.
    ///
    /// # Errors
    ///
    /// As [`restore`].
    pub fn undo(&mut self, root: &KovanRoot, slug: &str) -> Result<(), ReportStoreError> {
        let Some((before, after)) = self.undo.pop() else { return Ok(()) };
        match restore(root, slug, &after, &before) {
            Ok(()) => {
                self.redo.push((before, after));
                Ok(())
            }
            Err(e) => {
                self.clear();
                Err(e)
            }
        }
    }

    /// Redo the last undone step; as [`History::undo`].
    ///
    /// # Errors
    ///
    /// As [`restore`].
    pub fn redo(&mut self, root: &KovanRoot, slug: &str) -> Result<(), ReportStoreError> {
        let Some((before, after)) = self.redo.pop() else { return Ok(()) };
        match restore(root, slug, &before, &after) {
            Ok(()) => {
                self.undo.push((before, after));
                Ok(())
            }
            Err(e) => {
                self.clear();
                Err(e)
            }
        }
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

/// A topic folder's path relative to the library root, as a document key
/// (`topics/<path>/kovan.toml`).
fn topic_marker_key(root: &KovanRoot, path: &str) -> DocKey {
    let dir = root.topics_dir().join(path);
    let rel = match dir.strip_prefix(root.path()) {
        Ok(r) => r.to_path_buf(),
        Err(_) => dir.clone(),
    };
    DocKey::File(format!("{}/{ENTITY_MARKER}", rel.to_string_lossy().replace('\\', "/")))
}

/// The topic path a report's concepts sit under: `reports/<slug>`.
pub fn concept_root(slug: &str) -> String {
    format!("{REPORTS_DIR}/{slug}")
}

/// Whether a node of `section` in report `r` belongs on the concept map:
/// it sits in one of the report's storylines (#2109; since #2135 a
/// Scientific Journal's three: introduction, methods, results).
pub fn on_the_map(r: &Report, section: report::Section) -> bool {
    report::Section::storyline_rows(r.preset()).contains(&section)
}

/// Plan the concepts for `ids` (storyline nodes, any order) and the
/// parent topics they need: `(node id, topic path)` pairs and the new
/// `kovan.toml` files. A node's concept sits under its parent node's
/// concept; a main node's under [`concept_root`] for the introduction
/// storyline, as before #2135, and under a topic named for its section
/// (`Methods and methodology`, `Results and discussion`) for the others,
/// reusing that topic once one of its nodes is stored. A folder name
/// already used, on disk or in this plan, gets `-2`, `-3`, ….
fn plan_concepts(root: &KovanRoot, slug: &str, r: &Report, ids: &[String]) -> Result<(Vec<(String, String)>, Vec<(DocKey, String)>), ReportStoreError> {
    let mut files: Vec<(DocKey, String)> = Vec::new();
    let mut taken: Vec<String> = Vec::new();
    let base = concept_root(slug);
    for (path, name) in [(REPORTS_DIR.to_string(), "Reports".to_string()), (base.clone(), r.title().to_string())] {
        if !EntityConfig::is_entity(&root.topics_dir().join(&path)) {
            let segment = path.rsplit('/').next().unwrap_or_default().to_string();
            match EntityConfig::topic(segment, name).to_toml() {
                Ok(t) => files.push((topic_marker_key(root, &path), t)),
                Err(e) => return Err(ReportStoreError::Entity(e)),
            }
        }
    }
    let mut stored: Vec<(String, String)> = Vec::new();
    // Each storyline section's topic: (section, path), found or planned.
    let mut section_topics: Vec<(report::Section, String)> = Vec::new();
    // Document order puts every parent before its children.
    for item in &r.items {
        if !ids.contains(&item.id) || item.fields.concept.is_some() {
            continue;
        }
        let parent_path = match r.parent(&item.id) {
            Some(p) => match (&p.fields.concept, stored.iter().find(|(id, _)| *id == p.id)) {
                (Some(c), _) => c.strip_prefix("collection:").unwrap_or(c).to_string(),
                (None, Some((_, path))) => path.clone(),
                (None, None) => base.clone(),
            },
            None => match section_topic(root, r, &base, item.fields.section.unwrap_or_default(), &mut section_topics, &mut taken, &mut files) {
                Ok(path) => path,
                Err(e) => return Err(e),
            },
        };
        let mut seg = report::slug(&item.heading);
        if seg.is_empty() {
            seg = format!("node-{}", item.id);
        }
        let mut path = format!("{parent_path}/{seg}");
        let mut n = 2;
        while taken.contains(&path) || root.topics_dir().join(&path).exists() {
            path = format!("{parent_path}/{seg}-{n}");
            n += 1;
        }
        let name = if item.heading.trim().is_empty() { seg.clone() } else { item.heading.trim().to_string() };
        match EntityConfig::topic(path.rsplit('/').next().unwrap_or_default(), name).to_toml() {
            Ok(t) => files.push((topic_marker_key(root, &path), t)),
            Err(e) => return Err(ReportStoreError::Entity(e)),
        }
        taken.push(path.clone());
        stored.push((item.id.clone(), path));
    }
    Ok((stored, files))
}

/// The topic a main node of `section` is stored under (see
/// [`plan_concepts`]): `base` for the introduction storyline; otherwise
/// the section's topic, taken from a node of that section already stored,
/// or planned now (its `kovan.toml` added to `files`) at a free folder
/// named for the section.
fn section_topic(
    root: &KovanRoot,
    r: &Report,
    base: &str,
    section: report::Section,
    planned: &mut Vec<(report::Section, String)>,
    taken: &mut Vec<String>,
    files: &mut Vec<(DocKey, String)>,
) -> Result<String, ReportStoreError> {
    if section == report::Section::Narrative {
        return Ok(base.to_string());
    }
    if let Some((_, path)) = planned.iter().find(|(s, _)| *s == section) {
        return Ok(path.clone());
    }
    let existing = r.roots(section).iter().find_map(|n| n.fields.concept.as_deref().map(|c| c.strip_prefix("collection:").unwrap_or(c).to_string()));
    let path = match existing.as_deref().and_then(|c| c.rsplit_once('/')) {
        Some((parent, _)) => parent.to_string(),
        None => {
            let seg = report::slug(section.label());
            let mut path = format!("{base}/{seg}");
            let mut n = 2;
            while taken.contains(&path) || root.topics_dir().join(&path).exists() {
                path = format!("{base}/{seg}-{n}");
                n += 1;
            }
            match EntityConfig::topic(path.rsplit('/').next().unwrap_or_default(), section.label().to_string()).to_toml() {
                Ok(t) => files.push((topic_marker_key(root, &path), t)),
                Err(e) => return Err(ReportStoreError::Entity(e)),
            }
            taken.push(path.clone());
            path
        }
    };
    planned.push((section, path.clone()));
    Ok(path)
}

/// What storing concepts did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stored {
    /// `(node id, concept)` for each node stored, `collection:<path>`.
    pub concepts: Vec<(String, String)>,
    /// Evidence links made into relations on the concept map.
    pub relations: usize,
    /// Evidence links that could not be made into relations, with why.
    pub failed: Vec<String>,
}

/// Store nodes `ids` of report `slug` as central concepts (#2109, #2112):
/// a topic per node under `topics/reports/<slug>/…`, written with the
/// nodes' `[report] concept` in one change set through the one writer;
/// then each stored node's evidence links to papers and artifacts become
/// relations from that evidence to the concept. `whole_map` marks the
/// report saved (Save to Concept Map). A node already stored is skipped.
/// Not undone by kovan: the concept map is then authoritative.
///
/// # Errors
///
/// [`ReportStoreError`] when the report cannot be read or the writer
/// refuses; nothing is written then. A relation that fails is listed in
/// [`Stored::failed`], the concepts staying stored.
pub fn store_concepts(root: &KovanRoot, slug: &str, ids: &[String], whole_map: bool, now: &str) -> Result<Stored, ReportStoreError> {
    let r = match load(root, slug) {
        Ok(r) => r,
        Err(e) => return Err(e),
    };
    let (stored, files) = match plan_concepts(root, slug, &r, ids) {
        Ok(p) => p,
        Err(e) => return Err(e),
    };
    let concepts: Vec<(String, String)> = stored.iter().map(|(id, path)| (id.clone(), crate::graph::collection_node(path))).collect();
    let command = ReportCommand::StoreConcepts { doc: doc_key(slug), stored: concepts.clone(), whole_map, extra: files, now: now.to_string() };
    if let Err(e) = apply(root, command) {
        return Err(e);
    }
    let mut out = Stored { concepts: concepts.clone(), ..Stored::default() };
    for (id, concept) in &concepts {
        let Some(item) = r.get(id) else { continue };
        for (target, kind) in &item.links {
            if target.starts_with("paper:") || target.starts_with("artifact:") {
                match crate::relation::add_connection(root, target, concept, *kind) {
                    Ok(_) => out.relations += 1,
                    Err(e) => out.failed.push(format!("{target}: {e}")),
                }
            }
        }
    }
    Ok(out)
}

/// Save a report's whole storyline to the concept map (#2109): every node
/// [`on_the_map`], since #2135 (maintainer 2026-12-16: "Save results and
/// methods too") a Scientific Journal's methods and results storylines as
/// well as its introduction; see [`store_concepts`].
///
/// # Errors
///
/// As [`store_concepts`].
pub fn save_to_concept_map(root: &KovanRoot, slug: &str, now: &str) -> Result<Stored, ReportStoreError> {
    let r = match load(root, slug) {
        Ok(r) => r,
        Err(e) => return Err(e),
    };
    let ids: Vec<String> = r
        .items
        .iter()
        .filter(|i| i.fields.role == report::Role::Node && on_the_map(&r, i.fields.section.unwrap_or_default()))
        .map(|i| i.id.clone())
        .collect();
    store_concepts(root, slug, &ids, true, now)
}

/// After a stored node's heading changes, give its concept the same
/// display name (#2109: the map and the report stay in step). A node with
/// no concept is left alone.
///
/// # Errors
///
/// [`ReportStoreError::Entity`] when the concept's `kovan.toml` cannot be
/// read or written.
pub fn rename_stored_concept(root: &KovanRoot, concept: &str, name: &str) -> Result<(), ReportStoreError> {
    let Some(path) = concept.strip_prefix("collection:") else {
        return Ok(());
    };
    let dir = root.topics_dir().join(path);
    let marker = dir.join(ENTITY_MARKER);
    let old = match std::fs::read(&marker) {
        Ok(b) => b,
        Err(e) => return Err(ReportStoreError::Io(marker, e)),
    };
    let mut config = match EntityConfig::load(&dir) {
        Ok(c) => c,
        Err(e) => return Err(ReportStoreError::Entity(e.to_string())),
    };
    config.name = Some(name.trim().to_string());
    let text = match config.to_toml() {
        Ok(t) => t,
        Err(e) => return Err(ReportStoreError::Entity(e)),
    };
    // Through the one writer, checked against the file as read.
    let change = FileChange { key: topic_marker_key(root, path), base: Some(kovan_core::document::Revision::of(&old)), new_text: text };
    match research_store::run(root, &ResearchCommand::Rewrite(ChangeSet::of(vec![change]))) {
        Ok(_) => Ok(()),
        Err(e) => Err(ReportStoreError::Store(e)),
    }
}

/// Every file under `dir`, relative to `base`, skipping `skip` (a folder
/// name at any depth).
pub(crate) fn files_under(dir: &Path, base: &Path, skip: &str, out: &mut Vec<PathBuf>) {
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

/// The text of a reviewer's document, read locally (#2117 §9.1): its body
/// text, and for a DOCX its Word comments as `(author, text)`. Nothing is
/// classified or sent anywhere; the researcher checks the split.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReviewerText {
    /// The body text, paragraphs separated by blank lines.
    pub body: String,
    /// Word comments, in document order.
    pub comments: Vec<(String, String)>,
}

/// Read `path` as a reviewer document: DOCX (`docx-rs`), PDF
/// (`kovan_literature::extract_pdf_text`, local) or plain text.
///
/// # Errors
///
/// [`ReportStoreError::Io`] when the file cannot be read or parsed.
pub fn reviewer_text(path: &Path) -> Result<ReviewerText, ReportStoreError> {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let bad = |m: String| ReportStoreError::Io(path.to_path_buf(), std::io::Error::new(std::io::ErrorKind::InvalidData, m));
    match ext.as_str() {
        "docx" => {
            let bytes = match std::fs::read(path) {
                Ok(b) => b,
                Err(e) => return Err(ReportStoreError::Io(path.to_path_buf(), e)),
            };
            match docx_rs::read_docx(&bytes) {
                Ok(doc) => Ok(docx_text(&doc)),
                Err(e) => Err(bad(e.to_string())),
            }
        }
        "pdf" => match kovan_literature::extract_pdf_text(path) {
            Ok(text) => Ok(ReviewerText { body: tidy_pdf_text(&text), comments: Vec::new() }),
            Err(e) => Err(bad(e.to_string())),
        },
        _ => match std::fs::read_to_string(path) {
            Ok(body) => Ok(ReviewerText { body, comments: Vec::new() }),
            Err(e) => Err(ReportStoreError::Io(path.to_path_buf(), e)),
        },
    }
}

/// Body paragraphs and comments of a parsed DOCX.
fn docx_text(doc: &docx_rs::Docx) -> ReviewerText {
    let mut paragraphs = Vec::new();
    for child in &doc.document.children {
        if let docx_rs::DocumentChild::Paragraph(p) = child {
            let t = p.raw_text();
            if !t.trim().is_empty() {
                paragraphs.push(t.trim().to_string());
            }
        }
    }
    let mut comments = Vec::new();
    for c in doc.comments.inner() {
        let mut text = Vec::new();
        for child in &c.children {
            if let docx_rs::CommentChild::Paragraph(p) = child {
                let t = p.raw_text();
                if !t.trim().is_empty() {
                    text.push(t.trim().to_string());
                }
            }
        }
        if !text.is_empty() {
            comments.push((c.author.clone(), text.join("\n")));
        }
    }
    ReviewerText { body: paragraphs.join("\n\n"), comments }
}

/// PDF text as paragraphs: runs of three or more newlines become one blank
/// line, so [`split_comments`] splits at the paragraph gaps the extractor
/// leaves. The words are unchanged.
fn tidy_pdf_text(text: &str) -> String {
    let mut out = String::new();
    let mut blank = 0;
    for line in text.lines() {
        if line.trim().is_empty() {
            blank += 1;
            continue;
        }
        if !out.is_empty() {
            out.push_str(if blank > 0 { "\n\n" } else { "\n" });
        }
        blank = 0;
        out.push_str(line.trim_end());
    }
    out
}

/// The kinds of result Dump Results imports (#2136).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResultKind {
    /// A CSV, previewed as a graph or a table.
    Csv,
    /// A PNG image, shown as it is.
    Png,
}

impl ResultKind {
    /// The kind of `path`, from its extension (any letter case).
    pub fn of(path: &Path) -> Option<ResultKind> {
        match path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).as_deref() {
            Some("csv") => Some(ResultKind::Csv),
            Some("png") => Some(ResultKind::Png),
            _ => None,
        }
    }
}

/// What importing a result file into a report does (#2136).
#[derive(Debug, Clone, PartialEq)]
pub enum ResultImport {
    /// The report already holds these exact bytes as dataset `id`: select
    /// it, add nothing (the PDF ingest's duplicate check, kept to the
    /// report).
    Existing(String),
    /// Run this command to add it.
    Add(ReportCommand),
}

/// Plan importing result file `path` (a CSV or a PNG) into report `slug`
/// as a report artifact (#2136, maintainer 2026-12-16: "It should be a
/// report artifact"; "Both csv and PNG"): copied unchanged to the report's
/// `data/` under a free name from the file's own, with a dataset item
/// named after the file. The caller runs the command (so it can be
/// undone); nothing is written here.
///
/// # Errors
///
/// [`ReportStoreError::Io`] when the file cannot be read, is neither a
/// `.csv` nor a `.png`, is a CSV that is not UTF-8 text, or a PNG without
/// the PNG signature; [`ReportStoreError::Report`] when the report cannot
/// be read.
pub fn plan_result_import(root: &KovanRoot, slug: &str, path: &Path, now: &str) -> Result<ResultImport, ReportStoreError> {
    let refuse = |why: &str| ReportStoreError::Io(path.to_path_buf(), std::io::Error::new(std::io::ErrorKind::InvalidData, why.to_string()));
    let Some(kind) = ResultKind::of(path) else {
        return Err(refuse("not a CSV or PNG file"));
    };
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => return Err(ReportStoreError::Io(path.to_path_buf(), e)),
    };
    let r = match load(root, slug) {
        Ok(r) => r,
        Err(e) => return Err(e),
    };
    let dir = report_dir(root, slug);
    for d in r.of_role(report::Role::Dataset) {
        let Some(file) = d.fields.file.as_deref() else { continue };
        let held = dir.join(file);
        let same_size = std::fs::metadata(&held).map(|m| m.len() == bytes.len() as u64).unwrap_or(false);
        if same_size && std::fs::read(&held).map(|b| b == bytes).unwrap_or(false) {
            return Ok(ResultImport::Existing(d.id.clone()));
        }
    }
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "data".into());
    let mut base = report::slug(&stem);
    if base.is_empty() {
        base = "data".into();
    }
    let ext = match kind {
        ResultKind::Csv => "csv",
        ResultKind::Png => "png",
    };
    let mut file = format!("{base}.{ext}");
    let mut n = 2;
    while dir.join("data").join(&file).exists() {
        file = format!("{base}-{n}.{ext}");
        n += 1;
    }
    let doc = doc_key(slug);
    let now = now.to_string();
    match kind {
        ResultKind::Csv => match String::from_utf8(bytes) {
            Ok(csv) => Ok(ResultImport::Add(ReportCommand::AddDataset { doc, name: stem, file, csv, now })),
            Err(_) => Err(refuse("a CSV must be UTF-8 text")),
        },
        ResultKind::Png if bytes.starts_with(b"\x89PNG\r\n\x1a\n") => {
            Ok(ResultImport::Add(ReportCommand::AddImage { doc, name: stem, file, bytes, now }))
        }
        ResultKind::Png => Err(refuse("not a PNG image")),
    }
}

/// Plan a written equation named `name` in report `slug` (maintainer,
/// 2026-12-21, Dump Results' "Write equation"): a dataset whose file is
/// `data/<name>.tex`, the name made a slug with `-2`, `-3`, … when taken,
/// written as a standalone LaTeX document around `body`
/// (`report::equation_tex`). The caller runs the command; nothing is
/// written here.
pub fn plan_new_equation(root: &KovanRoot, slug: &str, name: &str, body: &str, now: &str) -> ReportCommand {
    let name = if name.trim().is_empty() { "Equation" } else { name.trim() };
    let mut base = report::slug(name);
    if base.is_empty() {
        base = "equation".into();
    }
    let data = report_dir(root, slug).join("data");
    let mut file = format!("{base}.tex");
    let mut n = 2;
    while data.join(&file).exists() {
        file = format!("{base}-{n}.tex");
        n += 1;
    }
    ReportCommand::AddEquation { doc: doc_key(slug), name: name.to_string(), file, body: body.to_string(), now: now.to_string() }
}

/// The body of a written equation's `.tex` file (`file` relative to report
/// `slug`): what the editor shows (`report::equation_body`).
///
/// # Errors
///
/// [`ReportStoreError::Io`].
pub fn read_equation_body(root: &KovanRoot, slug: &str, file: &str) -> Result<String, ReportStoreError> {
    match read_dataset(root, slug, file) {
        Ok(t) => Ok(report::equation_body(&t)),
        Err(e) => Err(e),
    }
}

/// Delete dataset `id` from report `slug`, **with its file** in the
/// report's `data/` folder (maintainer, 2026-12-17: "Delete should remove
/// the file on disk"): the item and every link to it go
/// ([`ReportCommand::Delete`]), and the file is removed in the same
/// change set through the one writer (a [`DeleteChange`], journalled and
/// all or nothing, as a ZIP re-import's deletions are). The file stays
/// when another dataset still names it, and one already gone is left gone.
/// Undo cannot bring the file back, so the caller clears its history.
///
/// # Errors
///
/// [`ReportStoreError::Report`] when `id` is not a dataset of the report,
/// [`ReportStoreError::Io`] when the report or file cannot be read, and
/// [`ReportStoreError::Store`] when the writer refuses (the report or the
/// file changed since it was read).
pub fn delete_dataset(root: &KovanRoot, slug: &str, id: &str) -> Result<(), ReportStoreError> {
    let current = match report_text(root, slug) {
        Ok(t) => t,
        Err(e) => return Err(e),
    };
    let r = match report::read(&current) {
        Ok(r) => r,
        Err(e) => return Err(ReportStoreError::Report(e)),
    };
    let file = match r.get(id) {
        Some(item) if item.fields.role == report::Role::Dataset => item.fields.file.clone(),
        _ => return Err(ReportStoreError::Report(report::ReportError::NoItem(id.to_string()))),
    };
    let planned = match report::plan(Some(&current), &ReportCommand::Delete { doc: doc_key(slug), id: id.to_string() }) {
        Ok(p) => p,
        Err(e) => return Err(ReportStoreError::Report(e)),
    };
    let mut set = ChangeSet::of(vec![FileChange {
        key: doc_key(slug),
        base: Some(kovan_core::document::Revision::of(current.as_bytes())),
        new_text: planned.text,
    }]);
    if let Some(file) = file {
        let shared = r.of_role(report::Role::Dataset).iter().any(|d| d.id != id && d.fields.file.as_deref() == Some(file.as_str()));
        let path = report_dir(root, slug).join(&file);
        if !shared {
            match std::fs::read(&path) {
                Ok(bytes) => set.deletions.push(DeleteChange {
                    path: format!("{REPORTS_DIR}/{slug}/{file}"),
                    base: kovan_core::document::Revision::of(&bytes),
                }),
                // Already gone: nothing to delete.
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(ReportStoreError::Io(path, e)),
            }
        }
    }
    match research_store::run(root, &ResearchCommand::Rewrite(set)) {
        Ok(_) => Ok(()),
        Err(e) => Err(ReportStoreError::Store(e)),
    }
}

/// Delete report `slug` with **every file in its folder** (maintainer,
/// 2026-12-17: "Each report in Craft Report → Home → Existing Reports
/// should have its own Delete button"): `report.md`, its marker, its
/// `data/` results, reviewer documents and `archive/` copies, as one
/// change set of [`DeleteChange`]s through the one writer (journalled and
/// all or nothing); then the folders left empty are removed. Concepts
/// saved from it to the concept map are library records outside the
/// folder and stay. A committed copy stays in the library's Git history.
///
/// Refuses a slug that is not one folder name, and a folder that does not
/// hold a readable report, so it can only delete a listed report.
///
/// # Errors
///
/// [`ReportStoreError::Io`] (a bad slug, no such report, an unreadable
/// file), [`ReportStoreError::Report`] (not a report) or
/// [`ReportStoreError::Store`] (the writer refused; nothing was deleted).
pub fn delete_report(root: &KovanRoot, slug: &str) -> Result<usize, ReportStoreError> {
    let dir = report_dir(root, slug);
    let one_name = !slug.is_empty() && slug != "." && slug != ".." && !slug.contains(['/', '\\']);
    if !one_name {
        return Err(ReportStoreError::Io(dir, std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a report folder name")));
    }
    match load(root, slug) {
        Ok(_) => {}
        Err(e) => return Err(e),
    }
    let mut files = Vec::new();
    files_under(&dir, &dir, "", &mut files);
    let mut set = ChangeSet::of(Vec::new());
    for rel in &files {
        let path = dir.join(rel);
        match std::fs::read(&path) {
            Ok(bytes) => set.deletions.push(DeleteChange {
                path: format!("{REPORTS_DIR}/{slug}/{}", rel.to_string_lossy().replace('\\', "/")),
                base: kovan_core::document::Revision::of(&bytes),
            }),
            Err(e) => return Err(ReportStoreError::Io(path, e)),
        }
    }
    match research_store::run(root, &ResearchCommand::Rewrite(set)) {
        Ok(_) => {}
        Err(e) => return Err(ReportStoreError::Store(e)),
    }
    remove_empty_dirs(&dir);
    Ok(files.len())
}

/// Remove `dir` and the folders under it that hold no file, deepest
/// first; a folder with anything left in it stays. Only empty folders go
/// (`remove_dir` refuses any other), so no data can be lost here.
pub(crate) fn remove_empty_dirs(dir: &Path) {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            if e.path().is_dir() {
                remove_empty_dirs(&e.path());
            }
        }
    }
    match std::fs::remove_dir(dir) {
        Ok(()) => {}
        // Not empty, or already gone: leave it.
        Err(_) => {}
    }
}

/// Read a dataset's raw bytes (a PNG result, #2136), relative to its report.
///
/// # Errors
///
/// [`ReportStoreError::Io`].
pub fn read_dataset_bytes(root: &KovanRoot, slug: &str, file: &str) -> Result<Vec<u8>, ReportStoreError> {
    let path = report_dir(root, slug).join(file);
    match std::fs::read(&path) {
        Ok(b) => Ok(b),
        Err(e) => Err(ReportStoreError::Io(path, e)),
    }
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

/// A report's bibliography, built by [`bibliography`] (GitHub #2132).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bibliography {
    /// The BibTeX of every cited reference the library holds, in the order
    /// the report first cites it, each once. Fields as the library has them.
    pub bibtex: String,
    /// How many distinct references the report cites.
    pub cited: usize,
    /// The cited keys the library's BibTeX file has no entry for, in the
    /// order first cited.
    pub unresolved: Vec<String>,
}

/// The citekey a report link target cites: `paper:<key>` or
/// `artifact:<key>#<id>`. Any other target cites nothing.
pub fn cited_key(target: &str) -> Option<&str> {
    if let Some(key) = target.strip_prefix("paper:") {
        return if key.is_empty() { None } else { Some(key) };
    }
    match target.strip_prefix("artifact:").and_then(|rest| rest.split_once('#')) {
        Some((key, _)) if !key.is_empty() => Some(key),
        Some(_) | None => None,
    }
}

/// Every name a cited key may be filed under in the library: the key, and
/// for a standard-corpus document its citekey, corpus id and aliases
/// (`corpus_citekeys`). The first is the one the reference is counted by.
fn names_for(key: &str) -> Vec<String> {
    let corpus = crate::corpus_citekeys::resolve(key).and_then(|l| crate::corpus_citekeys::names_of(l.id));
    match corpus {
        Some(c) => {
            let mut names = vec![c.citekey.to_string(), c.id.to_string()];
            names.extend(c.aliases.iter().map(|a| a.to_string()));
            if !names.iter().any(|n| n == key) {
                names.push(key.to_string());
            }
            names
        }
        None => vec![key.to_string()],
    }
}

/// The bibliography of `report`: every reference its nodes, comments and
/// evidence cite, looked up in the library's BibTeX file
/// ([`KovanRoot::bibliography_path`]), each once (a standard-corpus
/// document cited by its corpus id and by its citekey is one reference),
/// in the order first cited. Read-only: nothing is written.
///
/// # Errors
///
/// [`ReportStoreError::Io`] when the BibTeX file exists but cannot be
/// read, [`ReportStoreError::Bibliography`] when it cannot be parsed. A
/// library with no BibTeX file leaves every reference unresolved.
pub fn bibliography(root: &KovanRoot, report: &Report) -> Result<Bibliography, ReportStoreError> {
    let path = root.bibliography_path();
    let entries = match std::fs::read_to_string(&path) {
        Ok(text) => match kovan_literature::parse_bib_entries(&text) {
            Ok(e) => e,
            Err(e) => return Err(ReportStoreError::Bibliography(path, e.to_string())),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(ReportStoreError::Io(path, e)),
    };
    let mut seen: Vec<String> = Vec::new();
    let mut found = Vec::new();
    let mut unresolved = Vec::new();
    for item in std::iter::once(&report.header).chain(report.items.iter()) {
        for (target, _) in &item.links {
            let Some(key) = cited_key(target) else { continue };
            let names = names_for(key);
            if seen.iter().any(|s| names.contains(s)) {
                continue;
            }
            seen.push(names[0].clone());
            match names.iter().find_map(|n| entries.iter().find(|e| &e.cite_key == n)) {
                Some(entry) => found.push(entry.clone()),
                None => unresolved.push(key.to_string()),
            }
        }
    }
    Ok(Bibliography { bibtex: kovan_literature::render_entries(&found), cited: seen.len(), unresolved })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::root::RootConfig;
    use kovan_core::research::report::{Role, Section};
    use kovan_core::artifact::relation::RelationKind;

    const NOW: &str = "2026-12-16T00:00:00Z";

    fn root() -> (tempfile::TempDir, KovanRoot) {
        let d = tempfile::tempdir().expect("tempdir");
        let r = match KovanRoot::create(d.path(), RootConfig::new("t", "T"), false) {
            Ok(r) => r,
            Err(e) => panic!("{e:?}"),
        };
        (d, r)
    }

    /// The bibliography lists each cited reference once, in the order first
    /// cited, with the library's fields; a corpus document cited by two of
    /// its names is one reference; a key the library lacks is reported;
    /// nothing is written (GitHub #2132).
    #[test]
    fn a_report_bibliography_lists_each_cited_reference_once_and_reports_the_missing() {
        let (_d, root) = root();
        let slug = create(&root, "Refs", Preset::ScientificJournal, NOW).expect("create");
        let add = |heading: &str| {
            match apply(&root, ReportCommand::AddNode { doc: doc_key(&slug), parent: None, section: Section::Narrative, heading: heading.into(), body: String::new(), stance: None, now: NOW.into() }) {
                Ok(Some(id)) => id,
                other => panic!("{other:?}"),
            }
        };
        let link = |from: &str, target: &str| {
            match apply(&root, ReportCommand::Link { doc: doc_key(&slug), from: from.into(), target: target.into(), kind: RelationKind::Supports, now: NOW.into() }) {
                Ok(_) => {}
                Err(e) => panic!("{e}"),
            }
        };
        let a = add("First claim");
        let b = add("Second claim");
        link(&a, "paper:wang2018");
        link(&a, "artifact:la-ur-17-20093#fig-1");
        link(&b, "artifact:wang2018#fig-2");
        link(&b, "paper:macfarlane2019njoy");
        link(&b, "paper:nobody2020");
        link(&b, "#not-a-paper");
        let bib = "@article{wang2018,\n  title = {Pebble {Bed} Flow},\n  author = {Wang, A.},\n  year = {2018},\n}\n\n@techreport{la-ur-17-20093,\n  title = {The NJOY Nuclear Data Processing System},\n}\n\n@misc{unused2000,\n  title = {Not cited},\n}\n";
        std::fs::write(root.bibliography_path(), bib).expect("bib");
        let before = report_text(&root, &slug).expect("text");
        let out = match bibliography(&root, &load(&root, &slug).expect("load")) {
            Ok(o) => o,
            Err(e) => panic!("{e}"),
        };
        assert_eq!(out.cited, 3, "wang2018, the NJOY manual (two names) and nobody2020");
        assert_eq!(out.unresolved, vec!["nobody2020".to_string()]);
        let wang = out.bibtex.find("@article{wang2018").expect("wang2018 listed");
        let njoy = out.bibtex.find("@techreport{la-ur-17-20093").expect("NJOY listed");
        assert!(wang < njoy, "order of first citation:\n{}", out.bibtex);
        assert_eq!(out.bibtex.matches("@").count(), 2, "each once, nothing uncited:\n{}", out.bibtex);
        assert!(out.bibtex.contains("Pebble {Bed} Flow") && out.bibtex.contains("Wang, A."), "fields kept:\n{}", out.bibtex);
        assert_eq!(report_text(&root, &slug).expect("text"), before, "read-only");
        assert_eq!(std::fs::read_to_string(root.bibliography_path()).expect("bib"), bib, "read-only");
        std::fs::remove_file(root.bibliography_path()).expect("rm");
        let none = bibliography(&root, &load(&root, &slug).expect("load")).expect("no file is not an error");
        assert_eq!((none.bibtex.as_str(), none.unresolved.len()), ("", 3));
        assert_eq!(cited_key("artifact:k#x"), Some("k"));
        assert_eq!(cited_key("artifact:#x"), None);
        assert_eq!(cited_key("paper:"), None);
    }

    /// Undo and Redo restore the document through the one writer; a new
    /// change ends Redo; an edit made elsewhere is never overwritten.
    #[test]
    fn undo_and_redo_restore_the_document_and_refuse_a_stale_file() {
        let (_d, root) = root();
        let slug = create(&root, "Loop", Preset::ScientificJournal, NOW).expect("create");
        let mut h = History::default();
        let step = |h: &mut History, heading: &str| {
            let before = report_text(&root, &slug).expect("text");
            apply(&root, ReportCommand::AddNode { doc: doc_key(&slug), parent: None, section: Section::Narrative, heading: heading.into(), body: String::new(), stance: None, now: NOW.into() }).expect("add");
            h.record(before, report_text(&root, &slug).expect("text"));
        };
        let empty = report_text(&root, &slug).expect("text");
        step(&mut h, "One");
        let one = report_text(&root, &slug).expect("text");
        step(&mut h, "Two");
        h.undo(&root, &slug).expect("undo");
        assert_eq!(report_text(&root, &slug).expect("text"), one);
        h.undo(&root, &slug).expect("undo");
        assert_eq!(report_text(&root, &slug).expect("text"), empty);
        assert!(!h.can_undo() && h.can_redo());
        h.redo(&root, &slug).expect("redo");
        assert_eq!(report_text(&root, &slug).expect("text"), one);
        step(&mut h, "Three");
        assert!(!h.can_redo(), "a new change ends Redo");
        // An edit made elsewhere is kept: Undo is refused and forgets.
        let path = report_dir(&root, &slug).join(REPORT_DOC);
        let mut outside = report_text(&root, &slug).expect("text");
        outside.push_str("\nedited elsewhere\n");
        std::fs::write(&path, &outside).expect("write");
        assert!(h.undo(&root, &slug).is_err());
        assert_eq!(report_text(&root, &slug).expect("text"), outside);
        assert!(!h.can_undo() && !h.can_redo());
    }

    /// #2109: Save to Concept Map stores every Narrative node as a topic
    /// under `topics/reports/<slug>/`, children under their parent, and
    /// makes evidence links to papers into relations on the map; a second
    /// save stores nothing twice; a heading rename reaches the concept.
    #[test]
    fn saving_to_the_concept_map_makes_topics_and_relations() {
        let (_d, root) = root();
        crate::entity::EntityConfig::paper(crate::entity::CiteKey::parse("src").expect("key"), crate::entity::Access::Open)
            .save_paper(&root.paper_dir("src"))
            .expect("paper");
        let slug = create(&root, "TUAS validation", Preset::ScientificJournal, NOW).expect("create");
        let doc = doc_key(&slug);
        apply(&root, ReportCommand::Scaffold { doc: doc.clone(), section: Section::Narrative, now: NOW.into() }).expect("scaffold");
        let r = load(&root, &slug).expect("load");
        let first = r.roots(Section::Narrative)[0].id.clone();
        let child = apply(&root, ReportCommand::AddNode { doc: doc.clone(), parent: Some(first.clone()), section: Section::Narrative, heading: "Loop data".into(), body: String::new(), stance: None, now: NOW.into() })
            .expect("child")
            .expect("id");
        apply(&root, ReportCommand::Link { doc: doc.clone(), from: child.clone(), target: "paper:src".into(), kind: RelationKind::Supports, now: NOW.into() }).expect("link");
        apply(&root, ReportCommand::Link { doc: doc.clone(), from: child.clone(), target: format!("#{first}"), kind: RelationKind::RelatedTo, now: NOW.into() }).expect("link");
        let stored = save_to_concept_map(&root, &slug, NOW).expect("save");
        assert_eq!(stored.concepts.len(), 6, "five scaffold roots and the child");
        assert_eq!((stored.relations, stored.failed.len()), (1, 0), "the paper link only; a local link stays in the report");
        let r = load(&root, &slug).expect("load");
        assert_eq!(r.header.fields.saved, Some(true));
        let parent = r.get(&first).and_then(|i| i.fields.concept.clone()).expect("stored");
        let kid = r.get(&child).and_then(|i| i.fields.concept.clone()).expect("stored");
        assert!(parent.starts_with("collection:reports/tuas-validation/"));
        assert_eq!(kid, format!("{parent}/loop-data"));
        let index = crate::index::KnowledgeIndex::rebuild(&root);
        let paths: Vec<&str> = index.collections.iter().map(|c| c.path.as_str()).collect();
        assert!(paths.contains(&"reports/tuas-validation"), "{paths:?}");
        assert!(paths.contains(&kid.trim_start_matches("collection:")), "{paths:?}");
        let again = save_to_concept_map(&root, &slug, NOW).expect("again");
        assert!(again.concepts.is_empty(), "nothing is stored twice");
        rename_stored_concept(&root, &kid, "Loop measurements").expect("rename");
        let entity = EntityConfig::load(&root.topics_dir().join(kid.trim_start_matches("collection:"))).expect("entity");
        assert_eq!(entity.name.as_deref(), Some("Loop measurements"));
    }

    /// #2135 (maintainer 2026-12-16: "Save results and methods too"): a
    /// Scientific Journal's methods and results storylines are stored with
    /// its introduction, each under a topic named for its section, the
    /// introduction where it always was; a node added later joins its
    /// section's topic; framing sections stay off the map.
    #[test]
    fn saving_a_journal_stores_all_three_storylines() {
        let (_d, root) = root();
        let slug = create(&root, "TUAS validation", Preset::ScientificJournal, NOW).expect("create");
        let doc = doc_key(&slug);
        for section in [Section::Narrative, Section::ResultsDiscussion, Section::Methods, Section::Introduction] {
            apply(&root, ReportCommand::Scaffold { doc: doc.clone(), section, now: NOW.into() }).expect("scaffold");
        }
        let r = load(&root, &slug).expect("load");
        let counts = [Section::Narrative, Section::ResultsDiscussion, Section::Methods].map(|s| r.roots(s).len());
        assert_eq!(counts, [5, 5, 4]);
        assert!(!r.roots(Section::Introduction).is_empty(), "the framing outline exists, to be left off the map");
        let stored = save_to_concept_map(&root, &slug, NOW).expect("save");
        assert_eq!(stored.concepts.len(), 14, "the three storylines, and nothing from the framing outline");
        let r = load(&root, &slug).expect("load");
        let concept = |s: Section, i: usize| r.roots(s)[i].fields.concept.clone().expect("stored");
        let base = "collection:reports/tuas-validation";
        assert_eq!(concept(Section::Narrative, 0).matches('/').count(), base.matches('/').count() + 1, "the introduction stays directly under the report");
        for (s, folder) in [(Section::ResultsDiscussion, "results-and-discussion"), (Section::Methods, "methods-and-methodology")] {
            for i in 0..r.roots(s).len() {
                let c = concept(s, i);
                assert!(c.starts_with(&format!("{base}/{folder}/")), "{c}");
            }
            let topic = EntityConfig::load(&root.topics_dir().join(format!("reports/tuas-validation/{folder}"))).expect("section topic");
            assert_eq!(topic.name.as_deref(), Some(s.label()));
        }
        assert!(r.roots(Section::Introduction).iter().all(|n| n.fields.concept.is_none()));
        // A results node added afterwards joins the results topic.
        let late = apply(&root, ReportCommand::AddNode { doc: doc.clone(), parent: None, section: Section::ResultsDiscussion, heading: "Late finding".into(), body: String::new(), stance: None, now: NOW.into() })
            .expect("add")
            .expect("id");
        let again = store_concepts(&root, &slug, &[late.clone()], false, NOW).expect("store");
        assert_eq!(again.concepts, vec![(late, format!("{base}/results-and-discussion/late-finding"))]);
    }

    /// Reports of the same title list in slug order whatever order the file
    /// system returns their folders, so the Home list does not reshuffle.
    #[test]
    fn reports_of_the_same_title_list_in_slug_order() {
        let (_d, root) = root();
        for preset in [Preset::BusinessManagement, Preset::ScientificJournal, Preset::BusinessManagement] {
            match create(&root, "Same", preset, NOW) {
                Ok(_) => {}
                Err(e) => panic!("{e}"),
            }
        }
        match create(&root, "another", Preset::ScientificJournal, NOW) {
            Ok(_) => {}
            Err(e) => panic!("{e}"),
        }
        let slugs: Vec<String> = list(&root).into_iter().map(|e| e.slug).collect();
        assert_eq!(slugs, ["another", "same", "same-2", "same-3"]);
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

    /// 2026-12-17 (maintainer: "Delete should remove the file on disk"):
    /// deleting a dataset removes its item, every link to it and its file
    /// in `data/`, in one write; the other dataset and its file stay; a
    /// second delete, or a delete of an item that is not a dataset, is
    /// refused with nothing changed.
    ///
    /// Result (2026-12-17): passes.
    #[test]
    fn deleting_a_dataset_removes_its_file() {
        let (d, root) = root();
        let slug = create(&root, "TUAS", Preset::ScientificJournal, NOW).expect("create");
        let import = |name: &str, bytes: &[u8]| {
            let p = d.path().join(name);
            std::fs::write(&p, bytes).expect("write");
            match plan_result_import(&root, &slug, &p, NOW).expect("plan") {
                ResultImport::Add(c) => apply(&root, c).expect("apply").expect("id"),
                ResultImport::Existing(id) => panic!("unexpected duplicate {id}"),
            }
        };
        let flow = import("flow.csv", b"t,m\n0,1\n");
        let temp = import("temp.csv", b"t,T\n0,300\n");
        let r = load(&root, &slug).expect("load");
        let file = |id: &str| report_dir(&root, &slug).join(r.get(id).and_then(|i| i.fields.file.clone()).expect("file"));
        let (flow_file, temp_file) = (file(&flow), file(&temp));
        assert!(flow_file.is_file() && temp_file.is_file());
        // A claim linked to the dataset loses the link.
        let node = apply(&root, ReportCommand::AddNode { doc: doc_key(&slug), parent: None, section: Section::Narrative, heading: "Flow reverses".into(), body: String::new(), stance: None, now: NOW.into() })
            .expect("add")
            .expect("node id");
        apply(&root, ReportCommand::Link { doc: doc_key(&slug), from: node.clone(), target: format!("#{flow}"), kind: kovan_core::artifact::relation::RelationKind::Validates, now: NOW.into() })
            .expect("link");

        delete_dataset(&root, &slug, &flow).expect("delete");
        let after = load(&root, &slug).expect("reload");
        assert!(after.get(&flow).is_none(), "the dataset is gone");
        assert!(after.get(&node).expect("node").links.is_empty(), "its link is gone");
        assert!(!flow_file.exists(), "its file is gone");
        assert!(after.get(&temp).is_some() && temp_file.is_file(), "the other dataset stays");

        let text = report_text(&root, &slug).expect("text");
        assert!(matches!(delete_dataset(&root, &slug, &flow), Err(ReportStoreError::Report(_))));
        assert!(matches!(delete_dataset(&root, &slug, &node), Err(ReportStoreError::Report(_))), "not a dataset");
        assert_eq!(report_text(&root, &slug).expect("text"), text, "a refusal changes nothing");
        assert!(temp_file.is_file());
    }

    /// Maintainer, 2026-12-17: a report is deleted with every file in its
    /// folder (data, reviewer documents, archives), the folder goes, other
    /// reports and the concept map are untouched, and the name is free for
    /// a new report; a bad slug or a missing report deletes nothing.
    #[test]
    fn deleting_a_report_removes_its_folder_and_nothing_else() {
        let (d, root) = root();
        let keep = create(&root, "Keep me", Preset::ScientificJournal, NOW).expect("create");
        let slug = create(&root, "TUAS", Preset::ScientificJournal, NOW).expect("create");
        let csv = d.path().join("flow.csv");
        std::fs::write(&csv, "t,m\n0,1\n").expect("csv");
        match plan_result_import(&root, &slug, &csv, NOW).expect("plan") {
            ResultImport::Add(c) => {
                apply(&root, c).expect("apply");
            }
            ResultImport::Existing(_) => panic!("new"),
        }
        archive(&root, &slug, "20261217").expect("archive");
        let concepts = save_to_concept_map(&root, &slug, NOW).expect("map");
        let map = std::fs::read_to_string(root.mindmap_markdown()).unwrap_or_default();
        let keep_text = report_text(&root, &keep).expect("text");
        let dir = report_dir(&root, &slug);
        assert!(dir.join("data/flow.csv").is_file() && dir.join("archive").is_dir());

        for bad in ["", "..", "../x", "nope"] {
            assert!(delete_report(&root, bad).is_err(), "{bad:?}");
        }
        assert!(dir.join("data/flow.csv").is_file(), "a refusal deletes nothing");

        let n = delete_report(&root, &slug).expect("delete");
        assert!(n >= 4, "report, marker, data and the archive's copies: {n}");
        assert!(!dir.exists(), "the folder is gone");
        assert!(list(&root).iter().all(|e| e.slug != slug));
        assert_eq!(report_text(&root, &keep).expect("text"), keep_text, "another report is untouched");
        assert_eq!(std::fs::read_to_string(root.mindmap_markdown()).unwrap_or_default(), map, "the concept map is untouched");
        let _ = concepts;
        assert_eq!(create(&root, "TUAS", Preset::ScientificJournal, NOW).expect("create"), slug, "the name is free again");
    }

    /// 2026-12-21: a written equation is saved as a standalone `.tex` in
    /// `data/` under a free name; editing it rewrites that file through the
    /// one writer, leaving every other file alone.
    #[test]
    fn a_written_equation_is_saved_and_edited_as_a_tex_dataset() {
        let (_d, root) = root();
        let slug = create(&root, "TUAS", Preset::ScientificJournal, NOW).expect("create");
        let id = apply(&root, plan_new_equation(&root, &slug, "Energy balance", "$$a=b$$", NOW)).expect("apply").expect("id");
        let again = apply(&root, plan_new_equation(&root, &slug, "Energy balance", "$x$", NOW)).expect("apply").expect("id");
        let r = load(&root, &slug).expect("load");
        let file = |id: &str| r.get(id).and_then(|i| i.fields.file.clone()).expect("file");
        assert_eq!(file(&id), "data/energy-balance.tex");
        assert_eq!(file(&again), "data/energy-balance-2.tex", "a taken name gets -2");
        let text = read_dataset(&root, &slug, &file(&id)).expect("tex");
        assert!(text.contains("\\documentclass") && text.contains("$$a=b$$"), "{text}");
        assert_eq!(read_equation_body(&root, &slug, &file(&id)).expect("body"), "$$a=b$$");
        apply(&root, ReportCommand::EditEquation { doc: doc_key(&slug), id: id.clone(), body: "so $c=d$.".into(), now: NOW.into() }).expect("edit");
        assert_eq!(read_equation_body(&root, &slug, &file(&id)).expect("body"), "so $c=d$.");
        assert_eq!(read_equation_body(&root, &slug, &file(&again)).expect("body"), "$x$", "the other equation is untouched");
        assert_eq!(plan_new_equation(&root, &slug, "  ", "", NOW), ReportCommand::AddEquation {
            doc: doc_key(&slug), name: "Equation".into(), file: "equation.tex".into(), body: String::new(), now: NOW.into(),
        });
        // A dataset is deleted with its .tex file, as a CSV is.
        delete_dataset(&root, &slug, &again).expect("delete");
        assert!(!report_dir(&root, &slug).join("data/energy-balance-2.tex").exists());
    }

    /// Maintainer, 2026-12-21: a saved equation "should compile using
    /// standard LaTeX standalone". The `.tex` kovan writes, around a body
    /// using every form the editor offers (prose, `$…$`, `$$…$$`, `\[…\]`
    /// with `aligned`, `equation`, `\text`, `\partial`), is compiled by
    /// `pdflatex` on its own in a fresh folder and must give a PDF. Skipped,
    /// saying so, where `pdflatex` is not installed.
    ///
    /// Result, 2026-12-21 (pdfTeX 1.40.29, TeX Live 2026 from Arch Linux's
    /// packages, on the maintainer's desktop): compiles, exit 0, a PDF.
    #[test]
    fn a_saved_equation_compiles_with_pdflatex_on_its_own() {
        let (d, root) = root();
        let slug = create(&root, "TUAS", Preset::ScientificJournal, NOW).expect("create");
        let body = "The energy balance, with $\\dot m$ the mass flow and 50\\% loss: % a comment\n\n$$\\dot m c_p \\Delta T = Q \\quad\\Rightarrow\\quad \\Delta T = \\frac{Q}{\\dot m c_p}$$\n\nso $\\frac{\\partial T}{\\partial t} = \\alpha \\nabla^2 T$, and\n\\[ \\begin{aligned} Q &= \\dot m c_p (T_\\text{out} - T_\\text{in}) \\\\ &= 1.2\\times10^3\\,\\mathrm{W} \\end{aligned} \\]\n\\begin{equation} E = mc^2 \\end{equation}";
        let id = apply(&root, plan_new_equation(&root, &slug, "Energy balance", body, NOW)).expect("apply").expect("id");
        let file = load(&root, &slug).expect("load").get(&id).and_then(|i| i.fields.file.clone()).expect("file");
        let tex = read_dataset(&root, &slug, &file).expect("tex");
        let out = d.path().join("latex");
        std::fs::create_dir_all(&out).expect("dir");
        std::fs::write(out.join("equation.tex"), &tex).expect("write");
        let run = std::process::Command::new("pdflatex").args(["-interaction=nonstopmode", "-halt-on-error", "equation.tex"]).current_dir(&out).output();
        match run {
            Ok(o) => {
                let log = String::from_utf8_lossy(&o.stdout);
                assert!(o.status.success(), "pdflatex failed on\n{tex}\n{log}");
                assert!(out.join("equation.pdf").is_file(), "{log}");
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => eprintln!("SKIPPED: pdflatex is not installed"),
            Err(e) => panic!("pdflatex could not run: {e}"),
        }
    }

    /// #2136: a CSV and a PNG are imported as report artifacts, copied
    /// byte for byte into `data/`; importing the same bytes again selects
    /// the dataset already there; a clash of names gets `-2`; anything
    /// else, a non-UTF-8 CSV or a file that is not a PNG, is refused with
    /// nothing written; a PNG is never written over a file already there.
    #[test]
    fn csv_and_png_results_are_report_artifacts() {
        let (d, root) = root();
        let slug = create(&root, "TUAS", Preset::ScientificJournal, NOW).expect("create");
        let png: Vec<u8> = [b"\x89PNG\r\n\x1a\n".as_slice(), &[0, 1, 2, 255]].concat();
        let write = |name: &str, bytes: &[u8]| {
            let p = d.path().join(name);
            std::fs::write(&p, bytes).expect("write");
            p
        };
        let run = |p: &Path| match plan_result_import(&root, &slug, p, NOW).expect("plan") {
            ResultImport::Add(c) => apply(&root, c).expect("apply").expect("id"),
            ResultImport::Existing(id) => panic!("unexpected duplicate {id}"),
        };
        let csv_id = run(&write("Flow Rate.csv", b"t;m\n0;1,5\n"));
        let png_id = run(&write("Loop Photo.PNG", &png));
        let r = load(&root, &slug).expect("load");
        let file = |id: &str| r.get(id).and_then(|i| i.fields.file.clone()).expect("file");
        assert_eq!(file(&csv_id), "data/flow-rate.csv");
        assert_eq!(file(&png_id), "data/loop-photo.png");
        assert_eq!(read_dataset(&root, &slug, &file(&csv_id)).expect("csv"), "t;m\n0;1,5\n");
        assert_eq!(read_dataset_bytes(&root, &slug, &file(&png_id)).expect("png"), png, "byte for byte");
        assert!(r.get(&png_id).expect("png").fields.preview.is_none(), "an image has no graph preview");
        assert_eq!(r.get(&png_id).expect("png").heading, "Loop Photo");
        assert_eq!(r.of_role(report::Role::Dataset).len(), 2);
        // The same bytes under another name: the dataset already there.
        let again = plan_result_import(&root, &slug, &write("copy.png", &png), NOW).expect("plan");
        assert_eq!(again, ResultImport::Existing(png_id.clone()));
        // Other bytes under the same name: a free name.
        let other: Vec<u8> = [png.as_slice(), &[7]].concat();
        let second = run(&write("Loop Photo.png", &other));
        assert_eq!(load(&root, &slug).expect("load").get(&second).and_then(|i| i.fields.file.clone()).as_deref(), Some("data/loop-photo-2.png"));
        // Refused, nothing written.
        let before = report_text(&root, &slug).expect("text");
        for (name, bytes) in [("x.txt", b"a".as_slice()), ("bad.csv", &[0xff, 0xfe, 0]), ("fake.png", b"not a png")] {
            assert!(plan_result_import(&root, &slug, &write(name, bytes), NOW).is_err(), "{name}");
        }
        assert_eq!(report_text(&root, &slug).expect("text"), before);
        // A PNG never overwrites a file already in data/.
        let doc = doc_key(&slug);
        let clash = ReportCommand::AddImage { doc, name: "x".into(), file: "loop-photo.png".into(), bytes: vec![1], now: NOW.into() };
        assert!(apply(&root, clash).is_err());
        assert_eq!(read_dataset_bytes(&root, &slug, "data/loop-photo.png").expect("png"), png);
        assert_eq!(report_text(&root, &slug).expect("text"), before);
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

    /// #2117: a DOCX's paragraphs and Word comments are read locally; a
    /// text file as it is.
    #[test]
    fn a_reviewer_docx_gives_its_text_and_comments() {
        let d = tempfile::tempdir().expect("tempdir");
        let path = d.path().join("review.docx");
        let file = std::fs::File::create(&path).expect("create");
        let doc = docx_rs::Docx::new()
            .add_paragraph(docx_rs::Paragraph::new().add_run(docx_rs::Run::new().add_text("Reviewer 2 report")))
            .add_paragraph(
                docx_rs::Paragraph::new()
                    .add_comment_start(docx_rs::Comment::new(1).author("R2").add_paragraph(
                        docx_rs::Paragraph::new().add_run(docx_rs::Run::new().add_text("Define Ri.")),
                    ))
                    .add_run(docx_rs::Run::new().add_text("The Richardson number is used."))
                    .add_comment_end(1),
            );
        match doc.build().pack(file) {
            Ok(()) => {}
            Err(e) => panic!("{e:?}"),
        }
        let t = reviewer_text(&path).expect("read");
        assert_eq!(t.body, "Reviewer 2 report\n\nThe Richardson number is used.");
        assert_eq!(t.comments, vec![("R2".to_string(), "Define Ri.".to_string())]);
        let txt = d.path().join("r.txt");
        std::fs::write(&txt, "1. A\n\n2. B").expect("write");
        assert_eq!(reviewer_text(&txt).expect("read").body, "1. A\n\n2. B");
        assert_eq!(tidy_pdf_text("a\nb\n\n\n\nc  \n"), "a\nb\n\nc");
    }

    #[test]
    fn pasted_reviewer_text_splits_at_blank_lines() {
        assert_eq!(split_comments("1. Mesh.\nMore.\n\n\n2. Units.\n"), vec!["1. Mesh.\nMore.", "2. Units."]);
        assert!(split_comments("  \n").is_empty());
    }
}
