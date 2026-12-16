//! The startup screen (op-9vo6.3, GitHub issue #35 §2): "KOVAN / Recent
//! Kovan folders / [ Open Kovan Folder… ] / [ + Create Kovan Folder… ]" —
//! replacing the previous default of launching straight into the PDF
//! reader.
//!
//! **CHANGED 2026-12-16 (#2103):** the "Recent Kovan folders" list is no
//! longer shown (deprecated, "too much info"); the screen keeps the folder
//! open now, Open, Create and Set up repositories. The recent-roots file
//! below is still written and read, for reopening the last folder.
//!
//! This module owns no [`egui_file_dialog::FileDialog`] of its own —
//! [`super::DigitiseApp`] already has one shared instance (see
//! `FileDialogTarget`) — so [`HomeState::ui`] returns a [`HomeAction`] when
//! a directory picker needs to be opened, and the caller feeds a picked
//! directory back in through [`HomeState::open_dir`] /
//! [`HomeState::begin_create`].
//!
//! # Recent-roots persistence
//!
//! §2/§5's own instruction: "Recent-roots list is local state -> .kovan/ or
//! the XDG config dir, never tracked." There is by definition no open root
//! at this screen, so `.kovan/` isn't an option yet — this uses the OS
//! config directory instead, the same `directories::ProjectDirs` pattern
//! `njoy-outram-park-fork::acquire` already uses for its own cache dir.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Color32};
use serde::{Deserialize, Serialize};

use crate::root::{KovanRoot, RootConfig};

/// How many recent roots to remember. A plain list, not a priority queue —
/// small enough that trimming on every push is cheap.
const MAX_RECENT: usize = 10;

