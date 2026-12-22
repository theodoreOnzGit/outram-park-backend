//! Edits from the canvas, as targeted source changes (gh:#2179 slice 3).
//!
//! Each edit is pure, touches only the bytes it changes, and returns a
//! [`Transaction`] for [`super::session::CodegenSession::apply`], so either
//! editor can undo it. Nothing is ever converted: a wire joins identical
//! types through [`super::drag_drop::connect`] or is refused (ADR 02).
//!
//! Types come from what is written: callee signatures in the crate, the
//! function's parameters and `let` annotations. A `let` without a written
//! type, or a method call, has no known type here (that needs LSP), so it
//! is never offered as a wire end. Block numbers are
//! [`super::canvas_model`]'s.

use proc_macro2::Span;
use quote::ToTokens;
use syn::spanned::Spanned;

use kovan_core::source_transaction::{FileEdit, Transaction};

use super::drag_drop::{connect, match_is_complete, Port};

/// Why an edit was refused. Nothing is planned on any error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError {
    Parse { file: String, message: String },
    FunctionNotFound { name: String },
    NoSuchBlock { block: usize },
    /// The block is not a call to a function of this crate with that argument.
    NoSuchSlot { block: usize, arg: usize },
    UnknownSource { name: String },
    /// The source is bound at or after the block it would feed.
    SourceAfterBlock { name: String },
    TypeMismatch { from_ty: String, to_ty: String },
    /// The block is not a `match` on a variant path of a crate enum.
    NotAnEnumMatch { block: usize },
}

/// An argument slot of a call block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slot {
    pub block: usize,
    pub arg: usize,
    /// The callee's parameter: its name and written type.
    pub port: Port,
    /// The argument as written now.
    pub current: String,
}

/// A value a wire can start from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub port: Port,
    /// First block that may use it: 0 for a parameter, `k + 1` for a `let`
    /// in block `k`.
    pub available_from: usize,
}

fn tokens(t: &impl ToTokens) -> String {
    t.to_token_stream().to_string()
}

fn parse(file: &str, text: &str) -> Result<syn::File, EditError> {
    match syn::parse_file(text) {
        Ok(f) => Ok(f),
        Err(e) => Err(EditError::Parse { file: file.to_string(), message: e.to_string() }),
    }
}

fn find_fn<'a>(file: &'a syn::File, name: &str) -> Result<&'a syn::ItemFn, EditError> {
    for item in &file.items {
        if let syn::Item::Fn(f) = item {
            if f.sig.ident == name {
                return Ok(f);
            }
        }
    }
    Err(EditError::FunctionNotFound { name: name.to_string() })
}

/// The body statements as canvas blocks (items declared inside skipped).
fn blocks(f: &syn::ItemFn) -> Vec<&syn::Stmt> {
    f.block.stmts.iter().filter(|s| !matches!(s, syn::Stmt::Item(_))).collect()
}

/// The expression a block evaluates: a `let`'s initialiser or the expression.
fn block_expr(stmt: &syn::Stmt) -> Option<&syn::Expr> {
    match stmt {
        syn::Stmt::Local(l) => l.init.as_ref().map(|i| &*i.expr),
        syn::Stmt::Expr(e, _) => Some(e),
        _ => None,
    }
}

/// The parameter ports of the one top-level `fn name` among `crate_files`;
/// `None` when there is none or more than one.
fn callee_ports(crate_files: &[(String, String)], name: &str) -> Option<Vec<Port>> {
    let mut found = Vec::new();
    for (_, text) in crate_files {
        let file = match syn::parse_file(text) {
            Ok(f) => f,
            Err(_) => continue,
        };
        for item in &file.items {
            if let syn::Item::Fn(f) = item {
                if f.sig.ident == name {
                    let ports: Vec<Port> = f
                        .sig
                        .inputs
                        .iter()
                        .map(|a| match a {
                            syn::FnArg::Typed(t) => Port { name: tokens(&t.pat), ty: tokens(&t.ty) },
                            syn::FnArg::Receiver(r) => Port { name: "self".to_string(), ty: tokens(&r.ty) },
                        })
                        .collect();
                    found.push(ports);
                }
            }
        }
    }
    if found.len() == 1 {
        found.pop()
    } else {
        None
    }
}

