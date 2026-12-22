//! Running tests and compiler checks, mapped to verification states
//! (gh:#2186).
//!
//! The parsing and mapping are pure. [`run_cargo`] spawns `cargo` and
//! returns data; it blocks, so the app calls it from a worker thread,
//! never from a render callback. Every run is `--release`. These are
//! software-testing states, not scientific V&V (see [`super::diagnostics`]).

use super::std_gate::has_std_feature;
use std::path::Path;
use std::process::Command;

use super::diagnostics::{state, CheckResult, TestResult, TestWatchMode, VerificationState};

/// The `cargo` arguments a watch mode runs; `None` for [`TestWatchMode::Off`].
pub fn cargo_test_args(mode: &TestWatchMode) -> Option<Vec<String>> {
    let mut args: Vec<String> = ["test", "--release", "--lib"].iter().map(|s| s.to_string()).collect();
    match mode {
        TestWatchMode::Off => return None,
        TestWatchMode::Crate => {}
        TestWatchMode::Function(id) => {
            args.extend(["--".to_string(), strip_crate(id), "--exact".to_string()]);
        }
        TestWatchMode::Module(m) => {
            args.extend(["--".to_string(), format!("{}::", strip_crate(m))]);
        }
    }
    Some(args)
}

/// The `cargo` arguments running exactly the named library tests.
pub fn named_test_args(names: &[String]) -> Vec<String> {
    let mut args: Vec<String> = ["test", "--release", "--lib", "--"].iter().map(|s| s.to_string()).collect();
    args.extend(names.iter().map(|n| strip_crate(n)));
    args.push("--exact".to_string());
    args
}

/// What a watch mode re-runs after a save.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Watch {
    #[default]
    Off,
    /// The tests reaching one function.
    Function,
    /// Every test under the open file's module.
    Module,
    Crate,
}

/// The test arguments `watch` runs for a function of `module` reached by
/// `tests`; `None` runs nothing.
pub fn watch_args(watch: &Watch, module: &str, tests: &[String]) -> Option<Vec<String>> {
    match watch {
        Watch::Off => None,
        Watch::Function if tests.is_empty() => None,
        Watch::Function => Some(named_test_args(tests)),
        // The crate root's module holds everything.
        Watch::Module if module == "crate" => cargo_test_args(&TestWatchMode::Crate),
        Watch::Module => cargo_test_args(&TestWatchMode::Module(module.to_string())),
        Watch::Crate => cargo_test_args(&TestWatchMode::Crate),
    }
}

/// libtest names tests without the `crate::` prefix.
fn strip_crate(id: &str) -> String {
    match id.strip_prefix("crate::") {
        Some(rest) => rest.to_string(),
        None => id.to_string(),
    }
}

/// One test's outcome from libtest output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestOutcome {
    pub name: String,
    /// `None` for an ignored test.
    pub passed: Option<bool>,
}

/// Parse `test NAME ... ok|FAILED|ignored` lines.
pub fn parse_test_output(stdout: &str) -> Vec<TestOutcome> {
    let mut out = Vec::new();
    for line in stdout.lines() {
        let rest = match line.strip_prefix("test ") {
            Some(r) => r,
            None => continue,
        };
        let (name, result) = match rest.rsplit_once(" ... ") {
            Some(p) => p,
            None => continue,
        };
        let passed = match result.trim() {
            "ok" => Some(true),
            "FAILED" => Some(false),
            r if r.starts_with("ignored") => None,
            _ => continue,
        };
        out.push(TestOutcome { name: name.to_string(), passed });
    }
    out
}

/// A compiler error's location, from `--message-format=short`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompileError {
    pub file: String,
    pub line: usize,
    pub message: String,
}

