//! Flow 5's desktop adapter (GitHub #2102, design
//! `kovan-core/docs/hexagonal-architecture.md` §5.1): a kovan library
//! exported as a ZIP, and a ZIP re-imported into a library.
//!
//! The rules (manifest, safe names, caps, hashes, the three-way table) are
//! `kovan_core::interop`'s; this module reads and writes the files and the
//! ZIP, and sends every authored change through the one writer
//! ([`crate::research_store`]), so an import is staleness-checked and
//! recoverable like any edit.
//!
//! **Binary files** (a PDF, a dataset) the import takes or adds are written
//! through the same writer, in the same change set as the text files
//! ([`kovan_core::workspace::BinaryChange`], #2123, maintainer decision
//! 2026-12-16: journalled by hash). ~~They were set aside under
//! `.kovan/import/<id>/` and never written, because the change set carried
//! only text.~~ CORRECTED 2026-12-16.
//!
//! **Deletions** (#2124, maintainer decision 2026-12-16, journal format 2):
//! a file deleted in the ZIP and unchanged here is listed, and deleted only
//! when the caller confirms ([`reimport_with`], `kovan-cli import-zip
//! --confirm-deletions`), through the same writer and change set
//! ([`kovan_core::workspace::DeleteChange`]): a file changed since it was
//! read refuses the whole import. ~~Deletions are listed, not made: the
//! change set has no delete.~~ CORRECTED 2026-12-16.
//!
//! - ~~**`[[corpus_ref]]` is written empty**: no existing code names the
//!   standard-corpus documents a library refers to by citekey and hash.~~
//!   CORRECTED 2026-12-16 (#2123): [`corpus_refs`] defines and lists them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use kovan_core::command::ResearchCommand;
use kovan_core::document::Revision;
use kovan_core::interop::{
    plan_reimport, sha256_hex, CorpusRef, Decision, Manifest, ManifestFile, Submodule, FORMAT,
};
use kovan_core::workspace::{BinaryChange, ChangeSet, DeleteChange, DocKey, FileChange};

/// The derived folder an import sets files aside in, under the library.
pub const IMPORT_DIR: &str = ".kovan/import";

