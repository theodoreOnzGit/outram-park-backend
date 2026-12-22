//! One function as a data-flow diagram (gh:#2179): parameters and blocks as
//! nodes, **variables as wires**, laid out left to right.
//!
//! Pure: the app only draws what this returns. Nothing is stored and the
//! source is not touched; layout is presentation, not program semantics
//! (ADR 02). A wire runs from the node that last defined a variable to each
//! node that reads it. Reads are found by scanning tokens for names in
//! scope, so a name used only inside a format string is not seen. `if c {
//! return x }` is drawn as two nodes, the condition and its early exit.
//! Block layout follows Xcos's left-to-right diagrams (idea only; no Scilab
//! code is used).

use std::collections::HashMap;
use std::ops::Range;

use proc_macro2::{TokenStream, TokenTree};
use quote::ToTokens;
use syn::spanned::Spanned;

use super::canvas_model::{construct_of, GraphError};
use super::drag_drop::{support, Construct, Port, Support};

/// The top-level functions of one file, with their parameter ports.
pub type FileFns = Vec<(String, Vec<Port>)>;
/// The crate's functions that can be named without ambiguity.
pub type CrateFns = HashMap<String, Vec<Port>>;

/// One argument of a call to a function of this crate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arg {
    /// The parameter's written type.
    pub ty: String,
    /// The argument as written now.
    pub text: String,
}

pub const PARAM_W: f32 = 130.0;
pub const PARAM_H: f32 = 44.0;
pub const BLOCK_W: f32 = 200.0;
pub const COL_GAP: f32 = 72.0;
pub const ROW_GAP: f32 = 36.0;
/// Height of a block's title area; input ports start below it.
pub const HEAD_H: f32 = 56.0;
pub const PORT_STEP: f32 = 24.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    Param,
    Block,
    Result,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub kind: NodeKind,
    pub title: String,
    /// What the block is, or a port's type.
    pub subtitle: String,
    pub inputs: Vec<String>,
    /// For a call to a function of this crate, one per parameter, in the
    /// order of `inputs`; empty for every other node.
    pub args: Vec<Arg>,
    /// The statement this node draws, numbered as
    /// [`super::canvas_edit`] numbers blocks.
    pub block: Option<usize>,
    /// The variable this node defines, if it defines exactly one.
    pub binds: Option<String>,
    pub support: Support,
    /// 0-based source lines, for highlighting; empty for ports.
    pub lines: Range<usize>,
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
    /// A branch (`true`), not a value.
    pub control: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Flow {
    pub name: String,
    pub signature: String,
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

/// Names from `scope` that `stream` reads, in first-use order, and names it
/// assigns to.
fn scan(stream: TokenStream, scope: &HashMap<String, usize>, reads: &mut Vec<String>, writes: &mut Vec<String>) {
    let tts: Vec<TokenTree> = stream.into_iter().collect();
    let punct = |i: usize| match tts.get(i) {
        Some(TokenTree::Punct(p)) => Some(p.as_char()),
        _ => None,
    };
    for (i, tt) in tts.iter().enumerate() {
        match tt {
            TokenTree::Group(g) => scan(g.stream(), scope, reads, writes),
            TokenTree::Ident(id) => {
                let name = id.to_string();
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
                if assigned && !writes.contains(&name) {
                    writes.push(name.clone());
                }
                // A plain `name = ..` does not read the old value.
                let overwrite = assigned && punct(i + 1) == Some('=');
                if !overwrite && !reads.contains(&name) {
                    reads.push(name);
                }
            }
            TokenTree::Punct(_) | TokenTree::Literal(_) => {}
        }
    }
}

fn pattern_names(pat: &syn::Pat, out: &mut Vec<String>) {
    match pat {
        syn::Pat::Ident(i) => out.push(i.ident.to_string()),
        syn::Pat::Type(t) => pattern_names(&t.pat, out),
        syn::Pat::Tuple(t) => t.elems.iter().for_each(|p| pattern_names(p, out)),
        syn::Pat::TupleStruct(t) => t.elems.iter().for_each(|p| pattern_names(p, out)),
        syn::Pat::Struct(s) => s.fields.iter().for_each(|f| pattern_names(&f.pat, out)),
        _ => {}
    }
}

/// The name of the crate function `expr` calls directly, with its
/// parameters.
fn crate_call<'a>(expr: &syn::Expr, crate_fns: &'a CrateFns) -> Option<(String, &'a Vec<Port>, Vec<syn::Expr>)> {
    let call = match expr {
        syn::Expr::Call(c) => c,
        _ => return None,
    };
    let name = match &*call.func {
        syn::Expr::Path(p) => p.path.segments.last()?.ident.to_string(),
        _ => return None,
    };
    let params = crate_fns.get(&name)?;
    if params.len() != call.args.len() {
        return None;
    }
    Some((name, params, call.args.iter().cloned().collect()))
}

