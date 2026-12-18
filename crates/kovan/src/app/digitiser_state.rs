//! The figure digitiser's state, owned by its view (GitHub #2097).
//!
//! Before 2026-12-15 these were 43 fields of `DigitiseApp` itself, beside
//! the state of every other view. They moved here unchanged, with their
//! doc comments and starting values; the app holds one
//! [`DigitiserState`] and the digitiser's code reaches it as
//! `self.digitiser`.

use super::*;

/// Everything the figure digitiser keeps between frames.
pub(crate) struct DigitiserState {
    // image
    pub(crate) image_path: String,
    pub(crate) raster: Option<PlotRaster>,
    pub(crate) texture: Option<TextureHandle>,
    pub(crate) zoom: f32,
    /// The image panel's scroll offset last frame \[screen px\], kept so a
    /// Ctrl + mouse-wheel zoom can hold the point under the cursor
    /// (2026-12-18, [`zoom_about_cursor`]).
    pub(crate) scroll_offset: Vec2,
    // calibration input
    pub(crate) mode: ClickMode,
    pub(crate) ref_px: [Option<f64>; 4], // x1, x2 (columns); y1, y2 (rows)
    pub(crate) ref_val: [String; 4],
    /// Which of the four reference lines (indices into `ref_px`/`ref_val`,
    /// same order) is currently being dragged, if any — op-zfnh's persistent
    /// draggable box. `None` when the pointer isn't holding a reference line.
    pub(crate) ref_dragging: Option<usize>,
    /// Which corner of the reference box (as `(x_index, y_index)` into
    /// `ref_px`/`ref_val`) is currently being dragged, if any — corner-drag
    /// support for GitHub issue #30's "I also want to be able to drag
    /// corners of the box for the digitiser ui to adjust the min and max x
    /// and y" (op-zfnh's original persistent box only let each of the four
    /// *lines* be dragged independently; this drags an x-line and a y-line
    /// together in one gesture). `None` when the pointer isn't holding a
    /// corner. Takes priority over `ref_dragging` when a drag starts on a
    /// corner (see `image_panel`'s hit test).
    pub(crate) ref_dragging_corner: Option<(usize, usize)>,
    /// Whether the axes are locked (GH issue #421). Unlocked, only the
    /// calibration can be changed: the reference lines/corners drag, and
    /// tracing, adding, editing and erasing points are all disabled. Locked,
    /// it is the other way round — the lines cannot be grabbed, so editing a
    /// point near an axis can no longer drag the axis with it (maintainer,
    /// 2026-09-29: "otherwise i accidentally drag them around when
    /// digitising plots ... don't allow me to start drawing traces until i
    /// fix the axes"). See [`Self::lock_axes`] / [`Self::unlock_axes`].
    pub(crate) axes_locked: bool,
    /// Which calibration shape is active (op-vyb9) — see [`CalibrationShape`].
    pub(crate) calibration_shape: CalibrationShape,
    /// Parallelogram corner pixel positions, order `[top_left, top_right,
    /// bottom_right, bottom_left]` — matches
    /// `ParallelogramCalibration::pixel_corners`'s convention. Independent
    /// of `ref_px`; seeded alongside it in `set_raster` so switching
    /// `calibration_shape` mid-session always has something sensible to
    /// show.
    pub(crate) para_corners: [Option<(f64, f64)>; 4],
    /// Which parallelogram corner (index into `para_corners`) is currently
    /// being dragged, if any.
    pub(crate) para_dragging: Option<usize>,
    pub(crate) x_log: bool,
    pub(crate) y_log: bool,
    // trace tuning
    pub(crate) threshold: u8,
    /// Spacing between points laid along a drawn stroke, in image pixels.
    ///
    /// ~~2 px, per #290's "the points will be placed 2 pixels apart".~~
    /// **CORRECTED 2026-09-24** — the default is **10 px** (maintainer).
    /// 2 px laid down hundreds of points per curve, which is far denser than
    /// a digitisation needs and made the point list unwieldy to correct by
    /// hand. The slider still spans 1..=20 for a figure that wants finer or
    /// coarser.
    pub(crate) snap_spacing: f64,
    // provenance input
    pub(crate) figure: String,
    pub(crate) document_title: String,
    pub(crate) document_id: String,
    pub(crate) page: String,
    pub(crate) notes: String,
    pub(crate) x_label: String,
    pub(crate) y_label: String,
    pub(crate) operator: String,
    /// The crop exactly as it arrived, before any turn or deskew.
    ///
    /// Kept so the setup form's transforms can be re-derived from scratch
    /// rather than stacked: the deskew resamples, and applying it on top of
    /// its own output softens the image once per nudge of the slider.
    pub(crate) raster_original: Option<PlotRaster>,
    /// The `(turn, skew)` currently baked into `raster`, so a frame where
    /// neither changed does no work.
    pub(crate) applied_transform: (crate::digitiser::raster::Quarter, f64),
    /// Series already finished on **this** figure, in the order they were
    /// completed. The one being traced now is `dataset`; these are its
    /// predecessors, and they share its calibration, source and axis labels
    /// because they are curves on the same pair of axes.
    ///
    /// A `Vec` beside the live `Option` rather than replacing it: every
    /// existing edit path (add/move/delete a point, review, undo) acts on
    /// "the dataset being worked on", and that stays exactly one.
    pub(crate) completed_series: Vec<DigitisedDataset>,
    /// Where the live `dataset` sits in the saved order of this figure's
    /// series: before `completed_series[k]`, or `None` for after all of them.
    /// Set when a banked series is selected for editing, so hopping between
    /// curves never reorders what is saved -- see [`series_select`].
    pub(crate) live_position: Option<usize>,
    /// The banked series whose picker button is hovered, drawn prominently
    /// on the figure. Reset every frame by the picker.
    pub(crate) hovered_series: Option<usize>,
    /// Name for the series currently being traced, e.g. `"235U thermal"`.
    pub(crate) series_name: String,
    /// The three-stage setup form, live only while `view == View::PlotSetup`.
    /// Held across frames because it is a form; taken when it finishes.
    pub(crate) plot_setup: plot_setup::PlotSetup,
    /// A saved digitisation being re-opened ("Edit digitisation"): read when
    /// the crop arrives, applied when the wizard finishes (its curves need
    /// the calibration the wizard ends with). For a parallelogram record it
    /// stays here after the wizard, until the operator has dragged the
    /// corners and pressed "Restore saved points" -- see
    /// [`saved_digitisation`] on why pixels are never guessed.
    pub(crate) pending_restore: Option<saved_digitisation::SavedDigitisation>,
    // result
    pub(crate) dataset: Option<DigitisedDataset>,
    pub(crate) selected: Option<usize>,
    pub(crate) dragging: Option<usize>,
    /// The stroke being drawn in [`ClickMode::DrawTrace`], in **image**
    /// pixels, in the order it was drawn (#290). Empty unless a drag is in
    /// progress; consumed and cleared when the button comes up.
    pub(crate) stroke: Vec<(f64, f64)>,
    /// How a [`ClickMode::Freehand`] stroke becomes points (GitHub #2141):
    /// the simplification tolerance and optional resampling.
    pub(crate) freehand: crate::digitiser::freehand::FreehandSettings,
    /// What Freehand's ink looks like. Display only, not saved.
    pub(crate) pen: freehand_paint::Pen,
    pub(crate) json_out: String,
    pub(crate) csv_out: String,
    /// An export waiting on a destination: set when an export button is
    /// pressed with no `json_out`, carrying the `reviewed` flag so the
    /// export finishes as asked once the file picker returns a path
    /// (maintainer, 2026-09-02).
    pub(crate) pending_export: Option<bool>,
    /// Provenance carried from the PDF reader's "Digitise graph" crop
    /// (op-p17q), if that's how the current image was loaded — used by
    /// [`Self::save_into_project`] (op-96am) to record page/pixel/date/
    /// author on the CSV block it appends into a project's `graph_csvs`
    /// section. `None` when the image was loaded directly (no PDF-reader
    /// crop in this session).
    pub(crate) crop_provenance: Option<CropProvenance>,
}

