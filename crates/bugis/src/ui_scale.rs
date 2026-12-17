// SPDX-License-Identifier: AGPL-3.0-only
//! The reader's UI scale, shared by every OUTRAM PARK GUI (GitHub #2129).
//!
//! Moved from `dhoby-ghaut`'s workbench (`src/bin/dhoby-ghaut/style.rs`,
//! gh:#586) so kovan and the workbench share one implementation (the
//! "BUGIS is the central GUI library" rule). It sets egui's zoom factor,
//! which multiplies text, widths and spacing together, so a layout that
//! works at 100 % works at any scale.
//!
//! - **Changed** with the A− / percentage / A+ group ([`UiScale::controls`])
//!   or egui's own Ctrl + / Ctrl − / Ctrl 0, which [`UiScale::sync`]
//!   follows.
//! - **Remembered** in a small file the application names, in the
//!   platform's config folder: never in a research library or a repository.
//!   With no file (a test, the browser) nothing is read or written.
//! - **A default from the screen.** With nothing saved, a monitor at least
//!   2400 points wide starts at 1.25, anything smaller at 1.0, held to the
//!   application's range. The reader's choice wins.

use std::path::PathBuf;
use std::string::{String, ToString};

/// The reader's UI scale: egui's zoom factor, remembered between sessions.
pub struct UiScale {
    /// The scale in force (1 = the type scale as written).
    pub scale: f32,
    /// What was last saved, so the file is written only on a change.
    saved: f32,
    /// A scale given on the command line wins for this session and is not
    /// saved.
    forced: bool,
    /// The lowest and highest scale the controls and the file are held to.
    range: (f32, f32),
    /// Where the scale is remembered; `None` remembers nothing.
    file: Option<PathBuf>,
    /// The first line written to the file, naming its owner.
    header: String,
    /// A scale [`Self::set`] asked egui for that egui has not applied yet:
    /// egui applies a zoom factor at the next frame, so until then its
    /// zoom is the old one and must not be followed back.
    pending: Option<f32>,
}

impl UiScale {
    /// The saved scale, else `cli`, else a default from the monitor, held
    /// to `range`, and applied to `ctx` now. `cli` wins and is not saved.
    /// `header` is the comment line the file starts with.
    pub fn new(ctx: &egui::Context, cli: Option<f32>, range: (f32, f32), file: Option<PathBuf>, header: &str) -> Self {
        let clamp = |s: f32| s.clamp(range.0, range.1);
        let (scale, forced) = match cli {
            Some(s) => (clamp(s), true),
            None => match file.as_ref().and_then(load) {
                Some(s) => (clamp(s), false),
                None => (clamp(default_for(ctx)), false),
            },
        };
        ctx.set_zoom_factor(scale);
        Self { scale, saved: scale, forced, range, file, header: header.to_string(), pending: Some(scale) }
    }

    /// Follow a change made with egui's own Ctrl + / Ctrl − keys, and save
    /// a change (not one forced from the command line).
    pub fn sync(&mut self, ctx: &egui::Context) {
        let z = ctx.zoom_factor();
        match self.pending {
            Some(p) if (z - p).abs() > 1e-4 => {}
            Some(_) => self.pending = None,
            None => {
                if (z - self.scale).abs() > 1e-4 {
                    self.scale = z;
                }
            }
        }
        if !self.forced && (self.scale - self.saved).abs() > 1e-4 {
            if let Some(path) = &self.file {
                save(path, &self.header, self.scale);
            }
            self.saved = self.scale;
        }
    }

    /// Set the scale, held to the range.
    pub fn set(&mut self, ctx: &egui::Context, s: f32) {
        self.scale = s.clamp(self.range.0, self.range.1);
        self.forced = false;
        self.pending = Some(self.scale);
        ctx.set_zoom_factor(self.scale);
    }

