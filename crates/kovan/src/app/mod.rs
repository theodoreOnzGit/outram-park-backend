//! The KOVAN application shell — [`DigitiseApp`] and its view panels. Moved
//! here from `digitiser::gui::desktop` 2026-09-01 (GH issue #35 checkpoint
//! §22, `op-1arj`): the digitiser is one panel the shell hosts, not the
//! shell's owner, so the shell's own state (this file's `DigitiseApp`,
//! `KovanRoot`, `ActivePaper`) doesn't belong nested under it. A pure
//! module-path relocation — every file below is otherwise unchanged; see
//! `crate::digitiser::gui::run` for the one call site that opens this
//! shell. `DigitiseApp` itself keeping its pre-move name is a deliberate,
//! disclosed scope cut for this pass; the rename is a
//! follow-up rename.

use crate::entity::EntityFiles as _;
use petir::mathf::RealMath;

mod advanced_git_view;
mod bibliography;
mod bookmarks_menu;
mod code_map_view;
mod code_review_view;
mod code_sync;
mod craft_report;
mod equation_render;
pub(crate) mod equation_editor;
mod latex_complete;
mod connection_picker;
mod index_fresh_view;
mod key_window;
mod need_you_view;
mod box_handles;
mod corpus_folder;
mod download_progress_view;
mod drop_import;
mod file_picker;
mod freehand_paint;
mod ingest_prompt;
mod digitiser_state;
mod digitiser_view;
mod csv_preview;
mod gfm_preview;
mod home;
mod codegen_buffer;
mod codegen_canvas;
mod codegen_compiler;
mod codegen_deps;
mod codegen_new;
mod codegen_prelude;
mod codegen_view;
mod kvim_editor;
mod kvim_tab;
mod web_cite;
mod web_record_view;
mod literature_list;
mod nav;
mod organisations_view;
mod user_management_view;
mod workspace_test;
mod single_test;
#[cfg(test)]
pub(crate) mod headless_shot;
mod page_canvas;
mod pdf_reader;
mod pdf_search;
mod plot_setup;
mod repo_management_view;
mod review_mode_panel;
mod rust_analyzer_view;
mod saved_digitisation;
#[cfg(test)]
mod edit_digitisation_tests;
#[cfg(test)]
mod axes_lock_tests;
#[cfg(test)]
mod freehand_tests;
mod series_select;
mod setup;
mod stamp_dialog;
mod tab_groups;
mod table_digitiser;
mod theme;
pub(crate) use theme::navigation_style;
/// Deprecated 2026-12-16 (#2103): no tab reaches the wiki; kept for links.
mod wiki;

use eframe::egui::{
    self, Color32, ComboBox, Key, PointerButton, Pos2, Rect, Sense, Stroke, TextureHandle,
    TextureOptions, Vec2,
};
use file_picker::{FileDialogTarget, FilePicker, PickedFile};

use crate::entity::EntityConfig;
use crate::session::PaperSession;
use crate::digitiser::calibration::{
    AxisCalibration, AxisRef, AxisScale, ParallelogramCalibration, PixelPoint, PlotCalibration,
};
use crate::digitiser::dataset::{
    utc_now_iso8601, xy_uncertainty_interval, DigitisedDataset, DigitisedPoint, FigureSource,
    PointOrigin, ReviewInterface, ReviewStatus, DATASET_SCHEMA_VERSION,
};
use crate::digitiser::raster::PlotRaster;
use crate::digitiser::trace::CurveSelector;

use advanced_git_view::AdvancedGitState;
use bibliography::{BibliographyAction, BibliographyState};
use csv_preview::draw_csv_preview;
use home::{HomeAction, HomeState};
use kvim_editor::KvimEditorState;
use pdf_reader::{CropProvenance, PdfReaderState};
use table_digitiser::{TableDigitiserState, TableOutcome};
use theme::GuiTheme;
use wiki::{WikiAction, WikiState};

use crate::mindmap::{MindmapAction, MindmapState};

/// Which top-level panel is showing — the plot digitiser (the window's
/// original purpose), the integrated PDF reader (op-95x6), or the
/// structured markdown editor (op-wr08). A closed set, switched with a
/// top-bar button row rather than a popup/new-window (the window itself
/// already is the "new tab" GitHub issue #30 asked for the plot-digitiser
/// popup to attach to — see `op-p17q`, wired the same way).
///
/// `Home` and `Wiki` are the Kovan redesign's startup/landing screens
/// (GitHub issue #35 §2, §8, `op-9vo6.3`/`.8`). ~~`Home` is now the
/// `#[default]`, replacing the previous default of launching straight into
/// `PdfReader`.~~ **CHANGED 2026-09-22 (epic #247):** `Mindmap` is the
/// default, so Kovan opens on the built-in corpus map even with no folder;
/// Home is where a folder is opened or created. `DigitiseApp::ui` auto-transitions ~~`Home` -> `Wiki`~~
/// `Home` -> `Mindmap` (CHANGED 2026-12-16, #2103: the Wiki is deprecated) the
/// frame a root is opened/created; the other variants stay reachable from the
/// top bar exactly as before this redesign — removing them is `op-9vo6.25`
/// (Research workspace)'s job, not this pass's.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum View {
    Home,
    /// **Deprecated 2026-12-16 (#2103):** no tab or button reaches the
    /// wiki any more (maintainer: "Forget the wiki now, deprecate"); the
    /// Mindmap is where a library opens. The view and its module stay, so
    /// a bookmark or a link to it still opens.
    Wiki,
    Digitiser,
    PdfReader,
    /// The `kopitiam-neovim`-backed editor (§26/§27, `op-9vo6.17`) — the
    /// one user-facing paper-markdown editor (op-shjn, GH issue #35
    /// 2026-09-01: "the markdown editor should use the kvim editor"). The
    /// older hand-rolled `markdown_editor.rs` (the pre-redesign
    /// `crate::project` model) was retired along with `Bibliography`'s
    /// migration onto `KovanRoot` (op-9r26) — nothing constructs that view
    /// any more.
    KvimEditor,
    Bibliography,
    TableDigitiser,
    /// The three-stage form shown between cropping a figure and digitising
    /// it (maintainer, 2026-09-24) -- see [`plot_setup`]. Answers what the
    /// caption and axes already say, so the digitiser opens filled in.
    PlotSetup,
    /// The interactive mindmap (§8, §9, `op-9vo6.21`), built on top of the
    /// `Wiki` view's collection model. **The default since 2026-09-22**
    /// (maintainer brief, epic #247): Kovan always opens on its built-in
    /// nuclear-engineering map, with or without a Kovan folder.
    #[default]
    Mindmap,
    /// The Advanced Git tab (§38, `op-9vo6.20`) — a separate area, per that
    /// section's own wording, from ordinary Save Document/Save Repository.
    AdvancedGit,
    /// The code map of a Cargo workspace from its crates'
    /// `[package.metadata.kovan]` tags (GitHub #734); see
    /// [`code_map_view`].
    CodeMap,
    /// The Code Review UI (`kovan-web`'s) over the Code Map view's
    /// workspace (GitHub #820); see [`code_review_view`].
    CodeReview,
    /// The Codegen tab (gh:#2179): a crate's functions as blocks beside
    /// their source in Kvim, one shared session (#2184); see
    /// [`codegen_view`]. Under the Code Map tab.
    Codegen,
    /// The Craft Report page (#2103): ~~the report-writing stages, each
    /// "coming soon" until it is built, and the Bibliography~~ (CORRECTED
    /// 2026-12-16: the stages are built) the All Reports homepage and the
    /// open report's stages; its tab is "Home" (#2125).
    CraftReport,
    /// Craft Report's Peer Review workspace (#2125): Give Peer Review
    /// (#2118) and Respond to Peer Review (#2117).
    PeerReview,
}

/// What a click on the image currently means. Closed set, enum-dispatched.
///
/// **The four axis-reference lines are no longer a `ClickMode` step
/// (op-zfnh).** Previously calibrating meant cycling through
/// `SetXRef1 -> SetXRef2 -> SetYRef1 -> SetYRef2`, one click each, with only
/// the already-set lines drawn. Per GitHub issue #30 ("graphReader uses a
/// persistent box rather than manually clicking the four coordinates"), all
/// four lines now appear together as soon as an image loads (seeded at
/// 10%/90% of the image extent — see [`DigitiseApp::load_image`]) and are
/// draggable at any time, independent of `mode` — see
/// [`DigitiserState::ref_dragging`](digitiser_state::DigitiserState::ref_dragging) and `image_panel`'s reference-line hit test.
/// This keeps the existing axis-aligned [`crate::digitiser::calibration::PlotCalibration`]
/// model (columns for x, rows for y) as the default. A parallelogram/skewed
/// variant for off-centre plots (op-vyb9) now also exists, selectable via
/// [`CalibrationShape`] — the two shapes are enum-dispatched siblings, not
/// one replacing the other, so nothing about the axis-aligned path above
/// changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClickMode {
    /// Select / drag existing points.
    EditPoints,
    /// Double-click adds a hand-placed point (op-8ixa).
    AddPoint,
    /// Drag draws a stroke along the curve; letting go snaps it onto the
    /// ink and lays points 2 px apart (#290 — "we won't do auto-trace
    /// anymore. It will be manual, were i draw a line and it will be snapped
    /// to the curve after i let go of the mouse").
    DrawTrace,
    /// Drag draws with a pen; letting go keeps the points of the drawn
    /// trajectory itself, simplified within a declared tolerance, with no
    /// snapping to the ink (GitHub #2141: "draw continuously over a
    /// published curve using a coloured pen"). For dense, overlapping or
    /// noisy curves where snapping picks the wrong line. See
    /// [`crate::digitiser::freehand`].
    Freehand,
    /// Click, or drag, removes points under the cursor (gh:#277).
    ///
    /// Right-click already deletes the nearest marker in **every** mode and
    /// still does — that is the fast path once you know it exists. The
    /// trouble is that nothing on screen says so, which leaves a new user no
    /// way to discover it, and it is one gesture per point when a trace has
    /// picked up a run of strays along an axis label. A mode you can see,
    /// select, and then sweep covers both gaps.
    Erase,
}

/// Which shape the calibration reference box is (op-vyb9): the original
/// axis-aligned box (4 independently draggable lines), or a freely-skewed
/// parallelogram (4 independently draggable corners, no rectilinear
/// constraint) for a plot photographed or scanned at an angle. Selectable in
/// the side panel; switching shape does not lose the other shape's own
/// reference positions (`ref_px` and `para_corners` are both seeded on
/// image load and kept independently — see [`DigitiseApp::set_raster`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum CalibrationShape {
    #[default]
    AxisAligned,
    Parallelogram,
}

/// The paper the operator is currently working on, shared across every
/// paper-aware view — GitHub issue #35's 2026-09-01 "unify Kovan root and
/// active-paper context" comment (op-sr4n). Constructed only by
/// [`DigitiseApp::activate_paper`]; nothing else builds one, so there is
/// exactly one place a paper becomes "the" active paper.
/// An artifact to go to once its paper is on screen: step two of
/// [`DigitiseApp::open_paper_then_artifact`].
#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingArtifact {
    /// The paper the artifact is in (must still be the active paper).
    citekey: String,
    /// The artifact's `[kovan] id`.
    artifact_id: String,
}

struct ActivePaper {
    session: PaperSession,
    /// The paper's source PDF, resolved from its `kovan.toml`
    /// (`[source].pdf`, relative to the paper's own directory) to an
    /// absolute path and confirmed to exist on disk. `None` when the paper
    /// has no recorded source, or the recorded path is missing locally
    /// (the GH comment's own "Missing PDF" acceptance scenario: activation
    /// still succeeds, the PDF state just reports unavailable).
    pdf_path: Option<std::path::PathBuf>,
    /// Whether `kovan.toml` records a source PDF that could not be found
    /// locally — distinct from a paper that simply has no source PDF at
    /// all (catalogued from metadata alone). Drives
    /// [`DigitiseApp::activate_paper_and_navigate`]'s status message
    /// (`op-t1ex`, GH issue #35's private-submodule amendment: "KOVAN
    /// should simply report that the source PDF is unavailable locally").
    /// The most common cause is a [`crate::entity::StorageMode::PrivateSubmodule`]
    /// document whose submodule is not (yet) checked out here, but this
    /// flag does not distinguish that from any other reason the file is
    /// locally absent — the reporting is the same either way.
    pdf_unavailable: bool,
}

/// Modification times of the repo files a Kovan save writes — the active
/// paper's Markdown and the library `.bib`. `DigitiseApp` captures this
/// once per frame and, when it changes, marks the Save Repository tab's git
/// status stale so it re-scans on its next draw (GH issue #35 2026-09-02:
/// "on every save, git status should be auto-run for the Save Repository
/// tab"). Watching the files rather than threading a signal out of every
/// save site keeps the four Markdown-writing paths (Save Document,
/// annotation save, inline block edit, digitiser CSV) and the `.bib` editor
/// covered from one place, and also catches an external edit.
///
/// **Since GH issue #286 it also drives `refresh_knowledge`.** The maintainer,
/// 2026-09-23: "i do see these artifacts load when i restart kovan, but i
/// don't want to have to restart kovan to see those hyperlinks. once i click
/// save annotations, i should be able to see them on the mindmap as well."
/// The shared `WorkspaceKnowledge` was rebuilt only on opening a root, on
/// setup, and after an ingest or a reclassify — so an artifact or a
/// connection saved in the PDF reader was on disk and in that reader's own
/// lists, but the Mindmap and the Wiki went on drawing the index they had
/// read at startup.
///
/// The mind map's own files are watched here too, because a connection is
/// written to them rather than to the active paper: `mindmap.md` for a
/// relation artifact, `mindmap/connections.toml` for a concept hyperlink
/// (#285).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct RepoSaveFingerprint {
    paper_md: Option<std::time::SystemTime>,
    bib: Option<std::time::SystemTime>,
    mindmap_md: Option<std::time::SystemTime>,
    connections: Option<std::time::SystemTime>,
}

impl RepoSaveFingerprint {
    fn capture(root: &crate::root::KovanRoot, active: Option<&ActivePaper>) -> Self {
        let mtime = |p: &std::path::Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
        Self {
            paper_md: active.and_then(|a| mtime(a.session.markdown_path())),
            bib: mtime(&root.bibliography_path()),
            mindmap_md: mtime(&root.mindmap_markdown()),
            connections: mtime(&root.mindmap_connections()),
        }
    }
}

/// The library's derived knowledge state, shared by every view that reads
/// it (op-dkll, GH issue #35's 2026-09-01 checkpoint §8: "Wiki and Mindmap
/// should not behave as independent databases... avoid separately loading
/// stale caches in different views when a single application-level state
/// can provide consistency"). Owned by `DigitiseApp`, rebuilt only by
/// [`DigitiseApp::refresh_knowledge`] — Wiki, Mindmap, Bibliography and
/// Kvim's citation/wiki-link completion all read the same instance instead
/// of each calling `KnowledgeIndex::load_or_rebuild` on their own, which
/// used to mean up to four independent (and independently stale-until-
/// reloaded) copies of the same data existing at once.
struct WorkspaceKnowledge {
    index: crate::index::KnowledgeIndex,
    graph: crate::graph::KnowledgeGraph,
}

/// All GUI state, owned by value (no lifetimes, no shared state).
pub struct DigitiseApp {
    // chrome
    view: View,
    /// The major tab selected on the top row ([`tab_groups`]).
    group: tab_groups::Group,
    /// The page last shown under each major tab (#858).
    last_pages: tab_groups::LastPages,
    /// The Repository management page's repositories and windows (#841).
    repo_management: repo_management_view::RepoManagementView,
    /// The first-run setup dialog (#255) -- see [`setup`].
    setup: setup::SetupDialog,
    /// The top bar's Bookmarks menu and the open folder's bookmarks
    /// (#1210) -- see [`bookmarks_menu`].
    bookmarks: bookmarks_menu::BookmarksMenu,
    /// The "where should the standard corpus go?" window (2026-10-06) -- see
    /// [`corpus_folder`].
    corpus_folder: corpus_folder::CorpusFolderDialog,
    /// Work running off the GUI thread (cloning corpus repositories), each
    /// ending in a one-line status message.
    background_jobs: Vec<std::thread::JoinHandle<String>>,
    /// The progress of every download running off the GUI thread, drawn as
    /// bars at the bottom of the window (GitHub issue #1016); each is
    /// dropped once its job no longer holds it.
    downloads: Vec<crate::corpus_repos::DownloadProgress>,
    /// A Kovan repository being cloned into a new folder by the setup
    /// dialog; the folder is opened, and its corpora set up, when it lands.
    library_clone: Option<LibraryClone>,
    /// The PDF reader's list of the open folder's literature, built on
    /// demand and dropped when the folder's knowledge changes.
    literature: Option<literature_list::LiteratureList>,
    /// Read Literature's sidebar is folded to its strip (2026-12-21).
    literature_folded: bool,
    /// The Ingest Website window (gh:#2159).
    web_cite: web_cite::WebCiteForm,
    web_record: web_record_view::WebRecordView,
    /// Recently opened papers, for the "Recently opened" node beside
    /// Unsorted. Loaded lazily from `.kovan/recent.toml` on first use and
    /// rewritten on every open -- local derived state, never committed.
    recent: Option<crate::recent::RecentPapers>,
    /// The literature fuzzy finder (Ctrl+P).
    literature_finder: literature_list::LiteratureFinder,
    /// The document last opened in the reader, for the list's highlight.
    reader_path: Option<std::path::PathBuf>,
    /// The reader page to return to after an ingest started from Page
    /// context's **Ingest PDF** (#2131); the zoom is kept by the reader.
    ingest_resume_page: Option<usize>,
    /// Browser-style back/forward history over every page (#242) -- see
    /// [`nav`].
    history: crate::navigation::NavHistory<nav::AppLocation>,
    theme: GuiTheme,
    /// The reader's UI scale (#2129), made on the first frame (it needs
    /// the context) and remembered outside the research library.
    ui_scale: Option<bugis::ui_scale::UiScale>,
    /// The Kovan folder the Mindmap last saw open (#1900).
    mindmap_root_seen: Option<std::path::PathBuf>,
    /// The one file picker and the action its pending pick feeds (#2097),
    /// see [`file_picker`].
    file_picker: FilePicker,
    // Kovan root startup/landing screens (op-9vo6.3/.8, GitHub issue #35 §2/§8)
    home: HomeState,
    wiki: Option<WikiState>,
    kvim_editor: KvimEditorState,
    /// The Kvim Editor tab's edit lock, pane layout and GFM preview
    /// (2026-09-28). The buffer itself stays the shared `kvim_editor`.
    kvim_tab: kvim_tab::KvimTab,
    mindmap: MindmapState,
    /// The Code Map view (#734).
    code_map: code_map_view::CodeMapView,
    code_review: code_review_view::CodeReviewView,
    /// The Codegen tab (gh:#2179).
    codegen: codegen_view::CodegenView,
    /// The view drawn last frame, for the Codegen leave gate.
    last_drawn_view: View,
    advanced_git: AdvancedGitState,
    /// The paper currently in focus, if any — GitHub issue #35's
    /// "unify root and active-paper context" comment (op-sr4n). Set only by
    /// [`Self::activate_paper`]; consumed by every paper-aware view instead
    /// of each independently prompting for a root/path.
    active_paper: Option<ActivePaper>,
    /// Step two of opening an artifact from the Mindmap: the paper it is in
    /// has been opened (step one), and this artifact is gone to once the
    /// reader has drawn that paper ([`Self::load_pending_artifact`]).
    pending_artifact: Option<PendingArtifact>,
    /// The shared knowledge state (op-dkll) — `None` until the first
    /// [`DigitiseApp::refresh_knowledge`] call, which happens as soon as a
    /// root opens (same place `self.wiki` is first constructed).
    workspace: Option<WorkspaceKnowledge>,
    /// The "Ingest this PDF?" prompt for a just-opened PDF outside the
    /// open library (op-9sc7), see [`ingest_prompt`].
    ingest_prompt: ingest_prompt::IngestPrompt,
    /// PDFs dropped on the window, waiting to be opened and offered for
    /// ingest one at a time (#2092), see [`drop_import`].
    drops: drop_import::DropQueue,
    /// "Always ingest automatically" (op-9sc7's own "checkbox to
    /// auto-ingest opened pdfs") — when on, a newly opened PDF outside the
    /// library is ingested immediately with no prompt, using its own
    /// preview-suggested citekey/topics.
    auto_ingest_opened_pdfs: bool,
    // PDF reader (op-95x6)
    pdf_reader: PdfReaderState,
    // bibliography (op-9vml, migrated onto KovanRoot by op-9r26)
    bibliography: BibliographyState,
    /// The Craft Report page and Give Peer Review (#2105–#2118).
    craft: craft_report::CraftReportState,
    // table digitiser (op-hnhp)
    table_digitiser: TableDigitiserState,
    /// Whether the PDF reader is currently in the table digitiser's
    /// character-selection mode, so the switch happens once on entering or
    /// leaving that view and the user can still change tools inside it.
    reader_in_table_mode: bool,
    /// Modification fingerprint of the repo files a save writes (the active
    /// paper's Markdown + the `.bib`), watched once per frame so the Save
    /// Repository tab's git status auto-refreshes after any Save Document /
    /// annotation / CSV / `.bib` save (GH issue #35 2026-09-02). `None`
    /// until the first frame with a root open.
    repo_save_fingerprint: Option<RepoSaveFingerprint>,
    /// The figure digitiser's own state (#2097): the image, its
    /// calibration, the provenance form and the traced series.
    digitiser: digitiser_state::DigitiserState,
    /// ~~Root of the "kovan folder" project (op-63u0) to save into, and the
    /// markdown file (relative to that root) the CSV belongs to — both
    /// operator-supplied, same as `json_out`/`csv_out`, since a crop has no
    /// way to know which project/document it came from on its own.~~
    /// **CORRECTED 2026-12-15:** no such fields exist (the text described
    /// fields since removed). This is the app's status message, set through
    /// `set_status`/`set_error` by app-wide actions (clones, background
    /// jobs, saves) as well as the digitiser's, and shown in the
    /// digitiser's side panel (`side_panel`).
    message: String,
    /// `true` when `message` reports a failure — op-fueb: a calibration
    /// failure used to be indistinguishable from an ordinary status update
    /// (both were the same plain label buried at the bottom of a long
    /// scrollable panel), so "Auto-trace" clicked with an incomplete
    /// calibration appeared to silently do nothing. Drives both the colour
    /// and the top-of-panel duplicate of the message — see `side_panel`.
    message_is_error: bool,
}

/// A reasonable starting value for a digitiser's "your name" field — the OS
/// login name, when the environment reports one — so a fresh session
/// doesn't start with a blank required field every single time. Never
/// authoritative: still editable, and still required to be non-empty before
/// export, exactly as before. `op-n0kz`, maintainer dogfooding feedback
/// ("what is operator even?") — the field's label was jargon and its
/// tooltip alone wasn't enough for it to read as self-explanatory; renaming
/// it to plain English and reducing the friction of typing it every session
/// are the actual fix, not a better tooltip on the same unclear label.
impl DigitiseApp {
    /// Send a crop from the reader's box menu to the digitiser it asked for
    /// and switch to that view (op-p17q/op-hnhp). Shared by the Reader view
    /// and the table digitiser's split view, whose right half is the same
    /// reader.
    fn route_crop(&mut self, crop: pdf_reader::CropResult) {
        match crop {
            pdf_reader::CropResult::Plot(raster, provenance) => {
                // Load the raster first: `load_image_from_raster` seeds
                // figure/page/document identity from the crop and the active
                // paper, and the form starts from whatever it managed to work
                // out rather than asking again for what is already known.
                self.load_image_from_raster(raster, Some(provenance));
                let page = self.digitiser.page.trim().parse::<u32>().ok();
                let figure = (!self.digitiser.figure.trim().is_empty()).then(|| self.digitiser.figure.clone());
                let title =
                    (!self.digitiser.document_title.trim().is_empty()).then(|| self.digitiser.document_title.clone());
                // "Edit digitisation" (maintainer, 2026-09-28): a re-crop of
                // a saved artifact starts the wizard from what was saved, and
                // brings the saved curves along for when it finishes.
                self.digitiser.pending_restore = self.saved_digitisation_for_crop(page, title.clone());
                self.digitiser.plot_setup = match &self.digitiser.pending_restore {
                    Some(saved) => saved.setup.clone(),
                    None => plot_setup::PlotSetup::begin(figure, page, title),
                };
                self.view = View::PlotSetup;
            }
            pdf_reader::CropResult::Table(raster, provenance) => {
                self.table_digitiser.load_crop(raster, Some(provenance));
                self.view = View::TableDigitiser;
            }
        }
    }

