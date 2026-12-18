// SPDX-License-Identifier: AGPL-3.0-only
//! A kovan research library opened from a ZIP (#2133, step 2): the bytes a
//! desktop export (`kovan-cli export-zip`, or the desktop's Export ZIP)
//! wrote, read and checked by `kovan_core::archive::read_zip` (every entry
//! name, size cap and SHA-256 against the manifest) and listed by
//! `kovan_core::library::Listing`, the same rules as the desktop index
//! (pinned by `kovan-notes`' `a_zip_lists_the_same_concepts_and_papers_as_the_desktop`).
//!
//! ~~Read-only: nothing here writes. Edits come with step 3, through
//! `ResearchCommand`.~~ **CHANGED 2026-12-18 (#2133 step 3):** edits go
//! through `kovan_core::command::apply`, the one interface the desktop
//! uses, with this module as the browser's adapter: [`OpenedLibrary::run`]
//! loads the documents a command asks for from the in-memory files and
//! writes its change set back into them (`kovan-core/docs/hexagonal-architecture.md`,
//! "Browser. Persist writes into the in-memory repository"); [`OpenedLibrary::export_zip`]
//! writes a ZIP whose manifest marks every file against the desktop export
//! it started from (`kovan_core::interop::edited_manifest`), which the
//! desktop's three-way re-import takes. No egui, so it is tested on every
//! target.
//!
//! Nothing on a frame waits: [`LibraryLoader::open`] reads the ZIP off the
//! frame (a thread natively; on the web a task after the frame that shows
//! "Reading…", as the browser has no thread here) into shared state the UI
//! polls with `try_read`.

use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use kovan_core::command::{apply, ApplyError, ResearchCommand};
use kovan_core::document::{Document, Revision};
use kovan_core::interop::Manifest;
use kovan_core::library::{Listing, Paper};
use kovan_core::node_id::NodeId;
use kovan_core::workspace::{ChangeSet, DocKey, ResearchWorkspace, Slot};

/// A library read from a ZIP and checked.
#[derive(Debug, Clone)]
pub struct OpenedLibrary {
    /// The ZIP's file name, as the user chose it.
    pub name: String,
    /// Its manifest (export time, source commit, the files and hashes).
    pub manifest: Manifest,
    /// Its files, by library path (the manifest excluded).
    pub files: BTreeMap<String, Vec<u8>>,
    /// Its concepts and papers.
    pub listing: Listing,
    /// How many commands have changed it since it was opened.
    pub edits: usize,
}

impl OpenedLibrary {
    /// A paper's notes, when the ZIP holds them as UTF-8 text.
    pub fn notes(&self, paper: &Paper) -> Option<&str> {
        let bytes = self.files.get(&paper.notes)?;
        std::str::from_utf8(bytes).ok()
    }

    /// The paper with this citekey.
    pub fn paper(&self, citekey: &str) -> Option<&Paper> {
        self.listing.papers.iter().find(|p| p.citekey == citekey)
    }

    /// The library path of a document, as the desktop's
    /// `kovan_notes::research_store::path_of` places it: `mindmap.md`,
    /// `mindmap/connections.toml`, a paper's notes as listed, or the path a
    /// [`DocKey::File`] names. `None` for a paper the library does not hold.
    pub fn path_of(&self, key: &DocKey) -> Option<String> {
        match key {
            DocKey::Mindmap => Some("mindmap.md".to_string()),
            DocKey::Connections => Some("mindmap/connections.toml".to_string()),
            DocKey::Paper(citekey) => self.paper(citekey).map(|p| p.notes.clone()),
            DocKey::File(rel) => Some(rel.clone()),
        }
    }

    /// Load `key` into `ws` from the files, as the desktop's `load` reads
    /// disk: a missing file is absent; a paper or the connections file that
    /// is not UTF-8 text is absent too; any other non-text file is an error.
    fn load(&self, ws: &mut ResearchWorkspace, key: DocKey) -> Result<(), String> {
        let bytes = self.path_of(&key).and_then(|p| self.files.get(&p));
        let slot = match (&key, bytes.map(|b| std::str::from_utf8(b))) {
            (_, None) => Slot::Absent,
            (_, Some(Ok(text))) => Slot::Loaded(Document::loaded(text.to_string())),
            (DocKey::Paper(_) | DocKey::Connections, Some(Err(_))) => Slot::Absent,
            (DocKey::Mindmap | DocKey::File(_), Some(Err(_))) => {
                return Err(format!("{key:?} is not UTF-8 text"));
            }
        };
        ws.insert(key, slot);
        Ok(())
    }

