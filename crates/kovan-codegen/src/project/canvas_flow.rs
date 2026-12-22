//! One function as a data-flow diagram (gh:#2179): parameters and blocks as
//! nodes, **variables as wires**, and `if`, `match`, `for`, `while` and
//! `loop` as containers with a region per arm (ADR 02), laid out left to
//! right.
//!
//! Pure: the app only draws what this returns. Nothing is stored and the
//! source is not touched; layout is presentation, not program semantics.
//! Every place an edit can change carries its own byte span, so
//! [`super::canvas_edit`] splices exactly that and nothing else, at any
//! depth. A wire runs from the node that last defined a variable to each
//! node that reads it; reads are found by scanning tokens for names in
//! scope, so a name used only inside a format string is not seen. Types are
//! the ones written (parameters, `let` annotations, callee signatures); a
//! variable without one is wired but cannot be rewired (that needs LSP).
//! Block layout follows Xcos's left-to-right diagrams (idea only; no Scilab
//! code is used).

use std::collections::HashMap;
use std::ops::Range;

use proc_macro2::{TokenStream, TokenTree};
use quote::ToTokens;
use syn::spanned::Spanned;

use super::canvas_model::{construct_of, GraphError};
use super::drag_drop::{connect, match_is_complete, support, Construct, Port, Support};
use super::std_gate::{is_gated, needs_std, std_imports, Needs};

pub const PARAM_W: f32 = 130.0;
pub const PARAM_H: f32 = 44.0;
pub const BLOCK_W: f32 = 200.0;
pub const COL_GAP: f32 = 72.0;
pub const ROW_GAP: f32 = 36.0;
/// Height of a block's title area; input ports start below it.
pub const HEAD_H: f32 = 56.0;
pub const PORT_STEP: f32 = 24.0;
/// Inner margin of a container, and the height of an arm's label.
pub const PAD: f32 = 16.0;
pub const ARM_HEAD: f32 = 22.0;
const EMPTY_ARM_H: f32 = 30.0;

/// The top-level functions of one file, with their parameter ports, and its
/// enums with each variant's pattern suffix.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileItems {
    pub fns: Vec<(String, Vec<Port>)>,
    pub enums: Vec<(String, Vec<(String, &'static str)>)>,
    /// The functions under `#[cfg(feature = "std")]`.
    pub gated: Vec<String>,
}

/// What the crate defines that can be named without ambiguity.
#[derive(Debug, Clone, Default)]
pub struct Context {
    pub fns: HashMap<String, Vec<Port>>,
    pub enums: HashMap<String, Vec<(String, &'static str)>>,
    /// What makes code need `std`; the caller adds the manifest's crates.
    pub std: Needs,
}

/// An input that can be fed from another value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Operand {
    /// The written type an incoming value must have.
    pub ty: String,
    /// The bytes a new source replaces, and what they say now.
    pub span: Range<usize>,
    pub text: String,
    /// Same-typed variables in scope here, in order of definition.
    pub choices: Vec<String>,
}

/// Where a new statement goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Anchor {
    /// Before the statement starting at this byte.
    Before(usize),
    /// Just inside the closing brace ending at this byte (exclusive).
    End(usize),
}

/// The `match` arms still to be written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingArms {
    /// The whole match expression's bytes.
    pub span: Range<usize>,
    /// The arm patterns to add.
    pub patterns: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    Param,
    Block,
    /// `if`, `match` or a loop: holds the nodes of its arms.
    Container,
    Result,
}

