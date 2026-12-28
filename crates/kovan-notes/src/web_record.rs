// SPDX-License-Identifier: AGPL-3.0-only
//! Website records after they are saved: listing them, and the PDFs and
//! further addresses attached to one.
//!
//! A website record is what [`crate::web_citation::save`] writes (and what a
//! Zotero web page with no attachment imports as): a paper whose
//! `kovan.toml` names no PDF and no corpus document, with `url` and
//! `urldate` in its BibTeX entry. Nothing here fetches anything or changes
//! the record itself.
//!
//! **Attachments** live in their own file, `attachments.toml`, beside the
//! paper's `kovan.toml`. It is a new file, so no existing format changes,
//! and an older kovan neither reads nor rewrites it. An attached PDF is
//! **referenced where it is**, never copied, moved or downloaded; its
//! SHA-256 records which file it was.

use std::path::{Path, PathBuf};

use kovan_literature::parse_bib_entries;
use serde::{Deserialize, Serialize};

use crate::entity::{Access, EntityConfig, EntityFiles as _};
use crate::ingest::IngestError;
use crate::root::KovanRoot;
use crate::web_citation::is_web_url;

/// The attachments file in a paper's folder.
pub const ATTACHMENTS_FILE: &str = "attachments.toml";

/// One website record, as the library holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebRecord {
    /// The paper's citekey.
    pub citekey: String,
    /// Title; empty only if the bibliography entry has none.
    pub title: String,
    /// Author or organisation; empty when unknown.
    pub author: String,
    /// The address cited.
    pub url: String,
    /// When it was read: the full time from the notes' `Accessed:` line,
    /// else the entry's `urldate`.
    pub accessed: String,
    /// Publication date as recorded; empty when the page gave none.
    pub published: String,
    /// Open or Proprietary.
    pub access: Access,
}

/// A PDF associated with a record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(crate = "serde")]
pub struct AttachedPdf {
    /// Relative to the paper's folder when inside the library, else
    /// absolute.
    pub path: String,
    /// Lowercase hex SHA-256 of the file when it was attached.
    pub sha256: String,
    /// When it was attached, UTC.
    pub added: String,
    /// Where it was obtained, when the researcher gave an address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_url: Option<String>,
}

/// A further address of a record (a second page, an archived copy).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(crate = "serde")]
pub struct LinkedUrl {
    /// An `http`/`https` address.
    pub url: String,
    /// What it is; may be empty.
    #[serde(default)]
    pub label: String,
    /// When it was added, UTC.
    pub added: String,
}

/// The contents of `attachments.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(crate = "serde")]
pub struct Attachments {
    /// PDFs, in the order attached.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pdf: Vec<AttachedPdf>,
    /// Further addresses, in the order added.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub url: Vec<LinkedUrl>,
}

/// Why attachments could not be read or changed; nothing was written.
#[derive(Debug)]
pub enum AttachError {
    /// There is no paper of that citekey.
    NoRecord(String),
    /// The file does not start as a PDF does.
    NotPdf(PathBuf),
    /// Not an `http`/`https` address.
    Url,
    /// Already attached to this record.
    Already,
    /// The attachments file is not the TOML expected. It is left as it is.
    Unreadable(PathBuf, String),
    /// A file could not be read or written.
    Io(PathBuf, std::io::Error),
}

impl std::fmt::Display for AttachError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoRecord(k) => write!(f, "there is no record {k}"),
            Self::NotPdf(p) => write!(f, "{} is not a PDF", p.display()),
            Self::Url => write!(f, "the address must be an http or https one, without a user name or password"),
            Self::Already => write!(f, "already attached"),
            Self::Unreadable(p, e) => write!(f, "{} cannot be read: {e}", p.display()),
            Self::Io(p, e) => write!(f, "{}: {e}", p.display()),
        }
    }
}

