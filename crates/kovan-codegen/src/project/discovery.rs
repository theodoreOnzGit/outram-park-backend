//! Parsed symbol discovery for the indices (gh:#2181).
//!
//! Replaces the textual [`super::adapter::scan_symbols`] as the source of the
//! implementation-map items. Items come from the parser KOVAN's Code Review
//! already uses (`kovan_common::review::rust_items::parse_file`, `syn`), so
//! the two views of a crate list the same functions. Re-exports are read from
//! the file's `pub use` items with `syn`.
//!
//! What this resolves: methods of inherent impls (by owner type), items in
//! inline modules (by full module path), type aliases, multi-line and
//! attributed declarations, and named or renamed `pub use` re-exports.
//! What it does not: macro-generated items, glob re-exports (`pub use a::*`)
//! are reported as globs and not expanded, and a re-export's target is the
//! path as written, not checked against the compiler. Trait impls and trait
//! declarations are not index items. The textual scanner stays as the test
//! oracle.

use kovan_common::review::index::ItemShape;
use kovan_common::review::rust_items::{parse_file, Container, FnEntry};

use super::indices::{Symbol, SymbolKind};

/// One `pub use` re-export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReExport {
    /// Module the `pub use` is written in.
    pub module: String,
    /// The name it is visible under (`as` name if renamed); `*` for a glob.
    pub name: String,
    /// The path as written, e.g. `crate::kinetics::decay` or `crate::kinetics`
    /// for a glob.
    pub target: String,
}

/// Everything discovered in one file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Discovered {
    pub symbols: Vec<Symbol>,
    pub reexports: Vec<ReExport>,
}

fn module_of(module: &str, inline_parents: &[String]) -> String {
    let mut path = module.to_string();
    for parent in inline_parents {
        path.push_str("::");
        path.push_str(parent);
    }
    path
}

fn symbol_of(module: &str, entry: &FnEntry) -> Option<Symbol> {
    if entry.is_test {
        return None;
    }
    let kind = match (&entry.shape, &entry.container) {
        (None, Container::Free) => SymbolKind::FreeFunction,
        (None, Container::Impl { self_ty, trait_name: None }) => SymbolKind::Method { owner: self_ty.clone() },
        (None, _) => return None,
        (Some(ItemShape::Struct), _) => SymbolKind::Struct,
        (Some(ItemShape::Enum), _) => SymbolKind::Enum,
        (Some(ItemShape::Alias), _) => SymbolKind::Alias,
        (Some(_), _) => return None,
    };
    Some(Symbol {
        name: entry.name.clone(),
        module: module_of(module, &entry.inline_parents),
        kind,
    })
}

fn path_string(prefix: &[String], last: &str) -> String {
    let mut parts: Vec<&str> = prefix.iter().map(String::as_str).collect();
    parts.push(last);
    parts.join("::")
}

fn walk_use(tree: &syn::UseTree, prefix: &mut Vec<String>, module: &str, out: &mut Vec<ReExport>) {
    match tree {
        syn::UseTree::Path(p) => {
            prefix.push(p.ident.to_string());
            walk_use(&p.tree, prefix, module, out);
            prefix.pop();
        }
        syn::UseTree::Name(n) => {
            let name = n.ident.to_string();
            if name == "self" {
                match prefix.last() {
                    Some(last) => out.push(ReExport { module: module.to_string(), name: last.clone(), target: prefix.join("::") }),
                    None => {}
                }
            } else {
                out.push(ReExport { module: module.to_string(), target: path_string(prefix, &name), name });
            }
        }
        syn::UseTree::Rename(r) => out.push(ReExport {
            module: module.to_string(),
            name: r.rename.to_string(),
            target: path_string(prefix, &r.ident.to_string()),
        }),
        syn::UseTree::Glob(_) => out.push(ReExport { module: module.to_string(), name: "*".to_string(), target: prefix.join("::") }),
        syn::UseTree::Group(g) => {
            for item in &g.items {
                walk_use(item, prefix, module, out);
            }
        }
    }
}

fn collect_reexports(items: &[syn::Item], module: &str, out: &mut Vec<ReExport>) {
    for item in items {
        match item {
            syn::Item::Use(u) => {
                if matches!(u.vis, syn::Visibility::Public(_)) {
                    walk_use(&u.tree, &mut Vec::new(), module, out);
                }
            }
            syn::Item::Mod(m) => {
                let is_test = m.attrs.iter().any(|a| a.path().is_ident("cfg") && a.to_token_stream_string().contains("test"));
                if is_test {
                    continue;
                }
                match &m.content {
                    Some((_, inner)) => collect_reexports(inner, &format!("{module}::{}", m.ident), out),
                    None => {}
                }
            }
            _ => {}
        }
    }
}