/// Parse `file:line:col: error[...]: message` lines; warnings are skipped.
pub fn parse_check_output(stderr: &str) -> Vec<CompileError> {
    let mut out = Vec::new();
    for line in stderr.lines() {
        let mut parts = line.splitn(4, ':');
        let (file, l, _col, rest) = match (parts.next(), parts.next(), parts.next(), parts.next()) {
            (Some(f), Some(l), Some(c), Some(r)) => (f, l, c, r),
            _ => continue,
        };
        let line_no = match l.parse::<usize>() {
            Ok(n) => n,
            Err(_) => continue,
        };
        let rest = rest.trim_start();
        if !rest.starts_with("error") {
            continue;
        }
        let message = match rest.split_once(": ") {
            Some((_, m)) => m.to_string(),
            None => rest.to_string(),
        };
        out.push(CompileError { file: file.trim().to_string(), line: line_no, message });
    }
    out
}

/// A function and the tests that reach it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunctionTests {
    pub id: String,
    pub file: String,
    pub tests: Vec<String>,
    /// The reaching tests are only `todo!()` scaffolds.
    pub todo_only: bool,
}

/// Each function's verification state from the check and test results.
pub fn function_states(errors: &[CompileError], outcomes: &[TestOutcome], functions: &[FunctionTests]) -> Vec<(String, VerificationState)> {
    functions
        .iter()
        .map(|f| {
            let check = if errors.iter().any(|e| e.file == f.file || e.file.ends_with(&format!("/{}", f.file))) {
                CheckResult::Fail
            } else {
                CheckResult::Pass
            };
            let ran: Vec<&TestOutcome> = outcomes.iter().filter(|o| f.tests.iter().any(|t| strip_crate(t) == o.name)).collect();
            let test = if f.todo_only {
                TestResult::TodoOnly
            } else if ran.iter().any(|o| o.passed == Some(false)) {
                TestResult::Fail
            } else if ran.iter().any(|o| o.passed == Some(true)) {
                TestResult::Pass
            } else {
                TestResult::NotRun
            };
            (f.id.clone(), state(check, test))
        })
        .collect()
}

/// What a cargo run produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunReport {
    pub errors: Vec<CompileError>,
    pub outcomes: Vec<TestOutcome>,
}

/// What cargo said last, when it failed without a located error.
fn failure(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let line = text.lines().find(|l| l.starts_with("error")).or_else(|| text.lines().rev().find(|l| !l.trim().is_empty()));
    format!("cargo failed: {}", line.unwrap_or("no message"))
}