impl Default for DigitiserState {
    fn default() -> Self {
        Self {
            image_path: String::new(),
            raster: None,
            texture: None,
            zoom: 1.0,
            scroll_offset: Vec2::ZERO,
            mode: ClickMode::EditPoints,
            ref_px: [None; 4],
            ref_val: Default::default(),
            ref_dragging: None,
            ref_dragging_corner: None,
            axes_locked: false,
            calibration_shape: CalibrationShape::default(),
            para_corners: [None; 4],
            para_dragging: None,
            x_log: false,
            y_log: false,
            threshold: 128,
            snap_spacing: 10.0,
            figure: String::new(),
            document_title: String::new(),
            document_id: String::new(),
            page: String::new(),
            notes: String::new(),
            x_label: "x".to_string(),
            y_label: "y".to_string(),
            operator: default_operator_name(),
            raster_original: None,
            applied_transform: (crate::digitiser::raster::Quarter::None, 0.0),
            completed_series: Vec::new(),
            live_position: None,
            hovered_series: None,
            series_name: String::new(),
            plot_setup: plot_setup::PlotSetup::default(),
            pending_restore: None,
            dataset: None,
            selected: None,
            dragging: None,
            stroke: Vec::new(),
            freehand: crate::digitiser::freehand::FreehandSettings::default(),
            pen: freehand_paint::Pen::default(),
            json_out: String::new(),
            csv_out: String::new(),
            pending_export: None,
            crop_provenance: None,
        }
    }
}

