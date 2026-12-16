// SPDX-License-Identifier: AGPL-3.0-only
//! **Compiler-verified callees from stable rustc's MIR** (GitHub #2065).
//!
//! Everyday kovan finds callees structurally (`code_walk::syn_resolver`):
//! about nine in ten right, but blind to what needs type inference (a method
//! on a value other than `self`, trait dispatch). rust-analyzer's SCIP index
//! sees those, at 9–12 GiB per partition here. This module asks the
//! compiler itself, on the workspace's own **stable** toolchain: no nightly,
//! no `-Z` flag, no `rustc_private`, no `RUSTC_BOOTSTRAP`.
//!
//! **Built to survive toolchain upgrades** (maintainer, 2026-12-07: "I want
//! the design pattern to survive when version changes as much as
//! possible"). rustc's MIR text is not a stable interface, so:
//!
//! - **One adapter reads it** ([`MirAdapter`]); everything downstream reads
//!   kovan's own per-crate [`MirShard`] (schema [`SHARD_SCHEMA`]).
//! - **A canary checks the adapter before every run** ([`canary`]): a
//!   built-in crate with known calls is compiled by the toolchain in use and
//!   must give exactly the expected edges. If no adapter passes, generation
//!   refuses and says so; callers keep the structural (syn) graph. A wrong
//!   graph is never written.
//! - **A new format gets a new adapter beside the old** (the open/closed
//!   rule): the canary picks the first that passes.
//! - **Callees are placed by name and type** against kovan's own
//!   declaration table, never by rustc's path spelling; what does not fit
//!   one declaration is left unresolved, not guessed.
//!
//! Steps:
//!
//! 1. **Generation** ([`generate`]): `cargo check --release --workspace
//!    --all-targets` with kovan-cli as `RUSTC_WRAPPER` ([`wrapper_main`]).
//!    Every check-mode compilation gets `--emit=mir` (stable): a workspace
//!    crate's MIR is parsed into its shard; a dependency's is thrown away,
//!    but asking for it makes rustc put the optimised MIR of the
//!    dependency's inline and generic functions in its metadata, which a
//!    workspace crate's `--emit=mir` needs (without it: "missing optimized
//!    MIR for `libm::fma`", measured 2026-12-07). Workspace crates also get
//!    `-C opt-level=0`, so MIR inlining cannot erase a call. No LLVM code
//!    is generated. rustc compiles one crate at a time, so memory is that
//!    of one rustc, and cargo reruns only what changed: shards are
//!    incremental with the build.
//! 2. **Parsing** (the adapter, [`parse_mir_text_v1`]): each `fn <path>(..)`
//!    header is a function (a closure's calls are its enclosing
//!    function's); each call terminator `_n = <callee>(..) -> ..` is a
//!    call; a function item passed as an argument is a function value.
//! 3. **Placing** ([`super::code_walk::syn_resolver::SynResolver::mir_callee`]):
//!    the compiler gives the type and the method (`<geo::P as Tr>::go`,
//!    `geo::area`); the structural declaration table gives file and line,
//!    within the crates the caller can reach.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use super::code_walk::syn_resolver::{mir_path, MirTarget, SynResolver};

/// The workspace root, set for the wasm pass: a crate whose manifest is
/// under it is a workspace crate even when cargo compiles it only as a
/// dependency ([`wrapper_main`]).
pub const MIR_WORKSPACE_ENV: &str = "KOVAN_MIR_WORKSPACE";
/// The generation pass the wrapper runs under, recorded in each shard
/// ([`MirShard::pass`]).
pub const MIR_PASS_ENV: &str = "KOVAN_MIR_PASS";
/// The all-features pass's name ([`cargo_check_features_units`]).
pub const FEATURES_PASS: &str = "features";
/// The environment variable that turns kovan-cli into the rustc wrapper:
/// the folder the shards go to.
pub const MIR_DIR_ENV: &str = "KOVAN_MIR_DIR";
/// The adapter the canary chose, by [`MirAdapter::id`].
pub const MIR_ADAPTER_ENV: &str = "KOVAN_MIR_ADAPTER";
/// The `rustc -V` line the canary ran on, recorded in each shard.
pub const MIR_RUSTC_ENV: &str = "KOVAN_MIR_RUSTC";
/// The version of [`MirShard`]'s layout.
/// 2 (2026-12-07): function-pointer coercions read as function values.
/// 3 (2026-12-07): examples compiled with `--test`.
/// 4 (2026-12-07): each compilation's `--cfg` values (features).
/// 5 (2026-12-07): function items held in locals read as values.
pub const SHARD_SCHEMA: u32 = 9;

/// A reader of one rustc MIR text format. New formats get new variants;
/// an existing variant is never changed to fit a new compiler.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MirAdapter {
    /// `--emit=mir` text as stable rustc 1.99 writes it.
    TextV1,
}

impl MirAdapter {
    /// Every adapter, oldest first; the canary takes the first that passes.
    pub const ALL: [MirAdapter; 1] = [MirAdapter::TextV1];

    /// The adapter's name, recorded in each shard.
    pub fn id(self) -> &'static str {
        match self {
            MirAdapter::TextV1 => "mir-text-v1",
        }
    }

    /// The adapter named `id`.
    pub fn from_id(id: &str) -> Option<MirAdapter> {
        MirAdapter::ALL.into_iter().find(|a| a.id() == id)
    }

    /// Every function of a MIR text dump and its calls.
    pub fn parse(self, text: &str) -> Vec<MirFn> {
        match self {
            MirAdapter::TextV1 => parse_mir_text_v1(text),
        }
    }
}

/// One workspace compilation's calls, in kovan's own layout: what
/// everything after the adapter reads.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MirShard {
    /// [`SHARD_SCHEMA`] when written.
    pub schema: u32,
    /// [`MirAdapter::id`] of the adapter that read the MIR.
    pub adapter: String,
    /// The `rustc -V` line of the compiler that wrote it.
    pub rustc: String,
    /// The crate name rustc compiled.
    pub crate_name: String,
    /// The compilation's source root as cargo passed it.
    pub src: String,
    /// The `--cfg` values rustc was given (features: `feature="std"`),
    /// schema 4.
    #[serde(default)]
    pub cfg: Vec<String>,
    /// The `--target` rustc was given (`wasm32-unknown-unknown`); empty for
    /// the host. Its `cfg` decides which declarations it compiled (schema 7).
    #[serde(default)]
    pub target: String,
    /// The crates rustc was given with `--extern` (`petir`, `std` aside):
    /// what this compilation can load (schema 8).
    #[serde(default)]
    pub externs: Vec<String>,
    /// The generation pass that compiled it: empty for the default build,
    /// [`FEATURES_PASS`] for the all-features one (schema 9).
    #[serde(default)]
    pub pass: String,
    /// Its functions and their calls.
    pub functions: Vec<MirFn>,
}

/// When kovan-cli runs as `RUSTC_WRAPPER` ([`MIR_DIR_ENV`] set and
/// `argv[1]` a rustc): run that rustc with the extra arguments, write the
/// shard of a workspace crate, and return the exit code. `None` otherwise
/// (an ordinary kovan-cli run).
pub fn wrapper_main() -> Option<i32> {
    let dir = match std::env::var(MIR_DIR_ENV) {
        Ok(d) => PathBuf::from(d),
        Err(_) => return None,
    };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rustc = args.first()?.clone();
    let stem = Path::new(&rustc).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    if !stem.starts_with("rustc") {
        return None;
    }
    let mut rest: Vec<String> = args[1..].to_vec();
    let check = is_check_mode(&rest);
    // A workspace crate: one cargo was asked for, or (in the wasm pass,
    // which asks only for the web packages) any whose manifest is in the
    // workspace, compiled there as a dependency.
    let in_workspace = match (std::env::var_os(MIR_WORKSPACE_ENV), std::env::var_os("CARGO_MANIFEST_DIR")) {
        (Some(root), Some(dir)) => Path::new(&dir).starts_with(Path::new(&root)),
        _ => false,
    };
    let primary = std::env::var_os("CARGO_PRIMARY_PACKAGE").is_some() || in_workspace;
    let unit = if check { compilation(&rest) } else { None };
    let mut shard_of: Option<(PathBuf, String, String)> = None;
    let mut throwaway: Option<PathBuf> = None;
    if let Some((name, src)) = unit {
        let key = format!("{name}{}", unit_suffix(&rest));
        if primary {
            let mir = dir.join(format!("{key}.mir"));
            rest.push(format!("--emit=mir={}", mir.display()));
            rest.push("-Copt-level=0".into());
            // An example is no test target, so its `#[cfg(test)]` code is
            // never compiled by `cargo check`; rust-analyzer indexes it.
            // `--test` compiles it (its `main` too). No example in the
            // workspace has `cfg(not(test))` code (checked 2026-12-07).
            // (On the host only: a wasm build has no test harness to run.)
            if is_example(&rest, &src) && !rest.iter().any(|a| a == "--test") && target_arg(&rest).is_empty() {
                // Its test code has never been compiled and may not compile
                // (an example's test calling a trait method it does not
                // import, found 2026-12-07): try with `--test` quietly, and
                // on failure fall back to the ordinary compilation.
                let mut with_test = rest.clone();
                with_test.push("--test".into());
                let tried = std::process::Command::new(&rustc).args(&with_test).output();
                if tried.as_ref().is_ok_and(|o| o.status.success()) {
                    if let Ok(o) = tried {
                        use std::io::Write;
                        let _shown = std::io::stderr().write_all(&o.stderr);
                    }
                    return Some(match write_shard(&mir, &name, &src, &cfg_args(&rest), &target_arg(&rest), &extern_args(&rest)) {
                        Ok(()) => 0,
                        Err(e) => {
                            eprintln!("kovan-cli (rustc wrapper): {e}");
                            1
                        }
                    });
                }
                // Why, in one line: the compiler's first error.
                let why = match &tried {
                    Ok(o) => first_error(&String::from_utf8_lossy(&o.stderr)),
                    Err(e) => e.to_string(),
                };
                eprintln!("kovan-cli (rustc wrapper): {name}: its test code does not compile ({why}); its shard leaves it out");
            }
            shard_of = Some((mir, name, src));
        } else {
            let mir = dir.join(".deps").join(format!("{key}.mir"));
            if let Some(parent) = mir.parent() {
                if let Err(e) = std::fs::create_dir_all(parent) {
                    eprintln!("kovan-cli (rustc wrapper): {}: {e}", parent.display());
                }
            }
            rest.push(format!("--emit=mir={}", mir.display()));
            throwaway = Some(mir);
        }
    }
    let status = std::process::Command::new(&rustc).args(&rest).status();
    let code = match status {
        Ok(s) => s.code().unwrap_or(1),
        Err(e) => {
            eprintln!("kovan-cli (rustc wrapper): running {rustc}: {e}");
            return Some(1);
        }
    };
    if let Some(mir) = throwaway {
        // The dependency's MIR text is not needed, only its metadata.
        let _gone = std::fs::remove_file(mir);
    }
    if code != 0 {
        return Some(code);
    }
    if let Some((mir, name, src)) = shard_of {
        match write_shard(&mir, &name, &src, &cfg_args(&rest), &target_arg(&rest), &extern_args(&rest)) {
            Ok(()) => {}
            Err(e) => {
                eprintln!("kovan-cli (rustc wrapper): {e}");
                return Some(1);
            }
        }
    }
    Some(code)
}

/// Parse `mir` with the adapter the canary chose and write its shard
/// beside it (`<key>.shard.json`), removing the MIR text.
fn write_shard(mir: &Path, name: &str, src: &str, cfg: &[String], target: &str, externs: &[String]) -> Result<(), String> {
    let id = std::env::var(MIR_ADAPTER_ENV).unwrap_or_default();
    let adapter = match MirAdapter::from_id(&id) {
        Some(a) => a,
        None => return Err(format!("no MIR adapter named {id:?} ({MIR_ADAPTER_ENV}); run through `kovan-cli mir-calls`")),
    };
    let text = match std::fs::read_to_string(mir) {
        Ok(t) => t,
        Err(e) => return Err(format!("{}: {e}", mir.display())),
    };
    let shard = MirShard {
        schema: SHARD_SCHEMA,
        adapter: adapter.id().into(),
        rustc: std::env::var(MIR_RUSTC_ENV).unwrap_or_default(),
        crate_name: name.into(),
        src: src.into(),
        cfg: cfg.to_vec(),
        target: target.to_string(),
        externs: externs.to_vec(),
        pass: std::env::var(MIR_PASS_ENV).unwrap_or_default(),
        functions: adapter.parse(&text),
    };
    let json = match serde_json::to_string(&shard) {
        Ok(j) => j,
        Err(e) => return Err(format!("{name}: {e}")),
    };
    let out = mir.with_extension("shard.json");
    if let Err(e) = std::fs::write(&out, json) {
        return Err(format!("{}: {e}", out.display()));
    }
    let _gone = std::fs::remove_file(mir);
    Ok(())
}

/// The values of a compilation's `--cfg` arguments (`feature="std"`).
/// The crate names of a rustc command line's `--extern name=path` (and
/// `--extern name`) arguments, sorted, each once.
fn extern_args(args: &[String]) -> Vec<String> {
    let mut out = BTreeSet::new();
    for (i, a) in args.iter().enumerate() {
        let spec = match a.strip_prefix("--extern=") {
            Some(v) => Some(v.to_string()),
            None if a == "--extern" => args.get(i + 1).cloned(),
            None => None,
        };
        if let Some(spec) = spec {
            let name = spec.split('=').next().unwrap_or("").trim();
            // `priv:name` / `noprelude:name` options.
            let name = name.rsplit(':').next().unwrap_or(name);
            if !name.is_empty() {
                out.insert(name.to_string());
            }
        }
    }
    out.into_iter().collect()
}

/// The `--target` of a rustc command line (`--target x` or `--target=x`);
/// empty when there is none (the host).
fn target_arg(args: &[String]) -> String {
    for (i, a) in args.iter().enumerate() {
        if a == "--target" {
            return args.get(i + 1).cloned().unwrap_or_default();
        }
        if let Some(v) = a.strip_prefix("--target=") {
            return v.to_string();
        }
    }
    String::new()
}

fn cfg_args(args: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for (i, a) in args.iter().enumerate() {
        if a == "--cfg" {
            if let Some(v) = args.get(i + 1) {
                out.push(v.clone());
            }
        } else if let Some(v) = a.strip_prefix("--cfg=") {
            out.push(v.to_string());
        }
    }
    out
}

/// Whether a compilation is an example's: a binary whose source is under
/// an `examples` folder.
fn is_example(args: &[String], src: &str) -> bool {
    let bin = args.windows(2).any(|w| w[0] == "--crate-type" && w[1] == "bin");
    bin && (src.contains("/examples/") || src.starts_with("examples/"))
}

/// Whether a compilation is `cargo check`'s (`--emit` with metadata and no
/// link): build scripts and proc macros, which link, are left alone.
fn is_check_mode(args: &[String]) -> bool {
    let mut emit = None;
    for (i, a) in args.iter().enumerate() {
        if let Some(v) = a.strip_prefix("--emit=") {
            emit = Some(v.to_string());
        } else if a == "--emit" {
            emit = args.get(i + 1).cloned();
        }
    }
    match emit {
        Some(e) => e.split(',').any(|k| k.starts_with("metadata")) && !e.split(',').any(|k| k.starts_with("link")),
        None => false,
    }
}

