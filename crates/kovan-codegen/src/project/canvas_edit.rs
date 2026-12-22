//! Edits from the canvas, as targeted source changes (gh:#2179).
//!
//! Each edit is pure, touches only the bytes it changes, and returns a
//! [`Transaction`] for [`super::session::CodegenSession::apply`], so either
//! editor can undo it. Nothing is ever converted: a wire joins identical
//! types through [`super::drag_drop::connect`] or is refused (ADR 02).
//!
//! What can change, and where, is read from [`super::canvas_flow`]: an
//! operand's bytes, a statement's insertion point, a match's missing arms.
//! The functions that take a top-level statement number are thin forms of
//! the same edits.

use kovan_core::source_transaction::{FileEdit, Transaction};

use super::canvas_flow::{context_of, flow, Anchor, Context, Flow, MissingArms, Node, NodeKind, Operand};
use super::canvas_model::GraphError;
use super::drag_drop::Port;
use super::std_gate::{gate_function, Needs};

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

fn drawn(file: &str, text: &str, ctx: &Context, fn_name: &str) -> Result<Flow, EditError> {
    match flow(text, fn_name, ctx) {
        Ok(f) => Ok(f),
        Err(GraphError::Parse(message)) => Err(EditError::Parse { file: file.to_string(), message }),
        Err(GraphError::NotFound { name }) => Err(EditError::FunctionNotFound { name }),
    }
}

fn splice(text: &str, at: std::ops::Range<usize>, with: &str) -> String {
    let mut out = String::with_capacity(text.len() + with.len());
    out.push_str(&text[..at.start]);
    out.push_str(with);
    out.push_str(&text[at.end..]);
    out
}

/// The transaction replacing `text` with `after`, refused if `after` no
/// longer parses.
fn planned(file: &str, text: &str, after: &str, label: &str) -> Result<Transaction, EditError> {
    match syn::parse_file(after) {
        Ok(_) => Ok(Transaction::new(label, vec![FileEdit::new(file, Some(text), Some(after))])),
        Err(e) => Err(EditError::Parse { file: file.to_string(), message: e.to_string() }),
    }
}

/// `tx`, an edit of one file, with `fn_name` there also gated when the
/// result needs `std`; still one change to undo.
pub fn with_gate(tx: Transaction, fn_name: &str, needs: &Needs) -> Transaction {
    let edit = match tx.edits.as_slice() {
        [edit] => edit,
        _ => return tx,
    };
    match edit.after.as_deref().and_then(|after| gate_function(after, fn_name, needs)) {
        Some(gated) => Transaction::new("Add block (needs std)", vec![FileEdit::new(&edit.path, edit.before.as_deref(), Some(&gated))]),
        None => tx,
    }
}

/// Feed `operand` from the variable `source`, one of its choices.
pub fn set_operand(file: &str, text: &str, operand: &Operand, source: &str) -> Result<Transaction, EditError> {
    if !operand.choices.iter().any(|c| c == source) {
        return Err(EditError::UnknownSource { name: source.to_string() });
    }
    planned(file, text, &splice(text, operand.span.clone(), source), "Wire")
}

/// The top-level call node of statement `block`.
fn call_node(flow: &Flow, block: usize) -> Option<&Node> {
    flow.nodes.iter().find(|n| n.parent.is_none() && n.block == Some(block) && n.subtitle == "ƒ this crate")
}

/// Every argument slot of the call blocks in `fn_name`.
pub fn call_slots(file: &str, text: &str, crate_files: &[(String, String)], fn_name: &str) -> Result<Vec<Slot>, EditError> {
    let drawn = match drawn(file, text, &context_of(crate_files), fn_name) {
        Ok(f) => f,
        Err(e) => return Err(e),
    };
    let mut slots = Vec::new();
    for node in drawn.nodes.iter().filter(|n| n.parent.is_none() && n.subtitle == "ƒ this crate") {
        let block = match node.block {
            Some(b) => b,
            None => continue,
        };
        for (arg, (name, operand)) in node.inputs.iter().zip(&node.operands).enumerate() {
            if let Some(o) = operand {
                slots.push(Slot { block, arg, port: Port { name: name.clone(), ty: o.ty.clone() }, current: o.text.clone() });
            }
        }
    }
    Ok(slots)
}

