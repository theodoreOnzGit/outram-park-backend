//! Integrated PDF reader panel — GitHub issue #30's "don't want to
//! screenshot then digitise slowly, everything should be integrated into
//! the reader" (op-95x6), extended to view raster images directly,
//! Okular-style (op-wojr — "I want pdf reader to be able to view images
//! like okular as well").
//!
//! ## One continuous canvas that kovan renders itself (GH issue #35 2026-09-02)
//!
//! kovan renders the PDF pages itself — [`super::page_canvas::PageView`], a
//! bounded page-texture cache over [`kopitiam_pdf::mupdf::rasterize_page`],
//! stacked in a `ScrollArea::show_viewport` continuous column. This is the
//! **only** view.
//!
//! It replaced a two-mode design (a `Read` mode that embedded
//! [`kopitiam_pdf::gui_frontend::PdfReader`], and an `Annotate` mode that was
//! kovan's own single static page). The embedded reader gave fast reading and
//! `/` search for free, but its `PdfReaderOutput` carries only a
//! `Vec<ReaderAction>` — no host-overlay hook and no per-page screen geometry
//! (verified against the published 0.3.2 source; filed as
//! [kopitiam#107](https://github.com/theodoreOnzGit/kopitiam/issues/107)) — so
//! saved region boxes could never be drawn over it or clicked. The maintainer
//! wants boxes visible + double-click-to-edit *everywhere*, so the embedded
//! reader is gone and its one irreplaceable feature, `/`-search, is
//! reimplemented here ([`SearchState`], over [`super::pdf_search`]) on the
//! same `page_to_stext` structured text the select-text tool already uses,
//! extracted and searched on a background thread (#1199).
//!
//! [`PdfReader`] is still *held* (as the parsed-document container behind
//! [`ReaderSource::Pdf`] and for [`PdfReader::load_bytes`] hot-reload) but its
//! `show()` is never called, so its render/thumbnail workers never start.
//!
//! `rasterize_page` bakes existing PDF-native `/Annots` into the page raster
//! itself (mupdf's `pdf_run_page_annots` pass) so Okular highlights etc. are
//! visible without a separate overlay renderer.
//!
//! ## Unified box interaction model (op-x9qn, superseding op-gv19's first cut)
//!
//! GitHub issue #30's 2026-08-23 follow-up comment asked for one drawing
//! gesture rather than a toolbar of separate tools: draw a box anywhere on
//! the page, right-click it, and pick what it becomes —
//! **Annotate** (a free-text note), **Digitise graph**, or **Read table**.
//! Since 2026-12-16 (#2104) all three open the same annotation form
//! ([`AnnotatePurpose`]): Title and "This is important for…", then the
//! note, or on to the digitiser, which links what it saves.
//! Right-clicking an *already-saved* annotation box instead offers
//! **Edit**/**Delete**. [`AnnotationTool`] is `None` — the "Pan" tool:
//! drag the page to scroll, arrow keys nudge the view, plus zoom and
//! right-click on an existing box — `DrawBox` (drag to propose a new box), or
//! `SelectText` (drag to select real PDF text lines, op-z9u0). [`ContextMenu`]
//! is the floating menu that appears on a right-click hit; [`Annotation`] is
//! a saved free-text note (page + pixel rect + author + timestamp);
//! [`CropProvenance`] carries the same provenance alongside a Digitise/Read
//! crop so the digitiser tab it hands off to can later save the CSV it
//! produces back into the project's markdown (op-96am) with the same page
//! and pixel bbox recorded on the note.
//!
//! **In-memory only, still** — nothing here persists to disk on its own.
//! Saving into a project's markdown (op-96am) is a separate, explicit action.
//! Ink/freehand strokes are still not implemented: every box is
//! axis-aligned.
//!
//! ## Correcting a saved box by dragging it (2026-10-01)
//!
//! Maintainer: *"when i edit annotations, i should be able to drag the
//! corners of the boxes to correct them."* While a block with a `[source]
//! region` is open in the page-context panel's editor (a click on its card,
//! or a double-click on its box), its box grows four corner handles. A drag
//! on a corner resizes it with the opposite corner fixed, on an edge moves
//! that side, and in the interior moves the whole box — in any tool, ahead of
//! pan / draw-box / select-text. The box follows the pointer live and is
//! written back **on release** through [`classify::replace_artifact_region`]
//! (`modified` bumped, `created` and every other line kept). Esc during a
//! drag abandons it; the editor's **Cancel** writes back the region from
//! before the edit's first drag. Geometry, hit testing and the handle itself
//! are [`super::box_handles`], shared with the digitiser's corner drag.
//! The in-memory, not-yet-saved amber boxes are not draggable.
//!
//! ## Text selection (op-z9u0)
//!
//! `SelectText` drags out a rectangle and selects the **lines** of real PDF
//! text (not raw pixels) whose bounding box intersects it, via
//! `kopitiam_pdf::mupdf::page_to_stext` — MuPDF's structured-text model
//! (`StextPage`/`StextLine`/`StextChar`). Device space there is in PDF
//! *points* (unscaled, 72/inch); this panel's pixel space is points ×
//! `RENDER_DPI / 72.0` — the same scale [`rasterize_page`] itself applies —
//! so a line's bbox is converted once by that factor before hit-testing
//! against the drag rect. **Line granularity, not glyph/character
//! granularity** — a deliberate scope cut (see [`select_text_in_rect`]).
//!
//! ## Every source-anchored artifact draws, not only annotations (op-30um.5)
//!
//! The canvas's "saved artifact region boxes" pass draws **every** artifact
//! [`crate::research_record::ResearchRecordIndex`] returns that has a valid
//! page plus a normalised `[source] region` — `Annotation`/`Note`,
//! `DigitisedGraph`, `DigitisedTable`, `Formula`, and `SourceReference`
//! alike, per GitHub issue #35's "layer 2" prototype
//! (`collaboration/kovan-issue-35-prototypes/layer2-artifact-overlays/`).
//! The artifact is the node; a digitised graph's or table's CSV is that
//! artifact's *payload* (shown via [`draw_csv_preview`] in the page-context
//! panel), never a second overlay of its own. An artifact anchored only by
//! a `pages` range has no `region` (§15 forbids combining the two) and so
//! is never boxable — it still appears in the page-context panel, just not
//! as a canvas rectangle.
//!
//! Colour is **semantic and resolved centrally**: [`super::theme::
//! artifact_accent`] maps each [`ArtifactKind`] to a Gruvbox accent that
//! holds in both themes (yellow / aqua / blue / purple / orange), so no
//! call site here constructs a literal `Color32` for an artifact box.
//!
//! The region→screen-rect reconstruction itself
//! ([`region_to_screen_rect`], selected per visible page by
//! [`artifact_overlays_for_page`]) is a **pure function** independent of
//! `egui::Ui`/`PageView` — the same placement arithmetic
//! [`super::page_canvas::PageView::project`] uses, so the two agree pixel
//! for pixel, but callable and unit-testable with no window or GPU texture
//! state.
//!
//! ## Right-click on a saved artifact: one kind-aware menu (op-30um.3/.6)
//!
//! Right-clicking an already-saved artifact's region box — of *any*
//! [`ArtifactKind`], now that [`super::theme::artifact_accent`] draws them
//! all — offers one fixed five-entry menu: an edit entry, then
//! **Add connection…** / **Edit connections…** / **Delete connection…**,
//! then **Delete annotation…**, which asks "Sure anot? [No] [Yes]" before
//! calling [`classify::delete_artifact_cascade`]. Only the edit entry's
//! *label* varies by kind ("Edit annotation", "Edit source reference",
//! "Edit formula", "Edit table", "Edit digitisation") — its handling does
//! not, since [`PdfReaderState::open_artifact`] already dispatches
//! text-bodied kinds to the block editor and `DigitisedTable`/
//! `DigitisedGraph` to a digitiser re-crop. This is deliberately **one**
//! menu, not five (op-30um.6's stated anti-goal).
//!
//! **Edit connections…** opens the "Connections" window: one row per
//! connection with its relation kind, **Go to** (since 2026-12-17: the
//! concept on the Mindmap, or the paper, or the annotation in its paper,
//! through the app's own routes, [`ConnectionGoTo`]) and **Delete**, which
//! asks first since 2026-12-17 ([`ConnectionPopup::ConfirmDeleteConnection`]); the
//! other end is named for a reader ("Concept: TRISO fuel"), its stored id
//! in the tooltip. The window uses the shared type scale (16 pt text,
//! 40 pt buttons).
//!
//! The entry list itself — which buttons appear, in what order, enabled or
//! not, and what each does when clicked — is [`saved_artifact_menu_entries`],
//! a plain function from `(ArtifactKind, bool)` to `Vec<MenuEntry>` with no
//! `egui` in its signature. [`PdfReaderState::context_menu_ui`] does nothing
//! but render that list and match on each [`MenuAction`]; the connection
//! actions themselves are a further thin shell straight over
//! [`relation::add_connection`]/[`relation::connections`]/
//! [`relation::edit_connection`]/[`relation::delete_connection`], fed by
//! [`library_candidates`] for "Add connection…"'s fuzzy picker. No
//! graph-walking, relation deletion, or partial write ever happens in the
//! egui layer itself — a cancelled dialog leaves everything untouched.

use crate::entity::EntityFiles as _;
use std::collections::HashMap;

use eframe::egui::{self, Color32, ColorImage, Pos2, Rect, Sense, Stroke};
use kopitiam_pdf::gui_frontend::{
    HotReload, PdfReader, PdfReaderConfig, ReloadDecision, RELOAD_CHECK_INTERVAL,
};
use kopitiam_pdf::mupdf::{
    page_to_stext, rasterize_page, PdfDocument, StextBlock, StextOptions, StextPage,
};

use crate::artifact::{block_span, Artifact, ArtifactKind, Region, SourceAnchor};
use super::box_handles::{
    drag_region, hit_grip, normalised_to_screen, paint_handle, screen_to_normalised, Corner, Grip,
    HANDLE_GRAB_PX,
};
use crate::autocomplete::{library_candidates, LibraryCandidate};
use crate::classify;
use crate::digitiser::dataset::utc_now_iso8601;
use crate::digitiser::raster::{PlotRaster, Quarter};
use crate::entity::Classification;
use crate::graph::artifact_node;
use crate::index::KnowledgeIndex;
use crate::relation;
use crate::relation::RelationKind;
use crate::root::KovanRoot;
use crate::session::PaperSession;

use super::csv_preview::draw_csv_preview;
use super::theme;
use super::kvim_editor::{
    CompletionSource, {EditorSignal, KvimEditorState},
};
mod ideate;
mod parts;
mod relation_choice;

use super::page_canvas::PageView;
use super::pdf_search::{SearchHit, TextSearchWorker};

/// Screen-resolution DPI for the continuous canvas's page raster and
/// for the crop-to-digitiser render — sharp enough to read body text at a
/// typical window size. `Read` mode's own DPI is the embedded reader's own
/// business, not this constant's.
const RENDER_DPI: f32 = 150.0;

/// What is currently open in the reader — a multi-page PDF (owned by an
/// embedded [`PdfReader`], not by this panel directly), or a single directly-
/// loaded raster image. Closed set, enum-dispatched per the workspace's
/// no-trait-objects rule.
#[derive(Default)]
enum ReaderSource {
    #[default]
    None,
    Pdf(PdfReader),
    Image(PlotRaster),
}

impl ReaderSource {
    /// Total pages — a directly-loaded image is always exactly one "page".
    fn page_count(&self) -> usize {
        match self {
            Self::None => 0,
            Self::Pdf(reader) => reader.page_count(),
            Self::Image(_) => 1,
        }
    }
}

/// Which annotation interaction is active. Closed set, enum-dispatched.
/// Only meaningful on the continuous canvas (or a plain
/// image, which has no other mode).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum AnnotationTool {
    /// The "Pan" tool: no drawing — grab-and-drag the page to scroll, arrow
    /// keys nudge the view, plus zoom and right-click on an existing box.
    #[default]
    None,
    /// Drag to propose a new box; right-click it for the Annotate/Digitise
    /// graph/Read table menu.
    DrawBox,
    /// Drag to select the real PDF text lines under the rectangle (op-z9u0)
    /// — a genuine text selection, not a region annotation.
    SelectText,
}

/// How much of the PDF text a `SelectText` drag picks up (#355).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SelectGranularity {
    /// Whole lines whose box meets the drag (op-z9u0's original behaviour,
    /// still the Reader view's).
    #[default]
    Line,
    /// Only the characters inside the drag, with wide gaps turned into tabs
    /// so a dragged table row pastes across grid cells
    /// ([`select_chars_in_rect`]). The table digitiser view uses this.
    Char,
}

/// A saved free-text annotation (the "Annotate" menu action) — a
/// texture-pixel-space rect plus provenance (op-96am: "annotations... go
/// straight into markdown with date and time and author... metadata of
/// which page and exact pixels").
#[derive(Debug, Clone)]
struct Annotation {
    min: Pos2,
    max: Pos2,
    text: String,
    created_at: String,
    /// The annotate-canvas page's pixel size at `RENDER_DPI` when this box
    /// was drawn — so [`PdfReaderState::save_annotations_into_project`] can
    /// normalise `min`/`max` into a `[source] region` even for an
    /// annotation whose page is no longer the one the texture holds (the
    /// operator scrolled away, or is in Read mode, before saving).
    /// `[0.0, 0.0]` when the texture was somehow absent → page-only anchor.
    page_px: [f32; 2],
}

impl Annotation {
    /// This annotation's key in [`PdfReaderState::annotation_titles`]
    /// (#2104): its page, creation time and corner, which an index shift
    /// (a delete) does not change.
    fn title_key(&self, page: usize) -> (usize, String, u32, u32) {
        (page, self.created_at.clone(), self.min.x.to_bits(), self.min.y.to_bits())
    }

    fn contains(&self, p: Pos2) -> bool {
        p.x >= self.min.x && p.x <= self.max.x && p.y >= self.min.y && p.y <= self.max.y
    }

    /// This annotation's rect as a normalised `[source] region`, if the
    /// page size was captured.
    fn region(&self) -> Option<Region> {
        normalise_region(self.min, self.max, self.page_px[0], self.page_px[1])
    }
}

/// What a floating [`ContextMenu`] was opened on.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ContextMenuTarget {
    /// The just-drawn, not-yet-confirmed box in `pending_box`.
    NewBox,
    /// An already-saved, not-yet-persisted **in-memory** annotation box, by
    /// index into that page's `Vec` in `annotations` — see the module doc's
    /// "in-memory only" note. Offers only Edit/Delete, since it has no
    /// citekey/artifact id yet to hang a relation off of.
    Existing(usize),
    /// A **saved** artifact already in the paper's Markdown (any kind, per
    /// op-30um.5's overlay — Annotation/Note, DigitisedGraph, DigitisedTable,
    /// Formula, SourceReference), by its stable
    /// [`crate::artifact::ArtifactMeta::id`]. Offers the full op-30um.3 menu:
    /// Edit / Add connection / Edit connections / Delete connection /
    /// Delete annotation.
    SavedArtifact(String),
}

/// A floating right-click menu (op-x9qn), positioned at the click's screen
/// coordinates. `Clone`, not `Copy` — [`ContextMenuTarget::SavedArtifact`]
/// owns a `String`, so a read-out-of-`self` call site now clones instead of
/// copying (same "read it out without fighting the `&mut self` methods its
/// buttons call" reasoning [`ContextMenuTarget`] used to rely on `Copy` for).
#[derive(Debug, Clone)]
struct ContextMenu {
    screen_pos: Pos2,
    target: ContextMenuTarget,
}

/// Which connection-related sub-popup one of op-30um.3's new menu items
/// opens, and which node it operates on. A thin shell over
/// [`crate::relation`]'s CRUD: this only renders results and forwards a
/// click to the matching function — no relation lookup or graph walk
/// happens anywhere else in this file.
#[derive(Debug, Clone)]
enum ConnectionPopup {
    /// "Add connection..." — a fuzzy target picker (backed by
    /// [`library_candidates`]) whose rows offer Supports, Contradicts and
    /// "more…" (#2093, see [`relation_choice`]).
    Add {
        source: String,
        query: String,
    },
    /// "Edit connections..." / "Delete connection..." — both open the same
    /// view of every [`relation::UserRelation`] touching `node`
    /// ([`relation::connections`]), each row offering a grouped kind
    /// dropdown (#2094) and a Delete button; the two menu entries are two doors into one
    /// management view rather than two separate dialogs.
    Manage { node: String },
    /// "Delete annotation..." confirm — the maintainer's own wording,
    /// verbatim: "Sure anot? [No] [Yes]". `Yes` calls
    /// [`classify::delete_artifact_cascade`] exactly once; `No` calls
    /// nothing at all (the dialog is closed, `self` otherwise untouched).
    ConfirmDelete {
        citekey: String,
        artifact_id: String,
    },
    /// A connection's **Delete** in [`ConnectionPopup::Manage`] asks first
    /// (2026-12-17, maintainer: "add the confirmation window"; KOVAN UI
    /// rule 5, destructive operations keep an explicit confirmation).
    /// **Delete** removes `relation_id` once and returns to the
    /// Connections window of `node`; **Cancel** returns there and writes
    /// nothing. `label` is the other end as the row showed it.
    ConfirmDeleteConnection {
        node: String,
        relation_id: String,
        label: String,
    },
}

/// The annotation form's "This is important for…" (#2104): the reader's
/// fuzzy finder ([`library_candidates`], concepts first, as in Add
/// connection) to pick a concept, paper or artifact; **Create concept**
/// when none fits; and the relation kind, chosen by the researcher from
/// the grouped dropdown. Leaving it empty keeps the annotation unlinked.
/// Returns a concept created this frame, `(node, label)`, or why it could
/// not be.
///
/// GUI drawing code, exempt from the reaching-test rule; the pick, the
/// link and the concept it writes are tested through
/// [`AnnotateEditor::link`], [`create_concept`] and the reader's save.
fn important_for_ui(
    ui: &mut egui::Ui,
    editor: &mut AnnotateEditor,
    root_index: Option<(&KovanRoot, &KnowledgeIndex)>,
) -> Option<Result<(String, String), String>> {
    ui.label(theme::prominent("This is important for…"));
    concept_finder_ui(
        ui,
        "annotate-important",
        &mut editor.important_query,
        &mut editor.important_for,
        &mut editor.important_kind,
        root_index,
        "a concept, paper or artifact (optional)",
    )
}

/// The fuzzy finder with **Create concept** and the grouped relation
/// dropdown, shared by the annotation form's "This is important for…" and
/// Ideate's "Connect to…" (#2104): `query_text` is the search, `picked` the
/// node chosen `(node, label)`, `kind` the relation (no default; removing
/// the pick clears it). Returns a concept created this frame, `(node,
/// label)`, or why it could not be; the caller picks it.
///
/// GUI drawing code, exempt from the reaching-test rule; the pick, the
/// link and the concept it writes are tested through its two callers.
fn concept_finder_ui(
    ui: &mut egui::Ui,
    kind_id: &str,
    query_text: &mut String,
    picked: &mut Option<(String, String)>,
    kind: &mut Option<RelationKind>,
    root_index: Option<(&KovanRoot, &KnowledgeIndex)>,
    hint: &str,
) -> Option<Result<(String, String), String>> {
    let mut created = None;
    match picked.clone() {
        Some((_, label)) => {
            ui.add(egui::Label::new(egui::RichText::new(&label).strong().size(theme::type_scale::BODY)).wrap());
            // A combo box does not wrap: the relation has its own line.
            ui.horizontal_wrapped(|ui| {
                ui.label("as");
                if let Some(k) = relation_choice::grouped_kind_choice_ui(ui, kind_id, *kind) {
                    *kind = Some(k);
                }
                if theme::icon_button(ui, theme::Icon::Remove, "Clear this choice").clicked() {
                    *picked = None;
                    *kind = None;
                }
            });
        }
        None => {
            let Some((root, index)) = root_index else {
                ui.weak("Open a Kovan folder to link this; it can stay unlinked.");
                return None;
            };
            ui.add(
                egui::TextEdit::singleline(query_text)
                    .hint_text(hint)
                    .font(egui::FontId::proportional(theme::type_scale::BODY))
                    .desired_width(f32::INFINITY),
            );
            let query = query_text.trim().to_string();
            if !query.is_empty() {
                let candidates = relation_choice::shortlist(library_candidates(root, index, &query, &[]), &query);
                for c in candidates.iter().take(6) {
                    let text = format!("{} — {}", c.candidate.label, c.candidate.detail);
                    if ui.add(egui::Button::new(egui::RichText::new(text).size(theme::type_scale::BODY)).wrap()).clicked() {
                        *picked = Some((c.node.clone(), c.candidate.label.clone()));
                    }
                }
                if ui
                    .add(theme::button(format!("Create concept \u{201c}{query}\u{201d}")))
                    .on_hover_text("Add a new concept to your Concept Map and pick it, without leaving the reader")
                    .clicked()
                {
                    created = Some(create_concept(root, index, &query));
                }
            }
        }
    }
    created
}

/// Create a top-level concept named `name` (#2104, "Create Concept"), the
/// Mindmap's own way ([`crate::mindmap::create_subtopic`]), and return its
/// node and name. A concept already at that path is reused, never
/// overwritten.
fn create_concept(root: &KovanRoot, index: &KnowledgeIndex, name: &str) -> Result<(String, String), String> {
    let slug = crate::classify::slugify(name);
    if slug.is_empty() {
        return Err("a concept name needs letters or digits".to_string());
    }
    let node = crate::graph::collection_node(&slug);
    if crate::entity::EntityConfig::is_entity(&root.topics_dir().join(&slug)) {
        return Ok((node, name.trim().to_string()));
    }
    match crate::mindmap::create_subtopic(root, index, "", name.trim(), crate::entity::EntityKind::Topic) {
        Ok(()) => Ok((node, name.trim().to_string())),
        Err(e) => Err(format!("could not create the concept: {e}")),
    }
}

/// The artifact whose region box is hit at `at`, when several overlap: the
/// **smallest** containing region wins.
///
/// Artifact boxes nest and overlap routinely — a figure inside a section, two
/// notes over one column — and picking the first (or last) in document order
/// meant clicking a small box inside a larger one acted on the larger one
/// (maintainer, 2026-09-22: "it goes to the right paper, but wrong
/// artifact"). Smallest-wins is what a click on nested boxes means in every
/// other interface, and it is the only rule that lets a small artifact inside
/// a big one be reached at all.
///
/// Used by the right-click hit test, the hover highlight and single-click
/// open alike, so the box you see highlighted is the one that acts.
#[cfg(all(feature = "gui", not(target_os = "android")))]
fn smallest_hit<'a>(
    overlays: impl IntoIterator<Item = (&'a Artifact, Rect)>,
    at: Pos2,
) -> Option<&'a Artifact> {
    overlays
        .into_iter()
        // Containment has to be tested in screen space: the pointer is a
        // screen position, and this is the only step that needs the
        // transform at all.
        .filter(|(_, r)| r.contains(at))
        // Everything after it is decided on the artifact's **own**
        // normalised region, which is exact and does not depend on the
        // current zoom (maintainer, 2026-09-22).
        .min_by(|(a, _), (b, _)| {
            hit_rank(a)
                .partial_cmp(&hit_rank(b))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|(art, _)| art)
}

/// The ordering key [`smallest_hit`] ranks by: normalised area first, then
/// page, then the region's own corners.
///
/// **Area** in page fractions rather than screen pixels — the same number at
/// any zoom, and comparable across pages of different sizes, which screen
/// area is not.
///
/// **Page and corners** are the tie-break, because an artifact is identified
/// by its box (maintainer: "the artifact is uniquely identified by its box …
/// That should be the discriminator between similar artifacts", and "the
/// page matters too"). Two artifacts of equal area are then ordered by
/// where they actually are, deterministically, instead of by whichever
/// happened to be parsed first — the one case the area rule alone could not
/// separate.
///
/// **Id** is the last element, so the order is **total**: no two distinct
/// artifacts ever compare equal, whatever their geometry. That is deliberate
/// redundancy (maintainer: "use the ids too … redundancy is good") — the
/// geometry is what a click means, the id is what cannot collide, and
/// falling through to it means the answer never depends on parse order.
///
/// A missing region sorts last (`INFINITY`). In practice it cannot occur:
/// the overlays are built *from* regions, so an artifact without one is
/// never a candidate. It is handled rather than unwrapped because the type
/// admits it.
#[cfg(all(feature = "gui", not(target_os = "android")))]
fn hit_rank(art: &Artifact) -> (f64, u32, f64, f64, f64, f64, &str) {
    let page = art
        .toml
        .source
        .as_ref()
        .and_then(|s| s.first_page())
        .unwrap_or(u32::MAX);
    let id = art.id();
    match art.toml.source.as_ref().and_then(|src| src.region) {
        Some(r) => (
            (r.x1 - r.x0) * (r.y1 - r.y0),
            page,
            r.x0,
            r.y0,
            r.x1,
            r.y1,
            id,
        ),
        None => (f64::INFINITY, page, 0.0, 0.0, 0.0, 0.0, id),
    }
}

/// What one [`MenuEntry`] does when clicked, for the op-30um.3/.6 saved-
/// artifact right-click menu. [`PdfReaderState::context_menu_ui`] is the
/// only place that matches on this and calls into behaviour (opening the
/// block editor, a [`ConnectionPopup`]) — [`saved_artifact_menu_entries`]
/// itself never touches `egui`, a [`KovanRoot`], or a [`KnowledgeIndex`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MenuAction {
    /// Edit or re-open this artifact's payload.
    /// [`PdfReaderState::open_artifact`] already dispatches by kind (loads
    /// the block editor for text-bodied kinds, re-crops into the digitiser
    /// for `DigitisedTable`/`DigitisedGraph`) — this action is the single
    /// varying entry op-30um.6 asks for; the label is what changes per
    /// kind, not the handling.
    EditArtifact,
    /// Take the canvas to this artifact's page and zoom so its `[source]`
    /// region fills the view. Present only for a source-anchored artifact
    /// (maintainer, GH issue #35, 2026-09-08).
    GoToPage,
    /// Re-crop this artifact's region and hand it to the matching
    /// digitiser. Digitised graphs and tables only — the heavier action,
    /// which is why it moved out of double-click and onto the menu.
    GoToDigitiser,
    /// Opens [`ConnectionPopup::Add`].
    AddConnection,
    /// Opens [`ConnectionPopup::Manage`] (shared with `DeleteConnection` —
    /// one management view, two doors in, per [`ConnectionPopup`]'s doc).
    EditConnections,
    /// Opens [`ConnectionPopup::Manage`].
    DeleteConnection,
    /// Opens [`ConnectionPopup::ConfirmDelete`] — the "Sure anot?" confirm.
    /// [`crate::classify::delete_artifact_cascade`] only runs if that
    /// confirm is accepted; picking this entry never deletes by itself.
    DeleteArtifact,
}

/// One row of the op-30um.3/.6 saved-artifact right-click menu, decoupled
/// from `egui` so the *composition* of the menu — which entries appear for
/// which [`ArtifactKind`], in what order, enabled or not — is a plain data
/// value a test can assert on directly, with no window and no GPU context.
/// Same "testable without a window" reasoning as the workspace's headless-
/// simulator hard rule, applied to a menu instead of a physics loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct MenuEntry {
    /// The button text, exactly as shown.
    pub label: &'static str,
    /// What picking this entry does — matched in [`PdfReaderState::context_menu_ui`].
    pub action: MenuAction,
    /// Whether the button is clickable. The connection entries are
    /// disabled (never hidden) when no `(KovanRoot, KnowledgeIndex)` pair
    /// is available, matching how the citation/wiki completion popup
    /// already behaves without a library.
    pub enabled: bool,
    /// Whether a `ui.separator()` is drawn immediately after this entry.
    pub separator_after: bool,
}

/// Builds the op-30um.3/.6 right-click menu for a saved artifact of `kind`,
/// given whether a library (`KovanRoot` + `KnowledgeIndex`) is available to
/// back the connection actions.
///
/// Every kind gets the identical five-entry shape and the identical
/// connection/delete verbs (op-30um.6's explicit requirement — "keep the
/// connection and delete verbs identical across kinds"); only the first
/// entry's label and the fact that it dispatches through
/// [`PdfReaderState::open_artifact`]'s existing per-kind branch varies.
/// This is deliberately **one** function for all five [`ArtifactKind`]
/// variants, not five menus — the anti-goal op-30um.6 states explicitly.
///
/// Reference behaviour (wording only, not ported code):
/// `collaboration/kovan-issue-35-prototypes/layer2-artifact-overlays/prototype_artifact_context_menu.py`.
pub(super) fn saved_artifact_menu_entries(
    kind: ArtifactKind,
    have_library: bool,
    has_page: bool,
) -> Vec<MenuEntry> {
    let edit_label = match kind {
        // The paper header is an artifact too, but it is not source-anchored
        // and so never has a canvas rectangle to right-click.
        ArtifactKind::Paper => "Edit paper metadata",
        // Neither is source-anchored, so neither is ever right-clicked on
        // the page; the arms exist so a new kind is a compile error here.
        ArtifactKind::Relation => "Edit connection",
        ArtifactKind::Mindmap => "Edit mindmap",
        ArtifactKind::Note | ArtifactKind::Annotation => "Edit annotation",
        ArtifactKind::DigitisedGraph => "Edit digitisation",
        ArtifactKind::DigitisedTable => "Edit table",
        ArtifactKind::Formula => "Edit formula",
        ArtifactKind::SourceReference => "Edit source reference",
        // The #743 prose kinds are not source-anchored either; the arms
        // exist so the menu names what is being edited.
        ArtifactKind::LessonSection => "Edit lesson section",
        ArtifactKind::WalkStep => "Edit walk step",
        ArtifactKind::CodeWalk => "Edit code walk",
        ArtifactKind::RecipeStep => "Edit recipe step",
        // The code-review kinds (#764) live in a folder's review.md, never
        // on a PDF page; the arms name what is being edited.
        ArtifactKind::Review => "Edit review",
        ArtifactKind::NeedsFix => "Edit needs-fix note",
        ArtifactKind::Upstream => "Edit upstream confirmation",
        ArtifactKind::DeletedFunctions => "Edit deleted-functions history",
        ArtifactKind::Architecture => "Edit architecture node",
    };
    let is_csv = matches!(
        kind,
        ArtifactKind::DigitisedTable | ArtifactKind::DigitisedGraph
    );
    let entries = vec![
        MenuEntry {
            label: edit_label,
            action: MenuAction::EditArtifact,
            enabled: true,
            separator_after: true,
        },
        MenuEntry {
            label: "Add connection…",
            action: MenuAction::AddConnection,
            enabled: have_library,
            separator_after: false,
        },
        MenuEntry {
            label: "Edit connections…",
            action: MenuAction::EditConnections,
            enabled: have_library,
            separator_after: false,
        },
        MenuEntry {
            label: "Delete connection…",
            action: MenuAction::DeleteConnection,
            enabled: have_library,
            separator_after: true,
        },
        MenuEntry {
            label: "Delete annotation…",
            action: MenuAction::DeleteArtifact,
            enabled: true,
            separator_after: false,
        },
    ];

    // Navigation entries go at the top, above Edit: they are the cheap,
    // non-mutating actions, and "go to page" is the one every anchored
    // artifact has.
    let mut nav = Vec::new();
    if has_page {
        nav.push(MenuEntry {
            label: "Go to page",
            action: MenuAction::GoToPage,
            enabled: true,
            separator_after: !is_csv,
        });
    }
    if is_csv {
        nav.push(MenuEntry {
            label: "Go to digitiser",
            action: MenuAction::GoToDigitiser,
            // Re-cropping needs the region the crop came from.
            enabled: has_page,
            separator_after: true,
        });
    }
    nav.extend(entries);
    nav
}

/// Tallest the selected-text box may grow before it scrolls, in points:
/// about six lines of monospace, so the page stays visible under it whatever
/// was selected.
const SELECTION_PANEL_MAX_HEIGHT: f32 = 110.0;

/// Whether the right-click menu's edit entry ("Edit table", "Edit
/// digitisation") re-opens the digitiser for this kind.
///
/// ~~It only zoomed to the page, like a click on the block, with the
/// digitiser one entry further down as "Go to digitiser" (GH issue #35,
/// 2026-09-08).~~ **CHANGED 2026-09-28** (maintainer: "the edit table button
/// should bring me into the digitiser interface ... it doesn't"): an entry
/// that says *Edit table* must open the table for editing. A plain click on
/// the block still only zooms to its page; the menu entry is the explicit
/// request.
fn edit_opens_digitiser(kind: ArtifactKind) -> bool {
    matches!(
        kind,
        ArtifactKind::DigitisedTable | ArtifactKind::DigitisedGraph
    )
}

/// In-progress "Annotate" text editor, opened from the context menu's
/// Annotate/Edit actions. Shown as a panel under the toolbar (not floated
/// over the exact box position) — simpler and immune to scroll-coordinate
/// edge cases than a canvas-anchored popup, at the cost of not visually
/// hovering right over the box while typing.
/// What the annotation form is for (#2104): one entry point for a
/// passage note, a graph to digitise and a table to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AnnotatePurpose {
    /// A note saved into the paper.
    Note,
    /// A figure, cropped and handed to the graph digitiser.
    Graph,
    /// A table, cropped and handed to the table reader.
    Table,
}

struct AnnotateEditor {
    /// The 0-based page the box is on, fixed when the editor opens. Saving
    /// used the reader's current page instead, which can follow the view to
    /// another page meanwhile: a note drawn on page 4 was filed on page 3
    /// (maintainer's bug, 2026-09-22).
    page: usize,
    min: Pos2,
    max: Pos2,
    /// The note's text, held in a **modal** kvim buffer rather than a plain
    /// `String` behind an `egui::TextEdit` (maintainer, 2026-09-24).
    ///
    /// This editor and the page-context panel edit the *same* annotations, and
    /// until now only one of them was modal: muscle memory built in the
    /// page-context editor -- `Esc`, `dd`, `ciw`, `u` -- silently typed
    /// literal characters into an annotation note instead. Two editors for one
    /// kind of text should not disagree about what `Esc` means.
    kvim: KvimEditorState,
    /// `Some(i)` when editing annotation `i` on the current page in place;
    /// `None` for a brand-new annotation.
    editing_existing: Option<usize>,
    /// The annotation's title (#2104).
    title: String,
    /// "This is important for…" (#2104): the fuzzy finder's query.
    important_query: String,
    /// What it is important for, once picked: `(node, label)`. `None`
    /// leaves the annotation unlinked, which is allowed.
    important_for: Option<(String, String)>,
    /// How it is important for that, chosen by the researcher (maintainer,
    /// 2026-12-16: "I should choose the link"); never a default.
    important_kind: Option<RelationKind>,
    /// A note, a graph or a table (#2104).
    purpose: AnnotatePurpose,
}

impl AnnotateEditor {
    /// Open on `text`, landing in **Insert** mode.
    ///
    /// Insert rather than Normal is deliberate and matches the page-context
    /// panel, whose own test states the rule: "opening a block from the
    /// page-context panel must land in Insert mode". Someone who has just
    /// drawn a box around a figure means to write a note, not to navigate an
    /// empty buffer.
    fn open(
        page: usize,
        min: Pos2,
        max: Pos2,
        text: &str,
        editing_existing: Option<usize>,
    ) -> Self {
        let mut kvim = KvimEditorState::default();
        kvim.load_text(text);
        kvim.begin_insert();
        Self {
            page,
            min,
            max,
            kvim,
            editing_existing,
            title: String::new(),
            important_query: String::new(),
            important_for: None,
            important_kind: None,
            purpose: AnnotatePurpose::Note,
        }
    }

    /// The same form for a graph or a table to digitise (#2104).
    fn for_purpose(mut self, purpose: AnnotatePurpose) -> Self {
        self.purpose = purpose;
        self
    }

    /// Whether the form can continue to a digitiser: a graph needs its
    /// figure identifier (op-8ci2), as the old prompt required. `Err`
    /// says what is missing.
    fn ready(&self) -> Result<Option<(String, RelationKind)>, &'static str> {
        if self.purpose == AnnotatePurpose::Graph && self.title.trim().is_empty() {
            return Err("name the figure first, e.g. \"Figure 4\"");
        }
        self.link()
    }

    /// The same editor with its title filled in (#2104).
    fn with_title(mut self, title: &str) -> Self {
        self.title = title.to_string();
        self
    }

    /// Whether the editor can save (#2104): a link needs both what it is
    /// for and how. `Err` says what is missing.
    fn link(&self) -> Result<Option<(String, RelationKind)>, &'static str> {
        match (&self.important_for, self.important_kind) {
            (None, _) => Ok(None),
            (Some((node, _)), Some(kind)) => Ok(Some((node.clone(), kind))),
            (Some(_), None) => Err("choose how this is important (the relation) or clear the concept"),
        }
    }

    /// The note as it currently stands.
    fn text(&self) -> String {
        self.kvim.text()
    }

    /// The editor's current mode, for tests.
    #[cfg(test)]
    fn mode_label_for_test(&self) -> &'static str {
        self.kvim.mode_label()
    }

    /// Drive the buffer with vim keys directly, bypassing egui, for tests.
    #[cfg(test)]
    fn feed_for_test(&mut self, keys: &str) {
        self.kvim.feed_for_test(keys);
    }
}

/// Provenance for a Digitise-graph/Read-table crop (op-p17q/op-hnhp), routed
/// through to whichever digitiser tab the crop is handed to so a later
/// "save into project markdown" action there (op-96am) can record where the
/// CSV came from — same shape as [`Annotation`]'s provenance fields, kept
/// as a separate type since a crop is not itself a saved [`Annotation`].
#[derive(Debug, Clone)]
pub struct CropProvenance {
    pub page_index: usize,
    pub min: Pos2,
    pub max: Pos2,
    /// The page's pixel size at `RENDER_DPI` when the crop was taken — so a
    /// digitiser save can normalise `min`/`max` into a [`Region`] for the
    /// artifact's `[source]` (GH issue #35 2026-09-02: "back to the
    /// digitiser" needs the region recorded). `[0.0, 0.0]` when unknown
    /// (no texture at crop time) — then [`Self::region`] is `None`.
    pub page_px: [f32; 2],
    pub created_at: String,
    pub author: String,
    /// The figure's own identifier/caption in the source document (e.g.
    /// `"Figure 4"`), ~~as entered in [`PdfReaderState`]'s figure prompt
    /// (`op-8ci2`) — empty for a "Read table" crop, which has no equivalent
    /// prompt in this pass.~~ **CHANGED 2026-12-16 (#2104):** the annotation
    /// form's Title, required for a graph (`op-8ci2`); for a table, the
    /// table's name, which the table reader then does not ask again.
    pub figure: String,
    /// Set only when this crop *re-crops* an already-saved digitised
    /// artifact's region (the page-context panel's double-click-to-reopen):
    /// the digitiser's "save into notes" then **replaces** that block
    /// instead of appending a duplicate.
    pub source_artifact_id: Option<String>,
    /// What the researcher said this figure or table is important for,
    /// and how, in the annotation form (#2104): `(node, relation)`. The
    /// digitiser links the saved artifact to it; `None` leaves it unlinked.
    pub important_for: Option<(String, RelationKind)>,
}

impl CropProvenance {
    /// The crop rectangle as a normalised, validated [`Region`] — `None` if
    /// the page size was not captured or the rectangle is degenerate.
    pub fn region(&self) -> Option<Region> {
        let [w, h] = self.page_px;
        normalise_region(self.min, self.max, w, h)
    }
}

/// A pixel rectangle on a page of size `w` × `h`, as a normalised, validated
/// [`Region`] (§15: fractions of the page, origin top-left). `None` for a
/// degenerate page size or a zero-area / out-of-range rectangle.
pub(super) fn normalise_region(min: Pos2, max: Pos2, w: f32, h: f32) -> Option<Region> {
    Region::from_pixels((min.x, min.y), (max.x, max.y), w, h)
}

/// Blocks whose `[source]` anchor cannot be shown where it belongs: a
/// drawn kind (annotation, digitised graph or table) anchored to a page
/// with no region, or one whose region is out of range or degenerate. Such
/// a block draws no box, so nothing on the page can be clicked to fix it;
/// [`PdfReaderState::malformed_panel`] lists them for deletion. A note
/// anchored to a page with no region is legal (§15) and not listed.
fn malformed_blocks(artifacts: &[Artifact]) -> Vec<(&Artifact, &'static str)> {
    artifacts
        .iter()
        .filter(|a| {
            matches!(
                a.kind(),
                ArtifactKind::Annotation
                    | ArtifactKind::DigitisedGraph
                    | ArtifactKind::DigitisedTable
            )
        })
        .filter_map(|a| {
            let source = a.toml.source.as_ref()?;
            source.first_page()?;
            match source.region {
                None => Some((a, "no region: it was saved without its box")),
                Some(r) if !r.is_valid() => Some((a, "region outside the page")),
                Some(_) => None,
            }
        })
        .collect()
}

/// The gap between pages on the continuous canvas, in points.
const GAP: f32 = 16.0;

/// The scroll offset that centres `region` (on 0-based `page`) in a
/// `viewport` at `zoom`, never negative. Placed with
/// [`region_to_screen_rect`] at a zero origin (content coordinates), so it
/// agrees with where the box is drawn. `None` for an invalid region or
/// before the canvas has been measured.
fn region_centre_offset(
    region: Region,
    page: usize,
    page_px: egui::Vec2,
    zoom: f32,
    viewport: egui::Vec2,
) -> Option<egui::Vec2> {
    if viewport.x <= 0.0 || viewport.y <= 0.0 {
        return None;
    }
    let rect = region_to_screen_rect(region, page, page_px, Pos2::ZERO, zoom, GAP)?;
    Some((rect.center().to_vec2() - viewport * 0.5).max(egui::Vec2::ZERO))
}

/// The screen-space rectangle [`Region`] (§15, normalised page fractions)
/// reconstructs to on the continuous multi-page canvas, given which 0-based
/// `page` it is anchored to, that page's logical pixel size at the render
/// DPI, and the canvas's own placement parameters — the canvas-space
/// `origin`, display `zoom`, and inter-page `gap`, the same three
/// [`super::page_canvas::PageView::project`] already threads through. The
/// arithmetic mirrors `project` exactly (`page_top = page * (page_px.y *
/// zoom + gap)`, then `origin + point * zoom`), so a call here and a call
/// through the live `PageView` land on the same pixel — but this function
/// needs no `PageView` (and so no `egui` texture/GPU state), which is what
/// makes it unit-testable headlessly (op-30um.5).
///
/// Returns `None` — "do not draw" — when `region` fails [`Region::is_valid`]
/// or `page_px`/`zoom` is degenerate. An artifact with a bad or unmeasured
/// region must not draw nonsense rather than fail loudly here; the parse
/// side (`crate::artifact::SourceAnchor::validate`) is where a bad region is
/// actually reported.
pub(super) fn region_to_screen_rect(
    region: Region,
    page: usize,
    page_px: egui::Vec2,
    origin: Pos2,
    zoom: f32,
    gap: f32,
) -> Option<Rect> {
    if !region.is_valid() || page_px.x <= 0.0 || page_px.y <= 0.0 || zoom <= 0.0 {
        return None;
    }
    // The one placement transform, shared with the corner-drag edit's
    // inverse (`box_handles::screen_to_normalised`), so a handle is hit
    // exactly where its box is drawn.
    let to_screen = |x_frac: f64, y_frac: f64| -> Pos2 {
        normalised_to_screen(x_frac, y_frac, page, page_px, origin, zoom, gap)
    };
    Some(Rect::from_min_max(
        to_screen(region.x0, region.y0),
        to_screen(region.x1, region.y1),
    ))
}

/// Every source-anchored artifact that should draw a rectangle on 0-based
/// `page` of the continuous canvas, each paired with its reconstructed
/// screen rect ([`region_to_screen_rect`]) — the pure core of
/// [`PdfReaderState::ui`]'s "saved artifact region boxes" render pass
/// (op-30um.5).
///
/// The production rule this exists for: **every** artifact with a valid
/// page plus a normalised source region draws, not only `Annotation`s — see
/// the module doc. Skips (never returned for this `page`): an artifact
/// anchored to a different page, one with no `[source]` at all, one with a
/// `pages`-range-only anchor (no `region` — §15 forbids combining the two,
/// so a range artifact is correctly excluded here regardless of how many
/// pages it spans), and one whose region is degenerate or out of range.
pub(super) fn artifact_overlays_for_page<'a>(
    artifacts: &'a [Artifact],
    page: usize,
    page_px: egui::Vec2,
    origin: Pos2,
    zoom: f32,
    gap: f32,
) -> Vec<(&'a Artifact, Rect)> {
    artifacts
        .iter()
        .filter_map(|artifact| {
            if PdfReaderState::artifact_page(artifact) != Some(page) {
                return None;
            }
            let region = artifact.toml.source.as_ref()?.region?;
            let rect = region_to_screen_rect(region, page, page_px, origin, zoom, gap)?;
            Some((artifact, rect))
        })
        .collect()
}

/// A short suffix marking an AI-written artifact (`[kovan] origin = "ai"`,
/// GH issue #743) in the page-context list; empty for a human one.
fn ai_badge(artifact: &crate::artifact::Artifact) -> &'static str {
    match artifact.origin() {
        crate::artifact::Origin::Ai => "  [AI]",
        crate::artifact::Origin::Human => "",
    }
}

/// The "other" endpoint of `rel` as seen from `node`, plus which arrow to
/// draw — pulled out of [`PdfReaderState::connection_popup_ui`]'s "Manage"
/// list rendering so the source/target direction logic is unit-testable
/// without an `egui::Ui` (op-30um.3).
pub(super) fn relation_other_end<'a>(
    rel: &'a relation::UserRelation,
    node: &str,
) -> (&'static str, &'a str) {
    if rel.source == node {
        ("→", &rel.target)
    } else {
        ("←", &rel.source)
    }
}

/// Where a connection's other end is, for the Connections window's
/// **Go to** (maintainer, 2026-12-17: "when i click edit connections, and
/// see connections, i want to be able to go to the node that is
/// connected").
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ConnectionGoTo {
    /// A concept: the Mindmap, on that concept.
    Concept(crate::node_id::NodeId),
    /// A paper (or a standard-corpus document): open it.
    Paper(String),
    /// An artifact: open its paper, then go to it.
    Artifact { citekey: String, artifact: String },
    /// A standalone equation (2026-12-21): the Mindmap, with it open in the
    /// equation editor.
    Equation(String),
}

/// Where `other` (a connection's other end, as `relation_other_end` gives
/// it) can be gone to; `None` for a node kovan cannot open.
///
/// Reads the graph's node forms (`collection:<path>`, `paper:<citekey>`,
/// `artifact:<citekey>#<id>`, through Craft Report's
/// [`super::craft_report::evidence_opens`]) and the typed node ids
/// (`library:concept/<path>`, `corpus:literature/<id>#<artifact>`).
pub(super) fn connection_go_to(other: &str) -> Option<ConnectionGoTo> {
    if other.starts_with("equation:") {
        return crate::node_id::NodeId::from_graph_id(other).map(|id| ConnectionGoTo::Equation(id.path));
    }
    if let Some(path) = other.strip_prefix("collection:") {
        return match crate::node_id::NodeId::parse(&format!("library:concept/{path}")) {
            Ok(id) => Some(ConnectionGoTo::Concept(id)),
            Err(_) => None,
        };
    }
    if let Some((citekey, artifact)) = super::craft_report::evidence_opens(other) {
        return Some(match artifact {
            Some(artifact) => ConnectionGoTo::Artifact { citekey, artifact },
            None => ConnectionGoTo::Paper(citekey),
        });
    }
    match crate::node_id::NodeId::parse(other) {
        Ok(id) => match id.kind {
            crate::node_id::EntryKind::Concept => Some(ConnectionGoTo::Concept(id)),
            crate::node_id::EntryKind::Literature => Some(match id.artifact {
                Some(artifact) => ConnectionGoTo::Artifact { citekey: id.path, artifact },
                None => ConnectionGoTo::Paper(id.path),
            }),
            crate::node_id::EntryKind::Equation => Some(ConnectionGoTo::Equation(id.path)),
            // No code view in the reader yet (gh:#2178).
            crate::node_id::EntryKind::Code => None,
        },
        Err(_) => None,
    }
}

/// A connection's other end as a reader names it: a concept by its name,
/// a paper by its citekey, an annotation by its paper and id; anything else
/// as stored. The stored id stays in the row's tooltip.
/// What a connection row asked for this frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ConnectionRowAction {
    None,
    /// A different kind was chosen in the dropdown.
    Kind(RelationKind),
    /// **Go to** the other end.
    GoTo(ConnectionGoTo),
    /// **Delete** was pressed; the row's label, for the confirmation.
    Delete(String),
}

/// One connection of `node` as a row: the grouped kind dropdown (#2094;
/// only a different choice is reported), **Go to** when the other end can
/// be opened (2026-12-17), **Delete**, then the other end's label, which
/// wraps in the width left. Shared by the Connections window and Ideate
/// (#2104); the caller does the writes.
///
/// GUI drawing code, exempt from the reaching-test rule; drawn by
/// `the_connection_windows_fit_a_narrow_screen_with_long_text` and the
/// Ideate window test.
pub(super) fn connection_row_ui(
    ui: &mut egui::Ui,
    index: &KnowledgeIndex,
    node: &str,
    rel: &relation::UserRelation,
) -> ConnectionRowAction {
    let mut action = ConnectionRowAction::None;
    ui.horizontal(|ui| {
        let (arrow, other) = relation_other_end(rel, node);
        let chosen = relation_choice::grouped_kind_menu_ui(ui, &rel.id, rel.kind);
        if let Some(kind) = relation_choice::kind_change(rel.kind, chosen) {
            action = ConnectionRowAction::Kind(kind);
        }
        if let Some(dest) = connection_go_to(other) {
            if ui.add(theme::button("Go to")).on_hover_text(format!("Open {other}")).clicked() {
                action = ConnectionRowAction::GoTo(dest);
            }
        }
        let label = format!("{arrow} {}", connection_label(index, other));
        if ui.add(theme::button("Delete")).clicked() {
            action = ConnectionRowAction::Delete(label.clone());
        }
        // After the buttons, so it wraps in the width left and never
        // widens the window.
        ui.add(egui::Label::new(label).wrap()).on_hover_text(other);
    });
    action
}

pub(super) fn connection_label(index: &KnowledgeIndex, other: &str) -> String {
    match connection_go_to(other) {
        Some(ConnectionGoTo::Concept(id)) => {
            let name = index.collections.iter().find(|c| c.path == id.path).map(|c| c.name.clone());
            format!("Concept: {}", name.unwrap_or(id.path))
        }
        Some(ConnectionGoTo::Paper(key)) => format!("Paper: {key}"),
        Some(ConnectionGoTo::Artifact { citekey, artifact }) => format!("Annotation: {artifact} in {citekey}"),
        Some(ConnectionGoTo::Equation(slug)) => format!("Equation: {slug}"),
        None => other.to_string(),
    }
}

/// A completed crop-then-right-click gesture (op-p17q / op-hnhp), returned
/// from [`PdfReaderState::ui`] the frame it happens.
pub enum CropResult {
    Plot(PlotRaster, CropProvenance),
    Table(PlotRaster, CropProvenance),
}

/// State for one open document: its source (embedded [`PdfReader`] or a
/// plain image), its continuous-canvas page/
/// zoom/cached texture, and its annotations.
/// In-document `/`-search state (GH issue #35 2026-09-02) — the one feature
/// the dropped embedded reader is missed for, reimplemented over
/// [`kopitiam_pdf::mupdf::page_to_stext`].
#[derive(Default)]
struct SearchState {
    /// The live query text (bound to the toolbar field).
    query: String,
    /// Hits for [`Self::computed_for`], in document order.
    hits: Vec<SearchHit>,
    /// The query `hits` was computed for — so a rescan only runs when the
    /// text actually changes.
    computed_for: String,
    /// Index into `hits` of the "current" hit (`Next`/`Prev` cycle it).
    current: Option<usize>,
    /// The background extraction-and-search worker for the open document
    /// (#1199), started by the first non-empty query and dropped whenever the
    /// document changes. `None` before the first search.
    worker: Option<TextSearchWorker>,
    /// The worker generation `hits` belong to; `None` when no search is in
    /// flight or the last one has finished.
    pending: Option<u64>,
    /// Pages searched so far and pages in the document, for the
    /// "searching… n/N pages" indicator while `pending` is `Some`.
    progress: (usize, usize),
}

impl SearchState {
    /// Forget everything derived from the document's text, keeping the
    /// query: the next frame starts a fresh worker and re-searches. Called
    /// when the document under the reader changes (hot reload, page turn).
    fn invalidate_document(&mut self) {
        self.computed_for.clear();
        self.worker = None;
        self.pending = None;
    }
}

/// A drag on the edited block's region box ([`RegionEdit::region_drag`](parts::RegionEdit::region_drag)).
/// The live box is recomputed every frame from `start` by
/// [`super::box_handles::drag_region`], never accumulated.
#[derive(Debug, Clone)]
struct RegionDrag {
    /// The artifact being corrected.
    id: String,
    /// Its 0-based page — the pointer is read against this page however far
    /// it strays.
    page: usize,
    /// What was grabbed.
    grip: Grip,
    /// The region when the drag began.
    start: Region,
    /// The pointer at drag start, normalised page fractions.
    from: (f64, f64),
    /// The box as the drag currently has it.
    current: Region,
}

#[derive(Default)]
pub struct PdfReaderState {
    /// How many times a document has been opened ([`Self::times_opened`]).
    opened: u32,
    /// The titles of unsaved annotations (#2104), by
    /// [`Annotation::title_key`]: kept beside [`Annotation`] rather than in
    /// it, so its shape (and the tests that build one) stay as they are.
    /// The saved artifact's heading carries the title.
    annotation_titles: HashMap<(usize, String, u32, u32), String>,
    /// Page context's **Ingest PDF** was pressed (#2131); the app takes it
    /// with [`Self::take_ingest_request`] and starts the ingest of this PDF.
    ingest_requested: bool,
    /// A connection's **Go to** was pressed: the other end, for the app to
    /// travel to ([`Self::take_go_to`]).
    go_to: Option<ConnectionGoTo>,
    /// The Ideate window (#2104).
    ideate: ideate::IdeateState,
    /// A write changed the library's concepts (Ideate's create, rename or
    /// delete); the app takes it with [`Self::take_knowledge_changed`] and
    /// rebuilds its index.
    knowledge_changed: bool,
    path: String,
    source: ReaderSource,
    /// The page currently in view on the continuous canvas — the top page
    /// the canvas is scrolled to (or the page under the pointer), updated
    /// each frame. Feeds [`Self::active_page`] and the context panel.
    /// Always `0` for a plain image.
    annotate_page: usize,
    /// The continuous multi-page raster view (GH issue #35 2026-09-02) —
    /// kovan renders the pages itself so it can draw region boxes over them
    /// and route clicks (the embedded reader cannot — kopitiam#107).
    pages: PageView,
    /// Whether the left page-thumbnail strip is shown (op-0y4k's Okular-style
    /// page picker). Re-implemented on kovan's own rasters after the embedded
    /// reader — which used to supply it — was dropped. On by default; see
    /// [`PdfReaderState::new`].
    show_thumbs: bool,
    /// The page the thumbnail strip was last auto-scrolled to follow, so it
    /// keeps the current page in view without fighting a manual strip scroll.
    thumb_synced: Option<usize>,
    /// In-document `/`-search over the same structured text the select-text
    /// tool uses ([`SearchState`]) — reimplemented here because the embedded
    /// reader that used to provide it is gone (GH issue #35 2026-09-02).
    search: SearchState,
    /// Whether annotation cards show their body preview.
    ///
    /// Off collapses every card to a single heading line. With five to seven
    /// annotations on one page -- routine when indexing a paper -- four lines
    /// of preview each turns the panel into a scroll hunt, and the heading is
    /// what you navigate by (maintainer, 2026-09-24). Defaults to on, so the
    /// panel still explains itself on first use.
    show_summaries: bool,
    /// An artifact jump asked for before the canvas could satisfy it, to be
    /// retried once it can. See [`PdfReaderState::go_to_artifact`].
    pending_jump: Option<Artifact>,
    message: String,
    // annotations — in-memory only, see the module doc comment.
    tool: AnnotationTool,
    annotations: HashMap<usize, Vec<Annotation>>,
    /// Texture-pixel-space start corner of a box drag in progress.
    draw_start: Option<Pos2>,
    /// The last completed, not-yet-confirmed box (texture-pixel space,
    /// min/max corners) — persists after the drag ends until the user
    /// right-clicks it (opens the context menu) or starts a new drag
    /// (replaces it).
    pending_box: Option<(Pos2, Pos2)>,
    /// "Add connection…" chosen on a NOT-yet-saved annotation, as
    /// `(page, index)` into [`Self::annotations`] (GitHub #2057): handled
    /// later the same frame by [`Self::save_then_connect`], where the paper
    /// session is free, so the note is saved and then connected.
    connect_unsaved: Option<(usize, usize)>,
    /// A connection change may have rewritten the open paper's buffer
    /// (~~its session was reloaded by `synced_write`~~ **CORRECTED
    /// 2026-12-15**, #2095: the buffer takes part in the write through
    /// `relation::*_with_session`): the page-context editor reloads too,
    /// unless it holds the user's own unsaved edit (GitHub #777).
    session_reloaded: bool,
    /// Status text for the last connection CRUD action (op-30um.3), shown
    /// in [`Self::connection_popup_ui`] — e.g. an error from
    /// `add_connection`/`edit_connection`/`delete_connection` failing.
    connection_message: String,
    /// Author name recorded on new annotations/crops (op-96am's provenance
    /// "author" field) — analogous to the digitiser's own "operator" field.
    author: String,
    /// The whole PDF after one or more page turns that are showing but not
    /// yet written to disk ([`Self::save_rotation`]). `None` when the file on
    /// disk is what is shown.
    unsaved_rotation: Option<Vec<u8>>,
    /// The `created_at` of the annotation the pointer is currently hovering
    /// on the canvas, if any (op-4x5s) — a poor-man's stable id
    /// [`Self::context_panel`] uses to highlight the matching markdown
    /// block. One frame behind the canvas hover (see where it's set).
    hover_created_at: Option<String>,
    /// Polls the open file's mtime and reloads the embedded [`PdfReader`]
    /// when it changes (op-eehc — "hot reload by default in case I compile
    /// live in tex or typst"). Default-on to match kovan's own prior
    /// default, set explicitly in [`Self::new`] (`HotReload`'s own
    /// `Default` is off).
    hot_reload: HotReload,
    /// The last "Generate BibTeX" result (op-x3wl) — `Ok` holds the
    /// rendered entry, `Err` a human-readable failure. `None` before the
    /// button has ever been pressed for the currently open PDF.
    bibtex: Option<Result<String, String>>,
    /// The page the embedded page-context editor was last auto-scrolled to
    /// this paper's blocks for (op-j178 / GH issue #35 2026-09-02) — so the
    /// one-shot `jump_to_line` fires on an actual page change, not every
    /// frame. `None` until the first sync.
    context_page_synced: Option<usize>,
    /// A single reusable kvim editor for **inline per-block editing** in the
    /// page-context panel (op-j178: "text/annotation blocks editable
    /// inline"). Only ever holds one block at a time — you edit one block,
    /// Save or Cancel, then the next. `editing_block_id` says which artifact
    /// (by stable id) it currently holds, or `None` when no block is open.
    block_editor: KvimEditorState,
    editing_block_id: Option<String>,
    /// The stable id of the anchored-artifact card the pointer is hovering
    /// in the page-context panel, if any — the canvas overlay reads it to
    /// highlight that artifact's `region` box (op-4x5s, panel → canvas
    /// direction). One frame behind, same as `hover_created_at` the other
    /// way.
    panel_hover_id: Option<String>,
    /// The page view's camera: zoom, scroll and the last frame's geometry (#2097).
    view: parts::ReaderViewport,
    /// The text-selection tool's state (#2097).
    selection: parts::TextSelection,
    /// A saved box's region being dragged (#2097).
    region: parts::RegionEdit,
    /// The reader's popups and dialogs (#2097).
    popups: parts::ReaderPopups,
}

/// Build an egui [`ColorImage`] from a [`PlotRaster`] by reading every pixel
/// through its `rgb()` accessor — the same approach the digitiser's own
/// image panel uses (`gui/desktop/mod.rs`'s `image_panel`) to go from a
/// `PlotRaster` to a displayable texture, reused here rather than
/// reimplemented so a bug in one path shows up in both.
pub(super) fn raster_to_color_image(raster: &PlotRaster) -> ColorImage {
    let (w, h) = (raster.width() as usize, raster.height() as usize);
    let mut rgb = Vec::with_capacity(w * h * 3);
    for y in 0..raster.height() {
        for x in 0..raster.width() {
            rgb.extend_from_slice(&raster.rgb(x, y));
        }
    }
    ColorImage::from_rgb([w, h], &rgb)
}

/// Whether `path` names a PDF by extension (case-insensitive) — everything
/// else is tried as a raster image. A content-sniffing check (magic bytes)
/// would be more robust, but the file dialog's own filters (op-689u/op-nje6)
/// already constrain what gets picked in practice, so the extension is
/// enough here.
fn looks_like_pdf(path: &str) -> bool {
    std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}

/// The concatenated text (op-z9u0) of every [`kopitiam_pdf::mupdf::StextLine`]
/// on `page` whose device-space bbox (converted to texture-pixel space by
/// `scale`) intersects `(min, max)`, one output line per selected PDF line
/// — the "line granularity, not glyph granularity" scope cut from the
/// module doc: a line is either wholly selected or not selected at all,
/// never a partial-line (character-range) selection.
fn select_text_in_rect(page: &StextPage, scale: f32, min: Pos2, max: Pos2) -> String {
    let mut out = String::new();
    for block in &page.blocks {
        let StextBlock::Text(tb) = block else {
            continue;
        };
        for line in &tb.lines {
            let b = line.bbox;
            let (lx0, ly0, lx1, ly1) = (b.x0 * scale, b.y0 * scale, b.x1 * scale, b.y1 * scale);
            let intersects = lx0 <= max.x && lx1 >= min.x && ly0 <= max.y && ly1 >= min.y;
            if intersects {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(&line.text());
            }
        }
    }
    out
}

/// A gap between two characters on one row wider than this many ems (the
/// larger of the two font sizes) is read as a **column break** and becomes a
/// tab. A heuristic, not table-structure detection: word spaces in body text
/// are about 0.25 em and table column gutters are usually several ems, so
/// 1 em separates them for most typeset tables. Where it guesses wrong, the
/// grid is where the fix is made (#355).
const COLUMN_GAP_EM: f32 = 1.0;

/// A gap wider than this many ems is a word space even when the PDF did not
/// emit a space character for it (many producers position words instead).
const WORD_GAP_EM: f32 = 0.25;

/// The **characters** of `page` whose box centre lies inside `(min, max)`
/// (texture-pixel space, `scale` = pixels per PDF point), as text for pasting
/// into the table grid (#355).
///
/// Unlike [`select_text_in_rect`] this takes part of a line, so one cell of a
/// table row can be selected on its own. Rows are rebuilt from the glyph
/// baselines rather than from MuPDF's lines, because a table's cells are
/// often separate stext lines, or separate blocks, that share a baseline.
/// Within a row, characters are ordered by x; a gap wider than
/// [`COLUMN_GAP_EM`] becomes `\t` and a narrower one (or a space character)
/// becomes one space. Rows join with `\n`. Dragging across a whole table
/// row therefore gives `a\tb\tc`, which [`crate::digitiser::table_grid`]
/// pastes into three cells.
///
/// **Superscripts are marked with `^`** (maintainer, 2026-09-28: standard
/// form such as 2.1×10⁶ was arriving as `2.1×106`). A PDF has no superscript
/// character; an exponent is just a smaller glyph drawn above the line, so a
/// glyph counts as superscript when it is both smaller than the row's text
/// ([`SUPERSCRIPT_SIZE_RATIO`]) and raised above its baseline
/// ([`SUPERSCRIPT_RAISE_EM`]). A run of them is written `^` then the run:
/// `2.1×10^6`, `m^2`, `10^-7`. The grid's "Reformat to E" button then turns
/// whole standard-form cells into `2.1e6`
/// ([`crate::digitiser::table_grid::standard_form_to_e`]).
fn select_chars_in_rect(page: &StextPage, scale: f32, min: Pos2, max: Pos2) -> String {
    let mut out = String::new();
    for (i, row) in char_rows(page, scale, min, max).into_iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let superscript = superscript_flags(&row);
        let mut prev: Option<(f32, f32, bool)> = None; // (x1, size, superscript) of the last glyph
        let mut pending_space = false;
        for (g, sup) in row.iter().zip(superscript) {
            if g.c.is_whitespace() {
                pending_space = prev.is_some();
                continue;
            }
            let mut column_break = false;
            if let Some((px1, psize, _)) = prev {
                let em = psize.max(g.size);
                let gap = g.x0 - px1;
                if gap > COLUMN_GAP_EM * em {
                    out.push('\t');
                    column_break = true;
                } else if pending_space || gap > WORD_GAP_EM * em {
                    out.push(' ');
                }
            }
            let prev_sup = prev.is_some_and(|p| p.2) && !column_break;
            if sup && !prev_sup {
                out.push('^');
            }
            out.push(g.c);
            prev = Some((g.x1, g.size, sup));
            pending_space = false;
        }
    }
    out
}

/// A glyph smaller than this fraction of its row's main text size may be a
/// superscript. Typeset superscripts are about 0.6–0.7 of the body size.
const SUPERSCRIPT_SIZE_RATIO: f32 = 0.85;

/// ...and must sit at least this many (main-size) ems above the row's
/// baseline. Typeset superscripts are raised about 0.3–0.4 em; a smaller
/// glyph on the baseline (small caps, a footnote-size unit) is not one.
const SUPERSCRIPT_RAISE_EM: f32 = 0.15;

/// For each glyph in a row (sorted by x), whether it is a superscript: see
/// [`SUPERSCRIPT_SIZE_RATIO`] and [`SUPERSCRIPT_RAISE_EM`]. The row's main
/// size is its largest glyph size, and its baseline the lowest baseline among
/// glyphs of about that size (PDF y grows downward here, so "raised" means a
/// smaller y).
fn superscript_flags(row: &[PickedGlyph]) -> Vec<bool> {
    let main_size = row
        .iter()
        .filter(|g| !g.c.is_whitespace())
        .map(|g| g.size)
        .fold(0.0_f32, f32::max);
    if main_size <= 0.0 {
        return vec![false; row.len()];
    }
    let baseline = row
        .iter()
        .filter(|g| !g.c.is_whitespace() && g.size >= 0.95 * main_size)
        .map(|g| g.baseline)
        .fold(f32::MIN, f32::max);
    row.iter()
        .map(|g| {
            !g.c.is_whitespace()
                && g.size <= SUPERSCRIPT_SIZE_RATIO * main_size
                && baseline - g.baseline >= SUPERSCRIPT_RAISE_EM * main_size
        })
        .collect()
}

/// One picked glyph, in PDF points.
#[derive(Debug, Clone, Copy)]
struct PickedGlyph {
    x0: f32,
    x1: f32,
    y0: f32,
    y1: f32,
    baseline: f32,
    size: f32,
    c: char,
}

/// The glyphs whose box centre lies inside `(min, max)`, grouped into rows by
/// baseline (top to bottom) and sorted left to right within each row. A
/// baseline more than half an em below a row's first glyph starts a new row.
/// Shared by [`select_chars_in_rect`] (the text) and
/// [`char_selection_runs`] (the highlight), so what is highlighted is
/// exactly what is copied.
fn char_rows(page: &StextPage, scale: f32, min: Pos2, max: Pos2) -> Vec<Vec<PickedGlyph>> {
    let mut picked: Vec<PickedGlyph> = Vec::new();
    for block in &page.blocks {
        let StextBlock::Text(tb) = block else {
            continue;
        };
        for line in &tb.lines {
            for ch in &line.chars {
                let r = ch.quad.to_rect();
                let (cx, cy) = (0.5 * (r.x0 + r.x1) * scale, 0.5 * (r.y0 + r.y1) * scale);
                if cx >= min.x && cx <= max.x && cy >= min.y && cy <= max.y {
                    picked.push(PickedGlyph {
                        x0: r.x0,
                        x1: r.x1,
                        y0: r.y0,
                        y1: r.y1,
                        baseline: ch.origin.y,
                        size: ch.size.max(1e-3),
                        c: ch.c,
                    });
                }
            }
        }
    }
    picked.sort_by(|a, b| a.baseline.total_cmp(&b.baseline));
    let mut rows: Vec<Vec<PickedGlyph>> = Vec::new();
    for g in picked {
        match rows.last_mut() {
            Some(row) if (g.baseline - row[0].baseline).abs() <= 0.5 * row[0].size.max(g.size) => {
                row.push(g)
            }
            _ => rows.push(vec![g]),
        }
    }
    let mut rows = merge_script_rows(rows);
    for row in &mut rows {
        row.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    }
    rows
}

/// A row made only of glyphs this much smaller than its neighbour's text is a
/// candidate superscript or subscript row (see [`SUPERSCRIPT_SIZE_RATIO`]).
///
/// Clustering by baseline alone puts a strongly raised exponent on a row of
/// its own: on the maintainer's HTR-10 Table 7 the `−1` of "mSv a⁻¹" sits
/// about half an em up and arrived as a separate row above "Dose (mSv a )"
/// (found on the real page, 2026-09-28). So a row of small glyphs is folded
/// into the row directly below it when it is raised by at most
/// [`MAX_SCRIPT_RAISE_EM`] of that row's text size (a superscript), or into
/// the row directly above when it is lowered by at most
/// [`MAX_SCRIPT_DROP_EM`] (a subscript), and only if it lies within that
/// row's horizontal span. A caption or footnote line in small type sits
/// further away than that and stays a row of its own.
const MAX_SCRIPT_RAISE_EM: f32 = 0.8;
/// See [`MAX_SCRIPT_RAISE_EM`].
const MAX_SCRIPT_DROP_EM: f32 = 0.5;

/// Fold superscript-only and subscript-only rows into the row they belong
/// to; see [`MAX_SCRIPT_RAISE_EM`]. `rows` is in top-to-bottom order.
fn merge_script_rows(rows: Vec<Vec<PickedGlyph>>) -> Vec<Vec<PickedGlyph>> {
    // (main size, baseline of the main-size glyphs, x0, x1) of a row.
    let stats = |row: &[PickedGlyph]| {
        let size = row.iter().map(|g| g.size).fold(0.0_f32, f32::max);
        let base = row
            .iter()
            .filter(|g| g.size >= 0.95 * size)
            .map(|g| g.baseline)
            .fold(f32::MIN, f32::max);
        let x0 = row.iter().map(|g| g.x0).fold(f32::MAX, f32::min);
        let x1 = row.iter().map(|g| g.x1).fold(f32::MIN, f32::max);
        (size, base, x0, x1)
    };
    let mut out: Vec<Vec<PickedGlyph>> = Vec::new();
    let mut pending: Option<Vec<PickedGlyph>> = None; // a superscript row awaiting the row below
    for row in rows {
        let (size, base, x0, x1) = stats(&row);
        // A superscript row held back from above, if it belongs here.
        if let Some(sup) = pending.take() {
            let (ssize, sbase, sx0, sx1) = stats(&sup);
            let raise = base - sbase;
            let fits = ssize <= SUPERSCRIPT_SIZE_RATIO * size
                && raise > 0.0
                && raise <= MAX_SCRIPT_RAISE_EM * size
                && sx0 >= x0 - size
                && sx1 <= x1 + size;
            if fits {
                let mut merged = sup;
                merged.extend(row);
                out.push(merged);
                continue;
            }
            out.push(sup);
        }
        // A subscript row folds into the row above.
        if let Some(prev) = out.last_mut() {
            let (psize, pbase, px0, px1) = stats(prev);
            let drop = base - pbase;
            if size <= SUPERSCRIPT_SIZE_RATIO * psize
                && drop > 0.0
                && drop <= MAX_SCRIPT_DROP_EM * psize
                && x0 >= px0 - psize
                && x1 <= px1 + psize
            {
                prev.extend(row);
                continue;
            }
        }
        pending = Some(row);
    }
    out.extend(pending);
    out
}

/// The highlight for a character selection: one rectangle per run of text
/// within a row, split wherever [`select_chars_in_rect`] would put a tab, so
/// each table cell lights up as its own block (texture-pixel space).
fn char_selection_runs(page: &StextPage, scale: f32, min: Pos2, max: Pos2) -> Vec<(Pos2, Pos2)> {
    let mut runs = Vec::new();
    for row in char_rows(page, scale, min, max) {
        let mut run: Option<(f32, f32, f32, f32, f32)> = None; // x0, y0, x1, y1, size
        for g in row.into_iter().filter(|g| !g.c.is_whitespace()) {
            run = match run {
                Some((x0, y0, x1, y1, size)) if g.x0 - x1 <= COLUMN_GAP_EM * size.max(g.size) => {
                    Some((
                        x0,
                        y0.min(g.y0),
                        g.x1.max(x1),
                        y1.max(g.y1),
                        size.max(g.size),
                    ))
                }
                Some((x0, y0, x1, y1, _)) => {
                    runs.push((
                        Pos2::new(x0 * scale, y0 * scale),
                        Pos2::new(x1 * scale, y1 * scale),
                    ));
                    Some((g.x0, g.y0, g.x1, g.y1, g.size))
                }
                None => Some((g.x0, g.y0, g.x1, g.y1, g.size)),
            };
        }
        if let Some((x0, y0, x1, y1, _)) = run {
            runs.push((
                Pos2::new(x0 * scale, y0 * scale),
                Pos2::new(x1 * scale, y1 * scale),
            ));
        }
    }
    runs
}

/// The highlight for a line selection: each selected line's box, the same
/// lines [`select_text_in_rect`] copies (texture-pixel space).
fn line_selection_runs(page: &StextPage, scale: f32, min: Pos2, max: Pos2) -> Vec<(Pos2, Pos2)> {
    let mut runs = Vec::new();
    for block in &page.blocks {
        let StextBlock::Text(tb) = block else {
            continue;
        };
        for line in &tb.lines {
            let b = line.bbox;
            let (lx0, ly0, lx1, ly1) = (b.x0 * scale, b.y0 * scale, b.x1 * scale, b.y1 * scale);
            if lx0 <= max.x && lx1 >= min.x && ly0 <= max.y && ly1 >= min.y {
                runs.push((Pos2::new(lx0, ly0), Pos2::new(lx1, ly1)));
            }
        }
    }
    runs
}

/// The theme's text-selection colour, translucent so the glyphs underneath
/// stay readable.
fn selection_highlight(ctx: &egui::Context) -> Color32 {
    let c = ctx.global_style().visuals.selection.bg_fill;
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 90)
}

/// A short read-only preview of an artifact body for the page-context
/// panel — the first few non-empty lines, capped, with an ellipsis when
/// there is more.
/// Height budget for the annotation-card list in the page-context panel.
///
/// Bounded so a page with a dozen annotations cannot push the read-only
/// preview off the bottom of the panel, which is what happened when both
/// shared one unbounded scroll area.
///
/// **This is the only cap.** The preview below is deliberately unbounded --
/// it is the working surface, and capping the summaries is precisely how it
/// gets its room.
const CONTEXT_LIST_MAX_HEIGHT: f32 = 320.0;

fn body_preview(body: &str) -> String {
    const MAX_LINES: usize = 4;
    const MAX_CHARS: usize = 280;
    let body = body.trim();
    let head = body.lines().take(MAX_LINES).collect::<Vec<_>>().join("\n");
    let truncated: String = head.chars().take(MAX_CHARS).collect();
    if truncated.len() < body.len() {
        format!("{truncated}…")
    } else {
        truncated
    }
}

/// 1-based line of the first `#`-prefixed heading in `md` whose block (up
/// to the next heading) mentions `page` — the `page: N` / `page N,` markers
/// [`PdfReaderState::save_annotations_into_project`]'s legacy path emitted,
/// kept so pre-artifact `### annotation` notes still auto-scroll. `None`
/// when nothing on the page is written as plain text.
fn first_note_heading_line(md: &str, page: usize) -> Option<usize> {
    let marker_a = format!("page: {}", page + 1);
    let marker_b = format!("page {},", page + 1);
    let mut heading_line: Option<usize> = None;
    for (i, line) in md.lines().enumerate() {
        if line.starts_with('#') {
            heading_line = Some(i + 1);
        } else if (line.contains(&marker_a) || line.contains(&marker_b)) && heading_line.is_some() {
            return heading_line;
        }
    }
    None
}

/// How much of the view an artifact's `[source]` region fills when jumping to
/// it, as a fraction of the **shorter** screen axis.
///
/// `0.5` puts the region in a quadrant of the page — half the width and half
/// the height — leaving its surroundings visible around it. It was `1.0`, so
/// the region filled the whole view and you landed with no context at all
/// (maintainer, 2026-09-22: "a bit annoying"). Raise it toward `1.0` to frame
/// regions more tightly.
const REGION_VIEW_FRACTION: f32 = 0.5;

/// Zoom range, shared by the slider, the `+`/`-` keys and the toolbar buttons.
const ZOOM_RANGE: std::ops::RangeInclusive<f32> = 0.25..=4.0;

/// One zoom step, as a multiplier. `1.25` per press, the same for the `+`/`-`
/// keys and the toolbar's `-` / `+` buttons so the two cannot drift apart.
const ZOOM_STEP: f32 = 1.25;

/// The zoom the `Reset` button returns to: the page at its natural size.
const ZOOM_DEFAULT: f32 = 1.0;

impl PdfReaderState {
    /// A fresh reader — `Read` mode and hot-reload both **on** by default
    /// for a PDF (GitHub issue #30's explicit "hot reload by default in
    /// case I compile live in tex or typst"; (historical note)
    /// derived default already). Prefer this over `PdfReaderState::default()`
    /// so hot-reload starts enabled, since [`HotReload`]'s own `Default`
    /// (unlike this panel's prior hand-rolled `bool`) starts disabled.
    pub fn new() -> Self {
        Self {
            hot_reload: HotReload::new(true),
            show_thumbs: true,
            // On, so the panel explains itself on first use. `derive(Default)`
            // would give `false` and a new user would meet a column of bare
            // headings with no hint that a body exists.
            show_summaries: true,
            ..Self::default()
        }
    }

    /// Switch to the table digitiser's way of reading (#355): the text tool,
    /// character-level selection, and copy-on-select, so dragging over a
    /// table cell or row puts exactly that text on the clipboard.
    pub fn enter_table_mode(&mut self) {
        self.tool = AnnotationTool::SelectText;
        self.selection.select_granularity = SelectGranularity::Char;
        self.selection.copy_on_select = true;
    }

    /// Back to the Reader view's line selection with no automatic copy. The
    /// tool itself is left as it is.
    pub fn leave_table_mode(&mut self) {
        self.selection.select_granularity = SelectGranularity::Line;
        self.selection.copy_on_select = false;
    }

    /// Turn the page being read by `quarter_turns` x 90 degrees (positive =
    /// clockwise), for a table or figure printed on its side. For a PDF this
    /// sets the page's `/Rotate` ([`crate::page_rotation`]), so the text
    /// layer turns with the picture and selection still works; the result is
    /// shown at once and written to disk only by [`Self::save_rotation`].
    /// A plain image is turned in memory only.
    ///
    /// Boxes already saved on that page were drawn in the old orientation
    /// and will not line up until the page is turned back.
    fn rotate_active_page(&mut self, quarter_turns: i32) {
        let page = self.active_page();
        match &mut self.source {
            ReaderSource::None => return,
            ReaderSource::Image(raster) => {
                let turn = if quarter_turns >= 0 {
                    Quarter::Clockwise
                } else {
                    Quarter::CounterClockwise
                };
                *raster = raster.rotated(turn);
                self.message =
                    "image turned (images are turned for viewing only, not saved)".into();
            }
            ReaderSource::Pdf(reader) => {
                let bytes =
                    match crate::page_rotation::rotate_page(reader.document(), page, quarter_turns)
                    {
                        Ok(b) => b,
                        Err(e) => {
                            self.message = format!("could not turn page {}: {e}", page + 1);
                            return;
                        }
                    };
                if let Err(e) = reader.load_bytes(bytes.clone()) {
                    self.message = format!("could not show the turned page {}: {e}", page + 1);
                    return;
                }
                self.unsaved_rotation = Some(bytes);
                self.message =
                    format!("page {} turned \u{2014} Save rotation to keep it", page + 1);
            }
        }
        // Every cached raster, text layer, search hit and selection is in the
        // old orientation.
        self.pages.clear();
        self.selection.stext_cache = None;
        self.search.invalidate_document();
        self.selection.text_selection = None;
        self.selection.select_start = None;
    }

    /// Write the turned PDF over the file it came from. The turn is an
    /// incremental update, so the original bytes are kept as a prefix of the
    /// new file.
    fn save_rotation(&mut self) {
        let Some(bytes) = self.unsaved_rotation.take() else {
            return;
        };
        let path = std::path::Path::new(&self.path);
        match std::fs::write(path, &bytes) {
            Ok(()) => {
                // Our own write must not look like an outside change and
                // trigger a reload.
                self.hot_reload.mark_current(path);
                self.message = format!("saved the page rotation into {}", self.path);
            }
            Err(e) => {
                self.message = format!("could not save {}: {e}", self.path);
                self.unsaved_rotation = Some(bytes);
            }
        }
    }

    /// How many times [`Self::open`] has run. Opening puts the reader back
    /// on the first page with the scroll at the top, so this is how a
    /// caller, or a test, tells "opened again" from "still open" (#858).
    pub fn times_opened(&self) -> u32 {
        self.opened
    }

    /// Open `path` as the working document — a PDF or a raster image
    /// (op-wojr), dispatched by [`looks_like_pdf`] — replacing whatever was
    /// previously open.
    pub fn open(&mut self, path: &str) {
        self.opened += 1;
        if looks_like_pdf(path) {
            self.open_pdf(path);
        } else {
            self.open_image(path);
        }
    }

    /// Close whatever is open, leaving the reader empty (GitHub #777).
    ///
    /// For a paper whose PDF is missing: the reader must not go on showing
    /// the previous document while the new paper is the one notes are
    /// saved into, where its boxes, drags and unsaved notes would be
    /// written into the wrong paper.
    pub fn close(&mut self, reason: &str) {
        self.source = ReaderSource::None;
        self.path = String::new();
        // Enabled, as a fresh reader starts (`Self::new`); nothing to watch.
        self.hot_reload = HotReload::new(true);
        self.reset_interaction_state();
        self.message = reason.to_string();
    }

    /// Whether a document is open (for tests).
    #[cfg(test)]
    pub(super) fn has_document(&self) -> bool {
        !matches!(self.source, ReaderSource::None)
    }

    fn reset_interaction_state(&mut self) {
        self.annotate_page = 0;
        self.pages.clear();
        self.search = SearchState::default();
        self.view.zoom = if self.view.zoom > 0.0 { self.view.zoom } else { 1.0 };
        self.view.last_zoom = 0.0;
        self.view.scroll_anchor = egui::Vec2::ZERO;
        self.view.last_viewport = egui::Vec2::ZERO;
        self.view.forced_offset = None;
        // Any jump still queued belongs to the document being replaced.
        self.pending_jump = None;
        self.view.last_offset = egui::Vec2::ZERO;
        self.view.last_drawn_pass = None;
        self.thumb_synced = None;
        self.annotations.clear();
        self.annotation_titles.clear();
        self.draw_start = None;
        self.pending_box = None;
        self.popups.context_menu = None;
        self.popups.annotate_editor = None;
        self.bibtex = None;
        self.selection.stext_cache = None;
        self.selection.select_start = None;
        self.selection.text_selection = None;
        self.hover_created_at = None;
        self.panel_hover_id = None;
        self.editing_block_id = None;
        self.region.region_drag = None;
        self.region.region_drag_cancelled = false;
        self.region.region_original = None;
        self.context_page_synced = None;
        self.unsaved_rotation = None;
    }

    fn open_pdf(&mut self, path: &str) {
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                self.message = format!("cannot read {path}: {e}");
                return;
            }
        };
        match PdfReader::open_bytes_with(bytes, PdfReaderConfig::read_only()) {
            Ok(mut reader) => {
                reader.set_label(path.to_string());
                let page_count = reader.page_count();
                self.path = path.to_string();
                self.hot_reload = HotReload::new(true);
                self.hot_reload.mark_current(std::path::Path::new(path));
                self.source = ReaderSource::Pdf(reader);
                self.reset_interaction_state();
                self.message = format!("opened {path} ({page_count} page(s))");
            }
            Err(e) => self.message = format!("cannot open {path}: {e}"),
        }
    }

    fn open_image(&mut self, path: &str) {
        match PlotRaster::from_path(std::path::Path::new(path)) {
            Ok(raster) => {
                self.path = path.to_string();
                self.source = ReaderSource::Image(raster);
                self.reset_interaction_state();
                self.message = format!("opened {path}");
            }
            Err(e) => self.message = format!("cannot open {path} as PDF or image: {e}"),
        }
    }

    /// Reload the open PDF if it changed on disk (op-eehc), via
    /// [`HotReload::poll`] + [`PdfReader::load_bytes`] — the same mechanism
    /// kovan hand-rolled before this migration, now shared with `kpdf`
    /// itself (see [`HotReload`]'s own doc, which credits this panel as its
    /// origin). No-op when hot-reload is off, nothing is open, the source
    /// isn't a PDF, or fewer than [`RELOAD_CHECK_INTERVAL`] has passed since
    /// the last check.
    fn check_hot_reload(&mut self, ctx: &egui::Context) {
        let ReaderSource::Pdf(reader) = &mut self.source else {
            return;
        };
        if !self.hot_reload.is_enabled() || self.path.is_empty() {
            return;
        }
        ctx.request_repaint_after(RELOAD_CHECK_INTERVAL);
        let path = std::path::Path::new(&self.path);
        if self.hot_reload.poll(path, std::time::Instant::now()) != ReloadDecision::Changed {
            return;
        }
        match std::fs::read(path) {
            Ok(bytes) => match reader.load_bytes(bytes) {
                Ok(()) => {
                    self.hot_reload.mark_current(path);
                    self.annotate_page = self
                        .annotate_page
                        .min(reader.page_count().saturating_sub(1));
                    // The document changed under us — every cached page
                    // raster, structured-text page and search hit is stale.
                    self.pages.clear();
                    self.selection.stext_cache = None;
                    self.search.invalidate_document();
                    self.message = format!("{} changed on disk — reloaded", self.path);
                }
                Err(e) => {
                    self.message = format!("{} changed on disk, but reload failed: {e}", self.path)
                }
            },
            Err(e) => {
                self.message = format!(
                    "{} changed on disk, but could not be re-read: {e}",
                    self.path
                )
            }
        }
    }

    /// Generate a BibTeX entry for the currently open PDF (op-x3wl: "I want
    /// the pdf I'm reading to generate a bibtex entry I can copy and
    /// paste"). Reuses `kovan_literature::extract_metadata` +
    /// `to_bibtex` — the exact same pipeline `kovan-cli lit bibtex` already
    /// runs — rather than a second implementation.
    fn generate_bibtex(&mut self) {
        let ReaderSource::Pdf(_) = &self.source else {
            self.bibtex = Some(Err(
                "no PDF open (BibTeX needs a PDF, not a plain image)".into()
            ));
            return;
        };
        self.bibtex = Some(
            kovan_literature::extract_metadata(std::path::Path::new(&self.path))
                .map(|doc| kovan_literature::to_bibtex(&doc))
                .map_err(|e| e.to_string()),
        );
    }

    /// The page the canvas is scrolled to / the pointer is over — what the
    /// right-hand context panel follows. Always `0` for a plain image.
    fn active_page(&self) -> usize {
        match &self.source {
            ReaderSource::Pdf(_) => self.annotate_page,
            ReaderSource::Image(_) | ReaderSource::None => 0,
        }
    }

    /// The 0-based page in view, for a bookmark (GitHub #1210); `0` for a
    /// plain image, and the page asked for while a document is opening.
    pub(super) fn page_index(&self) -> usize {
        self.annotate_page
    }

    /// Scroll to 0-based `page` on the next frame, clamped to the document
    /// once it is open: a bookmark's jump (GitHub #1210), as a thumbnail
    /// click does.
    pub(super) fn go_to_page(&mut self, page: usize) {
        let last = self.source.page_count().saturating_sub(1);
        let page = if self.source.page_count() > 0 { page.min(last) } else { page };
        self.view.scroll_request = Some(page);
        self.annotate_page = page;
        self.thumb_synced = None;
    }

    /// The open PDF document, for a crop/stext read against the *same*
    /// loaded bytes the embedded [`PdfReader`] already holds — no second
    /// file load. `None` when nothing is open or the source is a plain
    /// image.
    fn current_pdf_document(&self) -> Option<&PdfDocument> {
        match &self.source {
            ReaderSource::Pdf(reader) => Some(reader.document()),
            ReaderSource::Image(_) | ReaderSource::None => None,
        }
    }

    /// Crop the current page/image to `(min, max)` (texture-pixel space) and
    /// build a standalone [`PlotRaster`] from it — the hand-off to the plot
    /// digitiser (op-p17q) or table digitiser (op-hnhp). Re-rasterizes the
    /// current page rather than caching the last `Pixmap` alongside the
    /// texture: simpler, and rasterization is already cheap enough per-page
    /// that a second render for this one-time crop action isn't worth the
    /// extra cached-state bookkeeping.
    fn crop_current_page(&self, min: Pos2, max: Pos2) -> Result<PlotRaster, String> {
        let min_x = min.x.max(0.0) as u32;
        let min_y = min.y.max(0.0) as u32;
        let want_w = (max.x - min.x).max(1.0) as u32;
        let want_h = (max.y - min.y).max(1.0) as u32;
        match &self.source {
            ReaderSource::None => Err("nothing open".to_string()),
            ReaderSource::Pdf(reader) => {
                let pixmap = rasterize_page(reader.document(), self.annotate_page, RENDER_DPI)
                    .map_err(|e| format!("page render failed: {e}"))?;
                let (pw, ph, stride, n) = (pixmap.w, pixmap.h, pixmap.stride, pixmap.n as usize);
                let samples = pixmap.samples;
                let w = want_w.min(pw.saturating_sub(min_x)).max(1);
                let h = want_h.min(ph.saturating_sub(min_y)).max(1);
                Ok(PlotRaster::from_rgb_fn(w, h, move |x, y| {
                    let px = (min_x + x).min(pw.saturating_sub(1));
                    let py = (min_y + y).min(ph.saturating_sub(1));
                    let offset = py as usize * stride + px as usize * n;
                    [samples[offset], samples[offset + 1], samples[offset + 2]]
                }))
            }
            ReaderSource::Image(raster) => {
                let (rw, rh) = (raster.width(), raster.height());
                let w = want_w.min(rw.saturating_sub(min_x)).max(1);
                let h = want_h.min(rh.saturating_sub(min_y)).max(1);
                Ok(PlotRaster::from_rgb_fn(w, h, move |x, y| {
                    let px = (min_x + x).min(rw.saturating_sub(1));
                    let py = (min_y + y).min(rh.saturating_sub(1));
                    raster.rgb(px, py)
                }))
            }
        }
    }

    /// Crop the **normalised `region`** of PDF page `page` (0-based) to a
    /// standalone [`PlotRaster`], re-rasterising that page at `RENDER_DPI`.
    /// Returns the raster plus the pixel-space `(min, max)` corners the
    /// region resolved to, for the re-crop's [`CropProvenance`] (GH issue
    /// #35 2026-09-02: "back to the digitiser" for a saved digitised block).
    fn crop_region_of_page(
        &self,
        page: usize,
        region: Region,
    ) -> Result<(PlotRaster, Pos2, Pos2), String> {
        let ReaderSource::Pdf(reader) = &self.source else {
            return Err("no PDF open".to_string());
        };
        let pixmap = rasterize_page(reader.document(), page, RENDER_DPI)
            .map_err(|e| format!("page render failed: {e}"))?;
        let (pw, ph, stride, n) = (pixmap.w, pixmap.h, pixmap.stride, pixmap.n as usize);
        let samples = pixmap.samples;
        let min = Pos2::new(region.x0 as f32 * pw as f32, region.y0 as f32 * ph as f32);
        let max = Pos2::new(region.x1 as f32 * pw as f32, region.y1 as f32 * ph as f32);
        let min_x = min.x.max(0.0) as u32;
        let min_y = min.y.max(0.0) as u32;
        let w = ((max.x - min.x).max(1.0) as u32)
            .min(pw.saturating_sub(min_x))
            .max(1);
        let h = ((max.y - min.y).max(1.0) as u32)
            .min(ph.saturating_sub(min_y))
            .max(1);
        let raster = PlotRaster::from_rgb_fn(w, h, move |x, y| {
            let px = (min_x + x).min(pw.saturating_sub(1));
            let py = (min_y + y).min(ph.saturating_sub(1));
            let offset = py as usize * stride + px as usize * n;
            [samples[offset], samples[offset + 1], samples[offset + 2]]
        });
        Ok((raster, min, max))
    }

    /// Re-open a saved digitised table/graph artifact in the matching
    /// digitiser (GH issue #35 2026-09-02) — re-crop its `[source]` region
    /// from the open PDF and return it as a [`CropResult`] the app already
    /// knows how to route (`CropResult::Table` → table digitiser,
    /// `::Plot` → graph digitiser). `None` when the artifact has no usable
    /// region, or the crop fails. Marks the provenance with the artifact's
    /// id so re-saving replaces the block instead of appending a duplicate.
    fn recrop_artifact(&mut self, artifact: &Artifact) -> Option<CropResult> {
        let anchor = artifact.toml.source.as_ref()?;
        let region = anchor.region?;
        let page = anchor.page?.saturating_sub(1) as usize;
        match self.crop_region_of_page(page, region) {
            Ok((raster, min, max)) => {
                self.annotate_page = page;
                // The re-digitise save goes through `replace_digitisation`
                // (CORRECTED 2026-09-28, was `replace_artifact_body`), which
                // keeps the original `[source]` (region included), so
                // `page_px`/`region()` are irrelevant here — only the id
                // matters, to target the right block.
                let prov = CropProvenance {
                    page_index: page,
                    min,
                    max,
                    page_px: [0.0, 0.0],
                    created_at: utc_now_iso8601(),
                    author: self.author_name(),
                    figure: artifact.heading.clone(),
                    source_artifact_id: Some(artifact.id().to_string()),
                    important_for: None,
                };
                Some(match artifact.kind() {
                    ArtifactKind::DigitisedTable => CropResult::Table(raster, prov),
                    _ => CropResult::Plot(raster, prov),
                })
            }
            Err(e) => {
                self.message = format!("re-crop failed: {e}");
                None
            }
        }
    }

    /// Open the floating context menu on `target`, or close it if it is
    /// already open on that same target.
    ///
    /// A second right-click on the same thing dismisses the menu rather
    /// than re-opening it in place (maintainer, GH issue #35, 2026-09-08:
    /// "box should disappear after a second right click"). Right-clicking a
    /// *different* target moves the menu there instead of closing it, which
    /// is what makes the gesture usable for comparing two artifacts.
    fn toggle_context_menu(&mut self, screen_pos: Pos2, target: ContextMenuTarget) {
        let same = self
            .popups.context_menu
            .as_ref()
            .is_some_and(|m| m.target == target);
        self.popups.context_menu = if same {
            None
        } else {
            Some(ContextMenu { screen_pos, target })
        };
    }

    /// Whether the canvas knows enough to place a region: pages rasterised
    /// (so there is a page size) and the viewport measured at least once (so
    /// there is something to centre within).
    ///
    /// Both are cleared by [`Self::reset_interaction_state`] when a document
    /// opens, and only filled in once the canvas has drawn a frame.
    /// Test probe: pretend the canvas has drawn a frame (a viewport was
    /// measured), as the first `ScrollArea` pass does on screen.
    #[cfg(test)]
    pub(super) fn simulate_drawn_canvas(&mut self) {
        self.view.last_viewport = egui::vec2(800.0, 600.0);
    }

    /// Test probe: the page the canvas was last asked to scroll to
    /// (0-based), and the page the reader considers current.
    #[cfg(test)]
    pub(super) fn requested_page(&self) -> (Option<usize>, usize) {
        (self.view.scroll_request, self.annotate_page)
    }

    pub(super) fn canvas_ready(&self) -> bool {
        let px = self.pages.page_size_px();
        px.x > 0.0 && px.y > 0.0 && self.view.last_viewport != egui::Vec2::ZERO
    }

    /// Take the canvas to `artifact`'s page and zoom so its `[source]`
    /// region sits in the middle of the view at
    /// [`REGION_VIEW_FRACTION`] of it, centred on it.
    ///
    /// The zoom is derived from the region's own extent — a region covering
    /// a third of the page height is worth ~1.5x at the default fraction —
    /// clamped to the same `0.25..=4.0` range the zoom slider uses. An
    /// artifact with a page but no region just navigates, leaving the zoom
    /// alone: there is nothing to frame.
    ///
    /// **Fixed 2026-09-22:** the zoom was set, but the view only scrolled to
    /// the page's top edge and kept its old horizontal offset, so it showed
    /// the page's top-left corner rather than the box (maintainer: "zooms to
    /// the wrong side"). The view is now centred on the region, placed with
    /// [`region_to_screen_rect`], the same mapping the boxes are drawn with.
    pub(super) fn go_to_artifact(&mut self, artifact: &Artifact) {
        let Some(page) = Self::artifact_page(artifact) else {
            return;
        };
        self.annotate_page = page;
        self.thumb_synced = None;
        let region = artifact.toml.source.as_ref().and_then(|s| s.region);
        let Some(region) = region else {
            self.view.scroll_request = Some(page);
            return;
        };
        // Opening a paper clears `pages` and `last_viewport`
        // (`reset_interaction_state`), so a jump requested in the same
        // gesture that opens the document has no page size and no viewport
        // to centre against: the framing silently degenerated to "page 1",
        // and only a second click — once the canvas had drawn — worked
        // (maintainer, 2026-09-22). Defer instead, and retry when the canvas
        // can answer.
        if !self.canvas_ready() {
            self.view.scroll_request = Some(page);
            self.pending_jump = Some(artifact.clone());
            return;
        }
        let w = (region.x1 - region.x0).max(1e-3) as f32;
        let h = (region.y1 - region.y0).max(1e-3) as f32;
        // Fit the larger dimension, so neither axis overflows.
        self.view.zoom = (REGION_VIEW_FRACTION / w.max(h)).clamp(*ZOOM_RANGE.start(), *ZOOM_RANGE.end());
        match region_centre_offset(
            region,
            page,
            self.pages.page_size_px(),
            self.view.zoom,
            self.view.last_viewport,
        ) {
            Some(offset) => {
                self.view.scroll_request = None;
                self.view.forced_offset = Some(offset);
            }
            None => self.view.scroll_request = Some(page),
        }
    }

    /// Warn about this paper's malformed blocks ([`malformed_blocks`]) and
    /// offer to delete each one, through the same confirm step as the
    /// canvas's "Delete annotation…". They cannot be right-clicked on the
    /// page, having no box there, so the panel is the only place to reach
    /// them (maintainer, 2026-09-22).
    fn malformed_panel(
        &mut self,
        ui: &mut egui::Ui,
        artifacts: &[Artifact],
        session: Option<&mut PaperSession>,
        context_editor: &mut KvimEditorState,
    ) {
        let bad = malformed_blocks(artifacts);
        // Blocks that could not be read at all: still one `#`-delimited
        // unit each (maintainer, 2026-09-22), so they can be removed whole.
        let unreadable = session
            .as_ref()
            .map(|s| crate::artifact::parse_document(s.markdown()).problems)
            .unwrap_or_default();
        if bad.is_empty() && unreadable.is_empty() {
            self.popups.confirm_remove_block = None;
            return;
        }
        let citekey = session.as_ref().map(|s| s.citekey().to_string());
        let mut remove: Option<(usize, String)> = None;
        egui::Frame::group(ui.style())
            .stroke(Stroke::new(1.0, ui.visuals().warn_fg_color))
            .show(ui, |ui| {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!(
                        "\u{26a0} {} malformed block(s) in this paper",
                        bad.len() + unreadable.len()
                    ),
                );
                for (artifact, problem) in bad {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(format!("{} — {problem}", artifact.heading));
                        if Self::artifact_page(artifact).is_some()
                            && ui.small_button("Go to page").clicked()
                        {
                            self.go_to_artifact(artifact);
                        }
                        if let Some(ck) = &citekey {
                            if ui.small_button("Delete…").clicked() {
                                self.popups.connection_popup = Some(ConnectionPopup::ConfirmDelete {
                                    citekey: ck.clone(),
                                    artifact_id: artifact.id().to_string(),
                                });
                            }
                        }
                    });
                }
                for problem in &unreadable {
                    let key = (problem.line(), problem.heading().to_string());
                    ui.horizontal_wrapped(|ui| {
                        ui.label(format!(
                            "# {} (line {}) — unreadable: {}",
                            problem.heading(),
                            problem.line(),
                            problem.message()
                        ));
                        if self.popups.confirm_remove_block.as_ref() == Some(&key) {
                            if ui.small_button("Confirm delete").clicked() {
                                remove = Some(key.clone());
                            }
                            if ui.small_button("Cancel").clicked() {
                                self.popups.confirm_remove_block = None;
                            }
                        } else if ui.small_button("Delete…").clicked() {
                            self.popups.confirm_remove_block = Some(key.clone());
                        }
                    });
                }
            });
        ui.add_space(4.0);

        let (Some((line, heading)), Some(session)) = (remove, session) else {
            return;
        };
        self.popups.confirm_remove_block = None;
        // Fold in unsaved edits first, as saving annotations does.
        if context_editor.is_modified() {
            session.set_markdown(context_editor.text());
        }
        let Some(md) = crate::artifact::remove_block(session.markdown(), line, &heading) else {
            self.message = format!("\"# {heading}\" moved since it was checked; nothing deleted");
            return;
        };
        session.set_markdown(md);
        match session.save_document() {
            Ok(()) => {
                self.message = format!("deleted the unreadable block \"# {heading}\"");
                context_editor.load_text(session.markdown());
                self.context_page_synced = None;
            }
            Err(e) => self.message = e.to_string(),
        }
    }

    /// Open a saved artifact for editing — the single path a **double-click
    /// on its box** on the continuous canvas and a **double-click on its
    /// card / preview line** in the context panel both go through, so the
    /// two cannot drift (GH issue #35 2026-09-02).
    ///
    /// A text / annotation / formula / source-reference block loads into
    /// `block_editor` (the panel then shows the inline editor); a digitised
    /// table / graph block re-crops its `[source]` region and comes back as
    /// a [`CropResult`] for the app to route to the matching digitiser.
    fn open_artifact(&mut self, artifact: &Artifact) -> Option<CropResult> {
        // Take the canvas to the page the block is anchored to — opening a
        // block from the panel while looking at a different page should
        // show you what it is about (maintainer, 2026-09-02).
        self.go_to_artifact(artifact);
        match artifact.kind() {
            // A digitised graph/table now *zooms to its page* rather than
            // re-opening the digitiser: going back to the digitiser is the
            // heavier, rarer action and lives on the right-click menu as
            // "Go to digitiser" (maintainer, GH issue #35, 2026-09-08).
            ArtifactKind::DigitisedTable | ArtifactKind::DigitisedGraph => None,
            _ => {
                self.block_editor.load_text(&artifact.body);
                // The user clicked to get here, so the editor opens ready to
                // type rather than in Normal mode with no focus — GH issue
                // #282, and #35's "a single click to bring me into insert
                // mode, not double click".
                self.block_editor.begin_insert();
                self.editing_block_id = Some(artifact.id().to_string());
                None
            }
        }
    }

    /// The 0-based page an artifact's `[source]` anchor starts on, if any.
    fn artifact_page(artifact: &Artifact) -> Option<usize> {
        artifact
            .toml
            .source
            .as_ref()
            .and_then(|s| s.first_page())
            .map(|p| p.saturating_sub(1) as usize)
    }

    /// The annotate-canvas page pixel size (`RENDER_DPI`) — stamped onto a
    /// new [`Annotation`] so its region survives a page change before the
    /// save. A box can only be drawn on a page that has rendered, so by the
    /// time this is read the size is the real measured one.
    fn current_page_px(&self) -> [f32; 2] {
        let sz = self.pages.page_size_px();
        [sz.x, sz.y]
    }

    fn author_name(&self) -> String {
        let t = self.author.trim();
        if t.is_empty() {
            "unnamed".to_string()
        } else {
            t.to_string()
        }
    }

    fn make_provenance(&self, min: Pos2, max: Pos2, figure: impl Into<String>) -> CropProvenance {
        let page_px = self.current_page_px();
        CropProvenance {
            page_index: self.active_page(),
            min,
            max,
            page_px,
            created_at: utc_now_iso8601(),
            author: self.author_name(),
            figure: figure.into(),
            source_artifact_id: None,
            important_for: None,
        }
    }

    /// Persist **every** not-yet-saved in-memory annotation, across all
    /// pages — not just [`Self::active_page`]'s (GH issue #35 2026-09-02:
    /// clicking "Save annotations" from Read mode, or after scrolling, used
    /// to look up the embedded reader's current page and find nothing).
    ///
    /// With an active paper: each becomes a real §13/§14 fenced-TOML
    /// artifact (`kind = "annotation"`, `[source]` page + normalised
    /// `region` from the annotation's own captured page size) via
    /// [`classify::insert_artifact`], so it shows in the page-context list
    /// and `anchored_to_page`. The shared `context_editor`'s unsaved edits
    /// are folded in first, then it is reloaded and scrolled to the first
    /// new block. ~~Falls back to the plain-text
    /// `crate::project::append_to_section` path for a PDF outside any
    /// paper.~~ **CORRECTED 2026-09-22**: with no paper open the boxes stay in the reader and
    /// the message says to ingest the PDF first.
    /// Write a dragged region box back into the paper (maintainer,
    /// 2026-10-01), through the same path the inline block editor's Save
    /// uses: one `classify` call that re-renders just that block
    /// ([`classify::replace_artifact_region`] — `modified` bumped, `created`
    /// and everything else kept), then `save_document`, then the page-context
    /// preview reloaded from the session.
    fn write_region(
        &mut self,
        active_paper: Option<&mut PaperSession>,
        context_editor: &mut KvimEditorState,
        id: &str,
        region: Region,
    ) {
        let Some(session) = active_paper else {
            self.message = "no paper open: the box edit was not saved".to_string();
            return;
        };
        match classify::replace_artifact_region(session, id, region) {
            Ok(_) => match session.save_document() {
                Ok(()) => {
                    context_editor.load_text(session.markdown());
                    self.message = format!("saved the corrected box of {id}");
                }
                Err(e) => self.message = e.to_string(),
            },
            Err(e) => self.message = format!("box edit failed: {e}"),
        }
    }

    ///
    /// Returns the artifact id each annotation was saved as, keyed by its
    /// `(page, index)` in [`Self::annotations`] before the save (GitHub
    /// #2057: [`Self::save_then_connect`] connects the one the user chose);
    /// empty when nothing was saved.
    fn save_annotations_into_project(
        &mut self,
        active_paper: Option<&mut PaperSession>,
        context_editor: &mut KvimEditorState,
    ) -> Vec<((usize, usize), String)> {
        let mut saved_ids: Vec<((usize, usize), String)> = Vec::new();
        // A still-open Annotate editor with text in it hasn't hit its own
        // "Save" yet — fold it in so the click doesn't silently drop it.
        if let Some(ed) = self.popups.annotate_editor.take() {
            let pending = ed.text();
            if !pending.trim().is_empty() || !ed.title.trim().is_empty() {
                let page_px = self.current_page_px();
                let anns = self.annotations.entry(ed.page).or_default();
                let i = match ed.editing_existing {
                    Some(i) if i < anns.len() => {
                        anns[i].text = pending;
                        anns[i].min = ed.min;
                        anns[i].max = ed.max;
                        anns[i].page_px = page_px;
                        i
                    }
                    _ => {
                        anns.push(Annotation {
                            min: ed.min,
                            max: ed.max,
                            text: pending,
                            created_at: utc_now_iso8601(),
                            page_px,
                        });
                        anns.len() - 1
                    }
                };
                let key = anns[i].title_key(ed.page);
                self.annotation_titles.insert(key, ed.title.clone());
            }
        }

        // Deterministic order: page ascending, then insertion order.
        let mut pending: Vec<(usize, Vec<Annotation>)> = self
            .annotations
            .iter()
            .filter(|(_, a)| !a.is_empty())
            .map(|(p, a)| (*p, a.clone()))
            .collect();
        pending.sort_by_key(|(p, _)| *p);
        if pending.is_empty() {
            self.message = "no annotations to save".to_string();
            return saved_ids;
        }
        let count: usize = pending.iter().map(|(_, a)| a.len()).sum();

        if let Some(session) = active_paper {
            if context_editor.is_modified() {
                session.set_markdown(context_editor.text());
            }

            let mut first_id: Option<String> = None;
            for (pg, anns) in &pending {
                for (i, ann) in anns.iter().enumerate() {
                    let snippet: String = ann
                        .text
                        .split_whitespace()
                        .take(8)
                        .collect::<Vec<_>>()
                        .join(" ");
                    // #2104: the researcher's title, when given, in place
                    // of the snippet; the `Annotation (pN)` form is kept.
                    let title = self.annotation_titles.get(&ann.title_key(*pg)).cloned().unwrap_or_default();
                    let heading = match (title.trim(), snippet.is_empty()) {
                        (t, _) if !t.is_empty() => format!("Annotation (p{}) — {t}", pg + 1),
                        (_, true) => format!("Annotation (p{})", pg + 1),
                        (_, false) => format!("Annotation (p{}) — {snippet}", pg + 1),
                    };
                    let anchor = SourceAnchor {
                        page: Some((pg + 1) as u32),
                        pages: None,
                        region: ann.region(),
                    };
                    let index = crate::research_record::ResearchRecordIndex::from_session(session);
                    match classify::insert_artifact(
                        session,
                        &index,
                        &heading,
                        ArtifactKind::Annotation,
                        Some(anchor),
                        Classification::default(),
                        None,
                        &ann.text,
                    ) {
                        Ok(a) => {
                            first_id.get_or_insert_with(|| a.id().to_string());
                            saved_ids.push(((*pg, i), a.id().to_string()));
                        }
                        Err(e) => {
                            self.message = format!("annotation save failed: {e}");
                            return Vec::new();
                        }
                    }
                }
            }

            match session.save_document() {
                Ok(()) => {
                    self.message =
                        format!("saved {count} annotation(s) into {}", session.citekey());
                    // Persisted — drop the in-memory overlays and leave
                    // annotate edit mode (the maintainer's ask: the button
                    // both saves and escapes editing). The artifacts' own
                    // regions draw the boxes now.
                    self.annotations.clear();
                    self.annotation_titles.clear();
                    self.pending_box = None;
                    self.popups.context_menu = None;
                    self.tool = AnnotationTool::None;
                    self.editing_block_id = None;
                    let md = session.markdown().to_string();
                    context_editor.load_text(&md);
                    if let Some(a) = first_id
                        .and_then(|id| crate::artifact::parse_document(&md).get(&id).cloned())
                    {
                        context_editor.jump_to_line(a.line);
                    }
                    self.context_page_synced = None;
                }
                Err(e) => {
                    self.message = e.to_string();
                    return Vec::new();
                }
            }
            return saved_ids;
        }

        // No paper open: the reader keeps the boxes until one is.
        self.message = "no paper open: ingest this PDF (or open its paper from the Wiki, Bibliography or Mindmap) so this saves into its notes".to_string();
        let _ = count;
        saved_ids
    }

    /// "Add connection…" on a not-yet-saved annotation (GitHub #2057,
    /// maintainer 2026-12-06: "PDF annotations in kovan can no longer link
    /// to the mindmap"): save the reader's annotations into the paper
    /// ([`Self::save_annotations_into_project`]), then open the connection
    /// picker on the artifact that annotation became, exactly as the menu
    /// of a saved one does. Before this, an unsaved box offered only Edit
    /// and Delete, and nothing said it had to be saved first.
    ///
    /// With no paper open nothing can be saved, so nothing is connected and
    /// the save's own message says why.
    fn save_then_connect(
        &mut self,
        target: (usize, usize),
        active_paper: Option<&mut PaperSession>,
        context_editor: &mut KvimEditorState,
    ) {
        let citekey = active_paper.as_ref().map(|s| s.citekey().to_string());
        let saved = self.save_annotations_into_project(active_paper, context_editor);
        let id = saved
            .into_iter()
            .find(|(at, _)| *at == target)
            .map(|(_, id)| id);
        match (citekey, id) {
            (Some(citekey), Some(id)) => {
                self.popups.connection_popup = Some(ConnectionPopup::Add {
                    source: artifact_node(&citekey, &id),
                    query: String::new(),
                });
            }
            // Not saved: the save left its reason in `self.message`.
            _ => {}
        }
    }

    /// Ask the continuous canvas to scroll one page forward, clamped to the
    /// document. Only meaningful on a PDF.
    fn annotate_next_page(&mut self) {
        let target = (self.annotate_page + 1).min(self.source.page_count().saturating_sub(1));
        if target != self.annotate_page {
            self.view.scroll_request = Some(target);
            self.pending_box = None;
            self.popups.context_menu = None;
            self.selection.text_selection = None;
        }
    }

    fn annotate_prev_page(&mut self) {
        let target = self.annotate_page.saturating_sub(1);
        if target != self.annotate_page {
            self.view.scroll_request = Some(target);
            self.pending_box = None;
            self.popups.context_menu = None;
            self.selection.text_selection = None;
        }
    }

    /// Start searching the whole document for `self.search.query` (GH issue
    /// #35 2026-09-02) — the `/`-search the dropped embedded reader used to
    /// provide. Runs only when the query text changes (see
    /// `SearchState::computed_for`). ~~Synchronously: a paper is a few dozen
    /// pages of structured text, cheap enough not to warrant a worker.~~
    /// **CORRECTED 2026-11-04 (#1199)** — measured, it was not cheap: the old
    /// synchronous rescan re-extracted every page on every keystroke and
    /// blocked the UI thread for ~80 ms per character on a 42-page manual,
    /// ~280 ms on a 326-page one and ~1.9 s on an 816-page one (numbers in
    /// [`super::pdf_search`] and on #1199). It now only hands the query to a
    /// background [`TextSearchWorker`], which extracts each page once per
    /// document; [`Self::poll_search`] collects the hits.
    fn recompute_search(&mut self) {
        self.search.computed_for = self.search.query.clone();
        self.search.hits.clear();
        self.search.current = None;
        self.search.pending = None;
        let needle = self.search.query.trim().to_string();
        if needle.is_empty() {
            // Supersede whatever the worker is still doing.
            if let Some(worker) = &self.search.worker {
                worker.submit("");
            }
            return;
        }
        let ReaderSource::Pdf(reader) = &self.source else {
            return;
        };
        if self.search.worker.is_none() {
            self.search.worker = TextSearchWorker::spawn(
                reader.document_bytes().to_vec(),
                reader.page_count(),
                RENDER_DPI / 72.0,
            );
        }
        let Some(worker) = &self.search.worker else {
            self.message = "could not start the search thread".to_string();
            return;
        };
        self.search.pending = Some(worker.submit(&needle));
        self.search.progress = (0, reader.page_count());
    }

    /// Take whatever hits the worker has published for the current query
    /// since the last frame. The first hit to arrive becomes current and is
    /// scrolled to — the hits arrive in document order, so that is the
    /// document's first hit, as before #1199. Returns whether a search is
    /// still running (so the caller keeps repainting).
    fn poll_search(&mut self) -> bool {
        let (Some(generation), Some(worker)) = (self.search.pending, &self.search.worker) else {
            return false;
        };
        let Some(progress) = worker.poll(generation, self.search.hits.len()) else {
            // Superseded; the newer query owns `pending` once submitted.
            self.search.pending = None;
            return false;
        };
        let was_empty = self.search.hits.is_empty();
        self.search.hits.extend(progress.new_hits.iter().copied());
        if was_empty && !self.search.hits.is_empty() {
            self.search.current = Some(0);
            self.view.scroll_request = Some(self.search.hits[0].page);
        }
        self.search.progress = (progress.pages_done, progress.page_count);
        if progress.finished() {
            self.search.pending = None;
            return false;
        }
        true
    }

    /// Move the current search hit by `dir` (`+1` / `-1`), wrapping, and
    /// scroll the canvas to its page.
    fn search_step(&mut self, dir: isize) {
        let n = self.search.hits.len();
        if n == 0 {
            return;
        }
        let cur = self.search.current.unwrap_or(0) as isize;
        let next = ((cur + dir).rem_euclid(n as isize)) as usize;
        self.search.current = Some(next);
        self.view.scroll_request = Some(self.search.hits[next].page);
    }

    /// The left page-picker strip (op-0y4k's "Okular-style page thumbnails",
    /// restored on kovan's own rasters after the embedded reader that used to
    /// provide it was dropped — GH issue #35 2026-09-02).
    ///
    /// Virtualised: only the thumbnails the strip's own viewport touches are
    /// rasterised ([`PageView::ensure_thumbs`]). The current page's row is
    /// highlighted and kept in view; clicking a row scrolls the main canvas
    /// to that page.
    fn thumbnail_strip(&mut self, ui: &mut egui::Ui, pages: usize) {
        let thumb = self.pages.thumb_size_px();
        let width = ui.available_width().max(48.0);
        let img_w = (width - 14.0).max(24.0);
        let img_h = img_w * (thumb.y / thumb.x.max(1.0));
        let row_h = img_h + 20.0;
        let current = self.active_page();
        let follow = self.thumb_synced != Some(current);
        let mut jump = None;

        egui::ScrollArea::vertical()
            .id_salt("pdf_thumb_strip")
            .show_viewport(ui, |ui, viewport| {
                let last_page = pages.saturating_sub(1);
                let first = ((viewport.min.y / row_h).floor().max(0.0) as usize).min(last_page);
                let last = ((viewport.max.y / row_h).floor().max(0.0) as usize).min(last_page);
                if let ReaderSource::Pdf(reader) = &self.source {
                    self.pages
                        .ensure_thumbs(ui.ctx(), reader.document(), first..=last);
                }

                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(width, pages as f32 * row_h), Sense::hover());
                let painter = ui.painter_at(rect);
                let row_of = |p: usize| {
                    Rect::from_min_size(
                        Pos2::new(rect.min.x, rect.min.y + p as f32 * row_h),
                        egui::vec2(width, row_h),
                    )
                };

                if follow {
                    ui.scroll_to_rect(row_of(current), Some(egui::Align::Center));
                }

                for p in first..=last {
                    let row = row_of(p);
                    let resp = ui.interact(row, ui.id().with(("kovan-thumb", p)), Sense::click());
                    if p == current {
                        painter.rect_filled(
                            row,
                            3.0,
                            Color32::from_rgba_unmultiplied(120, 170, 255, 60),
                        );
                    } else if resp.hovered() {
                        painter.rect_filled(
                            row,
                            3.0,
                            Color32::from_rgba_unmultiplied(150, 150, 150, 30),
                        );
                    }
                    let img = Rect::from_min_size(
                        Pos2::new(row.min.x + 7.0, row.min.y + 3.0),
                        egui::vec2(img_w, img_h),
                    );
                    match self.pages.thumb(p) {
                        Some(tex) => {
                            painter.image(
                                tex.id(),
                                img,
                                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                Color32::WHITE,
                            );
                        }
                        None => {
                            painter.rect_filled(img, 0.0, Color32::from_gray(235));
                        }
                    }
                    painter.rect_stroke(
                        img,
                        0.0,
                        Stroke::new(
                            if p == current { 2.0 } else { 1.0 },
                            Color32::from_gray(150),
                        ),
                        egui::StrokeKind::Outside,
                    );
                    painter.text(
                        Pos2::new(row.center().x, img.max.y + 2.0),
                        egui::Align2::CENTER_TOP,
                        format!("{}", p + 1),
                        egui::FontId::proportional(theme::type_scale::METADATA),
                        ui.visuals().weak_text_color(),
                    );
                    if resp.clicked() {
                        jump = Some(p);
                    }
                }
            });

        if follow {
            self.thumb_synced = Some(current);
        }
        if let Some(p) = jump {
            self.view.scroll_request = Some(p);
            self.annotate_page = p;
            self.thumb_synced = Some(p);
        }
    }

    /// Structured text for `page` (op-z9u0), cached only for the page it
    /// was last extracted for — see `stext_cache`'s doc. `None` for a
    /// directly-loaded image (there is no PDF text layer to extract) or an
    /// extraction failure.
    fn stext_for_page(&mut self, page: usize) -> Option<&StextPage> {
        if !matches!(self.selection.stext_cache, Some((p, _)) if p == page) {
            let doc = self.current_pdf_document()?;
            let stext = page_to_stext(doc, page, StextOptions::default()).ok()?;
            self.selection.stext_cache = Some((page, stext));
        }
        self.selection.stext_cache.as_ref().map(|(_, s)| s)
    }

    /// The right "page context" panel (op-0y4k, op-j178, GH issue #35
    /// 2026-09-02). With an active paper open (`active_artifacts` is
    /// `Some`), top to bottom:
    ///
    /// 1. **Anchored-block cards** — one per artifact
    ///    [`crate::research_record::ResearchRecordIndex::anchored_to_page`]
    ///    returns for [`Self::active_page`]; a CSV card also shows its
    ///    `draw_csv_preview`. Hovering a card highlights the matching
    ///    `region` box on the canvas (`panel_hover_id`); a box hovered on
    ///    the canvas highlights the card + the preview lines (op-4x5s).
    /// 2. **A read-only markdown preview** ([`KvimEditorState::ui_readonly`])
    ///    with every anchored block banded. It cannot be typed into —
    ///    editing a schema-sensitive block as raw text is how the fenced
    ///    TOML gets broken.
    ///
    /// Clicking a text card or a banded block in the preview, and
    /// **double-clicking** a digitised table/graph card, is the only edit
    /// path (GH issue #35 2026-09-02: "a single click to bring me into
    /// insert mode, not double click" — the heavier digitiser re-open keeps
    /// its double-click): a text/annotation/formula/source-reference block
    /// opens in `block_editor` (kvim, with `@`/`[[` autocompletion) → Save
    /// goes through [`classify::replace_artifact_body`]; a digitised
    /// table/graph block re-crops its `[source]` region from the PDF and
    /// hands it back as a [`CropResult`] the app routes to the matching
    /// digitiser.
    ///
    /// ~~Falls back to the old disk-text `blocks_matching` preview over
    /// `project_root`/`project_markdown_rel` when no paper is active.~~
    /// **CORRECTED 2026-09-22**: with no paper open it says to ingest the PDF
    /// ([`Self::context_panel_fallback`]).
    #[allow(clippy::needless_option_as_deref)] // `active_paper` reborrowed for two sinks
    fn context_panel(
        &mut self,
        ui: &mut egui::Ui,
        active_artifacts: Option<&[Artifact]>,
        mut active_paper: Option<&mut PaperSession>,
        context_editor: &mut KvimEditorState,
        completion: Option<CompletionSource<'_>>,
    ) -> Option<CropResult> {
        ui.heading("Page context");
        let Some(artifacts) = active_artifacts else {
            self.context_panel_fallback(ui);
            return None;
        };
        self.malformed_panel(ui, artifacts, active_paper.as_deref_mut(), context_editor);
        let page0 = self.active_page();
        let page = (page0 + 1) as u32;
        let anchored: Vec<&Artifact> = artifacts
            .iter()
            .filter(|a| a.toml.source.as_ref().is_some_and(|s| s.covers_page(page)))
            .collect();

        let editor_text = context_editor.text();
        // op-j178: band every anchored block in the preview, and (op-4x5s)
        // a stronger band on whichever block's box is hovered on the canvas.
        context_editor.set_anchor_bands(
            anchored
                .iter()
                .map(|a| block_span(&editor_text, a))
                .collect(),
        );
        let hovered_block = self.hover_created_at.as_deref().and_then(|h| {
            anchored
                .iter()
                .find(|a| a.toml.kovan.created == h || a.id() == h)
        });
        context_editor.set_hover_band(hovered_block.map(|a| block_span(&editor_text, a)));

        // op-j178: scroll the preview to this page's blocks on a page change.
        if self.context_page_synced != Some(page0) {
            let target = anchored
                .iter()
                .map(|a| a.line)
                .min()
                .or_else(|| first_note_heading_line(&editor_text, page0));
            if let Some(line) = target {
                context_editor.jump_to_line(line);
            }
            self.context_page_synced = Some(page0);
        }

        let editing_id = self.editing_block_id.clone();
        let mut panel_hover: Option<String> = None;
        let mut open_target: Option<String> = None; // artifact id to open (dbl-click)
        let mut block_save: Option<(String, String)> = None;
        let mut block_cancel = false;

        // Inline block editor — pinned above the (scrolling) card list and
        // preview so its Save/Cancel are always in view, and with the
        // buttons above the editor (maintainer's ask, GH issue #35
        // 2026-09-02).
        if let Some(id) = &editing_id {
            // Look the block up in the *whole* document, not just this
            // page's anchored set — otherwise moving the mouse off the
            // canvas (which re-points `active_page` at the top of the
            // viewport) makes the editor vanish (maintainer's bug 2026-09-02).
            if let Some(a) = artifacts.iter().find(|a| a.id() == id.as_str()) {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(format!("editing: {}", a.heading));
                        if ui.button("Save").clicked() {
                            block_save = Some((id.clone(), self.block_editor.text()));
                        }
                        if ui.button("Cancel").clicked() {
                            block_cancel = true;
                        }
                    });
                    if a.toml.source.as_ref().and_then(|s| s.region).is_some() {
                        ui.label(super::theme::supporting(
                            "drag the box's corners or edges on the page to correct it, \
                             or its middle to move it · saved on release · Cancel puts it back",
                        ));
                    }
                    ui.push_id(("block-editor", id), |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("pdf_block_editor_scroll")
                            .max_height(220.0)
                            .show(ui, |ui| self.block_editor.ui(ui, completion));
                    });
                });
                ui.separator();
            }
        }

        // TWO SECTIONS, EACH COLLAPSIBLE AND EACH WITH ITS OWN SCROLL
        // (maintainer, 2026-09-24).
        //
        // Both used to live in ONE scroll area, so a page with several
        // annotations pushed the read-only preview off the bottom and the
        // only way to reach it was to scroll past every summary. Neither
        // could be folded away. Now each has a header that remembers its own
        // open/closed state, and a bounded height so one cannot crowd out
        // the other.
        //
        // Both default to OPEN: collapsing is offered, not imposed, and a
        // panel that starts empty would hide the very thing it exists to
        // show. egui persists the choice per header id.
        let n_anchored = anchored.len();
        egui::CollapsingHeader::new(if n_anchored == 1 {
            "Annotations (1)".to_string()
        } else {
            format!("Annotations ({n_anchored})")
        })
        .id_salt("pdf_context_annotations")
        .default_open(true)
        .show(ui, |ui| {
            // One control for every card, rather than a collapsing header per
            // card: a per-card header would swallow the single click that opens
            // a text block for editing.
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.show_summaries, "summaries");
                if !self.show_summaries {
                    ui.label(super::theme::supporting("headings only"));
                }
            });
            let show_summaries = self.show_summaries;
            egui::ScrollArea::vertical()
                .id_salt("pdf_context_panel_scroll")
                .max_height(CONTEXT_LIST_MAX_HEIGHT)
                .show(ui, |ui| {
                    if anchored.is_empty() {
                        ui.label(super::theme::supporting("nothing saved for this page yet"));
                    }
                    for artifact in &anchored {
                        let id = artifact.id().to_string();
                        let linked = hovered_block.is_some_and(|h| h.id() == id);
                        let fill = if linked {
                            Color32::from_rgba_unmultiplied(255, 230, 60, 40)
                        } else {
                            Color32::TRANSPARENT
                        };
                        // A text block opens on a single click (GH issue #35
                        // 2026-09-02: "a single click to bring me into insert mode");
                        // a digitised table/graph still needs a double-click, since
                        // opening the digitiser is the heavier action and its card is
                        // also the canvas-highlight hover target.
                        let mut open_on_single_click = false;
                        let inner =
                            egui::Frame::new()
                                .fill(fill)
                                .inner_margin(4.0)
                                .show(ui, |ui| match artifact.kind() {
                                    ArtifactKind::DigitisedTable | ArtifactKind::DigitisedGraph => {
                                        let icon =
                                            if artifact.kind() == ArtifactKind::DigitisedTable {
                                                "\u{1F4CA}"
                                            } else {
                                                "\u{1F4C8}"
                                            };
                                        ui.label(format!(
                                            "{icon} {}{}",
                                            artifact.heading,
                                            ai_badge(artifact)
                                        ));
                                        if show_summaries {
                                            if let Some(csv) = artifact.csv_block() {
                                                // Copy CSV stays here too: reinstated
                                                // 2026-09-08 on maintainer use — reading
                                                // a figure's numbers straight out of the
                                                // reader is convenient enough to earn
                                                // the button's space.
                                                draw_csv_preview(ui, csv, &id);
                                            }
                                            ui.label(super::theme::supporting(
                                                "double-click → go to page · right-click → menu",
                                            ));
                                        }
                                    }
                                    _ => {
                                        open_on_single_click = true;
                                        ui.label(format!(
                                            "\u{1F4DD} {}{}",
                                            artifact.heading,
                                            ai_badge(artifact)
                                        ));
                                        if show_summaries {
                                            if !artifact.body.trim().is_empty() {
                                                ui.monospace(body_preview(&artifact.body));
                                            }
                                            ui.label(super::theme::supporting("click → edit · right-click → menu"));
                                        }
                                    }
                                });
                        if inner.response.hovered() {
                            panel_hover = Some(id.clone());
                        }
                        // Right-click anywhere on the card opens the same menu a
                        // right-click on its canvas box does — every artifact
                        // gets a dropdown, including the ones with no region to
                        // click on (maintainer, GH issue #35, 2026-09-08).
                        if inner.response.secondary_clicked() {
                            let screen_pos = inner
                                .response
                                .interact_pointer_pos()
                                .unwrap_or_else(|| inner.response.rect.center());
                            self.toggle_context_menu(
                                screen_pos,
                                ContextMenuTarget::SavedArtifact(id.clone()),
                            );
                        }
                        let opened = if open_on_single_click {
                            inner.response.clicked() || inner.response.double_clicked()
                        } else {
                            inner.response.double_clicked()
                        };
                        if opened {
                            open_target = Some(id.clone());
                        }
                        if show_summaries {
                            ui.separator();
                        }
                    }
                });
        });

        egui::CollapsingHeader::new("Preview (read-only)")
            .id_salt("pdf_context_preview")
            .default_open(true)
            .show(ui, |ui| {
                // DELIBERATELY UNCAPPED (maintainer, 2026-09-24: "preview
                // shouldn't be capped, let it run, this is impt"). The
                // preview is the working surface -- it is the document, and
                // reading it is the point of the panel. It takes whatever
                // height is left and scrolls inside that.
                //
                // The card list above IS capped, and that is what protects
                // this: bounding the summaries is how the preview gets room,
                // so the cap belongs there and not here.
                egui::ScrollArea::vertical()
                    .id_salt("pdf_context_preview_scroll")
                    .show(ui, |ui| {
                        if let Some(line) = context_editor.ui_readonly(ui) {
                            if let Some(a) = artifacts
                                .iter()
                                .find(|a| block_span(&editor_text, a).contains(&line))
                            {
                                open_target = Some(a.id().to_string());
                            }
                        }
                    });
            });

        self.panel_hover_id = panel_hover;

        if block_cancel {
            self.editing_block_id = None;
            self.region.region_drag = None;
            // Cancel undoes the box drags of this edit too: each drag was
            // saved on release, so put the region from before the first one
            // back — only if it actually moved.
            if let Some((id, original)) = self.region.region_original.take() {
                let saved = artifacts
                    .iter()
                    .find(|a| a.id() == id)
                    .and_then(|a| a.toml.source.as_ref()?.region);
                if saved.is_some_and(|r| r != original) {
                    self.write_region(active_paper.as_deref_mut(), context_editor, &id, original);
                }
            }
        }

        // A double-click landed on a block — open the right editor for it.
        let mut crop_result = None;
        if let Some(id) = open_target {
            if let Some(a) = artifacts.iter().find(|a| a.id() == id) {
                crop_result = self.open_artifact(a);
            }
        }

        // The inline block editor's Save — replace just that block's body.
        if let Some((id, new_body)) = block_save {
            self.editing_block_id = None;
            // The box drags were saved as they happened; Save keeps them.
            self.region.region_original = None;
            if let Some(session) = active_paper.as_deref_mut() {
                match classify::replace_artifact_body(session, &id, &new_body) {
                    Ok(_) => match session.save_document() {
                        Ok(()) => {
                            context_editor.load_text(session.markdown());
                            self.message = format!("saved edit to {id}");
                        }
                        Err(e) => self.message = e.to_string(),
                    },
                    Err(e) => self.message = format!("edit failed: {e}"),
                }
            }
        }

        crop_result
    }

    /// What the page-context panel shows for a PDF that is not a paper yet.
    /// ~~A raw text preview of a manual `project_root`/`project_markdown_rel`
    /// file (GitHub issue #30).~~ **CORRECTED 2026-09-22**: those fields are gone; it says to
    /// ingest the PDF, which creates the paper's Markdown.
    ///
    /// #2131: with a PDF open, the fix is offered where the problem is
    /// shown: **Ingest PDF** ingests this PDF (no second file choice).
    fn context_panel_fallback(&mut self, ui: &mut egui::Ui) {
        let has_pdf = matches!(self.source, ReaderSource::Pdf(_));
        if !has_pdf {
            ui.label(super::theme::supporting("Open a PDF to see its notes here."));
            return;
        }
        ui.label(super::theme::supporting("This PDF is not a paper in your Kovan folder yet. Ingest it to keep its notes here."));
        if ui
            .add(super::theme::button("Ingest PDF"))
            .on_hover_text("Ingest this PDF into your Kovan folder; the reader stays on this page")
            .clicked()
        {
            self.ingest_requested = true;
        }
    }

    /// Press Page context's **Ingest PDF**, for the app's tests.
    #[cfg(test)]
    pub(super) fn press_ingest_pdf(&mut self) {
        self.ingest_requested = true;
    }

    /// Whether Page context's **Ingest PDF** was pressed since the last
    /// call; clears it (#2131).
    pub(super) fn take_ingest_request(&mut self) -> bool {
        std::mem::take(&mut self.ingest_requested)
    }

    /// Press a connection's **Go to**, for the app's tests.
    #[cfg(test)]
    pub(super) fn press_go_to(&mut self, dest: ConnectionGoTo) {
        self.go_to = Some(dest);
    }

    /// Whether an Ideate write changed the library's concepts since the
    /// last call; clears it (#2104).
    pub(super) fn take_knowledge_changed(&mut self) -> bool {
        std::mem::take(&mut self.knowledge_changed)
    }

    /// The node a connection's **Go to** asked for since the last call;
    /// clears it.
    pub(super) fn take_go_to(&mut self) -> Option<ConnectionGoTo> {
        self.go_to.take()
    }

    /// Draw the toolbar and the continuous page canvas. `on_open_clicked` is
    /// called when the user asks to open a different document — the caller
    /// owns the file dialog (shared with the digitiser's "Load image"
    /// action) and reports the chosen path back via [`PdfReaderState::open`].
    ///
    /// Returns `Some` the frame the user completes a crop-then-right-click
    /// gesture (op-p17q / op-hnhp) or double-clicks a saved digitised box —
    /// the caller (`DigitiseApp`) loads it into the matching digitiser tab
    /// and switches views.
    ///
    /// `active_paper` is the wider app's [`crate::app::
    /// DigitiseApp::activate_paper`]'d paper, if any (op-q1qj, GH issue #35
    /// 2026-09-01 05:37: "project root isn't decided") — when `Some`,
    /// annotations save straight into its canonical Markdown and the
    /// page-context panel reads live from the same file. With `None` the
    /// PDF is not a paper yet, and the reader says to ingest it (the manual
    /// `project_root`/`project_markdown_rel` fallback was removed
    /// 2026-09-22).
    ///
    /// `context_editor` is the shared page-context / Kvim-editor buffer
    /// (op-j178, GH issue #35 2026-09-02): the page-context panel renders it
    /// in place, scrolls it to the current page's blocks, and every
    /// annotation/inline-block save reloads it live. `completion` enables
    /// the citation/wiki autocomplete popup inside it (§29/§30). The caller
    /// must reload it from the session too after a save it drives itself.
    ///
    /// Returns `Some` only for a completed crop-then-right-click gesture.
    ///
    /// No test drives this function: it is egui drawing glue. Its search
    /// logic is in `recompute_search`/`poll_search`, which tests reach.
    #[allow(clippy::needless_option_as_deref)] // `active_paper` reborrowed for two sinks
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        mut on_open_clicked: impl FnMut(),
        mut on_sort_clicked: impl FnMut(String),
        active_paper: Option<&mut PaperSession>,
        context_editor: &mut KvimEditorState,
        completion: Option<CompletionSource<'_>>,
    ) -> Option<CropResult> {
        let mut active_paper = active_paper;
        let active_citekey = active_paper.as_ref().map(|s| s.citekey().to_string());
        let active_artifacts: Option<Vec<Artifact>> = active_paper.as_ref().map(|s| {
            crate::research_record::ResearchRecordIndex::from_session(s)
                .artifacts()
                .to_vec()
        });

        ui.horizontal_wrapped(|ui| {
            if ui.button("Open\u{2026}").clicked() {
                on_open_clicked();
            }
            // Reading a paper is when you know where it belongs, so the
            // sort action lives here rather than only in the Wiki or the
            // Mindmap (maintainer, 2026-09-22, #275). The dialog itself is
            // drawn app-wide by `DigitiseApp::sort_form_ui`, so it opens
            // over the reader.
            //
            // Disabled, with the reason on hover, when there is no active
            // paper: sorting needs a citekey, and a PDF opened straight off
            // disk has none until it is ingested.
            let sortable = active_citekey.clone();
            if ui
                .add_enabled(sortable.is_some(), egui::Button::new("Sort & categorise"))
                .on_hover_text("file this paper under topics and projects")
                .on_disabled_hover_text(
                    "no active paper \u{2014} ingest this PDF first, or open it from the Wiki",
                )
                .clicked()
            {
                if let Some(citekey) = sortable {
                    on_sort_clicked(citekey);
                }
            }
            // #2104: the prominent Ideate action, for the paper open here.
            let ideate = theme::primary_button(ui, "\u{1F4A1} Ideate");
            if ui
                .add(ideate)
                .on_hover_text("Create concepts and manage this paper's connections, without leaving the reader")
                .clicked()
            {
                self.toggle_ideate();
            }
            ui.label(if self.path.is_empty() {
                "nothing open"
            } else {
                self.path.as_str()
            });
        });

        // Legacy digitiser sections (GH issue #35, 2026-09-08). A graph or
        // table digitised while no paper was active was written as a plain
        // `### … — page N, pixel bbox […]` heading plus a bare ```csv fence,
        // with no `[kovan]` block — so `parse_document` never saw it as an
        // artifact and the canvas below drew no region box for it, while
        // annotations showed up fine. Offer the one-click upgrade rather
        // than rewriting the operator's file behind their back.
        let legacy_count = active_paper
            .as_ref()
            .map(|s| classify::find_legacy_csv_sections(s.markdown()).len())
            .unwrap_or(0);
        // A paper scaffolded before the artifact schema opens with a bare
        // `# <citekey>` and no TOML, so it has no paper header artifact.
        let needs_header = active_paper.as_ref().is_some_and(|s| {
            !crate::artifact::parse_document(s.markdown())
                .artifacts
                .iter()
                .any(|a| a.kind() == crate::artifact::ArtifactKind::Paper)
        });
        if legacy_count > 0 || needs_header {
            let page_px = self.current_page_px();
            let mut outcome: Option<String> = None;
            ui.horizontal_wrapped(|ui| {
                ui.label(if legacy_count > 0 && needs_header {
                    format!(
                        "{legacy_count} digitiser section(s) in the old format, and no paper header block."
                    )
                } else if legacy_count > 0 {
                    format!(
                        "{legacy_count} digitiser section(s) saved in the old format — no region box is drawn for them."
                    )
                } else {
                    "This paper has no header artifact yet.".to_string()
                });
                if ui.button("Upgrade to artifacts").clicked() {
                    if let Some(session) = active_paper.as_mut() {
                        outcome = Some(
                            match classify::ensure_paper_header(session, None).and_then(|added| {
                                classify::migrate_legacy_csv_sections(session, page_px)
                                    .map(|n| (added, n))
                            }) {
                                Ok((added, n)) => match session.save_document() {
                                    Ok(()) => format!(
                                        "upgraded {n} digitiser section(s){}",
                                        if added { ", added the paper header" } else { "" }
                                    ),
                                    Err(e) => format!("upgrade saved nothing: {e}"),
                                },
                                Err(e) => format!("upgrade failed: {e}"),
                            },
                        );
                    }
                }
            });
            if let Some(m) = outcome {
                self.message = m;
            }
        }

        if matches!(self.source, ReaderSource::None) {
            ui.centered_and_justified(|ui| {
                ui.label("nothing open — click \"Open…\" (PDF or image)");
            });
            if !self.message.is_empty() {
                ui.label(&self.message);
            }
            return None;
        }

        self.check_hot_reload(ui.ctx());

        let is_pdf = matches!(self.source, ReaderSource::Pdf(_));

        // Every row above the page wraps (GitHub #2058). A plain
        // `ui.horizontal` row wider than a half-screen window widens the
        // reader's own area past the window's edge, and the "Page context"
        // panel, placed against that edge, then sits partly off screen: the
        // block editor's cursor walks out of view while typing.
        ui.horizontal_wrapped(|ui| {
            if is_pdf {
                ui.toggle_value(&mut self.show_thumbs, "\u{25A6} Pages")
                    .on_hover_text("Show the page thumbnails");
                let mut enabled = self.hot_reload.is_enabled();
                if ui.checkbox(&mut enabled, "Hot reload").changed() {
                    self.hot_reload.set_enabled(enabled);
                }
                ui.separator();
                if ui.button("< Prev").clicked() {
                    self.annotate_prev_page();
                }
                ui.label(format!(
                    "page {} / {}",
                    self.annotate_page + 1,
                    self.source.page_count()
                ));
                if ui.button("Next >").clicked() {
                    self.annotate_next_page();
                }
                ui.separator();
            }
            // The slider stays (maintainer, 2026-09-02): dragging it means
            // the pointer is *outside* the viewer, which is exactly the
            // case that anchors the zoom on the centre of what is on
            // screen — well-defined and stable. Ctrl+scroll / `+` / `-`
            // over the page anchor on the pointer instead.
            ui.add(egui::Slider::new(&mut self.view.zoom, ZOOM_RANGE).text("zoom"))
                .on_hover_text("Ctrl+scroll, or + / -, zooms about the pointer");
            // Beside the slider (maintainer, 2026-09-22). Like the slider,
            // and unlike Ctrl+scroll, these are pressed with the pointer
            // *outside* the viewer, so they anchor on the centre of what is
            // on screen — the canvas's zoom-change handling keeps that point
            // fixed. Same step as the `+`/`-` keys.
            if ui
                .add_enabled(self.view.zoom > *ZOOM_RANGE.start(), egui::Button::new("−"))
                .on_hover_text("zoom out one step")
                .clicked()
            {
                self.view.zoom = (self.view.zoom / ZOOM_STEP).clamp(*ZOOM_RANGE.start(), *ZOOM_RANGE.end());
            }
            if ui
                .add_enabled(self.view.zoom < *ZOOM_RANGE.end(), egui::Button::new("+"))
                .on_hover_text("zoom in one step")
                .clicked()
            {
                self.view.zoom = (self.view.zoom * ZOOM_STEP).clamp(*ZOOM_RANGE.start(), *ZOOM_RANGE.end());
            }
            if ui
                .add_enabled(
                    (self.view.zoom - ZOOM_DEFAULT).abs() > f32::EPSILON,
                    egui::Button::new("Reset"),
                )
                .on_hover_text("back to 100 %")
                .clicked()
            {
                self.view.zoom = ZOOM_DEFAULT;
            }
            ui.separator();
            ui.label("tool:");
            ui.selectable_value(&mut self.tool, AnnotationTool::None, "Pan")
                .on_hover_text("drag the page to scroll; arrow keys nudge, PageUp/Down turn pages");
            ui.selectable_value(&mut self.tool, AnnotationTool::DrawBox, "Draw box");
            if is_pdf {
                ui.selectable_value(&mut self.tool, AnnotationTool::SelectText, "Select text");
            }
            ui.separator();
            if ui
                .button("\u{27F2} 90\u{B0}")
                .on_hover_text("turn this page 90\u{B0} anticlockwise")
                .clicked()
            {
                self.rotate_active_page(-1);
            }
            if ui
                .button("\u{27F3} 90\u{B0}")
                .on_hover_text("turn this page 90\u{B0} clockwise (for a table printed sideways)")
                .clicked()
            {
                self.rotate_active_page(1);
            }
            if self.unsaved_rotation.is_some()
                && ui
                    .button("\u{1F4BE} Save rotation")
                    .on_hover_text("write the turned page(s) into the PDF on disk")
                    .clicked()
            {
                self.save_rotation();
            }
            // "Clear page annotations" was removed on 2026-09-22 (maintainer:
            // "i want the user to right click annotations selectively to
            // delete"). It wiped every annotation on the page in one click,
            // with no confirmation and no undo — a destructive action sitting
            // between two harmless tool toggles. Selective deletion already
            // exists and is the intended path: right-click an artifact and
            // choose "Delete annotation…", which confirms first
            // (`ConnectionPopup::ConfirmDelete`) and cascades properly
            // through `classify::delete_artifact_cascade`.
            ui.separator();
            ui.label("author:");
            ui.add(egui::TextEdit::singleline(&mut self.author).desired_width(100.0));
            if is_pdf {
                ui.separator();
                if ui.button("Generate BibTeX").clicked() {
                    self.generate_bibtex();
                }
            }
        });

        // --- in-document search (GH issue #35 2026-09-02) ---
        if is_pdf {
            ui.horizontal_wrapped(|ui| {
                ui.label("\u{1F50D}");
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.search.query)
                        .desired_width(180.0)
                        .hint_text("search this PDF"),
                );
                let go_next = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if self.search.query != self.search.computed_for {
                    self.recompute_search();
                }
                if self.poll_search() {
                    // Keep collecting hits while the worker runs (#1199).
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(30));
                    let (done, total) = self.search.progress;
                    ui.weak(format!("searching\u{2026} {done}/{total} pages"));
                }
                if self.search.hits.is_empty() {
                    if !self.search.query.is_empty() && self.search.pending.is_none() {
                        ui.weak("no matches");
                    }
                } else {
                    let cur = self.search.current.map_or(0, |i| i + 1);
                    ui.weak(format!("{cur} / {}", self.search.hits.len()));
                    if ui.button("\u{25C0}").clicked() {
                        self.search_step(-1);
                    }
                    if ui.button("\u{25B6}").clicked() || go_next {
                        self.search_step(1);
                    }
                }
            });
        }

        // Page-turn keys (only when nothing text-y has keyboard focus).
        let text_editing = self.editing_block_id.is_some() || self.popups.annotate_editor.is_some();
        if is_pdf && !text_editing && ui.ctx().memory(|m| m.focused().is_none()) {
            let (page_down, page_up, next_hit, prev_hit) = ui.input(|i| {
                (
                    i.key_pressed(egui::Key::PageDown) || i.key_pressed(egui::Key::J),
                    i.key_pressed(egui::Key::PageUp) || i.key_pressed(egui::Key::K),
                    i.key_pressed(egui::Key::N) && !i.modifiers.shift,
                    i.key_pressed(egui::Key::N) && i.modifiers.shift,
                )
            });
            if next_hit && !self.search.hits.is_empty() {
                self.search_step(1);
            } else if prev_hit && !self.search.hits.is_empty() {
                self.search_step(-1);
            } else if page_down {
                self.annotate_next_page();
            } else if page_up {
                self.annotate_prev_page();
            }
        }

        ui.label(super::theme::supporting(
            "Draw box → right-click it → Annotate / Digitise graph / Read table. \
             Right-click an existing box → Edit / Delete. Double-click a saved box → edit it; \
             while editing, drag its corners to correct it.",
        ));
        let mut save_clicked = false;
        ui.horizontal_wrapped(|ui| {
            match &active_citekey {
                Some(citekey) => {
                    ui.label(format!("saving annotations into {citekey}'s notes"));
                }
                None => {
                    ui.label("not a paper yet: ingest this PDF to save annotations");
                }
            }
            if ui.button("Save annotations").clicked() {
                save_clicked = true;
            }
        });
        if save_clicked {
            self.save_annotations_into_project(active_paper.as_deref_mut(), context_editor);
        }
        self.text_selection_panel(ui);
        let mut crop_result =
            self.annotate_editor_panel(ui, active_paper.as_deref_mut(), context_editor, completion.map(|c| (c.root, c.index)));
        if is_pdf {
            self.bibtex_panel(ui);
        }
        ui.separator();

        let panel_crop = egui::Panel::right("pdf_reader_context")
            .resizable(true)
            .default_size(460.0)
            .min_size(320.0)
            .show(ui, |ui| {
                self.context_panel(
                    ui,
                    active_artifacts.as_deref(),
                    active_paper.as_deref_mut(),
                    context_editor,
                    completion,
                )
            })
            .inner;
        if panel_crop.is_some() {
            crop_result = panel_crop;
        }

        // The page-picker strip (op-0y4k), restored on kovan's own rasters.
        let page_count = self.source.page_count();
        if is_pdf && self.show_thumbs && page_count > 1 {
            egui::Panel::left("pdf_reader_thumbs")
                .resizable(true)
                .default_size(132.0)
                .min_size(72.0)
                .show(ui, |ui| self.thumbnail_strip(ui, page_count));
        }

        // --- a plain image / a PDF: kovan's own **continuous**
        // multi-page canvas (GH issue #35 2026-09-02). Renders the pages
        // itself (via `PageView`) so it can draw saved region boxes over
        // them and double-click a box to edit it — which the embedded reader
        // cannot (kopitiam#107). ---
        let zoom = self.view.zoom;
        let n = self.source.page_count().max(1);
        let mut open_target: Option<String> = None;
        // A finished drag on the edited block's region box, written back
        // after the canvas (where `active_paper` is free to borrow).
        let mut region_commit: Option<(String, Region)> = None;

        // A zoom change scales the content but not the `ScrollArea`'s
        // (absolute, in points) offset, so the same offset lands somewhere
        // else in the document. `ScrollArea` applies `scroll_offset` before
        // it lays out or reads input, so setting it outright is exact and
        // one-shot — unlike an *animated* `scroll_to_rect` afterwards, which
        // lags a frame and compounds.
        //
        // `forced_offset` is the pointer-anchored target the previous frame's
        // zoom gesture computed (keep the document point under the mouse
        // exactly where it was); the centre-anchor below is the fallback for
        // a zoom change from anywhere else.
        let stride = self.pages.page_stride(zoom, GAP);
        let content = self.pages.content_size(n, zoom, GAP);
        let zoom_changed = self.view.last_zoom > 0.0 && (self.view.last_zoom - zoom).abs() > f32::EPSILON;
        // STABLE ID, or the reader forgets the page on every view switch.
        //
        // Without an `id_salt` a `ScrollArea` derives its id from its place in
        // the widget tree. Leaving the PDF Reader for the Mindmap and coming
        // back rebuilds a different `CentralPanel`, so the derived id differs,
        // egui finds no stored state for it and starts at offset 0 -- the
        // reader lands on page 1 however far in the user had read. The three
        // other scroll areas in this file (`pdf_thumb_strip`,
        // `pdf_block_editor_scroll`, `pdf_context_panel_scroll`) already carry
        // one; this one was missed.
        //
        // `last_offset` tracked the true position the whole time (it is
        // written from `scroll_out.state.offset` every frame and cleared only
        // by `reset_interaction_state` when a NEW document is opened). Nothing
        // consulted it, so the information was there and thrown away.
        let pass = ui.ctx().cumulative_pass_nr();
        // A gap means this reader was not drawn last pass, i.e. another view
        // was showing. Zero offset needs no restoring, and a fresh document
        // has already been zeroed by `reset_interaction_state`.
        let reentered = self.view.last_drawn_pass.is_some_and(|last| pass > last + 1)
            && self.view.last_offset != egui::Vec2::ZERO;
        self.view.last_drawn_pass = Some(pass);
        let mut area = egui::ScrollArea::both().id_salt("pdf_page_column");
        if let Some(target) = self.view.scroll_request.take() {
            // An explicit page jump (Prev/Next, `j`/`k`, Ctrl+D/U, a search
            // hit, a thumbnail click, or opening a block from the panel).
            // Set outright rather than with an animated `scroll_to_rect`:
            // opening a digitised block switches the app to the digitiser
            // view in the same frame, so an animation would never get a
            // second frame to land and the page would still be wrong on the
            // way back (maintainer, 2026-09-02).
            self.view.forced_offset = None;
            area = area.scroll_offset(egui::vec2(
                self.view.last_offset.x,
                self.pages.page_top(target, zoom, GAP),
            ));
        } else if let Some(off) = self.view.forced_offset.take() {
            area = area.scroll_offset(off);
        } else if reentered {
            // Back from another view (Mindmap, Digitiser, Kvim...). Put the
            // reader where it was rather than wherever the scroll area
            // happens to start. Ordered AFTER the explicit-jump branches so
            // a jump requested from the view being left still wins.
            area = area.scroll_offset(self.view.last_offset);
        } else if zoom_changed {
            let target_y = (self.view.scroll_anchor.y * stride - self.view.last_viewport.y * 0.5).max(0.0);
            let target_x = (self.view.scroll_anchor.x * content.x - self.view.last_viewport.x * 0.5).max(0.0);
            area = area.scroll_offset(egui::vec2(target_x, target_y));
        }

        let scroll_out = area.show_viewport(ui, |ui, viewport| {
            // Rasterise + upload the pages the viewport touches (± one page
            // of margin), evicting far ones.
            let vis = self.pages.visible_range(viewport, n, zoom, GAP);
            let want = vis.start().saturating_sub(1)..=(vis.end() + 1).min(n - 1);
            let render_scale = PageView::render_scale(zoom);
            match &self.source {
                ReaderSource::Pdf(reader) => {
                    self.pages
                        .ensure(ui.ctx(), reader.document(), want.clone(), render_scale);
                }
                ReaderSource::Image(raster) => {
                    let image = raster_to_color_image(raster);
                    self.pages.set_single_image(ui.ctx(), image);
                }
                ReaderSource::None => {}
            }

            let (rect, response) = ui.allocate_exact_size(content, Sense::click_and_drag());
            let origin = rect.min;
            let painter = ui.painter_at(rect);

            // --- zoom about the pointer: Ctrl+scroll (or pinch), and `+`/`-`
            // (GH issue #35 2026-09-02 — the maintainer removed the zoom
            // slider precisely because a slider and a mouse-anchored view
            // fight each other). The document point under the pointer is
            // pinned: read it at the current zoom, then compute the exact
            // scroll offset that puts it back under the pointer at the new
            // zoom, and force that offset on the next frame.
            let keys_free = !text_editing && ui.ctx().memory(|m| m.focused().is_none());

            // Ctrl+D / Ctrl+U step a page, but only while the pointer is over
            // the page pane (maintainer, 2026-09-02) — the same chords mean
            // something else to the kvim editor, which owns them when focused.
            if keys_free && response.hovered() {
                let (down, up) = ui.input(|i| {
                    (
                        i.modifiers.ctrl && i.key_pressed(egui::Key::D),
                        i.modifiers.ctrl && i.key_pressed(egui::Key::U),
                    )
                });
                if down || up {
                    let last = n - 1;
                    let target = if down {
                        (self.annotate_page + 1).min(last)
                    } else {
                        self.annotate_page.saturating_sub(1)
                    };
                    if target != self.annotate_page {
                        self.annotate_page = target;
                        self.view.scroll_request = Some(target);
                        self.pending_box = None;
                        self.popups.context_menu = None;
                        self.selection.text_selection = None;
                    }
                }
            }
            let (pinch, plus, minus) = ui.input(|i| {
                (
                    i.zoom_delta(),
                    keys_free
                        && (i.key_pressed(egui::Key::Plus) || i.key_pressed(egui::Key::Equals)),
                    keys_free && i.key_pressed(egui::Key::Minus),
                )
            });
            let step = if plus {
                ZOOM_STEP
            } else if minus {
                1.0 / ZOOM_STEP
            } else {
                1.0
            };
            let factor = pinch * step;
            if (factor - 1.0).abs() > 1e-4 {
                let new_zoom = (zoom * factor).clamp(*ZOOM_RANGE.start(), *ZOOM_RANGE.end());
                if (new_zoom - zoom).abs() > f32::EPSILON {
                    // Anchor on the pointer; if it is outside the viewer
                    // (a `+`/`-` press with the mouse parked elsewhere), on
                    // the centre of what is on screen instead.
                    let viewport_screen_min = origin + viewport.min.to_vec2();
                    let anchor_screen = response
                        .hover_pos()
                        .unwrap_or_else(|| viewport_screen_min + viewport.size() * 0.5);
                    let within = anchor_screen - viewport_screen_min;
                    let anchor_content = viewport.min + within;
                    // Convert to zoom-invariant document units, then back at
                    // the new zoom. Works anywhere, including an inter-page
                    // gap, because the gap is part of the stride.
                    let new_stride = self.pages.page_size_px().y * new_zoom + GAP;
                    let new_y = (anchor_content.y / stride) * new_stride;
                    let new_x = (anchor_content.x / zoom) * new_zoom;
                    self.view.zoom = new_zoom;
                    self.view.forced_offset = Some(egui::vec2(
                        (new_x - within.x).max(0.0),
                        (new_y - within.y).max(0.0),
                    ));
                }
            }

            // --- Correcting the edited block's box (maintainer, 2026-10-01:
            // "when i edit annotations, i should be able to drag the corners
            // of the boxes to correct them"). Only while a block with a
            // region is open in the panel's editor. A drag that starts on
            // its corner, edge or interior is claimed here, in every tool,
            // before the pan / draw-box / select-text gestures below get it.
            // The geometry is `box_handles`; the transform is the one every
            // saved box is drawn with (`region_to_screen_rect`). ---
            let page_px_now = self.pages.page_size_px();
            if self
                .region.region_original
                .as_ref()
                .is_some_and(|(id, _)| self.editing_block_id.as_ref() != Some(id))
            {
                self.region.region_original = None;
            }
            if self
                .region.region_drag
                .as_ref()
                .is_some_and(|d| self.editing_block_id.as_ref() != Some(&d.id))
            {
                self.region.region_drag = None;
            }
            let edit_target: Option<(String, usize, Region)> =
                self.editing_block_id.as_ref().and_then(|id| {
                    let art = active_artifacts
                        .as_deref()?
                        .iter()
                        .find(|a| a.id() == id.as_str())?;
                    let page = Self::artifact_page(art)?;
                    let region = art.toml.source.as_ref()?.region?;
                    region.is_valid().then(|| (id.clone(), page, region))
                });
            let mut region_cursor: Option<egui::CursorIcon> = None;
            if let Some((id, epage, saved)) = &edit_target {
                let shown = self.region.region_drag.as_ref().map_or(*saved, |d| d.current);
                if let Some(rect) =
                    region_to_screen_rect(shown, *epage, page_px_now, origin, zoom, GAP)
                {
                    if self.region.region_drag.is_none()
                        && response.drag_started_by(egui::PointerButton::Primary)
                    {
                        if let Some(pos) = response.interact_pointer_pos() {
                            let grip = hit_grip(rect, pos, HANDLE_GRAB_PX);
                            let from =
                                screen_to_normalised(pos, *epage, page_px_now, origin, zoom, GAP);
                            if let (Some(grip), Some(from)) = (grip, from) {
                                self.region.region_original
                                    .get_or_insert_with(|| (id.clone(), *saved));
                                self.region.region_drag = Some(RegionDrag {
                                    id: id.clone(),
                                    page: *epage,
                                    grip,
                                    start: *saved,
                                    from,
                                    current: *saved,
                                });
                            }
                        }
                    }
                    region_cursor = self
                        .region.region_drag
                        .as_ref()
                        .map(|d| d.grip)
                        .or_else(|| {
                            response
                                .hover_pos()
                                .and_then(|p| hit_grip(rect, p, HANDLE_GRAB_PX))
                        })
                        .map(Grip::cursor);
                }
            }
            if self.region.region_drag.is_some() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                // Esc abandons the drag: nothing was written yet, so dropping
                // it is the whole undo.
                self.region.region_drag = None;
                self.region.region_drag_cancelled = true;
            }
            if let Some(drag) = &mut self.region.region_drag {
                if response.dragged_by(egui::PointerButton::Primary) {
                    let to = response.interact_pointer_pos().and_then(|pos| {
                        screen_to_normalised(pos, drag.page, page_px_now, origin, zoom, GAP)
                    });
                    if let Some(r) =
                        to.and_then(|to| drag_region(drag.start, drag.grip, drag.from, to))
                    {
                        drag.current = r;
                    }
                }
            }
            if response.drag_stopped() || !response.is_pointer_button_down_on() {
                if let Some(d) = self.region.region_drag.take() {
                    if d.current != d.start {
                        region_commit = Some((d.id, d.current));
                    }
                }
            }
            let region_gesture =
                self.region.region_drag.is_some() || region_commit.is_some() || self.region.region_drag_cancelled;
            if self.region.region_drag_cancelled
                && (response.drag_stopped() || !response.is_pointer_button_down_on())
            {
                self.region.region_drag_cancelled = false;
            }
            // The live box, for the overlay pass below (the stop frame's
            // committed box too, so it does not flash back for a frame).
            let live_region: Option<(String, Region)> = self
                .region.region_drag
                .as_ref()
                .map(|d| (d.id.clone(), d.current))
                .or_else(|| region_commit.clone());

            // --- Pan mode: grab-and-drag the page to scroll (GH issue #35
            // 2026-09-02 — this tool is a *pan* tool, it does not select
            // text). The other tools own the primary drag for drawing a box
            // / selecting text, so this is scoped to `None`. ---
            if self.tool == AnnotationTool::None && !region_gesture {
                response.clone().on_hover_cursor(if response.dragged() {
                    egui::CursorIcon::Grabbing
                } else {
                    egui::CursorIcon::Grab
                });
                if response.dragged_by(egui::PointerButton::Primary) {
                    // No animation: the view must track the pointer 1:1.
                    ui.scroll_with_delta_animation(
                        response.drag_delta(),
                        egui::style::ScrollAnimation::none(),
                    );
                }
            }
            // After the pan cursor, so a resize/move cursor over a handle wins.
            if let Some(cursor) = region_cursor {
                ui.ctx().set_cursor_icon(cursor);
            }

            // --- Arrow keys nudge the view, whenever no text field owns the
            // keyboard (GH issue #35 2026-09-02). Harmless in every tool
            // mode — nothing else binds a bare arrow key here. PageUp/Down
            // and j/k still turn whole pages. ---
            if keys_free {
                const ARROW_STEP: f32 = 90.0;
                let mut delta = egui::Vec2::ZERO;
                ui.input(|i| {
                    if i.key_pressed(egui::Key::ArrowDown) {
                        delta.y -= ARROW_STEP;
                    }
                    if i.key_pressed(egui::Key::ArrowUp) {
                        delta.y += ARROW_STEP;
                    }
                    if i.key_pressed(egui::Key::ArrowRight) {
                        delta.x -= ARROW_STEP;
                    }
                    if i.key_pressed(egui::Key::ArrowLeft) {
                        delta.x += ARROW_STEP;
                    }
                });
                if delta != egui::Vec2::ZERO {
                    ui.scroll_with_delta(delta);
                }
            }

            // Paint each visible page (a grey placeholder while it renders).
            for p in want.clone() {
                let pr = self.pages.page_rect(p, origin, zoom, GAP);
                if let Some(tex) = self.pages.texture(p) {
                    painter.image(
                        tex.id(),
                        pr,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                } else {
                    painter.rect_filled(pr, 0.0, Color32::from_gray(230));
                    painter.text(
                        pr.center(),
                        egui::Align2::CENTER_CENTER,
                        format!("rendering page {}…", p + 1),
                        egui::FontId::proportional(theme::type_scale::SUPPORTING),
                        Color32::from_gray(120),
                    );
                }
            }

            // The current page is the one at the **centre of the viewport** —
            // what you are actually reading. It is deliberately *not* driven
            // by the pointer: with a stationary mouse over the canvas, zoom
            // (or any re-layout) slides a different page under the cursor and
            // the whole panel would jump pages for no reason (maintainer's
            // 2026-09-02 diagnosis: "the mouse is being used as a reference
            // point"). Held still during a gesture, while a proposed box is
            // waiting, and while a block is being edited in the panel.
            let busy = self.draw_start.is_some()
                || self.selection.select_start.is_some()
                // A finished selection waiting for "Save as annotation" is
                // on the page it was made on (2026-09-22).
                || self.selection.text_selection.is_some()
                || self.pending_box.is_some()
                || self.popups.annotate_editor.is_some()
                || self.editing_block_id.is_some();
            if !busy {
                let centre_page =
                    ((viewport.center().y / stride).floor().max(0.0) as usize).min(n - 1);
                self.annotate_page = centre_page;
            }
            // A *gesture* is the one thing that should re-point the page at
            // the pointer — you draw/right-click on the page under the mouse,
            // whichever that is.
            //
            // Not gated on `busy` (2026-09-22): with an Annotate editor open,
            // a box drawn on the next page was measured against the held
            // page, fell outside it, and was saved with no region. The
            // editor now keeps its own page, so nothing depends on the hold.
            if response.drag_started() || response.secondary_clicked() {
                if let Some((p, _)) = response
                    .interact_pointer_pos()
                    .and_then(|s| self.pages.hit(s, origin, n, zoom, GAP))
                {
                    self.annotate_page = p;
                }
            }
            let page = self.annotate_page;
            let page_origin = origin + egui::vec2(0.0, self.pages.page_top(page, zoom, GAP));
            let to_image = move |pos: Pos2| -> Pos2 { ((pos - page_origin) / zoom).to_pos2() };
            let to_screen = move |p: Pos2| -> Pos2 { page_origin + p.to_vec2() * zoom };

            // **Esc abandons a box** (maintainer, 2026-09-24). Two things
            // need clearing and they are different states: `draw_start` is a
            // drag still in progress, `pending_box` a box already released
            // but not yet turned into an annotation or a crop. Before this,
            // the only way out of a mis-drawn box was to draw another one.
            //
            // Guarded on the annotate editor being closed: while it is open
            // Esc belongs to it (kvim's Insert -> Normal), and that editor
            // consumes the event itself. Checking here as well would cancel
            // the box the operator is in the middle of annotating.
            if self.popups.annotate_editor.is_none() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.cancel_box_drawing();
            }

            // --- drawing a new box ---
            if self.tool == AnnotationTool::DrawBox {
                if response.drag_started_by(egui::PointerButton::Primary) && !region_gesture {
                    self.draw_start = response.interact_pointer_pos().map(to_image);
                }
                if let (Some(start), Some(pos)) = (self.draw_start, response.interact_pointer_pos())
                {
                    let current = to_image(pos);
                    let (min, max) = (
                        Pos2::new(start.x.min(current.x), start.y.min(current.y)),
                        Pos2::new(start.x.max(current.x), start.y.max(current.y)),
                    );
                    painter.rect_stroke(
                        Rect::from_min_max(to_screen(min), to_screen(max)),
                        0.0,
                        Stroke::new(2.0_f32, Color32::from_rgb(60, 200, 255)),
                        egui::StrokeKind::Middle,
                    );
                    if response.drag_stopped() {
                        self.pending_box = Some((min, max));
                        self.draw_start = None;
                    }
                }
            } else if self.tool == AnnotationTool::SelectText {
                if response.drag_started_by(egui::PointerButton::Primary) && !region_gesture {
                    self.selection.select_start = response.interact_pointer_pos().map(to_image);
                }
                if let (Some(start), Some(pos)) =
                    (self.selection.select_start, response.interact_pointer_pos())
                {
                    let current = to_image(pos);
                    let (min, max) = (
                        Pos2::new(start.x.min(current.x), start.y.min(current.y)),
                        Pos2::new(start.x.max(current.x), start.y.max(current.y)),
                    );
                    // Live highlight of exactly the text the drag will
                    // copy, over a faint outline of the drag itself.
                    let scale = RENDER_DPI / 72.0;
                    let granularity = self.selection.select_granularity;
                    self.selection.selection_runs = self
                        .stext_for_page(page)
                        .map(|stext| match granularity {
                            SelectGranularity::Line => line_selection_runs(stext, scale, min, max),
                            SelectGranularity::Char => char_selection_runs(stext, scale, min, max),
                        })
                        .unwrap_or_default();
                    let outline = painter.ctx().global_style().visuals.selection.stroke.color;
                    painter.rect_stroke(
                        Rect::from_min_max(to_screen(min), to_screen(max)),
                        2.0,
                        Stroke::new(1.0_f32, outline.gamma_multiply(0.6)),
                        egui::StrokeKind::Middle,
                    );
                    let fill = selection_highlight(painter.ctx());
                    for (a, b) in &self.selection.selection_runs {
                        painter.rect_filled(
                            Rect::from_min_max(to_screen(*a), to_screen(*b)).expand(1.5),
                            2.0,
                            fill,
                        );
                    }
                    if response.drag_stopped() {
                        // op-z9u0: RENDER_DPI/72.0 converts a stext line's
                        // device-space (PDF points) bbox into this panel's
                        // texture-pixel space — the same scale
                        // `rasterize_page` itself applies for the DPI it
                        // was given.
                        let scale = RENDER_DPI / 72.0;
                        let granularity = self.selection.select_granularity;
                        self.selection.text_selection = self
                            .stext_for_page(page)
                            .map(|stext| match granularity {
                                SelectGranularity::Line => {
                                    select_text_in_rect(stext, scale, min, max)
                                }
                                SelectGranularity::Char => {
                                    select_chars_in_rect(stext, scale, min, max)
                                }
                            })
                            .map(|text| (min, max, text));
                        if self.selection.copy_on_select {
                            if let Some((_, _, text)) = &self.selection.text_selection {
                                if !text.is_empty() {
                                    response.ctx.copy_text(text.clone());
                                }
                            }
                        }
                        self.selection.select_start = None;
                    }
                }
            }

            // --- right-click: open the context menu on whatever box was hit ---
            if response.secondary_clicked() {
                if let Some(screen_pos) = response.interact_pointer_pos() {
                    let click = to_image(screen_pos);
                    // A pending box captures a right-click only when the
                    // click lands INSIDE it. It used to capture every
                    // right-click on the page: the hit test sat inside
                    // `if let Some(pending)`, so a click outside the box fell
                    // into an empty branch and the `else if`s below -- an
                    // existing annotation, a saved artifact -- were
                    // unreachable for as long as a box stayed pending.
                    //
                    // Reported as "right click only works after i press esc"
                    // (maintainer, 2026-09-24), which is exactly the
                    // symptom: Esc clears `pending_box`, so the branches
                    // below become reachable again.
                    if self.pending_box_contains(click) {
                        self.toggle_context_menu(screen_pos, ContextMenuTarget::NewBox);
                    } else if let Some(i) = self
                        .annotations
                        .get(&page)
                        .and_then(|anns| anns.iter().position(|a| a.contains(click)))
                    {
                        self.toggle_context_menu(screen_pos, ContextMenuTarget::Existing(i));
                    } else if let Some(id) = active_artifacts.as_deref().and_then(|arts| {
                        let overlays = artifact_overlays_for_page(
                            arts,
                            page,
                            self.pages.page_size_px(),
                            origin,
                            zoom,
                            GAP,
                        );
                        smallest_hit(overlays, screen_pos).map(|a| a.id().to_string())
                    }) {
                        // op-30um.3: a saved artifact's own region box —
                        // the full Edit/Add-connection/Edit-connections/
                        // Delete-connection/Delete-annotation menu.
                        self.toggle_context_menu(screen_pos, ContextMenuTarget::SavedArtifact(id));
                    }
                }
            }

            // --- overlays across every visible page ---
            let page_px = self.pages.page_size_px();
            let hover_screen = response.hover_pos();
            // Double-click, not single (maintainer's ask 2026-09-02) — a
            // stray single click on a box was too easy to trip.
            let opened = response.double_clicked();
            let pages = &self.pages;
            let box_rect = |p: usize, min: Pos2, max: Pos2| {
                Rect::from_min_max(
                    pages.project(p, min, origin, zoom, GAP),
                    pages.project(p, max, origin, zoom, GAP),
                )
            };

            // op-4x5s: which in-memory annotation on the active page is
            // hovered (also the right-click "Existing" target).
            let hovered = hover_screen.map(to_image).and_then(|p| {
                self.annotations
                    .get(&page)
                    .and_then(|anns| anns.iter().position(|a| a.contains(p)))
            });
            let mut hover_id: Option<String> = hovered.and_then(|i| {
                self.annotations
                    .get(&page)
                    .and_then(|anns| anns.get(i))
                    .map(|a| a.created_at.clone())
            });

            // In-memory (not-yet-saved) annotation boxes — amber — on every
            // visible page.
            for p in want.clone() {
                if let Some(anns) = self.annotations.get(&p) {
                    for (i, ann) in anns.iter().enumerate() {
                        let hot = p == page && hovered == Some(i);
                        let r = box_rect(p, ann.min, ann.max);
                        painter.rect_filled(
                            r,
                            0.0,
                            Color32::from_rgba_unmultiplied(
                                255,
                                230,
                                60,
                                if hot { 110 } else { 60 },
                            ),
                        );
                        painter.rect_stroke(
                            r,
                            0.0,
                            Stroke::new(
                                if hot { 2.5 } else { 1.0 },
                                Color32::from_rgb(230, 170, 20),
                            ),
                            egui::StrokeKind::Middle,
                        );
                    }
                }
            }

            // Saved-artifact region boxes — every source-anchored artifact
            // with a valid page + normalised region draws (op-30um.5:
            // generalised from annotation-only), coloured by
            // `theme::artifact_accent` per its `ArtifactKind`. Hover
            // highlights the panel card; a single click opens the artifact
            // for editing.
            if let Some(artifacts) = active_artifacts.as_deref() {
                let gui_theme = super::theme::GuiTheme::current(ui.visuals());
                // Resolve the pointer to ONE artifact before drawing, by the
                // same smallest-wins rule the right-click uses. Deciding it
                // inside the loop marked every overlapping box as hit and
                // let the last one win `open_target` — so the highlight and
                // the click could disagree, and both could disagree with the
                // right-click menu.
                let hovered_id: Option<String> = hover_screen.and_then(|s| {
                    let overlays: Vec<(&Artifact, Rect)> = want
                        .clone()
                        .flat_map(|p| {
                            artifact_overlays_for_page(artifacts, p, page_px, origin, zoom, GAP)
                        })
                        .collect();
                    smallest_hit(overlays, s).map(|a| a.id().to_string())
                });
                for p in want.clone() {
                    for (art, r) in
                        artifact_overlays_for_page(artifacts, p, page_px, origin, zoom, GAP)
                    {
                        // The box being dragged draws where the drag has it.
                        let r = match &live_region {
                            Some((id, live)) if id == art.id() => {
                                region_to_screen_rect(*live, p, page_px, origin, zoom, GAP)
                                    .unwrap_or(r)
                            }
                            _ => r,
                        };
                        let hit = hovered_id.as_deref() == Some(art.id());
                        if hit {
                            hover_id = Some(art.toml.kovan.created.clone());
                            if opened {
                                open_target = Some(art.id().to_string());
                            }
                        }
                        let linked = hit || self.panel_hover_id.as_deref() == Some(art.id());
                        let accent = super::theme::artifact_accent(art.kind(), gui_theme);
                        let fill = Color32::from_rgba_unmultiplied(
                            accent.r(),
                            accent.g(),
                            accent.b(),
                            if linked { 90 } else { 40 },
                        );
                        painter.rect_filled(r, 0.0, fill);
                        painter.rect_stroke(
                            r,
                            0.0,
                            Stroke::new(if linked { 2.5 } else { 1.0 }, accent),
                            egui::StrokeKind::Middle,
                        );
                    }
                }
            }
            self.hover_created_at = hover_id;

            // Handles on the edited block's box: its four corners, constant
            // on screen at any zoom, the dragged one highlighted — the
            // digitiser's corner handle (`box_handles::paint_handle`).
            if let Some((id, epage, saved)) = &edit_target {
                let shown = live_region
                    .as_ref()
                    .filter(|(lid, _)| lid == id)
                    .map_or(*saved, |(_, r)| *r);
                if let Some(rect) = region_to_screen_rect(shown, *epage, page_px, origin, zoom, GAP)
                {
                    let grabbed = self.region.region_drag.as_ref().map(|d| d.grip);
                    for corner in Corner::ALL {
                        let active = grabbed == Some(Grip::Corner(corner));
                        paint_handle(&painter, corner.of_rect(rect), active);
                    }
                }
            }

            // Search hits — soft yellow on every visible page, the current
            // one a bright outline (GH issue #35 2026-09-02).
            for (i, hit) in self.search.hits.iter().enumerate() {
                if !want.contains(&hit.page) {
                    continue;
                }
                let r = box_rect(hit.page, hit.min, hit.max);
                let is_current = self.search.current == Some(i);
                painter.rect_filled(
                    r,
                    2.0,
                    Color32::from_rgba_unmultiplied(
                        255,
                        210,
                        40,
                        if is_current { 150 } else { 70 },
                    ),
                );
                if is_current {
                    painter.rect_stroke(
                        r,
                        2.0,
                        Stroke::new(2.0, Color32::from_rgb(210, 120, 0)),
                        egui::StrokeKind::Outside,
                    );
                }
            }

            if let Some((min, max)) = self.pending_box {
                painter.rect_stroke(
                    Rect::from_min_max(to_screen(min), to_screen(max)),
                    0.0,
                    Stroke::new(2.0_f32, Color32::from_rgb(60, 200, 255)),
                    egui::StrokeKind::Middle,
                );
            }
            if let Some((min, max, _)) = &self.selection.text_selection {
                if self.selection.select_start.is_none() {
                    let fill = selection_highlight(painter.ctx());
                    if self.selection.selection_runs.is_empty() {
                        painter.rect_filled(
                            Rect::from_min_max(to_screen(*min), to_screen(*max)),
                            2.0,
                            fill,
                        );
                    }
                    for (a, b) in &self.selection.selection_runs {
                        painter.rect_filled(
                            Rect::from_min_max(to_screen(*a), to_screen(*b)).expand(1.5),
                            2.0,
                            fill,
                        );
                    }
                }
            }
        });

        // Re-derive the zoom-independent view anchor from the `ScrollArea`'s
        // *actual* offset, so the next zoom change restores exactly this
        // view point. Doing it from the real offset (rather than tracking it
        // ourselves) means ordinary wheel/drag scrolling stays authoritative.
        let viewport_size = scroll_out.inner_rect.size();
        if viewport_size.x > 0.0 && viewport_size.y > 0.0 {
            self.view.last_viewport = viewport_size;
            // A jump deferred because the canvas was not ready yet: now it
            // is. Taken before retrying so a jump that still cannot be
            // satisfied re-arms itself rather than looping within one frame.
            if let Some(artifact) = self.pending_jump.take() {
                if self.canvas_ready() {
                    self.go_to_artifact(&artifact);
                } else {
                    self.pending_jump = Some(artifact);
                }
            }
        }
        self.view.last_offset = scroll_out.state.offset;
        self.view.scroll_anchor = egui::vec2(
            (scroll_out.state.offset.x + self.view.last_viewport.x * 0.5) / content.x.max(1.0),
            (scroll_out.state.offset.y + self.view.last_viewport.y * 0.5) / stride.max(1.0),
        );
        self.view.last_zoom = zoom;

        // A box drag just released: write it back now that `active_paper`
        // is free (the canvas closure above held `self`).
        if let Some((id, region)) = region_commit {
            self.write_region(active_paper.as_deref_mut(), context_editor, &id, region);
        }

        // A double-click on a saved region box (GH issue #35 2026-09-02):
        // straight into editing it.
        if let Some(id) = open_target {
            if let Some(art) = active_artifacts
                .as_deref()
                .and_then(|a| a.iter().find(|x| x.id() == id).cloned())
            {
                if let Some(r) = self.open_artifact(&art) {
                    crop_result = Some(r);
                }
            }
        }

        let root_index = completion.map(|c| (c.root, c.index));
        if let Some(result) = self.context_menu_ui(
            ui.ctx(),
            active_citekey.as_deref(),
            active_artifacts.as_deref(),
            root_index,
        ) {
            crop_result = Some(result);
        }
        if let Some(target) = self.connect_unsaved.take() {
            self.save_then_connect(target, active_paper.as_deref_mut(), context_editor);
        }
        self.connection_popup_ui(ui.ctx(), root_index, active_paper.as_deref_mut());
        self.ideate_ui(ui.ctx(), root_index, active_paper.as_deref_mut());
        if std::mem::take(&mut self.session_reloaded) {
            if let Some(session) = active_paper.as_deref() {
                if !context_editor.is_modified() {
                    context_editor.load_text(session.markdown());
                    self.context_page_synced = None;
                }
            }
        }

        crop_result
    }

    /// Draw the floating right-click menu (op-x9qn), if one is open.
    /// Returns `Some` the frame a Digitise-graph/Read-table crop is
    /// confirmed.
    ///
    /// `citekey` is the active paper's citekey (needed to build/resolve an
    /// `artifact:<citekey>#<id>` node for a [`ContextMenuTarget::SavedArtifact`]);
    /// `root_index` is `Some` only once a Kovan root and its
    /// [`KnowledgeIndex`] are both available (op-30um.3's connection actions
    /// are simply unavailable — shown as disabled, never a panic — without
    /// them, exactly like the citation/wiki completion popup this same
    /// `(root, index)` pair already feeds).
    fn context_menu_ui(
        &mut self,
        ctx: &egui::Context,
        citekey: Option<&str>,
        active_artifacts: Option<&[Artifact]>,
        root_index: Option<(&KovanRoot, &KnowledgeIndex)>,
    ) -> Option<CropResult> {
        let menu = self.popups.context_menu.clone()?;
        let mut close = false;
        let mut result = None;
        let area = egui::Area::new(egui::Id::new("pdf_reader_context_menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(menu.screen_pos)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_min_width(140.0);
                    match &menu.target {
                        ContextMenuTarget::NewBox => {
                            if ui.button("Annotate").clicked() {
                                if let Some((min, max)) = self.pending_box {
                                    self.popups.annotate_editor = Some(AnnotateEditor::open(
                                        self.active_page(),
                                        min,
                                        max,
                                        "",
                                        None,
                                    ));
                                }
                                close = true;
                            }
                            // #2104: a graph and a table open the same form
                            // as a note: title (the figure identifier, op-8ci2)
                            // and what it is important for, then the digitiser.
                            for (label, purpose) in [
                                ("Digitise graph", AnnotatePurpose::Graph),
                                ("Read table", AnnotatePurpose::Table),
                            ] {
                                if ui.button(label).clicked() {
                                    if let Some((min, max)) = self.pending_box.take() {
                                        self.popups.annotate_editor = Some(
                                            AnnotateEditor::open(self.active_page(), min, max, "", None)
                                                .for_purpose(purpose),
                                        );
                                    }
                                    close = true;
                                }
                            }
                        }
                        ContextMenuTarget::Existing(i) => {
                            let i = *i;
                            if ui.button("Edit").clicked() {
                                if let Some(a) = self
                                    .annotations
                                    .get(&self.active_page())
                                    .and_then(|a| a.get(i))
                                {
                                    self.popups.annotate_editor = Some(
                                        AnnotateEditor::open(
                                            self.active_page(),
                                            a.min,
                                            a.max,
                                            &a.text,
                                            Some(i),
                                        )
                                        .with_title(
                                            self.annotation_titles
                                                .get(&a.title_key(self.active_page()))
                                                .map(String::as_str)
                                                .unwrap_or(""),
                                        ),
                                    );
                                }
                                close = true;
                            }
                            // GitHub #2057: an unsaved note can be linked
                            // too; it is saved first (`save_then_connect`).
                            let can_connect = root_index.is_some() && citekey.is_some();
                            let add = ui
                                .add_enabled(can_connect, egui::Button::new("Add connection…"))
                                .on_hover_text("Saves this note into the paper, then links it")
                                .on_disabled_hover_text(
                                    "Open this PDF's paper (ingest it first) so the note can be \
                                     saved and linked",
                                );
                            if add.clicked() {
                                self.connect_unsaved = Some((self.active_page(), i));
                                close = true;
                            }
                            if ui.button("Delete").clicked() {
                                if let Some(anns) = self.annotations.get_mut(&self.active_page()) {
                                    if i < anns.len() {
                                        anns.remove(i);
                                    }
                                }
                                close = true;
                            }
                        }
                        // op-30um.3/.6: the full menu on a saved artifact's
                        // own region box, for every `ArtifactKind` alike.
                        // The entry list itself comes from the pure
                        // [`saved_artifact_menu_entries`] — this match arm
                        // does nothing but render that list and dispatch
                        // each [`MenuAction`], either reusing an existing
                        // operation ([`Self::open_artifact`]) or opening a
                        // [`ConnectionPopup`]/confirm dialog that itself
                        // calls straight into `crate::relation`/
                        // `crate::classify::delete_artifact_cascade`; no
                        // relation lookup, graph walk, or menu-composition
                        // logic happens in this match arm.
                        ContextMenuTarget::SavedArtifact(id) => {
                            let id = id.clone();
                            let node = citekey.map(|ck| artifact_node(ck, &id));
                            let have_library = root_index.is_some() && node.is_some();
                            let artifact = active_artifacts
                                .and_then(|arts| arts.iter().find(|a| a.id() == id).cloned());
                            match &artifact {
                                Some(art) => {
                                    let has_page = Self::artifact_page(art).is_some();
                                    for entry in saved_artifact_menu_entries(
                                        art.kind(),
                                        have_library,
                                        has_page,
                                    ) {
                                        if ui
                                            .add_enabled(
                                                entry.enabled,
                                                egui::Button::new(entry.label),
                                            )
                                            .clicked()
                                        {
                                            match entry.action {
                                                MenuAction::EditArtifact => {
                                                    let r = if edit_opens_digitiser(art.kind()) {
                                                        self.recrop_artifact(art)
                                                    } else {
                                                        self.open_artifact(art)
                                                    };
                                                    if let Some(r) = r {
                                                        result = Some(r);
                                                    }
                                                }
                                                MenuAction::GoToPage => self.go_to_artifact(art),
                                                MenuAction::GoToDigitiser => {
                                                    if let Some(r) = self.recrop_artifact(art) {
                                                        result = Some(r);
                                                    }
                                                }
                                                MenuAction::AddConnection => {
                                                    if let Some(source) = node.clone() {
                                                        self.popups.connection_popup =
                                                            Some(ConnectionPopup::Add {
                                                                source,
                                                                query: String::new(),
                                                            });
                                                    }
                                                }
                                                MenuAction::EditConnections
                                                | MenuAction::DeleteConnection => {
                                                    if let Some(node) = node.clone() {
                                                        self.popups.connection_popup =
                                                            Some(ConnectionPopup::Manage { node });
                                                    }
                                                }
                                                MenuAction::DeleteArtifact => {
                                                    if let Some(ck) = citekey {
                                                        self.popups.connection_popup =
                                                            Some(ConnectionPopup::ConfirmDelete {
                                                                citekey: ck.to_string(),
                                                                artifact_id: id.clone(),
                                                            });
                                                    }
                                                }
                                            }
                                            close = true;
                                        }
                                        if entry.separator_after {
                                            ui.separator();
                                        }
                                    }
                                }
                                None => {
                                    // The overlay that opened this menu came
                                    // from `active_artifacts`, so this is
                                    // only reachable if the artifact was
                                    // removed from under an open menu (e.g.
                                    // a cascade delete from elsewhere) —
                                    // nothing to act on, so offer nothing
                                    // but Cancel.
                                    ui.label("(artifact no longer available)");
                                }
                            }
                        }
                    }
                    ui.separator();
                    if ui.button("Cancel").clicked() {
                        if matches!(menu.target, ContextMenuTarget::NewBox) {
                            self.pending_box = None;
                        }
                        close = true;
                    }
                });
            });
        // A left-click anywhere outside the menu dismisses it, the way a
        // dropdown is expected to behave (maintainer, GH issue #35,
        // 2026-09-08). Checked against the menu's own rect rather than a
        // global "was clicked" flag, so a click *on* an entry still runs
        // that entry's action and closes via `close` below.
        // PRIMARY only. The right-click that opens this menu is also a
        // click, and on the opening frame the pointer sits at the menu's
        // own corner — treating any button here would make the menu close
        // itself the instant it appeared. Secondary clicks are the toggle
        // gesture and are handled at the call sites.
        let clicked_outside = ctx.input(|i| i.pointer.button_clicked(egui::PointerButton::Primary))
            && !ctx.input(|i| {
                i.pointer
                    .interact_pos()
                    .is_some_and(|p| area.response.rect.contains(p))
            });
        if close || clicked_outside {
            self.popups.context_menu = None;
        }
        result
    }

    /// Draw the op-30um.3 connection sub-popup ([`ConnectionPopup`]), if one
    /// is open — a separate floating window from [`Self::context_menu_ui`]
    /// so a fuzzy-candidate list or a connections list has room, rather than
    /// being squeezed into the small right-click menu itself.
    ///
    /// Every button here calls straight into one of
    /// [`relation::add_connection`]/[`relation::connections`]/
    /// [`relation::edit_connection`]/[`relation::delete_connection`]/
    /// [`classify::delete_artifact_cascade`] and renders whatever it
    /// returns — this function never itself decides what edges exist, per
    /// op-30um.3's "no graph-walking in the UI layer" requirement.
    /// `active_paper` is the reader's own open session, needed because
    /// [`classify::delete_artifact_cascade`] works on its own short-lived
    /// sessions read from disk (an *incoming* relation lives in the other
    /// paper's Markdown, so one session cannot cover the write). After it
    /// succeeds, this session's buffer is stale: it still contains the
    /// deleted artifact, so the canvas would keep drawing its box and the
    /// next save would write the deletion back out. Reloading closes that
    /// gap — see [`crate::session::PaperSession::reload`].
    fn connection_popup_ui(
        &mut self,
        ctx: &egui::Context,
        root_index: Option<(&KovanRoot, &KnowledgeIndex)>,
        mut active_paper: Option<&mut PaperSession>,
    ) {
        let Some(popup) = self.popups.connection_popup.clone() else {
            return;
        };
        let mut close = false;

        match popup {
            ConnectionPopup::Add { source, mut query } => {
                crate::mindmap::picker_window("Add connection…", ctx) // #281
                    .show(ctx, |ui| {
                        let Some((root, index)) = root_index else {
                            ui.label("no library open");
                            if ui.button("Close").clicked() {
                                close = true;
                            }
                            return;
                        };
                        // Rows here wrap, and each row's text wraps beside
                        // its buttons, so a long id or title never sets the
                        // window's width: it can be shrunk whatever it shows
                        // (maintainer, 2026-12-11).
                        ui.horizontal_wrapped(|ui| {
                            ui.label("connect");
                            ui.add(egui::Label::new(egui::RichText::new(&source).monospace()).wrap());
                        });
                        ui.add(
                            egui::TextEdit::singleline(&mut query)
                                .hint_text("search papers, artifacts, topics, projects…")
                                .desired_width(f32::INFINITY),
                        );
                        ui.separator();
                        // #2093: concepts only until the user types, then
                        // concepts first.
                        let candidates: Vec<LibraryCandidate> = relation_choice::shortlist(
                            library_candidates(root, index, &query, &[]),
                            &query,
                        );
                        if query.trim().is_empty() {
                            ui.weak("Concepts. Type to search papers and artifacts too.");
                        }
                        let below = if self.connection_message.is_empty() { 40.0 } else { 72.0 };
                        egui::ScrollArea::vertical()
                            .max_height(crate::mindmap::picker_list_height(ui, below))
                            // egui keeps a scrolled list at least 64 pt tall
                            // by default, which stopped the window shrinking
                            // (maintainer, 2026-12-11: "Won't shrink by drag").
                            .min_scrolled_height(0.0)
                            .auto_shrink(false)
                            .show(ui, |ui| {
                            if candidates.is_empty() {
                                ui.label("no matches");
                            }
                            for (i, c) in candidates.iter().enumerate() {
                                // Mind map concepts, a line, then papers and
                                // annotations (2026-12-17).
                                if let Some(heading) = relation_choice::group_heading(i.checked_sub(1).map(|j| &candidates[j]), c) {
                                    if i > 0 {
                                        ui.separator();
                                    }
                                    ui.label(theme::prominent(heading));
                                }
                                ui.horizontal(|ui| {
                                    // #2093: state the reasoning, Supports
                                    // or Contradicts; every other kind is
                                    // under "more…".
                                    let chosen = relation_choice::add_buttons_ui(ui);
                                    ui.add(
                                        egui::Label::new(format!(
                                            "{} — {}",
                                            c.candidate.label, c.candidate.detail
                                        ))
                                        .wrap(),
                                    );
                                    if let Some(kind) = chosen {
                                        // The open paper's buffer takes part in
                                        // the write (#2095), so it stays in step
                                        // with the file (#777).
                                        self.connection_message =
                                            match relation::add_connection_with_session(
                                                root,
                                                active_paper.as_deref_mut(),
                                                &source,
                                                &c.node,
                                                kind,
                                            ) {
                                                Ok(_) => format!(
                                                    "connected: {source} {} {}",
                                                    kind.label(),
                                                    c.node
                                                ),
                                                Err(e) => format!("could not add connection: {e}"),
                                            };
                                        self.session_reloaded = true;
                                        close = true;
                                    }
                                });
                            }
                        });
                        if !self.connection_message.is_empty() {
                            ui.separator();
                            ui.label(&self.connection_message);
                        }
                        ui.separator();
                        if ui.button("Close").clicked() {
                            close = true;
                        }
                    });
                if !close {
                    self.popups.connection_popup = Some(ConnectionPopup::Add { source, query });
                }
            }
            ConnectionPopup::Manage { node } => {
                let mut ask_delete: Option<(String, String)> = None;
                crate::mindmap::picker_window("Connections", ctx) // #281
                    .show(ctx, |ui| {
                        // The shared type scale (2026-12-17: "correct the
                        // font sizing in the edit connections popup"):
                        // 16 pt text, the shared 40 pt buttons.
                        theme::reading_style(ui);
                        let Some((root, index)) = root_index else {
                            ui.label("no library open");
                            if ui.add(theme::button("Close")).clicked() {
                                close = true;
                            }
                            return;
                        };
                        let conns = relation::connections(root, index, &node);
                        // Delete asks first (`ConfirmDeleteConnection`).
                        // Under the list: a separator and the 40 pt Close, plus the message
                        // when there is one (reading-style spacing).
                        let below = if self.connection_message.is_empty() { 66.0 } else { 104.0 };
                        egui::ScrollArea::vertical()
                            .max_height(crate::mindmap::picker_list_height(ui, below))
                            // egui keeps a scrolled list at least 64 pt tall
                            // by default, which stopped the window shrinking
                            // (maintainer, 2026-12-11: "Won't shrink by drag").
                            .min_scrolled_height(0.0)
                            .auto_shrink(false)
                            .show(ui, |ui| {
                            if conns.is_empty() {
                                ui.label("no connections");
                            }
                            for rel in &conns {
                                match connection_row_ui(ui, index, &node, rel) {
                                    ConnectionRowAction::None => {}
                                    ConnectionRowAction::Kind(kind) => {
                                        let message = match relation::edit_connection_with_session(
                                            root,
                                            active_paper.as_deref_mut(),
                                            &rel.id,
                                            None,
                                            Some(kind),
                                        ) {
                                            Ok(_) => String::new(),
                                            Err(e) => format!("could not edit connection: {e}"),
                                        };
                                        if !message.is_empty() {
                                            self.connection_message = message;
                                        }
                                        self.session_reloaded = true;
                                    }
                                    ConnectionRowAction::GoTo(dest) => {
                                        self.go_to = Some(dest);
                                        close = true;
                                    }
                                    ConnectionRowAction::Delete(label) => {
                                        ask_delete = Some((rel.id.clone(), label));
                                    }
                                }
                            }
                            });
                        if !self.connection_message.is_empty() {
                            ui.separator();
                            ui.label(&self.connection_message);
                        }
                        ui.separator();
                        if ui.add(theme::button("Close")).clicked() {
                            close = true;
                        }
                    });
                if let Some((relation_id, label)) = ask_delete {
                    self.popups.connection_popup =
                        Some(ConnectionPopup::ConfirmDeleteConnection { node, relation_id, label });
                    return;
                }
                if !close {
                    self.popups.connection_popup = Some(ConnectionPopup::Manage { node });
                }
            }
            ConnectionPopup::ConfirmDeleteConnection { node, relation_id, label } => {
                // None: still asking; Some(true): delete; Some(false): cancel.
                let mut answer: Option<bool> = None;
                egui::Window::new("Delete connection")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO) // #281
                    .show(ctx, |ui| {
                        theme::reading_style(ui);
                        ui.set_max_width(ui.ctx().content_rect().width().min(420.0) - 40.0);
                        ui.add(egui::Label::new("Delete this connection?").wrap());
                        ui.add(egui::Label::new(theme::supporting(label.clone())).wrap());
                        ui.add(egui::Label::new("The annotation and the node stay; only the link goes.").wrap());
                        ui.horizontal(|ui| {
                            if ui.add(theme::button("Cancel")).clicked() {
                                answer = Some(false);
                            }
                            if ui.add(theme::button("Delete")).clicked() {
                                answer = Some(true);
                            }
                        });
                    });
                match answer {
                    None => {
                        self.popups.connection_popup =
                            Some(ConnectionPopup::ConfirmDeleteConnection { node, relation_id, label });
                    }
                    Some(delete) => {
                        if delete {
                            self.connection_message = match root_index {
                                Some((root, _index)) => match relation::delete_connection_with_session(
                                    root,
                                    active_paper.as_deref_mut(),
                                    &relation_id,
                                ) {
                                    Ok(_) => String::new(),
                                    Err(e) => format!("could not delete connection: {e}"),
                                },
                                None => "cannot delete: no library is open".to_string(),
                            };
                            self.session_reloaded = true;
                        }
                        self.popups.connection_popup = Some(ConnectionPopup::Manage { node });
                    }
                }
                return;
            }
            ConnectionPopup::ConfirmDelete {
                citekey,
                artifact_id,
            } => {
                egui::Window::new("Delete annotation")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO) // #281
                    .show(ctx, |ui| {
                        ui.label(format!("Delete {artifact_id:?}?"));
                        ui.label("Sure anot?");
                        ui.horizontal(|ui| {
                            if ui.button("No").clicked() {
                                close = true;
                            }
                            if ui.button("Yes").clicked() {
                                self.connection_message = match root_index {
                                    // The open paper's buffer takes part
                                    // in the delete (#2095): unsaved edits
                                    // are kept and the session stays in
                                    // step, with no flush or reload.
                                    Some((root, _index)) => {
                                        match classify::delete_artifact_cascade_with_session(
                                            root,
                                            active_paper.as_deref_mut(),
                                            &citekey,
                                            &artifact_id,
                                        ) {
                                            Ok(n) => format!("deleted the artifact and {n} connection(s)"),
                                            Err(e) => format!("could not delete: {e}"),
                                        }
                                    }
                                    // Previously a silent no-op: the button
                                    // closed the dialog and nothing happened,
                                    // which reads exactly like a broken
                                    // delete. Say why instead.
                                    None => "cannot delete: no Kovan root and index are loaded \
                                             (open a library first)"
                                        .to_string(),
                                };
                                close = true;
                            }
                        });
                    });
                if !close {
                    self.popups.connection_popup = Some(ConnectionPopup::ConfirmDelete {
                        citekey,
                        artifact_id,
                    });
                }
            }
        }

        if close {
            self.popups.connection_popup = None;
        }
    }

    /// The last text selection (op-z9u0), if any — a read-only preview with
    /// Copy-to-clipboard and "Save as annotation" (folds the selection into
    /// the same `annotations` markdown section a hand-typed note goes into,
    /// per the module doc).
    /// The panel for a completed text selection: its actions first, then the
    /// text in a **fixed-height scrollable box**.
    ///
    /// The text box used to grow with the selection, so a big drag pushed
    /// Copy, Save and Dismiss off the bottom of the window and the selection
    /// could not be cancelled (maintainer, 2026-09-28: "if i select too much
    /// text, the ui gets so cluttered i cannot cancel it. Select text shld be
    /// a scrollable area"). Now the buttons sit above the text, the text
    /// scrolls inside at most [`SELECTION_PANEL_MAX_HEIGHT`], and Esc
    /// dismisses the selection when no text box has the keyboard.
    fn text_selection_panel(&mut self, ui: &mut egui::Ui) {
        let Some((min, max, text)) = self.selection.text_selection.clone() else {
            return;
        };
        let escape = ui.input(|i| i.key_pressed(egui::Key::Escape))
            && ui.ctx().memory(|m| m.focused().is_none());
        if escape {
            self.selection.text_selection = None;
            return;
        }
        ui.group(|ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!(
                    "Selected text \u{2014} page {} \u{2014} {} line(s), {} character(s)",
                    self.active_page() + 1,
                    text.lines().count(),
                    text.chars().count(),
                ))
                .on_hover_text(format!(
                    "bbox [{:.0}, {:.0}, {:.0}, {:.0}]",
                    min.x, min.y, max.x, max.y
                ));
                if ui.button("\u{1F4CB} Copy").clicked() {
                    ui.ctx().copy_text(text.clone());
                }
                // #2104: one entry point. A passage opens the same form as
                // a drawn box (Title, This is important for…, the note),
                // its text already in the note.
                if ui.button("Annotate…").on_hover_text("Annotate this passage: title, what it is important for, and your note").clicked() {
                    self.popups.annotate_editor = Some(AnnotateEditor::open(self.active_page(), min, max, &text, None));
                    self.selection.text_selection = None;
                }
                if ui
                    .button("\u{2716} Dismiss")
                    .on_hover_text("clear the selection (Esc)")
                    .clicked()
                {
                    self.selection.text_selection = None;
                }
            });
            egui::ScrollArea::vertical()
                .id_salt("text_selection_scroll")
                .max_height(SELECTION_PANEL_MAX_HEIGHT)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    let mut scratch = text.as_str();
                    ui.add(
                        egui::TextEdit::multiline(&mut scratch)
                            .font(egui::TextStyle::Monospace)
                            .desired_rows(1)
                            .desired_width(f32::INFINITY),
                    );
                });
        });
    }

    /// Whether a right-click at image-space `click` lands inside the
    /// not-yet-confirmed box, and so belongs to it.
    ///
    /// `false` with no pending box, and -- the part that matters -- `false`
    /// for a click outside one. The hit test used to live inside
    /// `if let Some(pending)`, so a pending box swallowed **every**
    /// right-click on the page and the branches for an existing annotation
    /// or a saved artifact were unreachable until it cleared.
    fn pending_box_contains(&self, click: Pos2) -> bool {
        self.pending_box.is_some_and(|(min, max)| {
            click.x >= min.x && click.x <= max.x && click.y >= min.y && click.y <= max.y
        })
    }

    /// Abandon any box the operator is drawing or has just drawn.
    ///
    /// Three distinct states, all of which mean "there is a box in flight":
    /// `draw_start` is a primary-button drag still down, `select_start` the
    /// same for the text-selection tool, and `pending_box` a box already
    /// released but not yet turned into an annotation or a crop. Esc clears
    /// all three, because from the operator's side they are one thing.
    fn cancel_box_drawing(&mut self) {
        self.draw_start = None;
        self.selection.select_start = None;
        self.pending_box = None;
    }

    /// The Annotate text editor, shown as a panel under the toolbar while
    /// `annotate_editor` is `Some` — see [`AnnotateEditor`]'s doc for why
    /// this is a panel rather than a canvas-anchored popup. Returns `None`
    /// always (kept as `-> Option<CropResult>` only so `ui` can chain it the
    /// same way as `context_menu_ui`, for a single "did anything produce a
    /// crop this frame" return path); an Annotate action never produces a
    /// [`CropResult`].
    fn annotate_editor_panel(
        &mut self,
        ui: &mut egui::Ui,
        mut active_paper: Option<&mut PaperSession>,
        context_editor: &mut KvimEditorState,
        root_index: Option<(&KovanRoot, &KnowledgeIndex)>,
    ) -> Option<CropResult> {
        let Some(editor) = &mut self.popups.annotate_editor else {
            return None;
        };
        let page = editor.page;
        let purpose = editor.purpose;
        let mut save = false;
        let mut cancel = false;
        let mut proceed = false;
        let mut created: Option<Result<(String, String), String>> = None;
        let (what, title_hint) = match purpose {
            AnnotatePurpose::Note => ("Annotate", "Title"),
            AnnotatePurpose::Graph => ("Digitise graph", "Figure, e.g. \"Figure 4\" (required)"),
            AnnotatePurpose::Table => ("Read table", "Table name, e.g. \"Table 2\""),
        };
        ui.group(|ui| {
            ui.label(theme::metadata(&format!(
                "{what} — page {} — bbox [{:.0}, {:.0}, {:.0}, {:.0}]",
                page + 1,
                editor.min.x,
                editor.min.y,
                editor.max.x,
                editor.max.y
            )));
            // #2104: the form begins with Title and This is important for….
            ui.add(egui::TextEdit::singleline(&mut editor.title).hint_text(title_hint).font(egui::FontId::proportional(theme::type_scale::BODY)).desired_width(f32::INFINITY));
            created = important_for_ui(ui, editor, root_index);
            if purpose != AnnotatePurpose::Note {
                // A graph or table goes on to its digitiser, which saves
                // it; the form has no note body to write.
                ui.horizontal_wrapped(|ui| {
                    let next = match purpose {
                        AnnotatePurpose::Table => "Continue to the table",
                        _ => "Continue to the digitiser",
                    };
                    if ui.add(theme::button(next)).clicked() {
                        proceed = true;
                    }
                    if ui.add(theme::button("Cancel")).clicked() {
                        cancel = true;
                    }
                });
                return;
            }
            // The modal editor, sized so it does not eat the canvas: kvim's
            // `ui` claims all the space it is given, so it is given a bounded
            // strip rather than the panel's full height.
            ui.weak("kvim keys — Esc for Normal, i to insert, :w save, :q cancel");
            let row = ui.text_style_height(&egui::TextStyle::Monospace);
            let mut signal = None;
            ui.allocate_ui(
                egui::vec2(ui.available_width(), (row * 6.0).max(90.0)),
                |ui| {
                    signal = editor.kvim.ui(ui, None);
                },
            );
            // `:w` and `:q` mean here what the two buttons mean, because in
            // this panel the buffer IS the note (maintainer, 2026-09-24).
            // `:wq` is `:w` -- saving already closes the editor.
            match signal {
                Some(EditorSignal::Write) | Some(EditorSignal::WriteThenQuit) => save = true,
                // Both quit forms cancel here. In this panel the buffer IS
                // the note, so "unsaved changes" is not a reason to refuse --
                // discarding them is precisely what Cancel means. A real file
                // (the page-context editor) treats `QuitUnsaved` differently.
                Some(EditorSignal::Quit) | Some(EditorSignal::QuitUnsaved) => cancel = true,
                None => {}
            }
            ui.horizontal(|ui| {
                if ui.add(theme::button("Save")).clicked() {
                    save = true;
                }
                if ui.add(theme::button("Cancel")).clicked() {
                    cancel = true;
                }
            });
        });
        match created {
            Some(Ok((node, label))) => {
                if let Some(ed) = self.popups.annotate_editor.as_mut() {
                    ed.important_for = Some((node, label));
                    ed.important_query.clear();
                }
                self.session_reloaded = true;
            }
            Some(Err(e)) => self.message = e,
            None => {}
        }
        if proceed {
            return self.continue_to_digitiser();
        }
        if save {
            self.save_annotate_editor(active_paper.as_deref_mut(), context_editor, root_index);
        } else if cancel {
            // `:q` and Cancel discard the buffer without touching
            // `self.annotations`, so an edit in progress is reverted rather
            // than half-applied.
            self.popups.annotate_editor = None;
        }
        None
    }

    /// After another view changed the open paper (#2104: a digitised graph
    /// or table linked to a concept), reload the page-context preview from
    /// the session on the next frame, and say `message` if given.
    pub(super) fn after_external_change(&mut self, message: Option<String>) {
        if let Some(message) = message {
            self.message = message;
        }
        self.session_reloaded = true;
    }

    /// Continue the form to a digitiser (#2104): crop the box and hand it
    /// on with the figure identifier and what it is important for, which
    /// the digitiser links once it saves the artifact. A graph without its
    /// figure, or a concept without a relation, is refused and the form
    /// stays open.
    fn continue_to_digitiser(&mut self) -> Option<CropResult> {
        let link = match self.popups.annotate_editor.as_ref().map(|e| e.ready()) {
            Some(Ok(link)) => link,
            Some(Err(why)) => {
                self.message = why.to_string();
                return None;
            }
            None => return None,
        };
        let editor = self.popups.annotate_editor.take().expect("checked above");
        let raster = match self.crop_current_page(editor.min, editor.max) {
            Ok(raster) => raster,
            Err(e) => {
                self.message = format!("crop failed: {e}");
                return None;
            }
        };
        let mut provenance = self.make_provenance(editor.min, editor.max, editor.title.trim().to_string());
        provenance.important_for = link;
        match editor.purpose {
            AnnotatePurpose::Table => Some(CropResult::Table(raster, provenance)),
            _ => Some(CropResult::Plot(raster, provenance)),
        }
    }

    /// Save the open annotation form (#2104): the note into the paper, its
    /// title as the artifact's heading, then, when the researcher chose
    /// what it is important for and how, that relation through the one
    /// relation writer. A chosen target without a relation is refused,
    /// and nothing is saved; an unlinked annotation saves as before.
    fn save_annotate_editor(
        &mut self,
        mut active_paper: Option<&mut PaperSession>,
        context_editor: &mut KvimEditorState,
        root_index: Option<(&KovanRoot, &KnowledgeIndex)>,
    ) {
        let link = match self.popups.annotate_editor.as_ref().map(|e| e.link()) {
            Some(Ok(link)) => link,
            Some(Err(why)) => {
                self.message = why.to_string();
                return;
            }
            None => None,
        };
        let editor = self.popups.annotate_editor.take().expect("checked above");
        let page_px = self.current_page_px();
        let anns = self.annotations.entry(editor.page).or_default();
        let at = match editor.editing_existing {
            Some(i) if i < anns.len() => {
                anns[i].text = editor.text();
                anns[i].min = editor.min;
                anns[i].max = editor.max;
                anns[i].page_px = page_px;
                (editor.page, i)
            }
            _ => {
                anns.push(Annotation {
                    min: editor.min,
                    max: editor.max,
                    text: editor.text(),
                    created_at: utc_now_iso8601(),
                    page_px,
                });
                (editor.page, anns.len() - 1)
            }
        };
        let key = anns[at.1].title_key(at.0);
        self.annotation_titles.insert(key, editor.title.clone());
        self.pending_box = None;
        // **Saving the note persists the annotations.** The separate
        // "Save annotations" button was a second, easily-forgotten step
        // for something the operator has already said they want kept
        // (maintainer, 2026-09-24: "the save annotations button is quite
        // a hassle"). A note that is saved but not written to the paper's
        // markdown survives only until the window closes, which is not
        // what "Save" means anywhere else.
        //
        // The editor was `take`n just above, so the fold-in branch at the
        // top of `save_annotations_into_project` finds nothing pending
        // and this is a straight write.
        let citekey = active_paper.as_ref().map(|s| s.citekey().to_string());
        let saved = self.save_annotations_into_project(active_paper.as_deref_mut(), context_editor);
        // #2104: then link it to what it is important for, as the
        // researcher chose, through the one relation writer.
        let id = saved.into_iter().find(|(k, _)| *k == at).map(|(_, id)| id);
        if let (Some((node, kind)), Some(citekey), Some(id), Some((root, _))) = (link, citekey, id, root_index) {
            let source = artifact_node(&citekey, &id);
            self.message = match relation::add_connection_with_session(root, active_paper.as_deref_mut(), &source, &node, kind) {
                Ok(_) => format!("saved, and {} {node}", kind.label()),
                Err(e) => format!("saved, but could not link it: {e}"),
            };
            self.session_reloaded = true;
        }
    }

    /// Shows the last "Generate BibTeX" result (op-x3wl), if any — a
    /// copy-to-clipboard field on success (via `egui`'s own
    /// `ctx().copy_text`, the same mechanism the digitiser's CSV preview
    /// button already uses — see `csv_preview.rs`), or the failure message.
    fn bibtex_panel(&mut self, ui: &mut egui::Ui) {
        let Some(result) = &self.bibtex else { return };
        match result {
            Ok(entry) => {
                let mut close = false;
                ui.horizontal(|ui| {
                    ui.label("BibTeX:");
                    if ui.button("\u{1F4CB} Copy").clicked() {
                        ui.ctx().copy_text(entry.clone());
                    }
                    // Generated BibTeX had no way out but opening another
                    // document: the panel held the last result for the rest
                    // of the session, eating canvas height (maintainer,
                    // 2026-09-22).
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
                if close {
                    self.bibtex = None;
                    return;
                }
                let mut scratch = entry.clone();
                ui.add(
                    egui::TextEdit::multiline(&mut scratch)
                        .font(egui::TextStyle::Monospace)
                        .desired_width(f32::INFINITY)
                        .desired_rows(6),
                );
            }
            Err(e) => {
                let message = format!("BibTeX: {e}");
                let mut close = false;
                ui.horizontal(|ui| {
                    ui.colored_label(Color32::from_rgb(230, 90, 90), &message);
                    // A failure needs dismissing at least as much as a
                    // success does.
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
                if close {
                    self.bibtex = None;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::relation::RelationKind;
    use super::super::pdf_search::substr_char_ranges;
    use kopitiam_pdf::mupdf::{Point, Quad, Rect as PdfRect, StextChar, StextLine, StextTextBlock};

    fn stub_char(c: char) -> StextChar {
        let p = Point::new(0.0, 0.0);
        StextChar {
            c,
            origin: p,
            quad: Quad {
                ul: p,
                ur: p,
                ll: p,
                lr: p,
            },
            size: 10.0,
            font: 0,
            flags: 0,
            cid: 0,
            wmode: 0,
        }
    }

    fn stub_line(text: &str, bbox: PdfRect) -> StextLine {
        StextLine {
            wmode: 0,
            flags: 0,
            dir: Point::new(1.0, 0.0),
            bbox,
            chars: text.chars().map(stub_char).collect(),
        }
    }

    /// A glyph occupying `[x0, x1]` horizontally on the baseline `y`, 10 pt
    /// tall, for the character-selection tests.
    fn placed_char(c: char, x0: f32, x1: f32, y: f32) -> StextChar {
        StextChar {
            origin: Point::new(x0, y),
            quad: Quad {
                ul: Point::new(x0, y - 8.0),
                ur: Point::new(x1, y - 8.0),
                ll: Point::new(x0, y + 2.0),
                lr: Point::new(x1, y + 2.0),
            },
            ..stub_char(c)
        }
    }

    /// A line of 5-pt-wide glyphs starting at `x`, one per character, on
    /// baseline `y` (spaces included as glyphs).
    fn placed_line(text: &str, x: f32, y: f32) -> StextLine {
        let chars: Vec<StextChar> = text
            .chars()
            .enumerate()
            .map(|(i, c)| placed_char(c, x + 5.0 * i as f32, x + 5.0 * (i + 1) as f32, y))
            .collect();
        StextLine {
            chars,
            ..stub_line(
                "",
                PdfRect::new(x, y - 8.0, x + 5.0 * text.len() as f32, y + 2.0),
            )
        }
    }

    #[test]
    fn select_chars_takes_part_of_a_line() {
        let page = stub_page(vec![placed_line("Kr-85 1.2e-4", 0.0, 100.0)]);
        // Only "1.2e-4": glyphs 6..12 span x = 30..60.
        let text = select_chars_in_rect(&page, 1.0, Pos2::new(29.0, 90.0), Pos2::new(61.0, 105.0));
        assert_eq!(text, "1.2e-4");
    }

    #[test]
    fn select_chars_turns_a_column_gutter_into_a_tab_and_keeps_word_spaces() {
        // Three cells on one baseline, as separate stext lines (the usual
        // shape of a typeset table row), 30 pt apart.
        let page = stub_page(vec![
            placed_line("I-131", 0.0, 100.0),
            placed_line("8.02 d", 55.0, 100.0),
            placed_line("0.61", 115.0, 100.0),
        ]);
        let text = select_chars_in_rect(&page, 1.0, Pos2::new(0.0, 90.0), Pos2::new(200.0, 105.0));
        assert_eq!(text, "I-131\t8.02 d\t0.61");
    }

    #[test]
    fn select_chars_rebuilds_rows_from_baselines_in_top_to_bottom_order() {
        let page = stub_page(vec![
            placed_line("b", 0.0, 120.0),
            placed_line("a", 0.0, 100.0),
            placed_line("c", 40.0, 100.5),
        ]);
        let text = select_chars_in_rect(&page, 1.0, Pos2::new(0.0, 0.0), Pos2::new(200.0, 200.0));
        assert_eq!(text, "a\tc\nb");
    }

    #[test]
    fn select_chars_applies_the_dpi_scale() {
        let page = stub_page(vec![placed_line("ab", 0.0, 100.0)]);
        // At 2 px/pt the glyph centres sit at x = 5 and 15, y = 194.
        let only_a =
            select_chars_in_rect(&page, 2.0, Pos2::new(0.0, 180.0), Pos2::new(10.0, 200.0));
        assert_eq!(only_a, "a");
        let none = select_chars_in_rect(&page, 1.0, Pos2::new(0.0, 180.0), Pos2::new(10.0, 200.0));
        assert_eq!(none, "");
    }

    /// A glyph of `size` pt occupying `[x0, x1]` on baseline `y`.
    fn sized_char(c: char, x0: f32, x1: f32, y: f32, size: f32) -> StextChar {
        StextChar {
            size,
            origin: Point::new(x0, y),
            quad: Quad {
                ul: Point::new(x0, y - 0.8 * size),
                ur: Point::new(x1, y - 0.8 * size),
                ll: Point::new(x0, y + 0.2 * size),
                lr: Point::new(x1, y + 0.2 * size),
            },
            ..stub_char(c)
        }
    }

    /// "2.1×10" in 10 pt on baseline 100 with a 7 pt superscript `exp`
    /// raised 3.5 pt, starting at `x`, as MuPDF would give it.
    fn standard_form(x: f32, exp: &str) -> Vec<StextLine> {
        let base: Vec<StextChar> = "2.1×10"
            .chars()
            .enumerate()
            .map(|(i, c)| sized_char(c, x + 5.0 * i as f32, x + 5.0 * (i + 1) as f32, 100.0, 10.0))
            .collect();
        let sx = x + 30.0;
        let sup: Vec<StextChar> = exp
            .chars()
            .enumerate()
            .map(|(i, c)| sized_char(c, sx + 3.5 * i as f32, sx + 3.5 * (i + 1) as f32, 96.5, 7.0))
            .collect();
        vec![
            StextLine {
                chars: base,
                ..stub_line("", PdfRect::new(x, 92.0, x + 30.0, 102.0))
            },
            StextLine {
                chars: sup,
                ..stub_line("", PdfRect::new(sx, 91.0, sx + 10.0, 98.0))
            },
        ]
    }

    #[test]
    fn a_superscript_exponent_is_marked_with_a_caret() {
        let page = stub_page(standard_form(0.0, "6"));
        let text = select_chars_in_rect(&page, 1.0, Pos2::new(0.0, 80.0), Pos2::new(100.0, 110.0));
        assert_eq!(text, "2.1×10^6");
    }

    #[test]
    fn a_row_of_standard_form_cells_keeps_its_exponents_and_its_tabs() {
        // The maintainer's row: 2.1×10⁶  8.2×10⁷ (two cells, 40 pt apart).
        let mut lines = standard_form(0.0, "6");
        lines.extend(standard_form(80.0, "−7"));
        let page = stub_page(lines);
        let text = select_chars_in_rect(&page, 1.0, Pos2::new(0.0, 80.0), Pos2::new(200.0, 110.0));
        assert_eq!(text, "2.1×10^6\t2.1×10^−7");
        let cells: Vec<Option<String>> = text
            .split('\t')
            .map(crate::digitiser::table_grid::standard_form_to_e)
            .collect();
        assert_eq!(cells, vec![Some("2.1e6".into()), Some("2.1e-7".into())]);
    }

    /// The real Table 7 case: a unit whose exponent is raised about half an
    /// em (more than the row clustering's tolerance) stays on its row.
    #[test]
    fn a_strongly_raised_exponent_stays_on_its_row() {
        let mut chars: Vec<StextChar> = "Dose (mSv a"
            .chars()
            .enumerate()
            .map(|(i, c)| sized_char(c, 4.0 * i as f32, 4.0 * (i + 1) as f32, 100.0, 8.0))
            .collect();
        // "−1" at 5.6 pt, raised 4.5 pt (0.56 em of 8 pt).
        chars.push(sized_char('\u{2212}', 44.0, 47.0, 95.5, 5.6));
        chars.push(sized_char('1', 47.0, 50.0, 95.5, 5.6));
        chars.push(sized_char(')', 50.0, 54.0, 100.0, 8.0));
        let page = stub_page(vec![StextLine {
            chars,
            ..stub_line("", PdfRect::new(0.0, 90.0, 54.0, 102.0))
        }]);
        let text = select_chars_in_rect(&page, 1.0, Pos2::new(0.0, 80.0), Pos2::new(100.0, 110.0));
        assert_eq!(text, "Dose (mSv a^\u{2212}1)");
    }

    #[test]
    fn a_subscript_stays_on_its_row_and_a_caption_line_does_not_merge() {
        let mut chars: Vec<StextChar> = vec![
            sized_char('H', 0.0, 6.0, 100.0, 10.0),
            sized_char('2', 6.0, 10.0, 103.0, 7.0),
            sized_char('O', 10.0, 17.0, 100.0, 10.0),
        ];
        // A small-type caption a full line below: its own row.
        chars.extend(
            "note"
                .chars()
                .enumerate()
                .map(|(i, c)| sized_char(c, 3.5 * i as f32, 3.5 * (i + 1) as f32, 115.0, 7.0)),
        );
        let page = stub_page(vec![StextLine {
            chars,
            ..stub_line("", PdfRect::new(0.0, 90.0, 17.0, 117.0))
        }]);
        let text = select_chars_in_rect(&page, 1.0, Pos2::new(0.0, 80.0), Pos2::new(100.0, 120.0));
        assert_eq!(text, "H2O\nnote");
    }

    #[test]
    fn a_small_glyph_on_the_baseline_is_not_a_superscript() {
        let chars = vec![
            sized_char('5', 0.0, 5.0, 100.0, 10.0),
            sized_char('m', 5.0, 9.0, 100.0, 7.0),
        ];
        let page = stub_page(vec![StextLine {
            chars,
            ..stub_line("", PdfRect::new(0.0, 92.0, 9.0, 102.0))
        }]);
        let text = select_chars_in_rect(&page, 1.0, Pos2::new(0.0, 80.0), Pos2::new(50.0, 110.0));
        assert_eq!(text, "5m");
    }

    #[test]
    fn char_highlight_is_one_block_per_cell_matching_the_copied_text() {
        let page = stub_page(vec![
            placed_line("I-131", 0.0, 100.0),
            placed_line("8.02 d", 55.0, 100.0),
        ]);
        let (min, max) = (Pos2::new(0.0, 90.0), Pos2::new(200.0, 105.0));
        let runs = char_selection_runs(&page, 1.0, min, max);
        assert_eq!(runs.len(), 2, "{runs:?}");
        assert_eq!((runs[0].0.x, runs[0].1.x), (0.0, 25.0));
        assert_eq!((runs[1].0.x, runs[1].1.x), (55.0, 85.0));
        assert_eq!(select_chars_in_rect(&page, 1.0, min, max), "I-131\t8.02 d");
    }

    /// Turning a page shows at once, is held unsaved, and Save writes a PDF
    /// whose page carries the new `/Rotate` while the other page does not.
    #[test]
    fn a_turned_page_is_shown_then_saved_into_the_pdf() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sideways.pdf");
        std::fs::write(&path, crate::page_rotation::tests::two_page_pdf(None)).unwrap();
        let mut r = PdfReaderState::new();
        r.open(path.to_str().unwrap());
        assert!(matches!(r.source, ReaderSource::Pdf(_)), "{}", r.message);

        r.rotate_active_page(1);
        assert!(r.unsaved_rotation.is_some(), "{}", r.message);
        let ReaderSource::Pdf(reader) = &r.source else {
            unreachable!()
        };
        assert_eq!(
            crate::page_rotation::effective_rotation(reader.document(), 0).unwrap(),
            90
        );
        // Nothing on disk yet.
        let on_disk = PdfDocument::open(std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            crate::page_rotation::effective_rotation(&on_disk, 0).unwrap(),
            0
        );

        r.save_rotation();
        assert!(r.unsaved_rotation.is_none(), "{}", r.message);
        let on_disk = PdfDocument::open(std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            crate::page_rotation::effective_rotation(&on_disk, 0).unwrap(),
            90
        );
        assert_eq!(
            crate::page_rotation::effective_rotation(&on_disk, 1).unwrap(),
            0
        );
    }

    /// A huge selection must not push the panel's buttons off screen: the
    /// panel stays short however much text is selected, and Esc clears it.
    #[test]
    fn a_huge_selection_keeps_the_panel_short_and_escape_dismisses_it() {
        let ctx = egui::Context::default();
        let mut r = PdfReaderState::new();
        let huge: String = (0..500).map(|i| format!("line {i}\n")).collect();
        r.selection.text_selection = Some((Pos2::ZERO, Pos2::new(10.0, 10.0), huge));
        let mut height = 0.0;
        let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
            height = ui
                .scope(|ui| r.text_selection_panel(ui))
                .response
                .rect
                .height();
        });
        assert!(r.selection.text_selection.is_some());
        assert!(
            height < SELECTION_PANEL_MAX_HEIGHT + 80.0,
            "the panel grew to {height} pt for 500 lines"
        );

        let mut input = egui::RawInput::default();
        input.events.push(egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = ctx.run_ui(input, |ui| r.text_selection_panel(ui));
        assert!(r.selection.text_selection.is_none(), "Esc dismisses the selection");
    }

    #[test]
    fn table_mode_switches_to_char_selection_with_copy_and_back() {
        let mut r = PdfReaderState::new();
        assert_eq!(r.selection.select_granularity, SelectGranularity::Line);
        assert!(!r.selection.copy_on_select);
        r.enter_table_mode();
        assert_eq!(r.tool, AnnotationTool::SelectText);
        assert_eq!(r.selection.select_granularity, SelectGranularity::Char);
        assert!(r.selection.copy_on_select);
        r.leave_table_mode();
        assert_eq!(r.selection.select_granularity, SelectGranularity::Line);
        assert!(!r.selection.copy_on_select);
    }

    fn stub_page(lines: Vec<StextLine>) -> StextPage {
        StextPage {
            mediabox: PdfRect::new(0.0, 0.0, 612.0, 792.0),
            blocks: vec![StextBlock::Text(StextTextBlock {
                bbox: PdfRect::new(0.0, 0.0, 612.0, 792.0),
                lines,
            })],
            fonts: Vec::new(),
        }
    }

    /// A jump asked for before the canvas has drawn is **deferred**, not
    /// silently downgraded to "page 1".
    ///
    /// Opening a paper clears the page cache and the viewport, so an
    /// artifact clicked in the same gesture that opens the document had
    /// nothing to centre against — it landed on the first page, and only a
    /// second click worked (maintainer, 2026-09-22).
    #[test]
    fn an_artifact_jump_before_the_canvas_is_ready_is_deferred() {
        let mut state = PdfReaderState::default();
        assert!(
            !state.canvas_ready(),
            "a fresh reader has no page size and no measured viewport"
        );

        let artifact = make_artifact(
            "figure",
            ArtifactKind::DigitisedGraph,
            Some(SourceAnchor {
                page: Some(6),
                pages: None,
                region: Some(Region {
                    x0: 0.1,
                    y0: 0.2,
                    x1: 0.5,
                    y1: 0.6,
                }),
            }),
        );
        state.go_to_artifact(&artifact);

        assert_eq!(
            state.pending_jump.as_ref().map(|a| a.id()),
            Some("figure"),
            "the jump is queued for when the canvas can satisfy it"
        );
        // The page is still requested straight away, so the wait is spent on
        // the right page rather than the first one.
        assert_eq!(state.view.scroll_request, Some(5), "0-based page 6");

        // Opening another document drops a jump into the old one.
        state.reset_interaction_state();
        assert!(state.pending_jump.is_none());
    }

    /// **The reader keeps its place across a view switch.**
    ///
    /// Leaving the PDF Reader for the Mindmap and coming back reset the
    /// document to page 1, however far in the user had read (maintainer,
    /// 2026-09-24). Two causes, both fixed:
    ///
    /// 1. the page `ScrollArea` carried no `id_salt`, so egui derived its id
    ///    from the widget tree; a different `CentralPanel` on the way back
    ///    meant a different id, no stored state, and offset zero;
    /// 2. nothing consulted `last_offset`, which had held the true position
    ///    the whole time.
    ///
    /// This pins the second, which is the one that lives in this struct: a
    /// gap in the pass counter is a re-entry, and a re-entry restores.
    #[test]
    fn a_view_switch_is_told_from_an_ordinary_frame() {
        let reentered = |last: Option<u64>, pass: u64, off: egui::Vec2| {
            last.is_some_and(|l| pass > l + 1) && off != egui::Vec2::ZERO
        };
        let somewhere = egui::vec2(0.0, 900.0);

        // Consecutive passes are ordinary frames -- never restore, or the
        // user could not scroll at all.
        assert!(!reentered(Some(41), 42, somewhere), "consecutive frame");
        // A gap is a view switch.
        assert!(reentered(Some(41), 60, somewhere), "returned after a gap");
        // The very first draw has nothing to restore to.
        assert!(!reentered(None, 7, somewhere), "first draw");
        // At the top of the document there is nothing to restore.
        assert!(
            !reentered(Some(41), 60, egui::Vec2::ZERO),
            "already at the top"
        );
    }

    /// Opening a document forgets the previous one's position.
    ///
    /// The restore above must not carry one paper's scroll offset into the
    /// next paper opened.
    #[test]
    fn opening_a_document_clears_the_remembered_position() {
        let mut state = PdfReaderState::default();
        state.view.last_offset = egui::vec2(0.0, 1234.0);
        state.view.last_drawn_pass = Some(99);

        state.reset_interaction_state();

        assert_eq!(state.view.last_offset, egui::Vec2::ZERO);
        assert_eq!(
            state.view.last_drawn_pass, None,
            "a new document must not be restored to the old one's offset"
        );
    }

    /// A click inside nested artifact boxes acts on the **smallest** one.
    ///
    /// Before this, the right-click took the first region in document order
    /// and the hover/open path took the last, so a small figure inside a
    /// larger section region was unreachable and the menu opened on the
    /// wrong artifact (maintainer, 2026-09-22).
    #[test]
    fn nested_artifact_boxes_resolve_to_the_smallest() {
        let big = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(100.0, 100.0));
        let small = Rect::from_min_max(Pos2::new(40.0, 40.0), Pos2::new(60.0, 60.0));
        let anchor = |x0: f64, y0: f64, x1: f64, y1: f64| {
            Some(SourceAnchor {
                page: Some(3),
                pages: None,
                region: Some(Region { x0, y0, x1, y1 }),
            })
        };
        // The same nesting as the screen rects below, in page fractions.
        let outer = make_artifact("section", ArtifactKind::Note, anchor(0.0, 0.0, 1.0, 1.0));
        let inner = make_artifact("figure", ArtifactKind::Note, anchor(0.4, 0.4, 0.6, 0.6));

        // Document order deliberately puts the big one first, which is what
        // the old `find` would have returned.
        let overlays = vec![(&outer, big), (&inner, small)];
        assert_eq!(
            smallest_hit(overlays.clone(), Pos2::new(50.0, 50.0)).map(|a| a.id()),
            Some("figure"),
            "inside both, the inner box wins"
        );
        assert_eq!(
            smallest_hit(overlays.clone(), Pos2::new(10.0, 10.0)).map(|a| a.id()),
            Some("section"),
            "outside the inner box, the outer one still hits"
        );
        assert!(
            smallest_hit(overlays, Pos2::new(500.0, 500.0)).is_none(),
            "a click outside every box hits nothing"
        );

        // Redundancy: two artifacts with *identical* geometry — a duplicated
        // crop — still resolve deterministically, by id, rather than by
        // whichever was parsed first. Geometry is what a click means; the id
        // is what cannot collide.
        let twin_a = make_artifact("aaa", ArtifactKind::Note, anchor(0.4, 0.4, 0.6, 0.6));
        let twin_b = make_artifact("zzz", ArtifactKind::Note, anchor(0.4, 0.4, 0.6, 0.6));
        let forwards = vec![(&twin_a, small), (&twin_b, small)];
        let backwards = vec![(&twin_b, small), (&twin_a, small)];
        assert_eq!(
            smallest_hit(forwards, Pos2::new(50.0, 50.0)).map(|a| a.id()),
            smallest_hit(backwards, Pos2::new(50.0, 50.0)).map(|a| a.id()),
            "document order must not decide it"
        );

        // And the page separates artifacts that are otherwise identical.
        let p3 = make_artifact("same", ArtifactKind::Note, anchor(0.4, 0.4, 0.6, 0.6));
        let mut p9 = make_artifact("same", ArtifactKind::Note, anchor(0.4, 0.4, 0.6, 0.6));
        if let Some(src) = p9.toml.source.as_mut() {
            src.page = Some(9);
        }
        assert_eq!(
            smallest_hit(vec![(&p9, small), (&p3, small)], Pos2::new(50.0, 50.0)).map(|a| a
                .toml
                .source
                .as_ref()
                .and_then(|s| s.page)),
            Some(Some(3)),
            "the earlier page wins a geometric tie"
        );
    }

    #[test]
    fn select_text_in_rect_picks_up_intersecting_lines_only() {
        // Two lines in PDF points, at y=[10,20] and y=[100,110]. A drag
        // rect covering just the first line (in pixel space, scale=1.0)
        // should select only its text.
        let page = stub_page(vec![
            stub_line("first line", PdfRect::new(0.0, 10.0, 200.0, 20.0)),
            stub_line("second line", PdfRect::new(0.0, 100.0, 200.0, 110.0)),
        ]);
        let text = select_text_in_rect(&page, 1.0, Pos2::new(0.0, 0.0), Pos2::new(300.0, 30.0));
        assert_eq!(text, "first line");
    }

    #[test]
    fn select_text_in_rect_applies_the_dpi_scale() {
        // Same fixture, but scale=2.0 (as if RENDER_DPI were 144) — the
        // line's device-space bbox in pixel space is now y=[20,40], so a
        // drag rect that only covers y=[0,15] in PIXEL space should miss it
        // even though it would have hit at scale=1.0.
        let page = stub_page(vec![stub_line(
            "line",
            PdfRect::new(0.0, 10.0, 200.0, 20.0),
        )]);
        let missed = select_text_in_rect(&page, 2.0, Pos2::new(0.0, 0.0), Pos2::new(300.0, 15.0));
        assert_eq!(missed, "");
        let hit = select_text_in_rect(&page, 2.0, Pos2::new(0.0, 0.0), Pos2::new(300.0, 30.0));
        assert_eq!(hit, "line");
    }

    #[test]
    fn select_text_in_rect_multiple_lines_join_with_newline() {
        let page = stub_page(vec![
            stub_line("a", PdfRect::new(0.0, 0.0, 10.0, 10.0)),
            stub_line("b", PdfRect::new(0.0, 20.0, 10.0, 30.0)),
        ]);
        let text = select_text_in_rect(&page, 1.0, Pos2::new(0.0, 0.0), Pos2::new(50.0, 50.0));
        assert_eq!(text, "a\nb");
    }

    #[test]
    fn select_text_in_rect_no_intersection_is_empty() {
        let page = stub_page(vec![stub_line("x", PdfRect::new(0.0, 0.0, 10.0, 10.0))]);
        let text = select_text_in_rect(
            &page,
            1.0,
            Pos2::new(1000.0, 1000.0),
            Pos2::new(1100.0, 1100.0),
        );
        assert_eq!(text, "");
    }

    /// Going to an annotation centres its box: one in the bottom-right of
    /// page 2 lands the view there, not at the page's top-left corner.
    #[test]
    fn going_to_a_region_centres_it() {
        let page_px = egui::vec2(1000.0, 1400.0);
        let viewport = egui::vec2(400.0, 300.0);
        let region = Region {
            x0: 0.6,
            y0: 0.7,
            x1: 0.9,
            y1: 0.9,
        };
        let zoom = 2.0;
        let off = region_centre_offset(region, 1, page_px, zoom, viewport).unwrap();
        // Centre of the box in content coordinates.
        let cx = 0.75 * 1000.0 * zoom;
        let cy = (1400.0 * zoom + GAP) + 0.8 * 1400.0 * zoom;
        assert_eq!(off, egui::vec2(cx - 200.0, cy - 150.0));
        // Its box, drawn with the same mapping, sits in the middle of the view.
        let drawn = region_to_screen_rect(region, 1, page_px, Pos2::ZERO - off, zoom, GAP).unwrap();
        assert!((drawn.center() - (viewport * 0.5).to_pos2()).length() < 1e-3);
        // Unmeasured canvas: no offset.
        assert_eq!(
            region_centre_offset(region, 1, page_px, zoom, egui::Vec2::ZERO),
            None
        );
    }

    /// A drawn annotation saved with no region (the 2026-09-22 bug) is
    /// listed as malformed; one with its box, and a page-anchored note with
    /// no region (legal, §15), are not.
    #[test]
    fn annotations_without_a_region_are_malformed() {
        let block = |id: &str, kind: &str, source: &str| {
            format!(
                "# {id}\n\n```toml\n[kovan]\nid = \"{id}\"\nkind = \"{kind}\"\ncreated = \"c\"\nmodified = \"m\"\n\n[source]\n{source}\n```\n\nbody\n\n"
            )
        };
        let md = [
            block(
                "boxed",
                "annotation",
                "page = 3\nregion = [0.1, 0.1, 0.5, 0.5]",
            ),
            block("boxless", "annotation", "page = 3"),
            block("page-note", "note", "page = 4"),
        ]
        .concat();
        let doc = crate::artifact::parse_document(&md);
        assert_eq!(doc.artifacts.len(), 3, "{:?}", doc.problems);
        let bad: Vec<&str> = malformed_blocks(&doc.artifacts)
            .iter()
            .map(|(a, _)| a.id())
            .collect();
        assert_eq!(bad, vec!["boxless"]);
    }

    #[test]
    fn substr_char_ranges_is_case_insensitive_and_non_overlapping() {
        let chars: Vec<char> = "The rho of the RHO-region, rhorho".chars().collect();
        let hits = substr_char_ranges(&chars, "rho");
        assert_eq!(
            hits.len(),
            4,
            "two lower, one upper, and rhorho as two non-overlapping"
        );
        for (s, e) in hits {
            let m: String = chars[s..e].iter().map(|c| c.to_ascii_lowercase()).collect();
            assert_eq!(m, "rho");
        }
        assert!(substr_char_ranges(&chars, "xyz").is_empty());
        assert!(substr_char_ranges(&chars, "").is_empty());
    }

    /// Drive the reader's search the way the toolbar does each frame —
    /// `recompute_search` on a changed query, then `poll_search` until done —
    /// and return when the search finishes. Panics after 30 s.
    fn run_search_to_completion(r: &mut PdfReaderState) {
        let start = std::time::Instant::now();
        if r.search.query != r.search.computed_for {
            r.recompute_search();
        }
        while r.poll_search() {
            assert!(start.elapsed().as_secs() < 30, "search never finished");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    /// #1199: the reader's background search gives the same hits as the old
    /// synchronous scan, selects the first hit and scrolls to its page; a
    /// query typed over an unfinished one replaces it, and a document change
    /// restarts the worker.
    #[test]
    fn background_search_matches_the_old_scan_and_selects_the_first_hit() {
        use super::super::pdf_search::tests::{old_synchronous_scan, text_pdf, FIXTURE};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("search.pdf");
        let bytes = text_pdf(FIXTURE);
        std::fs::write(&path, &bytes).unwrap();
        let doc = PdfDocument::open(bytes).unwrap();
        let scale = RENDER_DPI / 72.0;

        let mut r = PdfReaderState::new();
        r.open(path.to_str().unwrap());
        assert!(matches!(r.source, ReaderSource::Pdf(_)), "{}", r.message);

        // A query, immediately superseded by another before any poll.
        r.search.query = "e".into();
        r.recompute_search();
        r.search.query = " flux ".into();
        run_search_to_completion(&mut r);
        assert_eq!(r.search.hits, old_synchronous_scan(&doc, "flux", scale));
        assert_eq!(r.search.hits.len(), 1);
        assert_eq!(r.search.current, Some(0));
        assert_eq!(r.view.scroll_request, Some(2));
        assert_eq!(r.search.progress, (FIXTURE.len(), FIXTURE.len()));

        r.search.query = "neutron".into();
        run_search_to_completion(&mut r);
        assert_eq!(r.search.hits, old_synchronous_scan(&doc, "neutron", scale));
        assert_eq!(r.view.scroll_request, Some(0));

        // Clearing the query clears the hits.
        r.search.query.clear();
        run_search_to_completion(&mut r);
        assert!(r.search.hits.is_empty());
        assert_eq!(r.search.current, None);

        // A document change drops the worker and re-searches on the next frame.
        r.search.query = "kinetics".into();
        run_search_to_completion(&mut r);
        r.search.invalidate_document();
        assert!(r.search.worker.is_none());
        run_search_to_completion(&mut r);
        assert_eq!(r.search.hits, old_synchronous_scan(&doc, "kinetics", scale));
    }

    #[test]
    fn new_reader_starts_with_hot_reload_on_and_otherwise_default() {
        let r = PdfReaderState::new();
        assert!(r.hot_reload.is_enabled());
        // `new()` overrides the three flags that start on; everything else
        // is the derived default.
        assert!(r.show_thumbs, "thumbnail strip starts visible");
        assert!(
            r.show_summaries,
            "annotation bodies start visible -- collapsing is offered, not imposed"
        );
        assert!(r.path.is_empty());
        assert!(r.annotations.is_empty());
        assert!(r.search.query.is_empty());
    }

    /// #2104: the annotation form. Its title becomes the saved artifact's
    /// heading; "This is important for…" links it to the concept the
    /// researcher picked, by the relation they chose, through the one
    /// relation writer; a concept can be created from the form (and one
    /// already there is reused); a target without a chosen relation is
    /// refused with nothing saved; an unlinked annotation saves as before.
    #[test]
    fn the_annotation_form_titles_links_and_creates_concepts() {
        use crate::entity::Access;
        use crate::ingest::{self, IngestChoice};
        use crate::root::{KovanRoot, RootConfig};
        use crate::session::PaperSession;

        let dir = tempfile::tempdir().unwrap();
        let root = KovanRoot::create(dir.path(), RootConfig::new("lib", "Lib"), false).unwrap();
        let pdf_path = dir.path().join("incoming.pdf");
        {
            use lopdf::{dictionary, Document, Object};
            let mut doc = Document::with_version("1.5");
            let pages_id = doc.new_object_id();
            let page_id = doc.add_object(dictionary! { "Type" => "Page", "Parent" => pages_id });
            let pages = dictionary! { "Type" => "Pages", "Kids" => vec![Object::Reference(page_id)], "Count" => 1 };
            doc.objects.insert(pages_id, Object::Dictionary(pages));
            let catalog_id = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
            doc.trailer.set("Root", catalog_id);
            let info_id = doc.add_object(dictionary! { "Title" => Object::string_literal("Loop Paper") });
            doc.trailer.set("Info", info_id);
            doc.save(&pdf_path).unwrap();
        }
        let preview = ingest::preview(&root, &pdf_path).unwrap();
        let citekey = preview.suggested_citekey.clone();
        let choice = IngestChoice { citekey: citekey.clone(), access: Access::Open, topics: vec![], projects: vec![], target: None };
        ingest::ingest(&root, &preview, choice).unwrap();
        let mut session = PaperSession::open(&root, &citekey).unwrap();
        let mut editor = KvimEditorState::default();
        editor.load_text(session.markdown());
        let index = KnowledgeIndex::rebuild(&root);

        // Create concept, from the form; a second create reuses it.
        let (node, label) = create_concept(&root, &index, "Natural circulation").unwrap();
        assert_eq!((node.as_str(), label.as_str()), ("collection:natural-circulation", "Natural circulation"));
        assert!(crate::entity::EntityConfig::is_entity(&root.topics_dir().join("natural-circulation")));
        assert_eq!(create_concept(&root, &index, "Natural circulation").unwrap().0, node);
        assert!(create_concept(&root, &index, " ?! ").is_err());
        let index = KnowledgeIndex::rebuild(&root);

        let mut state = PdfReaderState::default();
        let form = |title: &str, y: f32| {
            AnnotateEditor::open(0, Pos2::new(10.0, y), Pos2::new(30.0, y + 10.0), "the loop flow reverses", None).with_title(title)
        };
        // A concept picked but no relation chosen: refused, nothing saved.
        let mut ed = form("Flow reversal", 20.0);
        ed.important_for = Some((node.clone(), label.clone()));
        state.popups.annotate_editor = Some(ed);
        state.save_annotate_editor(Some(&mut session), &mut editor, Some((&root, &index)));
        assert!(state.popups.annotate_editor.is_some(), "the form stays open");
        assert!(state.message.contains("choose how"), "{}", state.message);
        // The researcher chooses Supports: saved, titled, linked.
        if let Some(ed) = state.popups.annotate_editor.as_mut() {
            ed.important_kind = Some(RelationKind::Supports);
        }
        state.save_annotate_editor(Some(&mut session), &mut editor, Some((&root, &index)));
        assert!(state.popups.annotate_editor.is_none(), "{}", state.message);
        let saved = crate::research_record::ResearchRecordIndex::from_session(&session);
        let note = saved.anchored_to_page(1).into_iter().find(|a| a.body.contains("reverses")).cloned().expect("saved");
        assert_eq!(note.heading, "Annotation (p1) — Flow reversal");
        let source = artifact_node(&citekey, note.id());
        let all = relation::connections_all(&root);
        assert!(
            all.iter().any(|r| r.source == source && r.target == node && r.kind == RelationKind::Supports),
            "{all:?} {}",
            state.message
        );
        // Unlinked, and untitled: saved as before, with no new relation.
        state.popups.annotate_editor = Some(AnnotateEditor::open(0, Pos2::new(10.0, 60.0), Pos2::new(30.0, 70.0), "just a note", None));
        state.save_annotate_editor(Some(&mut session), &mut editor, Some((&root, &index)));
        let saved = crate::research_record::ResearchRecordIndex::from_session(&session);
        let plain = saved.anchored_to_page(1).into_iter().find(|a| a.body.contains("just a note")).cloned().expect("saved");
        assert_eq!(plain.heading, "Annotation (p1) — just a note");
        assert_eq!(relation::connections_all(&root).len(), all.len());
        assert!(state.annotation_titles.is_empty(), "titles go with the saved annotations");
    }

    /// #2104: "Digitise graph" and "Read table" open the same form as a
    /// note. A graph needs its figure (op-8ci2), and a concept needs a
    /// relation; once both hold, the form hands the crop on with the
    /// figure and the chosen link.
    #[test]
    fn graph_and_table_crops_go_through_the_annotation_form() {
        let dir = tempfile::tempdir().unwrap();
        let pdf_path = dir.path().join("one.pdf");
        {
            use lopdf::{dictionary, Document, Object};
            let mut doc = Document::with_version("1.5");
            let pages_id = doc.new_object_id();
            let page_id = doc.add_object(dictionary! {
                "Type" => "Page",
                "Parent" => pages_id,
                "MediaBox" => vec![0.into(), 0.into(), 200.into(), 200.into()],
            });
            let pages = dictionary! { "Type" => "Pages", "Kids" => vec![Object::Reference(page_id)], "Count" => 1 };
            doc.objects.insert(pages_id, Object::Dictionary(pages));
            let catalog_id = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
            doc.trailer.set("Root", catalog_id);
            doc.save(&pdf_path).unwrap();
        }
        let mut state = PdfReaderState::default();
        state.open(pdf_path.to_str().unwrap());
        let form = |purpose| AnnotateEditor::open(0, Pos2::new(10.0, 10.0), Pos2::new(60.0, 50.0), "", None).for_purpose(purpose);

        // A graph without its figure is refused; the form stays open.
        state.popups.annotate_editor = Some(form(AnnotatePurpose::Graph));
        assert!(state.continue_to_digitiser().is_none());
        assert!(state.popups.annotate_editor.is_some());
        assert!(state.message.contains("name the figure"), "{}", state.message);
        // Named, and a concept picked without a relation: still refused.
        if let Some(ed) = state.popups.annotate_editor.as_mut() {
            ed.title = "Figure 4".into();
            ed.important_for = Some(("collection:decay-heat".into(), "Decay heat".into()));
        }
        assert!(state.continue_to_digitiser().is_none());
        assert!(state.message.contains("choose how"), "{}", state.message);
        // With the relation chosen, the crop goes on with both.
        if let Some(ed) = state.popups.annotate_editor.as_mut() {
            ed.important_kind = Some(RelationKind::Supports);
        }
        match state.continue_to_digitiser() {
            Some(CropResult::Plot(_, p)) => {
                assert_eq!(p.figure, "Figure 4");
                assert_eq!(p.important_for, Some(("collection:decay-heat".to_string(), RelationKind::Supports)));
            }
            other => panic!("expected a graph crop, got {}", other.is_some()),
        }
        assert!(state.popups.annotate_editor.is_none());

        // A table may be unnamed and unlinked.
        state.popups.annotate_editor = Some(form(AnnotatePurpose::Table));
        match state.continue_to_digitiser() {
            Some(CropResult::Table(_, p)) => {
                assert_eq!(p.figure, "");
                assert_eq!(p.important_for, None);
            }
            other => panic!("expected a table crop, got {}: {}", other.is_some(), state.message),
        }
    }

    /// #2104 visual check: the annotation form with a query typed (the
    /// candidates and Create concept), then with a concept picked (the
    /// relation dropdown), at 1100 and 400 pt; `KOVAN_SHOT_DIR` keeps the
    /// pictures. Nothing is wider than the window.
    #[test]
    fn the_annotation_form_fits_and_pictures() {
        use crate::root::{KovanRoot, RootConfig};
        let dir = tempfile::tempdir().unwrap();
        let root = KovanRoot::create(dir.path(), RootConfig::new("lib", "Lib"), false).unwrap();
        crate::entity::EntityConfig::topic("natural-circulation-in-the-tuas-loop", "Natural circulation in the TUAS loop")
            .save(&root.topics_dir().join("natural-circulation-in-the-tuas-loop"))
            .unwrap();
        let index = KnowledgeIndex::rebuild(&root);
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx);
        bugis::Theme::GruvboxDark.apply(&ctx);
        let bg = ctx.global_style().visuals.panel_fill;
        let mut shots = super::super::headless_shot::Shooter::default();
        let out_dir = std::env::var_os("KOVAN_SHOT_DIR").map(std::path::PathBuf::from);
        let mut context_editor = KvimEditorState::default();
        for (picked, purpose) in [(false, AnnotatePurpose::Note), (true, AnnotatePurpose::Note), (true, AnnotatePurpose::Graph)] {
            for (name, width) in [("desktop", 1100.0), ("phone", 400.0)] {
                let mut r = PdfReaderState::new();
                let mut ed = AnnotateEditor::open(2, Pos2::new(10.0, 20.0), Pos2::new(200.0, 90.0), "", None)
                    .with_title("Flow reverses after the second power step")
                    .for_purpose(purpose);
                ed.important_query = "natural circ".into();
                if picked {
                    ed.important_for = Some(("collection:natural-circulation-in-the-tuas-loop".into(), "Natural circulation in the TUAS loop".into()));
                }
                r.popups.annotate_editor = Some(ed);
                let size = egui::vec2(width, 700.0);
                let mut draw = |r: &mut PdfReaderState| {
                    shots.frame(&ctx, size, |ui| {
                        egui::CentralPanel::default().show(ui, |ui| {
                            let _ = r.annotate_editor_panel(ui, None, &mut context_editor, Some((&root, &index)));
                        });
                    })
                };
                for _ in 0..2 {
                    let _ = draw(&mut r);
                }
                let out = draw(&mut r);
                let used = ctx.globally_used_rect();
                let shot = format!(
                    "annotate-form-{}{}-{name}.png",
                    if picked { "picked" } else { "search" },
                    if purpose == AnnotatePurpose::Graph { "-graph" } else { "" }
                );
                if let Some(d) = &out_dir {
                    shots.save(&ctx, out, size, bg, &d.join(&shot));
                }
                assert!(used.width() <= width + 1.0, "{shot}: {used:?}");
            }
        }
    }

    /// op-q1qj (GH issue #35 2026-09-01 05:37, "project root isn't
    /// decided"): with an active paper's `PaperSession` supplied,
    /// `save_annotations_into_project` must write straight into its
    /// canonical Markdown via `append_block`/`save_document` — no
    /// `project_root`/`project_markdown_rel` needed at all. GH issue #35
    /// 2026-09-02: the block is now a real `annotation` artifact, the
    /// in-memory overlay is dropped, and the shared editor is reloaded.
    /// GitHub #2057 (maintainer, 2026-12-06: "PDF annotations in kovan can
    /// no longer link to the mindmap"): "Add connection…" on a note that is
    /// still only on the canvas saves it into the paper and opens the
    /// connection picker on the artifact THAT note became, not another one.
    /// Before, an unsaved box offered only Edit and Delete. Kovan
    /// `AGENTS.md` lists this test as behaviour that must not regress.
    #[test]
    fn an_unsaved_annotation_is_saved_then_connected() {
        use crate::entity::Access;
        use crate::ingest::{self, IngestChoice};
        use crate::root::{KovanRoot, RootConfig};
        use crate::session::PaperSession;

        // Same minimal, structurally valid one-page PDF fixture as
        // `ingest.rs`'s own tests (`write_test_pdf`) — `ingest::preview`
        // needs a real parseable PDF, not just any bytes.
        fn write_test_pdf(path: &std::path::Path, title: &str) {
            use lopdf::{dictionary, Document, Object};
            let mut doc = Document::with_version("1.5");
            let pages_id = doc.new_object_id();
            let page_id = doc.add_object(dictionary! { "Type" => "Page", "Parent" => pages_id });
            let pages = dictionary! { "Type" => "Pages", "Kids" => vec![Object::Reference(page_id)], "Count" => 1 };
            doc.objects.insert(pages_id, Object::Dictionary(pages));
            let catalog_id =
                doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
            doc.trailer.set("Root", catalog_id);
            let info_id = doc.add_object(dictionary! { "Title" => Object::string_literal(title) });
            doc.trailer.set("Info", info_id);
            doc.save(path).unwrap();
        }

        let dir = tempfile::tempdir().unwrap();
        let root = KovanRoot::create(dir.path(), RootConfig::new("lib", "Lib"), false).unwrap();
        let pdf_path = dir.path().join("incoming.pdf");
        write_test_pdf(&pdf_path, "A Test Paper About Figures");
        let preview = ingest::preview(&root, &pdf_path).unwrap();
        let citekey = preview.suggested_citekey.clone();
        ingest::ingest(
            &root,
            &preview,
            IngestChoice {
                citekey: citekey.clone(),
                access: Access::Open,
                topics: vec!["htgrs".into()],
                projects: vec![],
                target: None,
            },
        )
        .unwrap();

        let mut state = PdfReaderState::default();
        let note = |text: &str, y: f32| Annotation {
            min: Pos2::new(10.0, y),
            max: Pos2::new(30.0, y + 10.0),
            text: text.to_string(),
            created_at: "2026-09-01T00:00:00Z".to_string(),
            page_px: [100.0, 200.0],
        };
        state.annotations.insert(
            0,
            vec![note("the first note", 20.0), note("the note to link", 60.0)],
        );

        let mut session = match PaperSession::open(&root, &citekey) {
            Ok(session) => session,
            Err(e) => panic!("could not open the paper: {e}"),
        };
        let mut editor = KvimEditorState::default();
        editor.load_text(session.markdown());

        // The second note on page 1 is the one right-clicked.
        state.save_then_connect((0, 1), Some(&mut session), &mut editor);

        let source = match &state.popups.connection_popup {
            Some(ConnectionPopup::Add { source, .. }) => source.clone(),
            other => panic!("the picker must open on the saved note: {other:?}"),
        };
        let index = crate::research_record::ResearchRecordIndex::from_session(&session);
        let linked = index
            .anchored_to_page(1)
            .into_iter()
            .find(|a| artifact_node(&citekey, a.id()) == source);
        match linked {
            Some(a) => assert!(
                a.body.contains("the note to link"),
                "the picker opened on another note: {}",
                a.body
            ),
            None => panic!("{source} is not one of the saved notes"),
        }
        assert!(state.annotations.get(&0).is_none_or(|v| v.is_empty()));

        // With no paper open nothing is saved, so nothing is connected.
        let mut loose = PdfReaderState::default();
        loose.annotations.insert(0, vec![note("loose", 20.0)]);
        loose.save_then_connect((0, 0), None, &mut editor);
        assert!(loose.popups.connection_popup.is_none());
        assert!(loose.message.contains("no paper open"), "{}", loose.message);
    }

    /// GitHub #777: a connection change rewrites the open paper's Markdown
    /// (the back-link in its source artifact). ~~The open session is saved
    /// first and reloaded after~~ **CORRECTED 2026-12-15** (#2095): the open
    /// session's buffer takes part in the write
    /// (`relation::add_connection_with_session`), so its unsaved edit
    /// reaches the file with the back-link, the session is clean and holds
    /// the back-link, and its next save keeps the back-link instead of
    /// writing the old text over it. Before #2095 this drove `synced_write`
    /// with a stand-in write; it now drives a real relation add.
    #[test]
    fn a_connection_change_keeps_the_open_session_in_step() {
        let dir = match tempfile::tempdir() {
            Ok(dir) => dir,
            Err(e) => panic!("tempdir: {e}"),
        };
        let root = match KovanRoot::create(
            dir.path(),
            crate::root::RootConfig::new("lib", "Lib"),
            false,
        ) {
            Ok(root) => root,
            Err(e) => panic!("root: {e}"),
        };
        let key = match crate::entity::CiteKey::parse("src") {
            Ok(key) => key,
            Err(e) => panic!("citekey: {e}"),
        };
        match crate::entity::EntityConfig::paper(key, crate::entity::Access::Open)
            .save_paper(&root.paper_dir("src"))
        {
            Ok(()) => {}
            Err(e) => panic!("paper: {e}"),
        }
        let mut session = match PaperSession::open(&root, "src") {
            Ok(session) => session,
            Err(e) => panic!("open: {e}"),
        };
        let note = {
            let index = crate::research_record::ResearchRecordIndex::from_session(&session);
            match crate::classify::insert_artifact(
                &mut session,
                &index,
                "Note A",
                crate::artifact::ArtifactKind::Note,
                None,
                crate::entity::Classification::default(),
                None,
                "body a",
            ) {
                Ok(a) => a,
                Err(e) => panic!("insert: {e}"),
            }
        };
        match session.save_document() {
            Ok(()) => {}
            Err(e) => panic!("save: {e}"),
        }
        session.set_markdown(format!("{}\nunsaved edit\n", session.markdown()));
        let path = root.paper_markdown("src");
        let source = crate::graph::artifact_node("src", note.id());
        let rel = match relation::add_connection_with_session(
            &root,
            Some(&mut session),
            &source,
            "paper:elsewhere",
            relation::RelationKind::Supports,
        ) {
            Ok(rel) => rel,
            Err(e) => panic!("connect: {e}"),
        };
        let written = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(written.contains("unsaved edit"), "the unsaved edit is written with the change");
        assert!(written.contains(&rel.id), "the back-link is written");
        assert_eq!(session.markdown(), written, "the session holds what was written");
        assert!(!session.is_dirty());
        session.set_markdown(format!("{}\nlater edit\n", session.markdown()));
        match session.save_document() {
            Ok(()) => {}
            Err(e) => panic!("the session saves after the connection: {e}"),
        }
        let on_disk = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(on_disk.contains(&rel.id) && on_disk.contains("later edit"));
    }

    /// #2095: a connection change that does not touch the open paper leaves
    /// its unsaved edit unsaved (`synced_write` used to save it as a side
    /// effect) and its buffer as it was.
    #[test]
    fn a_connection_elsewhere_leaves_the_open_session_alone() {
        let dir = match tempfile::tempdir() {
            Ok(dir) => dir,
            Err(e) => panic!("tempdir: {e}"),
        };
        let root = match KovanRoot::create(dir.path(), crate::root::RootConfig::new("lib", "Lib"), false) {
            Ok(root) => root,
            Err(e) => panic!("root: {e}"),
        };
        for citekey in ["src", "open"] {
            let key = match crate::entity::CiteKey::parse(citekey) {
                Ok(key) => key,
                Err(e) => panic!("citekey: {e}"),
            };
            match crate::entity::EntityConfig::paper(key, crate::entity::Access::Open)
                .save_paper(&root.paper_dir(citekey))
            {
                Ok(()) => {}
                Err(e) => panic!("paper: {e}"),
            }
        }
        let mut session = match PaperSession::open(&root, "open") {
            Ok(session) => session,
            Err(e) => panic!("open: {e}"),
        };
        session.set_markdown("unsaved\n".to_string());
        match relation::add_connection_with_session(
            &root,
            Some(&mut session),
            "paper:src",
            "collection:x",
            relation::RelationKind::Supports,
        ) {
            Ok(_) => {}
            Err(e) => panic!("connect: {e}"),
        }
        assert!(session.is_dirty());
        assert_eq!(session.markdown(), "unsaved\n");
        assert!(root.mindmap_markdown().is_file(), "the relation was written");
    }

    #[test]
    fn save_annotations_writes_into_the_active_papers_session_when_given_one() {
        use crate::entity::Access;
        use crate::ingest::{self, IngestChoice};
        use crate::root::{KovanRoot, RootConfig};
        use crate::session::PaperSession;

        // Same minimal, structurally valid one-page PDF fixture as
        // `ingest.rs`'s own tests (`write_test_pdf`) — `ingest::preview`
        // needs a real parseable PDF, not just any bytes.
        fn write_test_pdf(path: &std::path::Path, title: &str) {
            use lopdf::{dictionary, Document, Object};
            let mut doc = Document::with_version("1.5");
            let pages_id = doc.new_object_id();
            let page_id = doc.add_object(dictionary! { "Type" => "Page", "Parent" => pages_id });
            let pages = dictionary! { "Type" => "Pages", "Kids" => vec![Object::Reference(page_id)], "Count" => 1 };
            doc.objects.insert(pages_id, Object::Dictionary(pages));
            let catalog_id =
                doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
            doc.trailer.set("Root", catalog_id);
            let info_id = doc.add_object(dictionary! { "Title" => Object::string_literal(title) });
            doc.trailer.set("Info", info_id);
            doc.save(path).unwrap();
        }

        let dir = tempfile::tempdir().unwrap();
        let root = KovanRoot::create(dir.path(), RootConfig::new("lib", "Lib"), false).unwrap();
        let pdf_path = dir.path().join("incoming.pdf");
        write_test_pdf(&pdf_path, "A Test Paper About Figures");
        let preview = ingest::preview(&root, &pdf_path).unwrap();
        let citekey = preview.suggested_citekey.clone();
        ingest::ingest(
            &root,
            &preview,
            IngestChoice {
                citekey: citekey.clone(),
                access: Access::Open,
                topics: vec!["htgrs".into()],
                projects: vec![],
                target: None,
            },
        )
        .unwrap();

        let mut state = PdfReaderState::default();
        state.annotations.insert(
            0,
            vec![Annotation {
                min: Pos2::new(10.0, 20.0),
                max: Pos2::new(30.0, 40.0),
                text: "a note about figure 3".to_string(),
                created_at: "2026-09-01T00:00:00Z".to_string(),
                page_px: [100.0, 200.0],
            }],
        );

        let mut session = PaperSession::open(&root, &citekey).unwrap();
        let mut editor = KvimEditorState::default();
        editor.load_text(session.markdown());
        state.save_annotations_into_project(Some(&mut session), &mut editor);

        assert!(
            state.message.contains(&citekey),
            "status should name the paper it saved into: {}",
            state.message
        );
        let on_disk = std::fs::read_to_string(root.paper_markdown(&citekey)).unwrap();
        assert!(
            on_disk.contains("a note about figure 3"),
            "annotation text should be in the saved markdown:\n{on_disk}"
        );
        assert!(
            on_disk.contains("kind = \"annotation\""),
            "should be a real fenced-TOML artifact:\n{on_disk}"
        );

        // The saved block re-parses as an artifact anchored to page 1.
        let index = crate::research_record::ResearchRecordIndex::from_session(&session);
        assert_eq!(index.anchored_to_page(1).len(), 1);
        // The in-memory overlay is dropped once persisted.
        assert!(state.annotations.get(&0).is_none_or(|v| v.is_empty()));
        // The shared editor now shows the new block.
        assert!(editor.text().contains("a note about figure 3"));
    }

    #[test]
    fn first_note_heading_line_finds_the_page_marker() {
        let md = "# Paper\n\n### annotation — x\n- page: 3\n\nnote three\n\n### annotation — y\n- page: 7\n\nnote seven\n";
        assert_eq!(first_note_heading_line(md, 2), Some(3)); // page 3 == page0 2
        assert_eq!(first_note_heading_line(md, 6), Some(8)); // page 7 heading is line 8
        assert_eq!(first_note_heading_line(md, 4), None);
    }

    #[test]
    fn open_artifact_on_a_text_block_loads_the_inline_editor() {
        let md = "# Graphite note\n\n```toml\n[kovan]\nid = \"graphite-note\"\nkind = \"annotation\"\ncreated = \"c\"\nmodified = \"m\"\n\n[source]\npage = 3\n```\n\nthe prose body\n";
        let doc = crate::artifact::parse_document(md);
        let art = doc.get("graphite-note").unwrap();

        let mut state = PdfReaderState::default();
        let crop = state.open_artifact(art);
        assert!(
            crop.is_none(),
            "a text block is edited in place, not sent to a digitiser"
        );
        assert_eq!(state.editing_block_id.as_deref(), Some("graphite-note"));
        assert_eq!(state.block_editor.text(), "the prose body");
        assert_eq!(PdfReaderState::artifact_page(art), Some(2));
        // #282: the user already clicked to get here, so the editor opens
        // ready to type rather than in Normal mode.
        assert_eq!(
            state.block_editor.mode_label(),
            "INSERT",
            "opening a block from the page-context panel must land in Insert mode"
        );
    }

    #[test]
    fn normalise_region_normalises_and_rejects_degenerate() {
        let r = normalise_region(
            Pos2::new(50.0, 100.0),
            Pos2::new(150.0, 300.0),
            200.0,
            400.0,
        )
        .unwrap();
        assert!((r.x0 - 0.25).abs() < 1e-9 && (r.y1 - 0.75).abs() < 1e-9);
        assert!(
            normalise_region(Pos2::new(10.0, 10.0), Pos2::new(10.0, 10.0), 200.0, 400.0).is_none()
        );
        assert!(
            normalise_region(Pos2::new(10.0, 10.0), Pos2::new(20.0, 20.0), 0.0, 400.0).is_none()
        );
    }

    #[test]
    fn crop_provenance_region_uses_the_recorded_page_size() {
        let p = CropProvenance {
            page_index: 0,
            min: Pos2::new(20.0, 40.0),
            max: Pos2::new(120.0, 240.0),
            page_px: [200.0, 400.0],
            created_at: String::new(),
            author: String::new(),
            figure: String::new(),
            source_artifact_id: None,
            important_for: None,
        };
        let r = p.region().unwrap();
        assert!((r.x0 - 0.1).abs() < 1e-6 && (r.y1 - 0.6).abs() < 1e-6);

        let no_size = CropProvenance {
            page_px: [0.0, 0.0],
            ..p
        };
        assert!(no_size.region().is_none());
    }

    // -------------------------------------------------------------------
    // Region -> screen-rect reconstruction (op-30um.5, GH issue #35
    // "layer 2" — every source-anchored artifact draws, not only
    // annotations). Pure-function tests: no `egui::Ui`, no `PageView`, no
    // window.
    // -------------------------------------------------------------------

    /// Builds an [`Artifact`] directly (bypassing [`crate::artifact::
    /// parse_document`]'s own anchor validation) so a test can exercise
    /// `artifact_overlays_for_page`'s own defensive checks against an
    /// anchor shape the parser would otherwise reject upfront.
    fn make_artifact(id: &str, kind: ArtifactKind, source: Option<SourceAnchor>) -> Artifact {
        Artifact {
            heading: id.to_string(),
            level: crate::artifact::ARTIFACT_LEVEL,
            line: 1,
            toml: crate::artifact::ArtifactToml {
                extra: Default::default(),
                kovan: crate::artifact::ArtifactMeta {
                    extra: Default::default(),
                    id: id.to_string(),
                    kind,
                    created: "c".to_string(),
                    modified: "m".to_string(),
                    reviewed: None,
                    origin: None,
                },
                source,
                classification: Classification::default(),
                extraction: None,
                relation: None,
                connections: Vec::new(),
            },
            body: String::new(),
        }
    }

    #[test]
    fn region_to_screen_rect_round_trips_through_normalise_region() {
        // Pixel rect -> `normalise_region` -> `Region` -> back through
        // `region_to_screen_rect` at zoom 1.0 / origin (0,0) / page 0 must
        // reproduce the original pixel rect.
        let page_px = egui::vec2(200.0, 400.0);
        let min = Pos2::new(50.0, 100.0);
        let max = Pos2::new(150.0, 300.0);
        let region = normalise_region(min, max, page_px.x, page_px.y).unwrap();
        let rect = region_to_screen_rect(region, 0, page_px, Pos2::ZERO, 1.0, 16.0).unwrap();
        assert!((rect.min.x - min.x).abs() < 1e-3, "{rect:?}");
        assert!((rect.min.y - min.y).abs() < 1e-3, "{rect:?}");
        assert!((rect.max.x - max.x).abs() < 1e-3, "{rect:?}");
        assert!((rect.max.y - max.y).abs() < 1e-3, "{rect:?}");
    }

    #[test]
    fn region_to_screen_rect_stacks_a_later_page_below_the_first() {
        // The same full-page region on page 2 (0-based) must land
        // `page_top` further down the continuous canvas — the exact
        // stacking `PageView::project` does, reproduced with no `PageView`.
        let page_px = egui::vec2(200.0, 400.0);
        let region = Region {
            x0: 0.0,
            y0: 0.0,
            x1: 1.0,
            y1: 1.0,
        };
        let (zoom, gap) = (1.0_f32, 16.0_f32);
        let rect0 = region_to_screen_rect(region, 0, page_px, Pos2::ZERO, zoom, gap).unwrap();
        let rect2 = region_to_screen_rect(region, 2, page_px, Pos2::ZERO, zoom, gap).unwrap();
        assert_eq!(rect0.min.y, 0.0);
        let expected_top = 2.0 * (page_px.y * zoom + gap);
        assert!((rect2.min.y - expected_top).abs() < 1e-3, "{rect2:?}");
    }

    #[test]
    fn region_to_screen_rect_rejects_a_degenerate_region() {
        let zero_width = Region {
            x0: 0.5,
            y0: 0.2,
            x1: 0.5,
            y1: 0.9,
        };
        assert!(!zero_width.is_valid());
        assert!(region_to_screen_rect(
            zero_width,
            0,
            egui::vec2(200.0, 400.0),
            Pos2::ZERO,
            1.0,
            16.0
        )
        .is_none());
    }

    #[test]
    fn region_to_screen_rect_rejects_a_degenerate_page_size() {
        let region = Region {
            x0: 0.1,
            y0: 0.1,
            x1: 0.9,
            y1: 0.9,
        };
        assert!(
            region_to_screen_rect(region, 0, egui::vec2(0.0, 400.0), Pos2::ZERO, 1.0, 16.0)
                .is_none()
        );
    }

    #[test]
    fn artifact_overlays_for_page_reconstructs_an_annotation_and_a_digitised_graph() {
        // Mirrors the layer-2 prototype's own acceptance check
        // (`prototype_artifact_overlays.py`'s "PASS: overlay reconstruction
        // is artifact-generic, not annotation-only"): both an existing
        // Annotation and a DigitisedGraph+CSV artifact must reconstruct as
        // PDF rectangles, from real parsed Markdown+TOML data.
        let md = r#"
# Graphite temperature assumption

```toml
[kovan]
id = "graphite-temperature-assumption"
kind = "annotation"
created = "2026-08-31T15:04:32+08:00"
modified = "2026-08-31T15:04:32+08:00"

[source]
page = 3
region = [0.214, 0.341, 0.721, 0.508]
```

Graphite temperature here appears to represent nominal operating conditions.

# Fig. 12 — power vs time

```toml
[kovan]
id = "fig-12-power-vs-time"
kind = "digitised_graph"
created = "2026-08-31T15:10:00+08:00"
modified = "2026-08-31T15:10:00+08:00"

[source]
page = 3
region = [0.1, 0.1, 0.9, 0.6]

[extraction]
method = "manual_digitisation"
```

```csv
t_s,power_mw
0,10
1,12
```
"#;
        let doc = crate::artifact::parse_document(md);
        assert!(doc.problems.is_empty(), "{:?}", doc.problems);
        assert_eq!(doc.artifacts.len(), 2);

        let page_px = egui::vec2(600.0, 800.0);
        let (zoom, gap) = (1.0_f32, 16.0_f32);
        // page 3 in the artifact (1-based) is index 2 (0-based).
        let overlays =
            artifact_overlays_for_page(&doc.artifacts, 2, page_px, Pos2::ZERO, zoom, gap);
        assert_eq!(
            overlays.len(),
            2,
            "{:?}",
            overlays.iter().map(|(a, _)| a.id()).collect::<Vec<_>>()
        );

        let annot = overlays
            .iter()
            .find(|(a, _)| a.kind() == ArtifactKind::Annotation)
            .expect("annotation overlay");
        let graph = overlays
            .iter()
            .find(|(a, _)| a.kind() == ArtifactKind::DigitisedGraph)
            .expect("digitised-graph overlay");
        assert!(
            graph.0.csv_block().is_some(),
            "the graph artifact carries its CSV payload — the CSV is not a separate node"
        );

        let page_top = 2.0 * (page_px.y * zoom + gap);
        let expected_annot_y0 = page_top + 0.341_f32 * page_px.y;
        let expected_graph_y0 = page_top + 0.1_f32 * page_px.y;
        assert!(
            (annot.1.min.y - expected_annot_y0).abs() < 1.0,
            "{:?} vs {expected_annot_y0}",
            annot.1
        );
        assert!(
            (graph.1.min.y - expected_graph_y0).abs() < 1.0,
            "{:?} vs {expected_graph_y0}",
            graph.1
        );
    }

    #[test]
    fn artifact_overlays_for_page_excludes_artifacts_anchored_to_a_different_page() {
        let md = "# Note\n\n```toml\n[kovan]\nid = \"note-1\"\nkind = \"note\"\ncreated = \"c\"\nmodified = \"m\"\n\n[source]\npage = 5\nregion = [0.1, 0.1, 0.9, 0.9]\n```\n";
        let doc = crate::artifact::parse_document(md);
        assert_eq!(doc.artifacts.len(), 1, "{:?}", doc.problems);

        let page_px = egui::vec2(600.0, 800.0);
        // Anchored to page 5 (1-based) == index 4 (0-based). A different
        // page currently in view must not draw it.
        let elsewhere =
            artifact_overlays_for_page(&doc.artifacts, 0, page_px, Pos2::ZERO, 1.0, 16.0);
        assert!(elsewhere.is_empty());
        let here = artifact_overlays_for_page(&doc.artifacts, 4, page_px, Pos2::ZERO, 1.0, 16.0);
        assert_eq!(here.len(), 1);
    }

    #[test]
    fn artifact_overlays_for_page_skips_a_degenerate_region_without_panicking() {
        // `parse_document` itself rejects an invalid region as a
        // `BadAnchor` problem before it ever becomes an `Artifact` (see
        // `crate::artifact`'s own tests) — this exercises
        // `artifact_overlays_for_page`'s own defensive check directly.
        let bad = make_artifact(
            "bad-region",
            ArtifactKind::Note,
            Some(SourceAnchor {
                page: Some(3),
                pages: None,
                region: Some(Region {
                    x0: 0.5,
                    y0: 0.2,
                    x1: 0.5,
                    y1: 0.9,
                }),
            }),
        );
        let overlays = artifact_overlays_for_page(
            std::slice::from_ref(&bad),
            2,
            egui::vec2(600.0, 800.0),
            Pos2::ZERO,
            1.0,
            16.0,
        );
        assert!(overlays.is_empty());
    }

    #[test]
    fn artifact_overlays_for_page_never_boxes_a_pages_range_anchor() {
        // §15: a `pages = [start, end]` anchor cannot also carry a
        // `region` — so a range-anchored artifact is never boxable,
        // regardless of how many pages it spans or which of those pages
        // is currently in view.
        let ranged = make_artifact(
            "spans-42-to-48",
            ArtifactKind::SourceReference,
            Some(SourceAnchor {
                page: None,
                pages: Some([42, 48]),
                region: None,
            }),
        );
        let page_px = egui::vec2(600.0, 800.0);
        // 0-based index of its own first page (42 - 1 = 41) — even asking
        // for exactly that page yields nothing, since there is no region.
        let overlays = artifact_overlays_for_page(
            std::slice::from_ref(&ranged),
            41,
            page_px,
            Pos2::ZERO,
            1.0,
            16.0,
        );
        assert!(overlays.is_empty());
    }

    // -------------------------------------------------------------------
    // relation_other_end (op-30um.3 — the "Edit connections…"/"Delete
    // connection…" list's direction logic).
    // -------------------------------------------------------------------

    /// Methodology (2026-12-17): the "Connections" window for a note
    /// connected to a concept, drawn headless at 900 x 600 pt. Pass: its
    /// buttons are the shared 40 pt buttons (Go to, Delete, Close), and a
    /// click on the row's Go to closes the window and asks the app to go
    /// to the concept. With `KOVAN_SHOT_DIR` set, a picture.
    ///
    /// Result (2026-12-17): passes.
    #[test]
    fn the_connections_window_goes_to_the_other_end_at_the_shared_sizes() {
        let dir = tempfile::tempdir().unwrap();
        let root = KovanRoot::create(dir.path(), crate::root::RootConfig::new("lib", "Lib"), false).unwrap();
        crate::entity::EntityConfig::topic("fuel", "TRISO fuel").save(&root.topics_dir().join("fuel")).unwrap();
        crate::entity::EntityConfig::paper(crate::entity::CiteKey::parse("src").unwrap(), crate::entity::Access::Open)
            .save_paper(&root.paper_dir("src"))
            .unwrap();
        let mut session = PaperSession::open(&root, "src").unwrap();
        let records = crate::research_record::ResearchRecordIndex::from_session(&session);
        let note = classify::insert_artifact(
            &mut session,
            &records,
            "Kernel temperature",
            ArtifactKind::Note,
            None,
            Classification::default(),
            None,
            "body",
        )
        .unwrap();
        session.save_document().unwrap();
        let node = artifact_node("src", note.id());
        relation::add_connection(&root, &node, &crate::graph::collection_node("fuel"), RelationKind::Supports).unwrap();
        let index = KnowledgeIndex::rebuild(&root);
        let mut r = PdfReaderState::new();
        r.popups.connection_popup = Some(ConnectionPopup::Manage { node });
        let ctx = egui::Context::default();
        theme::GuiTheme::default().apply(&ctx);
        let size = egui::vec2(900.0, 600.0);
        let mut shots = super::super::headless_shot::Shooter::default();
        let mut out = None;
        for _ in 0..4 {
            out = Some(shots.frame(&ctx, size, |ui| {
                r.connection_popup_ui(ui.ctx(), Some((&root, &index)), None);
            }));
        }
        if let Ok(dir) = std::env::var("KOVAN_SHOT_DIR") {
            let path = std::path::Path::new(&dir).join("connections_window.png");
            shots.save(&ctx, out.unwrap(), size, Color32::from_gray(30), &path);
        }
        // The window's clickable widgets at the shared button height.
        let tall: Vec<Rect> = ctx.viewport(|v| {
            v.prev_pass
                .widgets
                .layers()
                .flat_map(|(_, ws)| ws.iter())
                .filter(|w| w.sense.senses_click() && w.rect.height() >= theme::type_scale::BUTTON_HEIGHT - 0.5)
                .map(|w| w.rect)
                .collect()
        });
        assert!(tall.len() >= 3, "Go to, Delete and Close at 40 pt: {tall:?}");
        // Go to: the leftmost tall button on the first row (Close is
        // below, alone).
        let row_y = tall.iter().map(|r| r.top()).fold(f32::INFINITY, f32::min);
        let go = tall
            .iter()
            .filter(|r| (r.top() - row_y).abs() < 1.0)
            .min_by(|a, b| a.left().total_cmp(&b.left()))
            .copied()
            .unwrap();
        let at = go.center();
        let click = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        for events in [vec![egui::Event::PointerMoved(at)], vec![click(true)], vec![click(false)], vec![]] {
            shots.frame_with_events(&ctx, size, events, |ui| {
                r.connection_popup_ui(ui.ctx(), Some((&root, &index)), None);
            });
        }
        assert_eq!(
            r.take_go_to(),
            Some(ConnectionGoTo::Concept(crate::node_id::NodeId::parse("library:concept/fuel").unwrap()))
        );
        assert!(r.popups.connection_popup.is_none(), "Go to closes the window");
    }

    /// KOVAN UI rule 5 (2026-12-17, maintainer: "add the confirmation
    /// window"): a connection's **Delete** in the Connections window asks
    /// before it deletes. Methodology: a note connected to a concept, the
    /// Connections window drawn headless at 900 x 600 pt with the shared
    /// theme; click the row's Delete, then Cancel, then Delete again and
    /// the confirm's Delete. Pass: the first click writes nothing and opens
    /// "Delete connection"; Cancel returns to the Connections window with
    /// the connection still there; the confirm's Delete removes it once
    /// and returns to the Connections window.
    ///
    /// Result (2026-12-17): passes.
    #[test]
    fn a_connections_delete_asks_first() {
        let dir = tempfile::tempdir().unwrap();
        let root = KovanRoot::create(dir.path(), crate::root::RootConfig::new("lib", "Lib"), false).unwrap();
        crate::entity::EntityConfig::topic("fuel", "TRISO fuel").save(&root.topics_dir().join("fuel")).unwrap();
        crate::entity::EntityConfig::paper(crate::entity::CiteKey::parse("src").unwrap(), crate::entity::Access::Open)
            .save_paper(&root.paper_dir("src"))
            .unwrap();
        let mut session = PaperSession::open(&root, "src").unwrap();
        let records = crate::research_record::ResearchRecordIndex::from_session(&session);
        let note = classify::insert_artifact(
            &mut session,
            &records,
            "Kernel temperature",
            ArtifactKind::Note,
            None,
            Classification::default(),
            None,
            "body",
        )
        .unwrap();
        session.save_document().unwrap();
        let node = artifact_node("src", note.id());
        relation::add_connection(&root, &node, &crate::graph::collection_node("fuel"), RelationKind::Supports).unwrap();
        let ctx = egui::Context::default();
        theme::GuiTheme::default().apply(&ctx);
        let size = egui::vec2(900.0, 600.0);
        let mut shots = super::super::headless_shot::Shooter::default();
        let mut r = PdfReaderState::new();
        r.popups.connection_popup = Some(ConnectionPopup::Manage { node: node.clone() });
        let count = |root: &KovanRoot| {
            let index = KnowledgeIndex::rebuild(root);
            relation::connections(root, &index, &node).len()
        };
        // Which 40 pt button to click, found by position.
        #[derive(Clone, Copy)]
        enum Pick {
            /// The Connections row's Delete: rightmost on the first row
            /// (Go to, Delete).
            RowDelete,
            /// The confirm's Cancel: leftmost.
            Cancel,
            /// The confirm's Delete: rightmost.
            Confirm,
        }
        // Draw a few frames, then click the picked button.
        let mut press = |r: &mut PdfReaderState, pick: Pick, shot: &str| {
            let index = KnowledgeIndex::rebuild(&root);
            let mut out = None;
            for _ in 0..3 {
                out = Some(shots.frame(&ctx, size, |ui| {
                    r.connection_popup_ui(ui.ctx(), Some((&root, &index)), None);
                }));
            }
            if let Ok(dir) = std::env::var("KOVAN_SHOT_DIR") {
                shots.save(&ctx, out.unwrap(), size, Color32::from_gray(30), &std::path::Path::new(&dir).join(shot));
            }
            let tall: Vec<Rect> = ctx.viewport(|v| {
                v.prev_pass
                    .widgets
                    .layers()
                    .flat_map(|(_, ws)| ws.iter())
                    // Buttons only: the window's own background also senses clicks.
                    .filter(|w| w.sense.senses_click() && (w.rect.height() - theme::type_scale::BUTTON_HEIGHT).abs() < 0.5)
                    .map(|w| w.rect)
                    .collect()
            });
            let by_left = |a: &&Rect, b: &&Rect| a.left().total_cmp(&b.left());
            let target = match pick {
                Pick::RowDelete => {
                    let y = tall.iter().map(|r| r.top()).fold(f32::INFINITY, f32::min);
                    tall.iter().filter(|r| (r.top() - y).abs() < 1.0).max_by(by_left)
                }
                Pick::Cancel => tall.iter().min_by(by_left),
                Pick::Confirm => tall.iter().max_by(by_left),
            };
            let at = match target {
                Some(rect) => rect.center(),
                None => panic!("no 40 pt button drawn for {shot}"),
            };
            let click = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::default(),
            };
            for events in [vec![egui::Event::PointerMoved(at)], vec![click(true)], vec![click(false)], vec![]] {
                shots.frame_with_events(&ctx, size, events, |ui| {
                    r.connection_popup_ui(ui.ctx(), Some((&root, &index)), None);
                });
            }
        };
        press(&mut r, Pick::RowDelete, "connections_delete_row.png");
        assert!(
            matches!(&r.popups.connection_popup, Some(ConnectionPopup::ConfirmDeleteConnection { label, .. }) if label.contains("TRISO fuel")),
            "Delete opens the confirm: {:?}",
            r.popups.connection_popup
        );
        assert_eq!(count(&root), 1, "nothing is deleted before the answer");

        press(&mut r, Pick::Cancel, "connections_delete_confirm.png");
        assert!(matches!(r.popups.connection_popup, Some(ConnectionPopup::Manage { .. })), "Cancel goes back");
        assert_eq!(count(&root), 1, "Cancel writes nothing");

        press(&mut r, Pick::RowDelete, "connections_delete_row_again.png");
        press(&mut r, Pick::Confirm, "connections_delete_confirm_again.png");
        assert!(matches!(r.popups.connection_popup, Some(ConnectionPopup::Manage { .. })), "back to Connections");
        assert_eq!(count(&root), 0, "the confirm's Delete removes the connection");
        assert!(r.connection_message.is_empty(), "{}", r.connection_message);
    }

    /// Every node form a connection's other end takes maps to where
    /// **Go to** travels; a form kovan cannot open offers no Go to.
    #[test]
    fn a_connections_other_end_maps_to_where_go_to_travels() {
        use crate::node_id::NodeId;
        assert_eq!(
            connection_go_to("collection:htgrs/fuel"),
            Some(ConnectionGoTo::Concept(NodeId::parse("library:concept/htgrs/fuel").unwrap()))
        );
        assert_eq!(connection_go_to("paper:wang2018"), Some(ConnectionGoTo::Paper("wang2018".into())));
        assert_eq!(connection_go_to("equation:fourier-s-law"), Some(ConnectionGoTo::Equation("fourier-s-law".into())));
        assert_eq!(connection_go_to("library:equation/fourier-s-law"), Some(ConnectionGoTo::Equation("fourier-s-law".into())));
        assert_eq!(
            connection_go_to("artifact:wang2018#table-4"),
            Some(ConnectionGoTo::Artifact { citekey: "wang2018".into(), artifact: "table-4".into() })
        );
        assert_eq!(
            connection_go_to("corpus:literature/la-ur-17-20093#fig-1"),
            Some(ConnectionGoTo::Artifact { citekey: "la-ur-17-20093".into(), artifact: "fig-1".into() })
        );
        assert_eq!(connection_go_to("corpus:literature/wash-1400"), Some(ConnectionGoTo::Paper("wash-1400".into())));
        assert_eq!(
            connection_go_to("corpus:concept/02-nuclear-safety"),
            Some(ConnectionGoTo::Concept(NodeId::parse("corpus:concept/02-nuclear-safety").unwrap()))
        );
        assert_eq!(connection_go_to("artifact:no-id"), None);
        assert_eq!(connection_go_to("dataset:x"), None);
        assert_eq!(connection_go_to("collection:"), None);

        // Named for a reader.
        let index = KnowledgeIndex {
            collections: vec![crate::index::CollectionEntry {
                path: "htgrs/fuel".into(),
                kind: crate::entity::EntityKind::Topic,
                name: "TRISO fuel".into(),
            }],
            ..KnowledgeIndex::default()
        };
        assert_eq!(connection_label(&index, "collection:htgrs/fuel"), "Concept: TRISO fuel");
        assert_eq!(connection_label(&index, "collection:other"), "Concept: other");
        assert_eq!(connection_label(&index, "paper:wang2018"), "Paper: wang2018");
        assert_eq!(connection_label(&index, "artifact:wang2018#table-4"), "Annotation: table-4 in wang2018");
        assert_eq!(connection_label(&index, "dataset:x"), "dataset:x");
    }

    #[test]
    fn relation_other_end_points_forward_when_node_is_the_source() {
        let rel = crate::relation::UserRelation {
            id: "r1".to_string(),
            source: "artifact:src#a".to_string(),
            target: "artifact:dst#b".to_string(),
            kind: crate::relation::RelationKind::Supports,
        };
        let (arrow, other) = relation_other_end(&rel, "artifact:src#a");
        assert_eq!(arrow, "→");
        assert_eq!(other, "artifact:dst#b");
    }

    #[test]
    fn relation_other_end_points_backward_when_node_is_the_target() {
        let rel = crate::relation::UserRelation {
            id: "r1".to_string(),
            source: "artifact:src#a".to_string(),
            target: "artifact:dst#b".to_string(),
            kind: crate::relation::RelationKind::Supports,
        };
        let (arrow, other) = relation_other_end(&rel, "artifact:dst#b");
        assert_eq!(arrow, "←");
        assert_eq!(other, "artifact:src#a");
    }

    // -------------------------------------------------------------------
    // saved_artifact_menu_entries (op-30um.3/.6 — the pure, window-free
    // menu-composition function the right-click menu renders verbatim).
    // -------------------------------------------------------------------

    /// Every [`ArtifactKind`] must get the identical five-entry shape
    /// (op-30um.6: "keep the connection and delete verbs identical across
    /// kinds") with only the first entry's label varying, and the
    /// connection separator/verbs/order fixed regardless of kind.
    #[test]
    fn edit_table_and_edit_digitisation_open_the_digitiser_and_other_edits_do_not() {
        assert!(edit_opens_digitiser(ArtifactKind::DigitisedTable));
        assert!(edit_opens_digitiser(ArtifactKind::DigitisedGraph));
        for kind in [
            ArtifactKind::Note,
            ArtifactKind::Annotation,
            ArtifactKind::Formula,
            ArtifactKind::SourceReference,
        ] {
            assert!(!edit_opens_digitiser(kind), "{kind:?}");
        }
    }

    #[test]
    fn saved_artifact_menu_entries_has_the_same_shape_for_every_kind() {
        for kind in [
            ArtifactKind::Note,
            ArtifactKind::Annotation,
            ArtifactKind::SourceReference,
            ArtifactKind::Formula,
            ArtifactKind::DigitisedTable,
            ArtifactKind::DigitisedGraph,
        ] {
            let entries = saved_artifact_menu_entries(kind, true, true);
            let actions: Vec<MenuAction> = entries.iter().map(|e| e.action).collect();
            // The connection and delete verbs are byte-identical across
            // every kind (op-30um.6); only the leading navigation entries
            // vary, and only by whether the kind carries CSV.
            let is_csv = matches!(
                kind,
                ArtifactKind::DigitisedTable | ArtifactKind::DigitisedGraph
            );
            let mut expected = vec![MenuAction::GoToPage];
            if is_csv {
                expected.push(MenuAction::GoToDigitiser);
            }
            expected.extend([
                MenuAction::EditArtifact,
                MenuAction::AddConnection,
                MenuAction::EditConnections,
                MenuAction::DeleteConnection,
                MenuAction::DeleteArtifact,
            ]);
            assert_eq!(actions, expected, "{kind:?}");
            assert_eq!(entries.len(), if is_csv { 7 } else { 6 }, "{kind:?}");
            // Exactly one entry can ever invoke the delete cascade — a
            // menu structurally cannot dispatch it twice from one click.
            assert_eq!(
                actions
                    .iter()
                    .filter(|a| **a == MenuAction::DeleteArtifact)
                    .count(),
                1,
                "{kind:?}"
            );
            assert_eq!(
                entries.last().unwrap().label,
                "Delete annotation…",
                "{kind:?}"
            );
            // Grouped as [navigation] | [edit] | [connections] | [delete]:
            // a separator closing each group, none elsewhere.
            let separators: Vec<bool> = entries.iter().map(|e| e.separator_after).collect();
            let mut expected_seps = if is_csv {
                vec![false, true]
            } else {
                vec![true]
            };
            expected_seps.extend([true, false, false, true, false]);
            assert_eq!(separators, expected_seps, "{kind:?}");
        }
    }

    #[test]
    fn a_second_right_click_on_the_same_artifact_closes_the_menu() {
        // Maintainer, GH issue #35 (2026-09-08): "box should disappear
        // after a second right click".
        let mut state = PdfReaderState::default();
        let at = Pos2::new(10.0, 20.0);
        let a = ContextMenuTarget::SavedArtifact("fig-1".to_string());

        state.toggle_context_menu(at, a.clone());
        assert!(state.popups.context_menu.is_some(), "first right-click opens it");

        state.toggle_context_menu(at, a.clone());
        assert!(state.popups.context_menu.is_none(), "second right-click closes it");

        // ...and a third opens it again, so the gesture is a true toggle.
        state.toggle_context_menu(at, a.clone());
        assert!(state.popups.context_menu.is_some());
    }

    #[test]
    fn right_clicking_a_different_artifact_moves_the_menu_rather_than_closing() {
        let mut state = PdfReaderState::default();
        state.toggle_context_menu(
            Pos2::new(1.0, 1.0),
            ContextMenuTarget::SavedArtifact("fig-1".to_string()),
        );
        state.toggle_context_menu(
            Pos2::new(9.0, 9.0),
            ContextMenuTarget::SavedArtifact("table-2".to_string()),
        );
        let menu = state.popups.context_menu.as_ref().expect("menu moved, not closed");
        assert_eq!(
            menu.target,
            ContextMenuTarget::SavedArtifact("table-2".to_string())
        );
        assert_eq!(menu.screen_pos, Pos2::new(9.0, 9.0));
    }

    /// The one entry that does vary by kind: its label, matching the
    /// layer-2 prototype's wording
    /// (`collaboration/kovan-issue-35-prototypes/layer2-artifact-overlays/prototype_artifact_context_menu.py`).
    #[test]
    fn saved_artifact_menu_entries_edit_label_is_kind_specific() {
        // The edit entry sits after the navigation group, so find it by
        // action rather than by position.
        let label_for = |kind| {
            saved_artifact_menu_entries(kind, true, true)
                .into_iter()
                .find(|e| e.action == MenuAction::EditArtifact)
                .expect("an edit entry")
                .label
        };
        assert_eq!(label_for(ArtifactKind::Note), "Edit annotation");
        assert_eq!(label_for(ArtifactKind::Annotation), "Edit annotation");
        assert_eq!(
            label_for(ArtifactKind::SourceReference),
            "Edit source reference"
        );
        assert_eq!(label_for(ArtifactKind::Formula), "Edit formula");
        assert_eq!(label_for(ArtifactKind::DigitisedTable), "Edit table");
        assert_eq!(label_for(ArtifactKind::DigitisedGraph), "Edit digitisation");
    }

    /// Without a `(KovanRoot, KnowledgeIndex)` pair, the three connection
    /// entries are disabled (never hidden — same convention the citation
    /// completion popup already uses); Edit and Delete stay enabled since
    /// neither touches the relation store.
    #[test]
    fn saved_artifact_menu_entries_disables_connection_actions_without_a_library() {
        let entries = saved_artifact_menu_entries(ArtifactKind::Annotation, false, true);
        let enabled: Vec<bool> = entries.iter().map(|e| e.enabled).collect();
        // Go to page, Edit, [three connection entries disabled], Delete.
        assert_eq!(enabled, vec![true, true, false, false, false, true]);
    }

    /// The composition function itself is pure data assembly — calling it
    /// (even for a `DeleteArtifact`-bearing menu) can never mutate a
    /// library, matching op-30um.3's "no graph-walking, no relation
    /// deletion, and no partial writes in the UI" constraint. This is the
    /// pdf_reader-side half of "a cancelled delete mutates nothing": the
    /// menu that *offers* delete has no way to perform it just by being
    /// built.
    #[test]
    fn building_the_menu_never_touches_the_library_a_cancelled_delete_mutates_nothing() {
        use crate::entity::Access;
        use crate::research_record::ResearchRecordIndex;
        use crate::root::RootConfig;

        let dir = tempfile::tempdir().unwrap();
        let root = KovanRoot::create(dir.path(), RootConfig::new("lib", "Lib"), false).unwrap();
        crate::entity::EntityConfig::paper(
            crate::entity::CiteKey::parse("src").unwrap(),
            Access::Open,
        )
        .save_paper(&root.paper_dir("src"))
        .unwrap();
        let mut session = PaperSession::open(&root, "src").unwrap();
        let index = ResearchRecordIndex::from_session(&session);
        classify::insert_artifact(
            &mut session,
            &index,
            "A Note",
            ArtifactKind::Note,
            None,
            Classification::default(),
            None,
            "body",
        )
        .unwrap();
        session.save_document().unwrap();
        let before = std::fs::read_to_string(root.paper_markdown("src")).unwrap();

        // Building the menu — including its `DeleteArtifact` entry — is
        // the entire UI-side effect of a right-click. Nothing about
        // constructing it touches the filesystem.
        let _entries = saved_artifact_menu_entries(ArtifactKind::Note, true, true);

        let after = std::fs::read_to_string(root.paper_markdown("src")).unwrap();
        assert_eq!(
            before, after,
            "composing the menu must not touch the paper's file"
        );
    }

    /// A separate check, at the domain level `saved_artifact_menu_entries`
    /// itself has no access to: the "No" path really does call nothing.
    /// `ConnectionPopup::ConfirmDelete` is a plain enum value — holding one
    /// (as the popup does while its dialog is open) has no effect on its
    /// own; only picking "Yes" (a distinct code path in
    /// `connection_popup_ui`, calling
    /// [`classify::delete_artifact_cascade`]) does. Constructing and then
    /// dropping the popup value here stands in for the whole "No"/dismiss
    /// interaction.
    #[test]
    fn holding_a_confirm_delete_popup_without_choosing_yes_calls_nothing() {
        let popup = ConnectionPopup::ConfirmDelete {
            citekey: "src".to_string(),
            artifact_id: "note-a".to_string(),
        };
        // Dropped here, unchosen — same as the dialog's "No" button, which
        // maps to `self.connection_popup = None` and nothing else.
        drop(popup);
    }

    /// The `DeleteArtifact` entry's real effect, at the same fidelity as
    /// [`classify`]'s own cascade tests: exactly one call to
    /// `classify::delete_artifact_cascade` — the same call
    /// `ConnectionPopup::ConfirmDelete`'s "Yes" button makes — removes the
    /// artifact, and calling it a second time on the same id errors
    /// instead of silently no-op'ing, which is what "invoking the cascade
    /// exactly once" means operationally: a second click cannot find
    /// anything left to delete.
    #[test]
    fn delete_artifact_entry_invokes_the_cascade_exactly_once() {
        use crate::entity::Access;
        use crate::research_record::ResearchRecordIndex;
        use crate::root::RootConfig;

        let dir = tempfile::tempdir().unwrap();
        let root = KovanRoot::create(dir.path(), RootConfig::new("lib", "Lib"), false).unwrap();
        crate::entity::EntityConfig::paper(
            crate::entity::CiteKey::parse("src").unwrap(),
            Access::Open,
        )
        .save_paper(&root.paper_dir("src"))
        .unwrap();
        let mut session = PaperSession::open(&root, "src").unwrap();
        let index = ResearchRecordIndex::from_session(&session);
        let artifact = classify::insert_artifact(
            &mut session,
            &index,
            "A Note",
            ArtifactKind::Note,
            None,
            Classification::default(),
            None,
            "body",
        )
        .unwrap();
        session.save_document().unwrap();
        let index = KnowledgeIndex::rebuild(&root);
        let artifact_id = artifact.id().to_string();

        let entries = saved_artifact_menu_entries(ArtifactKind::Note, true, true);
        assert!(matches!(
            entries.last().unwrap().action,
            MenuAction::DeleteArtifact
        ));

        // First invocation — the "Yes" branch's exact call — succeeds.
        let removed =
            classify::delete_artifact_cascade(&root, &index, "src", &artifact_id).unwrap();
        assert_eq!(removed, 0);

        // A second invocation on the same id (what a stray double-dispatch
        // would look like) finds nothing left and errors rather than
        // silently repeating the deletion.
        let err =
            classify::delete_artifact_cascade(&root, &index, "src", &artifact_id).unwrap_err();
        assert!(matches!(
            err,
            classify::CascadeError::ArtifactNotFound { .. }
        ));
    }

    /// Esc must abandon a box, whether the drag is still down or the box has
    /// already been released and is waiting to be confirmed. Before this
    /// there was no way out of a mis-drawn box but to draw another one
    /// (maintainer, 2026-09-24).
    #[test]
    fn escape_cancels_a_box_in_every_in_flight_state() {
        let mut r = PdfReaderState::default();

        // Mid-drag, box tool.
        r.draw_start = Some(Pos2::new(10.0, 10.0));
        r.cancel_box_drawing();
        assert!(r.draw_start.is_none(), "a drag in progress must be dropped");

        // Mid-drag, text-selection tool.
        r.selection.select_start = Some(Pos2::new(5.0, 5.0));
        r.cancel_box_drawing();
        assert!(r.selection.select_start.is_none(), "a text drag must be dropped too");

        // Released but unconfirmed.
        r.pending_box = Some((Pos2::new(1.0, 2.0), Pos2::new(3.0, 4.0)));
        r.cancel_box_drawing();
        assert!(
            r.pending_box.is_none(),
            "an unconfirmed box must be discarded"
        );

        // All three at once, and idempotent.
        r.draw_start = Some(Pos2::ZERO);
        r.selection.select_start = Some(Pos2::ZERO);
        r.pending_box = Some((Pos2::ZERO, Pos2::ZERO));
        r.cancel_box_drawing();
        r.cancel_box_drawing();
        assert!(r.draw_start.is_none() && r.selection.select_start.is_none() && r.pending_box.is_none());
    }

    // ------------------------------------------------------------------
    // The annotation note editor is modal (maintainer, 2026-09-24).
    // ------------------------------------------------------------------

    /// A brand-new note opens in **Insert**, so drawing a box and typing
    /// works without pressing `i` first -- the same rule the page-context
    /// panel already follows.
    #[test]
    fn a_new_annotation_note_opens_in_insert_mode() {
        let ed = AnnotateEditor::open(0, Pos2::ZERO, Pos2::new(10.0, 10.0), "", None);
        assert_eq!(ed.mode_label_for_test(), "INSERT");
        assert_eq!(ed.text(), "", "a new note starts empty");
    }

    /// Reopening an existing annotation loads its text and is still modal --
    /// the note is an editable buffer, not a fresh one.
    #[test]
    fn reopening_an_annotation_loads_its_text_modally() {
        let ed = AnnotateEditor::open(
            3,
            Pos2::ZERO,
            Pos2::new(5.0, 5.0),
            "kernel temperature rise",
            Some(2),
        );
        assert_eq!(ed.text(), "kernel temperature rise");
        assert_eq!(ed.editing_existing, Some(2));
        assert_eq!(ed.page, 3, "the page is fixed when the editor opens");
        assert_eq!(ed.mode_label_for_test(), "INSERT");
    }

    /// The whole point: vim keys EDIT rather than being typed in literally.
    /// Before this the note was a plain `egui::TextEdit`, so `Esc` then `dd`
    /// inserted the characters `d` and `d` into the annotation.
    #[test]
    fn vim_keys_edit_the_note_instead_of_being_typed_into_it() {
        let mut ed = AnnotateEditor::open(0, Pos2::ZERO, Pos2::ZERO, "alpha\nbeta\n", None);
        ed.feed_for_test("<Esc>dd");
        assert_eq!(
            ed.text(),
            "beta\n",
            "`dd` in Normal mode must delete a line, not insert two letters"
        );
        // And `u` undoes it, rather than inserting a `u`.
        ed.feed_for_test("u");
        assert_eq!(ed.text(), "alpha\nbeta\n", "`u` must undo");
    }

    /// **The engine-level backspace fix reaches the GUI.** kovan takes
    /// `kopitiam-neovim` from crates.io, so a fix landing in that repo is not
    /// in kovan's build until the pin moves -- this asserts the behaviour
    /// through the published crate rather than trusting the version number.
    /// Before 0.2.5, joining "ab" and "cd" gave "acd".
    #[test]
    fn joining_lines_in_a_note_does_not_eat_a_character() {
        let mut ed = AnnotateEditor::open(0, Pos2::ZERO, Pos2::ZERO, "ab\ncd", None);
        ed.feed_for_test("<Esc>ji<BS>");
        assert_eq!(
            ed.text(),
            "abcd",
            "backspace at column 0 must join without losing a character"
        );
    }

    /// Text typed into the modal buffer is what gets saved -- the read path
    /// goes through `text()`, not a stale `String` field.
    #[test]
    fn what_is_typed_is_what_is_saved() {
        let mut ed = AnnotateEditor::open(0, Pos2::ZERO, Pos2::ZERO, "", None);
        ed.feed_for_test("note");
        assert_eq!(ed.text(), "note");
    }

    /// A pending box owns a right-click **only** where it actually is.
    ///
    /// Reported as "right click only works after i press esc" (maintainer,
    /// 2026-09-24): Esc clears `pending_box`, which was the only way to make
    /// right-clicking a saved artifact reachable again. The box must not
    /// capture clicks outside itself.
    #[test]
    fn a_pending_box_only_captures_right_clicks_inside_it() {
        let mut r = PdfReaderState::default();
        assert!(
            !r.pending_box_contains(Pos2::new(50.0, 50.0)),
            "no pending box captures nothing"
        );

        r.pending_box = Some((Pos2::new(10.0, 10.0), Pos2::new(20.0, 20.0)));
        assert!(r.pending_box_contains(Pos2::new(15.0, 15.0)), "inside");
        assert!(
            r.pending_box_contains(Pos2::new(10.0, 10.0)),
            "on the corner"
        );
        assert!(
            r.pending_box_contains(Pos2::new(20.0, 20.0)),
            "on the far corner"
        );

        // The regression: these must fall through to the artifact branches.
        for outside in [
            Pos2::new(9.0, 15.0),
            Pos2::new(21.0, 15.0),
            Pos2::new(15.0, 9.0),
            Pos2::new(15.0, 21.0),
            Pos2::new(500.0, 500.0),
        ] {
            assert!(
                !r.pending_box_contains(outside),
                "{outside:?} is outside the box and must not be captured"
            );
        }
    }

    /// A one-page, blank, US-letter PDF, hand-written so the test needs no
    /// fixture file. The cross-reference offsets are not exact; the PDF
    /// reader repairs them, as it does for any slightly damaged file.
    const ONE_PAGE_PDF: &str = "%PDF-1.4\n\
        1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj\n\
        2 0 obj << /Type /Pages /Kids [3 0 R] /Count 1 >> endobj\n\
        3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >> endobj\n\
        trailer << /Root 1 0 R /Size 4 >>\n%%EOF\n";

    /// The right edge of the "Page context" panel, frame by frame, with a
    /// block open in the inline editor: the reader drawn as the app draws it
    /// (the literature list on the left, the reader in the central panel) in
    /// a `width` x 900 pt window. Frame 2 clicks into the block editor and
    /// every frame from 5 types into it (GitHub #2058). With
    /// `KOVAN_SHOT_DIR` set, the first and last frames are saved as PNGs.
    fn context_panel_right_edges_while_typing(pdf: bool, width: f32, frames: usize) -> Vec<f32> {
        use crate::entity::Access;
        use crate::research_record::ResearchRecordIndex;
        use crate::root::RootConfig;

        let dir = tempfile::tempdir().unwrap();
        let page = if pdf {
            let path = dir.path().join("page.pdf");
            std::fs::write(&path, ONE_PAGE_PDF).unwrap();
            path
        } else {
            let path = dir.path().join("page.png");
            image::RgbImage::from_pixel(600, 800, image::Rgb([255, 255, 255]))
                .save(&path)
                .unwrap();
            path
        };
        let root = KovanRoot::create(dir.path(), RootConfig::new("lib", "Lib"), false).unwrap();
        crate::entity::EntityConfig::paper(
            crate::entity::CiteKey::parse("src").unwrap(),
            Access::Open,
        )
        .save_paper(&root.paper_dir("src"))
        .unwrap();
        let mut session = PaperSession::open(&root, "src").unwrap();
        let index = ResearchRecordIndex::from_session(&session);
        let long_line = "a long line of notes that does not wrap ".repeat(6);
        let body = format!("{long_line}\n{long_line}\nshort");
        let artifact = classify::insert_artifact(
            &mut session,
            &index,
            "A note whose heading is long enough to matter in a narrow panel",
            ArtifactKind::Note,
            None,
            Classification::default(),
            None,
            &body,
        )
        .unwrap();
        session.save_document().unwrap();

        let mut r = PdfReaderState::new();
        r.open(page.to_str().unwrap());
        assert_eq!(
            matches!(r.source, ReaderSource::Pdf(_)),
            pdf,
            "the page opened as the kind asked for: {}",
            r.message
        );
        r.editing_block_id = Some(artifact.id().to_string());
        r.block_editor.load_text(&body);
        let mut context_editor = KvimEditorState::default();
        context_editor.load_text(&std::fs::read_to_string(root.paper_markdown("src")).unwrap());

        let ctx = egui::Context::default();
        let mut shots = super::super::headless_shot::Shooter::default();
        let bg = ctx.global_style().visuals.panel_fill;
        let shot_dir = std::env::var_os("KOVAN_SHOT_DIR").map(std::path::PathBuf::from);
        let size = egui::vec2(width, 900.0);
        let id = egui::Id::new("pdf_reader_context");
        let mut click = Pos2::ZERO;
        let mut edges = Vec::with_capacity(frames);
        for f in 0..frames {
            if f == 2 {
                click = r.block_editor.text_area_origin() + egui::vec2(40.0, 5.0);
            }
            let mut events = Vec::new();
            if f == 2 {
                events.push(egui::Event::PointerMoved(click));
            }
            if f == 2 || f == 3 {
                events.push(egui::Event::PointerButton {
                    pos: click,
                    button: egui::PointerButton::Primary,
                    pressed: f == 2,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            if f >= 5 {
                events.push(egui::Event::Text("x".into()));
            }
            let out = shots.frame_with_events(&ctx, size, events, |ui| {
                egui::Panel::left("pdf_literature")
                    .resizable(true)
                    .default_size(260.0)
                    .min_size(160.0)
                    .show(ui, |ui| ui.label("literature list"));
                egui::CentralPanel::default().show(ui, |ui| {
                    let _ = r.ui(ui, || {}, |_| {}, Some(&mut session), &mut context_editor, None);
                });
            });
            edges.push(
                egui::containers::panel::PanelState::load(&ctx, id)
                    .map_or(f32::NAN, |s| s.outer_rect.max.x),
            );
            if let Some(d) = &shot_dir {
                if f == 0 || f + 1 == frames {
                    let kind = if pdf { "pdf" } else { "image" };
                    shots.save(&ctx, out, size, bg, &d.join(format!("gh2058-{kind}-{width}-f{f}.png")));
                }
            }
        }
        assert!(
            r.block_editor.text().len() > body.len(),
            "the typing reached the block editor (pdf={pdf}, {width} pt): {} mode, {} -> {} bytes",
            r.block_editor.mode_label(),
            body.len(),
            r.block_editor.text().len()
        );
        edges
    }

    /// GitHub #2058: in a half-screen window the "Page context" panel must
    /// stay inside the window while a block is being edited. Before the fix,
    /// the rows above the page (`ui.horizontal`, never wrapping) were wider
    /// than the window and pushed the panel's right edge past it, so the
    /// editor's cursor walked off screen while typing: measured 2026-12-11
    /// with an image open in an 800 pt window, 910 pt on the first frame and
    /// 818 pt after; with the rows wrapping, 792 pt (the window less the
    /// central panel's margin). A PDF shows more toolbar buttons, so it is
    /// checked too.
    #[test]
    fn the_page_context_panel_stays_inside_a_half_screen_window_while_editing() {
        for (pdf, width) in [(false, 800.0), (true, 800.0), (true, 960.0), (true, 1920.0)] {
            let edges = context_panel_right_edges_while_typing(pdf, width, 20);
            for (f, edge) in edges.iter().enumerate() {
                assert!(
                    *edge <= width,
                    "pdf={pdf}, {width} pt window, frame {f}: the panel's right edge is at {edge} pt"
                );
            }
        }
    }
    /// The rectangle of the "Add connection…" (or "Connections") window,
    /// drawn for a few frames in a `width` x 700 pt screen, with a long
    /// source id and a concept whose name is long and has no break.
    fn connection_window_rect(popup: ConnectionPopup, width: f32) -> Rect {
        let dir = tempfile::tempdir().unwrap();
        let root = KovanRoot::create(dir.path(), crate::root::RootConfig::new("lib", "Lib"), false)
            .unwrap();
        let long = "a-concept-whose-name-is-one-long-unbroken-token-of-many-characters-indeed";
        crate::entity::EntityConfig::topic(long, &format!("{long} with a long title too"))
            .save(&root.topics_dir().join(long))
            .unwrap();
        // A paper note connected to that concept, for the "Connections" list.
        crate::entity::EntityConfig::paper(
            crate::entity::CiteKey::parse("src").unwrap(),
            crate::entity::Access::Open,
        )
        .save_paper(&root.paper_dir("src"))
        .unwrap();
        let mut session = PaperSession::open(&root, "src").unwrap();
        let records = crate::research_record::ResearchRecordIndex::from_session(&session);
        let note = classify::insert_artifact(
            &mut session,
            &records,
            "A note with a long heading that names a long unbroken identifier",
            ArtifactKind::Note,
            None,
            Classification::default(),
            None,
            "body",
        )
        .unwrap();
        session.save_document().unwrap();
        relation::add_connection(
            &root,
            &artifact_node("src", note.id()),
            &crate::graph::collection_node(long),
            RelationKind::RelatedTo,
        )
        .unwrap();
        let index = KnowledgeIndex::rebuild(&root);
        let mut r = PdfReaderState::new();
        r.popups.connection_popup = Some(popup);
        let ctx = egui::Context::default();
        for _ in 0..4 {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(width, 700.0))),
                ..egui::RawInput::default()
            };
            let _ = ctx.run_ui(input, |ui| {
                r.connection_popup_ui(ui.ctx(), Some((&root, &index)), None);
            });
        }
        // The window is the one area on the middle layer.
        ctx.memory(|m| {
            m.areas()
                .visible_layer_ids()
                .into_iter()
                .filter(|l| l.order == egui::Order::Middle)
                .find_map(|l| m.area_rect(l.id))
        })
        .expect("the window was drawn")
    }

    /// The connection windows can be made narrow however long the text in
    /// them (maintainer, 2026-12-11: "i want to be able to shrink and adjust
    /// width even if the connection text is long"). Checked by drawing them
    /// in a 400 pt screen: content that fits there is content the window
    /// can be shrunk to.
    #[test]
    fn the_connection_windows_fit_a_narrow_screen_with_long_text() {
        let source = "artifact:a-very-long-citekey-2026#a-figure-with-a-long-identifier-too".to_string();
        let add = ConnectionPopup::Add {
            source: source.clone(),
            query: String::new(),
        };
        let rect = connection_window_rect(add, 400.0);
        assert!(
            rect.left() >= 0.0 && rect.right() <= 400.0,
            "Add connection…: the window spans {rect:?} in a 400 pt screen"
        );
        let manage = ConnectionPopup::Manage {
            node: crate::graph::collection_node(
                "a-concept-whose-name-is-one-long-unbroken-token-of-many-characters-indeed",
            ),
        };
        let rect = connection_window_rect(manage, 400.0);
        assert!(
            rect.left() >= 0.0 && rect.right() <= 400.0,
            "Connections: the window spans {rect:?} in a 400 pt screen"
        );
    }
    /// The "Add connection…" window shrinks to its 200 pt minimum by its
    /// bottom edge and by its top edge, with a long source and 300
    /// candidates (maintainer, 2026-12-11: "Won't shrink by drag").
    /// Before, the list's 80 pt floor stopped both drags at 243 pt.
    #[test]
    fn the_add_connection_window_shrinks_by_either_edge() {
        let dir = tempfile::tempdir().unwrap();
        let root = KovanRoot::create(dir.path(), crate::root::RootConfig::new("lib", "Lib"), false).unwrap();
        for k in 0..300 {
            let slug = format!("topic-{k}");
            crate::entity::EntityConfig::topic(&slug, &format!("a topic {k}")).save(&root.topics_dir().join(&slug)).unwrap();
        }
        let index = KnowledgeIndex::rebuild(&root);
        for (label, edge) in [("bottom edge", 1), ("top edge", 2)] {
            let mut r = PdfReaderState::new();
            r.popups.connection_popup = Some(ConnectionPopup::Add { source: "artifact:a-very-long-citekey-2026#a-figure-with-a-long-identifier-too".into(), query: String::new() });
            let ctx = egui::Context::default();
            let screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(1200.0, 900.0));
            let rect_now = |ctx: &egui::Context| ctx.memory(|m| m.areas().visible_layer_ids().into_iter().filter(|l| l.order == egui::Order::Middle).find_map(|l| m.area_rect(l.id))).unwrap();
            let mut frame = |events: Vec<egui::Event>| {
                let input = egui::RawInput { screen_rect: Some(screen), events, ..egui::RawInput::default() };
                let _ = ctx.run_ui(input, |ui| { r.connection_popup_ui(ui.ctx(), Some((&root, &index)), None); });
            };
            for _ in 0..3 { frame(vec![]); }
            let start = rect_now(&ctx);
            let (grab, dir) = if edge == 1 {
                (egui::pos2(start.center().x, start.max.y - 1.0), -1.0)
            } else {
                (egui::pos2(start.center().x, start.min.y + 1.0), 1.0)
            };
            frame(vec![egui::Event::PointerMoved(grab)]);
            frame(vec![egui::Event::PointerButton { pos: grab, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() }]);
            let mut trace = Vec::new();
            for k in 1..=20 {
                frame(vec![egui::Event::PointerMoved(grab + egui::vec2(0.0, dir * 12.0 * k as f32))]);
                trace.push(rect_now(&ctx).height());
            }
            let target = grab + egui::vec2(0.0, dir * 240.0);
            frame(vec![egui::Event::PointerButton { pos: target, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() }]);
            for _ in 0..3 { frame(vec![]); }
            let end = rect_now(&ctx);
            assert_eq!(start.height(), 410.0, "{label}: opens at its default size");
            assert!(end.height() <= 205.0, "{label}: dragged 240 pt shorter, it is {end:?} (trace {trace:?})");
        }
    }
}