/// The crate name and source root of a compilation worth a MIR file: one
/// with a `--crate-name` and a `.rs` input, not a build script and not a
/// `--print` query.
fn compilation(args: &[String]) -> Option<(String, String)> {
    if args.iter().any(|a| a == "--print" || a.starts_with("--print=")) {
        return None;
    }
    let i = args.iter().position(|a| a == "--crate-name")?;
    let name = args.get(i + 1)?.clone();
    if name == "build_script_build" || name.starts_with("build_script_") {
        return None;
    }
    let src = args.iter().find(|a| a.ends_with(".rs") && !a.starts_with('-'))?.clone();
    Some((name, src))
}

/// The value of codegen option `opt` (`-C opt=v` or `-Copt=v`).
fn codegen_value(args: &[String], opt: &str) -> Option<String> {
    let prefix = format!("{opt}=");
    for (i, a) in args.iter().enumerate() {
        let v = if a == "-C" {
            args.get(i + 1).and_then(|n| n.strip_prefix(prefix.as_str()))
        } else {
            a.strip_prefix("-C").and_then(|n| n.strip_prefix(prefix.as_str()))
        };
        if let Some(v) = v {
            return Some(v.to_string());
        }
    }
    None
}

/// The suffix cargo gives a compilation's outputs (`-C extra-filename`,
/// `-<hash>`), which also names its shard; `-<metadata>` or `-0` without.
fn unit_suffix(args: &[String]) -> String {
    match codegen_value(args, "extra-filename") {
        Some(v) => v,
        None => format!("-{}", codegen_value(args, "metadata").unwrap_or_else(|| "0".into())),
    }
}

/// One function of a MIR file and what it calls.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MirFn {
    /// The header's path (`<impl at a.rs:2:1: 2:10>::cells`, `geo::area`,
    /// `caller::{closure#0}`).
    pub header: String,
    /// Callees as printed, with `true` for a function passed as a value.
    pub calls: Vec<(String, bool)>,
}

/// The index of the first `open` of `s` at bracket depth 0 (`<>`, `{}`,
/// `()` and `[]` counted; the `>` of an arrow `->` is not a bracket), from
/// `from`.
fn top_level(s: &str, from: usize, open: char) -> Option<usize> {
    let mut depth: i32 = 0;
    let mut prev = ' ';
    for (i, c) in s.char_indices().skip_while(|(i, _)| *i < from) {
        if c == open && depth == 0 {
            return Some(i);
        }
        match c {
            '<' | '{' | '(' | '[' => depth += 1,
            '>' if prev == '-' => {}
            '>' | '}' | ')' | ']' => depth -= 1,
            _ => {}
        }
        prev = c;
    }
    None
}

/// The function items named in a MIR local's type (`&fn(f64) -> f64
/// {target}` -> `target`): each `fn(..)` signature followed by `{path}`.
/// Closure and coroutine types (`{closure@..}`) are not items.
/// The first error of a rustc run's diagnostics, in one line: from
/// `--error-format=json` lines (what cargo asks for), else the first line
/// starting `error`; empty when there is none.
fn first_error(stderr: &str) -> String {
    for line in stderr.lines() {
        if line.starts_with('{') {
            match serde_json::from_str::<serde_json::Value>(line) {
                Ok(v) if v["level"] == "error" => {
                    let message = v["message"].as_str().unwrap_or("").to_string();
                    let at = v["spans"].get(0).map(|sp| format!(" at {}:{}", sp["file_name"].as_str().unwrap_or(""), sp["line_start"])).unwrap_or_default();
                    return format!("{message}{at}");
                }
                Ok(_) | Err(_) => {}
            }
        } else if line.starts_with("error") {
            return line.to_string();
        }
    }
    String::new()
}

/// The function a promoted constant's header belongs to:
/// `const caller::promoted[0]: &Spec = {` gives `caller`. Any other line
/// gives `None`.
fn promoted_owner(line: &str) -> Option<String> {
    let rest = line.strip_prefix("const ")?;
    if !line.ends_with('{') {
        return None;
    }
    let at = rest.find("::promoted[")?;
    Some(rest[..at].to_string())
}

/// Adds a promoted constant's body (whose header is its owner's) to the
/// owner's calls, keeping each call once, instead of standing as a second
/// function of the same name. rustc prints a body's promoted constants
/// after the body. One whose owner is no function read (a `const` or
/// `static` item's, `const ACETONE::promoted[0]`) is dropped: it is in no
/// function's body.
fn merge_promoted(out: &mut Vec<MirFn>, f: MirFn) {
    match out.iter_mut().rev().find(|g| g.header == f.header) {
        Some(owner) => {
            for c in f.calls {
                if !owner.calls.contains(&c) {
                    owner.calls.push(c);
                }
            }
        }
        None => {}
    }
}

fn fn_items_in_type(decl: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut from = 0usize;
    while let Some(i) = decl[from..].find("fn(") {
        let at = from + i;
        from = at + 3;
        let Some(close) = top_level(decl, at + 3, ')') else { continue };
        let after = &decl[close + 1..];
        let Some(brace) = top_level(after, 0, '{') else { continue };
        let between = after[..brace].trim();
        if !(between.is_empty() || between.starts_with("->")) || between.contains(';') || between.contains('=') {
            continue;
        }
        let body = &after[brace + 1..];
        let Some(end) = top_level(body, 0, '}') else { continue };
        let item = body[..end].trim();
        if !item.is_empty() && !item.contains('@') {
            out.push(item.to_string());
        }
    }
    out
}

/// Every function of a MIR text dump and its calls (module doc, step 2):
/// [`MirAdapter::TextV1`]. Reads only `fn` headers at column 0, call
/// terminators and function-pointer coercions (a function item stored as a
/// value, added 2026-12-07, shard schema 2); every other line is skipped.
pub fn parse_mir_text_v1(text: &str) -> Vec<MirFn> {
    let mut out = Vec::new();
    let mut current: Option<MirFn> = None;
    let mut in_promoted = false;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("fn ") {
            if let Some(f) = current.take() {
                out.push(f);
            }
            let end = top_level(rest, 0, '(').unwrap_or(rest.len());
            current = Some(MirFn { header: rest[..end].to_string(), calls: Vec::new() });
            in_promoted = false;
            continue;
        }
        // A constant rustc promoted out of a function body
        // (`&Spec { f: target, .. }`, `&[a, b]`) is printed after the
        // function as `const caller::promoted[0]: &Spec = {`; its calls and
        // function values are the function's (schema 6).
        if let Some(owner) = promoted_owner(line) {
            if let Some(f) = current.take() {
                out.push(f);
            }
            current = Some(MirFn { header: owner, calls: Vec::new() });
            in_promoted = true;
            continue;
        }
        if line == "}" {
            if let Some(f) = current.take() {
                match in_promoted {
                    true => merge_promoted(&mut out, f),
                    false => out.push(f),
                }
            }
            in_promoted = false;
            continue;
        }
        let Some(f) = current.as_mut() else { continue };
        let t = line.trim();
        // A local whose type is a function item holds that function as a
        // value (`&target`, `&mut target`, `let g = target;`):
        // `let _3: &fn(f64) -> f64 {target};` (schema 5).
        if t.starts_with("let ") {
            for item in fn_items_in_type(t) {
                if !f.calls.iter().any(|(c, v)| *v && *c == item) {
                    f.calls.push((item, true));
                }
            }
            continue;
        }
        // A function item made a function pointer (stored in an array, a
        // field, a variable): `_2 = a as fn(f64) -> f64 (PointerCoercion(ReifyFnPointer(..), ..));`.
        if t.contains("(PointerCoercion(ReifyFnPointer") {
            if let Some((_, rhs)) = t.split_once(" = ") {
                if let Some(at) = top_level(rhs, 0, ' ') {
                    let item = rhs[..at].trim();
                    if rhs[at..].starts_with(" as ") && !item.starts_with('_') && item.chars().next().is_some_and(|c| c.is_alphabetic() || c == '<') {
                        f.calls.push((item.to_string(), true));
                    }
                }
            }
            continue;
        }
        // `_3 = callee(args) -> [return: bb1, ...];` or `callee(args) -> ...`.
        let call = match t.split_once(" = ") {
            Some((lhs, rhs)) if lhs.starts_with('_') && lhs[1..].chars().all(|c| c.is_ascii_digit()) => rhs,
            _ => t,
        };
        let Some(open) = top_level(call, 0, '(') else { continue };
        let callee = call[..open].trim();
        if callee.is_empty() || top_level(callee, 0, ' ').is_some() {
            continue;
        }
        let tail = &call[open..];
        let Some(close) = top_level(tail, 1, ')') else { continue };
        if !tail[close..].starts_with(") -> ") {
            continue;
        }
        if matches!(callee, "drop" | "assert" | "switchInt" | "resume" | "goto") || callee.starts_with('&') {
            continue;
        }
        f.calls.push((callee.to_string(), false));
        // Function items passed as arguments: anything not a local or a
        // constant (`_1`, `move _2`, `copy _3`, `const ..`).
        let args = &tail[1..close];
        let mut start = 0usize;
        let mut pieces = Vec::new();
        loop {
            match top_level(args, start, ',') {
                Some(i) => {
                    pieces.push(args[start..i].trim().to_string());
                    start = i + 1;
                }
                None => {
                    pieces.push(args[start..].trim().to_string());
                    break;
                }
            }
        }
        for a in pieces {
            let local = a.starts_with('_') || a.starts_with("move ") || a.starts_with("copy ") || a.starts_with("const ") || a.starts_with('&') || a.is_empty();
            if !local && a.chars().next().is_some_and(|c| c.is_alphabetic() || c == '<') {
                f.calls.push((a, true));
            }
        }
    }
    if let Some(f) = current.take() {
        out.push(f);
    }
    out
}

/// One function-level edge: caller and callee as (file, 1-based line of the
/// name), and whether it is a function value.
pub type MirEdge = ((String, u32), (String, u32), bool);

/// What [`edges_from_dir`] found.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MirReport {
    pub shards: usize,
    pub functions: usize,
    pub calls: usize,
    pub outside: usize,
    pub ambiguous: usize,
    pub unplaced_callers: usize,
    /// With `KOVAN_MIR_DUMP` set (diagnosis): the headers not placed, and
    /// (caller, callee as printed) of each ambiguous call.
    pub unplaced: Vec<String>,
    pub ambiguous_calls: Vec<(String, u32, String)>,
    /// With `KOVAN_MIR_DUMP`: every call of a placed caller, as printed,
    /// with where it was placed.
    pub(crate) raw: Vec<(String, u32, String, MirTarget)>,
    /// Every function placed (file, 1-based line), with or without calls.
    pub callers: BTreeSet<(String, u32)>,
    pub edges: BTreeSet<MirEdge>,
    /// Per placed caller, per callee name, where the compiler's calls of
    /// that name went ([`placement_key`]) and how many there were: summed
    /// over one compilation (a closure counts with its function), the most
    /// of any one compilation (the passes overlap). Calls only, not
    /// function values. A call site is answered from the compiler only
    /// when these say which function it is (GitHub #2070).
    pub call_names: CallNames,
}

/// [`MirReport::call_names`]: caller (file, 1-based line) -> callee name
/// -> placement ([`placement_key`]) -> number of calls.
pub type CallNames = std::collections::HashMap<(String, u32), std::collections::HashMap<String, BTreeMap<String, u32>>>;

/// A placement as a [`CallNames`] key: `file:line` for a workspace
/// function, `?` for an ambiguous one, empty for outside the workspace.
pub(crate) fn placement_key(t: &MirTarget) -> String {
    match t {
        MirTarget::Here(f, l) => format!("{f}:{l}"),
        MirTarget::Ambiguous => "?".to_string(),
        MirTarget::Outside => String::new(),
    }
}

/// Merges one compilation's `CallNames` into `into`, keeping the larger
/// count of each (caller, name, placement).
fn merge_call_names_max(into: &mut CallNames, one: CallNames) {
    for (caller, names) in one {
        let at = into.entry(caller).or_default();
        for (name, places) in names {
            let n = at.entry(name).or_default();
            for (place, count) in places {
                let c = n.entry(place).or_insert(0);
                if count > *c {
                    *c = count;
                }
            }
        }
    }
}

/// The shards (`*.shard.json`) in `dir`, by file stem.
pub fn read_shards(dir: &Path) -> Result<BTreeMap<String, MirShard>, String> {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) => return Err(format!("{}: {e}", dir.display())),
    };
    let mut out = BTreeMap::new();
    for entry in entries {
        let path = match entry {
            Ok(e) => e.path(),
            Err(_) => continue,
        };
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let Some(key) = name.strip_suffix(".shard.json") else { continue };
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        match serde_json::from_str::<MirShard>(&text) {
            Ok(s) => {
                out.insert(key.to_string(), s);
            }
            // An unreadable shard (an older layout) is as good as missing.
            Err(_) => continue,
        }
    }
    Ok(out)
}

/// Every workspace edge of `shards`, placed with `resolver`. The source
/// root a shard records is made workspace-relative against `root`.
pub(crate) fn edges_of_shards<'a>(root: &Path, shards: impl Iterator<Item = &'a MirShard> + Clone, resolver: &mut SynResolver) -> MirReport {
    let list: Vec<&MirShard> = shards.collect();
    // Each crate's features decide its declarations' `feature` cfgs.
    for shard in &list {
        resolver.set_crate_cfg(&relative_source(root, &shard.src), &shard.pass, &shard.target, &shard.cfg);
    }
    // A shard compiled for another target (wasm) is placed with that
    // target's cfg.
    let targets: BTreeSet<String> = list.iter().map(|s| s.target.clone()).filter(|t| !t.is_empty()).collect();
    for t in &targets {
        resolver.set_target_cfg(t, &target_cfg(root, t));
    }
    // What each compilation can load: the closure of its `--extern`
    // crates through the workspace libraries' own, for its target.
    let mut lib_externs: std::collections::HashMap<(String, String, String), BTreeSet<String>> = std::collections::HashMap::new();
    for shard in &list {
        if resolver.is_library_source(&relative_source(root, &shard.src)) {
            lib_externs.entry((shard.pass.clone(), shard.target.clone(), shard.crate_name.clone())).or_default().extend(shard.externs.iter().cloned());
        }
    }
    let threads = placing_threads(list.len());
    // First every compiled function's place: a callee must be one of them
    // (or bodiless), which rules out declarations configured out.
    let parts = {
        let r = &*resolver;
        in_parallel(list.len(), threads, || (), |_, i| {
            let shard = list[i];
            r.set_active_target(&shard.target);
            r.set_active_pass(&shard.pass);
            r.set_active_deps(loadable_members(shard, r, &lib_externs));
            let src = relative_source(root, &shard.src);
            let mut here = Vec::new();
            for f in &shard.functions {
                if let MirTarget::Here(file, line) = r.mir_caller(&src, &f.header) {
                    here.push((file, line));
                }
            }
            here
        })
    };
    let compiled: std::collections::HashSet<(String, u32)> = parts.into_iter().flatten().collect();
    resolver.set_compiled(compiled);
    let resolver = &*resolver;
    let keep = std::env::var_os("KOVAN_MIR_DUMP").is_some();
    let trace_of = std::env::var("KOVAN_MIR_TRACE").ok();
    // Then each shard's calls, a memo per thread; merged in shard order.
    let parts = in_parallel(
        list.len(),
        threads,
        std::collections::HashMap::new,
        |memo, i| place_shard(root, list[i], resolver, loadable_members(list[i], resolver, &lib_externs), memo, keep, trace_of.as_deref()),
    );
    let mut rep = MirReport::default();
    for p in parts {
        rep.shards += 1;
        rep.functions += p.functions;
        rep.calls += p.calls;
        rep.outside += p.outside;
        rep.ambiguous += p.ambiguous;
        rep.unplaced_callers += p.unplaced_callers;
        rep.unplaced.extend(p.unplaced);
        rep.ambiguous_calls.extend(p.ambiguous_calls);
        rep.raw.extend(p.raw);
        rep.callers.extend(p.callers);
        rep.edges.extend(p.edges);
        merge_call_names_max(&mut rep.call_names, p.names);
    }
    // Later questions (the graph's own call sites) are the host's.
    resolver.set_active_target("");
    resolver.set_active_pass("");
    resolver.set_active_deps(None);
    rep
}

