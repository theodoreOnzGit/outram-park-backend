//! The figure digitiser's view: loading and calibrating a plot, tracing
//! and editing its series, saving them, and drawing its side panel and
//! image (GitHub #2097).
//!
//! Moved here unchanged from `app/mod.rs` on 2026-12-15; the methods stay
//! on `DigitiseApp` and read their state from `self.digitiser`
//! ([`super::digitiser_state::DigitiserState`]).

use super::*;
use crate::digitiser::freehand::FREEHAND_MARK;

impl DigitiseApp {
    /// Load `path` as the working plot image (PNG/JPEG).
    pub fn load_image(&mut self, path: &str) {
        match PlotRaster::from_path(std::path::Path::new(path)) {
            Ok(r) => {
                self.digitiser.image_path = path.to_string();
                if self.digitiser.json_out.is_empty() {
                    self.digitiser.json_out = format!("{path}.digitised.json");
                }
                self.set_raster(
                    r,
                    format!(
                    "loaded {path} — drag the four reference lines into place, fill their values"
                ),
                );
            }
            Err(e) => self.set_error(e.to_string()),
        }
    }

    /// Load an already-decoded [`PlotRaster`] directly — the hand-off from
    /// the PDF reader's draw-box-then-right-click crop (op-p17q), which has
    /// no file path of its own (it's a region cropped out of a rendered
    /// page/image in memory). `image_path` and the JSON-export default stay
    /// whatever they were, since there's no source path to derive them from
    /// here; the operator fills in `json_out` before exporting, same as any
    /// other required-before-export field. `provenance`, when given, is
    /// carried into `self.digitiser.crop_provenance` for [`Self::save_into_project`]
    /// (op-96am) to record on the CSV block it later appends into the
    /// project's markdown.
    ///
    /// `op-u1m9`: `page`, `document_id` and `document_title` are auto-filled
    /// from what the app already knows — `provenance.page_index` (the PDF
    /// reader's own current page) and the active paper's citekey/BibTeX
    /// title — rather than asking the user to retype information the crop
    /// itself carried, or that `activate_paper` already resolved. `figure`
    /// is set from `provenance.figure` when it's non-empty (the PDF
    /// reader's ~~own figure prompt~~ annotation form's Title (#2104,
    /// 2026-12-16), `op-8ci2`, asked for it at the moment of the right-click
    /// gesture) and left untouched otherwise — never
    /// silently blanked, since nothing about a crop's raw pixels alone
    /// could tell us which figure it is. Fields stay editable afterwards
    /// either way.
    /// Copy the three-stage form's answers into the digitiser's own fields.
    ///
    /// This is the whole point of the form: everything here is something the
    /// operator would otherwise have typed into the digitiser panel while
    /// also doing the pixel work. The reference **values** land in
    /// `ref_val`; their **pixels** stay unset, because those can only be
    /// placed against the image.
    ///
    /// Provenance fields are only overwritten when the form actually carries
    /// something, so a blank optional box cannot erase what
    /// [`Self::load_image_from_raster`] already worked out from the crop and
    /// the active paper.
    pub(super) fn apply_plot_setup(&mut self) {
        let setup = self.digitiser.plot_setup.clone();
        // A rotation is a processing step and DATA_POLICY.md says to record
        // one. The raster's `source_sha256` still identifies the file it was
        // decoded from, so the hash alone would not say the image had been
        // turned.
        let mut steps = Vec::new();
        if setup.turn != crate::digitiser::raster::Quarter::None {
            steps.push(format!("rotated {}\u{00B0} clockwise", setup.turn.degrees()));
        }
        if setup.skew_degrees != 0.0 {
            // Worth naming as a RESAMPLE: a reader judging the digitisation
            // should know the pixels were interpolated, not merely permuted.
            steps.push(format!(
                "deskewed {:+.1}\u{00B0} (bilinear resample)",
                setup.skew_degrees
            ));
        }
        if !steps.is_empty() {
            let note = format!("{} before digitising", steps.join(", "));
            if self.digitiser.notes.trim().is_empty() {
                self.digitiser.notes = note;
            } else if !self.digitiser.notes.contains("before digitising") {
                self.digitiser.notes = format!("{}; {note}", self.digitiser.notes.trim());
            }
        }
        self.digitiser.figure = setup.figure.trim().to_string();
        if !setup.document_title.trim().is_empty() {
            self.digitiser.document_title = setup.document_title.trim().to_string();
        }
        if !setup.page.trim().is_empty() {
            self.digitiser.page = setup.page.trim().to_string();
        }
        if !setup.notes.trim().is_empty() {
            self.digitiser.notes = setup.notes.trim().to_string();
        }
        self.digitiser.ref_val = setup.reference_values();
        self.digitiser.x_log = setup.x_log;
        self.digitiser.y_log = setup.y_log;
        self.digitiser.x_label = setup.x_label.trim().to_string();
        self.digitiser.y_label = setup.y_label.trim().to_string();
    }

    /// When the crop being routed re-opens a saved artifact
    /// (`source_artifact_id` set), read that artifact back out of the active
    /// paper's notes into a prefilled wizard and restorable curves. `None` for
    /// a fresh crop, or when the artifact is not in the open paper (then the
    /// wizard starts blank, as before, and the status says why).
    pub(super) fn saved_digitisation_for_crop(
        &mut self,
        page: Option<u32>,
        document_title: Option<String>,
    ) -> Option<saved_digitisation::SavedDigitisation> {
        let id = self
            .digitiser.crop_provenance
            .as_ref()
            .and_then(|p| p.source_artifact_id.clone())?;
        let found = self.active_paper.as_ref().and_then(|active| {
            crate::research_record::ResearchRecordIndex::from_session(&active.session)
                .get(&id)
                .map(|a| {
                    saved_digitisation::SavedDigitisation::from_artifact(a, page, document_title)
                })
        });
        if found.is_none() {
            self.set_error(format!(
                "saved digitisation {id} is not in the open paper's notes \u{2014} \
                 the wizard starts blank"
            ));
        }
        found
    }

    /// The wizard's "Start digitising": copy its answers into the digitiser,
    /// then -- when a saved digitisation is being re-opened -- put its curves
    /// back, and open the digitiser.
    pub(super) fn finish_plot_setup(&mut self) {
        // A changed range would rewrite every restored value from its pixel:
        // only on the operator's explicit confirmation (maintainer,
        // 2026-09-28; the wizard's own button is disabled until then).
        if self.digitiser.pending_restore.is_some() && !self.digitiser.plot_setup.recalibration_confirmed {
            if let Some(warning) = self.digitiser.plot_setup.recalibration_warning() {
                self.set_error(warning);
                return;
            }
        }
        self.apply_plot_setup();
        if let Some(saved) = self.digitiser.pending_restore.take() {
            if saved.is_parallelogram() || saved.saved_calibration().is_none() {
                // No saved pixels to place the points by: keep them until the
                // operator has put the calibration back (side-panel button).
                self.digitiser.calibration_shape = if saved.is_parallelogram() {
                    CalibrationShape::Parallelogram
                } else {
                    CalibrationShape::AxisAligned
                };
                let n: usize = saved.series.iter().map(|s| s.points.len()).sum();
                self.set_status(format!(
                    "{n} saved point(s) held: the saved record has no pixel calibration \
                     to place them by. Put the calibration on the axes, then press \
                     \"Restore saved points\"."
                ));
                self.digitiser.pending_restore = Some(saved);
            } else if !self.restore_saved_series(&saved) {
                // Its error is already shown; keep the points for the
                // "Restore saved points" button rather than losing them.
                self.digitiser.pending_restore = Some(saved);
            }
        }
        self.view = View::Digitiser;
    }