/// One region of a container.
#[derive(Debug, Clone, PartialEq)]
pub struct Arm {
    pub label: String,
    /// Where a statement added to this arm goes; `None` when the arm is a
    /// bare expression.
    pub append: Option<Anchor>,
    /// Position and size relative to the container.
    pub y: f32,
    pub h: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub kind: NodeKind,
    pub title: String,
    /// What the block is, or a port's type.
    pub subtitle: String,
    /// Input port names.
    pub inputs: Vec<String>,
    /// Parallel to `inputs`; `None` where the port cannot be rewired.
    pub operands: Vec<Option<Operand>>,
    pub support: Support,
    /// 0-based source lines, for highlighting; empty for ports.
    pub lines: Range<usize>,
    /// The bytes of the statement this node draws; empty for ports.
    pub span: Range<usize>,
    /// The top-level statement this node draws.
    pub block: Option<usize>,
    /// The variable this node defines, if it defines exactly one, its
    /// written type, and whether it is `mut` or `&mut`.
    pub binds: Option<String>,
    pub binds_ty: Option<String>,
    pub mutable: bool,
    pub parent: Option<usize>,
    /// Which of the parent's arms holds this node.
    pub arm: usize,
    pub arms: Vec<Arm>,
    pub warnings: Vec<String>,
    /// What in this statement needs `std`.
    pub std: Option<String>,
    pub missing: Option<MissingArms>,
    /// Where a statement added after this one goes.
    pub insert_after: Option<Anchor>,
    pub col: usize,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edge {
    pub from: usize,
    pub to: usize,
    /// Index into the target's `inputs`.
    pub port: usize,
    /// The variable carried; empty for an unnamed value.
    pub label: String,
    /// The value may be changed through this binding.
    pub mutable: bool,
    /// The value's written type no longer matches the input's.
    pub broken: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Flow {
    pub name: String,
    pub signature: String,
    /// The function's written return type.
    pub result_ty: Option<String>,
    /// Where a statement added at the end of the body goes.
    pub append: Anchor,
    /// How many top-level statements the body has.
    pub statements: usize,
    /// What in the function needs `std`.
    pub std: Option<String>,
    /// The function is under `#[cfg(feature = "std")]`.
    pub gated: bool,
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
}

fn short(s: &str, n: usize) -> String {
    let one: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > n {
        format!("{}…", one.chars().take(n - 1).collect::<String>())
    } else {
        one
    }
}

/// The source text of `node`, on one line, truncated.
fn source(text: &str, node: &impl Spanned, n: usize) -> String {
    short(text.get(node.span().byte_range()).unwrap_or(""), n)
}

fn lines_of(node: &impl Spanned) -> Range<usize> {
    let span = node.span();
    span.start().line.saturating_sub(1)..span.end().line
}

fn tokens(t: &impl ToTokens) -> String {
    t.to_token_stream().to_string()
}

/// A written type without the token spacing, for display.
pub fn pretty_type(ty: &str) -> String {
    ty.replace(" :: ", "::").replace(" < ", "<").replace(" >", ">").replace("& ", "&")
}

fn is_number(ty: &str) -> bool {
    ["f32", "f64", "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize"].contains(&ty)
}

/// The functions and enums one file defines; none if it does not parse.
pub fn file_items(text: &str) -> FileItems {
    let mut out = FileItems::default();
    let file = match syn::parse_file(text) {
        Ok(f) => f,
        Err(_) => return out,
    };
    for item in &file.items {
        match item {
            syn::Item::Fn(f) => {
                let params = f
                    .sig
                    .inputs
                    .iter()
                    .map(|a| match a {
                        syn::FnArg::Typed(t) => Port { name: tokens(&t.pat), ty: tokens(&t.ty) },
                        syn::FnArg::Receiver(r) => Port { name: "self".to_string(), ty: tokens(&r.ty) },
                    })
                    .collect();
                out.fns.push((f.sig.ident.to_string(), params));
                if is_gated(&f.attrs) {
                    out.gated.push(f.sig.ident.to_string());
                }
            }
            syn::Item::Enum(e) => {
                let variants = e
                    .variants
                    .iter()
                    .map(|v| {
                        let suffix = match v.fields {
                            syn::Fields::Unit => "",
                            syn::Fields::Unnamed(_) => "(..)",
                            syn::Fields::Named(_) => " { .. }",
                        };
                        (v.ident.to_string(), suffix)
                    })
                    .collect();
                out.enums.push((e.ident.to_string(), variants));
            }
            _ => {}
        }
    }
    out
}

fn unique<T: Clone>(items: impl Iterator<Item = (String, T)>) -> HashMap<String, T> {
    let mut out = HashMap::new();
    let mut twice = Vec::new();
    for (name, value) in items {
        if out.insert(name.clone(), value).is_some() {
            twice.push(name);
        }
    }
    for name in twice {
        out.remove(&name);
    }
    out
}

/// The items of all files, leaving out any name defined twice.
pub fn merge_items<'a>(files: impl Iterator<Item = &'a FileItems> + Clone) -> Context {
    Context {
        fns: unique(files.clone().flat_map(|f| f.fns.iter().cloned())),
        enums: unique(files.clone().flat_map(|f| f.enums.iter().cloned())),
        std: Needs { crates: Vec::new(), gated: files.flat_map(|f| f.gated.iter().cloned()).collect() },
    }
}

/// [`merge_items`] over `(path, text)` files.
pub fn context_of(files: &[(String, String)]) -> Context {
    let each: Vec<FileItems> = files.iter().map(|(_, text)| file_items(text)).collect();
    merge_items(each.iter())
}

/// A variable in scope.
#[derive(Debug, Clone)]
struct Binding {
    node: usize,
    ty: Option<String>,
    mutable: bool,
    /// Order of definition, for stable drop-downs.
    at: usize,
}

type Scope = HashMap<String, Binding>;

/// What scanning an expression found.
#[derive(Default)]
struct Found {
    /// Each variable use, with its bytes; `None` when it is also assigned.
    reads: Vec<(String, Option<Range<usize>>)>,
    writes: Vec<String>,
    /// `todo!()` placeholders.
    holes: Vec<Range<usize>>,
}

/// Names from `scope` that `stream` reads and assigns to.
fn scan(stream: TokenStream, scope: &Scope, found: &mut Found) {
    let tts: Vec<TokenTree> = stream.into_iter().collect();
    let punct = |i: usize| match tts.get(i) {
        Some(TokenTree::Punct(p)) => Some(p.as_char()),
        _ => None,
    };
    let mut skip = 0;
    for (i, tt) in tts.iter().enumerate() {
        if skip > 0 {
            skip -= 1;
            continue;
        }
        match tt {
            TokenTree::Group(g) => scan(g.stream(), scope, found),
            TokenTree::Ident(id) => {
                let name = id.to_string();
                if name == "todo" && punct(i + 1) == Some('!') {
                    if let Some(TokenTree::Group(g)) = tts.get(i + 2) {
                        found.holes.push(id.span().byte_range().start..g.span().byte_range().end);
                        skip = 2;
                        continue;
                    }
                }
                if !scope.contains_key(&name) {
                    continue;
                }
                // `.name` is a field or method; `..name` is a range end.
                let field = i >= 1 && punct(i - 1) == Some('.') && !(i >= 2 && punct(i - 2) == Some('.'));
                // `name::` is a path; `name:` is a struct field key.
                if field || punct(i + 1) == Some(':') {
                    continue;
                }
                let assigned = match punct(i + 1) {
                    Some('=') => punct(i + 2) != Some('='),
                    Some('+' | '-' | '*' | '/' | '%' | '&' | '|' | '^') => punct(i + 2) == Some('='),
                    _ => false,
                };
                if assigned && !found.writes.contains(&name) {
                    found.writes.push(name.clone());
                }
                // A plain `name = ..` does not read the old value.
                let overwrite = assigned && punct(i + 1) == Some('=');
                if !overwrite {
                    found.reads.push((name, (!assigned).then(|| id.span().byte_range())));
                }
            }
            TokenTree::Punct(_) | TokenTree::Literal(_) => {}
        }
    }
}

fn pattern_names(pat: &syn::Pat, out: &mut Vec<(String, bool)>) {
    match pat {
        syn::Pat::Ident(i) => out.push((i.ident.to_string(), i.mutability.is_some())),
        syn::Pat::Type(t) => pattern_names(&t.pat, out),
        syn::Pat::Tuple(t) => t.elems.iter().for_each(|p| pattern_names(p, out)),
        syn::Pat::TupleStruct(t) => t.elems.iter().for_each(|p| pattern_names(p, out)),
        syn::Pat::Struct(s) => s.fields.iter().for_each(|f| pattern_names(&f.pat, out)),
        syn::Pat::Reference(r) => pattern_names(&r.pat, out),
        _ => {}
    }
}

/// The expression under parentheses and references, if it is a control
/// construct drawn as a container.
fn container_of(expr: &syn::Expr) -> Option<&syn::Expr> {
    match expr {
        syn::Expr::If(_) | syn::Expr::Match(_) | syn::Expr::ForLoop(_) | syn::Expr::While(_) | syn::Expr::Loop(_) => Some(expr),
        syn::Expr::Paren(p) => container_of(&p.expr),
        _ => None,
    }
}

/// Whether nothing may be added after `stmt`: it leaves the block, or it is
/// the block's value.
fn ends_block(stmt: &syn::Stmt, value_used: bool) -> bool {
    match stmt {
        syn::Stmt::Expr(syn::Expr::Return(_) | syn::Expr::Break(_) | syn::Expr::Continue(_), _) => true,
        syn::Stmt::Expr(e, None) => value_used && !matches!(e, syn::Expr::ForLoop(_) | syn::Expr::While(_)),
        _ => false,
    }
}

fn append_of(block: &syn::Block, value_used: bool) -> Anchor {
    match block.stmts.iter().rev().find(|s| !matches!(s, syn::Stmt::Item(_))) {
        Some(last) if ends_block(last, value_used) => Anchor::Before(last.span().byte_range().start),
        _ => Anchor::End(block.span().byte_range().end),
    }
}

/// An arm's body: a block, or one bare expression.
enum Body<'a> {
    Block(&'a syn::Block),
    Expr(&'a syn::Expr),
}

struct Builder<'a> {
    text: &'a str,
    ctx: &'a Context,
    nodes: Vec<Node>,
    edges: Vec<Edge>,
    defined: usize,
    /// Names the file imports that need `std`.
    imports: Vec<String>,
}

/// Where a node is being built.
#[derive(Clone, Copy)]
struct Place {
    parent: Option<usize>,
    arm: usize,
    block: Option<usize>,
}

impl Builder<'_> {
    fn push(&mut self, place: Place, kind: NodeKind, title: String, subtitle: &str, support: Support, lines: Range<usize>) -> usize {
        let (w, h) = match kind {
            NodeKind::Param | NodeKind::Result => (PARAM_W, PARAM_H),
            NodeKind::Block | NodeKind::Container => (BLOCK_W, HEAD_H + 12.0),
        };
        self.nodes.push(Node {
            kind,
            title,
            subtitle: subtitle.to_string(),
            inputs: Vec::new(),
            operands: Vec::new(),
            support,
            lines,
            span: 0..0,
            block: place.block,
            binds: None,
            binds_ty: None,
            mutable: false,
            parent: place.parent,
            arm: place.arm,
            arms: Vec::new(),
            warnings: Vec::new(),
            std: None,
            missing: None,
            insert_after: None,
            col: 0,
            x: 0.0,
            y: 0.0,
            w,
            h,
        });
        self.nodes.len() - 1
    }

