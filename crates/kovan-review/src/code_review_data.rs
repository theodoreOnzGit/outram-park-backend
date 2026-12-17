//! The **Code Review view's data folder** (GitHub #820): what desktop kovan
//! builds, from a workspace's saved SCIP index, so the embedded Code Review
//! UI (`kovan-web`'s `CodeReview`, `app::code_review_view`) opens with no
//! file for the user to find.
//!
//! The folder has the layout `kovan-web` reads on the published site
//! (`kovan_web::data`, written there by `crates/kovan-web/web/data.sh`):
//!
//! ```text
//! <workspace>/target/kovan-code-review/data/
//!   code_map.json      the crates and their tags (cargo metadata)
//!   graph/index.json   the split call graph's index, with stamp states
//!                      (from `review.md`; see below)
//!   graph/search.json  its search index
//!   graph/<crate>.json one slice per crate
//!   build.json         commit, and which crates rust-analyzer did not index
//! ```
//!
//! It is a **disposable cache** under `target/`, never committed, and built
//! by the same functions `kovan-cli code-map` and `kovan-cli call-graph
//! --scip <file> --split-dir <dir>` call; nothing here is a second call-graph
//! builder. **rust-analyzer is not run**: the input is the index "Index
//! fresh" left at [`SCIP_FILE`].
//!
//! `build.json` is written last and is the freshness marker
//! ([`data_state`]): data older than the SCIP index is rebuilt.
//!
//! **Without a SCIP index (GitHub #2065, the everyday case)** the call graph
//! is built STRUCTURALLY from the source (`call_graph::build_from_syn_controlled`:
//! syn, by name and path, no rust-analyzer), and `build.json` says
//! `"backend": "syn"` with the counts of what was left unresolved. Such data
//! is current while `HEAD` is the commit it was built at. A SCIP index, which
//! only an explicit semantic validation writes, is used when it is there.
//! ~~Without one the tab asked for "Index fresh" first.~~
//!
//! **Stamp states (2026-10-10, #770).** The `stamps` in `graph/index.json`
//! come from [`crate::stamping::stamp_states`] (signed `review.md` entries
//! through the staleness engine), as `kovan-cli call-graph --split-dir`
//! writes them (~~the legacy `review/stamps.toml`~~ **CORRECTED
//! 2026-10-10**, maintainer: switched to `review.md`). The Code Review view
//! also recomputes them on a worker once the data is loaded and after each
//! stamp.

use std::path::{Path, PathBuf};

use crate::code_map::CodeMap;
use crate::commands::index_control::RunControl;
use crate::commands::{call_graph, index};

/// The data folder, workspace-relative.
pub const DATA_DIR: &str = "target/kovan-code-review/data";

/// The SCIP index an index run leaves, workspace-relative.
pub const SCIP_FILE: &str = "target/kovan-scip/index.scip";

/// `<workspace>/`[`DATA_DIR`].
pub fn data_dir(workspace: &Path) -> PathBuf {
    workspace.join(DATA_DIR)
}

/// `<workspace>/`[`SCIP_FILE`].
pub fn scip_path(workspace: &Path) -> PathBuf {
    workspace.join(SCIP_FILE)
}

/// A SCIP index left in [`SCIP_FILE`] by an earlier run: how large, and
/// how long ago it was written. Read on the "Index fresh…" planning worker
/// so the dialog can offer to delete it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OldScip {
    pub path: PathBuf,
    pub bytes: u64,
    /// Whole days since it was written; `None` when the file system gives
    /// no modification time.
    pub age_days: Option<u64>,
}

impl OldScip {
    /// "572 MB, written 14 days ago", for the dialog.
    pub fn describe(&self) -> String {
        let mb = self.bytes as f64 / 1.0e6;
        let size = if mb >= 1.0 { format!("{mb:.0} MB") } else { format!("{} bytes", self.bytes) };
        match self.age_days {
            Some(0) => format!("{size}, written today"),
            Some(1) => format!("{size}, written 1 day ago"),
            Some(d) => format!("{size}, written {d} days ago"),
            None => size,
        }
    }
}

