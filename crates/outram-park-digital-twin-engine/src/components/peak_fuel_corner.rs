// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 OUTRAM PARK contributors

//! **The HTGR simulators' peak-fuel corner** (gh:#2036, epic gh:#2035).
//!
//! Maintainer, 2026-12-01: "make it a feature in the htr10 and any future
//! htgr simulator that the bottom right (or top right) of the plant
//! diagnostics page shld be the peak fuel temp graph (depending where steam
//! generator is, so that graph doesn't obscure it)".
//!
//! An HTGR simulator's plant page lays a panel over its main view: the live
//! peak fuel (kernel) temperature in large type over a graph of it against
//! time. This module holds the three parts every HTGR simulator shares:
//!
//! - [`corner_size`]: how big the panel is, from the view. It is the size
//!   `htgr_sim_v1` settled on (maintainer, 2026-12-01: "slightly less
//!   real-estate, don't let it cover the steam generator"): 38 % of the width
//!   (220 to 400 points) and 36 % of the height (180 to 280 points).
//! - [`choose_corner`]: **bottom right**, unless the steam generator as drawn
//!   on screen lies under it, then **top right**; when it lies under both,
//!   the corner it overlaps less (bottom right on a tie).
//! - [`fit_corner`]: when the steam generator lies under both corners at
//!   that size (a phone in landscape, where it runs the height of the view),
//!   the panel **shrinks until it is clear** (maintainer, 2026-12-01: "Shrink
//!   to fit"), down to [`COMPACT`], a card with the value only; the graph is
//!   drawn only while the panel is at least [`GRAPH_MIN`].
//! - [`draw_peak_fuel_corner`]: the panel itself.
//!
//! The simulator supplies the numbers (the live value's text, the history in
//! its display unit) and the steam generator's screen rectangle (for the
//! HTR-10 plant, `bugis::components::htr10_plant::draw_htr10_plant_layout`
//! reports it). Nothing here computes a physical quantity.

use egui::{Rect, Ui, Vec2};
use egui_plot::{Line, Plot, PlotPoints};

/// Gap between the panel and the view's edges, in points.
pub const CORNER_MARGIN: f32 = 6.0;

/// The smallest the panel shrinks to: the label and the value, no graph.
pub const COMPACT: Vec2 = Vec2::new(170.0, 72.0);

/// The smallest panel that still carries the graph under the value.
pub const GRAPH_MIN: Vec2 = Vec2::new(200.0, 160.0);

/// Steps between the full size and [`COMPACT`] tried on each axis by
/// [`fit_corner`].
const SHRINK_STEPS: usize = 24;

/// Which corner of the view the panel takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Corner {
    /// The default.
    BottomRight,
    /// When the steam generator lies under the bottom-right corner.
    TopRight,
}

/// The panel's size in `view` (see the module docs): 38 % of the width
/// between 220 and 400 points, 36 % of the height between 180 and 280, never
/// wider or taller than the view less two margins.
#[must_use]
pub fn corner_size(view: Rect) -> Vec2 {
    let fit = |share: f32, lo: f32, hi: f32, extent: f32| (extent * share).clamp(lo, hi).min(extent - 2.0 * CORNER_MARGIN).max(0.0);
    Vec2::new(fit(0.38, 220.0, 400.0, view.width()), fit(0.36, 180.0, 280.0, view.height()))
}

/// The panel's rectangle of `size` in `corner` of `view`, [`CORNER_MARGIN`]
/// in from its edges.
#[must_use]
pub fn corner_rect(view: Rect, size: Vec2, corner: Corner) -> Rect {
    let right = view.right() - CORNER_MARGIN;
    match corner {
        Corner::BottomRight => Rect::from_min_size(egui::pos2(right - size.x, view.bottom() - CORNER_MARGIN - size.y), size),
        Corner::TopRight => Rect::from_min_size(egui::pos2(right - size.x, view.top() + CORNER_MARGIN), size),
    }
}

/// Area of `a` and `b`'s overlap, zero when they do not overlap.
fn overlap_area(a: Rect, b: Rect) -> f32 {
    let i = a.intersect(b);
    if i.is_positive() {
        i.area()
    } else {
        0.0
    }
}

/// The corner for a panel of `size` in `view` that keeps clear of
/// `steam_generator` (its on-screen box, or `None` when the page draws none):
/// bottom right unless the steam generator overlaps it more than the top
/// right.
#[must_use]
pub fn choose_corner(view: Rect, size: Vec2, steam_generator: Option<Rect>) -> Corner {
    let Some(sg) = steam_generator else { return Corner::BottomRight };
    let bottom = overlap_area(corner_rect(view, size, Corner::BottomRight), sg);
    let top = overlap_area(corner_rect(view, size, Corner::TopRight), sg);
    if bottom <= top {
        Corner::BottomRight
    } else {
        Corner::TopRight
    }
}

