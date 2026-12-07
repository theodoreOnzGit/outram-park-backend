//! Tests of [`super::SynResolver`] on a throwaway two-crate workspace.

use super::*;

/// `alpha` (lib `alpha`) and `beta` (lib `beta`), written to a temporary
/// folder. Each call this test resolves is on its own line of
/// `crates/alpha/src/lib.rs` (`CALLER`), marked by a comment naming it.
const ALPHA_LIB: &str = "\
mod geo;
use crate::geo::area;
use beta::shared::scale as resize;

pub struct Grid;

impl Grid {
    pub fn new() -> Grid {
        Grid
    }
    pub fn cells(&self) -> usize {
        Self::count()
    }
    pub fn twice_cells(&self) -> usize {
        self.cells() * 2
    }
    fn count() -> usize {
        1
    }
}

fn helper() -> u8 {
    1
}

pub fn caller() {
    helper();
    area();
    geo::perimeter();
    Grid::new();
    resize();
    beta::shared::scale();
    let g = Grid;
    g.cells();
    g.len();
    Vec::<u8>::new();
    std::mem::drop(1);
    twin();
    g.render();
    undefined_here();
    gamma_only();
    tested_only();
    let _ = Some(1).map(as_value);
}
";

/// A crate alpha does not depend on.
const GAMMA_LIB: &str = "pub fn gamma_only() {}\n";

/// A function only beta's test target can call.
const BETA_TEST: &str = "fn tested_only() {}\n#[test]\nfn t() {\n    tested_only();\n}\n";

const ALPHA_GEO: &str = "\
pub fn area() -> f64 {
    1.0
}

pub fn perimeter() -> f64 {
    2.0
}

pub fn twin() {}

pub fn as_value(x: i32) -> i32 {
    x
}
";

const BETA_LIB: &str = "\
pub mod shared;
pub fn twin() {}

pub struct View;
impl View {
    pub fn render(&self) {}
}

pub struct Other;
impl Other {
    pub fn render(&self) {}
}
";

const BETA_SHARED: &str = "\
pub fn scale() -> f64 {
    3.0
}
";

fn workspace() -> (tempfile::TempDir, SynResolver) {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    for (f, t) in [
        ("crates/alpha/src/lib.rs", ALPHA_LIB),
        ("crates/alpha/src/geo.rs", ALPHA_GEO),
        ("crates/beta/src/lib.rs", BETA_LIB),
        ("crates/beta/src/shared.rs", BETA_SHARED),
        ("crates/beta/tests/t.rs", BETA_TEST),
        ("crates/gamma/src/lib.rs", GAMMA_LIB),
    ] {
        std::fs::create_dir_all(p.join(f).parent().unwrap()).unwrap();
        std::fs::write(p.join(f), t).unwrap();
    }
    let members = vec![
        // alpha depends on beta; neither on gamma.
        SynMember { dir: "crates/alpha".into(), lib_names: vec!["alpha".into()], deps: vec![1] },
        SynMember { dir: "crates/beta".into(), lib_names: vec!["beta".into()], deps: Vec::new() },
        SynMember { dir: "crates/gamma".into(), lib_names: vec!["gamma".into()], deps: Vec::new() },
    ];
    let r = SynResolver::new(p, members);
    (d, r)
}

/// The answer for the call named `token` on the line containing `marker`
/// of alpha's lib.rs: `Some((file, line))` for a workspace site, `Some(("<outside>", 0))`
/// outside, `None` for no answer.
fn ask(r: &mut SynResolver, root: &Path, marker: &str, token: &str) -> Option<(String, u32)> {
    let (l, text) = ALPHA_LIB
        .lines()
        .enumerate()
        .find(|(_, t)| t.contains(marker))
        .map(|(i, t)| (i as u32, t))
        .unwrap();
    let c = text.find(token).unwrap() as u32;
    let file = root.join("crates/alpha/src/lib.rs");
    let sites = r.definitions(&file, &[[l, c]]).pop().unwrap();
    match sites.as_slice() {
        [] => None,
        [(path, line, _)] => match path.strip_prefix(root) {
            Ok(rel) => Some((rel.to_string_lossy().replace('\\', "/"), *line)),
            Err(_) => Some(("<outside>".into(), 0)),
        },
        many => panic!("{token}: several sites {many:?}"),
    }
}