    /// Put a saved digitisation's curves back into the digitiser: every curve
    /// but the last banked (named), the last one live, so tracing carries on
    /// where it stopped and a re-save writes the same set of series.
    ///
    /// **Where the points go.** With a rectangle record the reference lines
    /// go back to their saved pixels and each point to
    /// `saved_calibration.pixel_at(x, y)` -- where it was on the figure. If
    /// the wizard's ranges were left as saved, the data values are kept
    /// **exactly** (no pixel round trip, so an untouched re-save writes the
    /// same CSV); if the operator corrected a range -- which the wizard only
    /// lets through after its explicit "recompute the saved points"
    /// confirmation -- each value is re-read from its saved pixel through the
    /// corrected calibration, which is what correcting a calibration means. With no saved pixels (a parallelogram)
    /// this is called only after the operator has placed the calibration, and
    /// the points are placed through it with their values kept exactly.
    pub(super) fn restore_saved_series(&mut self, saved: &saved_digitisation::SavedDigitisation) -> bool {
        let saved_cal = saved.saved_calibration();
        if let (Some(px), CalibrationShape::AxisAligned) =
            (saved.reference_pixels(), self.digitiser.calibration_shape)
        {
            self.digitiser.ref_px = px.map(Some);
        }
        let cal = match self.calibration() {
            Ok(c) => c,
            Err(e) => {
                self.set_error(format!("cannot restore the saved points yet: {e}"));
                return false;
            }
        };
        let Some(raster) = self.digitiser.raster.as_ref() else {
            self.set_error("cannot restore the saved points: no image loaded");
            return false;
        };
        let (w, h) = (raster.width() as f64, raster.height() as f64);
        let source = match self.source(raster) {
            Ok(s) => s,
            Err(e) => {
                self.set_error(e);
                return false;
            }
        };
        let place_by = saved_cal.unwrap_or(cal);
        let keep_values = saved_cal.is_none_or(|s| s == cal);
        let by = saved
            .digitised_by
            .clone()
            .unwrap_or_else(|| self.operator_name());
        let (mut unplaced, mut outside) = (0usize, 0usize);
        let mut restored: Vec<DigitisedDataset> = Vec::new();
        for (i, series) in saved.series.iter().enumerate() {
            // #2142: a saved freehand record puts each stroke back together,
            // in drawing order; without one (or one that disagrees with the
            // CSV) the rows come back as saved, with no strokes.
            let positions = saved
                .freehand
                .get(i)
                .filter(|r| !r.is_empty())
                .and_then(|r| crate::digitiser::freehand::parse_record(r, series.points.len()));
            let order: Vec<usize> = match &positions {
                Some(p) => crate::digitiser::freehand::drawing_order(p),
                None => (0..series.points.len()).collect(),
            };
            let mut points = Vec::with_capacity(series.points.len());
            for row in order {
                let (x, y) = series.points[row];
                let stroke = positions.as_ref().and_then(|p| p[row]).map(|p| p.stroke);
                let px = place_by.pixel_at(x, y);
                let (vx, vy) = match (px, keep_values) {
                    (Some((c, r)), false) => cal.point_at(c, r),
                    _ => (x, y),
                };
                let ((x_minus, x_plus), (y_minus, y_plus)) = match px {
                    Some((c, r)) => {
                        if !(0.0..=w).contains(&c) || !(0.0..=h).contains(&r) {
                            outside += 1;
                        }
                        xy_uncertainty_interval(&cal, c, r, 0.5, 0.5)
                    }
                    None => {
                        unplaced += 1;
                        ((0.0, 0.0), (0.0, 0.0))
                    }
                };
                points.push(DigitisedPoint {
                    x: vx,
                    y: vy,
                    x_minus,
                    x_plus,
                    y_minus,
                    y_plus,
                    x_px: px.map(|p| p.0),
                    y_px: px.map(|p| p.1),
                    origin: PointOrigin::HandPlaced { by: by.clone() },
                    stroke,
                });
            }
            let name = series.name.clone().filter(|n| !n.trim().is_empty());
            let name = match (name, saved.series.len()) {
                (Some(n), _) => Some(n),
                (None, 1) => None,
                (None, _) => Some(format!("series-{}", i + 1)),
            };
            restored.push(DigitisedDataset {
                schema_version: DATASET_SCHEMA_VERSION,
                source: source.clone(),
                calibration: cal,
                x_label: self.digitiser.x_label.clone(),
                y_label: self.digitiser.y_label.clone(),
                digitised_by: by.clone(),
                digitised_at: utc_now_iso8601(),
                trace: None,
                review: ReviewStatus::Unreviewed,
                series: name,
                points,
            });
        }
        let n_series = restored.len();
        let n_points: usize = restored.iter().map(|d| d.points.len()).sum();
        let live = restored.pop();
        self.digitiser.series_name = live
            .as_ref()
            .and_then(|d| d.series.clone())
            .unwrap_or_default();
        self.digitiser.completed_series = restored;
        self.digitiser.live_position = None;
        self.digitiser.dataset = live;
        self.digitiser.selected = None;
        let mut msg = format!(
            "restored {n_points} point(s) in {n_series} series from saved digitisation {}",
            saved.artifact_id
        );
        if !keep_values {
            msg.push_str(
                "; the ranges differ from the saved ones, so every value was re-read \
                 from its saved pixel through the new calibration",
            );
        }
        if unplaced > 0 {
            msg.push_str(&format!(
                "; {unplaced} could not be placed on the image (kept by value only)"
            ));
        }
        if outside > 0 {
            msg.push_str(&format!(
                "; {outside} fall outside this crop -- was the figure turned or \
                 deskewed the first time? Go back and apply the same"
            ));
            self.set_error(msg);
        } else {
            self.set_status(msg);
        }
        // The points were placed through this calibration: it is the
        // figure's, so the axes come back locked (#421).
        self.digitiser.axes_locked = true;
        true
    }

    /// Lock the axes (GH issue #421): the reference lines stop responding
    /// to drags, and tracing and point editing become available.
    ///
    /// Refused, with the reason shown, while the calibration is incomplete —
    /// locking unusable axes would only move the error to the first point.
    /// If points already exist under a different calibration (the axes were
    /// unlocked and moved), each point with a pixel position is re-read
    /// through the new calibration, in every series on the figure: moving
    /// the axes means exactly that, and leaving the old values would let the
    /// lines on screen disagree with the numbers saved.
    pub(super) fn lock_axes(&mut self) {
        let cal = match self.calibration() {
            Ok(c) => c,
            Err(e) => {
                self.set_error(format!("cannot lock the axes yet: {e}"));
                return;
            }
        };
        let mut reread = 0usize;
        for d in self.digitiser.dataset.iter_mut().chain(self.digitiser.completed_series.iter_mut()) {
            if d.calibration == cal {
                continue;
            }
            d.calibration = cal;
            for p in &mut d.points {
                let (Some(px), Some(py)) = (p.x_px, p.y_px) else {
                    continue;
                };
                (p.x, p.y) = cal.point_at(px, py);
                let ((x_minus, x_plus), (y_minus, y_plus)) =
                    xy_uncertainty_interval(&cal, px, py, 0.5, 0.5);
                (p.x_minus, p.x_plus) = (x_minus, x_plus);
                (p.y_minus, p.y_plus) = (y_minus, y_plus);
                reread += 1;
            }
        }
        self.digitiser.axes_locked = true;
        self.digitiser.ref_dragging = None;
        self.digitiser.ref_dragging_corner = None;
        self.digitiser.para_dragging = None;
        self.set_status(if reread > 0 {
            format!(
                "axes locked — the calibration changed, so {reread} existing point(s) were \
                 re-read from their pixels through the new axes"
            )
        } else {
            "axes locked — draw the trace or place points".to_string()
        });
    }

    /// Unlock the axes to re-calibrate (GH issue #421). Tracing and point
    /// editing pause until they are locked again; if points exist, the
    /// message says that locking again re-reads them through the new axes.
    pub(super) fn unlock_axes(&mut self) {
        self.digitiser.axes_locked = false;
        self.digitiser.stroke.clear();
        self.digitiser.dragging = None;
        let has_points = self.digitiser.dataset.as_ref().is_some_and(|d| !d.points.is_empty())
            || !self.digitiser.completed_series.is_empty();
        self.set_status(if has_points {
            "axes unlocked — tracing and editing are paused. Moving the axes changes the \
             value of every existing point: they are re-read when you lock again"
        } else {
            "axes unlocked — drag the lines onto the axes, then lock them"
        });
    }

    pub fn load_image_from_raster(
        &mut self,
        raster: PlotRaster,
        provenance: Option<CropProvenance>,
    ) {
        self.set_raster(
            raster,
            "cropped from the PDF reader — drag the four reference lines into place, \
             fill their values"
                .to_string(),
        );

        if let Some(prov) = &provenance {
            self.digitiser.page = (prov.page_index + 1).to_string();
            if !prov.figure.is_empty() {
                self.digitiser.figure = prov.figure.clone();
            }
        }
        if let Some(active) = &self.active_paper {
            let citekey = active.session.citekey().to_string();
            self.digitiser.document_id = citekey.clone();
            if let Some(root) = self.home.root() {
                let (title, _author_year) = crate::mindmap::bib_display(root, &citekey);
                // `bib_display` falls back to the bare citekey when there is
                // no bibliography entry — don't duplicate that into
                // `document_title` too; leave it blank rather than showing
                // the same string twice.
                if title != citekey {
                    self.digitiser.document_title = title;
                }
            }
        }

        self.digitiser.crop_provenance = provenance;
    }

    /// Shared reset-to-a-new-image logic between [`Self::load_image`] and
    /// [`Self::load_image_from_raster`]: seed the four axis-reference lines
    /// at 10%/90% of the new image's extent (op-zfnh's persistent box,
    /// replacing the old one-click-per-line flow — a plot's axes are rarely
    /// at the very edge of the figure, so this typically starts closer to
    /// correct than "nothing set yet", and every line is immediately visible
    /// and draggable regardless), and clear any previous dataset/selection.
    pub(super) fn set_raster(&mut self, raster: PlotRaster, status: String) {
        // Remember the untouched crop; the setup form's turn/deskew are
        // re-derived from this, never stacked on their own output.
        self.digitiser.raster_original = Some(raster.clone());
        self.digitiser.applied_transform = (crate::digitiser::raster::Quarter::None, 0.0);
        let (w, h) = (raster.width() as f64, raster.height() as f64);
        self.digitiser.ref_px = [w * 0.1, w * 0.9, h * 0.9, h * 0.1].map(Some);
        // Parallelogram corners seeded the same 10%/90% inset as the
        // axis-aligned lines (op-vyb9) — starts as a plain rectangle, drag
        // any corner to skew it.
        self.digitiser.para_corners = [
            Some((w * 0.1, h * 0.1)), // top_left
            Some((w * 0.9, h * 0.1)), // top_right
            Some((w * 0.9, h * 0.9)), // bottom_right
            Some((w * 0.1, h * 0.9)), // bottom_left
        ];
        self.digitiser.para_dragging = None;
        self.digitiser.raster = Some(raster);
        self.digitiser.texture = None; // re-uploaded next frame
        self.digitiser.dataset = None;
        // A new image is a new figure; its predecessors' series belong to the
        // old one and must not follow it across.
        self.digitiser.completed_series.clear();
        self.digitiser.live_position = None;
        self.digitiser.hovered_series = None;
        self.digitiser.series_name.clear();
        self.digitiser.selected = None;
        self.digitiser.ref_dragging = None;
        self.digitiser.ref_dragging_corner = None;
        // A new figure has its own axes, not yet placed (#421).
        self.digitiser.axes_locked = false;
        self.digitiser.crop_provenance = None;
        self.set_status(status);
    }

