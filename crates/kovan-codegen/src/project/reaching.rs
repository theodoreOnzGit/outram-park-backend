//! Which library tests reach each free function (gh:#2186).
//!
//! Read from the source: a test reaches a function when it calls it, or calls
//! a crate function that does. A call counts only when its path picks out one
//! function; an ambiguous or unresolved call counts for nothing, so a function
//! is never shown as tested on a guess. Method calls, trait dispatch, calls
//! through function values and calls written by macros are not followed: the
//! result is a lower bound.
//!
//! A `todo!()` test is a scaffold: it never counts. `test_<name>` with only a
//! `todo!()` marks `name` as having nothing but its scaffold.

use std::collections::BTreeSet;

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use quote::ToTokens;

use super::test_run::FunctionTests;

/// One function read from a file, tests included.
struct Read {
    file: String,
    module: String,
    name: String,
    test: bool,
    todo: bool,
    calls: Vec<Vec<String>>,
}

fn is_todo(body: &syn::Block) -> bool {
    match body.stmts.as_slice() {
        [syn::Stmt::Macro(m)] => m.mac.path.is_ident("todo"),
        [syn::Stmt::Expr(syn::Expr::Macro(m), _)] => m.mac.path.is_ident("todo"),
        _ => false,
    }
}

/// The paths written before a parenthesis group, method calls excluded.
fn calls(stream: TokenStream, out: &mut Vec<Vec<String>>) {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    let punct = |i: usize, c: char| matches!(tokens.get(i), Some(TokenTree::Punct(p)) if p.as_char() == c);
    for (i, tt) in tokens.iter().enumerate() {
        let group = match tt {
            TokenTree::Group(g) => g,
            _ => continue,
        };
        calls(group.stream(), out);
        if group.delimiter() != Delimiter::Parenthesis || i == 0 {
            continue;
        }
        let mut path = Vec::new();
        let mut at = i - 1;
        loop {
            match &tokens[at] {
                TokenTree::Ident(id) => path.push(id.to_string()),
                _ => break,
            }
            if at >= 3 && punct(at - 1, ':') && punct(at - 2, ':') {
                at -= 3;
            } else {
                break;
            }
        }
        // `x.name(..)` is a method call and `fn name(..)` a declaration.
        let method = at >= 1 && punct(at - 1, '.');
        let declared = at >= 1 && matches!(&tokens[at - 1], TokenTree::Ident(k) if k == "fn");
        if !path.is_empty() && !method && !declared {
            path.reverse();
            out.push(path);
        }
    }
}

fn read_items(items: &[syn::Item], file: &str, module: &str, out: &mut Vec<Read>) {
    for item in items {
        match item {
            syn::Item::Fn(f) => {
                let mut found = Vec::new();
                calls(f.block.to_token_stream(), &mut found);
                out.push(Read {
                    file: file.to_string(),
                    module: module.to_string(),
                    name: f.sig.ident.to_string(),
                    test: f.attrs.iter().any(|a| a.path().is_ident("test")),
                    todo: is_todo(&f.block),
                    calls: found,
                });
            }
            syn::Item::Mod(m) => {
                if let Some((_, inner)) = &m.content {
                    read_items(inner, file, &format!("{module}::{}", m.ident), out);
                }
            }
            _ => {}
        }
    }
}

/// The path of the module above `module`.
fn parent(module: &str) -> &str {
    module.rsplit_once("::").map_or("crate", |(p, _)| p)
}

/// The one function `path` names when written in `from`.
fn resolve(all: &[Read], from: &str, path: &[String]) -> Option<usize> {
    let (name, qualifiers) = path.split_last()?;
    let named: Vec<usize> = (0..all.len()).filter(|i| !all[*i].test && all[*i].name == *name).collect();
    let only = |found: Vec<usize>| match found.as_slice() {
        [one] => Some(*one),
        _ => None,
    };
    if qualifiers.is_empty() {
        // The nearest enclosing module that defines it, else the only one.
        let mut at = from;
        loop {
            if let Some(i) = only(named.iter().copied().filter(|i| all[*i].module == at).collect()) {
                return Some(i);
            }
            if at == "crate" {
                return only(named);
            }
            at = parent(at);
        }
    }
    let mut base = String::new();
    let mut rest = qualifiers;
    match rest.first().map(String::as_str) {
        Some("crate") => {
            base = "crate".to_string();
            rest = &rest[1..];
        }
        Some("self") => {
            base = from.to_string();
            rest = &rest[1..];
        }
        Some("super") => {
            base = from.to_string();
            while rest.first().is_some_and(|s| s == "super") {
                base = parent(&base).to_string();
                rest = &rest[1..];
            }
        }
        _ => {}
    }
    let tail = rest.join("::");
    let fits = |module: &str| match (base.is_empty(), tail.is_empty()) {
        (true, _) => module == format!("crate::{tail}") || module.ends_with(&format!("::{tail}")),
        (false, true) => module == base,
        (false, false) => module == format!("{base}::{tail}"),
    };
    only(named.into_iter().filter(|i| fits(&all[*i].module)).collect())
}

