//! Project layout rules for a new KOVAN codegen crate (gh:#2170, stage 2).
//!
//! Pure planning: nothing here touches a filesystem. An adapter asks these
//! functions which files a concept should have, then writes them.

/// The permanent top-level categories of a generated crate. None can be
/// removed from the graphical tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Root {
    Library,
    Tests,
    Examples,
    Binaries,
    Prelude,
}

/// Every permanent root, in display order.
pub const PERMANENT_ROOTS: [Root; 5] = [
    Root::Library,
    Root::Tests,
    Root::Examples,
    Root::Binaries,
    Root::Prelude,
];

/// Whether a root may be removed. Always `false`: the roots are permanent.
pub fn root_is_removable(root: Root) -> bool {
    match root {
        Root::Library | Root::Tests | Root::Examples | Root::Binaries | Root::Prelude => false,
    }
}

/// What a concept currently holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConceptState {
    pub has_children: bool,
    pub has_functions: bool,
}

/// The file shape a concept should take on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConceptFiles {
    /// `concept_name.rs`
    SingleFile,
    /// `concept_name/mod.rs`, plus `unit_test.rs` when it holds functions.
    Folder { with_unit_test: bool },
}

/// The shape a concept should have: a folder once it has children or
/// functions, otherwise a single file.
pub fn concept_files(state: ConceptState) -> ConceptFiles {
    if state.has_children || state.has_functions {
        ConceptFiles::Folder {
            with_unit_test: state.has_functions,
        }
    } else {
        ConceptFiles::SingleFile
    }
}

/// Whether a folder may be demoted back to a single file. It may only when
/// it is empty of children and functions, and `mod.rs` holds nothing else
/// the researcher wrote, since demotion would otherwise lose that content.
pub fn demotion_allowed(state: ConceptState, mod_rs_has_other_content: bool) -> bool {
    !state.has_children && !state.has_functions && !mod_rs_has_other_content
}

/// The unit-test scaffold for a new function: a `todo!()` test that is
/// not `#[ignore]`, so it fails until written and never counts as verified.
pub fn function_test_scaffold(fn_name: &str) -> String {
    let mut out = String::new();
    out.push_str("#[test]\nfn test_");
    out.push_str(fn_name);
    out.push_str("() {\n    todo!()\n}\n");
    out
}

/// The `[features]` block every generated crate starts with: `no_std` by
/// default, `std` opt-in.
pub fn std_feature_block() -> &'static str {
    "[features]\ndefault = []\nstd = []\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permanent_roots_are_always_present() {
        assert_eq!(PERMANENT_ROOTS.len(), 5);
        for root in PERMANENT_ROOTS {
            assert!(!root_is_removable(root));
        }
    }

    #[test]
    fn new_empty_concept_is_a_single_file() {
        let state = ConceptState {
            has_children: false,
            has_functions: false,
        };
        assert_eq!(concept_files(state), ConceptFiles::SingleFile);
    }

    #[test]
    fn concept_with_children_or_functions_is_a_folder() {
        let with_child = ConceptState {
            has_children: true,
            has_functions: false,
        };
        assert_eq!(
            concept_files(with_child),
            ConceptFiles::Folder {
                with_unit_test: false
            }
        );
        let with_fn = ConceptState {
            has_children: false,
            has_functions: true,
        };
        assert_eq!(
            concept_files(with_fn),
            ConceptFiles::Folder {
                with_unit_test: true
            }
        );
    }

    #[test]
    fn concept_demotes_when_empty_again() {
        let empty = ConceptState {
            has_children: false,
            has_functions: false,
        };
        assert!(demotion_allowed(empty, false));
        // Demotion would lose researcher content in mod.rs, so it is refused.
        assert!(!demotion_allowed(empty, true));
        let with_fn = ConceptState {
            has_children: false,
            has_functions: true,
        };
        assert!(!demotion_allowed(with_fn, false));
    }

    #[test]
    fn new_function_gets_an_unignored_todo_test() {
        let scaffold = function_test_scaffold("calculate_power");
        assert!(scaffold.contains("fn test_calculate_power()"));
        assert!(scaffold.contains("todo!()"));
        assert!(!scaffold.contains("#[ignore]"));
    }

    #[test]
    fn std_feature_is_opt_in() {
        let block = std_feature_block();
        assert!(block.contains("default = []"));
        assert!(block.contains("std = []"));
    }
}