fn call_of(expr: &syn::Expr) -> Option<(&syn::ExprCall, String)> {
    match expr {
        syn::Expr::Call(c) => match &*c.func {
            syn::Expr::Path(p) => p.path.segments.last().map(|s| (c, s.ident.to_string())),
            _ => None,
        },
        _ => None,
    }
}

/// Every argument slot of the call blocks in `fn_name`.
pub fn call_slots(file: &str, text: &str, crate_files: &[(String, String)], fn_name: &str) -> Result<Vec<Slot>, EditError> {
    let parsed = match parse(file, text) {
        Ok(p) => p,
        Err(e) => return Err(e),
    };
    let f = match find_fn(&parsed, fn_name) {
        Ok(f) => f,
        Err(e) => return Err(e),
    };
    let mut slots = Vec::new();
    for (block, stmt) in blocks(f).into_iter().enumerate() {
        let (call, callee) = match block_expr(stmt).and_then(call_of) {
            Some(c) => c,
            None => continue,
        };
        let ports = match callee_ports(crate_files, &callee) {
            Some(p) if p.len() == call.args.len() => p,
            _ => continue,
        };
        for (arg, (port, expr)) in ports.into_iter().zip(call.args.iter()).enumerate() {
            slots.push(Slot { block, arg, port, current: tokens(expr) });
        }
    }
    Ok(slots)
}

/// Every wire source in `fn_name`: its parameters, and its annotated `let`s.
pub fn sources(file: &str, text: &str, fn_name: &str) -> Result<Vec<Source>, EditError> {
    let parsed = match parse(file, text) {
        Ok(p) => p,
        Err(e) => return Err(e),
    };
    let f = match find_fn(&parsed, fn_name) {
        Ok(f) => f,
        Err(e) => return Err(e),
    };
    let mut out: Vec<Source> = f
        .sig
        .inputs
        .iter()
        .filter_map(|a| match a {
            syn::FnArg::Typed(t) => Some(Source { port: Port { name: tokens(&t.pat), ty: tokens(&t.ty) }, available_from: 0 }),
            syn::FnArg::Receiver(_) => None,
        })
        .collect();
    for (k, stmt) in blocks(f).into_iter().enumerate() {
        if let syn::Stmt::Local(l) = stmt {
            if let syn::Pat::Type(pt) = &l.pat {
                if let syn::Pat::Ident(id) = &*pt.pat {
                    out.push(Source { port: Port { name: id.ident.to_string(), ty: tokens(&pt.ty) }, available_from: k + 1 });
                }
            }
        }
    }
    Ok(out)
}

fn range(span: Span) -> std::ops::Range<usize> {
    span.byte_range()
}

fn splice(text: &str, at: std::ops::Range<usize>, with: &str) -> String {
    let mut out = String::with_capacity(text.len() + with.len());
    out.push_str(&text[..at.start]);
    out.push_str(with);
    out.push_str(&text[at.end..]);
    out
}

/// Feed argument `arg` of call block `block` from the source named `source`.
pub fn rewire(
    file: &str,
    text: &str,
    crate_files: &[(String, String)],
    fn_name: &str,
    block: usize,
    arg: usize,
    source: &str,
) -> Result<Transaction, EditError> {
    let slot = match call_slots(file, text, crate_files, fn_name) {
        Ok(slots) => match slots.into_iter().find(|s| s.block == block && s.arg == arg) {
            Some(s) => s,
            None => return Err(EditError::NoSuchSlot { block, arg }),
        },
        Err(e) => return Err(e),
    };
    let src = match sources(file, text, fn_name) {
        Ok(all) => match all.into_iter().find(|s| s.port.name == source) {
            Some(s) => s,
            None => return Err(EditError::UnknownSource { name: source.to_string() }),
        },
        Err(e) => return Err(e),
    };
    if src.available_from > block {
        return Err(EditError::SourceAfterBlock { name: source.to_string() });
    }
    match connect(&src.port, &slot.port) {
        Ok(_) => {}
        Err(super::drag_drop::WireError::TypeMismatch { from_ty, to_ty }) => return Err(EditError::TypeMismatch { from_ty, to_ty }),
    }
    let parsed = match parse(file, text) {
        Ok(p) => p,
        Err(e) => return Err(e),
    };
    let f = match find_fn(&parsed, fn_name) {
        Ok(f) => f,
        Err(e) => return Err(e),
    };
    let expr = match blocks(f).get(block).and_then(|s| block_expr(s)).and_then(call_of).and_then(|(c, _)| c.args.iter().nth(arg)) {
        Some(e) => e,
        None => return Err(EditError::NoSuchSlot { block, arg }),
    };
    let after = splice(text, range(expr.span()), source);
    Ok(Transaction::new("Wire", vec![FileEdit::new(file, Some(text), Some(&after))]))
}

