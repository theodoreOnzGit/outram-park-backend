// SPDX-License-Identifier: GPL-3.0-only
//! LaTeX completion for the equation writer (gh:#2163), ported from
//! **texlab** v5.26.0 (commit 45c3ced6, GPL-3.0,
//! <https://github.com/latex-lsp/texlab>): the command and environment
//! lists of `crates/completion-data`, and the command and environment
//! providers of `crates/completion/src/providers/{command,environment}.rs`
//! with the prefix matchers of `util/matchers.rs`. Plain functions over
//! the text before the caret; no LSP types.
//!
//! Differences from texlab: only the packages the equation's standalone
//! preamble loads are kept; ranking is by prefix, not fuzzy; the argument
//! braces come from [`ARGUMENTS`] (texlab's data names none for `\frac`
//! and most others); integrals, sums and products come with empty
//! limits ([`LIMITED`]); and a
//! command the Typst/MiTeX preview cannot draw is marked.
//!
//! The data (`data/latex_completion.tsv`) is written by the ignored test
//! `tests::regenerate_the_completion_data` from texlab's
//! `completion.json.gz`.

use std::sync::OnceLock;

const DATA: &str = include_str!("../../data/latex_completion.tsv");

/// How many candidates the popup shows.
pub const LIMIT: usize = 12;

/// Commands that take `{…}` arguments, and how many.
const ARGUMENTS: [(&str, usize); 39] = [
    ("end", 1), ("section", 1), ("subsection", 1), ("subsubsection", 1), ("paragraph", 1), ("subparagraph", 1),
    ("label", 1), ("ref", 1), ("eqref", 1),
    ("frac", 2), ("dfrac", 2), ("tfrac", 2), ("cfrac", 2), ("binom", 2), ("dbinom", 2), ("tbinom", 2),
    ("overset", 2), ("underset", 2), ("sqrt", 1), ("text", 1), ("textbf", 1), ("textit", 1), ("mathbf", 1),
    ("mathrm", 1), ("mathit", 1), ("mathcal", 1), ("mathbb", 1), ("mathfrak", 1), ("mathsf", 1),
    ("boldsymbol", 1), ("operatorname", 1), ("hat", 1), ("bar", 1), ("vec", 1), ("tilde", 1), ("dot", 1),
    ("ddot", 1), ("overline", 1), ("underline", 1),
];

/// Integrals, sums and products, offered with empty limits (`_{}^{}`).
const LIMITED: [&str; 7] = ["int", "iint", "iiint", "iiiint", "oint", "sum", "prod"];

/// `amsmath` environments texlab's list leaves out.
const MORE_ENVIRONMENTS: [&str; 4] = ["cases", "matrix", "pmatrix", "split"];

/// Environments that cannot be used inside `$…$` or `$$…$$`.
const OUTER: [&str; 12] = [
    "align", "align*", "alignat", "alignat*", "equation", "equation*", "flalign", "flalign*", "gather",
    "gather*", "multline", "multline*",
];

/// One offer: what the popup shows, and what accepting it does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// The command (with its `\`) or environment name.
    pub label: String,
    /// Its symbol, and whether the preview cannot draw it.
    pub detail: String,
    /// The text that replaces the last `replace` characters typed.
    pub insert: String,
    /// How many characters before the caret `insert` replaces.
    pub replace: usize,
    /// How many characters of `insert` come before the caret afterwards.
    pub caret: usize,
}

impl Candidate {
    /// Whether accepting it would leave `before` as it is, so that Enter
    /// should start a new line instead.
    pub fn changes_nothing(&self, before: &str) -> bool {
        before.ends_with(&self.insert) && self.caret == self.insert.chars().count()
    }
}

struct Command {
    name: &'static str,
    glyph: &'static str,
    previews: bool,
}

struct Database {
    commands: Vec<Command>,
    environments: Vec<&'static str>,
}

