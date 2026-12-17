//! Digitised datasets — the output type, with mandatory provenance.
//!
//! Belongs here: [`FigureSource`], [`PointOrigin`], [`ReviewStatus`],
//! [`DigitisedPoint`], [`TraceRecord`], [`DigitisedDataset`], and their
//! JSON/CSV export. The design rule (from `DATA_POLICY.md`: digitisation is
//! a processing step and must be documented as one) is that **a dataset
//! cannot exist, be serialised, or be exported without its calibration and
//! source record** — [`DigitisedDataset`]'s calibration and source are plain
//! required fields, there is no points-only constructor, and both exporters
//! read them from the struct itself.
//!
//! Does not belong here: pixel scanning ([`super::trace`]), calibration math
//! ([`super::calibration`]), or interactive editing (the TUI/GUI binaries own
//! that, and record their edits *into* these types).

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::calibration::PlotCalibration;
use super::detect::PixelRect;
use super::trace::{PixelTracePoint, TraceConfig};
use super::DigitiserError;

/// Version stamp written into every serialised dataset so future readers can
/// tell what they are looking at. Bump on breaking schema changes.
pub const DATASET_SCHEMA_VERSION: u32 = 1;

/// Where the digitised figure came from — the document-level half of the
/// provenance record.
///
/// `document_id`/`document_title` should reference the figure's
/// [`crate::KovanDocument`] (its `id` and `title`) when the source has been
/// catalogued into the KOVAN literature archive; they stay `None` for a
/// not-yet-catalogued source, in which case `image_path` at least pins the
/// file that was digitised.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FigureSource {
    /// [`crate::KovanDocument::id`] of the catalogued source document, if
    /// catalogued.
    pub document_id: Option<String>,
    /// [`crate::KovanDocument::title`] (or a free-text citation) of the
    /// source document.
    pub document_title: Option<String>,
    /// Figure designation as printed, e.g. `"Fig. 7"` or `"Figure 3(b)"`.
    /// Required — a digitisation that cannot say which figure it read is not
    /// usable as evidence.
    pub figure: String,
    /// Page number the figure appears on, if known.
    pub page: Option<u32>,
    /// Path of the image file that was digitised (as given by the caller).
    pub image_path: Option<String>,
    /// Lowercase-hex SHA-256 of the image file's bytes, so the exact raster
    /// this dataset was read from can be re-identified. Filled automatically
    /// when the raster was loaded from a file.
    pub image_sha256: Option<String>,
    /// Free-text notes (e.g. "curve labelled '235U thermal'", crop applied,
    /// known scan skew).
    pub notes: Option<String>,
}

impl FigureSource {
    /// Minimal source record: just the figure designation. Fill the optional
    /// fields directly afterwards.
    ///
    /// # Errors
    ///
    /// [`DigitiserError::Io`] if `figure` is empty — the figure designation
    /// is the one non-negotiable part of the provenance record.
    pub fn new(figure: impl Into<String>) -> Result<Self, DigitiserError> {
        let figure = figure.into();
        if figure.trim().is_empty() {
            return Err(DigitiserError::Io(
                "figure designation must not be empty (provenance requirement)".to_string(),
            ));
        }
        Ok(Self {
            document_id: None,
            document_title: None,
            figure,
            page: None,
            image_path: None,
            image_sha256: None,
            notes: None,
        })
    }
}

/// How a single point came to be — automatic, hand-placed, or hand-corrected.
/// Closed set, enum-dispatched; recorded per point so a reviewer can see
/// exactly which values a human touched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PointOrigin {
    /// Emitted by the automatic tracer, untouched by a human.
    AutoTraced,
    /// Placed by a human (TUI/GUI editing), never produced by the tracer.
    HandPlaced {
        /// Who placed it (operator name as given to the front end).
        by: String,
    },
    /// Auto-traced, then moved by a human.
    HandCorrected {
        /// Who corrected it.
        by: String,
    },
}

/// Which front end a human review happened in. Closed set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReviewInterface {
    /// `kovan-tui`'s Digitiser tab (ratatui).
    Tui,
    /// `kovan`, the GUI (egui).
    Gui,
    /// Reviewed outside the shipped front ends (e.g. plotted and inspected by
    /// hand); the reviewer takes responsibility for the method.
    External,
}

/// Whether a human has verified this dataset. The automatic CLI always emits
/// [`ReviewStatus::Unreviewed`]; only the hybrid front ends (or an external
/// reviewer) may record a review, and the record says who, when, and where —
/// **confirmation is recorded, never assumed**.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReviewStatus {
    /// No human has checked the points against the figure.
    Unreviewed,
    /// A human inspected the points overlaid on the figure and accepted them.
    Reviewed {
        /// Reviewer name.
        by: String,
        /// UTC timestamp, ISO 8601 (`YYYY-MM-DDTHH:MM:SSZ`).
        at: String,
        /// Front end the review happened in.
        interface: ReviewInterface,
    },
}