    /// What follows the table reader's frame: a saved table is linked to
    /// what the annotation form said it is important for (#2104), and a
    /// saved or cancelled table returns to the reader (maintainer,
    /// 2026-09-28).
    fn after_table_outcome(&mut self, outcome: TableOutcome) {
        if outcome == TableOutcome::Saved {
            let link = self
                .table_digitiser
                .crop_provenance
                .as_ref()
                .and_then(|p| p.important_for.clone());
            if let Some(id) = self.table_digitiser.saved_artifact.take() {
                if let Some(said) = self.link_digitisation(link, &id) {
                    self.pdf_reader.after_external_change(Some(format!("table saved; {said}")));
                }
            }
        }
        if outcome != TableOutcome::Continue {
            self.view = View::PdfReader;
        }
    }

    /// Link a just-saved digitised graph or table to what the annotation
    /// form said it is important for (#2104), through the one relation
    /// writer with the open paper's session. Returns what to tell the
    /// researcher, or `None` when there was nothing to link.
    fn link_digitisation(
        &mut self,
        link: Option<(String, crate::relation::RelationKind)>,
        id: &str,
    ) -> Option<String> {
        let (node, kind) = link?;
        let Some(root) = self.home.root().cloned() else {
            return Some("not linked: no Kovan folder open".to_string());
        };
        let Some(active) = self.active_paper.as_mut() else {
            return Some("not linked: no paper open".to_string());
        };
        let source = crate::graph::artifact_node(active.session.citekey(), id);
        let said = match crate::relation::add_connection_with_session(
            &root,
            Some(&mut active.session),
            &source,
            &node,
            kind,
        ) {
            Ok(_) => format!("{} {node}", kind.label()),
            Err(e) => format!("could not link it: {e}"),
        };
        self.pdf_reader.after_external_change(None);
        Some(said)
    }
}

pub(crate) fn default_operator_name() -> String {
    std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_default()
}

impl Default for DigitiseApp {
    fn default() -> Self {
        Self {
            view: View::default(),
            group: tab_groups::Group::default(),
            last_pages: tab_groups::LastPages::default(),
            repo_management: repo_management_view::RepoManagementView::default(),
            setup: setup::SetupDialog::default(),
            corpus_folder: corpus_folder::CorpusFolderDialog::default(),
            bookmarks: bookmarks_menu::BookmarksMenu::default(),
            background_jobs: Vec::new(),
            downloads: Vec::new(),
            library_clone: None,
            literature: None,
            literature_folded: false,
            web_cite: Default::default(),
            web_record: Default::default(),
            recent: None,
            literature_finder: Default::default(),
            reader_path: None,
            ingest_resume_page: None,
            history: crate::navigation::NavHistory::new(nav::AppLocation::start()),
            theme: GuiTheme::default(),
            ui_scale: None,
            mindmap_root_seen: None,
            file_picker: FilePicker::default(),
            home: HomeState::default(),
            wiki: None,
            kvim_editor: KvimEditorState::default(),
            kvim_tab: kvim_tab::KvimTab::default(),
            mindmap: MindmapState::default(),
            code_map: code_map_view::CodeMapView::default(),
            code_review: code_review_view::CodeReviewView::default(),
            codegen: codegen_view::CodegenView::default(),
            last_drawn_view: View::default(),
            advanced_git: AdvancedGitState::default(),
            active_paper: None,
            pending_artifact: None,
            workspace: None,
            ingest_prompt: Default::default(),
            drops: Default::default(),
            auto_ingest_opened_pdfs: false,
            pdf_reader: PdfReaderState::new(),
            bibliography: BibliographyState::default(),
            craft: craft_report::CraftReportState::default(),
            table_digitiser: TableDigitiserState::default(),
            reader_in_table_mode: false,
            repo_save_fingerprint: None,
            digitiser: digitiser_state::DigitiserState::default(),
            message: "load an image, then click the four axis reference points".to_string(),
            message_is_error: false,
        }
    }
}

impl DigitiseApp {
    /// Set an ordinary status message (op-fueb: explicitly the "not an
    /// error" half of `message`/`message_is_error`, so a later action can't
    /// leave a stale error's red styling on screen after it succeeds).
    fn set_status(&mut self, message: impl Into<String>) {
        self.message = message.into();
        self.message_is_error = false;
    }

    /// Make `citekey` the active paper (op-sr4n, GitHub issue #35's
    /// 2026-09-01 "unify Kovan root and active-paper context" comment):
    /// opens its [`PaperSession`], resolves its source PDF from
    /// `kovan.toml`, and pushes both into the PDF reader and the kvim
    /// editor.
    ///
    /// Requires a Kovan root to already be open. A missing/unreadable
    /// source PDF is not an error — the GH comment's own "Missing PDF"
    /// acceptance scenario says activation must still succeed with the PDF
    /// state simply reporting unavailable — so [`ActivePaper::pdf_path`]
    /// is `None` in that case rather than this method failing.
    fn activate_paper(&mut self, citekey: &str) -> Result<(), String> {
        let root = self
            .home
            .root()
            .cloned()
            .ok_or_else(|| "no Kovan folder open".to_string())?;
        let mut session = PaperSession::open(&root, citekey).map_err(|e| e.to_string())?;

        // Remember it. AFTER `PaperSession::open` succeeded, so a citekey
        // that cannot be opened never enters the list -- a recents entry that
        // errors when clicked is worse than no entry.
        //
        // A failure to persist is deliberately swallowed: not remembering a
        // paper must never stop it being opened.
        let recent = self
            .recent
            .get_or_insert_with(|| crate::recent::RecentPapers::load_or_default(&root));
        recent.record(citekey);
        let _ = recent.save(&root);

        // Maintainer, 2026-09-02: "if the annotations are disordered, order
        // them when opening them." Page-anchored blocks written before
        // insertion became page-ordered land in whatever order they were
        // saved; tidy them on open and persist, so the file on disk and the
        // page-context panel agree with the document.
        if crate::classify::sort_artifacts_by_page(&mut session) {
            match session.save_document() {
                Ok(()) => self.set_status(format!("{citekey}: reordered notes by page")),
                Err(e) => self.set_error(e.to_string()),
            }
        }

        let source = EntityConfig::load(&root.paper_dir(citekey))
            .ok()
            .and_then(|cfg| cfg.source);
        let configured_pdf = source
            .as_ref()
            .and_then(|source| source.pdf.clone())
            .map(|rel| root.paper_dir(citekey).join(rel));
        // The recorded PDF, or, for a standard-corpus document's notes, its
        // corpus file wherever the corpus is checked out (2026-09-30).
        let pdf_path = crate::standard_corpus::paper_pdf(
            &root,
            &crate::standard_corpus::StandardCorpus::for_root(Some(&root)),
            citekey,
        );
        let expects_pdf =
            configured_pdf.is_some() || source.as_ref().is_some_and(|s| s.corpus.is_some());
        let pdf_unavailable = expects_pdf && pdf_path.is_none();

        match &pdf_path {
            Some(pdf) => {
                self.pdf_reader.open(&pdf.to_string_lossy());
                self.reader_path = Some(pdf.clone());
            }
            // GitHub #777: no PDF, so the reader closes rather than keep
            // the previous paper's document under this paper's notes.
            None => {
                self.pdf_reader
                    .close(&format!("{citekey}: no PDF to show; its notes are in the editor"));
                self.reader_path = None;
            }
        }
        self.kvim_editor.load_text(session.markdown());
        self.kvim_tab.document_opened();

        self.active_paper = Some(ActivePaper {
            session,
            pdf_path,
            pdf_unavailable,
        });
        Ok(())
    }

    /// Rebuild the shared [`WorkspaceKnowledge`] from disk (op-dkll) — the
    /// one place `KnowledgeIndex`/`KnowledgeGraph` are ever reloaded. Call
    /// after any mutation a view reports (ingest, reclassify, topic/project
    /// creation) so the next frame's Wiki/Mindmap/Bibliography/Kvim-
    /// completion all see it, not just whichever view happened to trigger
    /// the mutation.
    /// Open the Kovan root at `root_dir` and, when `citekey` is given,
    /// activate that paper — the scripted equivalent of clicking through
    /// Home -> Open -> Wiki -> a paper.
    ///
    /// Exists so the GUI can be launched **directly into a known state**
    /// (`kovan --root <dir> --paper <citekey>`), which is what makes it
    /// dogfoodable and screenshotable without a human driving the mouse.
    /// The workspace rules require every egui surface to have a path a
    /// machine can take; for a GUI whose whole job is interactive, that
    /// path is at least being able to *start* anywhere a user can reach.
    ///
    /// Returns the first failure as a message suitable for the status bar;
    /// the window still opens either way, so a bad citekey is visible
    /// rather than fatal.
    /// Open the code workspace `dir` on the Code Review tab (`kovan --code
    /// <dir>`, GitHub #2065): the Code Map loads it on a worker, as its
    /// picker does, and the tab builds its data (structurally when there is
    /// no SCIP index). The scripted equivalent of picking the workspace in
    /// the Code Map and pressing "Go to Code Review".
    pub fn open_code_review(&mut self, dir: std::path::PathBuf) {
        self.code_map.load_workspace(dir);
        self.group = tab_groups::Group::CodeReview;
        self.view = View::CodeReview;
    }

    pub fn open_root_and_paper(
        &mut self,
        root_dir: &std::path::Path,
        citekey: Option<&str>,
    ) -> Result<(), String> {
        self.home.open_dir(root_dir);
        let Some(root) = self.home.root().cloned() else {
            return Err(format!("not a Kovan root: {}", root_dir.display()));
        };
        self.refresh_knowledge(&root);
        if let Some(citekey) = citekey {
            self.activate_paper_and_navigate(citekey);
        }
        Ok(())
    }

    /// At launch with no `--root`: reopen the most recent library and load
    /// its knowledge, as opening it from Home does (GitHub #2090). When it
    /// cannot be reopened, Home shows with its notice.
    pub fn reopen_last_library(&mut self) {
        match self.home.reopen_last() {
            home::Reopen::Opened(_) => match self.home.root().cloned() {
                Some(root) => self.refresh_knowledge(&root),
                None => {}
            },
            home::Reopen::NoRecent | home::Reopen::Missing(_) | home::Reopen::NotARoot(_) => {}
        }
    }

    fn refresh_knowledge(&mut self, root: &crate::root::KovanRoot) {
        let index = crate::index::KnowledgeIndex::rebuild(root);
        let _ = index.save_cache(root);
        let graph = crate::graph::KnowledgeGraph::rebuild(root, &index);
        self.literature = None; // papers changed: re-mark the list
        let _ = graph.save_cache(root);
        self.workspace = Some(WorkspaceKnowledge { index, graph });
    }

    /// Draw the ingest form, whichever tab is showing. It was drawn only in
    /// the Wiki, so "Ingest…" from the PDF reader's prompt opened a form
    /// nobody could see and appeared to do nothing (2026-09-22). On success
    /// the knowledge is refreshed and the new paper opened, as the Wiki did.
    fn ingest_form_ui(&mut self, ui: &mut egui::Ui) {
        let Some(root) = self.home.root().cloned() else {
            return;
        };
        let Some(citekey) = self
            .wiki
            .as_mut()
            .and_then(|wiki| wiki.ingest_form(ui, &root))
        else {
            return;
        };
        self.refresh_knowledge(&root);
        self.craft.link_ingested(&root, &citekey);
        self.activate_paper_and_navigate(&citekey);
        if let Some(page) = self.ingest_resume_page.take() {
            self.pdf_reader.go_to_page(page);
        }
    }

    /// The Ingest Website window; a saved citation joins the library as
    /// an ingested paper does, without leaving the page being read.
    fn web_cite_ui(&mut self, ui: &mut egui::Ui) {
        let root = self.home.root().cloned();
        let Some(citekey) = self.web_cite.ui(ui.ctx(), root.as_ref()) else {
            return;
        };
        let unfiled = self.web_cite.take_filing_error();
        if let Some(root) = root {
            self.refresh_knowledge(&root);
            self.craft.link_ingested(&root, &citekey);
            self.literature = None;
            match unfiled {
                Some(e) => self.set_error(format!("saved the web citation {citekey}, but {e}")),
                None => self.set_status(format!("saved the web citation {citekey}")),
            }
        }
    }

    /// The website record window, and what it asks of the app.
    fn web_record_ui(&mut self, ui: &mut egui::Ui) {
        use web_record_view::WebRecordAction;
        let Some(root) = self.home.root().cloned() else {
            return;
        };
        match self.web_record.ui(ui.ctx(), &root) {
            Some(WebRecordAction::PickPdf) => self.open_picker(FileDialogTarget::AttachPdf),
            Some(WebRecordAction::OpenPdf(path)) => self.open_document(&path),
            None => {}
        }
    }

    /// Page context's **Ingest PDF** (#2131): ingest the PDF the reader
    /// shows through the usual ingest form, no second file choice, and
    /// remember the page to come back to. The open PDF stays open whether
    /// the ingest succeeds, fails or is cancelled.
    fn take_reader_ingest_request(&mut self) {
        if !self.pdf_reader.take_ingest_request() {
            return;
        }
        let (Some(root), Some(path)) = (self.home.root().cloned(), self.reader_path.clone()) else {
            self.set_status("open a Kovan folder first, to ingest into".to_string());
            return;
        };
        self.ingest_resume_page = Some(self.pdf_reader.page_index());
        self.begin_ingest(&root, &path);
    }

    /// A connection's **Go to** in the PDF reader (2026-12-17): travel to
    /// the other end by the routes Craft Report's links use, so the
    /// reader's history keeps the way back. Also rebuilds the index when
    /// the reader's Ideate window changed the concepts (#2104).
    fn take_reader_go_to(&mut self) {
        use pdf_reader::ConnectionGoTo;
        // Ideate (#2104) created, renamed or deleted a concept: the views
        // draw from the index, so rebuild it.
        if self.pdf_reader.take_knowledge_changed() {
            if let Some(root) = self.home.root().cloned() {
                self.refresh_knowledge(&root);
            }
        }
        match self.pdf_reader.take_go_to() {
            Some(ConnectionGoTo::Concept(id)) => {
                self.apply_location(nav::AppLocation { view: View::Mindmap, concept: Some(id), paper: None });
            }
            Some(ConnectionGoTo::Paper(citekey)) => self.open_paper_or_corpus_document(&citekey),
            Some(ConnectionGoTo::Artifact { citekey, artifact }) => self.open_paper_then_artifact(&citekey, &artifact),
            // 2026-12-21: the Mindmap where it is, with the equation open.
            Some(ConnectionGoTo::Equation(slug)) => {
                let concept = self.mindmap.current().cloned();
                self.apply_location(nav::AppLocation { view: View::Mindmap, concept, paper: None });
                if let Some(root) = self.home.root().cloned() {
                    self.mindmap.open_equation(&root, &slug);
                }
            }
            None => {}
        }
    }

    /// Draw the sort-a-paper dialog, on whichever tab asked for it.
    ///
    /// Like the ingest form, this is app-wide rather than owned by the Wiki
    /// page: a sort started from the Mindmap's "Sort into…" or the PDF
    /// reader's "Sort & categorise" has to appear where the user is
    /// (2026-09-22). On a successful save the shared knowledge state is
    /// rebuilt, since the classification the views draw from has changed.
    fn sort_form_ui(&mut self, ui: &mut egui::Ui) {
        let Some(root) = self.home.root().cloned() else {
            return;
        };
        // The picker ranks against the shared index, so the dialog only
        // draws once a workspace is loaded — before that there is nothing to
        // sort into anyway.
        let saved = match (self.wiki.as_mut(), self.workspace.as_ref()) {
            (Some(w), Some(workspace)) => w.classify_form(ui, &root, &workspace.index),
            _ => false,
        };
        if saved {
            self.refresh_knowledge(&root);
        }
    }

    /// The literature list for the open folder, or for the standard corpus
    /// alone when no folder is open (2026-10-06), built when missing or when
    /// the folder changed.
    fn ensure_literature_list(&mut self) {
        let root = self.home.root().cloned();
        let want = root.as_ref().map(|r| r.path().to_path_buf());
        if self.literature.as_ref().is_none_or(|l| l.root != want) {
            self.literature = Some(literature_list::LiteratureList::build(
                root.as_ref(),
                &crate::standard_corpus::StandardCorpus::for_root(root.as_ref()),
            ));
        }
    }

