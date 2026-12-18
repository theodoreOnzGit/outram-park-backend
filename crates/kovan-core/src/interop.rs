//! Flow 5, desktop <-> web interoperability (GitHub #2102, design
//! `docs/hexagonal-architecture.md` §5.1): the export manifest, the checks
//! a ZIP's entries must pass before anything is written, and the
//! three-way decision of a desktop re-import.
//!
//! Everything here is `no_std` and takes bytes, never paths: reading and
//! writing the ZIP and the files is the adapter's (`kovan::interop`), so
//! the desktop and a future web front end share these rules exactly.
//!
//! **One addition to §5.1** (2026-12-15): a `[[file]]` entry may carry
//! `base_sha256`, and the manifest a `[[removed]]` list. §5.1 makes the
//! manifest's `sha256` both the three-way base *and* the check every entry
//! must match, which cannot both hold once the web side has edited a file.
//! So `sha256` is what the entry holds now (checked), and `base_sha256` is
//! what it held in the export the edit started from (the base); a desktop
//! export, edited by no one, omits it and the base is `sha256`.

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use serde::{Deserialize, Serialize};

use crate::document::Revision;

/// The manifest's name inside the ZIP.
pub const MANIFEST: &str = "kovan-export.toml";
/// The manifest format this code writes and reads.
pub const FORMAT: u32 = 1;
/// At most this many entries in one ZIP (§5.1).
pub const MAX_ENTRIES: usize = 100_000;
/// At most this many uncompressed bytes in one ZIP, all entries together.
pub const MAX_TOTAL_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// At most this ratio of uncompressed to compressed size, per entry.
pub const MAX_RATIO: u64 = 100;

/// `kovan-export.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(crate = "serde")]
pub struct Manifest {
    /// [`FORMAT`].
    pub format: u32,
    /// When the export was made (ISO 8601, UTC).
    pub exported_at: String,
    /// The commit the files came from (desktop: `HEAD`; web: the commit of
    /// the export it imported); empty when there is none.
    pub source_commit: String,
    /// Every file in the ZIP, sorted by path.
    #[serde(default, rename = "file")]
    pub files: Vec<ManifestFile>,
    /// Files of the source export that the ZIP no longer holds.
    #[serde(default, rename = "removed")]
    pub removed: Vec<RemovedFile>,
    /// Submodules: referenced by commit, never copied.
    #[serde(default, rename = "submodule")]
    pub submodules: Vec<Submodule>,
    /// Standard-corpus documents referenced: never copied.
    #[serde(default, rename = "corpus_ref")]
    pub corpus_refs: Vec<CorpusRef>,
}

/// One file of the ZIP.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(crate = "serde")]
pub struct ManifestFile {
    /// `/`-separated, NFC, relative to the library root.
    pub path: String,
    /// The SHA-256 of the entry's bytes, lower-case hex.
    pub sha256: String,
    /// The SHA-256 the file had in the export this one was edited from;
    /// absent when it is unchanged since (module doc).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_sha256: Option<String>,
    /// Whether the file was added since that export (it has no base).
    #[serde(default, skip_serializing_if = "is_false")]
    pub added: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

impl ManifestFile {
    /// The three-way base: `None` for a file added since the export it
    /// came from; `base_sha256` when it was edited since; else `sha256`.
    pub fn base(&self) -> Option<&str> {
        if self.added {
            return None;
        }
        match &self.base_sha256 {
            Some(b) => Some(b),
            None => Some(&self.sha256),
        }
    }
}

/// A file the source export held and this ZIP does not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(crate = "serde")]
pub struct RemovedFile {
    /// Its path.
    pub path: String,
    /// Its SHA-256 in the source export.
    pub base_sha256: String,
}

/// A submodule, by path and recorded commit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(crate = "serde")]
pub struct Submodule {
    /// Its path in the library.
    pub path: String,
    /// The commit the library records for it.
    pub commit: String,
}

/// A standard-corpus document the library refers to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(crate = "serde")]
pub struct CorpusRef {
    /// Its citekey.
    pub citekey: String,
    /// The SHA-256 of its content; empty, and omitted from the TOML, when
    /// the exporting machine did not have the document (#2123; additive: a
    /// manifest that states it still loads).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sha256: String,
}

impl Manifest {
    /// The manifest as TOML.
    ///
    /// # Errors
    /// The serialiser's message (not expected for these plain types).
    pub fn to_toml(&self) -> Result<String, String> {
        match toml_nostd::to_string_pretty(self) {
            Ok(t) => Ok(t),
            Err(e) => Err(e.to_string()),
        }
    }