/// Where the panel goes, how big it is, and whether it has room for the
/// graph.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CornerFit {
    /// The corner it takes.
    pub corner: Corner,
    /// Its rectangle on screen.
    pub rect: Rect,
    /// Whether the graph is drawn (the panel is at least [`GRAPH_MIN`]).
    pub show_graph: bool,
}

/// The panel's corner, size and content for `view` and `steam_generator`.
///
/// At [`corner_size`], the corner [`choose_corner`] picks. If the steam
/// generator still lies under it, the largest panel (by area, between the
/// full size and [`COMPACT`] on each axis) that is clear of it in either
/// corner, bottom right on a tie; if none is clear even at [`COMPACT`],
/// [`COMPACT`] in the corner it overlaps less.
#[must_use]
pub fn fit_corner(view: Rect, steam_generator: Option<Rect>) -> CornerFit {
    let full = corner_size(view);
    let fit = |corner: Corner, size: Vec2| {
        let rect = corner_rect(view, size, corner);
        CornerFit { corner, rect, show_graph: size.x >= GRAPH_MIN.x && size.y >= GRAPH_MIN.y }
    };
    let corner = choose_corner(view, full, steam_generator);
    let Some(sg) = steam_generator else { return fit(corner, full) };
    if overlap_area(corner_rect(view, full, corner), sg) == 0.0 {
        return fit(corner, full);
    }
    let small = Vec2::new(COMPACT.x.min(full.x), COMPACT.y.min(full.y));
    let mut best: Option<(f32, Corner, Vec2)> = None;
    for corner in [Corner::BottomRight, Corner::TopRight] {
        for i in 0..=SHRINK_STEPS {
            for j in 0..=SHRINK_STEPS {
                let a = i as f32 / SHRINK_STEPS as f32;
                let b = j as f32 / SHRINK_STEPS as f32;
                let size = Vec2::new(full.x + (small.x - full.x) * a, full.y + (small.y - full.y) * b);
                if overlap_area(corner_rect(view, size, corner), sg) > 0.0 {
                    continue;
                }
                let area = size.x * size.y;
                let better = match best {
                    Some((best_area, _, _)) => area > best_area,
                    None => true,
                };
                if better {
                    best = Some((area, corner, size));
                }
            }
        }
    }
    match best {
        Some((_, corner, size)) => fit(corner, size),
        None => fit(choose_corner(view, small, Some(sg)), small),
    }
}

/// What the panel shows. The simulator fills it from its own model.
#[derive(Debug, Clone, PartialEq)]
pub struct PeakFuelCornerContent {
    /// The heading, e.g. "Peak fuel, live".
    pub label: String,
    /// Hover text on the heading and the value: what the number is.
    pub hover: String,
    /// The live value, already formatted in the display unit.
    pub value_text: String,
    /// The history, `[time s, temperature]` in the display unit.
    pub series: Vec<[f64; 2]>,
    /// The display unit's symbol, for the y axis.
    pub unit_symbol: String,
}

