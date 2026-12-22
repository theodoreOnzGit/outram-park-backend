//! Creating a function, struct or enum from the canvas (gh:#2189).
//!
//! Pure: it renders the text and plans one transaction on one file. A new
//! function comes with a `todo!()` unit test in the file's `tests` module, so
//! it fails until written and never counts as verified. Items are
//! `pub(crate)`; the prelude is what makes one public.

use kovan_core::source_transaction::{FileEdit, Transaction};

/// What to create. Fields are `(name, type)`; a variant is written as in Rust
/// (`A`, `B(f64)`, `C { x: u32 }`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewItem {
    Function { name: String, params: Vec<(String, String)>, ret: String },
    Struct { name: String, fields: Vec<(String, String)> },
    Enum { name: String, variants: Vec<String> },
}

impl NewItem {
    pub fn name(&self) -> &str {
        match self {
            NewItem::Function { name, .. } | NewItem::Struct { name, .. } | NewItem::Enum { name, .. } => name,
        }
    }
}

/// Why nothing was created.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewItemError {
    BadName { name: String },
    BadType { ty: String },
    BadVariant { variant: String },
    /// Two parameters, fields or variants share a name.
    Repeated { name: String },
    /// The file already has an item of this name.
    Exists { name: String },
    Parse { message: String },
}

fn ident(name: &str) -> Result<(), NewItemError> {
    match syn::parse_str::<syn::Ident>(name) {
        Ok(_) => Ok(()),
        Err(_) => Err(NewItemError::BadName { name: name.to_string() }),
    }
}

fn typed(list: &[(String, String)]) -> Result<Vec<String>, NewItemError> {
    let mut seen: Vec<&str> = Vec::new();
    let mut out = Vec::new();
    for (name, ty) in list {
        if let Err(e) = ident(name) {
            return Err(e);
        }
        if seen.contains(&name.as_str()) {
            return Err(NewItemError::Repeated { name: name.clone() });
        }
        seen.push(name);
        if syn::parse_str::<syn::Type>(ty).is_err() {
            return Err(NewItemError::BadType { ty: ty.clone() });
        }
        out.push(format!("{name}: {ty}"));
    }
    Ok(out)
}

fn render(item: &NewItem) -> Result<String, NewItemError> {
    if let Err(e) = ident(item.name()) {
        return Err(e);
    }
    match item {
        NewItem::Function { name, params, ret } => {
            let params = match typed(params) {
                Ok(v) => v,
                Err(e) => return Err(e),
            }.join(", ");
            let ret = ret.trim();
            if ret.is_empty() || ret == "()" {
                return Ok(format!("pub(crate) fn {name}({params}) {{\n}}\n"));
            }
            if syn::parse_str::<syn::Type>(ret).is_err() {
                return Err(NewItemError::BadType { ty: ret.to_string() });
            }
            Ok(format!("pub(crate) fn {name}({params}) -> {ret} {{\n    todo!()\n}}\n"))
        }
        NewItem::Struct { name, fields } => {
            let fields = match typed(fields) {
                Ok(v) => v,
                Err(e) => return Err(e),
            };
            let body: String = fields.iter().map(|f| format!("    pub {f},\n")).collect();
            Ok(format!("#[derive(Debug, Clone)]\npub(crate) struct {name} {{\n{body}}}\n"))
        }
        NewItem::Enum { name, variants } => {
            let mut seen: Vec<String> = Vec::new();
            let mut body = String::new();
            for v in variants {
                let parsed = match syn::parse_str::<syn::Variant>(v) {
                    Ok(p) => p.ident.to_string(),
                    Err(_) => return Err(NewItemError::BadVariant { variant: v.clone() }),
                };
                if seen.contains(&parsed) {
                    return Err(NewItemError::Repeated { name: parsed });
                }
                seen.push(parsed);
                body.push_str(&format!("    {},\n", v.trim()));
            }
            Ok(format!("#[derive(Debug, Clone)]\npub(crate) enum {name} {{\n{body}}}\n"))
        }
    }
}

/// Whether the file's top level already uses `item`'s name where it goes.
fn exists(file: &syn::File, item: &NewItem) -> bool {
    let want = item.name();
    let value = matches!(item, NewItem::Function { .. });
    file.items.iter().any(|i| match i {
        syn::Item::Fn(f) => value && f.sig.ident == want,
        syn::Item::Struct(s) => !value && s.ident == want,
        syn::Item::Enum(e) => !value && e.ident == want,
        syn::Item::Type(t) => !value && t.ident == want,
        syn::Item::Trait(t) => !value && t.ident == want,
        _ => false,
    })
}

