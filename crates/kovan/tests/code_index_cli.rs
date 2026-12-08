//! End-to-end check of `kovan-cli index` (GitHub #767) on a throwaway
//! one-crate workspace in a temp directory, committed to a fresh git
//! repository.
//!
//! **Methodology.**
//!
//! 1. **No rust-analyzer** (`PATH` holding only `git` and `cargo`):
//!    `kovan-cli index --semantic` fails with the typed "rust-analyzer is
//!    not installed" error and writes nothing. ~~(`kovan-cli index` did,
//!    before the structural default.)~~
//!
//!    Step 1b (CHANGED 2026-12-07, GitHub #2065), **the structural
//!    default**: plain `kovan-cli index`, still without rust-analyzer,
//!    succeeds; `twice`'s callees are `leaf` (same file) and
//!    `util::helper` (module path), found by the syn resolver; no
//!    `kovan_links.json` is written (it comes only from the semantic index);
//!    the provenance marker says `syn`. The files are then removed, so step
//!    2 starts as before.
//! 2. **Full run** (`rust-analyzer scip` once, `--semantic`): one `kovan.toml` per folder
//!    with `.rs` files (`src/`, `tests/`), `kovan_links.json` at the crate
//!    root that parses and answers go-to-definition for a call in `lib.rs`.
//! 3. **Deterministic**: a second run from the same index writes nothing and
//!    `--check` passes; `--draft-upstream` prints a draft `[upstream]` entry
//!    from `util.rs`'s provenance header (noting the abbreviated commit) and
//!    writes no `review.md`.
//!
//!    Step 3b, **test evidence in `kovan.toml`**: `kovan-cli test` (the
//!    real suite of the fixture) writes `[test_run]` into both folders'
//!    `kovan.toml` (`t_twice` in `src/`, `it_leaf` in `tests/`), and a
//!    regeneration carries it over (`--check` passes). The files are then
//!    committed.
//! 4. **Self-healing**: a hand-edited `src/kovan.toml`, a conflict-marked
//!    `tests/kovan.toml` and an orphan written for a folder with no code are
//!    caught by `--check` (fails, writes nothing), then regenerated or
//!    removed by a run, back to the bytes of step 3b (the conflicted file's
//!    `[test_run]` recovered from HEAD); a fixture copy naming another
//!    folder is left alone. `review.md` is never written.
//! 5. **Refresh without rust-analyzer**: `twice` edited; `index --refresh`
//!    under the stripped `PATH` marks it `index_out_of_date` and keeps
//!    `leaf` as it was, and the plain `index` still refuses, leaving the
//!    refreshed files as they are (`--semantic`: the structural default
//!    would run without it).
//!
//! **Gate.** Steps 2-5 need `rust-analyzer` and `git`; without them the test
//! prints why and checks step 1 only.
//!
//! **Result (2026-10-07, rust-analyzer 1.98.0):** passes.

mod support;

use std::path::{Path, PathBuf};
use std::process::Command;

use kovan_common::code_index::links::LinkIndex;
use kovan_common::review::index::FolderIndex;

const LIB: &str = "pub mod util;

/// Doubles.
pub fn leaf(x: f64) -> f64 {
    x * 2.0
}

pub fn twice(x: f64) -> f64 {
    leaf(x) + util::helper(x)
}

#[cfg(test)]
mod tests {
    #[test]
    fn t_twice() {
        assert!(super::twice(1.0) > 0.0);
    }
}
";

const UTIL: &str = "// Upstream project : NJOY2016
// Upstream repository : https://github.com/njoy/NJOY2016
// Upstream commit : ac5adf5
// Upstream source : src/util.f90

pub fn helper(x: f64) -> f64 {
    x + 1.0
}
";

const IT: &str = "#[test]
fn it_leaf() {
    assert_eq!(kern::leaf(1.0), 2.0);
}
";

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

fn read(root: &Path, rel: &str) -> String {
    std::fs::read_to_string(root.join(rel)).unwrap_or_default()
}

/// A directory holding only `git` and `cargo`: a PATH without
/// rust-analyzer.
fn stripped_path(dir: &Path) -> PathBuf {
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    for tool in ["git", "cargo"] {
        if let Ok(p) = which::which(tool) {
            #[cfg(unix)]
            std::os::unix::fs::symlink(p, bin.join(tool)).unwrap();
        }
    }
    bin
}

fn kovan(args: &[&str], path: Option<&Path>) -> std::process::Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_kovan-cli"));
    c.args(args);
    if let Some(p) = path {
        c.env("PATH", p);
    }
    c.output().expect("spawn kovan-cli")
}