/// Draw the peak-fuel panel over `view` (the plant page's main view), where
/// [`fit_corner`] puts it for `steam_generator`. Returns the rectangle it
/// took. `id` keeps two panels' plots apart.
///
/// GUI drawing code, exempt from a reaching test (egui paint cannot be
/// driven here); its geometry is the tested [`corner_size`],
/// [`choose_corner`], [`fit_corner`] and [`corner_rect`].
pub fn draw_peak_fuel_corner(ui: &mut Ui, view: Rect, steam_generator: Option<Rect>, content: &PeakFuelCornerContent, id: &str) -> Rect {
    let CornerFit { rect, show_graph, .. } = fit_corner(view, steam_generator);
    let colour = egui::Color32::from_rgb(230, 130, 50);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    egui::Frame::popup(child.style())
        .fill(child.visuals().extreme_bg_color.gamma_multiply(0.9))
        .show(&mut child, |ui| {
            ui.label(egui::RichText::new(&content.label).small().strong()).on_hover_text(&content.hover);
            ui.label(egui::RichText::new(&content.value_text).size(32.0).strong().color(colour))
                .on_hover_text(&content.hover);
            if !show_graph {
                return;
            }
            let series: Vec<[f64; 2]> = content.series.iter().copied().filter(|[_, v]| v.is_finite()).collect();
            Plot::new(id)
                .height(ui.available_height().max(60.0))
                .width(ui.available_width())
                .allow_drag(false)
                .allow_zoom(false)
                .allow_scroll(false)
                .allow_boxed_zoom(false)
                .x_axis_label("time [s]")
                .y_axis_label(format!("[{}]", content.unit_symbol))
                .show(ui, |plot_ui| {
                    plot_ui.line(Line::new(content.label.clone(), PlotPoints::from(series)).color(colour));
                });
        });
    rect
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> Rect {
        Rect::from_min_size(egui::pos2(0.0, 0.0), Vec2::new(1200.0, 800.0))
    }

    /// The size is the maintainer's: 38 % / 36 % of the view inside the
    /// clamps, and never more than the view less its margins (a phone).
    #[test]
    fn the_corner_size_is_the_maintainers_and_fits_a_phone() {
        assert_eq!(corner_size(view()), Vec2::new(400.0, 280.0));
        let mid = Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(800.0, 600.0));
        let s = corner_size(mid);
        assert!((s.x - 304.0).abs() < 1e-3 && (s.y - 216.0).abs() < 1e-3, "{s:?}");
        let phone = Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(200.0, 150.0));
        let s = corner_size(phone);
        assert_eq!(s, Vec2::new(200.0 - 2.0 * CORNER_MARGIN, 150.0 - 2.0 * CORNER_MARGIN));
    }

    /// Bottom right by default and with the steam generator elsewhere; top
    /// right when it lies under the bottom right; the lesser overlap when it
    /// lies under both; bottom right on a tie.
    #[test]
    fn the_corner_keeps_clear_of_the_steam_generator() {
        let v = view();
        let size = corner_size(v);
        assert_eq!(choose_corner(v, size, None), Corner::BottomRight);
        let left = Rect::from_min_size(egui::pos2(100.0, 100.0), Vec2::new(150.0, 400.0));
        assert_eq!(choose_corner(v, size, Some(left)), Corner::BottomRight);
        let bottom_right = Rect::from_min_size(egui::pos2(900.0, 600.0), Vec2::new(150.0, 150.0));
        assert_eq!(choose_corner(v, size, Some(bottom_right)), Corner::TopRight);
        let tall_more_low = Rect::from_min_size(egui::pos2(900.0, 200.0), Vec2::new(150.0, 580.0));
        assert_eq!(choose_corner(v, size, Some(tall_more_low)), Corner::TopRight);
        let tall_more_high = Rect::from_min_size(egui::pos2(900.0, 10.0), Vec2::new(150.0, 580.0));
        assert_eq!(choose_corner(v, size, Some(tall_more_high)), Corner::BottomRight);
        let whole_right = Rect::from_min_size(egui::pos2(700.0, 0.0), Vec2::new(500.0, 800.0));
        assert_eq!(choose_corner(v, size, Some(whole_right)), Corner::BottomRight);
        // The rectangle chosen is inside the view, at the margin.
        let r = corner_rect(v, size, Corner::TopRight);
        assert_eq!((r.right(), r.top()), (v.right() - CORNER_MARGIN, v.top() + CORNER_MARGIN));
        let r = corner_rect(v, size, Corner::BottomRight);
        assert_eq!((r.right(), r.bottom()), (v.right() - CORNER_MARGIN, v.bottom() - CORNER_MARGIN));
    }

    /// A clear corner keeps the full size and the graph.
    #[test]
    fn a_clear_corner_keeps_the_full_size() {
        let v = view();
        let f = fit_corner(v, Some(Rect::from_min_size(egui::pos2(100.0, 100.0), Vec2::new(150.0, 400.0))));
        assert_eq!(f.corner, Corner::BottomRight);
        assert_eq!(f.rect.size(), corner_size(v));
        assert!(f.show_graph);
        let f = fit_corner(v, Some(Rect::from_min_size(egui::pos2(900.0, 600.0), Vec2::new(150.0, 150.0))));
        assert_eq!((f.corner, f.rect.size()), (Corner::TopRight, corner_size(v)));
    }

    /// A phone in landscape (the 2026-12-01 screenshot): a view about
    /// 330 pt tall with the steam generator running down most of it, about
    /// 140 pt from the right edge (less than [`COMPACT`] is wide). The panel
    /// shrinks until it is clear of it, keeping inside the view: here a
    /// wide, short card under the steam generator.
    #[test]
    fn the_corner_shrinks_clear_of_a_steam_generator_under_both_corners() {
        let v = Rect::from_min_size(egui::pos2(450.0, 110.0), Vec2::new(390.0, 330.0));
        let sg = Rect::from_min_max(egui::pos2(620.0, 115.0), egui::pos2(696.0, 350.0));
        let full = corner_size(v);
        assert!(corner_rect(v, full, Corner::BottomRight).intersects(sg));
        assert!(corner_rect(v, full, Corner::TopRight).intersects(sg));
        let f = fit_corner(v, Some(sg));
        assert!(!f.rect.intersect(sg).is_positive(), "{f:?}");
        assert!(v.contains_rect(f.rect), "{f:?}");
        assert!(f.rect.width() >= COMPACT.x.min(full.x) && f.rect.height() >= COMPACT.y.min(full.y));
        assert!(f.rect.width() < full.x || f.rect.height() < full.y);
    }

    /// When nothing is clear even at the compact size, the compact card goes
    /// in the corner it overlaps less, without the graph.
    #[test]
    fn with_no_room_the_compact_card_takes_the_lesser_overlap() {
        let v = view();
        let sg = Rect::from_min_size(egui::pos2(900.0, 10.0), Vec2::new(300.0, 790.0));
        let f = fit_corner(v, Some(sg));
        assert_eq!(f.rect.size(), COMPACT);
        assert!(!f.show_graph);
        assert_eq!(f.corner, Corner::TopRight);
    }
}