    /// The A− / percentage / A+ group, in that order left to right in
    /// either layout direction. The percentage resets to this screen's
    /// default.
    pub fn controls(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let mut order = [0, 1, 2];
        if ui.layout().prefer_right_to_left() {
            order.reverse();
        }
        for k in order {
            let (label, hover, to) = match k {
                0 => ("A\u{2212}".to_string(), "Smaller text and panels (Ctrl \u{2212})", self.scale / 1.1),
                1 => (
                    std::format!("{:.0} %", 100.0 * self.scale),
                    "UI scale: text, panels and spacing together. Click to reset to this screen's default",
                    default_for(&ctx),
                ),
                _ => ("A+".to_string(), "Larger text and panels (Ctrl +)", self.scale * 1.1),
            };
            if ui.button(label).on_hover_text(hover).clicked() {
                self.set(&ctx, to);
            }
        }
    }
}

/// 1.25 on a monitor at least 2400 points wide, else 1.0.
pub fn default_for(ctx: &egui::Context) -> f32 {
    let wide = ctx.input(|i| i.viewport().monitor_size).is_some_and(|m| m.x >= 2400.0);
    if wide { 1.25 } else { 1.0 }
}

fn load(path: &PathBuf) -> Option<f32> {
    match std::fs::read_to_string(path) {
        Ok(text) => parse_scale(&text),
        Err(_) => None,
    }
}

/// The `ui_scale = S` line of a scale file.
pub fn parse_scale(text: &str) -> Option<f32> {
    text.lines().find_map(|l| {
        let (k, v) = l.split_once('=')?;
        match (k.trim() == "ui_scale", v.trim().parse::<f32>()) {
            (true, Ok(s)) if s.is_finite() => Some(s),
            _ => None,
        }
    })
}

/// Best effort: failing to write only means the scale is not remembered.
fn save(path: &PathBuf, header: &str, scale: f32) {
    if let Some(dir) = path.parent() {
        if std::fs::create_dir_all(dir).is_err() {
            return;
        }
    }
    let _ = std::fs::write(path, std::format!("# {header}\nui_scale = {scale:.3}\n"));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The saved scale is read back, held to the range, followed through
    /// egui's own zoom keys and written only on a change; a scale forced
    /// from the command line is never saved; with no file nothing is
    /// written (#2129).
    #[test]
    fn the_scale_is_remembered_held_to_its_range_and_follows_egui_zoom() {
        assert_eq!(parse_scale("# c\nui_scale = 1.250\n"), Some(1.25));
        assert_eq!(parse_scale("other = 2\nui_scale = x\n"), None);
        let d = match tempfile::tempdir() {
            Ok(d) => d,
            Err(e) => panic!("tempdir: {e}"),
        };
        let file = d.path().join("cfg").join("ui.toml");
        let ctx = egui::Context::default();
        // egui applies a zoom factor when a frame begins.
        let frame = |ctx: &egui::Context| {
            let _ = ctx.run_ui(Default::default(), |_| {});
        };
        let mut s = UiScale::new(&ctx, None, (1.0, 2.0), Some(file.clone()), "test scale");
        assert_eq!(s.scale, 1.0, "no file: the default of a screen of unknown width");
        assert!(!file.exists(), "nothing written before a change");
        s.set(&ctx, 5.0);
        s.sync(&ctx);
        assert_eq!(s.scale, 2.0, "held to the range, and not undone before egui applies it");
        frame(&ctx);
        assert_eq!(ctx.zoom_factor(), 2.0);
        s.sync(&ctx);
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        assert!(text.starts_with("# test scale\n") && parse_scale(&text) == Some(2.0), "{text}");
        ctx.set_zoom_factor(1.5);
        frame(&ctx);
        s.sync(&ctx);
        assert_eq!(parse_scale(&std::fs::read_to_string(&file).unwrap_or_default()), Some(1.5), "egui's zoom keys are followed");
        let again = UiScale::new(&egui::Context::default(), None, (1.0, 2.0), Some(file.clone()), "test scale");
        assert_eq!(again.scale, 1.5, "read back");
        let mut forced = UiScale::new(&ctx, Some(1.2), (1.0, 2.0), Some(file.clone()), "test scale");
        frame(&ctx);
        forced.sync(&ctx);
        assert_eq!(parse_scale(&std::fs::read_to_string(&file).unwrap_or_default()), Some(1.5), "a forced scale is not saved");
        let mut none = UiScale::new(&ctx, None, (1.0, 2.0), None, "x");
        none.set(&ctx, 1.7);
        none.sync(&ctx);
        assert_eq!(none.scale, 1.7);
    }
}