/// Every wire source at the top level of `fn_name`: its parameters, and its
/// annotated `let`s.
pub fn sources(file: &str, text: &str, fn_name: &str) -> Result<Vec<Source>, EditError> {
    let drawn = match drawn(file, text, &Context::default(), fn_name) {
        Ok(f) => f,
        Err(e) => return Err(e),
    };
    Ok(drawn
        .nodes
        .iter()
        .filter(|n| n.parent.is_none())
        .filter_map(|n| {
            let available_from = match n.kind {
                NodeKind::Param => 0,
                _ => n.block? + 1,
            };
            Some(Source { port: Port { name: n.binds.clone()?, ty: n.binds_ty.clone()? }, available_from })
        })
        .collect())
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
    let flow = match drawn(file, text, &context_of(crate_files), fn_name) {
        Ok(f) => f,
        Err(e) => return Err(e),
    };
    let operand = match call_node(&flow, block).and_then(|n| n.operands.get(arg)).and_then(Option::as_ref) {
        Some(o) => o,
        None => return Err(EditError::NoSuchSlot { block, arg }),
    };
    if operand.choices.iter().any(|c| c == source) {
        return set_operand(file, text, operand, source);
    }
    // Say why it is not offered.
    let all = match sources(file, text, fn_name) {
        Ok(all) => all,
        Err(e) => return Err(e),
    };
    Err(match all.into_iter().find(|s| s.port.name == source) {
        Some(s) if s.available_from > block => EditError::SourceAfterBlock { name: source.to_string() },
        Some(s) => EditError::TypeMismatch { from_ty: s.port.ty, to_ty: operand.ty.clone() },
        None => EditError::UnknownSource { name: source.to_string() },
    })
}

/// Add a `todo!()` arm for each missing pattern, just inside the match's
/// closing brace, with a comma after the arm before if it needs one.
pub fn add_arms(file: &str, text: &str, missing: &MissingArms) -> Result<Transaction, EditError> {
    let close = missing.span.end.saturating_sub(1);
    let line_start = |at: usize| text[..at].rfind('\n').map_or(0, |i| i + 1);
    let indent_at = |at: usize| text[line_start(at)..].chars().take_while(|c| *c == ' ' || *c == '\t').collect::<String>();
    let base = indent_at(missing.span.start);
    let inner = format!("{base}    ");
    let before = text[..close].trim_end();
    // The last arm ends with a comma or a block; a bare expression needs one.
    let comma = if before.ends_with(',') || before.ends_with('{') || before.ends_with('}') { "" } else { "," };
    let arms: String = missing.patterns.iter().map(|p| format!("{inner}{p} => todo!(),\n")).collect();
    let multiline = text[before.len()..close].contains('\n');
    let lead = if multiline { "\n" } else { "\n" };
    let after = splice(text, before.len()..close, &format!("{comma}{lead}{arms}{base}"));
    planned(file, text, &after, "Add match arms")
}

/// Add a `todo!()` arm for each variant the match in block `block` leaves
/// out. `Ok(None)` when it is already complete or has a catch-all arm.
pub fn add_missing_arms(file: &str, text: &str, crate_files: &[(String, String)], fn_name: &str, block: usize) -> Result<Option<Transaction>, EditError> {
    let flow = match drawn(file, text, &context_of(crate_files), fn_name) {
        Ok(f) => f,
        Err(e) => return Err(e),
    };
    let node = match flow.nodes.iter().find(|n| n.parent.is_none() && n.block == Some(block)) {
        Some(n) => n,
        None => return Err(EditError::NoSuchBlock { block }),
    };
    if let Some(missing) = &node.missing {
        return add_arms(file, text, missing).map(Some);
    }
    // Complete, or caught by `_`, only if the crate knows the enum.
    let known = node.subtitle == "match" && node.arms.iter().any(|a| a.label.contains("::"));
    if known {
        Ok(None)
    } else {
        Err(EditError::NotAnEnumMatch { block })
    }
}

/// A block the user can add. Each becomes one statement with `todo!()`
/// where a value is still to be chosen, so the file keeps compiling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Template {
    Let,
    /// `let value: T = todo!() ⊕ todo!();` for `+`, `-`, `*` or `/`.
    Arithmetic(char),
    If,
    For,
    While,
    Loop,
    Return,
    /// A call, by the path to write (`decay` or `crate::kinetics::decay`).
    Call(String),
    /// `match` on the variable `on` of the crate enum `of`, an arm each.
    Match { on: String, of: String },
    /// A statement already written, such as a method call.
    Line(String),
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

/// The written return type of the one function `name` in the crate, and
/// its parameter count.
fn callee(crate_files: &[(String, String)], name: &str) -> Option<(usize, Option<String>)> {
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
                        syn::ReturnType::Type(_, ty) => source.get(syn::spanned::Spanned::span(&**ty).byte_range()).map(str::to_string),
                        syn::ReturnType::Default => None,
                    };
                    found.push((g.sig.inputs.len(), output));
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