/// Threads for placing `shards` shards: the machine's, at most one per
/// shard.
fn placing_threads(shards: usize) -> usize {
    let cores = match std::thread::available_parallelism() {
        Ok(n) => n.get(),
        Err(_) => 1,
    };
    cores.min(shards).max(1)
}

/// `work(state, i)` for every `i` in `0..n` on `threads` scoped threads,
/// each with its own `state` from `init`; the results in `i` order, so the
/// caller sees what a loop would have produced.
fn in_parallel<T: Send, S>(n: usize, threads: usize, init: impl Fn() -> S + Sync, work: impl Fn(&mut S, usize) -> T + Sync) -> Vec<T> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut done: Vec<(usize, T)> = std::thread::scope(|scope| {
        let mut handles = Vec::new();
        for _ in 0..threads {
            handles.push(scope.spawn(|| {
                let mut state = init();
                let mut out = Vec::new();
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if i >= n {
                        break;
                    }
                    out.push((i, work(&mut state, i)));
                }
                out
            }));
        }
        let mut all = Vec::new();
        for h in handles {
            match h.join() {
                Ok(part) => all.extend(part),
                // A placing thread panicked: the same panic as on one thread.
                Err(e) => std::panic::resume_unwind(e),
            }
        }
        all
    });
    done.sort_by_key(|(i, _)| *i);
    done.into_iter().map(|(_, t)| t).collect()
}

/// The members `shard`'s compilation can load: the closure of its
/// `--extern` crates through the workspace libraries' own
/// (`lib_externs`), for its pass and target; `None` when it names none.
fn loadable_members(
    shard: &MirShard,
    resolver: &SynResolver,
    lib_externs: &std::collections::HashMap<(String, String, String), BTreeSet<String>>,
) -> Option<std::collections::HashSet<usize>> {
    if shard.externs.is_empty() {
        return None;
    }
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut stack: Vec<String> = shard.externs.clone();
    let mut out = std::collections::HashSet::new();
    while let Some(name) = stack.pop() {
        if !seen.insert(name.clone()) {
            continue;
        }
        if let Some(k) = resolver.member_of_lib(&name) {
            out.insert(k);
            // That library as this pass compiled it, or as the default
            // build did when the pass compiled it the same way.
            let next = lib_externs.get(&(shard.pass.clone(), shard.target.clone(), name.clone())).or_else(|| lib_externs.get(&(String::new(), shard.target.clone(), name.clone())));
            if let Some(next) = next {
                stack.extend(next.iter().cloned());
            }
        }
    }
    Some(out)
}

/// One shard's placed calls ([`place_shard`]), merged into a
/// [`MirReport`] in shard order.
#[derive(Debug, Default)]
struct ShardPlacement {
    functions: usize,
    calls: usize,
    outside: usize,
    ambiguous: usize,
    unplaced_callers: usize,
    unplaced: Vec<String>,
    ambiguous_calls: Vec<(String, u32, String)>,
    raw: Vec<(String, u32, String, MirTarget)>,
    callers: Vec<(String, u32)>,
    edges: Vec<MirEdge>,
    names: CallNames,
}

/// The calls of one shard placed, on the calling thread: the loop body of
/// [`edges_of_shards_serial`], with the compilation `deps` can load and a
/// `memo` this thread keeps across its shards.
fn place_shard(
    root: &Path,
    shard: &MirShard,
    resolver: &SynResolver,
    deps: Option<std::collections::HashSet<usize>>,
    memo: &mut std::collections::HashMap<(String, String, String), (MirTarget, String)>,
    keep: bool,
    trace_of: Option<&str>,
) -> ShardPlacement {
    let mut p = ShardPlacement::default();
    resolver.set_active_target(&shard.target);
    resolver.set_active_pass(&shard.pass);
    resolver.set_active_deps(deps);
    let src = relative_source(root, &shard.src);
    for f in &shard.functions {
        p.functions += 1;
        // The `#[test]` harness's closure (`<test>::{closure#0}` calling
        // the test and `assert_test_result`): not the test's own code.
        if f.header.ends_with("::{closure#0}") && f.calls.iter().any(|(c, _)| c.starts_with("assert_test_result") || c.contains("::assert_test_result")) {
            continue;
        }
        let caller = match resolver.mir_caller(&src, &f.header) {
            MirTarget::Here(file, line) => (file, line),
            other => {
                if trace_of.is_some_and(|t| f.header.contains(t)) {
                    eprintln!("unplaced {} (compilation {src}) => {other:?}", f.header);
                    eprintln!("      {}", resolver.explain(&src, &mir_path(&f.header).name));
                }
                p.unplaced_callers += 1;
                if keep {
                    p.unplaced.push(f.header.clone());
                }
                continue;
            }
        };
        p.callers.push(caller.clone());
        let trace = trace_of.is_some_and(|t| t == format!("{}:{}", caller.0, caller.1));
        if trace {
            eprintln!("trace {}:{} = {}", caller.0, caller.1, f.header);
            for (callee, value) in &f.calls {
                let placed = resolver.mir_callee(&caller.0, callee);
                eprintln!("    {callee}{} => {:?}", if *value { " (value)" } else { "" }, placed);
                if placed != MirTarget::Here(String::new(), 0) && std::env::var_os("KOVAN_MIR_EXPLAIN").is_some() {
                    eprintln!("      {}", resolver.explain(&caller.0, &mir_path(callee).name));
                }
            }
        }
        for (callee, value) in &f.calls {
            p.calls += 1;
            let key = (caller.0.clone(), callee.clone(), format!("{}|{}|{}", shard.pass, shard.target, shard.externs.join(",")));
            let (placed, name) = match memo.get(&key) {
                Some(t) => t.clone(),
                None => {
                    let t = resolver.mir_callee(&caller.0, callee);
                    let name = mir_path(callee).name;
                    memo.insert(key, (t.clone(), name.clone()));
                    (t, name)
                }
            };
            if !*value {
                *p.names.entry(caller.clone()).or_default().entry(name).or_default().entry(placement_key(&placed)).or_insert(0) += 1;
            }
            if keep {
                p.raw.push((caller.0.clone(), caller.1, callee.clone(), placed.clone()));
            }
            match placed {
                MirTarget::Here(file, line) => p.edges.push((caller.clone(), (file, line), *value)),
                MirTarget::Ambiguous => {
                    p.ambiguous += 1;
                    if keep {
                        p.ambiguous_calls.push((caller.0.clone(), caller.1, callee.clone()));
                    }
                }
                MirTarget::Outside => p.outside += 1,
            }
        }
    }
    p
}

/// [`edges_of_shards`] on one thread: the function as it was before
/// placing ran in parallel (GitHub #2071 item 3), kept unchanged as the
/// oracle the parallel one is checked against
/// (`placing_in_parallel_changes_nothing`, and on the workspace's own
/// shards, `the_parallel_placement_equals_the_serial_on_this_workspace`).
// The oracle: called by the differential tests here and by the ports'
// own (multiphysics-lsp), not by kovan's commands.
#[allow(dead_code)]
pub(crate) fn edges_of_shards_serial<'a>(root: &Path, shards: impl Iterator<Item = &'a MirShard> + Clone, resolver: &mut SynResolver) -> MirReport {
    // Each crate's features decide its declarations' `feature` cfgs.
    for shard in shards.clone() {
        resolver.set_crate_cfg(&relative_source(root, &shard.src), &shard.pass, &shard.target, &shard.cfg);
    }
    // A shard compiled for another target (wasm) is placed with that
    // target's cfg.
    let targets: BTreeSet<String> = shards.clone().map(|s| s.target.clone()).filter(|t| !t.is_empty()).collect();
    for t in &targets {
        resolver.set_target_cfg(t, &target_cfg(root, t));
    }
    // What each compilation can load: the closure of its `--extern`
    // crates through the workspace libraries' own, for its target.
    let mut lib_externs: std::collections::HashMap<(String, String, String), BTreeSet<String>> = std::collections::HashMap::new();
    for shard in shards.clone() {
        if resolver.is_library_source(&relative_source(root, &shard.src)) {
            lib_externs.entry((shard.pass.clone(), shard.target.clone(), shard.crate_name.clone())).or_default().extend(shard.externs.iter().cloned());
        }
    }
    let loadable = |shard: &MirShard, resolver: &SynResolver| -> Option<std::collections::HashSet<usize>> {
        if shard.externs.is_empty() {
            return None;
        }
        let mut seen: BTreeSet<String> = BTreeSet::new();
        let mut stack: Vec<String> = shard.externs.clone();
        let mut out = std::collections::HashSet::new();
        while let Some(name) = stack.pop() {
            if !seen.insert(name.clone()) {
                continue;
            }
            if let Some(k) = resolver.member_of_lib(&name) {
                out.insert(k);
                // That library as this pass compiled it, or as the default
                // build did when the pass compiled it the same way.
                let next = lib_externs.get(&(shard.pass.clone(), shard.target.clone(), name.clone())).or_else(|| lib_externs.get(&(String::new(), shard.target.clone(), name.clone())));
                if let Some(next) = next {
                    stack.extend(next.iter().cloned());
                }
            }
        }
        Some(out)
    };
    // First every compiled function's place: a callee must be one of them
    // (or bodiless), which rules out declarations configured out.
    let mut compiled = std::collections::HashSet::new();
    for shard in shards.clone() {
        resolver.set_active_target(&shard.target);
        resolver.set_active_pass(&shard.pass);
        resolver.set_active_deps(loadable(shard, resolver));
        let src = relative_source(root, &shard.src);
        for f in &shard.functions {
            if let MirTarget::Here(file, line) = resolver.mir_caller(&src, &f.header) {
                compiled.insert((file, line));
            }
        }
    }
    resolver.set_compiled(compiled);
    let resolver = &*resolver;
    let mut rep = MirReport::default();
    let mut memo: std::collections::HashMap<(String, String, String), (MirTarget, String)> = std::collections::HashMap::new();
    let keep = std::env::var_os("KOVAN_MIR_DUMP").is_some();
    // Diagnosis: `KOVAN_MIR_TRACE=<file>:<line>` prints that caller's calls
    // as the compiler printed them and where each was placed; any other
    // text prints the unplaced headers containing it.
    let trace_of = std::env::var("KOVAN_MIR_TRACE").ok();
    for shard in shards {
        rep.shards += 1;
        let mut names_here: CallNames = std::collections::HashMap::new();
        resolver.set_active_target(&shard.target);
        resolver.set_active_pass(&shard.pass);
        resolver.set_active_deps(loadable(shard, resolver));
        let src = relative_source(root, &shard.src);
        for f in &shard.functions {
            rep.functions += 1;
            // The `#[test]` harness's closure (`<test>::{closure#0}` calling
            // the test and `assert_test_result`): not the test's own code.
            if f.header.ends_with("::{closure#0}") && f.calls.iter().any(|(c, _)| c.starts_with("assert_test_result") || c.contains("::assert_test_result")) {
                continue;
            }
            let caller = match resolver.mir_caller(&src, &f.header) {
                MirTarget::Here(file, line) => (file, line),
                other => {
                    // Diagnosis: a header containing the traced text that
                    // was not placed, with its compilation's root.
                    if trace_of.as_ref().is_some_and(|t| f.header.contains(t.as_str())) {
                        eprintln!("unplaced {} (compilation {src}) => {other:?}", f.header);
                        eprintln!("      {}", resolver.explain(&src, &mir_path(&f.header).name));
                    }
                    rep.unplaced_callers += 1;
                    if keep {
                        rep.unplaced.push(f.header.clone());
                    }
                    continue;
                }
            };
            rep.callers.insert(caller.clone());
            let trace = trace_of.as_ref().is_some_and(|t| *t == format!("{}:{}", caller.0, caller.1));
            if trace {
                eprintln!("trace {}:{} = {}", caller.0, caller.1, f.header);
                for (callee, value) in &f.calls {
                    let placed = resolver.mir_callee(&caller.0, callee);
                    eprintln!("    {callee}{} => {:?}", if *value { " (value)" } else { "" }, placed);
                    if placed != MirTarget::Here(String::new(), 0) && std::env::var_os("KOVAN_MIR_EXPLAIN").is_some() {
                        eprintln!("      {}", resolver.explain(&caller.0, &mir_path(callee).name));
                    }
                }
            }
            for (callee, value) in &f.calls {
                rep.calls += 1;
                // The same callee text from the same file places the same
                // way: placed once.
                let key = (caller.0.clone(), callee.clone(), format!("{}|{}|{}", shard.pass, shard.target, shard.externs.join(",")));
                let (placed, name) = match memo.get(&key) {
                    Some(t) => t.clone(),
                    None => {
                        let t = resolver.mir_callee(&caller.0, callee);
                        let name = mir_path(callee).name;
                        memo.insert(key, (t.clone(), name.clone()));
                        (t, name)
                    }
                };
                if !*value {
                    *names_here.entry(caller.clone()).or_default().entry(name).or_default().entry(placement_key(&placed)).or_insert(0) += 1;
                }
                if keep {
                    rep.raw.push((caller.0.clone(), caller.1, callee.clone(), placed.clone()));
                }
                match placed {
                    MirTarget::Here(file, line) => {
                        rep.edges.insert((caller.clone(), (file, line), *value));
                    }
                    MirTarget::Ambiguous => {
                        rep.ambiguous += 1;
                        if keep {
                            rep.ambiguous_calls.push((caller.0.clone(), caller.1, callee.clone()));
                        }
                    }
                    MirTarget::Outside => rep.outside += 1,
                }
            }
        }
        merge_call_names_max(&mut rep.call_names, names_here);
    }
    // Later questions (the graph's own call sites) are the host's.
    resolver.set_active_target("");
    resolver.set_active_pass("");
    resolver.set_active_deps(None);
    rep
}