/// The top-level functions one file defines; none if it does not parse.
pub fn file_functions(text: &str) -> FileFns {
    let file = match syn::parse_file(text) {
        Ok(f) => f,
        Err(_) => return Vec::new(),
    };
    file.items
        .iter()
        .filter_map(|item| match item {
            syn::Item::Fn(f) => Some(f),
            _ => None,
        })
        .map(|f| {
            let params = f
                .sig
                .inputs
                .iter()
                .map(|a| match a {
                    syn::FnArg::Typed(t) => Port { name: t.pat.to_token_stream().to_string(), ty: t.ty.to_token_stream().to_string() },
                    syn::FnArg::Receiver(r) => Port { name: "self".to_string(), ty: r.ty.to_token_stream().to_string() },
                })
                .collect();
            (f.sig.ident.to_string(), params)
        })
        .collect()
}

/// The functions of all files, leaving out any name defined twice.
pub fn merge_functions<'a>(files: impl Iterator<Item = &'a FileFns>) -> CrateFns {
    let mut out = CrateFns::new();
    let mut twice = Vec::new();
    for (name, params) in files.flatten() {
        if out.insert(name.clone(), params.clone()).is_some() {
            twice.push(name.clone());
        }
    }
    for name in twice {
        out.remove(&name);
    }
    out
}

/// [`merge_functions`] over `(path, text)` files.
pub fn crate_functions(files: &[(String, String)]) -> CrateFns {
    let each: Vec<FileFns> = files.iter().map(|(_, text)| file_functions(text)).collect();
    merge_functions(each.iter())
}

struct Builder {
    nodes: Vec<Node>,
    edges: Vec<Edge>,
    scope: HashMap<String, usize>,
}

impl Builder {
    fn push(&mut self, kind: NodeKind, title: String, subtitle: String, support: Support, lines: Range<usize>) -> usize {
        let (w, h) = match kind {
            NodeKind::Param | NodeKind::Result => (PARAM_W, PARAM_H),
            NodeKind::Block => (BLOCK_W, HEAD_H + 12.0),
        };
        self.nodes.push(Node { kind, title, subtitle, inputs: Vec::new(), args: Vec::new(), block: None, binds: None, support, lines, col: 0, x: 0.0, y: 0.0, w, h });
        self.nodes.len() - 1
    }

    fn port(&mut self, to: usize, name: &str) -> usize {
        self.nodes[to].inputs.push(name.to_string());
        if self.nodes[to].kind == NodeKind::Block {
            self.nodes[to].h = HEAD_H + PORT_STEP * self.nodes[to].inputs.len() as f32 + 4.0;
        }
        self.nodes[to].inputs.len() - 1
    }

    fn wire(&mut self, from: usize, to: usize, port_label: &str, label: &str) {
        let port = self.port(to, port_label);
        self.edges.push(Edge { from, to, port, label: label.to_string(), control: false });
    }

