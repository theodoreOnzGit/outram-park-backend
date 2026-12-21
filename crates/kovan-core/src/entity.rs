//! **Entities**: the schema of a `kovan.toml`, the file that marks a
//! paper, topic or project directory in a Kovan library (§6, §7).
//!
//! Moved here from `kovan_notes::entity` on 2026-12-17 (GitHub #2133,
//! maintainer decision: "Move the whole schema"), so the browser reads the
//! same schema the desktop writes. `kovan_notes::entity` re-exports every
//! item, and keeps what touches files: loading, saving and the
//! filesystem error type (`EntityFiles`, `EntityError`). Writing stays
//! there too, with the `toml` the desktop has always written with, so a
//! saved `kovan.toml` is byte-for-byte what it was.
//!
//! One type change: [`SourceRef::pdf`] is a `String`, not a `PathBuf`
//! (`no_std` has no paths). Both serialise as the same TOML string.

use alloc::format;
use alloc::string::{String, ToString};
use core::fmt;
use serde::{Deserialize, Serialize};

pub use crate::classification::{Classification, UNSORTED};

/// Filename marking a directory as a Kovan entity (§6, §7).
pub const ENTITY_MARKER: &str = "kovan.toml";

/// The `schema_version` this build reads and writes for entities.
pub const SCHEMA_VERSION: u32 = 1;

/// Why a `kovan.toml` or a cite key was refused: the schema's own errors,
/// without a path. `kovan_notes::entity::EntityError` adds the file
/// system's and converts from this one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SchemaError {
    /// `kovan.toml` is not valid TOML, or does not match the schema.
    Toml { message: String },
    /// The entity declares a `schema_version` this build does not understand.
    UnsupportedSchema { found: u32, supported: u32 },
    /// A cite key cannot be used as a directory name — see [`CiteKey`].
    UnsafeCiteKey { raw: String, reason: String },
    /// A paper declares no topic and no project. §7 requires at least one;
    /// file it under [`UNSORTED`] instead of leaving it unclassified.
    Unclassified { id: String },
    /// `kind` and the payload disagree — e.g. a topic carrying `[source]`,
    /// which only a paper may have.
    KindMismatch { id: String, message: String },
    /// A paper's `[source]` combines [`StorageMode::MainRepo`] with a
    /// non-committable [`Access`] (GH issue #35's private-submodule
    /// amendment).
    UnsafeStorage { id: String },
}

impl fmt::Display for SchemaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Toml { message } => write!(f, "{ENTITY_MARKER}: {message}"),
            Self::UnsupportedSchema { found, supported } => write!(
                f,
                "{ENTITY_MARKER}: schema_version {found} is newer than this build understands (supports {supported})"
            ),
            Self::UnsafeCiteKey { raw, reason } => {
                write!(f, "cite key {raw:?} cannot be a directory name: {reason}")
            }
            Self::Unclassified { id } => write!(
                f,
                "{id}: a paper must belong to at least one topic or project \
                 — file it under {UNSORTED:?} if it is not sorted yet"
            ),
            Self::KindMismatch { id, message } => write!(f, "{id}: {message}"),
            Self::UnsafeStorage { id } => write!(
                f,
                "{id}: a restricted-access source cannot use MainRepo storage \
                 — use PrivateSubmodule or Local instead"
            ),
        }
    }
}

/// What an entity is. The closed set of things a `kovan.toml` can mark.
///
/// Adding a variant forces every `match` to handle it, which is the point —
/// see the workspace rule preferring enums over trait objects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(crate = "serde")]
#[serde(rename_all = "lowercase")]
pub enum EntityKind {
    /// One piece of literature, identified by its BibTeX cite key (§7).
    Paper,
    /// A subject-matter collection, arbitrarily nestable (§6).
    Topic,
    /// A piece of work literature is gathered for; shares the topic tree's
    /// machinery, differing only in semantics (§6).
    Project,
    /// A written equation (2026-12-21, maintainer: equations get "their
    /// own folder structure, kovan.toml and kovan.md"): `equations/<slug>/`
    /// with its `.tex` ([`crate::research::equation`]). Additive: no
    /// earlier file says `kind = "equation"`.
    Equation,
}