/// The `cargo check` runs for a crate, each with a label for its errors: a
/// crate with a `std` feature is checked without it and with it. Test code
/// is only checked with `std`.
pub fn check_runs(has_std: bool) -> Vec<(Vec<&'static str>, &'static str)> {
    let base = ["check", "--release", "--lib", "--message-format=short"];
    let with = |extra: &[&'static str]| base.iter().chain(extra).copied().collect::<Vec<_>>();
    if has_std {
        vec![(with(&["--no-default-features"]), "[without std] "), (with(&["--features", "std", "--tests"]), "[with std] ")]
    } else {
        vec![(with(&["--tests"]), "")]
    }
}

/// Run `cargo check` then the tests `mode` selects, in the crate at `root`.
/// Blocking: call from a worker thread.
pub fn run_cargo(root: &Path, mode: &TestWatchMode) -> Result<RunReport, String> {
    run_checked(root, cargo_test_args(mode))
}

/// [`run_cargo`] with the test arguments already chosen; `None` only checks.
pub fn run_checked(root: &Path, tests: Option<Vec<String>>) -> Result<RunReport, String> {
    let has_std = std::fs::read_to_string(root.join("Cargo.toml")).is_ok_and(|m| has_std_feature(&m));
    let mut errors: Vec<CompileError> = Vec::new();
    for (args, label) in check_runs(has_std) {
        let check = match Command::new("cargo").args(&args).current_dir(root).output() {
            Ok(o) => o,
            Err(e) => return Err(format!("cannot run cargo: {e}")),
        };
        let found = parse_check_output(&String::from_utf8_lossy(&check.stderr));
        // A failure with no located error must not read as "it compiles".
        if !check.status.success() && found.is_empty() {
            return Err(failure(&check.stderr));
        }
        for mut e in found {
            if !errors.iter().any(|seen| seen.file == e.file && seen.line == e.line && seen.message.ends_with(&e.message)) {
                e.message = format!("{label}{}", e.message);
                errors.push(e);
            }
        }
    }
    if !errors.is_empty() {
        return Ok(RunReport { errors, outcomes: Vec::new() });
    }
    let mut args = match tests {
        Some(a) => a,
        None => return Ok(RunReport { errors, outcomes: Vec::new() }),
    };
    if has_std {
        args.splice(1..1, ["--features".to_string(), "std".to_string()]);
    }
    match Command::new("cargo").args(&args).current_dir(root).output() {
        Ok(o) => {
            let outcomes = parse_test_output(&String::from_utf8_lossy(&o.stdout));
            if !o.status.success() && !outcomes.iter().any(|t| t.passed == Some(false)) {
                return Err(failure(&o.stderr));
            }
            Ok(RunReport { errors, outcomes })
        }
        Err(e) => Err(format!("cannot run cargo: {e}")),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn watch_mode_picks_what_runs_after_save() {
        use super::{watch_args, Watch};
        let tests = ["kinetics::tests::decays".to_string()];
        let run = |w: &Watch, t: &[String]| watch_args(w, "crate::kinetics", t).map(|a| a.join(" "));
        assert_eq!(run(&Watch::Off, &tests), None);
        assert_eq!(run(&Watch::Function, &tests).as_deref(), Some("test --release --lib -- kinetics::tests::decays --exact"));
        assert_eq!(run(&Watch::Function, &[]), None, "no test reaches it");
        assert_eq!(run(&Watch::Module, &tests).as_deref(), Some("test --release --lib -- kinetics::"));
        assert_eq!(watch_args(&Watch::Module, "crate", &tests).map(|a| a.join(" ")).as_deref(), Some("test --release --lib"));
        assert_eq!(run(&Watch::Crate, &tests).as_deref(), Some("test --release --lib"));
    }

    #[test]
    fn check_covers_both_configurations() {
        let runs = super::check_runs(true);
        assert!(runs[0].0.contains(&"--no-default-features") && !runs[0].0.contains(&"--tests"));
        assert!(runs[1].0.ends_with(&["--features", "std", "--tests"]));
        assert_eq!(super::check_runs(false).len(), 1);
    }

    use super::*;

    #[test]
    fn watch_modes_map_to_release_cargo_arguments() {
        assert_eq!(cargo_test_args(&TestWatchMode::Off), None);
        assert_eq!(cargo_test_args(&TestWatchMode::Crate), Some(vec!["test".into(), "--release".into(), "--lib".into()]));
        match cargo_test_args(&TestWatchMode::Function("crate::a::tests::t".to_string())) {
            Some(a) => assert_eq!(a[3..], ["--".to_string(), "a::tests::t".to_string(), "--exact".to_string()]),
            None => panic!("should run"),
        }
        match cargo_test_args(&TestWatchMode::Module("crate::a".to_string())) {
            Some(a) => assert_eq!(a.last().map(String::as_str), Some("a::")),
            None => panic!("should run"),
        }
    }

    #[test]
    fn libtest_output_parses_to_results() {
        let out = "running 3 tests\ntest a::x ... ok\ntest a::y ... FAILED\ntest a::z ... ignored, slow\n\ntest result: FAILED. 1 passed\n";
        assert_eq!(
            parse_test_output(out),
            [
                TestOutcome { name: "a::x".into(), passed: Some(true) },
                TestOutcome { name: "a::y".into(), passed: Some(false) },
                TestOutcome { name: "a::z".into(), passed: None },
            ]
        );
    }

    #[test]
    fn compiler_errors_parse_to_file_and_line() {
        let err = "src/lib.rs:4:5: warning: unused variable\nsrc/lib.rs:7:9: error[E0308]: mismatched types\nerror: could not compile\n";
        assert_eq!(parse_check_output(err), [CompileError { file: "src/lib.rs".into(), line: 7, message: "mismatched types".into() }]);
    }

    #[test]
    fn function_states_combine_check_and_reaching_tests() {
        let f = |id: &str, file: &str, tests: &[&str], todo: bool| FunctionTests { id: id.into(), file: file.into(), tests: tests.iter().map(|t| t.to_string()).collect(), todo_only: todo };
        let fns = [f("a", "src/a.rs", &["crate::a::t"], false), f("b", "src/b.rs", &["b::t"], false), f("c", "src/c.rs", &[], false), f("d", "src/d.rs", &["d::t"], true), f("e", "src/e.rs", &["e::t"], false)];
        let outcomes = [TestOutcome { name: "a::t".into(), passed: Some(true) }, TestOutcome { name: "b::t".into(), passed: Some(false) }, TestOutcome { name: "d::t".into(), passed: Some(true) }];
        let errors = [CompileError { file: "src/e.rs".into(), line: 1, message: String::new() }];
        assert_eq!(
            function_states(&errors, &outcomes, &fns),
            [
                ("a".to_string(), VerificationState::VerifiedByTest),
                ("b".to_string(), VerificationState::TestFailure),
                ("c".to_string(), VerificationState::Incomplete),
                ("d".to_string(), VerificationState::Incomplete),
                ("e".to_string(), VerificationState::CompileError),
            ]
        );
    }

    #[test]
    fn a_fixture_crate_runs_and_reports() {
        let dir = match tempfile::tempdir() {
            Ok(d) => d,
            Err(e) => panic!("{e}"),
        };
        let root = dir.path();
        let write = |p: &str, t: &str| match std::fs::create_dir_all(root.join(p).parent().unwrap_or(root)).and_then(|_| std::fs::write(root.join(p), t)) {
            Ok(()) => {}
            Err(e) => panic!("{e}"),
        };
        write("Cargo.toml", "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n");
        write("src/lib.rs", "pub fn two() -> u32 { 2 }\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn good() { assert_eq!(super::two(), 2); }\n    #[test]\n    fn bad() { assert_eq!(super::two(), 3); }\n}\n");
        let report = match run_cargo(root, &TestWatchMode::Crate) {
            Ok(r) => r,
            Err(e) => panic!("{e}"),
        };
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        let mut got = report.outcomes.clone();
        got.sort_by(|a, b| a.name.cmp(&b.name));
        assert_eq!(got, [TestOutcome { name: "tests::bad".into(), passed: Some(false) }, TestOutcome { name: "tests::good".into(), passed: Some(true) }]);
        // A compile error is reported, and no tests run.
        write("src/lib.rs", "pub fn two() -> u32 { \"x\" }\n");
        match run_cargo(root, &TestWatchMode::Crate) {
            Ok(r) => assert!(r.errors.iter().any(|e| e.file == "src/lib.rs" && e.line == 1) && r.outcomes.is_empty(), "{r:?}"),
            Err(e) => panic!("{e}"),
        }
    }

    #[test]
    fn a_cargo_failure_without_a_located_error_is_not_a_pass() {
        // No Cargo.toml anywhere above a fresh directory's own path.
        let dir = std::env::temp_dir().join(format!("kovan-no-crate-{}", std::process::id()));
        match std::fs::create_dir_all(&dir) {
            Ok(()) => {}
            Err(e) => panic!("{e}"),
        }
        match run_cargo(&dir, &TestWatchMode::Off) {
            Err(message) => assert!(message.starts_with("cargo failed"), "{message}"),
            Ok(report) => panic!("reported {report:?}"),
        }
    }
}