fn database() -> &'static Database {
    static DB: OnceLock<Database> = OnceLock::new();
    DB.get_or_init(|| {
        let mut db = Database { commands: Vec::new(), environments: Vec::new() };
        db.environments.extend(MORE_ENVIRONMENTS);
        for line in DATA.lines().filter(|l| !l.starts_with('#')) {
            let mut f = line.split('\t');
            match (f.next(), f.next()) {
                (Some("e"), Some(name)) => db.environments.push(name),
                (Some("c"), Some(name)) => {
                    let glyph = f.next().unwrap_or("");
                    db.commands.push(Command { name, glyph, previews: f.next() != Some("no preview") });
                }
                _ => {}
            }
        }
        db
    })
}

/// What is being typed at the end of `before`.
enum Typing<'a> {
    Command(&'a str),
    Environment { partial: &'a str, end: bool },
}

fn typing(before: &str) -> Option<Typing<'_>> {
    let line = before.rsplit('\n').next().unwrap_or(before);
    for (open, end) in [("\\begin{", false), ("\\end{", true)] {
        if let Some(at) = line.rfind(open) {
            let partial = &line[at + open.len()..];
            if partial.chars().all(|c| c.is_ascii_alphabetic() || c == '*') {
                return Some(Typing::Environment { partial, end });
            }
        }
    }
    let word = line.len() - line.trim_end_matches(|c: char| c.is_ascii_alphabetic()).len();
    let (head, name) = line.split_at(line.len() - word);
    // An even run of backslashes is a line break, not the start of a command.
    let slashes = head.len() - head.trim_end_matches('\\').len();
    (word > 0 && slashes % 2 == 1).then_some(Typing::Command(name))
}

/// Whether the end of `before` is inside `$…$` or `$$…$$`.
fn in_math(before: &str) -> bool {
    let mut math = false;
    let mut chars = before.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '%' => while chars.next_if(|c| *c != '\n').is_some() {},
            '$' => {
                chars.next_if_eq(&'$');
                math = !math;
            }
            _ => {}
        }
    }
    math
}

/// The innermost environment `before` has begun and not ended.
fn open_environment(before: &str) -> Option<&str> {
    let mut open: Vec<&str> = Vec::new();
    for (at, _) in before.match_indices('\\') {
        let rest = &before[at + 1..];
        if let Some(r) = rest.strip_prefix("begin{") {
            if let Some(i) = r.find('}') {
                open.push(&r[..i]);
            }
        } else if rest.strip_prefix("end{").is_some_and(|r| r.contains('}')) {
            open.pop();
        }
    }
    open.pop()
}

/// `0` for a prefix in the same case, `1` in another case (texlab's
/// `Prefix` and `PrefixIgnoreCase`), `None` otherwise.
fn score(choice: &str, pattern: &str) -> Option<u8> {
    if choice.starts_with(pattern) {
        Some(0)
    } else {
        choice.get(..pattern.len()).filter(|head| head.eq_ignore_ascii_case(pattern)).map(|_| 1)
    }
}

fn command_candidate(c: &Command, typed: &str) -> Candidate {
    let braces = ARGUMENTS.iter().find(|(n, _)| *n == c.name).map_or(0, |(_, n)| *n);
    let limits = LIMITED.contains(&c.name);
    let tail = if limits { "_{}^{}".to_string() } else { "{}".repeat(braces) };
    // `\begin` brings its `\end`, the caret in the first braces; the name
    // typed there is copied into the second ([`mirrored_end`]).
    let begin = c.name == "begin";
    let insert = if begin { "\\begin{}\n\n\\end{}".to_string() } else { format!("\\{}{tail}", c.name) };
    // Inside the first brace pair (the lower limit), or after
    // the name.
    let caret = c.name.len() + 1 + if limits { 2 } else { usize::from(braces > 0 || begin) };
    // The data marks a bare `\begin` or `\end` as not drawable.
    let detail = match c.previews || begin || c.name == "end" {
        true => c.glyph.to_string(),
        false => format!("{} no preview", c.glyph).trim_start().to_string(),
    };
    Candidate { label: format!("\\{}", c.name), detail, insert, replace: typed.len() + 1, caret }
}