/// The `tests` module of a file, and the byte offset where its item starts.
fn test_module(file: &syn::File) -> Option<(&syn::ItemMod, usize)> {
    file.items.iter().find_map(|i| match i {
        syn::Item::Mod(m) if m.ident == "tests" && m.content.is_some() => {
            let start = m.attrs.first().map_or_else(|| m.mod_token.span.byte_range().start, |a| a.pound_token.span.byte_range().start);
            Some((m, start))
        }
        _ => None,
    })
}

/// Plan `item` into `path`, whose text is `text`, as one transaction.
pub fn create(path: &str, text: &str, item: &NewItem) -> Result<Transaction, NewItemError> {
    let file = match syn::parse_file(text) {
        Ok(f) => f,
        Err(e) => return Err(NewItemError::Parse { message: e.to_string() }),
    };
    if exists(&file, item) {
        return Err(NewItemError::Exists { name: item.name().to_string() });
    }
    let code = match render(item) {
        Ok(v) => v,
        Err(e) => return Err(e),
    };
    let tests = test_module(&file);
    let at = tests.map_or(text.len(), |(_, start)| start);
    let head = text[..at].trim_end();
    let mut out = String::from(head);
    out.push_str(if head.is_empty() { "" } else { "\n\n" });
    out.push_str(&code);
    let rest = &text[at..];
    if !rest.is_empty() {
        out.push('\n');
    }
    if let NewItem::Function { name, .. } = item {
        let test = format!("    #[test]\n    fn test_{name}() {{\n        todo!()\n    }}\n");
        match tests.and_then(|(m, _)| m.content.as_ref()) {
            Some((brace, _)) => {
                // Before the module's closing brace.
                let close = brace.span.close().byte_range().start - at;
                let body = rest[..close].trim_end();
                let gap = if body.ends_with('{') { "\n" } else { "\n\n" };
                out.push_str(&format!("{body}{gap}{test}{}", &rest[close..]));
            }
            None => out.push_str(&format!("{rest}\n#[cfg(test)]\nmod tests {{\n{test}}}\n")),
        }
    } else {
        out.push_str(rest);
    }
    match syn::parse_file(&out) {
        Ok(_) => Ok(Transaction::new("Create", vec![FileEdit::new(path, Some(text), Some(&out))])),
        Err(e) => Err(NewItemError::Parse { message: e.to_string() }),
    }
}

