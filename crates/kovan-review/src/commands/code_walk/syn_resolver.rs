//! **Structural call resolution: no rust-analyzer** (GitHub #2065).
//!
//! Everyday kovan resolves the calls in a function body from the source
//! alone, so it never has to run the expensive semantic index (`rust-analyzer
//! scip`, 10–12 GiB per partition on this workspace) to open code, list a
//! function's callees or stamp it. The semantic index stays available, run
//! when the user asks for it ([`super::super::call_graph::CallBackend::Scip`]).
//!
//! **What "structural" means.** Every function declaration of every member
//! crate is read with the same text scanner the call walk uses
//! ([`super::source::FileIndex`]); each file's `use` declarations are read
//! with `syn`. A call-shaped token is then resolved by name and path only:
//!
//! - `Type::f(` / `Self::f(`: a method or associated function `f` declared in
//!   `impl Type` (or `trait Type`);
//! - `module::f(` / `crate::f(` / `other_crate::module::f(`: a free function
//!   `f` in a file that is that module;
//! - `f(`: a free function `f` in the same file, else the one its `use`
//!   names, else the only one in the crate, else the only one in the
//!   workspace;
//! - `self.f(`: the method `f` of the `impl` around the call; ~~`.f(`: the
//!   only method `f` declared in the crate, else in the workspace~~ any
//!   other `.f(` is left unresolved, since the receiver's type is not known
//!   (CHANGED 2026-12-07, measured against SCIP);
//! - only into the caller's own crate or the library of a crate it depends
//!   on, and a test, example or bench target's functions only from that
//!   target;
//! - a bare name passed as a value (`.map(f)`) only to the same file's
//!   function or an imported one (it is most often a variable).
//!
//! **A guess is never passed off as a resolution.** When more than one
//! declaration fits, nothing is answered and the walk records the call as
//! unresolved; when no workspace declaration of that name exists at all, the
//! call is reported as outside the workspace (std or a dependency). The call
//! graph a structural run writes says so (`Backend::Syn`, with these counts),
//! and nothing built from it is presented as compiler-verified. Calls into
//! the workspace that only type inference could place (a method on a value
//! whose type has several methods of that name, a trait method chosen by
//! type, a macro's expansion) stay unresolved here and are what the semantic
//! validation adds.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use super::source::{Container, FileIndex, FnDecl};

/// A definition site: absolute path, 0-based line and char column (the
/// builder's `Site`).
type Site = (PathBuf, u32, u32);

/// The site of a call that resolves outside the workspace: a relative path,
/// which [`super::builder::Workspace::expand`] counts as external.
pub(crate) const OUTSIDE_SITE: &str = "<outside the workspace, by name>";

/// What [`SynResolver::uses_of`] reads from a file.
#[derive(Debug, Default)]
struct FileUses {
    imports: HashMap<String, Vec<String>>,
    globs: Vec<Vec<String>>,
    /// Names of the types, traits and functions it declares.
    declares: std::collections::HashSet<String>,
    /// The `use` declarations inside its inline `mod name { .. }` blocks,
    /// which `imports` and `globs` (the file's own module) leave out.
    inline: Vec<InlineUses>,
    /// Every identifier the file writes directly before `::` (`boon_lay`
    /// of `boon_lay::triso::..`), and every `extern crate` name: the crates
    /// it names, which rustc therefore loads.
    path_heads: std::collections::HashSet<String>,
    /// The names of its out-of-line module declarations (`mod common;`).
    mod_decls: std::collections::HashSet<String>,
    /// Every call it writes through a path of two or more segments
    /// (`dhoby_ghaut::web_demo::lesson::parse::<R>(..)`), generics dropped.
    call_paths: Vec<Vec<String>>,
}

/// The `use` declarations of one inline module of a file
/// (`pub mod prelude { pub use crate::flexpart::decay::decay_constant; }`).
#[derive(Debug, Default)]
struct InlineUses {
    /// The inline module's path below the file's module (`["prelude"]`).
    path: Vec<String>,
    /// Every name its `use` declarations bring in, with its path as written.
    imports: HashMap<String, Vec<String>>,
    /// The paths its `pub use ..::*` declarations bring in whole.
    globs: Vec<Vec<String>>,
}

/// One function declaration of the workspace.
#[derive(Debug, Clone)]
struct Def {
    /// Workspace-relative file, `/`-separated.
    rel: String,
    line: u32,
    character: u32,
    container: Container,
    /// Index into [`SynResolver::members`].
    krate: usize,
    /// Its module path within its crate, as rustc prints it: the file's
    /// module, inline `mod` blocks and, for a nested `fn`, the functions
    /// around it ([`module_paths`]).
    module: Vec<String>,
    /// For a method, its `impl` header as written, whitespace-collapsed
    /// (`impl<T> Mul<f64> for &Vec3<T>`): the trait's type arguments and the
    /// self type's reference, which the container drops ([`impl_headers`]).
    impl_header: Option<String>,
    /// Whether it has a body (a trait's required method or an `extern`
    /// declaration has none, and is never compiled on its own).
    has_body: bool,
    /// For a method, its impl's self type and trait as their real names,
    /// through the file's `use` renames (`use lesson::Rung as RungTrait;
    /// impl RungTrait for Rung` implements trait `Rung`): what the compiler
    /// prints. `None` outside an impl.
    impl_real: Option<(String, Option<String>)>,
    /// Declared under a positive `cfg(target_arch = "wasm32")` (or
    /// `target_family = "wasm"`) attribute: never compiled natively.
    wasm_only: bool,
    /// The predicates of the `#[cfg(..)]` attributes just above it, as
    /// written (`all(not(target_os = "android"), unix)`).
    cfgs: Vec<String>,
    /// Visible outside its crate: declared `pub` (not `pub(crate)`), and
    /// every module on its path declared `pub mod`. rustc prints an item by
    /// its bare name when no other exported item in the crate graph has it.
    exported: bool,
}

/// What a structural run resolved, for the report and the graph's generator
/// line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct SynCounts {
    /// Calls placed on exactly one workspace declaration.
    pub(crate) resolved: usize,
    /// Calls that fit more than one declaration: left unresolved.
    pub(crate) ambiguous: usize,
    /// Calls whose name no workspace function has: std or a dependency.
    pub(crate) outside: usize,
    /// Calls with a workspace name that no rule placed.
    pub(crate) unresolved: usize,
}

/// One member crate: its folder and the names a path uses for it.
#[derive(Debug, Clone)]
pub(crate) struct SynMember {
    /// Workspace-relative folder, `/`-separated (empty for the root).
    pub(crate) dir: String,
    /// Its library targets' names (`kovan_common`), as written in paths.
    pub(crate) lib_names: Vec<String>,
    /// The other members it can call (indexes into the member list): its
    /// dependency closure, dev-dependencies included (`cargo metadata`).
    /// A call never resolves into a crate outside it.
    pub(crate) deps: Vec<usize>,
    /// Its targets' root files, workspace-relative (`crates/a/src/lib.rs`,
    /// `crates/a/tutorials/cavity.rs`): each is a crate root, and the files
    /// under its folder its modules ([`module_of_file`]).
    pub(crate) roots: Vec<String>,
}

/// The file whose calls are being resolved: read once per file.
struct Current {
    rel: String,
    lines: Vec<String>,
    /// The same lines with comments and literals blanked
    /// ([`FileIndex::code`]).
    code: Vec<String>,
    fns: Vec<FnDecl>,
    /// Name brought into scope by a `use` -> its full path (`a::b::f`).
    imports: HashMap<String, Vec<String>>,
}

/// The compilation whose functions and calls are placed next
/// ([`SynResolver::set_active_target`], `set_active_pass`,
/// `set_active_deps`): a shard's target (empty for the host), its pass
/// (empty for the default build, `features` for the all-features one) and
/// the members it can load (the closure of its `--extern` crates; `None`:
/// every dependency). Per thread, so shards can be placed on several
/// threads at once (GitHub #2071 item 3); a thread that sets none sees the
/// host's default build.
#[derive(Debug, Default)]
struct Active {
    target: String,
    pass: String,
    deps: Option<std::collections::HashSet<usize>>,
}

thread_local! {
    /// The calling thread's [`Active`].
    static ACTIVE: std::cell::RefCell<Active> = std::cell::RefCell::new(Active::default());
}

/// Answers definition queries by name and path (module doc).
pub(crate) struct SynResolver {
    root: PathBuf,
    members: Vec<SynMember>,
    by_name: HashMap<String, Vec<Def>>,
    current: Option<Current>,
    pub(crate) counts: SynCounts,
    /// What the compiler says each function calls (GitHub #2065): caller
    /// (file, 1-based line) -> callees (file, 1-based line). Every function
    /// a shard placed has an entry, those calling nothing included.
    mir: Option<HashMap<(String, u32), BTreeSet<(String, u32)>>>,
    /// The function whose calls are being resolved, for [`Self::mir`].
    mir_caller: Option<(String, u32)>,
    /// For a file mounted by `#[path = ".."] mod x;`, the file that mounts
    /// it: the mounted file belongs to that file's target
    /// ([`Self::target_of_file`]).
    mounted_from: HashMap<String, Vec<String>>,
    /// The host's cfg (`rustc --print cfg`: `unix`, `target_os="linux"`):
    /// a declaration whose `cfg` is false here was not compiled
    /// ([`Self::set_host_cfg`]). Empty: not known, every `cfg` holds.
    host_cfg: std::collections::HashSet<String>,
    /// Other targets' cfg (`rustc --print cfg --target <triple>`), by
    /// triple ([`Self::set_target_cfg`]).
    target_cfg: HashMap<String, std::collections::HashSet<String>>,
    // ~~active_target, active_deps, active_pass: RwLock fields~~ MOVED
    // 2026-12-09 (GitHub #2071 item 3) to the calling thread's [`ACTIVE`],
    // so each placing thread has its own compilation.
    /// Per member, the `--cfg` values its compilations had (features).
    crate_cfg: HashMap<(String, String, usize), std::collections::HashSet<String>>,
    /// Per file: its `use` names, glob re-exports and the items it declares
    /// (`struct`, `enum`, `type`, `trait`, `fn` names), read once for
    /// [`Self::follow_reexport`] and [`Self::type_module`].
    file_uses: std::sync::RwLock<HashMap<String, std::sync::Arc<FileUses>>>,
    /// Type aliases (`type VolScalarField = VolField<f64>;`): alias name to
    /// the bare names of what it stands for. The compiler prints the real
    /// type, an `impl` may be written on the alias.
    aliases: HashMap<String, std::collections::HashSet<String>>,
    /// Types re-exported under another name (`pub use
    /// tampines_steam_tables::prelude::TampinesSteamTableCV as HemSteamCv;`):
    /// new name to the original names. The compiler prints a dependency's
    /// type by its visible path, so by the new name.
    renames: HashMap<String, std::collections::HashSet<String>>,
    /// The same aliases' full targets, type arguments kept (`VolField<f64>`).
    alias_full: HashMap<String, Vec<String>>,
    /// Each file's module path within its crate, with the crate (index into
    /// `members`), for following re-exports ([`Self::follow_reexport`]).
    file_modules: HashMap<String, (usize, Vec<String>)>,
    /// The files of [`Self::file_modules`] by their module path's last
    /// segment (crate roots under `""`), to find a module's files quickly.
    files_by_last: HashMap<String, Vec<String>>,
    /// Files named `main.rs` in a folder of `tests`, `examples` or
    /// `benches` (a target with a folder of its own), workspace-relative.
    target_roots: std::collections::HashSet<String>,
    /// Each member's module names (every segment of its declarations'
    /// module paths: rustc prints a re-exported module by its visible path,
    /// which can start at any depth), for [`Self::known_root`].
    top_modules: HashMap<usize, std::collections::HashSet<String>>,
    /// The functions the compiler compiled (file, 1-based line), once the
    /// MIR shards' headers are placed: a callee with a body that is not
    /// among them was configured out (`#[cfg(target_arch = "wasm32")]`)
    /// and cannot be what a call reached.
    compiled: Option<std::collections::HashSet<(String, u32)>>,
    /// Call sites answered from the compiler's callees, and those left to
    /// the structural rules (their function had no compiler output).
    pub(crate) mir_counts: (usize, usize),
    /// Call sites whose name fits several of the compiler's callees of the
    /// function (`a.get()` and `b.get()` of two types) that no structural
    /// rule split: answered with all of them (each is called there; which
    /// line is which is not known). Since 2026-12-09 (GitHub #2070) only for
    /// a function with no call record ([`Self::set_mir_names`]); with one,
    /// such a site is [`Self::mir_mixed`]'s.
    pub(crate) mir_shared: usize,
    /// (caller, callee) pairs the compiler saw as a function passed by
    /// value, not called.
    mir_values: std::collections::HashSet<((String, u32), (String, u32))>,
    /// Per caller and callee name, where the compiler's calls of the name
    /// went and how many ([`crate::commands::mir_calls::MirReport::call_names`]).
    mir_names: crate::commands::mir_calls::CallNames,
    /// The callers of [`Self::mir_names`] by file, as 1-based lines.
    mir_names_lines: HashMap<String, Vec<u32>>,
    /// Memo of [`Self::sites_named`]: (caller, name) -> call sites.
    site_memo: HashMap<((String, u32), String), u32>,
    /// Call sites whose name the compiler's calls do not settle (some went
    /// to std, to another declaration, or fewer were compiled than the
    /// source writes): answered by a written type or a `self` receiver,
    /// else left unresolved (GitHub #2070).
    pub(crate) mir_mixed: usize,
}

/// The `.rs` files under `dir`, recursively, skipping `target` and hidden
/// folders.
fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        // An unreadable folder has no files to index.
        Err(_) => return,
    };
    for entry in entries {
        let entry = match entry {
            Ok(e) => e,
            // An entry that cannot be read is not indexed.
            Err(_) => continue,
        };
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        let is_dir = match entry.file_type() {
            Ok(t) => t.is_dir(),
            Err(_) => false,
        };
        if is_dir {
            if name != "target" && !name.starts_with('.') {
                rust_files(&path, out);
            }
        } else if name.ends_with(".rs") {
            out.push(path);
        }
    }
}

/// The bare type name of an `impl` self type: `crate::a::Foo<T>` -> `Foo`.
fn bare_type(t: &str) -> &str {
    let before_generics = t.split('<').next().unwrap_or(t).trim();
    let last = before_generics.rsplit("::").next().unwrap_or(before_generics);
    last.trim_start_matches('&').trim_start_matches("mut ").trim()
}

/// The identifier starting at char column `col` of `line`.
fn ident_at(line: &str, col: u32) -> String {
    line.chars()
        .skip(col as usize)
        .take_while(|c| *c == '_' || c.is_alphanumeric())
        .collect()
}

/// The `a::b::` path written before char column `col`, as segments
/// (`["a", "b"]`; empty when the token is not qualified). Turbofish
/// generics (`Vec::<T>::new`) end the path.
pub(crate) fn qualifier(line: &str, col: u32) -> Vec<String> {
    let chars: Vec<char> = line.chars().collect();
    let mut i = (col as usize).min(chars.len());
    let mut out = Vec::new();
    loop {
        let mut j = i;
        while j > 0 && chars[j - 1] == ' ' {
            j -= 1;
        }
        if j < 2 || chars[j - 1] != ':' || chars[j - 2] != ':' {
            break;
        }
        let mut k = j - 2;
        while k > 0 && chars[k - 1] == ' ' {
            k -= 1;
        }
        let end = k;
        while k > 0 && (chars[k - 1] == '_' || chars[k - 1].is_alphanumeric()) {
            k -= 1;
        }
        if k == end {
            break;
        }
        out.push(chars[k..end].iter().collect::<String>());
        i = k;
    }
    out.reverse();
    out
}

/// Whether the token at `col` is a method call: `.name(`.
fn is_method_call(line: &str, col: u32) -> bool {
    let chars: Vec<char> = line.chars().collect();
    let mut j = (col as usize).min(chars.len());
    while j > 0 && chars[j - 1] == ' ' {
        j -= 1;
    }
    j > 0 && chars[j - 1] == '.'
}

/// Whether the method call at `col` is on `self` (`self.name(`).
fn on_self(line: &str, col: u32) -> bool {
    let chars: Vec<char> = line.chars().collect();
    let mut j = (col as usize).min(chars.len());
    while j > 0 && chars[j - 1] == ' ' {
        j -= 1;
    }
    if j == 0 || chars[j - 1] != '.' {
        return false;
    }
    j -= 1;
    while j > 0 && chars[j - 1] == ' ' {
        j -= 1;
    }
    j >= 4
        && chars[j - 4..j].iter().collect::<String>() == "self"
        && (j == 4 || !(chars[j - 5] == '_' || chars[j - 5].is_alphanumeric()))
}

/// Whether the identifier at `col` is called (`name(` or `name::<T>(`),
/// rather than named as a value (`.map(name)`, most often a variable).
fn is_called(line: &str, col: u32) -> bool {
    let rest: String = line.chars().skip(col as usize).skip_while(|c| *c == '_' || c.is_alphanumeric()).collect();
    let rest = rest.trim_start();
    rest.starts_with('(') || rest.starts_with("::")
}