/// The environment name `text` starts with, if a `}` closes it.
fn braced_name(text: &str) -> Option<&str> {
    let (name, _) = text.split_once('}')?;
    name.chars().all(|c| c.is_ascii_alphabetic() || c == '*').then_some(name)
}

/// The `\end{…}` to rewrite after an edit inside a `\begin{…}`: its
/// name's byte range in `text`, and the new name. `previous` is the text
/// before the edit and `caret` the caret's byte in `text`. Only an `\end`
/// that still carries the old name is touched, so a mismatched pair is
/// never overwritten.
pub fn mirrored_end(previous: &str, text: &str, caret: usize) -> Option<(std::ops::Range<usize>, String)> {
    const BEGIN: &str = "\\begin{";
    const END: &str = "\\end{";
    let before = text.get(..caret)?;
    let line = before.rfind('\n').map_or(0, |i| i + 1);
    let open = line + before[line..].rfind(BEGIN)? + BEGIN.len();
    let name = braced_name(&text[open..])?;
    if caret > open + name.len() {
        return None;
    }
    let old = braced_name(previous.get(open - BEGIN.len()..)?.strip_prefix(BEGIN)?)?;
    if old == name {
        return None;
    }
    let mut depth = 0usize;
    for (at, _) in text[open..].match_indices('\\') {
        let at = open + at;
        if text[at..].starts_with(BEGIN) {
            depth += 1;
        } else if text[at..].starts_with(END) {
            if depth == 0 {
                let start = at + END.len();
                return (braced_name(&text[start..]) == Some(old)).then(|| (start..start + old.len(), name.to_string()));
            }
            depth -= 1;
        }
    }
    None
}

