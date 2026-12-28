// SPDX-License-Identifier: AGPL-3.0-only
//! The app's one file picker (GitHub #2097): the shared [`FileDialog`], the
//! action a pending pick feeds ([`FileDialogTarget`]), and the
//! [`PickedFile`] it hands back. Moved out of `app/mod.rs` on 2026-12-16.
//!
//! Like the setup dialog's `SetupRequest` and the mindmap's
//! `MindmapAction`, the picker does not act on a pick itself: [`FilePicker::ui`]
//! returns a [`PickedFile`], and `DigitiseApp::handle_picked_file` routes it.

use eframe::egui;
use egui_file_dialog::FileDialog;

/// Which action a pending file-dialog pick should feed into. One
/// [`FileDialog`] instance is shared by every "open a file" button in this
/// window (op-689u: "file picker for the digitiser (and PDF reader once it
/// exists)") rather than one picker per action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FileDialogTarget {
    /// Picked path becomes the digitiser's plot image (`DigitiseApp::load_image`).
    Image,
    /// Picked path is opened in the PDF reader (`PdfReaderState::open`).
    Pdf,
    /// Picked path becomes the dataset JSON export path (op-jtna).
    JsonExport,
    /// Picked path becomes the dataset CSV export path (op-jtna).
    CsvExport,
    /// Picked directory is opened (or discovered from) as a Kovan root
    /// (op-9vo6.3, §2's "Open Kovan Folder…").
    KovanRootOpen,
    /// Picked directory becomes a new Kovan root (op-9vo6.3, §2's
    /// "+ Create Kovan Folder…").
    KovanRootCreate,
    /// Picked file is previewed for ingestion into the open root
    /// (op-9vo6.9, §22's "+ Ingest Literature").
    PdfIngest,
    /// Picked file is loaded into the `kopitiam-neovim`-backed editor
    /// (op-9vo6.17). No extension filter — any text file is fair game for
    /// a general-purpose text editor.
    KvimFile,
    /// Picked directory fills the setup dialog's Kovan-folder field (#255).
    SetupFolder,
    /// Picked directory fills the standard-corpus folder field (2026-10-06).
    StandardCorpusFolder,
    /// Picked directory is the workspace the Code Map view draws (#734).
    CodeMapWorkspace,
    /// Picked directory is the crate the Codegen tab opens (gh:#2179).
    CodegenCrate,
    /// Picked file is a `code_map.json` for the Code Map view (#734).
    CodeMapJson,
    /// Picked path is where the Code Review view's "Signing key" window
    /// exports the chosen key's encrypted file (GitHub #1020).
    KeyExport,
    /// Picked file is a key file the "Signing key" window imports (#1020).
    KeyImport,
    /// Picked CSV (#2106) or PNG (#2136) becomes a Craft Report dataset.
    ReportResult,
    /// Picked file is a reviewer's document, kept unchanged (#2117).
    ReviewerDocument,
    /// Picked directory holds a Give Peer Review (#2118).
    PeerReviewFolder,
    /// Picked PDF is a confidential manuscript, read without ingesting it
    /// (#2118).
    Manuscript,
    /// Picked path is where a Craft Report's bibliography is saved (#2132,
    /// maintainer 2026-12-16: "I'd rather have file dialog which shows me
    /// where to export the bib file").
    BibliographyExport,
    /// Picked path is where a Craft Report graph is saved as a PNG (#2136).
    GraphPng,
    /// Picked PDF is attached to the website record being shown.
    AttachPdf,
}

impl FileDialogTarget {
    /// Every target, for the tests that check each one against the
    /// dialog's registered filters (#2136).
    #[cfg(test)]
    const ALL: [FileDialogTarget; 22] = [
        Self::Image,
        Self::Pdf,
        Self::JsonExport,
        Self::CsvExport,
        Self::KovanRootOpen,
        Self::KovanRootCreate,
        Self::PdfIngest,
        Self::KvimFile,
        Self::SetupFolder,
        Self::StandardCorpusFolder,
        Self::CodeMapWorkspace,
        Self::CodegenCrate,
        Self::CodeMapJson,
        Self::KeyExport,
        Self::KeyImport,
        Self::ReportResult,
        Self::ReviewerDocument,
        Self::PeerReviewFolder,
        Self::Manuscript,
        Self::BibliographyExport,
        Self::GraphPng,
        Self::AttachPdf,
    ];