    /// Build the calibration the four reference points/corners + values
    /// describe — [`CalibrationShape::AxisAligned`] or
    /// [`CalibrationShape::Parallelogram`] depending on
    /// `self.calibration_shape` (op-vyb9). Both branches reuse the same
    /// four `ref_val` text fields (X1/X2/Y1/Y2 — left/right/bottom/top data
    /// values), only the *pixel positions* they pair with differ (4 lines
    /// vs. 4 free corners).
    pub(super) fn calibration(&self) -> Result<PlotCalibration, String> {
        let val = |i: usize, what: &str| {
            self.digitiser.ref_val[i]
                .trim()
                .parse::<f64>()
                .map_err(|_| format!("{what} value {:?} is not a number", self.digitiser.ref_val[i]))
        };
        let scale = |log: bool| {
            if log {
                AxisScale::Logarithmic
            } else {
                AxisScale::Linear
            }
        };
        match self.digitiser.calibration_shape {
            CalibrationShape::AxisAligned => {
                let px = |i: usize, what: &str| {
                    self.digitiser.ref_px[i]
                        .ok_or_else(|| format!("{what} pixel not set — drag its line into place"))
                };
                let x = AxisCalibration::new(
                    scale(self.digitiser.x_log),
                    AxisRef {
                        pixel: px(0, "X1")?,
                        value: val(0, "X1")?,
                    },
                    AxisRef {
                        pixel: px(1, "X2")?,
                        value: val(1, "X2")?,
                    },
                )
                .map_err(|e| e.to_string())?;
                let y = AxisCalibration::new(
                    scale(self.digitiser.y_log),
                    AxisRef {
                        pixel: px(2, "Y1")?,
                        value: val(2, "Y1")?,
                    },
                    AxisRef {
                        pixel: px(3, "Y2")?,
                        value: val(3, "Y2")?,
                    },
                )
                .map_err(|e| e.to_string())?;
                Ok(PlotCalibration::AxisAligned { x, y })
            }
            CalibrationShape::Parallelogram => {
                let corner_labels = ["top-left", "top-right", "bottom-right", "bottom-left"];
                let corner = |i: usize| {
                    self.digitiser.para_corners[i].ok_or_else(|| {
                        format!("{} corner not set — drag it into place", corner_labels[i])
                    })
                };
                let pixel_corners = [corner(0)?, corner(1)?, corner(2)?, corner(3)?]
                    .map(|(x, y)| PixelPoint { x, y });
                // Reuse the AxisAligned fields' data-value meaning: X1/X2 are
                // the left/right x values, Y1/Y2 are the bottom/top y values
                // (see `ref_val`'s seeding in `set_raster` and the AxisAligned
                // branch above — Y1 pairs with the larger-row/bottom line,
                // Y2 with the smaller-row/top line).
                let p = ParallelogramCalibration::new(
                    pixel_corners,
                    scale(self.digitiser.x_log),
                    val(0, "X1 (left)")?,
                    val(1, "X2 (right)")?,
                    scale(self.digitiser.y_log),
                    val(3, "Y2 (top)")?,
                    val(2, "Y1 (bottom)")?,
                )
                .map_err(|e| e.to_string())?;
                Ok(PlotCalibration::Parallelogram(p))
            }
        }
    }

    pub(super) fn source(&self, raster: &PlotRaster) -> Result<FigureSource, String> {
        let mut s = FigureSource::new(self.digitiser.figure.clone()).map_err(|e| e.to_string())?;
        s.document_title =
            (!self.digitiser.document_title.trim().is_empty()).then(|| self.digitiser.document_title.clone());
        s.document_id = (!self.digitiser.document_id.trim().is_empty()).then(|| self.digitiser.document_id.clone());
        s.page = self.digitiser.page.trim().parse::<u32>().ok();
        s.notes = (!self.digitiser.notes.trim().is_empty()).then(|| self.digitiser.notes.clone());
        s.image_path = Some(self.digitiser.image_path.clone());
        s.image_sha256 = raster.source_sha256().map(str::to_string);
        Ok(s)
    }

    pub(super) fn operator_name(&self) -> String {
        let t = self.digitiser.operator.trim();
        if t.is_empty() {
            "unnamed operator".to_string()
        } else {
            t.to_string()
        }
    }

    /// The automatic pass: trace with the current calibration and tuning.
    /// Turn the stroke just drawn into points on the curve (#290).
    ///
    /// The maintainer's replacement for auto-trace: "i draw a line and it
    /// will be snapped to the curve after i let go of the mouse. the points
    /// will be placed 2 pixels apart." Every point goes in through
    /// [`Self::add_point`], the same path a hand-placed marker uses, so
    /// calibration, ordering and the dataset's review state behave exactly as
    /// they do for a point placed by double-click.
    ///
    /// The stroke is cleared whether or not anything came of it — a stroke
    /// that found no ink is a gesture the operator can simply repeat, not a
    /// state to be left in.
    pub(super) fn snap_drawn_stroke(&mut self) {
        let stroke = std::mem::take(&mut self.digitiser.stroke);
        if stroke.len() < 2 {
            return; // a stray click in draw mode, not a stroke
        }
        let Some(raster) = &self.digitiser.raster else {
            self.set_error("load an image first");
            return;
        };
        let config = crate::digitiser::trace::SnapConfig {
            selector: CurveSelector::DarkestBand {
                max_luminance: self.digitiser.threshold,
            },
            spacing_px: self.digitiser.snap_spacing,
            ..crate::digitiser::trace::SnapConfig::default()
        };
        let snapped = match crate::digitiser::trace::snap_stroke(raster, &stroke, &config) {
            Ok(points) => points,
            Err(e) => {
                self.set_error(e.to_string());
                return;
            }
        };
        if snapped.is_empty() {
            self.set_error(
                "nothing under that stroke looked like a curve — draw along the line, \
                 or raise the ink threshold",
            );
            return;
        }
        if self.digitiser.dataset.is_none() {
            self.start_empty();
        }
        let n = snapped.len();
        for p in snapped {
            self.add_point(p.x_px, p.y_px);
        }
        self.set_status(format!(
            "snapped {n} point(s) onto the curve, {} px apart",
            self.digitiser.snap_spacing
        ));
    }

    /// Keep the points of the freehand stroke just drawn (GitHub #2141).
    ///
    /// The stroke's own trajectory, simplified within
    /// `digitiser.freehand.tolerance_px` and resampled when asked
    /// ([`crate::digitiser::freehand::reconstruct`]), is appended to the
    /// series **in drawing order**, so a curve that doubles back keeps its
    /// shape. Nothing is snapped to the ink and nothing is fitted. The
    /// dataset's `digitised_by` gains [`FREEHAND_MARK`], which every export
    /// carries (the CSV's `# digitised_by:` line, the saved artifact's
    /// `[extraction]`, the JSON), so freehand-reconstructed data is never
    /// mistaken for numbers read off a table or placed point by point.
    pub(super) fn commit_freehand_stroke(&mut self) {
        let raw = std::mem::take(&mut self.digitiser.stroke);
        let settings = self.digitiser.freehand;
        let points = crate::digitiser::freehand::reconstruct(&raw, &settings);
        if points.len() < 2 {
            return; // a click, not a stroke
        }
        if self.digitiser.dataset.is_none() {
            self.start_empty();
            self.digitiser.mode = ClickMode::Freehand;
            if self.digitiser.dataset.is_none() {
                return; // start_empty has said why
            }
        }
        let stroke = self.next_stroke_number();
        for &(px, py) in &points {
            self.append_point(px, py, Some(stroke));
        }
        if let Some(d) = &mut self.digitiser.dataset {
            if !d.digitised_by.contains(FREEHAND_MARK) {
                d.digitised_by.push_str("; ");
                d.digitised_by.push_str(FREEHAND_MARK);
            }
        }
        self.set_status(format!(
            "freehand: kept {} point(s) of the {} drawn, within {} px of the stroke",
            points.len(),
            raw.len(),
            settings.tolerance_px
        ));
    }

    /// The number the next freehand stroke of the live series gets: one
    /// more than the highest it holds (1 for the first).
    pub(super) fn next_stroke_number(&self) -> u32 {
        self.digitiser
            .dataset
            .as_ref()
            .and_then(|d| d.points.iter().filter_map(|p| p.stroke).max())
            .map_or(1, |s| s + 1)
    }

    /// Append a point at the END of the series, in drawing order, as part
    /// of freehand stroke `stroke`; [`Self::add_point`] inserts by x instead.
    pub(super) fn append_point(&mut self, px: f64, py: f64, stroke: Option<u32>) {
        let Some(d) = &mut self.digitiser.dataset else {
            self.set_error("draw a stroke or Start empty first");
            return;
        };
        let idx = d.points.len();
        d.points.push(DigitisedPoint {
            x: 0.0,
            y: 0.0,
            x_minus: 0.0,
            x_plus: 0.0,
            y_minus: 0.0,
            y_plus: 0.0,
            x_px: Some(px),
            y_px: Some(py),
            origin: PointOrigin::HandPlaced { by: String::new() },
            stroke,
        });
        self.set_point_pixels(idx, px, py, true);
        self.mark_edited();
    }

    /// The runs of the live series that freehand strokes drew, in image
    /// pixels: consecutive points with the same stroke number. What the
    /// ink is drawn along; a point with no stroke has none.
    pub(super) fn freehand_runs(&self) -> Vec<Vec<(f64, f64)>> {
        let Some(d) = &self.digitiser.dataset else {
            return Vec::new();
        };
        let mut runs: Vec<Vec<(f64, f64)>> = Vec::new();
        let mut run: Vec<(f64, f64)> = Vec::new();
        for pair in d.points.windows(2) {
            let same_stroke = pair[0].stroke.is_some() && pair[0].stroke == pair[1].stroke;
            let linked = match (pair[0].x_px, pair[0].y_px, pair[1].x_px, pair[1].y_px) {
                (Some(ax), Some(ay), Some(bx), Some(by)) if same_stroke => Some(((ax, ay), (bx, by))),
                _ => None,
            };
            match linked {
                Some((a, b)) => {
                    if run.is_empty() {
                        run.push(a);
                    }
                    run.push(b);
                }
                None => {
                    if run.len() >= 2 {
                        runs.push(std::mem::take(&mut run));
                    }
                    run.clear();
                }
            }
        }
        if run.len() >= 2 {
            runs.push(run);
        }
        runs
    }

    /// Start an empty dataset from the calibration alone, for figures
    /// digitised entirely by hand-placed points.
    pub(super) fn start_empty(&mut self) {
        let Some(raster) = &self.digitiser.raster else {
            self.set_error("load an image first");
            return;
        };
        let cal = match self.calibration() {
            Ok(c) => c,
            Err(e) => {
                self.set_error(e);
                return;
            }
        };
        let source = match self.source(raster) {
            Ok(s) => s,
            Err(e) => {
                self.set_error(e);
                return;
            }
        };
        self.digitiser.dataset = Some(DigitisedDataset {
            schema_version: DATASET_SCHEMA_VERSION,
            source,
            calibration: cal,
            x_label: self.digitiser.x_label.clone(),
            y_label: self.digitiser.y_label.clone(),
            digitised_by: format!("{} via kovan (gui, hand-placed)", self.operator_name()),
            digitised_at: utc_now_iso8601(),
            trace: None,
            review: ReviewStatus::Unreviewed,
            series: (!self.digitiser.series_name.trim().is_empty())
                .then(|| self.digitiser.series_name.trim().to_string()),
            points: Vec::new(),
        });
        self.digitiser.selected = None;
        self.digitiser.mode = ClickMode::AddPoint;
        self.set_status("empty dataset started — click to place points");
    }

