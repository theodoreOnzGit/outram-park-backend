// SPDX-License-Identifier: AGPL-3.0-only
//! # Freehand tracing: from a drawn trajectory to the points that are kept
//!
//! GitHub #2141 (maintainer, 2026-12-17): "Freehand tracing should feel like
//! drawing over a scientific figure with a coloured pen." The researcher
//! holds the button and draws along a published curve; this module decides
//! which of the pointer positions become the dataset's points.
//!
//! ## What is authoritative
//!
//! The **trajectory the pointer took**, in source-image pixels, is the
//! curve's centreline. The stroke a researcher *sees* is drawn by the
//! `freedraw` crate in the GUI (`crate::app::freehand_paint`), from the same
//! trajectory, and nothing here reads that outline: the rendered shape is
//! never a source of coordinates. Display smoothing changes the outline
//! only.
//!
//! ## Adaptive sampling, with a declared error bound
//!
//! Every pointer event is recorded, so the trajectory's density follows the
//! hand and the input device, not the display's refresh rate. [`simplify`]
//! then keeps the points the shape needs (Ramer–Douglas–Peucker, run on
//! **segments**, not infinite lines, so a stroke that doubles back keeps
//! its turn):
//!
//! - the first and last point of a stroke are always kept;
//! - a bend, extremum or oscillation that departs from a straight chord by
//!   more than the tolerance keeps its points;
//! - a straight or slowly varying run collapses to its ends.
//!
//! **The bound:** every recorded point of the stroke lies within
//! `tolerance_px` of the kept polyline (the segment of the span it belongs
//! to), measured in source-image pixels. [`max_deviation`] measures it, and
//! the tests check it. The default, [`DEFAULT_TOLERANCE_PX`] = 0.5 px, is the
//! reading uncertainty the digitiser already gives a placed point (±0.5 px,
//! `xy_uncertainty_interval`), so simplifying adds no more than reading
//! does.
//!
//! Nothing is smoothed and nothing is fitted: every kept point is a point
//! the pointer actually passed through. [`resample`], off by default, adds
//! points along the kept polyline at a chosen spacing, and keeps every kept
//! vertex, so a resampled stroke loses none of its extrema; it never joins
//! two strokes, because it is applied to one stroke at a time.
//!
//! Everything here is plain arithmetic on `(f64, f64)` pairs: no `egui`, no
//! I/O, only `core` maths and `Vec`, deterministic; it would move to a
//! `no_std + alloc` crate unchanged but for `sqrt` (std or `libm`).
use petir::mathf::RealMath;


/// What a dataset's `digitised_by` carries once any of its points were
/// drawn freehand, so every export says the data are a freehand
/// reconstruction of a published curve, not numbers read off a table or
/// placed point by point.
pub const FREEHAND_MARK: &str = "freehand-reconstructed";

/// The default simplification tolerance, in source-image pixels: the
/// digitiser's ±0.5 px reading uncertainty for a placed point.
pub const DEFAULT_TOLERANCE_PX: f64 = 0.5;

/// How a drawn stroke becomes points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FreehandSettings {
    /// Largest distance, in source-image pixels, between a recorded point
    /// and the kept polyline. Values at or below zero keep every point.
    pub tolerance_px: f64,
    /// When `Some(spacing)`, points are added along the kept polyline every
    /// `spacing` source-image pixels (every kept vertex stays). `None`, the
    /// default, keeps the simplified points alone.
    pub resample_px: Option<f64>,
}

impl Default for FreehandSettings {
    fn default() -> Self {
        Self {
            tolerance_px: DEFAULT_TOLERANCE_PX,
            resample_px: None,
        }
    }
}