/// Give each function the compiler callees of the functions nested in its
/// body too (`fn outer() { fn inner() { g() } .. }`): the compiler places
/// `g` under `inner`, while a reader, and rust-analyzer's graph, sees the
/// call in `outer`'s body (GitHub #2065: 438 of rust-analyzer's edges were
/// these). `table` is caller (file, 1-based line) -> callees; `values`
/// (caller, callee) pairs that were function values follow.
pub(crate) fn merge_nested_callees(
    root: &Path,
    table: &mut std::collections::HashMap<(String, u32), BTreeSet<(String, u32)>>,
    values: &mut std::collections::HashSet<((String, u32), (String, u32))>,
) {
    use super::code_walk::source::FileIndex;
    let mut by_file: BTreeMap<String, Vec<u32>> = BTreeMap::new();
    for (f, l) in table.keys() {
        by_file.entry(f.clone()).or_default().push(*l);
    }
    for (file, lines) in by_file {
        let ix = match std::fs::read_to_string(root.join(&file)) {
            Ok(t) => FileIndex::parse(&t),
            Err(_) => continue,
        };
        // (name line 1-based, body) of this file's functions with entries.
        let fns: Vec<(u32, (u32, u32))> = ix
            .fns
            .iter()
            .filter_map(|d| d.body.map(|b| (d.line + 1, b)))
            .filter(|(l, _)| lines.contains(l))
            .collect();
        for (inner, _) in &fns {
            let outers: Vec<u32> = fns
                .iter()
                .filter(|(o, (a, z))| o != inner && *a <= inner - 1 && inner - 1 <= *z)
                .map(|(o, _)| *o)
                .collect();
            if outers.is_empty() {
                continue;
            }
            let inner_key = (file.clone(), *inner);
            let callees: Vec<(String, u32)> = table.get(&inner_key).map(|c| c.iter().cloned().collect()).unwrap_or_default();
            for o in outers {
                let outer_key = (file.clone(), o);
                for c in &callees {
                    if values.contains(&(inner_key.clone(), c.clone())) {
                        values.insert((outer_key.clone(), c.clone()));
                    }
                }
                table.entry(outer_key).or_default().extend(callees.iter().cloned());
            }
        }
    }
}

/// `src` (as cargo passed it: relative to the workspace or absolute)
/// workspace-relative and `/`-separated.
fn relative_source(root: &Path, src: &str) -> String {
    let p = Path::new(src);
    let rel = match p.strip_prefix(root) {
        Ok(r) => r.to_path_buf(),
        Err(_) => p.to_path_buf(),
    };
    rel.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")
}

/// Every workspace edge in the shards of `dir`.
pub(crate) fn edges_from_dir(root: &Path, dir: &Path, resolver: &mut SynResolver) -> Result<MirReport, String> {
    let shards = read_shards(dir)?;
    Ok(edges_of_shards(root, shards.values(), resolver))
}

/// The canary crate (module doc): one call of each kind kovan must read.
/// Its expected edges are [`CANARY_EDGES`].
pub const CANARY_SRC: &str = "\
pub struct Grid;
impl Grid {
    pub fn cells(&self) -> usize { 1 }
    pub fn twice(&self) -> usize { self.cells() * 2 }
}
pub trait Area { fn area(&self) -> f64; }
impl Area for Grid { fn area(&self) -> f64 { 2.0 } }
pub fn helper(x: u8) -> u8 { x }
pub fn stored(x: u8) -> u8 { x }
pub fn referenced(x: u8) -> u8 { x }
pub fn promoted(x: u8) -> u8 { x }
pub struct Spec { pub f: fn(u8) -> u8 }
pub fn by_spec(s: &Spec) -> u8 { (s.f)(1) }
pub fn by_ref(f: &dyn Fn(u8) -> u8) -> u8 { f(1) }
pub fn generic<T: Area>(t: &T) -> f64 { t.area() }
pub mod geo { pub fn perimeter() -> f64 { 4.0 } }
pub fn caller(g: &Grid, v: Vec<u8>) -> f64 {
    let _a = Some(1u8).map(helper);
    let _b: Vec<u8> = v.iter().map(|x| helper(*x)).collect();
    let _c = g.twice();
    let _d = <Grid as Area>::area(g) + geo::perimeter();
    let f: fn(u8) -> u8 = helper;
    let _e = f(1);
    let _t: [fn(u8) -> u8; 1] = [stored];
    let _r = by_ref(&referenced);
    let _p = by_spec(&Spec { f: promoted });
    generic(g)
}
";

/// (caller's name, callee's name, callee's type, callee's trait, passed as
/// a value) that reading [`CANARY_SRC`]'s MIR must give, as
/// [`canary_edges`] normalises them.
pub const CANARY_EDGES: [(&str, &str, &str, &str, bool); 12] = [
    ("caller", "referenced", "", "", true),
    ("caller", "promoted", "", "", true),
    ("caller", "stored", "", "", true),
    ("twice", "cells", "Grid", "", false),
    ("generic", "area", "T", "Area", false),
    ("caller", "helper", "", "", true),
    ("caller", "helper", "", "", false),
    ("caller", "twice", "Grid", "", false),
    ("caller", "area", "Grid", "Area", false),
    ("caller", "perimeter", "", "", false),
    ("caller", "generic", "", "", false),
    ("caller", "map", "Option", "", false),
];

/// The edges of a parsed MIR dump, normalised as [`CANARY_EDGES`] lists
/// them: closures fold into their function; an impl's method is named by
/// its method name; a path's type is its last capitalised segment.
pub fn canary_edges(fns: &[MirFn]) -> BTreeSet<(String, String, String, String, bool)> {
    let mut out = BTreeSet::new();
    for f in fns {
        let base = match f.header.find("::{closure#") {
            Some(i) => &f.header[..i],
            None => f.header.as_str(),
        };
        let caller = match base.rfind(">::") {
            Some(i) if base.starts_with("<impl at ") => base[i + 3..].to_string(),
            _ => mir_path(base).name,
        };
        for (callee, value) in &f.calls {
            let p = mir_path(callee);
            let ty = match (&p.self_ty, p.segs.last()) {
                (Some(t), _) => t.clone(),
                (None, Some(s)) if s.chars().next().is_some_and(char::is_uppercase) => s.clone(),
                _ => String::new(),
            };
            out.insert((caller.clone(), p.name, ty, p.trait_name.unwrap_or_default(), *value));
        }
    }
    out
}

/// The canary's scratch folder, removed on drop.
struct CanaryDir(PathBuf);

impl Drop for CanaryDir {
    fn drop(&mut self) {
        let _gone = std::fs::remove_dir_all(&self.0);
    }
}

/// Check the adapters against the toolchain `cargo` would use in `root`
/// (module doc): compile [`CANARY_SRC`] with `--emit=mir` and return the
/// first adapter whose reading contains every [`CANARY_EDGES`] entry, with
/// the `rustc -V` line. `Err` names what each adapter missed.
pub fn canary(root: &Path) -> Result<(MirAdapter, String), String> {
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
    let version = match std::process::Command::new(&rustc).current_dir(root).arg("-V").output() {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).trim().to_string(),
        Ok(o) => return Err(format!("{rustc} -V: {}", String::from_utf8_lossy(&o.stderr).trim())),
        Err(e) => return Err(format!("{rustc}: {e}")),
    };
    let dir = CanaryDir(std::env::temp_dir().join(format!("kovan-mir-canary-{}", std::process::id())));
    if let Err(e) = std::fs::create_dir_all(&dir.0) {
        return Err(format!("{}: {e}", dir.0.display()));
    }
    let src = dir.0.join("kovan_canary.rs");
    if let Err(e) = std::fs::write(&src, CANARY_SRC) {
        return Err(format!("{}: {e}", src.display()));
    }
    let mir = dir.0.join("kovan_canary.mir");
    let out = std::process::Command::new(&rustc)
        .current_dir(root)
        .args(["--edition", "2021", "--crate-type", "lib", "--crate-name", "kovan_canary", "-Copt-level=0"])
        .arg(format!("--emit=metadata,mir={}", mir.display()))
        .arg("--out-dir")
        .arg(&dir.0)
        .arg(&src)
        .output();
    match out {
        Ok(o) if o.status.success() => {}
        Ok(o) => return Err(format!("{version}: the canary did not compile: {}", String::from_utf8_lossy(&o.stderr).trim())),
        Err(e) => return Err(format!("{rustc}: {e}")),
    }
    let text = match std::fs::read_to_string(&mir) {
        Ok(t) => t,
        Err(e) => return Err(format!("{version}: no MIR written ({}: {e})", mir.display())),
    };
    let mut misses = Vec::new();
    for adapter in MirAdapter::ALL {
        let got = canary_edges(&adapter.parse(&text));
        let missing: Vec<String> = CANARY_EDGES
            .iter()
            .filter(|(c, n, t, tr, v)| !got.contains(&(c.to_string(), n.to_string(), t.to_string(), tr.to_string(), *v)))
            .map(|(c, n, t, tr, v)| format!("{c} -> {t}{}{tr}::{n}{}", if tr.is_empty() { "" } else { " as " }, if *v { " (value)" } else { "" }))
            .collect();
        if missing.is_empty() {
            return Ok((adapter, version));
        }
        misses.push(format!("{}: missed {}", adapter.id(), missing.join(", ")));
    }
    Err(format!(
        "{version} writes MIR no kovan adapter reads ({}); keep the structural (syn) graph, and add an adapter for this format",
        misses.join("; ")
    ))
}

/// Run `cargo check` with kovan-cli as the rustc wrapper (module doc, step
/// 1), keeping one shard per workspace compilation in `out` and building
/// into `target/kovan-mir`. Incremental: cargo recompiles only what
/// changed, a compilation whose shard is missing or stale (another
/// adapter, rustc or schema) is cleaned and compiled again, and shards of
/// compilations cargo no longer makes are removed. Returns the wall time,
/// the adapter and the rustc line.
pub fn generate(root: &Path, out: &Path) -> Result<(std::time::Duration, MirAdapter, String), String> {
    match generate_run(root, out, None) {
        Ok((took, adapter, rustc, _failed)) => Ok((took, adapter, rustc)),
        Err(e) => Err(e),
    }
}

/// One compiler diagnostic of a MIR check (GitHub #2071): a
/// `compiler-message` record of cargo's JSON output, as cargo relays it.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MirDiagnostic {
    /// The pass that compiled it: empty for the default build,
    /// [`WASM_TARGET`] for the wasm pass, [`FEATURES_PASS`] for the
    /// all-features one. The passes overlap, so one warning can come back
    /// once per pass.
    pub pass: String,
    /// cargo's package id of the compiled package.
    pub package_id: String,
    /// The compiled target's name.
    pub target: String,
    /// The package's `Cargo.toml`.
    pub manifest_path: String,
    /// rustc's JSON diagnostic (`level`, `message`, `spans`, `rendered`, ...).
    pub message: serde_json::Value,
}

/// What [`generate_with_diagnostics`] returns.
#[derive(Debug, Clone)]
pub struct MirCheck {
    /// Wall time of the whole check.
    pub took: std::time::Duration,
    /// The adapter the canary chose.
    pub adapter: MirAdapter,
    /// The `rustc -V` line.
    pub rustc: String,
    /// `Some(status)` when the default build failed (an error in the
    /// workspace); its shards are then incomplete, and stale ones were not
    /// cleaned.
    pub failed: Option<String>,
    /// Every compiler diagnostic of the passes, in cargo's order.
    pub diagnostics: Vec<MirDiagnostic>,
}

/// [`generate`], also returning the compiler's diagnostics (GitHub #2071:
/// an editor then needs no second `cargo check` for them). The cargo runs
/// use `--message-format=json`, where [`generate`] lets cargo render the
/// diagnostics to stderr (`json-render-diagnostics`, whose stdout carries
/// none); the rendered text is echoed to stderr, so the log reads as
/// before. The default build also runs with `--keep-going`, and a failure
/// returns `Ok` with [`MirCheck::failed`] set instead of an error: a check
/// that fails is when the diagnostics matter.
pub fn generate_with_diagnostics(root: &Path, out: &Path) -> Result<MirCheck, String> {
    let mut diagnostics = Vec::new();
    match generate_run(root, out, Some(&mut diagnostics)) {
        Ok((took, adapter, rustc, failed)) => Ok(MirCheck { took, adapter, rustc, failed, diagnostics }),
        Err(e) => Err(e),
    }
}

/// The `--message-format` of a cargo run: `json` when the diagnostics are
/// collected (they are then in stdout), else cargo renders them.
fn message_format(collect: bool) -> &'static str {
    match collect {
        true => "--message-format=json",
        false => "--message-format=json-render-diagnostics",
    }
}

/// The `compiler-message` records of cargo's JSON `stdout`, marked with
/// `pass`, each one's rendered text echoed to stderr.
fn diagnostics_of_messages(stdout: &str, pass: &str) -> Vec<MirDiagnostic> {
    let mut out = Vec::new();
    for line in stdout.lines() {
        let v: serde_json::Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(_) => continue,
        };
        if v["reason"] != "compiler-message" {
            continue;
        }
        if let Some(r) = v["message"]["rendered"].as_str() {
            eprint!("{r}");
        }
        out.push(MirDiagnostic {
            pass: pass.to_string(),
            package_id: v["package_id"].as_str().unwrap_or_default().to_string(),
            target: v["target"]["name"].as_str().unwrap_or_default().to_string(),
            manifest_path: v["manifest_path"].as_str().unwrap_or_default().to_string(),
            message: v["message"].clone(),
        });
    }
    out
}

/// [`generate`] and [`generate_with_diagnostics`]: with `diags`, the
/// diagnostics are collected there and a failed default build is returned
/// as its status (the fourth item) instead of an error.
fn generate_run(
    root: &Path,
    out: &Path,
    mut diags: Option<&mut Vec<MirDiagnostic>>,
) -> Result<(std::time::Duration, MirAdapter, String, Option<String>), String> {
    let started = std::time::Instant::now();
    let (adapter, rustc) = canary(root)?;
    ensure_build_layout(&root.join("target").join("kovan-mir"), &rustc)?;
    if let Err(e) = std::fs::create_dir_all(out) {
        return Err(format!("{}: {e}", out.display()));
    }
    let out = match dunce::canonicalize(out) {
        Ok(p) => p,
        Err(e) => return Err(format!("{}: {e}", out.display())),
    };
    let mut cleaned = false;
    loop {
        // A second round (after a clean) reports the diagnostics afresh.
        if let Some(d) = diags.as_mut() {
            d.clear();
        }
        let (failed, units) = match cargo_check_units_with(root, &out, adapter, &rustc, diags.as_deref_mut()) {
            Ok(r) => r,
            Err(e) => return Err(e),
        };
        if let Some(status) = &failed {
            if diags.is_none() {
                return Err(format!("cargo check with the MIR wrapper failed ({status})"));
            }
        }
        // The wasm-only code (web demos, `cfg(target_arch = "wasm32")`
        // halves): compiled for wasm32 too when that target is installed.
        let wasm = cargo_check_wasm_units(root, &out, adapter, &rustc, diags.as_deref_mut());
        // Code behind features the default build leaves off (rust-analyzer
        // indexes it): compiled with every member's features on.
        let features = cargo_check_features_units(root, &out, adapter, &rustc, diags.as_deref_mut());
        if failed.is_some() {
            // With diagnostics only: the shards are incomplete, and the
            // compilations that failed are not stale ones to clean.
            return Ok((started.elapsed(), adapter, rustc, failed));
        }
        let shards = read_shards(&out)?;
        let stale_of = |units: &BTreeMap<String, String>| -> BTreeSet<String> {
            units
                .iter()
                .filter(|(key, _)| match shards.get(*key) {
                    Some(s) => s.schema != SHARD_SCHEMA || s.adapter != adapter.id() || s.rustc != rustc,
                    None => true,
                })
                .map(|(_, pkg)| pkg.clone())
                .collect()
        };
        let mut stale = stale_of(&units);
        stale.extend(stale_of(&features));
        let stale_wasm = stale_of(&wasm);
        for key in shards.keys().filter(|k| !units.contains_key(*k) && !wasm.contains_key(*k) && !features.contains_key(*k)) {
            let _gone = std::fs::remove_file(out.join(format!("{key}.shard.json")));
        }
        if stale.is_empty() && stale_wasm.is_empty() {
            return Ok((started.elapsed(), adapter, rustc, None));
        }
        if cleaned {
            return Err(format!(
                "{} workspace compilations still have no current shard after a clean: {:?}",
                stale.len() + stale_wasm.len(),
                stale.iter().chain(stale_wasm.iter()).collect::<Vec<_>>()
            ));
        }
        // cargo thinks these are fresh, but their shards are missing or were
        // written by another reader: compile them again.
        for (pkgs, target) in [(&stale, None), (&stale_wasm, Some(WASM_TARGET))] {
            if pkgs.is_empty() {
                continue;
            }
            let mut cmd = cargo_command(root);
            cmd.args(["clean", "--release"]);
            if let Some(t) = target {
                cmd.args(["--target", t]);
            }
            for pkg in pkgs {
                cmd.args(["-p", pkg]);
            }
            match cmd.status() {
                Ok(s) if s.success() => {}
                Ok(s) => return Err(format!("cargo clean of stale compilations failed ({s})")),
                Err(e) => return Err(format!("cargo: {e}")),
            }
        }
        cleaned = true;
    }
}