fn recent_roots_path() -> Option<PathBuf> {
    // Tests open throwaway folders; they must not land in the user's real
    // recent list (seen 2026-09-22: `/tmp/.tmp…` entries on the home page).
    if cfg!(test) {
        return None;
    }
    directories::ProjectDirs::from("org", "OUTRAM PARK", "kovan")
        .map(|d| d.config_dir().join("recent_roots.toml"))
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct RecentRootsFile {
    #[serde(default)]
    roots: Vec<PathBuf>,
}

fn load_recent_roots() -> Vec<PathBuf> {
    let Some(path) = recent_roots_path() else {
        return Vec::new();
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    toml::from_str::<RecentRootsFile>(&text)
        .map(|f| f.roots)
        .unwrap_or_default()
}

fn save_recent_roots(roots: &[PathBuf]) {
    let Some(path) = recent_roots_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let file = RecentRootsFile {
        roots: roots.to_vec(),
    };
    if let Ok(text) = toml::to_string_pretty(&file) {
        let _ = std::fs::write(path, text);
    }
}

fn push_recent(roots: &mut Vec<PathBuf>, path: PathBuf) {
    roots.retain(|p| p != &path);
    roots.insert(0, path);
    roots.truncate(MAX_RECENT);
    save_recent_roots(roots);
}

/// What reopening the last library at launch found (GitHub #2090).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reopen {
    /// No library has been opened before: Home shows as usual.
    NoRecent,
    /// The most recent library's folder is gone: Home says so.
    Missing(PathBuf),
    /// The folder is there but is no longer a Kovan folder: Home shows the
    /// error [`HomeState::open_dir`] set.
    NotARoot(PathBuf),
    /// The library is open.
    Opened(PathBuf),
}

/// A directory the "Open"/"Create" pickers just returned — the caller
/// (`DigitiseApp`) should call [`HomeState::open_dir`] or
/// [`HomeState::begin_create`] with it, matching which dialog was open.
pub enum HomeAction {
    RequestOpenDialog,
    RequestCreateDialog,
    /// Open the setup dialog, which defines the three repositories: the
    /// user's Kovan repository, open corpus and closed corpus.
    RequestSetupRepos,
}

/// State for the startup screen. Owns the recent-roots list and, once one
/// is open, the [`KovanRoot`] itself — `DigitiseApp` reads
/// [`HomeState::root`] to decide whether to show this screen or the Wiki
/// (§8: "after opening a root, land in the Wiki").
pub struct HomeState {
    recent_roots: Vec<PathBuf>,
    root: Option<KovanRoot>,
    /// Directory picked for "+ Create Kovan Folder…", awaiting the small
    /// id/name prompt (§5's `[library] id/name`) before
    /// [`KovanRoot::create`] actually runs.
    pending_create_dir: Option<PathBuf>,
    /// A folder "+ Create Kovan Folder…" just made, for the app to give its
    /// corpora ([`Self::take_created`]).
    created: Option<PathBuf>,
    new_library_id: String,
    new_library_name: String,
    message: String,
    message_is_error: bool,
}

impl Default for HomeState {
    fn default() -> Self {
        Self {
            recent_roots: load_recent_roots(),
            root: None,
            pending_create_dir: None,
            created: None,
            new_library_id: String::new(),
            new_library_name: String::new(),
            message: String::new(),
            message_is_error: false,
        }
    }
}

impl HomeState {
    pub fn root(&self) -> Option<&KovanRoot> {
        self.root.as_ref()
    }

    fn set_error(&mut self, message: impl Into<String>) {
        self.message = message.into();
        self.message_is_error = true;
    }

    fn set_status(&mut self, message: impl Into<String>) {
        self.message = message.into();
        self.message_is_error = false;
    }

    /// A directory was picked for "Open Kovan Folder…", or a recent-roots
    /// entry was clicked. [`KovanRoot::discover`] rather than
    /// [`KovanRoot::open`] — the picked directory may be anywhere inside
    /// the library, not necessarily its exact root.
    pub fn open_dir(&mut self, dir: &Path) {
        match KovanRoot::discover(dir) {
            Ok(root) => {
                push_recent(&mut self.recent_roots, root.path().to_path_buf());
                // Finish or undo a save a crash interrupted (Flow 4,
                // `research_store::recover`) before anything reads the
                // library.
                match crate::research_store::recover(&root) {
                    Ok(reports) => match crate::research_store::describe_recovery(&reports) {
                        Some(line) => {
                            self.set_status(format!("opened {}: {line}", root.path().display()))
                        }
                        None => self.set_status(format!("opened {}", root.path().display())),
                    },
                    Err(e) => self.set_error(format!(
                        "opened {}, but could not check for an interrupted save: {e:?}",
                        root.path().display()
                    )),
                }
                self.root = Some(root);
            }
            Err(e) => self.set_error(format!("not a Kovan folder: {e}")),
        }
    }

    /// Reopen the most recent library (the head of `recent_roots.toml`),
    /// as the app does at launch when no `--root` is given (GitHub #2090).
    /// A folder that no longer exists leaves Home showing with a one-line
    /// notice, and stays in the list so the user can see which it was.
    pub fn reopen_last(&mut self) -> Reopen {
        let dir = match self.recent_roots.first() {
            Some(dir) => dir.clone(),
            None => return Reopen::NoRecent,
        };
        if !dir.is_dir() {
            self.set_error(format!(
                "The last Kovan folder, {}, no longer exists. Pick or open another below.",
                dir.display()
            ));
            return Reopen::Missing(dir);
        }
        self.open_dir(&dir);
        match &self.root {
            Some(_) => Reopen::Opened(dir),
            None => Reopen::NotARoot(dir),
        }
    }

    /// The folder "+ Create Kovan Folder…" just made, once: the app then
    /// clones its corpora.
    pub fn take_created(&mut self) -> Option<PathBuf> {
        self.created.take()
    }

    /// A directory was picked for "+ Create Kovan Folder…" — stash it and
    /// show the id/name prompt rather than creating immediately.
    pub fn begin_create(&mut self, dir: &Path) {
        let default_id = dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "library".to_string());
        self.new_library_id = default_id.clone();
        self.new_library_name = default_id;
        self.pending_create_dir = Some(dir.to_path_buf());
    }

    fn finish_create(&mut self) {
        let Some(dir) = self.pending_create_dir.take() else {
            return;
        };
        if self.new_library_id.trim().is_empty() {
            self.set_error("library id must not be empty");
            self.pending_create_dir = Some(dir);
            return;
        }
        let config = RootConfig::new(self.new_library_id.trim(), self.new_library_name.trim());
        match KovanRoot::create(&dir, config, true) {
            Ok(root) => {
                push_recent(&mut self.recent_roots, root.path().to_path_buf());
                self.set_status(format!("created {}", root.path().display()));
                self.created = Some(root.path().to_path_buf());
                self.root = Some(root);
            }
            Err(e) => {
                self.set_error(format!("could not create Kovan folder: {e}"));
                self.pending_create_dir = Some(dir);
            }
        }
    }

    /// Draw the startup screen. Returns `Some` when a directory picker
    /// needs to be opened by the caller.
    pub fn ui(&mut self, ui: &mut egui::Ui) -> Option<HomeAction> {
        let mut action = None;

        ui.vertical_centered(|ui| {
            ui.add_space(40.0);
            ui.heading("KOVAN");
            // op-ngvq (GH issue #35's 2026-09-01 checkpoint §1): the
            // canonical full expansion belongs on the startup screen;
            // ordinary workspace chrome elsewhere keeps the plain "KOVAN".
            ui.weak("Knowledge Oriented V&V Analysis for Nuclear Sciences");
            ui.add_space(20.0);

            if !self.message.is_empty() {
                let color = if self.message_is_error {
                    Color32::from_rgb(220, 90, 90)
                } else {
                    ui.visuals().weak_text_color()
                };
                ui.colored_label(color, &self.message);
                ui.add_space(10.0);
            }

            if let Some(dir) = self.pending_create_dir.clone() {
                ui.group(|ui| {
                    ui.label(format!("Create Kovan folder in: {}", dir.display()));
                    ui.horizontal(|ui| {
                        ui.label("Library id:");
                        ui.text_edit_singleline(&mut self.new_library_id);
                    });
                    ui.horizontal(|ui| {
                        ui.label("Library name:");
                        ui.text_edit_singleline(&mut self.new_library_name);
                    });
                    ui.horizontal(|ui| {
                        if ui.button("Create").clicked() {
                            self.finish_create();
                        }
                        if ui.button("Cancel").clicked() {
                            self.pending_create_dir = None;
                        }
                    });
                });
                ui.add_space(20.0);
            }

            // #2090: the library open now, and how the choice persists, so
            // this screen reads as the place to change it.
            if let Some(root) = &self.root {
                ui.label(format!("Open now: {}", root.path().display()));
                ui.weak(
                    "Kovan reopens the most recent folder when it starts. \
                     Open another below to switch.",
                );
                ui.add_space(14.0);
            }
            // ~~"Recent Kovan folders" list~~ DEPRECATED 2026-12-16 (#2103,
            // maintainer: "Deprecate the recent lib list, too much info"):
            // the list is no longer drawn. `recent_roots` is still kept,
            // since reopening the last folder at start-up reads it.

            ui.add_space(24.0);
            ui.horizontal(|ui| {
                if ui.button("Open Kovan Folder…").clicked() {
                    action = Some(HomeAction::RequestOpenDialog);
                }
                if ui.button("+ Create Kovan Folder…").clicked() {
                    action = Some(HomeAction::RequestCreateDialog);
                }
                if ui
                    .button("\u{2699} Set up repositories…")
                    .on_hover_text(
                        "Your Kovan repository, open corpus and closed corpus (three GitHub \
                         repositories)",
                    )
                    .clicked()
                {
                    action = Some(HomeAction::RequestSetupRepos);
                }
            });
        });

        action
    }
}

