//! The **"Index fresh…"** flow of the Code Map view (GitHub #780): plan,
//! confirm, run, report, for the workspace or crate the map shows. The work
//! is [`crate::index_fresh`]'s (`plan_fresh`, `run_fresh`), the same
//! functions `kovan-cli index --fresh` calls.
//!
//! **No lag (root `CLAUDE.md`, HARD RULE).** Everything that touches the
//! disk, git, cargo or rust-analyzer runs on a worker thread: the plan
//! (cargo metadata, the file scan, the git walk for a restorable root, the
//! keystore), and the run (SCIP, parsing, the call graph, hashing, writing).
//! The UI thread only reads an `Arc<RwLock<…>>` with `try_read`/`try_write`
//! (never blocking) and draws. The run is not modal: the rest of kovan
//! stays usable, and the map shown is the last good one until the run has
//! finished and the reloaded map is ready. Cancel stops `rust-analyzer` by
//! its own process id ([`crate::commands::index_control`]); it runs under
//! `nice`.

use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use crate::code_review_data::{remove_old_scip, OldScip};
use crate::commands::index_control::{Progress, RunControl};
use crate::index_fresh::IndexBackendKind;
use crate::index_fresh::{
    plan_fresh, run_fresh, CorruptAction, FileAction, FreshChoices, FreshPlan, RootState,
};

type Slot<T> = Arc<RwLock<Option<Result<T, String>>>>;

/// What the corrupt-root choice is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CorruptChoice {
    Undecided,
    Restore,
    StartFresh,
}

struct Confirm {
    plan: FreshPlan,
    /// The backend chosen in the dropdown (structural by default).
    backend: IndexBackendKind,
    founder: Option<String>,
    corrupt: CorruptChoice,
    fresh_confirmed: bool,
    /// A SCIP index an earlier run left, found while planning.
    old_scip: Option<OldScip>,
}

enum State {
    Idle,
    Planning {
        dir: PathBuf,
        slot: Slot<(FreshPlan, Option<OldScip>)>,
    },
    Confirm(Confirm),
    /// The run is chosen and an old SCIP index is there: delete it first,
    /// or keep it (maintainer, 2026-12-11: "give the user the option to
    /// clean old scip when clicking index fresh").
    CleanScip {
        dir: PathBuf,
        choices: FreshChoices,
        old: OldScip,
    },
    Running {
        dir: PathBuf,
        ctl: RunControl,
        slot: Slot<Vec<String>>,
        last: Progress,
    },
    /// Downloading the nightly derived cache instead of indexing (#1776).
    Fetching {
        dir: PathBuf,
        slot: Slot<Vec<String>>,
    },
    Done {
        dir: PathBuf,
        result: Result<Vec<String>, String>,
    },
}

/// The flow's state; owned by the Code Map view.
pub(crate) struct FreshPanel {
    state: State,
}

impl Default for FreshPanel {
    fn default() -> Self {
        Self { state: State::Idle }
    }
}

/// What the view should do after this frame.
pub(crate) enum FreshEvent {
    /// The run finished writing into `dir`: reload its map.
    Finished(PathBuf),
}

impl FreshPanel {
    /// Whether a plan or a run is in flight (the map keeps its last state).
    pub(crate) fn busy(&self) -> bool {
        matches!(self.state, State::Planning { .. } | State::Running { .. } | State::Fetching { .. })
    }

    /// Start the run straight away, as the confirm dialog's button does
    /// (for the headless no-lag check in `code_map_view`).
    #[cfg(test)]
    pub(crate) fn run_now(&mut self, dir: PathBuf, choices: FreshChoices) {
        self.state = start_run(dir, choices, false);
    }

    /// Start planning for `dir` on a worker thread. GUI glue: the planning
    /// itself is `plan_fresh`, tested in `index_fresh::tests`.
    pub(crate) fn start(&mut self, dir: PathBuf) {
        if self.busy() {
            return;
        }
        let slot: Slot<(FreshPlan, Option<OldScip>)> = Arc::new(RwLock::new(None));
        let worker = slot.clone();
        let d = dir.clone();
        std::thread::spawn(move || {
            let r = plan_fresh(&d).map(|plan| (plan, crate::code_review_data::old_scip(&d)));
            if let Ok(mut s) = worker.write() {
                *s = Some(r);
            }
        });
        self.state = State::Planning { dir, slot };
    }

