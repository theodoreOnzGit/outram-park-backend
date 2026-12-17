// SPDX-License-Identifier: AGPL-3.0-only
//! A kovan research library opened from a ZIP (#2133, step 2): the bytes a
//! desktop export (`kovan-cli export-zip`, or the desktop's Export ZIP)
//! wrote, read and checked by `kovan_core::archive::read_zip` (every entry
//! name, size cap and SHA-256 against the manifest) and listed by
//! `kovan_core::library::Listing`, the same rules as the desktop index
//! (pinned by `kovan-notes`' `a_zip_lists_the_same_concepts_and_papers_as_the_desktop`).
//!
//! Read-only: nothing here writes. Edits come with step 3, through
//! `ResearchCommand`. No egui, so it is tested on every target.
//!
//! Nothing on a frame waits: [`LibraryLoader::open`] reads the ZIP off the
//! frame (a thread natively; on the web a task after the frame that shows
//! "Reading…", as the browser has no thread here) into shared state the UI
//! polls with `try_read`.

use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use kovan_core::interop::Manifest;
use kovan_core::library::{Listing, Paper};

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
    Ok(OpenedLibrary { name: name.to_string(), manifest, files, listing })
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
}