/// The points a drawn stroke keeps, in the order it was drawn.
///
/// Non-finite positions are dropped, then repeats of the same position
/// (a hand at rest emits many), then [`simplify`] and, when asked,
/// [`resample`]. A stroke of fewer than two distinct points returns what it
/// has: the caller decides whether a click is a stroke.
pub fn reconstruct(raw: &[(f64, f64)], settings: &FreehandSettings) -> Vec<(f64, f64)> {
    let path = clean(raw);
    let kept = simplify(&path, settings.tolerance_px);
    match settings.resample_px {
        Some(spacing) => resample(&kept, spacing),
        None => kept,
    }
}

/// `raw` without non-finite positions and without consecutive repeats.
pub fn clean(raw: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = Vec::with_capacity(raw.len());
    for &(x, y) in raw {
        if !x.is_finite() || !y.is_finite() {
            continue;
        }
        if out.last() == Some(&(x, y)) {
            continue;
        }
        out.push((x, y));
    }
    out
}

/// Distance from `p` to the segment `a`–`b` (to `a` when the two coincide).
pub fn distance_to_segment(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (cx, cy) = (a.0 + t * dx, a.1 + t * dy);
    ((p.0 - cx).r_powi(2) + (p.1 - cy).r_powi(2)).sqrt()
}

/// Indices into `path` of the points [`simplify`] keeps, in increasing order.
///
/// Ramer–Douglas–Peucker on segments, iterative (an explicit stack, so a
/// long stroke cannot overflow the call stack). Ties go to the earliest
/// point, so the result depends on the input alone.
pub fn simplify_indices(path: &[(f64, f64)], tolerance_px: f64) -> Vec<usize> {
    let n = path.len();
    if n <= 2 || !(tolerance_px > 0.0) {
        return (0..n).collect();
    }
    let mut keep = vec![false; n];
    keep[0] = true;
    keep[n - 1] = true;
    let mut spans: Vec<(usize, usize)> = vec![(0, n - 1)];
    while let Some((first, last)) = spans.pop() {
        if last <= first + 1 {
            continue;
        }
        let (mut worst, mut at) = (0.0_f64, first);
        for i in first + 1..last {
            let d = distance_to_segment(path[i], path[first], path[last]);
            if d > worst {
                worst = d;
                at = i;
            }
        }
        if worst > tolerance_px {
            keep[at] = true;
            spans.push((at, last));
            spans.push((first, at));
        }
    }
    (0..n).filter(|&i| keep[i]).collect()
}

/// The points of `path` that [`simplify_indices`] keeps.
pub fn simplify(path: &[(f64, f64)], tolerance_px: f64) -> Vec<(f64, f64)> {
    simplify_indices(path, tolerance_px)
        .into_iter()
        .map(|i| path[i])
        .collect()
}

/// The largest distance from a point of `path` to the segment of the kept
/// polyline (`kept`, indices into `path`, increasing) whose span holds it:
/// the error bound [`simplify`] promises, measured.
pub fn max_deviation(path: &[(f64, f64)], kept: &[usize]) -> f64 {
    let mut worst = 0.0_f64;
    for pair in kept.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        for p in &path[a..=b] {
            worst = worst.max(distance_to_segment(*p, path[a], path[b]));
        }
    }
    worst
}

/// Points along `polyline` every `spacing` pixels of arc length, with every
/// vertex of `polyline` kept, in order.
///
/// Each segment is split into equal parts no longer than `spacing`, so
/// nothing is placed off the polyline and no vertex moves. A spacing that is
/// not a positive number returns the polyline unchanged.
pub fn resample(polyline: &[(f64, f64)], spacing: f64) -> Vec<(f64, f64)> {
    if polyline.len() < 2 || !(spacing > 0.0) || !spacing.is_finite() {
        return polyline.to_vec();
    }
    let mut out: Vec<(f64, f64)> = Vec::with_capacity(polyline.len());
    out.push(polyline[0]);
    for pair in polyline.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let len = ((b.0 - a.0).r_powi(2) + (b.1 - a.1).r_powi(2)).sqrt();
        let parts = (len / spacing).ceil().max(1.0) as usize;
        for k in 1..parts {
            let t = k as f64 / parts as f64;
            out.push((a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1)));
        }
        out.push(b);
    }
    out
}