/// Every website record in the library, by citekey order.
///
/// # Errors
///
/// The bibliography cannot be read or is not BibTeX. A library with none
/// has no records.
pub fn list(root: &KovanRoot) -> Result<Vec<WebRecord>, IngestError> {
    let path = root.bibliography_path();
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(source) => return Err(IngestError::Io { path, source }),
    };
    let entries = match parse_bib_entries(&text) {
        Ok(e) => e,
        Err(e) => return Err(IngestError::Bib { path, message: format!("{e:?}") }),
    };
    let mut out = Vec::new();
    for e in entries {
        let field = |k: &str| e.fields.get(k).cloned().unwrap_or_default();
        let (url, urldate) = (field("url"), field("urldate"));
        if !is_web_url(&url) || urldate.is_empty() {
            continue;
        }
        let dir = root.paper_dir(&e.cite_key);
        // An entry with no paper folder is only a bibliography line.
        let config = match EntityConfig::load(&dir) {
            Ok(c) => c,
            Err(_) => continue,
        };
        let access = match config.source {
            Some(s) if s.pdf.is_some() || s.corpus.is_some() => continue,
            Some(s) => s.access,
            None => Access::default(),
        };
        let unbrace = |s: String| s.replace(['{', '}'], "");
        out.push(WebRecord {
            accessed: accessed_in_notes(&root.paper_markdown(&e.cite_key)).unwrap_or(urldate),
            title: unbrace(field("title")),
            author: unbrace(field("author")),
            published: field("date"),
            citekey: e.cite_key.clone(),
            url,
            access,
        });
    }
    out.sort_by(|a, b| a.citekey.cmp(&b.citekey));
    Ok(out)
}

/// The access time the notes file records, if it can be read.
fn accessed_in_notes(notes: &Path) -> Option<String> {
    let text = match std::fs::read_to_string(notes) {
        Ok(t) => t,
        Err(_) => return None,
    };
    text.lines().find_map(|l| l.strip_prefix("- Accessed: ").map(|t| t.trim().to_string()))
}

/// The paper folder of `citekey`, which must exist.
fn record_dir(root: &KovanRoot, citekey: &str) -> Result<PathBuf, AttachError> {
    let dir = root.paper_dir(citekey);
    if dir.join(crate::entity::ENTITY_MARKER).is_file() {
        Ok(dir)
    } else {
        Err(AttachError::NoRecord(citekey.to_string()))
    }
}

/// The record's attachments; none when it has no attachments file.
///
/// # Errors
///
/// [`AttachError`] when the record is missing or the file is unreadable.
pub fn attachments(root: &KovanRoot, citekey: &str) -> Result<Attachments, AttachError> {
    let path = match record_dir(root, citekey) {
        Ok(d) => d.join(ATTACHMENTS_FILE),
        Err(e) => return Err(e),
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Attachments::default()),
        Err(e) => return Err(AttachError::Io(path, e)),
    };
    match toml::from_str(&text) {
        Ok(a) => Ok(a),
        Err(e) => Err(AttachError::Unreadable(path, e.to_string())),
    }
}

/// Write `a` as the record's attachments, through a temporary file so a
/// failed write leaves the old one.
fn store(dir: &Path, a: &Attachments) -> Result<(), AttachError> {
    let path = dir.join(ATTACHMENTS_FILE);
    let text = match toml::to_string_pretty(a) {
        Ok(t) => t,
        Err(e) => return Err(AttachError::Unreadable(path, e.to_string())),
    };
    let tmp = dir.join(format!("{ATTACHMENTS_FILE}.tmp"));
    if let Err(e) = std::fs::write(&tmp, text) {
        return Err(AttachError::Io(tmp, e));
    }
    match std::fs::rename(&tmp, &path) {
        Ok(()) => Ok(()),
        Err(e) => Err(AttachError::Io(path, e)),
    }
}

/// Attach the PDF at `pdf` to `citekey`, where it is: nothing is copied or
/// fetched. The same content is not attached twice.
///
/// # Errors
///
/// [`AttachError`]; nothing is written then.
pub fn attach_pdf(root: &KovanRoot, citekey: &str, pdf: &Path, source_url: Option<&str>) -> Result<(), AttachError> {
    let mut all = match attachments(root, citekey) {
        Ok(a) => a,
        Err(e) => return Err(e),
    };
    let source_url = source_url.map(str::trim).filter(|u| !u.is_empty());
    if source_url.is_some_and(|u| !is_web_url(u)) {
        return Err(AttachError::Url);
    }
    let mut head = [0u8; 4];
    let read = std::fs::File::open(pdf).and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head));
    match read {
        Ok(()) if head == *b"%PDF" => {}
        Ok(()) => return Err(AttachError::NotPdf(pdf.to_path_buf())),
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Err(AttachError::NotPdf(pdf.to_path_buf())),
        Err(e) => return Err(AttachError::Io(pdf.to_path_buf(), e)),
    }
    let sha256 = match crate::fingerprint::sha256_file(pdf) {
        Ok(s) => s,
        Err(e) => return Err(AttachError::Io(pdf.to_path_buf(), e)),
    };
    if all.pdf.iter().any(|p| p.sha256 == sha256) {
        return Err(AttachError::Already);
    }
    let dir = root.paper_dir(citekey);
    all.pdf.push(AttachedPdf {
        path: stored_path(root, &dir, pdf),
        sha256,
        added: crate::util::utc_now_iso8601(),
        source_url: source_url.map(str::to_string),
    });
    store(&dir, &all)
}