/// One digitised data point, in the figure's own units, with its reading
/// uncertainty and per-point origin.
///
/// Uncertainties are stored as separate `minus`/`plus` magnitudes (both
/// `>= 0`) because on a logarithmic axis the pixel reading error maps to an
/// **asymmetric, value-dependent** interval — collapsing it to one symmetric
/// number would misstate exactly the case (log-log decay-heat curves) this
/// tool exists for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DigitisedPoint {
    /// Data x value, in the figure's x-axis units.
    pub x: f64,
    /// Data y value, in the figure's y-axis units.
    pub y: f64,
    /// Magnitude of the downward x reading uncertainty: the value could be as
    /// low as `x - x_minus`.
    pub x_minus: f64,
    /// Magnitude of the upward x reading uncertainty.
    pub x_plus: f64,
    /// Magnitude of the downward y reading uncertainty.
    pub y_minus: f64,
    /// Magnitude of the upward y reading uncertainty.
    pub y_plus: f64,
    /// Pixel column this point sits at (kept so the TUI/GUI can re-overlay
    /// the point on the image; `None` only for hand-placed points created in
    /// data space).
    pub x_px: Option<f64>,
    /// Pixel row this point sits at.
    pub y_px: Option<f64>,
    /// How the point came to be.
    pub origin: PointOrigin,
    /// Which freehand stroke drew this point (GitHub #2141, #2142), numbered
    /// from 1 within its series in the order the strokes were drawn; `None`
    /// for a point not drawn freehand. Consecutive points of one stroke are
    /// joined by its ink; erasing a point in the middle of a stroke splits
    /// it in two, so the ink never bridges the gap.
    ///
    /// Additive (maintainer approval, #2142: "Add the additional field"):
    /// a record without it loads with `None`, and a point without one is
    /// written exactly as before, so [`DATASET_SCHEMA_VERSION`] stays 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke: Option<u32>,
}

/// Record of the automatic pass that produced the auto-traced points: the
/// exact configuration, so the run can be reproduced bit-for-bit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TraceRecord {
    /// Engine identifier and version, e.g.
    /// `"kovan graph digitiser 0.0.0"`.
    pub engine: String,
    /// The full trace configuration used.
    pub config: TraceConfig,
    /// The pixel frame the trace ran inside.
    pub frame: PixelRect,
    /// `true` when the frame came from automatic detection,
    /// `false` when the caller supplied it.
    pub frame_auto_detected: bool,
}

/// A complete digitised dataset: points **plus** the calibration, source,
/// operator, and review records that make them usable as validation evidence.
///
/// There is deliberately no way to build or export one without calibration
/// and source — they are required fields of the only constructors
/// ([`DigitisedDataset::from_pixel_trace`] and deserialisation of a
/// previously exported record), and both exporters embed them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DigitisedDataset {
    /// Schema version of this record ([`DATASET_SCHEMA_VERSION`]).
    pub schema_version: u32,
    /// Which document and figure the points were read from.
    pub source: FigureSource,
    /// The axis calibration every point was computed with (reference points,
    /// linear/log per axis).
    pub calibration: PlotCalibration,
    /// x-axis label as printed on the figure, units included, e.g.
    /// `"Time after fission burst (s)"`.
    pub x_label: String,
    /// y-axis label as printed on the figure, units included.
    pub y_label: String,
    /// Which **curve** on the figure these points came from, e.g.
    /// `"235U thermal"` or `"1600 degC"`. `None` for a figure with a single
    /// unlabelled curve, which is what every dataset written before this
    /// field existed is.
    ///
    /// A figure routinely carries several curves against one pair of axes,
    /// and they share everything except their points: the same calibration,
    /// the same source, the same labels. Naming the curve is what makes a
    /// multi-series export readable -- two unnamed columns of `y` are not
    /// evidence of anything.
    ///
    /// `#[serde(default)]` keeps [`DATASET_SCHEMA_VERSION`] at 1: an older
    /// record simply has no series, which is exactly true of it.
    #[serde(default)]
    pub series: Option<String>,
    /// Who ran the digitisation (a person, or e.g.
    /// `"kovan-cli digitise (automatic)"` for the unattended CLI).
    pub digitised_by: String,
    /// UTC timestamp of the digitisation, ISO 8601.
    pub digitised_at: String,
    /// The automatic pass that produced the auto-traced points; `None` for a
    /// dataset built entirely by hand in a front end.
    pub trace: Option<TraceRecord>,
    /// Human verification state. Starts [`ReviewStatus::Unreviewed`].
    pub review: ReviewStatus,
    /// The points, in increasing-x order as traced.
    pub points: Vec<DigitisedPoint>,
}