    fn define(&mut self, scope: &mut Scope, name: String, node: usize, ty: Option<String>, mutable: bool) {
        self.defined += 1;
        scope.insert(name, Binding { node, ty, mutable, at: self.defined });
    }

    fn port(&mut self, to: usize, name: &str, operand: Option<Operand>) -> usize {
        self.nodes[to].inputs.push(name.to_string());
        self.nodes[to].operands.push(operand);
        self.nodes[to].h = HEAD_H + PORT_STEP * self.nodes[to].inputs.len() as f32 + 4.0;
        self.nodes[to].inputs.len() - 1
    }

    fn wire(&mut self, scope: &Scope, to: usize, port: usize, name: &str, wanted: Option<&str>) {
        if let Some(b) = scope.get(name) {
            let broken = matches!((&b.ty, wanted), (Some(have), Some(want)) if have != want);
            self.edges.push(Edge { from: b.node, to, port, label: name.to_string(), mutable: b.mutable, broken });
        }
    }

    /// The operand replacing `span` with a value of type `ty`.
    fn operand(&self, scope: &Scope, ty: &str, span: Range<usize>) -> Operand {
        let text = short(self.text.get(span.clone()).unwrap_or(""), 24);
        let wanted = Port { name: "input".to_string(), ty: ty.to_string() };
        let mut fits: Vec<(usize, &String)> = scope
            .iter()
            .filter(|(name, b)| b.ty.as_ref().is_some_and(|t| connect(&Port { name: (*name).clone(), ty: t.clone() }, &wanted).is_ok()))
            .map(|(name, b)| (b.at, name))
            .collect();
        fits.sort();
        Operand { ty: ty.to_string(), span, text, choices: fits.into_iter().map(|(_, n)| n.clone()).collect() }
    }

    /// Wire every variable `stream` reads into `node`, one port each, and a
    /// port per `todo!()` when `hole_ty` says what would fill it. Returns the
    /// names assigned.
    fn feed(&mut self, scope: &Scope, node: usize, stream: TokenStream, hole_ty: Option<&str>) -> Vec<String> {
        let mut found = Found::default();
        scan(stream, scope, &mut found);
        for (name, span) in found.reads {
            let ty = scope.get(&name).and_then(|b| b.ty.clone());
            let operand = match (ty.as_deref(), span) {
                (Some(t), Some(s)) => Some(self.operand(scope, t, s)),
                _ => None,
            };
            let port = self.port(node, &name, operand);
            self.wire(scope, node, port, &name, ty.as_deref());
        }
        if let Some(ty) = hole_ty {
            for span in found.holes {
                let operand = self.operand(scope, ty, span);
                self.port(node, "?", Some(operand));
            }
        }
        found.writes
    }

    fn call(&mut self, scope: &Scope, place: Place, expr: &syn::Expr, lines: Range<usize>) -> Option<usize> {
        let call = match expr {
            syn::Expr::Call(c) => c,
            _ => return None,
        };
        let name = match &*call.func {
            syn::Expr::Path(p) => p.path.segments.last()?.ident.to_string(),
            _ => return None,
        };
        let params = self.ctx.fns.get(&name)?.clone();
        let node = self.push(place, NodeKind::Block, name, "ƒ this crate", Support::Graphical, lines);
        if params.len() != call.args.len() {
            self.nodes[node].warnings.push(format!("takes {}, given {}", params.len(), call.args.len()));
        }
        for (i, arg) in call.args.iter().enumerate() {
            // One port per argument, wired or not, so a literal can be
            // rewired too.
            let param = params.get(i);
            let operand = param.map(|p| self.operand(scope, &p.ty, arg.span().byte_range()));
            let port = self.port(node, param.map_or("extra", |p| p.name.as_str()), operand);
            let mut found = Found::default();
            scan(arg.to_token_stream(), scope, &mut found);
            let whole = matches!(arg, syn::Expr::Path(_));
            for (var, _) in found.reads {
                let wanted = param.filter(|_| whole).map(|p| p.ty.as_str());
                self.wire(scope, node, port, &var, wanted);
                if self.edges.last().is_some_and(|e| e.to == node && e.broken) {
                    self.nodes[node].warnings.push(format!("`{var}`: wrong type"));
                }
            }
        }
        Some(node)
    }