impl EntityKind {
    /// Whether this kind is a collection (topic or project) rather than a paper.
    ///
    /// Collections share one tree implementation, so most traversal code
    /// branches here rather than on the specific variant.
    pub fn is_collection(self) -> bool {
        matches!(self, Self::Topic | Self::Project)
    }

    /// The directory, relative to the library root, whose tree this kind lives
    /// in — `papers`, `topics` or `projects` in a conventional layout.
    ///
    /// Returns the *conventional* name; a library that overrides `[paths]`
    /// should resolve through `kovan_notes::root::KovanRoot`'s accessors instead.
    pub fn conventional_dir(self) -> &'static str {
        match self {
            Self::Paper => "papers",
            Self::Topic => "topics",
            Self::Project => "projects",
            Self::Equation => "equations",
        }
    }
}

/// Whether a source document may be redistributed.
///
/// The default is [`Access::Restricted`], deliberately. §41 and this project's
/// `DATA_POLICY.md` agree: a free download is not a redistribution licence,
/// and an unknown provenance must be treated as closed. Guessing wrong in this
/// direction costs a re-download; guessing wrong in the other direction
/// publishes someone else's copyrighted PDF.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(crate = "serde")]
#[serde(rename_all = "lowercase")]
pub enum Access {
    /// Openly licensed or otherwise redistributable. Committable.
    Open,
    /// Restricted, proprietary, or of unknown licence. Gitignored; never
    /// committed.
    #[default]
    Restricted,
}

impl Access {
    /// Whether documents at this access level may be committed to the
    /// repository.
    pub fn is_committable(self) -> bool {
        matches!(self, Self::Open)
    }
}

/// How a source document participates in Git — independent of [`Access`].
///
/// GH issue #35's 2026-09-01 "private Git submodule" amendment made this
/// distinction explicit: `access` says who may see the document's content
/// (redistribution rights); `StorageMode` says which repository, if any,
/// tracks the file. A restricted document is *always* [`Access::Restricted`]
/// regardless of storage — what changes is only where it may safely live.
///
/// The default, [`StorageMode::Local`], works with zero configuration and
/// is what every existing library already does — this enum is additive,
/// not a behaviour change for a library that never sets it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(crate = "serde")]
#[serde(rename_all = "kebab-case")]
pub enum StorageMode {
    /// Tracked directly in the main library repository. Only ever valid
    /// alongside [`Access::Open`] — see [`EntityConfig::validate`], which
    /// rejects the combination of `MainRepo` storage with a non-committable
    /// access level rather than let a restricted document be marked safe
    /// for a (presumably public) main repository.
    MainRepo,
    /// Tracked in the library's configured private literature submodule
    /// (see `kovan_notes::root::RootConfig::private_submodule`) — physically
    /// the same on-disk directory as [`StorageMode::Local`]
    /// (`kovan_notes::root::KovanRoot::restricted_sources_dir`), which becomes
    /// a private-submodule checkout instead of a plain gitignored directory
    /// once a submodule is configured. This variant records *intent* — "this
    /// document should be shared via the private repository" — that
    /// `Save Repository`'s save sequencing reads to decide what belongs in
    /// the private repository's own commit. When no private submodule is
    /// configured, a document marked this way is not an error: it simply
    /// behaves like [`StorageMode::Local`] until one is (see `op-t1ex`'s
    /// graceful-degradation requirement).
    PrivateSubmodule,
    /// Gitignored, local-only — never staged or committed anywhere, by
    /// either repository. The default, and the only mode that works with no
    /// configuration at all; the existing local-only proprietary workflow
    /// this library already had is exactly this mode, unconditionally
    /// preserved.
    #[default]
    Local,
}