/// One `cargo check --workspace --all-targets` with the wrapper and every
/// workspace member's features on (except [`FEATURES_LEFT_OFF`]), the
/// shards marked [`FEATURES_PASS`]: the code behind features the default
/// build leaves off (kembangan's `rustbca-std`, the `parallel` and `gpu`
/// paths), which rust-analyzer indexes too. On by default (maintainer,
/// 2026-12-08); `KOVAN_MIR_FEATURES=0` leaves it out. `--keep-going`: a
/// compilation that fails with everything on is left out and said so.
fn cargo_check_features_units(root: &Path, out: &Path, adapter: MirAdapter, rustc: &str, diags: Option<&mut Vec<MirDiagnostic>>) -> BTreeMap<String, String> {
    if std::env::var("KOVAN_MIR_FEATURES").is_ok_and(|v| v.trim() == "0") {
        return BTreeMap::new();
    }
    let features = match all_features(root) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("mir-calls: {e}; the all-features pass is left out");
            return BTreeMap::new();
        }
    };
    if features.is_empty() {
        return BTreeMap::new();
    }
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => {
            eprintln!("mir-calls: current_exe: {e}");
            return BTreeMap::new();
        }
    };
    let jobs = std::env::var("KOVAN_CARGO_JOBS").ok().filter(|v| !v.trim().is_empty()).unwrap_or_else(|| "1".into());
    let mut cmd = cargo_command(root);
    cmd.args(["check", "--release", "--workspace", "--all-targets", "--keep-going", message_format(diags.is_some()), "-j", &jobs]);
    cmd.arg("--features").arg(features.join(","));
    let output = cmd
        .env(MIR_PASS_ENV, FEATURES_PASS)
        .env("RUSTC_WRAPPER", &exe)
        .env_remove("RUSTC_WORKSPACE_WRAPPER")
        .env(MIR_DIR_ENV, out)
        .env(MIR_ADAPTER_ENV, adapter.id())
        .env(MIR_RUSTC_ENV, rustc)
        .stderr(std::process::Stdio::inherit())
        .output();
    let output = match output {
        Ok(o) => o,
        Err(e) => {
            eprintln!("mir-calls: cargo (all features): {e}");
            return BTreeMap::new();
        }
    };
    if !output.status.success() {
        eprintln!("mir-calls: some all-features compilations failed ({}); the default build's shards stand for them", output.status);
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    if let Some(d) = diags {
        d.extend(diagnostics_of_messages(&stdout, FEATURES_PASS));
    }
    let members = match workspace_member_ids(root) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("mir-calls: {e}");
            return BTreeMap::new();
        }
    };
    units_of_messages(&stdout, &members)
}

/// Every feature of every workspace member, as `package/feature` (its
/// `default` aside), except [`FEATURES_LEFT_OFF`].
fn all_features(root: &Path) -> Result<Vec<String>, String> {
    let json = crate::code_map::run_cargo_metadata(root, false)?;
    let v: serde_json::Value = match serde_json::from_str(&json) {
        Ok(v) => v,
        Err(e) => return Err(format!("cargo metadata: {e}")),
    };
    let ids: BTreeSet<&str> = v["workspace_members"].as_array().into_iter().flatten().filter_map(|m| m.as_str()).collect();
    let mut out = BTreeSet::new();
    for p in v["packages"].as_array().into_iter().flatten() {
        if !p["id"].as_str().is_some_and(|id| ids.contains(id)) {
            continue;
        }
        let name = p["name"].as_str().unwrap_or_default();
        for f in p["features"].as_object().into_iter().flat_map(|o| o.keys()) {
            let spec = format!("{name}/{f}");
            if f != "default" && !FEATURES_LEFT_OFF.contains(&spec.as_str()) {
                out.insert(spec);
            }
        }
    }
    Ok(out.into_iter().collect())
}

/// The wasm target the web demos are built for.
pub const WASM_TARGET: &str = "wasm32-unknown-unknown";

/// One `cargo check --target wasm32-unknown-unknown` with the wrapper over
/// the wasm side of the workspace, as its own wasm gates compile it: the
/// library of every member with wasm-only code (`scripts/check-wasm.sh`)
/// and every Pages demo example (`scripts/check-wasm-demos.sh`: the `-p`
/// and `--example` of each `crates/*/web/*/build.sh`). `--keep-going`: a
/// unit that does not build for wasm is left out, the others kept. Empty
/// when the target's standard library is not installed (said once).
fn cargo_check_wasm_units(root: &Path, out: &Path, adapter: MirAdapter, rustc: &str, mut diags: Option<&mut Vec<MirDiagnostic>>) -> BTreeMap<String, String> {
    if !wasm_target_installed(root) {
        eprintln!("mir-calls: {WASM_TARGET} is not installed (rustup target add {WASM_TARGET}); wasm-only code keeps the structural rules");
        return BTreeMap::new();
    }
    let packages = wasm_packages(root);
    let demos = wasm_demos(root);
    if packages.is_empty() && demos.is_empty() {
        return BTreeMap::new();
    }
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => {
            eprintln!("mir-calls: current_exe: {e}");
            return BTreeMap::new();
        }
    };
    let jobs = std::env::var("KOVAN_CARGO_JOBS").ok().filter(|v| !v.trim().is_empty()).unwrap_or_else(|| "1".into());
    let members = match workspace_member_ids(root) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("mir-calls: {e}");
            return BTreeMap::new();
        }
    };
    let mut units = BTreeMap::new();
    for selection in wasm_check_selections(&packages, &demos) {
        let mut cmd = cargo_command(root);
        cmd.args(["check", "--release", "--target", WASM_TARGET, "--keep-going", message_format(diags.is_some()), "-j", &jobs]);
        cmd.args(&selection);
        let output = cmd
            .env(MIR_WORKSPACE_ENV, root)
            .env("RUSTC_WRAPPER", &exe)
            .env_remove("RUSTC_WORKSPACE_WRAPPER")
            .env(MIR_DIR_ENV, out)
            .env(MIR_ADAPTER_ENV, adapter.id())
            .env(MIR_RUSTC_ENV, rustc)
            .stderr(std::process::Stdio::inherit())
            .output();
        let output = match output {
            Ok(o) => o,
            Err(e) => {
                eprintln!("mir-calls: cargo (wasm): {e}");
                continue;
            }
        };
        if !output.status.success() {
            eprintln!("mir-calls: some wasm32 compilations failed ({}, {}); their code keeps the structural rules", selection.join(" "), output.status);
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        if let Some(d) = diags.as_mut() {
            d.extend(diagnostics_of_messages(&stdout, WASM_TARGET));
        }
        units.extend(units_of_messages(&stdout, &members));
    }
    units
}

/// The target selections of the wasm pass, one `cargo check` each: every
/// library in one, then each demo example on its own package. One command
/// cannot carry both, because cargo applies `--example name` to every
/// selected package that has an example of that name: `-p dhoby-ghaut -p
/// outram-park-fork-cfmesh --example mesh_studio` also built cfmesh's
/// native-only `mesh_studio` for wasm, which cannot build there.
fn wasm_check_selections(packages: &[String], demos: &[(String, String)]) -> Vec<Vec<String>> {
    let mut libs: BTreeSet<&str> = packages.iter().map(String::as_str).collect();
    libs.extend(demos.iter().map(|(p, _)| p.as_str()));
    let mut out = Vec::new();
    if !libs.is_empty() {
        let mut lib_args = Vec::new();
        for p in libs {
            lib_args.push("-p".to_string());
            lib_args.push(p.to_string());
        }
        lib_args.push("--lib".to_string());
        out.push(lib_args);
    }
    for (p, ex) in demos {
        out.push(vec!["-p".to_string(), p.clone(), "--example".to_string(), ex.clone()]);
    }
    out
}

/// Whether the wasm target's standard library is installed: its
/// `target-libdir` exists and holds files.
fn wasm_target_installed(root: &Path) -> bool {
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
    match std::process::Command::new(rustc).current_dir(root).args(["--print", "target-libdir", "--target", WASM_TARGET]).output() {
        Ok(o) if o.status.success() => {
            let dir = String::from_utf8_lossy(&o.stdout).trim().to_string();
            std::fs::read_dir(&dir).is_ok_and(|mut d| d.next().is_some())
        }
        _ => false,
    }
}

/// The workspace members whose `src` or `examples` hold wasm-only code
/// (`target_arch = "wasm32"`, `target_family = "wasm"`), by package name.
fn wasm_packages(root: &Path) -> Vec<String> {
    let json = match crate::code_map::run_cargo_metadata(root, false) {
        Ok(j) => j,
        Err(_) => return Vec::new(),
    };
    let v: serde_json::Value = match serde_json::from_str(&json) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    let mut out = Vec::new();
    for p in v["packages"].as_array().into_iter().flatten() {
        let (Some(name), Some(manifest)) = (p["name"].as_str(), p["manifest_path"].as_str()) else { continue };
        let Some(dir) = Path::new(manifest).parent() else { continue };
        let mut files = Vec::new();
        for sub in ["src", "examples"] {
            rs_files_under(&dir.join(sub), &mut files);
        }
        let wasm = files.iter().any(|f| std::fs::read_to_string(f).is_ok_and(|t| t.contains("target_arch = \"wasm32\"") || t.contains("target_family = \"wasm\"")));
        if wasm {
            out.push(name.to_string());
        }
    }
    out.sort();
    out
}

/// Every `.rs` file under `dir`.
fn rs_files_under(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            rs_files_under(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// (package, example) of every Pages demo: the `cargo build ... --target
/// wasm32-unknown-unknown -p <package> --example <example>` of each
/// `crates/*/web/*/build.sh` and `crates/*/web/build.sh`, as
/// `scripts/check-wasm-demos.sh` reads them.
fn wasm_demos(root: &Path) -> Vec<(String, String)> {
    let mut scripts = Vec::new();
    let Ok(crates) = std::fs::read_dir(root.join("crates")) else { return Vec::new() };
    for c in crates.flatten() {
        let web = c.path().join("web");
        scripts.push(web.join("build.sh"));
        if let Ok(demos) = std::fs::read_dir(&web) {
            for d in demos.flatten() {
                scripts.push(d.path().join("build.sh"));
            }
        }
    }
    let mut out = Vec::new();
    for s in scripts {
        let Ok(text) = std::fs::read_to_string(&s) else { continue };
        out.extend(demos_in_script(&text));
    }
    out.sort();
    out.dedup();
    out
}

/// The (package, example) pairs of a build script's wasm `cargo build`
/// lines (backslash continuations joined).
fn demos_in_script(text: &str) -> Vec<(String, String)> {
    let joined = text.replace("\\\n", " ");
    let mut out = Vec::new();
    for line in joined.lines() {
        let t = line.trim();
        if !(t.starts_with("cargo build") && t.contains(WASM_TARGET)) {
            continue;
        }
        let words: Vec<&str> = t.split_whitespace().collect();
        let after = |flag: &str| words.iter().position(|w| *w == flag).and_then(|i| words.get(i + 1)).map(|w| w.trim_matches('"').to_string());
        if let (Some(p), Some(e)) = (after("-p"), after("--example")) {
            out.push((p, e));
        }
    }
    out
}

/// How the build folder's dependencies were compiled; a folder made
/// otherwise is emptied first ([`ensure_build_layout`]).
pub const BUILD_LAYOUT: &str = "kovan-mir build layout 1: every check-mode compilation with --emit=mir";

/// Empty `build` unless its marker says it was made under [`BUILD_LAYOUT`]
/// by `rustc`. cargo does not fingerprint `RUSTC_WRAPPER`, so a dependency
/// checked without `--emit=mir` (an older layout, or a plain `cargo check`
/// pointed here) would stay "fresh" without the MIR its dependents need
/// (measured 2026-12-07: "missing optimized MIR for `libm::fma`").
fn ensure_build_layout(build: &Path, rustc: &str) -> Result<(), String> {
    let marker = build.join("kovan-mir-layout.txt");
    let want = format!("{BUILD_LAYOUT}\n{rustc}\n");
    let have = std::fs::read_to_string(&marker).unwrap_or_default();
    if have == want {
        return Ok(());
    }
    if build.exists() {
        if let Err(e) = std::fs::remove_dir_all(build) {
            return Err(format!("{}: {e}", build.display()));
        }
    }
    if let Err(e) = std::fs::create_dir_all(build) {
        return Err(format!("{}: {e}", build.display()));
    }
    match std::fs::write(&marker, want) {
        Ok(()) => Ok(()),
        Err(e) => Err(format!("{}: {e}", marker.display())),
    }
}

/// `cargo` in `root`, building into `target/kovan-mir`.
fn cargo_command(root: &Path) -> std::process::Command {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let mut cmd = std::process::Command::new(cargo);
    cmd.current_dir(root).env("CARGO_TARGET_DIR", root.join("target").join("kovan-mir"));
    cmd
}

/// One `cargo check` with the wrapper (the default build): each workspace
/// check-mode compilation's shard key (`<crate><suffix>`) with its package
/// id spec, and the failing status when cargo failed. With `diags`, the
/// diagnostics are collected there and the check runs with `--keep-going`
/// ([`generate_with_diagnostics`]).
fn cargo_check_units_with(
    root: &Path,
    out: &Path,
    adapter: MirAdapter,
    rustc: &str,
    diags: Option<&mut Vec<MirDiagnostic>>,
) -> Result<(Option<String>, BTreeMap<String, String>), String> {
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => return Err(format!("current_exe: {e}")),
    };
    let jobs = std::env::var("KOVAN_CARGO_JOBS").ok().filter(|v| !v.trim().is_empty()).unwrap_or_else(|| "1".into());
    let features = required_features(root)?;
    let mut cmd = cargo_command(root);
    cmd.args(["check", "--release", "--workspace", "--all-targets", message_format(diags.is_some()), "-j", &jobs]);
    if diags.is_some() {
        cmd.arg("--keep-going");
    }
    if !features.is_empty() {
        cmd.arg("--features").arg(features.join(","));
    }
    let output = cmd
        .env("RUSTC_WRAPPER", &exe)
        .env_remove("RUSTC_WORKSPACE_WRAPPER")
        .env(MIR_DIR_ENV, out)
        .env(MIR_ADAPTER_ENV, adapter.id())
        .env(MIR_RUSTC_ENV, rustc)
        .stderr(std::process::Stdio::inherit())
        .output();
    let output = match output {
        Ok(o) => o,
        Err(e) => return Err(format!("cargo: {e}")),
    };
    let failed = match output.status.success() {
        true => None,
        false => Some(output.status.to_string()),
    };
    let stdout = String::from_utf8_lossy(&output.stdout);
    if let Some(d) = diags {
        d.extend(diagnostics_of_messages(&stdout, ""));
    }
    let members = match workspace_member_ids(root) {
        Ok(m) => m,
        Err(e) => return Err(e),
    };
    Ok((failed, units_of_messages(&stdout, &members)))
}

/// Required features left off when generating (a system library this
/// container need not have): the system-BLAS benchmark, the one documented
/// system dependency of the workspace (root `CLAUDE.md`, "Build & test").
pub const FEATURES_LEFT_OFF: [&str; 1] = ["outram-foam-basic-lib/blas-bench"];

/// Every `required-features` entry of every workspace target, as
/// `package/feature`, except [`FEATURES_LEFT_OFF`]: without them `cargo
/// check --all-targets` skips those targets, and their calls would be
/// missing (rust-analyzer indexes them regardless).
fn required_features(root: &Path) -> Result<Vec<String>, String> {
    let json = crate::code_map::run_cargo_metadata(root, false)?;
    let v: serde_json::Value = match serde_json::from_str(&json) {
        Ok(v) => v,
        Err(e) => return Err(format!("cargo metadata: {e}")),
    };
    let ids: BTreeSet<&str> = v["workspace_members"].as_array().into_iter().flatten().filter_map(|m| m.as_str()).collect();
    let mut out = BTreeSet::new();
    for p in v["packages"].as_array().into_iter().flatten() {
        if !p["id"].as_str().is_some_and(|id| ids.contains(id)) {
            continue;
        }
        let name = p["name"].as_str().unwrap_or_default();
        for t in p["targets"].as_array().into_iter().flatten() {
            for f in t["required-features"].as_array().into_iter().flatten().filter_map(|f| f.as_str()) {
                let spec = format!("{name}/{f}");
                if !FEATURES_LEFT_OFF.contains(&spec.as_str()) {
                    out.insert(spec);
                }
            }
        }
    }
    Ok(out.into_iter().collect())
}

/// The package ids of the workspace members (`cargo metadata`).
fn workspace_member_ids(root: &Path) -> Result<BTreeSet<String>, String> {
    let json = crate::code_map::run_cargo_metadata(root, false)?;
    let v: serde_json::Value = match serde_json::from_str(&json) {
        Ok(v) => v,
        Err(e) => return Err(format!("cargo metadata: {e}")),
    };
    Ok(v["workspace_members"].as_array().map(|a| a.iter().filter_map(|m| m.as_str().map(str::to_string)).collect()).unwrap_or_default())
}

/// From cargo's JSON messages: each workspace member's check-mode
/// artifact (a `.rmeta`) as (shard key, package id). The key is the
/// target's crate name and the artifact's `-<hash>` suffix, as the wrapper
/// names the shard.
fn units_of_messages(stdout: &str, members: &BTreeSet<String>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for line in stdout.lines() {
        let v: serde_json::Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(_) => continue,
        };
        if v["reason"] != "compiler-artifact" {
            continue;
        }
        let pkg = v["package_id"].as_str().unwrap_or_default().to_string();
        if !members.contains(&pkg) {
            continue;
        }
        let name = v["target"]["name"].as_str().unwrap_or_default().replace('-', "_");
        for f in v["filenames"].as_array().into_iter().flatten().filter_map(|f| f.as_str()) {
            let Some(stem) = f.strip_suffix(".rmeta") else { continue };
            let Some(i) = stem.rfind('-') else { continue };
            out.insert(format!("{name}{}", &stem[i..]), pkg.clone());
        }
    }
    out
}