    /// One block for a plain expression, fed by what it reads.
    fn block(&mut self, scope: &mut Scope, place: Place, expr: &syn::Expr, lines: Range<usize>, ty: Option<&str>) -> usize {
        if let Some(node) = self.call(scope, place, expr, lines.clone()) {
            return node;
        }
        let construct = construct_of(expr);
        let support = support(&construct);
        let subtitle = match (&construct, &support) {
            (_, Support::Unsupported { .. }) => "edit in Kvim",
            (Construct::Call, _) => "call",
            (Construct::Arithmetic, _) => "arithmetic",
            (Construct::Return, _) => "return",
            (Construct::Literal, _) => "value",
            _ => "block",
        };
        let node = self.push(place, NodeKind::Block, source(self.text, expr, 22), subtitle, support, lines);
        for name in self.feed(scope, node, expr.to_token_stream(), ty.filter(|t| is_number(t))) {
            self.reassign(scope, &name, node);
        }
        node
    }

    fn reassign(&mut self, scope: &mut Scope, name: &str, node: usize) {
        if let Some(b) = scope.get(name).cloned() {
            self.define(scope, name.to_string(), node, b.ty, b.mutable);
        }
    }

    /// The arms of a container, each built in its own copy of the scope;
    /// variables of the outer scope assigned inside come out of the
    /// container.
    fn arms(&mut self, scope: &mut Scope, place: Place, node: usize, arms: Vec<(String, Vec<(String, bool)>, Body)>, value_used: bool) {
        let mut assigned = Vec::new();
        for (i, (label, bound, body)) in arms.into_iter().enumerate() {
            let mut inner = scope.clone();
            for (name, mutable) in bound {
                self.define(&mut inner, name, node, None, mutable);
            }
            let inside = Place { parent: Some(node), arm: i, block: place.block };
            let append = match body {
                Body::Block(b) => {
                    let stmts: Vec<&syn::Stmt> = b.stmts.iter().filter(|s| !matches!(s, syn::Stmt::Item(_))).collect();
                    self.statements(&mut inner, inside, &stmts, b, value_used);
                    Some(append_of(b, value_used))
                }
                Body::Expr(e) => {
                    match container_of(e) {
                        Some(c) => {
                            self.container(&mut inner, inside, c, lines_of(e), value_used);
                        }
                        None => {
                            self.block(&mut inner, inside, e, lines_of(e), None);
                        }
                    }
                    None
                }
            };
            self.nodes[node].arms.push(Arm { label, append, y: 0.0, h: 0.0 });
            for (name, b) in scope.iter() {
                if inner.get(name).is_some_and(|now| now.at != b.at) && !assigned.contains(name) {
                    assigned.push(name.clone());
                }
            }
        }
        assigned.sort();
        for name in assigned {
            self.reassign(scope, &name, node);
        }
    }

    fn container(&mut self, scope: &mut Scope, place: Place, expr: &syn::Expr, lines: Range<usize>, value_used: bool) -> usize {
        let text = self.text;
        match expr {
            syn::Expr::If(i) => {
                let title = format!("if {}", source(text, &*i.cond, 22));
                let node = self.push(place, NodeKind::Container, title, "condition", Support::Graphical, lines);
                let mut bound = Vec::new();
                if let syn::Expr::Let(l) = &*i.cond {
                    pattern_names(&l.pat, &mut bound);
                }
                self.feed(scope, node, i.cond.to_token_stream(), Some("bool"));
                let mut arms = vec![("then".to_string(), bound, Body::Block(&i.then_branch))];
                if let Some((_, other)) = &i.else_branch {
                    let body = match &**other {
                        syn::Expr::Block(b) => Body::Block(&b.block),
                        e => Body::Expr(e),
                    };
                    arms.push(("else".to_string(), Vec::new(), body));
                }
                self.arms(scope, place, node, arms, value_used);
                node
            }
            syn::Expr::Match(m) => {
                let title = format!("match {}", source(text, &*m.expr, 20));
                let node = self.push(place, NodeKind::Container, title, "match", Support::Graphical, lines);
                self.feed(scope, node, m.expr.to_token_stream(), None);
                self.check_arms(node, m);
                let arms = m
                    .arms
                    .iter()
                    .map(|a| {
                        let mut bound = Vec::new();
                        pattern_names(&a.pat, &mut bound);
                        // `Shape::Point` as a pattern is a path, not a binding.
                        let body = match &*a.body {
                            syn::Expr::Block(b) => Body::Block(&b.block),
                            e => Body::Expr(e),
                        };
                        (source(text, &a.pat, 26), bound, body)
                    })
                    .collect();
                self.arms(scope, place, node, arms, value_used);
                node
            }
            syn::Expr::ForLoop(f) => {
                let title = format!("for {} in {}", source(text, &*f.pat, 10), source(text, &*f.expr, 12));
                let node = self.push(place, NodeKind::Container, title, "loop", Support::Graphical, lines);
                self.feed(scope, node, f.expr.to_token_stream(), None);
                let mut bound = Vec::new();
                pattern_names(&f.pat, &mut bound);
                self.arms(scope, place, node, vec![("body".to_string(), bound, Body::Block(&f.body))], false);
                node
            }
            syn::Expr::While(w) => {
                let title = format!("while {}", source(text, &*w.cond, 18));
                let node = self.push(place, NodeKind::Container, title, "loop", Support::Graphical, lines);
                self.feed(scope, node, w.cond.to_token_stream(), Some("bool"));
                self.arms(scope, place, node, vec![("body".to_string(), Vec::new(), Body::Block(&w.body))], false);
                node
            }
            syn::Expr::Loop(l) => {
                let node = self.push(place, NodeKind::Container, "loop".to_string(), "loop", Support::Graphical, lines);
                self.arms(scope, place, node, vec![("body".to_string(), Vec::new(), Body::Block(&l.body))], false);
                node
            }
            other => self.block(scope, place, other, lines, None),
        }
    }