    /// Bank the series being traced and start the next one on the same axes.
    ///
    /// The new series inherits calibration, source and axis labels: they are
    /// properties of the *figure*, and re-deriving them would let two curves
    /// off one plot disagree about where its axes are. Only the points and
    /// the name are new.
    ///
    /// Refuses an unnamed series once there is more than one, and refuses a
    /// duplicate name. Two columns both called `""` -- or both called
    /// `"1600 degC"` -- are not something a reader can take apart later, and
    /// the export is the only place it would surface.
    pub(super) fn finish_series(&mut self) {
        let Some(current) = self.digitiser.dataset.clone() else {
            self.set_error("no series in progress");
            return;
        };
        if current.points.is_empty() {
            self.set_error("this series has no points yet");
            return;
        }
        let name = self.digitiser.series_name.trim().to_string();
        if name.is_empty() {
            self.set_error("name this series before adding another");
            return;
        }
        if self
            .digitiser.completed_series
            .iter()
            .any(|d| d.series.as_deref() == Some(name.as_str()))
        {
            self.set_error(format!("a series called {name:?} is already on this figure"));
            return;
        }

        let mut banked = current.clone();
        banked.series = Some(name);
        // Back into its own place in the saved order (it may have been
        // picked out of the middle to edit); the next curve goes last.
        let at = self.live_index();
        self.digitiser.completed_series.insert(at, banked);
        self.digitiser.live_position = None;

        // The next series: same figure, same axes, no points.
        let mut next = current;
        next.series = None;
        next.points.clear();
        next.review = ReviewStatus::Unreviewed;
        next.trace = None;
        next.digitised_at = utc_now_iso8601();
        // The mark describes how THIS series' points were made; the next
        // one earns it only by being drawn freehand.
        next.digitised_by = next.digitised_by.replace(&format!("; {FREEHAND_MARK}"), "");
        self.digitiser.dataset = Some(next);
        self.digitiser.series_name.clear();
        self.digitiser.selected = None;
        self.digitiser.mode = ClickMode::AddPoint;
        self.set_status(format!(
            "series banked ({} on this figure) — name and trace the next",
            self.digitiser.completed_series.len()
        ));
    }

    /// Every series on this figure in saved order: the finished ones, with
    /// the one in progress at its place (`live_position`, last by default)
    /// if it has any points.
    ///
    /// This is what the exporters and the canvas both read, so "what is on
    /// this figure" is answered in one place rather than each caller
    /// remembering that the live dataset is not in `completed_series`.
    pub(super) fn all_series(&self) -> Vec<&DigitisedDataset> {
        let mut out: Vec<&DigitisedDataset> = self.digitiser.completed_series.iter().collect();
        if let Some(d) = &self.digitiser.dataset {
            if !d.points.is_empty() {
                out.insert(self.live_index(), d);
            }
        }
        out
    }

    /// Any edit invalidates a recorded review.
    pub(super) fn mark_edited(&mut self) {
        if let Some(d) = &mut self.digitiser.dataset {
            if matches!(d.review, ReviewStatus::Reviewed { .. }) {
                d.review = ReviewStatus::Unreviewed;
                self.set_status("edited after review — status reset to UNREVIEWED");
            }
        }
    }

    pub(super) fn set_point_pixels(&mut self, idx: usize, px: f64, py: f64, hand_placed: bool) {
        let by = self.operator_name();
        let Some(d) = &mut self.digitiser.dataset else { return };
        let cal = d.calibration;
        let Some(p) = d.points.get_mut(idx) else {
            return;
        };
        p.x_px = Some(px);
        p.y_px = Some(py);
        (p.x, p.y) = cal.point_at(px, py);
        let ((x_minus, x_plus), (y_minus, y_plus)) =
            xy_uncertainty_interval(&cal, px, py, 0.5, 0.5);
        (p.x_minus, p.x_plus) = (x_minus, x_plus);
        (p.y_minus, p.y_plus) = (y_minus, y_plus);
        p.origin = if hand_placed || matches!(p.origin, PointOrigin::HandPlaced { .. }) {
            PointOrigin::HandPlaced { by }
        } else {
            PointOrigin::HandCorrected { by }
        };
    }

    pub(super) fn add_point(&mut self, px: f64, py: f64) {
        let Some(d) = &mut self.digitiser.dataset else {
            self.set_error("run the auto pass or Start empty first");
            return;
        };
        let idx = d
            .points
            .iter()
            .position(|p| p.x_px.unwrap_or(f64::MAX) > px)
            .unwrap_or(d.points.len());
        d.points.insert(
            idx,
            DigitisedPoint {
                x: 0.0,
                y: 0.0,
                x_minus: 0.0,
                x_plus: 0.0,
                y_minus: 0.0,
                y_plus: 0.0,
                x_px: Some(px),
                y_px: Some(py),
                origin: PointOrigin::HandPlaced { by: String::new() },
                stroke: None,
            },
        );
        self.set_point_pixels(idx, px, py, true);
        self.digitiser.selected = Some(idx);
        self.mark_edited();
    }

    /// Remove the point nearest `(px, py)` in image pixels, if one lies
    /// within `max_px`. Shared by the Eraser mode and right-drag in Draw
    /// trace, and it goes through [`Self::delete_selected`] like the
    /// right-click does, so every way of erasing has one set of provenance
    /// and review-status side effects. Returns whether a point went.
    pub(super) fn erase_near(&mut self, px: f64, py: f64, max_px: f64) -> bool {
        match self.nearest_point(px, py, max_px) {
            Some(i) => {
                self.digitiser.selected = Some(i);
                self.delete_selected();
                true
            }
            None => false,
        }
    }

    pub(super) fn delete_selected(&mut self) {
        let Some(i) = self.digitiser.selected else { return };
        if let Some(d) = &mut self.digitiser.dataset {
            if i < d.points.len() {
                let gone = d.points.remove(i);
                // #2141: erasing inside a freehand stroke splits it, so the
                // ink never bridges the gap: the rest of the stroke after
                // the erased point becomes a stroke of its own.
                let before = i.checked_sub(1).and_then(|k| d.points.get(k)).and_then(|p| p.stroke);
                if let (Some(s), Some(b)) = (gone.stroke, before) {
                    if b == s && d.points.get(i).and_then(|p| p.stroke) == Some(s) {
                        let fresh = d.points.iter().filter_map(|p| p.stroke).max().map_or(1, |m| m + 1);
                        for p in d.points[i..].iter_mut() {
                            if p.stroke != Some(s) {
                                break;
                            }
                            p.stroke = Some(fresh);
                        }
                    }
                }
                self.digitiser.selected = None;
                self.mark_edited();
                self.set_status("point deleted");
            }
        }
    }

    /// Remove every marker, keeping the calibration/provenance already
    /// entered — op-8ixa's "clear all markers button".
    pub(super) fn clear_all_points(&mut self) {
        if let Some(d) = &mut self.digitiser.dataset {
            let n = d.points.len();
            d.points.clear();
            self.digitiser.selected = None;
            self.mark_edited();
            self.set_status(format!("cleared {n} marker(s)"));
        }
    }

    pub(super) fn save(&mut self, reviewed: bool) {
        if self.digitiser.dataset.is_none() {
            self.set_error("nothing to export");
            return;
        }
        // No destination yet — ask for one rather than erroring, and finish
        // the export when the picker hands a path back (maintainer,
        // 2026-09-02). Checked *before* recording the review so the review
        // is not stamped by an export that never happened.
        if self.digitiser.json_out.trim().is_empty() {
            self.digitiser.pending_export = Some(reviewed);
            self.open_picker(FileDialogTarget::JsonExport);
            return;
        }
        if reviewed {
            let by = self.operator_name();
            if let Some(d) = &mut self.digitiser.dataset {
                d.record_review(by, utc_now_iso8601(), ReviewInterface::Gui);
            }
        }
        let Some(d) = &self.digitiser.dataset else {
            self.set_error("nothing to export");
            return;
        };
        if let Err(e) = d.write_json(std::path::Path::new(self.digitiser.json_out.trim())) {
            self.set_error(e.to_string());
            return;
        }
        let mut saved = format!("saved {}", self.digitiser.json_out.trim());
        if !self.digitiser.csv_out.trim().is_empty() {
            let path = std::path::Path::new(self.digitiser.csv_out.trim());
            // Same rule as the markdown path: the CSV comes from
            // `all_series()`, never from a possibly-emptied live `dataset`.
            let result = {
                let series = self.all_series();
                match series.len() {
                    0 => Err("no points traced yet — nothing to export".to_string()),
                    1 => series[0].write_csv(path).map_err(|e| e.to_string()),
                    // Every curve in one file: exporting a multi-series
                    // figure and silently getting one would be the worst
                    // kind of quiet data loss.
                    _ => std::fs::write(path, DigitisedDataset::many_to_csv_data_only(&series))
                        .map_err(|e| e.to_string()),
                }
            };
            match result {
                Ok(()) => saved.push_str(&format!(" and {}", self.digitiser.csv_out.trim())),
                Err(e) => {
                    self.set_error(format!("json saved, csv failed: {e}"));
                    return;
                }
            }
        }
        self.set_status(saved);
    }

