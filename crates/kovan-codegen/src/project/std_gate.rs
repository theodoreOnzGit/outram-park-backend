//! `std` as an opt-in Cargo feature (ADR 01 §6, ADR 03; gh:#2185): taking a
//! dependency so that the crate still builds without `std`, and gating the
//! code that cannot.
//!
//! Pure text rules over `Cargo.toml` and one source file. Only the bytes
//! concerned change. A crate is made `no_std` by [`make_std_opt_in`] alone,
//! which the researcher asks for: an existing crate is adopted, not
//! rewritten.

use proc_macro2::{TokenStream, TokenTree};
use quote::ToTokens;
use syn::spanned::Spanned;

use super::cargo_manifest::Dependency;
use super::manifest_edit::line_for;

/// How a new dependency relates to the crate's `std` feature.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StdUse {
    /// One plain line: nothing said about `std`.
    #[default]
    Plain,
    /// Taken without its default features; the crate's `std` turns on the
    /// dependency's `std`.
    Forward,
    /// Only built with `std`: optional, and listed as `dep:name`.
    Only,
}

const FEATURE: &str = "#[cfg(feature = \"std\")]";

/// Where the `std = [ … ]` list of `[features]` is.
struct StdList {
    /// Byte after `[`.
    open: usize,
    /// The quoted entries: span with quotes, and value.
    entries: Vec<(usize, usize, String)>,
}

fn std_list(manifest: &str) -> Option<StdList> {
    let mut at = 0;
    let mut inside = false;
    for line in manifest.split_inclusive('\n') {
        let t = line.trim_start();
        if t.starts_with('[') {
            inside = t.trim_end() == "[features]";
        } else if inside && t.strip_prefix("std").is_some_and(|r| r.trim_start().starts_with('=')) {
            let open = at + line.find('[')? + 1;
            let mut entries = Vec::new();
            let mut chars = manifest[open..].char_indices();
            while let Some((i, c)) = chars.next() {
                match c {
                    ']' => return Some(StdList { open, entries }),
                    '#' => while chars.next().is_some_and(|(_, c)| c != '\n') {},
                    '"' => {
                        let start = open + i;
                        let end = start + 1 + manifest[start + 1..].find('"')?;
                        entries.push((start, end + 1, manifest[start + 1..end].to_string()));
                        while chars.next().is_some_and(|(j, _)| open + j < end) {}
                    }
                    _ => {}
                }
            }
            return None;
        }
        at += line.len();
    }
    None
}

/// Whether the manifest declares a `std` feature.
pub fn has_std_feature(manifest: &str) -> bool {
    std_list(manifest).is_some()
}

/// `manifest` with a `std = []` feature, unchanged if it has one.
fn with_std_feature(manifest: &str) -> String {
    if has_std_feature(manifest) {
        return manifest.to_string();
    }
    let mut at = 0;
    for line in manifest.split_inclusive('\n') {
        at += line.len();
        if line.trim() == "[features]" {
            let lead = if line.ends_with('\n') { "" } else { "\n" };
            return format!("{}{lead}std = []\n{}", &manifest[..at], &manifest[at..]);
        }
    }
    let lead = if manifest.is_empty() || manifest.ends_with('\n') { "" } else { "\n" };
    format!("{manifest}{lead}\n[features]\nstd = []\n")
}

fn add_entry(manifest: &str, entry: &str) -> String {
    let manifest = with_std_feature(manifest);
    let list = match std_list(&manifest) {
        Some(l) => l,
        None => return manifest,
    };
    if list.entries.iter().any(|(_, _, v)| v == entry) {
        return manifest;
    }
    // Right after the last entry, so a trailing comment stays a comment.
    let (at, text) = match list.entries.last() {
        Some((_, end, _)) => (*end, format!(", \"{entry}\"")),
        None => (list.open, format!("\"{entry}\"")),
    };
    format!("{}{text}{}", &manifest[..at], &manifest[at..])
}

fn is_entry_of(value: &str, name: &str) -> bool {
    value == format!("dep:{name}") || value == format!("{name}/std") || value == format!("{name}?/std")
}

/// `manifest` without the `std` entries written for `name`.
pub fn strip_std_entries(manifest: &str, name: &str) -> String {
    let mut out = manifest.to_string();
    loop {
        let list = match std_list(&out) {
            Some(l) => l,
            None => return out,
        };
        let k = match list.entries.iter().position(|(_, _, v)| is_entry_of(v, name)) {
            Some(k) => k,
            None => return out,
        };
        let (start, end) = (list.entries[k].0, list.entries[k].1);
        let after = &out[end..];
        let (from, to) = if k > 0 {
            // With the comma before it.
            (out[..start].rfind(',').map_or(start, |c| if c >= list.entries[k - 1].1 { c } else { start }), end)
        } else if let Some(rest) = after.trim_start_matches([' ', '\t']).strip_prefix(',') {
            (start, out.len() - rest.trim_start_matches([' ', '\t']).len())
        } else {
            (start, end)
        };
        out.replace_range(from..to, "");
    }
}

