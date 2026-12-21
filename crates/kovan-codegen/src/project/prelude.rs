//! Public prelude rules for a generated crate (gh:#2180).
//!
//! The prelude is the public API root. Items placed in it are re-exported
//! with `pub use` and never have their bodies copied. Everything else stays
//! `pub(crate)`. Pure: an adapter writes the files this plans.

use std::fmt::Write as _;

/// What the prelude is on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreludeFiles {
    /// `prelude.rs`
    SingleFile,
    /// `prelude/mod.rs`, once the prelude has children.
    Folder,
}

/// The prelude takes the folder form only when it has children.
pub fn prelude_files(has_children: bool) -> PreludeFiles {
    if has_children {
        PreludeFiles::Folder
    } else {
        PreludeFiles::SingleFile
    }
}

/// What an entry in the prelude refers to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryKind {
    FreeItem,
    /// An inherent method. Methods cannot be re-exported on their own.
    Method { owner: String },
}

/// One item placed in the prelude view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreludeEntry {
    pub name: String,
    /// Path of the defining module, e.g. `crate::kinetics`.
    pub owner_path: String,
    pub kind: EntryKind,
}

/// Why the prelude could not be rendered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreludeError {
    /// Two entries share a name, so one re-export would shadow the other.
    Collision { name: String },
    /// A method was placed in the prelude without its owner type.
    MethodNotReexportable { name: String, owner: String },
}

/// Visibility of an item: `pub` when the prelude exposes it, otherwise
/// `pub(crate)`.
pub fn visibility(in_prelude: bool) -> &'static str {
    if in_prelude {
        "pub"
    } else {
        "pub(crate)"
    }
}

/// Render the prelude body: one `pub use` per entry, sorted by name, with no
/// function bodies copied.
pub fn render_prelude(entries: &[PreludeEntry]) -> Result<String, PreludeError> {
    for entry in entries {
        if let EntryKind::Method { owner } = &entry.kind {
            return Err(PreludeError::MethodNotReexportable {
                name: entry.name.clone(),
                owner: owner.clone(),
            });
        }
    }

    let mut sorted: Vec<&PreludeEntry> = entries.iter().collect();
    sorted.sort_by(|a, b| (&a.name, &a.owner_path).cmp(&(&b.name, &b.owner_path)));

    for pair in sorted.windows(2) {
        if pair[0].name == pair[1].name {
            return Err(PreludeError::Collision {
                name: pair[0].name.clone(),
            });
        }
    }

    let mut out = String::from("// Generated: public prelude. Re-exports only.\n");
    for entry in sorted {
        let _ = writeln!(out, "pub use {}::{};", entry.owner_path, entry.name);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str, owner: &str) -> PreludeEntry {
        PreludeEntry {
            name: name.to_string(),
            owner_path: owner.to_string(),
            kind: EntryKind::FreeItem,
        }
    }

    #[test]
    fn prelude_is_always_a_root() {
        assert_eq!(prelude_files(false), PreludeFiles::SingleFile);
    }

    #[test]
    fn prelude_promotes_to_a_folder_when_it_has_children() {
        assert_eq!(prelude_files(true), PreludeFiles::Folder);
    }

    #[test]
    fn prelude_reexport_does_not_copy_the_body() {
        let out = render_prelude(&[item("step", "crate::kinetics")]);
        let text = match out {
            Ok(text) => text,
            Err(e) => panic!("render failed: {e:?}"),
        };
        assert!(text.contains("pub use crate::kinetics::step;"));
        assert!(!text.contains("fn "));
        assert!(!text.contains('{'));
    }

    #[test]
    fn prelude_items_are_public_others_are_crate_only() {
        assert_eq!(visibility(true), "pub");
        assert_eq!(visibility(false), "pub(crate)");
    }

    #[test]
    fn methods_are_not_reexported_on_their_own() {
        let method = PreludeEntry {
            name: "step".to_string(),
            owner_path: "crate::kinetics".to_string(),
            kind: EntryKind::Method {
                owner: "Solver".to_string(),
            },
        };
        assert_eq!(
            render_prelude(&[method]),
            Err(PreludeError::MethodNotReexportable {
                name: "step".to_string(),
                owner: "Solver".to_string()
            })
        );
    }

    #[test]
    fn prelude_render_is_deterministic_and_collision_safe() {
        let a = vec![item("beta", "crate::b"), item("alpha", "crate::a")];
        let b = vec![item("alpha", "crate::a"), item("beta", "crate::b")];
        assert_eq!(render_prelude(&a), render_prelude(&b));

        let clash = vec![item("step", "crate::a"), item("step", "crate::b")];
        assert_eq!(
            render_prelude(&clash),
            Err(PreludeError::Collision {
                name: "step".to_string()
            })
        );
    }
}