    /// A manifest from TOML, refused when its format is not [`FORMAT`].
    ///
    /// # Errors
    /// [`ImportError::Manifest`].
    pub fn from_toml(text: &str) -> Result<Self, ImportError> {
        let m: Self = match toml_nostd::from_str(text) {
            Ok(m) => m,
            Err(e) => return Err(ImportError::Manifest(e.to_string())),
        };
        if m.format != FORMAT {
            return Err(ImportError::Manifest(format!("format {} (this kovan reads {FORMAT})", m.format)));
        }
        Ok(m)
    }
}

/// The SHA-256 of `bytes`, lower-case hex: what the manifest records.
pub fn sha256_hex(bytes: &[u8]) -> String {
    Revision::of(bytes).to_string()
}

/// Why a ZIP is refused. Nothing is written when one is returned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportError {
    /// An entry's name is not a safe relative path.
    UnsafeName { name: String, reason: &'static str },
    /// A symbolic link entry.
    Symlink(String),
    /// Two entries with the same name after normalisation.
    Duplicate(String),
    /// Two entries whose names differ only by case.
    CaseClash(String, String),
    /// More than [`MAX_ENTRIES`] entries.
    TooManyEntries(usize),
    /// More than [`MAX_TOTAL_BYTES`] uncompressed.
    TooLarge(u64),
    /// An entry compressed more than [`MAX_RATIO`]:1.
    RatioBomb(String),
    /// No manifest, or one that does not parse or is of another format.
    Manifest(String),
    /// An entry's bytes do not match the manifest's hash.
    HashMismatch(String),
    /// The manifest lists a file the ZIP does not hold.
    MissingEntry(String),
    /// The ZIP holds a file the manifest does not list.
    Unlisted(String),
    /// No `kovan_root.toml`: not a kovan library.
    NotALibrary,
}

impl core::fmt::Display for ImportError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::UnsafeName { name, reason } => write!(f, "refusing entry {name:?}: {reason}"),
            Self::Symlink(n) => write!(f, "refusing entry {n:?}: a symbolic link"),
            Self::Duplicate(n) => write!(f, "refusing the ZIP: {n:?} appears twice"),
            Self::CaseClash(a, b) => write!(f, "refusing the ZIP: {a:?} and {b:?} differ only by case"),
            Self::TooManyEntries(n) => write!(f, "refusing the ZIP: {n} entries (at most {MAX_ENTRIES})"),
            Self::TooLarge(n) => write!(f, "refusing the ZIP: {n} bytes uncompressed (at most {MAX_TOTAL_BYTES})"),
            Self::RatioBomb(n) => write!(f, "refusing entry {n:?}: compressed more than {MAX_RATIO}:1"),
            Self::Manifest(m) => write!(f, "{MANIFEST}: {m}"),
            Self::HashMismatch(n) => write!(f, "refusing the ZIP: {n:?} does not match its hash in {MANIFEST}"),
            Self::MissingEntry(n) => write!(f, "refusing the ZIP: {MANIFEST} lists {n:?}, which it does not hold"),
            Self::Unlisted(n) => write!(f, "refusing the ZIP: {n:?} is not listed in {MANIFEST}"),
            Self::NotALibrary => write!(f, "refusing the ZIP: no kovan_root.toml, so not a kovan library"),
        }
    }
}

/// An entry name made safe, or why it cannot be: `\` becomes `/`; an
/// absolute path, a drive or UNC prefix, `..`, `.`, an empty component or
/// a name not in Unicode NFC is refused (refused rather than normalised,
/// so the name written is the name hashed).
///
/// # Errors
/// [`ImportError::UnsafeName`].
pub fn safe_entry_name(name: &str) -> Result<String, ImportError> {
    let refuse = |reason: &'static str| Err(ImportError::UnsafeName { name: name.to_string(), reason });
    let n = name.replace('\\', "/");
    if n.is_empty() {
        return refuse("empty");
    }
    if n.starts_with('/') {
        return refuse("an absolute path");
    }
    let b = n.as_bytes();
    if b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
        return refuse("a drive prefix");
    }
    for part in n.split('/') {
        match part {
            "" => return refuse("an empty path component"),
            "." | ".." => return refuse("a `.` or `..` component"),
            _ => {}
        }
    }
    if !unicode_normalization::is_nfc(&n) {
        return refuse("not in Unicode NFC");
    }
    Ok(n)
}