    /// Whether this target picks a directory (`pick_directory`) rather than
    /// a file — see [`FilePicker::open`].
    pub(super) fn is_directory(self) -> bool {
        matches!(
            self,
            Self::KovanRootOpen
                | Self::KovanRootCreate
                | Self::SetupFolder
                | Self::StandardCorpusFolder
                | Self::CodeMapWorkspace
                | Self::CodegenCrate
                | Self::PeerReviewFolder
        )
    }

    /// Whether this target opens an existing file (`pick_file`) or names a
    /// new one to write (`save_file`) — see [`FilePicker::open`].
    /// Meaningless for a directory target; checked after `is_directory`.
    pub(super) fn is_save(self) -> bool {
        matches!(
            self,
            Self::JsonExport | Self::CsvExport | Self::KeyExport | Self::BibliographyExport | Self::GraphPng
        )
    }

    /// The file-filter name (matching one of the names registered on
    /// [`FileDialog`] in [`FilePicker::default`]) this target should default
    /// to, so "Open PDF…" doesn't come up filtered to "Images" and
    /// vice versa (op-nje6). `None` for a directory target, which has no
    /// file-extension filter to select.
    pub(super) fn default_filter(self) -> Option<&'static str> {
        match self {
            Self::Image => Some("Images"),
            Self::Pdf | Self::PdfIngest | Self::AttachPdf => Some("PDF"),
            Self::JsonExport | Self::CodeMapJson => Some("JSON"),
            Self::CsvExport => Some("CSV"),
            Self::ReportResult => Some("CSV or PNG"),
            Self::GraphPng => Some("PNG"),
            Self::Manuscript => Some("PDF"),
            Self::KeyExport | Self::KeyImport => Some("Kovan key"),
            Self::BibliographyExport => Some("BibTeX"),
            Self::KovanRootOpen
            | Self::KovanRootCreate
            | Self::SetupFolder
            | Self::StandardCorpusFolder
            | Self::CodeMapWorkspace
            | Self::CodegenCrate
            | Self::KvimFile
            | Self::ReviewerDocument
            | Self::PeerReviewFolder => None,
        }
    }
}

/// A finished pick: the path, and the action that asked for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PickedFile {
    pub(super) target: FileDialogTarget,
    pub(super) path: std::path::PathBuf,
}

/// The shared file dialog and the action its pending pick feeds.
pub(super) struct FilePicker {
    dialog: FileDialog,
    /// The action waiting on the open dialog; `None` when no pick is pending.
    pub(super) target: Option<FileDialogTarget>,
}

impl Default for FilePicker {
    fn default() -> Self {
        Self {
            dialog: FileDialog::new()
                .add_file_filter_extensions("Images", vec!["png", "jpg", "jpeg"])
                .add_file_filter_extensions("PDF", vec!["pdf"])
                .add_file_filter_extensions("JSON", vec!["json"])
                .add_file_filter_extensions("Kovan key", vec!["kovankey"])
                .add_file_filter_extensions("BibTeX", vec!["bib"])
                // #2136: Import CSV asked for this filter, never registered,
                // so the dialog did not show CSV files.
                .add_file_filter_extensions("CSV", vec!["csv"])
                .add_file_filter_extensions("CSV or PNG", vec!["csv", "png"])
                .add_file_filter_extensions("PNG", vec!["png"])
                .default_file_filter("Images"),
            target: None,
        }
    }
}

impl FilePicker {
    /// Open the dialog for `target`, selecting the filter (or save
    /// extension) that matches it first, op-nje6's fix for the picker always
    /// coming up filtered to "Images" regardless of what was being opened.
    /// `file_name` is the default name for a save target (the exported
    /// key's own name, GitHub #1020); empty for none.
    pub(super) fn open(&mut self, target: FileDialogTarget, file_name: &str) {
        // The dialog's own default: the folder the last pick came from.
        self.dialog.config_mut().opening_mode = egui_file_dialog::OpeningMode::LastPickedDir;
        self.open_target(target, file_name);
    }

    /// [`Self::open`] in folder `dir`, whatever was picked before: the
    /// picker opens where the current value is (the file-picker rule).
    pub(super) fn open_in(&mut self, target: FileDialogTarget, dir: &std::path::Path, file_name: &str) {
        self.dialog.config_mut().opening_mode = egui_file_dialog::OpeningMode::AlwaysInitialDir;
        self.dialog.config_mut().initial_directory = dir.to_path_buf();
        self.open_target(target, file_name);
    }

