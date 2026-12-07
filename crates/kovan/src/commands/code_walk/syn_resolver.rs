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

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use super::source::{Container, FileIndex, FnDecl};

/// A definition site: absolute path, 0-based line and char column (the
/// builder's `Site`).
type Site = (PathBuf, u32, u32);

/// The site of a call that resolves outside the workspace: a relative path,
/// which [`super::builder::Workspace::expand`] counts as external.
pub(crate) const OUTSIDE_SITE: &str = "<outside the workspace, by name>";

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
}

/// The file whose calls are being resolved: read once per file.
struct Current {
    rel: String,
    lines: Vec<String>,
    fns: Vec<FnDecl>,
    /// Name brought into scope by a `use` -> its full path (`a::b::f`).
    imports: HashMap<String, Vec<String>>,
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
    /// Call sites answered from the compiler's callees, and those left to
    /// the structural rules (their function had no compiler output).
    pub(crate) mir_counts: (usize, usize),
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

/// Whether file `rel` is module `m`: `m.rs`, `m/mod.rs`, or a file in a
/// folder `m` (a submodule of it, for a function re-exported by `m`).
fn is_module(rel: &str, m: &str) -> bool {
    let mut parts = rel.rsplit('/');
    let file = parts.next().unwrap_or("");
    let parent = parts.next().unwrap_or("");
    let stem = file.strip_suffix(".rs").unwrap_or(file);
    stem == m || (stem == "mod" && parent == m) || parent == m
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
        for (k, m) in members.iter().enumerate() {
            let base = if m.dir.is_empty() { root.to_path_buf() } else { root.join(&m.dir) };
            let mut files = Vec::new();
            for sub in ["src", "tests", "examples", "benches"] {
                rust_files(&base.join(sub), &mut files);
            }
            files.sort();
            for path in files {
                let text = match std::fs::read_to_string(&path) {
                    Ok(t) => t,
                    Err(_) => continue,
                };
                let rel = match path.strip_prefix(root) {
                    Ok(r) => r.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"),
                    Err(_) => continue,
                };
                for f in FileIndex::parse(&text).fns {
                    by_name.entry(f.name.clone()).or_default().push(Def {
                        rel: rel.clone(),
                        line: f.line,
                        character: f.character,
                        container: f.container.clone(),
                        krate: k,
                    });
                }
            }
        }
        SynResolver {
            root: root.to_path_buf(),
            members,
            by_name,
            current: None,
            counts: SynCounts::default(),
            mir: None,
            mir_caller: None,
            mir_counts: (0, 0),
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
        let theirs = target_of(&d.rel, dir_of(d.krate));
        if d.krate == k {
            return theirs.is_none() || theirs == target_of(rel, dir_of(k));
        }
        theirs.is_none() && self.members.get(k).is_some_and(|m| m.deps.contains(&d.krate))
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
        self.current = Some(Current { rel: rel.to_string(), lines: idx.lines, fns: idx.fns, imports: imports_of(&text) });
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
        let imported = match (bare, self.current.as_ref()) {
            (true, Some(cur)) => cur.imports.get(&written).and_then(|p| p.last().cloned()),
            _ => None,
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
                    self.counts.ambiguous += 1;
                    Vec::new()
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

/// Split a compiler-printed path (module doc of [`MirPath`]).
pub(crate) fn mir_path(text: &str) -> MirPath {
    let text = text.trim();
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
            }
            None => out.self_ty = Some(bare_type(&strip_generics(q)).to_string()),
        }
        inner.get(end + 1..).unwrap_or("").trim_start_matches("::").to_string()
    } else {
        text.to_string()
    };
    let mut segs: Vec<String> = strip_generics(&rest).split("::").filter(|s| !s.is_empty()).map(str::to_string).collect();
    out.name = segs.pop().unwrap_or_default();
    out.segs = segs;
    out
}

impl SynResolver {
    /// The workspace function a compiler-printed callee names, from a call
    /// in file `caller_rel` (GitHub #2065: the compiler chose the type and
    /// the method; this places the declaration). rustc prints a name bare
    /// only when it is unique, so a bare name fits one declaration.
    pub(crate) fn mir_callee(&self, caller_rel: &str, callee: &str) -> MirTarget {
        let p = mir_path(callee);
        let defs: Vec<&Def> = match self.by_name.get(&p.name) {
            Some(d) => d.iter().collect(),
            None => return MirTarget::Outside,
        };
        let krate = self.krate_of(caller_rel);
        let defs: Vec<&Def> = defs.into_iter().filter(|d| self.reachable(caller_rel, krate, d)).collect();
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
                            bare_type(self_ty) == t
                                && p.trait_name.as_ref().is_none_or(|tr| trait_name.as_deref().map(bare_type) == Some(tr.as_str()))
                        }
                        _ => false,
                    })
                    .collect();
                if !in_impl.is_empty() {
                    in_impl
                } else {
                    // `<T as Tr>::m` with T generic: the trait's method.
                    let tr = p.trait_name.clone().unwrap_or_else(|| t.clone());
                    defs.iter().copied().filter(|d| matches!(&d.container, Container::Trait { name } if *name == tr)).collect()
                }
            }
            None => {
                let free: Vec<&Def> = defs.iter().copied().filter(|d| matches!(d.container, Container::Free)).collect();
                match p.segs.last() {
                    Some(m) if !matches!(m.as_str(), "crate" | "self" | "super") && !p.segs.is_empty() => {
                        let in_module: Vec<&Def> = free.iter().copied().filter(|d| is_module(&d.rel, m)).collect();
                        if in_module.is_empty() {
                            free
                        } else {
                            in_module
                        }
                    }
                    _ => free,
                }
            }
        };
        let local: Vec<&Def> = fitting.iter().copied().filter(|d| Some(d.krate) == krate).collect();
        let chosen = if local.len() == 1 { local } else { fitting };
        match chosen.as_slice() {
            [] => MirTarget::Outside,
            [d] => MirTarget::Here(d.rel.clone(), d.line + 1),
            _ => MirTarget::Ambiguous,
        }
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
        if let Some(at) = base.find("<impl at ") {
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
            let best = defs.iter().filter(|d| d.rel == file && d.line + 1 >= line).min_by_key(|d| d.line);
            return match best {
                Some(d) => MirTarget::Here(d.rel.clone(), d.line + 1),
                None => MirTarget::Outside,
            };
        }
        self.mir_callee(src_rel, base)
    }
}

#[cfg(test)]
#[path = "syn_resolver_tests.rs"]
mod tests;