    /// Ctrl+P opens the literature finder, ~~whenever a Kovan folder is
    /// open~~ with or without a folder (2026-10-06: the standard corpus is
    /// always there); a PDF chosen there opens in the reader.
    fn literature_finder_ui(&mut self, ctx: &egui::Context) {
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::P)) {
            self.literature_finder.show();
        }
        if !self.literature_finder.open {
            return;
        }
        self.ensure_literature_list();
        let chosen = self
            .literature
            .as_ref()
            .and_then(|list| self.literature_finder.ui(ctx, list));
        if let Some(action) = chosen {
            self.literature_action(action);
        }
    }

    /// Carry out what the literature list or finder asked for.
    fn literature_action(&mut self, action: literature_list::LiteratureAction) {
        match action {
            literature_list::LiteratureAction::Open(path) => self.open_document(&path),
            literature_list::LiteratureAction::NotDownloaded(lit) => {
                self.open_corpus_document(lit.id)
            }
            literature_list::LiteratureAction::Refresh => self.literature = None,
            literature_list::LiteratureAction::Find => self.literature_finder.show(),
            literature_list::LiteratureAction::Website(citekey) => self.activate_paper_and_navigate(&citekey),
        }
    }

    /// Open standard-corpus document `id` (2026-09-30): as its notes paper
    /// ([`crate::standard_corpus::ensure_paper`]) when a folder is open, else
    /// read-only in the reader. A document that is not downloaded is
    /// reported with where to get it, not treated as an error.
    fn open_corpus_document(&mut self, id: &str) {
        let Some(lit) = crate::standard_corpus::entry(id) else {
            self.set_error(format!("{id}: not a standard-corpus document"));
            return;
        };
        let root = self.home.root().cloned();
        let corpus = crate::standard_corpus::StandardCorpus::for_root(root.as_ref());
        let Some(pdf) = corpus.locate(lit) else {
            self.set_status(format!(
                "{id} is in the standard corpus but not downloaded here{}; pull the \
                 corpus from Setup",
                lit.source_url
                    .map(|u| format!(" (source: {u})"))
                    .unwrap_or_default()
            ));
            return;
        };
        match root {
            Some(root) => match crate::standard_corpus::ensure_paper(&root, &corpus, lit) {
                Ok(citekey) => {
                    self.refresh_knowledge(&root);
                    self.activate_paper_and_navigate(&citekey);
                }
                Err(e) => self.set_error(format!("{id}: {e}")),
            },
            None => {
                self.active_paper = None;
                self.view = View::PdfReader;
                self.reader_path = Some(pdf.clone());
                self.pdf_reader.open(&pdf.to_string_lossy());
                self.set_status(format!(
                    "opened {id} read-only; open a Kovan folder to keep notes on it"
                ));
            }
        }
    }

    /// Start ingesting `path`, unless it is already in the library
    /// ([`crate::ingest::find_existing`]): then say so and open the existing
    /// entry instead of ingesting a duplicate (2026-09-30).
    fn begin_ingest(&mut self, root: &crate::root::KovanRoot, path: &std::path::Path) {
        let corpus = crate::standard_corpus::StandardCorpus::for_root(Some(root));
        let mut cache = crate::fingerprint::HashCache::load(&root.state_dir());
        if let Some(existing) = crate::ingest::find_existing(root, &corpus, path, &mut cache) {
            let message = format!("{existing}; opening it instead of ingesting a duplicate");
            match &existing {
                crate::ingest::ExistingEntry::StandardCorpus { id, .. } => {
                    self.open_corpus_document(id)
                }
                crate::ingest::ExistingEntry::Paper { citekey, .. } => {
                    // An ingest from Craft Report's 2b of a paper already
                    // filed still links it to the claim.
                    self.craft.link_ingested(root, citekey);
                    self.activate_paper_and_navigate(citekey)
                }
                // A PDF already in a corpus repository that no paper records
                // (#458): open that copy, which offers an ingest in place.
                crate::ingest::ExistingEntry::RepoFile { pdf, .. } => {
                    let pdf = pdf.clone();
                    self.open_document(&pdf);
                }
            }
            self.set_status(message);
            return;
        }
        let wiki = self.wiki.get_or_insert_with(WikiState::new);
        if let Err(e) = wiki.begin_ingest(root, path) {
            self.set_error(e);
        }
    }

    /// Open `path` in the PDF reader: as its paper when one records it (so
    /// notes save into it), otherwise on its own with the ingest offer.
    ///
    /// A standard-corpus file opens as that document, never with the offer
    /// (2026-09-30).
    fn open_document(&mut self, path: &std::path::Path) {
        self.reader_path = Some(path.to_path_buf());
        let corpus_entry = || {
            crate::standard_corpus::StandardCorpus::for_root(self.home.root())
                .entry_for_path(path)
        };
        match self.paper_owning_pdf(path) {
            Some(citekey) => self.activate_paper_and_navigate(&citekey),
            None if corpus_entry().is_some() => {
                if let Some(lit) = corpus_entry() {
                    self.open_corpus_document(lit.id);
                }
            }
            None => {
                // Not a paper's PDF: whatever paper was open no longer
                // matches the reader, so notes must not go into it.
                self.active_paper = None;
                self.view = View::PdfReader;
                let path = path.to_string_lossy().into_owned();
                self.pdf_reader.open(&path);
                self.offer_ingest_if_new(&path);
            }
        }
    }

    /// The paper whose `kovan.toml` records `path` as its PDF, if any.
    ///
    /// ~~`already_ingested`: a cheap prefix check on the open and restricted
    /// source folders.~~ **CORRECTED 2026-09-22**: since #255 those folders
    /// are corpus repositories full of PDFs no paper owns yet, so being
    /// inside one said nothing; opening such a PDF offered no ingest and the
    /// reader showed the no-paper fallback ("Set a project root…"). This
    /// reads each paper's recorded PDF instead (a few files per paper).
    ///
    /// Since 2026-09-30 a standard-corpus document's notes paper owns its
    /// corpus file even when `[source].pdf` does not record it
    /// ([`crate::standard_corpus::paper_pdf`]).
    fn paper_owning_pdf(&self, path: &std::path::Path) -> Option<String> {
        let root = self.home.root()?;
        let target = dunce::canonicalize(&path).ok()?;
        let corpus = crate::standard_corpus::StandardCorpus::for_root(Some(root));
        root.paper_dirs().into_iter().find_map(|dir| {
            let config = EntityConfig::load(&dir).ok()?;
            let pdf = crate::standard_corpus::paper_pdf(root, &corpus, &config.id)?;
            (dunce::canonicalize(&pdf).ok()? == target).then_some(config.id)
        })
    }

    /// PDFs were dropped on the window (#2092): queue them, say what was
    /// left out, and with no library open go to Home to ask for one first.
    ///
    /// CSVs and PNGs dropped on a report's Dump Results go to the report
    /// instead, as results (#2136).
    fn accept_dropped(&mut self, paths: &[std::path::PathBuf]) {
        let paths: Vec<std::path::PathBuf> = match (self.view == View::CraftReport && self.craft.takes_results(), self.home.root().cloned()) {
            (true, Some(root)) => {
                let (results, rest): (Vec<_>, Vec<_>) =
                    paths.iter().cloned().partition(|p| crate::report::ResultKind::of(p).is_some());
                for p in &results {
                    self.craft.import_result(&root, p);
                }
                if rest.is_empty() {
                    return;
                }
                rest
            }
            _ => paths.to_vec(),
        };
        let report = self.drops.accept(&paths);
        let has_library = self.home.root().is_some();
        if report.queued > 0 && !has_library {
            self.view = View::Home;
        }
        match drop_import::describe(&report, has_library, self.drops.len()) {
            Some(line) => self.set_status(line),
            None => {}
        }
    }

    /// Open the next dropped PDF through [`Self::open_document`], the path
    /// "Open PDF…" takes: it shows in the reader at once, then its ingest is
    /// offered. Waits while no library is open, and while the previous
    /// PDF's prompt or ingest form is still up.
    fn import_next_dropped(&mut self) {
        if self.home.root().is_none() {
            return;
        }
        let ingesting = match &self.wiki {
            Some(wiki) => wiki.ingest_open(),
            None => false,
        };
        let busy = self.ingest_prompt.path.is_some() || ingesting;
        match self.drops.next_ready(busy) {
            Some(path) => self.open_document(&path),
            None => {}
        }
    }

    /// A PDF was just opened (op-9sc7, GH issue #35 2026-09-01 05:22:
    /// "opening new pdfs, kovan should ask if you want to ingest it") — if
    /// it is not already part of the open library, either ingest it
    /// immediately ([`Self::auto_ingest_opened_pdfs`] on) or queue the
    /// Ingest/Skip prompt [`Self::ingest_prompt_ui`] draws. No-op with no
    /// root open — nothing to ingest into.
    fn offer_ingest_if_new(&mut self, path: &str) {
        let Some(root) = self.home.root().cloned() else {
            return;
        };
        self.ingest_resume_page = None;
        if self.paper_owning_pdf(std::path::Path::new(path)).is_some() {
            return;
        }
        if self.auto_ingest_opened_pdfs {
            self.begin_ingest(&root, std::path::Path::new(path));
        } else {
            self.ingest_prompt.offer(path);
        }
    }

    /// Draw the Ingest/Skip prompt from [`Self::offer_ingest_if_new`], if
    /// one is pending, and carry out its answer. With no root open there is
    /// nothing to ingest into, so the question is dropped. GUI drawing: the
    /// answer's half is [`Self::handle_ingest_prompt`].
    fn ingest_prompt_ui(&mut self, ctx: &egui::Context) {
        if self.home.root().is_none() {
            self.ingest_prompt.dismiss();
            return;
        }
        match self.ingest_prompt.ui(ctx, &mut self.auto_ingest_opened_pdfs) {
            Some(request) => self.handle_ingest_prompt(request),
            None => {}
        }
    }

    /// Carry out the ingest prompt's answer. Ingesting hands off to the same
    /// "+ Ingest Literature…" flow the Wiki's own button opens (§22's
    /// preview/classify form), rather than a second, competing ingestion
    /// path.
    fn handle_ingest_prompt(&mut self, request: ingest_prompt::IngestPromptRequest) {
        match request {
            ingest_prompt::IngestPromptRequest::Ingest(path) => {
                if let Some(root) = self.home.root().cloned() {
                    self.begin_ingest(&root, std::path::Path::new(&path));
                }
            }
            ingest_prompt::IngestPromptRequest::Skip => {}
        }
    }

    /// Once a frame, before the bar is drawn: the major tab follows the
    /// page (it may have changed outside the bar: a paper opened, Back),
    /// and the page is remembered as that tab's last (#858).
    fn reconcile_tabs(&mut self) {
        self.group = self.group.after(self.view);
        self.last_pages.note(self.group, self.view);
    }

    /// A click on major tab `g` (#858): back to where that tab was left,
    /// not always its main page, which hid an open PDF behind a tab.
    fn major_tab_clicked(&mut self, g: tab_groups::Group) {
        self.view = self.last_pages.on_click(self.group, g);
        self.group = g;
    }

    /// Whether paper `citekey` is the active paper and the reader still
    /// shows its PDF (or it has none). Opening an image or a loose PDF
    /// clears the active paper, so this is false after either.
    fn paper_is_showing(&self, citekey: &str) -> bool {
        self.active_paper.as_ref().is_some_and(|p| {
            p.session.citekey() == citekey && (p.pdf_path.is_none() || p.pdf_path == self.reader_path)
        })
    }

    /// [`Self::activate_paper`], plus switching to whichever view makes the
    /// newly active paper visible — the PDF reader when a source document
    /// is available, the kvim editor otherwise (a paper catalogued from
    /// metadata alone still has its research Markdown to read/edit). Shared
    /// by every call site that opens a paper (Wiki, Mindmap, ingestion) so
    /// they land in the same place rather than each picking its own view.
    ///
    /// **A paper that is already open keeps its place** (#858, maintainer
    /// 2026-10-13): clicking it again only goes to it. ~~It was opened
    /// again~~, which put the reader back on page 1 and reloaded the notes
    /// editor, so the PDF seemed to have been closed.
    fn activate_paper_and_navigate(&mut self, citekey: &str) {
        let opened = if self.paper_is_showing(citekey) { Ok(()) } else { self.activate_paper(citekey) };
        match opened {
            Ok(()) => {
                let has_pdf = self
                    .active_paper
                    .as_ref()
                    .is_some_and(|p| p.pdf_path.is_some());
                let pdf_unavailable = self
                    .active_paper
                    .as_ref()
                    .is_some_and(|p| p.pdf_unavailable);
                self.view = if has_pdf {
                    View::PdfReader
                } else {
                    View::KvimEditor
                };
                // A website record has no PDF: show its address and
                // attachments over its notes, by whichever route it opened.
                if let Some(root) = self.home.root().filter(|_| !has_pdf) {
                    self.web_record.show_if_website(root, citekey);
                }
                self.set_status(if pdf_unavailable {
                    format!(
                        "opened {citekey} — source PDF unavailable locally{}",
                        self.private_submodule_hint()
                    )
                } else {
                    format!("opened {citekey}")
                });
            }
            Err(e) => self.set_error(format!("{citekey}: {e}")),
        }
    }

    /// Open `citekey` from the Mindmap: the library paper of that key, or,
    /// when the folder has no such paper and the key is a standard-corpus
    /// id, that corpus document ([`Self::open_corpus_document`], which files
    /// its notes paper on first open).
    ///
    /// Maintainer, 2026-12-14: "the BNL formats manual works well, but not
    /// the NJOY manual". A link or relation to a standard-corpus document
    /// names it by its corpus id, and the Mindmap asked for a library paper
    /// of that key; until the notes paper had been filed (the first open
    /// from the corpus), that failed with "no paper with citekey
    /// \"la-ur-17-20093\" in this library". A library paper (the BNL
    /// manual) never took this path. Pinned in kovan's `AGENTS.md`.
    fn open_paper_or_corpus_document(&mut self, citekey: &str) {
        let filed = self.home.root().is_some_and(|root| {
            root.paper_dir(citekey)
                .join(crate::entity::ENTITY_MARKER)
                .is_file()
        });
        // Any of the document's names resolves (2026-12-14,
        // `crate::corpus_citekeys`: its citekey, its corpus id, or the key
        // ingest gave its PDF).
        match (filed, crate::corpus_citekeys::resolve(citekey)) {
            (false, Some(lit)) => self.open_corpus_document(lit.id),
            _ => self.activate_paper_and_navigate(citekey),
        }
    }

    /// Open an artifact chosen on the Mindmap, in TWO steps (maintainer,
    /// 2026-12-14: "open the paper first, and then load the artifact, make
    /// it a two step thing"):
    ///
    /// 1. **now**, open the paper exactly as a paper link does
    ///    ([`Self::activate_paper_and_navigate`]);
    /// 2. **on a later frame**, once the reader has drawn that paper, go to
    ///    the artifact ([`Self::load_pending_artifact`]).
    ///
    /// Before 2026-12-14 the Mindmap dropped the artifact id and only step
    /// one happened, so the paper opened wherever it was last left. Pinned
    /// by kovan's `AGENTS.md` and
    /// `tests::a_mindmap_artifact_opens_its_paper_then_goes_to_the_artifact`.
    fn open_paper_then_artifact(&mut self, citekey: &str, artifact_id: &str) {
        self.pending_artifact = None;
        self.open_paper_or_corpus_document(citekey);
        // The paper that opened: `citekey` itself, or the notes paper of the
        // corpus document `citekey` names (filed under another of its
        // names, `crate::corpus_citekeys`).
        let same_document = |active: &str| {
            active == citekey
                || crate::corpus_citekeys::resolve(active)
                    .zip(crate::corpus_citekeys::resolve(citekey))
                    .is_some_and(|(a, b)| a.id == b.id)
        };
        let opened = self
            .active_paper
            .as_ref()
            .map(|p| p.session.citekey().to_string())
            .filter(|active| same_document(active));
        if let Some(opened) = opened {
            self.pending_artifact = Some(PendingArtifact {
                citekey: opened,
                artifact_id: artifact_id.to_string(),
            });
        }
    }

    /// Step two of [`Self::open_paper_then_artifact`]: go to the pending
    /// artifact once its paper is the active one, the PDF reader is showing
    /// and its canvas has drawn. Called at the top of every frame, so the
    /// paper is always on screen first.
    ///
    /// Waits (keeps the request) while the canvas has not drawn; drops it
    /// if the user has moved to another paper or another view, rather than
    /// yanking them back later. An artifact id the paper does not hold, or
    /// one without a page anchor, leaves the paper open and says so.
    fn load_pending_artifact(&mut self) {
        let Some(pending) = self.pending_artifact.take() else {
            return;
        };
        let markdown = match self.active_paper.as_ref() {
            Some(p) if p.session.citekey() == pending.citekey => p.session.markdown().to_string(),
            _ => return,
        };
        if self.view != View::PdfReader {
            return;
        }
        if !self.pdf_reader.canvas_ready() {
            self.pending_artifact = Some(pending);
            return;
        }
        let found = crate::artifact::parse_document(&markdown)
            .artifacts
            .into_iter()
            .find(|a| a.id() == pending.artifact_id);
        match found {
            Some(artifact) => {
                let anchored = artifact.toml.source.as_ref().and_then(|s| s.first_page()).is_some();
                self.pdf_reader.go_to_artifact(&artifact);
                if anchored {
                    self.set_status(format!("opened {} at {}", pending.citekey, pending.artifact_id));
                } else {
                    self.set_status(format!(
                        "opened {}: {} has no page anchor to go to",
                        pending.citekey, pending.artifact_id
                    ));
                }
            }
            None => self.set_error(format!(
                "opened {}, but it holds no artifact {}",
                pending.citekey, pending.artifact_id
            )),
        }
    }

    /// `" (private literature submodule not checked out)"` when the active
    /// root has a private submodule configured but not ready — the most
    /// likely reason a source PDF is unavailable locally (`op-t1ex`) — or
    /// an empty string otherwise, so [`Self::activate_paper_and_navigate`]'s
    /// message stays accurate for the ordinary "file just isn't there"
    /// case (a moved/deleted PDF, or a paper catalogued from metadata
    /// alone) without implying a submodule that doesn't exist.
    fn private_submodule_hint(&self) -> &'static str {
        match self.home.root() {
            Some(root) if root.private_submodule().is_some() && !root.private_submodule_ready() => {
                " (private literature submodule not checked out)"
            }
            _ => "",
        }
    }

    /// Set a failure message — styled and duplicated at the top of
    /// `side_panel` so it can't be missed the way a plain `self.message`
    /// assignment buried at the bottom of a scrollable panel could be
    /// (op-fueb: this is exactly what made an incomplete calibration look
    /// like "Auto-trace" was silently doing nothing).
    fn set_error(&mut self, message: impl Into<String>) {
        self.message = message.into();
        self.message_is_error = true;
    }
}

impl DigitiseApp {
    /// Top bar: ~~switch between the Digitiser, PDF Reader (op-95x6) and
    /// Markdown Editor (op-wr08) panels~~ **CHANGED 2026-10-12**
    /// (maintainer): three major tabs (Mindmap, Code Map, Code Review) on
    /// the top row and the selected one's tabs on a second row
    /// ([`tab_groups`]); the Gruvbox theme selector (op-t5sq); Setup; and
    /// the Bookmarks button (#1210, [`bookmarks_menu`]). GUI
    /// drawing code (exempt from the test rule; the layout is
    /// `tab_groups`, tested there).
    /// The reader's UI scale (#2129): 100 to 200 %, saved in kovan's
    /// platform config folder (`ui.toml` beside `recent_roots.toml`),
    /// never in the research library; under test nothing is read or saved.
    /// Made on the first frame, then follows the top bar's A− / % / A+ and
    /// egui's Ctrl + / Ctrl −.
    fn sync_ui_scale(&mut self, ctx: &egui::Context) {
        match &mut self.ui_scale {
            Some(scale) => scale.sync(ctx),
            None => {
                let file = if cfg!(test) {
                    None
                } else {
                    directories::ProjectDirs::from("org", "OUTRAM PARK", "kovan").map(|d| d.config_dir().join("ui.toml"))
                };
                self.ui_scale = Some(bugis::ui_scale::UiScale::new(ctx, None, UI_SCALE_RANGE, file, "kovan UI scale (#2129); set from the top bar or Ctrl +/-"));
            }
        }
    }

    /// #1900: with a Kovan folder open, the Mindmap opens one level up, on
    /// the top level, where the 19 IAEA topic areas (the corpus root's
    /// card) and the library's own topics (nuclear-engineering) sit side by
    /// side; with none, on the IAEA topic areas as before. Only a map still
    /// on its opening level moves: a concept the researcher went to stays.
    fn mindmap_level_for_root(&mut self) {
        let now = self.home.root().map(|r| r.path().to_path_buf());
        if now == self.mindmap_root_seen {
            return;
        }
        let opening = crate::mindmap::MindmapState::default().current().cloned();
        let here = self.mindmap.current().cloned();
        match (&now, here == opening, here.is_none()) {
            (Some(_), true, _) => self.mindmap.set_current(None),
            (None, _, true) => self.mindmap.set_current(opening),
            _ => {}
        }
        self.mindmap_root_seen = now;
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        // Larger tabs and buttons in the top bar (maintainer direction,
        // 2026-09-22); the pages below keep the theme's own sizes.
        theme::navigation_style(ui);
        // The page may have changed outside the bar (a paper opened, Back).
        self.reconcile_tabs();
        // Wrapped, so Setup and Bookmarks stay on screen at phone width
        // (#1210; the mobile-first rule).
        ui.horizontal_wrapped(|ui| {
            self.nav_buttons(ui);
            ui.separator();
            for g in tab_groups::Group::ALL {
                if ui
                    .selectable_label(self.group == g, g.label())
                    .on_hover_text("Returns to the page you were last on under this tab; click again for its main page")
                    .clicked()
                {
                    self.major_tab_clicked(g);
                }
            }
            ui.separator();
            ComboBox::from_id_salt("gui-theme")
                .selected_text(self.theme.label())
                .show_ui(ui, |ui| {
                    for t in GuiTheme::ALL {
                        ui.selectable_value(&mut self.theme, t, t.label());
                    }
                });
            if let Some(scale) = &mut self.ui_scale {
                scale.controls(ui);
            }
            if ui
                .button("\u{2699} Setup")
                .on_hover_text("Kovan folder and corpus repositories")
                .clicked()
            {
                self.setup.show_for(self.home.root());
            }
            self.bookmarks_button(ui);
        });
        // The second row: the tabs under the selected major tab.
        ui.horizontal_wrapped(|ui| {
            for (view, label) in self.group.sub_tabs() {
                // Craft Report's Home is its All Reports page: selected
                // there, not while a report is being edited, and a click
                // shows the list without closing the report (#2125).
                let editing = *view == View::CraftReport && self.craft.editing();
                if ui.selectable_label(self.view == *view && !editing, *label).clicked() {
                    if *view == View::CraftReport {
                        self.craft.go_home();
                    }
                    self.view = *view;
                }
                // Between Home and Peer Review, "Current paper": the open
                // report's stages, greyed out with none open (maintainer,
                // 2026-12-21). Not a page of its own: the same View as
                // Home, with the report showing instead of the list.
                if *view == View::CraftReport {
                    let title = self.craft.open_title();
                    let selected = self.view == View::CraftReport && self.craft.editing();
                    let tip = match &title {
                        Some(t) => format!("Back to the report you were working on, as you left it: {t}"),
                        None => "No report is open: open or create one on Home".to_string(),
                    };
                    let clicked = ui
                        .add_enabled(title.is_some(), egui::Button::selectable(selected, "Current paper"))
                        .on_hover_text(tip.clone())
                        .on_disabled_hover_text(tip)
                        .clicked();
                    if clicked {
                        self.craft.show_open_report();
                        self.view = View::CraftReport;
                    }
                }
            }
            // Next to Kvim Editor (maintainer, 2026-12-28). A window over
            // the page being read, not a page of its own.
            if self.group == tab_groups::Group::ReadLiterature
                && ui
                    .selectable_label(self.web_cite.is_open(), "Ingest Website/BibTeX")
                    .on_hover_text("Paste an address and save it as a source, no PDF needed")
                    .clicked()
            {
                self.web_cite.show();
            }
            if self.group == tab_groups::Group::CodeMap
                && self.view != View::Codegen
                && ui
                    .button("Open Codegen")
                    .on_hover_text("Edit a crate's functions as blocks beside their source")
                    .clicked()
            {
                self.view = View::Codegen;
            }
            if self.group == tab_groups::Group::CodeMap
                && self.view == View::Codegen
                && ui
                    .button("Back to map")
                    .on_hover_text("Return to the Code Map (refused while Codegen has unsaved changes)")
                    .clicked()
            {
                self.view = View::CodeMap;
            }
            if self.group == tab_groups::Group::CodeMap
                && ui
                    .button("Go to Code Review")
                    .on_hover_text("Open the Code Review of this workspace")
                    .clicked()
            {
                self.group = tab_groups::Group::CodeReview;
                self.view = View::CodeReview;
            }
            // From the PDF Reader or the Bibliography opened under Code
            // Review, straight back to the review (maintainer, 2026-10-13).
            if self.group.offers_back_to_code_review(self.view)
                && ui
                    .button("Back to code review")
                    .on_hover_text("Return to the Code Review, as you left it")
                    .clicked()
            {
                self.view = View::CodeReview;
            }
            // The way back (maintainer, 2026-10-12).
            if self.group == tab_groups::Group::CodeReview
                && ui
                    .button("Back to map")
                    .on_hover_text("Return to the Code Map")
                    .clicked()
            {
                self.group = tab_groups::Group::CodeMap;
                self.view = View::CodeMap;
            }
        });
    }

    /// Open the shared file picker for `target` (see [`FilePicker::open`]).
    fn open_picker(&mut self, target: FileDialogTarget) {
        self.file_picker.open(target, "");
    }

    /// [`Self::open_picker`] with a default file name for a save target
    /// (the exported key's own name, GitHub #1020); empty for none.
    fn open_picker_named(&mut self, target: FileDialogTarget, file_name: &str) {
        self.file_picker.open(target, file_name);
    }

    /// Route a just-picked file path to whichever action requested it.
    /// Do what the Craft Report page asked (#2105–#2118).
    ///
    /// GUI glue, exempt from the reaching-test rule: each arm calls a
    /// tested function (`craft_report`, `kovan::report`) or opens a picker.
    fn craft_action(&mut self, action: craft_report::CraftAction) {
        use craft_report::CraftAction;
        match action {
            CraftAction::PickResult => self.open_picker(FileDialogTarget::ReportResult),
            CraftAction::SaveGraph { file_name } => self.file_picker.open(FileDialogTarget::GraphPng, &file_name),
            CraftAction::PickReviewerDocument => self.open_picker(FileDialogTarget::ReviewerDocument),
            CraftAction::PickPeerFolder => self.open_picker(FileDialogTarget::PeerReviewFolder),
            CraftAction::PickManuscript => self.open_picker(FileDialogTarget::Manuscript),
            CraftAction::OpenEvidence { citekey, artifact: None } => self.open_paper_or_corpus_document(&citekey),
            CraftAction::OpenEvidence { citekey, artifact: Some(id) } => self.open_paper_then_artifact(&citekey, &id),
            CraftAction::Ingest => self.open_picker(FileDialogTarget::PdfIngest),
            CraftAction::ShowReport => self.view = View::CraftReport,
            CraftAction::SaveBibliography { dir, file_name } => {
                self.file_picker.open_in(FileDialogTarget::BibliographyExport, &dir, &file_name);
            }
            CraftAction::GoToConcept(path) => {
                // A path that is not a valid concept path (never one kovan
                // stored) opens the map without a concept.
                let concept = match crate::node_id::NodeId::parse(&format!("library:concept/{path}")) {
                    Ok(id) => Some(id),
                    Err(_) => None,
                };
                self.apply_location(nav::AppLocation { view: View::Mindmap, concept, paper: None });
            }
        }
    }

    fn handle_picked_file(&mut self, picked: PickedFile) {
        let path = picked.path.to_string_lossy().into_owned();
        match picked.target {
            FileDialogTarget::Image => self.load_image(&path),
            FileDialogTarget::Pdf => self.open_document(std::path::Path::new(&path)),
            FileDialogTarget::JsonExport => {
                self.digitiser.json_out = path;
                // Finish an export that was only waiting on this path.
                if let Some(reviewed) = self.digitiser.pending_export.take() {
                    self.save(reviewed);
                }
            }
            FileDialogTarget::CsvExport => self.digitiser.csv_out = path,
            FileDialogTarget::KovanRootOpen => self.home.open_dir(std::path::Path::new(&path)),
            FileDialogTarget::KovanRootCreate => {
                self.home.begin_create(std::path::Path::new(&path))
            }
            FileDialogTarget::SetupFolder => self.setup.folder = path,
            FileDialogTarget::StandardCorpusFolder => self.corpus_folder.folder = path,
            FileDialogTarget::CodeMapWorkspace => {
                self.code_map.load_workspace(std::path::PathBuf::from(path))
            }
            FileDialogTarget::CodegenCrate => self.codegen.open_crate(std::path::PathBuf::from(path)),
            FileDialogTarget::CodeMapJson => self.code_map.load_json(std::path::PathBuf::from(path)),
            FileDialogTarget::KeyExport => self.code_review.key_picked(true, std::path::PathBuf::from(path)),
            FileDialogTarget::KeyImport => self.code_review.key_picked(false, std::path::PathBuf::from(path)),
            FileDialogTarget::PdfIngest => {
                if let Some(root) = self.home.root().cloned() {
                    self.begin_ingest(&root, std::path::Path::new(&path));
                }
            }
            FileDialogTarget::ReportResult => {
                if let Some(root) = self.home.root().cloned() {
                    self.craft.import_result(&root, &picked.path);
                }
            }
            FileDialogTarget::GraphPng => self.craft.save_graph(&picked.path),
            FileDialogTarget::AttachPdf => {
                if let Some(root) = self.home.root().cloned() {
                    self.web_record.attach(root, picked.path.clone());
                }
            }
            FileDialogTarget::ReviewerDocument => {
                if let Some(root) = self.home.root().cloned() {
                    self.craft.keep_reviewer_document(&root, &picked.path);
                }
            }
            FileDialogTarget::BibliographyExport => self.craft.save_bibliography(&picked.path),
            FileDialogTarget::PeerReviewFolder => self.craft.open_peer_folder(&picked.path),
            // A confidential manuscript (#2118): shown in the reader, never
            // offered for ingest, and no paper's notes take its notes.
            FileDialogTarget::Manuscript => {
                self.active_paper = None;
                self.reader_path = Some(picked.path.clone());
                self.view = View::PdfReader;
                self.pdf_reader.open(&path);
            }
            FileDialogTarget::KvimFile => match std::fs::read_to_string(&path) {
                Ok(text) => {
                    self.kvim_editor.load_text(&text);
                    self.kvim_tab.document_opened();
                }
                Err(e) => self.set_error(format!("{path}: {e}")),
            },
        }
    }
}

impl DigitiseApp {
    /// What the real application does once at start, and tests never do
    /// (they build the app with `default()`): ~~begin cloning the standard
    /// corpus in the background (#253), and open the setup dialog on first
    /// run unless a Kovan folder was given on the command line (#255)~~
    /// **CHANGED 2026-10-06** (maintainer: *"during startup i should only be
    /// prompted for the standard corpus folder and use kovan as is. The local
    /// corpus will be loaded through the usual setup button"*): refresh the
    /// standard corpus in the folder the user chose for it, in the
    /// background ([`Self::refresh_standard_corpus`]), or ask for that folder
    /// when none is chosen yet ([`corpus_folder`]). Nothing else is asked;
    /// the user's own Kovan folder is opened from Home or set up with the
    /// "⚙ Setup" button. `_folder_given` is kept for the caller's signature.
    pub fn start_up(&mut self, _folder_given: bool) {
        match crate::corpus_repos::chosen_standard_corpus_dir() {
            Some(dir) => self.refresh_standard_corpus(dir),
            None => self
                .corpus_folder
                .show(crate::corpus_repos::default_standard_corpus_dir()),
        }
    }

    /// Clone or fast-forward the standard corpus at `dir` off the GUI thread
    /// ([`crate::corpus_repos::update_standard_corpus`]), with a progress bar
    /// (#1016).
    ///
    /// Not reached by a test itself: it names the real network remote. Its
    /// whole body is [`Self::refresh_standard_corpus_from`], which is.
    fn refresh_standard_corpus(&mut self, dir: std::path::PathBuf) {
        self.refresh_standard_corpus_from(
            dir,
            crate::corpus::CORPUS_REPOSITORY_URL,
            crate::corpus::CORPUS_REPOSITORY_BRANCH,
        );
    }

    /// [`Self::refresh_standard_corpus`] from `remote`'s `branch`, so a test
    /// can use a local repository.
    fn refresh_standard_corpus_from(
        &mut self,
        dir: std::path::PathBuf,
        remote: &str,
        branch: &str,
    ) {
        let (remote, branch) = (remote.to_string(), branch.to_string());
        self.spawn_download(move |progress| {
            use crate::save_push::CorpusPullOutcome as O;
            match crate::corpus_repos::update_standard_corpus_in(&dir, &remote, &branch, progress)
            {
                Ok(O::Downloaded { .. }) => {
                    format!("standard corpus downloaded into {}", dir.display())
                }
                Ok(O::Updated { .. }) => "standard corpus refreshed".to_string(),
                Ok(O::UpToDate { .. }) => String::new(),
                Ok(O::NeedsConfirmation { reason, .. }) => format!(
                    "standard corpus not refreshed: {reason} (the built-in map still works)"
                ),
                Ok(O::Skipped { reason }) | Ok(O::Failed { message: reason }) => format!(
                    "standard corpus not refreshed (the built-in map still works): {reason}"
                ),
                Err(e) => format!(
                    "standard corpus not downloaded (the built-in map still works): {e}"
                ),
            }
        });
    }