/// The digitiser's zoom range, the slider's and the mouse wheel's.
pub(crate) const DIGITISER_ZOOM_MIN: f32 = 0.25;
/// See [`DIGITISER_ZOOM_MIN`].
pub(crate) const DIGITISER_ZOOM_MAX: f32 = 4.0;

/// **Zoom about the cursor** (2026-12-18, maintainer: "ctrl mousewheel
/// should zoom in and out the graph digitisation zoom"): the zoom `old`
/// times `factor` (egui's `zoom_delta`, which Ctrl + wheel and a pinch
/// produce), clamped to the slider's range, and the scroll offset that keeps
/// the image point under `cursor` (screen px from the scroll area's top-left)
/// where it was. Returns `(new zoom, new offset)`.
pub(crate) fn zoom_about_cursor(old: f32, factor: f32, offset: Vec2, cursor: Vec2) -> (f32, Vec2) {
    let new = (old * factor).clamp(DIGITISER_ZOOM_MIN, DIGITISER_ZOOM_MAX);
    let r = new / old;
    let off = (offset + cursor) * r - cursor;
    (new, Vec2::new(off.x.max(0.0), off.y.max(0.0)))
}

#[cfg(test)]
mod zoom_tests {
    use super::*;

    /// The image point under the cursor stays under it, and the zoom stays
    /// in the slider's range.
    #[test]
    fn ctrl_wheel_zoom_keeps_the_point_under_the_cursor() {
        let (z, off) = zoom_about_cursor(1.0, 2.0, Vec2::new(100.0, 50.0), Vec2::new(200.0, 120.0));
        assert_eq!(z, 2.0);
        // Image point under the cursor: (offset + cursor) / zoom, before and after.
        let before = (Vec2::new(100.0, 50.0) + Vec2::new(200.0, 120.0)) / 1.0;
        let after = (off + Vec2::new(200.0, 120.0)) / z;
        assert!((before - after).length() < 1e-4, "{before:?} {after:?}");
        assert_eq!(zoom_about_cursor(3.0, 10.0, Vec2::ZERO, Vec2::ZERO).0, DIGITISER_ZOOM_MAX);
        assert_eq!(zoom_about_cursor(0.5, 0.01, Vec2::ZERO, Vec2::ZERO).0, DIGITISER_ZOOM_MIN);
        // Zooming out at the top-left never asks for a negative offset.
        let (_, o) = zoom_about_cursor(2.0, 0.5, Vec2::ZERO, Vec2::new(10.0, 10.0));
        assert!(o.x >= 0.0 && o.y >= 0.0);
    }
}
