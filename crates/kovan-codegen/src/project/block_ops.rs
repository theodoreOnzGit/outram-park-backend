//! Editing whole blocks from the canvas (gh:#2179): delete, replace,
//! duplicate and move the statement a block draws.
//!
//! Every operation is one transaction and leaves a file that parses. A move
//! that would use a value before it is defined, or outside the braces that
//! hold it, is refused.

use std::ops::Range;

use kovan_core::source_transaction::{FileEdit, Transaction};
use proc_macro2::{Delimiter, TokenStream, TokenTree};

use super::canvas_flow::{Anchor, Flow, NodeKind};

/// Why a block was not changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockError {
    /// A port, or a node that is no longer there.
    NotAStatement,
    /// It would read `name` before `name` is defined there.
    UsedBeforeDefined { name: String },
    /// Something that reads `name` would no longer see it.
    UsersLeftBehind { name: String },
    IntoItself,
    NowhereToGo,
    Parse { message: String },
}

/// The bytes of the statement block `node` draws.
pub fn span(flow: &Flow, node: usize) -> Option<Range<usize>> {
    flow.nodes.get(node).filter(|n| matches!(n.kind, NodeKind::Block | NodeKind::Container)).map(|n| n.span.clone()).filter(|s| !s.is_empty())
}

/// Whether `node` is `of` or inside it.
pub fn within(flow: &Flow, node: usize, of: usize) -> bool {
    let mut at = Some(node);
    while let Some(i) = at {
        if i == of {
            return true;
        }
        at = flow.nodes.get(i).and_then(|n| n.parent);
    }
    false
}

/// The statement one place earlier (`later` false) or later than `node`,
/// among those in the same braces.
pub fn neighbour(flow: &Flow, node: usize, later: bool) -> Option<usize> {
    let me = flow.nodes.get(node)?;
    let mine = span(flow, node)?;
    let siblings = (0..flow.nodes.len()).filter_map(|i| {
        let n = &flow.nodes[i];
        let s = span(flow, i)?;
        (n.parent == me.parent && n.arm == me.arm && i != node).then_some((i, s.start))
    });
    match later {
        true => siblings.filter(|(_, at)| *at > mine.start).min_by_key(|(_, at)| *at).map(|(i, _)| i),
        false => siblings.filter(|(_, at)| *at < mine.start).max_by_key(|(_, at)| *at).map(|(i, _)| i),
    }
}

/// Where a statement moved past `node`'s neighbour goes.
pub fn step_anchor(flow: &Flow, node: usize, later: bool) -> Result<Anchor, BlockError> {
    let other = match neighbour(flow, node, later) {
        Some(o) => o,
        None => return Err(BlockError::NowhereToGo),
    };
    let anchor = match later {
        true => flow.nodes[other].insert_after,
        false => span(flow, other).map(|s| Anchor::Before(s.start)),
    };
    // Nothing goes after the value of the braces.
    match anchor {
        Some(Anchor::Before(at)) if later && span(flow, other).is_some_and(|s| s.start == at) => Err(BlockError::NowhereToGo),
        Some(a) => Ok(a),
        None => Err(BlockError::NowhereToGo),
    }
}

fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |i| i + 1)
}

/// `span` widened to whole lines when the statement has them to itself.
fn whole(text: &str, span: &Range<usize>) -> Range<usize> {
    let from = line_start(text, span.start);
    let to = text[span.end..].find('\n').map_or(text.len(), |i| span.end + i + 1);
    match text[from..span.start].trim().is_empty() && text[span.end..to].trim().is_empty() {
        true => from..to,
        false => span.clone(),
    }
}

fn indent_of(text: &str, at: usize) -> String {
    text[line_start(text, at)..].chars().take_while(|c| *c == ' ' || *c == '\t').collect()
}

/// `text` with `statement`, written at indent `was`, put at `anchor`.
fn put(text: &str, anchor: Anchor, statement: &str, was: &str) -> String {
    let reindent = |indent: &str| {
        let mut lines = statement.lines();
        let mut out = format!("{indent}{}\n", lines.next().unwrap_or(""));
        for l in lines {
            out.push_str(indent);
            out.push_str(l.strip_prefix(was).unwrap_or(l));
            out.push('\n');
        }
        out
    };
    let (range, with) = match anchor {
        Anchor::Before(at) => {
            let lead = &text[line_start(text, at)..at];
            match lead.trim().is_empty() {
                true => (line_start(text, at)..line_start(text, at), reindent(lead)),
                false => (at..at, format!("{statement} ")),
            }
        }
        Anchor::End(end) => {
            let close = end.saturating_sub(1);
            let inner = format!("{}    ", indent_of(text, close));
            match text[line_start(text, close)..close].trim().is_empty() {
                true => (line_start(text, close)..line_start(text, close), reindent(&inner)),
                false => (close..close, format!("\n{}{}", reindent(&inner), indent_of(text, close))),
            }
        }
    };
    format!("{}{with}{}", &text[..range.start], &text[range.end..])
}