/// A block the user can add. Each becomes one statement with `todo!()`
/// where a value is still to be chosen, so the file keeps compiling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Template {
    Let,
    If,
    For,
    Return,
    /// A call, by the path to write (`decay` or `crate::kinetics::decay`).
    Call(String),
}

/// `base`, or `base2`, `base3`, …: the first that `text` does not mention.
fn fresh_name(text: &str, base: &str) -> String {
    let used = |name: &str| text.split(|c: char| !(c.is_alphanumeric() || c == '_')).any(|word| word == name);
    let mut name = base.to_string();
    let mut n = 1;
    while used(&name) {
        n += 1;
        name = format!("{base}{n}");
    }
    name
}

/// The statement `template` stands for inside `f`.
fn statement_of(template: &Template, text: &str, f: &syn::ItemFn, crate_files: &[(String, String)]) -> Result<String, EditError> {
    let written = |ty: &syn::Type| text.get(range(ty.span())).unwrap_or("f64").to_string();
    Ok(match template {
        Template::Let => {
            let ty = match &f.sig.output {
                syn::ReturnType::Type(_, ty) => written(ty),
                syn::ReturnType::Default => "f64".to_string(),
            };
            format!("let {}: {ty} = todo!();", fresh_name(text, "value"))
        }
        Template::If => "if todo!() {}".to_string(),
        Template::For => format!("for {} in 0..todo!() {{}}", fresh_name(text, "i")),
        Template::Return => "return todo!();".to_string(),
        Template::Call(path) => {
            let name = path.rsplit("::").next().unwrap_or(path);
            let mut found = Vec::new();
            for (_, source) in crate_files {
                let file = match syn::parse_file(source) {
                    Ok(file) => file,
                    Err(_) => continue,
                };
                for item in &file.items {
                    if let syn::Item::Fn(g) = item {
                        if g.sig.ident == name {
                            let output = match &g.sig.output {
                                syn::ReturnType::Type(_, ty) => source.get(range(ty.span())).map(str::to_string),
                                syn::ReturnType::Default => None,
                            };
                            found.push((g.sig.inputs.len(), output));
                        }
                    }
                }
            }
            let (args, output) = match found.as_slice() {
                [one] => one.clone(),
                _ => return Err(EditError::FunctionNotFound { name: name.to_string() }),
            };
            let args = vec!["todo!()"; args].join(", ");
            match output {
                Some(ty) => format!("let {}: {ty} = {path}({args});", fresh_name(text, &format!("{name}_result"))),
                None => format!("{path}({args});"),
            }
        }
    })
}

/// Add `template` to `fn_name` as one new line: after statement `after`, or
/// at the end of the body. It never goes after the value or `return` the
/// function ends with.
pub fn insert_block(
    file: &str,
    text: &str,
    crate_files: &[(String, String)],
    fn_name: &str,
    after: Option<usize>,
    template: &Template,
) -> Result<Transaction, EditError> {
    let parsed = match parse(file, text) {
        Ok(p) => p,
        Err(e) => return Err(e),
    };
    let f = match find_fn(&parsed, fn_name) {
        Ok(f) => f,
        Err(e) => return Err(e),
    };
    let statement = match statement_of(template, text, f, crate_files) {
        Ok(s) => s,
        Err(e) => return Err(e),
    };
    let stmts = blocks(f);
    let ends = |s: &syn::Stmt| matches!(s, syn::Stmt::Expr(syn::Expr::Return(_), _) | syn::Stmt::Expr(_, None));
    let last_is_end = matches!(f.sig.output, syn::ReturnType::Type(..)) && stmts.last().is_some_and(|s| ends(s));
    // The index of the statement to go before, if not at the end.
    let before = match after {
        Some(k) if k >= stmts.len() => return Err(EditError::NoSuchBlock { block: k }),
        Some(k) if k + 1 < stmts.len() => Some(k + 1),
        _ if last_is_end => Some(stmts.len() - 1),
        _ => None,
    };
    let line_start = |at: usize| text[..at].rfind('\n').map_or(0, |i| i + 1);
    let indent_at = |at: usize| text[line_start(at)..].chars().take_while(|c| *c == ' ' || *c == '\t').collect::<String>();
    let after_text = match before.and_then(|i| stmts.get(i)) {
        Some(next) => {
            let at = range(next.span()).start;
            let lead = &text[line_start(at)..at];
            if lead.trim().is_empty() {
                splice(text, line_start(at)..line_start(at), &format!("{lead}{statement}\n"))
            } else {
                splice(text, at..at, &format!("{statement} "))
            }
        }
        None => {
            // Just inside the closing brace.
            let close = range(f.block.span()).end.saturating_sub(1);
            let inner = stmts.first().map_or_else(|| format!("{}    ", indent_at(close)), |s| indent_at(range(s.span()).start));
            if text[line_start(close)..close].trim().is_empty() {
                splice(text, line_start(close)..line_start(close), &format!("{inner}{statement}\n"))
            } else {
                splice(text, close..close, &format!("\n{inner}{statement}\n{}", indent_at(close)))
            }
        }
    };
    match parse(file, &after_text) {
        Ok(_) => Ok(Transaction::new("Add block", vec![FileEdit::new(file, Some(text), Some(&after_text))])),
        Err(e) => Err(e),
    }
}