/// How many calls of `name` the code `lines` (comments and literals
/// blanked) write: the name as a whole word followed by `(`, or by a
/// turbofish (`::<..>`) and `(`, and not declared there (`fn name(`).
/// A macro (`name!(`) is not a call of it.
pub(crate) fn count_call_sites<'a>(lines: impl Iterator<Item = &'a str>, name: &str) -> u32 {
    let word = |c: char| c == '_' || c.is_alphanumeric();
    let mut n = 0u32;
    if name.is_empty() {
        return 0;
    }
    for line in lines {
        let c: Vec<char> = line.chars().collect();
        let w: Vec<char> = name.chars().collect();
        let mut i = 0usize;
        while i + w.len() <= c.len() {
            if c[i..i + w.len()] != w[..] || (i > 0 && word(c[i - 1])) || c.get(i + w.len()).is_some_and(|ch| word(*ch)) {
                i += 1;
                continue;
            }
            let before: String = c[..i].iter().collect();
            let declared = before.trim_end().ends_with("fn") && before.trim_end().len() >= 2 && !before.trim_end()[..before.trim_end().len() - 2].ends_with(|ch: char| word(ch));
            let mut j = i + w.len();
            while j < c.len() && c[j].is_whitespace() {
                j += 1;
            }
            // A turbofish: `::<` up to its matching `>`.
            if c.get(j) == Some(&':') && c.get(j + 1) == Some(&':') && c.get(j + 2) == Some(&'<') {
                let mut depth = 0i32;
                let mut k = j + 2;
                while k < c.len() {
                    match c[k] {
                        '<' => depth += 1,
                        '>' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    k += 1;
                }
                j = k + 1;
                while j < c.len() && c[j].is_whitespace() {
                    j += 1;
                }
            }
            if c.get(j) == Some(&'(') && !declared {
                n += 1;
            }
            i += w.len();
        }
    }
    n
}

/// Whether the compiler's calls of a name in a function (`calls`,
/// placement -> count, [`crate::commands::mir_calls::placement_key`]) say
/// that each of its `sites` call sites calls `target`: every compiled call
/// of the name went there, and at least as many were compiled as the source
/// writes (GitHub #2070: a same-named std method, `Vec::as_slice` beside a
/// workspace `Field::as_slice`, or a site in configured-out code, makes
/// them not say it).
pub(crate) fn compiler_decides(calls: &BTreeMap<String, u32>, target: &str, sites: u32) -> bool {
    calls.len() == 1 && calls.get(target).is_some_and(|m| sites <= *m)
}

/// Every name a file's `use` declarations bring into scope, with its full
/// path. A file `syn` cannot parse has none (its calls then fall back to the
/// crate-wide rules).
fn imports_of(text: &str) -> HashMap<String, Vec<String>> {
    let mut out = HashMap::new();
    let file = match syn::parse_file(text) {
        Ok(f) => f,
        Err(_) => return out,
    };
    for item in &file.items {
        if let syn::Item::Use(u) = item {
            use_tree(&u.tree, &mut Vec::new(), &mut out);
        }
    }
    out
}

/// Where a `let` (or `let mut`) in the function around line `l` binds
/// `name` on a line before `l`, as (line, column), 0-based; the nearest
/// one. Comments are skipped. `None` when no such binding exists.
fn let_binding_before(lines: &[String], fns: &[FnDecl], l: u32, name: &str) -> Option<(u32, u32)> {
    if name.is_empty() {
        return None;
    }
    let start = fns.iter().filter_map(|f| f.body.filter(|(a, b)| *a <= l && l <= *b).map(|(a, _)| a)).max()?;
    for ln in (start..l).rev() {
        let line = lines.get(ln as usize)?;
        let code = line.split("//").next().unwrap_or("");
        let mut from = 0usize;
        while let Some(i) = code[from..].find("let ") {
            let at = from + i;
            from = at + 4;
            if at > 0 && code[..at].chars().next_back().is_some_and(|c| c == '_' || c.is_alphanumeric()) {
                continue;
            }
            let rest = &code[at + 4..];
            let rest_trim = rest.trim_start();
            let rest_trim = rest_trim.strip_prefix("mut ").map(str::trim_start).unwrap_or(rest_trim);
            let bound: String = rest_trim.chars().take_while(|c| *c == '_' || c.is_alphanumeric()).collect();
            if bound == name {
                let col = code.len() - rest_trim.len();
                return Some((ln, code[..col].chars().count() as u32));
            }
        }
    }
    None
}

/// The paths of two or more segments `text`'s code calls through
/// (`a::b::f(` and `a::b::f::<T>(`), generics dropped; comments and
/// literals are not read.
fn call_paths_of(text: &str) -> Vec<Vec<String>> {
    let code = super::source::blank_non_code(text);
    let c: Vec<char> = code.chars().collect();
    let ident = |ch: char| ch == '_' || ch.is_alphanumeric();
    let mut out: Vec<Vec<String>> = Vec::new();
    let mut i = 0usize;
    while i < c.len() {
        if !(ident(c[i]) && (i == 0 || !(ident(c[i - 1]) || c[i - 1] == ':'))) {
            i += 1;
            continue;
        }
        let mut segs: Vec<String> = Vec::new();
        let mut j = i;
        loop {
            let start = j;
            while j < c.len() && ident(c[j]) {
                j += 1;
            }
            segs.push(c[start..j].iter().collect());
            // `::<..>`: skip the generics.
            if c.get(j) == Some(&':') && c.get(j + 1) == Some(&':') && c.get(j + 2) == Some(&'<') {
                let mut depth = 0i32;
                let mut k = j + 2;
                while k < c.len() {
                    match c[k] {
                        '<' => depth += 1,
                        '>' => {
                            depth -= 1;
                            if depth == 0 {
                                k += 1;
                                break;
                            }
                        }
                        _ => {}
                    }
                    k += 1;
                }
                j = k;
            }
            if c.get(j) == Some(&':') && c.get(j + 1) == Some(&':') && c.get(j + 2).is_some_and(|ch| ident(*ch)) {
                j += 2;
                continue;
            }
            break;
        }
        let mut k = j;
        while k < c.len() && c[k] == ' ' {
            k += 1;
        }
        if segs.len() >= 2 && c.get(k) == Some(&'(') && !out.contains(&segs) {
            out.push(segs);
        }
        i = j.max(i + 1);
    }
    out
}

/// The names of `text`'s out-of-line module declarations (`mod common;`,
/// `pub mod x;`).
fn mod_decls_of(text: &str) -> std::collections::HashSet<String> {
    let mut out = std::collections::HashSet::new();
    for line in text.lines() {
        let t = line.trim();
        let t = t.strip_prefix("pub(crate) ").or_else(|| t.strip_prefix("pub(super) ")).or_else(|| t.strip_prefix("pub ")).unwrap_or(t);
        let Some(rest) = t.strip_prefix("mod ") else { continue };
        let Some(name) = rest.strip_suffix(';') else { continue };
        let name = name.trim();
        if !name.is_empty() && name.chars().all(|c| c == '_' || c.is_alphanumeric()) {
            out.insert(name.to_string());
        }
    }
    out
}

/// Every identifier written directly before `::` in `text`, and every
/// `extern crate` name (comments included: a superset is harmless where it
/// is used, [`SynResolver::named_by_caller`]).
fn path_heads_of(text: &str) -> std::collections::HashSet<String> {
    let mut out = std::collections::HashSet::new();
    let b = text.as_bytes();
    let ident = |c: u8| c == b'_' || c.is_ascii_alphanumeric();
    let mut i = 0usize;
    while i + 1 < b.len() {
        if b[i] == b':' && b[i + 1] == b':' {
            let mut j = i;
            while j > 0 && ident(b[j - 1]) {
                j -= 1;
            }
            if j < i && (j == 0 || b[j - 1] != b':') {
                out.insert(text[j..i].to_string());
            }
            i += 2;
            continue;
        }
        i += 1;
    }
    for line in text.lines() {
        if let Some(rest) = line.trim_start().strip_prefix("extern crate ") {
            let n: String = rest.chars().take_while(|c| *c == '_' || c.is_alphanumeric()).collect();
            if !n.is_empty() {
                out.insert(n);
            }
        }
    }
    out
}

/// `defs` with one declaration per place (the first): a file mounted from
/// several places is declared once per module path.
fn by_place(defs: Vec<&Def>) -> Vec<&Def> {
    let mut seen: Vec<(&str, u32)> = Vec::new();
    let mut out = Vec::new();
    for d in defs {
        if !seen.contains(&(d.rel.as_str(), d.line)) {
            seen.push((d.rel.as_str(), d.line));
            out.push(d);
        }
    }
    out
}

/// The place the declarations `chosen` are at: outside for none, the
/// place when they are all at one (a file `#[path]`-mounted by two crates
/// is declared once in each), ambiguous otherwise.
fn one_place(chosen: &[&Def]) -> MirTarget {
    let mut places: Vec<(&str, u32)> = chosen.iter().map(|d| (d.rel.as_str(), d.line)).collect();
    places.sort_unstable();
    places.dedup();
    match places.as_slice() {
        [] => MirTarget::Outside,
        [(rel, line)] => MirTarget::Here(rel.to_string(), line + 1),
        _ => MirTarget::Ambiguous,
    }
}

/// The binary a file of `src/bin/` belongs to (`src/bin/x.rs` and
/// `src/bin/x/..` give `x`); `None` for any other file.
fn binary_of(rel: &str) -> Option<&str> {
    let at = rel.find("/src/bin/")?;
    let rest = &rel[at + "/src/bin/".len()..];
    let first = rest.split('/').next().unwrap_or(rest);
    Some(first.strip_suffix(".rs").unwrap_or(first))
}

/// The `use` declarations of every inline `mod name { .. }` of a file,
/// nested ones included. A file `syn` cannot parse has none.
fn inline_uses_of(text: &str) -> Vec<InlineUses> {
    let mut out = Vec::new();
    match syn::parse_file(text) {
        Ok(file) => inline_uses_in(&file.items, &mut Vec::new(), &mut out),
        Err(_) => {}
    }
    out
}

fn inline_uses_in(items: &[syn::Item], path: &mut Vec<String>, out: &mut Vec<InlineUses>) {
    for item in items {
        let syn::Item::Mod(m) = item else { continue };
        let Some((_, content)) = &m.content else { continue };
        path.push(m.ident.to_string());
        let mut imports = HashMap::new();
        let mut globs = Vec::new();
        for inner in content {
            if let syn::Item::Use(u) = inner {
                use_tree(&u.tree, &mut Vec::new(), &mut imports);
                if !matches!(u.vis, syn::Visibility::Inherited) {
                    use_globs(&u.tree, &mut Vec::new(), &mut globs);
                }
            }
        }
        if !imports.is_empty() || !globs.is_empty() {
            out.push(InlineUses { path: path.clone(), imports, globs });
        }
        inline_uses_in(content, path, out);
        path.pop();
    }
}

/// The paths a `use` tree's globs bring in (`a::b::*` gives `a::b`).
fn use_globs(tree: &syn::UseTree, prefix: &mut Vec<String>, out: &mut Vec<Vec<String>>) {
    match tree {
        syn::UseTree::Path(p) => {
            prefix.push(p.ident.to_string());
            use_globs(&p.tree, prefix, out);
            prefix.pop();
        }
        syn::UseTree::Group(g) => {
            for t in &g.items {
                use_globs(t, prefix, out);
            }
        }
        syn::UseTree::Glob(_) => out.push(prefix.clone()),
        syn::UseTree::Name(_) | syn::UseTree::Rename(_) => {}
    }
}

fn use_tree(tree: &syn::UseTree, prefix: &mut Vec<String>, out: &mut HashMap<String, Vec<String>>) {
    match tree {
        syn::UseTree::Path(p) => {
            prefix.push(p.ident.to_string());
            use_tree(&p.tree, prefix, out);
            prefix.pop();
        }
        syn::UseTree::Name(n) => {
            let name = n.ident.to_string();
            if name != "self" {
                let mut full = prefix.clone();
                full.push(name.clone());
                out.insert(name, full);
            }
        }
        syn::UseTree::Rename(r) => {
            let mut full = prefix.clone();
            full.push(r.ident.to_string());
            out.insert(r.rename.to_string(), full);
        }
        syn::UseTree::Group(g) => {
            for t in &g.items {
                use_tree(t, prefix, out);
            }
        }
        syn::UseTree::Glob(_) => {}
    }
}

/// The char offset in `code` of 0-based `line` and char index `character`;
/// `None` past the end of the text or of the line.
fn char_offset(code: &[char], line: u32, character: u32) -> Option<usize> {
    let mut at = 0usize;
    for _ in 0..line {
        let nl = code[at..].iter().position(|c| *c == '\n')?;
        at += nl + 1;
    }
    let len = code[at..].iter().position(|c| *c == '\n').unwrap_or(code.len() - at);
    match (character as usize) <= len {
        true => Some(at + character as usize),
        false => None,
    }
}

/// The `use` item of `code` (comments and literals blanked) containing
/// char offset `offset`: the span from just after its `use` keyword to its
/// `;`. `None` when the offset is in no `use` item.
fn use_item_at(code: &[char], offset: usize) -> Option<(usize, usize)> {
    let word = |c: char| c == '_' || c.is_alphanumeric();
    let mut i = 0usize;
    while i + 3 <= code.len() {
        let is_use = code[i..i + 3] == ['u', 's', 'e']
            && (i == 0 || !word(code[i - 1]))
            && code.get(i + 3).is_some_and(|c| c.is_whitespace() || *c == '{' || *c == ':');
        if !is_use {
            i += 1;
            continue;
        }
        let start = i + 3;
        let end = match code[start..].iter().position(|c| *c == ';') {
            Some(n) => start + n,
            None => return None,
        };
        if offset >= i && offset <= end {
            return Some((start, end));
        }
        if start > offset {
            return None;
        }
        i = end + 1;
    }
    None
}

/// The paths of the `use` item spanning `code[start..end]`: each
/// identifier as (first char, char past it, its path up to and including
/// it, whether the path ends there). An alias (`two as second`) carries the
/// path of the item it renames. A leading `::` is dropped.
fn use_paths(code: &[char], start: usize, end: usize) -> Vec<(usize, usize, Vec<String>, bool)> {
    let word = |c: char| c == '_' || c.is_alphanumeric();
    let mut out: Vec<(usize, usize, Vec<String>, bool)> = Vec::new();
    let mut groups: Vec<Vec<String>> = Vec::new();
    let mut current: Vec<String> = Vec::new();
    let mut last: Option<usize> = None;
    let mut alias = false;
    let mut i = start;
    while i < end {
        let c = code[i];
        if word(c) {
            let s = i;
            while i < end && word(code[i]) {
                i += 1;
            }
            let name: String = code[s..i].iter().collect();
            if name == "as" && last.is_some() {
                alias = true;
                continue;
            }
            if alias {
                out.push((s, i, current.clone(), true));
                alias = false;
                last = None;
                continue;
            }
            current.push(name);
            out.push((s, i, current.clone(), true));
            last = Some(out.len() - 1);
            continue;
        }
        match c {
            ':' => {
                if let Some(j) = last {
                    out[j].3 = false;
                }
                last = None;
            }
            '{' => {
                groups.push(current.clone());
                last = None;
            }
            ',' => {
                current = groups.last().cloned().unwrap_or_default();
                last = None;
            }
            '}' => {
                groups.pop();
                current = groups.last().cloned().unwrap_or_default();
                last = None;
            }
            '*' => last = None,
            _ => {}
        }
        i += 1;
    }
    out
}

/// The inline modules (`mod name { .. }`) around char offset `offset` of
/// `code` (comments and literals blanked), outermost first.
fn inline_module_at(code: &[char], offset: usize) -> Vec<String> {
    let word = |c: char| c == '_' || c.is_alphanumeric();
    let mut stack: Vec<Option<String>> = Vec::new();
    for i in 0..offset.min(code.len()) {
        match code[i] {
            '{' => {
                // `mod <name>` just before the brace.
                let mut j = i;
                while j > 0 && code[j - 1].is_whitespace() {
                    j -= 1;
                }
                let name_end = j;
                while j > 0 && word(code[j - 1]) {
                    j -= 1;
                }
                let name: String = code[j..name_end].iter().collect();
                while j > 0 && code[j - 1].is_whitespace() {
                    j -= 1;
                }
                let kw_end = j;
                while j > 0 && word(code[j - 1]) {
                    j -= 1;
                }
                let kw: String = code[j..kw_end].iter().collect();
                stack.push(match kw == "mod" && !name.is_empty() {
                    true => Some(name),
                    false => None,
                });
            }
            '}' => {
                stack.pop();
            }
            _ => {}
        }
    }
    stack.into_iter().flatten().collect()
}

/// Whether file `rel` is module `m`: `m.rs`, `m/mod.rs`, or a file in a
/// folder `m` (a submodule of it, for a function re-exported by `m`).
fn is_module(rel: &str, m: &str) -> bool {
    let mut parts = rel.rsplit('/');
    let file = parts.next().unwrap_or("");
    let parent = parts.next().unwrap_or("");
    let stem = file.strip_suffix(".rs").unwrap_or(file);
    stem == m || (stem == "mod" && parent == m) || parent == m
}

/// The module path of file `rel` of the member at `dir` within its crate
/// root: `src/a/b.rs` and `src/a/b/mod.rs` are `a::b`; `src/lib.rs`,
/// `src/main.rs`, `src/bin/x.rs`, `src/bin/x/main.rs` and a test, example
/// or bench root (`tests/t.rs`, `tests/t/main.rs`) are the root; a file
/// beside one of those is a module of it (`tests/common/mod.rs` is
/// `common`). `#[path]` attributes are not followed.
fn file_module(rel: &str, dir: &str) -> Vec<String> {
    let inner = if dir.is_empty() { rel } else { rel.strip_prefix(&format!("{dir}/")).unwrap_or(rel) };
    let mut parts: Vec<&str> = inner.split('/').collect();
    // Drop the folder of the crate root: `src`, `src/bin`, `tests`, ...
    let first = parts.first().copied().unwrap_or("");
    if first == "src" && parts.get(1) == Some(&"bin") && parts.len() > 2 {
        parts.drain(..2);
        if parts.len() > 1 {
            // `src/bin/x/main.rs`: `x` is the root's folder.
            parts.remove(0);
        } else {
            return Vec::new();
        }
    } else if matches!(first, "src" | "tests" | "examples" | "benches") {
        parts.remove(0);
        if first != "src" {
            match parts.as_slice() {
                // `tests/t.rs`, `tests/t/main.rs`: a target's root.
                [_] | [_, "main.rs"] => return Vec::new(),
                // `tests/common/mod.rs`: module `common`, shared by `mod`.
                [m, "mod.rs"] => return vec![m.to_string()],
                // `tests/t/helpers.rs`: a module of `tests/t/main.rs`.
                _ => {
                    parts.remove(0);
                }
            }
        }
    }
    let mut out: Vec<String> = parts.iter().map(|p| p.strip_suffix(".rs").unwrap_or(p).to_string()).collect();
    if matches!(out.last().map(String::as_str), Some("mod")) || (out.len() == 1 && matches!(out[0].as_str(), "lib" | "main")) {
        out.pop();
    }
    out
}

/// The predicates of the `#[cfg(..)]` attributes directly above line
/// `line` (0-based), doc comments and other attributes skipped.
fn cfgs_above(lines: &[String], line: u32) -> Vec<String> {
    let mut out = Vec::new();
    let mut l = line as usize;
    while l > 0 {
        l -= 1;
        let t = lines.get(l).map(|s| s.trim()).unwrap_or("");
        if t.starts_with("//") || t.is_empty() {
            continue;
        }
        if !t.starts_with("#[") {
            break;
        }
        if let Some(rest) = t.strip_prefix("#[cfg(") {
            if let Some(inner) = rest.strip_suffix(")]") {
                out.push(inner.to_string());
            }
        }
    }
    out
}

/// A `cfg` predicate evaluated against `host` (`rustc --print cfg` lines,
/// `key` or `key="value"`): `Some(true/false)` when decided, `None` when
/// it depends on something the host list does not say (a `feature`).
/// Keys the host list does not have are false (`windows` on Linux), except
/// `feature`, `test`, `debug_assertions` and `doc`, which depend on the
/// build, not the host.
pub(crate) fn eval_cfg(pred: &str, host: &std::collections::HashSet<String>) -> Option<bool> {
    let p = pred.trim();
    for (op, all) in [("all(", true), ("any(", false)] {
        if let Some(inner) = p.strip_prefix(op).and_then(|r| r.strip_suffix(')')) {
            let mut unknown = false;
            for part in split_top_commas(inner) {
                match eval_cfg(&part, host) {
                    Some(v) if v != all => return Some(v),
                    Some(_) => {}
                    None => unknown = true,
                }
            }
            return if unknown { None } else { Some(all) };
        }
    }
    if let Some(inner) = p.strip_prefix("not(").and_then(|r| r.strip_suffix(')')) {
        return eval_cfg(inner, host).map(|v| !v);
    }
    let (key, value) = match p.split_once('=') {
        Some((k, v)) => (k.trim(), Some(v.trim().trim_matches('"'))),
        None => (p, None),
    };
    if matches!(key, "feature" | "test" | "debug_assertions" | "doc" | "doctest" | "miri" | "docsrs") || key.is_empty() {
        return None;
    }
    let spelled = match value {
        Some(v) => format!("{key}=\"{v}\""),
        None => key.to_string(),
    };
    Some(host.contains(&spelled))
}

/// [`eval_cfg`] where `cfgs` also lists the crate's features
/// (`feature="std"`): a `feature` predicate is then decided by it.
pub(crate) fn eval_cfg_with_features(pred: &str, cfgs: &std::collections::HashSet<String>) -> Option<bool> {
    let p = pred.trim();
    for (op, all) in [("all(", true), ("any(", false)] {
        if let Some(inner) = p.strip_prefix(op).and_then(|r| r.strip_suffix(')')) {
            let mut unknown = false;
            for part in split_top_commas(inner) {
                match eval_cfg_with_features(&part, cfgs) {
                    Some(v) if v != all => return Some(v),
                    Some(_) => {}
                    None => unknown = true,
                }
            }
            return if unknown { None } else { Some(all) };
        }
    }
    if let Some(inner) = p.strip_prefix("not(").and_then(|r| r.strip_suffix(')')) {
        return eval_cfg_with_features(inner, cfgs).map(|v| !v);
    }
    if let Some((k, v)) = p.split_once('=') {
        if k.trim() == "feature" {
            return Some(cfgs.contains(&format!("feature=\"{}\"", v.trim().trim_matches('"'))));
        }
    }
    eval_cfg(p, cfgs)
}

/// `s` split at its top-level commas.
fn split_top_commas(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut cur = String::new();
    for c in s.chars() {
        match c {
            '(' => {
                depth += 1;
                cur.push(c);
            }
            ')' => {
                depth -= 1;
                cur.push(c);
            }
            ',' if depth == 0 => out.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur);
    }
    out
}

/// The `cfg` predicates of the inline `mod name { .. }` and `impl .. { .. }`
/// blocks around line `line` (0-based) of `ix`: a declaration inside
/// `#[cfg(target_arch = "wasm32")] mod wasm { .. }` is configured by it.
fn enclosing_block_cfgs(ix: &FileIndex, line: u32) -> Vec<String> {
    let mut out = Vec::new();
    for (ln, code) in ix.code.iter().enumerate() {
        if ln as u32 >= line {
            break;
        }
        let t = code.trim_start();
        let t = t.strip_prefix("pub(crate) ").or_else(|| t.strip_prefix("pub(super) ")).or_else(|| t.strip_prefix("pub ")).unwrap_or(t);
        let t = t.strip_prefix("unsafe ").unwrap_or(t);
        let opens = (t.starts_with("mod ") && !t.trim_end().ends_with(';')) || t.starts_with("impl ") || t.starts_with("impl<");
        if !opens {
            continue;
        }
        let open = if code.contains('{') { ln } else if ix.code.get(ln + 1).is_some_and(|n| n.trim_start().starts_with('{')) { ln + 1 } else { continue };
        if let Some(end) = block_end(&ix.code, open) {
            if line <= end {
                out.extend(cfgs_above(&ix.lines, ln as u32));
            }
        }
    }
    out
}

/// The `cfg` predicates on out-of-line module declarations
/// (`#[cfg(feature = "gpu")] mod gpu;`) of one member, keyed by (the
/// declaring file's target, parent module path, name): every file of that
/// module is configured by them. ~~keyed by (parent module path, name)~~
/// CORRECTED 2026-12-07: per target, since two examples' root `mod
/// physics;` are different modules (one's `cfg` had been put on the
/// other's).
fn out_of_line_module_cfgs(texts: &[(String, String)], dir: &str, roots: &[String], mounted: &HashMap<String, Vec<String>>) -> HashMap<(Option<String>, Vec<String>, String), Vec<String>> {
    let mut out: HashMap<(Option<String>, Vec<String>, String), Vec<String>> = HashMap::new();
    for (rel, text) in texts {
        if !text.contains("#[cfg") {
            continue;
        }
        let base = mounted.get(rel).cloned().unwrap_or_else(|| module_of_file(rel, dir, roots));
        let ix = FileIndex::parse(text);
        for (ln, code) in ix.code.iter().enumerate() {
            let t = code.trim();
            let t = t.strip_prefix("pub(crate) ").or_else(|| t.strip_prefix("pub(super) ")).or_else(|| t.strip_prefix("pub ")).unwrap_or(t);
            let Some(rest) = t.strip_prefix("mod ") else { continue };
            if !rest.ends_with(';') {
                continue;
            }
            let name = rest.trim_end_matches(';').trim().to_string();
            let cfgs = cfgs_above(&ix.lines, ln as u32);
            if cfgs.is_empty() || name.is_empty() {
                continue;
            }
            let probe = FnDecl { line: ln as u32, body: None, ..empty_decl() };
            let mut fake = ix.clone();
            fake.fns = vec![probe];
            let parent = module_paths(&base, &fake).pop().unwrap_or_default();
            // Per target: two examples' root `mod physics;` are two modules.
            out.entry((target_of(rel, dir), parent, name)).or_default().extend(cfgs);
        }
    }
    out
}

/// The type aliases of a file (`pub type A<T> = path::B<T, f64>;`): (alias,
/// bare name of the aliased type).
fn type_aliases(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        let t = t.strip_prefix("pub(crate) ").or_else(|| t.strip_prefix("pub(super) ")).or_else(|| t.strip_prefix("pub ")).unwrap_or(t);
        let Some(rest) = t.strip_prefix("type ") else { continue };
        let Some((lhs, rhs)) = rest.split_once('=') else { continue };
        let name: String = lhs.trim().chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        let target = bare_type(rhs.trim().trim_end_matches(';').trim()).to_string();
        if !name.is_empty() && !target.is_empty() && target != name {
            out.push((name, target));
        }
    }
    out
}

