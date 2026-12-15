//! Groups of the PDF reader's state (GitHub #2097).
//!
//! Before 2026-12-15 these were 22 of `PdfReaderState`'s 49 fields. They
//! moved here unchanged, with their doc comments; every one took its
//! `Default` value before and still does.

use super::*;

/// The page view's camera: zoom, scroll and the last frame's geometry (#2097).
#[derive(Default)]
pub(crate) struct ReaderViewport {
    /// The canvas zoom on the page rasters.
    pub(crate) zoom: f32,
    /// `zoom` as of the last canvas frame. `0.0` before the first frame.
    pub(crate) last_zoom: f32,
    /// Where the viewport was centred **last frame**, in zoom-independent
    /// document units: `y` = fractional page position (page index + fraction
    /// through it), `x` = fraction of the page width. Re-derived from the
    /// `ScrollArea`'s real offset every frame, and used to restore the exact
    /// same view point when `zoom` changes — the `ScrollArea` offset is
    /// absolute points, so without this a zoom silently lands you on a
    /// different page (maintainer's bug 2026-09-02).
    pub(crate) scroll_anchor: egui::Vec2,
    /// The visible viewport size last frame — needed to convert the centred
    /// anchor back into a top-left scroll offset.
    pub(crate) last_viewport: egui::Vec2,
    /// The `ScrollArea`'s actual offset last frame, so a vertical-only page
    /// jump can leave the horizontal scroll where the operator put it.
    pub(crate) last_offset: egui::Vec2,
    /// The egui pass this reader last drew on, so a **re-entry** can be told
    /// from an ordinary frame.
    ///
    /// Switching to the Mindmap and back leaves a gap in this number. On the
    /// frame after such a gap the scroll offset is restored from
    /// [`Self::last_offset`] rather than trusted to egui's memory, so the
    /// reading position lives in this struct and survives regardless of
    /// whether egui still holds state for the scroll area.
    pub(crate) last_drawn_pass: Option<u64>,
    /// A scroll offset to force on the **next** frame — set by a
    /// pointer-anchored zoom (Ctrl+scroll, `+`/`-`) so the document point
    /// under the mouse stays under the mouse. `ScrollArea` applies it before
    /// layout and input, so it is exact and one-shot.
    pub(crate) forced_offset: Option<egui::Vec2>,
    /// A page the continuous canvas should scroll to on the next frame —
    /// set by the Prev/Next buttons, `j`/`k`, and a search-hit jump.
    /// Consumed by the canvas.
    pub(crate) scroll_request: Option<usize>,
}

/// The text-selection tool's state (#2097).
#[derive(Default)]
pub(crate) struct TextSelection {
    /// Cached structured-text page (op-z9u0), for [`Self::active_page`]
    /// only — re-extracted on page change.
    pub(crate) stext_cache: Option<(usize, StextPage)>,
    /// Texture-pixel-space start corner of a text-selection drag in
    /// progress (op-z9u0).
    pub(crate) select_start: Option<Pos2>,
    /// The last completed text selection: its bounding rect (union of every
    /// selected line's bbox, texture-pixel space) and the concatenated text
    /// of the lines it covers, one per line. `None` before any selection.
    pub(crate) text_selection: Option<(Pos2, Pos2, String)>,
    /// Line or character selection; see [`SelectGranularity`].
    pub(crate) select_granularity: SelectGranularity,
    /// The highlight rectangles of the selection in progress or last made,
    /// texture-pixel space: one per selected line, or per run of text within
    /// a row for a character selection. Drawn only while
    /// [`Self::select_start`] or [`Self::text_selection`] is set.
    pub(crate) selection_runs: Vec<(Pos2, Pos2)>,
    /// Put every completed text selection on the clipboard at once, so the
    /// table digitiser's loop is drag, then Ctrl+V in the grid (#355).
    pub(crate) copy_on_select: bool,
}

/// A saved box's region being dragged (#2097).
#[derive(Default)]
pub(crate) struct RegionEdit {
    /// A drag in progress on the edited block's region box — a corner, an
    /// edge or the interior (maintainer, 2026-10-01: "when i edit
    /// annotations, i should be able to drag the corners of the boxes to
    /// correct them"). See [`super::box_handles`].
    pub(crate) region_drag: Option<RegionDrag>,
    /// Set by Esc during a region drag: the rest of that pointer gesture is
    /// swallowed rather than turning into a pan or a new box.
    pub(crate) region_drag_cancelled: bool,
    /// The edited block's region as it was **before its first drag** in this
    /// edit, by artifact id — what the block editor's Cancel writes back.
    /// Cleared by Save, Cancel, or the editor moving to another block.
    pub(crate) region_original: Option<(String, Region)>,
}

/// The reader's popups and dialogs (#2097).
/// 
/// Not one enum: today several can be open at once (opening one never
/// closes the others), so an enum would change behaviour. Making them
/// exclusive is a UX decision for the navigation work.
#[derive(Default)]
pub(crate) struct ReaderPopups {
    /// An unreadable block awaiting "Confirm delete" in
    /// [`Self::malformed_panel`]: its heading's line and text.
    pub(crate) confirm_remove_block: Option<(usize, String)>,
    pub(crate) context_menu: Option<ContextMenu>,
    /// The connection sub-popup opened from a saved artifact's right-click
    /// menu (op-30um.3), if any — see [`ConnectionPopup`].
    pub(crate) connection_popup: Option<ConnectionPopup>,
    pub(crate) annotate_editor: Option<AnnotateEditor>,
    /// See [`PendingFigurePrompt`] (`op-8ci2`).
    pub(crate) pending_figure_prompt: Option<PendingFigurePrompt>,
}