/// One position in a saved freehand record: point `k` (from 0, drawing
/// order) of stroke `stroke`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StrokePosition {
    /// The stroke's number within its series.
    pub stroke: u32,
    /// The point's place in that stroke, from 0, in drawing order.
    pub k: usize,
}

/// The freehand record of a series, as saved in the digitisation's
/// `[extraction]` table (maintainer, 2026-12-17, #2142: "Metadata table, so
/// it is easy to plot csv"): the CSV stays `x, y`, sorted by x, and this
/// says, for each CSV row in turn, `s:k` (point `k` of stroke `s`) or `-`
/// (a point not drawn freehand), separated by spaces.
///
/// `strokes` is each point's stroke in stored (drawing) order; `rows` is
/// the CSV's row order as indices into it. `None` when no point has a
/// stroke, so a series without freehand points records nothing.
pub fn record(strokes: &[Option<u32>], rows: &[usize]) -> Option<String> {
    if strokes.iter().all(|s| s.is_none()) {
        return None;
    }
    let mut seen: Vec<(u32, usize)> = Vec::new();
    let mut place: Vec<Option<StrokePosition>> = Vec::with_capacity(strokes.len());
    for s in strokes {
        place.push(s.map(|stroke| {
            let k = match seen.iter_mut().find(|(n, _)| *n == stroke) {
                Some((_, count)) => {
                    *count += 1;
                    *count - 1
                }
                None => {
                    seen.push((stroke, 1));
                    0
                }
            };
            StrokePosition { stroke, k }
        }));
    }
    let tokens: Vec<String> = rows
        .iter()
        .map(|&i| match place.get(i).copied().flatten() {
            Some(p) => format!("{}:{}", p.stroke, p.k),
            None => "-".to_string(),
        })
        .collect();
    Some(tokens.join(" "))
}

/// Read a [`record`] back for a series of `rows` CSV rows. `None` when it
/// does not describe exactly that many rows or a token does not parse: a
/// record that disagrees with its CSV is not guessed at.
pub fn parse_record(text: &str, rows: usize) -> Option<Vec<Option<StrokePosition>>> {
    let mut out: Vec<Option<StrokePosition>> = Vec::with_capacity(rows);
    for token in text.split_whitespace() {
        if token == "-" {
            out.push(None);
            continue;
        }
        let (s, k) = token.split_once(':')?;
        let stroke = match s.parse::<u32>() {
            Ok(n) => n,
            Err(_) => return None,
        };
        let k = match k.parse::<usize>() {
            Ok(n) => n,
            Err(_) => return None,
        };
        out.push(Some(StrokePosition { stroke, k }));
    }
    (out.len() == rows).then_some(out)
}