/// `(enum path segments, variant)` of an arm pattern like `Shape::Circle(..)`.
fn variant_of(pat: &syn::Pat) -> Option<(Vec<String>, String)> {
    let path = match pat {
        syn::Pat::Path(p) => &p.path,
        syn::Pat::TupleStruct(p) => &p.path,
        syn::Pat::Struct(p) => &p.path,
        _ => return None,
    };
    let segs: Vec<String> = path.segments.iter().map(|s| s.ident.to_string()).collect();
    if segs.len() < 2 {
        return None;
    }
    let variant = segs[segs.len() - 1].clone();
    Some((segs[..segs.len() - 1].to_vec(), variant))
}

/// Variants of the one enum named `name` in the crate, with their pattern
/// suffix (`""`, `(..)` or ` { .. }`).
fn enum_variants(crate_files: &[(String, String)], name: &str) -> Option<Vec<(String, &'static str)>> {
    let mut found = Vec::new();
    for (_, text) in crate_files {
        let file = match syn::parse_file(text) {
            Ok(f) => f,
            Err(_) => continue,
        };
        for item in &file.items {
            if let syn::Item::Enum(e) = item {
                if e.ident == name {
                    found.push(
                        e.variants
                            .iter()
                            .map(|v| {
                                let suffix = match v.fields {
                                    syn::Fields::Unit => "",
                                    syn::Fields::Unnamed(_) => "(..)",
                                    syn::Fields::Named(_) => " { .. }",
                                };
                                (v.ident.to_string(), suffix)
                            })
                            .collect::<Vec<_>>(),
                    );
                }
            }
        }
    }
    if found.len() == 1 {
        found.pop()
    } else {
        None
    }
}