    /// Flag a `match` on a crate enum that leaves variants out, or catches
    /// the rest with `_`.
    fn check_arms(&mut self, node: usize, m: &syn::ExprMatch) {
        // A catch-all arm (`_` or a binding) covers the rest.
        if m.arms.iter().any(|a| matches!(&a.pat, syn::Pat::Wild(_) | syn::Pat::Ident(_))) {
            self.nodes[node].warnings.push("catch-all: unchecked".to_string());
            return;
        }
        let mut prefix: Option<Vec<String>> = None;
        let mut handled: Vec<String> = Vec::new();
        for arm in &m.arms {
            let each: Vec<&syn::Pat> = match &arm.pat {
                syn::Pat::Or(o) => o.cases.iter().collect(),
                p => vec![p],
            };
            for pat in each {
                let path = match pat {
                    syn::Pat::Path(p) => &p.path,
                    syn::Pat::TupleStruct(p) => &p.path,
                    syn::Pat::Struct(p) => &p.path,
                    _ => return,
                };
                let mut segs: Vec<String> = path.segments.iter().map(|s| s.ident.to_string()).collect();
                let variant = match segs.pop() {
                    Some(v) if !segs.is_empty() => v,
                    _ => return,
                };
                prefix = Some(segs);
                handled.push(variant);
            }
        }
        let prefix = match prefix {
            Some(p) => p,
            None => return,
        };
        let variants = match prefix.last().and_then(|name| self.ctx.enums.get(name)) {
            Some(v) => v,
            None => return,
        };
        let names: Vec<&str> = variants.iter().map(|(v, _)| v.as_str()).collect();
        let done: Vec<&str> = handled.iter().map(String::as_str).collect();
        if match_is_complete(&names, &done) {
            return;
        }
        let patterns: Vec<String> = variants
            .iter()
            .filter(|(v, _)| !handled.contains(v))
            .map(|(v, suffix)| format!("{}::{v}{suffix}", prefix.join("::")))
            .collect();
        self.nodes[node].warnings.push(format!("missing {} arm(s)", patterns.len()));
        self.nodes[node].missing = Some(MissingArms { span: m.span().byte_range(), patterns });
    }

    /// The statements of one block, in order. Returns where its value comes
    /// from, as `(node, variable)`.
    fn statements(&mut self, scope: &mut Scope, place: Place, stmts: &[&syn::Stmt], block: &syn::Block, value_used: bool) -> Option<(usize, String, bool)> {
        let mut value = None;
        for (i, stmt) in stmts.iter().enumerate() {
            let here = Place { block: if place.parent.is_none() { Some(i) } else { place.block }, ..place };
            let lines = lines_of(*stmt);
            let is_tail = i + 1 == stmts.len() && value_used && matches!(stmt, syn::Stmt::Expr(_, None));
            let node = match stmt {
                syn::Stmt::Local(local) => {
                    let mut names = Vec::new();
                    pattern_names(&local.pat, &mut names);
                    let ty = match &local.pat {
                        syn::Pat::Type(t) => Some(tokens(&t.ty)),
                        _ => None,
                    };
                    let node = match &local.init {
                        Some(init) => match container_of(&init.expr) {
                            Some(c) => self.container(scope, here, c, lines, true),
                            None => self.block(scope, here, &init.expr, lines, ty.as_deref()),
                        },
                        None => self.push(here, NodeKind::Block, source(self.text, local, 22), "declaration", Support::Graphical, lines),
                    };
                    if let [(name, mutable)] = names.as_slice() {
                        self.nodes[node].binds = Some(name.clone());
                        self.nodes[node].binds_ty = ty.clone();
                        self.nodes[node].mutable = *mutable;
                    }
                    let single = names.len() == 1;
                    for (name, mutable) in names {
                        self.define(scope, name, node, ty.clone().filter(|_| single), mutable);
                    }
                    node
                }
                syn::Stmt::Expr(expr, _) => {
                    // A bare variable as the tail is just a wire out.
                    if is_tail {
                        if let syn::Expr::Path(p) = expr {
                            let name = tokens(&p.path);
                            if let Some(b) = scope.get(&name) {
                                value = Some((b.node, name, b.mutable));
                                continue;
                            }
                        }
                    }
                    let node = match container_of(expr) {
                        Some(c) => self.container(scope, here, c, lines, is_tail),
                        None => self.block(scope, here, expr, lines, None),
                    };
                    if is_tail {
                        value = Some((node, String::new(), false));
                    }
                    node
                }
                syn::Stmt::Macro(m) => {
                    let construct = Construct::Other(format!("macro `{}!`", tokens(&m.mac.path)));
                    let node = self.push(here, NodeKind::Block, source(self.text, m, 22), "edit in Kvim", support(&construct), lines);
                    self.feed(scope, node, m.mac.tokens.clone(), None);
                    node
                }
                syn::Stmt::Item(_) => continue,
            };
            self.nodes[node].std = needs_std(*stmt, &self.ctx.std, &self.imports);
            self.nodes[node].span = stmt.span().byte_range();
            let start = stmt.span().byte_range().start;
            self.nodes[node].insert_after = Some(if ends_block(stmt, value_used) {
                Anchor::Before(start)
            } else {
                match stmts.get(i + 1) {
                    Some(next) => Anchor::Before(next.span().byte_range().start),
                    None => Anchor::End(block.span().byte_range().end),
                }
            });
        }
        value
    }
}