/// The library's tracked files (working-tree bytes, sorted by path) and
/// submodules, from its git index; `.kovan/` is left out. A tracked file
/// missing from the working tree is left out too: it is not there to
/// export.
fn tracked(root: &Path) -> Result<(BTreeMap<String, Vec<u8>>, Vec<Submodule>, String), String> {
    let repo = match gix::open(root) {
        Ok(r) => r,
        Err(e) => return Err(format!("{}: not a git repository: {e}", root.display())),
    };
    let index = match repo.open_index() {
        Ok(i) => i,
        Err(e) => return Err(format!("{}: cannot read the git index: {e}", root.display())),
    };
    let head = match repo.head_id() {
        Ok(id) => id.detach().to_string(),
        Err(_) => String::new(),
    };
    let mut files = BTreeMap::new();
    let mut submodules = Vec::new();
    for e in index.entries() {
        let path = e.path(&index).to_string();
        if path.starts_with(".kovan/") {
            continue;
        }
        if e.mode == gix::index::entry::Mode::COMMIT {
            submodules.push(Submodule { path, commit: e.id.to_string() });
            continue;
        }
        match std::fs::read(root.join(&path)) {
            Ok(bytes) => {
                files.insert(path, bytes);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{path}: {e}")),
        }
    }
    submodules.sort_by(|a, b| a.path.cmp(&b.path));
    Ok((files, submodules, head))
}

/// Export the library at `root` as ZIP bytes, with `exported_at` recorded
/// in the manifest: its tracked files and `kovan-export.toml`. The same
/// tree and time always give the same bytes (entries sorted, fixed
/// timestamps and permissions).
///
/// # Errors
/// Not a git repository, or a file that cannot be read.
pub fn export(root: &Path, exported_at: &str) -> Result<(Vec<u8>, Manifest), String> {
    let (files, submodules, head) = match tracked(root) {
        Ok(t) => t,
        Err(e) => return Err(e),
    };
    let manifest = Manifest {
        format: FORMAT,
        exported_at: exported_at.to_string(),
        source_commit: head,
        files: files
            .iter()
            .map(|(path, bytes)| ManifestFile { path: path.clone(), sha256: sha256_hex(bytes), base_sha256: None, added: false })
            .collect(),
        removed: Vec::new(),
        corpus_refs: {
            let library = crate::root::KovanRoot::open(root);
            let papers = match &library {
                Ok(r) => match r.papers_dir().strip_prefix(root) {
                    Ok(rel) => rel.to_string_lossy().replace('\\', "/"),
                    Err(_) => "papers".to_string(),
                },
                Err(_) => "papers".to_string(),
            };
            let corpus = crate::standard_corpus::StandardCorpus::for_root(library.as_ref().ok());
            corpus_refs(&files, &papers, &corpus)
        },
        submodules,
    };
    match write_zip(&manifest, &files) {
        Ok(bytes) => Ok((bytes, manifest)),
        Err(e) => Err(e),
    }
}

/// The standard-corpus documents a library refers to (#2123), for the
/// manifest's `[[corpus_ref]]`: never copied into the ZIP, named so the
/// other side can find its own copy. A document is referred to when
///
/// - a notes paper is filed under one of its names (citekey, corpus id or
///   alias, [`crate::corpus_citekeys`]): the library tracks
///   `<papers>/<key>/` or `<papers>/<year>/<key>/` with its entity marker
///   ([`crate::entity::ENTITY_MARKER`]) in it; or
/// - a tracked text file names it by node id, `corpus:literature/<id>`: a
///   mind-map link, relation or artifact link to it.
///
/// Each is listed once, under its citekey, sorted by citekey, with the
/// SHA-256 of its PDF in this machine's corpus checkout; the hash is empty
/// when the PDF is not here (the reference still holds).
pub fn corpus_refs(
    files: &BTreeMap<String, Vec<u8>>,
    papers: &str,
    corpus: &crate::standard_corpus::StandardCorpus,
) -> Vec<CorpusRef> {
    use crate::corpus::CorpusLiterature;
    let mut found: Vec<&'static CorpusLiterature> = Vec::new();
    let mut note = |lit: &'static CorpusLiterature| {
        if !found.iter().any(|l| l.id == lit.id) {
            found.push(lit);
        }
    };
    let prefix = format!("{}/", papers.trim_end_matches('/'));
    const NODE: &str = "corpus:literature/";
    for (path, bytes) in files {
        // A paper is the folder holding its entity marker, flat
        // (`<papers>/<key>/`) or in a year folder (`<papers>/<year>/<key>/`).
        if let Some(rest) = path.strip_prefix(&prefix) {
            let parts: Vec<&str> = rest.split('/').collect();
            let key = match parts.as_slice() {
                [key, marker] | [_, key, marker] if *marker == crate::entity::ENTITY_MARKER => Some(*key),
                _ => None,
            };
            if let Some(lit) = key.and_then(crate::corpus_citekeys::resolve) {
                note(lit);
            }
        }
        let text = match std::str::from_utf8(bytes) {
            Ok(t) => t,
            Err(_) => continue,
        };
        let mut at = 0;
        while let Some(i) = text[at..].find(NODE) {
            let start = at + i + NODE.len();
            let id: String = text[start..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
                .collect();
            let id = id.trim_end_matches('.');
            if let Some(lit) = crate::standard_corpus::entry(id) {
                note(lit);
            }
            at = start;
        }
    }
    let mut refs: Vec<CorpusRef> = found
        .into_iter()
        .map(|lit| CorpusRef {
            citekey: crate::corpus_citekeys::citekey_of(lit.id).unwrap_or(lit.id).to_string(),
            sha256: match corpus.locate(lit).map(std::fs::read) {
                Some(Ok(b)) => sha256_hex(&b),
                Some(Err(_)) | None => String::new(),
            },
        })
        .collect();
    refs.sort_by(|a, b| a.citekey.cmp(&b.citekey));
    refs
}

// `read_zip` and `write_zip` moved to `kovan_core::archive` (#2133,
// 2026-12-17) so the browser reads and writes the same ZIPs; re-exported
// here so every path keeps working.
pub use kovan_core::archive::{read_zip, write_zip};

/// What a re-import did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportReport {
    /// Every file the ZIP concerns, with its decision, sorted by path.
    pub decisions: Vec<(String, Decision)>,
    /// Files written into the library (taken or added), text and binary,
    /// through the writer.
    pub written: Vec<String>,
    /// Conflicts: nothing overwritten; the ZIP's version, when it has one,
    /// is under [`Self::set_aside_dir`].
    pub conflicts: Vec<String>,
    /// Deleted in the ZIP, unchanged here, and not deleted: the caller did
    /// not confirm deletions.
    pub pending_deletions: Vec<String>,
    /// Deleted in the ZIP, unchanged here, and deleted here: the caller
    /// confirmed deletions ([`reimport_with`], #2124).
    pub deleted: Vec<String>,
    /// `.kovan/import/<id>/`, where set-aside files went; `<id>` names the
    /// ZIP by its hash.
    pub set_aside_dir: PathBuf,
}

