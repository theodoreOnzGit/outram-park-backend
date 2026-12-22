//! The Prelude view's plan (gh:#2180): from the items a researcher places in
//! the public prelude to one transaction.
//!
//! The prelude files are generated whole from the choices; a prelude holding
//! anything else was written by hand and is refused. A chosen item is made
//! `pub` where it is declared. An item taken out again stays `pub`: lowering
//! visibility could break code outside the crate.

use kovan_core::source_transaction::{FileEdit, Transaction};
use syn::spanned::Spanned as _;

use super::prelude::{is_generated_only, render_prelude, EntryKind, PreludeEntry, PreludeError};

/// Which prelude module re-exports an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Root,
    Physics,
    Numerics,
}

/// The child modules, in the order they are declared.
const CHILDREN: [(Place, &str); 2] = [(Place::Numerics, "numerics"), (Place::Physics, "physics")];

const SINGLE: &str = "src/prelude.rs";
const FOLDER: &str = "src/prelude/mod.rs";
const LIB: &str = "src/lib.rs";

/// One item the researcher placed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    /// The module that defines it, e.g. `crate::kinetics`.
    pub module: String,
    pub name: String,
    pub file: String,
    /// The module `file` itself defines; `module` is longer for an item in an
    /// inline module.
    pub file_module: String,
    pub place: Place,
}

/// Why the prelude was not written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewError {
    NotALibrary,
    /// A prelude file holds more than generated re-exports.
    Handwritten { file: String },
    Missing { name: String, file: String },
    /// Built only with a feature, so a plain re-export would not compile.
    Gated { name: String },
    Collision { name: String },
}

fn child_path(name: &str) -> String {
    format!("src/prelude/{name}.rs")
}

/// The file's text without the child declarations the generator writes.
fn without_children(text: &str) -> String {
    text.lines().filter(|l| !CHILDREN.iter().any(|(_, c)| l.trim() == format!("pub mod {c};"))).map(|l| format!("{l}\n")).collect()
}

fn read<'a>(files: &'a [(String, String)], path: &str) -> Option<&'a str> {
    files.iter().find(|(p, _)| p == path).map(|(_, t)| t.as_str())
}

/// What the prelude re-exports now, as `(module::name, place)`.
pub fn current(files: &[(String, String)]) -> Vec<(String, Place)> {
    let mut out = Vec::new();
    let places = [(SINGLE.to_string(), Place::Root), (FOLDER.to_string(), Place::Root)].into_iter().chain(CHILDREN.iter().map(|(p, c)| (child_path(c), *p)));
    for (file, place) in places {
        for line in read(files, &file).unwrap_or("").lines() {
            if let Some(path) = line.trim().strip_prefix("pub use ").and_then(|r| r.strip_suffix(';')) {
                out.push((path.to_string(), place));
            }
        }
    }
    out
}

/// An item's visibility and where `pub ` goes when it has none.
fn visibility(item: &syn::Item) -> Option<(&syn::Ident, &syn::Visibility, &[syn::Attribute], usize)> {
    let start = |span: proc_macro2::Span| span.byte_range().start;
    match item {
        syn::Item::Fn(f) => {
            let s = &f.sig;
            let first = s
                .constness
                .map(|t| t.span)
                .or(s.asyncness.map(|t| t.span))
                .or(s.unsafety.map(|t| t.span))
                .or(s.abi.as_ref().map(|a| a.extern_token.span))
                .unwrap_or(s.fn_token.span);
            Some((&s.ident, &f.vis, &f.attrs, start(first)))
        }
        syn::Item::Struct(s) => Some((&s.ident, &s.vis, &s.attrs, start(s.struct_token.span))),
        syn::Item::Enum(e) => Some((&e.ident, &e.vis, &e.attrs, start(e.enum_token.span))),
        syn::Item::Type(t) => Some((&t.ident, &t.vis, &t.attrs, start(t.type_token.span))),
        _ => None,
    }
}