/// The SCIP index an earlier run left in `workspace`, if there is one.
///
/// Nothing deletes it on its own (maintainer, 2026-12-11: "instead of
/// auto-cleaning, give the user the option to clean old scip when clicking
/// index fresh"). It matters because [`build`] falls back to it once `HEAD`
/// has moved past a Compiler (MIR) index, and an index of an older commit
/// can name files that no longer exist.
pub fn old_scip(workspace: &Path) -> Option<OldScip> {
    let path = scip_path(workspace);
    let meta = match std::fs::metadata(&path) {
        Ok(m) if m.is_file() => m,
        Ok(_) | Err(_) => return None,
    };
    let age_days = match meta.modified() {
        Ok(t) => match t.elapsed() {
            Ok(d) => Some(d.as_secs() / 86_400),
            Err(_) => Some(0),
        },
        Err(_) => None,
    };
    Some(OldScip {
        path,
        bytes: meta.len(),
        age_days,
    })
}

/// Delete the SCIP index in [`SCIP_FILE`], when the user has chosen to in
/// the "Index fresh…" dialog. Only that file: the partitioned run's cache
/// (`target/kovan-scip/parts/`) and the MIR shards (`target/kovan-mir/`,
/// cargo's own build cache) stay (maintainer, 2026-12-11: "don't delete the
/// old MIR shards, only delete old SCIP indicies"). Returns the line the
/// run's report shows; a file already gone is not an error.
pub fn remove_old_scip(workspace: &Path) -> Result<String, String> {
    let path = scip_path(workspace);
    match std::fs::remove_file(&path) {
        Ok(()) => Ok(format!("removed the old SCIP index {}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Ok(format!("no old SCIP index at {}", path.display()))
        }
        Err(e) => Err(format!("removing {}: {e}", path.display())),
    }
}

/// Whether the data folder can be used as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataState {
    /// No data yet (from a SCIP index, or structural when there is none).
    Missing,
    /// The SCIP index is newer than the data, or the data was written in
    /// an older call-graph layout (it would lack what a newer layout adds,
    /// such as the types and constants of schema 4, #843).
    Stale,
    /// The data was built from the SCIP index that is there.
    Current,
}

/// Compare the data's `build.json` with the SCIP index, by modification
/// time, and the call-graph layout the data was written in
/// (`graph/index.json`'s `graph_schema`) with the one this build writes.
pub fn data_state(workspace: &Path) -> DataState {
    if mir_shards(workspace).is_some() {
        return state_for_backend(workspace, "mir");
    }
    let modified = |p: PathBuf| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let Some(scip) = modified(scip_path(workspace)) else {
        return structural_state(workspace);
    };
    match modified(data_dir(workspace).join("build.json")) {
        None => DataState::Missing,
        Some(built) if built < scip => DataState::Stale,
        Some(_) => {
            let written = std::fs::read_to_string(data_dir(workspace).join("graph/index.json"))
                .ok()
                .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
                .and_then(|v| v["graph_schema"].as_u64());
            if written == Some(u64::from(kovan_common::call_graph::SCHEMA_VERSION)) {
                DataState::Current
            } else {
                DataState::Stale
            }
        }
    }
}

/// [`data_state`] when there is no SCIP index: structural data (`"backend":
/// "syn"`) built at the commit `HEAD` is now, in the current layout, is
/// current; anything else is rebuilt.
fn structural_state(workspace: &Path) -> DataState {
    state_for_backend(workspace, "syn")
}

/// The MIR shards the last index left (GitHub #2065), when that index was
/// a Compiler (`--mir`) run at the commit `HEAD` is now and the shards are
/// there: the Code Review graph is then built from them, ahead of an older
/// SCIP index. Shards of another commit are not used (today's call sites
/// with yesterday's callees would mislead).
pub fn mir_shards(workspace: &Path) -> Option<PathBuf> {
    let b = index::read_index_backend(workspace)?;
    let head = crate::index_fresh::root_file::head_or_none(workspace);
    let dir = workspace.join("target").join("kovan-mir").join("shards");
    (b.backend == "mir" && b.commit == head && dir.is_dir()).then_some(dir)
}