    /// Append this dataset's CSV into the active paper's own canonical
    /// Markdown when one is open (`op-bd8p`, mirroring `pdf_reader.rs`'s
    /// `save_annotations_into_project`/op-q1qj: activation already resolved
    /// which paper and root this crop belongs to, so there is nothing left
    /// to ask). ~~Falling back to the manual `project_root`/
    /// `project_markdown_rel` fields + `project::append_to_section` when no
    /// paper is active (op-96am's original design).~~ **CORRECTED 2026-09-22**: those fields are
    /// gone (the Kovan folder comes from setup, a paper's Markdown from
    /// ingest); with no paper open this reports that the PDF must be
    /// ingested first.
    ///
    /// Distinct from [`Self::save`], which writes a standalone JSON/CSV
    /// file wherever asked — this instead folds the CSV into an existing
    /// document's markdown, keeping the JSON/CSV export path available
    /// unchanged alongside it (op-x9qn's "CSV auto-saves into markdown, but
    /// retain csv export capability").
    ///
    /// Returns whether the artifact was written (the caller's cue to leave
    /// the digitiser — see [`Self::save_into_project_then_read`]).
    pub(super) fn save_into_project(&mut self) -> bool {
        let Some(d) = &self.digitiser.dataset else {
            self.set_error("nothing to save");
            return false;
        };
        let title = self.digitiser.figure.trim();
        let title = if title.is_empty() {
            "Digitised graph"
        } else {
            title
        }
        .to_string();
        // One artifact carries every series on the figure. With a single
        // curve this is byte-identical to what it always wrote; with several
        // it gains a leading `series` column (see
        // `DigitisedDataset::many_to_csv_data_only` on why it is long-form
        // and not one column per curve).
        // One artifact, one ```csv fence per curve, delimited by `###`
        // sentinels (maintainer, 2026-09-24). A single curve keeps the plain
        // body it has always had -- byte-identical -- so nothing that reads
        // an existing artifact changes.
        // Read the CSV from `all_series()`, never from the live `dataset`.
        // Banking a curve moves its points out of `dataset` and leaves that
        // empty, so the single-series branch used to render the EMPTY live
        // buffer and save a header row with no data -- reported as "the csv
        // turns up blank" (maintainer, 2026-09-24).
        let csv_body = {
            let series = self.all_series();
            match series.len() {
                0 => None,
                1 => Some(crate::artifact::render_csv_body(
                    &series[0].to_csv_data_only(),
                )),
                _ => {
                    // The curve being traced is named in the name box, not
                    // in its `series` field (that is only set when a curve is
                    // banked), so saving without banking it first used to
                    // write it as `series-N` and drop the typed name --
                    // found by the edit-digitisation round trip, 2026-09-28.
                    // The name box wins for the live curve, so a rename of a
                    // restored or re-selected series is what gets saved.
                    let blocks: Vec<crate::artifact::SeriesBlock> = self
                        .named_series_csv()
                        .into_iter()
                        .map(|(name, csv)| crate::artifact::SeriesBlock { name, csv })
                        .collect();
                    Some(crate::artifact::render_multi_series_body(&blocks))
                }
            }
        };
        // Saving nothing is an error, not a silent empty artifact. A blank
        // CSV in a paper's markdown looks like a digitisation that found no
        // data, which is a very different claim from "not traced yet".
        let Some(csv_body) = csv_body else {
            self.set_error("no points traced yet — nothing to save");
            return false;
        };

        // GH issue #35 2026-09-02: save the CSV as a real `[kovan]`
        // artifact (so the page-context panel can re-open it), replacing the
        // source block in place on a re-digitise.
        // The freehand record covers every series on the figure, in the
        // order they are saved (#2142), or is absent when none was drawn.
        let mut extraction = d.extraction("manual_digitisation", None);
        let records: Vec<String> = self
            .all_series()
            .iter()
            .map(|s| s.freehand_record().unwrap_or_default())
            .collect();
        extraction.freehand = records.iter().any(|r| !r.is_empty()).then_some(records);
        if let Some(active) = self.active_paper.as_mut() {
            let prov = self.digitiser.crop_provenance.clone();
            let anchor = prov.as_ref().map(|p| crate::artifact::SourceAnchor {
                page: Some((p.page_index + 1) as u32),
                pages: None,
                region: p.region(),
            });
            let replace_id = prov.as_ref().and_then(|p| p.source_artifact_id.clone());
            let citekey = active.session.citekey().to_string();
            let result: Result<(String, String), String> = crate::classify::save_digitised_csv(
                &mut active.session,
                crate::artifact::ArtifactKind::DigitisedGraph,
                &title,
                anchor,
                Some(extraction),
                replace_id.as_deref(),
                &csv_body,
            )
            .map_err(|e| e.to_string())
            .and_then(|artifact| {
                let id = artifact.id().to_string();
                active
                    .session
                    .save_document()
                    .map(|()| (id, format!("saved into {citekey}'s notes")))
                    .map_err(|e| e.to_string())
            });
            return match result {
                Ok((id, m)) => {
                    // #2104: then link it to what the annotation form said
                    // it is important for.
                    let link = prov.as_ref().and_then(|p| p.important_for.clone());
                    let m = match self.link_digitisation(link, &id) {
                        Some(linked) => format!("{m}; {linked}"),
                        None => m,
                    };
                    self.set_status(m);
                    true
                }
                Err(e) => {
                    self.set_error(e);
                    false
                }
            };
        }

        self.set_error("no paper open: ingest this PDF (or open its paper from the Wiki, Bibliography or Mindmap) so this saves into its notes");
        false
    }

    /// The "Save CSV into project markdown" button: save, and on success go
    /// back to the PDF reader -- the figure is finished, exactly as the table
    /// digitiser's Save returns there (maintainer, 2026-09-28: "save csv into
    /// project markdown should also move us into the pdf reader"). A failed
    /// save (no points, no paper open, a write error) stays in the digitiser
    /// with its error showing, since that is where it gets fixed.
    pub(super) fn save_into_project_then_read(&mut self) {
        if self.save_into_project() {
            self.view = View::PdfReader;
        }
    }

    /// Nearest point (index) to image-pixel position, within `max_px`.
    pub(super) fn nearest_point(&self, px: f64, py: f64, max_px: f64) -> Option<usize> {
        let d = self.digitiser.dataset.as_ref()?;
        let mut best: Option<(usize, f64)> = None;
        for (i, p) in d.points.iter().enumerate() {
            let (Some(x), Some(y)) = (p.x_px, p.y_px) else {
                continue;
            };
            let dist = ((x - px).r_powi(2) + (y - py).r_powi(2)).sqrt();
            if dist <= max_px && best.is_none_or(|(_, bd)| dist < bd) {
                best = Some((i, dist));
            }
        }
        best.map(|(i, _)| i)
    }

    pub(super) fn side_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("kovan — graph digitiser");
        // op-fueb: duplicate any failure at the very TOP of the panel, in a
        // coloured frame — the plain status label at the bottom (kept below,
        // for continuity) sits past four sections' worth of scrolling and is
        // easy to miss entirely, which is exactly what made an incomplete
        // calibration look like "Auto-trace" was silently doing nothing.
        if self.message_is_error {
            egui::Frame::new()
                .fill(Color32::from_rgb(120, 30, 30))
                .inner_margin(6.0)
                .show(ui, |ui| {
                    ui.colored_label(Color32::WHITE, format!("⚠ {}", self.message));
                });
            ui.separator();
        }
        ui.horizontal(|ui| {
            ui.label("image:");
            ui.text_edit_singleline(&mut self.digitiser.image_path);
        });
        ui.horizontal(|ui| {
            if ui.button("Load image").clicked() {
                let p = self.digitiser.image_path.clone();
                self.load_image(&p);
            }
            if ui.button("Browse…").clicked() {
                self.open_picker(FileDialogTarget::Image);
            }
        });
        ui.add(
            egui::Slider::new(
                &mut self.digitiser.zoom,
                digitiser_state::DIGITISER_ZOOM_MIN..=digitiser_state::DIGITISER_ZOOM_MAX,
            )
            .text("zoom"),
        )
        .on_hover_text("or Ctrl + mouse wheel over the image");
        ui.separator();

        ui.label("1. Calibration shape (op-vyb9):");
        // #421: the calibration is edited only while unlocked; locked, it is
        // shown but greyed out, so neither a drag nor a stray keystroke in a
        // value field can move the axes under existing points.
        ui.scope(|ui| {
            if self.digitiser.axes_locked {
                ui.disable();
            }
            ui.horizontal(|ui| {
                ui.selectable_value(
                    &mut self.digitiser.calibration_shape,
                    CalibrationShape::AxisAligned,
                    "Rectangle",
                );
                ui.selectable_value(
                    &mut self.digitiser.calibration_shape,
                    CalibrationShape::Parallelogram,
                    "Parallelogram",
                );
        });
        match self.digitiser.calibration_shape {
            CalibrationShape::AxisAligned => {
                ui.label(super::theme::supporting("Drag the 4 lines on the image into place, then type what each is worth:"));
            }
            CalibrationShape::Parallelogram => {
                ui.label(super::theme::supporting(
                    "Drag the 4 corners on the image into place (for a plot photographed \
                     or scanned at an angle), then type what each edge is worth:",
                ));
            }
        }
        let labels = match self.digitiser.calibration_shape {
            CalibrationShape::AxisAligned => ["X1 (column)", "X2 (column)", "Y1 (row)", "Y2 (row)"],
            CalibrationShape::Parallelogram => {
                ["X1 (left)", "X2 (right)", "Y1 (bottom)", "Y2 (top)"]
            }
        };
        for i in 0..4 {
            ui.horizontal(|ui| {
                ui.label(labels[i]);
                let px_label = match self.digitiser.calibration_shape {
                    CalibrationShape::AxisAligned => self.digitiser.ref_px[i].map(|p| format!("px {p:.0}")),
                    CalibrationShape::Parallelogram => {
                        self.digitiser.para_corners[i].map(|(x, y)| format!("px ({x:.0}, {y:.0})"))
                    }
                };
                ui.label(px_label.unwrap_or_else(|| "px —".to_string()));
                ui.label("=");
                ui.add(egui::TextEdit::singleline(&mut self.digitiser.ref_val[i]).desired_width(70.0));
                // op-fueb: live per-field validity, so an empty/unparseable
                // value is visible the moment it's wrong rather than only
                // after clicking Auto-trace and hunting for the error.
                if self.digitiser.ref_val[i].trim().parse::<f64>().is_ok() {
                    ui.colored_label(Color32::from_rgb(90, 200, 90), "✓");
                } else if self.digitiser.ref_val[i].trim().is_empty() {
                    ui.colored_label(Color32::from_rgb(230, 160, 60), "not set");
                } else {
                    ui.colored_label(Color32::from_rgb(230, 90, 90), "not a number");
                }
            });
        }
        ui.checkbox(&mut self.digitiser.x_log, "x axis logarithmic");
        ui.checkbox(&mut self.digitiser.y_log, "y axis logarithmic");
        });
        ui.horizontal(|ui| {
            if self.digitiser.axes_locked {
                if ui
                    .button("\u{1F513} Unlock axes")
                    .on_hover_text("move the axes again; tracing and editing pause until you re-lock")
                    .clicked()
                {
                    self.unlock_axes();
                }
                ui.colored_label(Color32::from_rgb(90, 200, 90), "\u{1F512} axes locked");
            } else {
                if ui
                    .button("\u{1F512} Lock axes")
                    .on_hover_text(
                        "fix the calibration so the lines cannot be dragged by accident; \
                         tracing and point editing unlock once the axes are locked",
                    )
                    .clicked()
                {
                    self.lock_axes();
                }
                ui.colored_label(
                    Color32::from_rgb(230, 160, 60),
                    "lock the axes before tracing",
                );
            }
        });
        ui.separator();

