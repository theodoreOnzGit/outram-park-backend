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
//! **What is not done here yet** (follow-up issue, maintainer decisions):
//! - **Binary files are not written into the library.** The writer's
//!   change set carries text (`FileChange::new_text`), and making it carry
//!   bytes changes the persist journal's format. A binary file the import
//!   would add or take (a PDF) is set aside under `.kovan/import/<id>/`
//!   and listed, never written blindly.
//! - **Deletions are listed, not made.** The change set has no delete, and
//!   §5 asks for the user's confirmation anyway.
//! - **`[[corpus_ref]]` is written empty**: no existing code names the
//!   standard-corpus documents a library refers to by citekey and hash.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use kovan_core::command::ResearchCommand;
use kovan_core::document::Revision;
use kovan_core::interop::{
    check_entries, plan_reimport, safe_entry_name, sha256_hex, verify, Decision, EntryMeta, Manifest, ManifestFile,
    Submodule, FORMAT, MANIFEST,
};
use kovan_core::workspace::{ChangeSet, DocKey, FileChange};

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
        submodules,
        corpus_refs: Vec::new(),
    };
    match write_zip(&manifest, &files) {
        Ok(bytes) => Ok((bytes, manifest)),
        Err(e) => Err(e),
    }
}

/// A ZIP of `manifest` and `files`, deterministic (module doc of
/// [`export`]). Shared by every exporter, so a web export writes the same
/// bytes for the same files.
///
/// # Errors
/// The ZIP writer's message.
pub fn write_zip(manifest: &Manifest, files: &BTreeMap<String, Vec<u8>>) -> Result<Vec<u8>, String> {
    let text = match manifest.to_toml() {
        Ok(t) => t,
        Err(e) => return Err(e),
    };
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .last_modified_time(zip::DateTime::default())
        .unix_permissions(0o644);
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let entries = std::iter::once((MANIFEST, text.as_bytes())).chain(files.iter().map(|(p, b)| (p.as_str(), b.as_slice())));
    for (name, bytes) in entries {
        if let Err(e) = zip.start_file(name, opts) {
            return Err(format!("{name}: {e}"));
        }
        if let Err(e) = zip.write_all(bytes) {
            return Err(format!("{name}: {e}"));
        }
    }
    match zip.finish() {
        Ok(cursor) => Ok(cursor.into_inner()),
        Err(e) => Err(e.to_string()),
    }
}

/// Read and check a ZIP: every entry passes `check_entries` before any is
/// read, no entry yields more bytes than it declares, the manifest parses,
/// its paths are safe, and every file matches its hash. Returns the
/// manifest and the files (manifest excluded).
///
/// # Errors
/// The first refusal, as text; nothing has been written.
pub fn read_zip(bytes: &[u8]) -> Result<(Manifest, BTreeMap<String, Vec<u8>>), String> {
    let mut zip = match zip::ZipArchive::new(std::io::Cursor::new(bytes)) {
        Ok(z) => z,
        Err(e) => return Err(format!("not a ZIP: {e}")),
    };
    let mut metas = Vec::with_capacity(zip.len());
    for i in 0..zip.len() {
        match zip.by_index_raw(i) {
            Ok(e) => metas.push(EntryMeta {
                name: e.name().to_string(),
                size: e.size(),
                compressed: e.compressed_size(),
                symlink: e.is_symlink(),
                dir: e.is_dir(),
            }),
            Err(e) => return Err(e.to_string()),
        }
    }
    if let Err(e) = check_entries(&metas) {
        return Err(e.to_string());
    }
    let mut manifest_text: Option<String> = None;
    let mut files = BTreeMap::new();
    for (i, meta) in metas.iter().enumerate() {
        if meta.dir {
            continue;
        }
        let mut entry = match zip.by_index(i) {
            Ok(e) => e,
            Err(e) => return Err(format!("{}: {e}", meta.name)),
        };
        // Never more than the entry declares (the caps were checked on it).
        let mut buf = Vec::new();
        if let Err(e) = (&mut entry).take(meta.size + 1).read_to_end(&mut buf) {
            return Err(format!("{}: {e}", meta.name));
        }
        if buf.len() as u64 != meta.size {
            return Err(format!("refusing entry {:?}: its size is not the one it declares", meta.name));
        }
        let name = match safe_entry_name(&meta.name) {
            Ok(n) => n,
            Err(e) => return Err(e.to_string()),
        };
        if name == MANIFEST {
            match String::from_utf8(buf) {
                Ok(t) => manifest_text = Some(t),
                Err(_) => return Err(format!("{MANIFEST}: not UTF-8")),
            }
        } else {
            files.insert(name, buf);
        }
    }
    let manifest = match manifest_text {
        Some(t) => match Manifest::from_toml(&t) {
            Ok(m) => m,
            Err(e) => return Err(e.to_string()),
        },
        None => return Err(format!("no {MANIFEST} in the ZIP")),
    };
    for path in manifest.files.iter().map(|f| &f.path).chain(manifest.removed.iter().map(|r| &r.path)) {
        match safe_entry_name(path) {
            Ok(n) if n == *path => {}
            Ok(_) => return Err(format!("{MANIFEST}: path {path:?} is not '/'-separated")),
            Err(e) => return Err(format!("{MANIFEST}: {e}")),
        }
    }
    match verify(&manifest, &files) {
        Ok(()) => Ok((manifest, files)),
        Err(e) => Err(e.to_string()),
    }
}