    /// Draw the inline status and the confirm dialog; poll the workers.
    /// GUI drawing code (exempt from the test rule): its logic is
    /// `plan_fresh` and `run_fresh`, tested in `index_fresh::tests` and
    /// `tests/index_fresh_cli.rs`.
    pub(crate) fn ui(&mut self, ui: &mut egui::Ui) -> Option<FreshEvent> {
        let mut event = None;
        let state = std::mem::replace(&mut self.state, State::Idle);
        self.state = match state {
            State::Idle => State::Idle,
            State::Planning { dir, slot } => {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(150));
                match take(&slot) {
                    None => {
                        ui.horizontal_wrapped(|ui| {
                            ui.spinner();
                            ui.label(format!("Index fresh: checking {}\u{2026}", dir.display()));
                        });
                        State::Planning { dir, slot }
                    }
                    Some(Err(e)) => State::Done {
                        dir,
                        result: Err(e),
                    },
                    Some(Ok((plan, old_scip))) => {
                        let founder = plan.founders.default_founder();
                        State::Confirm(Confirm {
                            plan,
                            backend: IndexBackendKind::Structural,
                            founder,
                            corrupt: CorruptChoice::Undecided,
                            fresh_confirmed: false,
                            old_scip,
                        })
                    }
                }
            }
            State::Confirm(mut c) => match confirm_dialog(ui.ctx(), &mut c) {
                Answer::Wait => State::Confirm(c),
                Answer::Cancel => State::Idle,
                Answer::Fetch => start_fetch(c.plan.dir.clone()),
                Answer::Go(choices) => match offer_scip_cleanup(c.backend, c.old_scip) {
                    Some(old) => State::CleanScip {
                        dir: c.plan.dir.clone(),
                        choices,
                        old,
                    },
                    None => start_run(c.plan.dir.clone(), choices, false),
                },
            },
            State::CleanScip { dir, choices, old } => match clean_scip_dialog(ui.ctx(), &old) {
                CleanAnswer::Wait => State::CleanScip { dir, choices, old },
                CleanAnswer::Cancel => State::Idle,
                CleanAnswer::Run { remove } => start_run(dir, choices, remove),
            },
            State::Running {
                dir,
                ctl,
                slot,
                mut last,
            } => {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(200));
                if let Some(p) = ctl.snapshot() {
                    last = p;
                }
                match take(&slot) {
                    Some(result) => {
                        if result.is_ok() {
                            event = Some(FreshEvent::Finished(dir.clone()));
                        }
                        State::Done { dir, result }
                    }
                    None => {
                        running_strip(ui, &dir, &ctl, &last);
                        State::Running {
                            dir,
                            ctl,
                            slot,
                            last,
                        }
                    }
                }
            }
            State::Fetching { dir, slot } => {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(200));
                match take(&slot) {
                    Some(result) => {
                        if result.is_ok() {
                            event = Some(FreshEvent::Finished(dir.clone()));
                        }
                        State::Done { dir, result }
                    }
                    None => {
                        ui.horizontal_wrapped(|ui| {
                            ui.spinner();
                            ui.label("Downloading the nightly call-graph cache\u{2026}");
                        });
                        State::Fetching { dir, slot }
                    }
                }
            }
            State::Done { dir, result } => {
                if done_strip(ui, &dir, &result) {
                    State::Idle
                } else {
                    State::Done { dir, result }
                }
            }
        };
        event
    }
}

/// Start [`fetch_nightly`] on a worker thread (no lag). GUI glue: the
/// work is `fetch_nightly`, tested below.
fn start_fetch(dir: PathBuf) -> State {
    let slot: Slot<Vec<String>> = Arc::new(RwLock::new(None));
    let worker = slot.clone();
    let d = dir.clone();
    std::thread::spawn(move || {
        let r = fetch_nightly(&d);
        if let Ok(mut s) = worker.write() {
            *s = Some(r);
        }
    });
    State::Fetching { dir, slot }
}