fn planned(file: &str, text: &str, after: String, label: &str) -> Result<Transaction, BlockError> {
    match syn::parse_file(&after) {
        Ok(_) => Ok(Transaction::new(label, vec![FileEdit::new(file, Some(text), Some(&after))])),
        Err(e) => Err(BlockError::Parse { message: e.to_string() }),
    }
}

/// Remove the statement of `node`.
pub fn delete(file: &str, text: &str, flow: &Flow, node: usize) -> Result<Transaction, BlockError> {
    let at = match span(flow, node) {
        Some(s) => whole(text, &s),
        None => return Err(BlockError::NotAStatement),
    };
    planned(file, text, format!("{}{}", &text[..at.start], &text[at.end..]), "Delete block")
}

/// Write `with` in place of the statement of `node`.
pub fn replace(file: &str, text: &str, flow: &Flow, node: usize, with: &str) -> Result<Transaction, BlockError> {
    let at = match span(flow, node) {
        Some(s) => s,
        None => return Err(BlockError::NotAStatement),
    };
    planned(file, text, format!("{}{}{}", &text[..at.start], with.trim(), &text[at.end..]), "Edit block")
}

/// Write the statement of `node` a second time, beside it.
pub fn duplicate(file: &str, text: &str, flow: &Flow, node: usize) -> Result<Transaction, BlockError> {
    let (at, anchor) = match (span(flow, node), flow.nodes.get(node).and_then(|n| n.insert_after)) {
        (Some(s), Some(a)) => (s, a),
        _ => return Err(BlockError::NotAStatement),
    };
    let mut copy = text[at.clone()].to_string();
    // A copy written before the value of the braces must end itself.
    if matches!(anchor, Anchor::Before(to) if to == at.start) && !copy.ends_with(';') && !copy.ends_with('}') {
        copy.push(';');
    }
    let was = indent_of(text, at.start);
    planned(file, text, put(text, anchor, &copy, &was), "Duplicate block")
}

/// The innermost braces holding byte `at`, as their byte range.
fn braces(text: &str, at: usize) -> Option<Range<usize>> {
    fn search(stream: TokenStream, at: usize, best: &mut Option<Range<usize>>) {
        for tt in stream {
            if let TokenTree::Group(g) = tt {
                let r = g.span().byte_range();
                if r.start < at && at < r.end {
                    if g.delimiter() == Delimiter::Brace {
                        *best = Some(r);
                    }
                    search(g.stream(), at, best);
                }
            }
        }
    }
    let mut best = None;
    search(text.parse::<TokenStream>().ok()?, at, &mut best);
    best
}

/// Where an anchor inserts, as a byte position inside the braces it is in.
fn position(anchor: Anchor) -> usize {
    match anchor {
        Anchor::Before(at) => at,
        Anchor::End(end) => end.saturating_sub(1),
    }
}

