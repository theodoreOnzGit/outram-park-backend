//! **Entities** — the papers, topics and projects a Kovan library is made of.
//!
//! Every entity is a directory containing a `kovan.toml`. Which kind it is is
//! declared by that file's `kind` field, and dispatched by [`EntityKind`] — an
//! enum, exhaustively matched, never a trait object, per the workspace Rust
//! design rules.
//!
//! Implements §6 (collections) and §7 (papers) of the Kovan redesign
//! ([GitHub issue #35](https://github.com/theodoreOnzGit/outram-park-backend/issues/35)).
//!
//! # The schema lives in `kovan-core` (#2133, 2026-12-17)
//!
//! The types ([`EntityConfig`], [`EntityKind`], [`Access`], [`StorageMode`],
//! [`SourceRef`], [`CiteKey`], [`SchemaError`]) moved to
//! `kovan_core::entity` so the browser reads the same `kovan.toml` files
//! (`EntityConfig::from_toml`, no `std`). They are re-exported here, so
//! every path keeps working. What needs a filesystem stays here, in the
//! [`EntityFiles`] trait (bring it into scope with
//! `use kovan_notes::entity::EntityFiles as _;`): `load`, `save`,
//! `save_paper`, `is_entity`, `with_pdf_path`, and `to_toml`, which still
//! writes with `toml` 0.8 so the bytes on disk are unchanged.
//!
//! # `kovan.toml` is not `kovan_root.toml`
//!
//! [`crate::root`]'s `kovan_root.toml` marks the *library*; there is exactly
//! one. This module's `kovan.toml` marks an *entity inside* the library; there
//! are many. Keeping the two filenames distinct is what lets root discovery
//! walk upward without ever mistaking a paper for a library.
//!
//! # Topics and projects share one implementation
//!
//! §6: "Topics and Projects should share collection/tree machinery where
//! practical; `kind` distinguishes semantics." They do — one
//! [`EntityConfig`], one loader, one writer. There is no separate topic type
//! and project type to drift apart.
//!
//! # A paper's id is its BibTeX cite key
//!
//! Under the amendment agreed in issue #35, a paper has no identity field
//! separate from its citation key. The paper directory name, its Markdown
//! filename, its `[[wiki-link]]` target and its `[@citation]` key are all
//! literally the same string. [`CiteKey`] is that string, validated as safe to
//! use as a directory name — see its docs for why validation is not optional.
//!
//! ```
//! use kovan::entity::{Access, Classification, EntityConfig, EntityKind, CiteKey};
//!
//! let key = CiteKey::parse("wang2018multiphysics").unwrap();
//! let paper = EntityConfig::paper(key.clone(), Access::Restricted)
//!     .with_topics(["htgrs/thermal-hydraulics", "htgrs/neutronics"])
//!     .with_projects(["outram-park"]);
//!
//! assert_eq!(paper.id, "wang2018multiphysics");
//! assert_eq!(paper.kind, EntityKind::Paper);
//! assert!(paper.validate().is_ok());
//! # let _ = Classification::default();
//! ```

use std::path::{Path, PathBuf};

use crate::root::KovanRoot;

// The schema moved to `kovan_core::entity` on 2026-12-17 (GitHub #2133,
// maintainer decision "Move the whole schema"); re-exported so every
// `kovan_notes::entity::…` / `kovan::entity::…` path still works.
pub use kovan_core::classification::{Classification, UNSORTED};
pub use kovan_core::entity::{
    Access, CiteKey, EntityConfig, EntityKind, SchemaError, SourceRef, StorageMode, ENTITY_MARKER, SCHEMA_VERSION,
};

/// Errors from reading, writing or validating an entity: the schema's own
/// ([`SchemaError`]) with the file system's, and the path it happened on.
#[derive(Debug)]
pub enum EntityError {
    /// The directory has no `kovan.toml`.
    NotAnEntity { path: PathBuf },
    /// An I/O failure, carrying the path it happened on.
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    /// `kovan.toml` is not valid TOML, or does not match the schema.
    Toml { path: PathBuf, message: String },
    /// The entity declares a `schema_version` this build does not understand.
    UnsupportedSchema {
        path: PathBuf,
        found: u32,
        supported: u32,
    },
    /// A cite key cannot be used as a directory name — see [`CiteKey`].
    UnsafeCiteKey { raw: String, reason: String },
    /// A paper declares no topic and no project.
    Unclassified { id: String },
    /// `kind` and the payload disagree.
    KindMismatch { id: String, message: String },
    /// A restricted-access source with MainRepo storage.
    UnsafeStorage { id: String },
}