/// The statement `template` stands for, as lines without indentation.
fn statement_of(template: &Template, text: &str, drawn: &Flow, crate_files: &[(String, String)]) -> Result<Vec<String>, EditError> {
    let one = |s: String| Ok(vec![s]);
    match template {
        Template::Let => {
            let ty = drawn.result_ty.clone().unwrap_or_else(|| "f64".to_string());
            one(format!("let {}: {ty} = todo!();", fresh_name(text, "value")))
        }
        Template::Arithmetic(op) => {
            // Operand and result share a type only for plain numbers.
            let ty = drawn.result_ty.clone().filter(|t| t == "f32" || t.starts_with('i') || t.starts_with('u')).unwrap_or_else(|| "f64".to_string());
            one(format!("let {}: {ty} = todo!() {op} todo!();", fresh_name(text, "value")))
        }
        Template::If => one("if todo!() {}".to_string()),
        Template::For => one(format!("for {} in 0..todo!() {{}}", fresh_name(text, "i"))),
        Template::While => one("while todo!() {}".to_string()),
        Template::Loop => Ok(vec!["loop {".to_string(), "    break;".to_string(), "}".to_string()]),
        Template::Return => one("return todo!();".to_string()),
        Template::Line(statement) => one(statement.clone()),
        Template::Call(path) => {
            let name = path.rsplit("::").next().unwrap_or(path);
            let (args, output) = match callee(crate_files, name) {
                Some(found) => found,
                None => return Err(EditError::FunctionNotFound { name: name.to_string() }),
            };
            let args = vec!["todo!()"; args].join(", ");
            one(match output {
                Some(ty) => format!("let {}: {ty} = {path}({args});", fresh_name(text, &format!("{name}_result"))),
                None => format!("{path}({args});"),
            })
        }
        Template::Match { on, of } => {
            let variants = match context_of(crate_files).enums.get(of) {
                Some(v) => v.clone(),
                None => return Err(EditError::UnknownSource { name: of.clone() }),
            };
            let mut lines = vec![format!("match {on} {{")];
            lines.extend(variants.iter().map(|(v, suffix)| format!("    {of}::{v}{suffix} => todo!(),")));
            lines.push("}".to_string());
            Ok(lines)
        }
    }
}

/// Add `template` at `anchor` (from `drawn`, the diagram of this very
/// `text`), on its own lines.
pub fn insert_at(file: &str, text: &str, crate_files: &[(String, String)], drawn: &Flow, anchor: Anchor, template: &Template) -> Result<Transaction, EditError> {
    let lines = match statement_of(template, text, drawn, crate_files) {
        Ok(l) => l,
        Err(e) => return Err(e),
    };
    let line_start = |at: usize| text[..at].rfind('\n').map_or(0, |i| i + 1);
    let indent_at = |at: usize| text[line_start(at)..].chars().take_while(|c| *c == ' ' || *c == '\t').collect::<String>();
    let indented = |indent: &str| lines.iter().map(|l| format!("{indent}{l}\n")).collect::<String>();
    let after = match anchor {
        Anchor::Before(at) => {
            let lead = &text[line_start(at)..at];
            if lead.trim().is_empty() {
                splice(text, line_start(at)..line_start(at), &indented(lead))
            } else {
                splice(text, at..at, &format!("{} ", lines.join(" ")))
            }
        }
        Anchor::End(end) => {
            let close = end.saturating_sub(1);
            let inner = format!("{}    ", indent_at(close));
            if text[line_start(close)..close].trim().is_empty() {
                splice(text, line_start(close)..line_start(close), &indented(&inner))
            } else {
                splice(text, close..close, &format!("\n{}{}", indented(&inner), indent_at(close)))
            }
        }
    };
    planned(file, text, &after, "Add block")
}

/// [`insert_at`] after top-level statement `after`, or at the end of the
/// body.
pub fn insert_block(
    file: &str,
    text: &str,
    crate_files: &[(String, String)],
    fn_name: &str,
    after: Option<usize>,
    template: &Template,
) -> Result<Transaction, EditError> {
    let flow = match drawn(file, text, &context_of(crate_files), fn_name) {
        Ok(f) => f,
        Err(e) => return Err(e),
    };
    let anchor = match after {
        Some(k) if k >= flow.statements => return Err(EditError::NoSuchBlock { block: k }),
        // A bare variable at the end draws no node: add before it.
        Some(k) => flow.nodes.iter().find(|n| n.parent.is_none() && n.block == Some(k)).and_then(|n| n.insert_after).unwrap_or(flow.append),
        None => flow.append,
    };
    insert_at(file, text, crate_files, &flow, anchor, template)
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
    fn a_block_can_be_added_inside_an_arm() {
        let src = "fn f(x: f64) -> f64 {\n    let mut y: f64 = x;\n    if x > 0.0 {\n        y += 1.0;\n    } else {\n    }\n    y\n}\n";
        let ctx = context_of(&[]);
        let drawn = ok(flow(src, "f", &ctx));
        let branch = match drawn.nodes.iter().find(|n| n.title.starts_with("if ")) {
            Some(n) => n,
            None => panic!("no if"),
        };
        let add = |anchor: Anchor| match &ok(insert_at("a.rs", src, &[], &drawn, anchor, &Template::Return)).edits[0].after {
            Some(t) => t.clone(),
            None => panic!("no text"),
        };
        let (then, other) = match (branch.arms[0].append, branch.arms[1].append) {
            (Some(a), Some(b)) => (a, b),
            _ => panic!("arms take blocks"),
        };
        assert_eq!(add(then), src.replace("y += 1.0;\n", "y += 1.0;\n        return todo!();\n"));
        assert_eq!(add(other), src.replace("    } else {\n    }", "    } else {\n        return todo!();\n    }"));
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