impl DigitisedDataset {
    /// Convert a pixel-space trace into a data-space dataset.
    ///
    /// Every trace point is mapped through `calibration`, and its reading
    /// uncertainty is computed **in data space** by mapping the pixel
    /// half-thickness through the same calibration (see
    /// [`uncertainty_interval`]), so log axes get the correct asymmetric,
    /// value-dependent intervals.
    ///
    /// All provenance fields are required arguments — that is the point.
    #[allow(clippy::too_many_arguments)] // each argument IS a provenance requirement
    pub fn from_pixel_trace(
        source: FigureSource,
        calibration: PlotCalibration,
        x_label: impl Into<String>,
        y_label: impl Into<String>,
        digitised_by: impl Into<String>,
        digitised_at: impl Into<String>,
        trace_record: TraceRecord,
        trace_points: &[PixelTracePoint],
    ) -> Self {
        let column_half = 0.5 * trace_record.config.column_step.max(1) as f64;
        let points = trace_points
            .iter()
            .map(|p| {
                let (x, y) = calibration.point_at(p.x_px, p.y_px);
                let half_thickness = (p.thickness_px / 2.0).max(0.5);
                let ((x_minus, x_plus), (y_minus, y_plus)) = xy_uncertainty_interval(
                    &calibration,
                    p.x_px,
                    p.y_px,
                    column_half,
                    half_thickness,
                );
                DigitisedPoint {
                    x,
                    y,
                    x_minus,
                    x_plus,
                    y_minus,
                    y_plus,
                    x_px: Some(p.x_px),
                    y_px: Some(p.y_px),
                    origin: PointOrigin::AutoTraced,
                    stroke: None,
                }
            })
            .collect();
        Self {
            schema_version: DATASET_SCHEMA_VERSION,
            source,
            calibration,
            x_label: x_label.into(),
            y_label: y_label.into(),
            series: None,
            digitised_by: digitised_by.into(),
            digitised_at: digitised_at.into(),
            trace: Some(trace_record),
            review: ReviewStatus::Unreviewed,
            points,
        }
    }

    /// Serialise to pretty-printed JSON — the canonical on-disk form; feed it
    /// back to [`DigitisedDataset::from_json_str`] (which the TUI/GUI use to
    /// load a dataset for review).
    pub fn to_json_string(&self) -> String {
        serde_json::to_string_pretty(self).expect("DigitisedDataset always serialises")
    }

    /// Parse a dataset previously written by [`DigitisedDataset::to_json_string`].
    ///
    /// # Errors
    ///
    /// [`DigitiserError::Io`] on malformed JSON or an unknown
    /// `schema_version`.
    pub fn from_json_str(json: &str) -> Result<Self, DigitiserError> {
        let d: Self = serde_json::from_str(json)
            .map_err(|e| DigitiserError::Io(format!("cannot parse dataset json: {e}")))?;
        if d.schema_version != DATASET_SCHEMA_VERSION {
            return Err(DigitiserError::Io(format!(
                "unsupported dataset schema_version {} (this build reads {})",
                d.schema_version, DATASET_SCHEMA_VERSION
            )));
        }
        Ok(d)
    }

    /// Write the JSON form to `path`.
    ///
    /// # Errors
    ///
    /// [`DigitiserError::Io`] on filesystem failure.
    pub fn write_json(&self, path: &Path) -> Result<(), DigitiserError> {
        std::fs::write(path, self.to_json_string())
            .map_err(|e| DigitiserError::Io(format!("cannot write {}: {e}", path.display())))
    }

    /// Read a JSON dataset from `path`.
    ///
    /// # Errors
    ///
    /// [`DigitiserError::Io`] on filesystem failure or malformed content.
    pub fn read_json(path: &Path) -> Result<Self, DigitiserError> {
        let s = std::fs::read_to_string(path)
            .map_err(|e| DigitiserError::Io(format!("cannot read {}: {e}", path.display())))?;
        Self::from_json_str(&s)
    }

    /// Serialise to CSV with the **full provenance record embedded** as `#`
    /// comment header lines — so even the "just give me columns" export can
    /// never be separated from its calibration. Data rows are deliberately
    /// lean: `x, y` only. Per-point uncertainty
    /// (`x_minus`/`x_plus`/`y_minus`/`y_plus`) and each point's `origin`
    /// (auto-traced/hand-placed/hand-corrected) are real data, not noise,
    /// but they belong in the full structured record
    /// ([`DigitisedDataset::to_json_string`]) rather than cluttering the
    /// row a plotting script or spreadsheet reads — maintainer dogfooding
    /// feedback, 2026-09-02.
    pub fn to_csv_string(&self) -> String {
        use std::fmt::Write;
        let mut s = String::new();
        let _ = writeln!(
            s,
            "# kovan digitiser dataset (schema v{})",
            self.schema_version
        );
        let _ = writeln!(s, "# figure: {}", self.source.figure);
        if let Some(t) = &self.source.document_title {
            let _ = writeln!(s, "# document_title: {t}");
        }
        if let Some(i) = &self.source.document_id {
            let _ = writeln!(s, "# document_id: {i}");
        }
        if let Some(p) = self.source.page {
            let _ = writeln!(s, "# page: {p}");
        }
        if let Some(p) = &self.source.image_path {
            let _ = writeln!(s, "# image_path: {p}");
        }
        if let Some(h) = &self.source.image_sha256 {
            let _ = writeln!(s, "# image_sha256: {h}");
        }
        if let Some(n) = &self.source.notes {
            let _ = writeln!(s, "# notes: {n}");
        }
        match &self.calibration {
            PlotCalibration::AxisAligned { x: cx, y: cy } => {
                let _ = writeln!(
                    s,
                    "# x_axis: {} scale, px {} = {} , px {} = {}",
                    cx.scale, cx.r1.pixel, cx.r1.value, cx.r2.pixel, cx.r2.value
                );
                let _ = writeln!(
                    s,
                    "# y_axis: {} scale, px {} = {} , px {} = {}",
                    cy.scale, cy.r1.pixel, cy.r1.value, cy.r2.pixel, cy.r2.value
                );
            }
            PlotCalibration::Parallelogram(p) => {
                let _ = writeln!(
                    s,
                    "# calibration: parallelogram, pixel corners {:?}",
                    p.pixel_corners
                );
                let _ = writeln!(
                    s,
                    "# x_axis: {} scale, left = {}, right = {}",
                    p.x_scale, p.x_value_at_left, p.x_value_at_right
                );
                let _ = writeln!(
                    s,
                    "# y_axis: {} scale, top = {}, bottom = {}",
                    p.y_scale, p.y_value_at_top, p.y_value_at_bottom
                );
            }
        }
        let _ = writeln!(s, "# x_label: {}", self.x_label);
        let _ = writeln!(s, "# y_label: {}", self.y_label);
        let _ = writeln!(s, "# digitised_by: {}", self.digitised_by);
        let _ = writeln!(s, "# digitised_at: {}", self.digitised_at);
        if let Some(t) = &self.trace {
            let _ = writeln!(s, "# engine: {}", t.engine);
        }
        // Unreviewed emits NOTHING. The old "UNREVIEWED — points not yet
        // human-verified" line was stale by the time anyone read it: the
        // operator places every point by hand against the figure, so there
        // is no unchecked machine output for the warning to be about
        // (maintainer, 2026-09-24). A recorded review is still worth
        // stating, because that carries a name and a date.
        if let ReviewStatus::Reviewed { by, at, interface } = &self.review {
            let _ = writeln!(s, "# review: reviewed by {by} at {at} via {interface:?}");
        }
        let _ = writeln!(s, "# per-point uncertainty and origin (auto-traced/hand-placed/hand-corrected) are in the JSON export, not this CSV");
        s.push_str(&self.to_csv_data_only());
        s
    }

