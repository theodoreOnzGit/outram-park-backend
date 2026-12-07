//! `kovan` — the GUI entry point: a thin wrapper around
//! [`kovan::digitiser::gui::run`], the digitiser window that is KOVAN's one
//! GUI surface.
//!
//! **Renamed from `kovan-gui` to plain `kovan` on 2026-08-21**, per the final
//! interface spec on GitHub issue #30: exactly three binaries —
//! `kovan` (this one, GUI), `kovan-cli` (the agent-facing CLI, formerly the
//! plain `kovan` binary — see `src/bin/kovan-cli.rs`), and `kovan-tui` (the
//! human-facing terminal UI, unchanged). Running `kovan` with no arguments is
//! meant to open the GUI; agents and scripts reach for `kovan-cli` instead.
//!
//! **The digitiser (engine + all three front ends) moved into this crate
//! from `kovan-literature` on 2026-08-21**, so that its PDF-native work
//! (GitHub issue #30) can depend on `kopitiam-pdf` without dragging
//! `kovan-literature` — used far beyond the GUI — into this crate's
//! AGPL-3.0-only relicense (see this crate's `NOTICE`). This binary used to
//! duplicate `kovan-literature`'s own `kovan-digitise-gui` bin exactly (both
//! were one-line wrappers around the same `digitiser::gui::run`); that
//! binary is retired and this is now the only name for it.
//!
//! Desktop-only by policy; Android gets a redirect message instead of a
//! window, handled inside `kovan::digitiser::gui::run` itself. `gui` is a
//! **default** feature (see `Cargo.toml`), so a plain `cargo run -p knowledge-oriented-vv-analysis-for-nuclear-sciences-kovan
//! --bin kovan` builds it on desktop with no extra flag, while still
//! resolving to nothing on an Android target (no `--no-default-features`
//! needed there either).

/// Android has no windowing GUI, and `egui`/`eframe` are not in the dependency
/// graph for that target at all (they live under
/// `[target.'cfg(not(target_os = "android"))'.dependencies]`). So this binary
/// cannot be built there, and the workspace `CLAUDE.md` prescribes exactly this
/// shape for a bin in that position: an Android stub `main` that prints a
/// desktop-only line, with every desktop item gated off Android.
///
/// **A blanked file would not do** — a bin target with no `main` fails with
/// "main function not found", which is why the stub exists rather than a
/// whole-file `#![cfg(...)]`.
///
/// ~~The `gui` requirement resolves to nothing on an Android target.~~
/// **CORRECTED 2026-09-18** — the module docs above said that, and it is only
/// half true. The *dependencies* resolve to nothing, but `default = ["gui"]`
/// is unconditional, so the `gui` FEATURE is still on for Android and
/// `required-features = ["gui"]` is still satisfied. Cargo therefore tried to
/// build this binary against an absent `eframe`. Found by the first
/// workspace-wide Android check (`.github/workflows/fast-tests.yml`).
#[cfg(target_os = "android")]
fn main() {
    eprintln!("kovan: the GUI is desktop-only; use kovan-cli or kovan-tui on Android");
}

#[cfg(not(target_os = "android"))]
fn run_build_code_review_worker(
    workspace: &str,
    report_out: Option<&str>,
) -> std::process::ExitCode {
    let ctl = kovan::commands::index_control::RunControl::default();
    match kovan::code_review_data::build(std::path::Path::new(workspace), &ctl) {
        Ok(report) => {
            if let Some(path) = report_out {
                match serde_json::to_string(&report)
                    .map_err(|e| e.to_string())
                    .and_then(|json| std::fs::write(path, json).map_err(|e| e.to_string()))
                {
                    Ok(()) => {}
                    Err(e) => {
                        eprintln!("kovan: writing report {path}: {e}");
                        return std::process::ExitCode::FAILURE;
                    }
                }
            }
            std::process::ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("kovan: code review data build failed: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(not(target_os = "android"))]
fn run_index_fresh_worker(
    workspace: &str,
    report_out: Option<&str>,
    choices: kovan::index_fresh::FreshChoices,
) -> std::process::ExitCode {
    let ctl = kovan::commands::index_control::RunControl::default();
    match kovan::index_fresh::run_fresh(std::path::Path::new(workspace), &choices, &ctl) {
        Ok(report) => {
            if let Some(path) = report_out {
                match serde_json::to_string(&report.lines())
                    .map_err(|e| e.to_string())
                    .and_then(|json| std::fs::write(path, json).map_err(|e| e.to_string()))
                {
                    Ok(()) => {}
                    Err(e) => {
                        eprintln!("kovan: writing report {path}: {e}");
                        return std::process::ExitCode::FAILURE;
                    }
                }
            }
            std::process::ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("kovan: index fresh failed: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(not(target_os = "android"))]
fn main() -> std::process::ExitCode {
    // `kovan [image] [--root <dir>] [--paper <citekey>]`. The two flags open
    // the window directly on a library, and on one paper's PDF — the
    // scripted-startup path that makes this GUI reachable by a test or an
    // agent taking a screenshot, rather than only by hand.
    //
    // Internal short-lived worker modes (`--build-code-review-data` and
    // `--index-fresh-worker`) run SCIP decoding and call-graph building in a
    // subprocess so the OS reclaims all temporary heap immediately on exit.
    // The index worker's `--mir` runs `cargo check` with this executable as
    // the rustc wrapper (GitHub #2065): answer as rustc before anything else.
    if let Some(code) = kovan::commands::mir_calls::wrapper_main() {
        return std::process::ExitCode::from(code.clamp(0, 255) as u8);
    }
    let mut image_arg = None;
    let mut startup = kovan::digitiser::gui::Startup::default();
    let mut build_cr_ws: Option<String> = None;
    let mut index_fresh_ws: Option<String> = None;
    let mut report_out: Option<String> = None;
    let mut fresh_choices = kovan::index_fresh::FreshChoices::default();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--root" => startup.root = args.next(),
            "--paper" => startup.paper = args.next(),
            "--code" => startup.code = args.next(),
            "--build-code-review-data" => build_cr_ws = args.next(),
            "--index-fresh-worker" => index_fresh_ws = args.next(),
            "--report-out" => report_out = args.next(),
            "--founder" => fresh_choices.founder = args.next(),
            "--corrupt-restore" => {
                fresh_choices.corrupt = args
                    .next()
                    .map(|commit| kovan::index_fresh::CorruptAction::Restore { commit });
            }
            "--corrupt-fresh" => {
                fresh_choices.corrupt = Some(kovan::index_fresh::CorruptAction::StartFresh);
            }
            "--scip" => fresh_choices.scip = args.next().map(std::path::PathBuf::from),
            "--semantic" => fresh_choices.semantic = true,
            "--mir" => fresh_choices.mir = true,
            other if other.starts_with("--") => {
                eprintln!("kovan: unknown option {other}");
                return std::process::ExitCode::FAILURE;
            }
            other => image_arg = Some(other.to_string()),
        }
    }
    if let Some(ws) = build_cr_ws {
        return run_build_code_review_worker(&ws, report_out.as_deref());
    }
    if let Some(ws) = index_fresh_ws {
        return run_index_fresh_worker(&ws, report_out.as_deref(), fresh_choices);
    }
    match kovan::digitiser::gui::run(image_arg, startup) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("kovan: error: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}