/// A struct or enum's fields or variants as written, for drawing it.
pub fn members(text: &str, name: &str) -> Option<Vec<String>> {
    fn find(items: &[syn::Item], text: &str, name: &str) -> Option<Vec<String>> {
        let written = |span: proc_macro2::Span| text.get(span.byte_range()).unwrap_or("").to_string();
        items.iter().find_map(|i| match i {
            syn::Item::Struct(s) if s.ident == name => Some(
                s.fields
                    .iter()
                    .map(|f| match &f.ident {
                        Some(n) => format!("{n}: {}", written(syn::spanned::Spanned::span(&f.ty))),
                        None => written(syn::spanned::Spanned::span(&f.ty)),
                    })
                    .collect(),
            ),
            syn::Item::Enum(e) if e.ident == name => Some(e.variants.iter().map(|v| written(syn::spanned::Spanned::span(v))).collect()),
            syn::Item::Mod(m) => m.content.as_ref().and_then(|(_, inner)| find(inner, text, name)),
            _ => None,
        })
    }
    find(&syn::parse_file(text).ok()?.items, text, name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn function(name: &str, ret: &str) -> NewItem {
        NewItem::Function { name: name.to_string(), params: vec![("x".to_string(), "f64".to_string())], ret: ret.to_string() }
    }

    fn after(text: &str, item: &NewItem) -> String {
        match create("src/lib.rs", text, item) {
            Ok(tx) => match tx.edits.as_slice() {
                [e] => e.after.clone().unwrap_or_default(),
                other => panic!("{other:?}"),
            },
            Err(e) => panic!("{e:?}"),
        }
    }

    #[test]
    fn a_new_function_comes_with_its_todo_test_in_one_transaction() {
        let first = after("//! Doc.\n", &function("decay", "f64"));
        assert_eq!(first, "//! Doc.\n\npub(crate) fn decay(x: f64) -> f64 {\n    todo!()\n}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn test_decay() {\n        todo!()\n    }\n}\n");
        // A second one goes above the test module, its test inside it.
        let second = after(&first, &function("log", ""));
        assert!(second.contains("}\n\npub(crate) fn log(x: f64) {\n}\n\n#[cfg(test)]"), "{second}");
        assert!(second.ends_with("fn test_decay() {\n        todo!()\n    }\n\n    #[test]\n    fn test_log() {\n        todo!()\n    }\n}\n"), "{second}");
    }

    #[test]
    fn new_structs_and_enums_are_written_and_parse() {
        let s = after("", &NewItem::Struct { name: "Cell".to_string(), fields: vec![("volume".to_string(), "f64".to_string()), ("tags".to_string(), "Vec<u32>".to_string())] });
        assert_eq!(s, "#[derive(Debug, Clone)]\npub(crate) struct Cell {\n    pub volume: f64,\n    pub tags: Vec<u32>,\n}\n");
        let e = after(&s, &NewItem::Enum { name: "Shape".to_string(), variants: vec!["Slab".to_string(), "Pin(f64)".to_string()] });
        assert!(e.ends_with("pub(crate) enum Shape {\n    Slab,\n    Pin(f64),\n}\n"), "{e}");
        assert_eq!(members(&e, "Cell"), Some(vec!["volume: f64".to_string(), "tags: Vec<u32>".to_string()]));
        assert_eq!(members(&e, "Shape"), Some(vec!["Slab".to_string(), "Pin(f64)".to_string()]));
    }

    #[test]
    fn bad_or_duplicate_names_and_types_are_refused() {
        let err = |item: NewItem| create("src/lib.rs", "pub(crate) fn decay() {}\npub struct Cell;\n", &item).err();
        assert_eq!(err(function("fn", "f64")), Some(NewItemError::BadName { name: "fn".to_string() }));
        assert_eq!(err(function("decay", "f64")), Some(NewItemError::Exists { name: "decay".to_string() }));
        assert_eq!(err(function("g", "Vec<")), Some(NewItemError::BadType { ty: "Vec<".to_string() }));
        assert_eq!(err(NewItem::Enum { name: "Cell".to_string(), variants: vec![] }), Some(NewItemError::Exists { name: "Cell".to_string() }));
        assert_eq!(err(NewItem::Enum { name: "E".to_string(), variants: vec!["A".to_string(), "A(u8)".to_string()] }), Some(NewItemError::Repeated { name: "A".to_string() }));
        assert_eq!(err(NewItem::Enum { name: "E".to_string(), variants: vec!["1".to_string()] }), Some(NewItemError::BadVariant { variant: "1".to_string() }));
    }

    #[test]
    fn a_created_crate_item_compiles() {
        let dir = match tempfile::tempdir() {
            Ok(d) => d,
            Err(e) => panic!("{e}"),
        };
        let mut lib = String::new();
        for item in [
            NewItem::Struct { name: "Cell".to_string(), fields: vec![("v".to_string(), "f64".to_string())] },
            NewItem::Enum { name: "Shape".to_string(), variants: vec!["Slab".to_string(), "Pin { r: f64 }".to_string()] },
            function("decay", "f64"),
            function("log", ""),
        ] {
            lib = after(&lib, &item);
        }
        let write = |p: &str, t: &str| match std::fs::write(dir.path().join(p), t) {
            Ok(()) => {}
            Err(e) => panic!("{e}"),
        };
        match std::fs::create_dir_all(dir.path().join("src")) {
            Ok(()) => {}
            Err(e) => panic!("{e}"),
        }
        write("Cargo.toml", "[package]\nname = \"created\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[workspace]\n");
        write("src/lib.rs", &lib);
        let report = match super::super::test_run::run_cargo(dir.path(), &super::super::diagnostics::TestWatchMode::Crate) {
            Ok(r) => r,
            Err(e) => panic!("{e}"),
        };
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        let failed: Vec<&str> = report.outcomes.iter().filter(|o| o.passed == Some(false)).map(|o| o.name.as_str()).collect();
        assert_eq!(failed.len(), 2, "both scaffolds fail until written: {failed:?}");
    }
}