/// What the adapter knows about one ZIP entry before reading it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryMeta {
    /// The name as stored.
    pub name: String,
    /// Its uncompressed size, as the ZIP states it.
    pub size: u64,
    /// Its compressed size.
    pub compressed: u64,
    /// Whether it is a symbolic link.
    pub symlink: bool,
    /// Whether it is a directory entry (skipped).
    pub dir: bool,
}

/// Check every entry before any is read: the names (each
/// [`safe_entry_name`], no duplicates, no two differing only by case),
/// symbolic links, and the caps. Returns the safe names of the file
/// entries, in the ZIP's order.
///
/// # Errors
/// The first [`ImportError`] found.
pub fn check_entries(entries: &[EntryMeta]) -> Result<Vec<String>, ImportError> {
    if entries.len() > MAX_ENTRIES {
        return Err(ImportError::TooManyEntries(entries.len()));
    }
    let mut total: u64 = 0;
    let mut names: Vec<String> = Vec::new();
    let mut folded: BTreeMap<String, String> = BTreeMap::new();
    for e in entries {
        if e.symlink {
            return Err(ImportError::Symlink(e.name.clone()));
        }
        if e.dir {
            continue;
        }
        let name = match safe_entry_name(&e.name) {
            Ok(n) => n,
            Err(err) => return Err(err),
        };
        total = total.saturating_add(e.size);
        if total > MAX_TOTAL_BYTES {
            return Err(ImportError::TooLarge(total));
        }
        if e.size > e.compressed.max(1).saturating_mul(MAX_RATIO) {
            return Err(ImportError::RatioBomb(name));
        }
        match folded.get(&name.to_lowercase()) {
            Some(other) if *other == name => return Err(ImportError::Duplicate(name)),
            Some(other) => return Err(ImportError::CaseClash(other.clone(), name)),
            None => {
                folded.insert(name.to_lowercase(), name.clone());
            }
        }
        names.push(name);
    }
    Ok(names)
}

/// Check the files read from a ZIP against its manifest: every listed file
/// present with its hash, nothing unlisted, and `kovan_root.toml` among
/// them.
///
/// # Errors
/// The first [`ImportError`] found.
pub fn verify(manifest: &Manifest, files: &BTreeMap<String, Vec<u8>>) -> Result<(), ImportError> {
    let mut listed: BTreeMap<&str, &str> = BTreeMap::new();
    for f in &manifest.files {
        listed.insert(&f.path, &f.sha256);
    }
    for (path, bytes) in files {
        match listed.get(path.as_str()) {
            None => return Err(ImportError::Unlisted(path.clone())),
            Some(h) if *h != sha256_hex(bytes) => return Err(ImportError::HashMismatch(path.clone())),
            Some(_) => {}
        }
    }
    for f in &manifest.files {
        if !files.contains_key(&f.path) {
            return Err(ImportError::MissingEntry(f.path.clone()));
        }
    }
    if !files.contains_key("kovan_root.toml") {
        return Err(ImportError::NotALibrary);
    }
    Ok(())
}

/// What a desktop re-import does with one file (§5 table).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// The desktop already holds the ZIP's bytes: nothing to do.
    Same,
    /// Unchanged on the desktop, changed in the ZIP: take the ZIP's file.
    Take,
    /// Changed on the desktop, unchanged in the ZIP: keep the desktop's.
    Keep,
    /// New in the ZIP, absent on the desktop: add it.
    Add,
    /// Changed on both sides, differently, or one side deleted what the
    /// other changed: nothing is overwritten; the ZIP's version (if any)
    /// is set aside and reported.
    Conflict,
    /// Deleted in the ZIP, unchanged on the desktop: delete only after the
    /// user confirms.
    ConfirmDelete,
}