    /// The CSV **data alone**: the `x,y` header row and one row per point,
    /// with no `#` provenance comments at all.
    ///
    /// This is what goes inside a Markdown artifact's ```csv fence and what
    /// [`Self::write_csv`] exports (maintainer direction, GH issue #35,
    /// 2026-09-08: "when exporting csv not in markdown, should only export
    /// csv data with headers, only the data within backticks, nothing
    /// more"). A spreadsheet or a plotting script can read the result
    /// directly, with no comment-stripping step.
    ///
    /// The provenance those comments used to carry is not lost — in
    /// Markdown it moves up into the artifact's `[extraction]` table (see
    /// [`Self::extraction`]), which is the metadata half of the block, and
    /// the full per-point record stays in
    /// [`Self::to_json_string`]. [`Self::to_csv_string`] still produces the
    /// commented form for anyone who wants one file carrying both.
    /// Several series on one figure as a single CSV, with a leading `series`
    /// column naming each curve.
    ///
    /// Long form, not wide: one row per point, carrying its series name.
    /// Curves on a published figure are digitised at whatever x the reader
    /// could place a marker, so two series almost never share an x grid --
    /// a wide table would need interpolation onto a common axis, which is a
    /// modelling decision and not something an exporter may quietly make.
    /// Long form loses nothing and invents nothing; `pandas.pivot` or
    /// `groupby` recovers the wide shape when the caller wants it.
    ///
    /// The axis labels head the `x`/`y` columns exactly as in
    /// [`Self::to_csv_data_only`], and are taken from the **first** series --
    /// they describe the figure's axes, which every series on it shares.
    ///
    /// An unnamed series is written as `series-1`, `series-2`, … by position,
    /// so the column is never blank. Returns an empty string for no series.
    pub fn many_to_csv_data_only(series: &[&Self]) -> String {
        use std::fmt::Write;
        let Some(first) = series.first() else {
            return String::new();
        };
        let mut s = String::new();
        let _ = writeln!(
            s,
            "series,{},{}",
            Self::csv_field(&first.x_label, "x"),
            Self::csv_field(&first.y_label, "y")
        );
        for (i, d) in series.iter().enumerate() {
            let name = d
                .series
                .clone()
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| format!("series-{}", i + 1));
            let name = Self::csv_field(&name, "series");
            for pt in d.csv_order().into_iter().map(|i| &d.points[i]) {
                let _ = writeln!(s, "{name},{},{}", pt.x, pt.y);
            }
        }
        s
    }

    /// RFC 4180 quoting for one CSV field, with `fallback` for a blank one.
    fn csv_field(label: &str, fallback: &str) -> String {
        let l = if label.trim().is_empty() {
            fallback
        } else {
            label
        };
        if l.contains(',') || l.contains('"') || l.contains('\n') {
            format!("\"{}\"", l.replace('"', "\"\""))
        } else {
            l.to_string()
        }
    }

    /// The order every CSV export writes the points in: by x value,
    /// ascending, points with equal x in their stored order (maintainer,
    /// 2026-12-17: "Csv should be arranged by x coordinates by default, so
    /// opening it in libre office produces the right curve shape").
    ///
    /// The dataset itself keeps the order the points were made in, which
    /// for a freehand stroke is drawing order; the JSON export and
    /// [`Self::freehand_record`] carry that.
    ///
    /// ~~The rows were written in stored order.~~ **CHANGED 2026-12-17:**
    /// hand-placed and snapped points were already stored by pixel column,
    /// so their CSV is unchanged unless the x axis runs right to left
    /// (values falling with the column), whose rows now come out reversed.
    pub fn csv_order(&self) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.points.len()).collect();
        order.sort_by(|&a, &b| self.points[a].x.total_cmp(&self.points[b].x));
        order
    }

    /// The `[extraction]` record of this series' freehand strokes, one
    /// token per CSV row in [`Self::csv_order`]
    /// ([`crate::digitiser::freehand::record`]); `None` when no point was
    /// drawn freehand.
    pub fn freehand_record(&self) -> Option<String> {
        let strokes: Vec<Option<u32>> = self.points.iter().map(|p| p.stroke).collect();
        crate::digitiser::freehand::record(&strokes, &self.csv_order())
    }

    pub fn to_csv_data_only(&self) -> String {
        use std::fmt::Write;
        // The header is the axis labels themselves (maintainer's
        // "xtitle,ytitle"), falling back to `x`/`y` when a label is blank so
        // the header row is never empty. Quoted per RFC 4180 when a label
        // contains a comma or a quote, which real axis labels do.
        fn field(label: &str, fallback: &str) -> String {
            let l = if label.trim().is_empty() {
                fallback
            } else {
                label
            };
            if l.contains(',') || l.contains('"') || l.contains('\n') {
                format!("\"{}\"", l.replace('"', "\"\""))
            } else {
                l.to_string()
            }
        }
        let mut s = String::new();
        let _ = writeln!(
            s,
            "{},{}",
            field(&self.x_label, "x"),
            field(&self.y_label, "y")
        );
        for p in self.csv_order().into_iter().map(|i| &self.points[i]) {
            let _ = writeln!(s, "{},{}", p.x, p.y);
        }
        s
    }

    /// This dataset's provenance as an [`crate::artifact::Extraction`] — the
    /// metadata that used to sit in `#` comments inside the CSV fence.
    ///
    /// `method` is the extraction method (e.g. `"manual_digitisation"`) and
    /// `engine` the tool where there was one (e.g. `"kopitiam-ocr"`).
    pub fn extraction(&self, method: &str, engine: Option<String>) -> crate::artifact::Extraction {
        let (x_axis, y_axis) = match &self.calibration {
            PlotCalibration::AxisAligned { x: cx, y: cy } => (
                Some(format!(
                    "{} scale, px {} = {} , px {} = {}",
                    cx.scale, cx.r1.pixel, cx.r1.value, cx.r2.pixel, cx.r2.value
                )),
                Some(format!(
                    "{} scale, px {} = {} , px {} = {}",
                    cy.scale, cy.r1.pixel, cy.r1.value, cy.r2.pixel, cy.r2.value
                )),
            ),
            PlotCalibration::Parallelogram(p) => (
                Some(format!(
                    "{} scale, left = {}, right = {}",
                    p.x_scale, p.x_value_at_left, p.x_value_at_right
                )),
                Some(format!(
                    "{} scale, top = {}, bottom = {}",
                    p.y_scale, p.y_value_at_top, p.y_value_at_bottom
                )),
            ),
        };
        // No `#` may appear anywhere in generated TOML: under the document
        // schema a line-starting `#` is an artifact boundary, and a reader
        // scanning for one must not be misled by a `#` that happens to sit
        // inside a metadata value (maintainer direction, GH issue #35,
        // 2026-09-08 — "never use single # within the toml, it will confuse
        // the reader"). Figure captions really do contain them ("Fig #2"),
        // so they are rewritten rather than assumed absent.
        fn no_hash(s: String) -> String {
            if s.contains('#') {
                s.replace('#', "No.")
            } else {
                s
            }
        }
        crate::artifact::Extraction {
            method: method.to_string(),
            engine: engine.or_else(|| self.trace.as_ref().map(|t| t.engine.clone())),
            figure: Some(no_hash(self.source.figure.clone())).filter(|f| !f.is_empty()),
            x_label: Some(no_hash(self.x_label.clone())).filter(|l| !l.is_empty()),
            y_label: Some(no_hash(self.y_label.clone())).filter(|l| !l.is_empty()),
            x_axis,
            y_axis,
            digitised_by: Some(no_hash(self.digitised_by.clone())).filter(|d| !d.is_empty()),
            digitised_at: Some(no_hash(self.digitised_at.clone())).filter(|d| !d.is_empty()),
            // `None` when unreviewed, so the artifact's `[extraction]`
            // table simply has no `review` row rather than a stale warning
            // about machine output that hand-placed points never were.
            review: match &self.review {
                ReviewStatus::Unreviewed => None,
                ReviewStatus::Reviewed { by, at, interface } => {
                    Some(format!("reviewed by {by} at {at} via {interface:?}"))
                }
            },
            // One series' record; the save path records every series on
            // the figure (`DigitiseApp::save_into_project`).
            freehand: self.freehand_record().map(|r| vec![r]),
        }
    }

    /// Write the CSV form to `path`.
    ///
    /// # Errors
    ///
    /// [`DigitiserError::Io`] on filesystem failure.
    pub fn write_csv(&self, path: &Path) -> Result<(), DigitiserError> {
        std::fs::write(path, self.to_csv_data_only())
            .map_err(|e| DigitiserError::Io(format!("cannot write {}: {e}", path.display())))
    }

    /// Record a human review — called by the hybrid front ends after the
    /// operator has inspected the overlay and accepted the points.
    pub fn record_review(
        &mut self,
        by: impl Into<String>,
        at: impl Into<String>,
        interface: ReviewInterface,
    ) {
        self.review = ReviewStatus::Reviewed {
            by: by.into(),
            at: at.into(),
            interface,
        };
    }
}