fn find<'a>(items: &'a [syn::Item], inline: &[&str], name: &str) -> Option<&'a syn::Item> {
    match inline.split_first() {
        None => items.iter().find(|i| visibility(i).is_some_and(|(ident, ..)| ident == name)),
        Some((head, rest)) => items.iter().find_map(|i| match i {
            syn::Item::Mod(m) if m.ident == head => m.content.as_ref().and_then(|(_, inner)| find(inner, rest, name)),
            _ => None,
        }),
    }
}

/// `text` with the chosen item declared `pub`.
fn make_pub(text: &str, choice: &Choice) -> Result<String, ViewError> {
    let missing = || ViewError::Missing { name: choice.name.clone(), file: choice.file.clone() };
    let file = match syn::parse_file(text) {
        Ok(f) => f,
        Err(_) => return Err(missing()),
    };
    let inline: Vec<&str> = choice.module.strip_prefix(&choice.file_module).unwrap_or("").split("::").filter(|s| !s.is_empty()).collect();
    let (_, vis, attrs, at) = match find(&file.items, &inline, &choice.name).and_then(visibility) {
        Some(v) => v,
        None => return Err(missing()),
    };
    if attrs.iter().any(|a| a.path().is_ident("cfg")) {
        return Err(ViewError::Gated { name: choice.name.clone() });
    }
    let (from, to) = match vis {
        syn::Visibility::Public(_) => return Ok(text.to_string()),
        syn::Visibility::Restricted(r) => (r.pub_token.span().byte_range().start, r.paren_token.span.close().byte_range().end),
        syn::Visibility::Inherited => (at, at),
    };
    let space = if from == to { "pub " } else { "pub" };
    Ok(format!("{}{space}{}", &text[..from], &text[to..]))
}

fn render(choices: &[Choice], place: Place) -> Result<String, ViewError> {
    let entries: Vec<PreludeEntry> = choices
        .iter()
        .filter(|c| c.place == place)
        .map(|c| PreludeEntry { name: c.name.clone(), owner_path: c.module.clone(), kind: EntryKind::FreeItem })
        .collect();
    match render_prelude(&entries) {
        Ok(text) => Ok(text),
        Err(PreludeError::Collision { name }) | Err(PreludeError::MethodNotReexportable { name, .. }) => Err(ViewError::Collision { name }),
    }
}