/// The three-way decision for one file: `base` is its hash in the export
/// the ZIP started from (`None`: not in it), `desktop` the file now
/// (`None`: absent), `zip` the ZIP's bytes (`None`: deleted in the ZIP).
pub fn decide(base: Option<&str>, desktop: Option<&[u8]>, zip: Option<&[u8]>) -> Decision {
    let d = desktop.map(sha256_hex);
    let z = zip.map(sha256_hex);
    match (base, d.as_deref(), z.as_deref()) {
        (_, Some(d), Some(z)) if d == z => Decision::Same,
        (_, None, None) => Decision::Same,
        (None, None, Some(_)) => Decision::Add,
        (None, Some(_), Some(_)) => Decision::Conflict,
        (Some(b), Some(d), Some(z)) => {
            if d == b {
                Decision::Take
            } else if z == b {
                Decision::Keep
            } else {
                Decision::Conflict
            }
        }
        // Deleted on the desktop: an unchanged ZIP file stays deleted.
        (Some(b), None, Some(z)) => {
            if z == b {
                Decision::Keep
            } else {
                Decision::Conflict
            }
        }
        (Some(b), Some(d), None) => {
            if d == b {
                Decision::ConfirmDelete
            } else {
                Decision::Conflict
            }
        }
        (None, Some(_), None) => Decision::Keep,
    }
}

