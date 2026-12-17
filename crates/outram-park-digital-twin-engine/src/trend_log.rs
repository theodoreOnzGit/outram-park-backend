// SPDX-License-Identifier: AGPL-3.0-only
//! A live trend log for a headless run (maintainer, 2026-12-01: "make sure
//! that there is a logger, so u can see trends while it runs, code it into
//! the DT library"; and: "Headless mode gives u log, GUI mode doesn't have
//! log, but just has GUI").
//!
//! A [`TrendLog`] writes one CSV row per interval of **simulated** time
//! (not wall time) and flushes every row, so `tail -f` on the file shows the
//! plant as it runs. Only [`RunMode::Headless`] logs: [`TrendLog::for_mode`]
//! returns `None` for [`RunMode::Gui`]. It is the instrument the "watch
//! headless runs live, and stop on fishy physics" rule in this crate's
//! `AGENTS.md` asks for.
//!
//! It is built on [`crate::app_scaffold::CsvLogger`] (bugis), which already
//! writes and flushes real CSV files; that logger throttles on wall-clock
//! time, so this module hands it every row and throttles on simulated time
//! itself.
//!
//! # Where the file goes
//!
//! [`TrendLog::from_env`] reads [`TREND_LOG_ENV`]:
//!
//! | `OUTRAM_TREND_LOG` | Effect |
//! |---|---|
//! | unset or empty | on, at [`default_path`]: `<temp dir>/outram-park-trends/<sim>.csv` |
//! | `off`, `0` or `false` | no file |
//! | anything else | on, at that path |
//!
//! The file is recreated when the simulator (re)starts. Which columns a
//! simulator logs is its own choice; this module knows no physics.
//!
//! Not on `wasm32`: a browser page has no file system.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::app_scaffold::{CsvLogger, CsvLoggerError};
use crate::run_mode::RunMode;

/// The environment variable that turns the trend log off or moves it.
pub const TREND_LOG_ENV: &str = "OUTRAM_TREND_LOG";

/// What [`TREND_LOG_ENV`] asks for. See the module docs.
#[derive(Clone, Debug, PartialEq)]
pub enum TrendLogSetting {
    /// No file.
    Off,
    /// The file at [`default_path`].
    Default,
    /// The file at this path.
    Path(PathBuf),
}

/// Read a value of [`TREND_LOG_ENV`] (`None` when it is unset).
pub fn setting_from(value: Option<&str>) -> TrendLogSetting {
    match value.map(str::trim) {
        None | Some("") => TrendLogSetting::Default,
        Some(v) if v.eq_ignore_ascii_case("off") || v == "0" || v.eq_ignore_ascii_case("false") => {
            TrendLogSetting::Off
        }
        Some(v) => TrendLogSetting::Path(PathBuf::from(v)),
    }
}

/// The default trend file for `sim_name`:
/// `<temp dir>/outram-park-trends/<sim_name>.csv`.
pub fn default_path(sim_name: &str) -> PathBuf {
    std::env::temp_dir().join("outram-park-trends").join(format!("{sim_name}.csv"))
}

/// An open trend file writing at most one row per `every_s` of simulated
/// time. The first column is always `sim_time_s`.
pub struct TrendLog {
    logger: CsvLogger,
    every_s: f64,
    last_t: Option<f64>,
}

impl TrendLog {
    /// Create the file at `path` (and its folder), with `sim_time_s`
    /// followed by `columns` as the header.
    pub fn create(path: impl AsRef<Path>, columns: &[&str], every_s: f64) -> Result<Self, CsvLoggerError> {
        let path = path.as_ref();
        if let Some(dir) = path.parent() {
            // A folder that cannot be made surfaces as the create error below.
            match std::fs::create_dir_all(dir) {
                Ok(()) => {}
                Err(_) => {}
            }
        }
        let mut header = vec!["sim_time_s"];
        header.extend_from_slice(columns);
        match CsvLogger::create(path, &header, Duration::ZERO) {
            Ok(logger) => Ok(Self { logger, every_s, last_t: None }),
            Err(e) => Err(e),
        }
    }

    /// The trend log for a simulator running in `mode`: `None` in
    /// [`RunMode::Gui`], which does not log; in [`RunMode::Headless`],
    /// [`Self::from_env`].
    pub fn for_mode(mode: RunMode, sim_name: &str, columns: &[&str], every_s: f64) -> Option<Self> {
        match mode.logs_trend() {
            true => Self::from_env(sim_name, columns, every_s),
            false => None,
        }
    }