/// Whether the workspace root declares `name` with its default features off.
pub fn workspace_defaults_off(root_manifest: &str, name: &str) -> bool {
    let mut inside = false;
    root_manifest.lines().any(|line| {
        let t = line.trim();
        if t.starts_with('[') {
            inside = t == "[workspace.dependencies]";
            return false;
        }
        inside && t.strip_prefix(name).is_some_and(|r| r.trim_start().starts_with('=')) && t.replace(' ', "").contains("default-features=false")
    })
}

/// The dependency line and the `std` entry for `dep` taken as `std_use`.
/// `workspace` says the workspace declares it, so it keeps that version.
pub fn std_lines(dep: &Dependency, workspace: bool, std_use: StdUse) -> (String, Option<String>) {
    let plain = line_for(dep, workspace);
    let extra = match std_use {
        StdUse::Plain => return (plain, None),
        // Cargo does not let a member turn a workspace's defaults off.
        StdUse::Forward if workspace => return (plain, Some(format!("{}/std", dep.name))),
        StdUse::Forward => ("default-features = false", format!("{}/std", dep.name)),
        StdUse::Only => ("optional = true", format!("dep:{}", dep.name)),
    };
    let mut parts = vec![if workspace { "workspace = true".to_string() } else { format!("version = \"{}\"", dep.version) }, extra.0.to_string()];
    if !dep.features.is_empty() {
        let mut features = dep.features.clone();
        features.sort();
        let list: Vec<String> = features.iter().map(|f| format!("\"{f}\"")).collect();
        parts.push(format!("features = [{}]", list.join(", ")));
    }
    (format!("{} = {{ {} }}", dep.name, parts.join(", ")), Some(extra.1))
}

/// `manifest` with the `std` entry for a dependency added.
pub fn with_std_entry(manifest: &str, entry: &str) -> String {
    add_entry(manifest, entry)
}

/// The dependencies that are only built with `std`.
pub fn std_only(manifest: &str) -> Vec<String> {
    std_list(manifest).map_or_else(Vec::new, |l| l.entries.iter().filter_map(|(_, _, v)| v.strip_prefix("dep:").map(str::to_string)).collect())
}

/// The dependencies whose `std` feature the crate's `std` turns on.
pub fn std_forwarded(manifest: &str) -> Vec<String> {
    std_list(manifest).map_or_else(Vec::new, |l| {
        l.entries.iter().filter_map(|(_, _, v)| v.strip_suffix("/std").map(|n| n.trim_end_matches('?').to_string())).collect()
    })
}

/// What makes code need `std`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Needs {
    /// Crates whose use needs `std`, by the name written in code.
    pub crates: Vec<String>,
    /// Functions of this crate that are already gated.
    pub gated: Vec<String>,
}

impl Needs {
    /// The rules for a crate with this manifest.
    pub fn of(manifest: &str, gated: Vec<String>) -> Self {
        let crates = std_only(manifest).into_iter().map(|c| c.replace('-', "_")).collect();
        Self { crates, gated }
    }
}

/// The names a `use` tree brings in from a crate that needs `std`.
fn imported(tree: &syn::UseTree, from_std: bool, needs: &Needs, out: &mut Vec<String>) {
    match tree {
        syn::UseTree::Path(p) => {
            let name = p.ident.to_string();
            let from_std = from_std || name == "std" || needs.crates.contains(&name);
            imported(&p.tree, from_std, needs, out);
        }
        syn::UseTree::Name(n) if from_std => out.push(n.ident.to_string()),
        syn::UseTree::Rename(r) if from_std => out.push(r.rename.to_string()),
        syn::UseTree::Group(g) => g.items.iter().for_each(|t| imported(t, from_std, needs, out)),
        _ => {}
    }
}