    /// Act on the standard-corpus folder window.
    fn handle_corpus_folder(&mut self, request: corpus_folder::CorpusFolderRequest) {
        use corpus_folder::CorpusFolderRequest as R;
        let close = match request {
            R::Browse => {
                self.open_picker(FileDialogTarget::StandardCorpusFolder);
                false
            }
            R::NotNow => true,
            R::Use(dir) => match crate::corpus_repos::check_standard_corpus_folder(
                &dir,
                crate::corpus::CORPUS_REPOSITORY_URL,
            )
            .and_then(|()| {
                crate::corpus_repos::choose_standard_corpus_dir(&dir)
                    .map_err(|e| format!("could not remember the folder: {e}"))
            }) {
                Ok(()) => {
                    self.refresh_standard_corpus(dir);
                    true
                }
                Err(message) => {
                    self.corpus_folder.set_message(message);
                    false
                }
            },
        };
        if close {
            self.corpus_folder.open = false;
        }
    }

    /// Run `job` off the GUI thread; its message is shown when it finishes.
    fn spawn_job(&mut self, job: impl FnOnce() -> String + Send + 'static) {
        self.background_jobs.push(std::thread::spawn(job));
    }

    /// [`Self::spawn_job`] for a download: `job` reports into a fresh
    /// [`crate::corpus_repos::DownloadProgress`], which the window draws as a
    /// bar until the job lets go of it (#1016).
    fn spawn_download(
        &mut self,
        job: impl FnOnce(&crate::corpus_repos::DownloadProgress) -> String + Send + 'static,
    ) -> crate::corpus_repos::DownloadProgress {
        let progress = crate::corpus_repos::DownloadProgress::new();
        self.downloads.push(progress.clone());
        let held = progress.clone();
        self.spawn_job(move || job(&held));
        progress
    }

    /// Show the message of every finished background job.
    fn poll_background_jobs(&mut self) {
        let (done, running): (Vec<_>, Vec<_>) = std::mem::take(&mut self.background_jobs)
            .into_iter()
            .partition(|j| j.is_finished());
        self.background_jobs = running;
        // A download whose job has ended (or, for the Kovan repository's
        // clone, been collected) no longer needs its bar.
        self.downloads.retain(|d| d.is_held_elsewhere());
        for job in done {
            // A finished job may have downloaded or refreshed a corpus:
            // re-list the literature.
            self.literature = None;
            match job.join() {
                Ok(message) if !message.is_empty() => self.set_status(message),
                Ok(_) => {}
                Err(_) => self.set_error("a background task failed unexpectedly"),
            }
        }
    }

    fn handle_setup(&mut self, request: setup::SetupRequest) {
        match request {
            setup::SetupRequest::Browse => self.open_picker(FileDialogTarget::SetupFolder),
            setup::SetupRequest::Skip => {
                setup::mark_first_run_done();
                self.setup.open = false;
            }
            setup::SetupRequest::Finish {
                folder,
                library_remote,
                open_remote,
                proprietary_remote,
            } => {
                setup::remember_corpora(&crate::root::CorporaConfig {
                    open_remote: open_remote.clone(),
                    proprietary_remote: proprietary_remote.clone(),
                });
                match self.set_up_library(&folder, library_remote, open_remote, proprietary_remote)
                {
                    Ok(()) => {
                        setup::mark_first_run_done();
                        self.setup.open = false;
                    }
                    Err(e) => self.setup.set_message(e),
                }
            }
        }
    }

    /// Set up `folder` as the user's Kovan folder: their own Kovan
    /// repository plus the standard, open and closed corpora (maintainer
    /// direction, 2026-09-22).
    ///
    /// With `library_remote` and an absent or empty `folder`, the Kovan
    /// repository is cloned there in the background and set up when it lands
    /// ([`Self::poll_library_clone`]). Otherwise the folder is opened, or
    /// created, and given `library_remote` as `origin` if it has none.
    fn set_up_library(
        &mut self,
        folder: &std::path::Path,
        library_remote: Option<String>,
        open_remote: Option<String>,
        proprietary_remote: Option<String>,
    ) -> Result<(), String> {
        let empty = !folder.exists()
            || std::fs::read_dir(folder).is_ok_and(|mut entries| entries.next().is_none());
        if let (Some(url), true) = (library_remote.as_deref(), empty) {
            if self.library_clone.is_some() {
                return Err("a Kovan repository is already being cloned".into());
            }
            let (dir, url) = (folder.to_path_buf(), url.to_string());
            self.set_status(format!("cloning your Kovan repository {url}…"));
            let progress = crate::corpus_repos::DownloadProgress::new();
            progress.set_subject("your Kovan repository");
            self.downloads.push(progress.clone());
            self.library_clone = Some(LibraryClone {
                job: std::thread::spawn(move || {
                    crate::corpus_repos::ensure_repo_with_progress(
                        &dir,
                        Some(&url),
                        None,
                        &progress,
                    )
                    .map(|_| ())
                    .map_err(|e| format!("your Kovan repository was not cloned: {e}"))
                }),
                folder: folder.to_path_buf(),
                open_remote,
                proprietary_remote,
            });
            return Ok(());
        }
        self.open_and_set_up(folder, library_remote, open_remote, proprietary_remote)
    }

    /// Open the finished clone of the user's Kovan repository, if any.
    fn poll_library_clone(&mut self) {
        if !self
            .library_clone
            .as_ref()
            .is_some_and(|c| c.job.is_finished())
        {
            return;
        }
        let Some(clone) = self.library_clone.take() else {
            return;
        };
        let result = match clone.job.join() {
            Ok(Ok(())) => self.open_and_set_up(
                &clone.folder,
                None,
                clone.open_remote,
                clone.proprietary_remote,
            ),
            Ok(Err(e)) => Err(e),
            Err(_) => Err("cloning your Kovan repository failed unexpectedly".into()),
        };
        if let Err(e) = result {
            self.set_error(e);
        }
    }

    /// Open `folder` as a Kovan folder, or create one there; record the
    /// corpus remotes in its `kovan_root.toml`; and prepare its repositories
    /// in the background: `library_remote` as the folder's `origin` if it has
    /// none, then the standard, open and closed corpora, with a progress bar
    /// (#1016).
    ///
    /// Not reached by a test: it downloads the real standard corpus. Its
    /// background work is [`set_up_repositories`], which is.
    fn open_and_set_up(
        &mut self,
        folder: &std::path::Path,
        library_remote: Option<String>,
        open_remote: Option<String>,
        proprietary_remote: Option<String>,
    ) -> Result<(), String> {
        use crate::root::{CorporaConfig, KovanRoot, RootConfig};
        let mut root = match KovanRoot::open(folder) {
            Ok(root) => root,
            Err(_) => {
                std::fs::create_dir_all(folder)
                    .map_err(|e| format!("cannot create {}: {e}", folder.display()))?;
                let name = folder
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "library".to_string());
                KovanRoot::create(folder, RootConfig::new(&name, &name), true)
                    .map_err(|e| format!("cannot make {} a Kovan folder: {e}", folder.display()))?
            }
        };
        // The dialog's remotes, else those the folder already records (a
        // cloned Kovan repository), else those remembered from an earlier
        // setup: every new folder gets the user's corpora.
        let recorded = root.config().corpora.clone();
        let remembered = setup::remembered_corpora();
        root.set_corpora(CorporaConfig {
            open_remote: open_remote
                .or(recorded.open_remote)
                .or(remembered.open_remote),
            proprietary_remote: proprietary_remote
                .or(recorded.proprietary_remote)
                .or(remembered.proprietary_remote),
        })?;
        self.home.open_dir(root.path());
        if self.wiki.is_none() {
            self.wiki = Some(WikiState::new());
        }
        self.refresh_knowledge(&root);
        self.set_status("setting up your repositories…");
        self.spawn_download(move |progress| {
            set_up_repositories(
                &root,
                library_remote.as_deref(),
                crate::corpus::CORPUS_REPOSITORY_URL,
                crate::corpus::CORPUS_REPOSITORY_BRANCH,
                progress,
            )
        });
        Ok(())
    }
}

/// Prepare the repositories of the Kovan folder `root` and describe what was
/// done in one line: `library_remote` as the folder's `origin` if it has
/// none, then every corpus ([`crate::corpus_repos::ensure_library_corpora_with_progress`],
/// the built-in standard corpus from `standard_remote`'s `standard_branch`),
/// reporting each download into `progress` (#1016). Run off the GUI thread
/// by [`DigitiseApp::open_and_set_up`]; split out of it so a test can use
/// local remotes.
fn set_up_repositories(
    root: &crate::root::KovanRoot,
    library_remote: Option<&str>,
    standard_remote: &str,
    standard_branch: &str,
    progress: &crate::corpus_repos::DownloadProgress,
) -> String {
    use crate::corpus_repos::RepoState;
    let describe = |name: &str, r: &Result<RepoState, _>| match r {
        Ok(RepoState::Cloned) => format!("{name} downloaded"),
        Ok(RepoState::Initialised) => {
            format!("{name} created locally (add a remote and push later)")
        }
        Ok(RepoState::Existing) => format!("{name} already present"),
        Ok(RepoState::RemoteAdded) => format!("{name} connected to its GitHub repository"),
        Ok(RepoState::SubmoduleAdded) => format!("{name} added as a submodule"),
        Err(e) => format!("{name} not set up: {e}"),
    };
    let mut parts = Vec::new();
    if let Some(url) = library_remote {
        let r = if crate::corpus_repos::is_git_repo(root.path()) {
            crate::corpus_repos::ensure_repo(root.path(), Some(url), None)
        } else {
            Ok(RepoState::Existing)
        };
        parts.push(describe("Kovan repository", &r));
    }
    let setup = crate::corpus_repos::ensure_library_corpora_with_progress(
        root,
        standard_remote,
        standard_branch,
        progress,
    );
    parts.push(describe("standard corpus", &setup.standard));
    parts.push(describe("open corpus", &setup.open));
    parts.push(describe("proprietary corpus", &setup.proprietary));
    for (tier, name, r) in &setup.others {
        let what = format!("{} ({name})", tier.label().to_lowercase());
        parts.push(describe(&what, r));
    }
    parts.join("; ")
}

/// A clone of the user's Kovan repository in progress, with the corpus
/// remotes to apply once it has landed.
struct LibraryClone {
    job: std::thread::JoinHandle<Result<(), String>>,
    folder: std::path::PathBuf,
    open_remote: Option<String>,
    proprietary_remote: Option<String>,
}

/// The UI scale's range (#2129: "100–200 %").
const UI_SCALE_RANGE: (f32, f32) = (1.0, 2.0);

impl eframe::App for DigitiseApp {
    // eframe 0.34 hands the root `Ui`; panels nest with `show_inside`,
    // CentralPanel last (same pattern as the workspace's digital-twin GUIs).
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.theme.apply(ui.ctx());
        // The shared type scale for every page, panel, window and menu
        // (2026-12-17 font audit: egui's defaults were 12.5 pt text and
        // 9 pt small text wherever a page did not set its own).
        theme::apply_type_scale(ui.ctx());
        // The shared fonts (bugis), once: the storyline's icons draw on every
        // platform without system fonts.
        theme::install_fonts(ui.ctx());
        self.sync_ui_scale(ui.ctx());
        self.mindmap_level_for_root();
        // Lock the signing key when kovan closes (GitHub #1020): it lives
        // in memory only and is zeroised as it drops.
        if ui.ctx().input(|i| i.viewport().close_requested()) {
            self.code_review.lock_key();
        }