/// [`data_state`] for data built from the source (`"syn"`, or `"mir"`
/// from shards): current when `build.json` names that backend and the
/// commit `HEAD` is now, in the current layout.
fn state_for_backend(workspace: &Path, backend: &str) -> DataState {
    let read = |rel: &str| -> Option<serde_json::Value> {
        let text = match std::fs::read_to_string(data_dir(workspace).join(rel)) {
            Ok(t) => t,
            Err(_) => return None,
        };
        match serde_json::from_str(&text) {
            Ok(v) => Some(v),
            Err(_) => None,
        }
    };
    let Some(build) = read("build.json") else {
        return DataState::Missing;
    };
    let head = crate::index_fresh::root_file::head_or_none(workspace);
    let schema = read("graph/index.json").and_then(|v| v["graph_schema"].as_u64());
    let current = build["call_graph"]["backend"] == backend
        && build["commit"] == serde_json::json!(head)
        && schema == Some(u64::from(kovan_common::call_graph::SCHEMA_VERSION));
    if current {
        DataState::Current
    } else {
        DataState::Stale
    }
}

/// What a build wrote.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BuildReport {
    pub dir: PathBuf,
    /// Workspace crates in the code map.
    pub crates: usize,
    /// Crates with source files that the SCIP index holds no document of
    /// ([`index::crates_not_in_scip`]): shown by the UI as having no call
    /// graph, never silently.
    pub not_in_scip: Vec<String>,
    /// Built structurally (no SCIP index, GitHub #2065): the generator's
    /// line, with what was left unresolved; `None` for a SCIP build.
    #[serde(default)]
    pub structural: Option<String>,
    /// Built from a Compiler index's MIR shards (GitHub #2065): the
    /// generator's line; `None` otherwise.
    #[serde(default)]
    pub compiler: Option<String>,
}

impl BuildReport {
    /// One line for the view.
    pub fn describe(&self) -> String {
        if let Some(g) = &self.compiler {
            return format!("{} crate(s); call graph from the COMPILER (rustc MIR, compiler-verified callees): {g}", self.crates);
        }
        if let Some(g) = &self.structural {
            return format!(
                "{} crate(s); call graph STRUCTURAL (syn, not compiler-verified): {g}. \
                 \"Index fresh\" in the Code Map view with Compiler (rustc MIR) or Semantic (SCIP) gives the compiler-aware graph",
                self.crates
            );
        }
        if self.not_in_scip.is_empty() {
            format!("{} crate(s); call graph for all of them", self.crates)
        } else {
            format!(
                "{} crate(s); rust-analyzer did not index {}, so they have no call graph: {}",
                self.crates,
                self.not_in_scip.len(),
                self.not_in_scip.join(", ")
            )
        }
    }
}

/// Build the data folder of `workspace` from its saved SCIP index (module
/// doc). Slow for a large workspace (reading the index and resolving every
/// call), so the app runs it on a worker thread and shows `ctl`'s progress.
pub fn build(workspace: &Path, ctl: &RunControl) -> Result<BuildReport, String> {
    let scip = scip_path(workspace);
    let dir = data_dir(workspace);
    let graph = dir.join("graph");
    std::fs::create_dir_all(&graph).map_err(|e| format!("creating {}: {e}", graph.display()))?;
    // A build that stops half way must not look current.
    let marker = dir.join("build.json");
    if marker.exists() {
        std::fs::remove_file(&marker).map_err(|e| format!("{}: {e}", marker.display()))?;
    }

    ctl.phase("code review data: reading the crates (cargo metadata)", 0);
    let json = crate::code_map::run_cargo_metadata(workspace, false)?;
    let (map, _untagged) =
        CodeMap::from_cargo_metadata_allowing_untagged(&json).map_err(|e| e.join("\n"))?;
    let mut text = serde_json::to_string_pretty(&map).map_err(|e| e.to_string())?;
    text.push('\n');
    write(&dir.join("code_map.json"), &text)?;
    ctl.check()?;

    if let Some(shards) = mir_shards(workspace) {
        return build_from_source(workspace, &dir, &graph, &marker, map.crates.len(), Some(&shards), ctl);
    }
    if !scip.is_file() {
        return build_structural(workspace, &dir, &graph, &marker, map.crates.len(), ctl);
    }
    ctl.phase("code review data: reading the SCIP index", 0);
    let ix = call_graph::read_scip(&scip)?;
    let rust_analyzer = format!("{} {}", ix.tool_name, ix.tool_version)
        .trim()
        .to_string();
    let members = call_graph::member_dirs(workspace)?;
    let (_, not_in_scip) = index::crates_not_in_scip(workspace, &members, &members, &ix);
    ctl.check()?;

    ctl.phase("code review data: building the call graph", 0);
    let doc = call_graph::build_from_scip_controlled(workspace, None, ix, ctl)?;
    ctl.check()?;
    ctl.phase("code review data: writing", 0);
    call_graph::write_split(workspace, &doc, &graph)?;

    let build = serde_json::json!({
        "commit": crate::index_fresh::root_file::head_or_none(workspace),
        "call_graph": {
            "backend": "scip",
            "rust_analyzer": rust_analyzer,
            "stale": [],
            "missing": not_in_scip,
        },
    });
    let mut text = serde_json::to_string_pretty(&build).map_err(|e| e.to_string())?;
    text.push('\n');
    write(&marker, &text)?;
    ctl.phase("code review data: done", 0);
    Ok(BuildReport {
        dir,
        crates: map.crates.len(),
        not_in_scip,
        structural: None,
        compiler: None,
    })
}