    /// Wire every name `stream` reads into `node`; return the names written.
    fn feed(&mut self, node: usize, stream: TokenStream) -> Vec<String> {
        let (mut reads, mut writes) = (Vec::new(), Vec::new());
        scan(stream, &self.scope, &mut reads, &mut writes);
        for name in reads {
            if let Some(&from) = self.scope.get(&name) {
                self.wire(from, node, &name, &name);
            }
        }
        writes
    }

    /// A block for `expr`, fed by what it reads.
    fn block(&mut self, text: &str, expr: &syn::Expr, construct: &Construct, lines: Range<usize>, crate_fns: &CrateFns) -> usize {
        let support = support(construct);
        if let Some((name, params, args)) = crate_call(expr, crate_fns) {
            let node = self.push(NodeKind::Block, name, "ƒ this crate".to_string(), support, lines);
            for (param, arg) in params.iter().zip(args) {
                // One port per parameter, wired or not, so a literal
                // argument can be rewired too.
                let port = self.port(node, &param.name);
                self.nodes[node].args.push(Arg { ty: param.ty.clone(), text: source(text, &arg, 24) });
                let (mut reads, mut writes) = (Vec::new(), Vec::new());
                scan(arg.to_token_stream(), &self.scope, &mut reads, &mut writes);
                for var in reads {
                    if let Some(&from) = self.scope.get(&var) {
                        self.edges.push(Edge { from, to: node, port, label: var.clone(), control: false });
                    }
                }
            }
            return node;
        }
        let subtitle = match (construct, &support) {
            (_, Support::Unsupported { .. }) => "edit in Kvim",
            (Construct::Call, _) => "call",
            (Construct::Arithmetic, _) => "arithmetic",
            (Construct::If, _) => "condition",
            (Construct::Match, _) => "match",
            (Construct::For | Construct::While | Construct::Loop, _) => "loop",
            (Construct::Return, _) => "return",
            (Construct::Literal, _) => "value",
            _ => "block",
        };
        let node = self.push(NodeKind::Block, source(text, expr, 22), subtitle.to_string(), support, lines);
        let writes = self.feed(node, expr.to_token_stream());
        for name in writes {
            self.scope.insert(name, node);
        }
        node
    }
}

/// `if c { return x; }` with no `else`: the condition and the returned
/// expression.
fn early_exit(expr: &syn::Expr) -> Option<(&syn::Expr, &syn::ExprReturn)> {
    let if_expr = match expr {
        syn::Expr::If(i) if i.else_branch.is_none() => i,
        _ => return None,
    };
    match if_expr.then_branch.stmts.as_slice() {
        [syn::Stmt::Expr(syn::Expr::Return(r), _)] => Some((&if_expr.cond, r)),
        _ => None,
    }
}

