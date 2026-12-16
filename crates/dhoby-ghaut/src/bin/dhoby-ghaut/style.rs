//! The workbench's style system (gh:#586): one type scale, sizes derived from
//! it, and one UI scale the reader sets.
//!
//! On 2026-10-05 every font was doubled and then reverted the same day, the
//! maintainer asking to "settle styles systematically". This module is that
//! settlement's mechanism, with the values left to the reader:
//!
//! - **One type scale.** Every text size in the workbench is a [`Text`] token
//!   (tiny, small, body, emphasis, subheading, heading, title), never a bare
//!   number. egui's own text styles (Small, Body, Button, Monospace, Heading)
//!   are set from the same tokens in [`apply`], so a widget that uses the
//!   default style and one that sets a size agree.
//! - **Sizes derived from the type.** Panel and card widths, button heights
//!   and on-canvas spacing are multiples of the body size ([`em`]), so they
//!   move with the text instead of being hand-set in pixels.
//! - **One UI scale, the reader's.** Everything above is in egui points;
//!   [`UiScale`] sets egui's zoom factor, which multiplies text, widths and
//!   spacing together, so nothing overlaps at any scale. It is changed from
//!   the top bar (A− / A+ / reset) or with egui's Ctrl + / Ctrl − / Ctrl 0,
//!   is remembered between sessions in `~/.config/dhoby-ghaut/ui.toml`, and
//!   can be forced with `--ui-scale S`.
//! - **A default from the screen.** With nothing saved, a monitor at least
//!   2400 points wide (e.g. the maintainer's 2560×1440 at 108 dpi, which the
//!   OS reports at 1 pixel per point) starts at 1.25; anything smaller at 1.0.
//!   This is a starting point, not a decision: the reader's choice wins.

use std::path::PathBuf;

/// A step on the type scale. Sizes in egui points at UI scale 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Text {
    /// Labels inside small glyphs (the axis gizmo).
    Tiny,
    /// Secondary text: hints, captions, overlays on the main view.
    Small,
    /// Running text and most controls; the unit [`em`] is based on.
    Body,
    /// Buttons on the main view, emphasised values.
    Emphasis,
    /// Card titles and sub-headings.
    Subheading,
    /// Panel and step headings.
    Heading,
    /// The start screen's title.
    Title,
}

impl Text {
    /// The size in points at UI scale 1. A modular scale of about 1.15 per
    /// step from a 13 pt body (13 pt is egui's own body size rounded up).
    #[must_use]
    pub fn size(self) -> f32 {
        match self {
            Self::Tiny => 9.0,
            Self::Small => 11.5,
            Self::Body => 13.0,
            Self::Emphasis => 15.0,
            Self::Subheading => 17.5,
            Self::Heading => 20.0,
            Self::Title => 26.0,
        }
    }

    /// A proportional font at this size.
    #[must_use]
    pub fn font(self) -> egui::FontId {
        egui::FontId::proportional(self.size())
    }
}

/// `n` body-text ems, in points: the unit for widths and spacing.
#[must_use]
pub fn em(n: f32) -> f32 {
    n * Text::Body.size()
}

/// Height of a button drawn on the main view (emphasis text plus padding).
#[must_use]
pub fn button_height() -> f32 {
    Text::Emphasis.size() + em(1.0)
}

/// Set egui's text styles from the type scale. Called once at start-up.
pub fn apply(ctx: &egui::Context) {
    use egui::{FontFamily, FontId, TextStyle};
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Small, FontId::new(Text::Small.size(), FontFamily::Proportional)),
            (TextStyle::Body, FontId::new(Text::Body.size(), FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(Text::Body.size(), FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(Text::Body.size() - 0.5, FontFamily::Monospace)),
            (TextStyle::Heading, FontId::new(Text::Heading.size(), FontFamily::Proportional)),
        ]
        .into();
    });
}

/// The reader's UI scale: egui's zoom factor, remembered between sessions.
/// Since 2026-12-16 (#2129) the shared `bugis::ui_scale::UiScale`, which
/// kovan uses too; this module keeps the workbench's range and file.
pub use bugis::ui_scale::UiScale;

/// The range the buttons and the saved file are held to.
pub const SCALE_RANGE: (f32, f32) = (0.6, 3.0);

/// The saved scale, else `--ui-scale`, else a default from the monitor.
pub fn ui_scale(ctx: &egui::Context, cli: Option<f32>) -> UiScale {
    UiScale::new(ctx, cli, SCALE_RANGE, config_file(), "dhoby-ghaut UI scale (gh:#586); set from the top bar or Ctrl +/-")
}

fn config_file() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("dhoby-ghaut").join("ui.toml"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_type_scale_rises_monotonically_from_tiny_to_title() {
        let all = [
            Text::Tiny,
            Text::Small,
            Text::Body,
            Text::Emphasis,
            Text::Subheading,
            Text::Heading,
            Text::Title,
        ];
        assert!(all.windows(2).all(|w| w[0].size() < w[1].size()));
        assert!((em(2.0) - 2.0 * Text::Body.size()).abs() < 1e-6);
    }

    #[test]
    fn the_saved_scale_is_read_back() {
        assert_eq!(bugis::ui_scale::parse_scale("# c\nui_scale = 1.250\n"), Some(1.25));
        assert_eq!(bugis::ui_scale::parse_scale("other = 2\n"), None);
        assert!(config_file().map_or(true, |p| p.ends_with("dhoby-ghaut/ui.toml")));
    }
}