/// Move the statement of `node` to `anchor`.
pub fn move_to(file: &str, text: &str, flow: &Flow, node: usize, anchor: Anchor) -> Result<Transaction, BlockError> {
    let at = match span(flow, node) {
        Some(s) => s,
        None => return Err(BlockError::NotAStatement),
    };
    let to = position(anchor);
    if at.start < to && to < at.end {
        return Err(BlockError::IntoItself);
    }
    let seen_at = |source: &Range<usize>| source.end <= to && braces(text, source.start).is_some_and(|b| b.start < to && to < b.end);
    for edge in &flow.edges {
        let (inside_from, inside_to) = (within(flow, edge.from, node), within(flow, edge.to, node));
        let name = || edge.label.clone();
        if inside_to && !inside_from {
            // A container binding its own name (a `for` pattern) stays around it.
            let around = within(flow, node, edge.from);
            let source = flow.nodes[edge.from].span.clone();
            let fine = match (source.is_empty(), around) {
                (true, _) => true,
                (false, true) => source.start < to && to < source.end,
                (false, false) => seen_at(&source),
            };
            if !fine {
                return Err(BlockError::UsedBeforeDefined { name: name() });
            }
        } else if inside_from && !inside_to {
            let user = flow.nodes[edge.to].span.clone();
            let block = braces(text, to);
            let fine = match user.is_empty() {
                // The function's value: only its own braces reach it.
                true => braces(text, at.start) == block,
                false => to <= user.start && block.is_some_and(|b| b.start < user.start && user.end <= b.end),
            };
            if !fine {
                return Err(BlockError::UsersLeftBehind { name: name() });
            }
        }
    }
    let statement = text[at.clone()].to_string();
    let was = indent_of(text, at.start);
    let cut = whole(text, &at);
    let removed = format!("{}{}", &text[..cut.start], &text[cut.end..]);
    let shift = |p: usize| if p >= cut.end { p - (cut.end - cut.start) } else { p.min(cut.start) };
    let anchor = match anchor {
        Anchor::Before(p) => Anchor::Before(shift(p)),
        Anchor::End(p) => Anchor::End(shift(p)),
    };
    let after = put(&removed, anchor, &statement, &was);
    if after == text {
        return Err(BlockError::NowhereToGo);
    }
    planned(file, text, after, "Move block")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::canvas_flow::{context_of, flow};

    const SRC: &str = "pub fn f(x: f64) -> f64 {\n    let a: f64 = x * 2.0;\n    let b: f64 = x + 1.0;\n    if x > 0.0 {\n        print(a);\n    }\n    a + b\n}\n";

    fn drawn(text: &str) -> Flow {
        match flow(text, "f", &context_of(&[("src/lib.rs".to_string(), text.to_string())])) {
            Ok(f) => f,
            Err(e) => panic!("{e:?}"),
        }
    }

    fn node(f: &Flow, starts: &str, text: &str) -> usize {
        match (0..f.nodes.len()).find(|i| span(f, *i).is_some_and(|s| text[s].starts_with(starts))) {
            Some(i) => i,
            None => panic!("no block {starts}"),
        }
    }

    fn after(r: Result<Transaction, BlockError>) -> String {
        match r {
            Ok(tx) => tx.edits.first().and_then(|e| e.after.clone()).unwrap_or_default(),
            Err(e) => panic!("{e:?}"),
        }
    }

    #[test]
    fn a_block_is_deleted_replaced_and_duplicated() {
        let f = drawn(SRC);
        let b = node(&f, "let b", SRC);
        assert_eq!(after(delete("src/lib.rs", SRC, &f, b)), SRC.replace("    let b: f64 = x + 1.0;\n", ""));
        assert_eq!(after(replace("src/lib.rs", SRC, &f, b, "let b: f64 = x - 1.0;\n")), SRC.replace("x + 1.0", "x - 1.0"));
        assert!(matches!(replace("src/lib.rs", SRC, &f, b, "let b = ;"), Err(BlockError::Parse { .. })));
        assert!(after(duplicate("src/lib.rs", SRC, &f, b)).contains("x + 1.0;\n    let b: f64 = x + 1.0;\n    if"));
        let value = node(&f, "a + b", SRC);
        assert!(after(duplicate("src/lib.rs", SRC, &f, value)).contains("    a + b;\n    a + b\n}"));
        let inner = node(&f, "print", SRC);
        assert!(after(duplicate("src/lib.rs", SRC, &f, inner)).contains("        print(a);\n        print(a);\n    }"));
    }

    #[test]
    fn a_block_moves_in_order_and_into_braces() {
        let f = drawn(SRC);
        let a = node(&f, "let a", SRC);
        let b = node(&f, "let b", SRC);
        let down = match step_anchor(&f, a, true) {
            Ok(x) => x,
            Err(e) => panic!("{e:?}"),
        };
        assert!(after(move_to("src/lib.rs", SRC, &f, a, down)).contains("let b: f64 = x + 1.0;\n    let a: f64"));
        // `b` moves into the `if`, but then the result would not see it.
        let test = node(&f, "if", SRC);
        let into = match f.nodes[test].arms.first().and_then(|arm| arm.append) {
            Some(x) => x,
            None => panic!("no arm"),
        };
        assert_eq!(move_to("src/lib.rs", SRC, &f, b, into), Err(BlockError::UsersLeftBehind { name: "b".to_string() }));
        // Out of the braces to the top is fine once nothing is left behind.
        let inner = node(&f, "print", SRC);
        let before_if = Anchor::Before(match span(&f, test) {
            Some(s) => s.start,
            None => panic!("no span"),
        });
        assert!(after(move_to("src/lib.rs", SRC, &f, inner, before_if)).contains("x + 1.0;\n    print(a);\n    if x > 0.0 {\n    }"));
    }

    #[test]
    fn a_move_never_reads_a_value_early() {
        let f = drawn(SRC);
        let test = node(&f, "if", SRC);
        let a = node(&f, "let a", SRC);
        let top = match span(&f, a) {
            Some(s) => Anchor::Before(s.start),
            None => panic!("no span"),
        };
        assert_eq!(move_to("src/lib.rs", SRC, &f, test, top), Err(BlockError::UsedBeforeDefined { name: "a".to_string() }));
        assert_eq!(step_anchor(&f, a, false), Err(BlockError::NowhereToGo));
        let last = node(&f, "if", SRC);
        assert_eq!(step_anchor(&f, last, true), Err(BlockError::NowhereToGo), "nothing goes after the value");
    }
}