/// Function-level edges of a call-graph document (the SCIP one), as
/// (file, line) pairs; FnValue kept apart. ~~Operator edges are left out
/// (MIR lowers operators on primitive types to no call at all).~~
/// CORRECTED 2026-12-07: an operator edge in the document is one into a
/// workspace operator impl (`a + b` on a workspace type), which MIR shows
/// as a call (`<V as Add>::add`); primitive operators have no workspace
/// edge in either. Operator edges count as calls.
pub fn edges_of_doc(doc: &kovan_common::call_graph::CallGraphDoc) -> BTreeSet<MirEdge> {
    use kovan_common::call_graph::CallKind;
    let mut place: BTreeMap<String, (String, u32)> = BTreeMap::new();
    for c in &doc.crates {
        for t in c.targets.iter().chain(c.tests.iter()) {
            for m in &t.modules {
                for f in &m.functions {
                    place.insert(f.id.clone(), (m.file.clone(), f.line));
                }
            }
        }
    }
    let mut out = BTreeSet::new();
    for call in &doc.calls {
        let value = match call.kind {
            CallKind::Call | CallKind::Operator => false,
            CallKind::FnValue => true,
        };
        if let (Some(a), Some(b)) = (place.get(&call.from), place.get(&call.to)) {
            out.insert((a.clone(), b.clone(), value));
        }
    }
    out
}

/// Function-level edges straight from a SCIP index (the arbiter for
/// [`run`]'s `--compare <index.scip>`): every reference occurrence (not a
/// definition) inside a function body whose symbol is defined on a
/// workspace function's declaration line is an edge from the innermost
/// function around it to that function. Kind is not told apart (all
/// `false`): compare with [`without_kind`]. Unlike a call graph built from
/// the index, nothing depends on which tokens look like calls.
pub fn edges_of_scip_index(root: &Path, ix: &crate::scip::ScipIndex) -> BTreeSet<MirEdge> {
    use super::code_walk::source::FileIndex;
    // Each document's function declarations: (name line, body) by path.
    let mut decls: Vec<Vec<(u32, Option<(u32, u32)>)>> = Vec::with_capacity(ix.documents.len());
    for d in &ix.documents {
        let fns = match std::fs::read_to_string(root.join(&d.path)) {
            Ok(t) if d.path.ends_with(".rs") => FileIndex::parse(&t).fns.iter().map(|f| (f.line, f.body)).collect(),
            _ => Vec::new(),
        };
        decls.push(fns);
    }
    let mut out = BTreeSet::new();
    for (di, d) in ix.documents.iter().enumerate() {
        let fns = &decls[di];
        if fns.is_empty() {
            continue;
        }
        for o in &d.occurrences {
            if o.is_definition() {
                continue;
            }
            // The innermost body around the occurrence.
            let caller = fns
                .iter()
                .filter(|(_, b)| b.is_some_and(|(a, z)| a <= o.line && o.line <= z))
                .min_by_key(|(_, b)| b.map_or(u32::MAX, |(a, z)| z - a));
            let Some((caller_line, _)) = caller else { continue };
            for site in ix.definitions(o.symbol) {
                let Some(target) = decls.get(site.doc as usize) else { continue };
                if target.iter().any(|(l, _)| *l == site.line) {
                    let file = ix.documents[site.doc as usize].path.clone();
                    // Two test (example, bench) targets are separate crates
                    // whose same-named items share a SCIP symbol in a merged
                    // index: an edge between them is that collision.
                    if separate_targets(root, &d.path, &file) {
                        continue;
                    }
                    out.insert(((d.path.clone(), caller_line + 1), (file, site.line + 1), false));
                }
            }
        }
    }
    out
}

/// The test, example or bench target `rel` is in (`crates/x/tests/t`),
/// `None` for the library (or a binary) and for a module shared by the
/// targets of a folder (`tests/common/mod.rs`, no `main.rs` beside it).
fn own_target(root: &Path, rel: &str) -> Option<String> {
    let parts: Vec<&str> = rel.split('/').collect();
    let k = parts.iter().position(|p| matches!(*p, "tests" | "examples" | "benches"))?;
    parts.get(k + 1)?;
    if parts.len() == k + 2 {
        return Some(parts[..k + 2].join("/").trim_end_matches(".rs").to_string());
    }
    let folder = parts[..k + 2].join("/");
    if root.join(&folder).join("main.rs").exists() {
        Some(folder)
    } else {
        None
    }
}

/// Whether `a` and `b` are in two different test, example or bench
/// targets (neither the library nor a shared module).
fn separate_targets(root: &Path, a: &str, b: &str) -> bool {
    match (own_target(root, a), own_target(root, b)) {
        (Some(x), Some(y)) => x != y,
        (None, Some(_)) => true,
        _ => false,
    }
}

/// What a SCIP index holds at each call of a MIR-only edge (an edge the
/// index has no reference for): for each, the tokens spelling the callee's
/// name in the caller's body, and what the index records at them.
/// Returned as counts by verdict, and with `KOVAN_MIR_DUMP` the disagreeing
/// edges themselves:
///
/// - `index has nothing at the call`: rust-analyzer resolved no symbol
///   there (its type inference gave up), so the index cannot judge the
///   edge; the compiler's is the only answer.
/// - `index points elsewhere`: a real disagreement.
/// - `name not written in the body`: an operator, a `?`, a derive or a
///   macro's expansion; the compiler's call has no token of that name.
/// - `index points to it`: the index has the reference, attributed to
///   another function around it (a nested function or closure body).
pub fn classify_against_index(root: &Path, ix: &crate::scip::ScipIndex, only_mine: &[&MirEdge]) -> (BTreeMap<&'static str, usize>, Vec<String>) {
    use super::code_walk::source::FileIndex;
    let mut files: BTreeMap<String, Option<FileIndex>> = BTreeMap::new();
    let mut load = |f: &str| -> Option<FileIndex> {
        files
            .entry(f.to_string())
            .or_insert_with(|| std::fs::read_to_string(root.join(f)).ok().map(|t| FileIndex::parse(&t)))
            .clone()
    };
    let mut counts: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut disagree = Vec::new();
    for e in only_mine {
        let ((cf, cl), (tf, tl), _) = e;
        let name = match load(tf).and_then(|f| f.fns.iter().find(|d| d.line + 1 == *tl).map(|d| d.name.clone())) {
            Some(n) => n,
            None => continue,
        };
        let Some(caller) = load(cf) else { continue };
        let Some(body) = caller.fns.iter().find(|d| d.line + 1 == *cl).and_then(|d| d.body) else { continue };
        let doc = ix.document(cf);
        let mut tokens = 0usize;
        let mut nothing = 0usize;
        let mut to_it = 0usize;
        let mut elsewhere = 0usize;
        for l in body.0..=body.1 {
            let text = caller.code.get(l as usize).cloned().unwrap_or_default();
            let mut from = 0usize;
            while let Some(i) = text[from..].find(name.as_str()) {
                let at = from + i;
                from = at + name.len();
                let before = text[..at].chars().next_back();
                let after = text[at + name.len()..].chars().next();
                if before.is_some_and(|c| c.is_alphanumeric() || c == '_') || after.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                    continue;
                }
                tokens += 1;
                let col = text[..at].chars().count() as u32;
                // An occurrence whose symbol has no definition in the index
                // (unresolved, or local) says nothing about the callee.
                let occ: Vec<crate::scip::Occurrence> = match doc {
                    Some(d) => d.at(l, col).copied().filter(|o| !ix.definitions(o.symbol).is_empty()).collect(),
                    None => Vec::new(),
                };
                if occ.is_empty() {
                    nothing += 1;
                    continue;
                }
                let hits = occ.iter().any(|o| ix.definitions(o.symbol).iter().any(|s| ix.documents[s.doc as usize].path == *tf && s.line + 1 == *tl));
                if hits {
                    to_it += 1;
                } else {
                    elsewhere += 1;
                }
            }
        }
        let verdict = if tokens == 0 {
            "name not written in the body"
        } else if to_it > 0 {
            "index points to it"
        } else if elsewhere > 0 && nothing == 0 {
            disagree.push(format!("{cf}:{cl} -> {tf}:{tl}"));
            "index points elsewhere"
        } else if elsewhere > 0 {
            "index points elsewhere at some calls, nothing at others"
        } else {
            "index has nothing at the call"
        };
        *counts.entry(verdict).or_default() += 1;
    }
    (counts, disagree)
}

/// `edges` with every kind flag cleared (comparing with the SCIP index,
/// which does not tell a call from a function value).
pub fn without_kind(edges: &BTreeSet<MirEdge>) -> BTreeSet<MirEdge> {
    edges.iter().map(|(a, b, _)| (a.clone(), b.clone(), false)).collect()
}

/// `rustc --print cfg` of the toolchain cargo uses in `root` (empty on
/// failure: every `cfg` then holds).
/// `rustc --print cfg --target <triple>`: another target's cfg lines;
/// empty when rustc cannot say (the target is not installed).
pub fn target_cfg(root: &Path, triple: &str) -> String {
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
    match std::process::Command::new(rustc).current_dir(root).args(["--print", "cfg", "--target", triple]).output() {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).to_string(),
        _ => String::new(),
    }
}

pub fn host_cfg(root: &Path) -> String {
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
    match std::process::Command::new(rustc).current_dir(root).args(["--print", "cfg"]).output() {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).to_string(),
        _ => String::new(),
    }
}