    /// Apply `command` through `kovan_core::command::apply`, loading what
    /// it asks for, and write its change set into the files: every file is
    /// checked to still hold the revision the command read before any is
    /// written, so a change set lands whole or not at all.
    ///
    /// # Errors
    /// The core's refusal, a document with no place here, or a file that
    /// changed since it was read; the library is unchanged.
    pub fn run(&mut self, command: &ResearchCommand) -> Result<(), String> {
        let mut ws = ResearchWorkspace::new();
        let applied = loop {
            match apply(&mut ws, command) {
                Ok(a) => break a,
                Err(ApplyError::Missing(key)) => match self.load(&mut ws, key) {
                    Ok(()) => {}
                    Err(e) => return Err(e),
                },
                Err(e) => return Err(e.to_string()),
            }
        };
        match self.persist(&applied.changes) {
            Ok(()) => {}
            Err(e) => return Err(e),
        }
        self.edits += 1;
        Ok(())
    }

    /// Write `changes` into the files, all or nothing.
    fn persist(&mut self, changes: &ChangeSet) -> Result<(), String> {
        let held = |path: &str| self.files.get(path).map(|b| Revision::of(b));
        let mut writes: Vec<(String, Option<Vec<u8>>)> = Vec::new();
        for c in &changes.changes {
            let path = match self.path_of(&c.key) {
                Some(p) => p,
                None => return Err(format!("no file for {:?} in this library", c.key)),
            };
            if held(&path) != c.base {
                return Err(format!("{path} changed since it was read"));
            }
            writes.push((path, Some(c.new_text.clone().into_bytes())));
        }
        for b in &changes.binaries {
            if held(&b.path) != b.base {
                return Err(format!("{} changed since it was read", b.path));
            }
            writes.push((b.path.clone(), Some(b.bytes.clone())));
        }
        for d in &changes.deletions {
            match held(&d.path) {
                None => {}
                Some(r) if r == d.base => writes.push((d.path.clone(), None)),
                Some(_) => return Err(format!("{} changed since it was read", d.path)),
            }
        }
        let relists = writes.iter().any(|(p, _)| p == "kovan_root.toml" || p.ends_with("kovan.toml"));
        for (path, bytes) in writes {
            match bytes {
                Some(b) => {
                    self.files.insert(path, b);
                }
                None => {
                    self.files.remove(&path);
                }
            }
        }
        if relists {
            self.listing = match Listing::from_files(&self.files) {
                Ok(l) => l,
                Err(e) => return Err(e),
            };
        }
        Ok(())
    }

    /// The mind-map links that join `node` to another, as the desktop's
    /// map draws them (either direction), in file order, without repeats.
    pub fn links_of(&self, node: &NodeId) -> Vec<NodeId> {
        let text = match self.files.get("mindmap/connections.toml").map(|b| std::str::from_utf8(b)) {
            Some(Ok(t)) => t,
            Some(Err(_)) | None => "",
        };
        let mut out: Vec<NodeId> = Vec::new();
        for c in kovan_core::research::links::parse(text) {
            let other = if &c.source == node {
                c.target
            } else if &c.target == node {
                c.source
            } else {
                continue;
            };
            if !out.contains(&other) {
                out.push(other);
            }
        }
        out
    }

    /// The library as a ZIP again, `exported_at` stamped in its manifest:
    /// what the desktop's Import ZIP (or `kovan-cli import-zip`) takes.
    /// Unedited, it is the ZIP that was opened, apart from that time.
    ///
    /// # Errors
    /// The ZIP writer's message.
    pub fn export_zip(&self, exported_at: &str) -> Result<Vec<u8>, String> {
        let manifest = kovan_core::interop::edited_manifest(&self.manifest, &self.files, exported_at);
        kovan_core::archive::write_zip(&manifest, &self.files)
    }

    /// The name to save an export under: the opened ZIP's, marked edited.
    pub fn export_name(&self) -> String {
        let stem = self.name.strip_suffix(".zip").unwrap_or(&self.name);
        let stem = stem.strip_suffix("-edited").unwrap_or(stem);
        format!("{stem}-edited.zip")
    }
}

/// Read, check and list a library ZIP.
///
/// # Errors
/// The first check the ZIP fails (not a ZIP, an unsafe entry, a hash that
/// does not match its manifest), or no `kovan_root.toml` in it.
pub fn open_zip(name: &str, bytes: &[u8]) -> Result<OpenedLibrary, String> {
    let (manifest, files) = match kovan_core::archive::read_zip(bytes) {
        Ok(r) => r,
        Err(e) => return Err(e),
    };
    let listing = match Listing::from_files(&files) {
        Ok(l) => l,
        Err(e) => return Err(e),
    };
    Ok(OpenedLibrary { name: name.to_string(), manifest, files, listing, edits: 0 })
}