/// Map a `± half_pixels` pixel reading error at `pixel` through an axis
/// calibration, returning `(minus, plus)` magnitudes in data units (both
/// `>= 0`).
///
/// On a linear axis the two magnitudes are equal; on a logarithmic axis they
/// are asymmetric and grow with the value — which is why they are computed by
/// evaluating the calibration at `pixel ± half_pixels` rather than by a
/// constant scale factor.
pub fn uncertainty_interval(
    axis: &super::calibration::AxisCalibration,
    pixel: f64,
    half_pixels: f64,
) -> (f64, f64) {
    let v = axis.value_at(pixel);
    let a = axis.value_at(pixel - half_pixels);
    let b = axis.value_at(pixel + half_pixels);
    let lo = a.min(b);
    let hi = a.max(b);
    (v - lo, hi - v)
}

/// The [`PlotCalibration`]-level generalisation of [`uncertainty_interval`]
/// — a pixel-space perturbation of `half_px_x`/`half_px_y` around
/// `(x_px, y_px)`, read off as data-value spread in each axis (op-vyb9).
///
/// [`PlotCalibration::AxisAligned`] delegates straight to
/// [`uncertainty_interval`] for each axis — **byte-identical to the
/// pre-parallelogram behaviour**, since x only ever depended on column and y
/// only ever depended on row there. [`PlotCalibration::Parallelogram`]
/// perturbs the pixel column (for x) or row (for y) by the same half-pixel
/// amount and reads the resulting spread off [`PlotCalibration::point_at`] —
/// pixel space is still a plain image grid even though the pixel→data map is
/// skewed, so "perturb the column, see how x moves" still makes sense; it
/// just no longer decomposes into two independent 1-D calibrations the way
/// the axis-aligned case does, and a small amount of the other axis's
/// movement is folded in along with it (an accepted simplification, same
/// spirit as `uncertainty_interval`'s own "treat x and y as independent"
/// assumption).
pub fn xy_uncertainty_interval(
    cal: &PlotCalibration,
    x_px: f64,
    y_px: f64,
    half_px_x: f64,
    half_px_y: f64,
) -> ((f64, f64), (f64, f64)) {
    match cal {
        PlotCalibration::AxisAligned { x, y } => (
            uncertainty_interval(x, x_px, half_px_x),
            uncertainty_interval(y, y_px, half_px_y),
        ),
        PlotCalibration::Parallelogram(_) => {
            let (vx, vy) = cal.point_at(x_px, y_px);
            let (ax, _) = cal.point_at(x_px - half_px_x, y_px);
            let (bx, _) = cal.point_at(x_px + half_px_x, y_px);
            let (_, cy) = cal.point_at(x_px, y_px - half_px_y);
            let (_, dy) = cal.point_at(x_px, y_px + half_px_y);
            let x_lo = ax.min(bx);
            let x_hi = ax.max(bx);
            let y_lo = cy.min(dy);
            let y_hi = cy.max(dy);
            ((vx - x_lo, x_hi - vx), (vy - y_lo, y_hi - vy))
        }
    }
}