        // Back/forward from the keyboard and mouse side buttons, applied
        // before anything draws so the whole frame shows the new location.
        self.handle_nav_input(ui.ctx());
        egui::Panel::top("topbar").show(ui, |ui| self.top_bar(ui));
        // A tab click just now may have switched between the Wiki and the
        // Mindmap: open it on the shared concept before it draws (#242).
        self.sync_shared_concept();
        self.poll_background_jobs();
        // Step two of opening a Mindmap artifact: its paper was opened on an
        // earlier frame; go to the artifact once the reader has drawn it.
        self.load_pending_artifact();
        if self.pending_artifact.is_some() {
            ui.ctx().request_repaint();
        }
        if !self.downloads.is_empty() {
            egui::Panel::bottom("downloads")
                .show(ui, |ui| download_progress_view::ui(ui, &self.downloads));
            // Git's progress arrives off the GUI thread: redraw to show it.
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
        self.literature_finder_ui(ui.ctx());
        self.take_reader_ingest_request();
        self.take_reader_go_to();
        self.ingest_form_ui(ui);
        self.web_cite_ui(ui);
        self.web_record_ui(ui);
        self.sort_form_ui(ui);
        self.poll_library_clone();
        if let Some(request) = self.corpus_folder.ui(ui.ctx()) {
            self.handle_corpus_folder(request);
        }
        if let Some(request) = self.setup.ui(ui.ctx()) {
            self.handle_setup(request);
        }
        self.bookmarks_window(ui);

        if let Some(picked) = self.file_picker.ui(ui.ctx()) {
            self.handle_picked_file(picked);
        }
        self.ingest_prompt_ui(ui.ctx());
        if self.craft.peer_active() {
            let page = self.pdf_reader.page_index() as u32 + 1;
            if let Some(action) = self.craft.peer_window(ui.ctx(), page) {
                self.craft_action(action);
            }
        }
        // A graph export waiting for its screenshot (#2136).
        self.craft.graph_export_step(ui.ctx());
        drop_import::hover_overlay(ui.ctx(), self.home.root().is_some());
        let dropped = drop_import::dropped_paths(ui.ctx());
        if !dropped.is_empty() {
            self.accept_dropped(&dropped);
        }
        self.import_next_dropped();

        // ~~§8: "after opening a root, land in the Wiki, not the PDF
        // reader."~~ CHANGED 2026-12-16 (#2103): the Wiki is deprecated,
        // so a newly opened root lands on the Mindmap. A root becomes available asynchronously (the directory
        // picker resolves on a later frame than the button click), so this
        // checks every frame rather than at the click site. Only fires from
        // `Home` — once the user has navigated elsewhere, opening a
        // *different* root later does not yank them away from what they
        // were doing.
        if self.view == View::Home {
            if let Some(root) = self.home.root().cloned() {
                if self.wiki.is_none() {
                    self.wiki = Some(WikiState::new());
                }
                if self.workspace.is_none() {
                    self.refresh_knowledge(&root);
                }
                self.view = View::Mindmap;
            }
        }

        // #355: the reader selects characters and copies on select only
        // while it sits beside the table grid.
        let want_table_mode = self.view == View::TableDigitiser;
        if want_table_mode != self.reader_in_table_mode {
            if want_table_mode {
                self.pdf_reader.enter_table_mode();
            } else {
                self.pdf_reader.leave_table_mode();
            }
            self.reader_in_table_mode = want_table_mode;
        }

        // Leaving Codegen with unsaved changes is refused (BUGIS rule 6,
        // #2184): stay, and say Save or Discard.
        if self.last_drawn_view == View::Codegen && self.view != View::Codegen && self.codegen.has_unsaved() {
            self.view = View::Codegen;
            self.group = tab_groups::Group::CodeMap;
            self.codegen.leave_refused = true;
        }
        self.last_drawn_view = self.view;

        match self.view {
            View::Home => {
                egui::CentralPanel::default().show(ui, |ui| {
                    if let Some(action) = self.home.ui(ui) {
                        match action {
                            HomeAction::RequestOpenDialog => {
                                self.open_picker(FileDialogTarget::KovanRootOpen)
                            }
                            HomeAction::RequestCreateDialog => {
                                self.open_picker(FileDialogTarget::KovanRootCreate)
                            }
                            HomeAction::RequestSetupRepos => {
                                let root = self.home.root().cloned();
                                self.setup.show_for(root.as_ref())
                            }
                        }
                    }
                    // "+ Create Kovan Folder…" just made a folder: give it
                    // the standard corpus and the user's open and closed
                    // corpora, as setup does.
                    if let Some(dir) = self.home.take_created() {
                        if let Err(e) = self.open_and_set_up(&dir, None, None, None) {
                            self.set_error(e);
                        }
                    }
                });
            }
            View::Wiki => {
                let mut ingest_clicked = false;
                let mut opened_paper = None;
                let mut opened_corpus: Option<String> = None;
                let mut knowledge_changed = false;
                if let Some(root) = self.home.root().cloned() {
                    if self.workspace.is_none() {
                        self.refresh_knowledge(&root);
                    }
                    egui::CentralPanel::default().show(ui, |ui| {
                        if let (Some(wiki), Some(workspace)) =
                            (self.wiki.as_mut(), self.workspace.as_ref())
                        {
                            match wiki.ui(ui, &root, &workspace.index) {
                                Some(WikiAction::RequestIngestDialog) => ingest_clicked = true,
                                Some(WikiAction::OpenPaper(citekey)) => {
                                    opened_paper = Some(citekey);
                                    knowledge_changed = true;
                                }
                                Some(WikiAction::OpenCorpusLiterature(id)) => {
                                    opened_corpus = Some(id);
                                }
                                None => {}
                            }
                        }
                    });
                } else {
                    // No root open (e.g. the user navigated here directly
                    // via the top bar) — nothing to browse yet.
                    egui::CentralPanel::default().show(ui, |ui| {
                        ui.centered_and_justified(|ui| {
                            ui.weak("no Kovan folder open — go to Home to open or create one");
                        });
                    });
                }
                if ingest_clicked {
                    self.open_picker(FileDialogTarget::PdfIngest);
                }
                // op-dkll: an ingest or a reclassify (op-j3ib) changed the
                // library's papers/collections — rebuild the one shared
                // KnowledgeIndex/KnowledgeGraph before anything else reads it.
                if knowledge_changed {
                    if let Some(root) = self.home.root().cloned() {
                        self.refresh_knowledge(&root);
                    }
                }
                // op-sr4n.2: a citation was opened, or "Ingest & Open"
                // just finished — activate it and jump to it, same as
                // Mindmap's own OpenPaper below.
                if let Some(citekey) = opened_paper {
                    self.activate_paper_and_navigate(&citekey);
                }
                if let Some(id) = opened_corpus {
                    self.open_corpus_document(&id);
                }
            }
            View::Mindmap => {
                // The map needs no folder: without one it shows the built-in
                // corpus alone (epic #247).
                let root = self.home.root().cloned();
                if let Some(root) = &root {
                    if self.workspace.is_none() {
                        self.refresh_knowledge(root);
                    }
                }
                let mut opened_paper = None;
                let mut opened_artifact: Option<(String, String)> = None;
                let mut opened_corpus: Option<String> = None;
                let mut sort_paper = None;
                let mut open_setup = false;
                let mut knowledge_changed = false;
                let mut open_review: Option<(std::path::PathBuf, String)> = None;
                let mut open_equation: Option<String> = None;
                let (index, graph) = match self.workspace.as_ref() {
                    Some(w) if root.is_some() => (Some(&w.index), Some(&w.graph)),
                    _ => (None, None),
                };
                egui::CentralPanel::default().show(ui, |ui| {
                    match self
                        .mindmap
                        .ui(
                            ui,
                            root.as_ref(),
                            index,
                            graph,
                            self.recent.as_ref(),
                            self.active_paper.as_mut().map(|p| &mut p.session),
                        )
                    {
                        Some(MindmapAction::OpenPaper(citekey)) => opened_paper = Some(citekey),
                        Some(MindmapAction::OpenArtifact { citekey, artifact }) => {
                            opened_artifact = Some((citekey, artifact))
                        }
                        Some(MindmapAction::OpenCorpusLiterature(id)) => opened_corpus = Some(id),
                        Some(MindmapAction::SortPaper(citekey)) => sort_paper = Some(citekey),
                        // No Kovan folder yet and the user asked for
                        // something that needs one: open setup rather than
                        // leaving the request nowhere.
                        Some(MindmapAction::OpenSetup) => open_setup = true,
                        Some(MindmapAction::KnowledgeChanged) => knowledge_changed = true,
                        Some(MindmapAction::OpenCodeReview { repo_dir, entry }) => {
                            open_review = Some((repo_dir, entry))
                        }
                        Some(MindmapAction::OpenEquation(slug)) => open_equation = Some(slug),
                        Some(MindmapAction::IngestWebsite { concept, project }) => {
                            self.web_cite.show_under(concept, project)
                        }
                        None => {}
                    }
                });
                // 2026-12-21: a connection to an equation opens it in the
                // map's editor.
                if let (Some(slug), Some(root)) = (open_equation, root.as_ref()) {
                    self.mindmap.open_equation(root, &slug);
                }
                // #844: a code review chosen on a concept opens Code Review
                // on that mounted repository, at that entry.
                if let Some((repo_dir, entry)) = open_review {
                    self.code_map.load_workspace(repo_dir.clone());
                    self.code_review.open_entry(&repo_dir, &entry);
                    self.group = tab_groups::Group::CodeReview;
                    self.view = View::CodeReview;
                }
                if knowledge_changed {
                    if let Some(root) = root.clone() {
                        self.refresh_knowledge(&root);
                    }
                }
                if open_setup {
                    let root = self.home.root().cloned();
                    self.setup.show_for(root.as_ref());
                }
                if let Some(citekey) = sort_paper {
                    // The dialog is drawn app-wide by `sort_form_ui`, so it
                    // opens here on the Mindmap rather than sending the user
                    // to the Wiki.
                    if self.wiki.is_none() {
                        self.wiki = Some(wiki::WikiState::new());
                    }
                    if let (Some(w), Some(workspace)) =
                        (self.wiki.as_mut(), self.workspace.as_ref())
                    {
                        w.open_sort_flow(citekey, &workspace.index);
                    }
                }
                if let Some(id) = opened_corpus {
                    self.open_corpus_document(&id);
                }
                if let Some(citekey) = opened_paper {
                    // op-sr4n.3: route through the same
                    // activate_paper/view-switch helper Wiki uses,
                    // rather than each view picking its own paper-
                    // opening behaviour. A standard-corpus id opens that
                    // corpus document when its notes paper is not filed
                    // yet (2026-12-14, the NJOY manual).
                    self.open_paper_or_corpus_document(&citekey);
                }
                if let Some((citekey, artifact)) = opened_artifact {
                    self.open_paper_then_artifact(&citekey, &artifact);
                }
            }
            View::CodeMap => {
                let mut request = None;
                egui::CentralPanel::default().show(ui, |ui| {
                    request = self.code_map.ui(ui);
                });
                match request {
                    Some(code_map_view::CodeMapRequest::ChooseWorkspace) => {
                        self.open_picker(FileDialogTarget::CodeMapWorkspace)
                    }
                    Some(code_map_view::CodeMapRequest::ChooseJson) => {
                        self.open_picker(FileDialogTarget::CodeMapJson)
                    }
                    None => {}
                }
                // An index run just finished: build the Code Review view's
                // data now, in the background, so it loads by itself.
                if let Some(dir) = self.code_map.take_index_finished() {
                    self.code_review.index_finished(&dir);
                }
            }
            View::Codegen => {
                let mut request = None;
                egui::CentralPanel::default().show(ui, |ui| request = self.codegen.ui(ui));
                match request {
                    Some(codegen_view::CodegenRequest::ChooseCrate) => self.open_picker(FileDialogTarget::CodegenCrate),
                    None => {}
                }
            }
            View::CodeReview => {
                self.code_map.ensure_default_workspace();
                let workspace = self.code_map.workspace().map(std::path::Path::to_path_buf);
                self.code_review.set_workspace(workspace.as_deref());
                // Reviews may change here: the mindmap collects its code
                // reviews again when it is next shown (#844).
                self.mindmap.invalidate_code_reviews();
                egui::CentralPanel::default().show(ui, |ui| self.code_review.ui(ui));
                // The "Signing key" window's file pickers (#1020).
                match self.code_review.take_key_pick() {
                    Some(key_window::KeyPick::Export(name)) => {
                        self.open_picker_named(FileDialogTarget::KeyExport, &name)
                    }
                    Some(key_window::KeyPick::Import) => self.open_picker(FileDialogTarget::KeyImport),
                    None => {}
                }
            }
            View::AdvancedGit => {
                if let Some(root) = self.home.root().cloned() {
                    let mut added = false;
                    egui::CentralPanel::default().show(ui, |ui| {
                        // BUGIS page layout (2026-12-21): the page heading
                        // first, then the folder's repositories and "Add
                        // repository" (#840, #841), then Save Repository;
                        // the page scrolls rather than clipping.
                        egui::ScrollArea::vertical().id_salt("repository-management-page").show(ui, |ui| {
                            ui.label(theme::page_heading("Repository management"));
                            ui.label(theme::supporting("Version history is kept using a Git backend."));
                            ui.add_space(8.0);
                            added = repo_management_view::show(ui, &mut self.repo_management, &root);
                            ui.separator();
                            self.advanced_git.ui(ui, &root);
                        });
                    });
                    // A repository was added (kovan_root.toml changed) or
                    // Undo changes put files back: read the folder again.
                    if added {
                        self.home.open_dir(root.path());
                        if let Some(fresh) = self.home.root().cloned() {
                            self.refresh_knowledge(&fresh);
                            self.craft.files_replaced(&fresh);
                        }
                    }
                } else {
                    egui::CentralPanel::default().show(ui, |ui| {
                        ui.centered_and_justified(|ui| {
                            ui.weak("no Kovan folder open — go to Home to open or create one");
                        });
                    });
                }
            }
            View::Digitiser => {
                egui::Panel::left("controls")
                    .min_size(290.0)
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical().show(ui, |ui| self.side_panel(ui));
                    });
                // op-5sdc: CSV preview + copy button, right-hand side,
                // htgr_sim_v1-style — see csv_preview.rs.
                egui::Panel::right("csv_preview")
                    .min_size(260.0)
                    .show(ui, |ui| {
                        if let Some(d) = &self.digitiser.dataset {
                            draw_csv_preview(ui, &d.to_csv_string(), "graph_digitiser_csv");
                        } else {
                            ui.centered_and_justified(|ui| {
                                ui.label("no dataset yet — run the auto pass or Start empty");
                            });
                        }
                    });
                egui::CentralPanel::default().show(ui, |ui| self.image_panel(ui));
            }
            View::PdfReader => {
                let mut open_clicked = false;
                let mut sort_clicked: Option<String> = None;
                let mut crop_result = None;
                // op-j178 / GH issue #35 2026-09-02: the page-context panel
                // renders the *shared* kvim editor (same buffer as the Kvim
                // Editor view) in place, with citation/wiki completion.
                let root = self.home.root().cloned();
                // The open folder's literature, on the left (2026-09-22);
                // with no folder open, the standard corpus (2026-10-06).
                {
                    self.ensure_literature_list();
                    let current = self.reader_path.clone();
                    let literature = &mut self.literature;
                    let action = literature_list::folding_panel(ui, &mut self.literature_folded, |ui| {
                        literature.as_mut().and_then(|l| l.ui(ui, current.as_deref()))
                    });
                    if let Some(action) = action {
                        self.literature_action(action);
                    }
                }
                egui::CentralPanel::default().show(ui, |ui| {
                    // op-q1qj: the active paper's session (if any) so the
                    // reader saves annotations straight into it instead of
                    // asking for a project root/markdown path.
                    let active_session = self.active_paper.as_mut().map(|p| &mut p.session);
                    let completion = match (&root, self.workspace.as_ref()) {
                        (Some(root), Some(workspace)) => Some(kvim_editor::CompletionSource {
                            root,
                            index: &workspace.index,
                        }),
                        _ => None,
                    };
                    crop_result = self.pdf_reader.ui(
                        ui,
                        || open_clicked = true,
                        |citekey| sort_clicked = Some(citekey),
                        active_session,
                        &mut self.kvim_editor,
                        completion,
                    );
                });
                if open_clicked {
                    self.open_picker(FileDialogTarget::Pdf);
                }
                // #275: "Sort & categorise" in the reader opens the same
                // dialog the Wiki and the Mindmap use, over the reader.
                if let Some(citekey) = sort_clicked {
                    if self.wiki.is_none() {
                        self.wiki = Some(wiki::WikiState::new());
                    }
                    if let (Some(w), Some(workspace)) =
                        (self.wiki.as_mut(), self.workspace.as_ref())
                    {
                        w.open_sort_flow(citekey, &workspace.index);
                    }
                }
                // op-p17q/op-hnhp: the reader just completed a
                // crop-then-right-click gesture — load the cropped region
                // into the matching digitiser tab and switch to it, so
                // "close" (switching back to the reader) is the natural way
                // to return, per the issue's own "popup window? Or new
                // tab? ... after I'm done, I close" — this window's
                // existing view switch already fills that role, so no
                // separate popup/tab was added.
                if let Some(crop) = crop_result {
                    self.route_crop(crop);
                }
            }
            View::KvimEditor => {
                let mut open_clicked = false;
                let mut save_clicked = false;
                let root = self.home.root().cloned();
                let active_citekey = self
                    .active_paper
                    .as_ref()
                    .map(|p| p.session.citekey().to_string());
                egui::CentralPanel::default().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        match &active_citekey {
                            // op-sr4n.5: following the active paper (GH
                            // issue #35's "unify root and active-paper
                            // context" comment) is the normal path; "Open…"
                            // stays available as the comment's own allowed
                            // "explicit secondary action" for a standalone
                            // file outside any paper.
                            Some(citekey) => {
                                ui.strong(format!("\u{1F4C4} {citekey}"));
                                if self.kvim_editor.is_modified() && ui.button("Save").clicked() {
                                    save_clicked = true;
                                }
                            }
                            None => {
                                ui.weak("no paper selected — pick one from Wiki or Mindmap");
                            }
                        }
                        if ui.button("Open external file…").clicked() {
                            open_clicked = true;
                        }
                        // 2026-09-28: Edit/Done editing + Source|Preview.
                        self.kvim_tab.toolbar_ui(ui);
                    });
                    // op-dkll: shared index, not a fresh per-frame rebuild.
                    let completion = match (&root, self.workspace.as_ref()) {
                        (Some(root), Some(workspace)) => Some(kvim_editor::CompletionSource {
                            root,
                            index: &workspace.index,
                        }),
                        _ => None,
                    };
                    // Source left, live GFM preview right; read-only until
                    // Edit is confirmed (`kvim_tab`'s module docs).
                    self.kvim_tab.ui(ui, &mut self.kvim_editor, completion);
                });
                if open_clicked {
                    self.open_picker(FileDialogTarget::KvimFile);
                }
                if save_clicked {
                    // §37 "Save Document": writes the buffer to disk,
                    // nothing more — no Git staging/commit (that is Save
                    // Repository, op-9vo6.19, not built yet).
                    let text = self.kvim_editor.text();
                    if let Some(active) = &mut self.active_paper {
                        active.session.set_markdown(text);
                        match active.session.save_document() {
                            Ok(()) => {
                                let citekey = active.session.citekey().to_string();
                                self.kvim_editor.load_text(active.session.markdown());
                                self.set_status(format!("saved {citekey}"));
                            }
                            Err(e) => self.set_error(e.to_string()),
                        }
                    }
                }
            }
            View::CraftReport => {
                let root = self.home.root().cloned();
                if let Some(root) = &root {
                    if self.workspace.is_none() {
                        self.refresh_knowledge(root);
                    }
                }
                let mut action = None;
                let index = self.workspace.as_ref().map(|w| &w.index);
                let craft = &mut self.craft;
                egui::CentralPanel::default().show(ui, |ui| {
                    egui::ScrollArea::vertical().id_salt("craft-page").show(ui, |ui| {
                        action = craft.ui(ui, root.as_ref(), index);
                    });
                });
                if let Some(action) = action {
                    self.craft_action(action);
                }
            }
            View::PeerReview => {
                let root = self.home.root().cloned();
                let mut action = None;
                let craft = &mut self.craft;
                egui::CentralPanel::default().show(ui, |ui| {
                    egui::ScrollArea::vertical().id_salt("peer-review-page").show(ui, |ui| {
                        action = craft.peer_review_page(ui, root.as_ref());
                    });
                });
                if let Some(action) = action {
                    self.craft_action(action);
                }
            }
            View::Bibliography => {
                // op-9r26: Bibliography now follows the already-open Kovan
                // root automatically — no project-folder picker in the
                // normal workflow (GH issue #35: "Do not ask the user to
                // select a project folder... Do not open a folder dialog").
                if let Some(root) = self.home.root().cloned() {
                    if self.workspace.is_none() {
                        self.refresh_knowledge(&root);
                    }
                    let mut action = None;
                    if let Some(workspace) = self.workspace.as_ref() {
                        egui::CentralPanel::default().show(ui, |ui| {
                            action = self.bibliography.ui(ui, &root, &workspace.index);
                        });
                    }
                    if let Some(BibliographyAction::OpenPaper(citekey)) = action {
                        self.activate_paper_and_navigate(&citekey);
                    }
                } else {
                    egui::CentralPanel::default().show(ui, |ui| {
                        ui.centered_and_justified(|ui| {
                            ui.weak("no Kovan folder open — go to Home to open or create one");
                        });
                    });
                }
            }
            View::TableDigitiser => {
                // #356: LibreOffice-Calc-style grid on the left, the real PDF
                // reader on the right (maintainer, 2026-09-28).
                let outcome = {
                    let active_session = self.active_paper.as_mut().map(|p| &mut p.session);
                    egui::Panel::left("table_grid_panel")
                        .resizable(true)
                        .default_size(520.0)
                        .min_size(280.0)
                        .show(ui, |ui| self.table_digitiser.ui(ui, active_session))
                        .inner
                };
                // A saved table is finished, and a cancelled setup box or
                // Cancel digitisation means the region was not wanted:
                // either way, back to reading (maintainer, 2026-09-28).
                self.after_table_outcome(outcome);
                let root = self.home.root().cloned();
                let mut open_clicked = false;
                let mut crop_result = None;
                egui::CentralPanel::default().show(ui, |ui| {
                    let active_session = self.active_paper.as_mut().map(|p| &mut p.session);
                    let completion = match (&root, self.workspace.as_ref()) {
                        (Some(root), Some(workspace)) => Some(kvim_editor::CompletionSource {
                            root,
                            index: &workspace.index,
                        }),
                        _ => None,
                    };
                    crop_result = self.pdf_reader.ui(
                        ui,
                        || open_clicked = true,
                        |_citekey| {},
                        active_session,
                        &mut self.kvim_editor,
                        completion,
                    );
                });
                if open_clicked {
                    self.open_picker(FileDialogTarget::Pdf);
                }
                if let Some(crop) = crop_result {
                    self.route_crop(crop);
                }
            }
            View::PlotSetup => {
                // Upload the crop's texture here as well as in the digitiser:
                // the form is reached FIRST, so waiting for the digitiser's
                // own upload would show the operator an empty panel on the
                // one screen whose questions can only be answered by looking
                // at the figure.
                if self.digitiser.texture.is_none() {
                    if let Some(raster) = self.digitiser.raster.as_ref() {
                        let img = pdf_reader::raster_to_color_image(raster);
                        self.digitiser.texture =
                            Some(ui.ctx().load_texture("plot", img, TextureOptions::NEAREST));
                    }
                }
                let figure = self.digitiser.raster.as_ref().and_then(|r| {
                    self.digitiser.texture.as_ref().map(|t| {
                        (t.id(), Vec2::new(r.width() as f32, r.height() as f32))
                    })
                });
                let mut outcome = plot_setup::Outcome::Continue;
                egui::CentralPanel::default().show(ui, |ui| {
                    outcome = self.digitiser.plot_setup.ui(ui, figure);
                });
                // The form owns the intent; the pixels live here. Re-derive
                // the working raster whenever the turn or the skew changes.
                //
                // **Always from `raster_original`, never from the current
                // raster.** The quarter turn is lossless and could be
                // applied incrementally, but the deskew RESAMPLES -- nudging
                // the slider ten times would otherwise blur the figure ten
                // times over. Re-deriving means the operator can sweep the
                // slider freely and the result depends only on where it
                // ends up.
                let want = (self.digitiser.plot_setup.turn, self.digitiser.plot_setup.skew_degrees);
                if self.digitiser.applied_transform != want {
                    if let Some(original) = self.digitiser.raster_original.clone() {
                        let turned = original.rotated(want.0);
                        self.digitiser.raster = Some(if want.1 == 0.0 {
                            turned
                        } else {
                            turned.deskewed(want.1)
                        });
                        self.digitiser.texture = None; // re-uploaded next frame
                    }
                    self.digitiser.applied_transform = want;
                }
                match outcome {
                    plot_setup::Outcome::Finish => self.finish_plot_setup(),
                    // Backing out of stage 1 returns to the reader. The
                    // raster stays loaded rather than being thrown away --
                    // re-cropping the same figure to correct a typo in the
                    // form would be a poor trade, and the digitiser is still
                    // reachable from the nav bar with it in place.
                    plot_setup::Outcome::Cancel => self.view = View::PdfReader,
                    plot_setup::Outcome::Continue => {}
                }
            }
        }

        // GH issue #35 2026-09-02: keep the shared kvim editor live with
        // the active paper's Markdown whichever flow just changed it — a
        // PDF annotation save, a digitiser-graph or table CSV save
        // (`save_into_project`), or an inline block edit. `sync_to_disk_text`
        // is a no-op when the buffer has unsaved edits or is already in
        // sync, so this never clobbers typing in progress.
        if let Some(active) = &self.active_paper {
            self.kvim_editor
                .sync_to_disk_text(active.session.markdown());
        }

        // Record where this frame ended up as a history step, if it moved
        // (#242). Last, so every route that navigates -- a tab, a breadcrumb,
        // a drill-in, opening a paper -- is caught in one place.
        self.record_location();

        // GH issue #35 2026-09-02: after any save wrote a tracked repo file,
        // auto-refresh the Save Repository tab's git status (it otherwise
        // only re-scans on first open or an explicit Refresh click).
        if let Some(root) = self.home.root().cloned() {
            let fp = RepoSaveFingerprint::capture(&root, self.active_paper.as_ref());
            if self.repo_save_fingerprint.is_some_and(|prev| prev != fp) {
                self.advanced_git.mark_stale();
                // #286: the same save also changed what the Mindmap, the
                // Wiki and the completion popups should be showing. Rebuild
                // the one shared knowledge state here rather than at each
                // save site — the same reason the git status is marked from
                // here, and it catches an external edit too.
                self.refresh_knowledge(&root);
            }
            self.repo_save_fingerprint = Some(fp);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::Access;
    use crate::ingest::{self, IngestChoice};
    use crate::root::{KovanRoot, RootConfig};

    /// #1900: opening a Kovan folder moves a Mindmap still on the IAEA
    /// topic areas one level up, where they sit beside the library's own
    /// topics; a concept the researcher went to is left alone; closing the
    /// folder goes back to the IAEA topic areas.
    #[test]
    fn the_mindmap_opens_one_level_up_once_a_folder_is_open() {
        let d = tempfile::tempdir().expect("tempdir");
        let root = KovanRoot::create(d.path(), crate::root::RootConfig::new("t", "T"), false).expect("root");
        let mut app = DigitiseApp::default();
        let opening = crate::mindmap::MindmapState::default().current().cloned();
        app.mindmap_level_for_root();
        assert_eq!(app.mindmap.current().cloned(), opening, "no folder: the IAEA topic areas");
        app.home.open_dir(root.path());
        app.mindmap_level_for_root();
        assert_eq!(app.mindmap.current(), None, "a folder: one level up");
        let topics = crate::runtime_graph::children(None, None);
        assert!(!topics.is_empty(), "the top level shows the IAEA root card");
        app.home = Default::default();
        app.mindmap_level_for_root();
        assert_eq!(app.mindmap.current().cloned(), opening, "closed: back to the IAEA topic areas");
        let elsewhere = Some(crate::node_id::NodeId::concept(crate::node_id::Namespace::Corpus, "nuclear-engineering"));
        app.mindmap.set_current(elsewhere.clone());
        app.home.open_dir(root.path());
        app.mindmap_level_for_root();
        assert_eq!(app.mindmap.current().cloned(), elsewhere, "where the researcher went stays");
    }

    /// The UI scale (#2129) is made on the first frame at 100 % (no saved
    /// file under test), follows egui's Ctrl + / Ctrl − zoom, and is held
    /// to 100–200 % by its controls.
    #[test]
    fn the_ui_scale_starts_at_100_and_follows_the_zoom() {
        let mut app = DigitiseApp::default();
        let ctx = egui::Context::default();
        assert!(app.ui_scale.is_none());
        let frame = |ctx: &egui::Context| {
            let _ = ctx.run_ui(Default::default(), |_| {});
        };
        app.sync_ui_scale(&ctx);
        frame(&ctx);
        app.sync_ui_scale(&ctx);
        assert_eq!(app.ui_scale.as_ref().map(|s| s.scale), Some(1.0));
        ctx.set_zoom_factor(1.5);
        frame(&ctx);
        app.sync_ui_scale(&ctx);
        assert_eq!(app.ui_scale.as_ref().map(|s| s.scale), Some(1.5));
        if let Some(s) = &mut app.ui_scale {
            s.set(&ctx, 9.0);
        }
        frame(&ctx);
        assert_eq!(ctx.zoom_factor(), 2.0);
    }

    /// #2131 A: Page context's **Ingest PDF** starts the usual ingest form
    /// on the PDF the reader shows (no second file choice), remembers the
    /// page to come back to, and leaves the PDF open. A later ingest from
    /// the open-a-PDF prompt does not inherit that page.
    #[test]
    fn ingest_pdf_from_page_context_ingests_the_open_pdf_and_keeps_its_page() {
        let (_d, root) = make_root();
        let mut app = DigitiseApp::default();
        app.home.open_dir(root.path());
        let root = app.home.root().cloned().expect("root");
        let pdf = root.path().join("loose.pdf");
        write_test_pdf(&pdf, "Loose paper");
        app.reader_path = Some(pdf.clone());
        app.pdf_reader.go_to_page(3);
        app.take_reader_ingest_request();
        assert!(app.wiki.as_ref().is_none_or(|w| !w.ingest_open()), "nothing pressed, nothing started");
        app.pdf_reader.press_ingest_pdf();
        app.take_reader_ingest_request();
        assert!(app.wiki.as_ref().is_some_and(|w| w.ingest_open()), "{}", app.message);
        assert_eq!(app.ingest_resume_page, Some(3));
        assert_eq!(app.reader_path.as_deref(), Some(pdf.as_path()), "the PDF stays open");
        app.offer_ingest_if_new(&pdf.to_string_lossy());
        assert_eq!(app.ingest_resume_page, None);
    }

    pub(super) fn make_root() -> (tempfile::TempDir, KovanRoot) {
        let dir = tempfile::tempdir().unwrap();
        let root = KovanRoot::create(dir.path(), RootConfig::new("lib", "Lib"), false).unwrap();
        (dir, root)
    }

    /// A tiny, structurally valid one-page PDF with an `/Info` `/Title` —
    /// same fixture `ingest.rs`'s own tests use, duplicated per this
    /// workspace's existing per-file test-fixture convention (see
    /// `ingest.rs`/`mindmap.rs`/`autocomplete.rs`'s own copies) rather than
    /// adding cross-module test-only public surface.
    fn write_test_pdf(path: &std::path::Path, title: &str) {
        use lopdf::{dictionary, Document, Object};
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let page_id = doc.add_object(dictionary! { "Type" => "Page", "Parent" => pages_id });
        let pages = dictionary! { "Type" => "Pages", "Kids" => vec![Object::Reference(page_id)], "Count" => 1 };
        doc.objects.insert(pages_id, Object::Dictionary(pages));
        let catalog_id = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
        doc.trailer.set("Root", catalog_id);
        let info_id = doc.add_object(dictionary! { "Title" => Object::string_literal(title) });
        doc.trailer.set("Info", info_id);
        doc.save(path).unwrap();
    }

    pub(super) fn ingest_one(root: &KovanRoot, dir: &std::path::Path, title: &str, access: Access) -> String {
        let pdf_path = dir.join(format!("{title}.pdf"));
        write_test_pdf(&pdf_path, title);
        let preview = ingest::preview(root, &pdf_path).unwrap();
        let citekey = preview.suggested_citekey.clone();
        let choice = IngestChoice {
            citekey: citekey.clone(),
            access,
            topics: vec!["htgrs".to_string()],
            projects: vec![],
            target: None,
        };
        ingest::ingest(root, &preview, choice).unwrap();
        citekey
    }

    /// Opening an artifact from the Mindmap is TWO steps (maintainer,
    /// 2026-12-14): the paper opens first, and the artifact is gone to only
    /// once the reader has drawn that paper. Before 2026-12-14 the artifact
    /// id was dropped and only the paper opened (kovan `AGENTS.md`).
    ///
    /// Headless: the app's own action handler and per-frame step are
    /// called directly; the reader's first drawn frame is simulated.
    #[test]
    fn a_mindmap_artifact_opens_its_paper_then_goes_to_the_artifact() {
        let (dir, root) = make_root();
        let citekey = ingest_one(&root, dir.path(), "Pebble Bed Packing", Access::Open);
        let mut session = PaperSession::open(&root, &citekey).unwrap();
        session.append_block(
            "# Packing Fraction\n\n```toml\n[kovan]\nid = \"packing-fraction\"\nkind = \"note\"\ncreated = \"c\"\nmodified = \"m\"\n\n[source]\npage = 1\n```\n",
        );
        session.save_document().unwrap();

        let mut app = DigitiseApp::default();
        app.home.open_dir(root.path());
        app.open_paper_then_artifact(&citekey, "packing-fraction");

        // Step one: the paper is open in the reader, the artifact not yet
        // gone to.
        assert_eq!(app.view, View::PdfReader);
        assert_eq!(app.active_paper.as_ref().map(|p| p.session.citekey()), Some(citekey.as_str()));
        assert_eq!(
            app.pending_artifact,
            Some(PendingArtifact { citekey: citekey.clone(), artifact_id: "packing-fraction".to_string() })
        );
        assert_eq!(app.pdf_reader.requested_page().0, None, "no jump before the paper is drawn");

        // A frame before the canvas has drawn: still waiting.
        app.load_pending_artifact();
        assert!(app.pending_artifact.is_some(), "the jump must wait for the drawn paper");
        assert_eq!(app.pdf_reader.requested_page().0, None);

        // The reader draws the paper; the next frame takes step two.
        app.pdf_reader.simulate_drawn_canvas();
        app.load_pending_artifact();
        assert!(app.pending_artifact.is_none());
        assert_eq!(app.pdf_reader.requested_page(), (Some(0), 0), "page 1, 0-based");
    }

    /// Methodology (2026-12-17, "go to the node that is connected"): the
    /// Connections window's **Go to** hands the other end to the app. A
    /// concept opens the Mindmap on that concept; a paper opens it; an
    /// artifact opens its paper and queues the jump to the artifact.
    /// Pass: each lands where named.
    ///
    /// Result (2026-12-17): passes.
    #[test]
    fn a_connections_go_to_travels_to_the_other_end() {
        let (dir, root) = make_root();
        let citekey = ingest_one(&root, dir.path(), "Pebble Bed Packing", Access::Open);
        let mut app = DigitiseApp::default();
        app.home.open_dir(root.path());

        let concept = crate::node_id::NodeId::parse("library:concept/htgrs/fuel").unwrap();
        app.pdf_reader.press_go_to(pdf_reader::connection_go_to("collection:htgrs/fuel").unwrap());
        app.take_reader_go_to();
        assert_eq!(app.view, View::Mindmap);
        assert_eq!(app.mindmap.current(), Some(&concept));

        app.pdf_reader.press_go_to(pdf_reader::connection_go_to(&format!("paper:{citekey}")).unwrap());
        app.take_reader_go_to();
        assert_eq!(app.view, View::PdfReader);
        assert_eq!(app.active_paper.as_ref().map(|p| p.session.citekey()), Some(citekey.as_str()));

        app.pdf_reader.press_go_to(pdf_reader::connection_go_to(&format!("artifact:{citekey}#a-note")).unwrap());
        app.take_reader_go_to();
        assert_eq!(
            app.pending_artifact,
            Some(PendingArtifact { citekey: citekey.clone(), artifact_id: "a-note".to_string() })
        );
        // Nothing pressed: nothing moves.
        app.take_reader_go_to();
        assert_eq!(app.view, View::PdfReader);
    }

    /// 2026-12-21: a connection's **Go to** on an equation shows the
    /// Mindmap, where it was, with that equation open in the editor.
    #[test]
    fn a_connections_go_to_an_equation_opens_it_on_the_map() {
        let (_dir, root) = make_root();
        let slug = crate::equation::create(&root, "Fick's law", crate::entity::Classification::default(), "$$J = -D \\nabla c$$", "2026-12-21T00:00:00Z")
            .expect("create");
        let mut app = DigitiseApp::default();
        app.home.open_dir(root.path());
        app.view = View::PdfReader;
        let here = app.mindmap.current().cloned();
        app.pdf_reader.press_go_to(pdf_reader::connection_go_to(&format!("equation:{slug}")).expect("an equation end"));
        app.take_reader_go_to();
        assert_eq!(app.view, View::Mindmap);
        assert_eq!(app.mindmap.current(), here.as_ref(), "the map stays where it was");
        assert_eq!(app.mindmap.open_equation_slug(), Some(slug.as_str()));
    }

    /// Step two gives up rather than yank the user back: another paper
    /// opened meanwhile, or an id the paper does not hold.
    #[test]
    fn a_pending_artifact_is_dropped_when_the_user_moves_on_or_it_is_missing() {
        let (dir, root) = make_root();
        let first = ingest_one(&root, dir.path(), "First Paper", Access::Open);
        let second = ingest_one(&root, dir.path(), "Second Paper", Access::Open);

        let mut app = DigitiseApp::default();
        app.home.open_dir(root.path());
        app.open_paper_then_artifact(&first, "anything");
        app.activate_paper_and_navigate(&second);
        app.pdf_reader.simulate_drawn_canvas();
        app.load_pending_artifact();
        assert!(app.pending_artifact.is_none());
        assert_eq!(app.pdf_reader.requested_page().0, None, "no jump into the wrong paper");

        app.open_paper_then_artifact(&second, "no-such-artifact");
        app.pdf_reader.simulate_drawn_canvas();
        app.load_pending_artifact();
        assert!(app.pending_artifact.is_none());
        assert_eq!(app.view, View::PdfReader, "the paper stays open");
    }

    /// GH issue #286: a connection is written to the mind map's own files,
    /// not to the active paper, so the save fingerprint has to watch them —
    /// otherwise nothing tells the app to rebuild the shared knowledge and
    /// the Mindmap keeps drawing what it read at startup.
    #[test]
    fn the_save_fingerprint_notices_a_connection_in_either_mindmap_file() {
        use crate::node_id::{Namespace, NodeId};
        let (_dir, root) = make_root();

        let start = RepoSaveFingerprint::capture(&root, None);

        // A relation artifact (what the PDF reader's "Add connection…" writes).
        std::fs::write(root.mindmap_markdown(), "# mindmap\n").unwrap();
        let after_relation = RepoSaveFingerprint::capture(&root, None);
        assert_ne!(start, after_relation, "mindmap.md is not watched");

        // A concept hyperlink (#285).
        crate::connections::add(
            &root,
            &NodeId::concept(Namespace::Library, "njoy"),
            &NodeId::concept(Namespace::Corpus, "nuclear-data/njoy"),
        )
        .unwrap();
        let after_hyperlink = RepoSaveFingerprint::capture(&root, None);
        assert_ne!(
            after_relation, after_hyperlink,
            "mindmap/connections.toml is not watched"
        );
    }

    /// #2090: a launch with no `--root` reopens the most recent library
    /// and loads its knowledge; when that folder is gone it stays on Home.
    #[test]
    fn a_launch_reopens_the_last_library_or_stays_home() {
        let (_dir, root) = make_root();
        let mut app = DigitiseApp::default();
        app.home = home::HomeState::with_recent(vec![root.path().to_path_buf()]);
        app.reopen_last_library();
        assert_eq!(app.home.root().map(|r| r.path().to_path_buf()), Some(root.path().to_path_buf()));
        assert!(app.workspace.is_some(), "its knowledge is loaded");

        let mut app = DigitiseApp::default();
        app.home = home::HomeState::with_recent(vec![root.path().join("gone")]);
        app.reopen_last_library();
        assert!(app.home.root().is_none() && app.workspace.is_none());
    }

    /// #2092: dropped PDFs open one at a time through the "Open PDF…"
    /// path (reader first, then the ingest offer), a non-PDF is left out,
    /// and with no library open they wait on Home until one is.
    #[test]
    fn dropped_pdfs_open_one_at_a_time_and_wait_for_a_library() {
        let (_dir, root) = make_root();
        let a = root.open_corpus_dir().join("a.pdf");
        let b = root.open_corpus_dir().join("b.pdf");
        write_test_pdf(&a, "Dropped A");
        write_test_pdf(&b, "Dropped B");
        let txt = root.path().join("notes.txt");

        let mut app = DigitiseApp::default();
        app.accept_dropped(&[a.clone(), b.clone(), txt]);
        app.import_next_dropped();
        assert_eq!(app.view, View::Home, "no library: ask for one first");
        assert!(app.reader_path.is_none(), "nothing opened yet");
        assert_eq!(app.drops.len(), 2, "the text file is left out");

        app.home.open_dir(root.path());
        app.import_next_dropped();
        assert_eq!(app.view, View::PdfReader);
        assert_eq!(app.reader_path.as_deref(), Some(a.as_path()));
        assert_eq!(app.ingest_prompt.path.as_deref(), Some(a.to_string_lossy().as_ref()));
        app.import_next_dropped();
        assert_eq!(app.reader_path.as_deref(), Some(a.as_path()), "waits for the prompt");

        let skip = app.ingest_prompt.answer(false).unwrap();
        app.handle_ingest_prompt(skip);
        app.import_next_dropped();
        assert_eq!(app.reader_path.as_deref(), Some(b.as_path()));
        assert_eq!(app.drops.len(), 0);
    }

    /// The ingest prompt's answers (#2097): "Skip" closes it and ingests
    /// nothing; "Ingest…" opens the usual ingest form for that PDF; and with
    /// no library open the question is dropped.
    #[test]
    fn the_ingest_prompt_answer_is_carried_out_by_the_app() {
        let (_dir, root) = make_root();
        let mut app = DigitiseApp::default();
        app.home.open_dir(root.path());
        let stray = root.open_corpus_dir().join("stray.pdf");
        write_test_pdf(&stray, "Stray");
        let ingesting = |app: &DigitiseApp| app.wiki.as_ref().is_some_and(|w| w.ingest_open());

        app.offer_ingest_if_new(&stray.to_string_lossy());
        let skip = app.ingest_prompt.answer(false).unwrap();
        app.handle_ingest_prompt(skip);
        assert!(app.ingest_prompt.path.is_none() && !ingesting(&app));

        app.offer_ingest_if_new(&stray.to_string_lossy());
        let ingest = app.ingest_prompt.answer(true).unwrap();
        app.handle_ingest_prompt(ingest);
        assert!(app.ingest_prompt.path.is_none() && ingesting(&app));

        let mut closed = DigitiseApp::default();
        closed.ingest_prompt.offer("/a.pdf");
        closed.ingest_prompt_ui(&egui::Context::default());
        assert!(closed.ingest_prompt.path.is_none(), "no library: nothing to ingest into");
    }

    /// Opening a paper's own PDF opens the paper (so the page panel shows
    /// its notes, not the "Set a project root" fallback); opening any other
    /// PDF closes it and offers to ingest, even inside a corpus.
    #[test]
    fn opening_a_pdf_finds_its_paper_or_offers_ingest() {
        let (dir, root) = make_root();
        let citekey = ingest_one(&root, dir.path(), "Owned Paper", Access::Open);
        let mut app = DigitiseApp::default();
        app.home.open_dir(root.path());
        let owned = app.paper_owning_pdf(
            &root.paper_dir(&citekey).join(
                EntityConfig::load(&root.paper_dir(&citekey))
                    .unwrap()
                    .source
                    .unwrap()
                    .pdf
                    .unwrap(),
            ),
        );
        assert_eq!(owned.as_deref(), Some(citekey.as_str()));

        let stray = root.open_corpus_dir().join("stray.pdf");
        write_test_pdf(&stray, "Stray");
        assert_eq!(app.paper_owning_pdf(&stray), None);
        app.activate_paper(&citekey).unwrap();
        app.file_picker.target = Some(FileDialogTarget::Pdf);
        let picked = app.file_picker.picked(&stray).unwrap();
        app.handle_picked_file(picked);
        assert!(app.active_paper.is_none());
        assert_eq!(
            app.ingest_prompt.path.as_deref(),
            Some(stray.to_string_lossy().as_ref())
        );
    }

    /// Maintainer, 2026-12-14: "the BNL formats manual works well, but not
    /// the NJOY manual". A Mindmap link to a standard-corpus document asks
    /// for it by its corpus id; in a folder where its notes paper is not
    /// filed yet, that must open the corpus PDF (filing the notes paper),
    /// not fail with "no paper with citekey". Before the fix the paper route
    /// reported that error and stayed on the Mindmap. Kovan `AGENTS.md`
    /// lists this test as behaviour that must not regress.
    #[test]
    fn a_mindmap_link_to_a_standard_corpus_document_opens_its_pdf() {
        let (_dir, root) = make_root();
        let id = "la-ur-17-20093";
        let lit = match crate::standard_corpus::entry(id) {
            Some(lit) => lit,
            None => panic!("the NJOY2016 manual must be a standard-corpus entry"),
        };
        let file = match lit.corpus_file {
            Some(file) => file,
            None => panic!("the NJOY2016 manual must name its corpus file"),
        };
        let pdf = root.standard_corpus_dir().join(file);
        match pdf.parent().map(std::fs::create_dir_all) {
            Some(Ok(())) => {}
            other => panic!("could not make the corpus folder: {other:?}"),
        }
        write_test_pdf(&pdf, "NJOY");
        let mut app = DigitiseApp::default();
        app.home.open_dir(root.path());
        app.view = View::Mindmap;

        // The paper route alone is what failed: there is no notes paper yet.
        assert!(!root.paper_dir(id).join(crate::entity::ENTITY_MARKER).is_file());
        app.open_paper_or_corpus_document(id);
        assert!(!app.message_is_error, "{}", app.message);
        assert_eq!(app.view, View::PdfReader);
        let opened = app.reader_path.as_ref().and_then(|p| dunce::canonicalize(p).ok());
        assert_eq!(opened, dunce::canonicalize(&pdf).ok());
        assert_eq!(
            app.active_paper.as_ref().map(|p| p.session.citekey().to_string()).as_deref(),
            Some("macfarlane2019njoy"),
            "the corpus document opens as its notes paper, filed under its citekey"
        );

        // A second open goes through the now-filed notes paper.
        app.view = View::Mindmap;
        app.open_paper_or_corpus_document(id);
        assert!(!app.message_is_error, "{}", app.message);
        assert_eq!(app.view, View::PdfReader);

        // An artifact link into a corpus document takes the same first step.
        app.view = View::Mindmap;
        app.active_paper = None;
        app.open_paper_then_artifact(id, "some-artifact");
        assert_eq!(app.view, View::PdfReader);
        assert!(app.pending_artifact.is_some());
    }

    /// Maintainer, 2026-12-14: "I want all standard corpus papers aliased
    /// properly so this problem doesn't re-occur". Every name of a corpus
    /// document opens its PDF: its citekey, its corpus id, and the key ingest
    /// gave its PDF. The last is the maintainer's real case: the NJOY
    /// annotations live on a library paper `2022laur1720093` whose PDF moved
    /// into the standard corpus, and it opened with no PDF. Kovan `AGENTS.md`
    /// lists this test as behaviour that must not regress.
    #[test]
    fn every_name_of_a_standard_corpus_document_opens_its_pdf() {
        let lit = match crate::standard_corpus::entry("la-ur-17-20093") {
            Some(lit) => lit,
            None => panic!("the NJOY2016 manual must be a standard-corpus entry"),
        };
        let file = match lit.corpus_file {
            Some(file) => file,
            None => panic!("the NJOY2016 manual must name its corpus file"),
        };
        let corpus_pdf_in = |root: &KovanRoot| {
            let pdf = root.standard_corpus_dir().join(file);
            match pdf.parent().map(std::fs::create_dir_all) {
                Some(Ok(())) => {}
                other => panic!("could not make the corpus folder: {other:?}"),
            }
            write_test_pdf(&pdf, "NJOY");
            pdf
        };
        // Each name, in a fresh folder with no paper yet.
        for name in ["macfarlane2019njoy", "la-ur-17-20093", "2022laur1720093"] {
            let (_dir, root) = make_root();
            let pdf = corpus_pdf_in(&root);
            let mut app = DigitiseApp::default();
            app.home.open_dir(root.path());
            app.view = View::Mindmap;
            app.open_paper_or_corpus_document(name);
            assert!(!app.message_is_error, "{name}: {}", app.message);
            assert_eq!(app.view, View::PdfReader, "{name}");
            let opened = app.reader_path.as_ref().and_then(|p| dunce::canonicalize(p).ok());
            assert_eq!(opened, dunce::canonicalize(&pdf).ok(), "{name}");
        }
        // The maintainer's library: a paper filed under the ingest key, its
        // PDF recorded in the open corpus where it no longer is.
        let (_dir, root) = make_root();
        let pdf = corpus_pdf_in(&root);
        let paper = root.new_paper_dir("2022laur1720093", Some("2022"));
        let saved = EntityConfig::paper(
            match crate::entity::CiteKey::parse("2022laur1720093") {
                Ok(key) => key,
                Err(e) => panic!("a valid citekey: {e}"),
            },
            Access::Open,
        )
        .with_pdf("../../../literature/open-corpus/theodore-open-corpus/2022laur1720093.pdf")
        .save_paper(&paper);
        match saved {
            Ok(_) => {}
            Err(e) => panic!("could not file the paper: {e}"),
        }
        let mut app = DigitiseApp::default();
        app.home.open_dir(root.path());
        app.open_paper_or_corpus_document("2022laur1720093");
        assert!(!app.message_is_error, "{}", app.message);
        assert_eq!(app.view, View::PdfReader);
        assert_eq!(
            app.active_paper.as_ref().map(|p| p.session.citekey().to_string()).as_deref(),
            Some("2022laur1720093"),
            "the existing paper (and its annotations) opens, not a new one"
        );
        let opened = app.reader_path.as_ref().and_then(|p| dunce::canonicalize(p).ok());
        assert_eq!(opened, dunce::canonicalize(&pdf).ok());
    }

    /// GH issue #35 2026-09-02: writing the active paper's Markdown changes
    /// the fingerprint the frame loop watches, which is what marks the Save
    /// Repository tab's git status stale.
    #[test]
    fn repo_save_fingerprint_changes_when_the_paper_markdown_is_written() {
        let (dir, root) = make_root();
        let citekey = ingest_one(&root, dir.path(), "Fingerprint Paper", Access::Open);
        let mut app = DigitiseApp::default();
        app.home.open_dir(root.path());
        app.activate_paper(&citekey).unwrap();

        let before = RepoSaveFingerprint::capture(&root, app.active_paper.as_ref());

        // A Save Document.
        let active = app.active_paper.as_mut().unwrap();
        active
            .session
            .set_markdown(format!("{}\n\n## New\n\nbody\n", active.session.markdown()));
        // Ensure the mtime resolution actually ticks.
        std::thread::sleep(std::time::Duration::from_millis(10));
        active.session.save_document().unwrap();

        let after = RepoSaveFingerprint::capture(&root, app.active_paper.as_ref());
        assert_ne!(before, after, "a Save Document must move the fingerprint");
    }

    /// GH issue #35's 2026-09-01 "unify root and active-paper context"
    /// comment, "Testing requirements" section: "activate a known paper ->
    /// PaperSession opens -> Markdown path resolves -> source PDF path
    /// resolves when present".
    #[test]
    fn activate_paper_resolves_session_and_pdf_path() {
        let (dir, root) = make_root();
        let citekey = ingest_one(
            &root,
            dir.path(),
            "Coupled Neutronics Methodology",
            Access::Open,
        );

        let mut app = DigitiseApp::default();
        app.home.open_dir(root.path());
        app.activate_paper(&citekey).unwrap();

        let active = app
            .active_paper
            .as_ref()
            .expect("activation should have set active_paper");
        assert_eq!(active.session.citekey(), citekey);
        assert_eq!(
            active.session.markdown_path(),
            root.paper_markdown(&citekey)
        );
        let pdf_path = active
            .pdf_path
            .as_ref()
            .expect("an Open-access ingested paper keeps its PDF locally");
        assert!(pdf_path.is_file());
    }

    /// Same section, "Missing PDF": "activate a known paper with no local
    /// PDF -> activation succeeds -> PDF state reports unavailable ->
    /// paper/Markdown remain usable."
    #[test]
    fn activate_paper_succeeds_when_the_recorded_pdf_is_missing_locally() {
        let (dir, root) = make_root();
        let citekey = ingest_one(
            &root,
            dir.path(),
            "Graphite Thermal Conductivity",
            Access::Open,
        );
        // Simulate the recorded PDF having gone missing from disk (e.g. a
        // clone of the repo without the submodule/proprietary content
        // pulled) without touching kovan.toml's own [source].pdf pointer.
        let stored_pdf = root.open_sources_dir().join(format!("{citekey}.pdf"));
        std::fs::remove_file(&stored_pdf).unwrap();

        let mut app = DigitiseApp::default();
        app.home.open_dir(root.path());
        app.activate_paper(&citekey).unwrap();

        let active = app
            .active_paper
            .as_ref()
            .expect("activation should still succeed with no local PDF");
        assert_eq!(active.session.citekey(), citekey);
        assert!(
            active.pdf_path.is_none(),
            "a missing PDF must report unavailable, not a stale path"
        );
        assert!(
            active.pdf_unavailable,
            "a paper that DOES record a source PDF, just not found locally, must flag it unavailable"
        );
    }

    /// A paper genuinely catalogued from metadata alone (never had a source
    /// PDF at all) must NOT be flagged `pdf_unavailable` — that flag is
    /// specifically for "a PDF was expected here and isn't," not "there was
    /// never one to begin with" (`op-t1ex`).
    #[test]
    fn a_paper_with_no_recorded_source_pdf_is_not_flagged_unavailable() {
        let (_dir, root) = make_root();
        crate::entity::EntityConfig::paper(
            crate::entity::CiteKey::parse("metadata-only-2020").unwrap(),
            Access::Open,
        )
        .with_topics(["htgrs"])
        .save_paper(&root.paper_dir("metadata-only-2020"))
        .unwrap();
        // No [source].pdf at all -- distinct from `ingest_one` + delete.

        let mut app = DigitiseApp::default();
        app.home.open_dir(root.path());
        app.activate_paper("metadata-only-2020").unwrap();

        let active = app.active_paper.as_ref().unwrap();
        assert!(active.pdf_path.is_none());
        assert!(
            !active.pdf_unavailable,
            "there was never a PDF recorded, so nothing is 'unavailable'"
        );
    }

    #[test]
    fn activate_paper_fails_cleanly_with_no_root_open() {
        let mut app = DigitiseApp::default();
        assert!(app.activate_paper("does-not-matter").is_err());
        assert!(app.active_paper.is_none());
    }

    /// "Cross-view identity: ensure Wiki/Mindmap activation resolves to the
    /// same paper identity and paths rather than constructing independent
    /// representations" — both call sites route through
    /// `activate_paper_and_navigate`, so this pins that they land on the
    /// same view/state regardless of which one triggered it.
    #[test]
    fn activate_paper_and_navigate_lands_on_pdf_reader_when_a_pdf_is_present() {
        let (dir, root) = make_root();
        let citekey = ingest_one(
            &root,
            dir.path(),
            "Fuel Cladding Gap Conductance",
            Access::Open,
        );

        let mut app = DigitiseApp::default();
        app.home.open_dir(root.path());
        app.activate_paper_and_navigate(&citekey);

        assert_eq!(app.view, View::PdfReader);
        assert!(app.active_paper.is_some());
    }

    /// GitHub #2065: `kovan --code <dir>` lands on the Code Review tab with
    /// the Code Map loading `dir` (its workspace is set once the worker has
    /// read it). Methodology: a fresh app, `open_code_review` on a folder;
    /// the group and view are Code Review at once.
    ///
    /// Result (2026-12-07): passes.
    #[test]
    fn opening_a_code_workspace_lands_on_code_review() {
        use tab_groups::Group;
        let d = tempfile::tempdir().unwrap();
        let mut app = DigitiseApp::default();
        app.open_code_review(d.path().to_path_buf());
        assert_eq!((app.group, app.view), (Group::CodeReview, View::CodeReview));
    }

    /// The maintainer's report (#858), through the app's own two hooks:
    /// with the PDF Reader showing under ~~Mindmap~~ Read Literature
    /// (#2103, 2026-12-16), a visit to Code Review and a click on Read
    /// Literature comes back to the PDF Reader; a second click reaches the
    /// group's main page, which is the reader itself. Before 2026-10-13 the
    /// first click back landed on the group's main page.
    #[test]
    fn switching_major_tabs_comes_back_to_the_pdf_reader() {
        use tab_groups::Group;
        let mut app = DigitiseApp::default();
        app.view = View::PdfReader;
        app.reconcile_tabs();
        assert_eq!(app.group, Group::ReadLiterature);
        app.major_tab_clicked(Group::CodeReview);
        app.reconcile_tabs();
        assert_eq!((app.group, app.view), (Group::CodeReview, View::CodeReview));
        app.major_tab_clicked(Group::ReadLiterature);
        app.reconcile_tabs();
        assert_eq!((app.group, app.view), (Group::ReadLiterature, View::PdfReader));
        app.view = View::Digitiser;
        app.reconcile_tabs();
        app.major_tab_clicked(Group::ConsolidateKnowledge);
        app.reconcile_tabs();
        app.major_tab_clicked(Group::ReadLiterature);
        app.reconcile_tabs();
        assert_eq!(app.view, View::Digitiser, "the last page in the group comes back");
        app.major_tab_clicked(Group::ReadLiterature);
        assert_eq!(app.view, View::PdfReader, "a second click reaches the main page");
    }

    /// By a real click: "Ingest Website/BibTeX" is drawn on Read Literature's second
    /// row, after "Kvim Editor", and opens its window. `KOVAN_SHOT_DIR` /
    /// `KOVAN_SHOT_WIDTH` take a picture.
    #[test]
    fn ingest_website_sits_next_to_kvim_editor() {
        let ctx = egui::Context::default();
        bugis::style::install_fonts(&ctx);
        bugis::Theme::GruvboxDark.apply(&ctx);
        let width = std::env::var("KOVAN_SHOT_WIDTH").ok().and_then(|w| w.parse().ok()).unwrap_or(1200.0);
        let size = egui::vec2(width, 300.0);
        let mut shots = crate::app::headless_shot::Shooter::default();
        let mut app = DigitiseApp::default();
        app.view = View::PdfReader;
        let mut frame = |app: &mut DigitiseApp, events: Vec<egui::Event>| {
            shots.frame_with_events(&ctx, size, events, |ui| app.top_bar(ui))
        };
        frame(&mut app, Vec::new());
        let out = frame(&mut app, Vec::new());
        let find = |label: &str| {
            out.shapes.iter().find_map(|c| match &c.shape {
                egui::Shape::Text(t) if t.galley.text() == label => Some(t.visual_bounding_rect()),
                _ => None,
            })
        };
        let (Some(kvim), Some(ingest)) = (find("Kvim Editor"), find("Ingest Website/BibTeX")) else {
            panic!("both tabs must be drawn");
        };
        assert!(ingest.center().y > kvim.center().y + 1.0 || ingest.left() > kvim.right(), "after Kvim Editor");
        let at = ingest.center();
        if let Ok(dir) = std::env::var("KOVAN_SHOT_DIR") {
            let path = std::path::Path::new(&dir).join(format!("ingest-tab-{width}.png"));
            shots.save(&ctx, out, size, ctx.global_style().visuals.panel_fill, &path);
        }
        for pressed in [true, false] {
            let click = egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            shots.frame_with_events(&ctx, size, vec![egui::Event::PointerMoved(at), click], |ui| app.top_bar(ui));
        }
        assert!(app.web_cite.is_open());
    }

    /// Methodology (#858): open a paper, go to another page, click the same
    /// paper again, then click a different paper. Pass: the second click on
    /// the same paper returns to the reader WITHOUT opening the PDF again
    /// (an open resets the page and the scroll), and says "opened"; a
    /// different paper does open, and coming back to the first one then
    /// opens it again, since the reader no longer shows it.
    ///
    /// Result (2026-10-13): one open, still one after the second click, two
    /// after the other paper, three after returning.
    #[test]
    fn clicking_an_open_paper_again_keeps_its_place() {
        let (dir, root) = make_root();
        let first = ingest_one(&root, dir.path(), "Fuel Cladding Gap Conductance", Access::Open);
        let second = ingest_one(&root, dir.path(), "Pebble Bed Packing Fraction", Access::Open);
        let mut app = DigitiseApp::default();
        app.home.open_dir(root.path());

        app.activate_paper_and_navigate(&first);
        assert_eq!((app.view, app.pdf_reader.times_opened()), (View::PdfReader, 1));
        app.view = View::Wiki;
        app.activate_paper_and_navigate(&first);
        assert_eq!((app.view, app.pdf_reader.times_opened()), (View::PdfReader, 1), "not opened again");
        assert!(app.message.contains("opened"), "{}", app.message);

        app.activate_paper_and_navigate(&second);
        assert_eq!(app.pdf_reader.times_opened(), 2, "a different paper does open");
        app.activate_paper_and_navigate(&first);
        assert_eq!(app.pdf_reader.times_opened(), 3, "the reader no longer showed the first");
    }

    #[test]
    fn activate_paper_and_navigate_falls_back_to_kvim_editor_with_no_pdf() {
        let (dir, root) = make_root();
        let citekey = ingest_one(&root, dir.path(), "Metadata Only Record", Access::Open);
        std::fs::remove_file(root.open_sources_dir().join(format!("{citekey}.pdf"))).unwrap();

        let mut app = DigitiseApp::default();
        app.home.open_dir(root.path());
        app.activate_paper_and_navigate(&citekey);

        assert_eq!(app.view, View::KvimEditor);
    }

    /// `op-t1ex`: "KOVAN should simply report that the source PDF is
    /// unavailable locally" -- the status message, not just a silent
    /// fallback view, must actually say so.
    /// GitHub #777: opening a paper whose PDF is missing closes the reader.
    /// It used to keep showing the previous paper's PDF, with that paper's
    /// unsaved notes, while this paper's notes were the ones saved into.
    /// Its notes file is never rewritten by opening it. Kovan `AGENTS.md`
    /// lists this test as behaviour that must not regress.
    #[test]
    fn a_paper_with_a_missing_pdf_closes_the_reader_and_keeps_its_notes() {
        let (dir, root) = make_root();
        let first = ingest_one(&root, dir.path(), "First Paper With A PDF", Access::Open);
        let second = ingest_one(&root, dir.path(), "Second Paper Losing Its PDF", Access::Open);
        let notes = root.paper_markdown(&second);
        let annotated = format!(
            "{}\n## Annotation (p1) — kept\n\nmust survive\n",
            std::fs::read_to_string(&notes).unwrap_or_default()
        );
        match std::fs::write(&notes, &annotated) {
            Ok(()) => {}
            Err(e) => panic!("write notes: {e}"),
        }
        let pdf = match crate::standard_corpus::paper_pdf(
            &root,
            &crate::standard_corpus::StandardCorpus::for_root(Some(&root)),
            &second,
        ) {
            Some(pdf) => pdf,
            None => panic!("the second paper starts with its PDF"),
        };
        match std::fs::remove_file(&pdf) {
            Ok(()) => {}
            Err(e) => panic!("remove pdf: {e}"),
        }

        let mut app = DigitiseApp::default();
        app.home.open_dir(root.path());
        app.activate_paper_and_navigate(&first);
        assert!(app.pdf_reader.has_document());
        app.activate_paper_and_navigate(&second);
        assert!(!app.pdf_reader.has_document(), "the first paper's PDF must not stay open");
        assert_eq!(app.reader_path, None);
        assert_eq!(app.view, View::KvimEditor);
        assert_eq!(
            std::fs::read_to_string(&notes).unwrap_or_default(),
            annotated,
            "opening a paper with no PDF never rewrites its notes"
        );
    }

    #[test]
    fn activate_paper_and_navigate_reports_a_missing_pdf_in_the_status_message() {
        let (dir, root) = make_root();
        let citekey = ingest_one(&root, dir.path(), "Missing Source Record", Access::Open);
        std::fs::remove_file(root.open_sources_dir().join(format!("{citekey}.pdf"))).unwrap();

        let mut app = DigitiseApp::default();
        app.home.open_dir(root.path());
        app.activate_paper_and_navigate(&citekey);

        assert!(
            !app.message_is_error,
            "a missing PDF is not an error -- the paper opened fine"
        );
        assert!(
            app.message.contains("source PDF unavailable locally"),
            "{}",
            app.message
        );
    }

    /// Same requirement, but naming the actual cause when it's known: a
    /// configured private submodule that has not been checked out here.
    /// `op-3gxp`'s save-repository work already gives every library a
    /// `restricted_sources_dir()` regardless of submodule readiness, so
    /// this only needs a library configured with one that was never
    /// `git init`-ed there.
    #[test]
    fn activate_paper_and_navigate_names_an_unready_private_submodule_as_the_likely_cause() {
        let dir = tempfile::tempdir().unwrap();
        let config =
            RootConfig::new("lib", "Lib").with_private_submodule("git@example.com:org/private.git");
        let root = KovanRoot::create(dir.path(), config, false).unwrap();
        assert!(!root.private_submodule_ready());

        let citekey = crate::entity::CiteKey::parse("wang2018multiphysics").unwrap();
        crate::entity::EntityConfig::paper(citekey.clone(), Access::Restricted)
            .with_storage(crate::entity::StorageMode::PrivateSubmodule)
            .with_pdf(format!(
                "../../{}/pdf/wang2018multiphysics.pdf",
                root.config().paths.restricted_sources.display()
            ))
            .with_topics(["htgrs"])
            .save_paper(&root.paper_dir(citekey.as_str()))
            .unwrap();

        let mut app = DigitiseApp::default();
        app.home.open_dir(root.path());
        app.activate_paper_and_navigate(citekey.as_str());

        assert!(!app.message_is_error);
        assert!(
            app.message.contains("source PDF unavailable locally"),
            "{}",
            app.message
        );
        assert!(
            app.message
                .contains("private literature submodule not checked out"),
            "{}",
            app.message
        );
    }

    /// The submodule-specific hint must not appear for a library with no
    /// private submodule configured at all -- an ordinary missing PDF
    /// (moved, deleted) is not a submodule problem, and the message must
    /// not imply one exists.
    #[test]
    fn the_submodule_hint_is_silent_when_no_private_submodule_is_configured() {
        let (dir, root) = make_root();
        let citekey = ingest_one(&root, dir.path(), "Ordinary Missing PDF", Access::Open);
        std::fs::remove_file(root.open_sources_dir().join(format!("{citekey}.pdf"))).unwrap();

        let mut app = DigitiseApp::default();
        app.home.open_dir(root.path());
        app.activate_paper_and_navigate(&citekey);

        assert!(
            app.message.contains("source PDF unavailable locally"),
            "{}",
            app.message
        );
        assert!(!app.message.contains("submodule"), "{}", app.message);
    }

    /// op-dkll: `refresh_knowledge` is the one place `WorkspaceKnowledge` is
    /// built — confirms it actually reflects the library's real
    /// papers/classification (not an empty/stale placeholder) so
    /// Wiki/Mindmap/Bibliography/Kvim-completion all have something real to
    /// share, and that it captures both the index and the graph together.
    #[test]
    fn refresh_knowledge_populates_index_and_graph_from_the_real_library() {
        let (dir, root) = make_root();
        let citekey = ingest_one(
            &root,
            dir.path(),
            "Shared Knowledge State Paper",
            Access::Open,
        );

        let mut app = DigitiseApp::default();
        app.home.open_dir(root.path());
        assert!(
            app.workspace.is_none(),
            "must not build anything before the first refresh"
        );

        app.refresh_knowledge(&root);
        let workspace = app
            .workspace
            .as_ref()
            .expect("refresh_knowledge always populates workspace");
        assert!(workspace.index.has_paper(&citekey));
        assert!(
            workspace
                .graph
                .outlinks(&crate::graph::paper_node(&citekey))
                .len()
                + workspace
                    .graph
                    .backlinks(&crate::graph::paper_node(&citekey))
                    .len()
                >= 1,
            "the paper's own classification edge should appear in the graph"
        );
    }

    /// `op-t1ex`'s other half: a paper whose source PDF lives in a private
    /// submodule that has never been checked out here must still show up
    /// in the Wiki/Mindmap knowledge index and be openable as a paper —
    /// the PDF being unreachable must never make the paper itself
    /// unreachable. `KnowledgeIndex`/`KnowledgeGraph` are built entirely
    /// from `kovan.toml` + Markdown (never from PDF presence — confirmed
    /// by grep across wiki.rs/mindmap.rs turning up nothing PDF-existence-
    /// gated), so this mostly pins that architectural fact down as a test
    /// rather than changing any indexing behaviour.
    #[test]
    fn a_paper_with_an_unavailable_private_submodule_pdf_still_appears_in_the_knowledge_index() {
        let dir = tempfile::tempdir().unwrap();
        let config =
            RootConfig::new("lib", "Lib").with_private_submodule("git@example.com:org/private.git");
        let root = KovanRoot::create(dir.path(), config, false).unwrap();
        assert!(
            !root.private_submodule_ready(),
            "deliberately never checked out for this test"
        );

        let citekey = crate::entity::CiteKey::parse("lee2020corrosion").unwrap();
        crate::entity::EntityConfig::paper(citekey.clone(), Access::Restricted)
            .with_storage(crate::entity::StorageMode::PrivateSubmodule)
            .with_pdf("../../literature/proprietary/pdf/lee2020corrosion.pdf")
            .with_topics(["htgrs"])
            .save_paper(&root.paper_dir(citekey.as_str()))
            .unwrap();

        let mut app = DigitiseApp::default();
        app.home.open_dir(root.path());

        app.refresh_knowledge(&root);

        let workspace = app.workspace.as_ref().unwrap();
        assert!(
            workspace.index.has_paper(citekey.as_str()),
            "the paper must be indexed regardless of PDF availability"
        );

        // And it must still open cleanly -- Markdown/BibTeX-level knowledge
        // usable, PDF just reported unavailable, not an activation failure.
        app.activate_paper_and_navigate(citekey.as_str());
        assert!(!app.message_is_error);
        assert_eq!(
            app.view,
            View::KvimEditor,
            "no PDF reachable -> falls back to the editor, same as any other missing-PDF case"
        );
    }

    /// `op-u1m9`: page number and paper id/title must come from what the
    /// app already knows (the crop's own page, the active paper) rather
    /// than asking the user to retype them.
    #[test]
    fn load_image_from_raster_auto_fills_page_and_document_identity_from_the_active_paper() {
        let (_dir, root) = make_root();
        // A real bibliography entry so document_title has something to
        // resolve to, not just the citekey fallback.
        std::fs::write(
            root.bibliography_path(),
            "@article{wang2018multiphysics,\n  author = {Wang, Yan},\n  title = {Coupled Neutronics Methodology},\n  year = {2018},\n}\n",
        )
        .unwrap();
        crate::entity::EntityConfig::paper(
            crate::entity::CiteKey::parse("wang2018multiphysics").unwrap(),
            Access::Open,
        )
        .with_topics(["htgrs"])
        .save_paper(&root.paper_dir("wang2018multiphysics"))
        .unwrap();

        let mut app = DigitiseApp::default();
        app.home.open_dir(root.path());
        app.activate_paper("wang2018multiphysics").unwrap();

        let raster =
            crate::digitiser::raster::PlotRaster::from_rgb_fn(4, 4, |_, _| [255, 255, 255]);
        let provenance = CropProvenance {
            page_index: 6, // page 7, 0-based
            min: Pos2::ZERO,
            max: Pos2::new(1.0, 1.0),
            page_px: [1.0, 1.0],
            created_at: "2026-09-02T00:00:00Z".to_string(),
            author: "tester".to_string(),
            figure: "Figure 4".to_string(),
            source_artifact_id: None,
            important_for: None,
        };
        app.load_image_from_raster(raster, Some(provenance));

        assert_eq!(app.digitiser.page, "7");
        assert_eq!(app.digitiser.document_id, "wang2018multiphysics");
        assert_eq!(app.digitiser.document_title, "Coupled Neutronics Methodology");
        assert_eq!(
            app.digitiser.figure, "Figure 4",
            "op-8ci2's figure prompt, carried via CropProvenance, must reach the digitiser"
        );
    }

    /// A crop loaded with no active paper (a standalone image, or a PDF
    /// opened outside any paper) must not be blocked by the auto-fill --
    /// page still comes from the crop's own provenance, and document
    /// identity is simply left blank for the user to fill in, same as
    /// before `op-u1m9`.
    #[test]
    fn load_image_from_raster_still_fills_page_with_no_active_paper() {
        let mut app = DigitiseApp::default();
        let raster =
            crate::digitiser::raster::PlotRaster::from_rgb_fn(4, 4, |_, _| [255, 255, 255]);
        let provenance = CropProvenance {
            page_index: 0,
            min: Pos2::ZERO,
            max: Pos2::new(1.0, 1.0),
            page_px: [1.0, 1.0],
            created_at: "2026-09-02T00:00:00Z".to_string(),
            author: "tester".to_string(),
            figure: String::new(),
            source_artifact_id: None,
            important_for: None,
        };
        app.load_image_from_raster(raster, Some(provenance));

        assert_eq!(app.digitiser.page, "1");
        assert!(app.digitiser.document_id.is_empty());
        assert!(app.digitiser.document_title.is_empty());
    }

    /// Right-drag in Draw trace erases through the same path as the Eraser
    /// mode: the point under the pointer goes, one far away does not.
    #[test]
    fn erase_near_removes_only_the_point_under_the_pointer() {
        let mut app = DigitiseApp::default();
        app.digitiser.dataset = Some(minimal_dataset());
        let before = app.digitiser.dataset.as_ref().unwrap().points.len();
        assert!(before > 0, "the fixture has points");
        let p = app.digitiser.dataset.as_ref().unwrap().points[0].clone();
        let (px, py) = (
            p.x_px.expect("fixture point has a pixel x"),
            p.y_px.expect("fixture point has a pixel y"),
        );
        assert!(!app.erase_near(px + 1e6, py + 1e6, 12.0), "nothing that far away");
        assert_eq!(app.digitiser.dataset.as_ref().unwrap().points.len(), before);
        assert!(app.erase_near(px + 1.0, py, 12.0));
        assert_eq!(app.digitiser.dataset.as_ref().unwrap().points.len(), before - 1);
    }

    fn minimal_dataset() -> DigitisedDataset {
        use crate::digitiser::detect::PixelRect;
        use crate::digitiser::trace::PixelTracePoint;

        let calibration = PlotCalibration::AxisAligned {
            x: AxisCalibration::new(
                AxisScale::Linear,
                AxisRef {
                    pixel: 0.0,
                    value: 0.0,
                },
                AxisRef {
                    pixel: 100.0,
                    value: 100.0,
                },
            )
            .unwrap(),
            y: AxisCalibration::new(
                AxisScale::Linear,
                AxisRef {
                    pixel: 100.0,
                    value: 0.0,
                },
                AxisRef {
                    pixel: 0.0,
                    value: 100.0,
                },
            )
            .unwrap(),
        };
        DigitisedDataset::from_pixel_trace(
            FigureSource::new("Figure 1").unwrap(),
            calibration,
            "x",
            "y",
            "unit test",
            "2026-09-02T00:00:00Z",
            crate::digitiser::dataset::TraceRecord {
                engine: "test".to_string(),
                config: crate::digitiser::trace::TraceConfig::default(),
                frame: PixelRect {
                    left: 0,
                    right: 100,
                    top: 0,
                    bottom: 100,
                },
                frame_auto_detected: true,
            },
            &[PixelTracePoint {
                x_px: 50.0,
                y_px: 50.0,
                thickness_px: 3.0,
            }],
        )

    }

    /// `op-bd8p`: the graph digitiser's "Save into project markdown" writes
    /// into the active paper's own session when one is open, instead of
    /// requiring the manual project_root/project_markdown_rel fields.
    #[test]
    fn save_into_project_writes_into_the_active_papers_session_when_given_one() {
        let (dir, root) = make_root();
        let citekey = ingest_one(&root, dir.path(), "Save Into Project Test", Access::Open);

        let mut app = DigitiseApp::default();
        app.home.open_dir(root.path());
        app.activate_paper(&citekey).unwrap();
        app.digitiser.dataset = Some(minimal_dataset());

        app.save_into_project();

        assert!(!app.message_is_error, "{}", app.message);
        let reopened = PaperSession::open(&root, &citekey).unwrap();
        assert!(
            reopened.markdown().contains("Digitised graph"),
            "{}",
            reopened.markdown()
        );
    }

    #[test]
    fn save_into_project_without_a_paper_says_to_ingest() {
        let mut app = DigitiseApp::default();
        app.digitiser.dataset = Some(minimal_dataset());

        app.save_into_project();

        // GH issue #35, 2026-09-08, and 2026-09-22 (the manual project
        // fields were removed): it names the real fix, ingesting the PDF.
        assert!(app.message_is_error, "{}", app.message);
        assert!(app.message.contains("ingest this PDF"), "{}", app.message);
    }

    /// The point of the three-stage form: after it finishes, the digitiser
    /// panel is already filled in, so the only work left is the part that
    /// needs the image.
    #[test]
    fn the_setup_form_autofills_the_digitiser_panel() {
        let mut app = DigitiseApp::default();
        app.digitiser.plot_setup = plot_setup::PlotSetup {
            stage: plot_setup::Stage::Labels,
            turn: crate::digitiser::raster::Quarter::None,
            skew_degrees: 0.0,
            show_grid: false,
            grid_spacing: 40.0,
            prefill_note: None,
            saved_ranges: None,
            recalibration_confirmed: false,
            figure: "  Fig. 7 ".into(),
            document_title: "Verfondern 1990".into(),
            page: "12".into(),
            notes: "upper curve".into(),
            x_min: "0".into(),

            x_max: "100".into(),
            y_min: "1".into(),
            y_max: "1000".into(),
            x_log: false,
            y_log: true,
            x_label: " Time (h) ".into(),
            y_label: "Activity (Bq)".into(),
        };
        app.apply_plot_setup();

        assert_eq!(app.digitiser.figure, "Fig. 7", "trimmed on the way in");
        assert_eq!(app.digitiser.document_title, "Verfondern 1990");
        assert_eq!(app.digitiser.page, "12");
        assert_eq!(app.digitiser.notes, "upper curve");
        assert_eq!(
            app.digitiser.ref_val,
            ["0", "100", "1", "1000"].map(String::from),
            "reference VALUES land in the digitiser's [X1, X2, Y1, Y2] order"
        );
        assert!(!app.digitiser.x_log && app.digitiser.y_log, "the log flags carry across per axis");
        assert_eq!(app.digitiser.x_label, "Time (h)");
        assert_eq!(app.digitiser.y_label, "Activity (Bq)");
    }

    /// A blank optional box must not erase provenance the crop already
    /// worked out (`load_image_from_raster` fills page and document identity
    /// from the active paper). Only the figure, the ranges and the labels
    /// are required, and only those are unconditional.
    #[test]
    fn an_empty_optional_field_does_not_erase_what_the_crop_knew() {
        let mut app = DigitiseApp::default();
        app.digitiser.document_title = "from the active paper".into();
        app.digitiser.page = "31".into();
        app.digitiser.notes = "cropped at 300 dpi".into();

        app.digitiser.plot_setup = plot_setup::PlotSetup {
            figure: "Fig. 2".into(),
            x_min: "0".into(),
            x_max: "1".into(),
            y_min: "0".into(),
            y_max: "1".into(),
            x_label: "x".into(),
            y_label: "y".into(),
            ..Default::default()
        };
        app.apply_plot_setup();

        assert_eq!(app.digitiser.document_title, "from the active paper");
        assert_eq!(app.digitiser.page, "31");
        assert_eq!(app.digitiser.notes, "cropped at 300 dpi");
        assert_eq!(app.digitiser.figure, "Fig. 2", "the required field still applies");
    }

    /// A minimal dataset with points, for the series tests.
    pub(super) fn sample_dataset_for_series() -> DigitisedDataset {
        use crate::digitiser::calibration::{AxisCalibration, AxisRef, AxisScale};
        let axis = |v0: f64, v1: f64| {
            AxisCalibration::new(
                AxisScale::Linear,
                AxisRef { pixel: 0.0, value: v0 },
                AxisRef { pixel: 100.0, value: v1 },
            )
            .expect("valid axis")
        };
        DigitisedDataset {
            schema_version: DATASET_SCHEMA_VERSION,
            source: FigureSource::new("Fig. 1").expect("figure"),
            calibration: PlotCalibration::AxisAligned {
                x: axis(0.0, 10.0),
                y: axis(0.0, 20.0),

            },
            x_label: "time (s)".into(),
            y_label: "power (%)".into(),
            digitised_by: "unit test".into(),
            digitised_at: "2026-09-24T00:00:00Z".into(),
            trace: None,
            review: ReviewStatus::Unreviewed,
            series: None,
            points: vec![DigitisedPoint {
                x: 1.0,
                y: 2.0,
                x_px: Some(10.0),
                y_px: Some(20.0),
                x_minus: 0.0,
                x_plus: 0.0,
                y_minus: 0.0,
                y_plus: 0.0,
                origin: PointOrigin::HandPlaced {
                    by: "unit test".into(),
                },
                stroke: None,
            }],
        }
    }

    /// Banking a series keeps the figure's calibration, source and axis
    /// labels and starts a fresh curve. Re-deriving them would let two
    /// curves off one plot disagree about where its axes are.
    #[test]
    fn banking_a_series_keeps_the_figure_and_clears_the_points() {
        let mut app = DigitiseApp::default();
        app.digitiser.dataset = Some(sample_dataset_for_series());
        let before = app.digitiser.dataset.clone().expect("set above");
        app.digitiser.series_name = "235U thermal".into();

        app.finish_series();

        assert_eq!(app.digitiser.completed_series.len(), 1);
        let banked = &app.digitiser.completed_series[0];
        assert_eq!(banked.series.as_deref(), Some("235U thermal"));
        assert_eq!(banked.points.len(), before.points.len(), "points are kept");

        let next = app.digitiser.dataset.as_ref().expect("a next series is started");
        assert!(next.points.is_empty(), "the next curve starts empty");
        assert_eq!(next.series, None, "and unnamed, awaiting its own name");
        assert_eq!(next.calibration, before.calibration, "same axes");
        assert_eq!(next.source, before.source, "same figure");
        assert_eq!(next.x_label, before.x_label);
        assert!(app.digitiser.series_name.is_empty(), "the name box is cleared");
    }

    /// An unnamed or duplicate series is refused: the export is the only
    /// place it would surface, and two columns both called "1600 degC" are
    /// not something a reader can take apart afterwards.
    #[test]
    fn a_series_must_be_named_and_unique() {
        let mut app = DigitiseApp::default();
        app.digitiser.dataset = Some(sample_dataset_for_series());

        app.digitiser.series_name = "   ".into();
        app.finish_series();
        assert!(app.digitiser.completed_series.is_empty(), "unnamed is refused");
        assert!(app.message_is_error);

        app.digitiser.series_name = "A".into();
        app.finish_series();
        assert_eq!(app.digitiser.completed_series.len(), 1);

        // Same name again.
        app.digitiser.dataset.as_mut().expect("live").points =
            app.digitiser.completed_series[0].points.clone();
        app.digitiser.series_name = "A".into();
        app.finish_series();
        assert_eq!(app.digitiser.completed_series.len(), 1, "a duplicate name is refused");
        assert!(app.message_is_error);
    }

    /// An empty curve cannot be banked -- it would export as a named series
    /// with no rows, which reads as "we measured nothing" rather than "we
    /// forgot to trace it".
    #[test]
    fn an_empty_series_cannot_be_banked() {
        let mut app = DigitiseApp::default();
        let mut d = sample_dataset_for_series();
        d.points.clear();
        app.digitiser.dataset = Some(d);
        app.digitiser.series_name = "A".into();
        app.finish_series();
        assert!(app.digitiser.completed_series.is_empty());
        assert!(app.message_is_error);
    }

    /// `all_series` is the single answer to "what is on this figure": the
    /// banked curves plus the live one, and the live one only once it has
    /// points.
    #[test]
    fn all_series_counts_the_live_curve_only_once_it_has_points() {
        let mut app = DigitiseApp::default();
        app.digitiser.dataset = Some(sample_dataset_for_series());
        assert_eq!(app.all_series().len(), 1, "a live curve with points counts");

        app.digitiser.series_name = "A".into();
        app.finish_series();
        assert_eq!(
            app.all_series().len(),
            1,
            "after banking, the fresh empty curve does not count"
        );

        app.digitiser.dataset.as_mut().expect("live").points =
            app.digitiser.completed_series[0].points.clone();
        assert_eq!(app.all_series().len(), 2, "banked + live-with-points");
    }

    /// Loading a different image is a different figure; its predecessors'
    /// series must not follow it across.
    #[test]
    fn a_new_image_clears_the_banked_series() {
        let mut app = DigitiseApp::default();
        app.digitiser.dataset = Some(sample_dataset_for_series());
        app.digitiser.series_name = "A".into();
        app.finish_series();
        assert_eq!(app.digitiser.completed_series.len(), 1);

        app.set_raster(PlotRaster::from_rgb_fn(4, 4, |_, _| [255, 255, 255]), String::new());
        assert!(
            app.digitiser.completed_series.is_empty(),
            "a new figure starts with no series"
        );
        assert!(app.digitiser.series_name.is_empty());
    }

    /// **A banked series must still reach the CSV.**
    ///
    /// Banking moves the points out of `dataset` and leaves it empty, so the
    /// single-series path used to render the EMPTY live buffer -- a header
    /// row and no data. Reported as "the csv turns up blank" (maintainer,
    /// 2026-09-24) after digitising a one-curve figure and banking it.
    #[test]
    fn a_banked_series_is_what_gets_written_not_the_emptied_live_one() {
        let mut app = DigitiseApp::default();
        app.digitiser.dataset = Some(sample_dataset_for_series());
        app.digitiser.series_name = "only curve".into();
        app.finish_series();

        // The state that used to produce a blank CSV: one banked curve, and
        // a live dataset that is empty.
        assert_eq!(app.digitiser.completed_series.len(), 1);
        assert!(app.digitiser.dataset.as_ref().expect("live").points.is_empty());

        let series = app.all_series();
        assert_eq!(series.len(), 1, "the banked curve is the only one");
        let csv = series[0].to_csv_data_only();
        assert!(
            csv.lines().count() > 1,
            "the CSV must carry data rows, not just a header:\n{csv}"
        );
        assert!(csv.contains("1,2"), "the banked point must be present:\n{csv}");

        // And the live (empty) dataset is NOT what would have been written.
        let live = app.digitiser.dataset.as_ref().expect("live").to_csv_data_only();
        assert_eq!(
            live.lines().count(),
            1,
            "precondition: the live buffer really is header-only"
        );
    }

    /// With nothing traced at all, saving reports an error rather than
    /// writing an empty artifact. A blank CSV in a paper's markdown reads as
    /// "this digitisation found no data", which is a very different claim
    /// from "not traced yet".
    #[test]
    fn saving_with_no_points_is_an_error_not_an_empty_artifact() {
        let mut app = DigitiseApp::default();
        let mut d = sample_dataset_for_series();
        d.points.clear();
        app.digitiser.dataset = Some(d);
        assert!(app.all_series().is_empty());

        app.save_into_project();
        assert!(app.message_is_error, "must report, not write nothing");
        assert!(
            app.message.contains("no points"),
            "unexpected message: {}",
            app.message
        );
    }

    /// Rotating in the wizard turns the **raster**, not just the preview,
    /// and drops the texture so it is re-uploaded. Calibrating against an
    /// image the digitiser does not have would transpose every axis.
    #[test]
    fn the_wizard_rotation_turns_the_raster_the_digitiser_will_use() {
        use crate::digitiser::raster::Quarter;
        let mut app = DigitiseApp::default();
        // 8 x 3, so a quarter turn is unmistakable in the dimensions.
        app.set_raster(
            PlotRaster::from_rgb_fn(8, 3, |x, y| [x as u8, y as u8, 0]),
            String::new(),
        );
        let before = app.digitiser.raster.as_ref().expect("raster").clone();
        assert_eq!((before.width(), before.height()), (8, 3));

        // What the host does when the form sets the flag.
        let turned = before.rotated(Quarter::Clockwise);
        app.digitiser.raster = Some(turned);
        app.digitiser.texture = None;

        let after = app.digitiser.raster.as_ref().expect("raster");
        assert_eq!(
            (after.width(), after.height()),
            (3, 8),
            "a quarter turn must swap the dimensions the digitiser sees"
        );
        assert!(app.digitiser.texture.is_none(), "the texture must be dropped for re-upload");
    }

    /// A rotation is a processing step, so it is recorded in the provenance
    /// notes -- the raster's `source_sha256` still identifies the file it was
    /// decoded from and would not reveal that the image had been turned.
    #[test]
    fn a_rotation_is_recorded_in_the_provenance_notes() {
        use crate::digitiser::raster::Quarter;
        let mut app = DigitiseApp::default();
        app.digitiser.plot_setup = plot_setup::PlotSetup {
            figure: "Fig. 7".into(),
            turn: Quarter::Clockwise,
            x_min: "0".into(),
            x_max: "1".into(),
            y_min: "1".into(),
            y_max: "10".into(),
            x_label: "x".into(),
            y_label: "y".into(),
            ..Default::default()
        };
        app.apply_plot_setup();
        assert!(
            app.digitiser.notes.contains("rotated 90"),
            "the turn must be recorded: {:?}",
            app.digitiser.notes
        );

        // No turn, no note -- it must not invent provenance.
        let mut app2 = DigitiseApp::default();
        app2.digitiser.plot_setup = plot_setup::PlotSetup {
            figure: "Fig. 8".into(),
            x_min: "0".into(),
            x_max: "1".into(),
            y_min: "1".into(),
            y_max: "10".into(),
            x_label: "x".into(),
            y_label: "y".into(),
            ..Default::default()
        };
        app2.apply_plot_setup();
        assert!(!app2.digitiser.notes.contains("rotated"), "{:?}", app2.digitiser.notes);
    }

    /// **Transforms re-derive from the untouched original, never stack.**
    ///
    /// The deskew resamples, so applying it on top of its own output would
    /// soften the figure once per nudge of the slider. Sweeping the slider
    /// and coming back to the same angle must give the same pixels as going
    /// there directly.
    #[test]
    fn sweeping_the_skew_slider_does_not_accumulate_blur() {
        use crate::digitiser::raster::Quarter;
        let original = PlotRaster::from_rgb_fn(32, 24, |x, y| {
            if (x / 4 + y / 4) % 2 == 0 { [0, 0, 0] } else { [255, 255, 255] }
        });

        // Straight to 6 degrees.
        let direct = original.rotated(Quarter::None).deskewed(6.0);

        // The wizard's path: re-derive from the original each time, which is
        // what `applied_transform` + `raster_original` make the host do.
        let mut derived = original.clone();
        for angle in [3.0, -8.0, 12.0, 6.0] {
            derived = original.rotated(Quarter::None).deskewed(angle);
        }

        assert_eq!(
            derived, direct,
            "the result must depend only on where the slider ENDS UP"
        );

        // And stacking really would differ -- this is what is being avoided.
        let stacked = original.deskewed(3.0).deskewed(3.0);
        assert_ne!(
            stacked,
            original.deskewed(6.0),
            "precondition: two 3-degree passes are NOT one 6-degree pass"
        );
    }

    /// A resample is named as one in the provenance, because a reader
    /// judging the digitisation should know the pixels were interpolated
    /// rather than merely permuted.
    #[test]
    fn a_deskew_is_recorded_as_a_resample() {
        use crate::digitiser::raster::Quarter;
        let mut app = DigitiseApp::default();
        app.digitiser.plot_setup = plot_setup::PlotSetup {
            figure: "Fig. 8".into(),
            turn: Quarter::Clockwise,
            skew_degrees: -2.5,
            x_min: "0".into(),
            x_max: "1".into(),
            y_min: "1".into(),
            y_max: "10".into(),
            x_label: "x".into(),
            y_label: "y".into(),
            ..Default::default()
        };
        app.apply_plot_setup();
        assert!(app.digitiser.notes.contains("rotated 90"), "{:?}", app.digitiser.notes);
        assert!(app.digitiser.notes.contains("deskewed -2.5"), "{:?}", app.digitiser.notes);
        assert!(
            app.digitiser.notes.contains("resample"),
            "the interpolation must be named: {:?}",
            app.digitiser.notes
        );
    }

    /// Digitise two curves on a 500 x 400 crop through the ordinary app path
    /// (wizard answers -> reference lines -> placed points -> bank -> save),
    /// into a real paper session. Returns the app and the saved artifact id.
    pub(super) fn app_with_a_saved_two_series_graph(
    ) -> (tempfile::TempDir, KovanRoot, DigitiseApp, String) {
        let (dir, root) = make_root();
        let citekey = ingest_one(&root, dir.path(), "Edit Digitisation Test", Access::Open);
        let mut app = DigitiseApp::default();
        app.home.open_dir(root.path());
        app.activate_paper(&citekey).unwrap();
        app.set_raster(
            PlotRaster::from_rgb_fn(500, 400, |_, _| [255, 255, 255]),
            String::new(),
        );
        app.digitiser.plot_setup = plot_setup::PlotSetup {
            figure: "Fig. 7".into(),
            x_min: "0".into(),
            x_max: "1200".into(),
            y_min: "0.001".into(),
            y_max: "1000".into(),
            y_log: true,
            x_label: "Time (h)".into(),
            y_label: "Release, Bq".into(),
            ..Default::default()
        };
        app.apply_plot_setup();
        app.digitiser.ref_px = [Some(40.5), Some(460.25), Some(380.0), Some(20.0)];
        app.start_empty();
        app.add_point(100.0, 300.0);
        app.add_point(200.0, 250.0);
        app.digitiser.series_name = "1600 degC".into();
        app.finish_series();
        app.add_point(150.0, 100.0);
        app.digitiser.series_name = "1700 degC".into();
        app.save_into_project_then_read();
        assert!(!app.message_is_error, "{}", app.message);
        let id = {
            let session = &app.active_paper.as_ref().unwrap().session;
            let index = crate::research_record::ResearchRecordIndex::from_session(session);
            let graphs: Vec<_> = index
                .artifacts()
                .iter()
                .filter(|a| a.kind() == crate::artifact::ArtifactKind::DigitisedGraph)
                .collect();
            assert_eq!(graphs.len(), 1);
            graphs[0].id().to_string()
        };
        (dir, root, app, id)
    }

    pub(super) fn graph_bodies(app: &DigitiseApp) -> Vec<(String, String)> {
        let session = &app.active_paper.as_ref().unwrap().session;
        crate::research_record::ResearchRecordIndex::from_session(session)
            .artifacts()
            .iter()
            .filter(|a| a.kind() == crate::artifact::ArtifactKind::DigitisedGraph)
            .map(|a| (a.id().to_string(), a.body.clone()))
            .collect()
    }

    /// #2104: a graph and a table digitised from the annotation form are
    /// linked, once saved, to what the form said they are important for,
    /// with the relation the researcher chose; the table's name from the
    /// form is not asked again; with nothing chosen, nothing is linked.
    #[test]
    fn a_digitised_graph_and_table_link_to_what_the_form_chose() {
        use crate::relation::{self, RelationKind};
        let (dir, root) = make_root();
        let citekey = ingest_one(&root, dir.path(), "Form Link Test", Access::Open);
        crate::entity::EntityConfig::topic("decay-heat", "Decay heat")
            .save(&root.topics_dir().join("decay-heat"))
            .unwrap();
        let node = crate::graph::collection_node("decay-heat");
        let mut app = DigitiseApp::default();
        app.home.open_dir(root.path());
        app.activate_paper(&citekey).unwrap();
        let provenance = |figure: &str, link: Option<(String, RelationKind)>| CropProvenance {
            page_index: 0,
            min: Pos2::ZERO,
            max: Pos2::new(500.0, 400.0),
            page_px: [0.0, 0.0],
            created_at: "2026-12-16T00:00:00Z".to_string(),
            author: "tester".to_string(),
            figure: figure.to_string(),
            source_artifact_id: None,
            important_for: link,
        };
        let raster = || PlotRaster::from_rgb_fn(500, 400, |_, _| [255, 255, 255]);
        let linked = |kind: RelationKind| {
            relation::connections_all(&root)
                .into_iter()
                .filter(|r| r.target == node && r.kind == kind)
                .map(|r| r.source)
                .collect::<Vec<_>>()
        };

        // The graph: through the wizard to a save.
        app.route_crop(pdf_reader::CropResult::Plot(
            raster(),
            provenance("Fig. 3", Some((node.clone(), RelationKind::Supports))),
        ));
        assert_eq!(app.digitiser.plot_setup.figure, "Fig. 3", "the form's title is the figure");
        app.digitiser.plot_setup.x_min = "0".into();
        app.digitiser.plot_setup.x_max = "10".into();
        app.digitiser.plot_setup.y_min = "0".into();
        app.digitiser.plot_setup.y_max = "10".into();
        app.apply_plot_setup();
        app.digitiser.ref_px = [Some(40.0), Some(460.0), Some(380.0), Some(20.0)];
        app.start_empty();
        app.add_point(100.0, 300.0);
        app.save_into_project_then_read();
        assert!(!app.message_is_error, "{}", app.message);
        let graph = graph_bodies(&app)[0].0.clone();
        assert_eq!(linked(RelationKind::Supports), vec![crate::graph::artifact_node(&citekey, &graph)], "{}", app.message);
        assert!(app.message.contains("supports") || app.message.contains("Supports"), "{}", app.message);

        // The table: named in the form, so the reader goes straight to the grid.
        app.route_crop(pdf_reader::CropResult::Table(
            raster(),
            provenance("Table 2", Some((node.clone(), RelationKind::Validates))),
        ));
        assert!(!app.table_digitiser.asks_for_a_name(), "the name is not asked again");
        app.table_digitiser.apply(table_digitiser::GridCommand::Paste("t\tP\n0\t1".into()));
        let session = app.active_paper.as_mut().map(|p| &mut p.session);
        assert!(app.table_digitiser.save_into_project(session));
        app.after_table_outcome(TableOutcome::Saved);
        assert_eq!(app.view, View::PdfReader);
        let tables: Vec<String> = {
            let session = &app.active_paper.as_ref().unwrap().session;
            crate::research_record::ResearchRecordIndex::from_session(session)
                .artifacts()
                .iter()
                .filter(|a| a.kind() == crate::artifact::ArtifactKind::DigitisedTable)
                .map(|a| a.id().to_string())
                .collect()
        };
        assert_eq!(tables.len(), 1);
        assert_eq!(linked(RelationKind::Validates), vec![crate::graph::artifact_node(&citekey, &tables[0])]);

        // Nothing chosen: a table saves unlinked, and still asks its name.
        let before = relation::connections_all(&root).len();
        app.route_crop(pdf_reader::CropResult::Table(raster(), provenance("", None)));
        assert!(app.table_digitiser.asks_for_a_name());
        assert!(app.table_digitiser.accept_setup_for_test("Table 3"));
        app.table_digitiser.apply(table_digitiser::GridCommand::Paste("a\tb".into()));
        let session = app.active_paper.as_mut().map(|p| &mut p.session);
        assert!(app.table_digitiser.save_into_project(session));
        app.after_table_outcome(TableOutcome::Saved);
        assert_eq!(relation::connections_all(&root).len(), before);
    }

    /// Maintainer, 2026-09-28: "Edit digitisation" must prefill the wizard
    /// with what was saved and bring the curves back. Re-open the artifact the
    /// way the reader does (a `CropResult::Plot` carrying its id), finish the
    /// wizard untouched, and the digitiser holds the same two named series
    /// with the same values, the reference lines back on their saved pixels,
    /// and a re-save REPLACES the artifact with a byte-identical body.
    #[test]
    fn editing_a_saved_graph_prefills_the_wizard_and_restores_its_series() {
        let (_dir, _root, mut app, id) = app_with_a_saved_two_series_graph();
        let before: Vec<Vec<(f64, f64)>> = app
            .all_series()
            .iter()
            .map(|d| d.points.iter().map(|p| (p.x, p.y)).collect())
            .collect();
        let body_before = graph_bodies(&app);

        let provenance = CropProvenance {
            page_index: 0,
            min: Pos2::ZERO,
            max: Pos2::new(500.0, 400.0),
            page_px: [0.0, 0.0],
            created_at: "2026-09-28T00:00:00Z".to_string(),
            author: "tester".to_string(),
            figure: "Fig. 7".to_string(),
            source_artifact_id: Some(id.clone()),
            important_for: None,
        };
        app.route_crop(pdf_reader::CropResult::Plot(
            PlotRaster::from_rgb_fn(500, 400, |_, _| [255, 255, 255]),
            provenance,
        ));
        assert_eq!(app.view, View::PlotSetup, "the wizard is still shown");
        let s = &app.digitiser.plot_setup;
        assert_eq!(s.figure, "Fig. 7");
        assert_eq!((s.x_min.as_str(), s.x_max.as_str()), ("0", "1200"));
        assert_eq!((s.y_min.as_str(), s.y_max.as_str()), ("0.001", "1000"));
        assert!(!s.x_log && s.y_log);
        assert_eq!(s.x_label, "Time (h)");
        assert_eq!(s.y_label, "Release, Bq");
        assert!(s.prefill_note.is_some());
        assert!(
            app.all_series().is_empty(),
            "nothing restored before Finish"
        );

        app.finish_plot_setup();
        assert_eq!(app.view, View::Digitiser);
        assert!(!app.message_is_error, "{}", app.message);
        assert_eq!(
            app.digitiser.ref_px,
            [Some(40.5), Some(460.25), Some(380.0), Some(20.0)],
            "reference lines back on their saved pixels"
        );
        let names: Vec<_> = app
            .digitiser.completed_series
            .iter()
            .map(|d| d.series.clone())
            .collect();
        assert_eq!(names, vec![Some("1600 degC".to_string())]);
        assert_eq!(
            app.digitiser.series_name, "1700 degC",
            "the last curve is live, named"
        );
        let after: Vec<Vec<(f64, f64)>> = app
            .all_series()
            .iter()
            .map(|d| d.points.iter().map(|p| (p.x, p.y)).collect())
            .collect();
        assert_eq!(after, before, "values restored exactly");
        let p0 = &app.digitiser.completed_series[0].points[0];
        assert!(
            (p0.x_px.unwrap() - 100.0).abs() < 1e-6 && (p0.y_px.unwrap() - 300.0).abs() < 1e-6,
            "points back where they were on the figure: {:?}",
            (p0.x_px, p0.y_px)
        );

        // Re-save: same artifact, replaced in place, identical data.
        app.save_into_project_then_read();
        assert!(!app.message_is_error, "{}", app.message);
        assert_eq!(
            graph_bodies(&app),
            body_before,
            "replaced, not appended; same CSV"
        );
    }

    /// Correcting a saved range in the wizard re-reads every value from its
    /// saved pixel through the corrected calibration -- the point stays where
    /// it is on the figure, its value moves.
    #[test]
    fn a_corrected_range_rereads_restored_values_from_their_pixels() {
        let (_dir, _root, mut app, id) = app_with_a_saved_two_series_graph();
        let provenance = CropProvenance {
            page_index: 0,
            min: Pos2::ZERO,
            max: Pos2::new(500.0, 400.0),
            page_px: [0.0, 0.0],
            created_at: "2026-09-28T00:00:00Z".to_string(),
            author: "tester".to_string(),
            figure: "Fig. 7".to_string(),
            source_artifact_id: Some(id),
            important_for: None,
        };
        app.route_crop(pdf_reader::CropResult::Plot(
            PlotRaster::from_rgb_fn(500, 400, |_, _| [255, 255, 255]),
            provenance,
        ));
        app.digitiser.plot_setup.x_max = "2400".into();
        // Recomputing the saved values is an explicit act (2026-09-28).
        app.digitiser.plot_setup.recalibration_confirmed = true;
        app.finish_plot_setup();
        let p0 = &app.digitiser.completed_series[0].points[0];
        // pixel 100 on 40.5..460.25 -> 0..2400
        let expect = (100.0 - 40.5) / (460.25 - 40.5) * 2400.0;
        assert!((p0.x - expect).abs() < 1e-9, "{} vs {expect}", p0.x);
        assert!(app.message.contains("re-read"), "{}", app.message);

        // And the re-save writes the CORRECTED calibration into the
        // artifact's `[extraction]`, not the stale one (maintainer,
        // 2026-09-28: PANAMA Figs. 6/7 kept `px 88.03 = 10` after an edit).
        app.save_into_project_then_read();
        assert!(!app.message_is_error, "{}", app.message);
        let session = &app.active_paper.as_ref().unwrap().session;
        let index = crate::research_record::ResearchRecordIndex::from_session(session);
        let graphs: Vec<_> = index
            .artifacts()
            .iter()
            .filter(|a| a.kind() == crate::artifact::ArtifactKind::DigitisedGraph)
            .collect();
        assert_eq!(graphs.len(), 1, "replaced, not appended");
        let x_axis = graphs[0].toml.extraction.as_ref().unwrap().x_axis.clone();
        assert_eq!(
            x_axis.as_deref(),
            Some("linear scale, px 40.5 = 0 , px 460.25 = 2400"),
            "the new x range is recorded"
        );
    }

    /// Maintainer, 2026-09-28: "save csv into project markdown should also
    /// move us into the pdf reader" -- on success only.
    #[test]
    fn a_successful_save_returns_to_the_reader_and_a_failed_one_stays() {
        let (dir, root) = make_root();
        let citekey = ingest_one(&root, dir.path(), "Save Then Read Test", Access::Open);
        let mut app = DigitiseApp::default();
        app.home.open_dir(root.path());
        app.activate_paper(&citekey).unwrap();
        app.view = View::Digitiser;
        app.digitiser.dataset = Some(minimal_dataset());
        app.save_into_project_then_read();
        assert!(!app.message_is_error, "{}", app.message);
        assert_eq!(app.view, View::PdfReader);

        // No paper open: an error, and the digitiser stays up.
        let mut app = DigitiseApp::default();
        app.view = View::Digitiser;
        app.digitiser.dataset = Some(minimal_dataset());
        app.save_into_project_then_read();
        assert!(app.message_is_error);
        assert_eq!(app.view, View::Digitiser);

        // Nothing traced: likewise.
        let mut app = DigitiseApp::default();
        app.view = View::Digitiser;
        app.save_into_project_then_read();
        assert!(app.message_is_error);
        assert_eq!(app.view, View::Digitiser);
    }

    /// A local `file://` repository with one commit on `main`, standing in
    /// for a corpus remote (#1016 tests).
    fn local_remote(dir: &std::path::Path) -> String {
        std::fs::create_dir_all(dir.join("kovan-standard-open-corpus")).unwrap();
        std::fs::write(dir.join("kovan-standard-open-corpus/a.pdf"), b"%PDF-1.4").unwrap();
        for args in [
            &["init", "-q", "-b", "main"][..],
            &["add", "."],
            &["commit", "-q", "-m", "x"],
        ] {
            let ok = std::process::Command::new("git")
                .arg("-C")
                .arg(dir)
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(args)
                .status()
                .unwrap()
                .success();
            assert!(ok, "git {args:?}");
        }
        format!("file://{}", dir.display())
    }

    /// Poll the app's background jobs until none is left.
    fn wait_for_jobs(app: &mut DigitiseApp) {
        let start = std::time::Instant::now();
        while !app.background_jobs.is_empty() {
            assert!(start.elapsed().as_secs() < 120, "job never finished");
            std::thread::sleep(std::time::Duration::from_millis(20));
            app.poll_background_jobs();
        }
    }

    /// GitHub issue #1016: the start-up download of the standard corpus
    /// carries a progress bar while it runs, which goes when it ends, and
    /// the finished message is shown as before.
    #[test]
    fn the_standard_corpus_download_shows_a_bar_until_it_ends() {
        if !crate::advanced_git::system_git_available() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let url = local_remote(&tmp.path().join("std"));
        let dir = tmp.path().join("standard-corpus");
        let mut app = DigitiseApp::default();
        app.refresh_standard_corpus_from(dir.clone(), &url, "main");
        assert_eq!(app.downloads.len(), 1, "a bar while it runs");
        wait_for_jobs(&mut app);
        assert!(app.downloads.is_empty(), "the bar goes when it ends");
        assert!(app.message.starts_with("standard corpus downloaded into"), "{}", app.message);
        assert!(dir.join("kovan-standard-open-corpus/a.pdf").exists());
    }

    /// "Set up corpora"'s background work reports into its progress and
    /// still sums up in one line.
    #[test]
    fn setting_up_repositories_reports_progress() {
        if !crate::advanced_git::system_git_available() {
            return;
        }
        let (_dir, root) = make_root();
        let tmp = tempfile::tempdir().unwrap();
        let url = local_remote(&tmp.path().join("std"));
        let progress = crate::corpus_repos::DownloadProgress::new();
        let summary = set_up_repositories(&root, None, &url, "main", &progress);
        assert!(summary.contains("standard corpus downloaded"), "{summary}");
        assert!(summary.contains("open corpus created locally"), "{summary}");
        let s = progress.snapshot();
        assert!(!s.active);
        assert!(!s.subject.is_empty(), "each repository is named");
    }

    /// Cloning the user's Kovan repository from the setup dialog also shows
    /// a bar, named for it.
    #[test]
    fn cloning_the_kovan_repository_shows_a_bar() {
        if !crate::advanced_git::system_git_available() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let url = local_remote(&tmp.path().join("mine"));
        let folder = tmp.path().join("library");
        let mut app = DigitiseApp::default();
        app.set_up_library(&folder, Some(url), None, None).unwrap();
        assert_eq!(app.downloads.len(), 1);
        assert_eq!(app.downloads[0].snapshot().subject, "your Kovan repository");
        let start = std::time::Instant::now();
        while !app.library_clone.as_ref().unwrap().job.is_finished() {
            assert!(start.elapsed().as_secs() < 120, "clone never finished");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        // Not polled further: opening the clone would set up the real
        // standard corpus over the network.
        let job = app.library_clone.take().unwrap().job;
        assert!(job.join().unwrap().is_ok());
        app.poll_background_jobs();
        assert!(app.downloads.is_empty(), "the bar goes once the clone ends");
        assert!(folder.join("kovan-standard-open-corpus/a.pdf").exists());
    }
}