/// Where opening a library stands.
#[derive(Debug, Clone, Default)]
pub enum LoadState {
    /// Nothing opened yet.
    #[default]
    Empty,
    /// The named ZIP is being read and checked.
    Reading(String),
    /// Opened.
    Ready(Arc<OpenedLibrary>),
    /// The named ZIP was refused, with the reason.
    Failed { name: String, reason: String },
}

/// Opens library ZIPs off the frame into shared state.
#[derive(Clone, Default)]
pub struct LibraryLoader {
    state: Arc<RwLock<LoadState>>,
}

impl LibraryLoader {
    /// The current state, when it is not being written this instant.
    pub fn state(&self) -> Option<LoadState> {
        match self.state.try_read() {
            Ok(s) => Some(s.clone()),
            Err(_) => None,
        }
    }

    fn set(state: &Arc<RwLock<LoadState>>, value: LoadState) {
        if let Ok(mut s) = state.write() {
            *s = value;
        }
    }

    /// Start reading `bytes` (a ZIP named `name`); `repaint` is called when
    /// it is done. Replaces whatever was open once it succeeds or fails.
    pub fn open(&self, name: String, bytes: Vec<u8>, repaint: impl Fn() + Send + 'static) {
        Self::set(&self.state, LoadState::Reading(name.clone()));
        let state = self.state.clone();
        let work = move || {
            let next = match open_zip(&name, &bytes) {
                Ok(lib) => LoadState::Ready(Arc::new(lib)),
                Err(reason) => LoadState::Failed { name, reason },
            };
            Self::set(&state, next);
            repaint();
        };
        #[cfg(target_arch = "wasm32")]
        wasm_bindgen_futures::spawn_local(async move { work() });
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::spawn(work);
    }

    /// Apply `command` to the opened library ([`OpenedLibrary::run`]), on a
    /// copy swapped in only when it succeeds, so a frame still holding the
    /// old library keeps a consistent one. Commands come from clicks, so
    /// the copy (the library's bytes) is paid once per edit, not per frame.
    ///
    /// # Errors
    /// No library is open, or the command's error; nothing changed.
    pub fn run(&self, command: &ResearchCommand) -> Result<(), String> {
        let mut guard = match self.state.write() {
            Ok(g) => g,
            Err(_) => return Err("the library is busy".to_string()),
        };
        match &mut *guard {
            LoadState::Ready(lib) => {
                let mut next = (**lib).clone();
                let r = next.run(command);
                if r.is_ok() {
                    *lib = Arc::new(next);
                }
                r
            }
            _ => Err("no library is open".to_string()),
        }
    }

    /// Report that a file could not even be read (the picker's error).
    pub fn fail(&self, name: String, reason: String) {
        Self::set(&self.state, LoadState::Failed { name, reason });
    }