/// The types a file re-exports under another name, as (new name,
/// original name): `pub use a::TampinesSteamTableCV as HemSteamCv;`, in the
/// file's own module or an inline one. Only capitalised names (types).
fn pub_type_renames(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if !text.contains(" as ") {
        return out;
    }
    match syn::parse_file(text) {
        Ok(file) => pub_renames_in(&file.items, &mut out),
        Err(_) => {}
    }
    out
}

fn pub_renames_in(items: &[syn::Item], out: &mut Vec<(String, String)>) {
    for item in items {
        match item {
            syn::Item::Use(u) if !matches!(u.vis, syn::Visibility::Inherited) => renames_in_tree(&u.tree, out),
            syn::Item::Mod(m) => {
                if let Some((_, content)) = &m.content {
                    pub_renames_in(content, out);
                }
            }
            _ => {}
        }
    }
}

fn renames_in_tree(tree: &syn::UseTree, out: &mut Vec<(String, String)>) {
    match tree {
        syn::UseTree::Path(p) => renames_in_tree(&p.tree, out),
        syn::UseTree::Group(g) => {
            for t in &g.items {
                renames_in_tree(t, out);
            }
        }
        syn::UseTree::Rename(r) => {
            let (original, new_name) = (r.ident.to_string(), r.rename.to_string());
            let capital = |n: &str| n.chars().next().is_some_and(char::is_uppercase);
            if capital(&original) && capital(&new_name) && original != new_name {
                out.push((new_name, original));
            }
        }
        syn::UseTree::Name(_) | syn::UseTree::Glob(_) => {}
    }
}

/// [`type_aliases`] with each target written in full (`VolField<f64>`).
fn type_alias_targets(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        let t = t.strip_prefix("pub(crate) ").or_else(|| t.strip_prefix("pub(super) ")).or_else(|| t.strip_prefix("pub ")).unwrap_or(t);
        let Some(rest) = t.strip_prefix("type ") else { continue };
        let Some((lhs, rhs)) = rest.split_once('=') else { continue };
        let name: String = lhs.trim().chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        let full = rhs.trim().trim_end_matches(';').trim().to_string();
        if !name.is_empty() && !full.is_empty() {
            out.push((name, full));
        }
    }
    out
}

/// The glob re-exports of a file (`pub use a::b::*;`), as paths.
fn glob_reexports(text: &str) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        let Some(rest) = t.strip_prefix("pub use ").or_else(|| t.strip_prefix("pub(crate) use ")) else { continue };
        let Some(path) = rest.trim_end_matches(';').trim().strip_suffix("::*") else { continue };
        out.push(path.split("::").map(str::to_string).collect());
    }
    out
}

/// Whether the attributes just above line `line` (0-based) of `lines`
/// include a positive wasm-only `cfg` (`cfg(target_arch = "wasm32")`,
/// `cfg(target_family = "wasm")`, not under a `not(..)`).
fn wasm_only(lines: &[String], line: u32) -> bool {
    let mut l = line as usize;
    while l > 0 {
        l -= 1;
        let t = lines.get(l).map(|s| s.trim()).unwrap_or("");
        if t.starts_with("///") || t.starts_with("//") || t.is_empty() {
            continue;
        }
        if !t.starts_with("#[") {
            return false;
        }
        let wasm = t.contains("target_arch = \"wasm32\"") || t.contains("target_family = \"wasm\"");
        if t.starts_with("#[cfg(") && wasm && !t.contains("not(") {
            return true;
        }
    }
    false
}

/// The module path of `rel` from the member's target roots (`roots`,
/// [`SynMember::roots`]): `[]` for a root itself; else the path below the
/// folder of the root whose folder is the deepest one containing `rel`
/// (`tests/common/mod.rs` under `tests/t.rs` is `common`); [`file_module`]
/// when no root's folder contains it.
fn module_of_file(rel: &str, dir: &str, roots: &[String]) -> Vec<String> {
    if roots.iter().any(|r| r == rel) {
        return Vec::new();
    }
    let best = roots
        .iter()
        .filter_map(|r| r.rsplit_once('/').map(|(folder, _)| folder))
        .filter(|folder| rel.starts_with(&format!("{folder}/")))
        .max_by_key(|folder| folder.len());
    let Some(folder) = best else { return file_module(rel, dir) };
    let inner = &rel[folder.len() + 1..];
    let mut out: Vec<String> = inner.split('/').map(|p| p.strip_suffix(".rs").unwrap_or(p).to_string()).collect();
    if matches!(out.last().map(String::as_str), Some("mod")) {
        out.pop();
    }
    out
}