/// The diagram of the top-level function `fn_name` in `text`.
pub fn flow(text: &str, fn_name: &str, crate_fns: &CrateFns) -> Result<Flow, GraphError> {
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
    let mut b = Builder { nodes: Vec::new(), edges: Vec::new(), scope: HashMap::new() };
    for arg in &f.sig.inputs {
        let (name, ty) = match arg {
            syn::FnArg::Typed(t) => (source(text, &*t.pat, 16), source(text, &*t.ty, 18)),
            syn::FnArg::Receiver(r) => ("self".to_string(), source(text, &*r.ty, 18)),
        };
        let node = b.push(NodeKind::Param, name.clone(), ty, Support::Graphical, 0..0);
        b.nodes[node].binds = Some(name.clone());
        let mut names = Vec::new();
        match arg {
            syn::FnArg::Typed(t) => pattern_names(&t.pat, &mut names),
            syn::FnArg::Receiver(_) => names.push("self".to_string()),
        }
        for n in names {
            b.scope.insert(n, node);
        }
    }
    let result_ty = match &f.sig.output {
        syn::ReturnType::Default => None,
        syn::ReturnType::Type(_, ty) => Some(source(text, &**ty, 18)),
    };
    let stmts: Vec<&syn::Stmt> = f.block.stmts.iter().filter(|s| !matches!(s, syn::Stmt::Item(_))).collect();
    // Where the function's value comes from: `(node, variable)`.
    let mut value: Option<(usize, String)> = None;
    // Early-exit nodes, placed under their condition.
    let mut under: Vec<(usize, usize)> = Vec::new();
    for (i, stmt) in stmts.iter().enumerate() {
        let lines = lines_of(*stmt);
        match stmt {
            syn::Stmt::Local(local) => {
                let mut names = Vec::new();
                pattern_names(&local.pat, &mut names);
                let node = match &local.init {
                    Some(init) => b.block(text, &init.expr, &construct_of(&init.expr), lines, crate_fns),
                    None => b.push(NodeKind::Block, source(text, local, 22), "declaration".to_string(), Support::Graphical, lines),
                };
                b.nodes[node].block = Some(i);
                if let [name] = names.as_slice() {
                    b.nodes[node].binds = Some(name.clone());
                }
                for n in names {
                    b.scope.insert(n, node);
                }
            }
            syn::Stmt::Expr(expr, semi) => {
                let is_tail = i + 1 == stmts.len() && semi.is_none() && result_ty.is_some();
                if let Some((cond, ret)) = early_exit(expr) {
                    let test = b.push(NodeKind::Block, format!("if {}", source(text, cond, 22)), "condition".to_string(), Support::Graphical, lines.clone());
                    b.nodes[test].block = Some(i);
                    b.feed(test, cond.to_token_stream());
                    let title = source(text, ret, 22);
                    let exit = b.push(NodeKind::Block, title, "early exit".to_string(), Support::Graphical, lines_of(ret));
                    if let Some(e) = &ret.expr {
                        b.feed(exit, e.to_token_stream());
                    }
                    b.edges.push(Edge { from: test, to: exit, port: 0, label: "true".to_string(), control: true });
                    under.push((test, exit));
                    continue;
                }
                // A bare variable as the tail is just a wire to the result.
                if is_tail {
                    if let syn::Expr::Path(p) = expr {
                        let name = p.path.to_token_stream().to_string();
                        if let Some(&from) = b.scope.get(&name) {
                            value = Some((from, name));
                            continue;
                        }
                    }
                }
                let node = b.block(text, expr, &construct_of(expr), lines, crate_fns);
                b.nodes[node].block = Some(i);
                if is_tail {
                    value = Some((node, String::new()));
                }
            }
            syn::Stmt::Macro(m) => {
                let construct = Construct::Other(format!("macro `{}!`", m.mac.path.to_token_stream()));
                let node = b.push(NodeKind::Block, source(text, m, 22), "edit in Kvim".to_string(), support(&construct), lines);
                b.nodes[node].block = Some(i);
                b.feed(node, m.mac.tokens.clone());
            }
            syn::Stmt::Item(_) => {}
        }
    }
    if let (Some(ty), Some((from, var))) = (&result_ty, value) {
        let node = b.push(NodeKind::Result, "result".to_string(), ty.clone(), Support::Graphical, 0..0);
        b.wire(from, node, "result", &var);
    }
    layout(&mut b.nodes, &b.edges, &under);
    let signature = format!(
        "({}){}",
        f.sig.inputs.iter().map(|a| source(text, a, 30)).collect::<Vec<_>>().join(", "),
        match &result_ty {
            Some(t) => format!(" → {t}"),
            None => String::new(),
        }
    );
    Ok(Flow { name: f.sig.ident.to_string(), signature, nodes: b.nodes, edges: b.edges })
}

