//! The methods a value on the canvas offers (gh:#2179).
//!
//! Read from the crate's own `impl` blocks, so only this crate's structs and
//! enums have them. A method from a trait is listed when the crate writes the
//! `impl` and the method body itself.

use quote::ToTokens;

use super::canvas_flow::Flow;

/// One method that takes `self`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Method {
    pub name: String,
    /// `&self`, `&mut self` or `self`.
    pub receiver: String,
    pub params: Vec<(String, String)>,
    /// The return type, `None` for `()`.
    pub ret: Option<String>,
    /// Whether `ret` can be written outside the `impl`.
    pub nameable: bool,
}

impl Method {
    /// How the menu shows it.
    pub fn label(&self) -> String {
        let params: Vec<String> = std::iter::once(self.receiver.clone()).chain(self.params.iter().map(|(n, t)| format!("{n}: {t}"))).collect();
        let ret = self.ret.as_ref().map(|r| format!(" -> {r}")).unwrap_or_default();
        format!("{}({}){ret}", self.name, params.join(", "))
    }

    /// The statement calling it on `on`, arguments left as `todo!()`.
    pub fn call(&self, on: &str) -> String {
        let args = vec!["todo!()"; self.params.len()].join(", ");
        let call = format!("{on}.{}({args})", self.name);
        match &self.ret {
            None => format!("{call};"),
            Some(ty) => {
                let bound = if self.name == on { format!("{on}_value") } else { self.name.clone() };
                match self.nameable {
                    true => format!("let {bound}: {ty} = {call};"),
                    false => format!("let {bound} = {call};"),
                }
            }
        }
    }
}

/// A type as written, spaces between tokens removed where Rust writes none.
fn written(ty: &syn::Type) -> String {
    let mut s = ty.to_token_stream().to_string();
    for (from, to) in [(" :: ", "::"), (" < ", "<"), (" <", "<"), ("< ", "<"), (" >", ">"), (" ,", ","), ("& ", "&"), ("( ", "("), (" )", ")"), ("[ ", "["), (" ]", "]"), (" ;", ";")] {
        s = s.replace(from, to);
    }
    s
}

/// The type behind any `&`, by its last path name.
fn base(ty: &syn::Type) -> Option<String> {
    match ty {
        syn::Type::Reference(r) => base(&r.elem),
        syn::Type::Paren(p) => base(&p.elem),
        syn::Type::Path(p) => p.path.segments.last().map(|s| s.ident.to_string()),
        _ => None,
    }
}

fn walk<'a>(items: &'a [syn::Item], out: &mut Vec<&'a syn::ItemImpl>) {
    for item in items {
        match item {
            syn::Item::Impl(i) => out.push(i),
            syn::Item::Mod(m) => {
                if let Some((_, inner)) = &m.content {
                    walk(inner, out);
                }
            }
            _ => {}
        }
    }
}

/// Whether `text` names any of `words` as a whole word.
fn mentions(text: &str, words: &[String]) -> bool {
    text.split(|c: char| !(c.is_alphanumeric() || c == '_')).any(|w| words.iter().any(|p| p == w))
}

/// Every associated function of `ty` written in the crate, with whether it
/// takes `self`.
fn functions_of(files: &[(String, String)], ty: &str) -> Vec<(bool, Method)> {
    let mut out: Vec<(bool, Method)> = Vec::new();
    for (path, text) in files {
        if !path.ends_with(".rs") {
            continue;
        }
        let parsed = match syn::parse_file(text) {
            Ok(f) => f,
            Err(_) => continue,
        };
        let mut impls = Vec::new();
        walk(&parsed.items, &mut impls);
        for block in impls.into_iter().filter(|i| base(&i.self_ty).as_deref() == Some(ty)) {
            let outer: Vec<String> = block.generics.type_params().map(|p| p.ident.to_string()).collect();
            for item in &block.items {
                let f = match item {
                    syn::ImplItem::Fn(f) => f,
                    _ => continue,
                };
                let receiver = f.sig.receiver().map(|r| {
                    let amp = if r.reference.is_some() { "&" } else { "" };
                    let mutable = if r.reference.is_some() && r.mutability.is_some() { "mut " } else { "" };
                    format!("{amp}{mutable}self")
                });
                let params = f
                    .sig
                    .inputs
                    .iter()
                    .filter_map(|a| match a {
                        syn::FnArg::Typed(t) => Some((t.pat.to_token_stream().to_string(), written(&t.ty))),
                        syn::FnArg::Receiver(_) => None,
                    })
                    .collect();
                let ret = match &f.sig.output {
                    syn::ReturnType::Type(_, t) => Some(written(t)).filter(|r| r != "()"),
                    syn::ReturnType::Default => None,
                };
                let mut generic = outer.clone();
                generic.extend(f.sig.generics.type_params().map(|p| p.ident.to_string()));
                let ret = ret.map(|r| if r == "Self" { ty.to_string() } else { r });
                let nameable = ret.as_deref().is_some_and(|r| !mentions(r, &generic) && !mentions(r, &["Self".to_string()]) && !r.contains("impl ") && !r.contains('&'));
                out.push((receiver.is_some(), Method { name: f.sig.ident.to_string(), receiver: receiver.unwrap_or_default(), params, ret, nameable }));
            }
        }
    }
    out
}