/// The module paths `#[path = "file"] mod name;` declarations set, by
/// workspace-relative file, for the files of the member at `dir` (`texts`:
/// (file, text)). The mounted file's path is the declaring file's (its own
/// mount, else [`file_module`]) plus the inline modules around the
/// declaration plus `name`; the path is relative to the declaring file's
/// folder. Applied until nothing changes, so a mounted file's own mounts
/// follow.
fn path_modules(texts: &[(String, String)], dir: &str, roots: &[String]) -> HashMap<String, Vec<String>> {
    let mounts = path_mounts(texts);
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    for _ in 0..8 {
        let mut changed = false;
        for (from, to, tail) in &mounts {
            let mut m = out.get(from).cloned().unwrap_or_else(|| module_of_file(from, dir, roots));
            m.extend(tail.iter().cloned());
            if out.get(to) != Some(&m) {
                out.insert(to.clone(), m);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    out
}

/// Every module path `#[path]` mounts give a file, where one file is
/// mounted from several places (`examples/common/seker_layer_model.rs`, until it moved into the library on 2026-12-18:
/// `seker_layer_model` in its own example, `layer` inside
/// `seker_bed_model.rs`, itself mounted by an example and a test).
/// [`path_modules`] keeps one of them. A mounting file that is itself
/// mounted gives one path per mount of its own; at most 8 per file.
fn path_modules_all(texts: &[(String, String)], dir: &str, roots: &[String]) -> HashMap<String, Vec<Vec<String>>> {
    let mounts = path_mounts(texts);
    let mut out: HashMap<String, Vec<Vec<String>>> = HashMap::new();
    for _ in 0..8 {
        let mut next: HashMap<String, Vec<Vec<String>>> = HashMap::new();
        for (from, to, tail) in &mounts {
            let bases = out.get(from).cloned().unwrap_or_else(|| vec![module_of_file(from, dir, roots)]);
            for mut m in bases {
                m.extend(tail.iter().cloned());
                let e = next.entry(to.clone()).or_default();
                if !e.contains(&m) && e.len() < 8 {
                    e.push(m);
                }
            }
        }
        if next == out {
            break;
        }
        out = next;
    }
    out
}

/// (declaring file, mounted file, inline modules + name) for every
/// `#[path = ".."] mod name;` of `texts`.
fn path_mounts(texts: &[(String, String)]) -> Vec<(String, String, Vec<String>)> {
    // (declaring file, mounted file, inline modules + name).
    let mut mounts: Vec<(String, String, Vec<String>)> = Vec::new();
    for (rel, text) in texts {
        if !text.contains("#[path") {
            continue;
        }
        let ix = FileIndex::parse(text);
        let folder = rel.rsplit_once('/').map_or("", |(f, _)| f);
        let lines: Vec<&str> = text.lines().collect();
        for (ln, line) in lines.iter().enumerate() {
            let t = line.trim();
            let Some(rest) = t.strip_prefix("#[path") else { continue };
            let Some(q1) = rest.find('"') else { continue };
            let Some(q2) = rest[q1 + 1..].find('"') else { continue };
            let target = &rest[q1 + 1..q1 + 1 + q2];
            // The `mod name;` this attribute is on: the next line that is
            // not another attribute or a comment.
            let decl = lines[ln + 1..].iter().map(|l| l.trim()).find(|l| !l.starts_with("#[") && !l.starts_with("//"));
            let Some(decl) = decl else { continue };
            let decl = decl.strip_prefix("pub(crate) ").or_else(|| decl.strip_prefix("pub(super) ")).or_else(|| decl.strip_prefix("pub ")).unwrap_or(decl);
            let Some(name) = decl.strip_prefix("mod ").map(|r| r.trim_end_matches(';').trim().to_string()) else { continue };
            if name.is_empty() || name.contains(' ') || name.contains('{') {
                continue;
            }
            // Inline modules around the declaration.
            let probe = FnDecl { line: ln as u32, ..ix.fns.first().cloned().unwrap_or_else(|| empty_decl()) };
            let mut fake = ix.clone();
            fake.fns = vec![probe];
            let inline = module_paths(&[], &fake).pop().unwrap_or_default();
            let mut joined: Vec<&str> = if folder.is_empty() { Vec::new() } else { folder.split('/').collect() };
            for part in target.split('/') {
                match part {
                    "." | "" => {}
                    ".." => {
                        joined.pop();
                    }
                    p => joined.push(p),
                }
            }
            let mut tail = inline;
            tail.push(name);
            mounts.push((rel.clone(), joined.join("/"), tail));
        }
    }
    mounts
}

/// The modules of one member not declared `pub mod` (plain `mod`,
/// `pub(crate) mod`, ..), as (parent module path, name), and the names of
/// functions (a nested function's items are never exported): every `mod`
/// line of every file, with the inline modules around it.
fn private_modules(texts: &[(String, String)], dir: &str, roots: &[String], mounted: &HashMap<String, Vec<String>>) -> std::collections::HashSet<(Vec<String>, String)> {
    let mut out = std::collections::HashSet::new();
    // `pub mod` declarations: a function of the same name beside one (`fn
    // items` beside `pub mod items;`) does not hide it.
    let mut public_mods = std::collections::HashSet::new();
    for (rel, text) in texts {
        let base = mounted.get(rel).cloned().unwrap_or_else(|| module_of_file(rel, dir, roots));
        let ix = FileIndex::parse(text);
        // Functions: nothing nested in one is visible outside it.
        for (f, m) in ix.fns.iter().zip(module_paths(&base, &ix)) {
            if f.body.is_some() {
                out.insert((m, f.name.clone()));
            }
        }
        for (ln, line) in ix.code.iter().enumerate() {
            let t = line.trim_start();
            let (public, rest) = match t.strip_prefix("pub mod ") {
                Some(r) => (true, r),
                None => match t.strip_prefix("mod ").or_else(|| t.strip_prefix("pub(crate) mod ")).or_else(|| t.strip_prefix("pub(super) mod ")).or_else(|| t.strip_prefix("pub(self) mod ")) {
                    Some(r) => (false, r),
                    None => continue,
                },
            };
            let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
            if name.is_empty() {
                continue;
            }
            let probe = FnDecl { line: ln as u32, body: None, ..empty_decl() };
            let mut fake = ix.clone();
            fake.fns = vec![probe];
            let parent = module_paths(&base, &fake).pop().unwrap_or_default();
            match public {
                true => {
                    public_mods.insert((parent, name));
                }
                false => {
                    out.insert((parent, name));
                }
            }
        }
    }
    for m in public_mods {
        out.remove(&m);
    }
    out
}

/// What one member re-exports with `pub use`: the names a named
/// re-export brings (`pub use x::f;`, `pub use x::{f, g as h};`, the
/// original names), and the module paths a glob re-export opens
/// (`pub use gui::*;` in the crate root is `gui`), resolved against the
/// declaring file's module (`crate::`, `self::`, `super::`).
fn reexports(texts: &[(String, String)], dir: &str, roots: &[String], mounted: &HashMap<String, Vec<String>>) -> (std::collections::HashSet<String>, Vec<Vec<String>>) {
    let mut names = std::collections::HashSet::new();
    let mut globs = Vec::new();
    for (rel, text) in texts {
        if !text.contains("pub use") {
            continue;
        }
        let base = mounted.get(rel).cloned().unwrap_or_else(|| module_of_file(rel, dir, roots));
        // Whole `pub use ..;` statements, over several lines if need be;
        // `pub(crate) use` exports nothing.
        let mut uses = String::new();
        let mut open = false;
        for l in text.lines().map(str::trim) {
            if !open {
                match l.strip_prefix("pub use ") {
                    Some(rest) => {
                        uses.push_str("use ");
                        uses.push_str(rest);
                        open = !rest.contains(';');
                    }
                    None => continue,
                }
            } else {
                uses.push(' ');
                uses.push_str(l);
                open = !l.contains(';');
            }
            if !open {
                uses.push('\n');
            }
        }
        for path in imports_of(&uses).into_values() {
            if let Some(last) = path.last() {
                names.insert(last.clone());
            }
        }
        for g in glob_reexports(text) {
            let mut resolved: Vec<String> = match g.first().map(String::as_str) {
                Some("crate") => Vec::new(),
                Some("self") => base.clone(),
                Some("super") => {
                    let mut b = base.clone();
                    b.pop();
                    b
                }
                _ => base.clone(),
            };
            let skip = usize::from(matches!(g.first().map(String::as_str), Some("crate" | "self" | "super")));
            resolved.extend(g.into_iter().skip(skip));
            globs.push(resolved);
        }
    }
    (names, globs)
}

/// (mounted file, mounting file) for each `#[path = ".."] mod x;` of
/// `texts` (paths relative to the mounting file's folder).
fn mount_origins(texts: &[(String, String)]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (rel, text) in texts {
        if !text.contains("#[path") {
            continue;
        }
        let folder = rel.rsplit_once('/').map_or("", |(f, _)| f);
        for line in text.lines() {
            let Some(rest) = line.trim().strip_prefix("#[path") else { continue };
            let Some(q1) = rest.find('"') else { continue };
            let Some(q2) = rest[q1 + 1..].find('"') else { continue };
            let mut joined: Vec<&str> = if folder.is_empty() { Vec::new() } else { folder.split('/').collect() };
            for part in rest[q1 + 1..q1 + 1 + q2].split('/') {
                match part {
                    "." | "" => {}
                    ".." => {
                        joined.pop();
                    }
                    p => joined.push(p),
                }
            }
            out.push((joined.join("/"), rel.clone()));
        }
    }
    out
}

/// A placeholder declaration (only its line is read).
fn empty_decl() -> FnDecl {
    FnDecl {
        name: String::new(),
        line: 0,
        character: 0,
        container: Container::Free,
        body: None,
        body_col: 0,
        signature: String::new(),
        doc: String::new(),
    }
}

/// The module path of each of `ix`'s functions, given the file's own
/// (`base`): the inline `mod name { .. }` blocks around it and, for a
/// function nested in another, that function's name (rustc prints a
/// nested `fn inner` of `fn outer` as `outer::inner`), outermost first.
fn module_paths(base: &[String], ix: &FileIndex) -> Vec<Vec<String>> {
    // (start line, end line, name) of every inline module and function body.
    let mut scopes: Vec<(u32, u32, String)> = Vec::new();
    for (ln, line) in ix.code.iter().enumerate() {
        let mut rest = line.as_str();
        let mut offset = 0usize;
        while let Some(i) = rest.find("mod ") {
            let at = offset + i;
            let before_ok = at == 0 || !line[..at].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_');
            let after = &line[at + 4..];
            let name: String = after.trim_start().chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
            if before_ok && !name.is_empty() {
                let tail = after.trim_start()[name.len()..].trim_start();
                let opens_here = tail.starts_with('{');
                let opens_next = tail.is_empty() && ix.code.get(ln + 1).is_some_and(|n| n.trim_start().starts_with('{'));
                if opens_here || opens_next {
                    let open_line = if opens_here { ln } else { ln + 1 };
                    if let Some(end) = block_end(&ix.code, open_line) {
                        scopes.push((ln as u32, end, name));
                    }
                }
            }
            offset = at + 4;
            rest = &line[offset..];
        }
    }
    for f in &ix.fns {
        if let (Container::Free, Some((a, b))) = (&f.container, f.body) {
            scopes.push((a, b, f.name.clone()));
        }
    }
    scopes.sort_by_key(|s| (s.0, std::cmp::Reverse(s.1)));
    ix.fns
        .iter()
        .map(|f| {
            let mut m = base.to_vec();
            for (a, b, name) in &scopes {
                // A scope around the declaration, not the function's own body.
                let own = f.body.is_some_and(|(x, y)| x == *a && y == *b);
                if *a <= f.line && f.line <= *b && !own && !(*a == f.line && name == &f.name) {
                    m.push(name.clone());
                }
            }
            m
        })
        .collect()
}

/// The header of the innermost `impl` block around each of `ix`'s
/// functions (`None` outside one), whitespace-collapsed, from `impl` to the
/// `{` (a `where` clause dropped).
fn impl_headers(ix: &FileIndex) -> Vec<Option<String>> {
    let mut blocks: Vec<(u32, u32, String)> = Vec::new();
    for (ln, line) in ix.code.iter().enumerate() {
        let t = line.trim_start();
        let t = t.strip_prefix("unsafe ").unwrap_or(t);
        if !(t.starts_with("impl ") || t.starts_with("impl<")) {
            continue;
        }
        // The header runs to the first `{`, possibly lines later.
        let mut header = String::new();
        let mut open = None;
        for (k, l) in ix.code.iter().enumerate().skip(ln).take(12) {
            match l.find('{') {
                Some(i) => {
                    header.push_str(&l[..i]);
                    open = Some(k);
                    break;
                }
                None => {
                    header.push_str(l);
                    header.push(' ');
                }
            }
        }
        let Some(open) = open else { continue };
        let Some(end) = block_end(&ix.code, open) else { continue };
        let header = header.split(" where ").next().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
        blocks.push((ln as u32, end, header));
    }
    ix.fns
        .iter()
        .map(|f| {
            blocks
                .iter()
                .filter(|(a, b, _)| *a <= f.line && f.line <= *b)
                .max_by_key(|(a, _, _)| *a)
                .map(|(_, _, h)| h.clone())
        })
        .collect()
}

/// The type arguments of `text`'s first top-level `<..>` (`Mul<f64>` ->
/// `["f64"]`), each reduced to its bare type head, lifetimes dropped. A
/// comma inside brackets is not a separator (`fn(&[f64], &mut [f64])
/// {quadratic}` is one argument).
fn type_args(text: &str) -> Vec<String> {
    let Some(open) = text.find('<') else { return Vec::new() };
    let mut depth = 0i32;
    let mut nest = 0i32;
    let mut prev = ' ';
    let mut args = Vec::new();
    let mut cur = String::new();
    for c in text[open..].chars() {
        let arrow = prev == '-';
        prev = c;
        match c {
            '(' | '[' | '{' => {
                nest += 1;
                cur.push(c);
            }
            ')' | ']' | '}' => {
                nest -= 1;
                cur.push(c);
            }
            ',' if nest > 0 => cur.push(c),
            '<' => {
                depth += 1;
                if depth > 1 {
                    cur.push(c);
                }
            }
            '>' if arrow => cur.push(c),
            '>' => {
                depth -= 1;
                if depth == 0 {
                    args.push(std::mem::take(&mut cur));
                    break;
                }
                cur.push(c);
            }
            ',' if depth == 1 => args.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    args.iter()
        .map(|a| a.trim().to_string())
        .filter(|a| !a.is_empty() && !a.starts_with('\''))
        .map(|a| {
            let r = if a.starts_with('&') { "&" } else { "" };
            let inner = a.trim_start_matches('&').trim_start_matches("mut ").trim();
            let inner = inner.split_whitespace().filter(|w| !w.starts_with('\'')).collect::<Vec<_>>().join(" ");
            format!("{r}{}", bare_type(&strip_generics(&inner)))
        })
        .collect()
}

/// Whether a compiler-printed `<self_full as trait_full>` fits an impl whose
/// header is `header` (`impl<T> Mul<f64> for &Vec3<T>`): the same
/// reference-ness of the self type, and, where both name trait type
/// arguments, the same ones (an impl's own generic parameter fits any).
fn impl_fits(self_full: Option<&str>, trait_full: Option<&str>, header: &str) -> bool {
    impl_fits_with(self_full, trait_full, header, |_, _| false)
}

/// [`impl_fits`] where `alias(printed, written)` says a type the impl
/// writes (`SurfaceScalarField`) stands for the printed one
/// (`SurfaceField`). One level of the arguments' own type arguments is
/// compared too: `<Field<f64> as Mul>` (rustc leaves out an argument equal
/// to its default, `Rhs = Self`) is not `impl Mul<Field<Vector3>> for
/// Field<f64>`.
fn impl_fits_with<F: Fn(&str, &str) -> bool>(self_full: Option<&str>, trait_full: Option<&str>, header: &str, alias: F) -> bool {
    let after = header.strip_prefix("impl").unwrap_or(header).trim_start();
    let params: Vec<String> = generic_params(after);
    let rest = if after.starts_with('<') { skip_angle(after) } else { after };
    let (tr, ty) = match split_top_level_for(rest) {
        Some((tr, ty)) => (Some(tr.trim()), ty.trim()),
        None => (None, rest.trim()),
    };
    if let Some(s) = self_full {
        if s.trim().starts_with('&') != ty.starts_with('&') {
            return false;
        }
    }
    if let (Some(mine), Some(theirs)) = (trait_full, tr) {
        // An operator trait's type argument defaults to the self type
        // (`Mul` is `Mul<Self>`): an absent one is the self type's.
        let defaulted = |trait_text: &str, self_text: Option<&str>| -> Vec<String> {
            let args = raw_type_args(trait_text);
            let head = bare_type(&strip_generics(trait_text)).to_string();
            match (args.is_empty(), self_text) {
                (true, Some(st)) if DEFAULT_SELF_TRAITS.contains(&head.as_str()) => vec![st.trim().to_string()],
                _ => args,
            }
        };
        let a = defaulted(mine, self_full);
        let b = defaulted(theirs, Some(ty));
        if !a.is_empty() && !b.is_empty() && a.len() == b.len() {
            for (xf, yf) in a.iter().zip(b.iter()) {
                let head = |t: &str| -> String {
                    let r = if t.trim().starts_with('&') { "&" } else { "" };
                    let inner = t.trim().trim_start_matches('&').split_whitespace().filter(|w| !w.starts_with('\'') && *w != "mut").collect::<Vec<_>>().join(" ");
                    format!("{r}{}", bare_type(&strip_generics(&inner)))
                };
                let (x, y) = (head(xf), head(yf));
                let generic = params.iter().any(|p| p == y.trim_start_matches('&'));
                if generic {
                    continue;
                }
                if x != y && !alias(x.trim_start_matches('&'), y.trim_start_matches('&')) {
                    return false;
                }
                // One level down: `Field<f64>` is not `Field<Vector3>`.
                let (ix, iy) = (type_args(xf.trim_start_matches('&')), type_args(yf.trim_start_matches('&')));
                if x == y && !ix.is_empty() && ix.len() == iy.len() && ix.iter().zip(iy.iter()).any(|(i, j)| i != j && !params.iter().any(|p| p == j.trim_start_matches('&'))) {
                    return false;
                }
            }
        }
    }
    true
}

/// The type arguments of `text`'s first top-level `<..>`, as written
/// (trimmed; lifetimes dropped): `Mul<Field<Vector3>>` gives
/// `["Field<Vector3>"]`.
fn raw_type_args(text: &str) -> Vec<String> {
    let Some(open) = text.find('<') else { return Vec::new() };
    let mut depth = 0i32;
    let mut nest = 0i32;
    let mut prev = ' ';
    let mut args = Vec::new();
    let mut cur = String::new();
    for c in text[open..].chars() {
        let arrow = prev == '-';
        prev = c;
        match c {
            '(' | '[' | '{' => {
                nest += 1;
                cur.push(c);
            }
            ')' | ']' | '}' => {
                nest -= 1;
                cur.push(c);
            }
            ',' if nest > 0 => cur.push(c),
            '<' => {
                depth += 1;
                if depth > 1 {
                    cur.push(c);
                }
            }
            '>' if arrow => cur.push(c),
            '>' => {
                depth -= 1;
                if depth == 0 {
                    args.push(std::mem::take(&mut cur));
                    break;
                }
                cur.push(c);
            }
            ',' if depth == 1 => args.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    args.into_iter().map(|a| a.trim().to_string()).filter(|a| !a.is_empty() && !a.starts_with('\'')).collect()
}

/// Traits whose type argument defaults to `Self` (`Add<Rhs = Self>`).
const DEFAULT_SELF_TRAITS: [&str; 15] = [
    "Add", "Sub", "Mul", "Div", "Rem", "BitAnd", "BitOr", "BitXor", "AddAssign", "SubAssign", "MulAssign", "DivAssign", "RemAssign", "PartialEq", "PartialOrd",
];

/// The names of an impl's generic parameters (`<'a, T: Num + Copy, const
/// N: usize>` -> `T`, `N`), lifetimes left out.
fn generic_params(after_impl: &str) -> Vec<String> {
    if !after_impl.starts_with('<') {
        return Vec::new();
    }
    let inner_end = after_impl.len() - skip_angle(after_impl).len();
    let inner = &after_impl[1..inner_end.saturating_sub(1)];
    split_top_commas(inner)
        .iter()
        .map(|p| p.trim().trim_start_matches("const ").trim().to_string())
        .filter(|p| !p.starts_with('\''))
        .map(|p| p.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect::<String>())
        .filter(|p| !p.is_empty())
        .collect()
}

/// `s` after its leading `<..>`.
fn skip_angle(s: &str) -> &str {
    let mut depth = 0i32;
    let mut prev = ' ';
    for (i, c) in s.char_indices() {
        let arrow = prev == '-';
        prev = c;
        match c {
            '<' => depth += 1,
            '>' if arrow => {}
            '>' => {
                depth -= 1;
                if depth == 0 {
                    return &s[i + 1..];
                }
            }
            _ => {}
        }
    }
    ""
}

/// The 0-based line of the `}` closing the first `{` on line `open` of the
/// blanked code.
fn block_end(code: &[String], open: usize) -> Option<u32> {
    let mut depth = 0i64;
    let mut started = false;
    for (ln, line) in code.iter().enumerate().skip(open) {
        for c in line.chars() {
            match c {
                '{' => {
                    depth += 1;
                    started = true;
                }
                '}' => {
                    depth -= 1;
                    if started && depth == 0 {
                        return Some(ln as u32);
                    }
                }
                _ => {}
            }
        }
    }
    None
}

/// The target a file of the member at `dir` belongs to, when it is not the
/// library: `tests/<name>`, `examples/<name>` or `benches/<name>` (a
/// test, example or bench target, whose functions only that target can
/// call), or the path itself for anything else outside `src/` (a build
/// script). `None` for `src/`.
fn target_of(rel: &str, dir: &str) -> Option<String> {
    let inner = if dir.is_empty() { rel } else { rel.strip_prefix(&format!("{dir}/")).unwrap_or(rel) };
    let mut parts = inner.split('/');
    let first = parts.next().unwrap_or("");
    match first {
        "src" => None,
        "tests" | "examples" | "benches" => {
            let name = parts.next().unwrap_or("");
            Some(format!("{first}/{}", name.strip_suffix(".rs").unwrap_or(name)))
        }
        _ => Some(inner.to_string()),
    }
}

/// Whether file `rel` is a crate root (`lib.rs`, `main.rs`).
fn is_crate_root(rel: &str) -> bool {
    rel.ends_with("/lib.rs") || rel.ends_with("/main.rs") || rel == "lib.rs" || rel == "main.rs"
}

const STD_ROOTS: [&str; 3] = ["std", "core", "alloc"];

/// The answer for a set of fitting declarations: the one in `krate`'s crate
/// when it is alone there, else the only one in the workspace; none (and
/// counted ambiguous) when several fit.
enum Pick {
    One(usize),
    Many,
    None,
}

impl SynResolver {
    /// Read every member crate's declarations (`src`, `tests`, `examples`,
    /// `benches`). The file texts are not kept.
    pub(crate) fn new(root: &Path, members: Vec<SynMember>) -> SynResolver {
        let mut by_name: HashMap<String, Vec<Def>> = HashMap::new();
        let mut target_roots = std::collections::HashSet::new();
        let mut aliases: HashMap<String, std::collections::HashSet<String>> = HashMap::new();
        let mut renames: HashMap<String, std::collections::HashSet<String>> = HashMap::new();
        let mut alias_full: HashMap<String, Vec<String>> = HashMap::new();
        let mut file_modules: HashMap<String, (usize, Vec<String>)> = HashMap::new();
        let mut mounted_from: HashMap<String, Vec<String>> = HashMap::new();
        for (k, m) in members.iter().enumerate() {
            let base = if m.dir.is_empty() { root.to_path_buf() } else { root.join(&m.dir) };
            let mut files = Vec::new();
            for sub in ["src", "tests", "examples", "benches"] {
                rust_files(&base.join(sub), &mut files);
            }
            // Targets at custom paths (`tutorials/cavity.rs`,
            // `verification_and_validation/x/main.rs`): their folders too.
            for r in &m.roots {
                let Some((folder, _)) = r.rsplit_once('/') else { continue };
                let inner = if m.dir.is_empty() { folder } else { folder.strip_prefix(&format!("{}/", m.dir)).unwrap_or(folder) };
                let first = inner.split('/').next().unwrap_or("");
                if !matches!(first, "src" | "tests" | "examples" | "benches") && !inner.is_empty() {
                    rust_files(&root.join(folder), &mut files);
                }
            }
            files.sort();
            files.dedup();
            files.sort();
            // Read every file first: a `#[path = ".."] mod name;` in one
            // sets the module path of another ([`path_modules`]).
            let mut texts: Vec<(String, String)> = Vec::new();
            for path in files {
                let text = match std::fs::read_to_string(&path) {
                    Ok(t) => t,
                    Err(_) => continue,
                };
                let rel = match path.strip_prefix(root) {
                    Ok(r) => r.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"),
                    Err(_) => continue,
                };
                texts.push((rel, text));
            }
            // A `#[path]` mount of a file outside the folders read above
            // (another crate's `examples/common/htr10_fuel_zone.rs`, this
            // crate's `verification_and_validation/../shared.rs`): that file
            // is compiled as a module of this crate too, so its functions are
            // declared here as well, under the mounting module path. Mounts
            // of mounts follow, up to a few levels.
            for _ in 0..4 {
                let mut extra: Vec<String> = mount_origins(&texts).into_iter().map(|(to, _)| to).filter(|to| !texts.iter().any(|(r, _)| r == to)).collect();
                extra.sort();
                extra.dedup();
                if extra.is_empty() {
                    break;
                }
                for to in extra {
                    match std::fs::read_to_string(root.join(&to)) {
                        Ok(text) => texts.push((to, text)),
                        // A mount whose file is missing (or a generated
                        // one): nothing to declare.
                        Err(_) => texts.push((to, String::new())),
                    }
                }
            }
            let mounted = path_modules(&texts, &m.dir, &m.roots);
            let mounted_all = path_modules_all(&texts, &m.dir, &m.roots);
            for (to, from) in mount_origins(&texts) {
                mounted_from.entry(to).or_default().push(from);
            }
            // Visibility is a property of the library: its files only (a test
            // file's root-level `fn block_mesh` is no library module).
            let lib_texts: Vec<(String, String)> = texts.iter().filter(|(r, _)| target_of(r, &m.dir).is_none() && !r.contains("/src/bin/")).cloned().collect();
            let private = private_modules(&lib_texts, &m.dir, &m.roots, &mounted);
            let (reexported_names, reexported_modules) = reexports(&lib_texts, &m.dir, &m.roots, &mounted);
            let module_cfgs = out_of_line_module_cfgs(&texts, &m.dir, &m.roots, &mounted);
            for (rel, text) in texts {
                if rel.ends_with("/main.rs") && ["/tests/", "/examples/", "/benches/"].iter().any(|k| rel.contains(k)) {
                    target_roots.insert(rel.clone());
                }
                let ix = FileIndex::parse(&text);
                let file_imports = imports_of(&text);
                let base = mounted.get(&rel).cloned().unwrap_or_else(|| module_of_file(&rel, &m.dir, &m.roots));
                // Another crate's file mounted here keeps its own crate's
                // entry (it is that crate's file to [`Self::krate_of`]).
                let foreign = !m.dir.is_empty() && !rel.starts_with(&format!("{}/", m.dir));
                match foreign {
                    true => {
                        file_modules.entry(rel.clone()).or_insert((k, base.clone()));
                    }
                    false => {
                        file_modules.insert(rel.clone(), (k, base.clone()));
                    }
                }
                for (name, target) in type_aliases(&text) {
                    aliases.entry(name).or_default().insert(target);
                }
                for (new_name, original) in pub_type_renames(&text) {
                    renames.entry(new_name).or_default().insert(original);
                }
                for (name, full) in type_alias_targets(&text) {
                    alias_full.entry(name).or_default().push(full);
                }
                let modules = module_paths(&base, &ix);
                let headers = impl_headers(&ix);
                for ((f, module), impl_header) in ix.fns.iter().zip(modules).zip(headers) {
                    // `pub`, and its module path all `pub mod` or the item
                    // re-exported (`mod gui; pub use gui::*;`).
                    let chain_public = !module.iter().enumerate().any(|(i, seg)| private.contains(&(module[..i].to_vec(), seg.clone())));
                    // A method is visible with its type: re-exported when
                    // the type is (`mod uniform; pub use uniform::Uniform;`).
                    let type_reexported = match &f.container {
                        Container::Impl { self_ty, .. } | Container::Trait { name: self_ty } => reexported_names.contains(bare_type(self_ty)),
                        Container::Free => false,
                    };
                    let reexported = reexported_names.contains(&f.name) || type_reexported || reexported_modules.iter().any(|g| module.starts_with(g));
                    // Only a library's items are seen by other crates: a
                    // binary's (`src/bin/..`), a test's or an example's never.
                    let in_library = target_of(&rel, &m.dir).is_none() && binary_of(&rel).is_none();
                    let exported = f.signature.starts_with("pub ") && (chain_public || reexported) && in_library;
                    let mut cfgs = cfgs_above(&ix.lines, f.line);
                    cfgs.extend(enclosing_block_cfgs(&ix, f.line));
                    for i in 0..module.len() {
                        if let Some(more) = module_cfgs.get(&(target_of(&rel, &m.dir), module[..i].to_vec(), module[i].clone())) {
                            cfgs.extend(more.iter().cloned());
                        }
                    }
                    by_name.entry(f.name.clone()).or_default().push(Def {
                        rel: rel.clone(),
                        line: f.line,
                        character: f.character,
                        container: f.container.clone(),
                        krate: k,
                        module,
                        impl_header,
                        has_body: f.body.is_some(),
                        impl_real: match &f.container {
                            Container::Impl { self_ty, trait_name } => {
                                let real = |n: &str| -> String {
                                    let b = bare_type(n).to_string();
                                    match file_imports.get(&b).and_then(|p| p.last()) {
                                        Some(r) => r.clone(),
                                        None => b,
                                    }
                                };
                                Some((real(self_ty), trait_name.as_deref().map(real)))
                            }
                            _ => None,
                        },
                        wasm_only: wasm_only(&ix.lines, f.line),
                        cfgs,
                        exported,
                    });
                }
                // A file `#[path]`-mounted from several places: its
                // declarations again under each other module path (one place,
                // [`one_place`]).
                let alts: Vec<Vec<String>> = match mounted_all.get(&rel) {
                    Some(all) => all.iter().filter(|b| **b != base).cloned().collect(),
                    None => Vec::new(),
                };
                for alt in alts {
                    for (f, module) in ix.fns.iter().zip(module_paths(&alt, &ix)) {
                        let first = by_name.get(&f.name).and_then(|v| v.iter().find(|d| d.rel == rel && d.line == f.line && d.krate == k)).cloned();
                        if let Some(first) = first {
                            by_name.entry(f.name.clone()).or_default().push(Def { module, ..first });
                        }
                    }
                }
            }
        }
        let mut top_modules: HashMap<usize, std::collections::HashSet<String>> = HashMap::new();
        for d in by_name.values().flatten() {
            for seg in &d.module {
                top_modules.entry(d.krate).or_default().insert(seg.clone());
            }
        }
        let mut files_by_last: HashMap<String, Vec<String>> = HashMap::new();
        for (rel, (_, module)) in &file_modules {
            files_by_last.entry(module.last().cloned().unwrap_or_default()).or_default().push(rel.clone());
        }
        SynResolver {
            files_by_last,
            mounted_from,
            file_uses: std::sync::RwLock::new(HashMap::new()),
            alias_full,
            host_cfg: std::collections::HashSet::new(),
            target_cfg: HashMap::new(),
            crate_cfg: HashMap::new(),
            aliases,
            renames,
            file_modules,
            target_roots,
            top_modules,
            root: root.to_path_buf(),
            members,
            by_name,
            current: None,
            counts: SynCounts::default(),
            mir: None,
            compiled: None,
            mir_caller: None,
            mir_counts: (0, 0),
            mir_shared: 0,
            mir_values: std::collections::HashSet::new(),
            mir_names: HashMap::new(),
            mir_names_lines: HashMap::new(),
            site_memo: HashMap::new(),
            mir_mixed: 0,
        }
    }

    /// How many declarations were read (tests, report).
    pub(crate) fn declarations(&self) -> usize {
        self.by_name.values().map(Vec::len).sum()
    }

    fn krate_of(&self, rel: &str) -> Option<usize> {
        self.members
            .iter()
            .enumerate()
            .filter(|(_, m)| m.dir.is_empty() || rel.starts_with(&format!("{}/", m.dir)))
            .max_by_key(|(_, m)| m.dir.len())
            .map(|(k, _)| k)
    }

    /// Whether a call in `rel` (of member `krate`) can reach `d`.
    fn reachable(&self, rel: &str, krate: Option<usize>, d: &Def) -> bool {
        let Some(k) = krate else { return true };
        let dir_of = |i: usize| self.members.get(i).map_or("", |m| m.dir.as_str());
        let theirs = self.target_of_file(&d.rel, dir_of(d.krate));
        // A crate's own unit-test module (`#[cfg(test)] mod tests`), or any
        // item under `cfg(test)`, is compiled only into that crate's test
        // build of the same target.
        let unit_test = (d.module.iter().any(|m| m == "tests") || d.cfgs.iter().any(|c| c.trim() == "test")) && theirs.is_none();
        if unit_test && (d.krate != k || self.target_of_file(rel, dir_of(k)).is_some()) {
            return false;
        }
        if d.krate == k {
            let mine = self.target_of_file(rel, dir_of(k));
            // A shared module of test (example, bench) targets, such as
            // `tests/common/mod.rs`, which each includes with `mod common;`.
            let shared = self
                .shared_target_module(&d.rel, dir_of(k))
                .is_some_and(|kind| mine.as_deref().is_some_and(|m| m.starts_with(&format!("{kind}/"))))
                && self.target_declares_folder(rel, &d.rel, dir_of(k));
            return theirs.is_none() || self.share_target(rel, &d.rel, dir_of(k)) || shared;
        }
        // Another crate's library, never its binaries (`src/bin/..`), and
        // only one the compilation being placed can load (for its target:
        // a dependency declared for the host only is not in a wasm build).
        let loadable = ACTIVE.with(|a| a.borrow().deps.as_ref().is_none_or(|set| set.contains(&d.krate)));
        theirs.is_none() && binary_of(&d.rel).is_none() && loadable && self.members.get(k).is_some_and(|m| m.deps.contains(&d.krate))
    }

    fn krate_named(&self, name: &str) -> Option<usize> {
        self.members.iter().position(|m| m.lib_names.iter().any(|n| n == name))
    }

    fn load(&mut self, rel: &str) {
        if self.current.as_ref().is_some_and(|c| c.rel == rel) {
            return;
        }
        let text = match std::fs::read_to_string(self.root.join(rel)) {
            Ok(t) => t,
            Err(_) => String::new(),
        };
        let idx = FileIndex::parse(&text);
        self.current = Some(Current { rel: rel.to_string(), lines: idx.lines, code: idx.code, fns: idx.fns, imports: imports_of(&text) });
    }

    fn site(&self, d: &Def) -> Site {
        (self.root.join(&d.rel), d.line, d.character)
    }

    /// One of `cands` (indexes into `defs`): alone in `krate`, else alone in
    /// the workspace.
    fn pick(defs: &[Def], cands: &[usize], krate: Option<usize>) -> Pick {
        let local: Vec<usize> = cands.iter().copied().filter(|&i| Some(defs[i].krate) == krate).collect();
        match (local.len(), cands.len()) {
            (1, _) => Pick::One(local[0]),
            (0, 1) => Pick::One(cands[0]),
            (0, 0) => Pick::None,
            _ => Pick::Many,
        }
    }

    /// Free functions among `defs` that a path `qual` (without the name)
    /// can name from crate `krate`, or `None` when the path leaves the
    /// workspace.
    fn by_path(&self, defs: &[Def], qual: &[String], krate: Option<usize>) -> Option<Vec<usize>> {
        let mut segs: &[String] = qual;
        let mut in_krate = None;
        if let Some(first) = segs.first() {
            if STD_ROOTS.contains(&first.as_str()) {
                return None;
            }
            if matches!(first.as_str(), "crate" | "self" | "super") {
                in_krate = krate;
                segs = &segs[1..];
                while segs.first().is_some_and(|s| s == "super" || s == "self") {
                    segs = &segs[1..];
                }
            } else if let Some(k) = self.krate_named(first) {
                in_krate = Some(k);
                segs = &segs[1..];
            }
        }
        let free: Vec<usize> = (0..defs.len())
            .filter(|&i| matches!(defs[i].container, Container::Free))
            .filter(|&i| in_krate.is_none_or(|k| defs[i].krate == k))
            .collect();
        let fitting: Vec<usize> = match segs.last() {
            Some(m) => free.iter().copied().filter(|&i| is_module(&defs[i].rel, m)).collect(),
            None => {
                let roots: Vec<usize> = free.iter().copied().filter(|&i| is_crate_root(&defs[i].rel)).collect();
                if roots.is_empty() {
                    free
                } else {
                    roots
                }
            }
        };
        // A path through no workspace crate and no module of one: a
        // dependency's (`serde_json::to_string`).
        if fitting.is_empty() && in_krate.is_none() {
            return None;
        }
        Some(fitting)
    }

    /// The self type of the `impl` around 0-based `line` of the current file.
    fn enclosing_impl(&self, line: u32) -> Option<String> {
        let cur = self.current.as_ref()?;
        cur.fns
            .iter()
            .filter(|f| f.body.is_some_and(|(a, b)| a <= line && line <= b))
            .filter_map(|f| match &f.container {
                Container::Impl { self_ty, .. } => Some(bare_type(self_ty).to_string()),
                _ => None,
            })
            .next_back()
    }

    fn answer(&mut self, p: Pick, defs: &[Def]) -> Vec<Site> {
        match p {
            Pick::One(i) => {
                self.counts.resolved += 1;
                vec![self.site(&defs[i])]
            }
            Pick::Many => {
                self.counts.ambiguous += 1;
                Vec::new()
            }
            Pick::None => {
                self.counts.unresolved += 1;
                Vec::new()
            }
        }
    }

    fn outside(&mut self) -> Vec<Site> {
        self.counts.outside += 1;
        vec![(PathBuf::from(OUTSIDE_SITE), 0, 0)]
    }

    /// The compiler's callees, per caller (GitHub #2065; see
    /// [`Self::mir`]): from now on a call in a function with an entry is
    /// answered from them.
    pub(crate) fn set_mir(&mut self, callees: HashMap<(String, u32), BTreeSet<(String, u32)>>) {
        self.mir = Some(callees);
    }

    /// Where the compiler's calls of each name went, per caller
    /// ([`crate::commands::mir_calls::MirReport::call_names`]): a call
    /// site is then answered from the compiler only when they settle it
    /// (GitHub #2070). Without them, the earlier rules alone.
    pub(crate) fn set_mir_names(&mut self, names: crate::commands::mir_calls::CallNames) {
        let mut lines: HashMap<String, Vec<u32>> = HashMap::new();
        for (f, l) in names.keys() {
            lines.entry(f.clone()).or_default().push(*l);
        }
        self.mir_names = names;
        self.mir_names_lines = lines;
        self.site_memo.clear();
    }

    /// The compiler's calls of `name` in the function at 1-based `line1` of
    /// `file` and in the functions nested in its 0-based `body` (whose calls
    /// the call graph gives it, [`crate::commands::mir_calls::merge_nested_callees`]),
    /// as placement -> count. Empty without a record.
    pub(crate) fn mir_calls_named(&self, file: &str, line1: u32, body: Option<(u32, u32)>, name: &str) -> BTreeMap<String, u32> {
        let mut out: BTreeMap<String, u32> = BTreeMap::new();
        let Some(lines) = self.mir_names_lines.get(file) else { return out };
        for &l in lines {
            let inside = l == line1 || body.is_some_and(|(a, b)| a < l && l - 1 <= b);
            if !inside {
                continue;
            }
            if let Some(places) = self.mir_names.get(&(file.to_string(), l)).and_then(|n| n.get(name)) {
                for (p, c) in places {
                    *out.entry(p.clone()).or_insert(0) += *c;
                }
            }
        }
        out
    }

    /// How many calls of `name` the body of the current file's function at
    /// 1-based line `caller.1` writes ([`count_call_sites`]), memoised.
    fn sites_named(&mut self, caller: &(String, u32), name: &str) -> u32 {
        let key = (caller.clone(), name.to_string());
        if let Some(n) = self.site_memo.get(&key) {
            return *n;
        }
        let n = match self.current.as_ref() {
            Some(cur) => match cur.fns.iter().find(|f| f.line + 1 == caller.1).and_then(|f| f.body.map(|b| (b, f.body_col))) {
                Some(((a, b), col)) => {
                    let body = (a..=b).filter_map(|ln| {
                        cur.code.get(ln as usize).map(|t| match ln == a {
                            true => t.chars().skip(col as usize + 1).collect::<String>(),
                            false => t.clone(),
                        })
                    });
                    let lines: Vec<String> = body.collect();
                    count_call_sites(lines.iter().map(String::as_str), name)
                }
                None => 0,
            },
            None => 0,
        };
        self.site_memo.insert(key, n);
        n
    }

    /// For a call site whose name `fits` some of the compiler's callees of
    /// the current function: `None` when the compiler's calls of the name
    /// settle it ([`compiler_decides`]), so the earlier rules answer; else
    /// the answer here (GitHub #2070). A site whose written path names a
    /// type or trait (`Rgb::new(..)`, `Self::new()`) is the one of `fits`
    /// with that self type or trait; with none, and no workspace
    /// declaration of the name having it, outside (`Vec::new()`,
    /// `egui::Stroke::new(..)`); with several (two impls of one trait),
    /// unresolved. Otherwise a written module path or a `self` receiver is
    /// answered by the structural rules when they give one of `fits` or
    /// outside; any other site is left unresolved, never guessed.
    fn mixed_answer(&mut self, rel: &str, l: u32, c: u32, text: &str, name: &str, fits: &[Def]) -> Option<Vec<Site>> {
        if self.mir_names.is_empty() {
            return None;
        }
        let caller = self.mir_caller.clone()?;
        let body = self.current.as_ref().and_then(|cur| cur.fns.iter().find(|f| f.line + 1 == caller.1).and_then(|f| f.body));
        let calls = self.mir_calls_named(&caller.0, caller.1, body, name);
        if calls.is_empty() {
            return None;
        }
        let sites = self.sites_named(&caller, name);
        if let [x] = fits {
            if compiler_decides(&calls, &format!("{}:{}", x.rel, x.line + 1), sites) {
                return None;
            }
        }
        self.mir_mixed += 1;
        let method = is_method_call(text, c);
        let on_self = method && {
            let before: String = text.chars().take(c as usize).collect();
            let recv = before.trim_end().strip_suffix('.').unwrap_or("").trim_end();
            recv.ends_with("self") && !recv[..recv.len() - 4].ends_with(|ch: char| ch == '_' || ch.is_alphanumeric() || ch == '.')
        };
        let q = match method {
            true => Vec::new(),
            false => qualifier(text, c),
        };
        let typed = !q.is_empty();
        // A written type (`Rgb::new`, `Self::new`, `RealMath::r_ln`): the
        // compiler's callee of the name with that self type or trait. None
        // of them, and no workspace declaration of the name with it: a
        // foreign type's (`egui::Stroke::new`, `BTreeMap::new`).
        let written = match q.last().map(String::as_str) {
            Some("Self") => self.enclosing_impl(l).unwrap_or_default(),
            Some(t) => t.to_string(),
            None => String::new(),
        };
        if written.chars().next().is_some_and(char::is_uppercase) {
            let has_type = |d: &Def| match (&d.impl_real, &d.container) {
                (Some((self_ty, tr)), _) => bare_type(self_ty) == written || tr.as_deref().is_some_and(|t| bare_type(t) == written),
                (None, Container::Impl { self_ty, trait_name }) => bare_type(self_ty) == written || trait_name.as_deref().is_some_and(|t| bare_type(t) == written),
                _ => false,
            };
            let of_type: Vec<&Def> = fits.iter().filter(|d| has_type(d)).collect();
            match of_type.as_slice() {
                [d] => {
                    self.counts.resolved += 1;
                    return Some(vec![self.site(d)]);
                }
                [] if !self.by_name.get(name).is_some_and(|ds| ds.iter().any(has_type)) => return Some(self.outside()),
                [] => {}
                _ => {
                    self.counts.ambiguous += 1;
                    return Some(Vec::new());
                }
            }
        }
        if typed || on_self {
            let saved = self.counts;
            let structural = self.resolve_syn(rel, l, c);
            self.counts = saved;
            if let [(p, line, _)] = structural.as_slice() {
                if p.as_path() == Path::new(OUTSIDE_SITE) {
                    self.counts.outside += 1;
                    return Some(structural);
                }
                if fits.iter().any(|f| self.root.join(&f.rel) == *p && f.line == *line) {
                    self.counts.resolved += 1;
                    return Some(structural);
                }
            }
        }
        self.counts.ambiguous += 1;
        Some(Vec::new())
    }

    /// The (caller, callee) pairs the compiler saw as a function value.
    pub(crate) fn set_mir_values(&mut self, values: std::collections::HashSet<((String, u32), (String, u32))>) {
        self.mir_values = values;
    }

    /// The compiler's callees of `caller` (file, 1-based line) not in
    /// `covered`: calls no call-shaped token spells (an operator on a
    /// workspace type, a function passed by path, a `?` conversion), with
    /// whether each was a function value. Empty without compiler callees.
    pub(crate) fn mir_uncovered(&self, caller: &(String, u32), covered: &std::collections::HashSet<(String, u32)>) -> Vec<((String, u32), bool)> {
        let Some(callees) = self.mir.as_ref().and_then(|m| m.get(caller)) else { return Vec::new() };
        callees
            .iter()
            .filter(|c| !covered.contains(*c))
            .map(|c| (c.clone(), self.mir_values.contains(&(caller.clone(), c.clone()))))
            .collect()
    }

    /// The function whose calls the next queries are in (file, 1-based
    /// line of its name).
    pub(crate) fn set_mir_caller(&mut self, file: &str, line: u32) {
        self.mir_caller = Some((file.to_string(), line));
    }

    /// The definition of the identifier at 0-based `[line, char]` of `rel`:
    /// from the compiler's callees of the current function when it has
    /// them, else by the structural rules ([`Self::resolve_syn`]).
    ///
    /// With the compiler's callees: the declarations of that name among
    /// them. One is the answer. None means the compiler saw no workspace
    /// function of that name called there (a std or dependency method, a
    /// tuple struct, a variant): outside. Several (two types' `new` in one
    /// function): the structural answer when it is one of them, else
    /// unresolved, never guessed.
    fn resolve(&mut self, rel: &str, l: u32, c: u32) -> Vec<Site> {
        let callees = match (&self.mir, &self.mir_caller) {
            (Some(m), Some(caller)) => m.get(caller).cloned(),
            _ => None,
        };
        let Some(callees) = callees else {
            if self.mir.is_some() {
                self.mir_counts.1 += 1;
            }
            return self.resolve_syn(rel, l, c);
        };
        self.mir_counts.0 += 1;
        self.load(rel);
        let (text, own) = match self.current.as_ref() {
            Some(cur) => (
                cur.lines.get(l as usize).cloned().unwrap_or_default(),
                cur.fns.iter().any(|f| f.line == l && f.character == c),
            ),
            None => (String::new(), false),
        };
        if own {
            return vec![(self.root.join(rel), l, c)];
        }
        let written = ident_at(&text, c);
        let bare = !is_method_call(&text, c) && qualifier(&text, c).is_empty();
        // A bare call of a name a `let` bound earlier in the function
        // (`let floats = |k| ..;` .. `floats("data")`) calls that local,
        // which shadows any function of the name: answered with the
        // binding, as rust-analyzer answers (a closure gap to the walk).
        if bare {
            if let Some((bl, bc)) = self.current.as_ref().and_then(|cur| let_binding_before(&cur.lines, &cur.fns, l, &written)) {
                return vec![(self.root.join(rel), bl, bc)];
            }
        }
        let imported = match (bare, self.current.as_ref()) {
            (true, Some(cur)) => cur.imports.get(&written).and_then(|p| p.last().cloned()),
            _ => None,
        };
        let real = match &imported {
            Some(r) => r.clone(),
            None => written.clone(),
        };
        let mut fits: Vec<Def> = Vec::new();
        for name in [Some(written), imported].into_iter().flatten() {
            if let Some(defs) = self.by_name.get(&name) {
                for d in defs {
                    if callees.contains(&(d.rel.clone(), d.line + 1)) && !fits.iter().any(|f| f.rel == d.rel && f.line == d.line) {
                        fits.push(d.clone());
                    }
                }
            }
        }
        if !fits.is_empty() {
            if let Some(answer) = self.mixed_answer(rel, l, c, &text, &real, &fits) {
                return answer;
            }
        }
        match fits.len() {
            0 => self.outside(),
            1 => {
                self.counts.resolved += 1;
                vec![self.site(&fits[0])]
            }
            _ => {
                let structural = self.resolve_syn(rel, l, c);
                let kept: Vec<Site> = structural
                    .into_iter()
                    .filter(|(p, line, _)| fits.iter().any(|f| self.root.join(&f.rel) == *p && f.line == *line))
                    .collect();
                if kept.len() == 1 {
                    kept
                } else {
                    // ~~unresolved~~ CHANGED 2026-12-07: the compiler says
                    // the function calls each of them; this site is one of
                    // them. Answered with all, counted apart. (Reached
                    // only without a call record for the function: with
                    // one, `mixed_answer` answered above, GitHub #2070.)
                    self.mir_shared += 1;
                    self.counts.resolved += 1;
                    fits.iter().map(|d| self.site(d)).collect()
                }
            }
        }
    }

    /// The definition of the identifier at 0-based `[line, char]` of `rel`
    /// (module doc's rules).
    fn resolve_syn(&mut self, rel: &str, l: u32, c: u32) -> Vec<Site> {
        self.load(rel);
        let (text, own) = match self.current.as_ref() {
            Some(cur) => (
                cur.lines.get(l as usize).cloned().unwrap_or_default(),
                cur.fns.iter().any(|f| f.line == l && f.character == c),
            ),
            None => (String::new(), false),
        };
        // A declaration answers with itself (a nested `fn helper(`).
        if own {
            return vec![(self.root.join(rel), l, c)];
        }
        let written = ident_at(&text, c);
        // A bare name a `use` brings in is looked up by the imported item's
        // own name (`use a::scale as resize;` ... `resize()`).
        let bare = !is_method_call(&text, c) && qualifier(&text, c).is_empty();
        // A local shadows a function of its name ([`Self::resolve`]).
        if bare {
            if let Some((bl, bc)) = self.current.as_ref().and_then(|cur| let_binding_before(&cur.lines, &cur.fns, l, &written)) {
                return vec![(self.root.join(rel), bl, bc)];
            }
        }
        let imported = match (bare, self.current.as_ref()) {
            (true, Some(cur)) => cur.imports.get(&written).cloned(),
            _ => None,
        };
        let name = match imported.as_ref().and_then(|p| p.last()) {
            Some(real) => real.clone(),
            None => written,
        };
        let defs: Vec<Def> = match self.by_name.get(&name) {
            Some(d) if !name.is_empty() => d.clone(),
            _ => return self.outside(),
        };
        let krate = self.krate_of(rel);
        // Only what this file can reach (Rust's visibility at the crate
        // level): its own crate, or the library of a crate it depends on;
        // a test, example or bench target's functions only from that
        // target. Measured against SCIP (2026-12-07): the workspace-wide
        // fallback without this gave 61,105 edges SCIP had not, such as
        // `.to_string()` into a crate the caller does not depend on.
        let defs: Vec<Def> = defs.into_iter().filter(|d| self.reachable(rel, krate, d)).collect();
        if defs.is_empty() {
            return self.outside();
        }
        let all: Vec<usize> = (0..defs.len()).collect();
        if is_method_call(&text, c) {
            let methods: Vec<usize> = all.iter().copied().filter(|&i| !matches!(defs[i].container, Container::Free)).collect();
            if methods.is_empty() {
                return self.outside();
            }
            // ~~The only method of that name in the crate, else the
            // workspace~~ CHANGED 2026-12-07 (measured against SCIP: `.find()`
            // on an iterator was placed on a workspace `find`): the receiver's
            // type is known structurally only for `self`, whose methods are
            // its `impl`'s; any other receiver is left unresolved.
            let ty = if on_self(&text, c) { self.enclosing_impl(l) } else { None };
            let Some(ty) = ty else {
                self.counts.ambiguous += 1;
                return Vec::new();
            };
            let owned: Vec<usize> = methods
                .iter()
                .copied()
                .filter(|&i| matches!(&defs[i].container, Container::Impl { self_ty, .. } if bare_type(self_ty) == ty))
                .collect();
            let p = Self::pick(&defs, &owned, krate);
            return match p {
                Pick::None => {
                    // A trait's method, or one reached through `Deref`.
                    self.counts.ambiguous += 1;
                    Vec::new()
                }
                p => self.answer(p, &defs),
            };
        }
        let qual = qualifier(&text, c);
        if let Some(last) = qual.last() {
            let ty = if last == "Self" { self.enclosing_impl(l) } else { None };
            let is_type = last == "Self" || last.chars().next().is_some_and(char::is_uppercase);
            if is_type {
                let want = ty.unwrap_or_else(|| last.clone());
                let owned: Vec<usize> = all
                    .iter()
                    .copied()
                    .filter(|&i| match &defs[i].container {
                        Container::Impl { self_ty, .. } => bare_type(self_ty) == want,
                        Container::Trait { name } => *name == want,
                        Container::Free => false,
                    })
                    .collect();
                if owned.is_empty() {
                    return self.outside();
                }
                let p = Self::pick(&defs, &owned, krate);
                return self.answer(p, &defs);
            }
            return match self.by_path(&defs, &qual, krate) {
                Some(fitting) => {
                    let p = Self::pick(&defs, &fitting, krate);
                    self.answer(p, &defs)
                }
                None => self.outside(),
            };
        }
        // A bare name: the same file, then its `use`, then the crate, then
        // the workspace.
        let free: Vec<usize> = all.iter().copied().filter(|&i| matches!(defs[i].container, Container::Free)).collect();
        if free.is_empty() {
            return self.outside();
        }
        let here: Vec<usize> = free.iter().copied().filter(|&i| defs[i].rel == rel).collect();
        if here.len() == 1 {
            let p = Pick::One(here[0]);
            return self.answer(p, &defs);
        }
        if let Some(path) = imported {
            let qual: Vec<String> = path[..path.len().saturating_sub(1)].to_vec();
            return match self.by_path(&defs, &qual, krate) {
                Some(fitting) => {
                    let p = Self::pick(&defs, &fitting, krate);
                    self.answer(p, &defs)
                }
                None => self.outside(),
            };
        }
        // A name passed as a value (`.map(name)`) is most often a variable:
        // only the same file's function or an imported one is taken (both
        // above); measured against SCIP (2026-12-07), the crate-wide rule
        // placed variables such as `coeffs` on functions of that name.
        if !is_called(&text, c) {
            self.counts.unresolved += 1;
            return Vec::new();
        }
        let p = Self::pick(&defs, &free, krate);
        self.answer(p, &defs)
    }

    /// The definition of the identifier starting at each `[line, char]` of
    /// `file` (the [`super::builder::Resolver`] contract).
    pub(crate) fn definitions(&mut self, file: &Path, positions: &[[u32; 2]]) -> Vec<Vec<Site>> {
        let rel = match file.strip_prefix(&self.root) {
            Ok(r) => r.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"),
            Err(_) => return vec![Vec::new(); positions.len()],
        };
        positions.iter().map(|&[l, c]| self.resolve(&rel, l, c)).collect()
    }
}

/// Where a name the compiler printed (in MIR, GitHub #2065) leads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MirTarget {
    /// A workspace function: workspace-relative file, 1-based line of its
    /// name.
    Here(String, u32),
    /// More than one workspace declaration fits.
    Ambiguous,
    /// No workspace declaration: std or a dependency.
    Outside,
}

/// A compiler-printed path split up (`<geo::P as Tr>::go::<T>`): the type
/// of a `<X as Trait>::` form, its trait, the path segments before the
/// name, and the name. Generic arguments are dropped.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct MirPath {
    pub(crate) self_ty: Option<String>,
    pub(crate) trait_name: Option<String>,
    /// The self type and trait as printed, generics kept (`&f64`,
    /// `Div<f64>`), for [`impl_fits`].
    pub(crate) self_full: Option<String>,
    pub(crate) trait_full: Option<String>,
    pub(crate) segs: Vec<String>,
    pub(crate) name: String,
}

/// `text` without its generic arguments (`<...>` after `::` or after a
/// path segment). The `>` of an arrow (`fn(u8) -> u8` inside them) is not
/// a bracket.
fn strip_generics(text: &str) -> String {
    let mut out = String::new();
    let mut depth = 0usize;
    let mut prev = ' ';
    for c in text.chars() {
        match c {
            '<' => depth += 1,
            '>' if prev == '-' => {}
            '>' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
        prev = c;
    }
    out.replace("::::", "::").trim_end_matches("::").to_string()
}

/// `Trait for Ty` split at its outermost ` for `.
fn split_top_level_for(q: &str) -> Option<(&str, &str)> {
    let mut depth = 0i32;
    let mut prev = ' ';
    for (i, c) in q.char_indices() {
        match c {
            '<' | '(' | '[' => depth += 1,
            '>' if prev == '-' => {}
            '>' | ')' | ']' => depth -= 1,
            ' ' if depth == 0 && q[i..].starts_with(" for ") => return Some((&q[..i], &q[i + 5..])),
            _ => {}
        }
        prev = c;
    }
    None
}

/// `ty as Trait` split at its outermost ` as ` (`<A as I>::It as Iterator`
/// splits before `Iterator`).
fn split_top_level_as(q: &str) -> Option<(&str, &str)> {
    let mut depth = 0i32;
    let mut prev = ' ';
    for (i, c) in q.char_indices() {
        match c {
            '<' => depth += 1,
            '>' if prev == '-' => {}
            '>' => depth -= 1,
            ' ' if depth == 0 && q[i..].starts_with(" as ") => return Some((&q[..i], &q[i + 4..])),
            _ => {}
        }
        prev = c;
    }
    None
}

/// `text` split at its top-level `::`, a turbofish kept with its segment
/// (`a::VolField::<f64>::new` -> `a`, `VolField<f64>`, `new`).
fn segments_with_generics(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut depth = 0i32;
    let mut prev = ' ';
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '<' => depth += 1,
            '>' if prev == '-' => {}
            '>' => depth -= 1,
            _ => {}
        }
        if depth == 0 && c == ':' && chars.get(i + 1) == Some(&':') {
            if chars.get(i + 2) == Some(&'<') {
                // A turbofish: the arguments belong to this segment.
                i += 2;
                prev = ':';
                continue;
            }
            out.push(std::mem::take(&mut cur));
            i += 2;
            prev = ':';
            continue;
        }
        cur.push(c);
        prev = c;
        i += 1;
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out.into_iter().filter(|s| !s.is_empty()).collect()
}

/// Split a compiler-printed path (module doc of [`MirPath`]). A
/// dependency's impl is printed in the middle of the path
/// (`a::b::<impl Quantity<..>>::new`, `slice::<impl [T]>::join`): its type
/// and trait become the path's, the segments before it its module.
pub(crate) fn mir_path(text: &str) -> MirPath {
    let text = text.trim();
    // A dependency's impl in the middle of a path (`a::<impl T>::m`), not
    // a trailing turbofish whose argument is an `impl Trait`
    // (`FvMatrix::solve_gamg_inner::<impl Into<String>>`, a generic
    // function called with an argument-position `impl Trait`).
    let impl_segment = text.find("::<impl ").filter(|&at| {
        let inner = &text[at + 2..];
        let end = inner.len() - skip_angle(inner).len();
        inner[end..].starts_with("::")
    });
    if let Some(at) = impl_segment {
        let inner_start = at + "::<impl ".len();
        let mut depth = 1usize;
        let mut end = text.len();
        let mut prev = ' ';
        for (i, c) in text[inner_start..].char_indices() {
            let arrow = prev == '-';
            prev = c;
            match c {
                '<' => depth += 1,
                '>' if arrow => {}
                '>' => {
                    depth -= 1;
                    if depth == 0 {
                        end = inner_start + i;
                        break;
                    }
                }
                _ => {}
            }
        }
        let inner = &text[inner_start..end];
        let (tr, ty) = match split_top_level_for(inner) {
            Some((tr, ty)) => (Some(bare_type(&strip_generics(tr)).to_string()), ty),
            None => (None, inner),
        };
        let mut rest: Vec<String> = strip_generics(text.get(end + 1..).unwrap_or("")).split("::").filter(|s| !s.is_empty()).map(str::to_string).collect();
        let name = rest.pop().unwrap_or_default();
        let segs: Vec<String> = strip_generics(&text[..at]).split("::").filter(|s| !s.is_empty()).map(str::to_string).collect();
        let ty = ty.trim();
        let self_ty = if ty.starts_with('[') || ty.starts_with('(') || ty.starts_with('&') || ty.starts_with('*') { ty.to_string() } else { bare_type(&strip_generics(ty)).to_string() };
        return MirPath { self_full: Some(ty.to_string()), trait_full: None, self_ty: Some(self_ty), trait_name: tr, segs, name };
    }
    let mut out = MirPath::default();
    let rest = if let Some(inner) = text.strip_prefix('<') {
        // `<X as Tr>::m`: find the matching `>`.
        let mut depth = 1usize;
        let mut end = inner.len();
        let mut prev = ' ';
        for (i, c) in inner.char_indices() {
            let arrow = prev == '-';
            prev = c;
            match c {
                '<' => depth += 1,
                '>' if arrow => {}
                '>' => {
                    depth -= 1;
                    if depth == 0 {
                        end = i;
                        break;
                    }
                }
                _ => {}
            }
        }
        let q = &inner[..end];
        match split_top_level_as(q) {
            Some((ty, tr)) => {
                out.self_ty = Some(bare_type(&strip_generics(ty)).to_string());
                out.trait_name = Some(bare_type(&strip_generics(tr)).to_string());
                out.self_full = Some(ty.trim().to_string());
                out.trait_full = Some(tr.trim().to_string());
            }
            None => {
                out.self_ty = Some(bare_type(&strip_generics(q)).to_string());
                out.self_full = Some(q.trim().to_string());
            }
        }
        inner.get(end + 1..).unwrap_or("").trim_start_matches("::").to_string()
    } else {
        text.to_string()
    };
    let mut segs: Vec<String> = strip_generics(&rest).split("::").filter(|s| !s.is_empty()).map(str::to_string).collect();
    out.name = segs.pop().unwrap_or_default();
    out.segs = segs;
    // `vol_field::VolField::<f64>::uniform`: keep the type's arguments
    // (`VolField<f64>`) to tell `impl VolField<f64>` from `impl
    // VolField<Vector3>`.
    if out.self_full.is_none() && out.segs.last().is_some_and(|t| t.chars().next().is_some_and(char::is_uppercase)) {
        let full = segments_with_generics(&rest);
        if full.len() >= 2 {
            out.self_full = Some(full[full.len() - 2].clone());
        }
    }
    out
}

impl SynResolver {
    /// The workspace function a compiler-printed callee names, from a call
    /// in file `caller_rel` (GitHub #2065: the compiler chose the type and
    /// the method; this places the declaration). rustc prints a name bare
    /// only when it is unique, so a bare name fits one declaration.
    /// The host's cfg lines (`rustc --print cfg`), for [`eval_cfg`].
    pub(crate) fn set_host_cfg(&mut self, lines: &str) {
        self.host_cfg = lines.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
    }

    /// Another target's cfg lines (`rustc --print cfg --target <triple>`),
    /// for the shards compiled for it.
    pub(crate) fn set_target_cfg(&mut self, triple: &str, lines: &str) {
        let cfg = lines.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
        self.target_cfg.insert(triple.to_string(), cfg);
    }

    /// The target of the compilation whose functions and calls are placed
    /// next (a shard's `--target`; empty for the host).
    /// For the calling thread only ([`ACTIVE`]).
    pub(crate) fn set_active_target(&self, triple: &str) {
        ACTIVE.with(|a| {
            let mut a = a.borrow_mut();
            if a.target != triple {
                a.target = triple.to_string();
            }
        });
    }

    /// The members the compilation whose calls are placed next can load
    /// (`None`: every dependency of its crate, as `cargo metadata` says).
    /// For the calling thread only ([`ACTIVE`]).
    pub(crate) fn set_active_deps(&self, deps: Option<std::collections::HashSet<usize>>) {
        ACTIVE.with(|a| a.borrow_mut().deps = deps);
    }

    /// The member whose library is named `name` (`petir`).
    pub(crate) fn member_of_lib(&self, name: &str) -> Option<usize> {
        self.krate_named(name)
    }

    /// Whether the compilation whose source root is `src_rel` is a
    /// member's library (not a test, example, bench or binary).
    pub(crate) fn is_library_source(&self, src_rel: &str) -> bool {
        let Some(k) = self.krate_of(src_rel) else { return false };
        let dir = self.members.get(k).map_or("", |m| m.dir.as_str());
        target_of(src_rel, dir).is_none() && binary_of(src_rel).is_none() && !src_rel.ends_with("/main.rs")
    }

    /// Whether `d` may be compiled for the active target (the host unless
    /// [`Self::set_active_target`] named another): no `cfg` above it that
    /// the target decides false, its crate's features included when known
    /// ([`Self::set_crate_cfg`]). (Unknown target: always, wasm-only
    /// declarations aside.)
    fn host_compiles(&self, d: &Def) -> bool {
        let (active, pass) = ACTIVE.with(|a| {
            let a = a.borrow();
            (a.target.clone(), a.pass.clone())
        });
        let cfg = match active.is_empty() {
            true => &self.host_cfg,
            false => match self.target_cfg.get(&active) {
                Some(c) => c,
                None => &self.host_cfg,
            },
        };
        if cfg.is_empty() {
            return !d.wasm_only;
        }
        // The features `d`'s crate had in this pass and target; a crate the
        // pass compiled exactly as the default build did has its shard
        // there only.
        let features = self.crate_cfg.get(&(pass, active.clone(), d.krate)).or_else(|| self.crate_cfg.get(&(String::new(), active.clone(), d.krate)));
        match features {
            Some(features) => {
                let mut all = cfg.clone();
                all.extend(features.iter().cloned());
                d.cfgs.iter().all(|c| eval_cfg_with_features(c, &all) != Some(false))
            }
            None => d.cfgs.iter().all(|c| eval_cfg(c, cfg) != Some(false)),
        }
    }

    /// The `--cfg` values a crate was compiled with in a pass and for a
    /// target (its features, `feature="std"`), from the MIR shards:
    /// `feature` predicates of its declarations are then decided.
    /// ~~Per crate~~ CHANGED 2026-12-08: per (pass, target, crate), so the
    /// all-features pass does not turn the default build's `cfg(feature)`
    /// alternatives on.
    pub(crate) fn set_crate_cfg(&mut self, src_rel: &str, pass: &str, target: &str, cfgs: &[String]) {
        if let Some(k) = self.krate_of(src_rel) {
            self.crate_cfg.entry((pass.to_string(), target.to_string(), k)).or_default().extend(cfgs.iter().cloned());
        }
    }

    /// The generation pass of the compilation placed next (a shard's
    /// `pass`).
    /// For the calling thread only ([`ACTIVE`]).
    pub(crate) fn set_active_pass(&self, pass: &str) {
        ACTIVE.with(|a| {
            let mut a = a.borrow_mut();
            if a.pass != pass {
                a.pass = pass.to_string();
            }
        });
    }

    /// The functions the compiler compiled ([`Self::compiled`]).
    pub(crate) fn set_compiled(&mut self, compiled: std::collections::HashSet<(String, u32)>) {
        self.compiled = Some(compiled);
    }

    pub(crate) fn mir_callee(&self, caller_rel: &str, callee: &str) -> MirTarget {
        self.mir_callee_depth(caller_rel, callee, 0)
    }

    /// [`Self::mir_callee`], `depth` re-exports deep.
    fn mir_callee_depth(&self, caller_rel: &str, callee: &str, depth: u32) -> MirTarget {
        let p = mir_path(callee);
        // A path rooted in the standard library is never the workspace's
        // (`std::fs::write`, `core::slice::<impl [T]>::get`).
        // (Unless the caller's crate has a function of that name whose
        // module path ends with the printed one: raffles'
        // `surrogate::smt::core::maximise`, printed `core::maximise`, its
        // `core::tests::..`, and a type's method there,
        // `core::SmtStarts::smt_default`.)
        let module_segs: &[String] = match p.segs.last() {
            Some(last) if last.chars().next().is_some_and(char::is_uppercase) => &p.segs[..p.segs.len() - 1],
            _ => &p.segs,
        };
        let own_module = |k: usize| self.by_name.get(&p.name).is_some_and(|ds| ds.iter().any(|d| d.krate == k && d.module.ends_with(module_segs)));
        if p.self_ty.is_none()
            && matches!(p.segs.first().map(String::as_str), Some("std" | "core" | "alloc"))
            && !self.krate_of(caller_rel).is_some_and(own_module)
        {
            return MirTarget::Outside;
        }
        // A path whose first segment is neither a workspace crate the
        // caller reaches nor a top-level module of the caller's crate names
        // a dependency's item (`thermodynamic_temperature::..` of uom).
        // (A capitalised first segment is a type, `Grid::new`, not a module.)
        if let Some(first) = p.segs.first().filter(|f| !f.chars().next().is_some_and(char::is_uppercase)) {
            if !self.known_root(caller_rel, first) {
                return MirTarget::Outside;
            }
        }
        // A bare name (rustc prints one only when unique among the crates
        // the compilation names) is the caller crate's or a direct
        // dependency's, never a crate reached only through another.
        if p.self_ty.is_none() && p.segs.is_empty() {
            let krate = self.krate_of(caller_rel);
            // ~~a direct dependency's~~ CORRECTED 2026-12-07: rustc trims
            // a path when the name is unique among exported items of every
            // crate loaded, transitive ones too (`sample_normal` of raffles,
            // reached through another crate, printed bare): the caller's
            // crate's own, or an exported one.
            let defs: Vec<&Def> = match self.by_name.get(&p.name) {
                Some(d) => d.iter().filter(|d| self.reachable(caller_rel, krate, d) && (self.same_compilation(caller_rel, d) || d.exported)).collect(),
                None => Vec::new(),
            };
            if defs.is_empty() {
                return MirTarget::Outside;
            }
        }
        // A free function of the caller's own compilation is printed with
        // its whole module path (empty at the root): exact match first.
        if p.self_ty.is_none() && !p.segs.last().is_some_and(|s| s.chars().next().is_some_and(char::is_uppercase)) {
            if let Some(d) = self.own_free(caller_rel, &p.segs, &p.name) {
                return MirTarget::Here(d.rel.clone(), d.line + 1);
            }
        }
        let defs: Vec<&Def> = match self.by_name.get(&p.name) {
            Some(d) => d.iter().collect(),
            None => return MirTarget::Outside,
        };
        let krate = self.krate_of(caller_rel);
        let bare = p.self_ty.is_none() && p.segs.is_empty();
        let defs: Vec<&Def> = defs
            .into_iter()
            .filter(|d| self.reachable(caller_rel, krate, d))
            // A bare name is the same compilation's or an exported item
            // (see above), never another target's private one.
            .filter(|d| !bare || self.same_compilation(caller_rel, d) || d.exported)
            .filter(|d| match &self.compiled {
                Some(c) => !d.has_body || c.contains(&(d.rel.clone(), d.line + 1)),
                None => true,
            })
            .collect();
        if defs.is_empty() {
            return MirTarget::Outside;
        }
        // Only what this compilation's target and features compile: of
        // `cfg` alternatives (a wasm and a native `save_file`) the one it
        // builds, and never a stand-in configured out (the wasm-only
        // `wasm_par::ThreadPoolBuilder` from a host compilation, which calls
        // rayon's).
        let defs: Vec<&Def> = defs.into_iter().filter(|d| self.host_compiles(d)).collect();
        if defs.is_empty() {
            return MirTarget::Outside;
        }
        let ty = match (&p.self_ty, p.segs.last()) {
            (Some(t), _) => Some(t.clone()),
            (None, Some(last)) if last.chars().next().is_some_and(char::is_uppercase) => Some(last.clone()),
            _ => None,
        };
        let fitting: Vec<&Def> = match &ty {
            Some(t) => {
                let in_impl: Vec<&Def> = defs
                    .iter()
                    .copied()
                    .filter(|d| match &d.container {
                        Container::Impl { self_ty, trait_name } => {
                            let (real_self, real_trait) = match &d.impl_real {
                                Some((st, tn)) => (st.clone(), tn.clone()),
                                None => (bare_type(self_ty).to_string(), trait_name.as_deref().map(|x| bare_type(x).to_string())),
                            };
                            (real_self == *t
                                || bare_type(self_ty) == t
                                || self.aliases.get(&real_self).is_some_and(|a| a.contains(t.as_str()))
                                || self.renames.get(t).is_some_and(|o| o.contains(&real_self)))
                                && p.trait_name.as_ref().is_none_or(|tr| real_trait.as_deref() == Some(tr.as_str()))
                                && d.impl_header.as_deref().is_none_or(|h| {
                                    impl_fits_with(p.self_full.as_deref(), p.trait_full.as_deref(), h, |printed, written| {
                                        self.aliases.get(written).is_some_and(|a| a.contains(printed)) || self.renames.get(printed).is_some_and(|o| o.contains(written))
                                    })
                                })
                                && d.impl_header.as_deref().is_none_or(|h| self.self_args_fit(p.self_full.as_deref(), h))
                        }
                        _ => false,
                    })
                    .collect();
                // `T::m` with no `as Trait`: the compiler prints a trait's
                // method as `<T as Trait>::m`, so this is the inherent one
                // when the type has one (`PropertyPackageModel::k_values`
                // beside its `impl PropertyPackage`).
                let in_impl: Vec<&Def> = if p.trait_name.is_none() {
                    let inherent: Vec<&Def> = in_impl.iter().copied().filter(|d| matches!(&d.container, Container::Impl { trait_name: None, .. })).collect();
                    if inherent.is_empty() {
                        in_impl
                    } else {
                        inherent
                    }
                } else {
                    in_impl
                };
                // `a::<impl T>::m`: the impl is written in module `a`.
                let in_impl: Vec<&Def> = match p.self_ty.is_some() && !p.segs.is_empty() && by_place(in_impl.clone()).len() > 1 {
                    true => {
                        let here: Vec<&Def> = in_impl.iter().copied().filter(|d| self.module_fits(&p.segs, d)).collect();
                        if here.is_empty() {
                            in_impl
                        } else {
                            here
                        }
                    }
                    false => in_impl,
                };
                // `<X as sn::WithInternal>::m` with several traits of that
                // name: the impls written in the trait's module or importing
                // the trait from it.
                let in_impl: Vec<&Def> = match self.of_trait_module(&p, in_impl.clone()) {
                    Some(here) => here,
                    None => in_impl,
                };
                if !in_impl.is_empty() {
                    // `geo::Direction::new`: the segments before the type are
                    // its module; keep the impls in it when any are.
                    // The type's module: the path before it (`geo::Grid::new`),
                    // or the qualified self type's (`<lct008::Demo as T>::m`).
                    let module: Vec<String> = if p.self_ty.is_none() && p.segs.len() > 1 {
                        p.segs[..p.segs.len() - 1].to_vec()
                    } else if let Some(full) = p.self_full.as_deref() {
                        let mut segs: Vec<String> = strip_generics(full.trim_start_matches('&').trim_start_matches("mut ")).split("::").filter(|x| !x.is_empty()).map(str::to_string).collect();
                        segs.pop();
                        segs
                    } else {
                        Vec::new()
                    };
                    let mut in_module: Vec<&Def> = in_impl.iter().copied().filter(|d| !module.is_empty() && self.module_fits(&module, d)).collect();
                    if in_module.is_empty() && !module.is_empty() {
                        // A re-exported type prints its visible module, an
                        // ancestor of the one its impl is in.
                        in_module = in_impl.iter().copied().filter(|d| self.module_under(&module, d)).collect();
                    }
                    if in_module.len() != 1 && !module.is_empty() && in_impl.len() > 1 {
                        // Re-exported from elsewhere (`outram_mc_libs::prelude::Rgb`
                        // is outram-blender's): follow to the declaring module.
                        if let Some((k, m)) = self.type_module(caller_rel, &module, t, depth) {
                            let there: Vec<&Def> = in_impl.iter().copied().filter(|d| d.krate == k && d.module.starts_with(&m)).collect();
                            if !there.is_empty() {
                                in_module = there;
                            }
                        }
                    }
                    if in_module.is_empty() {
                        in_impl
                    } else {
                        in_module
                    }
                } else {
                    let tr = p.trait_name.clone().unwrap_or_else(|| t.clone());
                    // `<Quantity<..> as AngleMath>::r_tan`: a concrete self
                    // type (not one parameter letter) the workspace writes
                    // another way (uom's alias `Angle<U, V>`). When exactly
                    // one workspace impl of that trait has the method, the
                    // compiler's call is that impl's.
                    let concrete = !(t.len() == 1 && t.chars().all(|c| c.is_ascii_uppercase()));
                    let impls_of_trait: Vec<&Def> = by_place(
                        defs.iter()
                            .copied()
                            .filter(|d| p.trait_name.is_some() && d.impl_real.as_ref().is_some_and(|(_, tn)| tn.as_deref() == Some(tr.as_str())))
                            .collect(),
                    );
                    // Only a trait the workspace declares (a std trait's one
                    // workspace impl is not where `String`'s `fmt` goes).
                    let workspace_trait = defs.iter().any(|d| matches!(&d.container, Container::Trait { name } if *name == tr));
                    if concrete && workspace_trait && impls_of_trait.len() == 1 {
                        impls_of_trait
                    } else {
                        // `<T as Tr>::m` with T generic: the trait's method.
                        defs.iter().copied().filter(|d| matches!(&d.container, Container::Trait { name } if *name == tr)).collect()
                    }
                }
            }
            None => {
                let free: Vec<&Def> = defs.iter().copied().filter(|d| matches!(d.container, Container::Free)).collect();
                // The compiler prints a local item's whole module path, an
                // extern one's with its crate first: match it to the
                // declaration's module path (a bare name, printed only when
                // unique, fits any).
                let by_module: Vec<&Def> = free
                    .iter()
                    .copied()
                    .filter(|d| !p.segs.is_empty() && self.module_fits(&p.segs, d))
                    .collect();
                if !by_module.is_empty() {
                    let local: Vec<&Def> = by_module.iter().copied().filter(|d| Some(d.krate) == krate).collect();
                    let chosen = if local.len() == 1 { local } else { by_module };
                    return one_place(&chosen);
                }
                match p.segs.last() {
                    Some(m) if !matches!(m.as_str(), "crate" | "self" | "super") && !p.segs.is_empty() => {
                        // ~~No declaration in that module: any free
                        // function of the name~~ CHANGED 2026-12-07: the
                        // compiler named a module no declaration fits (a
                        // `#[path]` module mounting another crate's file):
                        // unresolved, never guessed.
                        // ~~Else the free functions in a file or folder of that
                        // name~~ CHANGED 2026-12-07: module paths are read
                        // from the source, so a printed module no declaration
                        // fits is a re-export or nothing (a folder fallback put
                        // `..::triso::model::build_geometry` on lct008's).
                        let _ = m;
                        let in_module: Vec<&Def> = Vec::new();
                        if in_module.is_empty() {
                            // The printed module may re-export it (`pub use
                            // nee_soon::mc_rungs::uniform;`): follow that.
                            return match self.follow_reexport(caller_rel, &p.segs, &p.name, depth) {
                                Some(t) => t,
                                None => MirTarget::Ambiguous,
                            };
                        }
                        if in_module.len() > 1 {
                            // Several in that folder: the module may name one
                            // through a re-export (`pub use cram::cram48;`).
                            if let Some(t @ MirTarget::Here(..)) = self.follow_reexport(caller_rel, &p.segs, &p.name, depth) {
                                return t;
                            }
                        }
                        in_module
                    }
                    _ => match bare && free.len() > 1 {
                        true => {
                            let by_path = self.by_written_path(caller_rel, &p.name, &free, depth);
                            match by_path.is_empty() {
                                true => self.named_by_caller(caller_rel, free),
                                false => by_path,
                            }
                        }
                        false => free,
                    },
                }
            }
        };
        // A type printed with no module (`Matrix::get`) is a trimmed path,
        // as a bare function name is: of several crates' types of that
        // name, the one in the crate the caller's file names.
        let bare_type_path = p.self_ty.is_none() && p.segs.len() == 1 && ty.is_some();
        // First through the caller file's own `use` of the type (`use
        // crate::physics::wire::{Reader, ..};`), followed to the module that
        // declares it; then by the crate the file names.
        let fitting = match (bare_type_path && one_place(&fitting) == MirTarget::Ambiguous, &ty) {
            (true, Some(t)) => match self.imported_type_module(caller_rel, t, depth) {
                Some((k, m)) => {
                    let there: Vec<&Def> = fitting.iter().copied().filter(|d| d.krate == k && d.module.starts_with(&m)).collect();
                    if there.is_empty() {
                        fitting
                    } else {
                        there
                    }
                }
                None => fitting,
            },
            _ => fitting,
        };
        let fitting = match bare_type_path && one_place(&fitting) == MirTarget::Ambiguous {
            true => self.named_by_caller(caller_rel, fitting),
            false => fitting,
        };
        let local: Vec<&Def> = fitting.iter().copied().filter(|d| Some(d.krate) == krate).collect();
        let chosen = if local.len() == 1 { local } else { fitting };
        // Still several (an example's `app::App` and the crate binary's):
        // the one in the caller's own compilation, binaries told apart.
        let chosen = match one_place(&chosen) == MirTarget::Ambiguous {
            true => {
                let own: Vec<&Def> = chosen
                    .iter()
                    .copied()
                    .filter(|d| self.same_compilation(caller_rel, d) && binary_of(&d.rel) == binary_of(caller_rel))
                    .collect();
                if by_place(own.clone()).len() == 1 {
                    own
                } else {
                    chosen
                }
            }
            false => chosen,
        };
        one_place(&chosen)
    }

    /// Of `candidates` (several declarations a bare compiler name fits),
    /// those the caller's file reaches through a path it writes ending with
    /// the name (`dhoby_ghaut::web_demo::lesson::parse(..)`, re-exports
    /// followed); empty when no written path leads to exactly one of them.
    fn by_written_path<'a>(&self, caller_rel: &str, name: &str, candidates: &[&'a Def], depth: u32) -> Vec<&'a Def> {
        if depth > 3 {
            return Vec::new();
        }
        let uses = self.uses_of(caller_rel);
        let module = self.file_modules.get(caller_rel).map(|(_, m)| m.clone()).unwrap_or_default();
        let lib: Vec<String> = self.krate_of(caller_rel).and_then(|k| self.members.get(k)).map(|m| m.lib_names.clone()).unwrap_or_default();
        let mut places: Vec<(String, u32)> = Vec::new();
        for path in uses.call_paths.iter().filter(|p| p.last().is_some_and(|l| l == name)) {
            // A head the file imports (`lesson::parse` after `use x::lesson;`).
            let full: Vec<String> = match uses.imports.get(&path[0]) {
                Some(imp) if !matches!(path[0].as_str(), "crate" | "self" | "super") => imp.iter().chain(path[1..].iter()).cloned().collect(),
                _ => path.clone(),
            };
            let text = self.absolute_use_path(&full.join("::"), &module, &lib);
            if let MirTarget::Here(f, l) = self.mir_callee_depth(caller_rel, &text, depth + 1) {
                if !places.contains(&(f.clone(), l)) {
                    places.push((f, l));
                }
            }
        }
        match places.as_slice() {
            [(f, l)] => candidates.iter().copied().filter(|d| d.rel == *f && d.line + 1 == *l).collect(),
            _ => Vec::new(),
        }
    }

    /// The module (crate index, module path) declaring the type `name` as
    /// the file `caller_rel` imports it (`use crate::physics::wire::Reader;`,
    /// re-exports followed by [`Self::type_module`]); `None` when the file
    /// does not import it or the import leads nowhere single.
    fn imported_type_module(&self, caller_rel: &str, name: &str, depth: u32) -> Option<(usize, Vec<String>)> {
        let uses = self.uses_of(caller_rel);
        let path = uses.imports.get(name)?;
        let mut segs: Vec<String> = path.clone();
        let last = segs.pop()?;
        // `crate::` paths are the caller's own target's modules, whose first
        // may be an import of the target's root file (`use
        // sembawang::bwr_mark1 as physics;` in an example's `main.rs`).
        let segs: Vec<String> = match segs.first().map(String::as_str) {
            Some("crate") => {
                let rest = segs[1..].to_vec();
                let via_root = self.target_root_file(caller_rel).and_then(|root| {
                    let head = rest.first()?;
                    let mut p = self.uses_of(&root).imports.get(head)?.clone();
                    p.extend(rest[1..].iter().cloned());
                    Some(p)
                });
                via_root.unwrap_or(rest)
            }
            Some("self") => segs[1..].to_vec(),
            _ => segs,
        };
        if segs.is_empty() {
            return None;
        }
        self.type_module(caller_rel, &segs, &last, depth + 1)
    }

    /// The root file of the compilation target `rel` belongs to: a test's,
    /// example's or bench's `main.rs` or single file, else the library's
    /// `src/lib.rs`; `None` when that file is not in the workspace's table.
    fn target_root_file(&self, rel: &str) -> Option<String> {
        let k = self.krate_of(rel)?;
        let dir = self.members.get(k).map_or("", |m| m.dir.as_str());
        let prefix = if dir.is_empty() { String::new() } else { format!("{dir}/") };
        let candidates = match target_of(rel, dir) {
            Some(t) => vec![format!("{prefix}{t}/main.rs"), format!("{prefix}{t}.rs")],
            None => vec![format!("{prefix}src/lib.rs")],
        };
        candidates.into_iter().find(|c| self.file_modules.contains_key(c))
    }

    /// Of several free functions a bare compiler name fits (or several
    /// methods of a type printed with no module), the one rustc meant when
    /// only one is in a crate the caller's file names. rustc
    /// prints a bare name for an item of another crate only when no other
    /// visible item of a loaded crate has it, and a crate the file names is
    /// loaded (a dependency never named is not: `lesson_triso_kernel`
    /// names `boon_lay`, not `outram_foam_appbuilder_lib`, so its
    /// `diffusion_coefficient` is boon-lay's). The caller's own
    /// compilation counts as named; ~~its crate's~~ CORRECTED 2026-12-07:
    /// not the rest of its crate (an integration test loads its crate's
    /// library only if it names it: `dhoby-ghaut/tests/gpu_csg_parity.rs`
    /// names `nee_soon`, not `dhoby_ghaut`, so its `palette` is
    /// nee_soon's). Otherwise all of them are kept.
    fn named_by_caller<'a>(&self, caller_rel: &str, free: Vec<&'a Def>) -> Vec<&'a Def> {
        let heads = self.uses_of(caller_rel);
        let named: Vec<&'a Def> = free
            .iter()
            .copied()
            .filter(|d| {
                self.same_compilation(caller_rel, d)
                    || (d.exported && self.members.get(d.krate).is_some_and(|m| m.lib_names.iter().any(|n| heads.path_heads.contains(n))))
            })
            .collect();
        match by_place(named.clone()).len() {
            1 => named,
            _ => free,
        }
    }

    /// [`target_of`], following `#[path]` mounts to the mounting file's
    /// target (`tests/pydoseia_c2c/tranche2.rs`, mounted by
    /// `tests/pydoseia_code_to_code.rs`, is that test's).
    fn target_of_file(&self, rel: &str, dir: &str) -> Option<String> {
        self.targets_of_file(rel, dir).into_iter().next().unwrap_or(None)
    }

    /// Every target `rel` belongs to: its own, or, when `#[path]` mounts
    /// it, each mounting file's (`examples/common/model.rs` mounted by an
    /// example and by a test belongs to both).
    fn targets_of_file(&self, rel: &str, dir: &str) -> Vec<Option<String>> {
        let mut out = Vec::new();
        let mut stack = vec![(rel.to_string(), 0u32)];
        while let Some((at, depth)) = stack.pop() {
            match self.mounted_from.get(&at) {
                Some(froms) if depth < 8 => {
                    for f in froms {
                        stack.push((f.clone(), depth + 1));
                    }
                }
                _ => {
                    let t = target_of(&at, dir);
                    if !out.contains(&t) {
                        out.push(t);
                    }
                }
            }
        }
        out
    }

    /// Whether `a` and `b` share a target (either may belong to several).
    fn share_target(&self, a: &str, b: &str, dir: &str) -> bool {
        let ta = self.targets_of_file(a, dir);
        self.targets_of_file(b, dir).iter().any(|t| ta.contains(t))
    }

    /// `Some(kind)` ("tests", "examples", "benches") when `rel` is in a
    /// folder of that kind that is no target of its own (no `main.rs`):
    /// a module the targets beside it share (`tests/common/mod.rs`).
    /// Whether the target of `rel` declares the module folder `shared`
    /// sits in (`tests/common/mod.rs` is in a test target whose root says
    /// `mod common;`; `tests/std_shadowing/digest.rs`, mounted by one test
    /// with `#[path]`, is in no other). A target whose root file is not
    /// known declares it.
    fn target_declares_folder(&self, rel: &str, shared: &str, dir: &str) -> bool {
        let inner = if dir.is_empty() { shared } else { shared.strip_prefix(&format!("{dir}/")).unwrap_or(shared) };
        let Some(sub) = inner.split('/').nth(1) else { return true };
        let Some(target) = target_of(rel, dir) else { return true };
        let prefix = if dir.is_empty() { String::new() } else { format!("{dir}/") };
        let roots = [format!("{prefix}{target}/main.rs"), format!("{prefix}{target}.rs")];
        match roots.iter().find(|r| self.file_modules.contains_key(r.as_str())) {
            Some(root) => self.uses_of(root).mod_decls.contains(sub),
            None => true,
        }
    }

    fn shared_target_module(&self, rel: &str, dir: &str) -> Option<String> {
        let inner = if dir.is_empty() { rel } else { rel.strip_prefix(&format!("{dir}/"))? };
        let mut parts = inner.split('/');
        let kind = parts.next()?;
        if !matches!(kind, "tests" | "examples" | "benches") {
            return None;
        }
        let sub = parts.next()?;
        parts.next()?;
        let main = if dir.is_empty() { format!("{kind}/{sub}/main.rs") } else { format!("{dir}/{kind}/{sub}/main.rs") };
        if self.target_roots.contains(&main) {
            None
        } else {
            Some(kind.to_string())
        }
    }

    /// Where a path whose module fits no declaration really leads, through
    /// re-exports, in a crate the caller reaches. Up to four hops; `None`
    /// when nothing leads anywhere. For each file whose module path ends
    /// with a prefix of the printed module (crate prefix dropped; the empty
    /// prefix is the crate root):
    ///
    /// - at the whole module: a `pub use ..::name` (renamed too) or a glob
    ///   `pub use ..::*` of the item;
    /// - at a shorter prefix: a re-export of the next module
    ///   (`pub use petir::rng::lcg;` makes `outram_mc_libs::rng::lcg::prn`
    ///   petir's `rng::lcg::prn`), or a glob that brings that module in.
    fn follow_reexport(&self, caller_rel: &str, segs: &[String], name: &str, depth: u32) -> Option<MirTarget> {
        if depth > 4 {
            return None;
        }
        let krate = self.krate_of(caller_rel)?;
        let reach = |i: usize| i == krate || self.members.get(krate).is_some_and(|m| m.deps.contains(&i));
        let mut found: Option<MirTarget> = None;
        for (rel, (k, module)) in self.candidate_files(segs) {
            if !reach(*k) {
                continue;
            }
            let member = match self.members.get(*k) {
                Some(m) => m,
                None => continue,
            };
            let lib = member.lib_names.as_slice();
            let crate_path = segs.first().is_some_and(|f| f == "crate" || lib.contains(f));
            let want: &[String] = if crate_path { &segs[1..] } else { segs };
            let is_lib_root = module.is_empty() && target_of(rel, member.dir.as_str()).is_none();
            // The prefixes of `want` this file's module is (longest first).
            let mut cuts: Vec<usize> = Vec::new();
            for cut in (0..=want.len()).rev() {
                let prefix = &want[..cut];
                let fits = if prefix.is_empty() { crate_path && is_lib_root } else { module.ends_with(prefix) };
                if fits {
                    cuts.push(cut);
                }
            }
            if cuts.is_empty() {
                continue;
            }
            let uses = self.uses_of(rel);
            let imports = &uses.imports;
            let globs = &uses.globs;
            let mut paths: Vec<String> = Vec::new();
            for cut in cuts {
                // What the path continues with after this file's module.
                let rest: Vec<String> = want[cut..].iter().cloned().chain(std::iter::once(name.to_string())).collect();
                let head = &rest[0];
                for (alias, path) in imports {
                    if alias == head {
                        let mut p = path.clone();
                        p.extend(rest[1..].iter().cloned());
                        paths.push(p.join("::"));
                    }
                }
                for g in globs {
                    let mut p = g.clone();
                    p.extend(rest.iter().cloned());
                    paths.push(p.join("::"));
                }
                paths.extend(self.inline_reexports(&uses, &rest, module, lib));
            }
            for path in paths {
                let path = self.absolute_use_path(&path, module, lib);
                if path.split("::").collect::<Vec<_>>() == segs.iter().map(String::as_str).chain(std::iter::once(name)).collect::<Vec<_>>() {
                    continue;
                }
                let t = match self.mir_callee_depth(caller_rel, &path, depth + 1) {
                    MirTarget::Here(f, l) => MirTarget::Here(f, l),
                    _ => continue,
                };
                if found.as_ref().is_some_and(|f| *f != t) {
                    return Some(MirTarget::Ambiguous);
                }
                found = Some(t);
            }
        }
        found
    }

    /// The files whose module path could end with a prefix of `segs`
    /// (their last segment is one of `segs`, or they are a crate root).
    fn candidate_files(&self, segs: &[String]) -> Vec<(&String, &(usize, Vec<String>))> {
        let mut names: Vec<&str> = segs.iter().map(String::as_str).collect();
        names.push("");
        names.sort_unstable();
        names.dedup();
        let mut out = Vec::new();
        for n in names {
            for rel in self.files_by_last.get(n).into_iter().flatten() {
                if let Some(entry) = self.file_modules.get_key_value(rel) {
                    out.push(entry);
                }
            }
        }
        out
    }

    /// [`FileUses`] of `rel`, read and kept on first use.
    fn uses_of(&self, rel: &str) -> std::sync::Arc<FileUses> {
        if let Ok(cache) = self.file_uses.read() {
            if let Some(u) = cache.get(rel) {
                return u.clone();
            }
        }
        let text = std::fs::read_to_string(self.root.join(rel)).unwrap_or_default();
        let mut declares = std::collections::HashSet::new();
        for line in text.lines() {
            let t = line.trim_start();
            let t = t.strip_prefix("pub(crate) ").or_else(|| t.strip_prefix("pub(super) ")).or_else(|| t.strip_prefix("pub ")).unwrap_or(t);
            for kw in ["struct ", "enum ", "type ", "trait ", "fn ", "union "] {
                if let Some(rest) = t.strip_prefix(kw) {
                    let n: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
                    if !n.is_empty() {
                        declares.insert(n);
                    }
                }
            }
        }
        let u = std::sync::Arc::new(FileUses {
            imports: imports_of(&text),
            globs: glob_reexports(&text),
            declares,
            inline: inline_uses_of(&text),
            path_heads: path_heads_of(&text),
            mod_decls: mod_decls_of(&text),
            call_paths: call_paths_of(&text),
        });
        if let Ok(mut cache) = self.file_uses.write() {
            cache.insert(rel.to_string(), u.clone());
        }
        u
    }

    /// The module (crate index, module path) that declares the type
    /// `name` printed with module `segs` (`outram_mc_libs::prelude` +
    /// `Rgb`), following re-exports as [`Self::follow_reexport`] does; `None`
    /// when no single one does.
    fn type_module(&self, caller_rel: &str, segs: &[String], name: &str, depth: u32) -> Option<(usize, Vec<String>)> {
        if depth > 4 {
            return None;
        }
        let krate = self.krate_of(caller_rel)?;
        let reach = |i: usize| i == krate || self.members.get(krate).is_some_and(|m| m.deps.contains(&i));
        let mut found: Option<(usize, Vec<String>)> = None;
        let mut settle = |hit: (usize, Vec<String>)| -> bool {
            match &found {
                Some(f) if *f != hit => false,
                _ => {
                    found = Some(hit);
                    true
                }
            }
        };
        for (rel, (k, module)) in self.candidate_files(segs) {
            if !reach(*k) {
                continue;
            }
            let Some(member) = self.members.get(*k) else { continue };
            let lib = member.lib_names.as_slice();
            let crate_path = segs.first().is_some_and(|f| f == "crate" || lib.contains(f));
            if !crate_path && segs.first().is_some_and(|f| self.members.iter().any(|m| m.lib_names.contains(f))) {
                continue;
            }
            let want: &[String] = if crate_path { &segs[1..] } else { segs };
            let is_lib_root = module.is_empty() && target_of(rel, member.dir.as_str()).is_none();
            for cut in (0..=want.len()).rev() {
                let prefix = &want[..cut];
                let fits = if prefix.is_empty() { crate_path && is_lib_root } else { module.ends_with(prefix) };
                if !fits {
                    continue;
                }
                let uses = self.uses_of(rel);
                let rest: Vec<String> = want[cut..].iter().cloned().chain(std::iter::once(name.to_string())).collect();
                if rest.len() == 1 && uses.declares.contains(name) {
                    if !settle((*k, module.clone())) {
                        return None;
                    }
                    continue;
                }
                let mut paths: Vec<Vec<String>> = Vec::new();
                for (alias, path) in &uses.imports {
                    if *alias == rest[0] {
                        let mut p = path.clone();
                        p.extend(rest[1..].iter().cloned());
                        paths.push(p);
                    }
                }
                for g in &uses.globs {
                    let mut p = g.clone();
                    p.extend(rest.iter().cloned());
                    paths.push(p);
                }
                for p in self.inline_reexports(&uses, &rest, module, lib) {
                    paths.push(p.split("::").map(str::to_string).collect());
                }
                for p in paths {
                    let abs = self.absolute_use_path(&p.join("::"), module, lib);
                    let mut parts: Vec<String> = abs.split("::").map(str::to_string).collect();
                    let Some(n) = parts.pop() else { continue };
                    if parts == segs && n == name {
                        continue;
                    }
                    if let Some(hit) = self.type_module(caller_rel, &parts, &n, depth + 1) {
                        if !settle(hit) {
                            return None;
                        }
                    }
                }
            }
        }
        found
    }

    /// Where the path `rest`, continuing below the module `module` of a
    /// file, leads through the `use` declarations of the file's inline
    /// modules: `prelude::decay_constant` below the crate root of a file
    /// holding `pub mod prelude { pub use crate::flexpart::decay::decay_constant; }`
    /// leads to `changi::flexpart::decay::decay_constant`. Each path is
    /// absolute (made so from the inline module it is written in).
    fn inline_reexports(&self, uses: &FileUses, rest: &[String], module: &[String], lib: &[String]) -> Vec<String> {
        let mut out = Vec::new();
        for m in &uses.inline {
            if rest.len() <= m.path.len() || rest[..m.path.len()] != m.path[..] {
                continue;
            }
            let below = &rest[m.path.len()..];
            let here: Vec<String> = module.iter().chain(m.path.iter()).cloned().collect();
            if let Some(path) = m.imports.get(&below[0]) {
                let mut p = path.clone();
                p.extend(below[1..].iter().cloned());
                out.push(self.absolute_use_path(&p.join("::"), &here, lib));
            }
            for g in &m.globs {
                let mut p = g.clone();
                p.extend(below.iter().cloned());
                out.push(self.absolute_use_path(&p.join("::"), &here, lib));
            }
        }
        out
    }

    /// The workspace function(s) a `use` (or `pub use`) item names at
    /// 0-based `line` and `character` (a char index in the line, as
    /// [`Self::resolve_syn`] takes) of file `rel`, as (file, 1-based line
    /// of the name), [`MirTarget::Here`]'s form (GitHub #2071 item 1:
    /// find-references on the `use` lines naming a function).
    ///
    /// The segment under the cursor counts only when it ends a path
    /// (`area` of `use crate::geo::area;`, `two` and its alias `second` of
    /// `use b::tools::{one, two as second};`); a module segment, a glob, a
    /// `self` or a std path answers nothing. The path is made absolute
    /// ([`Self::absolute_use_path`], in the inline `mod` around the item)
    /// and placed as a compiler path is ([`Self::mir_callee`]), so `pub
    /// use` re-exports are followed. When several declarations fit (a cfg
    /// alternative per platform), every one the path can name
    /// ([`Self::by_path`]). Works with or without compiler shards loaded.
    // No caller in kovan itself yet: the entry point multiphysics-lsp's
    // verbatim port of this file calls (GitHub #2071 item 1), and the tests.
    #[allow(dead_code)]
    pub(crate) fn use_target(&self, rel: &str, line: u32, character: u32) -> Vec<(String, u32)> {
        let text = match std::fs::read_to_string(self.root.join(rel)) {
            Ok(t) => t,
            Err(_) => return Vec::new(),
        };
        let code: Vec<char> = super::source::blank_non_code(&text).chars().collect();
        let Some(offset) = char_offset(&code, line, character) else { return Vec::new() };
        let Some((start, end)) = use_item_at(&code, offset) else { return Vec::new() };
        let entries = use_paths(&code, start, end);
        let Some(path) = entries.iter().find(|e| e.0 <= offset && offset < e.1 && e.3).map(|e| e.2.clone()) else { return Vec::new() };
        if path.len() < 2 || path.last().is_some_and(|s| s == "self") {
            return Vec::new();
        }
        let mut module = self.file_modules.get(rel).map(|(_, m)| m.clone()).unwrap_or_default();
        module.extend(inline_module_at(&code, offset));
        let lib: Vec<String> = self.krate_of(rel).and_then(|k| self.members.get(k)).map(|m| m.lib_names.clone()).unwrap_or_default();
        let abs = self.absolute_use_path(&path.join("::"), &module, &lib);
        // rustc prints the caller's own crate's items without the crate's
        // name, as `mir_callee` reads them.
        let own = lib.first().map(|l| format!("{l}::"));
        let printed = match own.as_deref().and_then(|o| abs.strip_prefix(o)) {
            Some(rest) => rest.to_string(),
            None => abs.clone(),
        };
        match self.mir_callee_depth(rel, &printed, 0) {
            MirTarget::Here(f, l) => vec![(f, l)],
            MirTarget::Outside => Vec::new(),
            MirTarget::Ambiguous => {
                let Some((name, qual)) = path.split_last() else { return Vec::new() };
                let defs = match self.by_name.get(name) {
                    Some(d) => d,
                    None => return Vec::new(),
                };
                match self.by_path(defs, qual, self.krate_of(rel)) {
                    Some(ix) => ix.iter().map(|&i| (defs[i].rel.clone(), defs[i].line + 1)).collect(),
                    None => Vec::new(),
                }
            }
        }
    }

    /// A `use` path written in the file of module `module` of the crate
    /// named `lib` made absolute (`crate::`, `self::`, `super::`, and a
    /// 2018 relative path such as `run::run_deck` in `deck/mod.rs`, which
    /// is `self::run::run_deck`); a path starting with a crate's name or
    /// std's is left as it is.
    fn absolute_use_path(&self, path: &str, module: &[String], lib: &[String]) -> String {
        let own = lib.first().cloned().unwrap_or_default();
        let first = path.split("::").next().unwrap_or("").to_string();
        let is_crate_name = self.members.iter().any(|m| m.lib_names.contains(&first));
        let join = |parts: Vec<String>| -> String { std::iter::once(own.clone()).chain(parts).collect::<Vec<_>>().join("::") };
        if let Some(rest) = path.strip_prefix("crate::") {
            format!("{own}::{rest}")
        } else if let Some(rest) = path.strip_prefix("super::") {
            let mut up = module.to_vec();
            up.pop();
            up.push(rest.to_string());
            join(up)
        } else if let Some(rest) = path.strip_prefix("self::") {
            let mut here = module.to_vec();
            here.push(rest.to_string());
            join(here)
        } else if !is_crate_name && !matches!(first.as_str(), "std" | "core" | "alloc") {
            let mut here = module.to_vec();
            here.push(path.to_string());
            join(here)
        } else {
            path.to_string()
        }
    }

    /// Whether `d` is compiled in the same compilation as a call in `rel`:
    /// the same crate and the same target (an integration test or example
    /// is a crate of its own, which sees the library's exported items only).
    fn same_compilation(&self, rel: &str, d: &Def) -> bool {
        let Some(k) = self.krate_of(rel) else { return true };
        let dir = self.members.get(k).map_or("", |m| m.dir.as_str());
        d.krate == k && (self.share_target(rel, &d.rel, dir) || self.shared_target_module(&d.rel, dir).is_some())
    }

    /// Whether `seg`, the first segment of a compiler-printed path from a
    /// call in `rel`, can start a workspace path: `crate`, the library name
    /// of the caller's crate or of a member it reaches, or a top-level
    /// module of the caller's crate. ~~top-level~~ CORRECTED 2026-12-07:
    /// any module of the caller's crate (a `pub use` re-export makes a
    /// nested module's visible path start with it).
    fn known_root(&self, rel: &str, seg: &str) -> bool {
        if seg == "crate" || seg == "self" || seg == "super" {
            return true;
        }
        let Some(k) = self.krate_of(rel) else { return true };
        let reach = |i: usize| i == k || self.members.get(k).is_some_and(|m| m.deps.contains(&i));
        if self.members.iter().enumerate().any(|(i, m)| reach(i) && m.lib_names.iter().any(|l| l == seg)) {
            return true;
        }
        // ~~the caller's crate's modules~~ CORRECTED 2026-12-07: a
        // dependency's item is printed by its own visible path too
        // (`indexing_using_nuclide::<impl DecayLibrary>::..` of boon-lay).
        self.members.iter().enumerate().any(|(i, _)| reach(i) && self.top_modules.get(&i).is_some_and(|t| t.contains(seg)))
    }

    /// The one free function `name` of the same compilation target as
    /// `rel` (same crate, same test/example/bench target or the library and
    /// binaries) whose module path is `segs`, or ends with it (rustc prints
    /// the visible path, which a `pub use` re-export shortens).
    fn own_free(&self, rel: &str, segs: &[String], name: &str) -> Option<&Def> {
        let krate = self.krate_of(rel)?;
        let dir = self.members.get(krate).map_or("", |m| m.dir.as_str());
        let target = self.target_of_file(rel, dir);
        let defs = self.by_name.get(name)?;
        let fits: Vec<&Def> = defs
            .iter()
            .filter(|d| d.krate == krate && matches!(d.container, Container::Free) && d.module.ends_with(segs) && (self.target_of_file(&d.rel, dir) == target || self.share_target(rel, &d.rel, dir)))
            .collect();
        // The exact module path first; else the one whose path ends with the
        // printed (visible, possibly re-exported) one.
        // A host compilation never compiles a declaration whose `cfg` is
        // false on this host (a wasm or Android alternative).
        // ~~When none is compiled here, all of them~~ CORRECTED 2026-12-09
        // (GitHub #2069): only those, never a declaration whose `cfg` is
        // false here. `host_compiles` already counts an undecided `cfg` as
        // compiled, so the fallback only ever returned a configured-out
        // stub (`outram_mc_libs::thread::available_parallelism`, under
        // `cfg(not(feature = "std"))`, for std's own, printed bare).
        let fits: Vec<&Def> = fits.iter().copied().filter(|d| self.host_compiles(d)).collect();
        // At the root module (`main`, a binary's helpers), the compilation's
        // own root file: `src/main.rs` and each `src/bin/*.rs` are one target
        // to [`target_of`] but separate compilations.
        if segs.is_empty() {
            let here: Vec<&Def> = fits.iter().copied().filter(|d| d.rel == rel && d.module.is_empty()).collect();
            if let [d] = here.as_slice() {
                return Some(*d);
            }
        }
        // A bare name: rustc trims a local item's path when no other item
        // of the compilation has the name, in any module (`fn
        // log_energy_grid(` for `physics::reactor_physics::log_energy_grid`).
        // The library and each `src/bin/<name>` binary are separate
        // compilations, which [`target_of`] does not tell apart: keep the
        // caller's.
        let fits: Vec<&Def> = match segs.is_empty() {
            true => {
                let same: Vec<&Def> = fits.iter().copied().filter(|d| binary_of(&d.rel) == binary_of(rel)).collect();
                if same.is_empty() {
                    fits
                } else {
                    same
                }
            }
            false => fits,
        };
        let exact: Vec<&Def> = by_place(fits.iter().copied().filter(|d| d.module.as_slice() == segs).collect());
        let fits = by_place(fits);
        match (exact.as_slice(), fits.as_slice()) {
            ([d], _) => Some(*d),
            ([], [d]) => Some(*d),
            _ => None,
        }
    }

    /// Diagnosis (`KOVAN_MIR_TRACE`): every declaration named `name`, with
    /// its crate, module path and whether `caller_rel` can reach it.
    pub(crate) fn explain(&self, caller_rel: &str, name: &str) -> String {
        let krate = self.krate_of(caller_rel);
        let deps = krate.and_then(|k| self.members.get(k)).map(|m| m.deps.len()).unwrap_or(0);
        let mut out = format!("caller crate {krate:?} ({deps} deps)");
        for d in self.by_name.get(name).into_iter().flatten() {
            out.push_str(&format!(
                "\n        {}:{} crate {} module {:?} {:?} reachable {} exported {} cfgs {:?}",
                d.rel,
                d.line + 1,
                d.krate,
                d.module,
                d.container,
                self.reachable(caller_rel, krate, d),
                d.exported,
                d.cfgs
            ));
        }
        out
    }

    /// Whether the module segments the compiler printed (`a::b` of
    /// `a::b::f`, or `krate::a::b` for another crate's) are `d`'s module
    /// path.
    fn module_fits(&self, segs: &[String], d: &Def) -> bool {
        let member = self.members.get(d.krate);
        let lib = member.map(|m| m.lib_names.as_slice()).unwrap_or(&[]);
        // A path through the library's name is the library's: not a test's
        // or an example's module of the same name (`htgr_sim_v1`'s own
        // `headless::run` beside the library's).
        if segs.first().is_some_and(|f| lib.contains(f)) {
            let dir = member.map_or("", |m| m.dir.as_str());
            let home = dir.is_empty() || d.rel.starts_with(&format!("{dir}/"));
            if home && (target_of(&d.rel, dir).is_some() || binary_of(&d.rel).is_some()) {
                return false;
            }
        }
        let segs: &[String] = match segs.first() {
            Some(first) if first == "crate" || lib.contains(first) => &segs[1..],
            _ => segs,
        };
        d.module.as_slice() == segs || (!segs.is_empty() && d.module.ends_with(segs))
    }

    /// Of `in_impl` (several places), those of the trait the compiler named
    /// by its module (`sn::WithInternal`): written in a module ending with
    /// it, or in a file importing the trait through it. `None` when the
    /// trait path has no module, one place fits already, or none would.
    fn of_trait_module<'a>(&self, p: &MirPath, in_impl: Vec<&'a Def>) -> Option<Vec<&'a Def>> {
        let full = strip_generics(p.trait_full.as_deref()?);
        let mut tsegs: Vec<String> = full.split("::").filter(|x| !x.is_empty()).map(str::to_string).collect();
        let tr = tsegs.pop()?;
        if tsegs.is_empty() || by_place(in_impl.clone()).len() < 2 {
            return None;
        }
        // Only when several traits have the name: otherwise every impl is
        // of the one trait, however it was brought into scope.
        let traits: BTreeSet<Vec<String>> = self
            .by_name
            .values()
            .flatten()
            .filter(|d| matches!(&d.container, Container::Trait { name } if *name == tr))
            .map(|d| d.module.clone())
            .collect();
        if traits.len() < 2 {
            return None;
        }
        let module_last = tsegs.last().cloned().unwrap_or_default();
        let here: Vec<&'a Def> = in_impl
            .iter()
            .copied()
            .filter(|d| {
                self.module_fits(&tsegs, d)
                    || d.impl_header.as_deref().is_some_and(|h| h.contains(&format!("{module_last}::{tr}")))
                    || self.uses_of(&d.rel).imports.get(&tr).is_some_and(|path| path.len() >= 2 && path[path.len() - 2] == module_last)
            })
            .collect();
        match here.is_empty() {
            true => None,
            false => Some(here),
        }
    }

    /// Whether the printed self type's arguments (`VolField<f64>`) fit an
    /// impl's self type (`impl VolScalarField` with `type VolScalarField =
    /// VolField<f64>`, or `impl<T> VolField<T>`): each argument the same
    /// bare type, or one of the impl's own parameters. Without arguments on
    /// either side, they fit.
    fn self_args_fit(&self, self_full: Option<&str>, header: &str) -> bool {
        let Some(printed) = self_full else { return true };
        let mine = type_args(printed.trim_start_matches('&'));
        if mine.is_empty() {
            return true;
        }
        let after = header.strip_prefix("impl").unwrap_or(header).trim_start();
        let params: Vec<String> = generic_params(after);
        let rest = if after.starts_with('<') { skip_angle(after) } else { after };
        let ty = match split_top_level_for(rest) {
            Some((_, ty)) => ty.trim(),
            None => rest.trim(),
        };
        let ty = ty.trim_start_matches('&').trim();
        // An alias stands for its targets (`VolVectorField` is
        // `VolField<Vector3>`), not for itself.
        let candidates: Vec<String> = match self.alias_full.get(bare_type(&strip_generics(ty))) {
            Some(full) if type_args(ty).is_empty() => full.clone(),
            _ => vec![ty.to_string()],
        };
        candidates.iter().any(|c| {
            let theirs = type_args(c);
            theirs.is_empty()
                || (theirs.len() == mine.len() && mine.iter().zip(theirs.iter()).all(|(x, y)| x == y || params.iter().any(|p| p == y)))
        })
    }

    /// Whether `d`'s module path starts with the printed module `segs`
    /// (crate prefix dropped): `d` is in that module or one below it.
    fn module_under(&self, segs: &[String], d: &Def) -> bool {
        let lib = self.members.get(d.krate).map(|m| m.lib_names.as_slice()).unwrap_or(&[]);
        let segs: &[String] = match segs.first() {
            Some(first) if first == "crate" || lib.contains(first) => &segs[1..],
            _ => segs,
        };
        !segs.is_empty() && d.module.starts_with(segs)
    }

    /// The workspace function a MIR function header names, in the
    /// compilation whose source root is `src_rel`. An impl's method carries
    /// its impl's place (`<impl at crates/x/src/a.rs:5:5: 5:11>::new`): the
    /// method of that name in that file nearest below the impl's line. A
    /// free function's (possibly shortened) path is placed within its crate.
    pub(crate) fn mir_caller(&self, src_rel: &str, header: &str) -> MirTarget {
        let base = match header.find("::{closure#") {
            Some(i) => &header[..i],
            None => header,
        };
        // The innermost impl (`<impl at a.rs:130..>::deserialize::<impl at
        // a.rs:133..>::visit_map`, an impl inside a function) holds the method.
        if let Some(at) = base.rfind("<impl at ") {
            let after = &base[at + "<impl at ".len()..];
            let Some((loc, rest)) = after.split_once('>') else { return MirTarget::Outside };
            let mut parts = loc.split(':');
            let file = parts.next().unwrap_or("").to_string();
            let line: u32 = match parts.next().map(str::parse::<u32>) {
                Some(Ok(l)) => l,
                _ => return MirTarget::Outside,
            };
            let name = strip_generics(rest).trim_start_matches("::").split("::").next().unwrap_or("").to_string();
            let Some(defs) = self.by_name.get(&name) else { return MirTarget::Outside };
            // The nearest below the impl's line that this host compiles (a
            // `cfg` alternative of the same method is skipped).
            let best = defs.iter().filter(|d| d.rel == file && d.line + 1 >= line && self.host_compiles(d)).min_by_key(|d| d.line);
            return match best {
                Some(d) => MirTarget::Here(d.rel.clone(), d.line + 1),
                None => MirTarget::Outside,
            };
        }
        // A MIR function is a body of this compilation, never another
        // target's (GitHub #2073): a binary's `headless::run`, whose file is
        // not in kovan's module tree, was placed on the library's function
        // of the same path, and its calls read as the library's.
        match self.mir_callee(src_rel, base) {
            MirTarget::Here(ref rel, _) if bin_of(rel) != bin_of(src_rel) => MirTarget::Outside,
            other => other,
        }
    }
}

/// The binary under `src/bin/` that file `rel` belongs to (`tool` for
/// `src/bin/tool.rs` and for `src/bin/tool/main.rs` and its modules);
/// `None` for any other file (the library and `src/main.rs` share `src/`).
fn bin_of(rel: &str) -> Option<&str> {
    let (_, after) = rel.split_once("src/bin/")?;
    let first = after.split('/').next().unwrap_or(after);
    Some(first.strip_suffix(".rs").unwrap_or(first))
}

#[cfg(test)]
#[path = "syn_resolver_tests.rs"]
mod tests;
