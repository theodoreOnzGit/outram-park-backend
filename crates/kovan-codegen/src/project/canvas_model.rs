//! The graphical view of one function (gh:#2179, slice 1). Pure and
//! read-only: the canvas draws this, and edits go through the session.
//!
//! CHANGED 2026-12-22: the canvas now draws [`super::canvas_flow`], which has
//! the data wires and control-flow containers, and [`super::canvas_edit`]
//! plans its edits from that. This statement-per-block view has no user in
//! the app; `canvas_flow` still takes its classification of expressions.
//!
//! A function becomes typed input ports (its parameters), an output port
//! (its return type) and one block per statement, each classified by
//! [`super::drag_drop::support`]. Constructs outside the graphical subset
//! stay as greyed blocks with a reason; nothing is dropped or rewritten
//! (ADR 02). Layout is presentation only: short functions flow left to
//! right, long ones wrap into stages stacked downwards.

use quote::ToTokens;

use super::drag_drop::{support, Construct, Port, Support};

/// Blocks per row before a function wraps into the next stage.
pub const ROW_WIDTH: usize = 6;

/// One statement of the body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    /// Short text drawn on the block (the statement, truncated).
    pub label: String,
    pub construct: Construct,
    pub support: Support,
    /// Layout: `(column, stage)`.
    pub cell: (usize, usize),
}

/// A function as the canvas sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunctionGraph {
    pub name: String,
    pub inputs: Vec<Port>,
    pub output: Option<Port>,
    pub blocks: Vec<Block>,
}

/// Why a function could not be shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GraphError {
    Parse(String),
    NotFound { name: String },
}

fn tokens(t: &impl ToTokens) -> String {
    t.to_token_stream().to_string()
}

pub(super) fn construct_of(expr: &syn::Expr) -> Construct {
    match expr {
        syn::Expr::Call(_) | syn::Expr::MethodCall(_) => Construct::Call,
        syn::Expr::Lit(_) => Construct::Literal,
        syn::Expr::Binary(_) | syn::Expr::Unary(_) => Construct::Arithmetic,
        syn::Expr::Return(_) => Construct::Return,
        syn::Expr::If(_) => Construct::If,
        syn::Expr::Match(_) => Construct::Match,
        syn::Expr::ForLoop(_) => Construct::For,
        syn::Expr::While(_) => Construct::While,
        syn::Expr::Loop(_) => Construct::Loop,
        syn::Expr::Closure(_) => Construct::Closure,
        syn::Expr::Paren(p) => construct_of(&p.expr),
        syn::Expr::Path(_) => Construct::Literal,
        syn::Expr::Try(_) => Construct::Other("the `?` operator".to_string()),
        // A placeholder value, as added blocks have until wired.
        syn::Expr::Macro(m) if m.mac.path.is_ident("todo") => Construct::Literal,
        syn::Expr::Macro(m) => Construct::Other(format!("macro `{}!`", tokens(&m.mac.path))),
        other => Construct::Other(format!("`{}`", short(&tokens(other)))),
    }
}

fn short(s: &str) -> String {
    let one_line: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.chars().count() > 40 {
        format!("{}…", one_line.chars().take(39).collect::<String>())
    } else {
        one_line
    }
}

/// `(label, construct)` of one statement; `None` for an item declared inside.
fn statement(stmt: &syn::Stmt, is_tail: bool) -> Option<(String, Construct)> {
    match stmt {
        syn::Stmt::Local(local) => {
            let construct = match &local.init {
                Some(init) => construct_of(&init.expr),
                None => Construct::Literal,
            };
            Some((short(&tokens(local)), construct))
        }
        syn::Stmt::Expr(expr, semi) => {
            let construct = if is_tail && semi.is_none() && !matches!(expr, syn::Expr::If(_) | syn::Expr::Match(_) | syn::Expr::ForLoop(_) | syn::Expr::While(_) | syn::Expr::Loop(_)) {
                match construct_of(expr) {
                    Construct::Other(r) => Construct::Other(r),
                    _ => Construct::Return,
                }
            } else {
                construct_of(expr)
            };
            Some((short(&tokens(expr)), construct))
        }
        syn::Stmt::Macro(m) => Some((short(&tokens(m)), Construct::Other(format!("macro `{}!`", tokens(&m.mac.path))))),
        syn::Stmt::Item(_) => None,
    }
}