/// Current UTC time as an ISO 8601 string (`YYYY-MM-DDTHH:MM:SSZ`). Moved
/// to `kovan-notes` on 2026-12-15 (#2098), unchanged, since the notes layer
/// stamps its records with it too.
pub use kovan_notes::util::utc_now_iso8601;

#[cfg(test)]
mod tests {
    use super::super::calibration::{AxisCalibration, AxisRef, AxisScale, PlotCalibration};
    use super::super::detect::PixelRect;
    use super::super::trace::{PixelTracePoint, TraceConfig};
    use super::*;

    fn cal() -> PlotCalibration {
        PlotCalibration::AxisAligned {
            x: AxisCalibration::new(
                AxisScale::Logarithmic,
                AxisRef {
                    pixel: 0.0,
                    value: 1.0,
                },
                AxisRef {
                    pixel: 100.0,
                    value: 1000.0,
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
                    value: 50.0,
                },
            )
            .unwrap(),
        }
    }

    fn dataset() -> DigitisedDataset {
        let trace_record = TraceRecord {
            engine: "test".to_string(),
            config: TraceConfig::default(),
            frame: PixelRect {
                left: 0,
                right: 100,
                top: 0,
                bottom: 100,
            },
            frame_auto_detected: true,
        };
        DigitisedDataset::from_pixel_trace(
            FigureSource::new("Fig. 1").unwrap(),
            cal(),
            "time (s)",
            "power (%)",
            "unit test",
            "2026-08-11T00:00:00Z",
            trace_record,
            &[PixelTracePoint {
                x_px: 50.0,
                y_px: 40.0,
                thickness_px: 3.0,
            }],
        )
    }

    /// A bare data point, for the multi-series export tests: only `x`/`y`
    /// reach the CSV, so the rest is filled with the fixture's own shape.
    fn point(x: f64, y: f64) -> DigitisedPoint {
        let mut p = dataset().points[0].clone();
        p.x = x;
        p.y = y;
        p
    }

