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

/// One re-exported name and the item behind it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exported {
    /// The path it is visible at, e.g. `crate::api::decay`.
    pub path: String,
    /// The path of the item's own declaration, `None` when it is not one of
    /// the crate's items (another crate, or nothing by that name).
    pub item: Option<String>,
}

/// `path` as written in `module`, made to start at `crate` when it can.
fn absolute(module: &str, path: &str) -> String {
    let mut base: Vec<&str> = module.split("::").collect();
    let mut parts = path.split("::").peekable();
    match parts.peek() {
        Some(&"crate") => return path.to_string(),
        Some(&"self") => {
            parts.next();
        }
        Some(&"super") => {
            while parts.peek() == Some(&"super") {
                parts.next();
                base.pop();
            }
        }
        _ => {}
    }
    base.extend(parts);
    base.join("::")
}

/// Follow every `pub use` of the crate to the items it names, expanding a
/// glob of one of the crate's modules. Methods are not re-exportable.
pub fn resolve_reexports(files: &[Discovered]) -> Vec<Exported> {
    let items: Vec<String> = files
        .iter()
        .flat_map(|d| &d.symbols)
        .filter(|s| !matches!(s.kind, SymbolKind::Method { .. }))
        .map(|s| format!("{}::{}", s.module, s.name))
        .collect();
    let uses: Vec<&ReExport> = files.iter().flat_map(|d| &d.reexports).collect();
    // `a::b` written plainly is a child module first, else from the root.
    let under = |module: &str, target: &str| {
        let here = absolute(module, target);
        let known = |p: &str| items.iter().any(|i| i == p || i.starts_with(&format!("{p}::"))) || uses.iter().any(|u| u.module == p);
        match known(&here) || target.starts_with("crate") || target.starts_with("self") || target.starts_with("super") {
            true => here,
            false => absolute("crate", target),
        }
    };
    let mut out: Vec<Exported> = Vec::new();
    // Each pass follows one more link; a cycle adds nothing and stops it.
    loop {
        let before = out.len();
        let found = |path: &str, out: &[Exported]| {
            items.iter().find(|i| i.as_str() == path).cloned().or_else(|| out.iter().find(|e| e.path == path).and_then(|e| e.item.clone()))
        };
        for u in &uses {
            let target = under(&u.module, &u.target);
            if u.name == "*" {
                let prefix = format!("{target}::");
                let named: Vec<(String, String)> = items
                    .iter()
                    .map(|i| (i.clone(), i.clone()))
                    .chain(out.iter().filter_map(|e| e.item.clone().map(|i| (e.path.clone(), i))))
                    .filter_map(|(path, item)| path.strip_prefix(&prefix).filter(|n| !n.contains("::")).map(|n| (format!("{}::{n}", u.module), item)))
                    .collect();
                for (path, item) in named {
                    if !out.iter().any(|e| e.path == path) {
                        out.push(Exported { path, item: Some(item) });
                    }
                }
            } else {
                let path = format!("{}::{}", u.module, u.name);
                let item = found(&target, &out);
                match out.iter_mut().find(|e| e.path == path) {
                    Some(e) if e.item.is_none() => e.item = item,
                    Some(_) => {}
                    None => out.push(Exported { path, item }),
                }
            }
        }
        if out.len() == before {
            break;
        }
    }
    // A glob of something outside the crate stays as one unresolved entry.
    for u in uses.iter().filter(|u| u.name == "*") {
        let target = under(&u.module, &u.target);
        let prefix = format!("{target}::");
        if !items.iter().any(|i| i.starts_with(&prefix)) && !out.iter().any(|e| e.path.starts_with(&prefix)) {
            out.push(Exported { path: format!("{}::*", u.module), item: None });
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// The free functions the compiler built that the parser did not list, from
/// the `fn` paths of the crate's MIR: functions written by macros. Methods,
/// closures, constructors and functions nested in a listed one are left out.
///
/// rustc writes a path as short as is unambiguous, so a bare name is matched
/// against every listed function: one a macro writes under the same name as a
/// written one is not reported.
pub fn only_in_compiler(headers: &[String], files: &[Discovered]) -> Vec<String> {
    let functions: Vec<&Symbol> = files.iter().flat_map(|d| &d.symbols).filter(|s| s.kind == SymbolKind::FreeFunction).collect();
    let named = |name: &str| functions.iter().any(|s| s.name == name);
    let known = |path: &str| {
        let full = format!("crate::{path}");
        match path.contains("::") {
            true => functions.iter().any(|s| format!("{}::{}", s.module, s.name) == full),
            false => named(path),
        }
    };
    let lower = |p: &str| p.starts_with(|c: char| c.is_lowercase() || c == '_');
    let mut out: Vec<String> = headers
        .iter()
        .filter(|h| h.split("::").all(|p| !p.is_empty() && p.chars().all(|c| c.is_alphanumeric() || c == '_')))
        // `Type::method` and tuple constructors are not free functions.
        .filter(|h| h.rsplit("::").next().is_some_and(lower) && h.rsplit("::").nth(1).is_none_or(lower))
        .filter(|h| !known(h) && !h.rsplit("::").nth(1).is_some_and(named) && !h.split("::").any(|p| p == "tests"))
        .cloned()
        .collect();
    out.sort();
    out.dedup();
    out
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

    #[test]
    fn glob_and_named_reexports_resolve_to_items() {
        let files: Vec<Discovered> = [
            ("crate", "pub mod kinetics;\npub mod api;\npub use api::decay as top;\n"),
            ("crate::kinetics", "pub fn decay() {}\npub struct Cell;\nfn x() {}\n"),
            ("crate::api", "pub use crate::kinetics::*;\npub use std::fmt::*;\npub use crate::kinetics::gone;\npub use super::api::*;\n"),
        ]
        .iter()
        .filter_map(|(m, t)| discover_symbols(m, t).ok())
        .collect();
        let found = resolve_reexports(&files);
        let of = |p: &str| found.iter().find(|e| e.path == p).map(|e| e.item.clone());
        assert_eq!(of("crate::api::decay"), Some(Some("crate::kinetics::decay".to_string())), "{found:?}");
        assert_eq!(of("crate::api::Cell"), Some(Some("crate::kinetics::Cell".to_string())));
        assert_eq!(of("crate::top"), Some(Some("crate::kinetics::decay".to_string())), "through a glob");
        assert_eq!(of("crate::api::gone"), Some(None), "nothing by that name");
        assert_eq!(of("crate::api::*"), Some(None), "another crate's glob");
    }
}