impl From<SchemaError> for EntityError {
    fn from(e: SchemaError) -> Self {
        match e {
            SchemaError::Toml { message } => Self::Toml { path: PathBuf::from(ENTITY_MARKER), message },
            SchemaError::UnsupportedSchema { found, supported } => {
                Self::UnsupportedSchema { path: PathBuf::from(ENTITY_MARKER), found, supported }
            }
            SchemaError::UnsafeCiteKey { raw, reason } => Self::UnsafeCiteKey { raw, reason },
            SchemaError::Unclassified { id } => Self::Unclassified { id },
            SchemaError::KindMismatch { id, message } => Self::KindMismatch { id, message },
            SchemaError::UnsafeStorage { id } => Self::UnsafeStorage { id },
        }
    }
}

impl std::fmt::Display for EntityError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotAnEntity { path } => {
                write!(f, "{}: not a Kovan entity (no {ENTITY_MARKER})", path.display())
            }
            Self::Io { path, source } => write!(f, "{}: {source}", path.display()),
            Self::Toml { path, message } => write!(f, "{}: {message}", path.display()),
            Self::UnsupportedSchema { path, found, supported } => write!(
                f,
                "{}: schema_version {found} is newer than this build understands (supports {supported})",
                path.display()
            ),
            Self::UnsafeCiteKey { raw, reason } => {
                SchemaError::UnsafeCiteKey { raw: raw.clone(), reason: reason.clone() }.fmt(f)
            }
            Self::Unclassified { id } => SchemaError::Unclassified { id: id.clone() }.fmt(f),
            Self::KindMismatch { id, message } => {
                SchemaError::KindMismatch { id: id.clone(), message: message.clone() }.fmt(f)
            }
            Self::UnsafeStorage { id } => SchemaError::UnsafeStorage { id: id.clone() }.fmt(f),
        }
    }
}

impl std::error::Error for EntityError {}

/// What touches the file system for an entity (moved out of
/// `EntityConfig`'s own methods on 2026-12-17, #2133, when the schema moved
/// to `kovan_core::entity`): render with the desktop's `toml`, test for,
/// load and save a `kovan.toml`, and create a paper's notes stub. Bring it
/// into scope (`use kovan_notes::entity::EntityFiles`) and the calls read as
/// before: `EntityConfig::load(dir)`, `config.save(dir)`.
pub trait EntityFiles: Sized {
    /// Render as the TOML text of a `kovan.toml`.
    ///
    /// # Errors
    /// Only if TOML serialisation fails.
    fn to_toml(&self) -> Result<String, String>;
    /// Whether `dir` directly contains a `kovan.toml`.
    fn is_entity(dir: &Path) -> bool;
    /// Read the entity in `dir`.
    ///
    /// # Errors
    /// [`EntityError::NotAnEntity`], [`EntityError::Io`],
    /// [`EntityError::Toml`], or [`EntityError::UnsupportedSchema`].
    fn load(dir: &Path) -> Result<Self, EntityError>;
    /// Create a paper's directory: its `kovan.toml` and its notes stub.
    ///
    /// # Errors
    /// [`EntityError::KindMismatch`] if this is not a paper, plus whatever
    /// [`EntityFiles::save`] reports.
    fn save_paper(&self, dir: &Path) -> Result<(), EntityError>;
    /// Validate, then write this entity's `kovan.toml` into `dir`.
    ///
    /// # Errors
    /// Whatever `validate` reports, [`EntityError::Toml`] or
    /// [`EntityError::Io`].
    fn save(&self, dir: &Path) -> Result<(), EntityError>;
    /// `with_pdf` from a path: the schema stores the PDF's path as text
    /// (`kovan_core::entity::SourceRef::pdf`). A path that is not valid
    /// Unicode is stored lossily (it used to fail at save instead).
    fn with_pdf_path(self, pdf: &Path) -> Self;
}

impl EntityFiles for EntityConfig {
    fn with_pdf_path(self, pdf: &Path) -> Self {
        self.with_pdf(pdf.to_string_lossy().into_owned())
    }

    /// Render as the TOML text of a `kovan.toml`.
    ///
    /// Hand-editable, like `kovan_root.toml` and unlike [`crate::project`]'s
    /// generated index — so it carries no "do not edit" header.
    ///
    /// # Errors
    ///
    /// Only if TOML serialisation fails, which cannot happen for these field
    /// types; the `Result` spares callers an `unwrap`.
    fn to_toml(&self) -> Result<String, String> {
        toml::to_string_pretty(self).map_err(|e| e.to_string())
    }