/// Download the newest nightly derived cache (`kovan-cli
/// derived-cache-fetch`, #1779) into the repository holding `dir`, instead
/// of a full index: seconds rather than the ~30 min of a cold SCIP run
/// (#1776). It asks the GitHub API for the release list of the repository's
/// `origin` and downloads one zip, with a fixed `kovan` user agent and
/// nothing about the user. Only entries under `target/kovan/derived/` are
/// written. Functions changed since the nightly's commit read "index out
/// of date" until an index is run.
pub(crate) fn fetch_nightly(dir: &std::path::Path) -> Result<Vec<String>, String> {
    let root = match git_in(dir, &["rev-parse", "--show-toplevel"]) {
        Ok(r) => PathBuf::from(r),
        Err(e) => return Err(e),
    };
    let origin = match git_in(dir, &["remote", "get-url", "origin"]) {
        Ok(o) => o,
        Err(_) => return Err("this repository has no `origin` remote to download the nightly cache from".to_string()),
    };
    let url = match crate::commands::derived_cache::default_url(&origin) {
        Some(u) => u,
        None => return Err(format!("origin {origin} is not a GitHub repository: there is no nightly cache to download")),
    };
    download_nightly(&root, &url)
}

/// `git -C dir args…`, its trimmed stdout or its error.
fn git_in(dir: &std::path::Path, args: &[&str]) -> Result<String, String> {
    match std::process::Command::new("git").arg("-C").arg(dir).args(args).output() {
        Ok(o) if o.status.success() => Ok(String::from_utf8_lossy(&o.stdout).trim().to_string()),
        Ok(o) => Err(format!("git {}: {}", args.join(" "), String::from_utf8_lossy(&o.stderr).trim())),
        Err(e) => Err(format!("git: {e}")),
    }
}

#[cfg(all(feature = "lookup-net", not(target_os = "android")))]
fn download_nightly(
    root: &std::path::Path,
    url: &str,
) -> Result<Vec<String>, String> {
    match crate::commands::derived_cache::fetch(root, url) {
        Ok(m) => {
            let at = match git_in(root, &["rev-list", "--count", &format!("{}..HEAD", m.commit)]) {
                Ok(n) if n == "0" => "this commit".to_string(),
                Ok(n) => format!("{n} commit(s) behind HEAD"),
                Err(_) => "a commit not in this clone".to_string(),
            };
            Ok(vec![
                format!("Downloaded the nightly cache: {} file(s), built at {} ({at}).", m.files, m.commit),
                "Functions changed since then read \"index out of date\" until you index.".to_string(),
            ])
        }
        Err(e) => Err(e),
    }
}

#[cfg(not(all(feature = "lookup-net", not(target_os = "android"))))]
fn download_nightly(
    _root: &std::path::Path,
    _url: &str,
) -> Result<Vec<String>, String> {
    Err("this kovan was built without the `lookup-net` feature: no download".to_string())
}

/// Take a finished worker's result without blocking.
fn take<T>(slot: &Slot<T>) -> Option<Result<T, String>> {
    slot.try_write().ok().and_then(|mut s| s.take())
}

/// Run `run_fresh` in a short-lived worker subprocess (`kovan --index-fresh-worker`)
/// so the OS reclaims 100% of the SCIP merge/decode heap on exit. Falls back to
/// in-process `run_fresh` under `cfg!(test)`.
fn run_fresh_in_subprocess(
    dir: &std::path::Path,
    choices: &FreshChoices,
    ctl: &RunControl,
) -> Result<Vec<String>, String> {
    if cfg!(test) {
        return run_fresh(dir, choices, ctl).map(|r| r.lines()).map_err(|e| e.to_string());
    }
    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let work_dir = dir.join("target").join("kovan-scip");
    std::fs::create_dir_all(&work_dir).map_err(|e| format!("creating {}: {e}", work_dir.display()))?;
    let log_path = work_dir.join("index-fresh-worker.log");
    let report_path = work_dir.join(format!("index-fresh-report-{}.json", std::process::id()));
    let _ = std::fs::remove_file(&report_path);

    let ws_plain = crate::commands::index_control::plain_path(dir);
    let rep_plain = crate::commands::index_control::plain_path(&report_path);
    let mut args: Vec<std::ffi::OsString> = vec![
        "--index-fresh-worker".into(),
        ws_plain.as_os_str().to_os_string(),
        "--report-out".into(),
        rep_plain.as_os_str().to_os_string(),
    ];
    if let Some(founder) = &choices.founder {
        args.push("--founder".into());
        args.push(founder.into());
    }
    match &choices.corrupt {
        Some(CorruptAction::Restore { commit }) => {
            args.push("--corrupt-restore".into());
            args.push(commit.into());
        }
        Some(CorruptAction::StartFresh) => {
            args.push("--corrupt-fresh".into());
        }
        None => {}
    }
    if let Some(scip) = &choices.scip {
        args.push("--scip".into());
        args.push(crate::commands::index_control::plain_path(scip).into_os_string());
    }
    if choices.semantic {
        args.push("--semantic".into());
    }
    if choices.mir {
        args.push("--mir".into());
    }
    let arg_refs: Vec<&std::ffi::OsStr> = args.iter().map(std::ffi::OsString::as_os_str).collect();
    let mut cmd = crate::commands::index_control::command(exe.as_os_str(), &arg_refs, ctl.nice);
    cmd.current_dir(&ws_plain);
    let status = crate::commands::index_control::run_child(cmd, &log_path, "index fresh", ctl)?;
    if !status.success() {
        let _ = std::fs::remove_file(&report_path);
        return Err(format!("index fresh worker failed ({status}); see {}", log_path.display()));
    }
    let text = std::fs::read_to_string(&report_path)
        .map_err(|e| format!("reading {}: {e}", report_path.display()))?;
    let _ = std::fs::remove_file(&report_path);
    serde_json::from_str(&text).map_err(|e| format!("parsing index fresh report: {e}"))
}