/// What a re-import did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportReport {
    /// Every file the ZIP concerns, with its decision, sorted by path.
    pub decisions: Vec<(String, Decision)>,
    /// Files written into the library (taken or added), through the writer.
    pub written: Vec<String>,
    /// Conflicts: nothing overwritten; the ZIP's version, when it has one,
    /// is under [`Self::set_aside_dir`].
    pub conflicts: Vec<String>,
    /// Binary files the import would take or add, set aside instead
    /// (module doc).
    pub binary_set_aside: Vec<String>,
    /// Deleted in the ZIP, unchanged here: deleted only once the user
    /// confirms (not done by this function).
    pub pending_deletions: Vec<String>,
    /// `.kovan/import/<id>/`, where set-aside files went; `<id>` names the
    /// ZIP by its hash.
    pub set_aside_dir: PathBuf,
}

/// Re-import the ZIP `bytes` into the library at `root` (§5 table): files
/// unchanged here and changed in the ZIP, and files new in the ZIP, are
/// written through the one writer; conflicts and binary files are set
/// aside under `.kovan/import/<id>/`; deletions are listed for the user to
/// confirm. A file the ZIP does not concern is never touched.
///
/// # Errors
/// A refused ZIP (nothing written), or the writer's refusal, e.g. a file
/// that changed while the import was planned (nothing written).
pub fn reimport(root: &Path, bytes: &[u8]) -> Result<ImportReport, String> {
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
                    set_aside.push(path);
                    report.binary_set_aside.push(path.clone());
                }
                None => {}
            },
            Decision::Conflict => {
                if zip_files.contains_key(path) {
                    set_aside.push(path);
                }
                report.conflicts.push(path.clone());
            }
            Decision::ConfirmDelete => report.pending_deletions.push(path.clone()),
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
    if !changes.is_empty() {
        let command = ResearchCommand::Rewrite(ChangeSet { changes });
        if let Err(e) = crate::research_store::run_in_folder(root, &command) {
            return Err(e.to_string());
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kovan_core::interop::RemovedFile;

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

    /// Methodology: a ZIP edited after export (as the web side would:
    /// `base_sha256` set, a file added, one removed), re-imported into a
    /// library where one file also changed. Pass: the §5 table per file:
    /// a file changed only in the ZIP is taken, one changed only here is
    /// kept, one changed on both sides is a conflict set aside with nothing
    /// overwritten, a new text file is added, a binary change is set aside,
    /// a removal waits for confirmation; and a file the ZIP does not
    /// mention is untouched.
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
        assert_eq!(std::fs::read(p.join("papers/smith2020/smith2020.pdf")).unwrap(), [0xff, 0xfe, 0, 1], "binary not written");
        assert_eq!(std::fs::read(r.set_aside_dir.join("papers/smith2020/smith2020.pdf")).unwrap(), [0xff, 0xfe, 9]);
        assert_eq!(read("gone.md"), "base\n", "a deletion waits for confirmation");
        assert_eq!(read("untouched.md"), "here\n");
        assert_eq!(r.written, ["new.md", "notes.md"]);
        assert_eq!(r.conflicts, ["both.md"]);
        assert_eq!(r.binary_set_aside, ["papers/smith2020/smith2020.pdf"]);
        assert_eq!(r.pending_deletions, ["gone.md"]);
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