/// The diagram of the top-level function `fn_name` in `text`.
pub fn flow(text: &str, fn_name: &str, ctx: &Context) -> Result<Flow, GraphError> {
    let file = match syn::parse_file(text) {
        Ok(f) => f,
        Err(e) => return Err(GraphError::Parse(e.to_string())),
    };
    let f = file.items.iter().find_map(|i| match i {
        syn::Item::Fn(f) if f.sig.ident == fn_name => Some(f),
        _ => None,
    });
    let f = match f {
        Some(f) => f,
        None => return Err(GraphError::NotFound { name: fn_name.to_string() }),
    };
    let imports = std_imports(&file, &ctx.std);
    let std = needs_std(f, &ctx.std, &imports);
    let gated = is_gated(&f.attrs);
    let mut b = Builder { text, ctx, nodes: Vec::new(), edges: Vec::new(), defined: 0, imports };
    let mut scope = Scope::new();
    let top = Place { parent: None, arm: 0, block: None };
    for arg in &f.sig.inputs {
        let (name, ty, written, mutable) = match arg {
            syn::FnArg::Typed(t) => {
                let by_ref = matches!(&*t.ty, syn::Type::Reference(r) if r.mutability.is_some());
                let by_value = matches!(&*t.pat, syn::Pat::Ident(p) if p.mutability.is_some());
                (source(text, &*t.pat, 16), tokens(&t.ty), source(text, &*t.ty, 18), by_ref || by_value)
            }
            syn::FnArg::Receiver(r) => ("self".to_string(), tokens(&r.ty), source(text, &*r.ty, 18), r.mutability.is_some()),
        };
        let node = b.push(top, NodeKind::Param, name, &written, Support::Graphical, 0..0);
        let mut names = Vec::new();
        match arg {
            syn::FnArg::Typed(t) => pattern_names(&t.pat, &mut names),
            syn::FnArg::Receiver(_) => names.push(("self".to_string(), mutable)),
        }
        if let [(only, _)] = names.as_slice() {
            b.nodes[node].binds = Some(only.clone());
            b.nodes[node].binds_ty = Some(ty.clone());
            b.nodes[node].mutable = mutable;
        }
        let single = names.len() == 1;
        for (n, _) in names {
            b.define(&mut scope, n, node, Some(ty.clone()).filter(|_| single), mutable);
        }
    }
    let result_ty = match &f.sig.output {
        syn::ReturnType::Default => None,
        syn::ReturnType::Type(_, ty) => Some(source(text, &**ty, 40)),
    };
    let stmts: Vec<&syn::Stmt> = f.block.stmts.iter().filter(|s| !matches!(s, syn::Stmt::Item(_))).collect();
    let value = b.statements(&mut scope, top, &stmts, &f.block, result_ty.is_some());
    if let (Some(ty), Some((from, var, mutable))) = (&result_ty, value) {
        let node = b.push(top, NodeKind::Result, "result".to_string(), ty, Support::Graphical, 0..0);
        let port = b.port(node, "result", None);
        b.edges.push(Edge { from, to: node, port, label: var, mutable, broken: false });
        b.nodes[node].h = PARAM_H;
    }
    layout(&mut b.nodes, &b.edges);
    let signature = format!(
        "({}){}",
        f.sig.inputs.iter().map(|a| source(text, a, 30)).collect::<Vec<_>>().join(", "),
        match &result_ty {
            Some(t) => format!(" → {t}"),
            None => String::new(),
        }
    );
    Ok(Flow { name: f.sig.ident.to_string(), signature, result_ty, statements: stmts.len(), std, gated, append: append_of(&f.block, matches!(f.sig.output, syn::ReturnType::Type(..))), nodes: b.nodes, edges: b.edges })
}

/// The member of `region` that is `node` or holds it.
fn member(nodes: &[Node], region: &[usize], mut node: usize) -> Option<usize> {
    loop {
        if region.contains(&node) {
            return Some(node);
        }
        node = nodes[node].parent?;
    }
}

/// Size containers from the inside out, place each region's nodes relative
/// to its own corner, then add the containers' positions.
fn layout(nodes: &mut [Node], edges: &[Edge]) {
    // Children come after their container, so sizing runs backwards.
    for i in (0..nodes.len()).rev() {
        if nodes[i].kind != NodeKind::Container {
            continue;
        }
        let mut y = HEAD_H + PORT_STEP * nodes[i].inputs.len() as f32 + 4.0;
        let mut width = BLOCK_W;
        for arm in 0..nodes[i].arms.len() {
            let ids: Vec<usize> = (0..nodes.len()).filter(|&c| nodes[c].parent == Some(i) && nodes[c].arm == arm).collect();
            let (w, h) = place_region(nodes, edges, &ids, false);
            let h = if ids.is_empty() { EMPTY_ARM_H } else { h };
            for &c in &ids {
                nodes[c].x += PAD;
                nodes[c].y += y + ARM_HEAD;
            }
            nodes[i].arms[arm].y = y;
            nodes[i].arms[arm].h = ARM_HEAD + h + PAD;
            y += nodes[i].arms[arm].h;
            width = width.max(w + 2.0 * PAD);
        }
        nodes[i].w = width;
        nodes[i].h = y + 4.0;
    }
    let top: Vec<usize> = (0..nodes.len()).filter(|&c| nodes[c].parent.is_none()).collect();
    place_region(nodes, edges, &top, true);
    // Containers come first, so their positions are final when read.
    for i in 0..nodes.len() {
        if let Some(p) = nodes[i].parent {
            nodes[i].x += nodes[p].x;
            nodes[i].y += nodes[p].y;
        }
    }
}

/// Columns by dependency depth, rows in source order pulled towards their
/// inputs, never overlapping. Sources precede their readers, so one pass
/// settles each column. Returns the region's size.
fn place_region(nodes: &mut [Node], edges: &[Edge], ids: &[usize], top: bool) -> (f32, f32) {
    // Each member's feeds from other members.
    let feeds: Vec<Vec<usize>> = ids
        .iter()
        .map(|&i| {
            edges
                .iter()
                .filter(|e| member(nodes, ids, e.to) == Some(i))
                .filter_map(|e| member(nodes, ids, e.from))
                .filter(|&from| from < i)
                .collect()
        })
        .collect();
    let mut widths: Vec<f32> = Vec::new();
    for (k, &i) in ids.iter().enumerate() {
        let col = match nodes[i].kind {
            NodeKind::Param => 0,
            NodeKind::Result => 1 + ids[..k].iter().map(|&n| nodes[n].col).max().unwrap_or(0),
            NodeKind::Block | NodeKind::Container => feeds[k].iter().map(|&n| nodes[n].col + 1).max().unwrap_or(usize::from(top)),
        };
        nodes[i].col = col;
        if widths.len() <= col {
            widths.resize(col + 1, 0.0);
        }
        widths[col] = widths[col].max(nodes[i].w);
    }
    let lefts: Vec<f32> = widths
        .iter()
        .scan(0.0, |x, w| {
            let here = *x;
            if *w > 0.0 {
                *x += w + COL_GAP;
            }
            Some(here)
        })
        .collect();
    let mut bottom: HashMap<usize, f32> = HashMap::new();
    let (mut right, mut low) = (0.0_f32, 0.0_f32);
    for (k, &i) in ids.iter().enumerate() {
        let col = nodes[i].col;
        let wanted = if feeds[k].is_empty() { 0.0 } else { feeds[k].iter().map(|&n| nodes[n].y).sum::<f32>() / feeds[k].len() as f32 };
        let free = bottom.get(&col).map_or(0.0, |b| b + ROW_GAP);
        nodes[i].y = wanted.max(free);
        nodes[i].x = lefts[col];
        bottom.insert(col, nodes[i].y + nodes[i].h);
        right = right.max(nodes[i].x + nodes[i].w);
        low = low.max(nodes[i].y + nodes[i].h);
    }
    (right, low)
}