/// The order to rebuild a saved series in, as indices into its CSV rows:
/// rows not drawn freehand in CSV order, and each stroke whole, in drawing
/// order, where its first row falls. Each stroke comes back contiguous, so
/// its ink is drawn again.
pub fn drawing_order(positions: &[Option<StrokePosition>]) -> Vec<usize> {
    let mut order: Vec<usize> = Vec::with_capacity(positions.len());
    let mut placed: Vec<u32> = Vec::new();
    for (row, p) in positions.iter().enumerate() {
        match p {
            None => order.push(row),
            Some(p) if placed.contains(&p.stroke) => {}
            Some(p) => {
                placed.push(p.stroke);
                let mut stroke: Vec<(usize, usize)> = positions
                    .iter()
                    .enumerate()
                    .filter_map(|(r, q)| match q {
                        Some(q) if q.stroke == p.stroke => Some((q.k, r)),
                        _ => None,
                    })
                    .collect();
                stroke.sort();
                order.extend(stroke.into_iter().map(|(_, r)| r));
            }
        }
    }
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sampled curve, `n` points over `x` in `[0, 400]`.
    fn sampled(n: usize, f: fn(f64) -> f64) -> Vec<(f64, f64)> {
        (0..n)
            .map(|i| {
                let x = 400.0 * i as f64 / (n - 1) as f64;
                (x, f(x))
            })
            .collect()
    }

    fn oscillation(x: f64) -> f64 {
        200.0 + 30.0 * (x / 12.0).sin()
    }

    #[test]
    fn the_ends_of_a_stroke_are_always_kept() {
        let path = sampled(500, oscillation);
        for tol in [0.1, 0.5, 2.0, 50.0] {
            let kept = simplify(&path, tol);
            assert_eq!(kept.first(), path.first(), "tolerance {tol}");
            assert_eq!(kept.last(), path.last(), "tolerance {tol}");
        }
    }

    #[test]
    fn a_straight_run_collapses_to_its_ends() {
        let path: Vec<(f64, f64)> = (0..300).map(|i| (i as f64, 100.0 + 0.5 * i as f64)).collect();
        assert_eq!(simplify(&path, DEFAULT_TOLERANCE_PX), vec![path[0], path[299]]);
    }

    #[test]
    fn a_sharp_bend_keeps_its_corner() {
        // Up a ramp, then a step down: a transient.
        let mut path: Vec<(f64, f64)> = (0..=100).map(|i| (i as f64, 300.0 - 2.0 * i as f64)).collect();
        path.extend((1..=100).map(|i| (100.0 + i as f64, 100.0)));
        let kept = simplify(&path, DEFAULT_TOLERANCE_PX);
        assert_eq!(kept, vec![(0.0, 300.0), (100.0, 100.0), (200.0, 100.0)]);
    }

    /// The declared bound holds, and every peak and trough of an oscillation
    /// is represented within it.
    #[test]
    fn an_oscillation_keeps_its_extrema_within_the_tolerance() {
        let path = sampled(2000, oscillation);
        for tol in [0.25, 0.5, 1.0] {
            let idx = simplify_indices(&path, tol);
            let dev = max_deviation(&path, &idx);
            assert!(dev <= tol, "deviation {dev} over tolerance {tol}");
            let kept: Vec<(f64, f64)> = idx.iter().map(|&i| path[i]).collect();
            let (lo, hi) = kept
                .iter()
                .fold((f64::MAX, f64::MIN), |(lo, hi), p| (lo.min(p.1), hi.max(p.1)));
            assert!((hi - 230.0).abs() <= tol + 1e-3, "peak {hi} at tolerance {tol}");
            assert!((lo - 170.0).abs() <= tol + 1e-3, "trough {lo} at tolerance {tol}");
            // Far fewer points than the pointer gave.
            assert!(kept.len() < path.len() / 4, "{} of {}", kept.len(), path.len());
        }
    }

    /// The same curve drawn by a fast and a slow input device gives the same
    /// shape: each kept polyline is within the tolerance of the dense curve.
    #[test]
    fn the_kept_shape_does_not_depend_on_the_input_rate() {
        let truth = sampled(8000, oscillation);
        for n in [400, 1500, 8000] {
            let kept = simplify(&sampled(n, oscillation), DEFAULT_TOLERANCE_PX);
            let worst = truth
                .iter()
                .map(|&p| {
                    kept.windows(2)
                        .map(|s| distance_to_segment(p, s[0], s[1]))
                        .fold(f64::MAX, f64::min)
                })
                .fold(0.0, f64::max);
            // The tolerance, plus the chord error of the sparsest sampling
            // (1 px steps on a curve of radius 4.8 px at its peaks: 0.03 px).
            assert!(worst <= DEFAULT_TOLERANCE_PX + 0.05, "{n} samples: {worst}");
        }
    }

    /// A stroke that doubles back (non-monotonic x) keeps its turn and its
    /// drawing order.
    #[test]
    fn a_stroke_that_doubles_back_keeps_its_order_and_its_turn() {
        let mut path: Vec<(f64, f64)> = (0..=100).map(|i| (i as f64, 50.0)).collect();
        path.extend((1..=60).map(|i| (100.0 - i as f64, 50.0 + 0.1 * i as f64)));
        let kept = simplify(&path, DEFAULT_TOLERANCE_PX);
        assert_eq!(kept[0], (0.0, 50.0));
        assert!(kept.contains(&(100.0, 50.0)), "{kept:?}");
        assert_eq!(*kept.last().unwrap(), (40.0, 56.0));
        let turn = kept.iter().position(|p| *p == (100.0, 50.0)).unwrap();
        assert!(kept[..turn].windows(2).all(|w| w[1].0 > w[0].0));
        assert!(kept[turn..].windows(2).all(|w| w[1].0 < w[0].0));
    }

    /// A record lists the CSV's rows (sorted by x) with each one's place in
    /// its stroke, reads back, and rebuilds the strokes in drawing order.
    #[test]
    fn a_freehand_record_round_trips_a_looping_stroke() {
        // Stored (drawing) order: stroke 1 goes right then back left; a
        // hand-placed point; stroke 2.
        let xs: [f64; 6] = [10.0, 30.0, 20.0, 5.0, 40.0, 50.0];
        let strokes = [Some(1), Some(1), Some(1), None, Some(2), Some(2)];
        let mut rows: Vec<usize> = (0..xs.len()).collect();
        rows.sort_by(|&a, &b| xs[a].total_cmp(&xs[b]));
        assert_eq!(rows, vec![3, 0, 2, 1, 4, 5]);
        let text = record(&strokes, &rows).unwrap();
        assert_eq!(text, "- 1:0 1:2 1:1 2:0 2:1");
        let back = parse_record(&text, rows.len()).unwrap();
        let rebuilt: Vec<usize> = drawing_order(&back).into_iter().map(|r| rows[r]).collect();
        assert_eq!(rebuilt, vec![3, 0, 1, 2, 4, 5], "each stroke whole, in drawing order");
        assert_eq!(record(&[None, None], &[0, 1]), None, "no strokes, no record");
        assert_eq!(parse_record(&text, 5), None, "a record for another row count is refused");
        assert_eq!(parse_record("1:x -", 2), None);
    }

    #[test]
    fn resampling_keeps_every_vertex_and_stays_on_the_polyline() {
        let poly = vec![(0.0, 0.0), (10.0, 0.0), (10.0, 25.0)];
        let out = resample(&poly, 4.0);
        for v in &poly {
            assert!(out.contains(v), "{v:?} lost");
        }
        for w in out.windows(2) {
            let step = ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt();
            assert!(step <= 4.0 + 1e-12, "{step}");
        }
        for p in &out {
            let d = poly
                .windows(2)
                .map(|s| distance_to_segment(*p, s[0], s[1]))
                .fold(f64::MAX, f64::min);
            assert!(d < 1e-12);
        }
        assert_eq!(resample(&poly, 0.0), poly);
    }

    #[test]
    fn reconstruct_drops_repeats_and_non_finite_points_and_is_deterministic() {
        let raw = vec![(0.0, 0.0), (0.0, 0.0), (f64::NAN, 1.0), (5.0, 5.0), (5.0, 5.0), (10.0, 0.0)];
        let a = reconstruct(&raw, &FreehandSettings::default());
        assert_eq!(a, vec![(0.0, 0.0), (5.0, 5.0), (10.0, 0.0)]);
        assert_eq!(a, reconstruct(&raw, &FreehandSettings::default()));
        let dense = reconstruct(
            &raw,
            &FreehandSettings {
                resample_px: Some(1.0),
                ..FreehandSettings::default()
            },
        );
        assert!(dense.len() > a.len());
        assert_eq!(dense.first(), a.first());
        assert_eq!(dense.last(), a.last());
        // A tolerance of zero keeps every distinct point.
        let all = reconstruct(
            &raw,
            &FreehandSettings {
                tolerance_px: 0.0,
                resample_px: None,
            },
        );
        assert_eq!(all, clean(&raw));
    }
}