/// [`build`] with no SCIP index (GitHub #2065): the call graph found
/// structurally from the source, marked as such in `build.json`.
fn build_structural(
    workspace: &Path,
    dir: &Path,
    graph: &Path,
    marker: &Path,
    crates: usize,
    ctl: &RunControl,
) -> Result<BuildReport, String> {
    build_from_source(workspace, dir, graph, marker, crates, None, ctl)
}

/// [`build_structural`], or with `shards` the compiler's callees from a
/// Compiler index's MIR shards (`"backend": "mir"`, GitHub #2065).
fn build_from_source(
    workspace: &Path,
    dir: &Path,
    graph: &Path,
    marker: &Path,
    crates: usize,
    shards: Option<&Path>,
    ctl: &RunControl,
) -> Result<BuildReport, String> {
    let doc = match shards {
        Some(sh) => {
            ctl.phase("code review data: building the call graph (compiler, rustc MIR shards)", 0);
            call_graph::build_from_mir_shards_controlled(workspace, None, sh, ctl)?
        }
        None => {
            ctl.phase("code review data: building the call graph (structural, syn)", 0);
            call_graph::build_from_syn_controlled(workspace, None, ctl)?
        }
    };
    ctl.check()?;
    ctl.phase("code review data: writing", 0);
    call_graph::write_split(workspace, &doc, graph)?;
    let generator = match &doc.generator {
        Some(g) => g.rust_analyzer.clone(),
        None => String::new(),
    };
    let build = serde_json::json!({
        "commit": crate::index_fresh::root_file::head_or_none(workspace),
        "call_graph": {
            "backend": if shards.is_some() { "mir" } else { "syn" },
            "rust_analyzer": generator,
            "stale": [],
            "missing": [],
        },
    });
    let mut text = match serde_json::to_string_pretty(&build) {
        Ok(t) => t,
        Err(e) => return Err(e.to_string()),
    };
    text.push('\n');
    write(marker, &text)?;
    ctl.phase("code review data: done", 0);
    Ok(BuildReport {
        dir: dir.to_path_buf(),
        crates,
        not_in_scip: Vec::new(),
        structural: if shards.is_some() { None } else { Some(generator.clone()) },
        compiler: if shards.is_some() { Some(generator) } else { None },
    })
}