    /// #2142's additive field: a record written before it loads, a point
    /// with no stroke is written exactly as before, and a stroke number
    /// survives the JSON round trip.
    #[test]
    fn a_stroke_number_is_additive_to_the_dataset_record() {
        let plain = dataset();
        let json = plain.to_json_string();
        assert!(!json.contains("stroke"), "a point with no stroke writes no key");
        match DigitisedDataset::from_json_str(&json) {
            Ok(back) => assert_eq!(back, plain),
            Err(e) => panic!("a record without strokes must load: {e}"),
        }
        let mut drawn = plain.clone();
        drawn.points[0].stroke = Some(3);
        let json = drawn.to_json_string();
        assert!(json.contains("\"stroke\": 3"), "{json}");
        match DigitisedDataset::from_json_str(&json) {
            Ok(back) => assert_eq!(back.points[0].stroke, Some(3)),
            Err(e) => panic!("{e}"),
        }
        // The CSV is still x and y only.
        assert_eq!(drawn.to_csv_data_only(), plain.to_csv_data_only());
    }

    #[test]
    fn empty_figure_designation_is_rejected() {
        assert!(FigureSource::new("  ").is_err());
    }

    #[test]
    fn log_axis_uncertainty_is_asymmetric() {
        let d = dataset();
        let p = &d.points[0];
        // x is on a log axis: upward error must exceed downward error.
        assert!(
            p.x_plus > p.x_minus,
            "plus {} minus {}",
            p.x_plus,
            p.x_minus
        );
        // y is linear: symmetric to rounding.
        assert!((p.y_plus - p.y_minus).abs() < 1e-9);
        assert!(p.x_minus > 0.0 && p.y_minus > 0.0);
    }

    #[test]
    fn json_round_trip_preserves_everything() {
        let d = dataset();
        let back = DigitisedDataset::from_json_str(&d.to_json_string()).unwrap();
        assert_eq!(back, d);
    }

    #[test]
    fn unknown_schema_version_is_rejected() {
        let mut d = dataset();
        d.schema_version = 999;
        let json = serde_json::to_string(&d).unwrap();
        assert!(DigitisedDataset::from_json_str(&json).is_err());
    }

    #[test]
    fn csv_embeds_the_provenance_record() {
        let mut d = dataset();
        d.record_review("reviewer", "2026-08-11T01:00:00Z", ReviewInterface::Tui);
        let csv = d.to_csv_string();
        for needle in [
            "# figure: Fig. 1",
            "# x_axis: log scale",
            "# y_axis: linear scale",
            "# digitised_by: unit test",
            "reviewed by reviewer",
            // The header row is the axis labels now, not a literal `x,y`
            // (GH issue #35, 2026-09-08 — "xtitle,ytitle").
            "time (s),power (%)",
        ] {
            assert!(csv.contains(needle), "csv missing {needle:?}:\n{csv}");
        }
    }

    /// An unreviewed dataset says **nothing** about review.
    ///
    /// The CSV used to carry "UNREVIEWED — points not yet human-verified".
    /// That was stale: every point is placed by hand against the figure, so
    /// there is no machine output for the warning to be about, and there is
    /// no AI review step for it to be pending on (maintainer, 2026-09-24).
    /// A recorded review still prints, because that carries a name and date.
    #[test]
    fn an_unreviewed_dataset_says_nothing_about_review() {
        let csv = dataset().to_csv_string();
        assert!(
            !csv.to_uppercase().contains("UNREVIEWED"),
            "the stale marker must not come back:\n{csv}"
        );
        assert!(!csv.contains("# review:"), "no review line at all:\n{csv}");

        // And `[extraction]` has no `review` row either.
        assert!(dataset()
            .extraction("manual_digitisation", None)
            .review
            .is_none());
    }

    /// A real review is still stated, with who and when.
    #[test]
    fn a_recorded_review_is_still_printed() {
        let mut d = dataset();
        d.review = ReviewStatus::Reviewed {
            by: "teddy0".into(),
            at: "2026-09-24T00:00:00Z".into(),
            interface: ReviewInterface::Gui,
        };
        let csv = d.to_csv_string();
        assert!(csv.contains("reviewed by teddy0"), "{csv}");
        assert!(d
            .extraction("manual_digitisation", None)
            .review
            .expect("recorded")
            .contains("teddy0"));
    }

    /// Maintainer dogfooding feedback, 2026-09-02: per-point uncertainty
    /// and origin columns clutter the exported CSV and don't belong in
    /// it — they stay in the JSON export instead.
    #[test]
    fn csv_rows_do_not_contain_per_point_uncertainty_or_origin_columns() {
        let csv = dataset().to_csv_string();
        // Explanatory `#` header comments are allowed to mention these
        // words (they say where the data actually lives); only the
        // non-comment lines (the header row + data rows) must not.
        let data_section: String = csv
            .lines()
            .filter(|l| !l.starts_with('#'))
            .collect::<Vec<_>>()
            .join("\n");
        for needle in [
            "x_minus",
            "x_plus",
            "y_minus",
            "y_plus",
            "auto",
            "hand-placed",
            "hand-corrected",
        ] {
            assert!(
                !data_section.contains(needle),
                "{needle:?} leaked into the data section:\n{data_section}"
            );
        }
        // ... but the JSON export still carries it all in full.
        let json = dataset().to_json_string();
        assert!(
            json.contains("x_minus") && json.contains("y_plus"),
            "{json}"
        );
    }

