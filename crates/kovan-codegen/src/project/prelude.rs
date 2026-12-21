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

/// Whether `text` is exactly what [`render_prelude`] generates: the header
/// comment, blank lines, and `pub use ...;` lines. Demotion is allowed only
/// for text like this, so no researcher-written code is lost.
pub fn is_generated_only(text: &str) -> bool {
    text.lines().all(|line| {
        let t = line.trim();
        t.is_empty()
            || t == "// Generated: public prelude. Re-exports only."
            || (t.starts_with("pub use ") && t.ends_with(';'))
    })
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

/// Why a visibility promotion was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PromoteError {
    /// No top-level `pub(crate)` declaration of this name was found.
    NotFound { name: String },
    /// More than one top-level declaration matches, so the edit is ambiguous.
    Ambiguous { name: String },
}

/// Promote one top-level `pub(crate) fn|struct|enum|type NAME` to `pub`,
/// changing that single line and nothing else. Indented lines (methods) are
/// not considered. Refuses when the match is missing or ambiguous.
pub fn promote_visibility(text: &str, name: &str) -> Result<String, PromoteError> {
    let kinds = ["fn", "struct", "enum", "type"];
    let is_target = |line: &str| {
        kinds.iter().any(|kind| {
            line.strip_prefix("pub(crate) ")
                .and_then(|rest| rest.strip_prefix(kind))
                .and_then(|rest| rest.strip_prefix(' '))
                .map(|rest| {
                    rest.starts_with(name)
                        && rest[name.len()..]
                            .chars()
                            .next()
                            .map(|c| !(c.is_alphanumeric() || c == '_'))
                            .unwrap_or(true)
                })
                .unwrap_or(false)
        })
    };

    let matches: Vec<usize> = text
        .lines()
        .enumerate()
        .filter(|(_, line)| is_target(line))
        .map(|(i, _)| i)
        .collect();

    match matches.as_slice() {
        [] => Err(PromoteError::NotFound {
            name: name.to_string(),
        }),
        [only] => {
            let mut out = String::with_capacity(text.len());
            for (i, line) in text.split_inclusive('\n').enumerate() {
                if i == *only {
                    out.push_str(&line.replacen("pub(crate) ", "pub ", 1));
                } else {
                    out.push_str(line);
                }
            }
            Ok(out)
        }
        _ => Err(PromoteError::Ambiguous {
            name: name.to_string(),
        }),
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
    fn generated_only_text_is_recognised() {
        let generated = "// Generated: public prelude. Re-exports only.\npub use crate::a::f;\n";
        assert!(is_generated_only(generated));
        assert!(!is_generated_only("pub use crate::a::f;\nfn helper() {}\n"));
    }

    #[test]
    fn promotion_changes_only_the_named_declaration() {
        let text = "pub(crate) fn heat_flux() {}\npub(crate) fn other() {}\n";
        match promote_visibility(text, "heat_flux") {
            Ok(out) => assert_eq!(out, "pub fn heat_flux() {}\npub(crate) fn other() {}\n"),
            Err(e) => panic!("promotion failed: {e:?}"),
        }
    }

    #[test]
    fn promotion_refuses_missing_or_ambiguous_names() {
        let text = "pub(crate) fn a() {}\npub(crate) fn ab() {}\n";
        assert_eq!(
            promote_visibility(text, "missing"),
            Err(PromoteError::NotFound {
                name: "missing".to_string()
            })
        );
        // `a` must not match `ab`, so this is a single match, not ambiguous.
        assert!(promote_visibility(text, "a").is_ok());
        let dup = "pub(crate) fn f() {}\npub(crate) fn f() {}\n";
        assert_eq!(
            promote_visibility(dup, "f"),
            Err(PromoteError::Ambiguous {
                name: "f".to_string()
            })
        );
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