/// The 0-based line of `text` holding `needle` (a declaration).
fn line_of(text: &str, needle: &str) -> u32 {
    text.lines().position(|t| t.contains(needle)).unwrap() as u32
}

/// Methodology (GitHub #2065): each structural rule on one call of
/// `caller`, against the declaration it must (or must not) give, as a reader
/// of the two files would place it. Pass: a same-file free function; a
/// function its `use` names (renamed too, across crates); a module path
/// (`geo::perimeter`) and a crate path (`beta::shared::scale`); an
/// associated function by type (`Grid::new`) and by `Self::`; a method whose
/// name only one workspace type declares; and, as **unresolved** (no
/// answer, counted ambiguous): `twin()`, declared once in each crate with
/// none in this file and none imported, which the same-crate rule settles
/// to alpha's own; `.render()`, declared by two types of another crate.
/// `g.len()`, `Vec::<u8>::new()` and `std::mem::drop` are outside the
/// workspace; `undefined_here()` names nothing. Added 2026-12-07 (crate
/// visibility): `gamma_only()` (a crate alpha does not depend on) and
/// `tested_only()` (a function of beta's test target) are outside too,
/// while beta's test resolves its own `tested_only()`.
///
/// Result (2026-12-07): passes.
#[test]
fn each_rule_places_a_call_where_a_reader_would() {
    let (d, mut r) = workspace();
    let root = d.path().to_path_buf();
    let root = &root;
    assert_eq!(r.declarations(), 17);
    let lib = "crates/alpha/src/lib.rs".to_string();
    let geo = "crates/alpha/src/geo.rs".to_string();
    let shared = "crates/beta/src/shared.rs".to_string();
    assert_eq!(ask(&mut r, root, "    helper();", "helper"), Some((lib.clone(), line_of(ALPHA_LIB, "fn helper"))));
    assert_eq!(ask(&mut r, root, "    area();", "area"), Some((geo.clone(), line_of(ALPHA_GEO, "fn area"))));
    assert_eq!(ask(&mut r, root, "geo::perimeter", "perimeter"), Some((geo.clone(), line_of(ALPHA_GEO, "fn perimeter"))));
    assert_eq!(ask(&mut r, root, "Grid::new();", "new"), Some((lib.clone(), line_of(ALPHA_LIB, "fn new"))));
    assert_eq!(ask(&mut r, root, "Self::count", "count"), Some((lib.clone(), line_of(ALPHA_LIB, "fn count"))));
    assert_eq!(ask(&mut r, root, "    resize();", "resize"), Some((shared.clone(), line_of(BETA_SHARED, "fn scale"))));
    assert_eq!(ask(&mut r, root, "beta::shared::scale", "scale"), Some((shared.clone(), line_of(BETA_SHARED, "fn scale"))));
    // ~~A method whose name only one workspace type declares~~ CHANGED
    // 2026-12-07: a method call resolves only on `self`, to its impl's.
    assert_eq!(ask(&mut r, root, "g.cells()", "cells"), None);
    assert_eq!(ask(&mut r, root, "self.cells()", "cells"), Some((lib.clone(), line_of(ALPHA_LIB, "fn cells"))));
    // A name passed as a value from another file, not imported: left
    // unresolved (most such names are variables).
    assert_eq!(ask(&mut r, root, "map(as_value)", "as_value"), None);
    // `twin`: one in each crate; the caller's own crate's is the answer.
    assert_eq!(ask(&mut r, root, "    twin();", "twin"), Some((geo.clone(), line_of(ALPHA_GEO, "fn twin"))));
    // Two types in beta declare `render`, none in alpha: ambiguous.
    assert_eq!(ask(&mut r, root, "g.render()", "render"), None);
    let outside = Some(("<outside>".to_string(), 0));
    assert_eq!(ask(&mut r, root, "g.len()", "len"), outside);
    assert_eq!(ask(&mut r, root, "Vec::<u8>::new()", "new"), outside);
    assert_eq!(ask(&mut r, root, "std::mem::drop", "drop"), outside);
    assert_eq!(ask(&mut r, root, "undefined_here", "undefined_here"), outside);
    // Unreachable (#2065, measured against SCIP): a crate alpha does not
    // depend on, and a function of another crate's test target.
    assert_eq!(ask(&mut r, root, "gamma_only()", "gamma_only"), outside.clone());
    assert_eq!(ask(&mut r, root, "tested_only()", "tested_only"), outside.clone());
    // Inside beta's own test target the same name resolves.
    let file = root.join("crates/beta/tests/t.rs");
    let l = BETA_TEST.lines().position(|t| t.contains("    tested_only();")).unwrap() as u32;
    let site = r.definitions(&file, &[[l, 4]]).pop().unwrap();
    assert_eq!(site.len(), 1);
    assert_eq!(site[0].1, 0);
    // `.render()` and `g.cells()`.
    assert_eq!(r.counts.ambiguous, 2);
    // Nine calls (`g.cells()` no longer, `self.cells()` now), and beta's
    // own `tested_only()`.
    assert_eq!(r.counts.resolved, 10);
}