/// The methods of the crate's type `ty`, by name.
pub fn methods_of(files: &[(String, String)], ty: &str) -> Vec<Method> {
    let mut out: Vec<Method> = functions_of(files, ty).into_iter().filter(|(takes_self, _)| *takes_self).map(|(_, m)| m).collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out.dedup_by(|a, b| a.name == b.name);
    out
}

/// The variable block `node` defines and the crate type behind it: from its
/// written type, else from a struct literal or a constructor returning the
/// type. `None` when it is not known for sure.
pub fn value_type(files: &[(String, String)], text: &str, flow: &Flow, node: usize) -> Option<(String, String)> {
    let n = flow.nodes.get(node)?;
    let on = n.binds.clone()?;
    // A parameter's type is its port's caption.
    let annotated = n.binds_ty.clone().or_else(|| n.span.is_empty().then(|| n.subtitle.clone()));
    if let Some(ty) = annotated {
        return syn::parse_str::<syn::Type>(&ty).ok().and_then(|t| base(&t)).map(|t| (on, t));
    }
    let statement = syn::parse_str::<syn::Stmt>(text.get(n.span.clone())?).ok()?;
    let init = match &statement {
        syn::Stmt::Local(l) => &l.init.as_ref()?.expr,
        _ => return None,
    };
    match init.as_ref() {
        syn::Expr::Struct(s) => s.path.segments.last().map(|p| (on, p.ident.to_string())),
        syn::Expr::Call(c) => {
            let path = match c.func.as_ref() {
                syn::Expr::Path(p) => &p.path,
                _ => return None,
            };
            let mut back = path.segments.iter().rev();
            let (name, ty) = (back.next()?.ident.to_string(), back.next()?.ident.to_string());
            let built = functions_of(files, &ty).into_iter().any(|(takes_self, m)| !takes_self && m.name == name && m.ret.as_deref() == Some(ty.as_str()));
            built.then_some((on, ty))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::canvas_edit::{insert_at, Template};
    use crate::project::canvas_flow::{context_of, flow};

    const LIB: &str = "pub struct Cell { v: f64 }\nimpl Cell {\n    pub fn new(v: f64) -> Self { Cell { v } }\n    pub fn volume(&self) -> f64 { self.v }\n    pub fn grow(&mut self, by: f64) { self.v += by; }\n}\npub fn f(a: &mut Cell) {\n    let c = Cell::new(1.0);\n    let d: Cell = Cell { v: 2.0 };\n    let n = 3.0;\n}\n";

    #[test]
    fn a_struct_value_offers_its_methods_as_blocks() {
        let files = vec![("src/lib.rs".to_string(), LIB.to_string())];
        let drawn = match flow(LIB, "f", &context_of(&files)) {
            Ok(f) => f,
            Err(e) => panic!("{e:?}"),
        };
        let of = |name: &str| (0..drawn.nodes.len()).find(|i| drawn.nodes[*i].binds.as_deref() == Some(name)).and_then(|i| value_type(&files, LIB, &drawn, i));
        let cell = |on: &str| Some((on.to_string(), "Cell".to_string()));
        assert_eq!(of("a"), cell("a"), "a reference parameter");
        assert_eq!(of("c"), cell("c"), "a constructor");
        assert_eq!(of("d"), cell("d"), "a written type");
        assert_eq!(of("n"), None);

        let found = methods_of(&files, "Cell");
        assert_eq!(found.iter().map(Method::label).collect::<Vec<_>>(), ["grow(&mut self, by: f64)", "volume(&self) -> f64"]);
        assert_eq!(found[0].call("a"), "a.grow(todo!());");
        assert_eq!(found[1].call("c"), "let volume: f64 = c.volume();");
        let tx = match insert_at("src/lib.rs", LIB, &files, &drawn, drawn.append, &Template::Line(found[1].call("c"))) {
            Ok(t) => t,
            Err(e) => panic!("{e:?}"),
        };
        let after = tx.edits.first().and_then(|e| e.after.clone()).unwrap_or_default();
        assert!(after.contains("let n = 3.0;\n    let volume: f64 = c.volume();\n}"), "{after}");
    }
}