/// `kovan-cli mir-calls`: generate the shards (unless `--mir-dir` names
/// a folder of them), place their calls, and with `--compare
/// <call-graph.json>` measure the edges against that graph.
pub fn run(root: &Path, mir_dir: Option<PathBuf>, compare: Option<PathBuf>, diagnostics: Option<PathBuf>) -> Result<(), String> {
    let root = match dunce::canonicalize(root) {
        Ok(r) => r,
        Err(e) => return Err(format!("{}: {e}", root.display())),
    };
    let dir = match (mir_dir, diagnostics) {
        (Some(d), _) => d,
        (None, Some(file)) => {
            let d = root.join("target").join("kovan-mir").join("shards");
            let check = match generate_with_diagnostics(&root, &d) {
                Ok(c) => c,
                Err(e) => return Err(e),
            };
            let json = match serde_json::to_string_pretty(&check.diagnostics) {
                Ok(j) => j,
                Err(e) => return Err(format!("diagnostics: {e}")),
            };
            if let Err(e) = std::fs::write(&file, json) {
                return Err(format!("{}: {e}", file.display()));
            }
            eprintln!("mir-calls: {} diagnostics written to {}", check.diagnostics.len(), file.display());
            if let Some(status) = check.failed {
                return Err(format!("cargo check with the MIR wrapper failed ({status}); diagnostics in {}", file.display()));
            }
            eprintln!("mir-calls: {}, adapter {}: cargo check with --emit=mir took {:.0} s", check.rustc, check.adapter.id(), check.took.as_secs_f64());
            d
        }
        (None, None) => {
            let d = root.join("target").join("kovan-mir").join("shards");
            let (took, adapter, rustc) = generate(&root, &d)?;
            eprintln!("mir-calls: {rustc}, adapter {}: cargo check with --emit=mir took {:.0} s", adapter.id(), took.as_secs_f64());
            d
        }
    };
    let json = crate::code_map::run_cargo_metadata(&root, false)?;
    let mut resolver = super::call_graph::syn_resolver_for(&root, &json)?;
    resolver.set_host_cfg(&host_cfg(&root));
    let placed = std::time::Instant::now();
    let rep = edges_from_dir(&root, &dir, &mut resolver)?;
    eprintln!(
        "mir-calls: {} shards, {} functions ({} not placed), {} calls: {} workspace edges, {} outside, {} ambiguous ({:.1} s)",
        rep.shards,
        rep.functions,
        rep.unplaced_callers,
        rep.calls,
        rep.edges.len(),
        rep.outside,
        rep.ambiguous,
        placed.elapsed().as_secs_f64()
    );
    if let Some(path) = compare {
        let (reference, mine) = if path.extension().is_some_and(|e| e == "scip") {
            let ix = super::call_graph::read_scip(&path)?;
            // Diagnosis: `KOVAN_SCIP_AT=<file>:<line>` prints the index's
            // occurrences on that (1-based) line and their definitions.
            if let Ok(at) = std::env::var("KOVAN_SCIP_AT") {
                if let Some((file, line)) = at.rsplit_once(':') {
                    let line: u32 = line.parse().unwrap_or(1);
                    match ix.document(file) {
                        Some(d) => {
                            for o in d.on_line(line.saturating_sub(1)) {
                                let defs: Vec<String> = ix.definitions(o.symbol).iter().map(|s| format!("{}:{}", ix.documents[s.doc as usize].path, s.line + 1)).collect();
                                eprintln!("scip {file}:{line} col {}..{} roles {} -> {:?}", o.start, o.end, o.roles, defs);
                            }
                        }
                        None => eprintln!("scip: {file} is not in the index"),
                    }
                }
            }
            if let Some(dump) = std::env::var_os("KOVAN_MIR_DUMP") {
                let docs: String = ix.documents.iter().filter(|d| !d.occurrences.is_empty()).map(|d| format!("{}\n", d.path)).collect();
                if let Err(e) = std::fs::write(PathBuf::from(dump).join("index-docs.txt"), docs) {
                    return Err(format!("index-docs.txt: {e}"));
                }
            }
            (edges_of_scip_index(&root, &ix), without_kind(&rep.edges))
        } else {
            let text = match std::fs::read_to_string(&path) {
                Ok(t) => t,
                Err(e) => return Err(format!("{}: {e}", path.display())),
            };
            let doc: kovan_common::call_graph::CallGraphDoc = match serde_json::from_str(&text) {
                Ok(d) => d,
                Err(e) => return Err(format!("{}: {e}", path.display())),
            };
            (edges_of_doc(&doc), rep.edges.clone())
        };
        let both = mine.intersection(&reference).count();
        let only_ref: Vec<&MirEdge> = reference.difference(&mine).collect();
        let only_mir: Vec<&MirEdge> = mine.difference(&reference).collect();
        let pct = |a: usize, b: usize| if b == 0 { 0.0 } else { 100.0 * a as f64 / b as f64 };
        if path.extension().is_some_and(|e| e == "scip") {
            let ix = super::call_graph::read_scip(&path)?;
            let (counts, disagree) = classify_against_index(&root, &ix, &only_mir);
            println!("\nMIR-only edges, by what the index holds at the call:\n\n| verdict | edges |\n|---|---|");
            for (k, v) in &counts {
                println!("| {k} | {v} |");
            }
            if let Some(dump) = std::env::var_os("KOVAN_MIR_DUMP") {
                let text: String = disagree.iter().map(|d| format!("{d}\n")).collect();
                if let Err(e) = std::fs::write(PathBuf::from(dump).join("index-disagrees.txt"), text) {
                    return Err(format!("index-disagrees.txt: {e}"));
                }
            }
        }
        println!("| | edges |\n|---|---|");
        println!("| reference ({}) | {} |", path.display(), reference.len());
        println!("| MIR | {} |", mine.len());
        println!("| both | {} |", both);
        println!("| reference only | {} |", only_ref.len());
        println!("| MIR only | {} |", only_mir.len());
        println!("\nrecall of the reference: {:.2} %, precision against it: {:.2} %", pct(both, reference.len()), pct(both, mine.len()));
        if let Some(dump) = std::env::var_os("KOVAN_MIR_DUMP") {
            let dump = PathBuf::from(dump);
            let line = |e: &&MirEdge| format!("{}:{} -> {}:{}{}\n", e.0 .0, e.0 .1, e.1 .0, e.1 .1, if e.2 { " (value)" } else { "" });
            let amb: String = rep.ambiguous_calls.iter().map(|(f, l, c)| format!("{f}:{l} {c}\n")).collect();
            let unplaced: String = rep.unplaced.iter().map(|h| format!("{h}\n")).collect();
            let callers: String = rep.callers.iter().map(|(f, l)| format!("{f}:{l}\n")).collect();
            let raw: String = rep
                .raw
                .iter()
                .map(|(f, l, c, t)| match t {
                    MirTarget::Here(tf, tl) => format!("{f}:{l}\t{c}\t{tf}:{tl}\n"),
                    MirTarget::Ambiguous => format!("{f}:{l}\t{c}\tambiguous\n"),
                    MirTarget::Outside => format!("{f}:{l}\t{c}\toutside\n"),
                })
                .collect();
            for (name, text) in [("ambiguous.txt", amb), ("unplaced.txt", unplaced), ("callers.txt", callers), ("raw.tsv", raw)] {
                if let Err(e) = std::fs::write(dump.join(name), text) {
                    return Err(format!("{}: {e}", dump.display()));
                }
            }
            for (name, list) in [("reference-only.txt", &only_ref), ("mir-only.txt", &only_mir)] {
                let text: String = list.iter().map(line).collect();
                if let Err(e) = std::fs::write(dump.join(name), text) {
                    return Err(format!("{}: {e}", dump.display()));
                }
            }
        }
        let n: usize = std::env::var("KOVAN_MIR_LIST").ok().and_then(|v| v.parse().ok()).unwrap_or(12);
        for (label, list) in [("reference only", &only_ref), ("MIR only", &only_mir)] {
            println!("\n{label}, first {n}:");
            for e in list.iter().take(n) {
                println!("- {}:{} -> {}:{}{}", e.0 .0, e.0 .1, e.1 .0, e.1 .1, if e.2 { " (value)" } else { "" });
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Methodology (GitHub #2065): the parser on MIR text exactly as stable
    /// rustc 1.99.1 wrote it for a small crate (`--emit=mir`, opt-level 0):
    /// impl methods, a trait method, a closure, a function passed by value,
    /// a generic trait call. Pass: every header and every call as printed,
    /// function values marked, drops and locals not taken for calls.
    ///
    /// Result (2026-12-07): passes.
    #[test]
    fn the_parser_reads_what_stable_rustc_writes() {
        let text = "\
// WARNING: This output format is intended for human consumers only
fn <impl at lib.rs:2:1: 2:10>::twice(_1: &Grid) -> usize {
    bb0: {
        _2 = Grid::cells(copy _1) -> [return: bb1, unwind continue];
    }
}

fn caller(_1: &Grid, _2: Vec<u8>) -> f64 {
    let _13: &fn(u8) -> u8 {referenced};
    let _14: {closure@lib.rs:10:26: 10:29};
    bb0: {
        _8 = Option::<u8>::map::<u8, fn(u8) -> u8 {helper}>(move _9, helper) -> [return: bb5, unwind: bb9];
        _10 = <Grid as Area>::area(copy _1) -> [return: bb6, unwind: bb9];
        drop(_2) -> [return: bb7, unwind continue];
        _0 = generic::<geo::P>(copy _10) -> [return: bb8, unwind continue];
        _11 = stored as fn(u8) -> u8 (PointerCoercion(ReifyFnPointer(Safe), Implicit));
        _12 = copy _1 as &dyn Area (PointerCoercion(Unsize, Implicit));
    }
}

fn caller::{closure#0}(_1: &mut {closure@lib.rs:10:26: 10:29}, _2: &u8) -> u8 {
    bb0: {
        _0 = helper(move _3) -> [return: bb1, unwind continue];
    }
}

const caller::promoted[0]: &Spec = {
    let mut _0: &Spec;
    bb0: {
        _2 = promoted as fn(u8) -> u8 (PointerCoercion(ReifyFnPointer(Safe), Implicit));
        _1 = Spec { f: move _2 };
        _0 = &_1;
        return;
    }
}

const TABLE::promoted[0]: &[fn(u8) -> u8; 1] = {
    bb0: {
        _2 = stored as fn(u8) -> u8 (PointerCoercion(ReifyFnPointer(Safe), Implicit));
    }
}
";
        let fns = parse_mir_text_v1(text);
        assert_eq!(fns.len(), 3);
        assert_eq!(fns[0].header, "<impl at lib.rs:2:1: 2:10>::twice");
        assert_eq!(fns[0].calls, vec![("Grid::cells".to_string(), false)]);
        assert_eq!(fns[1].header, "caller");
        assert_eq!(
            fns[1].calls,
            vec![
                ("referenced".to_string(), true),
                ("Option::<u8>::map::<u8, fn(u8) -> u8 {helper}>".to_string(), false),
                ("helper".to_string(), true),
                ("<Grid as Area>::area".to_string(), false),
                ("generic::<geo::P>".to_string(), false),
                ("stored".to_string(), true),
                ("promoted".to_string(), true),
            ]
        );
        assert_eq!(fns[2].header, "caller::{closure#0}");
        assert_eq!(fns[2].calls, vec![("helper".to_string(), false)]);
    }

    /// Methodology: each wasm demo example gets its own `cargo check` on its own package,
    /// so a like-named native example in another selected package (cfmesh's
    /// `mesh_studio` beside dhoby-ghaut's) is never built for wasm; the
    /// libraries share one.
    ///
    /// Result (2026-12-08): passes.
    #[test]
    fn each_wasm_demo_is_checked_on_its_own_package() {
        let packages = vec!["outram-park-fork-cfmesh".to_string(), "petir".to_string()];
        let demos = vec![("dhoby-ghaut".to_string(), "mesh_studio".to_string())];
        let s = wasm_check_selections(&packages, &demos);
        assert_eq!(s.len(), 2);
        assert_eq!(s[0], ["-p", "dhoby-ghaut", "-p", "outram-park-fork-cfmesh", "-p", "petir", "--lib"]);
        assert_eq!(s[1], ["-p", "dhoby-ghaut", "--example", "mesh_studio"]);
        assert!(wasm_check_selections(&[], &[]).is_empty());
    }

    /// Methodology: the Pages demos a build script compiles for wasm32, as
    /// `scripts/check-wasm-demos.sh` reads them: the `-p` and `--example` of
    /// each wasm `cargo build`, a backslash-continued line joined; native
    /// builds ignored.
    ///
    /// Result (2026-12-07): passes.
    #[test]
    fn the_wasm_demos_are_read_from_build_scripts() {
        let script = "set -e\ncargo build --release --target wasm32-unknown-unknown -p dhoby-ghaut --example dem_web\ncargo build --release -p a --example native\ncargo build --release --target wasm32-unknown-unknown \\\n  -p kovan-web --example web\n";
        assert_eq!(
            demos_in_script(script),
            vec![("dhoby-ghaut".to_string(), "dem_web".to_string()), ("kovan-web".to_string(), "web".to_string())]
        );
    }

    /// Methodology: the first error of a failed compilation, from cargo's
    /// JSON diagnostics or plain text; warnings are skipped.
    ///
    /// Result (2026-12-07): passes.
    #[test]
    fn the_first_error_is_read_from_json_or_text() {
        let json = "{\"level\":\"warning\",\"message\":\"unused\",\"spans\":[]}\n{\"level\":\"error\",\"message\":\"cannot find `x`\",\"spans\":[{\"file_name\":\"a.rs\",\"line_start\":3}]}\n";
        assert_eq!(first_error(json), "cannot find `x` at a.rs:3");
        assert_eq!(first_error("warning: w\nerror[E0425]: cannot find value\n"), "error[E0425]: cannot find value");
        assert_eq!(first_error(""), "");
    }

    /// Methodology: the wrapper's argument readers on cargo command lines:
    /// a check-mode library compilation gives its crate name and source
    /// root, a build script and a `--print` query give none; check mode is
    /// `--emit` with metadata and no link; the shard suffix is `-C
    /// extra-filename` in both spellings, else `-<metadata>`.
    ///
    /// Result (2026-12-07): passes.
    #[test]
    fn the_wrapper_reads_cargos_arguments() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let lib = s(&[
            "--crate-name",
            "petir",
            "--edition=2021",
            "crates/petir/src/lib.rs",
            "--emit=dep-info,metadata",
            "-C",
            "metadata=abc123",
            "-C",
            "extra-filename=-def456",
        ]);
        assert_eq!(compilation(&lib), Some(("petir".to_string(), "crates/petir/src/lib.rs".to_string())));
        assert!(is_check_mode(&lib));
        assert_eq!(unit_suffix(&lib), "-def456");
        assert_eq!(unit_suffix(&s(&["-Cextra-filename=-x1"])), "-x1");
        assert_eq!(unit_suffix(&s(&["-Cmetadata=xyz"])), "-xyz");
        assert!(!is_check_mode(&s(&["--emit=dep-info,metadata,link"])));
        assert!(!is_check_mode(&s(&["--crate-name", "a", "a.rs"])));
        assert!(is_example(&s(&["--crate-type", "bin"]), "crates/a/examples/x.rs"));
        assert!(!is_example(&s(&["--crate-type", "lib"]), "crates/a/examples/x.rs"));
        assert!(!is_example(&s(&["--crate-type", "bin"]), "crates/a/src/main.rs"));
        assert_eq!(target_arg(&s(&["--target", "wasm32-unknown-unknown"])), "wasm32-unknown-unknown");
        assert_eq!(target_arg(&s(&["--target=wasm32-unknown-unknown"])), "wasm32-unknown-unknown");
        assert_eq!(target_arg(&lib), "");
        assert_eq!(extern_args(&s(&["--extern", "petir=/t/libpetir.rmeta", "--extern=noprelude:uom=/t/x.rmeta", "--extern", "petir=/t/b"])), vec!["petir".to_string(), "uom".to_string()]);
        assert_eq!(cfg_args(&s(&["--cfg", "feature=\"std\"", "--cfg=test"])), vec!["feature=\"std\"".to_string(), "test".to_string()]);
        assert_eq!(compilation(&s(&["--crate-name", "build_script_build", "build.rs"])), None);
        assert_eq!(compilation(&s(&["-", "--print=cfg", "--crate-name", "___"])), None);
    }

    /// Methodology: cargo's JSON messages to shard keys. A workspace
    /// member's `.rmeta` artifact gives `<crate><-hash>` (dashes in the
    /// target name become underscores); a dependency's artifact, a
    /// non-artifact message and a non-`.rmeta` file give none.
    ///
    /// Result (2026-12-07): passes.
    #[test]
    fn cargo_messages_name_the_shards() {
        let members: BTreeSet<String> = ["path+file:///w/crates/a#my-crate@0.1.0".to_string()].into_iter().collect();
        let msgs = r#"{"reason":"compiler-artifact","package_id":"path+file:///w/crates/a#my-crate@0.1.0","target":{"name":"my-crate"},"filenames":["/w/target/kovan-mir/release/deps/libmy_crate-0a1b.rmeta"]}
{"reason":"compiler-artifact","package_id":"registry+https://x#libm@0.2.16","target":{"name":"libm"},"filenames":["/w/t/libm-99.rmeta"]}
{"reason":"build-finished","success":true}
{"reason":"compiler-artifact","package_id":"path+file:///w/crates/a#my-crate@0.1.0","target":{"name":"build-script-build"},"filenames":["/w/t/build_script_build-77"]}
not json"#;
        let units = units_of_messages(msgs, &members);
        assert_eq!(units.len(), 1);
        assert_eq!(units.get("my_crate-0a1b").map(String::as_str), Some("path+file:///w/crates/a#my-crate@0.1.0"));
    }

    /// Methodology (the version-survival design): the canary on the
    /// toolchain this workspace pins. It compiles [`CANARY_SRC`] with
    /// `--emit=mir` and must find an adapter that reads every
    /// [`CANARY_EDGES`] entry; a shard round-trips through JSON unchanged.
    ///
    /// Result (2026-12-07, rustc 1.99.1): passes with `mir-text-v1`.
    #[test]
    fn the_canary_passes_on_the_pinned_toolchain() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let (adapter, rustc) = match canary(root) {
            Ok(r) => r,
            Err(e) => panic!("canary: {e}"),
        };
        assert_eq!(adapter, MirAdapter::TextV1);
        assert!(rustc.starts_with("rustc "), "{rustc}");
        let shard = MirShard {
            schema: SHARD_SCHEMA,
            adapter: adapter.id().into(),
            rustc,
            crate_name: "c".into(),
            src: "c.rs".into(),
            cfg: vec!["feature=\"std\"".into()],
            target: "wasm32-unknown-unknown".into(),
            externs: vec!["petir".into()],
            pass: FEATURES_PASS.into(),
            functions: parse_mir_text_v1("fn f() -> () {\n    bb0: {\n        _0 = g() -> [return: bb1, unwind continue];\n    }\n}\n"),
        };
        let back: MirShard = serde_json::from_str(&serde_json::to_string(&shard).unwrap()).unwrap();
        assert_eq!(back, shard);
        assert_eq!(back.functions[0].calls, vec![("g".to_string(), false)]);
        assert_eq!(MirAdapter::from_id("mir-text-v1"), Some(MirAdapter::TextV1));
        assert_eq!(MirAdapter::from_id("nope"), None);
    }

    /// Methodology (GitHub #2071 item 3): placing shards on several
    /// threads gives exactly what one thread gives. A two-crate fixture
    /// with four shards (`a`'s default build, its all-features pass, a
    /// wasm32 compilation of it, and `b`), each with workspace, std,
    /// re-exported and closure calls, is placed by
    /// [`edges_of_shards`] and by [`edges_of_shards_serial`] (the function
    /// before the change, kept as the oracle), each on a fresh resolver; the
    /// two [`MirReport`]s must be equal, field for field (edges, callers,
    /// counts, per-name call records, and with `KOVAN_MIR_DUMP`'s lists).
    ///
    /// Prediction (before the first run, 2026-12-09): equal.
    ///
    /// Result (2026-12-09): equal.
    #[test]
    fn placing_in_parallel_changes_nothing() {
        use super::super::code_walk::syn_resolver::SynMember;
        let d = match tempfile::tempdir() {
            Ok(d) => d,
            Err(e) => panic!("a tempdir is needed for the fixture: {e}"),
        };
        let files = [
            ("crates/a/src/lib.rs", "pub mod geo;\npub fn f() {\n    g();\n    geo::area();\n}\npub fn g() {\n    b::h();\n}\n#[cfg(target_arch = \"wasm32\")]\npub fn web() {}\n#[cfg(feature = \"gpu\")]\npub fn gpu() {}\n"),
            ("crates/a/src/geo.rs", "pub fn area() {}\n"),
            ("crates/b/src/lib.rs", "mod inner;\npub use inner::h;\npub fn h2() {}\n"),
            ("crates/b/src/inner.rs", "pub fn h() {\n    crate::h2();\n}\n"),
        ];
        for (f, t) in files {
            let path = d.path().join(f);
            if let Some(parent) = path.parent() {
                match std::fs::create_dir_all(parent) {
                    Ok(()) => {}
                    Err(e) => panic!("{f}: {e}"),
                }
            }
            match std::fs::write(&path, t) {
                Ok(()) => {}
                Err(e) => panic!("{f}: {e}"),
            }
        }
        let body = |calls: &[&str]| -> String {
            let mut out = String::from("    bb0: {\n");
            for (i, c) in calls.iter().enumerate() {
                out.push_str(&format!("        _{} = {c}() -> [return: bb{}, unwind continue];\n", i + 1, i + 1));
            }
            out.push_str("    }\n");
            out
        };
        let mir = |fns: &[(&str, &[&str])]| -> Vec<MirFn> {
            let mut text = String::new();
            for (h, calls) in fns {
                text.push_str(&format!("fn {h}() -> () {{\n{}}}\n", body(calls)));
            }
            parse_mir_text_v1(&text)
        };
        let shard = |krate: &str, src: &str, target: &str, pass: &str, cfg: &[&str], externs: &[&str], functions: Vec<MirFn>| MirShard {
            schema: SHARD_SCHEMA,
            adapter: "mir-text-v1".into(),
            rustc: "rustc test".into(),
            crate_name: krate.into(),
            src: d.path().join(src).to_string_lossy().to_string(),
            cfg: cfg.iter().map(|c| c.to_string()).collect(),
            target: target.into(),
            externs: externs.iter().map(|c| c.to_string()).collect(),
            pass: pass.into(),
            functions,
        };
        let a_fns: &[(&str, &[&str])] = &[("f", &["g", "geo::area", "std::mem::drop", "Vec::<u8>::new"]), ("g", &["b::h", "h"]), ("f::{closure#0}", &["g", "g"]), ("geo::area", &[])];
        let shards = vec![
            shard("a", "crates/a/src/lib.rs", "", "", &["feature=\"std\""], &["b"], mir(a_fns)),
            shard("a", "crates/a/src/lib.rs", "", FEATURES_PASS, &["feature=\"std\"", "feature=\"gpu\""], &["b"], {
                let mut v = mir(a_fns);
                v.extend(mir(&[("gpu", &["g"])]));
                v
            }),
            shard("a", "crates/a/src/lib.rs", WASM_TARGET, "", &[], &["b"], {
                let mut v = mir(a_fns);
                v.extend(mir(&[("web", &["g", "f"])]));
                v
            }),
            shard("b", "crates/b/src/lib.rs", "", "", &[], &[], mir(&[("inner::h", &["h2"]), ("h2", &["core::panicking::panic"])])),
        ];
        let members = vec![
            SynMember { dir: "crates/a".into(), lib_names: vec!["a".into()], deps: vec![1], roots: Vec::new() },
            SynMember { dir: "crates/b".into(), lib_names: vec!["b".into()], deps: Vec::new(), roots: Vec::new() },
        ];
        let fresh = || {
            let mut r = SynResolver::new(d.path(), members.clone());
            r.set_host_cfg("target_arch=\"x86_64\"\nunix\n");
            r
        };
        let (mut r1, mut r2) = (fresh(), fresh());
        let serial = edges_of_shards_serial(d.path(), shards.iter(), &mut r1);
        let parallel = edges_of_shards(d.path(), shards.iter(), &mut r2);
        assert!(serial.edges.len() >= 5, "the fixture places calls: {serial:?}");
        assert!(serial.call_names.values().any(|n| n.contains_key("new")), "a std call is recorded by name");
        assert_eq!(parallel, serial);
    }

    /// Methodology (GitHub #2071 item 3): the same comparison on this
    /// workspace's own shards (`target/kovan-mir/shards`, written by any MIR
    /// run), with the wall time of each. Ignored: it needs those shards and
    /// takes minutes.
    /// `cargo test --release -p knowledge-oriented-vv-analysis-for-nuclear-sciences-kovan --lib -- --ignored the_parallel_placement_equals_the_serial_on_this_workspace --nocapture`
    ///
    /// Prediction (before the first run, 2026-12-09): equal; the parallel
    /// one faster by about the core count.
    ///
    /// Result: see `crates/kovan/docs/mir-calls.md`, "Placing in
    /// parallel".
    #[test]
    #[ignore]
    fn the_parallel_placement_equals_the_serial_on_this_workspace() {
        let root = match dunce::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")) {
            Ok(r) => r,
            Err(e) => panic!("the workspace root: {e}"),
        };
        let shards = match read_shards(&root.join("target").join("kovan-mir").join("shards")) {
            Ok(s) => s,
            Err(e) => panic!("run a MIR generation first: {e}"),
        };
        let json = match crate::code_map::run_cargo_metadata(&root, false) {
            Ok(j) => j,
            Err(e) => panic!("cargo metadata: {e}"),
        };
        let fresh = || match super::super::call_graph::syn_resolver_for(&root, &json) {
            Ok(mut r) => {
                r.set_host_cfg(&host_cfg(&root));
                r
            }
            Err(e) => panic!("resolver: {e}"),
        };
        let mut r1 = fresh();
        let t = std::time::Instant::now();
        let serial = edges_of_shards_serial(&root, shards.values(), &mut r1);
        let serial_s = t.elapsed().as_secs_f64();
        drop(r1);
        let mut r2 = fresh();
        let t = std::time::Instant::now();
        let parallel = edges_of_shards(&root, shards.values(), &mut r2);
        let parallel_s = t.elapsed().as_secs_f64();
        eprintln!(
            "{} shards, {} calls, {} edges: serial {serial_s:.1} s, parallel {parallel_s:.1} s on {} threads",
            serial.shards,
            serial.calls,
            serial.edges.len(),
            placing_threads(shards.len())
        );
        assert!(parallel == serial, "the parallel placement differs from the serial one");
    }

    /// Methodology: the build-folder marker. A folder with no marker (made
    /// by another layout) is emptied and marked; a marked one is kept; a
    /// marker naming another rustc empties it again.
    ///
    /// Result (2026-12-07): passes.
    #[test]
    fn a_build_folder_of_another_layout_is_emptied() {
        let d = tempfile::tempdir().unwrap();
        let build = d.path().join("kovan-mir");
        std::fs::create_dir_all(build.join("release")).unwrap();
        std::fs::write(build.join("release/old.rmeta"), "x").unwrap();
        ensure_build_layout(&build, "rustc 1.99.1").unwrap();
        assert!(!build.join("release/old.rmeta").exists());
        std::fs::write(build.join("kept"), "x").unwrap();
        ensure_build_layout(&build, "rustc 1.99.1").unwrap();
        assert!(build.join("kept").exists());
        ensure_build_layout(&build, "rustc 1.100.0").unwrap();
        assert!(!build.join("kept").exists());
    }

    /// Methodology: the SCIP-index instruments on a hand-built index (the
    /// wire format rust-analyzer writes, `scip::encode`) over a file of five
    /// functions. `edges_of_scip_index` gives an edge for each reference
    /// inside a body to a symbol defined on a function's line: `caller ->
    /// callee`, and `wrong -> caller` (its token is indexed as `caller`).
    /// `classify_against_index` sorts three MIR-only edges into `callee`:
    /// from `unknown` (the token has no occurrence: the index has nothing),
    /// from `wrong` (the index points elsewhere, listed as a disagreement)
    /// and from `silent` (the name is not written). Test-target separation:
    /// two test files are separate targets, a shared `tests/common` module
    /// and the library are not.
    ///
    /// Result (2026-12-07): passes.
    #[test]
    fn the_index_instruments_read_references_and_judge_mir_only_edges() {
        use crate::scip::encode::{index, Occ};
        let d = tempfile::tempdir().unwrap();
        let file = "crates/a/src/lib.rs";
        let text = "pub fn callee() {}\npub fn caller() {\n    callee();\n}\npub fn unknown() {\n    callee();\n}\npub fn wrong() {\n    callee();\n}\npub fn silent() {\n    let _x = 1;\n}\n";
        std::fs::create_dir_all(d.path().join("crates/a/src")).unwrap();
        std::fs::write(d.path().join(file), text).unwrap();
        let c = "rust-analyzer cargo a 0.1.0 callee().";
        let k = "rust-analyzer cargo a 0.1.0 caller().";
        let occs: Vec<Occ> = vec![(&[0, 7, 13], c, 1), (&[1, 7, 13], k, 1), (&[2, 4, 10], c, 0), (&[8, 4, 10], k, 0)];
        let ix = crate::scip::ScipIndex::decode(&index("1.0", &[(file, &occs)])).unwrap();
        let at = |l: u32| (file.to_string(), l);
        let edges = edges_of_scip_index(d.path(), &ix);
        let want: BTreeSet<MirEdge> = [(at(2), at(1), false), (at(8), at(2), false)].into_iter().collect();
        assert_eq!(edges, want);
        let mine: Vec<MirEdge> = vec![(at(5), at(1), false), (at(8), at(1), false), (at(11), at(1), false)];
        let refs: Vec<&MirEdge> = mine.iter().collect();
        let (counts, disagree) = classify_against_index(d.path(), &ix, &refs);
        assert_eq!(counts.get("index has nothing at the call"), Some(&1));
        assert_eq!(counts.get("index points elsewhere"), Some(&1));
        assert_eq!(counts.get("name not written in the body"), Some(&1));
        assert_eq!(disagree, vec![format!("{file}:8 -> {file}:1")]);
        assert_eq!(without_kind(&[(at(1), at(2), true)].into_iter().collect()), [(at(1), at(2), false)].into_iter().collect());
        let r = d.path();
        std::fs::create_dir_all(r.join("crates/a/tests/common")).unwrap();
        assert!(separate_targets(r, "crates/a/tests/x.rs", "crates/a/tests/y.rs"));
        assert!(!separate_targets(r, "crates/a/tests/x.rs", "crates/a/tests/common/mod.rs"));
        assert!(!separate_targets(r, "crates/a/tests/x.rs", "crates/a/src/lib.rs"));
        assert!(separate_targets(r, "crates/a/src/lib.rs", "crates/a/tests/y.rs"));
        std::fs::create_dir_all(r.join("crates/a/examples/big")).unwrap();
        std::fs::write(r.join("crates/a/examples/big/main.rs"), "").unwrap();
        assert_eq!(own_target(r, "crates/a/examples/big/ui.rs"), Some("crates/a/examples/big".to_string()));
    }

    /// Methodology (GitHub #2065): a function nested in another gives the
    /// outer one its compiler callees (a value stays a value), and a
    /// sibling function gets nothing.
    ///
    /// Result (2026-12-07): passes.
    #[test]
    fn nested_functions_lend_their_callees_to_the_function_around_them() {
        let d = tempfile::tempdir().unwrap();
        let file = "src/lib.rs";
        std::fs::create_dir_all(d.path().join("src")).unwrap();
        std::fs::write(d.path().join(file), "fn outer() {\n    fn inner() {\n        g();\n    }\n}\nfn g() {}\nfn sibling() {}\n").unwrap();
        let at = |l: u32| (file.to_string(), l);
        let mut table = std::collections::HashMap::new();
        table.insert(at(1), BTreeSet::new());
        table.insert(at(2), [at(6)].into_iter().collect());
        table.insert(at(7), BTreeSet::new());
        let mut values: std::collections::HashSet<_> = [(at(2), at(6))].into_iter().collect();
        merge_nested_callees(d.path(), &mut table, &mut values);
        assert!(table[&at(1)].contains(&at(6)));
        assert!(values.contains(&(at(1), at(6))));
        assert!(table[&at(7)].is_empty());
    }
}