    fn open_target(&mut self, target: FileDialogTarget, file_name: &str) {
        self.dialog.config_mut().default_file_name = file_name.to_string();
        self.target = Some(target);
        if target.is_directory() {
            self.dialog.pick_directory();
            return;
        }
        self.dialog.config_mut().default_file_filter = target.default_filter().map(str::to_string);
        if target.is_save() {
            self.dialog.save_file();
        } else {
            self.dialog.pick_file();
        }
    }

    /// A path the dialog picked, paired with the action that asked for it.
    /// `None` when no pick was pending, so a stray pick is dropped.
    pub(super) fn picked(&mut self, path: &std::path::Path) -> Option<PickedFile> {
        match self.target.take() {
            Some(target) => Some(PickedFile { target, path: path.to_path_buf() }),
            None => None,
        }
    }

    /// Draw the dialog for this frame, and return the pick it finished, if
    /// any. GUI drawing: reached headlessly through [`Self::picked`], which
    /// does the routing half.
    pub(super) fn ui(&mut self, ctx: &egui::Context) -> Option<PickedFile> {
        self.dialog.update(ctx);
        match self.dialog.take_picked() {
            Some(path) => self.picked(&path),
            None => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pick_is_handed_back_with_the_action_that_asked_for_it() {
        let mut picker = FilePicker::default();
        assert_eq!(picker.picked(std::path::Path::new("/stray.pdf")), None);
        picker.open(FileDialogTarget::Pdf, "");
        assert_eq!(picker.target, Some(FileDialogTarget::Pdf));
        let picked = picker.picked(std::path::Path::new("/a.pdf"));
        assert_eq!(
            picked,
            Some(PickedFile { target: FileDialogTarget::Pdf, path: "/a.pdf".into() })
        );
        assert_eq!(picker.target, None, "a pick is used once");
    }

    #[test]
    fn each_target_picks_the_right_kind_of_path() {
        assert!(FileDialogTarget::SetupFolder.is_directory());
        assert!(!FileDialogTarget::Pdf.is_directory());
        assert!(FileDialogTarget::KeyExport.is_save());
        assert!(!FileDialogTarget::KeyImport.is_save());
        assert_eq!(FileDialogTarget::PdfIngest.default_filter(), Some("PDF"));
        assert_eq!(FileDialogTarget::KvimFile.default_filter(), None);
        let mut picker = FilePicker::default();
        picker.open(FileDialogTarget::CodeMapWorkspace, "");
        assert_eq!(picker.target, Some(FileDialogTarget::CodeMapWorkspace));
        picker.open(FileDialogTarget::KeyExport, "alice.kovankey");
        assert_eq!(picker.target, Some(FileDialogTarget::KeyExport));
    }

    /// #2136: every target's filter is one the dialog has, so no dialog
    /// opens unable to show the files it asks for (Import CSV did).
    #[test]
    fn every_target_filter_is_registered() {
        let mut picker = FilePicker::default();
        let names: Vec<String> = picker.dialog.config_mut().file_filters.iter().map(|f| f.name.clone()).collect();
        for t in FileDialogTarget::ALL {
            if let Some(f) = t.default_filter() {
                assert!(names.iter().any(|n| n == f), "{t:?} asks for filter {f:?}, registered: {names:?}");
            }
        }
        assert_eq!(FileDialogTarget::ReportResult.default_filter(), Some("CSV or PNG"));
        assert!(FileDialogTarget::GraphPng.is_save());
    }

    /// The bibliography's save dialog (#2132) saves a `.bib` and opens in
    /// the folder it is given, every time; an ordinary open goes back to
    /// the folder of the last pick.
    #[test]
    fn the_bibliography_dialog_saves_a_bib_in_the_given_folder() {
        assert!(FileDialogTarget::BibliographyExport.is_save());
        assert!(!FileDialogTarget::BibliographyExport.is_directory());
        assert_eq!(FileDialogTarget::BibliographyExport.default_filter(), Some("BibTeX"));
        let d = tempfile::tempdir().expect("tempdir");
        let mut picker = FilePicker::default();
        picker.open_in(FileDialogTarget::BibliographyExport, d.path(), "loop.bib");
        assert_eq!(picker.target, Some(FileDialogTarget::BibliographyExport));
        assert_eq!(picker.dialog.config_mut().initial_directory, d.path());
        assert_eq!(picker.dialog.config_mut().default_file_name, "loop.bib");
        assert_eq!(picker.dialog.config_mut().opening_mode, egui_file_dialog::OpeningMode::AlwaysInitialDir);
        picker.open(FileDialogTarget::Pdf, "");
        assert_eq!(picker.dialog.config_mut().opening_mode, egui_file_dialog::OpeningMode::LastPickedDir);
    }
}