/// Methodology: the path and import readers on their own. `qualifier`
/// returns the segments written before a token, stopping at a turbofish;
/// `imports_of` maps plain, renamed and grouped `use` names to their full
/// paths and skips `self` and globs; `is_module` takes `m.rs`, `m/mod.rs`
/// and files in folder `m`.
///
/// Result (2026-12-07): passes.
#[test]
fn path_and_import_readers() {
    assert_eq!(qualifier("    a::b::f(x)", 10), vec!["a".to_string(), "b".to_string()]);
    assert_eq!(qualifier("    f(x)", 4), Vec::<String>::new());
    assert_eq!(qualifier("Vec::<u8>::new()", 11), Vec::<String>::new());
    let m = imports_of("use a::b::{c, d as e, self};\nuse x::*;\nuse crate::y::z;\nfn main() {}\n");
    assert_eq!(m.get("c"), Some(&vec!["a".to_string(), "b".to_string(), "c".to_string()]));
    assert_eq!(m.get("e"), Some(&vec!["a".to_string(), "b".to_string(), "d".to_string()]));
    assert_eq!(m.get("z"), Some(&vec!["crate".to_string(), "y".to_string(), "z".to_string()]));
    assert!(!m.contains_key("self") && m.len() == 3);
    assert!(imports_of("fn (").is_empty());
    assert!(is_module("crates/a/src/geo.rs", "geo"));
    assert!(is_module("crates/a/src/geo/mod.rs", "geo"));
    assert!(is_module("crates/a/src/geo/shapes.rs", "geo"));
    assert!(!is_module("crates/a/src/lib.rs", "geo"));
    assert_eq!(bare_type("crate::a::Foo<T>"), "Foo");
}