/// Columns by dependency depth, rows in source order pulled towards their
/// inputs, never overlapping. Sources always precede their readers in
/// `nodes`, so one pass settles each column.
fn layout(nodes: &mut [Node], edges: &[Edge], under: &[(usize, usize)]) {
    for i in 0..nodes.len() {
        let col = match nodes[i].kind {
            NodeKind::Param => 0,
            NodeKind::Block => match under.iter().find(|(_, exit)| *exit == i) {
                Some(&(test, _)) => nodes[test].col,
                None => 1 + edges.iter().filter(|e| e.to == i && !e.control).map(|e| nodes[e.from].col).max().unwrap_or(0),
            },
            NodeKind::Result => 1 + nodes[..i].iter().map(|n| n.col).max().unwrap_or(0),
        };
        nodes[i].col = col;
    }
    let mut bottom: HashMap<usize, f32> = HashMap::new();
    for i in 0..nodes.len() {
        let col = nodes[i].col;
        let feeds: Vec<f32> = edges.iter().filter(|e| e.to == i && !e.control).map(|e| nodes[e.from].y).collect();
        let wanted = if feeds.is_empty() { 0.0 } else { feeds.iter().sum::<f32>() / feeds.len() as f32 };
        let free = bottom.get(&col).map_or(0.0, |b| b + ROW_GAP);
        nodes[i].y = wanted.max(free);
        nodes[i].x = if col == 0 { 0.0 } else { PARAM_W + COL_GAP + (col - 1) as f32 * (BLOCK_W + COL_GAP) };
        bottom.insert(col, nodes[i].y + nodes[i].h);
    }
}

impl Flow {
    /// Where a node's output wire starts.
    pub fn out_port(&self, node: usize) -> (f32, f32) {
        let n = &self.nodes[node];
        let dy = if n.kind == NodeKind::Block { HEAD_H / 2.0 } else { n.h / 2.0 };
        (n.x + n.w, n.y + dy)
    }

    /// Where input `port` of a node sits.
    pub fn in_port(&self, node: usize, port: usize) -> (f32, f32) {
        let n = &self.nodes[node];
        let dy = if n.kind == NodeKind::Block { HEAD_H + PORT_STEP * port as f32 + 8.0 } else { n.h / 2.0 };
        (n.x, n.y + dy)
    }

    /// The right-angled path of one wire. A wire to the next column turns in
    /// the gap between them; a longer one runs along a lane above the
    /// diagram, so no wire crosses a block. Wires from one source share a
    /// channel; different sources get different ones.
    pub fn route(&self, edge: &Edge) -> Vec<(f32, f32)> {
        let (from, to) = (&self.nodes[edge.from], &self.nodes[edge.to]);
        if edge.control {
            let x = from.x + from.w / 2.0;
            return vec![(x, from.y + from.h), (x, to.y)];
        }
        let (a, b) = (self.out_port(edge.from), self.in_port(edge.to, edge.port));
        let channel = (edge.from % 5) as f32;
        let turn = a.0 + 16.0 + channel * 9.0;
        if to.col == from.col + 1 {
            return vec![a, (turn, a.1), (turn, b.1), b];
        }
        let into = b.0 - 14.0 - channel * 5.0;
        // Straight across where no block is in the way.
        let direct = [vec![a, (into, a.1), (into, b.1), b], vec![a, (turn, a.1), (turn, b.1), b]];
        if let Some(path) = direct.into_iter().find(|p| self.clear(p)) {
            return path;
        }
        let lane = -24.0 - channel * 12.0;
        vec![a, (turn, a.1), (turn, lane), (into, lane), (into, b.1), b]
    }

