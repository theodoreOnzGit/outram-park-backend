// SPDX-License-Identifier: AGPL-3.0-only
//! # Freehand mode's pen stroke, drawn with `freedraw` (GitHub #2141)
//!
//! **Display only.** The digitiser's points come from the pointer's
//! trajectory through [`crate::digitiser::freehand::reconstruct`]; this
//! module turns the same trajectory, in screen coordinates, into ink:
//! `freedraw` (a port of perfect-freehand) processes the stroke's points,
//! and egui draws them as one antialiased (feathered) line of the pen's
//! width, with round ends. Nothing here writes to the dataset, and what is
//! drawn is never read back as coordinates
//! (`a_freehand_stroke_keeps_its_path_and_draws_as_ink` checks that zoom
//! and smoothed ink change no stored point).
//!
//! ~~`freedraw`'s outline polygon, filled as triangles (`earcutr`).~~
//! **CHANGED 2026-12-17, before it shipped:** the headless pictures showed
//! the fill breaking wherever the outline crosses itself, which a traced
//! oscillation does at every turn (long streaks across the figure, a large
//! filled triangle at a reversal). A stroked line has no such failure, so
//! the ink is egui's line along `freedraw`'s stroke points.
//!
//! The width is constant (no pressure: a varying width would suggest
//! something about the data that is not there). "Smooth the drawn line"
//! turns on `freedraw`'s streamline, which moves the *ink* only; it is off
//! by default, so the ink follows the hand.

use eframe::egui::{Color32, Pos2, Shape, Stroke};

/// The pen: what the stroke looks like. Session state, not saved: the
/// saved digitisation is its points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Pen {
    /// Ink colour.
    pub(crate) colour: Color32,
    /// Stroke width in screen points.
    pub(crate) width: f32,
    /// Whether `freedraw` smooths the drawn outline (display only).
    pub(crate) smooth: bool,
}

impl Default for Pen {
    fn default() -> Self {
        Self {
            // Magenta: rare in published figures, so the ink stays visible
            // over black, red and blue curves.
            colour: Color32::from_rgb(220, 40, 170),
            width: 3.0,
            smooth: false,
        }
    }
}

/// The points the ink is drawn through: `freedraw`'s stroke points for
/// `points` (streamlined when `pen.smooth`, otherwise the pointer's own
/// positions), or `points` itself when `freedraw` keeps fewer than two.
pub(crate) fn centreline(points: &[Pos2], pen: &Pen) -> Vec<Pos2> {
    let input: Vec<freedraw::InputPoint> = points
        .iter()
        .map(|p| freedraw::InputPoint::Array([p.x as f64, p.y as f64], None))
        .collect();
    let options = freedraw::StrokeOptions {
        size: Some(pen.width as f64),
        streamline: Some(if pen.smooth { 0.5 } else { 0.0 }),
        simulate_pressure: Some(false),
        last: Some(true),
        ..freedraw::StrokeOptions::default()
    };
    let line: Vec<Pos2> = freedraw::get_stroke_points(&input, &options)
        .into_iter()
        .filter(|p| p.point[0].is_finite() && p.point[1].is_finite())
        .map(|p| Pos2::new(p.point[0] as f32, p.point[1] as f32))
        .collect();
    match line.len() {
        0 | 1 => points.to_vec(),
        _ => line,
    }
}

/// The shapes that draw a stroke through `points`: an antialiased line of
/// the pen's width and colour, with round ends. Nothing for fewer than two
/// points.
pub(crate) fn stroke_shapes(points: &[Pos2], pen: &Pen) -> Vec<Shape> {
    if points.len() < 2 {
        return Vec::new();
    }
    let line = centreline(points, pen);
    let (first, last) = (line[0], line[line.len() - 1]);
    vec![
        Shape::line(line, Stroke::new(pen.width, pen.colour)),
        Shape::circle_filled(first, pen.width / 2.0, pen.colour),
        Shape::circle_filled(last, pen.width / 2.0, pen.colour),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zigzag() -> Vec<Pos2> {
        (0..60)
            .map(|i| Pos2::new(10.0 + 4.0 * i as f32, 100.0 + if i % 2 == 0 { 0.0 } else { 25.0 }))
            .collect()
    }

    #[test]
    fn a_stroke_is_one_line_of_ink_along_its_trajectory() {
        let pts = zigzag();
        let pen = Pen::default();
        let shapes = stroke_shapes(&pts, &pen);
        assert_eq!(shapes.len(), 3, "the line and its two round ends");
        let Shape::Path(path) = &shapes[0] else {
            panic!("the first shape is the line: {:?}", shapes[0]);
        };
        assert_eq!(path.stroke.width, pen.width);
        // Unsmoothed, the ink goes through the pointer's own positions.
        for p in &path.points {
            let d = pts
                .windows(2)
                .map(|s| {
                    crate::digitiser::freehand::distance_to_segment(
                        (p.x as f64, p.y as f64),
                        (s[0].x as f64, s[0].y as f64),
                        (s[1].x as f64, s[1].y as f64),
                    )
                })
                .fold(f64::MAX, f64::min);
            assert!(d < 1e-3, "ink {d} off the stroke");
        }
        assert_eq!(*path.points.last().unwrap(), *pts.last().unwrap());
    }

    #[test]
    fn a_click_or_a_degenerate_stroke_draws_without_panicking() {
        let pen = Pen::default();
        assert!(stroke_shapes(&[Pos2::new(1.0, 1.0)], &pen).is_empty());
        let same = [Pos2::new(5.0, 5.0), Pos2::new(5.0, 5.0)];
        assert!(!stroke_shapes(&same, &pen).is_empty());
        let smooth = Pen { smooth: true, ..pen };
        assert!(!stroke_shapes(&zigzag(), &smooth).is_empty());
    }
}
