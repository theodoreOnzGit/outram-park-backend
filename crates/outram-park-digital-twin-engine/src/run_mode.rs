// SPDX-License-Identifier: AGPL-3.0-only
//! How a digital-twin simulator is run (maintainer, 2026-12-01: "make sure
//! that there are at least two modes for the DT engine captured in an enum.
//! Headless mode gives u log, GUI mode doesn't have log, but just has GUI").
//!
//! | Mode | Window | Live trend log ([`crate::trend_log`]) |
//! |---|---|---|
//! | [`RunMode::Headless`] | none | yes |
//! | [`RunMode::Gui`] | yes | no |
//!
//! The headless rule in this crate's `AGENTS.md` says why the headless mode
//! logs: a run is watched as it goes and stopped as soon as the physics looks
//! wrong.

/// The two ways a simulator runs. See the module docs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunMode {
    /// No window, no event loop; writes the live trend log.
    Headless,
    /// The egui window; no trend log.
    Gui,
}

impl RunMode {
    /// `--headless` among the command-line `args` selects
    /// [`RunMode::Headless`]; otherwise [`RunMode::Gui`].
    pub fn from_args(args: &[String]) -> Self {
        if args.iter().any(|a| a == "--headless") {
            RunMode::Headless
        } else {
            RunMode::Gui
        }
    }

    /// Whether this mode writes the live trend log.
    pub fn logs_trend(self) -> bool {
        match self {
            RunMode::Headless => true,
            RunMode::Gui => false,
        }
    }

    /// Whether this mode opens a window.
    pub fn has_gui(self) -> bool {
        match self {
            RunMode::Headless => false,
            RunMode::Gui => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `--headless` selects the logging, windowless mode; anything else is
    /// the GUI, which does not log.
    #[test]
    fn headless_logs_and_the_gui_does_not() {
        let args = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let h = RunMode::from_args(&args(&["sim", "--headless", "600"]));
        assert_eq!(h, RunMode::Headless);
        assert!(h.logs_trend() && !h.has_gui());
        let g = RunMode::from_args(&args(&["sim"]));
        assert_eq!(g, RunMode::Gui);
        assert!(!g.logs_trend() && g.has_gui());
    }
}