/// `to_token_stream().to_string()` for an attribute, without importing quote.
trait AttrText {
    fn to_token_stream_string(&self) -> String;
}

impl AttrText for syn::Attribute {
    fn to_token_stream_string(&self) -> String {
        match &self.meta {
            syn::Meta::List(list) => list.tokens.to_string(),
            _ => String::new(),
        }
    }
}

/// Discover the index items and re-exports of one file defining `module`.
/// A file that does not parse is an error; nothing is guessed from it.
pub fn discover_symbols(module: &str, text: &str) -> Result<Discovered, String> {
    let parsed = match parse_file(text) {
        Ok(p) => p,
        Err(e) => return Err(e),
    };
    let mut symbols: Vec<Symbol> = parsed
        .fns
        .iter()
        .chain(parsed.items.iter())
        .filter_map(|entry| symbol_of(module, entry))
        .collect();
    symbols.sort_by(|a, b| (&a.module, &a.name).cmp(&(&b.module, &b.name)));
    let file = match syn::parse_file(text) {
        Ok(f) => f,
        Err(e) => return Err(e.to_string()),
    };
    let mut reexports = Vec::new();
    collect_reexports(&file.items, module, &mut reexports);
    Ok(Discovered { symbols, reexports })
}

#[cfg(test)]
mod tests {
    use super::super::adapter::scan_symbols;
    use super::*;

    fn discover(text: &str) -> Discovered {
        match discover_symbols("crate::m", text) {
            Ok(d) => d,
            Err(e) => panic!("discovery failed: {e}"),
        }
    }

    fn has(d: &Discovered, module: &str, name: &str, kind: SymbolKind) -> bool {
        d.symbols.iter().any(|s| s.module == module && s.name == name && s.kind == kind)
    }

    #[test]
    fn methods_aliases_and_inline_modules_are_resolved() {
        let text = "pub struct Mesh;\nimpl Mesh {\n    pub fn cells(&self) -> usize { 0 }\n}\nimpl Clone for Mesh { fn clone(&self) -> Self { Mesh } }\npub type Grid = Mesh;\n#[inline]\npub(crate) fn\n    split_line() {}\nmod inner { pub enum Kind { A } }\n#[cfg(test)]\nmod tests { fn helper() {} }\n";
        let d = discover(text);
        assert!(has(&d, "crate::m", "cells", SymbolKind::Method { owner: "Mesh".to_string() }));
        assert!(has(&d, "crate::m", "Grid", SymbolKind::Alias));
        assert!(has(&d, "crate::m", "split_line", SymbolKind::FreeFunction), "multi-line declaration");
        assert!(has(&d, "crate::m::inner", "Kind", SymbolKind::Enum));
        assert!(!d.symbols.iter().any(|s| s.name == "clone"), "trait impl methods are not index items");
        assert!(!d.symbols.iter().any(|s| s.name == "helper"), "test items are not index items");
    }

    #[test]
    fn reexports_are_read_named_renamed_grouped_and_glob() {
        let text = "pub use crate::kinetics::decay;\npub use crate::mesh::{Mesh as Grid, cells, self};\npub use crate::all::*;\nuse crate::private::hidden;\n";
        let d = discover(text);
        let got: Vec<(String, String)> = d.reexports.iter().map(|r| (r.name.clone(), r.target.clone())).collect();
        assert_eq!(
            got,
            vec![
                ("decay".to_string(), "crate::kinetics::decay".to_string()),
                ("Grid".to_string(), "crate::mesh::Mesh".to_string()),
                ("cells".to_string(), "crate::mesh::cells".to_string()),
                ("mesh".to_string(), "crate::mesh".to_string()),
                ("*".to_string(), "crate::all".to_string()),
            ]
        );
    }

    #[test]
    fn a_file_that_does_not_parse_is_refused() {
        assert!(discover_symbols("crate::m", "pub fn broken( {").is_err());
    }

    /// Oracle: every item the textual scanner finds is found by discovery,
    /// over this crate's own `src/project/` files.
    #[test]
    fn discovery_covers_the_textual_oracle_on_real_files() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/project");
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) => panic!("cannot read {dir:?}: {e}"),
        };
        let mut files = 0;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                continue;
            }
            let text = match std::fs::read_to_string(&path) {
                Ok(t) => t,
                Err(e) => panic!("cannot read {path:?}: {e}"),
            };
            let d = match discover_symbols("crate::m", &text) {
                Ok(d) => d,
                Err(e) => panic!("{path:?} did not parse: {e}"),
            };
            for s in scan_symbols("crate::m", &text) {
                assert!(d.symbols.contains(&s), "{path:?}: textual {s:?} missing from discovery");
            }
            files += 1;
        }
        assert!(files >= 10, "expected the project files, found {files}");
    }
}
