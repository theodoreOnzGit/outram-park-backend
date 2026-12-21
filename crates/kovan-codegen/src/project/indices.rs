//! Rendering of the two crate-global index modules (gh:#2171, stage 3).
//!
//! `function_index` and `type_index` are generated Rust source. This module
//! renders their text from a list of symbols that some adapter discovered
//! (LSP or MIR). It does no discovery itself, and it never writes a file.

use std::collections::BTreeMap;
use std::fmt::Write as _;

/// What kind of item a symbol is.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum SymbolKind {
    FreeFunction,
    /// An inherent method, tracked through its owner type.
    Method { owner: String },
    Struct,
    Enum,
    Alias,
}

/// One discovered item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Symbol {
    pub name: String,
    /// Module path the item is defined in, e.g. `crate::zeta::kinetics`.
    pub module: String,
    pub kind: SymbolKind,
}

/// Why an index could not be rendered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IndexError {
    /// Two items of the same index share a name, so one re-export would
    /// shadow the other.
    Collision { name: String },
}

/// Render `function_index`: a `pub(crate) use` for each free function, in
/// stable order, and a comment for each method naming its owner type.
pub fn function_index(symbols: &[Symbol]) -> Result<String, IndexError> {
    let free: Vec<&Symbol> = symbols
        .iter()
        .filter(|s| matches!(s.kind, SymbolKind::FreeFunction))
        .collect();
    check_collisions(&free)?;
    let mut sorted = free;
    sorted.sort_by(|a, b| (&a.name, &a.module).cmp(&(&b.name, &b.module)));

    let mut out = String::from("// Generated: function index. Read-only.\n");
    for s in sorted {
        let _ = writeln!(out, "pub(crate) use {}::{};", s.module, s.name);
    }

    let mut methods: Vec<(&str, &str)> = symbols
        .iter()
        .filter_map(|s| match &s.kind {
            SymbolKind::Method { owner } => Some((owner.as_str(), s.name.as_str())),
            _ => None,
        })
        .collect();
    methods.sort();
    for (owner, name) in methods {
        // Methods cannot be re-exported on their own, so only a comment
        // records them; they are reached through the owner type.
        let _ = writeln!(out, "// method {owner}::{name} (reached through {owner})");
    }
    Ok(out)
}

/// Render `type_index`: a `pub(crate) use` for each struct, enum and alias.
/// An alias keeps its own name; it is not resolved to its target.
pub fn type_index(symbols: &[Symbol]) -> Result<String, IndexError> {
    let types: Vec<&Symbol> = symbols
        .iter()
        .filter(|s| matches!(s.kind, SymbolKind::Struct | SymbolKind::Enum | SymbolKind::Alias))
        .collect();
    check_collisions(&types)?;
    let mut sorted = types;
    sorted.sort_by(|a, b| (&a.name, &a.module).cmp(&(&b.name, &b.module)));

    let mut out = String::from("// Generated: type index. Read-only.\n");
    for s in sorted {
        let _ = writeln!(out, "pub(crate) use {}::{};", s.module, s.name);
    }
    Ok(out)
}

/// Refuse two items with one name, since their re-exports would collide.
fn check_collisions(items: &[&Symbol]) -> Result<(), IndexError> {
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    for s in items {
        let count = seen.entry(s.name.as_str()).or_insert(0);
        *count += 1;
        if *count > 1 {
            return Err(IndexError::Collision {
                name: s.name.clone(),
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn free(name: &str, module: &str) -> Symbol {
        Symbol {
            name: name.to_string(),
            module: module.to_string(),
            kind: SymbolKind::FreeFunction,
        }
    }

    fn method(name: &str, owner: &str) -> Symbol {
        Symbol {
            name: name.to_string(),
            module: "crate::m".to_string(),
            kind: SymbolKind::Method {
                owner: owner.to_string(),
            },
        }
    }

    fn ty(name: &str, module: &str, kind: SymbolKind) -> Symbol {
        Symbol {
            name: name.to_string(),
            module: module.to_string(),
            kind,
        }
    }

    #[test]
    fn function_index_reexports_free_functions_sorted() {
        let symbols = vec![free("zeta", "crate::b"), free("alpha", "crate::a")];
        let out = function_index(&symbols).unwrap_or_default();
        let alpha = out.find("pub(crate) use crate::a::alpha;");
        let zeta = out.find("pub(crate) use crate::b::zeta;");
        assert!(alpha.is_some() && zeta.is_some());
        assert!(alpha < zeta);
        assert!(!out.contains('*'));
    }

    #[test]
    fn methods_are_not_standalone_reexports() {
        let symbols = vec![method("step", "Solver")];
        let out = function_index(&symbols).unwrap_or_default();
        assert!(!out.contains("pub(crate) use"));
        assert!(out.contains("// method Solver::step"));
    }

    #[test]
    fn colliding_names_are_refused() {
        let symbols = vec![free("step", "crate::a"), free("step", "crate::b")];
        assert_eq!(
            function_index(&symbols),
            Err(IndexError::Collision {
                name: "step".to_string()
            })
        );
    }

    #[test]
    fn type_index_covers_structs_enums_and_aliases() {
        let symbols = vec![
            ty("Mesh", "crate::m", SymbolKind::Struct),
            ty("Kind", "crate::m", SymbolKind::Enum),
            ty("Grid", "crate::m", SymbolKind::Alias),
        ];
        let out = type_index(&symbols).unwrap_or_default();
        assert!(out.contains("pub(crate) use crate::m::Mesh;"));
        assert!(out.contains("pub(crate) use crate::m::Kind;"));
        assert!(out.contains("pub(crate) use crate::m::Grid;"));
    }

    #[test]
    fn rendering_is_deterministic() {
        let a = vec![free("alpha", "crate::a"), free("beta", "crate::b")];
        let b = vec![free("beta", "crate::b"), free("alpha", "crate::a")];
        assert_eq!(function_index(&a), function_index(&b));
    }
}