/// Where a paper's source document lives, and on what terms (§7).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(crate = "serde")]
pub struct SourceRef {
    /// Redistribution status. Defaults to [`Access::Restricted`].
    #[serde(default)]
    pub access: Access,
    /// How this source participates in Git. Defaults to
    /// [`StorageMode::Local`] — see that variant's doc for why this is
    /// always a safe, zero-configuration default.
    #[serde(default)]
    pub storage: StorageMode,
    /// Path to the source PDF, relative to the entity's own directory (so a
    /// library stays relocatable). `None` for a paper catalogued from
    /// metadata alone, with no document held locally. May also be an
    /// absolute path, for a file referenced where it is rather than stored
    /// in the library (a Zotero attachment, `kovan-cli zotero import`
    /// without `--copy-attachments`); readers join it onto the entity
    /// directory, which leaves an absolute path unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pdf: Option<String>,
    /// The Kovan standard-corpus id (`kovan_notes::corpus::CorpusLiterature::id`)
    /// this paper holds the user's notes for, when it is one. The PDF is then
    /// found through `kovan_notes::standard_corpus::StandardCorpus` wherever the
    /// corpus is checked out, so `pdf` may be absent or stale without the
    /// paper losing its document (GitHub issue on standard-corpus
    /// documents not being recognised as ingested, 2026-09-30).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corpus: Option<String>,
    /// The name of the corpus repository (`kovan_notes::corpus_tiers::CorpusRepo::name`)
    /// the PDF was stored in or found in at ingest (GitHub issue #458: a
    /// tier may hold several repositories). `None` for a paper ingested
    /// before that, or whose PDF is in no corpus repository.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
}

/// A BibTeX cite key that is safe to use as a directory and file name.
///
/// # Why this is a type and not a `String`
///
/// Under §7's amendment the cite key *is* the paper's identity, and it becomes
/// a path component: `papers/<year>/<citekey>/<citekey>.md`. Auto-generated keys like
/// `wang2018multiphysics` are already safe, but hand-typed BibTeX keys are not
/// constrained by anything — they routinely carry punctuation, and a key
/// containing `/`, `..`, or a Windows-reserved name would escape the papers
/// directory or fail to create at all. §7 therefore requires validation before
/// a cite key becomes a directory name. Making it a type means that check
/// cannot be forgotten at a call site.
///
/// Use [`CiteKey::parse`] to accept a key as-is (rejecting unsafe ones), or
/// [`CiteKey::sanitise`] to derive a safe key from an unsafe one.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(crate = "serde")]
#[serde(try_from = "String", into = "String")]
pub struct CiteKey(String);

/// Windows reserves these device names; a file or directory so named cannot be
/// created there, with or without an extension.
const WINDOWS_RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

impl CiteKey {
    /// Accept `raw` as a cite key, or explain why it cannot be one.
    ///
    /// Rejected: an empty key; `.` and `..`; anything containing a path
    /// separator (`/` or `\`), a control character, or one of the characters
    /// Windows forbids in a filename (`< > : " | ? *`); a key with leading or
    /// trailing whitespace or a trailing dot (silently stripped by Windows); a
    /// Windows reserved device name; and a key longer than 255 bytes, the
    /// common filesystem limit for one path component.
    ///
    /// # Errors
    ///
    /// [`SchemaError::UnsafeCiteKey`], naming the specific reason so the
    /// message can be shown to whoever typed the key.
    pub fn parse(raw: &str) -> Result<Self, SchemaError> {
        let reject = |reason: &str| {
            Err(SchemaError::UnsafeCiteKey {
                raw: raw.to_string(),
                reason: reason.to_string(),
            })
        };
        if raw.is_empty() {
            return reject("it is empty");
        }
        if raw == "." || raw == ".." {
            return reject("it names a directory-traversal entry");
        }
        if raw.len() > 255 {
            return reject("it is longer than 255 bytes, the usual limit for one path component");
        }
        if let Some(bad) = raw.chars().find(|c| {
            matches!(c, '/' | '\\' | '<' | '>' | ':' | '"' | '|' | '?' | '*') || c.is_control()
        }) {
            return reject(&format!(
                "it contains {bad:?}, which is not allowed in a filename"
            ));
        }
        if raw.trim() != raw {
            return reject("it has leading or trailing whitespace");
        }
        if raw.ends_with('.') {
            return reject("it ends with a dot, which Windows silently strips");
        }
        let stem = raw.split('.').next().unwrap_or(raw).to_ascii_uppercase();
        if WINDOWS_RESERVED.contains(&stem.as_str()) {
            return reject(&format!("{stem} is a reserved device name on Windows"));
        }
        Ok(Self(raw.to_string()))
    }