/// Start the run on a worker thread; with `remove_scip`, the old SCIP index
/// is deleted there first and the report says so.
fn start_run(dir: PathBuf, choices: FreshChoices, remove_scip: bool) -> State {
    let ctl = RunControl::for_background();
    let slot: Slot<Vec<String>> = Arc::new(RwLock::new(None));
    let (worker_ctl, worker_slot, d) = (ctl.clone(), slot.clone(), dir.clone());
    std::thread::spawn(move || {
        let r = run_after_cleanup(&d, &choices, &worker_ctl, remove_scip);
        if let Ok(mut s) = worker_slot.write() {
            *s = Some(r);
        }
    });
    State::Running {
        dir,
        ctl,
        slot,
        last: Progress::default(),
    }
}

/// [`run_fresh_in_subprocess`], after deleting the old SCIP index when the
/// user chose to. A failed deletion stops the run before it starts, so
/// nothing is indexed on top of a choice that did not happen.
fn run_after_cleanup(
    dir: &std::path::Path,
    choices: &FreshChoices,
    ctl: &RunControl,
    remove_scip: bool,
) -> Result<Vec<String>, String> {
    let removed = if remove_scip {
        match remove_old_scip(dir) {
            Ok(line) => Some(line),
            Err(e) => return Err(e),
        }
    } else {
        None
    };
    match run_fresh_in_subprocess(dir, choices, ctl) {
        Ok(mut lines) => {
            if let Some(line) = removed {
                lines.insert(0, line);
            }
            Ok(lines)
        }
        Err(e) => Err(e),
    }
}

/// The old SCIP index to offer for deletion before a run with `backend`:
/// any there is, except before a Semantic run, which writes a new one.
fn offer_scip_cleanup(backend: IndexBackendKind, old: Option<OldScip>) -> Option<OldScip> {
    match backend {
        IndexBackendKind::Semantic => None,
        _ => old,
    }
}

enum CleanAnswer {
    Wait,
    Cancel,
    Run { remove: bool },
}

/// The second popup: an old SCIP index is there; delete it, keep it, or go
/// back. GUI drawing code (exempt); the choice is [`run_after_cleanup`]'s
/// `remove_scip`, and the deletion [`remove_old_scip`], both tested.
fn clean_scip_dialog(ctx: &egui::Context, old: &OldScip) -> CleanAnswer {
    let mut answer = CleanAnswer::Wait;
    egui::Modal::new(egui::Id::new("index-fresh-clean-scip")).show(ctx, |ui| {
        ui.set_max_width(520.0_f32.min(ctx.content_rect().width() - 32.0));
        ui.heading("Delete the old SCIP index?");
        ui.add(egui::Label::new(egui::RichText::new(old.path.display().to_string()).monospace()).wrap());
        ui.label(old.describe());
        ui.label(
            "This run does not write a SCIP index, so this one stays as it is: from an older \
             commit. The Code Review data falls back to it once HEAD moves past a Compiler \
             index, and an old one can name files that no longer exist.",
        );
        ui.weak("Only this file is deleted. The MIR shards and the SCIP partitions are kept.");
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            if ui.button("Delete it and index").clicked() {
                answer = CleanAnswer::Run { remove: true };
            }
            if ui.button("Keep it and index").clicked() {
                answer = CleanAnswer::Run { remove: false };
            }
            if ui.button("Cancel").clicked() {
                answer = CleanAnswer::Cancel;
            }
        });
    });
    answer
}