    /// Whether `dir` is an entity directory, i.e. directly contains a
    /// `kovan.toml`.
    ///
    /// A cheap existence check that does not parse — the same split as
    /// [`crate::root::KovanRoot::is_root`].
    fn is_entity(dir: &Path) -> bool {
        dir.join(ENTITY_MARKER).is_file()
    }

    /// Read the entity in `dir`.
    ///
    /// Validates the schema version but **not** the §6/§7 invariants — call
    /// [`validate`](Self::validate) for those. Loading is kept total so a
    /// library with one malformed entity can still be browsed.
    ///
    /// # Errors
    ///
    /// [`EntityError::NotAnEntity`], [`EntityError::Io`],
    /// [`EntityError::Toml`], or [`EntityError::UnsupportedSchema`].
    fn load(dir: &Path) -> Result<Self, EntityError> {
        let marker = dir.join(ENTITY_MARKER);
        if !marker.is_file() {
            return Err(EntityError::NotAnEntity {
                path: dir.to_path_buf(),
            });
        }
        let text = std::fs::read_to_string(&marker).map_err(|source| EntityError::Io {
            path: marker.clone(),
            source,
        })?;
        let config: Self = toml::from_str(&text).map_err(|e| EntityError::Toml {
            path: marker.clone(),
            message: e.to_string(),
        })?;
        if config.schema_version > SCHEMA_VERSION {
            return Err(EntityError::UnsupportedSchema {
                path: marker,
                found: config.schema_version,
                supported: SCHEMA_VERSION,
            });
        }
        Ok(config)
    }

    /// Create a paper's directory: its `kovan.toml` **and** its canonical
    /// research Markdown (§12).
    ///
    /// `dir` is the paper's own directory, normally
    /// [`crate::root::KovanRoot::paper_dir`]. The Markdown is created at
    /// `<id>.md` inside it — same string as the directory name, per §7's
    /// amendment — seeded with a `## Summary` heading and nothing else.
    ///
    /// **An existing Markdown file is never overwritten.** The canonical
    /// Markdown is the researcher's own knowledge (§12); re-running ingestion
    /// on a paper that already exists must not destroy it.
    ///
    /// The stub deliberately contains no abstract. §9: publisher abstract
    /// prose may be copyright-protected, so the portable wiki prefers a
    /// researcher-written summary. The empty `## Summary` is that invitation.
    ///
    /// # Errors
    ///
    /// [`EntityError::KindMismatch`] if this is not a paper, plus whatever
    /// [`save`](Self::save) reports.
    fn save_paper(&self, dir: &Path) -> Result<(), EntityError> {
        if self.kind != EntityKind::Paper {
            return Err(EntityError::KindMismatch {
                id: self.id.clone(),
                message: format!("save_paper called on a {:?}", self.kind),
            });
        }
        self.save(dir)?;
        let markdown = dir.join(format!("{}.md", self.id));
        if !markdown.exists() {
            // The paper header artifact, not a bare title: every document
            // in a Kovan root opens with a `[kovan]` block so it parses as
            // an artifact like everything else (GH issue #35, 2026-09-08).
            let stub = format!(
                "# {id}\n\n```toml\n[kovan]\nid = \"{id}\"\nkind = \"paper\"\ncreated = \"{now}\"\nmodified = \"{now}\"\n```\n\n## Summary\n\n",
                id = self.id,
                now = crate::util::utc_now_iso8601(),
            );
            // Created, never overwritten (#2095): `create_new` makes the
            // "only if absent" check and the write one step, so a notes
            // file another writer made in between is not replaced. That is
            // why this one write does not need the research writer.
            let created = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&markdown)
                .and_then(|mut f| std::io::Write::write_all(&mut f, stub.as_bytes()));
            match created {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(source) => return Err(EntityError::Io { path: markdown, source }),
            }
        }
        Ok(())
    }

    /// Write this entity's `kovan.toml` into `dir`, creating `dir` if needed.
    ///
    /// Validates before writing, so an invalid entity never reaches disk.
    ///
    /// # Errors
    ///
    /// Whatever [`validate`](Self::validate) reports, [`EntityError::Toml`] if
    /// serialisation fails, or [`EntityError::Io`].
    fn save(&self, dir: &Path) -> Result<(), EntityError> {
        self.validate()?;
        std::fs::create_dir_all(dir).map_err(|source| EntityError::Io {
            path: dir.to_path_buf(),
            source,
        })?;
        let marker = dir.join(ENTITY_MARKER);
        let text = self.to_toml().map_err(|message| EntityError::Toml {
            path: marker.clone(),
            message,
        })?;
        std::fs::write(&marker, text).map_err(|source| EntityError::Io {
            path: marker.clone(),
            source,
        })
    }
}