    /// Derive a safe cite key from an arbitrary string.
    ///
    /// Every character that is not ASCII-alphanumeric, `-`, `_` or `+` is
    /// replaced with `-`, runs of `-` are collapsed, and leading/trailing `-`
    /// are trimmed. The result is then put through [`CiteKey::parse`], so a
    /// sanitised key is safe by the same standard as an accepted one.
    ///
    /// **This changes the paper's identity**, so it is not applied silently:
    /// call it only where the caller can tell the user their key was rewritten
    /// and, if the key is already in a `.bib` file, update that file too.
    ///
    /// # Errors
    ///
    /// [`SchemaError::UnsafeCiteKey`] if nothing usable survives — e.g. an
    /// input made entirely of punctuation.
    pub fn sanitise(raw: &str) -> Result<Self, SchemaError> {
        let mut out = String::with_capacity(raw.len());
        for ch in raw.chars() {
            if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '+') {
                out.push(ch);
            } else if !out.ends_with('-') {
                out.push('-');
            }
        }
        let trimmed = out.trim_matches('-');
        if trimmed.is_empty() {
            return Err(SchemaError::UnsafeCiteKey {
                raw: raw.to_string(),
                reason: "nothing usable remains after removing unsafe characters".to_string(),
            });
        }
        Self::parse(trimmed)
    }

    /// The key as a string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for CiteKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl TryFrom<String> for CiteKey {
    type Error = String;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(&value).map_err(|e| e.to_string())
    }
}

impl From<CiteKey> for String {
    fn from(value: CiteKey) -> Self {
        value.0
    }
}

/// The parsed contents of an entity's `kovan.toml` (§6, §7).
///
/// One type serves all three kinds. `kind` selects the semantics, and the
/// optional sections carry what only some kinds have: `[source]` is a paper's,
/// and `name` is how a collection is displayed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(crate = "serde")]
pub struct EntityConfig {
    /// On-disk format version — see [`SCHEMA_VERSION`].
    pub schema_version: u32,
    /// The entity's identity, and its directory name. For a paper this is its
    /// BibTeX cite key (§7's amendment); for a collection it is its slug.
    pub id: String,
    /// What this entity is.
    pub kind: EntityKind,
    /// Human-readable display name. Absent for a paper, whose card label is
    /// formatted from its BibTeX entry instead (§9) — deliberately not stored
    /// here, so the bibliography stays the one source of bibliographic truth.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Where the source document is and on what terms. Papers only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceRef>,
    /// Which topics and projects this entity belongs to.
    #[serde(default, skip_serializing_if = "classification_is_empty")]
    pub classification: Classification,
}

fn classification_is_empty(c: &Classification) -> bool {
    c.is_empty()
}