/// The progress strip while a run is going. GUI drawing code (exempt).
fn running_strip(ui: &mut egui::Ui, dir: &std::path::Path, ctl: &RunControl, p: &Progress) {
    ui.group(|ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spinner();
            ui.strong(format!("Indexing {}", dir.display()));
            if ctl.cancelled() {
                ui.weak("cancelling\u{2026}");
            } else if ui
                .button("Cancel")
                .on_hover_text(
                    "Stop rust-analyzer (by its own process id); nothing more is written",
                )
                .clicked()
            {
                ctl.cancel();
            }
        });
        let phase = if p.total > 0 {
            format!("{} ({} of {})", p.phase, p.done, p.total)
        } else {
            p.phase.clone()
        };
        ui.label(phase);
        if p.total > 0 {
            ui.add(egui::ProgressBar::new(p.done as f32 / p.total as f32));
        }
        egui::CollapsingHeader::new("Log")
            .id_salt("index-fresh-log")
            .show(ui, |ui| {
                for l in p.log.iter().rev().take(12).rev() {
                    ui.weak(l);
                }
            });
        ui.weak("The map below is the last good one; kovan stays usable while this runs.");
    });
}

/// The result strip; returns true when dismissed. GUI drawing code (exempt).
fn done_strip(
    ui: &mut egui::Ui,
    dir: &std::path::Path,
    result: &Result<Vec<String>, String>,
) -> bool {
    let mut close = false;
    ui.group(|ui| {
        match result {
            Ok(lines) => {
                ui.strong(format!("Index fresh finished: {}", dir.display()));
                for l in lines {
                    ui.label(l);
                }
            }
            Err(e) => {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    format!("Index fresh did not finish: {e}"),
                );
                ui.weak("The last good map is kept.");
            }
        }
        if ui.button("Dismiss").clicked() {
            close = true;
        }
    });
    close
}

enum Answer {
    Wait,
    Cancel,
    Go(FreshChoices),
    /// Download the nightly cache instead (#1776).
    Fetch,
}

/// The confirm dialog: what will be written, the cost, the founder, and
/// for a corrupt root the parse error and the user's choice. GUI drawing
/// code (exempt); the choices become [`FreshChoices`] for `run_fresh`.
fn confirm_dialog(ctx: &egui::Context, c: &mut Confirm) -> Answer {
    let mut answer = Answer::Wait;
    let plan = c.plan.clone();
    egui::Modal::new(egui::Id::new("index-fresh-confirm")).show(ctx, |ui| {
        ui.set_max_width(560.0_f32.min(ctx.content_rect().width() - 32.0));
        ui.heading("Index fresh?");
        ui.label("Choose how each function's callees are found. Structural is the everyday index; Compiler and Semantic are compiler-aware and cost more.");
        ui.label(format!("{} \u{2014} {}", plan.dir.display(), plan.kind.label()));
        ui.add_space(4.0);
        egui::ScrollArea::vertical().max_height(ctx.content_rect().height() * 0.6).show(ui, |ui| {
            if plan.rust_analyzer.is_none() {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    "rust-analyzer is not installed (not on PATH): the structural index works without it; semantic \
                     validation needs it (`rustup component add rust-analyzer`).",
                );
            }
            ui.strong("Cost");
            ui.label(&plan.cost.message);
            ui.add_space(4.0);
            ui.strong("Files in this repository");
            let count = |a: FileAction| plan.files.iter().filter(|f| f.action == a).count();
            ui.label(format!(
                "{} to create, {} cache file(s) to overwrite if changed, {} kept as they are. kovan commits nothing.",
                count(FileAction::Create),
                count(FileAction::Regenerate),
                count(FileAction::Keep)
            ));
            egui::CollapsingHeader::new("Every file").id_salt("index-fresh-files").show(ui, |ui| {
                for f in &plan.files {
                    ui.horizontal_wrapped(|ui| {
                        ui.monospace(&f.path);
                        ui.weak(f.action.label());
                    });
                }
            });
            ui.add_space(4.0);
            ui.strong("kovan_root.toml");
            match &plan.root {
                RootState::Missing => {
                    ui.label("None yet: a new one is created (founder, an empty reviewer registry, an empty key history, the rust-analyzer version).");
                    founder_picker(ui, c);
                }
                RootState::Valid { .. } => {
                    ui.label("Present and readable: kept exactly as it is.");
                }
                RootState::Corrupt { error, .. } => corrupt_choice(ui, c, error),
            }
        });
        ui.separator();
        let blocked = matches!(c.plan.root, RootState::Corrupt { .. })
            && (c.corrupt == CorruptChoice::Undecided || c.corrupt == CorruptChoice::StartFresh && !c.fresh_confirmed);
        let corrupt = match (c.corrupt, &c.plan.restore) {
            (CorruptChoice::Restore, Ok(Some(r))) => Some(CorruptAction::Restore { commit: r.commit.clone() }),
            (CorruptChoice::StartFresh, _) => Some(CorruptAction::StartFresh),
            _ => None,
        };
        backend_picker(ui, c);
        let unavailable = c.backend == IndexBackendKind::Semantic && c.plan.rust_analyzer.is_none();
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!blocked && !unavailable, egui::Button::new(format!("Index: {}", c.backend.label())))
                .on_disabled_hover_text("Needs rust-analyzer (`rustup component add rust-analyzer`), or a decision on the corrupt kovan_root.toml above")
                .clicked()
            {
                answer = Answer::Go(c.backend.choices(c.founder.clone(), corrupt.clone()));
            }
            if ui
                .button("Download the nightly cache")
                .on_hover_text(
                    "Seconds instead of a full index: the call graph the nightly job built, from the newest \
                     kovan-derived release of this repository's GitHub origin. Nothing about you is sent. \
                     Functions changed since then read \"index out of date\" until you index.",
                )
                .clicked()
            {
                answer = Answer::Fetch;
            }
            if ui.button("Cancel").clicked() {
                answer = Answer::Cancel;
            }
        });
    });
    answer
}