/// Plan the prelude holding exactly `choices`, from the crate's `files`. A
/// plan with no edits means the files already say this.
pub fn plan(files: &[(String, String)], choices: &[Choice]) -> Result<Transaction, ViewError> {
    let lib = match read(files, LIB) {
        Some(t) => t,
        None => return Err(ViewError::NotALibrary),
    };
    for (path, text) in files {
        let generated = match path.strip_prefix("src/prelude/") {
            Some("mod.rs") => is_generated_only(&without_children(text)),
            Some(name) => CHILDREN.iter().any(|(_, c)| name == format!("{c}.rs")) && is_generated_only(text),
            None => path != SINGLE || is_generated_only(text),
        };
        if !generated {
            return Err(ViewError::Handwritten { file: path.clone() });
        }
    }
    let existing = read(files, SINGLE).is_some() || read(files, FOLDER).is_some();
    if choices.is_empty() && !existing {
        return Ok(Transaction::new("Prelude", Vec::new()));
    }

    // The wanted text of every prelude file, `None` for one that goes.
    let used: Vec<(Place, &str)> = CHILDREN.iter().copied().filter(|(p, _)| choices.iter().any(|c| c.place == *p)).collect();
    let mut root = match render(choices, Place::Root) {
        Ok(v) => v,
        Err(e) => return Err(e),
    };
    if !used.is_empty() {
        root.push('\n');
        used.iter().for_each(|(_, c)| root.push_str(&format!("pub mod {c};\n")));
    }
    let mut wanted: Vec<(String, Option<String>)> = vec![
        (SINGLE.to_string(), used.is_empty().then(|| root.clone())),
        (FOLDER.to_string(), (!used.is_empty()).then_some(root)),
    ];
    for (place, child) in CHILDREN {
        let text = match used.iter().any(|(p, _)| *p == place) {
            true => match render(choices, place) {
                Ok(t) => Some(t),
                Err(e) => return Err(e),
            },
            false => None,
        };
        wanted.push((child_path(child), text));
    }

    // Promote the items, several per file accumulating into one edit.
    let mut promoted: Vec<(String, String)> = Vec::new();
    for choice in choices {
        let at = match promoted.iter().position(|(f, _)| *f == choice.file) {
            Some(i) => i,
            None => match read(files, &choice.file) {
                Some(t) => {
                    promoted.push((choice.file.clone(), t.to_string()));
                    promoted.len() - 1
                }
                None => return Err(ViewError::Missing { name: choice.name.clone(), file: choice.file.clone() }),
            },
        };
        promoted[at].1 = match make_pub(&promoted[at].1, choice) {
            Ok(t) => t,
            Err(e) => return Err(e),
        };
    }

    let declared = |text: &str| {
        syn::parse_file(text).is_ok_and(|f| f.items.iter().any(|i| matches!(i, syn::Item::Mod(m) if m.ident == "prelude" && m.content.is_none())))
    };
    let base = promoted.iter().find(|(f, _)| f == LIB).map_or(lib, |(_, t)| t.as_str());
    if !declared(base) {
        let text = format!("{}\n\npub mod prelude;\n", base.trim_end());
        match promoted.iter_mut().find(|(f, _)| f == LIB) {
            Some(slot) => slot.1 = text,
            None => promoted.push((LIB.to_string(), text)),
        }
    }

    let edits = promoted
        .into_iter()
        .map(|(f, t)| (f, Some(t)))
        .chain(wanted)
        .filter(|(path, after)| read(files, path) != after.as_deref())
        .map(|(path, after)| FileEdit::new(&path, read(files, &path), after.as_deref()))
        .collect();
    Ok(Transaction::new("Prelude", edits))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::session::CodegenSession;

    fn owned(files: &[(&str, &str)]) -> Vec<(String, String)> {
        files.iter().map(|(p, t)| (p.to_string(), t.to_string())).collect()
    }

    fn start() -> Vec<(String, String)> {
        owned(&[
            ("src/lib.rs", "pub mod kinetics;\n\nfn top() {}\n"),
            ("src/kinetics.rs", "pub(crate) struct Cell;\nfn decay() {}\npub const fn half() -> f64 { 0.5 }\npub(crate) mod inner { pub(super) enum Kind { A } }\n"),
        ])
    }

    fn choice(name: &str, place: Place) -> Choice {
        let (module, file, file_module) = match name {
            "top" => ("crate", "src/lib.rs", "crate"),
            "Kind" => ("crate::kinetics::inner", "src/kinetics.rs", "crate::kinetics"),
            _ => ("crate::kinetics", "src/kinetics.rs", "crate::kinetics"),
        };
        Choice { module: module.to_string(), name: name.to_string(), file: file.to_string(), file_module: file_module.to_string(), place }
    }

    /// The files after planning `choices`, and the session to undo with.
    fn apply(session: &mut CodegenSession, choices: &[Choice]) -> usize {
        let files: Vec<(String, String)> = session.files();
        let tx = match plan(&files, choices) {
            Ok(tx) => tx,
            Err(e) => panic!("{e:?}"),
        };
        let edits = tx.edits.len();
        if edits > 0 {
            match session.apply(&tx) {
                Ok(()) => {}
                Err(e) => panic!("{e:?}"),
            }
        }
        edits
    }

    #[test]
    fn choosing_items_writes_the_prelude_as_one_transaction() {
        let mut s = CodegenSession::open(&start());
        let choices = [choice("top", Place::Root), choice("Cell", Place::Physics), choice("decay", Place::Numerics), choice("half", Place::Root), choice("Kind", Place::Physics)];
        assert!(apply(&mut s, &choices) > 0);
        let text = |s: &CodegenSession, p: &str| s.text(p).unwrap_or("").to_string();
        assert_eq!(text(&s, "src/lib.rs"), "pub mod kinetics;\n\npub fn top() {}\n\npub mod prelude;\n");
        assert_eq!(text(&s, "src/kinetics.rs"), "pub struct Cell;\npub fn decay() {}\npub const fn half() -> f64 { 0.5 }\npub(crate) mod inner { pub enum Kind { A } }\n");
        assert!(text(&s, FOLDER).contains("pub use crate::kinetics::half;\npub use crate::top;\n\npub mod numerics;\npub mod physics;\n"), "{}", text(&s, FOLDER));
        assert!(text(&s, "src/prelude/physics.rs").contains("pub use crate::kinetics::Cell;\npub use crate::kinetics::inner::Kind;\n"));
        assert_eq!(current(&s.files()).len(), 5);
        assert_eq!(apply(&mut s, &choices), 0, "a second apply plans nothing");
        // One undo takes it all back.
        assert_eq!(s.undo().ok(), Some(true));
        assert_eq!(s.files(), start());
    }

    #[test]
    fn the_prelude_folder_comes_and_goes_with_its_children() {
        let mut s = CodegenSession::open(&start());
        apply(&mut s, &[choice("top", Place::Root)]);
        assert!(s.text(SINGLE).is_some() && s.text(FOLDER).is_none());
        apply(&mut s, &[choice("top", Place::Root), choice("Cell", Place::Physics)]);
        assert!(s.text(SINGLE).is_none() && s.text(FOLDER).is_some() && s.text("src/prelude/physics.rs").is_some());
        apply(&mut s, &[]);
        assert!(s.text(FOLDER).is_none() && s.text("src/prelude/physics.rs").is_none());
        assert_eq!(s.text(SINGLE), Some("// Generated: public prelude. Re-exports only.\n"));
    }

    #[test]
    fn a_handwritten_prelude_is_refused() {
        for (path, body) in [(SINGLE, "pub fn mine() {}\n"), ("src/prelude/extra.rs", ""), ("src/prelude/physics.rs", "struct Mine;\n")] {
            let mut files = start();
            files.push((path.to_string(), body.to_string()));
            assert_eq!(plan(&files, &[choice("top", Place::Root)]), Err(ViewError::Handwritten { file: path.to_string() }));
        }
        let mut files = start();
        files[1].1 = "#[cfg(feature = \"std\")]\nfn decay() {}\n".to_string();
        assert_eq!(plan(&files, &[choice("decay", Place::Root)]), Err(ViewError::Gated { name: "decay".to_string() }));
    }

    #[test]
    fn the_written_prelude_compiles() {
        let dir = match tempfile::tempdir() {
            Ok(d) => d,
            Err(e) => panic!("{e}"),
        };
        let mut s = CodegenSession::open(&start());
        apply(&mut s, &[choice("top", Place::Root), choice("Cell", Place::Physics), choice("decay", Place::Numerics), choice("Kind", Place::Physics)]);
        let manifest = ("Cargo.toml".to_string(), "[package]\nname = \"pre\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[workspace]\n".to_string());
        for (path, text) in s.files().into_iter().chain([manifest]) {
            let at = dir.path().join(path);
            match std::fs::create_dir_all(at.parent().unwrap_or(dir.path())).and_then(|()| std::fs::write(&at, text)) {
                Ok(()) => {}
                Err(e) => panic!("{e}"),
            }
        }
        let report = match crate::project::test_run::run_checked(dir.path(), None) {
            Ok(r) => r,
            Err(e) => panic!("{e}"),
        };
        assert!(report.errors.is_empty(), "{:?}", report.errors);
    }
}