/// The decision for every file a re-import concerns: each file the ZIP
/// holds and each the manifest lists as removed. `desktop` is the library's
/// bytes for those paths (absent paths left out). Sorted by path; files the
/// ZIP does not concern are never listed, so never touched.
pub fn plan_reimport(
    manifest: &Manifest,
    zip: &BTreeMap<String, Vec<u8>>,
    desktop: &BTreeMap<String, Vec<u8>>,
) -> Vec<(String, Decision)> {
    let mut out: Vec<(String, Decision)> = Vec::new();
    for f in &manifest.files {
        let z = zip.get(&f.path).map(Vec::as_slice);
        let d = desktop.get(&f.path).map(Vec::as_slice);
        out.push((f.path.clone(), decide(f.base(), d, z)));
    }
    for r in &manifest.removed {
        let d = desktop.get(&r.path).map(Vec::as_slice);
        out.push((r.path.clone(), decide(Some(&r.base_sha256), d, None)));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// `secs` since 1970-01-01 UTC as `YYYY-MM-DDTHH:MM:SSZ`, the form a
/// manifest's `exported_at` takes. Pure, so a browser (which has no system
/// clock in Rust) passes `Date.now() / 1000`. The arithmetic is
/// `kovan_notes::util::utc_now_iso8601`'s (Howard Hinnant's
/// `civil_from_days`), ported here because kovan-notes is not wasm-clean.
pub fn iso8601_utc(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let tod = secs % 86_400;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", tod / 3600, (tod % 3600) / 60, tod % 60)
}

/// The manifest of a ZIP re-exported after edits (#2133 step 3, the web
/// side of §5.1): `files` is everything the library holds now, `source` the
/// manifest of the ZIP it was opened from, `exported_at` when this export
/// is made. Pure: hashes are computed here, nothing is read.
///
/// Every file is measured against the **base**, the hash it had in the
/// desktop export the edits started from, which survives any number of
/// web export and reopen cycles:
/// - a file at its base carries just `sha256` (it reads as unchanged);
/// - a file that differs from its base carries `base_sha256`;
/// - a file with no base (new since the desktop export) is `added`;
/// - a file with a base that is gone is listed in `[[removed]]`; a file
///   added and then removed again is not mentioned at all.
///
/// `source_commit`, the submodules and the corpus references are copied
/// from `source`, so a desktop re-import three-ways against the right
/// commit. Exporting an unedited library gives `source` back apart from
/// `exported_at`.
pub fn edited_manifest(source: &Manifest, files: &BTreeMap<String, Vec<u8>>, exported_at: &str) -> Manifest {
    // The base of every path the source knows: `None` for one it added.
    let mut bases: BTreeMap<&str, Option<&str>> = BTreeMap::new();
    for f in &source.files {
        bases.insert(&f.path, f.base());
    }
    for r in &source.removed {
        bases.insert(&r.path, Some(&r.base_sha256));
    }
    let mut out = Vec::with_capacity(files.len());
    for (path, bytes) in files {
        let sha256 = sha256_hex(bytes);
        let entry = match bases.get(path.as_str()) {
            Some(Some(base)) if *base == sha256 => ManifestFile { path: path.clone(), sha256, base_sha256: None, added: false },
            Some(Some(base)) => ManifestFile { path: path.clone(), sha256, base_sha256: Some((*base).to_string()), added: false },
            Some(None) | None => ManifestFile { path: path.clone(), sha256, base_sha256: None, added: true },
        };
        out.push(entry);
    }
    let mut removed = Vec::new();
    for (path, base) in &bases {
        if let (Some(base), false) = (base, files.contains_key(*path)) {
            removed.push(RemovedFile { path: (*path).to_string(), base_sha256: (*base).to_string() });
        }
    }
    Manifest {
        format: FORMAT,
        exported_at: exported_at.to_string(),
        source_commit: source.source_commit.clone(),
        files: out,
        removed,
        submodules: source.submodules.clone(),
        corpus_refs: source.corpus_refs.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn meta(name: &str, size: u64, compressed: u64) -> EntryMeta {
        EntryMeta { name: name.into(), size, compressed, symlink: false, dir: false }
    }

    /// Methodology: the §5.1 refusals, one name each; and the names that
    /// must pass (a nested path, a Windows separator normalised).
    #[test]
    fn unsafe_names_are_refused() {
        for bad in ["/etc/passwd", "../x", "a/../b", "a//b", "./a", "C:/x", "c:\\x", "", "\\\\server\\share\\x", "e\u{301}.md"] {
            assert!(matches!(safe_entry_name(bad), Err(ImportError::UnsafeName { .. })), "{bad:?}");
        }
        assert_eq!(safe_entry_name("papers/a/b.md"), Ok("papers/a/b.md".into()));
        assert_eq!(safe_entry_name("papers\\a.md"), Ok("papers/a.md".into()));
        assert_eq!(safe_entry_name("\u{e9}.md"), Ok("\u{e9}.md".into()), "NFC é passes");
    }

    /// Methodology: a symlink, a duplicate, a case clash, a ratio bomb, an
    /// oversize total and too many entries are each refused; a directory
    /// entry is skipped.
    #[test]
    fn entries_are_checked_before_reading() {
        let mut link = meta("a", 1, 1);
        link.symlink = true;
        assert_eq!(check_entries(&[link]), Err(ImportError::Symlink("a".into())));
        assert_eq!(check_entries(&[meta("a", 1, 1), meta("a", 1, 1)]), Err(ImportError::Duplicate("a".into())));
        assert_eq!(check_entries(&[meta("A.md", 1, 1), meta("a.md", 1, 1)]), Err(ImportError::CaseClash("A.md".into(), "a.md".into())));
        assert_eq!(check_entries(&[meta("bomb", 101, 1)]), Err(ImportError::RatioBomb("bomb".into())));
        assert!(check_entries(&[meta("ok", 100, 1)]).is_ok(), "exactly 100:1 passes");
        let big = [meta("a", MAX_TOTAL_BYTES, MAX_TOTAL_BYTES), meta("b", 1, 1)];
        assert_eq!(check_entries(&big), Err(ImportError::TooLarge(MAX_TOTAL_BYTES + 1)));
        let many: Vec<EntryMeta> = (0..=MAX_ENTRIES).map(|i| meta(&format!("f{i}"), 0, 0)).collect();
        assert_eq!(check_entries(&many), Err(ImportError::TooManyEntries(MAX_ENTRIES + 1)));
        let mut dir = meta("d/", 0, 0);
        dir.dir = true;
        assert_eq!(check_entries(&[dir, meta("d/x", 1, 1)]), Ok(vec!["d/x".into()]));
    }

    fn manifest(files: &[(&str, &[u8])]) -> Manifest {
        Manifest {
            format: FORMAT,
            exported_at: "2026-12-15T00:00:00Z".into(),
            source_commit: String::new(),
            files: files.iter().map(|(p, b)| ManifestFile { path: (*p).into(), sha256: sha256_hex(b), base_sha256: None, added: false }).collect(),
            removed: Vec::new(),
            submodules: vec![Submodule { path: "corpus/open".into(), commit: "a".repeat(40) }],
            corpus_refs: vec![CorpusRef { citekey: "njoy2016".into(), sha256: "0".repeat(64) }],
        }
    }

    /// Methodology: a manifest survives TOML both ways; another format is
    /// refused; a hash mismatch, a missing and an unlisted entry, and a ZIP
    /// without `kovan_root.toml`, are each refused.
    #[test]
    fn the_manifest_round_trips_and_is_checked() {
        let m = manifest(&[("kovan_root.toml", b"r"), ("a.md", b"A")]);
        let text = m.to_toml().unwrap();
        assert_eq!(Manifest::from_toml(&text), Ok(m.clone()));
        assert!(matches!(Manifest::from_toml(&text.replace("format = 1", "format = 2")), Err(ImportError::Manifest(_))));
        let files: BTreeMap<String, Vec<u8>> = [("kovan_root.toml".into(), b"r".to_vec()), ("a.md".into(), b"A".to_vec())].into();
        assert_eq!(verify(&m, &files), Ok(()));
        let mut bad = files.clone();
        bad.insert("a.md".into(), b"B".to_vec());
        assert_eq!(verify(&m, &bad), Err(ImportError::HashMismatch("a.md".into())));
        let mut extra = files.clone();
        extra.insert("x.md".into(), Vec::new());
        assert_eq!(verify(&m, &extra), Err(ImportError::Unlisted("x.md".into())));
        let mut missing = files.clone();
        missing.remove("a.md");
        assert_eq!(verify(&m, &missing), Err(ImportError::MissingEntry("a.md".into())));
        let no_root = manifest(&[("a.md", b"A")]);
        let only_a: BTreeMap<String, Vec<u8>> = [("a.md".into(), b"A".to_vec())].into();
        assert_eq!(verify(&no_root, &only_a), Err(ImportError::NotALibrary));
    }

    /// Methodology: the §5 three-way table, one assertion per row, plus the
    /// cases the table leaves out (both sides equal; deleted on the
    /// desktop; deleted in the ZIP but changed on the desktop).
    #[test]
    fn the_three_way_table() {
        let b = sha256_hex(b"base");
        let base = Some(b.as_str());
        let (old, mine, theirs, other): (&[u8], &[u8], &[u8], &[u8]) = (b"base", b"mine", b"theirs", b"other");
        assert_eq!(decide(base, Some(old), Some(theirs)), Decision::Take, "unchanged | changed");
        assert_eq!(decide(base, Some(mine), Some(old)), Decision::Keep, "changed | unchanged");
        assert_eq!(decide(base, Some(mine), Some(other)), Decision::Conflict, "changed | changed differently");
        assert_eq!(decide(None, None, Some(theirs)), Decision::Add, "absent | new");
        assert_eq!(decide(base, Some(old), None), Decision::ConfirmDelete, "unchanged | deleted");
        assert_eq!(decide(base, Some(mine), Some(mine)), Decision::Same, "both changed the same way");
        assert_eq!(decide(base, None, Some(old)), Decision::Keep, "deleted on the desktop, unchanged in the ZIP");
        assert_eq!(decide(base, None, Some(theirs)), Decision::Conflict, "deleted on the desktop, changed in the ZIP");
        assert_eq!(decide(base, Some(mine), None), Decision::Conflict, "changed on the desktop, deleted in the ZIP");
        assert_eq!(decide(None, Some(mine), Some(theirs)), Decision::Conflict, "added on both sides differently");
    }

    /// Methodology: a re-import planned over a ZIP edited after export
    /// (`base_sha256` set), a file added in the ZIP, a removed one, and a
    /// desktop file the ZIP does not mention (never listed).
    #[test]
    fn a_reimport_is_planned_per_file() {
        let mut m = manifest(&[("kovan_root.toml", b"r"), ("a.md", b"A2"), ("new.md", b"N")]);
        m.files[1].base_sha256 = Some(sha256_hex(b"A"));
        m.files[2].added = true;
        m.removed.push(RemovedFile { path: "old.md".into(), base_sha256: sha256_hex(b"O") });
        let zip: BTreeMap<String, Vec<u8>> =
            [("kovan_root.toml".into(), b"r".to_vec()), ("a.md".into(), b"A2".to_vec()), ("new.md".into(), b"N".to_vec())].into();
        let desktop: BTreeMap<String, Vec<u8>> = [
            ("kovan_root.toml".into(), b"r".to_vec()),
            ("a.md".into(), b"A".to_vec()),
            ("old.md".into(), b"O".to_vec()),
            ("mine.md".into(), b"M".to_vec()),
        ]
        .into();
        assert_eq!(
            plan_reimport(&m, &zip, &desktop),
            vec![
                ("a.md".into(), Decision::Take),
                ("kovan_root.toml".into(), Decision::Same),
                ("new.md".into(), Decision::Add),
                ("old.md".into(), Decision::ConfirmDelete),
            ]
        );
    }

    /// Methodology (#2133 step 3): a desktop export edited on the web side
    /// (one file changed, one added, one removed), re-exported, then
    /// reopened and edited again. Pass: each file is marked against the
    /// desktop export's hash, not the intermediate export's; a file
    /// changed back to its base reads as unchanged; a file added then
    /// removed is not mentioned; an unedited library gives the source
    /// manifest back; and the desktop's three-way plan reads the result
    /// as Take, Add and ConfirmDelete.
    #[test]
    fn an_edited_library_is_marked_against_the_desktop_export() {
        let mut source = manifest(&[("kovan_root.toml", b"r"), ("a.md", b"A"), ("b.md", b"B"), ("c.md", b"C")]);
        source.files.sort_by(|a, b| a.path.cmp(&b.path)); // as an export writes it
        let mut files: BTreeMap<String, Vec<u8>> =
            [("kovan_root.toml", b"r"), ("a.md", b"A"), ("b.md", b"B"), ("c.md", b"C")].iter().map(|(p, b)| ((*p).into(), b.to_vec())).collect();
        let same = edited_manifest(&source, &files, &source.exported_at);
        assert_eq!(same, source, "nothing edited: the source manifest");

        files.insert("a.md".into(), b"A2".to_vec());
        files.insert("new.md".into(), b"N".to_vec());
        files.remove("c.md");
        let first = edited_manifest(&source, &files, "2026-12-18T00:00:00Z");
        verify(&first, &files).unwrap();
        let a = first.files.iter().find(|f| f.path == "a.md").unwrap();
        assert_eq!((a.base_sha256.as_deref(), a.added), (Some(sha256_hex(b"A").as_str()), false));
        assert!(first.files.iter().find(|f| f.path == "new.md").unwrap().added);
        assert_eq!(first.removed, vec![RemovedFile { path: "c.md".into(), base_sha256: sha256_hex(b"C") }]);
        assert_eq!((first.source_commit.clone(), first.submodules.clone(), first.corpus_refs.clone()), (source.source_commit.clone(), source.submodules.clone(), source.corpus_refs.clone()));

        // Reopened and edited again: still measured against the desktop's.
        files.insert("a.md".into(), b"A3".to_vec());
        files.insert("b.md".into(), b"B2".to_vec());
        files.insert("b.md".into(), b"B".to_vec()); // changed back
        files.remove("new.md");
        let second = edited_manifest(&first, &files, "2026-12-18T01:00:00Z");
        let a = second.files.iter().find(|f| f.path == "a.md").unwrap();
        assert_eq!(a.base_sha256.as_deref(), Some(sha256_hex(b"A").as_str()));
        assert_eq!(second.files.iter().find(|f| f.path == "b.md").unwrap().base_sha256, None, "back at its base");
        assert!(second.files.iter().all(|f| f.path != "new.md") && second.removed.iter().all(|r| r.path != "new.md"), "added then removed: not mentioned");
        assert_eq!(second.removed.len(), 1);

        // The desktop, unchanged since its export, reads it as intended.
        let desktop: BTreeMap<String, Vec<u8>> =
            [("kovan_root.toml", b"r"), ("a.md", b"A"), ("b.md", b"B"), ("c.md", b"C")].iter().map(|(p, b)| ((*p).into(), b.to_vec())).collect();
        files.insert("new.md".into(), b"N".to_vec());
        let third = edited_manifest(&second, &files, "2026-12-18T02:00:00Z");
        let plan = plan_reimport(&third, &files, &desktop);
        let of = |p: &str| plan.iter().find(|(q, _)| q == p).map(|(_, d)| d.clone());
        assert_eq!(of("a.md"), Some(Decision::Take));
        assert_eq!(of("b.md"), Some(Decision::Same));
        assert_eq!(of("new.md"), Some(Decision::Add));
        assert_eq!(of("c.md"), Some(Decision::ConfirmDelete));
    }


    /// Methodology: known instants, from the epoch, a leap day and a time
    /// late in the day. Pass: the ISO 8601 strings `date -u` gives.
    #[test]
    fn export_times_read_as_iso8601() {
        assert_eq!(iso8601_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso8601_utc(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(iso8601_utc(1_797_551_999), "2026-12-17T23:59:59Z");
    }

}