impl Flow {
    /// Where a node's output wire starts.
    pub fn out_port(&self, node: usize) -> (f32, f32) {
        let n = &self.nodes[node];
        let dy = if matches!(n.kind, NodeKind::Block | NodeKind::Container) { HEAD_H / 2.0 } else { n.h / 2.0 };
        (n.x + n.w, n.y + dy)
    }

    /// Where input `port` of a node sits.
    pub fn in_port(&self, node: usize, port: usize) -> (f32, f32) {
        let n = &self.nodes[node];
        let dy = if matches!(n.kind, NodeKind::Block | NodeKind::Container) { HEAD_H + PORT_STEP * port as f32 + 8.0 } else { n.h / 2.0 };
        (n.x, n.y + dy)
    }

    /// Whether `node` is `inner` or one of its containers.
    pub fn holds(&self, node: usize, inner: usize) -> bool {
        let mut at = Some(inner);
        while let Some(i) = at {
            if i == node {
                return true;
            }
            at = self.nodes[i].parent;
        }
        false
    }

    /// The innermost node at a point of the diagram, and the arm of it the
    /// point is in.
    pub fn at(&self, x: f32, y: f32) -> (Option<usize>, Option<usize>) {
        let inside = |n: &Node| x >= n.x && x <= n.x + n.w && y >= n.y && y <= n.y + n.h;
        // Children come after their containers.
        let node = self.nodes.iter().rposition(inside);
        let arm = node.and_then(|i| self.nodes[i].arms.iter().position(|a| y >= self.nodes[i].y + a.y && y <= self.nodes[i].y + a.y + a.h));
        (node, arm)
    }

    /// The right-angled path of one wire: straight across where no other
    /// block is in the way, else along a lane above the diagram. Wires from
    /// one source share a channel; different sources get different ones.
    pub fn route(&self, edge: &Edge) -> Vec<(f32, f32)> {
        let (a, b) = (self.out_port(edge.from), self.in_port(edge.to, edge.port));
        let channel = (edge.from % 5) as f32;
        let turn = a.0 + 16.0 + channel * 9.0;
        let into = b.0 - 14.0 - channel * 5.0;
        if turn <= into {
            for path in [vec![a, (into, a.1), (into, b.1), b], vec![a, (turn, a.1), (turn, b.1), b]] {
                if self.clear(&path, edge) {
                    return path;
                }
            }
        }
        let lane = -24.0 - channel * 12.0;
        vec![a, (turn, a.1), (turn, lane), (into, lane), (into, b.1), b]
    }

    /// Whether no segment of `path` passes through a node that holds neither
    /// end of `edge`.
    fn clear(&self, path: &[(f32, f32)], edge: &Edge) -> bool {
        path.windows(2).all(|seg| {
            let (lo, hi) = ((seg[0].0.min(seg[1].0), seg[0].1.min(seg[1].1)), (seg[0].0.max(seg[1].0), seg[0].1.max(seg[1].1)));
            self.nodes.iter().enumerate().all(|(i, n)| {
                self.holds(i, edge.from) || self.holds(i, edge.to) || !(hi.0 > n.x + 0.5 && lo.0 < n.x + n.w - 0.5 && hi.1 > n.y - 6.0 && lo.1 < n.y + n.h + 6.0)
            })
        })
    }

    /// `(min, max)` corners of everything drawn.
    pub fn bounds(&self) -> ((f32, f32), (f32, f32)) {
        let mut min = (0.0_f32, 0.0_f32);
        let mut max = (1.0_f32, 1.0_f32);
        let points = self.nodes.iter().flat_map(|n| [(n.x, n.y), (n.x + n.w, n.y + n.h)]).chain(self.edges.iter().flat_map(|e| self.route(e)));
        for (x, y) in points {
            min = (min.0.min(x), min.1.min(y));
            max = (max.0.max(x), max.1.max(y));
        }
        (min, max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "pub fn decay_constant(half_life: f64) -> f64 {\n    core::f64::consts::LN_2 / half_life\n}\n\npub fn activity(atoms: f64, half_life: f64, time: f64) -> f64 {\n    let lambda: f64 = decay_constant(half_life);\n    let remaining: f64 = atoms * (-lambda * time).exp();\n    if remaining < 1.0 {\n        return 0.0;\n    }\n    lambda * remaining\n}\n";

    fn draw(src: &str, name: &str) -> Flow {
        match flow(src, name, &context_of(&[("src/lib.rs".to_string(), src.to_string())])) {
            Ok(f) => f,
            Err(e) => panic!("{e:?}"),
        }
    }

    fn node<'a>(f: &'a Flow, title: &str) -> &'a Node {
        match f.nodes.iter().find(|n| n.title.starts_with(title)) {
            Some(n) => n,
            None => panic!("no node {title}: {:?}", f.nodes.iter().map(|n| &n.title).collect::<Vec<_>>()),
        }
    }

    fn wires(f: &Flow) -> Vec<(String, String, String)> {
        f.edges.iter().map(|e| (f.nodes[e.from].title.clone(), f.nodes[e.to].title.clone(), e.label.clone())).collect()
    }

    #[test]
    fn variables_are_wires_from_their_definition_to_each_reader() {
        let f = draw(SRC, "activity");
        let w = wires(&f);
        let has = |a: &str, b: &str, l: &str| w.iter().any(|(x, y, z)| x.starts_with(a) && y.starts_with(b) && z == l);
        assert!(has("half_life", "decay_constant", "half_life"), "{w:?}");
        assert!(has("decay_constant", "atoms *", "lambda"));
        assert!(has("atoms", "atoms *", "atoms") && has("time", "atoms *", "time"));
        assert!(has("atoms * (", "if remaining", "remaining"), "{w:?}");
        assert!(has("decay_constant", "lambda * remaining", "lambda"));
        assert!(has("lambda * remaining", "result", ""));
        assert_eq!(w.len(), 8, "{w:?}");
        assert_eq!(f.signature, "(atoms: f64, half_life: f64, time: f64) → f64");
    }