    /// Whether no segment of `path` passes through a node.
    fn clear(&self, path: &[(f32, f32)]) -> bool {
        path.windows(2).all(|seg| {
            let (lo, hi) = ((seg[0].0.min(seg[1].0), seg[0].1.min(seg[1].1)), (seg[0].0.max(seg[1].0), seg[0].1.max(seg[1].1)));
            self.nodes.iter().all(|n| !(hi.0 > n.x + 0.5 && lo.0 < n.x + n.w - 0.5 && hi.1 > n.y - 6.0 && lo.1 < n.y + n.h + 6.0))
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

    fn activity() -> Flow {
        let fns = crate_functions(&[("src/lib.rs".to_string(), SRC.to_string())]);
        match flow(SRC, "activity", &fns) {
            Ok(f) => f,
            Err(e) => panic!("{e:?}"),
        }
    }

    fn wires(f: &Flow) -> Vec<(String, String, String)> {
        f.edges.iter().map(|e| (f.nodes[e.from].title.clone(), f.nodes[e.to].title.clone(), e.label.clone())).collect()
    }

    #[test]
    fn variables_are_wires_from_their_definition_to_each_reader() {
        let f = activity();
        let w = wires(&f);
        let has = |a: &str, b: &str, l: &str| w.iter().any(|(x, y, z)| x == a && y.starts_with(b) && z == l);
        assert!(has("half_life", "decay_constant", "half_life"), "{w:?}");
        assert!(has("decay_constant", "atoms *", "lambda"));
        assert!(has("atoms", "atoms *", "atoms") && has("time", "atoms *", "time"));
        assert!(has("atoms * (-lambda * ti…", "if remaining", "remaining"), "{w:?}");
        assert!(has("if remaining < 1.0", "return 0.0", "true"));
        assert!(has("decay_constant", "lambda * remaining", "lambda"));
        assert!(has("lambda * remaining", "result", ""));
        assert_eq!(w.len(), 9, "{w:?}");
        assert_eq!(f.signature, "(atoms: f64, half_life: f64, time: f64) → f64");
    }

    #[test]
    fn call_ports_are_named_by_the_callee_and_blocks_know_their_lines() {
        let f = activity();
        let call = match f.nodes.iter().find(|n| n.title == "decay_constant") {
            Some(n) => n,
            None => panic!("no call node"),
        };
        assert_eq!(call.inputs, ["half_life"]);
        assert_eq!(call.subtitle, "ƒ this crate");
        assert_eq!(call.lines, 5..6);
        assert_eq!(call.args, [Arg { ty: "f64".to_string(), text: "half_life".to_string() }]);
        assert_eq!((call.block, call.binds.as_deref()), (Some(0), Some("lambda")));
    }

    #[test]
    fn columns_follow_dependencies_and_nothing_overlaps() {
        let f = activity();
        for e in f.edges.iter().filter(|e| !e.control) {
            assert!(f.nodes[e.from].col < f.nodes[e.to].col, "{e:?}");
        }
        for (i, a) in f.nodes.iter().enumerate() {
            for b in &f.nodes[i + 1..] {
                let apart = a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y;
                assert!(apart, "{} overlaps {}", a.title, b.title);
            }
        }
        // No wire segment passes through a block.
        for e in &f.edges {
            for seg in f.route(e).windows(2) {
                let (lo, hi) = ((seg[0].0.min(seg[1].0), seg[0].1.min(seg[1].1)), (seg[0].0.max(seg[1].0), seg[0].1.max(seg[1].1)));
                for n in &f.nodes {
                    let inside = hi.0 > n.x + 0.5 && lo.0 < n.x + n.w - 0.5 && hi.1 > n.y + 0.5 && lo.1 < n.y + n.h - 0.5;
                    assert!(!inside, "wire {e:?} crosses {}", n.title);
                }
            }
        }
    }

    #[test]
    fn reassignment_moves_the_source_and_unsupported_blocks_stay() {
        let src = "fn f(n: u32) -> u32 { let mut sum: u32 = 0; for i in 0..n { sum += i; } println!(\"{}\", sum); sum }";
        let f = match flow(src, "f", &CrateFns::new()) {
            Ok(f) => f,
            Err(e) => panic!("{e:?}"),
        };
        let loop_node = f.nodes.iter().position(|n| n.subtitle == "loop");
        let result = f.nodes.iter().position(|n| n.kind == NodeKind::Result);
        assert!(f.edges.iter().any(|e| Some(e.from) == loop_node && Some(e.to) == result && e.label == "sum"));
        assert!(f.nodes.iter().any(|n| matches!(n.support, Support::Unsupported { .. })));
        assert!(matches!(flow(src, "missing", &CrateFns::new()), Err(GraphError::NotFound { .. })));
    }
}