/// Add a further address to `citekey`.
///
/// # Errors
///
/// [`AttachError`]; nothing is written then.
pub fn add_url(root: &KovanRoot, citekey: &str, url: &str, label: &str) -> Result<(), AttachError> {
    let mut all = match attachments(root, citekey) {
        Ok(a) => a,
        Err(e) => return Err(e),
    };
    let url = url.trim();
    if !is_web_url(url) {
        return Err(AttachError::Url);
    }
    let same = crate::web_citation::url_identity(url);
    if all.url.iter().any(|u| crate::web_citation::url_identity(&u.url) == same) {
        return Err(AttachError::Already);
    }
    all.url.push(LinkedUrl { url: url.to_string(), label: label.trim().to_string(), added: crate::util::utc_now_iso8601() });
    store(&root.paper_dir(citekey), &all)
}

/// How `pdf` is written down: relative to `dir` when it is inside the
/// library (so the library stays relocatable), else absolute.
fn stored_path(root: &KovanRoot, dir: &Path, pdf: &Path) -> String {
    let canon = |p: &Path| dunce::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let (pdf, dir, base) = (canon(pdf), canon(dir), canon(root.path()));
    let text = |p: &Path| p.to_string_lossy().replace('\\', "/");
    match (pdf.strip_prefix(&base), dir.strip_prefix(&base)) {
        (Ok(inside), Ok(from)) => {
            let mut rel: PathBuf = from.components().map(|_| "..").collect();
            rel.push(inside);
            text(&rel)
        }
        _ => pdf.to_string_lossy().into_owned(),
    }
}