        // #421: steps 2 and 3 are unavailable until the axes are locked.
        ui.scope(|ui| {
            if !self.digitiser.axes_locked {
                ui.disable();
            }

            // #290: ~~"2. Automatic pass"~~ — the automatic column scan and its
            // strategy/step controls are gone from this panel (maintainer,
            // 2026-09-23: "we won't do auto-trace anymore"). `trace_curve` and
            // `auto.rs` remain for `kovan-cli digitise`, which is a different
            // surface and was not part of that decision.
            ui.label("2. Trace the curve:");
            ui.add(egui::Slider::new(&mut self.digitiser.threshold, 1..=254).text("ink threshold"));
            ui.add(
                egui::Slider::new(&mut self.digitiser.snap_spacing, 1.0..=20.0)
                    .text("point spacing (px)")
                    .step_by(1.0),
            )
            .on_hover_text("distance between points along the stroke you draw");
            ui.horizontal(|ui| {
                if ui
                    .selectable_label(self.digitiser.mode == ClickMode::DrawTrace, "\u{270F} Draw trace")
                    .on_hover_text(
                        "hold the left button and draw along the curve; let go and the \
                         stroke snaps onto it. Hold the right button and drag to erase",
                    )
                    .clicked()
                {
                    self.digitiser.mode = ClickMode::DrawTrace;
                    if self.digitiser.dataset.is_none() {
                        self.start_empty();
                    }
                }
                if ui
                    .selectable_label(self.digitiser.mode == ClickMode::Freehand, "Freehand")
                    .on_hover_text(
                        "draw over the curve with a pen; the points are the path you draw, \
                         with no snapping. Hold the right button and drag to erase",
                    )
                    .clicked()
                {
                    if self.digitiser.dataset.is_none() {
                        self.start_empty();
                    }
                    self.digitiser.mode = ClickMode::Freehand;
                }
                if ui.button("Start empty (hand-place)").clicked() {
                    self.start_empty();
                }
            });
            if self.digitiser.mode == ClickMode::Freehand {
                self.freehand_controls(ui);
            }
        ui.separator();

        ui.label("3. Verify & correct:");
        // Wraps (#2141): with Freehand added the row no longer fits a
        // narrow side panel, and a clipped Delete is a lost control.
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.digitiser.mode, ClickMode::EditPoints, "Edit/drag");
            ui.selectable_value(&mut self.digitiser.mode, ClickMode::AddPoint, "Add points");
            ui.selectable_value(&mut self.digitiser.mode, ClickMode::DrawTrace, "\u{270F} Draw trace");
            ui.selectable_value(&mut self.digitiser.mode, ClickMode::Freehand, "Freehand");
            ui.selectable_value(&mut self.digitiser.mode, ClickMode::Erase, "\u{1F9FD} Eraser")
                .on_hover_text(
                    "click or drag over points to remove them; right-click still \
                     removes the nearest point in any mode",
                );
            if ui.button("Delete selected").clicked() {
                self.delete_selected();
            }
            if ui.button("Clear all").clicked() {
                self.clear_all_points();
            }
        });
        ui.label(super::theme::supporting(
            "double-click adds a marker (Add points mode) · right-click removes the nearest one",
        ));
        });
        ui.separator();

        // A figure routinely carries several curves against one pair of axes
        // (maintainer, 2026-09-24). They share calibration, source and labels
        // -- only the points and the name differ -- so banking one and
        // starting the next keeps all of that rather than re-deriving it.
        ui.label("Series on this figure:");
        ui.horizontal(|ui| {
            ui.label("name");
            ui.add(
                egui::TextEdit::singleline(&mut self.digitiser.series_name)
                    .hint_text("e.g. 235U thermal")
                    .desired_width(160.0),
            );
            if ui
                .button("\u{2795} Bank & start next")
                .on_hover_text("store this curve under its name and begin another on the same axes")
                .clicked()
            {
                self.finish_series();
            }
        });
        // A re-opened saved digitisation whose record has no pixels to place
        // its points by (a parallelogram): they wait for the operator's
        // calibration rather than for a guess.
        if let Some(saved) = self.digitiser.pending_restore.clone() {
            let n: usize = saved.series.iter().map(|s| s.points.len()).sum();
            if ui
                .button(format!("\u{21BA} Restore saved points ({n})"))
                .on_hover_text(
                    "place the saved digitisation's points through the calibration \
                     as it is now -- drag it onto the axes first; the values are kept \
                     exactly as saved",
                )
                .clicked()
                && self.restore_saved_series(&saved)
            {
                self.digitiser.pending_restore = None;
            }
        }
        // Maintainer, 2026-09-28: pick any banked series to view/edit it.
        self.series_picker_ui(ui);
        if !self.digitiser.completed_series.is_empty() {
            if ui
                .button("\u{21A9} Drop last banked series")
                .on_hover_text("remove the last banked curve (in saved order) from this figure")
                .clicked()
            {
                if let Some(d) = self.digitiser.completed_series.pop() {
                    let name = d.series.clone().unwrap_or_default();
                    self.set_status(format!("dropped series {name:?}"));
                }
            }
        }
        ui.separator();

        ui.label("4. Provenance (required to export):");
        let field = |ui: &mut egui::Ui, name: &str, s: &mut String| {
            ui.horizontal(|ui| {
                ui.label(name);
                ui.text_edit_singleline(s);
            });
        };
        // op-5ecn: hover tooltips on the fields the maintainer asked what they
        // mean — figure, document title/id, page, operator. Each tooltip sits
        // on the field's own label via `.on_hover_text`, not a separate `?`
        // icon, so there is nothing extra to click.
        let field_tip = |ui: &mut egui::Ui, name: &str, tip: &str, s: &mut String| {
            ui.horizontal(|ui| {
                ui.label(name).on_hover_text(tip);
                ui.text_edit_singleline(s);
            });
        };
        field_tip(
            ui,
            "figure*",
            "The figure's own identifier/caption in the source document \
             (e.g. \"Figure 4\" or \"Fig. 4.2\") — becomes FigureSource::figure. \
             Required: every dataset must say which figure it came from.",
            &mut self.digitiser.figure,
        );
        field_tip(
            ui,
            "document title",
            "Title of the document the figure was taken from, for provenance \
             cross-reference — optional, but strongly recommended when the \
             figure isn't self-explanatory.",
            &mut self.digitiser.document_title,
        );
        field_tip(
            ui,
            "document id",
            "This document's identifier in the kovan-literature archive \
             (e.g. its BibTeX key or KovanDocument id) — lets a reader trace \
             the digitised dataset back to its source document via `kovan lit`.",
            &mut self.digitiser.document_id,
        );
        field_tip(
            ui,
            "page",
            "Page number the figure appears on in the source document.",
            &mut self.digitiser.page,
        );
        field(ui, "x label", &mut self.digitiser.x_label);
        field(ui, "y label", &mut self.digitiser.y_label);
        field(ui, "notes", &mut self.digitiser.notes);
        field_tip(
            ui,
            "your name*",
            "Recorded on every hand-placed/corrected point and on the review \
             record (a KOVAN dataset can only be marked Reviewed by a human \
             — see this crate's dogfooding rule); an edit after review resets \
             the dataset back to Unreviewed. Required: every dataset must say \
             who digitised it. Pre-filled from your OS login name where \
             available — feel free to change it.",
            &mut self.digitiser.operator,
        );
        ui.separator();

        // Saving into the paper's own notes is the normal destination, so it
        // comes before the standalone file export (maintainer, 2026-09-02).
        ui.label("5. Save into project markdown:");
        // op-bd8p: an active paper already tells us exactly where this
        // belongs -- no manual project root/markdown path to fill in (those
        // fields were removed 2026-09-22).
        match self
            .active_paper
            .as_ref()
            .map(|p| p.session.citekey().to_string())
        {
            Some(citekey) => {
                ui.label(format!("saving into {citekey}'s notes"));
            }
            None => {
                ui.label("no paper open: ingest the PDF to save into its notes");
            }
        }
        if let Some(prov) = &self.digitiser.crop_provenance {
            ui.label(format!(
                "from PDF reader: page {}, bbox [{:.0}, {:.0}, {:.0}, {:.0}], {}",
                prov.page_index + 1,
                prov.min.x,
                prov.min.y,
                prov.max.x,
                prov.max.y,
                prov.author
            ));
        } else {
            ui.label(super::theme::supporting("(no PDF-reader crop provenance for this image)"));
        }
        if ui.button("Save CSV into project markdown").clicked() {
            self.save_into_project_then_read();
        }

        ui.separator();
        ui.label("6. Export to file:");
        // op-jtna: a "Browse…" button beside each export path, using the same
        // shared FileDialog (in save-file mode) rather than only a typed
        // path. Written inline rather than as a `field`-style closure because
        // it needs `&mut self` (to stash which target the dialog is for) at
        // the same time as `&mut self.json_out`/`&mut self.csv_out` — two
        // disjoint-field closure arguments the borrow checker can't verify
        // through a shared helper.
        let mut open_json_picker = false;
        ui.horizontal(|ui| {
            ui.label("json path");
            ui.text_edit_singleline(&mut self.digitiser.json_out);
            open_json_picker = ui.button("Browse…").clicked();
        });
        if open_json_picker {
            self.open_picker(FileDialogTarget::JsonExport);
        }
        let mut open_csv_picker = false;
        ui.horizontal(|ui| {
            ui.label("csv path");
            ui.text_edit_singleline(&mut self.digitiser.csv_out);
            open_csv_picker = ui.button("Browse…").clicked();
        });
        if open_csv_picker {
            self.open_picker(FileDialogTarget::CsvExport);
        }
        ui.horizontal(|ui| {
            // With no path set these open the picker and finish the export
            // once a path comes back (maintainer, 2026-09-02) — an empty
            // path is a missing answer, not an error.
            if ui.button("Export (unreviewed)").clicked() {
                self.save(false);
            }
            if ui.button("Mark reviewed + export").clicked() {
                self.save(true);
            }
        });
        if let Some(d) = &self.digitiser.dataset {
            // A review shows only when there IS one. An "UNREVIEWED" badge
            // was stale: every point here is hand-placed and there is no AI
            // review step for it to be pending on (maintainer, 2026-09-24).
            let review = match &d.review {
                ReviewStatus::Unreviewed => String::new(),
                ReviewStatus::Reviewed { by, at, .. } => {
                    format!(" · reviewed by {by} at {at}")
                }
            };
            ui.label(format!("{} points{review}", d.points.len()));
            if let Some(i) = self.digitiser.selected {
                if let Some(p) = d.points.get(i) {
                    ui.label(format!(
                        "sel: x={:.6e} y={:.6e} (+{:.1e}/-{:.1e})",
                        p.x, p.y, p.y_plus, p.y_minus
                    ));
                }
            }
        }
        ui.separator();
        ui.label(&self.message);
    }

    /// Freehand mode's settings (GitHub #2141): the pen, which is display
    /// only, and how a stroke becomes points. GUI drawing code: reached by
    /// `a_freehand_stroke_keeps_its_path_and_draws_as_ink`'s frames.
    pub(super) fn freehand_controls(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label("pen");
            ui.color_edit_button_srgba(&mut self.digitiser.pen.colour)
                .on_hover_text("ink colour (display only)");
            ui.add(egui::Slider::new(&mut self.digitiser.pen.width, 1.0..=8.0).text("width"));
            ui.checkbox(&mut self.digitiser.pen.smooth, "smooth the drawn line")
                .on_hover_text("smooths the ink you see; the points are never smoothed");
        });
        ui.add(
            egui::Slider::new(&mut self.digitiser.freehand.tolerance_px, 0.1..=3.0)
                .text("tolerance (px)"),
        )
        .on_hover_text(
            "every point you draw stays within this distance of the points kept; \
             0.5 px is the reading uncertainty of a placed point",
        );
        ui.horizontal_wrapped(|ui| {
            let mut resample = self.digitiser.freehand.resample_px.is_some();
            if ui
                .checkbox(&mut resample, "also add points every")
                .on_hover_text("points along the kept path at this spacing; every bend and extremum stays")
                .changed()
            {
                self.digitiser.freehand.resample_px = resample.then_some(self.digitiser.snap_spacing);
            }
            if let Some(spacing) = &mut self.digitiser.freehand.resample_px {
                ui.add(egui::Slider::new(spacing, 1.0..=20.0).text("px"));
            }
        });
        ui.label(super::theme::supporting(
            "the points are the path you draw, kept within the tolerance · right-drag erases",
        ));
    }

    pub(super) fn image_panel(&mut self, ui: &mut egui::Ui) {
        let Some(raster) = &self.digitiser.raster else {
            ui.centered_and_justified(|ui| {
                ui.label("no image loaded");
            });
            return;
        };
        // Upload texture on first frame after load — shares its
        // PlotRaster-to-ColorImage conversion with the PDF reader's own
        // image-viewing path (op-wojr) via `raster_to_color_image`.
        if self.digitiser.texture.is_none() {
            let img = pdf_reader::raster_to_color_image(raster);
            self.digitiser.texture = Some(ui.ctx().load_texture("plot", img, TextureOptions::NEAREST));
        }
        let texture = self.digitiser.texture.as_ref().expect("just set").clone();
        let (raster_w, raster_h) = (raster.width() as f32, raster.height() as f32);

        // Ctrl + mouse wheel (and a pinch) zooms about the cursor while the
        // pointer is over the image panel (2026-12-18).
        let viewport = ui.available_rect_before_wrap();
        let mut set_offset = None;
        if let Some(cursor) = ui.ctx().pointer_hover_pos().filter(|p| viewport.contains(*p)) {
            let factor = ui.input(|i| i.zoom_delta());
            if (factor - 1.0).abs() > 1e-4 {
                let (z, off) = digitiser_state::zoom_about_cursor(
                    self.digitiser.zoom,
                    factor,
                    self.digitiser.scroll_offset,
                    cursor - viewport.min,
                );
                self.digitiser.zoom = z;
                set_offset = Some(off);
            }
        }
        let size = Vec2::new(raster_w * self.digitiser.zoom, raster_h * self.digitiser.zoom);
        let zoom = self.digitiser.zoom;
        let mut area = egui::ScrollArea::both();
        if let Some(off) = set_offset {
            area = area.scroll_offset(off);
        }
        let output = area.show(ui, |ui| {
            let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
            let painter = ui.painter_at(rect);
            painter.image(
                texture.id(),
                rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );

            let to_image = move |pos: Pos2| -> (f64, f64) {
                (
                    ((pos.x - rect.min.x) / zoom) as f64,
                    ((pos.y - rect.min.y) / zoom) as f64,
                )
            };
            let to_screen = move |px: f64, py: f64| -> Pos2 {
                Pos2::new(rect.min.x + px as f32 * zoom, rect.min.y + py as f32 * zoom)
            };

            // --- interactions ---
            // op-zfnh: hit-test the four persistent reference lines — column
            // position for the two x lines (indices 0/1), row position for
            // the two y lines (indices 2/3) — within a fixed *screen*-space
            // tolerance (matches the point-drag tolerances below, which are
            // already written as `N / zoom` image-space to hold N screen px
            // at any zoom level).
            let ref_tol = 6.0 / zoom as f64;
            fn hit_ref_line(
                ref_px: &[Option<f64>; 4],
                tol: f64,
                px: f64,
                py: f64,
            ) -> Option<usize> {
                for (i, coord) in [px, px, py, py].into_iter().enumerate() {
                    if let Some(r) = ref_px[i] {
                        if (coord - r).abs() < tol {
                            return Some(i);
                        }
                    }
                }
                None
            }
            // Corner hit test — a slightly larger tolerance than a bare line,
            // since a corner is a single point the pointer has to land near
            // in both axes at once, not a whole line's length.
            let corner_tol = 8.0 / zoom as f64;
            fn hit_ref_corner(
                ref_px: &[Option<f64>; 4],
                tol: f64,
                px: f64,
                py: f64,
            ) -> Option<(usize, usize)> {
                for xi in 0..2 {
                    for yi in 2..4 {
                        if let (Some(rx), Some(ry)) = (ref_px[xi], ref_px[yi]) {
                            if (px - rx).abs() < tol && (py - ry).abs() < tol {
                                return Some((xi, yi));
                            }
                        }
                    }
                }
                None
            }

            // op-8ixa: right-click removes the nearest marker under the
            // cursor regardless of mode (graphReader precedent), checked
            // before the mode-dispatched left-click handling below so a
            // stray left click from the same gesture can't also fire.
            // #421: every point gesture below needs locked axes; the
            // reference-line drags need them unlocked. One flag, read once.
            let points_live = self.digitiser.axes_locked;
            if points_live && response.secondary_clicked() {
                if let Some(pos) = response.interact_pointer_pos() {
                    let (px, py) = to_image(pos);
                    if let Some(i) = self.nearest_point(px, py, 12.0 / zoom as f64) {
                        self.digitiser.selected = Some(i);
                        self.delete_selected();
                    }
                }
            }
            // Eraser mode (gh:#277): a plain left click removes the nearest
            // point, and a drag sweeps a run of them out in one gesture.
            // `dragged()` rather than `drag_started()` so holding the button
            // down and moving keeps erasing, which is the whole reason the
            // mode is worth having over the per-point right-click.
            if points_live && self.digitiser.mode == ClickMode::Erase {
                // The pointer says which mode is live: an eraser that looks
                // like the point tool costs someone their trace.
                response.clone().on_hover_cursor(egui::CursorIcon::NoDrop);
            }
            if points_live
                && self.digitiser.mode == ClickMode::Erase
                && (response.clicked() || response.dragged())
            {
                if let Some(pos) = response.interact_pointer_pos() {
                    let (px, py) = to_image(pos);
                    self.erase_near(px, py, 12.0 / zoom as f64);
                }
            }
            // #290: draw along the curve, let go, and the stroke snaps onto
            // the ink. `dragged()` rather than `drag_started()` so every
            // frame of the gesture contributes a vertex — the stroke is the
            // path the pointer took, not its two ends.
            if points_live && self.digitiser.mode == ClickMode::DrawTrace {
                // Right-drag erases while drawing (maintainer, 2026-09-28:
                // "right click and drag should be eraser behaviour ... when
                // in draw trace mode"), so a bad stretch of trace can be
                // swept away without leaving the mode. Only the LEFT button
                // draws: `dragged()` alone is true for any button, which
                // would have turned a right-drag into a stroke.
                let erasing = response.dragged_by(egui::PointerButton::Secondary);
                response.clone().on_hover_cursor(if erasing {
                    egui::CursorIcon::NoDrop
                } else {
                    egui::CursorIcon::Crosshair
                });
                if erasing {
                    if let Some(pos) = response.interact_pointer_pos() {
                        let (px, py) = to_image(pos);
                        self.erase_near(px, py, 12.0 / zoom as f64);
                    }
                }
                if response.dragged_by(egui::PointerButton::Primary) {
                    if let Some(pos) = response.interact_pointer_pos() {
                        let (px, py) = to_image(pos);
                        // Skip a repeat of the same pixel: a slow hand emits
                        // many frames without moving, and they only make the
                        // polyline longer to resample.
                        if self.digitiser.stroke.last() != Some(&(px, py)) {
                            self.digitiser.stroke.push((px, py));
                        }
                    }
                }
                if response.drag_stopped_by(egui::PointerButton::Primary) {
                    self.snap_drawn_stroke();
                }
            }
            // GitHub #2141: Freehand. Every pointer event of the drag is
            // recorded, not one position per frame, so the trajectory's
            // density follows the hand and not the display's refresh rate;
            // `commit_freehand_stroke` then keeps what the shape needs.
            // Positions become image pixels as they arrive, so zooming or
            // scrolling never touches what is stored. Right-drag erases, as
            // in Draw trace.
            if points_live && self.digitiser.mode == ClickMode::Freehand {
                let erasing = response.dragged_by(egui::PointerButton::Secondary);
                response.clone().on_hover_cursor(if erasing {
                    egui::CursorIcon::NoDrop
                } else {
                    egui::CursorIcon::Crosshair
                });
                if erasing {
                    if let Some(pos) = response.interact_pointer_pos() {
                        let (px, py) = to_image(pos);
                        self.erase_near(px, py, 12.0 / zoom as f64);
                    }
                }
                if response.drag_started_by(egui::PointerButton::Primary) {
                    let origin = ui.input(|i| i.pointer.press_origin());
                    if let Some(pos) = origin {
                        self.digitiser.stroke.push(to_image(pos));
                    }
                }
                if response.dragged_by(egui::PointerButton::Primary) {
                    let moves: Vec<Pos2> = ui.input(|i| {
                        i.events
                            .iter()
                            .filter_map(|e| match e {
                                egui::Event::PointerMoved(p) => Some(*p),
                                _ => None,
                            })
                            .collect()
                    });
                    let moves = match (moves.is_empty(), response.interact_pointer_pos()) {
                        (true, Some(pos)) => vec![pos],
                        _ => moves,
                    };
                    for pos in moves {
                        let p = to_image(pos);
                        if self.digitiser.stroke.last() != Some(&p) {
                            self.digitiser.stroke.push(p);
                        }
                    }
                }
                if response.drag_stopped_by(egui::PointerButton::Primary) {
                    self.commit_freehand_stroke();
                }
            }
            // Adding a point is a double left-click (graphReader precedent) —
            // a single click in AddPoint mode is reserved for future
            // click-drag box-select, so it deliberately does not add here.
            if points_live && self.digitiser.mode == ClickMode::AddPoint && response.double_clicked() {
                if let Some(pos) = response.interact_pointer_pos() {
                    let (px, py) = to_image(pos);
                    self.add_point(px, py);
                }
            }
            if points_live && self.digitiser.mode == ClickMode::EditPoints {
                if let Some(pos) = response
                    .clicked()
                    .then(|| response.interact_pointer_pos())
                    .flatten()
                {
                    let (px, py) = to_image(pos);
                    self.digitiser.selected = self.nearest_point(px, py, 10.0 / zoom as f64);
                }
            }

            // Parallelogram corner hit test (op-vyb9) — nearest of the 4
            // free corners within `corner_tol`, mirroring `hit_ref_corner`'s
            // tolerance but over independent points rather than line
            // intersections. Shared with the PDF reader's annotation-box
            // corner drag (`box_handles::nearest_handle`, 2026-10-01).

            // Reference-line/corner dragging (op-zfnh/op-vyb9) takes priority
            // over marker dragging when a drag starts on top of one — it is
            // checked first and, if it claims the gesture, marker-drag start
            // below is skipped for that same drag via the `else`.
            if response.drag_started_by(PointerButton::Primary) {
                if let Some(pos) = response.interact_pointer_pos() {
                    let (px, py) = to_image(pos);
                    // #421: locked axes are never grabbed — this is the
                    // accidental drag the lock exists to prevent.
                    let claimed = !points_live && match self.digitiser.calibration_shape {
                        CalibrationShape::AxisAligned => {
                            self.digitiser.ref_dragging_corner =
                                hit_ref_corner(&self.digitiser.ref_px, corner_tol, px, py);
                            self.digitiser.ref_dragging = if self.digitiser.ref_dragging_corner.is_some() {
                                None
                            } else {
                                hit_ref_line(&self.digitiser.ref_px, ref_tol, px, py)
                            };
                            self.digitiser.ref_dragging_corner.is_some() || self.digitiser.ref_dragging.is_some()
                        }
                        CalibrationShape::Parallelogram => {
                            self.digitiser.para_dragging = box_handles::nearest_handle(
                                &self.digitiser.para_corners,
                                corner_tol,
                                px,
                                py,
                            );
                            self.digitiser.para_dragging.is_some()
                        }
                    };
                    if !claimed && points_live && self.digitiser.mode == ClickMode::EditPoints {
                        self.digitiser.dragging = self.nearest_point(px, py, 12.0 / zoom as f64);
                        self.digitiser.selected = self.digitiser.dragging;
                    }
                }
            }
            if let (Some((xi, yi)), Some(pos)) =
                (self.digitiser.ref_dragging_corner, response.interact_pointer_pos())
            {
                if response.dragged_by(PointerButton::Primary) {
                    let (px, py) = to_image(pos);
                    self.digitiser.ref_px[xi] = Some(px);
                    self.digitiser.ref_px[yi] = Some(py);
                }
            }
            if let (Some(i), Some(pos)) = (self.digitiser.ref_dragging, response.interact_pointer_pos()) {
                if response.dragged_by(PointerButton::Primary) {
                    let (px, py) = to_image(pos);
                    self.digitiser.ref_px[i] = Some(if i < 2 { px } else { py });
                }
            }
            if let (Some(i), Some(pos)) = (self.digitiser.para_dragging, response.interact_pointer_pos()) {
                if response.dragged_by(PointerButton::Primary) {
                    let (px, py) = to_image(pos);
                    self.digitiser.para_corners[i] = Some((px, py));
                }
            }
            if points_live
                && self.digitiser.mode == ClickMode::EditPoints
                && self.digitiser.ref_dragging.is_none()
                && self.digitiser.ref_dragging_corner.is_none()
                && self.digitiser.para_dragging.is_none()
            {
                if let (Some(i), Some(pos)) = (self.digitiser.dragging, response.interact_pointer_pos()) {
                    if response.dragged_by(PointerButton::Primary) {
                        let (px, py) = to_image(pos);
                        self.set_point_pixels(i, px, py, false);
                        self.mark_edited();
                    }
                }
            }
            if response.drag_stopped() {
                self.digitiser.ref_dragging = None;
                self.digitiser.ref_dragging_corner = None;
                self.digitiser.para_dragging = None;
                self.digitiser.dragging = None;
            }
            if points_live
                && ui.input(|i| i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace))
            {
                self.delete_selected();
            }

            // --- overlays: reference lines/quad, then points ---
            match self.digitiser.calibration_shape {
                CalibrationShape::AxisAligned => {
                    // #421: locked lines are drawn grey and without handles,
                    // so it is plain that they will not move.
                    let ref_stroke = if self.digitiser.axes_locked {
                        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(150, 150, 150, 170))
                    } else {
                        Stroke::new(1.0_f32, Color32::from_rgb(60, 120, 255))
                    };
                    let ref_stroke_active = Stroke::new(2.5_f32, Color32::from_rgb(255, 210, 60));
                    let stroke_for = |i: usize| {
                        if self.digitiser.ref_dragging == Some(i) {
                            ref_stroke_active
                        } else {
                            ref_stroke
                        }
                    };
                    if let Some(p) = self.digitiser.ref_px[0] {
                        painter.vline(to_screen(p, 0.0).x, rect.y_range(), stroke_for(0));
                    }
                    if let Some(p) = self.digitiser.ref_px[1] {
                        painter.vline(to_screen(p, 0.0).x, rect.y_range(), stroke_for(1));
                    }
                    if let Some(p) = self.digitiser.ref_px[2] {
                        painter.hline(rect.x_range(), to_screen(0.0, p).y, stroke_for(2));
                    }
                    if let Some(p) = self.digitiser.ref_px[3] {
                        painter.hline(rect.x_range(), to_screen(0.0, p).y, stroke_for(3));
                    }
                    // Corner-drag handles — a small circle at each of the
                    // four reference-box corners, highlighted while being
                    // dragged, so a corner grab (moves both adjoining lines
                    // at once) is discoverable rather than a hidden
                    // hit-test-only gesture.
                    for (xi, yi) in [(0, 2), (0, 3), (1, 2), (1, 3)] {
                        if self.digitiser.axes_locked {
                            break;
                        }
                        let (Some(x), Some(y)) = (self.digitiser.ref_px[xi], self.digitiser.ref_px[yi]) else {
                            continue;
                        };
                        let active = self.digitiser.ref_dragging_corner == Some((xi, yi));
                        box_handles::paint_handle(&painter, to_screen(x, y), active);
                    }
                }
                CalibrationShape::Parallelogram => {
                    // The quad's 4 edges, in corner order (top_left ->
                    // top_right -> bottom_right -> bottom_left -> back to
                    // top_left) — draws a skewed outline instead of the
                    // axis-aligned box's independent lines.
                    let screen_corners: Vec<Option<Pos2>> = self
                        .digitiser.para_corners
                        .iter()
                        .map(|c| c.map(|(x, y)| to_screen(x, y)))
                        .collect();
                    for i in 0..4 {
                        if let (Some(a), Some(b)) = (screen_corners[i], screen_corners[(i + 1) % 4])
                        {
                            painter.line_segment(
                                [a, b],
                                if self.digitiser.axes_locked {
                                    Stroke::new(
                                        1.5_f32,
                                        Color32::from_rgba_unmultiplied(150, 150, 150, 170),
                                    )
                                } else {
                                    Stroke::new(1.5_f32, Color32::from_rgb(60, 120, 255))
                                },
                            );
                        }
                    }
                    for (i, sc) in screen_corners.iter().enumerate() {
                        if self.digitiser.axes_locked {
                            break;
                        }
                        let Some(pos) = sc else { continue };
                        box_handles::paint_handle(&painter, *pos, self.digitiser.para_dragging == Some(i));
                    }
                }
            }
            // The other curves on this figure, faint (the hovered one bold),
            // under the live one.
            self.paint_banked_series(&painter, to_screen);
            // #2141: the ink of the freehand strokes still in the series,
            // under its markers.
            for run in self.freehand_runs() {
                let screen: Vec<Pos2> = run.iter().map(|&(x, y)| to_screen(x, y)).collect();
                for shape in freehand_paint::stroke_shapes(&screen, &self.digitiser.pen) {
                    painter.add(shape);
                }
            }
            if let Some(d) = &self.digitiser.dataset {
                for (i, p) in d.points.iter().enumerate() {
                    let (Some(x), Some(y)) = (p.x_px, p.y_px) else {
                        continue;
                    };
                    let pos = to_screen(x, y);
                    let colour = match p.origin {
                        PointOrigin::AutoTraced => Color32::from_rgb(220, 40, 40),
                        PointOrigin::HandPlaced { .. } => Color32::from_rgb(40, 160, 40),
                        PointOrigin::HandCorrected { .. } => Color32::from_rgb(230, 140, 20),
                    };
                    if Some(i) == self.digitiser.selected {
                        painter.circle_stroke(pos, 6.0, Stroke::new(2.0_f32, Color32::YELLOW));
                    }
                    painter.circle_filled(pos, 2.5, colour);
                }
            }

            // #290: the stroke as it is being drawn. Without it the gesture
            // is invisible until the button comes up, and a stroke you
            // cannot see is one you cannot aim.
            if self.digitiser.stroke.len() >= 2 && self.digitiser.mode == ClickMode::Freehand {
                // #2141: the pen as it draws, from every recorded position.
                let path: Vec<Pos2> = self
                    .digitiser.stroke
                    .iter()
                    .map(|&(px, py)| to_screen(px, py))
                    .collect();
                for shape in freehand_paint::stroke_shapes(&path, &self.digitiser.pen) {
                    painter.add(shape);
                }
            } else if self.digitiser.stroke.len() >= 2 {
                let path: Vec<Pos2> = self
                    .digitiser.stroke
                    .iter()
                    .map(|&(px, py)| to_screen(px, py))
                    .collect();
                painter.add(egui::Shape::line(
                    path,
                    Stroke::new(2.0_f32, Color32::from_rgb(40, 160, 220)),
                ));
            }
        });
        self.digitiser.scroll_offset = output.state.offset;
    }
}