/// Ensure every collection along a slash-separated `path` exists as a real
/// entity directory under `root`'s `topics/` or `projects/` tree, creating
/// whichever segments are missing (parents first).
///
/// Fixes op-8aq6 (GH issue #35's 2026-09-01 checkpoint, §6-7): classifying a
/// paper into e.g. `"htgrs/neutronics"` used to only ever write that string
/// into the paper's own `kovan.toml` — nothing created the corresponding
/// `topics/htgrs/neutronics/kovan.toml` collection entity. Since
/// [`crate::index::KnowledgeIndex::children_of`] only lists collections that
/// exist as real directories, a classification with no backing entity has no
/// link anywhere in the Wiki tree that reaches it — the paper becomes
/// permanently unreachable by drill-down, silently, even though it is still
/// on disk and in the index. Both [`crate::ingest::ingest`] and the Wiki's
/// own reclassify flow must call this before writing a classification that
/// names a path, so "classification changes where a paper appears; it must
/// never determine whether a paper exists or is discoverable" (the
/// checkpoint's own invariant) actually holds.
///
/// A segment's display name defaults to the segment itself — the same
/// "slug doubles as name until renamed" convention [`EntityConfig::save`]'s
/// own callers already use elsewhere. Already-existing segments are left
/// untouched (never overwritten), so this is safe to call unconditionally
/// before every classification write, not just the first one down a path.
pub fn ensure_collection_path(
    root: &KovanRoot,
    kind: EntityKind,
    path: &str,
) -> Result<(), EntityError> {
    let mut dir = match kind {
        EntityKind::Topic => root.topics_dir(),
        EntityKind::Project => root.projects_dir(),
        EntityKind::Paper | EntityKind::Equation => panic!("ensure_collection_path is for topics/projects, not papers or equations"),
    };
    for segment in path.split('/').filter(|s| !s.is_empty()) {
        dir = dir.join(segment);
        if !EntityConfig::is_entity(&dir) {
            let config = match kind {
                EntityKind::Topic => EntityConfig::topic(segment, segment),
                EntityKind::Project => EntityConfig::project(segment, segment),
                EntityKind::Paper | EntityKind::Equation => unreachable!("checked above"),
            };
            config.save(&dir)?;
        }
    }
    Ok(())
}