/// Where the attached PDF is now, if it is there.
pub fn locate(root: &KovanRoot, citekey: &str, pdf: &AttachedPdf) -> Option<PathBuf> {
    // `join` leaves an absolute path as it is.
    let path = root.paper_dir(citekey).join(&pdf.path);
    match dunce::canonicalize(&path) {
        Ok(p) if p.is_file() => Some(p),
        Ok(_) | Err(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web_citation::{PageMetadata, WebCitation};

    fn library() -> (tempfile::TempDir, KovanRoot, String) {
        let d = tempfile::tempdir().expect("tempdir");
        let root = KovanRoot::create(d.path(), crate::root::RootConfig::new("t", "T"), false).expect("root");
        let mut c = WebCitation::from_page(
            "https://ocw.mit.edu/courses/22-05",
            "https://ocw.mit.edu/courses/22-05",
            "2026-12-28T08:00:00Z",
            &PageMetadata::default(),
        );
        c.title = "Neutron Science and Reactor Physics".into();
        c.publisher = "MIT OpenCourseWare".into();
        c.citekey = c.suggested_citekey();
        let key = crate::web_citation::save(&root, &c).expect("saved");
        (d, root, key)
    }

    /// A saved citation is listed with its address and full access time; a
    /// paper with a PDF is not a website record.
    #[test]
    fn a_saved_website_is_listed_and_a_pdf_paper_is_not() {
        let (_d, root, key) = library();
        let records = list(&root).expect("list");
        assert_eq!(records.len(), 1);
        let r = &records[0];
        assert_eq!((r.citekey.as_str(), r.url.as_str()), (key.as_str(), "https://ocw.mit.edu/courses/22-05"));
        assert_eq!(r.accessed, "2026-12-28T08:00:00Z");
        assert_eq!(r.title, "Neutron Science and Reactor Physics");
        assert_eq!(r.published, "", "none given, none invented");

        let dir = root.paper_dir(&key);
        let mut config = EntityConfig::load(&dir).expect("config");
        config = config.with_pdf("x.pdf");
        config.save(&dir).expect("save");
        assert!(list(&root).expect("list").is_empty());
    }

    /// Several PDFs and addresses attach to one record: relative inside the
    /// library, absolute outside, never copied; the same content, a non-PDF
    /// and a bad address are refused with nothing written; the record's own
    /// files stay byte-identical.
    #[test]
    fn several_pdfs_attach_to_one_record_without_touching_it() {
        let (_d, root, key) = library();
        let dir = root.paper_dir(&key);
        let record = |f: &Path| std::fs::read(f).expect("read");
        let before = (record(&dir.join(crate::entity::ENTITY_MARKER)), record(&root.paper_markdown(&key)), record(&root.bibliography_path()));

        let inside = root.path().join("lecture.pdf");
        std::fs::write(&inside, b"%PDF-1 lecture").expect("write");
        let outside_dir = tempfile::tempdir().expect("tempdir");
        let outside = outside_dir.path().join("maths.pdf");
        std::fs::write(&outside, b"%PDF-1 maths").expect("write");
        attach_pdf(&root, &key, &inside, Some("https://ocw.mit.edu/l.pdf")).expect("attach");
        attach_pdf(&root, &key, &outside, None).expect("attach");
        add_url(&root, &key, "https://web.archive.org/web/1/x", "archive").expect("url");

        let a = attachments(&root, &key).expect("read back");
        assert_eq!(a.pdf.len(), 2);
        assert!(a.pdf[0].path.starts_with("..") && a.pdf[0].path.ends_with("lecture.pdf"), "{}", a.pdf[0].path);
        assert!(Path::new(&a.pdf[1].path).is_absolute());
        assert_eq!(a.pdf[0].source_url.as_deref(), Some("https://ocw.mit.edu/l.pdf"));
        assert_eq!(locate(&root, &key, &a.pdf[0]), Some(dunce::canonicalize(&inside).expect("canon")));
        assert!(locate(&root, &key, &a.pdf[1]).is_some());

        let written = record(&dir.join(ATTACHMENTS_FILE));
        let copy = root.path().join("copy.pdf");
        std::fs::copy(&inside, &copy).expect("copy");
        assert!(matches!(attach_pdf(&root, &key, &copy, None), Err(AttachError::Already)));
        let text = root.path().join("a.txt");
        std::fs::write(&text, b"hi").expect("write");
        assert!(matches!(attach_pdf(&root, &key, &text, None), Err(AttachError::NotPdf(_))));
        assert!(matches!(add_url(&root, &key, "file:///etc/passwd", ""), Err(AttachError::Url)));
        assert!(matches!(add_url(&root, &key, "http://web.archive.org/web/1/x", ""), Err(AttachError::Already)));
        assert!(matches!(add_url(&root, "nobody", "https://e.org", ""), Err(AttachError::NoRecord(_))));
        assert_eq!(record(&dir.join(ATTACHMENTS_FILE)), written, "refusals write nothing");

        std::fs::remove_file(&inside).expect("remove");
        assert_eq!(locate(&root, &key, &a.pdf[0]), None, "a moved file is reported, the entry kept");
        let after = (record(&dir.join(crate::entity::ENTITY_MARKER)), record(&root.paper_markdown(&key)), record(&root.bibliography_path()));
        assert_eq!(before, after);

        std::fs::write(dir.join(ATTACHMENTS_FILE), "not [ toml").expect("write");
        assert!(matches!(add_url(&root, &key, "https://e.org", ""), Err(AttachError::Unreadable(..))));
        assert_eq!(record(&dir.join(ATTACHMENTS_FILE)), b"not [ toml", "never overwritten");
    }

    /// The record takes part in the research workflows as any paper does:
    /// a Craft Report citing it exports its address and access date, and it
    /// can be filed under a concept.
    #[test]
    fn a_website_record_is_cited_and_filed_like_any_paper() {
        use crate::report::{apply, bibliography, create, doc_key};
        use kovan_core::research::report::ReportCommand;
        use kovan_core::artifact::relation::RelationKind;
        use kovan_core::research::report::{Preset, Section};
        let (_d, root, key) = library();
        let now = "2026-12-28T00:00:00Z";
        let slug = create(&root, "Refs", Preset::ScientificJournal, now).expect("create");
        let node = match apply(&root, ReportCommand::AddNode { doc: doc_key(&slug), parent: None, section: Section::Narrative, heading: "Claim".into(), body: String::new(), stance: None, now: now.into() }) {
            Ok(Some(id)) => id,
            other => panic!("{other:?}"),
        };
        apply(&root, ReportCommand::Link { doc: doc_key(&slug), from: node, target: format!("paper:{key}"), kind: RelationKind::Supports, now: now.into() }).expect("link");
        let report = crate::report::load(&root, &slug).expect("load");
        let bib = bibliography(&root, &report).expect("bibliography");
        assert!(bib.unresolved.is_empty(), "{:?}", bib.unresolved);
        assert!(bib.bibtex.contains("https://ocw.mit.edu/courses/22-05") && bib.bibtex.contains("urldate") && bib.bibtex.contains("2026-12-28"), "{}", bib.bibtex);

        let dir = root.paper_dir(&key);
        let config = EntityConfig::load(&dir).expect("config").with_topics(["htgrs"]);
        config.save(&dir).expect("file under a concept");
        assert!(crate::index::KnowledgeIndex::rebuild(&root).has_paper(&key));
        assert_eq!(list(&root).expect("list").len(), 1, "filing it keeps it a website record");
    }
}