/// The libtest name of a test.
fn test_name(f: &Read) -> String {
    match f.module.strip_prefix("crate::") {
        Some(m) => format!("{m}::{}", f.name),
        None => f.name.clone(),
    }
}

/// Every non-test free function of the library with the tests that reach it.
/// `files` are `(path, module, text)`; a file that does not parse is skipped.
pub fn function_tests(files: &[(&str, &str, &str)]) -> Vec<FunctionTests> {
    let mut all = Vec::new();
    for (file, module, text) in files {
        if let Ok(parsed) = syn::parse_file(text) {
            read_items(&parsed.items, file, module, &mut all);
        }
    }
    let edges: Vec<Vec<usize>> = all.iter().map(|f| f.calls.iter().filter_map(|p| resolve(&all, &f.module, p)).collect()).collect();
    let mut tests: Vec<Vec<String>> = vec![Vec::new(); all.len()];
    let mut scaffolded: BTreeSet<usize> = BTreeSet::new();
    for (i, f) in all.iter().enumerate().filter(|(_, f)| f.test) {
        if f.todo {
            if let Some(name) = f.name.strip_prefix("test_") {
                if let Some(target) = resolve(&all, &f.module, &[name.to_string()]) {
                    scaffolded.insert(target);
                }
            }
            continue;
        }
        let mut seen = BTreeSet::new();
        let mut next = edges[i].clone();
        while let Some(at) = next.pop() {
            if seen.insert(at) {
                tests[at].push(test_name(f));
                next.extend(edges[at].iter().copied());
            }
        }
    }
    all.iter()
        .enumerate()
        .filter(|(_, f)| !f.test && !f.module.split("::").any(|m| m == "tests"))
        .map(|(i, f)| FunctionTests {
            id: format!("{}::{}", f.module, f.name),
            file: f.file.clone(),
            tests: tests[i].clone(),
            todo_only: tests[i].is_empty() && scaffolded.contains(&i),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reaching_tests_follow_calls_within_the_crate() {
        let lib = "pub mod a;\npub mod b;\npub fn top() -> f64 { a::inner() }\nfn twice() {}\n#[cfg(test)]\nmod tests {\n    use super::*;\n    #[test]\n    fn top_works() { assert!(top() > 0.0); x.twice(); }\n    #[test]\n    fn test_unwritten() { todo!() }\n}\nfn unwritten() {}\n";
        let a = "pub fn inner() -> f64 { 1.0 }\npub fn dup() {}\n";
        // `dup` is ambiguous from the root, so the call counts for nothing.
        let b = "pub fn dup() {}\n#[cfg(test)]\nmod tests { #[test] fn bare() { crate::nothing(); super::dup(); } }\n";
        let found = function_tests(&[("src/lib.rs", "crate", lib), ("src/a.rs", "crate::a", a), ("src/b.rs", "crate::b", b)]);
        let of = |id: &str| match found.iter().find(|f| f.id == id) {
            Some(f) => f.clone(),
            None => panic!("no {id} in {found:?}"),
        };
        assert_eq!(of("crate::top").tests, ["tests::top_works"]);
        assert_eq!(of("crate::a::inner").tests, ["tests::top_works"], "through top");
        assert!(of("crate::twice").tests.is_empty(), "a method call is not followed");
        assert!(of("crate::a::dup").tests.is_empty());
        assert_eq!(of("crate::b::dup").tests, ["b::tests::bare"]);
        assert!(of("crate::unwritten").todo_only);
        assert!(!found.iter().any(|f| f.id.contains("tests")), "tests are not listed");
    }
}