/// The offers at the end of `before` (all the text before the caret);
/// `after` is the rest of the caret's line.
pub fn complete(before: &str, after: &str) -> Vec<Candidate> {
    match typing(before) {
        None => Vec::new(),
        Some(Typing::Command(typed)) => {
            let db = database();
            let mut found: Vec<(u8, &Command)> = db.commands.iter().filter_map(|c| Some((score(c.name, typed)?, c))).collect();
            // `\begin` and `\end` rank as drawable, or `\beg` would offer
            // `\begingroup` first.
            found.sort_by_key(|(s, c)| (*s, !(c.previews || matches!(c.name, "begin" | "end")), c.name.len(), c.name));
            found.into_iter().take(LIMIT).map(|(_, c)| command_candidate(c, typed)).collect()
        }
        Some(Typing::Environment { partial, end }) => {
            let db = database();
            let head = &before[..before.len() - partial.len()];
            let open = end.then(|| open_environment(head)).flatten();
            let math = in_math(head);
            let mut found: Vec<(bool, bool, u8, &str)> = db
                .environments
                .iter()
                .filter_map(|name| Some((open != Some(*name), math && OUTER.contains(name), score(name, partial)?, *name)))
                .collect();
            found.sort_by_key(|(other, unusable, s, name)| (*other, *unusable, *s, name.len(), *name));
            let closed = after.starts_with('}');
            found
                .into_iter()
                .take(LIMIT)
                .map(|(_, _, _, name)| {
                    // A fresh `\begin` gets its `\end`, the caret between.
                    let (insert, caret) = match (end, closed) {
                        (_, true) => (name.to_string(), name.len()),
                        (true, false) => (format!("{name}}}"), name.len() + 1),
                        (false, false) => (format!("{name}}}\n\n\\end{{{name}}}"), name.len() + 2),
                    };
                    Candidate { label: name.to_string(), detail: "environment".to_string(), insert, replace: partial.len(), caret }
                })
                .collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(before: &str) -> Vec<String> {
        complete(before, "").into_iter().map(|c| c.label).collect()
    }

    #[test]
    fn commands_are_offered_after_a_backslash() {
        let frac = complete("$\\fr", "").remove(0);
        assert_eq!((frac.label.as_str(), frac.insert.as_str(), frac.replace, frac.caret), ("\\frac", "\\frac{}{}", 3, 6));
        let alpha = complete("$\\alp", "").remove(0);
        assert_eq!((alpha.label.as_str(), alpha.detail.as_str()), ("\\alpha", "α"));
        assert!(labels("plain words").is_empty());
        assert!(labels("a \\\\fr").is_empty(), "a line break, then letters");
        assert_eq!(labels("a \\\\\\fr")[0], "\\frac");
        let pi = complete("$\\pi", "").remove(0);
        assert!(pi.changes_nothing("$\\pi"));
        assert!(!frac.changes_nothing("$\\fr"));
    }

    #[test]
    fn begin_and_section_commands_come_with_braces() {
        let begin = complete("\\beg", "").remove(0);
        assert_eq!((begin.insert.as_str(), begin.caret), ("\\begin{}\n\n\\end{}", 7));
        assert_eq!(begin.detail, "");
        for name in ["section", "subsection", "subsubsection", "label"] {
            let c = complete(&format!("\\{name}"), "").remove(0);
            assert_eq!((c.insert.as_str(), c.caret), (format!("\\{name}{{}}").as_str(), name.len() + 2));
        }
    }

    #[test]
    fn the_end_name_follows_the_begin_name() {
        let apply = |previous: &str, text: &str, caret: usize| {
            mirrored_end(previous, text, caret).map(|(r, name)| format!("{}{name}{}", &text[..r.start], &text[r.end..]))
        };
        let got = apply("\\begin{}\n\n\\end{}", "\\begin{p}\n\n\\end{}", 8);
        assert_eq!(got.as_deref(), Some("\\begin{p}\n\n\\end{p}"));
        // A nested pair is stepped over.
        let old = "\\begin{a}\\begin{a}\\end{a}\\end{a}";
        let new = "\\begin{ab}\\begin{a}\\end{a}\\end{a}";
        assert_eq!(apply(old, new, 9).as_deref(), Some("\\begin{ab}\\begin{a}\\end{a}\\end{ab}"));
        // Someone else's `\end`, an unclosed brace, a caret outside.
        assert_eq!(apply("\\begin{a}\\end{b}", "\\begin{ac}\\end{b}", 9), None);
        assert_eq!(apply("\\begin{", "\\begin{a", 8), None);
        assert_eq!(apply("\\begin{}\\end{}", "\\begin{a}\\end{}", 15), None);
    }

    #[test]
    fn integrals_sums_and_products_come_with_limit_braces() {
        for name in LIMITED {
            let c = complete(&format!("$\\{name}"), "").remove(0);
            assert_eq!(c.insert, format!("\\{name}_{{}}^{{}}"));
            assert_eq!(c.caret, format!("\\{name}_{{").len(), "in the lower limit");
            assert!(!c.changes_nothing(&format!("$\\{name}")), "Enter adds the limits to a whole name");
        }
        // The preview draws the limits while they are still empty.
        let look = crate::app::equation_render::Look { width_pt: 300.0, pixels_per_pt: 1.0, colour: [0, 0, 0] };
        assert!(crate::app::equation_render::Typesetter::shared().render("$\\int_{}^{} \\sum_{}^{} \\prod_{}^{} x$", look).is_ok());
    }

    /// No keystroke waits on completion (UI rule 9). Measured 2026-12-22 in
    /// release: see the printed time; the bound is far above it.
    #[test]
    fn completing_is_quick() {
        let _ = complete("$\\a", "");
        let start = std::time::Instant::now();
        for _ in 0..100 {
            let _ = complete("$$ x + \\s", "");
        }
        let each = start.elapsed() / 100;
        println!("one completion: {each:?}");
        assert!(each < std::time::Duration::from_millis(5), "{each:?}");
    }

    #[test]
    fn environments_follow_the_math_mode_and_close_the_open_one() {
        assert_eq!(labels("\\begin{al")[0], "align");
        assert_eq!(labels("$$\n\\begin{al")[0], "aligned", "align cannot sit inside $$");
        let a = complete("$$\\begin{ali", "").remove(0);
        assert_eq!(a.insert, "aligned}\n\n\\end{aligned}");
        assert_eq!(a.caret, "aligned}\n".chars().count(), "on the empty line between");
        assert_eq!(complete("$$\\begin{ali", "}")[0].insert, "aligned");
        assert_eq!(labels("\\begin{gather}\n x\n\\begin{aligned}\n\\end{")[0], "aligned");
        assert_eq!(complete("\\begin{cases}a\\end{ca", "")[0].insert, "cases}");
    }

    /// Writes `data/latex_completion.tsv` from texlab's database. Run with
    /// `TEXLAB_COMPLETION_JSON=<gunzipped completion.json> cargo test
    /// --release -p knowledge-oriented-vv-analysis-for-nuclear-sciences-kovan
    /// --lib regenerate_the_completion_data -- --ignored`.
    ///
    /// Data of 2026-12-22: texlab v5.26.0, `completion.json.gz` SHA-256
    /// `8f7909ec2ccd27c7b025043826bafea93dcaea0263a6c48abaed6abaa25f780b`.
    #[test]
    #[ignore = "needs texlab's completion.json"]
    fn regenerate_the_completion_data() {
        use crate::app::equation_render::{Look, Typesetter};
        const KEEP: [&str; 8] = ["amsmath.sty", "amsbsy.sty", "amsgen.sty", "amsopn.sty", "amstext.sty", "amssymb.sty", "amsfonts.sty", "article.cls"];
        let Ok(path) = std::env::var("TEXLAB_COMPLETION_JSON") else { panic!("set TEXLAB_COMPLETION_JSON") };
        let json: serde_json::Value = match std::fs::read_to_string(&path).map(|t| serde_json::from_str(&t)) {
            Ok(Ok(v)) => v,
            other => panic!("{path}: {other:?}"),
        };
        let strings = |v: &serde_json::Value| -> Vec<String> { v.as_array().into_iter().flatten().filter_map(|s| s.as_str().map(str::to_string)).collect() };
        let mut commands = std::collections::BTreeMap::new();
        let mut environments = std::collections::BTreeSet::new();
        for p in json["components"].as_array().into_iter().flatten() {
            let files = strings(&p["fileNames"]);
            if !files.is_empty() && !files.iter().any(|f| KEEP.contains(&f.as_str())) {
                continue;
            }
            environments.extend(strings(&p["environments"]));
            for c in p["commands"].as_array().into_iter().flatten() {
                let Some(name) = c["name"].as_str().filter(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_alphabetic())) else { continue };
                let glyph = c["glyph"].as_str().unwrap_or("").to_string();
                let kept = commands.entry(name.to_string()).or_insert_with(String::new);
                if kept.is_empty() {
                    *kept = glyph;
                }
            }
        }
        let set = Typesetter::shared();
        let look = Look { width_pt: 300.0, pixels_per_pt: 1.0, colour: [0, 0, 0] };
        let mut out = String::from("# From texlab v5.26.0 crates/completion-data (GPL-3.0). See src/app/latex_complete.rs.\n");
        for (name, glyph) in &commands {
            let braces = ARGUMENTS.iter().find(|(n, _)| n == name).map_or(0, |(_, n)| *n);
            let source = format!("$a \\{name}{} b$", "{x}".repeat(braces));
            let drawn = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| set.render(&source, look).is_ok())).unwrap_or(false);
            out.push_str(&format!("c\t{name}\t{glyph}\t{}\n", if drawn { "" } else { "no preview" }));
        }
        for e in &environments {
            out.push_str(&format!("e\t{e}\n"));
        }
        println!("{} commands, {} environments", commands.len(), environments.len());
        if let Err(e) = std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/data/latex_completion.tsv"), out) {
            panic!("{e}");
        }
    }
}