/// Add a `todo!()` arm for each variant the match in block `block` leaves
/// out. `Ok(None)` when it is already complete or has a catch-all arm.
pub fn add_missing_arms(file: &str, text: &str, crate_files: &[(String, String)], fn_name: &str, block: usize) -> Result<Option<Transaction>, EditError> {
    let parsed = match parse(file, text) {
        Ok(p) => p,
        Err(e) => return Err(e),
    };
    let f = match find_fn(&parsed, fn_name) {
        Ok(f) => f,
        Err(e) => return Err(e),
    };
    let stmt = match blocks(f).get(block) {
        Some(s) => *s,
        None => return Err(EditError::NoSuchBlock { block }),
    };
    let m = match block_expr(stmt) {
        Some(syn::Expr::Match(m)) => m,
        _ => return Err(EditError::NotAnEnumMatch { block }),
    };
    // A catch-all arm (`_` or a binding) already covers the rest.
    if m.arms.iter().any(|a| matches!(&a.pat, syn::Pat::Wild(_) | syn::Pat::Ident(_))) {
        return Ok(None);
    }
    let mut prefix: Option<Vec<String>> = None;
    let mut handled: Vec<String> = Vec::new();
    for arm in &m.arms {
        let pats: Vec<&syn::Pat> = match &arm.pat {
            syn::Pat::Or(o) => o.cases.iter().collect(),
            p => vec![p],
        };
        for p in pats {
            match variant_of(p) {
                Some((pre, v)) => {
                    prefix = Some(pre);
                    handled.push(v);
                }
                None => return Err(EditError::NotAnEnumMatch { block }),
            }
        }
    }
    let prefix = match prefix {
        Some(p) => p,
        None => return Err(EditError::NotAnEnumMatch { block }),
    };
    let enum_name = prefix[prefix.len() - 1].clone();
    let variants = match enum_variants(crate_files, &enum_name) {
        Some(v) => v,
        None => return Err(EditError::NotAnEnumMatch { block }),
    };
    let names: Vec<&str> = variants.iter().map(|(n, _)| n.as_str()).collect();
    let handled_refs: Vec<&str> = handled.iter().map(String::as_str).collect();
    if match_is_complete(&names, &handled_refs) {
        return Ok(None);
    }
    // Indent like the first arm.
    let first_start = range(m.arms[0].pat.span()).start;
    let line_start = text[..first_start].rfind('\n').map_or(0, |i| i + 1);
    let indent: String = text[line_start..first_start].chars().take_while(|c| c.is_whitespace()).collect();
    let path = prefix.join("::");
    let mut insert = String::new();
    // The last arm needs a comma, right after its body, unless the body is a block.
    let mut comma_at: Option<usize> = None;
    if let Some(last) = m.arms.last() {
        if last.comma.is_none() && !matches!(&*last.body, syn::Expr::Block(_)) {
            comma_at = Some(range(last.body.span()).end);
        }
    }
    let text_owned: String = match comma_at {
        Some(c) => splice(text, c..c, ","),
        None => text.to_string(),
    };
    let shift = usize::from(comma_at.is_some());
    let original = text;
    let text = text_owned.as_str();
    let close = range(m.brace_token.span.close());
    let close = (close.start + shift)..(close.end + shift);
    let before_close = text[..close.start].trim_end_matches([' ', '\t']);
    let at = before_close.len();
    if !text[..at].ends_with('\n') {
        insert.push('\n');
    }
    for (v, suffix) in &variants {
        if !handled.iter().any(|h| h == v) {
            insert.push_str(&format!("{indent}{path}::{v}{suffix} => todo!(),\n"));
        }
    }
    // Keep the closing brace's own indentation.
    let brace_indent = &text[at..close.start];
    let after = format!("{}{}{}{}", &text[..at], insert, brace_indent, &text[close.start..]);
    Ok(Some(Transaction::new("Add missing arms", vec![FileEdit::new(file, Some(original), Some(&after))])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIB: &str = "pub(crate) fn heat(q: f64, area: f64) -> f64 { q * area }\npub(crate) fn count(n: usize) -> usize { n }\npub enum Shape { Circle(f64), Square { side: f64 }, Point }\n";

    fn crate_with(main: &str) -> Vec<(String, String)> {
        vec![("src/lib.rs".to_string(), LIB.to_string()), ("src/main_fn.rs".to_string(), main.to_string())]
    }

    fn ok<T, E: std::fmt::Debug>(r: Result<T, E>) -> T {
        match r {
            Ok(v) => v,
            Err(e) => panic!("unexpected error: {e:?}"),
        }
    }

    const MAIN: &str = "fn run(flux: f64, n: usize) -> f64 {\n    let a: f64 = 2.0;\n    let h = heat(1.0, a);\n    let b: f64 = h;\n    h\n}\n";

    #[test]
    fn call_arguments_get_ports_typed_from_the_callee() {
        let slots = ok(call_slots("src/main_fn.rs", MAIN, &crate_with(MAIN), "run"));
        assert_eq!(slots.len(), 2);
        assert_eq!(slots[0], Slot { block: 1, arg: 0, port: Port { name: "q".to_string(), ty: "f64".to_string() }, current: "1.0".to_string() });
        assert_eq!(slots[1].current, "a");
    }

    #[test]
    fn sources_are_parameters_and_annotated_lets() {
        let names: Vec<(String, usize)> = ok(sources("src/main_fn.rs", MAIN, "run")).into_iter().map(|s| (s.port.name, s.available_from)).collect();
        assert_eq!(names, [("flux".to_string(), 0), ("n".to_string(), 0), ("a".to_string(), 1), ("b".to_string(), 3)]);
        // `h` has no written type: never a source.
    }

    #[test]
    fn rewire_replaces_one_argument_and_nothing_else() {
        let tx = ok(rewire("src/main_fn.rs", MAIN, &crate_with(MAIN), "run", 1, 0, "flux"));
        let after = match &tx.edits[0].after {
            Some(t) => t.clone(),
            None => panic!("no text"),
        };
        assert_eq!(after, MAIN.replace("heat(1.0, a)", "heat(flux, a)"));
    }

    #[test]
    fn rewire_refuses_mismatched_types_without_converting() {
        match rewire("src/main_fn.rs", MAIN, &crate_with(MAIN), "run", 1, 0, "n") {
            Err(EditError::TypeMismatch { from_ty, to_ty }) => assert_eq!((from_ty.as_str(), to_ty.as_str()), ("usize", "f64")),
            other => panic!("expected a refusal, got {other:?}"),
        }
    }

    #[test]
    fn a_source_defined_after_the_block_is_refused() {
        assert_eq!(rewire("src/main_fn.rs", MAIN, &crate_with(MAIN), "run", 1, 0, "b"), Err(EditError::SourceAfterBlock { name: "b".to_string() }));
    }

    const MATCHING: &str = "fn area(s: Shape) -> f64 {\n    match s {\n        Shape::Circle(r) => r * r\n    }\n}\n";

    #[test]
    fn missing_variants_are_added_as_todo_arms() {
        let tx = match ok(add_missing_arms("src/main_fn.rs", MATCHING, &crate_with(MATCHING), "area", 0)) {
            Some(tx) => tx,
            None => panic!("arms should be added"),
        };
        let after = match &tx.edits[0].after {
            Some(t) => t.clone(),
            None => panic!("no text"),
        };
        assert_eq!(
            after,
            "fn area(s: Shape) -> f64 {\n    match s {\n        Shape::Circle(r) => r * r,\n        Shape::Square { .. } => todo!(),\n        Shape::Point => todo!(),\n    }\n}\n"
        );
        assert!(syn::parse_file(&after).is_ok());
        // Complete now: a second run plans nothing.
        assert_eq!(ok(add_missing_arms("src/main_fn.rs", &after, &crate_with(&after), "area", 0)), None);
    }

    #[test]
    fn a_complete_match_or_wildcard_is_left_alone() {
        let wild = "fn w(s: Shape) { match s { Shape::Point => {}, _ => {} } }";
        assert_eq!(ok(add_missing_arms("src/main_fn.rs", wild, &crate_with(wild), "w", 0)), None);
        let not_enum = "fn x(v: u8) { match v { 1 => {} } }";
        assert_eq!(add_missing_arms("src/main_fn.rs", not_enum, &crate_with(not_enum), "x", 0), Err(EditError::NotAnEnumMatch { block: 0 }));
    }

    #[test]
    fn a_block_is_added_as_one_line_and_never_after_the_value() {
        let src = "fn g(a: f64, b: f64) -> f64 { a + b }\npub fn f(x: f64) -> f64 {\n    let v: f64 = x;\n    v\n}\n";
        let files = vec![("a.rs".to_string(), src.to_string())];
        let added = |after, template: Template| match insert_block("a.rs", src, &files, "f", after, &template) {
            Ok(tx) => {
                let mut set = kovan_core::source_transaction::SourceSet::new();
                set.insert("a.rs", src);
                match kovan_core::source_transaction::apply(&mut set, &tx) {
                    Ok(_) => set.read("a.rs").unwrap_or_default().to_string(),
                    Err(e) => panic!("{e:?}"),
                }
            }
            Err(e) => panic!("{e:?}"),
        };
        let call = added(Some(0), Template::Call("g".to_string()));
        assert_eq!(call, src.replace("    v\n", "    let g_result: f64 = g(todo!(), todo!());\n    v\n"));
        // Dropping on the value, or on nothing, still goes before it.
        for after in [Some(1), None] {
            assert_eq!(added(after, Template::Let), src.replace("    v\n", "    let value: f64 = todo!();\n    v\n"));
        }
        assert!(added(None, Template::For).contains("for i in 0..todo!() {}\n    v"));
        assert!(matches!(insert_block("a.rs", src, &files, "f", Some(9), &Template::If), Err(EditError::NoSuchBlock { .. })));
    }
}