/// The backend dropdown and the chosen backend's pros and cons (GitHub
/// #2065). GUI drawing code (exempt); the texts and the choices it makes
/// are `IndexBackendKind`'s, tested in `index_fresh::tests`.
fn backend_picker(ui: &mut egui::Ui, c: &mut Confirm) {
    ui.horizontal_wrapped(|ui| {
        ui.strong("Callees from");
        egui::ComboBox::from_id_salt("index-fresh-backend")
            .selected_text(c.backend.label())
            .show_ui(ui, |ui| {
                for kind in IndexBackendKind::ALL {
                    let disabled = kind == IndexBackendKind::Semantic && c.plan.rust_analyzer.is_none();
                    let text = if disabled { format!("{} (rust-analyzer not installed)", kind.label()) } else { kind.label().to_string() };
                    ui.add_enabled_ui(!disabled, |ui| {
                        ui.selectable_value(&mut c.backend, kind, text);
                    });
                }
            });
    });
    ui.columns(2, |cols| {
        cols[0].strong("Pros");
        for p in c.backend.pros() {
            cols[0].label(format!("\u{2022} {p}"));
        }
        cols[1].strong("Cons");
        for p in c.backend.cons() {
            cols[1].label(format!("\u{2022} {p}"));
        }
    });
    ui.add_space(4.0);
}

/// The founder for a new root: the keystore identities, or UNSET. GUI
/// drawing code (exempt).
fn founder_picker(ui: &mut egui::Ui, c: &mut Confirm) {
    let ids = c.plan.founders.ids();
    ui.horizontal_wrapped(|ui| {
        ui.label("Founder:");
        if ids.is_empty() {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "UNSET \u{2014} no sign-off identity in kovan's keystore; set [code_review] founder later",
            );
            return;
        }
        egui::ComboBox::from_id_salt("index-fresh-founder")
            .selected_text(c.founder.clone().unwrap_or_else(|| "UNSET".into()))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut c.founder, None, "UNSET");
                for id in &ids {
                    ui.selectable_value(&mut c.founder, Some(id.clone()), id);
                }
            });
    });
}