/// Methodology (GitHub #2065): compiler-printed paths, as stable rustc
/// writes them in MIR, split and placed on the fixture workspace.
/// `mir_path` keeps the type and trait of a qualified path (the outermost
/// ` as `, nested qualifiers and `fn(..) -> ..` generics included) and
/// drops generic arguments. `mir_callee` places an associated function by
/// its type, a module path by its module, a bare name by uniqueness (the
/// caller's own crate first), and answers outside for a type the
/// workspace does not declare the method on, an unreachable crate, and a
/// std name. `mir_caller` places an impl's method by the `<impl at
/// file:line>` header, a closure in its function, and a free function.
///
/// Result (2026-12-07): passes.
#[test]
fn compiler_paths_are_placed_where_the_compiler_meant() {
    let p = mir_path("<<A as IntoIterator>::IntoIter as Iterator>::zip::<B>");
    assert_eq!((p.self_ty.as_deref(), p.trait_name.as_deref(), p.name.as_str()), (Some("IntoIter"), Some("Iterator"), "zip"));
    let p = mir_path("Option::<u8>::map::<u8, fn(u8) -> u8 {helper}>");
    assert_eq!((p.segs.clone(), p.name.as_str()), (vec!["Option".to_string()], "map"));
    let p = mir_path("<geo::P as Tr>::go");
    assert_eq!((p.self_ty.as_deref(), p.trait_name.as_deref()), (Some("P"), Some("Tr")));
    let (_d, r) = workspace();
    let lib = "crates/alpha/src/lib.rs";
    let at = |file: &str, text: &str, needle: &str| MirTarget::Here(file.to_string(), line_of(text, needle) + 1);
    assert_eq!(r.mir_callee(lib, "Grid::cells"), at(lib, ALPHA_LIB, "fn cells"));
    assert_eq!(r.mir_callee(lib, "Grid::new"), at(lib, ALPHA_LIB, "fn new"));
    assert_eq!(r.mir_callee(lib, "geo::perimeter"), at("crates/alpha/src/geo.rs", ALPHA_GEO, "fn perimeter"));
    assert_eq!(r.mir_callee(lib, "helper"), at(lib, ALPHA_LIB, "fn helper"));
    assert_eq!(r.mir_callee(lib, "beta::shared::scale"), at("crates/beta/src/shared.rs", BETA_SHARED, "fn scale"));
    assert_eq!(r.mir_callee(lib, "twin"), at("crates/alpha/src/geo.rs", ALPHA_GEO, "fn twin"));
    assert_eq!(r.mir_callee(lib, "beta::View::render"), at("crates/beta/src/lib.rs", BETA_LIB, "    pub fn render"));
    assert_eq!(r.mir_callee(lib, "Vec::<u8>::new"), MirTarget::Outside);
    assert_eq!(r.mir_callee(lib, "gamma_only"), MirTarget::Outside);
    assert_eq!(r.mir_callee(lib, "Option::<u8>::map::<u8, fn(u8) -> u8 {helper}>"), MirTarget::Outside);
    let impl_line = line_of(ALPHA_LIB, "impl Grid") + 1;
    assert_eq!(r.mir_caller(lib, &format!("<impl at {lib}:{impl_line}:1: {impl_line}:10>::cells")), at(lib, ALPHA_LIB, "fn cells"));
    assert_eq!(r.mir_caller(lib, "caller::{closure#0}"), at(lib, ALPHA_LIB, "pub fn caller"));
    assert_eq!(r.mir_caller(lib, "geo::area"), at("crates/alpha/src/geo.rs", ALPHA_GEO, "fn area"));
}

/// Methodology (GitHub #2065): call sites answered from the compiler's
/// callees. `caller`'s entry says it calls `Grid::cells` and beta's
/// `View::render` (as rustc would print them after type inference). Pass:
/// `g.cells()` and `g.render()`, which the structural rules leave
/// unresolved, now resolve to those two; `helper()`, which the compiler's
/// list does not hold, is outside (the list is the whole truth for a
/// function it covers); a function with no entry (`twice_cells`) is still
/// answered by the structural rules, and the counts say which was which.
///
/// Result (2026-12-07): passes.
#[test]
fn a_function_the_compiler_covers_is_answered_from_its_callees() {
    let (d, mut r) = workspace();
    let root = d.path().to_path_buf();
    let lib = "crates/alpha/src/lib.rs";
    let caller = line_of(ALPHA_LIB, "pub fn caller") + 1;
    let callees: std::collections::BTreeSet<(String, u32)> = [
        (lib.to_string(), line_of(ALPHA_LIB, "fn cells") + 1),
        ("crates/beta/src/lib.rs".to_string(), line_of(BETA_LIB, "    pub fn render") + 1),
    ]
    .into_iter()
    .collect();
    let mut table = HashMap::new();
    table.insert((lib.to_string(), caller), callees);
    r.set_mir(table);
    r.set_mir_caller(lib, caller);
    assert_eq!(ask(&mut r, &root, "g.cells()", "cells"), Some((lib.to_string(), line_of(ALPHA_LIB, "fn cells"))));
    assert_eq!(ask(&mut r, &root, "g.render()", "render"), Some(("crates/beta/src/lib.rs".to_string(), line_of(BETA_LIB, "    pub fn render"))));
    assert_eq!(ask(&mut r, &root, "    helper();", "helper"), Some(("<outside>".to_string(), 0)));
    assert_eq!(r.mir_counts, (3, 0));
    r.set_mir_caller(lib, line_of(ALPHA_LIB, "fn twice_cells") + 1);
    assert_eq!(ask(&mut r, &root, "self.cells()", "cells"), Some((lib.to_string(), line_of(ALPHA_LIB, "fn cells"))));
    assert_eq!(r.mir_counts, (3, 1));
}