/// Re-import the ZIP `bytes` into the library at `root` (§5 table): files
/// unchanged here and changed in the ZIP, and files new in the ZIP, text
/// or binary, are written through the one writer as one change set;
/// conflicts are set aside under `.kovan/import/<id>/`; deletions are
/// listed, not made ([`reimport_with`] makes them). A file the ZIP does not
/// concern is never touched.
///
/// # Errors
/// A refused ZIP (nothing written), or the writer's refusal, e.g. a file
/// that changed while the import was planned (nothing written).
pub fn reimport(root: &Path, bytes: &[u8]) -> Result<ImportReport, String> {
    reimport_with(root, bytes, false)
}

/// [`reimport`]; with `confirm_deletions`, the files deleted in the ZIP and
/// unchanged here are deleted too, in the same change set (#2124). The
/// user's confirmation is the caller's to ask for; this never deletes
/// without it.
///
/// # Errors
/// As [`reimport`].
pub fn reimport_with(root: &Path, bytes: &[u8], confirm_deletions: bool) -> Result<ImportReport, String> {
    let (manifest, zip_files) = match read_zip(bytes) {
        Ok(r) => r,
        Err(e) => return Err(e),
    };
    let mut desktop: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for path in manifest.files.iter().map(|f| &f.path).chain(manifest.removed.iter().map(|r| &r.path)) {
        match std::fs::read(root.join(path)) {
            Ok(b) => {
                desktop.insert(path.clone(), b);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{path}: {e}")),
        }
    }
    let decisions = plan_reimport(&manifest, &zip_files, &desktop);
    let id = &sha256_hex(bytes)[..16];
    let mut report = ImportReport { set_aside_dir: root.join(IMPORT_DIR).join(id), ..ImportReport::default() };
    let mut changes: Vec<FileChange> = Vec::new();
    let mut binaries: Vec<BinaryChange> = Vec::new();
    let mut deletions: Vec<DeleteChange> = Vec::new();
    let mut set_aside: Vec<&str> = Vec::new();
    for (path, decision) in &decisions {
        match decision {
            Decision::Take | Decision::Add => match zip_files.get(path).map(|b| std::str::from_utf8(b)) {
                Some(Ok(text)) => {
                    changes.push(FileChange {
                        key: DocKey::File(path.clone()),
                        base: desktop.get(path).map(|b| Revision::of(b)),
                        new_text: text.to_string(),
                    });
                    report.written.push(path.clone());
                }
                Some(Err(_)) => {
                    binaries.push(BinaryChange {
                        path: path.clone(),
                        base: desktop.get(path).map(|b| Revision::of(b)),
                        bytes: zip_files.get(path).cloned().unwrap_or_default(),
                    });
                    report.written.push(path.clone());
                }
                None => {}
            },
            Decision::Conflict => {
                if zip_files.contains_key(path) {
                    set_aside.push(path);
                }
                report.conflicts.push(path.clone());
            }
            Decision::ConfirmDelete => match (confirm_deletions, desktop.get(path)) {
                (true, Some(b)) => {
                    deletions.push(DeleteChange { path: path.clone(), base: Revision::of(b) });
                    report.deleted.push(path.clone());
                }
                (true, None) | (false, _) => report.pending_deletions.push(path.clone()),
            },
            Decision::Same | Decision::Keep => {}
        }
    }
    report.decisions = decisions.clone();
    // Derived space first: if setting aside fails, nothing authored was
    // written yet.
    for path in set_aside {
        let dest = report.set_aside_dir.join(path);
        if let Some(dir) = dest.parent() {
            if let Err(e) = std::fs::create_dir_all(dir) {
                return Err(format!("{}: {e}", dir.display()));
            }
        }
        let bytes = match zip_files.get(path) {
            Some(b) => b,
            None => continue,
        };
        if let Err(e) = std::fs::write(&dest, bytes) {
            return Err(format!("{}: {e}", dest.display()));
        }
    }
    report.written.sort();
    let set = ChangeSet { changes, binaries, deletions };
    if !set.is_empty() {
        let command = ResearchCommand::Rewrite(set);
        if let Err(e) = crate::research_store::run_in_folder(root, &command) {
            return Err(e.to_string());
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kovan_core::interop::{RemovedFile, MANIFEST};
    use std::io::Write;

    const AT: &str = "2026-12-15T00:00:00Z";

    fn git(dir: &Path, args: &[&str]) {
        let out = std::process::Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }

    /// A small library under git: a root file, notes, a binary file, a
    /// derived `.kovan/` file (tracked by mistake, to show it is left out).
    fn library() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        git(p, &["init", "-q", "-b", "main"]);
        for (k, v) in [("user.email", "t@example.org"), ("user.name", "T"), ("commit.gpgsign", "false")] {
            git(p, &["config", k, v]);
        }
        std::fs::write(p.join("kovan_root.toml"), "name = \"lib\"\n").unwrap();
        std::fs::create_dir_all(p.join("papers/smith2020")).unwrap();
        std::fs::write(p.join("papers/smith2020/smith2020.md"), "# Smith\n").unwrap();
        std::fs::write(p.join("papers/smith2020/smith2020.pdf"), [0xff_u8, 0xfe, 0, 1]).unwrap();
        std::fs::create_dir_all(p.join(".kovan")).unwrap();
        std::fs::write(p.join(".kovan/cache"), "x").unwrap();
        git(p, &["add", "-A"]);
        git(p, &["commit", "-q", "-m", "library"]);
        d
    }

    /// Methodology (#2123): `corpus_refs` over a library's files: a notes
    /// paper filed in a year folder under an alias of the NJOY2016 manual,
    /// a file named like another corpus id that is not a paper folder, a mind-map line
    /// linking WASH-1400 by node id (twice, once at the end of a sentence),
    /// a link to an id no corpus entry has, and a binary file; a corpus
    /// checkout holding WASH-1400's PDF only. Pass: two references, each
    /// once, under their citekeys, sorted; WASH-1400's hash is its PDF's,
    /// the NJOY manual's empty (its PDF is not in that checkout); the
    /// unknown id adds nothing.
    ///
    /// Result (2026-12-16): passes.
    #[test]
    fn corpus_references_are_found_by_paper_folder_and_node_id() {
        use crate::standard_corpus::{entry, StandardCorpus};
        let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        files.insert("papers/2022/2022laur1720093/2022laur1720093.md".into(), b"# NJOY\n".to_vec());
        files.insert(format!("papers/2022/2022laur1720093/{}", crate::entity::ENTITY_MARKER), b"".to_vec());
        // A file under a non-paper folder named like a corpus id is no paper.
        files.insert("papers/2026/nureg-2201.md".into(), b"x".to_vec());
        files.insert(
            "mindmap.md".into(),
            b"see corpus:literature/wash-1400 and corpus:literature/wash-1400.\ncorpus:literature/no-such-doc\n".to_vec(),
        );
        files.insert("papers/x/x.pdf".into(), vec![0xff, 0x00]);
        let checkout = tempfile::tempdir().unwrap();
        let wash = entry("wash-1400").unwrap();
        let pdf = checkout.path().join(wash.corpus_file.unwrap());
        std::fs::create_dir_all(pdf.parent().unwrap()).unwrap();
        std::fs::write(&pdf, b"%PDF wash").unwrap();
        let corpus = StandardCorpus::with_checkouts(vec![checkout.path().to_path_buf()]);
        let refs = corpus_refs(&files, "papers", &corpus);
        let njoy = crate::corpus_citekeys::resolve("2022laur1720093").unwrap();
        let mut want = vec![
            CorpusRef { citekey: "usnuclearregulatorycommission1975reactor".into(), sha256: sha256_hex(b"%PDF wash") },
            CorpusRef { citekey: crate::corpus_citekeys::citekey_of(njoy.id).unwrap().into(), sha256: String::new() },
        ];
        want.sort_by(|a, b| a.citekey.cmp(&b.citekey));
        assert_eq!(refs, want);
        assert!(corpus_refs(&BTreeMap::new(), "papers", &corpus).is_empty());
    }

    /// Methodology (#2133 gate): a library made by the desktop's own
    /// writers (nested topics, a project, papers flat and in a year folder,
    /// a topic under a plain folder the desktop does not reach, a broken
    /// `kovan.toml`) is committed, exported to a ZIP, read back with
    /// `read_zip` and listed by `kovan_core::library::Listing`, as the
    /// browser does. Pass: the same collections (path, kind, name) and
    /// papers (citekey, access, topics, projects) as the desktop's
    /// `KnowledgeIndex::rebuild`, and every paper's notes file is in the ZIP.
    ///
    /// Result (2026-12-17): passes; 4 collections, 3 papers.
    #[test]
    fn a_zip_lists_the_same_concepts_and_papers_as_the_desktop() {
        use crate::entity::{ensure_collection_path, Access, CiteKey, EntityConfig, EntityFiles as _, EntityKind};
        use crate::index::KnowledgeIndex;
        use crate::root::{KovanRoot, RootConfig};
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        let root = KovanRoot::create(p, RootConfig::new("lib", "Lib"), false).unwrap();
        git(p, &["init", "-q", "-b", "main"]);
        for (k, v) in [("user.email", "t@example.org"), ("user.name", "T"), ("commit.gpgsign", "false")] {
            git(p, &["config", k, v]);
        }
        ensure_collection_path(&root, EntityKind::Topic, "htgrs/neutronics").unwrap();
        ensure_collection_path(&root, EntityKind::Topic, "materials").unwrap();
        ensure_collection_path(&root, EntityKind::Project, "thesis").unwrap();
        EntityConfig::topic("deep", "Deep").save(&root.topics_dir().join("plain/deep")).unwrap();
        std::fs::create_dir_all(root.topics_dir().join("broken")).unwrap();
        std::fs::write(root.topics_dir().join("broken/kovan.toml"), "kind = [").unwrap();
        let key = |k: &str| CiteKey::parse(k).unwrap();
        EntityConfig::paper(key("wang2018"), Access::Open)
            .with_topics(["htgrs/neutronics"])
            .with_projects(["thesis"])
            .save_paper(&root.papers_dir().join("2018/wang2018"))
            .unwrap();
        EntityConfig::paper(key("old"), Access::Restricted).save_paper(&root.papers_dir().join("old")).unwrap();
        EntityConfig::paper(key("lee2020"), Access::Open)
            .with_topics(["materials"])
            .save_paper(&root.papers_dir().join("2020/lee2020"))
            .unwrap();
        git(p, &["add", "-A"]);
        git(p, &["commit", "-q", "-m", "library"]);

        let desktop = KnowledgeIndex::rebuild(&root);
        let (zip, _) = export(p, AT).unwrap();
        let (_, files) = read_zip(&zip).unwrap();
        let browser = kovan_core::library::Listing::from_files(&files).unwrap();

        let want: Vec<_> = desktop.collections.iter().map(|c| (c.path.clone(), c.kind, c.name.clone())).collect();
        let got: Vec<_> = browser.collections.iter().map(|c| (c.path.clone(), c.kind, c.name.clone())).collect();
        assert_eq!(got, want);
        assert_eq!(got.len(), 4, "{got:?}");
        let want: Vec<_> =
            desktop.papers.iter().map(|p| (p.citekey.clone(), p.access, p.topics.clone(), p.projects.clone())).collect();
        let got: Vec<_> =
            browser.papers.iter().map(|p| (p.citekey.clone(), p.access, p.topics.clone(), p.projects.clone())).collect();
        assert_eq!(got, want);
        assert_eq!(got.len(), 3);
        for paper in &browser.papers {
            assert!(files.contains_key(&paper.notes), "{}", paper.notes);
        }
    }

    /// Methodology (§5.1 round-trip gate): export a library, re-import the
    /// ZIP into a clone of it, export the clone. Pass: the re-import writes
    /// nothing and every decision is `Same`, the two exports are the same
    /// bytes, `.kovan/` is not exported, and exporting twice is identical.
    #[test]
    fn export_import_export_is_identical() {
        let lib = library();
        let (z1, m1) = export(lib.path(), AT).unwrap();
        assert_eq!(export(lib.path(), AT).unwrap().0, z1, "deterministic");
        let paths: Vec<&str> = m1.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["kovan_root.toml", "papers/smith2020/smith2020.md", "papers/smith2020/smith2020.pdf"]);
        assert_eq!(m1.source_commit.len(), 40);
        let clone = tempfile::tempdir().unwrap();
        let out = std::process::Command::new("git")
            .args(["clone", "-q"])
            .arg(lib.path())
            .arg(clone.path().join("c"))
            .output()
            .unwrap();
        assert!(out.status.success());
        let c = clone.path().join("c");
        let report = reimport(&c, &z1).unwrap();
        assert!(report.decisions.iter().all(|(_, d)| *d == Decision::Same), "{:?}", report.decisions);
        assert!(report.written.is_empty() && report.conflicts.is_empty());
        assert!(!c.join(".kovan/pending").exists() && !c.join(".kovan/import").exists(), "nothing written, no journal");
        assert_eq!(export(&c, AT).unwrap().0, z1, "export -> import -> export is byte-identical");
    }

    /// Methodology (#2136 acceptance, 2026-12-17, "ZIP export/import
    /// preserves CSV and PNG artifacts"): a report made through the
    /// desktop's own path, with a CSV and a PNG imported as datasets and the
    /// CSV's graph settings saved (one chosen y column and one series), is
    /// committed and exported; the ZIP is re-imported into a clone and the
    /// clone exported again. Pass: the ZIP holds both data files byte for
    /// byte; the re-import is all `Same` and writes nothing; the clone's
    /// report loads with the same datasets and the same saved preview; the
    /// two exports are the same bytes.
    ///
    /// Result (2026-12-17): passes.
    #[test]
    fn a_report_s_csv_png_and_graph_settings_survive_a_zip_round_trip() {
        use crate::report::{self as store, ResultImport};
        use crate::root::{KovanRoot, RootConfig};
        use kovan_core::research::report::{Preset, Preview, ReportCommand, Role, Series};
        const NOW: &str = "2026-12-17T00:00:00Z";
        let d = tempfile::tempdir().unwrap();
        let lib = d.path().join("lib");
        std::fs::create_dir_all(&lib).unwrap();
        let root = KovanRoot::create(&lib, RootConfig::new("t", "T"), true).unwrap();
        for (k, v) in [("user.email", "t@example.org"), ("user.name", "T"), ("commit.gpgsign", "false")] {
            git(&lib, &["config", k, v]);
        }
        let slug = store::create(&root, "Loop", Preset::ScientificJournal, NOW).unwrap();
        let csv = b"t (s),T (K),flow (kg/s)\n0,300,0.1\n1,305,0.2\n".to_vec();
        let png: Vec<u8> = [b"\x89PNG\r\n\x1a\n".as_slice(), &[0, 1, 2, 255, 0xfe]].concat();
        let mut ids = Vec::new();
        for (name, bytes) in [("loop.csv", &csv), ("photo.png", &png)] {
            let path = d.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            match store::plan_result_import(&root, &slug, &path, NOW).unwrap() {
                ResultImport::Add(c) => ids.push(store::apply(&root, c).unwrap().unwrap()),
                ResultImport::Existing(id) => panic!("unexpected duplicate {id}"),
            }
        }
        let preview = Preview {
            y_columns: vec![2],
            series: vec![Series { name: "outlet".into(), x_column: 0, y_column: 1, first_row: Some(1), ..Series::default() }],
            title: "Loop".into(),
            ..Preview::default()
        };
        store::apply(&root, ReportCommand::SetPreview { doc: store::doc_key(&slug), id: ids[0].clone(), preview: preview.clone(), now: NOW.into() }).unwrap();
        git(&lib, &["add", "-A"]);
        git(&lib, &["commit", "-q", "-m", "report"]);

        let (z, m) = export(&lib, AT).unwrap();
        let (_, files) = read_zip(&z).unwrap();
        let data = |f: &str| files.get(&format!("reports/{slug}/{f}")).cloned();
        assert_eq!(data("data/loop.csv"), Some(csv.clone()), "the CSV, byte for byte");
        assert_eq!(data("data/photo.png"), Some(png.clone()), "the PNG, byte for byte");
        assert!(m.files.iter().any(|f| f.path == format!("reports/{slug}/data/photo.png")));

        let c = d.path().join("clone");
        let out = std::process::Command::new("git").args(["clone", "-q"]).arg(&lib).arg(&c).output().unwrap();
        assert!(out.status.success());
        let r = reimport(&c, &z).unwrap();
        assert!(r.decisions.iter().all(|(_, d)| *d == Decision::Same), "{:?}", r.decisions);
        assert!(r.written.is_empty() && r.conflicts.is_empty());
        let clone = KovanRoot::open(&c).unwrap();
        let back = store::load(&clone, &slug).unwrap();
        assert_eq!(back.of_role(Role::Dataset).len(), 2);
        assert_eq!(back.get(&ids[0]).and_then(|i| i.fields.preview.clone()), Some(preview), "graph settings kept");
        assert_eq!(store::read_dataset_bytes(&clone, &slug, "data/photo.png").unwrap(), png);
        assert_eq!(export(&c, AT).unwrap().0, z, "export -> import -> export is byte-identical");
    }

    /// Methodology: a ZIP edited after export (as the web side would:
    /// `base_sha256` set, a file added, one removed), re-imported into a
    /// library where one file also changed. Pass: the §5 table per file:
    /// a file changed only in the ZIP is taken, one changed only here is
    /// kept, one changed on both sides is a conflict set aside with nothing
    /// overwritten, a new text file is added, a binary change is written
    /// (#2123; it was set aside until 2026-12-16), a new binary file in a
    /// new folder is added, a removal waits for confirmation; and a file
    /// the ZIP does not mention is untouched. Nothing is left in
    /// `.kovan/pending`.
    #[test]
    fn a_reimport_follows_the_three_way_table() {
        let lib = library();
        let p = lib.path();
        std::fs::write(p.join("notes.md"), "base\n").unwrap();
        std::fs::write(p.join("mine.md"), "base\n").unwrap();
        std::fs::write(p.join("both.md"), "base\n").unwrap();
        std::fs::write(p.join("gone.md"), "base\n").unwrap();
        git(p, &["add", "-A"]);
        git(p, &["commit", "-q", "-m", "more"]);
        let (z, m) = export(p, AT).unwrap();
        let (_, mut files) = read_zip(&z).unwrap();
        // The web side's edits.
        let mut m2 = m.clone();
        let mut edit = |path: &str, bytes: &[u8]| {
            files.insert(path.to_string(), bytes.to_vec());
            let f = m2.files.iter_mut().find(|f| f.path == path).unwrap();
            f.base_sha256 = Some(f.sha256.clone());
            f.sha256 = sha256_hex(bytes);
        };
        edit("notes.md", b"theirs\n");
        edit("both.md", b"theirs\n");
        edit("papers/smith2020/smith2020.pdf", &[0xff, 0xfe, 9]);
        files.insert("new.md".into(), b"new\n".to_vec());
        files.insert("papers/jones2021/jones2021.pdf".into(), vec![0x25, 0xff, 0x00]);
        m2.files.push(ManifestFile {
            path: "papers/jones2021/jones2021.pdf".into(),
            sha256: sha256_hex(&[0x25, 0xff, 0x00]),
            base_sha256: None,
            added: true,
        });
        m2.files.push(ManifestFile { path: "new.md".into(), sha256: sha256_hex(b"new\n"), base_sha256: None, added: true });
        files.remove("gone.md");
        let gone = m2.files.iter().position(|f| f.path == "gone.md").unwrap();
        let g = m2.files.remove(gone);
        m2.removed.push(RemovedFile { path: g.path, base_sha256: g.sha256 });
        m2.files.sort_by(|a, b| a.path.cmp(&b.path));
        let z2 = write_zip(&m2, &files).unwrap();
        // The desktop's own edits.
        std::fs::write(p.join("mine.md"), "mine\n").unwrap();
        std::fs::write(p.join("both.md"), "mine\n").unwrap();
        std::fs::write(p.join("untouched.md"), "here\n").unwrap();

        let r = reimport(p, &z2).unwrap();
        let read = |f: &str| std::fs::read_to_string(p.join(f)).unwrap();
        assert_eq!(read("notes.md"), "theirs\n", "unchanged here, changed in the ZIP: taken");
        assert_eq!(read("mine.md"), "mine\n", "changed here, unchanged in the ZIP: kept");
        assert_eq!(read("both.md"), "mine\n", "conflict: nothing overwritten");
        assert_eq!(std::fs::read_to_string(r.set_aside_dir.join("both.md")).unwrap(), "theirs\n", "the ZIP's version set aside");
        assert_eq!(read("new.md"), "new\n", "new in the ZIP: added");
        assert_eq!(std::fs::read(p.join("papers/smith2020/smith2020.pdf")).unwrap(), [0xff, 0xfe, 9], "binary taken");
        assert_eq!(std::fs::read(p.join("papers/jones2021/jones2021.pdf")).unwrap(), [0x25, 0xff, 0x00], "new binary added");
        assert!(!r.set_aside_dir.join("papers").exists(), "no binary set aside");
        assert!(!p.join(".kovan/pending").exists(), "the change set finished");
        assert_eq!(read("gone.md"), "base\n", "a deletion waits for confirmation");
        assert_eq!(read("untouched.md"), "here\n");
        assert_eq!(r.written, ["new.md", "notes.md", "papers/jones2021/jones2021.pdf", "papers/smith2020/smith2020.pdf"]);
        assert_eq!(r.conflicts, ["both.md"]);
        assert_eq!(r.pending_deletions, ["gone.md"]);
        assert!(r.deleted.is_empty());

        // Confirmed (#2124): the same ZIP again, deletions confirmed. Only
        // the removed file goes; everything else is as the first import
        // left it, and nothing is left in `.kovan/pending`.
        let r2 = reimport_with(p, &z2, true).unwrap();
        assert_eq!(r2.deleted, ["gone.md"]);
        assert!(r2.pending_deletions.is_empty());
        assert!(!p.join("gone.md").exists(), "a confirmed deletion is made");
        assert_eq!((read("notes.md"), read("mine.md"), read("both.md")), ("theirs\n".into(), "mine\n".into(), "mine\n".into()));
        assert!(!p.join(".kovan/pending").exists());

        // A file changed here since the export is not deleted, even when
        // confirmed: the plan calls it a conflict.
        std::fs::write(p.join("gone.md"), "edited here\n").unwrap();
        let r3 = reimport_with(p, &z2, true).unwrap();
        assert!(r3.deleted.is_empty());
        assert_eq!(read("gone.md"), "edited here\n");
        assert!(r.set_aside_dir.starts_with(p.join(".kovan/import")));
    }

    /// Methodology: hostile ZIPs, each refused before anything is written:
    /// zip-slip (`../`), an absolute path, a symlink, a hash mismatch, an
    /// unlisted entry, and a ratio bomb. The library is unchanged after.
    #[test]
    fn hostile_zips_are_refused_and_nothing_is_written() {
        let lib = library();
        let p = lib.path();
        let (z, m) = export(p, AT).unwrap();
        let (_, files) = read_zip(&z).unwrap();
        let opts = zip::write::SimpleFileOptions::default();
        let with_extra = |name: &str, bytes: &[u8], symlink: bool| -> Vec<u8> {
            let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            w.start_file(MANIFEST, opts).unwrap();
            w.write_all(m.to_toml().unwrap().as_bytes()).unwrap();
            for (n, b) in &files {
                w.start_file(n.as_str(), opts).unwrap();
                w.write_all(b).unwrap();
            }
            if symlink {
                w.add_symlink(name, "/etc/passwd", opts).unwrap();
            } else {
                w.start_file(name, opts.compression_method(zip::CompressionMethod::Deflated)).unwrap();
                w.write_all(bytes).unwrap();
            }
            w.finish().unwrap().into_inner()
        };
        let cases = [
            ("zip-slip", with_extra("../evil.md", b"x", false), "`..`"),
            ("absolute", with_extra("/tmp/evil.md", b"x", false), "absolute"),
            ("symlink", with_extra("link", b"", true), "symbolic link"),
            ("unlisted", with_extra("extra.md", b"x", false), "not listed"),
            ("ratio bomb", with_extra("bomb.bin", &vec![0_u8; 1 << 20], false), "compressed more than"),
        ];
        for (what, bytes, says) in cases {
            match reimport(p, &bytes) {
                Ok(_) => panic!("{what}: accepted"),
                Err(e) => assert!(e.contains(says), "{what}: {e}"),
            }
        }
        let mut tampered = files.clone();
        tampered.insert("kovan_root.toml".into(), b"changed".to_vec());
        match reimport(p, &write_zip(&m, &tampered).unwrap()) {
            Ok(_) => panic!("hash mismatch: accepted"),
            Err(e) => assert!(e.contains("does not match its hash"), "{e}"),
        }
        assert!(!p.join("../evil.md").exists() && !p.join(".kovan/import").exists());
        let out = std::process::Command::new("git").arg("-C").arg(p).args(["status", "--porcelain"]).output().unwrap();
        assert!(out.stdout.is_empty(), "the library is unchanged: {}", String::from_utf8_lossy(&out.stdout));
    }
}