#[cfg(test)]
impl HomeState {
    /// A Home screen whose recent list is `roots`, for the launch tests
    /// (tests never read the user's real `recent_roots.toml`).
    pub(crate) fn with_recent(roots: Vec<PathBuf>) -> Self {
        Self { recent_roots: roots, ..Self::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #2090: launch reopens the most recent library; a missing folder
    /// leaves Home with a notice, and no history leaves Home quiet.
    #[test]
    fn the_last_library_reopens_and_a_missing_one_falls_back_to_home() {
        let dir = tempfile::tempdir().unwrap();
        KovanRoot::create(dir.path(), RootConfig::new("lib", "Lib"), false).unwrap();

        let mut home = HomeState::with_recent(vec![dir.path().to_path_buf()]);
        assert_eq!(home.reopen_last(), Reopen::Opened(dir.path().to_path_buf()));
        assert_eq!(home.root().unwrap().path(), dir.path());

        let gone = dir.path().join("moved-away");
        let mut home = HomeState::with_recent(vec![gone.clone()]);
        assert_eq!(home.reopen_last(), Reopen::Missing(gone.clone()));
        assert!(home.root().is_none());
        assert!(home.message.contains("no longer exists"), "{}", home.message);
        assert_eq!(home.recent_roots, vec![gone]);

        let plain = tempfile::tempdir().unwrap();
        let mut home = HomeState::with_recent(vec![plain.path().to_path_buf()]);
        assert_eq!(home.reopen_last(), Reopen::NotARoot(plain.path().to_path_buf()));
        assert!(home.message_is_error);

        assert_eq!(HomeState::with_recent(Vec::new()).reopen_last(), Reopen::NoRecent);
    }

    #[test]
    fn open_dir_discovers_a_root_from_a_nested_path() {
        let dir = tempfile::tempdir().unwrap();
        KovanRoot::create(dir.path(), RootConfig::new("lib", "Lib"), false).unwrap();
        std::fs::create_dir_all(dir.path().join("papers").join("x")).unwrap();

        let mut home = HomeState::default();
        home.open_dir(&dir.path().join("papers").join("x"));

        assert!(!home.message_is_error, "{}", home.message);
        assert_eq!(home.root().unwrap().path(), dir.path());
    }

    /// Opening a library finishes or undoes a save a crash interrupted
    /// (Flow 4) and says so on the status line.
    #[test]
    fn open_dir_recovers_an_interrupted_save() {
        use kovan_core::document::Revision;
        let dir = tempfile::tempdir().unwrap();
        let root = KovanRoot::create(dir.path(), RootConfig::new("lib", "Lib"), false).unwrap();
        std::fs::write(root.mindmap_markdown(), "old").unwrap();
        let pending = crate::research_store::pending_dir(&root);
        std::fs::create_dir_all(&pending).unwrap();
        std::fs::write(
            pending.join("j.toml"),
            format!(
                "format = 1\n[[entry]]\npath = \"mindmap.md\"\ntemp = \"mindmap.md.kovan-tmp\"\n\
                 before = \"{}\"\nnew = \"{}\"\n",
                Revision::of(b"old"),
                Revision::of(b"new")
            ),
        )
        .unwrap();

        let mut home = HomeState::default();
        home.open_dir(dir.path());

        assert!(!home.message_is_error, "{}", home.message);
        assert!(home.message.contains("undid an interrupted save"), "{}", home.message);
        assert_eq!(std::fs::read_to_string(root.mindmap_markdown()).unwrap(), "old");
        assert!(!pending.join("j.toml").exists());
    }

    #[test]
    fn open_dir_on_a_non_root_sets_an_error_and_no_root() {
        let dir = tempfile::tempdir().unwrap();
        let mut home = HomeState::default();
        home.open_dir(dir.path());
        assert!(home.message_is_error);
        assert!(home.root().is_none());
    }

    #[test]
    fn begin_create_then_finish_create_opens_a_new_root() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("my-lib");
        let mut home = HomeState::default();
        home.begin_create(&target);
        assert_eq!(home.new_library_id, "my-lib");
        home.finish_create();
        assert!(!home.message_is_error, "{}", home.message);
        assert_eq!(home.root().unwrap().path(), target);
    }
}
