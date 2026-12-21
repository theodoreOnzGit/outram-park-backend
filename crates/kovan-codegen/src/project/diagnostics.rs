//! Verification states and test-watch modes (gh:#2175, stage 7).
//!
//! These are software-testing states. They say whether the code compiles
//! and whether its tests pass. They are not scientific verification or
//! validation, and the UI must say so.

/// The result of `cargo check`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckResult {
    Pass,
    Fail,
}

/// The result of the tests that reach a function.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TestResult {
    NotRun,
    Pass,
    Fail,
    /// Only `todo!()` scaffolds exist; they fail and count as nothing.
    TodoOnly,
}

/// The four GUI states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerificationState {
    Incomplete,
    CompileError,
    TestFailure,
    VerifiedByTest,
}

/// Derive the state for a function. A compile error outranks everything;
/// a `todo!()` test never gives Verified.
pub fn state(check: CheckResult, test: TestResult) -> VerificationState {
    match check {
        CheckResult::Fail => VerificationState::CompileError,
        CheckResult::Pass => match test {
            TestResult::Fail => VerificationState::TestFailure,
            TestResult::Pass => VerificationState::VerifiedByTest,
            TestResult::NotRun | TestResult::TodoOnly => VerificationState::Incomplete,
        },
    }
}

/// What file watching re-runs after a save. Exactly one mode at a time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TestWatchMode {
    Off,
    /// One test, by its full identity (module path and name).
    Function(String),
    /// Every test under a module path.
    Module(String),
    Crate,
}

impl Default for TestWatchMode {
    fn default() -> Self {
        TestWatchMode::Off
    }
}

/// Whether a save to the item `changed` should re-run tests under `mode`.
/// A function watch matches the exact identity, not a substring.
pub fn runs_after_save(mode: &TestWatchMode, changed: &str) -> bool {
    match mode {
        TestWatchMode::Off => false,
        TestWatchMode::Function(id) => id == changed,
        TestWatchMode::Module(module) => changed == module || changed.starts_with(&format!("{module}::")),
        TestWatchMode::Crate => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_is_compile_error_when_check_fails() {
        assert_eq!(
            state(CheckResult::Fail, TestResult::Pass),
            VerificationState::CompileError
        );
    }

    #[test]
    fn state_is_test_failure_when_tests_fail() {
        assert_eq!(
            state(CheckResult::Pass, TestResult::Fail),
            VerificationState::TestFailure
        );
    }

    #[test]
    fn todo_test_never_counts_as_verified() {
        assert_eq!(
            state(CheckResult::Pass, TestResult::TodoOnly),
            VerificationState::Incomplete
        );
    }

    #[test]
    fn verified_only_when_check_and_tests_pass() {
        assert_eq!(
            state(CheckResult::Pass, TestResult::Pass),
            VerificationState::VerifiedByTest
        );
        assert_eq!(
            state(CheckResult::Pass, TestResult::NotRun),
            VerificationState::Incomplete
        );
    }

    #[test]
    fn watch_mode_defaults_to_off_and_runs_one_scope() {
        assert_eq!(TestWatchMode::default(), TestWatchMode::Off);
        assert!(!runs_after_save(&TestWatchMode::Off, "a::f"));
        let one = TestWatchMode::Function("a::test_f".to_string());
        assert!(runs_after_save(&one, "a::test_f"));
        // Exact identity, not a substring: `test_fx` is a different test.
        assert!(!runs_after_save(&one, "a::test_fx"));
        assert!(runs_after_save(&TestWatchMode::Crate, "anything"));
    }

    #[test]
    fn module_watch_covers_the_module_and_its_children_only() {
        let module = TestWatchMode::Module("a::b".to_string());
        assert!(runs_after_save(&module, "a::b"));
        assert!(runs_after_save(&module, "a::b::test_f"));
        assert!(!runs_after_save(&module, "a::bc::test_f"));
    }
}