fn graph_of(f: &syn::ItemFn) -> FunctionGraph {
    let inputs = f
        .sig
        .inputs
        .iter()
        .map(|arg| match arg {
            syn::FnArg::Typed(t) => Port { name: tokens(&t.pat), ty: tokens(&t.ty) },
            syn::FnArg::Receiver(r) => Port { name: "self".to_string(), ty: tokens(&r.ty) },
        })
        .collect();
    let output = match &f.sig.output {
        syn::ReturnType::Default => None,
        syn::ReturnType::Type(_, ty) => Some(Port { name: "return".to_string(), ty: tokens(ty) }),
    };
    let n = f.block.stmts.len();
    let blocks = f
        .block
        .stmts
        .iter()
        .enumerate()
        .filter_map(|(i, s)| statement(s, i + 1 == n))
        .enumerate()
        .map(|(k, (label, construct))| Block { support: support(&construct), label, construct, cell: (k % ROW_WIDTH, k / ROW_WIDTH) })
        .collect();
    FunctionGraph { name: f.sig.ident.to_string(), inputs, output, blocks }
}

/// The graph of the top-level function `fn_name` in `text`.
pub fn function_graph(text: &str, fn_name: &str) -> Result<FunctionGraph, GraphError> {
    let file = match syn::parse_file(text) {
        Ok(f) => f,
        Err(e) => return Err(GraphError::Parse(e.to_string())),
    };
    for item in &file.items {
        if let syn::Item::Fn(f) = item {
            if f.sig.ident == fn_name {
                return Ok(graph_of(f));
            }
        }
    }
    Err(GraphError::NotFound { name: fn_name.to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph(text: &str, name: &str) -> FunctionGraph {
        match function_graph(text, name) {
            Ok(g) => g,
            Err(e) => panic!("no graph: {e:?}"),
        }
    }

    #[test]
    fn signature_gives_typed_ports() {
        let g = graph("pub(crate) fn heat(q: f64, area: uom::si::f64::Area) -> Vec<f64> { todo!() }", "heat");
        assert_eq!(
            g.inputs,
            vec![Port { name: "q".to_string(), ty: "f64".to_string() }, Port { name: "area".to_string(), ty: "uom :: si :: f64 :: Area".to_string() }]
        );
        assert_eq!(g.output, Some(Port { name: "return".to_string(), ty: "Vec < f64 >".to_string() }));
    }

    #[test]
    fn each_statement_is_one_block_classified_by_support() {
        let text = "fn f(x: f64) -> f64 { let y = g(x); let z = y * 2.0; if z > 1.0 { h(); } match k() { _ => {} } for i in 0..3 { h(); } return z; }";
        let g = graph(text, "f");
        let kinds: Vec<Construct> = g.blocks.iter().map(|b| b.construct.clone()).collect();
        assert_eq!(kinds, vec![Construct::Call, Construct::Arithmetic, Construct::If, Construct::Match, Construct::For, Construct::Return]);
        assert!(g.blocks.iter().all(|b| b.support == Support::Graphical));
        let tail = graph("fn t() -> f64 { 1.0 + 2.0 }", "t");
        assert_eq!(tail.blocks[0].construct, Construct::Return, "a tail expression returns");
    }

    #[test]
    fn unsupported_constructs_are_greyed_with_a_reason_not_dropped() {
        let text = "fn f() -> Result<(), E> { let a = g()?; println!(\"x\"); let c = |v: f64| v; Ok(()) }";
        let g = graph(text, "f");
        assert_eq!(g.blocks.len(), 4, "nothing dropped");
        for i in 0..3 {
            match &g.blocks[i].support {
                Support::Unsupported { reason } => assert!(!reason.is_empty()),
                Support::Graphical => panic!("block {i} ({}) should be greyed", g.blocks[i].label),
            }
        }
    }

    #[test]
    fn short_functions_flow_left_to_right_long_ones_stack_stages() {
        let body: String = (0..14).map(|i| format!("let v{i} = g({i});")).collect();
        let g = graph(&format!("fn f() {{ {body} }}"), "f");
        assert_eq!(g.blocks[0].cell, (0, 0));
        assert_eq!(g.blocks[5].cell, (5, 0));
        assert_eq!(g.blocks[6].cell, (0, 1), "wraps after ROW_WIDTH");
        assert_eq!(g.blocks[13].cell, (1, 2));
        let short_fn = graph("fn s() { a(); b(); }", "s");
        assert!(short_fn.blocks.iter().all(|b| b.cell.1 == 0), "one stage");
    }

    #[test]
    fn a_missing_function_or_unparsable_file_is_an_error() {
        assert!(matches!(function_graph("fn a() {}", "b"), Err(GraphError::NotFound { .. })));
        assert!(matches!(function_graph("fn a( {", "a"), Err(GraphError::Parse(_))));
    }
}