    /// The trend log [`TREND_LOG_ENV`] asks for, for the simulator
    /// `sim_name`: `None` when it is off, or when the file cannot be
    /// created (the reason is printed to stderr; a simulator runs on
    /// without its log rather than failing). On success the path is printed
    /// to stderr, so whoever started the simulator knows where to look.
    pub fn from_env(sim_name: &str, columns: &[&str], every_s: f64) -> Option<Self> {
        let value = std::env::var(TREND_LOG_ENV).ok();
        let path = match setting_from(value.as_deref()) {
            TrendLogSetting::Off => return None,
            TrendLogSetting::Default => default_path(sim_name),
            TrendLogSetting::Path(p) => p,
        };
        match Self::create(&path, columns, every_s) {
            Ok(log) => {
                eprintln!("{sim_name}: trend log at {} (every {every_s} s of plant time)", path.display());
                Some(log)
            }
            Err(e) => {
                eprintln!("{sim_name}: no trend log: {e}");
                None
            }
        }
    }

    /// Write `values` at `sim_time_s` if at least `every_s` of simulated
    /// time has passed since the last row, or if this is the first row, or
    /// if the clock went backwards (the plant was restarted). Returns
    /// whether a row was written.
    pub fn record(&mut self, sim_time_s: f64, values: &[f64]) -> Result<bool, CsvLoggerError> {
        let due = match self.last_t {
            None => true,
            // A relative 1e-9 slack: plant clocks are sums of float steps,
            // so 1.1 - 0.1 can land just under 1.0.
            Some(last) => sim_time_s < last || sim_time_s - last >= self.every_s * (1.0 - 1e-9),
        };
        if !due {
            return Ok(false);
        }
        let mut row = Vec::with_capacity(values.len() + 1);
        row.push(format!("{sim_time_s}"));
        row.extend(values.iter().map(|v| format!("{v}")));
        match self.logger.maybe_write_row(std::time::Instant::now(), &row) {
            Ok(written) => {
                self.last_t = Some(sim_time_s);
                Ok(written)
            }
            Err(e) => Err(e),
        }
    }

    /// The file being written.
    pub fn path(&self) -> &Path {
        self.logger.path()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The environment switch: unset or empty is the default file, `off`,
    /// `0` and `false` turn it off, anything else is a path.
    #[test]
    fn the_environment_setting_reads_off_default_and_paths() {
        assert_eq!(setting_from(None), TrendLogSetting::Default);
        assert_eq!(setting_from(Some("  ")), TrendLogSetting::Default);
        for off in ["off", "OFF", "0", "false"] {
            assert_eq!(setting_from(Some(off)), TrendLogSetting::Off, "{off}");
        }
        assert_eq!(setting_from(Some("/x/y.csv")), TrendLogSetting::Path(PathBuf::from("/x/y.csv")));
        assert!(default_path("sim").ends_with("outram-park-trends/sim.csv"));
        // The GUI never logs, whatever the environment says.
        assert!(TrendLog::for_mode(RunMode::Gui, "sim", &["x"], 1.0).is_none());
    }

    /// Rows are written per interval of simulated time, the first always,
    /// and again after a restart; the file holds the header and exactly
    /// those rows.
    #[test]
    fn rows_follow_simulated_time() {
        let path = std::env::temp_dir()
            .join("outram-park-trend-log-test")
            .join(format!("trend_{}.csv", std::process::id()));
        let mut log = match TrendLog::create(&path, &["power_mw"], 1.0) {
            Ok(l) => l,
            Err(e) => panic!("the temp dir must be writable in a test: {e}"),
        };
        let mut written = Vec::new();
        for (t, p) in [(0.0, 10.0), (0.5, 11.0), (1.0, 12.0), (1.9, 13.0), (2.0, 14.0), (0.1, 15.0), (1.1, 16.0)] {
            match log.record(t, &[p]) {
                Ok(w) => written.push(w),
                Err(e) => panic!("{e}"),
            }
        }
        assert_eq!(written, [true, false, true, false, true, true, true], "1.1 - 0.1 rounds just under 1.0 and still counts");
        let text = match std::fs::read_to_string(log.path()) {
            Ok(t) => t,
            Err(e) => panic!("{e}"),
        };
        assert_eq!(text, "sim_time_s,power_mw\n0,10\n1,12\n2,14\n0.1,15\n1.1,16\n");
        let _ = std::fs::remove_file(&path);
    }
}