fn scan(stream: TokenStream, needs: &Needs, imports: &[String]) -> Option<String> {
    let tts: Vec<TokenTree> = stream.into_iter().collect();
    let punct = |i: usize| match tts.get(i) {
        Some(TokenTree::Punct(p)) => Some(p.as_char()),
        _ => None,
    };
    for (i, tt) in tts.iter().enumerate() {
        match tt {
            TokenTree::Group(g) => {
                if let Some(why) = scan(g.stream(), needs, imports) {
                    return Some(why);
                }
            }
            TokenTree::Ident(id) => {
                let name = id.to_string();
                let path = punct(i + 1) == Some(':') && punct(i + 2) == Some(':');
                // `x::name` belongs to `x`; `.name` is a method.
                let after = i >= 1 && matches!(punct(i - 1), Some(':' | '.'));
                if punct(i + 1) == Some('!') && ["println", "eprintln", "print", "eprint", "dbg"].contains(&name.as_str()) {
                    return Some(format!("{name}!"));
                }
                if path && !after && (name == "std" || needs.crates.contains(&name)) {
                    return Some(format!("{name}::"));
                }
                if !after && imports.contains(&name) {
                    return Some(name);
                }
                if needs.gated.contains(&name) && matches!(tts.get(i + 1), Some(TokenTree::Group(_))) {
                    return Some(format!("{name}()"));
                }
            }
            _ => {}
        }
    }
    None
}

/// The names `file` imports that need `std`.
pub fn std_imports(file: &syn::File, needs: &Needs) -> Vec<String> {
    let mut out = Vec::new();
    for item in &file.items {
        if let syn::Item::Use(u) = item {
            imported(&u.tree, false, needs, &mut out);
        }
    }
    out
}

/// What in `code` needs `std`, if anything.
pub fn needs_std(code: &impl ToTokens, needs: &Needs, imports: &[String]) -> Option<String> {
    scan(code.to_token_stream(), needs, imports)
}

/// Whether the item carries `#[cfg(feature = "std")]`.
pub fn is_gated(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|a| a.path().is_ident("cfg") && a.meta.to_token_stream().to_string().replace(' ', "") == "cfg(feature=\"std\")")
}

/// The functions of `text` that are gated.
pub fn gated_functions(text: &str) -> Vec<String> {
    let file = match syn::parse_file(text) {
        Ok(f) => f,
        Err(_) => return Vec::new(),
    };
    file.items.iter().filter_map(|i| match i {
        syn::Item::Fn(f) if is_gated(&f.attrs) => Some(f.sig.ident.to_string()),
        _ => None,
    })
    .collect()
}

/// `text` with `fn_name`, and the imports that need `std`, gated. `None`
/// when the function needs no `std`, is gated, or the file does not parse.
pub fn gate_function(text: &str, fn_name: &str, needs: &Needs) -> Option<String> {
    let file = syn::parse_file(text).ok()?;
    let imports = std_imports(&file, needs);
    let function = file.items.iter().find_map(|i| match i {
        syn::Item::Fn(f) if f.sig.ident == fn_name => Some(f),
        _ => None,
    })?;
    if is_gated(&function.attrs) {
        return None;
    }
    needs_std(function, needs, &imports)?;
    let mut starts = vec![function.span().byte_range().start];
    for item in &file.items {
        if let syn::Item::Use(u) = item {
            let mut names = Vec::new();
            imported(&u.tree, false, needs, &mut names);
            if !names.is_empty() && !is_gated(&u.attrs) {
                starts.push(u.span().byte_range().start);
            }
        }
    }
    starts.sort_unstable();
    let mut out = text.to_string();
    for start in starts.into_iter().rev() {
        let line = text[..start].rfind('\n').map_or(0, |i| i + 1);
        let indent: String = text[line..start].chars().take_while(|c| c.is_whitespace()).collect();
        out.insert_str(line, &format!("{indent}{FEATURE}\n"));
    }
    Some(out)
}