fn git(root: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .args(args)
        .current_dir(root)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.org")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.org")
        .status()
        .unwrap()
        .success();
    assert!(ok, "git {args:?}");
}

fn function<'a>(fi: &'a FolderIndex, file: &str, name: &str) -> &'a kovan_common::review::index::FunctionIndex {
    fi.modules[file].functions.iter().find(|f| f.name == name).unwrap()
}

#[test]
fn index_builds_heals_and_refreshes_without_rust_analyzer() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("ws");
    write(&root, "Cargo.toml", "[workspace]\nmembers = [\"crates/kern\"]\nresolver = \"2\"\n");
    write(
        &root,
        "crates/kern/Cargo.toml",
        "[package]\nname = \"kern\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    write(&root, "crates/kern/src/lib.rs", LIB);
    write(&root, "crates/kern/src/util.rs", UTIL);
    write(&root, "crates/kern/tests/it.rs", IT);
    write(&root, ".gitignore", "target/\n");
    let root_s = root.to_str().unwrap().to_string();
    let bare = stripped_path(tmp.path());

    // 1. No rust-analyzer: the semantic index is a typed error, nothing
    // written.
    let out = kovan(&["index", "--workspace", &root_s, "--semantic"], Some(&bare));
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("rust-analyzer is not installed"), "{err}");
    assert!(err.contains("--refresh"), "{err}");
    assert!(!root.join("crates/kern/src/kovan.toml").exists());

    // 1b. The structural default (#2065): no rust-analyzer needed.
    let out = kovan(&["index", "--workspace", &root_s], Some(&bare));
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let fi = kovan_common::code_index::derived::load(&root, &read(&root, "crates/kern/src/kovan.toml")).unwrap();
    let twice = function(&fi, "lib.rs", "twice");
    let want = [function(&fi, "lib.rs", "leaf").id.clone(), function(&fi, "util.rs", "helper").id.clone()];
    for w in &want {
        assert!(twice.callees.contains(w), "{w} in {:?}", twice.callees);
    }
    assert!(!twice.index_out_of_date);
    assert!(!root.join("crates/kern/kovan_links.json").exists());
    let backend = std::fs::read_to_string(root.join("target/kovan/derived/index-backend.json")).unwrap();
    assert!(backend.contains("\"backend\": \"syn\""), "{backend}");
    for f in ["crates/kern/src/kovan.toml", "crates/kern/tests/kovan.toml"] {
        let _ = std::fs::remove_file(root.join(f));
    }
    let _ = std::fs::remove_dir_all(root.join("target/kovan"));

    if !support::rust_analyzer_runs() || which::which("git").is_err() {
        eprintln!("SKIPPED steps 2-5: rust-analyzer or git is not on PATH");
        return;
    }
    let lock = Command::new("cargo")
        .args(["generate-lockfile", "--offline"])
        .current_dir(&root)
        .status()
        .unwrap();
    assert!(lock.success());
    git(&root, &["init", "-q"]);
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "fixture"]);

    // 2. Full run.
    let out = kovan(&["index", "--workspace", &root_s, "--semantic"], None);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    // The tracked file holds no derived fields (GitHub #1777); the whole
    // index is the tracked file merged with target/kovan/derived.
    let tracked = read(&root, "crates/kern/src/kovan.toml");
    assert!(!tracked.contains("callees =") && !tracked.contains("lines ="), "{tracked}");
    assert!(root.join("target/kovan/derived/crates/kern/src/kovan.derived.toml").is_file());
    let load = |rel: &str| kovan_common::code_index::derived::load(&root, &read(&root, rel)).unwrap();
    let src = load("crates/kern/src/kovan.toml");
    let tests = load("crates/kern/tests/kovan.toml");
    assert!(src.crate_root && src.commit.is_none());
    assert_eq!(src.modules["util.rs"].path, "crate::util");
    assert_eq!(tests.modules["it.rs"].path, "test:it");
    let leaf = function(&src, "lib.rs", "leaf");
    let twice = function(&src, "lib.rs", "twice");
    let helper = function(&src, "util.rs", "helper");
    assert!(twice.callees.contains(&leaf.id) && twice.callees.contains(&helper.id));
    assert!(leaf.reached_by.contains(&"crates/kern/tests/it.rs::it_leaf".to_string()));
    let links = LinkIndex::parse(&read(&root, "crates/kern/kovan_links.json")).unwrap();
    // `leaf(x)` in `twice`, line 9 (0-based 8), column 4.
    let def = links.definition_at("src/lib.rs", 8, 5).expect("a link at leaf(x)");
    assert_eq!((def.path.as_str(), def.line), ("crates/kern/src/lib.rs", 3));
    assert!(links.is_current("src/lib.rs", LIB));
    let scip = root.join("target/kovan-scip/index.scip");
    let scip_s = scip.to_str().unwrap().to_string();

    // 3. Deterministic; drafts printed, nothing written.
    let out = kovan(
        &["index", "--workspace", &root_s, "--scip", &scip_s, "--check", "--draft-upstream"],
        None,
    );
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let drafts = String::from_utf8_lossy(&out.stdout);
    assert!(drafts.contains("# Upstream: crates/kern/src"), "{drafts}");
    assert!(drafts.contains("https://github.com/njoy/NJOY2016") && drafts.contains("abbreviated"), "{drafts}");
    assert!(!root.join("crates/kern/src/review.md").exists());

    // 3b. A counted `kovan-cli test` run lands in the kovan.toml files, and
    // a regeneration carries it over.
    let out = kovan(&["test", "--root", &root_s], None);
    assert!(out.status.success(), "{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let src_run = FolderIndex::parse(&read(&root, "crates/kern/src/kovan.toml")).unwrap().test_run.unwrap();
    assert!(src_run.passed.contains(&"crates/kern/src/lib.rs::t_twice".to_string()), "{src_run:?}");
    let tests_run = FolderIndex::parse(&read(&root, "crates/kern/tests/kovan.toml")).unwrap().test_run.unwrap();
    assert_eq!(tests_run.passed, vec!["crates/kern/tests/it.rs::it_leaf".to_string()]);
    let out = kovan(&["index", "--workspace", &root_s, "--scip", &scip_s, "--check"], None);
    assert!(out.status.success(), "the [test_run] is carried over: {}", String::from_utf8_lossy(&out.stderr));
    let first: Vec<String> = ["crates/kern/src/kovan.toml", "crates/kern/tests/kovan.toml", "crates/kern/kovan_links.json"]
        .iter()
        .map(|p| read(&root, p))
        .collect();
    // Committed, as the maintainer decided (#766): step 4 recovers a
    // conflicted file's [test_run] from HEAD.
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "index"]);

    // 4. Self-healing.
    write(&root, "crates/kern/src/kovan.toml", &format!("{}\n# hand note\n", first[0]));
    write(&root, "crates/kern/tests/kovan.toml", &format!("<<<<<<< HEAD\n{}=======\n>>>>>>> x\n", first[1]));
    let orphan = "schema_version = 1\nkind = \"code_folder\"\ncrate = \"kern\"\ndir = \"crates/kern/src/gone\"\n";
    write(&root, "crates/kern/src/gone/kovan.toml", orphan);
    let fixture = orphan.replace("crates/kern/src/gone", "crates/elsewhere/src");
    write(&root, "crates/kern/fixtures/kovan.toml", &fixture);
    let review = "# a note\n";
    write(&root, "crates/kern/src/review.md", review);
    let out = kovan(&["index", "--workspace", &root_s, "--scip", &scip_s, "--check"], None);
    assert!(!out.status.success());
    assert!(root.join("crates/kern/src/gone/kovan.toml").exists());
    let out = kovan(&["index", "--workspace", &root_s, "--scip", &scip_s], None);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(read(&root, "crates/kern/src/kovan.toml"), first[0]);
    assert_eq!(read(&root, "crates/kern/tests/kovan.toml"), first[1]);
    assert!(!root.join("crates/kern/src/gone/kovan.toml").exists());
    assert_eq!(read(&root, "crates/kern/fixtures/kovan.toml"), fixture);
    assert_eq!(read(&root, "crates/kern/src/review.md"), review);

    // 5. Refresh without rust-analyzer.
    write(&root, "crates/kern/src/lib.rs", &LIB.replace("leaf(x) + util", "leaf(x) - util"));
    let out = kovan(&["index", "--workspace", &root_s, "--refresh"], Some(&bare));
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let refreshed = kovan_common::code_index::derived::load(&root, &read(&root, "crates/kern/src/kovan.toml")).unwrap();
    let t2 = function(&refreshed, "lib.rs", "twice");
    assert!(t2.index_out_of_date && t2.id == twice.id && t2.callees == twice.callees);
    assert_ne!(t2.hash, twice.hash);
    assert_eq!(function(&refreshed, "lib.rs", "leaf"), leaf);
    let before = read(&root, "crates/kern/src/kovan.toml");
    let out = kovan(&["index", "--workspace", &root_s, "--semantic"], Some(&bare));
    assert!(!out.status.success());
    assert_eq!(read(&root, "crates/kern/src/kovan.toml"), before);
}