impl EntityConfig {
    /// A paper entity, identified by its cite key, filed under [`UNSORTED`]
    /// until classified.
    ///
    /// Starting unsorted rather than unclassified is what keeps
    /// [`validate`](Self::validate) satisfiable for a paper straight out of
    /// ingestion (§7's "inbox for rapid ingestion").
    pub fn paper(id: CiteKey, access: Access) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            id: id.into(),
            kind: EntityKind::Paper,
            name: None,
            source: Some(SourceRef {
                access,
                storage: StorageMode::default(),
                pdf: None,
                corpus: None,
                repo: None,
            }),
            classification: Classification::unsorted(),
        }
    }

    /// Override the default [`StorageMode::Local`] this paper's source was
    /// created with. A no-op if this entity carries no `[source]` at all
    /// (a collection, or a paper with the section stripped by hand).
    pub fn with_storage(mut self, storage: StorageMode) -> Self {
        if let Some(source) = self.source.as_mut() {
            source.storage = storage;
        }
        self
    }

    /// A topic collection with the given slug and display name.
    pub fn topic(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self::collection(EntityKind::Topic, id, name)
    }

    /// A project collection with the given slug and display name.
    pub fn project(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self::collection(EntityKind::Project, id, name)
    }

    fn collection(kind: EntityKind, id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            id: id.into(),
            kind,
            name: Some(name.into()),
            source: None,
            classification: Classification::default(),
        }
    }

    /// An equation with the given slug and title, classified under the
    /// topics and projects it was added to (none is allowed).
    pub fn equation(id: impl Into<String>, name: impl Into<String>, classification: Classification) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            id: id.into(),
            kind: EntityKind::Equation,
            name: Some(name.into()),
            source: None,
            classification,
        }
    }

    /// Replace the topic classifications, returning `self` for chaining.
    pub fn with_topics<I, S>(mut self, topics: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.classification.topics = topics.into_iter().map(Into::into).collect();
        self
    }

    /// Replace the project classifications, returning `self` for chaining.
    pub fn with_projects<I, S>(mut self, projects: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.classification.projects = projects.into_iter().map(Into::into).collect();
        self
    }

    /// Attach a source PDF path, relative to the entity's own directory.
    pub fn with_pdf(mut self, pdf: impl Into<String>) -> Self {
        let access = self.source.as_ref().map(|s| s.access).unwrap_or_default();
        let storage = self.source.as_ref().map(|s| s.storage).unwrap_or_default();
        let corpus = self.source.as_ref().and_then(|s| s.corpus.clone());
        let repo = self.source.as_ref().and_then(|s| s.repo.clone());
        self.source = Some(SourceRef {
            access,
            storage,
            pdf: Some(pdf.into()),
            corpus,
            repo,
        });
        self
    }

    /// Record the corpus repository the PDF is in ([`SourceRef::repo`]). A
    /// no-op without a `[source]`.
    pub fn with_repo(mut self, repo: impl Into<String>) -> Self {
        if let Some(source) = self.source.as_mut() {
            source.repo = Some(repo.into());
        }
        self
    }

    /// Mark this paper as the notes for standard-corpus document
    /// `corpus_id` ([`SourceRef::corpus`]). A no-op without a `[source]`.
    pub fn with_corpus(mut self, corpus_id: impl Into<String>) -> Self {
        if let Some(source) = self.source.as_mut() {
            source.corpus = Some(corpus_id.into());
        }
        self
    }

    /// Check the invariants §6 and §7 impose beyond what the type system does.
    ///
    /// - A paper must belong to at least one topic or project.
    /// - Only a paper may carry `[source]`.
    ///
    /// # Errors
    ///
    /// [`SchemaError::Unclassified`] or [`SchemaError::KindMismatch`].
    pub fn validate(&self) -> Result<(), SchemaError> {
        match self.kind {
            EntityKind::Paper => {
                if self.classification.is_empty() {
                    return Err(SchemaError::Unclassified {
                        id: self.id.clone(),
                    });
                }
                if let Some(source) = &self.source {
                    if source.storage == StorageMode::MainRepo && !source.access.is_committable() {
                        return Err(SchemaError::UnsafeStorage {
                            id: self.id.clone(),
                        });
                    }
                }
            }
            EntityKind::Topic | EntityKind::Project | EntityKind::Equation => {
                if self.source.is_some() {
                    return Err(SchemaError::KindMismatch {
                        id: self.id.clone(),
                        message: format!(
                            "a {:?} must not carry a [source] section — only a paper has one",
                            self.kind
                        ),
                    });
                }
            }
        }
        Ok(())
    }

    /// Read a `kovan.toml`'s text: the schema version is checked, the
    /// §6/§7 invariants are not (call [`validate`](Self::validate)), the
    /// same rule as the desktop's `EntityFiles::load`. The browser reads a
    /// library's entities through this (#2133); the desktop reads with its
    /// own `toml`, and `toml_parity` pins that the two agree.
    ///
    /// # Errors
    /// [`SchemaError::Toml`] or [`SchemaError::UnsupportedSchema`].
    pub fn from_toml(text: &str) -> Result<Self, SchemaError> {
        let config: Self = match toml_nostd::from_str(text) {
            Ok(c) => c,
            Err(e) => return Err(SchemaError::Toml { message: e.to_string() }),
        };
        if config.schema_version > SCHEMA_VERSION {
            return Err(SchemaError::UnsupportedSchema { found: config.schema_version, supported: SCHEMA_VERSION });
        }
        Ok(config)
    }
}
