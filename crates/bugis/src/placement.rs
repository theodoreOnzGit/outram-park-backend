// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 OUTRAM PARK contributors
//! **Absolute widget placement** for the hand-laid-out simulator canvases
//! (gh:#2089, maintainer: "make BUGIS the central GUI crate").
//!
//! The CIET, FHR and BOON LAY simulators each carried the same three
//! placement helpers (five copies, as methods on their app structs) and the
//! same "Powered by egui and eframe" footer (six copies). This is the one
//! copy; each app keeps a one-line wrapper with its old signature.
//!
//! All sizes are egui logical points (the copies said "pixels").

use egui::{Pos2, Rect, Response, Ui, Widget};

/// The narrowest side a placed widget is given, in points: a long, thin
/// widget never shrinks below a finger-sized width.
pub const MIN_BREADTH: f32 = 30.0;

/// The rectangle of width `width` and height `height` centred on
/// `(centre_x, centre_y)`.
#[must_use]
pub fn centred_rect(centre_x: f32, centre_y: f32, width: f32, height: f32) -> Rect {
    Rect {
        min: Pos2 {
            x: centre_x - 0.5 * width,
            y: centre_y - 0.5 * height,
        },
        max: Pos2 {
            x: centre_x + 0.5 * width,
            y: centre_y + 0.5 * height,
        },
    }
}

/// Put `widget` in the rectangle of the given size centred on the given point.
pub fn put_widget_with_size_and_centre(
    ui: &mut Ui,
    widget: impl Widget,
    centre_x: f32,
    centre_y: f32,
    width: f32,
    height: f32,
) -> Response {
    ui.put(centred_rect(centre_x, centre_y, width, height), widget)
}

/// Put a vertical `widget`: `length` tall, `length / aspect_ratio` wide (at
/// least [`MIN_BREADTH`]). `aspect_ratio` is the long side over the short one.
pub fn place_vertical_widget_with_length(
    ui: &mut Ui,
    widget: impl Widget,
    centre_x: f32,
    centre_y: f32,
    length: f32,
    aspect_ratio: f32,
) -> Response {
    let (width, height) = vertical_size(length, aspect_ratio);
    put_widget_with_size_and_centre(ui, widget, centre_x, centre_y, width, height)
}

/// Put a horizontal `widget`: `length` wide, `length / aspect_ratio` tall (at
/// least [`MIN_BREADTH`]). `aspect_ratio` is the long side over the short one.
pub fn place_horizontal_widget_with_length(
    ui: &mut Ui,
    widget: impl Widget,
    centre_x: f32,
    centre_y: f32,
    length: f32,
    aspect_ratio: f32,
) -> Response {
    let (height, width) = vertical_size(length, aspect_ratio);
    put_widget_with_size_and_centre(ui, widget, centre_x, centre_y, width, height)
}

/// `(breadth, length)` of a widget `length` long with the given aspect ratio,
/// the breadth held at [`MIN_BREADTH`] or more.
fn vertical_size(length: f32, aspect_ratio: f32) -> (f32, f32) {
    let breadth = length / aspect_ratio;
    if breadth < MIN_BREADTH {
        (MIN_BREADTH, length)
    } else {
        (breadth, length)
    }
}

/// The "Powered by egui and eframe." footer line, with both links.
pub fn powered_by_egui_and_eframe(ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.label("Powered by ");
        ui.hyperlink_to("egui", "https://github.com/emilk/egui");
        ui.label(" and ");
        ui.hyperlink_to(
            "eframe",
            "https://github.com/emilk/egui/tree/master/crates/eframe",
        );
        ui.label(".");
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs `f` in one headless frame (after a warm-up for the fonts).
    fn in_a_frame(mut f: impl FnMut(&mut Ui)) {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::Vec2::new(800.0, 600.0))),
            ..Default::default()
        };
        let _ = ctx.run_ui(input.clone(), |_| {});
        let _ = ctx.run_ui(input, |ui| f(ui));
    }

    /// A widget that fills whatever rectangle it is given.
    fn filler(ui: &mut Ui) -> Response {
        ui.allocate_rect(ui.max_rect(), egui::Sense::hover())
    }

    #[test]
    fn widgets_land_where_the_copies_put_them() {
        in_a_frame(|ui| {
            let r = put_widget_with_size_and_centre(ui, filler, 100.0, 50.0, 40.0, 20.0);
            assert_eq!(r.rect, Rect::from_min_max(Pos2::new(80.0, 40.0), Pos2::new(120.0, 60.0)));
            // 60 long at ratio 4 would be 15 wide: held at 30.
            let v = place_vertical_widget_with_length(ui, filler, 200.0, 200.0, 60.0, 4.0);
            assert_eq!(v.rect.size(), egui::Vec2::new(30.0, 60.0));
            let h = place_horizontal_widget_with_length(ui, filler, 300.0, 300.0, 200.0, 4.0);
            assert_eq!(h.rect.size(), egui::Vec2::new(200.0, 50.0));
            powered_by_egui_and_eframe(ui);
        });
    }
}