/// Build the Code Review data folder in a short-lived worker subprocess
/// (`kovan --build-code-review-data <workspace> --report-out <file>`) so the
/// OS reclaims 100% of the SCIP decode and call-graph heap when the worker
/// exits, rather than stranding multi-GB glibc arenas inside the long-lived
/// GUI process. Falls back to in-process [`build`] under test (`cfg!(test)`, or the
/// `test-support` feature that kovan's tests enable).
pub fn build_in_subprocess(workspace: &Path, ctl: &RunControl) -> Result<BuildReport, String> {
    if cfg!(any(test, feature = "test-support")) {
        return build(workspace, ctl);
    }
    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let dir = data_dir(workspace);
    std::fs::create_dir_all(&dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
    let log_path = dir.join("build-worker.log");
    let report_path = dir.join(format!("build-report-{}.json", std::process::id()));
    let _ = std::fs::remove_file(&report_path);

    let ws_plain = crate::commands::index_control::plain_path(workspace);
    let rep_plain = crate::commands::index_control::plain_path(&report_path);
    let mut cmd = crate::commands::index_control::command(
        exe.as_os_str(),
        &[
            "--build-code-review-data".as_ref(),
            ws_plain.as_os_str(),
            "--report-out".as_ref(),
            rep_plain.as_os_str(),
        ],
        ctl.nice,
    );
    cmd.current_dir(&ws_plain);
    let status = crate::commands::index_control::run_child(cmd, &log_path, "code review data", ctl)?;
    if !status.success() {
        let _ = std::fs::remove_file(&report_path);
        return Err(format!(
            "code review data worker failed ({status}); see {}",
            log_path.display()
        ));
    }
    let text = std::fs::read_to_string(&report_path)
        .map_err(|e| format!("reading {}: {e}", report_path.display()))?;
    let _ = std::fs::remove_file(&report_path);
    serde_json::from_str(&text).map_err(|e| format!("parsing build report: {e}"))
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|e| format!("writing {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kovan_common::call_graph::split::SplitIndex;

    fn put(root: &Path, rel: &str, text: &str) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    /// Methodology (GitHub #2065): the Code Review data after a Compiler
    /// index. A throwaway crate (`f` calls `a::g`), a hand-written MIR shard
    /// saying so, and the index marker saying the last index was `mir` at
    /// this commit. Pass: `mir_shards` finds the shards, the state is
    /// `Missing` then `Current` after a build, the build is marked `mir` and
    /// described as the compiler's, and the slice holds `f -> a::g`. With
    /// the marker naming another commit, the shards are not used.
    ///
    /// Result (2026-12-07): passes.
    #[test]
    fn after_a_compiler_index_the_review_graph_is_the_compilers() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        put(p, "Cargo.toml", "[package]\nname = \"solo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n");
        put(p, "src/lib.rs", "pub mod a;\npub fn f(x: u32) -> u32 {\n    a::g(x) * 2\n}\n");
        put(p, "src/a.rs", "pub fn g(x: u32) -> u32 {\n    x + 1\n}\n");
        let shard = serde_json::json!({
            "schema": 4, "adapter": "mir-text-v1", "rustc": "rustc test", "crate_name": "solo",
            "src": "src/lib.rs", "cfg": [],
            "functions": [{"header": "f", "calls": [["a::g", false]]}, {"header": "a::g", "calls": []}],
        });
        put(p, "target/kovan-mir/shards/solo-0.shard.json", &shard.to_string());
        let head = crate::index_fresh::root_file::head_or_none(p);
        let marker = |commit: &str| serde_json::json!({"backend": "mir", "commit": commit, "generator": "", "crates": ["solo"]}).to_string();
        put(p, index::BACKEND_FILE, &marker("another-commit"));
        assert_eq!(mir_shards(p), None);
        put(p, index::BACKEND_FILE, &marker(&head));
        assert!(mir_shards(p).is_some());
        assert_eq!(data_state(p), DataState::Missing);
        let report = build(p, &RunControl::default()).unwrap();
        assert!(report.compiler.is_some() && report.structural.is_none(), "{report:?}");
        assert!(report.describe().contains("COMPILER"), "{}", report.describe());
        assert_eq!(data_state(p), DataState::Current);
        let dir = data_dir(p);
        let build_json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("build.json")).unwrap()).unwrap();
        assert_eq!(build_json["call_graph"]["backend"], "mir");
        let index: SplitIndex = serde_json::from_str(&std::fs::read_to_string(dir.join("graph/index.json")).unwrap()).unwrap();
        let slice = std::fs::read_to_string(dir.join(format!("graph/{}", index.crates[0].file))).unwrap();
        assert!(slice.contains("src/a.rs::g"), "the compiler's graph has f -> a::g:\n{slice}");
    }

    /// Methodology: a throwaway single crate (`f` in `src/lib.rs` calls `g`
    /// in `src/a.rs`) and a hand-encoded SCIP index of it, with document
    /// paths written the Windows way. ~~Without the index the state is
    /// `NoScip` and a build is refused~~ (CHANGED 2026-12-07, #2065: without
    /// it the data is built structurally, marked `syn`, holds `f -> a::g` and
    /// is current); with it the state is ~~`Missing`~~ `Stale`, the
    /// build writes every file of the layout, each parses as the type
    /// `kovan-web` reads it into, the call from `f` to `g` is in the crate's
    /// slice, and the state becomes `Current`. A crate the index does not
    /// cover is named in `build.json`. No rust-analyzer is run. A struct
    /// in `src/a.rs` is in the slice as an item (#843), and data whose
    /// `graph_schema` is the previous layout's reads as `Stale`, so the
    /// view rebuilds it.
    ///
    /// Result: ~~(2026-10-10, Windows 11): see the run recorded in the
    /// commit that added this test~~ **CORRECTED 2026-10-10**: that commit
    /// (cf9346ab6d) was never compiled, so it records no run. First run:
    /// passes on Linux (Arch, release, 2026-10-10, branch `stamping-gui`).
    /// Not re-checked on Windows.
    #[test]
    fn the_data_folder_is_built_from_a_saved_index_and_knows_when_it_is_current() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        put(
            p,
            "Cargo.toml",
            "[package]\nname = \"solo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        );
        put(
            p,
            "src/lib.rs",
            "pub mod a;\n/// Doubles.\npub fn f(x: u32) -> u32 {\n    a::g(x) * 2\n}\n",
        );
        put(p, "src/a.rs", "pub fn g(x: u32) -> u32 {\n    x + 1\n}\n\n/// A pair.\npub struct Pair {\n    pub a: u32,\n}\n");
        let ctl = RunControl::default();
        // ~~Without the index the state is `NoScip` and a build is
        // refused~~ CHANGED 2026-12-07 (#2065): without it the data is
        // built structurally, marked `syn`, and current at this commit.
        assert_eq!(data_state(p), DataState::Missing);
        let report = build(p, &ctl).unwrap();
        let generator = report.structural.clone().expect("a structural build");
        assert!(generator.contains("structural"), "{generator}");
        assert!(report.describe().contains("STRUCTURAL"), "{}", report.describe());
        assert_eq!(data_state(p), DataState::Current);
        {
            let dir = data_dir(p);
            let index: SplitIndex =
                serde_json::from_str(&std::fs::read_to_string(dir.join("graph/index.json")).unwrap()).unwrap();
            let slice = std::fs::read_to_string(dir.join(format!("graph/{}", index.crates[0].file))).unwrap();
            assert!(slice.contains("src/a.rs::g"), "the structural graph finds f -> a::g:\n{slice}");
            let build_json: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(dir.join("build.json")).unwrap()).unwrap();
            assert_eq!(build_json["call_graph"]["backend"], "syn");
        }

        let f = "rust-analyzer cargo solo 0.1.0 f().";
        let g = "rust-analyzer cargo solo 0.1.0 a/g().";
        let lib = [(&[2u32, 7, 8][..], f, 1u64), (&[3, 7, 8], g, 0)];
        let a = [(&[0u32, 7, 8][..], g, 1u64)];
        let bytes =
            crate::scip::encode::index("1.97.1", &[("src\\lib.rs", &lib), ("src\\a.rs", &a)]);
        std::fs::create_dir_all(scip_path(p).parent().unwrap()).unwrap();
        // The structural data was written before the index: dated a minute
        // earlier, so the comparison does not depend on the clock ticking
        // between the two writes.
        let earlier = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
        std::fs::File::options().write(true).open(data_dir(p).join("build.json")).unwrap().set_modified(earlier).unwrap();
        std::fs::write(scip_path(p), bytes).unwrap();
        // ~~`Missing`~~: the structural data is older than the new SCIP
        // index, so it is rebuilt from the index (#2065).
        assert_eq!(data_state(p), DataState::Stale);

        let report = build(p, &ctl).unwrap();
        assert_eq!(report.crates, 1);
        // The call-graph progress reaches the run control the tab reads.
        let log = ctl.snapshot().unwrap().log;
        assert!(log.iter().any(|l| l.contains("functions to expand")), "{log:?}");
        assert!(log.iter().any(|l| l.starts_with("call-graph: done in")), "{log:?}");
        assert!(report.not_in_scip.is_empty(), "{report:?}");
        assert!(report.describe().contains("all of them"));
        assert_eq!(data_state(p), DataState::Current);
        let dir = data_dir(p);
        let read = |rel: &str| std::fs::read_to_string(dir.join(rel)).unwrap();
        let map: CodeMap = serde_json::from_str(&read("code_map.json")).unwrap();
        assert_eq!(map.crates.len(), 1);
        let index: SplitIndex = serde_json::from_str(&read("graph/index.json")).unwrap();
        assert_eq!(index.crates.len(), 1);
        assert_eq!(index.crates[0].name, "solo");
        let slice = read(&format!("graph/{}", index.crates[0].file));
        assert!(
            slice.contains("src/a.rs::g"),
            "the call to g is in the slice:\n{slice}"
        );
        assert!(slice.contains("src/a.rs::Pair") && slice.contains("\"shape\":\"struct\""), "{slice}");
        // The same data marked as written in the previous layout is stale.
        let index_text = read("graph/index.json");
        let now = format!("\"graph_schema\":{}", kovan_common::call_graph::SCHEMA_VERSION);
        assert!(index_text.contains(&now), "{index_text}");
        let old = index_text.replace(&now, &format!("\"graph_schema\":{}", kovan_common::call_graph::SCHEMA_VERSION - 1));
        std::fs::write(dir.join("graph/index.json"), old).unwrap();
        assert_eq!(data_state(p), DataState::Stale);
        std::fs::write(dir.join("graph/index.json"), &index_text).unwrap();
        assert_eq!(data_state(p), DataState::Current);
        let build_json: serde_json::Value = serde_json::from_str(&read("build.json")).unwrap();
        assert_eq!(build_json["call_graph"]["backend"], "scip");
        assert_eq!(
            build_json["call_graph"]["rust_analyzer"],
            "rust-analyzer 1.97.1"
        );
        assert_eq!(
            build_json["call_graph"]["missing"]
                .as_array()
                .unwrap()
                .len(),
            0
        );

        // An index that covers nothing of the crate: named, not silent.
        let other = [(
            &[0u32, 7, 8][..],
            "rust-analyzer cargo other 0.1.0 h().",
            1u64,
        )];
        let bytes = crate::scip::encode::index("1.97.1", &[("crates\\other\\src\\lib.rs", &other)]);
        std::fs::write(scip_path(p), bytes).unwrap();
        let report = build(p, &ctl).unwrap();
        assert_eq!(report.not_in_scip, vec!["solo".to_string()]);
        assert!(report.describe().contains("did not index 1"));
        let build_json: serde_json::Value = serde_json::from_str(&read("build.json")).unwrap();
        assert_eq!(build_json["call_graph"]["missing"][0], "solo");
    }
    /// An old SCIP index is found with its size, and deleting it removes
    /// only that file: the SCIP partitions and the MIR shards stay
    /// (maintainer, 2026-12-11).
    #[test]
    fn an_old_scip_index_is_offered_and_only_it_is_removed() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        assert_eq!(old_scip(p), None, "nothing to offer in an empty workspace");
        put(p, SCIP_FILE, &"x".repeat(2_400_000));
        put(p, "target/kovan-scip/parts/p0.scip", "a partition");
        put(p, "target/kovan-mir/shards/solo-0.shard.json", "{}");

        let old = old_scip(p).expect("the old index is found");
        assert_eq!(old.bytes, 2_400_000);
        assert_eq!(old.age_days, Some(0));
        assert_eq!(old.describe(), "2 MB, written today");

        let said = remove_old_scip(p).unwrap();
        assert!(said.starts_with("removed the old SCIP index"), "{said}");
        assert!(!scip_path(p).exists());
        assert!(p.join("target/kovan-scip/parts/p0.scip").exists(), "SCIP partitions kept");
        assert!(p.join("target/kovan-mir/shards/solo-0.shard.json").exists(), "MIR shards kept");
        assert_eq!(old_scip(p), None);
        let again = remove_old_scip(p).unwrap();
        assert!(again.starts_with("no old SCIP index"), "{again}");
    }
}