/// [`ensure_collection_path`] for every path in `topics` (as
/// [`EntityKind::Topic`]) and `projects` (as [`EntityKind::Project`]) —
/// the shape both [`crate::ingest::ingest`] and a reclassify action need to
/// call with one line.
pub fn ensure_classification_paths(
    root: &KovanRoot,
    topics: &[String],
    projects: &[String],
) -> Result<(), EntityError> {
    for path in topics {
        ensure_collection_path(root, EntityKind::Topic, path)?;
    }
    for path in projects {
        ensure_collection_path(root, EntityKind::Project, path)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(s: &str) -> CiteKey {
        CiteKey::parse(s).unwrap()
    }

    // -------------------------------------------------------------------
    // CiteKey — §7's "validate/sanitize a citekey before it becomes a
    // directory name"
    // -------------------------------------------------------------------

    #[test]
    fn auto_generated_style_keys_are_accepted_as_is() {
        for k in [
            "wang2018multiphysics",
            "ornl-4344",
            "smith_2020a",
            "a+b",
            "IAEA1694",
        ] {
            assert!(CiteKey::parse(k).is_ok(), "{k} should be accepted");
        }
    }

    #[test]
    fn path_separators_are_rejected_so_a_key_cannot_escape_the_papers_directory() {
        for k in ["../etc/passwd", "a/b", "a\\b", ".."] {
            let err = CiteKey::parse(k).unwrap_err();
            assert!(
                matches!(err, SchemaError::UnsafeCiteKey { .. }),
                "{k}: {err}"
            );
        }
    }

    #[test]
    fn windows_hostile_keys_are_rejected() {
        for k in [
            "a:b",
            "a?b",
            "a*b",
            "a|b",
            "a<b",
            "a>b",
            "a\"b",
            "trailing.",
            " lead",
            "trail ",
        ] {
            let err = CiteKey::parse(k).unwrap_err();
            assert!(
                matches!(err, SchemaError::UnsafeCiteKey { .. }),
                "{k}: {err}"
            );
        }
    }

    #[test]
    fn windows_reserved_device_names_are_rejected_with_or_without_extension() {
        for k in ["CON", "con", "NUL", "COM1", "lpt9", "AUX.bib"] {
            let err = CiteKey::parse(k).unwrap_err();
            assert!(
                matches!(err, SchemaError::UnsafeCiteKey { .. }),
                "{k}: {err}"
            );
        }
    }

    #[test]
    fn empty_control_and_overlong_keys_are_rejected() {
        assert!(CiteKey::parse("").is_err());
        assert!(CiteKey::parse("a\u{0}b").is_err());
        assert!(CiteKey::parse("a\nb").is_err());
        assert!(CiteKey::parse(&"x".repeat(256)).is_err());
        // 255 is the boundary and is allowed.
        assert!(CiteKey::parse(&"x".repeat(255)).is_ok());
    }

    #[test]
    fn sanitise_derives_a_safe_key_from_a_hand_typed_one() {
        assert_eq!(
            CiteKey::sanitise("Wang, J. (2018)").unwrap().as_str(),
            "Wang-J-2018"
        );
        assert_eq!(CiteKey::sanitise("a//b").unwrap().as_str(), "a-b");
        assert_eq!(
            CiteKey::sanitise("  spaced  key  ").unwrap().as_str(),
            "spaced-key"
        );
        // Already safe keys pass through untouched.
        assert_eq!(
            CiteKey::sanitise("wang2018multiphysics").unwrap().as_str(),
            "wang2018multiphysics"
        );
    }

    #[test]
    fn sanitise_fails_rather_than_inventing_an_identity() {
        // Nothing usable survives — better to refuse than to name a paper "-".
        let err = CiteKey::sanitise("///").unwrap_err();
        assert!(matches!(err, SchemaError::UnsafeCiteKey { .. }), "{err}");
    }

    #[test]
    fn sanitise_output_is_always_acceptable_to_parse() {
        for raw in ["Wang, J. (2018)", "a//b", "!!!x!!!", "CON!"] {
            if let Ok(k) = CiteKey::sanitise(raw) {
                assert!(
                    CiteKey::parse(k.as_str()).is_ok(),
                    "{raw} -> {k} should re-parse"
                );
            }
        }
    }

    // -------------------------------------------------------------------
    // Access — §41's safe default
    // -------------------------------------------------------------------

    #[test]
    fn access_defaults_to_restricted_because_free_download_is_not_redistribution() {
        assert_eq!(Access::default(), Access::Restricted);
        assert!(!Access::Restricted.is_committable());
        assert!(Access::Open.is_committable());
        // A [source] with no `access` key inherits the safe default.
        let s: SourceRef = toml::from_str("").unwrap();
        assert_eq!(s.access, Access::Restricted);
    }

    // -------------------------------------------------------------------
    // StorageMode — GH issue #35's 2026-09-01 private-submodule amendment
    // -------------------------------------------------------------------

    #[test]
    fn storage_mode_defaults_to_local_so_a_bare_source_needs_no_configuration() {
        assert_eq!(StorageMode::default(), StorageMode::Local);
        let s: SourceRef = toml::from_str("").unwrap();
        assert_eq!(s.storage, StorageMode::Local);
    }

    #[test]
    fn a_new_paper_starts_with_local_storage() {
        let p = EntityConfig::paper(key("wang2018multiphysics"), Access::Restricted);
        assert_eq!(p.source.unwrap().storage, StorageMode::Local);
    }

    #[test]
    fn with_storage_overrides_the_default() {
        let p = EntityConfig::paper(key("wang2018multiphysics"), Access::Restricted)
            .with_storage(StorageMode::PrivateSubmodule);
        assert_eq!(p.source.unwrap().storage, StorageMode::PrivateSubmodule);
    }

    #[test]
    fn open_access_may_use_main_repo_storage() {
        let p = EntityConfig::paper(key("wang2018multiphysics"), Access::Open)
            .with_storage(StorageMode::MainRepo);
        assert!(p.validate().is_ok());
    }

    #[test]
    fn restricted_access_cannot_use_main_repo_storage() {
        let p = EntityConfig::paper(key("wang2018multiphysics"), Access::Restricted)
            .with_storage(StorageMode::MainRepo);
        let err = p.validate().unwrap_err();
        assert!(matches!(err, SchemaError::UnsafeStorage { .. }), "{err}");
    }

    #[test]
    fn restricted_access_may_use_private_submodule_or_local_storage() {
        for mode in [StorageMode::PrivateSubmodule, StorageMode::Local] {
            let p = EntityConfig::paper(key("wang2018multiphysics"), Access::Restricted)
                .with_storage(mode);
            assert!(
                p.validate().is_ok(),
                "{mode:?} should be valid for a restricted document"
            );
        }
    }

    #[test]
    fn storage_mode_round_trips_through_toml() {
        let p = EntityConfig::paper(key("wang2018multiphysics"), Access::Restricted)
            .with_storage(StorageMode::PrivateSubmodule)
            .with_topics(["htgrs"]);
        let text = p.to_toml().unwrap();
        assert!(text.contains(r#"storage = "private-submodule""#), "{text}");
        let back: EntityConfig = toml::from_str(&text).unwrap();
        assert_eq!(back, p);
    }

    // -------------------------------------------------------------------
    // Kinds and validation — §6 / §7
    // -------------------------------------------------------------------

    #[test]
    fn topics_and_projects_are_collections_and_papers_are_not() {
        assert!(EntityKind::Topic.is_collection());
        assert!(EntityKind::Project.is_collection());
        assert!(!EntityKind::Paper.is_collection());
        assert_eq!(EntityKind::Paper.conventional_dir(), "papers");
        assert_eq!(EntityKind::Topic.conventional_dir(), "topics");
        assert_eq!(EntityKind::Project.conventional_dir(), "projects");
    }

    #[test]
    fn a_new_paper_starts_in_the_unsorted_inbox_so_it_is_valid_immediately() {
        let p = EntityConfig::paper(key("wang2018multiphysics"), Access::Restricted);
        assert_eq!(p.classification.topics, vec![UNSORTED.to_string()]);
        assert!(p.validate().is_ok());
    }

    #[test]
    fn a_paper_belonging_to_nothing_is_rejected() {
        let mut p = EntityConfig::paper(key("x2020"), Access::Open);
        p.classification = Classification::default();
        let err = p.validate().unwrap_err();
        assert!(matches!(err, SchemaError::Unclassified { .. }), "{err}");
    }

    #[test]
    fn a_paper_may_belong_to_many_classifications_at_once() {
        // §10: one canonical record appearing under several branches.
        let p = EntityConfig::paper(key("wang2018multiphysics"), Access::Restricted)
            .with_topics(["htgrs/neutronics", "htgrs/thermal-hydraulics"])
            .with_projects(["outram-park"]);
        assert_eq!(p.classification.len(), 3);
        assert!(p.validate().is_ok());
    }

    #[test]
    fn a_collection_carrying_a_source_section_is_rejected() {
        let mut t = EntityConfig::topic("htgrs", "HTGRs");
        t.source = Some(SourceRef::default());
        let err = t.validate().unwrap_err();
        assert!(matches!(err, SchemaError::KindMismatch { .. }), "{err}");
    }

    #[test]
    fn a_collection_needs_no_classification() {
        // Only papers must belong to something; a top-level topic belongs to
        // nothing by construction.
        assert!(EntityConfig::topic("htgrs", "HTGRs").validate().is_ok());
        assert!(EntityConfig::project("outram-park", "Outram Park")
            .validate()
            .is_ok());
    }

    // -------------------------------------------------------------------
    // On-disk round trips
    // -------------------------------------------------------------------

    #[test]
    fn paper_toml_matches_the_shape_the_issue_specifies() {
        let p = EntityConfig::paper(key("wang2018multiphysics"), Access::Restricted)
            .with_pdf("../../literature/proprietary/pdf/wang2018multiphysics.pdf")
            .with_topics(["htgrs/thermal-hydraulics", "htgrs/neutronics"])
            .with_projects(["outram-park"]);
        let text = p.to_toml().unwrap();

        assert!(text.contains("schema_version = 1"), "{text}");
        assert!(text.contains(r#"id = "wang2018multiphysics""#), "{text}");
        assert!(text.contains(r#"kind = "paper""#), "{text}");
        assert!(text.contains(r#"access = "restricted""#), "{text}");

        let back: EntityConfig = toml::from_str(&text).unwrap();
        assert_eq!(back, p);
    }

    #[test]
    fn collection_toml_matches_the_shape_the_issue_specifies() {
        let t = EntityConfig::topic("htgrs", "HTGRs");
        let text = t.to_toml().unwrap();
        assert!(text.contains(r#"id = "htgrs""#), "{text}");
        assert!(text.contains(r#"name = "HTGRs""#), "{text}");
        assert!(text.contains(r#"kind = "topic""#), "{text}");
        // No [source] and no [classification] noise on a bare collection.
        assert!(!text.contains("[source]"), "{text}");
        assert!(!text.contains("[classification]"), "{text}");
        assert_eq!(toml::from_str::<EntityConfig>(&text).unwrap(), t);
    }

    #[test]
    fn save_then_load_round_trips_through_a_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("htgrs");
        let t = EntityConfig::topic("htgrs", "HTGRs");
        t.save(&dir).unwrap();

        assert!(EntityConfig::is_entity(&dir));
        assert_eq!(EntityConfig::load(&dir).unwrap(), t);
    }

    #[test]
    fn save_refuses_to_write_an_invalid_entity() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("bad");
        let mut p = EntityConfig::paper(key("x2020"), Access::Open);
        p.classification = Classification::default();

        assert!(p.save(&dir).is_err());
        // Nothing reached disk.
        assert!(!dir.join(ENTITY_MARKER).exists());
    }

    #[test]
    fn load_on_a_plain_directory_reports_not_an_entity() {
        let tmp = tempfile::tempdir().unwrap();
        let err = EntityConfig::load(tmp.path()).unwrap_err();
        assert!(matches!(err, EntityError::NotAnEntity { .. }), "{err}");
    }

    #[test]
    fn newer_entity_schema_version_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(
            tmp.path().join(ENTITY_MARKER),
            "schema_version = 99\nid = \"x\"\nkind = \"topic\"\n",
        )
        .unwrap();
        let err = EntityConfig::load(tmp.path()).unwrap_err();
        assert!(
            matches!(err, EntityError::UnsupportedSchema { .. }),
            "{err}"
        );
    }

    #[test]
    fn an_unsafe_citekey_in_a_file_is_rejected_at_deserialisation() {
        // The CiteKey newtype guards construction, so a key that would escape
        // the papers directory cannot be smuggled in through a file either.
        // Wrapped in a table because TOML has no bare-scalar document form.
        #[derive(serde::Deserialize)]
        struct Holder {
            key: CiteKey,
        }
        assert!(toml::from_str::<Holder>(r#"key = "a/b""#).is_err());
        assert!(toml::from_str::<Holder>(r#"key = "..""#).is_err());
        let ok: Holder = toml::from_str(r#"key = "wang2018multiphysics""#).unwrap();
        assert_eq!(ok.key.as_str(), "wang2018multiphysics");
    }

    // -------------------------------------------------------------------
    // save_paper — §12's canonical Markdown
    // -------------------------------------------------------------------

    #[test]
    fn save_paper_writes_both_the_toml_and_the_canonical_markdown() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("wang2018multiphysics");
        let p = EntityConfig::paper(key("wang2018multiphysics"), Access::Restricted);
        p.save_paper(&dir).unwrap();

        assert!(dir.join(ENTITY_MARKER).is_file());
        // §7 amendment: markdown filename == directory name == citekey.
        let md = dir.join("wang2018multiphysics.md");
        assert!(md.is_file());
        let body = std::fs::read_to_string(&md).unwrap();
        assert!(body.contains("## Summary"), "{body}");
    }

    #[test]
    fn save_paper_never_overwrites_existing_research_notes() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("wang2018multiphysics");
        let p = EntityConfig::paper(key("wang2018multiphysics"), Access::Restricted);
        p.save_paper(&dir).unwrap();

        let md = dir.join("wang2018multiphysics.md");
        std::fs::write(&md, "# mine\n\nyears of notes\n").unwrap();

        // Re-ingesting the same paper must not destroy the researcher's work.
        p.save_paper(&dir).unwrap();
        assert_eq!(
            std::fs::read_to_string(&md).unwrap(),
            "# mine\n\nyears of notes\n"
        );
    }

    #[test]
    fn save_paper_on_a_collection_is_a_kind_mismatch() {
        let tmp = tempfile::tempdir().unwrap();
        let err = EntityConfig::topic("htgrs", "HTGRs")
            .save_paper(tmp.path())
            .unwrap_err();
        assert!(matches!(err, EntityError::KindMismatch { .. }), "{err}");
    }

    // -------------------------------------------------------------------
    // ensure_collection_path / ensure_classification_paths — op-8aq6
    // -------------------------------------------------------------------

    fn test_root() -> (tempfile::TempDir, KovanRoot) {
        let dir = tempfile::tempdir().unwrap();
        let root = KovanRoot::create(
            dir.path(),
            crate::root::RootConfig::new("lib", "Lib"),
            false,
        )
        .unwrap();
        (dir, root)
    }

    #[test]
    fn ensure_collection_path_creates_every_missing_segment_parents_first() {
        let (_dir, root) = test_root();
        ensure_collection_path(&root, EntityKind::Topic, "htgrs/neutronics").unwrap();

        assert!(EntityConfig::is_entity(&root.topics_dir().join("htgrs")));
        assert!(EntityConfig::is_entity(
            &root.topics_dir().join("htgrs/neutronics")
        ));
        let leaf = EntityConfig::load(&root.topics_dir().join("htgrs/neutronics")).unwrap();
        assert_eq!(leaf.kind, EntityKind::Topic);
    }

    #[test]
    fn ensure_collection_path_leaves_an_existing_segment_untouched() {
        let (_dir, root) = test_root();
        let htgrs_dir = root.topics_dir().join("htgrs");
        EntityConfig::topic("htgrs", "My Custom HTGR Name")
            .save(&htgrs_dir)
            .unwrap();

        ensure_collection_path(&root, EntityKind::Topic, "htgrs/neutronics").unwrap();

        let htgrs = EntityConfig::load(&htgrs_dir).unwrap();
        assert_eq!(
            htgrs.name.as_deref(),
            Some("My Custom HTGR Name"),
            "an existing entity must not be overwritten"
        );
    }

    #[test]
    fn ensure_collection_path_is_idempotent() {
        let (_dir, root) = test_root();
        ensure_collection_path(&root, EntityKind::Project, "outram-park").unwrap();
        ensure_collection_path(&root, EntityKind::Project, "outram-park").unwrap();
        assert!(EntityConfig::is_entity(
            &root.projects_dir().join("outram-park")
        ));
    }

    #[test]
    fn ensure_classification_paths_covers_both_trees() {
        let (_dir, root) = test_root();
        ensure_classification_paths(
            &root,
            &["htgrs/materials".to_string()],
            &["outram-park".to_string()],
        )
        .unwrap();
        assert!(EntityConfig::is_entity(
            &root.topics_dir().join("htgrs/materials")
        ));
        assert!(EntityConfig::is_entity(
            &root.projects_dir().join("outram-park")
        ));
    }

    /// The actual bug report (GH issue #35, op-8aq6): a paper classified
    /// into a not-yet-existing topic path must remain reachable by Wiki
    /// drill-down, i.e. `KnowledgeIndex::children_of` must now find a real
    /// link all the way down to it.
    #[test]
    fn a_paper_classified_into_a_new_topic_path_stays_reachable_by_drill_down() {
        let (_dir, root) = test_root();
        ensure_classification_paths(&root, &["htgrs/neutronics".to_string()], &[]).unwrap();
        EntityConfig::paper(key("wang2018multiphysics"), Access::Open)
            .with_topics(["htgrs/neutronics"])
            .save_paper(&root.paper_dir("wang2018multiphysics"))
            .unwrap();

        let index = crate::index::KnowledgeIndex::rebuild(&root);
        let root_children: Vec<&str> = index
            .children_of("")
            .iter()
            .map(|c| c.path.as_str())
            .collect();
        assert!(root_children.contains(&"htgrs"), "{root_children:?}");
        let htgrs_children: Vec<&str> = index
            .children_of("htgrs")
            .iter()
            .map(|c| c.path.as_str())
            .collect();
        assert!(
            htgrs_children.contains(&"htgrs/neutronics"),
            "{htgrs_children:?}"
        );
        let papers = index.papers_in("htgrs/neutronics");
        assert!(papers.iter().any(|p| p.citekey == "wang2018multiphysics"));
    }

    /// #2133: the browser reads `kovan.toml` through
    /// `kovan_core::entity::EntityConfig::from_toml` (`toml` 0.9, `no_std`);
    /// the desktop writes and loads it here with `toml` 0.8. Every kind of
    /// entity the desktop writes must read back the same through both.
    #[test]
    fn the_browser_reads_every_entity_the_desktop_writes() {
        let configs = [
            EntityConfig::paper(key("wang2018multiphysics"), Access::Open)
                .with_topics(["htgrs/neutronics"])
                .with_projects(["thesis"])
                .with_pdf("pdfs/wang2018.pdf"),
            EntityConfig::paper(key("ornl-4344"), Access::Restricted)
                .with_storage(StorageMode::Local),
            EntityConfig::paper(key("macfarlane2019njoy"), Access::Open)
                .with_corpus("la-ur-17-20093"),
            EntityConfig::topic("htgrs", "High-temperature gas reactors"),
            EntityConfig::project("thesis", "Thesis"),
        ];
        for config in configs {
            let dir = tempfile::tempdir().unwrap();
            match config.kind {
                EntityKind::Paper => config.save_paper(dir.path()).unwrap(),
                _ => config.save(dir.path()).unwrap(),
            }
            let text = std::fs::read_to_string(dir.path().join(ENTITY_MARKER)).unwrap();
            let desktop = EntityConfig::load(dir.path()).unwrap();
            let browser = EntityConfig::from_toml(&text).unwrap();
            assert_eq!(browser, desktop, "{text}");
            assert_eq!(desktop, config);
        }
    }
}