    #[test]
    fn call_ports_are_named_by_the_callee_and_blocks_know_their_lines() {
        let f = draw(SRC, "activity");
        let call = node(&f, "decay_constant");
        assert_eq!(call.inputs, ["half_life"]);
        assert_eq!(call.subtitle, "ƒ this crate");
        assert_eq!(call.lines, 5..6);
        let operand = match &call.operands[0] {
            Some(o) => o,
            None => panic!("no operand"),
        };
        assert_eq!((operand.text.as_str(), operand.ty.as_str()), ("half_life", "f64"));
        assert_eq!(operand.choices, ["atoms", "half_life", "time"]);
        assert_eq!((call.block, call.binds.as_deref()), (Some(0), Some("lambda")));
    }

    #[test]
    fn columns_follow_dependencies_and_nothing_overlaps() {
        let f = draw(SRC, "activity");
        for (i, a) in f.nodes.iter().enumerate() {
            for (j, b) in f.nodes.iter().enumerate().skip(i + 1) {
                if f.holds(i, j) {
                    let inside = b.x >= a.x && b.y >= a.y && b.x + b.w <= a.x + a.w && b.y + b.h <= a.y + a.h;
                    assert!(inside, "{} sticks out of {}", b.title, a.title);
                } else {
                    let apart = a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y;
                    assert!(apart, "{} overlaps {}", a.title, b.title);
                }
            }
        }
        for e in &f.edges {
            assert!(f.clear(&f.route(e), e) || f.route(e).iter().any(|p| p.1 < 0.0), "{e:?}");
        }
    }

    #[test]
    fn control_flow_is_a_container_with_a_region_per_arm() {
        let src = "fn f(n: u32, x: f64) -> f64 { let mut sum: f64 = 0.0; for i in 0..n { sum += x; } if x > 1.0 { sum += 1.0; } else if x > 0.0 { sum += 2.0; } else { sum += 3.0; } while sum > 9.0 { sum -= 1.0; } loop { break; } sum }";
        let f = draw(src, "f");
        let arms = |title: &str| node(&f, title).arms.iter().map(|a| a.label.clone()).collect::<Vec<_>>();
        assert_eq!(arms("for i in"), ["body"]);
        assert_eq!(arms("if x > 1.0"), ["then", "else"]);
        assert_eq!(arms("if x > 0.0"), ["then", "else"], "else-if nests");
        assert_eq!(arms("while sum"), ["body"]);
        assert_eq!(arms("loop"), ["body"]);
        for title in ["for i in", "if x > 1.0", "while sum", "loop"] {
            assert_eq!(node(&f, title).kind, NodeKind::Container);
        }
        let inner = f.nodes.iter().position(|n| n.title.starts_with("sum += x"));
        let outer = f.nodes.iter().position(|n| n.title.starts_with("for i in"));
        assert_eq!(inner.and_then(|i| f.nodes[i].parent), outer);
        // A variable assigned inside comes out of the container.
        assert!(wires(&f).iter().any(|(a, b, l)| a.starts_with("loop") || (a.starts_with("while") && b == "result" && l == "sum")), "{:?}", wires(&f));
    }

    #[test]
    fn every_typed_variable_operand_is_a_slot_offering_same_typed_values() {
        let src = "fn f(a: f64, b: f64, n: usize) -> f64 { let c: f64 = todo!() * todo!(); if a > b { return a - c; } a * b + n as f64 }";
        let f = draw(src, "f");
        let slots = |title: &str| node(&f, title).operands.iter().flatten().map(|o| (o.text.clone(), o.choices.join(","))).collect::<Vec<_>>();
        assert_eq!(slots("todo!() * todo!()"), [("todo!()".to_string(), "a,b".to_string()), ("todo!()".to_string(), "a,b".to_string())]);
        assert_eq!(slots("if a > b"), [("a".to_string(), "a,b,c".to_string()), ("b".to_string(), "a,b,c".to_string())]);
        let last = slots("a * b + n as f64");
        assert_eq!(last.iter().map(|s| s.0.as_str()).collect::<Vec<_>>(), ["a", "b", "n"]);
        assert_eq!(last[2].1, "n", "a usize slot is never offered an f64");
    }

    #[test]
    fn mutable_and_broken_wires_are_marked() {
        let src = "fn g(x: u32) {}\nfn f(mut a: f64, b: &mut f64) -> f64 { let mut c: f64 = a; g(c); g(); c += *b; c }";
        let f = draw(src, "f");
        assert!(f.edges.iter().filter(|e| e.label == "a" || e.label == "c" || e.label == "b").all(|e| e.mutable));
        let broken: Vec<&Edge> = f.edges.iter().filter(|e| e.broken).collect();
        assert_eq!(broken.len(), 1, "an f64 into a u32 parameter stays drawn, as broken");
        assert!(f.nodes[broken[0].to].warnings[0].contains("wrong type"));
        assert!(f.nodes.iter().any(|n| n.warnings.iter().any(|w| w.contains("takes 1, given 0"))));
    }

    #[test]
    fn an_incomplete_match_is_flagged_and_a_catch_all_is_warned() {
        let src = "enum S { A(u8), B { x: u8 }, C }\nfn f(s: S, t: S) { let n: u8 = 0; if n > 0 { match s { S::A(v) => {} } } match t { S::C => {}, _ => {} } }";
        let f = draw(src, "f");
        let missing = node(&f, "match s").missing.clone().map(|m| m.patterns);
        assert_eq!(missing, Some(vec!["S::B { .. }".to_string(), "S::C".to_string()]));
        assert!(node(&f, "match s").warnings[0].contains("missing 2"));
        assert!(node(&f, "match t").warnings[0].contains("catch-all"));
    }

    #[test]
    fn unsupported_blocks_stay_and_a_missing_function_is_an_error() {
        let src = "fn f(n: u32) -> u32 { println!(\"{}\", n); n }";
        let f = draw(src, "f");
        assert!(f.nodes.iter().any(|n| matches!(n.support, Support::Unsupported { .. })));
        assert!(matches!(flow(src, "missing", &Context::default()), Err(GraphError::NotFound { .. })));
    }
}