    /// Read the file at `path` and open it, all off the frame (native: the
    /// path the file dialog chose).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open_path(&self, path: std::path::PathBuf, repaint: impl Fn() + Send + 'static) {
        let name = match path.file_name() {
            Some(n) => n.to_string_lossy().into_owned(),
            None => path.display().to_string(),
        };
        Self::set(&self.state, LoadState::Reading(name.clone()));
        let state = self.state.clone();
        std::thread::spawn(move || {
            let next = match std::fs::read(&path) {
                Ok(bytes) => match open_zip(&name, &bytes) {
                    Ok(lib) => LoadState::Ready(Arc::new(lib)),
                    Err(reason) => LoadState::Failed { name, reason },
                },
                Err(e) => LoadState::Failed { name, reason: e.to_string() },
            };
            Self::set(&state, next);
            repaint();
        });
    }

    /// Wait (natively, in tests) until the loader is not reading.
    #[cfg(all(test, not(target_arch = "wasm32")))]
    fn settle(&self) -> LoadState {
        for _ in 0..500 {
            match self.state() {
                Some(LoadState::Reading(_)) | None => std::thread::sleep(std::time::Duration::from_millis(5)),
                Some(s) => return s,
            }
        }
        panic!("the loader never finished");
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use kovan_core::entity::{Access, CiteKey, EntityConfig};
    use kovan_core::interop::{sha256_hex, ManifestFile, FORMAT};

    /// A small library's files and a ZIP of them, as a desktop export
    /// writes it (`kovan_core::archive::write_zip`, the desktop's writer).
    pub(crate) fn sample_zip() -> Vec<u8> {
        let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        let mut put = |p: &str, b: Vec<u8>| {
            files.insert(p.to_string(), b);
        };
        put("kovan_root.toml", b"schema_version = 1\n[library]\nid = \"lib\"\nname = \"Lib\"\n".to_vec());
        let toml = |c: &EntityConfig| toml::to_string_pretty(c).unwrap().into_bytes();
        put("topics/htgrs/kovan.toml", toml(&EntityConfig::topic("htgrs", "High-temperature gas reactors")));
        put("topics/htgrs/fuel/kovan.toml", toml(&EntityConfig::topic("fuel", "Fuel")));
        put("projects/thesis/kovan.toml", toml(&EntityConfig::project("thesis", "Thesis")));
        let paper = EntityConfig::paper(CiteKey::parse("wang2018").unwrap(), Access::Open)
            .with_topics(["htgrs/fuel"])
            .with_projects(["thesis"]);
        put("papers/2018/wang2018/kovan.toml", toml(&paper));
        put("papers/2018/wang2018/wang2018.md", b"## Summary\n\nTRISO fuel holds its fission products.\n".to_vec());
        let manifest = Manifest {
            format: FORMAT,
            exported_at: "2026-12-17T00:00:00Z".into(),
            source_commit: String::new(),
            files: files
                .iter()
                .map(|(p, b)| ManifestFile { path: p.clone(), sha256: sha256_hex(b), base_sha256: None, added: false })
                .collect(),
            removed: Vec::new(),
            corpus_refs: Vec::new(),
            submodules: Vec::new(),
        };
        kovan_core::archive::write_zip(&manifest, &files).unwrap()
    }

    /// Methodology: open a ZIP written by the desktop's ZIP writer; then a
    /// copy with one byte of the notes changed (the manifest's hash no
    /// longer matches), and bytes that are not a ZIP. Pass: the first lists
    /// 3 concepts and 1 paper with its notes; the others are refused and
    /// nothing is listed.
    ///
    /// Result (2026-12-17): passes.
    #[test]
    fn a_library_zip_opens_and_a_tampered_one_is_refused() {
        let zip = sample_zip();
        // For the page's screenshot check: the sample ZIP, where asked.
        if let Ok(path) = std::env::var("KOVAN_WEB_SAMPLE_ZIP") {
            std::fs::write(path, &zip).unwrap();
        }
        let lib = open_zip("lib.zip", &zip).unwrap();
        assert_eq!(lib.listing.collections.len(), 3);
        let paper = lib.paper("wang2018").unwrap();
        assert!(lib.notes(paper).unwrap().contains("TRISO"));
        assert_eq!(lib.manifest.exported_at, "2026-12-17T00:00:00Z");

        // The notes are stored compressed; tamper through the writer with a
        // manifest that names the old hash.
        let mut files = lib.files.clone();
        files.insert("papers/2018/wang2018/wang2018.md".into(), b"## Summary\n\nchanged\n".to_vec());
        let bad = kovan_core::archive::write_zip(&lib.manifest, &files).unwrap();
        assert!(open_zip("bad.zip", &bad).is_err());
        assert!(open_zip("x.zip", b"not a zip").unwrap_err().contains("not a ZIP"));
    }

    /// The loader reads off the frame, reports a refusal with the file's
    /// name, and a later good ZIP replaces it.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn the_loader_opens_off_the_frame_and_reports_refusals() {
        let loader = LibraryLoader::default();
        assert!(matches!(loader.state(), Some(LoadState::Empty)));
        loader.open("x.zip".into(), b"nope".to_vec(), || {});
        match loader.settle() {
            LoadState::Failed { name, .. } => assert_eq!(name, "x.zip"),
            other => panic!("{other:?}"),
        }
        loader.open("lib.zip".into(), sample_zip(), || {});
        match loader.settle() {
            LoadState::Ready(lib) => assert_eq!(lib.listing.papers.len(), 1),
            other => panic!("{other:?}"),
        }
        // From a path, as the native file dialog gives it.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mine.zip");
        std::fs::write(&path, sample_zip()).unwrap();
        loader.open_path(path, || {});
        match loader.settle() {
            LoadState::Ready(lib) => assert_eq!(lib.name, "mine.zip"),
            other => panic!("{other:?}"),
        }
        loader.open_path(dir.path().join("missing.zip"), || {});
        assert!(matches!(loader.settle(), LoadState::Failed { .. }));
        loader.fail("y.zip".into(), "picker".into());
        assert!(matches!(loader.state(), Some(LoadState::Failed { .. })));
    }
    /// Methodology: open the sample library, link a concept to the paper
    /// through `ResearchCommand::Link` (the desktop's command), link it
    /// again (the core refuses), then remove the link from the other end; export at each
    /// step, reopen the export with `open_zip`, and plan its re-import
    /// against the desktop export with `plan_reimport`. Pass: the link
    /// lands in `mindmap/connections.toml` once, the repeat changes nothing, and it is listed from both
    /// ends; the edited export reopens with the link and its manifest marks
    /// the new file `added`, which re-imports as Add; once the link is
    /// removed the connections file is still there (empty of links) and
    /// still Add; an unedited export's manifest equals the source but for
    /// its time. Result 2026-12-18: as stated.
    #[test]
    fn links_made_in_the_browser_export_for_the_desktop() {
        use kovan_core::command::LinkCommand;
        use kovan_core::interop::{plan_reimport, Decision};
        use kovan_core::node_id::Namespace;
        let zip = sample_zip();
        let mut lib = open_zip("lib.zip", &zip).unwrap();
        let unedited = open_zip("x.zip", &lib.export_zip("2026-12-18T00:00:00Z").unwrap()).unwrap();
        let mut expect = lib.manifest.clone();
        expect.exported_at = "2026-12-18T00:00:00Z".into();
        assert_eq!(unedited.manifest, expect);
        assert_eq!(lib.export_name(), "lib-edited.zip");

        let fuel = NodeId::concept(Namespace::Library, "htgrs/fuel");
        let wang = NodeId::literature(Namespace::Library, "wang2018");
        let add = ResearchCommand::Link(LinkCommand::Add { source: fuel.clone(), target: wang.clone() });
        lib.run(&add).unwrap();
        assert!(lib.run(&add).unwrap_err().contains("already linked"));
        assert_eq!(lib.links_of(&fuel), vec![wang.clone()]);
        assert_eq!(lib.links_of(&wang), vec![fuel.clone()]);
        assert_eq!(lib.edits, 1);

        let out = lib.export_zip("2026-12-18T01:00:00Z").unwrap();
        let back = open_zip("lib-edited.zip", &out).unwrap();
        assert_eq!(back.links_of(&fuel), vec![wang.clone()]);
        let entry = back.manifest.files.iter().find(|f| f.path == "mindmap/connections.toml").unwrap();
        assert!(entry.added);
        let (_, held) = kovan_core::archive::read_zip(&zip).unwrap();
        let plan = plan_reimport(&back.manifest, &back.files, &held);
        assert!(plan.iter().any(|(p, d)| p == "mindmap/connections.toml" && matches!(d, Decision::Add)));
        assert!(plan.iter().all(|(p, d)| p == "mindmap/connections.toml" || matches!(d, Decision::Same)));

        lib.run(&ResearchCommand::Link(LinkCommand::Remove { a: wang.clone(), b: fuel.clone() })).unwrap();
        assert!(lib.links_of(&fuel).is_empty());
        let back = open_zip("again.zip", &lib.export_zip("2026-12-18T02:00:00Z").unwrap()).unwrap();
        assert!(back.links_of(&wang).is_empty());
        assert!(back.manifest.files.iter().any(|f| f.path == "mindmap/connections.toml" && f.added));
    }

    /// Methodology: link in a library that a frame still holds (an `Arc`
    /// clone, as `LibraryLoader::state` hands out), through
    /// `LibraryLoader::run`; and with no library open. Pass: the loader's
    /// library has the link and the held copy does not; with none open the
    /// command is refused. Result 2026-12-18: as stated.
    #[test]
    fn the_loader_applies_a_command_to_the_open_library() {
        use kovan_core::command::LinkCommand;
        use kovan_core::node_id::Namespace;
        let loader = LibraryLoader::default();
        let a = NodeId::concept(Namespace::Library, "htgrs");
        let b = NodeId::concept(Namespace::Library, "thesis");
        let cmd = ResearchCommand::Link(LinkCommand::Add { source: a.clone(), target: b.clone() });
        assert!(loader.run(&cmd).is_err());
        loader.open("lib.zip".into(), sample_zip(), || {});
        let held = match loader.settle() {
            LoadState::Ready(lib) => lib,
            _ => panic!("the sample library opens"),
        };
        loader.run(&cmd).unwrap();
        assert!(held.links_of(&a).is_empty());
        match loader.state() {
            Some(LoadState::Ready(lib)) => assert_eq!(lib.links_of(&a), vec![b]),
            _ => panic!("still open"),
        }
    }
}