/// The manifest and crate root of a `no_std` + `alloc` crate with `std`
/// opt-in. The default features are left as they are.
pub fn make_std_opt_in(manifest: &str, lib: &str) -> (String, String) {
    let manifest = with_std_feature(manifest);
    if lib.contains("no_std") {
        return (manifest, lib.to_string());
    }
    // `extern crate` goes after the file's own inner attributes and docs.
    let after = syn::parse_file(lib).ok().and_then(|f| f.attrs.iter().map(|a| a.span().byte_range().end).max());
    let at = after.map_or(0, |end| lib[end..].find('\n').map_or(lib.len(), |i| end + i + 1));
    let attr = "#![cfg_attr(not(any(feature = \"std\", test)), no_std)]\n";
    (manifest, format!("{attr}{}extern crate alloc;\n\n{}", &lib[..at], &lib[at..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dep(name: &str) -> Dependency {
        Dependency { name: name.to_string(), version: "1.0".to_string(), features: Vec::new() }
    }

    const MANIFEST: &str = "[dependencies]\nuom = \"0.38\"\n\n[features]\n# keep me\ndefault = []\nstd = [\n    \"uom/std\", # units\n]\nother = [\"dep:x\"]\n";

    #[test]
    fn a_dependency_is_taken_with_std_forwarded_or_std_only() {
        let (line, entry) = std_lines(&dep("a"), false, StdUse::Forward);
        assert_eq!(line, "a = { version = \"1.0\", default-features = false }");
        assert_eq!(entry.as_deref(), Some("a/std"));
        let (line, entry) = std_lines(&dep("b"), false, StdUse::Only);
        assert_eq!(line, "b = { version = \"1.0\", optional = true }");
        assert_eq!(entry.as_deref(), Some("dep:b"));
        assert_eq!(std_lines(&dep("c"), true, StdUse::Forward).0, "c.workspace = true");
        assert_eq!(std_lines(&dep("c"), true, StdUse::Only).0, "c = { workspace = true, optional = true }");
        assert_eq!(std_lines(&dep("c"), false, StdUse::Plain), ("c = \"1.0\"".to_string(), None));

        let added = with_std_entry(MANIFEST, "dep:b");
        assert_eq!(added, MANIFEST.replace("\"uom/std\",", "\"uom/std\", \"dep:b\","));
        assert_eq!(std_only(&added), ["b"]);
        assert_eq!(std_forwarded(&added), ["uom"]);
        assert_eq!(with_std_entry("[features]\ndefault = []\n", "a/std"), "[features]\nstd = [\"a/std\"]\ndefault = []\n");
        assert_eq!(with_std_entry("[package]\n", "a/std"), "[package]\n\n[features]\nstd = [\"a/std\"]\n");
        assert!(workspace_defaults_off("[workspace.dependencies]\nuom = { version = \"1\", default-features = false }\n", "uom"));
        assert!(!workspace_defaults_off("[workspace.dependencies]\nuom = \"1\"\n", "uom"));
    }

    #[test]
    fn stripping_entries_leaves_the_rest() {
        let one = "[features]\nstd = [\"dep:a\", \"b/std\", \"c?/std\"]\n";
        assert_eq!(strip_std_entries(one, "a"), "[features]\nstd = [\"b/std\", \"c?/std\"]\n");
        assert_eq!(strip_std_entries(one, "b"), "[features]\nstd = [\"dep:a\", \"c?/std\"]\n");
        assert_eq!(strip_std_entries(one, "c"), "[features]\nstd = [\"dep:a\", \"b/std\"]\n");
        assert_eq!(strip_std_entries("[features]\nstd = [\"dep:a\"]\n", "a"), "[features]\nstd = []\n");
        assert!(!strip_std_entries(MANIFEST, "uom").contains("uom/std"));
    }

    #[test]
    fn code_using_std_is_gated_with_its_imports() {
        let needs = Needs { crates: vec!["plot".to_string()], gated: vec!["show".to_string()] };
        let src = "use std::fs::File;\nuse core::fmt;\n\n/// Doc.\nfn a() { let f = File::open(\"x\"); }\nfn b(x: f64) -> f64 { x.abs() }\nfn c() { plot::draw(); }\nfn d() { show(); }\nfn e() { println!(\"x\"); }\n";
        let gated = gate_function(src, "a", &needs).unwrap_or_default();
        assert_eq!(gated, src.replace("use std::fs::File;", "#[cfg(feature = \"std\")]\nuse std::fs::File;").replace("/// Doc.", "#[cfg(feature = \"std\")]\n/// Doc."));
        assert_eq!(gate_function(&gated, "a", &needs), None, "once is enough");
        assert_eq!(gate_function(src, "b", &needs), None, "core only");
        for name in ["c", "d", "e"] {
            assert!(gate_function(src, name, &needs).is_some(), "{name}");
        }
        assert_eq!(gated_functions(&gated), ["a"]);
    }

    #[test]
    fn a_crate_is_made_no_std_only_when_asked() {
        let (manifest, lib) = make_std_opt_in("[package]\nname = \"a\"\n", "//! Docs.\n\npub fn f() {}\n");
        assert!(has_std_feature(&manifest));
        assert_eq!(lib, "#![cfg_attr(not(any(feature = \"std\", test)), no_std)]\n//! Docs.\nextern crate alloc;\n\n\npub fn f() {}\n");
        assert!(syn::parse_file(&lib).is_ok());
        assert_eq!(make_std_opt_in(&manifest, &lib), (manifest.clone(), lib.clone()));
    }
}