/// The corrupt-root choice (Leak Before Break). GUI drawing code (exempt).
fn corrupt_choice(ui: &mut egui::Ui, c: &mut Confirm, error: &str) {
    ui.colored_label(ui.visuals().error_fg_color, "kovan_root.toml is corrupt. It holds keys and an append-only history, so it is never silently overwritten.");
    ui.monospace(error);
    ui.label("Whatever you choose, the bad file is kept as kovan_root.toml.corrupt-<date>.");
    match &c.plan.restore {
        Ok(Some(r)) => {
            ui.radio_value(
                &mut c.corrupt,
                CorruptChoice::Restore,
                format!(
                    "Restore the last committed version that parses ({}, {})",
                    r.commit.get(..10).unwrap_or(&r.commit),
                    r.date
                ),
            );
        }
        Ok(None) => {
            ui.weak("No committed version parses, so there is nothing to restore.");
        }
        Err(e) => {
            ui.weak(format!("Nothing to restore: {e}"));
        }
    }
    ui.radio_value(
        &mut c.corrupt,
        CorruptChoice::StartFresh,
        "Start fresh (a new root; the old reviewers and keys are not carried over)",
    );
    if c.corrupt == CorruptChoice::StartFresh {
        ui.checkbox(
            &mut c.fresh_confirmed,
            "I understand: start a fresh kovan_root.toml",
        );
        founder_picker(ui, c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(root: &std::path::Path, rel: &str, text: &str) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn old() -> OldScip {
        OldScip {
            path: PathBuf::from("target/kovan-scip/index.scip"),
            bytes: 1,
            age_days: Some(14),
        }
    }

    /// The deletion is offered before a Structural or Compiler run, and not
    /// before a Semantic run, which writes a new index; nor when there is
    /// no old index.
    /// Methodology: `fetch_nightly` on a folder that is not a git
    /// repository, on a repository with no `origin`, and on one whose
    /// `origin` is not on GitHub. Pass: each is refused with a message
    /// saying why, and nothing is written under `target/kovan/derived`. The
    /// download itself (a GitHub origin) is not run in tests; its unpacking
    /// and release choice are tested in `kovan_review::commands::derived_cache`.
    ///
    /// Result (2026-12-16): passes.
    #[test]
    fn the_nightly_cache_download_needs_a_github_origin() {
        let d = tempfile::tempdir().unwrap();
        assert!(fetch_nightly(d.path()).unwrap_err().contains("git"));
        let run = |args: &[&str]| assert!(std::process::Command::new("git").arg("-C").arg(d.path()).args(args).output().unwrap().status.success());
        run(&["init", "-q"]);
        assert!(fetch_nightly(d.path()).unwrap_err().contains("no `origin`"));
        run(&["remote", "add", "origin", "https://example.org/o/r.git"]);
        assert!(fetch_nightly(d.path()).unwrap_err().contains("not a GitHub repository"));
        assert!(!d.path().join("target/kovan/derived").exists());
    }

    #[test]
    fn the_old_scip_index_is_offered_unless_the_run_writes_a_new_one() {
        assert_eq!(offer_scip_cleanup(IndexBackendKind::Structural, Some(old())), Some(old()));
        assert_eq!(offer_scip_cleanup(IndexBackendKind::Compiler, Some(old())), Some(old()));
        assert_eq!(offer_scip_cleanup(IndexBackendKind::Semantic, Some(old())), None);
        assert_eq!(offer_scip_cleanup(IndexBackendKind::Structural, None), None);
    }

    /// "Delete it and index" deletes the old SCIP index before the run and
    /// says so first in the report; "Keep it and index" leaves it. The run
    /// is the structural index of a one-crate workspace, in process.
    #[test]
    fn delete_it_and_index_removes_the_old_scip_index_first() {
        for remove in [true, false] {
            let d = tempfile::tempdir().unwrap();
            let p = d.path().join("solo");
            put(&p, "Cargo.toml", "[package]\nname = \"solo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n");
            put(&p, "src/lib.rs", "/// Doubles.\npub fn f(x: u32) -> u32 {\n    x * 2\n}\n");
            put(&p, crate::code_review_data::SCIP_FILE, "an index of an older commit");
            let ctl = RunControl::default();
            let lines = match run_after_cleanup(&p, &FreshChoices::default(), &ctl, remove) {
                Ok(lines) => lines,
                Err(e) if e.contains("cargo metadata") => {
                    eprintln!("cargo metadata unavailable ({e}): skipped");
                    return;
                }
                Err(e) => panic!("the run must succeed: {e}"),
            };
            let scip = crate::code_review_data::scip_path(&p);
            if remove {
                assert!(!scip.exists(), "deleted");
                assert!(lines[0].starts_with("removed the old SCIP index"), "{lines:?}");
            } else {
                assert!(scip.exists(), "kept");
                assert!(!lines.iter().any(|l| l.contains("SCIP index")), "{lines:?}");
            }
        }
    }
}