    #[test]
    fn csv_rows_contain_only_x_and_y() {
        let trace_record = TraceRecord {
            engine: "test".to_string(),
            config: TraceConfig::default(),
            frame: PixelRect {
                left: 0,
                right: 100,
                top: 0,
                bottom: 100,
            },
            frame_auto_detected: true,
        };
        let d = DigitisedDataset::from_pixel_trace(
            FigureSource::new("Fig. 1").unwrap(),
            cal(),
            "time (s)",
            "power (%)",
            "unit test",
            "2026-08-11T00:00:00Z",
            trace_record,
            &[
                PixelTracePoint {
                    x_px: 0.0,
                    y_px: 100.0,
                    thickness_px: 3.0,
                },
                PixelTracePoint {
                    x_px: 50.0,
                    y_px: 50.0,
                    thickness_px: 3.0,
                },
                PixelTracePoint {
                    x_px: 100.0,
                    y_px: 0.0,
                    thickness_px: 3.0,
                },
            ],
        );
        let csv = d.to_csv_string();
        let data_lines: Vec<&str> = csv
            .lines()
            .filter(|l| !l.starts_with('#') && !l.is_empty())
            .collect();
        // Header + exactly 3 data rows, each with exactly 2 comma-separated
        // fields (x, y) -- no calibration/reference values, uncertainty, or
        // origin leaking into the rows themselves.
        assert_eq!(data_lines.len(), 4, "{data_lines:?}");
        assert_eq!(data_lines[0], "time (s),power (%)");
        for row in &data_lines[1..] {
            assert_eq!(
                row.split(',').count(),
                2,
                "row {row:?} should have exactly x,y"
            );
        }
    }

    #[test]
    fn timestamp_format_is_iso8601_utc() {
        let t = utc_now_iso8601();
        // e.g. 2026-08-11T02:03:04Z
        assert_eq!(t.len(), 20, "got {t}");
        assert!(t.ends_with('Z') && t.chars().nth(10) == Some('T'));
        // `civil_from_days` is tested where it moved, `kovan_notes::util`.
    }

    /// Several curves on one figure export as ONE long-form table with a
    /// leading `series` column. Two series almost never share an x grid --
    /// each was digitised wherever a marker could be placed -- so a wide
    /// table would need interpolation, which an exporter must not invent.
    #[test]
    fn many_series_export_long_form_with_a_series_column() {
        let mut a = dataset();
        a.series = Some("235U thermal".into());
        a.x_label = "Energy (eV)".into();
        a.y_label = "Cross section (b)".into();
        a.points = vec![point(1.0, 10.0), point(2.0, 20.0)];

        let mut b = a.clone();
        b.series = Some("238U".into());
        // Deliberately a DIFFERENT x grid, as real digitised curves are.
        b.points = vec![point(1.5, 5.0)];

        let csv = DigitisedDataset::many_to_csv_data_only(&[&a, &b]);
        let lines: Vec<&str> = csv.lines().collect();
        assert_eq!(lines[0], "series,Energy (eV),Cross section (b)");
        assert_eq!(lines[1], "235U thermal,1,10");
        assert_eq!(lines[2], "235U thermal,2,20");
        assert_eq!(lines[3], "238U,1.5,5");
        assert_eq!(lines.len(), 4, "no interpolation, no padding rows");
    }

    /// An unnamed series still gets a column value, by position -- a blank
    /// series cell is not something a reader can take apart.
    #[test]
    fn an_unnamed_series_is_numbered_by_position() {
        let mut a = dataset();
        a.series = None;
        a.points = vec![point(1.0, 2.0)];
        let mut b = a.clone();
        b.series = Some("  ".into()); // whitespace counts as unnamed
        b.points = vec![point(3.0, 4.0)];

        let csv = DigitisedDataset::many_to_csv_data_only(&[&a, &b]);
        assert!(csv.contains("series-1,1,2"), "{csv}");
        assert!(csv.contains("series-2,3,4"), "{csv}");
    }

    /// A series name containing a comma must be quoted, or the column count
    /// changes mid-file and every downstream reader misparses it.
    #[test]
    fn a_series_name_with_a_comma_is_quoted() {
        let mut a = dataset();
        a.series = Some("1600 degC, ramped".into());
        a.points = vec![point(1.0, 2.0)];
        let csv = DigitisedDataset::many_to_csv_data_only(&[&a]);
        assert!(
            csv.contains("\"1600 degC, ramped\",1,2"),
            "name must be RFC 4180 quoted: {csv}"
        );
    }

    #[test]
    fn no_series_exports_nothing() {
        assert_eq!(DigitisedDataset::many_to_csv_data_only(&[]), "");
    }

    /// The field is additive: a record written before `series` existed still
    /// deserialises, with no series -- which is exactly true of it. This is
    /// why `DATASET_SCHEMA_VERSION` stays at 1.
    #[test]
    fn a_v1_record_without_a_series_field_still_loads() {
        let d = dataset();
        let mut json: serde_json::Value =
            serde_json::from_str(&d.to_json_string()).expect("round trip");
        json.as_object_mut().expect("object").remove("series");
        let back: DigitisedDataset =
            serde_json::from_value(json).expect("a pre-series record must still load");
        assert_eq!(back.series, None);
        assert_eq!(back.schema_version, DATASET_SCHEMA_VERSION);
    }
}
