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

pub fn shadows() {
    let local_fn = |x: u8| x;
    local_fn(1);
}

fn local_fn(x: u8) -> u8 {
    x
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

pub(crate) fn solo() {}

#[path = \"../../beta/extra/far.rs\"]
mod far;

pub struct Win;
impl Win {
    #[cfg(target_arch = \"wasm32\")]
    pub fn open(&self) {}
    #[cfg(not(target_arch = \"wasm32\"))]
    pub fn open(&self) {}
}

pub struct Gp;
impl Gp {
    #[cfg(feature = \"gpu\")]
    pub fn run(&self) {}
    #[cfg(not(feature = \"gpu\"))]
    pub fn run(&self) {}
}

pub mod core {
    pub fn innermost() {}
    pub struct Bx;
    impl Bx {
        pub fn go(&self) {}
    }
}
";

/// A file of beta's, in a folder no target reads, that alpha mounts.
const BETA_FAR: &str = "pub fn faraway() {}\n";

/// A binary of alpha declaring a function of a name the library has too.
const ALPHA_BIN: &str = "fn solo() {}\nfn main() {\n    solo();\n}\n";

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

pub mod prelude {
    pub use crate::shared::scale;
}

pub fn spread() {}

pub use crate::View as Shown;

fn shared() {}

pub struct Pair;
impl Pair {
    pub fn mate(&self) {}
}

pub mod one {
    pub struct Rec;
    impl Rec {
        pub fn assoc(&self) {}
    }
}
pub mod two {
    pub struct Rec;
}
pub mod three {
    impl super::two::Rec {
        pub fn assoc(&self) {}
    }
}

pub mod ta {
    pub trait Wi {
        fn wi(&self);
    }
    impl Wi for crate::View {
        fn wi(&self) {}
    }
}
pub mod tb {
    pub trait Wi {
        fn wi(&self);
    }
    impl Wi for crate::View {
        fn wi(&self) {}
    }
}

pub mod tc {
    pub trait Solo {
        fn so(&self);
    }
}
pub mod td {
    pub struct D1;
    impl crate::tc::Solo for D1 {
        fn so(&self) {}
    }
}
pub mod te {
    use crate::tc::Solo;
    pub struct D2;
    impl Solo for D2 {
        fn so(&self) {}
    }
}

mod hidden {
    pub struct Hid;
    impl Hid {
        pub fn make() {}
    }
}
pub use hidden::Hid;
";

/// A crate alpha depends on but never names, exporting a function of a
/// name beta exports too.
const DELTA_LIB: &str = "pub fn spread() {}\npub struct Pair;\nimpl Pair {\n    pub fn mate(&self) {}\n}\npub struct Hid;\nimpl Hid {\n    pub fn make() {}\n}\n";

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
        ("crates/delta/src/lib.rs", DELTA_LIB),
        ("crates/alpha/src/bin/tool.rs", ALPHA_BIN),
        ("crates/beta/extra/far.rs", BETA_FAR),
        // A unit-test-only library function, a test folder no test target
        // declares, and a function of delta's binary.
        ("crates/beta/src/test_only.rs", "#[cfg(test)]\npub fn only_in_tests() {}\n"),
        ("crates/beta/tests/helpers/extra.rs", "pub fn helper_extra() {}\n"),
        ("crates/delta/src/bin/dtool.rs", "pub fn dtool_only() {}\nfn main() {}\n"),
        // An example of alpha's with its own module named like the library's.
        ("crates/alpha/examples/ex.rs", "mod geo {\n    pub fn perimeter() {}\n}\nfn main() {}\n"),
        // A file naming both beta and delta, importing delta's `Pair`; an
        // example importing it through an alias its `main.rs` declares.
        ("crates/alpha/src/imp.rs", "use delta::Pair;\nuse beta::spread;\npub fn f() {}\n"),
        // Names both beta and delta, and calls delta's `spread` by its path.
        ("crates/alpha/src/wp.rs", "use beta::View;\npub fn h() {\n    delta::spread();\n}\n"),
        ("crates/alpha/examples/ex2/main.rs", "use delta as dd;\nmod inner;\nfn main() {}\n"),
        ("crates/alpha/examples/ex2/inner.rs", "use crate::dd::Pair;\npub fn g() {}\n"),
    ] {
        std::fs::create_dir_all(p.join(f).parent().unwrap()).unwrap();
        std::fs::write(p.join(f), t).unwrap();
    }
    let members = vec![
        // alpha depends on beta and delta (naming only beta); neither on gamma.
        SynMember { dir: "crates/alpha".into(), lib_names: vec!["alpha".into()], deps: vec![1, 3], roots: Vec::new() },
        SynMember { dir: "crates/beta".into(), lib_names: vec!["beta".into()], deps: Vec::new(), roots: Vec::new() },
        SynMember { dir: "crates/gamma".into(), lib_names: vec!["gamma".into()], deps: Vec::new(), roots: Vec::new() },
        SynMember { dir: "crates/delta".into(), lib_names: vec!["delta".into()], deps: Vec::new(), roots: Vec::new() },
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
    assert_eq!(r.declarations(), 55);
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
    // A call of a `let`-bound closure is that binding, not the function of
    // the same name.
    assert_eq!(ask(&mut r, root, "    local_fn(1);", "local_fn"), Some((lib.clone(), line_of(ALPHA_LIB, "let local_fn"))));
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
/// its type, a module path by its module (a re-export inside an inline
/// `pub mod prelude { .. }` followed), a bare name by uniqueness (the
/// caller's own crate first, below the root module the one of the
/// caller's compilation (library or binary), a file another crate holds
/// that the caller's `#[path]`-mounts, a type by a name it is
/// re-exported under, a bare type through the caller file's own `use` of
/// it, then the one crate the
/// caller's file names among several exporting it), and answers outside
/// for a type the
/// workspace does not declare the method on, an unreachable crate, and a
/// std name. `mir_caller` places an impl's method by the `<impl at
/// file:line>` header, a closure in its function, and a free function.
///
/// Result (2026-12-07): passes.
#[test]
fn compiler_paths_are_placed_where_the_compiler_meant() {
    let p = mir_path("<<A as IntoIterator>::IntoIter as Iterator>::zip::<B>");
    assert_eq!((p.self_ty.as_deref(), p.trait_name.as_deref(), p.name.as_str()), (Some("IntoIter"), Some("Iterator"), "zip"));
    let p = mir_path("fv_matrix::FvMatrix::solve_gamg_inner::<impl Into<String>>");
    assert_eq!((p.segs.clone(), p.name.as_str(), p.self_ty.clone()), (vec!["fv_matrix".to_string(), "FvMatrix".to_string()], "solve_gamg_inner", None));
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
    // Through the `use` inside an inline `pub mod prelude { .. }`.
    assert_eq!(r.mir_callee(lib, "beta::prelude::scale"), at("crates/beta/src/shared.rs", BETA_SHARED, "fn scale"));
    // A bare name of a function below the root: the one of the caller's
    // compilation (the library's, not the binary's), callee and header.
    assert_eq!(r.mir_callee(lib, "solo"), at("crates/alpha/src/geo.rs", ALPHA_GEO, "fn solo"));
    assert_eq!(r.mir_caller(lib, "solo"), at("crates/alpha/src/geo.rs", ALPHA_GEO, "fn solo"));
    assert_eq!(r.mir_callee("crates/alpha/src/bin/tool.rs", "solo"), at("crates/alpha/src/bin/tool.rs", ALPHA_BIN, "fn solo"));
    // A binary's function is never placed on its library's function of
    // the same path (GitHub #2073): the binary's compilation has no
    // `geo::area` of its own here, so its header is outside, not the
    // library's; the library's own header is still placed.
    let bin = "crates/alpha/src/bin/tool.rs";
    assert_eq!(r.mir_caller(bin, "solo"), at(bin, ALPHA_BIN, "fn solo"));
    assert_eq!(r.mir_caller(bin, "geo::area"), MirTarget::Outside);
    assert_eq!(r.mir_caller(lib, "geo::area"), at("crates/alpha/src/geo.rs", ALPHA_GEO, "fn area"));
    assert_eq!((bin_of("crates/a/src/bin/t/main.rs"), bin_of("crates/a/src/bin/t/headless.rs"), bin_of("crates/a/src/bin/t.rs"), bin_of("crates/a/src/lib.rs")), (Some("t"), Some("t"), Some("t"), None));
    // A function of a file another crate's folder holds, mounted by
    // alpha with `#[path]`: alpha's, by its module path or bare.
    let far = MirTarget::Here("crates/beta/extra/far.rs".to_string(), 1);
    assert_eq!(r.mir_callee(lib, "geo::far::faraway"), far);
    assert_eq!(r.mir_callee(lib, "faraway"), far);
    // A module of alpha's named `core` is alpha's, not std's, where alpha
    // declares the function; std's `core::..` stays outside.
    assert_eq!(r.mir_callee(lib, "core::innermost"), at("crates/alpha/src/geo.rs", ALPHA_GEO, "pub fn innermost"));
    assert_eq!(r.mir_callee(lib, "core::Bx::go"), at("crates/alpha/src/geo.rs", ALPHA_GEO, "pub fn go"));
    assert_eq!(r.mir_callee(lib, "core::panicking::panic"), MirTarget::Outside);
    // Never reachable: a library's `cfg(test)` item from an integration
    // test, a test folder the test does not declare, another crate's binary.
    assert_eq!(r.mir_callee("crates/beta/tests/t.rs", "only_in_tests"), MirTarget::Outside);
    assert_eq!(r.mir_callee("crates/beta/tests/t.rs", "helper_extra"), MirTarget::Outside);
    assert_eq!(r.mir_callee(lib, "dtool_only"), MirTarget::Outside);
    // A bare name two named crates export: the one the file's own written
    // path (`delta::spread()`) reaches.
    assert_eq!(r.mir_callee("crates/alpha/src/wp.rs", "spread"), MirTarget::Here("crates/delta/src/lib.rs".to_string(), 1));
    assert_eq!(
        call_paths_of("fn f() {\n    a::b::<T>::c(1);\n    x::y::<u8>(2);\n    // z::w(3);\n    let s = \"q::r(\";\n    plain(4);\n}\n"),
        vec![vec!["a".to_string(), "b".to_string(), "c".to_string()], vec!["x".to_string(), "y".to_string()]]
    );
    // A bare type the caller's file imports: the imported one, also
    // through an alias the target's root declares (`use delta as dd;`).
    let delta_mate = MirTarget::Here("crates/delta/src/lib.rs".to_string(), line_of(DELTA_LIB, "    pub fn mate") + 1);
    assert_eq!(r.mir_callee("crates/alpha/src/imp.rs", "Pair::mate"), delta_mate);
    assert_eq!(r.mir_callee("crates/alpha/examples/ex2/inner.rs", "Pair::mate"), delta_mate);
    // A type printed with no module that two dependencies declare: the
    // one in the crate alpha's file names.
    assert_eq!(r.mir_callee(lib, "Pair::mate"), at("crates/beta/src/lib.rs", BETA_LIB, "    pub fn mate"));
    // A path through the library's name is the library's, not the
    // example's module of the same name.
    assert_eq!(r.mir_callee("crates/alpha/examples/ex.rs", "alpha::geo::perimeter"), at("crates/alpha/src/geo.rs", ALPHA_GEO, "fn perimeter"));
    // `three::<impl two::Rec>::assoc`: the impl written in `three`.
    let three = line_of(BETA_LIB, "    impl super::two::Rec") + 2;
    assert_eq!(r.mir_callee(lib, "beta::three::<impl beta::two::Rec>::assoc"), MirTarget::Here("crates/beta/src/lib.rs".to_string(), three));
    // Two traits named `Wi`: the impl in the named trait's module.
    let tb = BETA_LIB.lines().enumerate().filter(|(_, l)| l.trim() == "fn wi(&self) {}").map(|(i, _)| i as u32 + 1).last().unwrap();
    assert_eq!(r.mir_callee(lib, "<beta::View as beta::tb::Wi>::wi"), MirTarget::Here("crates/beta/src/lib.rs".to_string(), tb));
    // One trait, one impl writing its path and one importing it: the
    // self type's module decides (`D1` is in `td`).
    let td = BETA_LIB.lines().enumerate().filter(|(_, l)| l.trim() == "fn so(&self) {}").map(|(i, _)| i as u32 + 1).next().unwrap();
    assert_eq!(r.mir_callee(lib, "<beta::td::D1 as beta::tc::Solo>::so"), MirTarget::Here("crates/beta/src/lib.rs".to_string(), td));
    // A method of a type a private module holds and the crate re-exports is
    // visible with it: beta's (named), not delta's.
    assert_eq!(r.mir_callee(lib, "Hid::make"), at("crates/beta/src/lib.rs", BETA_LIB, "        pub fn make"));
    // A shard compiled for wasm is placed with wasm's cfg: of a method's
    // two cfg alternatives, the one that target compiles.
    let mut r = r;
    r.set_host_cfg("target_arch=\"x86_64\"\nunix\n");
    r.set_target_cfg("wasm32-unknown-unknown", "target_arch=\"wasm32\"\ntarget_family=\"wasm\"\n");
    let geo = "crates/alpha/src/geo.rs";
    let win = line_of(ALPHA_GEO, "impl Win") + 1;
    let header = format!("<impl at {geo}:{win}:1: {win}:9>::open");
    let opens: Vec<u32> = ALPHA_GEO.lines().enumerate().filter(|(_, l)| l.trim() == "pub fn open(&self) {}").map(|(i, _)| i as u32 + 1).collect();
    assert_eq!(r.mir_caller(lib, &header), MirTarget::Here(geo.to_string(), opens[1]));
    // A call of it likewise: the alternative its compilation builds.
    assert_eq!(r.mir_callee(lib, "geo::Win::open"), MirTarget::Here(geo.to_string(), opens[1]));
    r.set_active_target("wasm32-unknown-unknown");
    assert_eq!(r.mir_caller(lib, &header), MirTarget::Here(geo.to_string(), opens[0]));
    assert_eq!(r.mir_callee(lib, "geo::Win::open"), MirTarget::Here(geo.to_string(), opens[0]));
    r.set_active_target("");
    // The all-features pass's `cfg(feature)` alternative from its shards,
    // the default build's from the default shards.
    r.set_crate_cfg(lib, "", "", &["feature=\"std\"".to_string()]);
    r.set_crate_cfg(lib, "features", "", &["feature=\"std\"".to_string(), "feature=\"gpu\"".to_string()]);
    let runs: Vec<u32> = ALPHA_GEO.lines().enumerate().filter(|(_, l)| l.trim() == "pub fn run(&self) {}").map(|(i, _)| i as u32 + 1).collect();
    assert_eq!(r.mir_callee(lib, "geo::Gp::run"), MirTarget::Here(geo.to_string(), runs[1]));
    r.set_active_pass("features");
    assert_eq!(r.mir_callee(lib, "geo::Gp::run"), MirTarget::Here(geo.to_string(), runs[0]));
    r.set_active_pass("");
    // A compilation that cannot load beta (its `--extern`s lack it, as a
    // wasm build lacks a host-only dependency) never places a call there.
    r.set_active_deps(Some(std::collections::HashSet::new()));
    assert_eq!(r.mir_callee(lib, "beta::shared::scale"), MirTarget::Outside);
    r.set_active_deps(None);
    assert_eq!(r.mir_callee(lib, "beta::shared::scale"), at("crates/beta/src/shared.rs", BETA_SHARED, "fn scale"));
    // A type re-exported under another name is printed by it.
    assert_eq!(r.mir_callee(lib, "beta::Shown::render"), at("crates/beta/src/lib.rs", BETA_LIB, "    pub fn render"));
    // `fn shared` beside `pub mod shared;` does not hide the module: its
    // `scale` is exported, so a bare `scale` is it.
    assert_eq!(r.mir_callee(lib, "scale"), at("crates/beta/src/shared.rs", BETA_SHARED, "fn scale"));
    // A generic argument holding a function pointer type is one argument.
    assert_eq!(type_args("Op::<for<'a, 'b> fn(&'a [f64], &'b mut [f64]) {quadratic}>").len(), 1);
    // A bare name two dependencies export: the crate alpha's file names
    // is the one rustc loaded, so the one it meant.
    assert_eq!(r.mir_callee(lib, "spread"), at("crates/beta/src/lib.rs", BETA_LIB, "pub fn spread"));
    assert_eq!(r.mir_callee(lib, "Vec::<u8>::new"), MirTarget::Outside);
    assert_eq!(r.mir_callee(lib, "gamma_only"), MirTarget::Outside);
    assert_eq!(r.mir_callee(lib, "Option::<u8>::map::<u8, fn(u8) -> u8 {helper}>"), MirTarget::Outside);
    let impl_line = line_of(ALPHA_LIB, "impl Grid") + 1;
    assert_eq!(r.mir_caller(lib, &format!("<impl at {lib}:{impl_line}:1: {impl_line}:10>::cells")), at(lib, ALPHA_LIB, "fn cells"));
    assert_eq!(r.mir_caller(lib, "caller::{closure#0}"), at(lib, ALPHA_LIB, "pub fn caller"));
    // An impl inside a method: the innermost impl holds the method.
    let outer = format!("<impl at {lib}:{impl_line}:1: {impl_line}:10>::cells::<impl at {lib}:{}:1: {}:10>::twice_cells", impl_line + 1, impl_line + 1);
    assert_eq!(r.mir_caller(lib, &outer), at(lib, ALPHA_LIB, "fn twice_cells"));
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

/// Methodology (GitHub #2065): the readers the compiler-path placement
/// rests on, each on hand-written input. `eval_cfg` against a Linux host's
/// `rustc --print cfg`: `target_arch = "wasm32"` and `target_os =
/// "android"` false, `unix` true, `not(..)`/`all(..)`/`any(..)` combined,
/// `feature = ..` undecided. `type_aliases` and `glob_reexports` read their
/// declarations; `type_args` and `impl_fits` keep `<&f64 as Div<f64>>` off
/// `impl Div<Tensor> for f64` and on `impl Div<f64> for &f64`, and let an
/// impl's own parameter fit any argument. `file_module` maps files to
/// module paths, `path_modules` follows `#[path]` mounts, `cfgs_above` and
/// `wasm_only` read a declaration's attributes, `shared_target_module`
/// tells `tests/common/mod.rs` from a target's own folder.
///
/// Result (2026-12-07): passes.
#[test]
fn the_readers_behind_compiler_placement() {
    let host: std::collections::HashSet<String> = ["unix", "target_os=\"linux\"", "target_arch=\"x86_64\"", "target_family=\"unix\""].iter().map(|s| s.to_string()).collect();
    assert_eq!(eval_cfg("target_arch = \"wasm32\"", &host), Some(false));
    assert_eq!(eval_cfg("all(not(target_os = \"android\"), not(target_arch = \"wasm32\"))", &host), Some(true));
    assert_eq!(eval_cfg("any(windows, unix)", &host), Some(true));
    assert_eq!(eval_cfg("feature = \"gui\"", &host), None);
    assert_eq!(eval_cfg("all(unix, feature = \"gui\")", &host), None);
    assert_eq!(eval_cfg("all(windows, feature = \"gui\")", &host), Some(false));
    let mut with = host.clone();
    with.insert("feature=\"std\"".to_string());
    assert_eq!(eval_cfg_with_features("all(feature = \"std\", not(target_os = \"android\"))", &with), Some(true));
    assert_eq!(eval_cfg_with_features("any(target_os = \"android\", not(feature = \"std\"))", &with), Some(false));
    assert_eq!(eval_cfg_with_features("feature = \"gui\"", &with), Some(false));
    assert_eq!(type_aliases("pub type VolScalarField = VolField<f64>;\ntype X<T> = crate::a::Y<T>;\n"), vec![("VolScalarField".to_string(), "VolField".to_string()), ("X".to_string(), "Y".to_string())]);
    assert_eq!(glob_reexports("pub use nee_soon::mc_rungs::*;\nuse a::*;\n"), vec![vec!["nee_soon".to_string(), "mc_rungs".to_string()]]);
    assert_eq!(type_args("Div<f64>"), vec!["f64".to_string()]);
    assert_eq!(type_args("Mul<&'a crate::v::Vec3<T>, f64>"), vec!["&Vec3".to_string(), "f64".to_string()]);
    assert!(!impl_fits(Some("&f64"), Some("Div<f64>"), "impl Div<Tensor> for f64"));
    assert!(!impl_fits(Some("&f64"), Some("Div<f64>"), "impl Div<f64> for f64"));
    assert!(impl_fits(Some("&f64"), Some("Div<f64>"), "impl Div<f64> for &f64"));
    assert!(impl_fits(Some("Vec3"), Some("Mul<f64>"), "impl<T> Mul<T> for Vec3"));
    assert!(impl_fits(None, None, "impl Grid"));
    // A left-out default argument is the self type, compared one level down.
    assert!(impl_fits(Some("Field<f64>"), Some("std::ops::Mul"), "impl Mul for Field<f64>"));
    assert!(!impl_fits(Some("Field<f64>"), Some("std::ops::Mul"), "impl Mul<Field<Vector3>> for Field<f64>"));
    // An alias the impl writes, with the alias test.
    assert!(!impl_fits(Some("SurfaceField<f64>"), Some("Mul"), "impl Mul for SurfaceScalarField"));
    assert!(impl_fits_with(Some("SurfaceField<f64>"), Some("Mul"), "impl Mul for SurfaceScalarField", |p, w| p == "SurfaceField" && w == "SurfaceScalarField"));
    assert_eq!(file_module("crates/a/src/geo/shapes.rs", "crates/a"), vec!["geo".to_string(), "shapes".to_string()]);
    assert_eq!(file_module("crates/a/src/geo/mod.rs", "crates/a"), vec!["geo".to_string()]);
    assert!(file_module("crates/a/src/bin/tool.rs", "crates/a").is_empty());
    assert!(file_module("crates/a/tests/t.rs", "crates/a").is_empty());
    assert_eq!(file_module("crates/a/tests/common/mod.rs", "crates/a"), vec!["common".to_string()]);
    assert_eq!(file_module("crates/a/examples/big/ui.rs", "crates/a"), vec!["ui".to_string()]);
    let texts = vec![
        ("crates/a/src/stamping/org.rs".to_string(), "pub fn f() {}\n#[cfg(test)]\n#[path = \"org_tests.rs\"]\nmod tests;\n".to_string()),
        ("crates/a/src/stamping/org_tests.rs".to_string(), "fn t() {}\n".to_string()),
    ];
    let m = path_modules(&texts, "crates/a", &[]);
    assert_eq!(m.get("crates/a/src/stamping/org_tests.rs"), Some(&vec!["stamping".to_string(), "org".to_string(), "tests".to_string()]));
    // One file mounted under two names (directly as `layer_model`, and as
    // `layer` inside a mounted `bed`): both paths.
    let texts = vec![
        ("crates/a/examples/one.rs".to_string(), "#[path = \"common/layer.rs\"]\nmod layer_model;\n".to_string()),
        ("crates/a/examples/two.rs".to_string(), "#[path = \"common/bed.rs\"]\nmod bed;\n".to_string()),
        ("crates/a/examples/common/bed.rs".to_string(), "#[path = \"layer.rs\"]\npub mod layer;\n".to_string()),
        ("crates/a/examples/common/layer.rs".to_string(), "pub fn tile() {}\n".to_string()),
    ];
    let all = path_modules_all(&texts, "crates/a", &[]);
    let mut got = all.get("crates/a/examples/common/layer.rs").cloned().unwrap_or_default();
    got.sort();
    assert_eq!(got, vec![vec!["bed".to_string(), "layer".to_string()], vec!["layer_model".to_string()]]);
    let lines: Vec<String> = "/// doc\n#[cfg(target_arch = \"wasm32\")]\n#[inline]\nfn main() {}\n#[cfg(not(target_arch = \"wasm32\"))]\nfn main() {}\n".lines().map(str::to_string).collect();
    assert_eq!(cfgs_above(&lines, 3), vec!["target_arch = \"wasm32\"".to_string()]);
    assert!(wasm_only(&lines, 3));
    assert!(!wasm_only(&lines, 5));
    let (_d, r) = workspace();
    assert_eq!(r.shared_target_module("crates/alpha/tests/common/mod.rs", "crates/alpha"), Some("tests".to_string()));
    assert_eq!(r.shared_target_module("crates/alpha/tests/t.rs", "crates/alpha"), None);
    assert_eq!(r.shared_target_module("crates/alpha/src/lib.rs", "crates/alpha"), None);
}

/// Methodology (GitHub #2065): visibility and mounts, on a hand-written
/// crate. `private_modules` lists `mod gui;` (not `pub mod geo;`) and each
/// function's name (its nested items are private); `reexports` reads a
/// multi-line `pub use gui::{selector,\n theme};` and a glob `pub use
/// geo::*;`, and ignores `pub(crate) use`; `mount_origins` resolves a
/// `#[path]` against the mounting file's folder.
///
/// Result (2026-12-07): passes.
#[test]
fn visibility_and_mounts_are_read_from_the_source() {
    let texts = vec![
        (
            "crates/a/src/lib.rs".to_string(),
            "mod gui;\npub mod geo;\npub use gui::{selector,\n    theme};\npub use geo::*;\npub(crate) use gui::hidden;\npub fn top() {\n    fn inner() {}\n}\n".to_string(),
        ),
        ("crates/a/tests/main_test.rs".to_string(), "#[path = \"helpers/rows.rs\"]\nmod rows;\n".to_string()),
    ];
    let mounted = HashMap::new();
    let private = private_modules(&texts, "crates/a", &[], &mounted);
    assert!(private.contains(&(Vec::new(), "gui".to_string())));
    assert!(!private.contains(&(Vec::new(), "geo".to_string())));
    assert!(private.contains(&(Vec::new(), "top".to_string())));
    let (names, globs) = reexports(&texts, "crates/a", &[], &mounted);
    let roots = vec!["crates/a/src/lib.rs".to_string(), "crates/a/tests/t.rs".to_string(), "crates/a/tutorials/cavity.rs".to_string()];
    assert!(module_of_file("crates/a/tutorials/cavity.rs", "crates/a", &roots).is_empty());
    assert_eq!(module_of_file("crates/a/tutorials/mesh/mod.rs", "crates/a", &roots), vec!["mesh".to_string()]);
    assert_eq!(module_of_file("crates/a/tests/common/mod.rs", "crates/a", &roots), vec!["common".to_string()]);
    assert_eq!(module_of_file("crates/a/src/geo/shapes.rs", "crates/a", &roots), vec!["geo".to_string(), "shapes".to_string()]);
    assert_eq!(module_of_file("crates/a/build.rs", "crates/a", &roots), file_module("crates/a/build.rs", "crates/a"));
    assert!(names.contains("selector") && names.contains("theme"));
    assert!(!names.contains("hidden"));
    assert_eq!(globs, vec![vec!["geo".to_string()]]);
    assert_eq!(mount_origins(&texts), vec![("crates/a/tests/helpers/rows.rs".to_string(), "crates/a/tests/main_test.rs".to_string())]);
}

/// Methodology (GitHub #2065): a declaration's `cfg` includes its
/// enclosing blocks' and its module's. `enclosing_block_cfgs` reads the
/// `cfg` on an inline `mod wasm { .. }` and on an `impl` block around a
/// function, and none outside them; `out_of_line_module_cfgs` reads
/// `#[cfg(feature = "gpu")] mod gpu;`, per target (two examples' root
/// `mod physics;` keep their own `cfg`).
///
/// Result (2026-12-07): passes.
#[test]
fn enclosing_modules_configure_their_functions() {
    let text = "#[cfg(target_arch = \"wasm32\")]\nmod wasm {\n    pub fn probe() {}\n}\n#[cfg(unix)]\nimpl Grid {\n    fn cells(&self) {}\n}\npub fn free() {}\n#[cfg(feature = \"gpu\")]\nmod gpu;\n";
    let ix = FileIndex::parse(text);
    assert_eq!(enclosing_block_cfgs(&ix, 2), vec!["target_arch = \"wasm32\"".to_string()]);
    assert_eq!(enclosing_block_cfgs(&ix, 6), vec!["unix".to_string()]);
    assert!(enclosing_block_cfgs(&ix, 8).is_empty());
    let cfgs = out_of_line_module_cfgs(&[("crates/a/src/lib.rs".to_string(), text.to_string())], "crates/a", &["crates/a/src/lib.rs".to_string()], &HashMap::new());
    assert_eq!(cfgs.get(&(None, Vec::new(), "gpu".to_string())), Some(&vec!["feature = \"gpu\"".to_string()]));
    // Two examples' root `mod physics;`: each keeps its own `cfg`.
    let texts = vec![
        ("crates/a/examples/one/main.rs".to_string(), "#[cfg(not(target_arch = \"wasm32\"))]\nmod physics;\n".to_string()),
        ("crates/a/examples/two/main.rs".to_string(), "#[cfg(unix)]\nmod physics;\n".to_string()),
    ];
    let cfgs = out_of_line_module_cfgs(&texts, "crates/a", &[], &HashMap::new());
    assert_eq!(cfgs.get(&(Some("examples/two".to_string()), Vec::new(), "physics".to_string())), Some(&vec!["unix".to_string()]));
}

/// Methodology (GitHub #2065): the type arguments of a printed path tell
/// two impls of one generic type apart. `segments_with_generics` keeps a
/// turbofish with its segment; `mir_path` keeps `VolField<f64>` as the
/// self type of `vol_field::VolField::<f64>::uniform`; `self_args_fit`
/// takes `impl VolScalarField` (an alias of `VolField<f64>`) and `impl<T>
/// VolField<T>`, and refuses `impl VolVectorField` (`VolField<Vector3>`).
///
/// Result (2026-12-07): passes.
#[test]
fn type_arguments_tell_impls_of_one_generic_type_apart() {
    assert_eq!(segments_with_generics("a::VolField::<f64>::new::<&str>"), vec!["a".to_string(), "VolField<f64>".to_string(), "new<&str>".to_string()]);
    let p = mir_path("vol_field::VolField::<f64>::uniform::<&str>");
    assert_eq!((p.self_full.as_deref(), p.name.as_str()), (Some("VolField<f64>"), "uniform"));
    let (_d, mut r) = workspace();
    r.alias_full.insert("VolScalarField".into(), vec!["VolField<f64>".into()]);
    r.alias_full.insert("VolVectorField".into(), vec!["VolField<Vector3>".into()]);
    assert!(r.self_args_fit(Some("VolField<f64>"), "impl VolScalarField"));
    assert!(!r.self_args_fit(Some("VolField<f64>"), "impl VolVectorField"));
    assert!(r.self_args_fit(Some("VolField<f64>"), "impl<T> VolField<T>"));
    assert!(r.self_args_fit(None, "impl VolVectorField"));
    assert!(r.self_args_fit(Some("Array2<f64>"), "impl<T: Num + Copy> Array2<T>"));
    assert_eq!(generic_params("<'a, T: Num + Copy, const N: usize> X"), vec!["T".to_string(), "N".to_string()]);
}

/// Methodology (GitHub #2065): `use` paths made absolute. In module `deck`
/// of crate `njoy`: `crate::a::f`, `self::run::f`, `super::x::f`, the
/// relative `run::run_deck` (2018: `self::run::run_deck`), and a path
/// starting with a workspace crate's name or std's, kept.
///
/// Result (2026-12-07): passes.
#[test]
fn use_paths_are_made_absolute_against_their_module() {
    let (_d, r) = workspace();
    let m = vec!["deck".to_string()];
    let lib = vec!["njoy".to_string()];
    assert_eq!(r.absolute_use_path("crate::a::f", &m, &lib), "njoy::a::f");
    assert_eq!(r.absolute_use_path("self::run::f", &m, &lib), "njoy::deck::run::f");
    assert_eq!(r.absolute_use_path("super::x::f", &m, &lib), "njoy::x::f");
    assert_eq!(r.absolute_use_path("run::run_deck", &m, &lib), "njoy::deck::run::run_deck");
    assert_eq!(r.absolute_use_path("beta::shared::scale", &m, &lib), "beta::shared::scale");
    assert_eq!(r.absolute_use_path("std::fmt::format", &m, &lib), "std::fmt::format");
}

/// Methodology (GitHub #2065): impls written through `use` renames, and a
/// workspace trait's only impl. In one crate: `impl RungTrait for Rung`
/// with `use crate::lesson::Rung as RungTrait;` is found for the printed
/// `<Rung as lesson::Rung>::name`; `<Quantity<f64> as AngleMath>::r_tan`
/// (a concrete type the workspace writes as an alias) goes to the one
/// `impl AngleMath for Angle`; a std trait's call (`<String as
/// Display>::fmt`) is not put on the workspace's one `impl Display`.
///
/// Result (2026-12-07): passes.
#[test]
fn renamed_traits_and_a_workspace_traits_only_impl_are_placed() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    let lib = "pub mod lesson;\nuse crate::lesson::Rung as RungTrait;\npub enum Rung { A }\nimpl RungTrait for Rung {\n    fn name(&self) -> u8 { 1 }\n}\npub trait AngleMath {\n    fn r_tan(self) -> f64;\n}\npub struct Angle;\nimpl AngleMath for Angle {\n    fn r_tan(self) -> f64 { 0.0 }\n}\npub struct Shown;\nimpl std::fmt::Display for Shown {\n    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { Ok(()) }\n}\n";
    let lesson = "pub trait Rung {\n    fn name(&self) -> u8;\n}\n";
    std::fs::create_dir_all(p.join("crates/a/src")).unwrap();
    std::fs::write(p.join("crates/a/src/lib.rs"), lib).unwrap();
    std::fs::write(p.join("crates/a/src/lesson.rs"), lesson).unwrap();
    let members = vec![SynMember { dir: "crates/a".into(), lib_names: vec!["a".into()], deps: Vec::new(), roots: vec!["crates/a/src/lib.rs".into()] }];
    let r = SynResolver::new(p, members);
    let file = "crates/a/src/lib.rs";
    let at = |needle: &str| MirTarget::Here(file.to_string(), line_of(lib, needle) + 1);
    assert_eq!(r.mir_callee(file, "<Rung as lesson::Rung>::name"), at("fn name"));
    assert_eq!(r.mir_callee(file, "<Quantity<f64> as AngleMath>::r_tan"), at("fn r_tan(self) -> f64 { 0.0 }"));
    assert_ne!(r.mir_callee(file, "<String as std::fmt::Display>::fmt"), at("fn fmt"));
}


/// Methodology (GitHub #2071 item 1): `use_target` on every kind of `use`
/// line a find-references needs, on a two-crate fixture (`a` depends on
/// `b`), each answer as a reader of the files would place it:
/// - `use crate::geo::area;`: `area` is `geo.rs`'s; `geo` (a module) and
///   `crate` answer nothing;
/// - `use b::tools::{one, two as second};`: `one`, `two` and the alias
///   `second` are `tools.rs`'s, across the crate boundary;
/// - `pub use b::deep;`: b's `pub use inner::deep` is followed to
///   `inner.rs`;
/// - in an inline `pub mod prelude { pub use super::geo::area as region; }`:
///   `super` is taken from the inline module, so `area` and `region` are
///   `geo.rs`'s;
/// - `use std::fmt::Debug;` and a position on no `use` line: nothing.
///
/// Prediction (before the first run, 2026-12-09): all pass.
///
/// Result (2026-12-09): passes.
#[test]
fn a_use_path_resolves_to_the_function_it_names() {
    let d = match tempfile::tempdir() {
        Ok(d) => d,
        Err(e) => panic!("a tempdir is needed for the fixture: {e}"),
    };
    let a_lib = "mod geo;\nuse crate::geo::area;\nuse b::tools::{one, two as second};\npub use b::deep;\npub mod prelude {\n    pub use super::geo::area as region;\n}\nuse std::fmt::Debug;\npub fn caller() {}\n";
    for (f, t) in [
        ("crates/a/src/lib.rs", a_lib),
        ("crates/a/src/geo.rs", "pub fn area() {}\n"),
        ("crates/b/src/lib.rs", "mod inner;\npub use inner::deep;\npub mod tools;\n"),
        ("crates/b/src/inner.rs", "pub fn deep() {}\n"),
        ("crates/b/src/tools.rs", "pub fn one() {}\npub fn two() {}\n"),
    ] {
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
    let members = vec![
        SynMember { dir: "crates/a".into(), lib_names: vec!["a".into()], deps: vec![1], roots: Vec::new() },
        SynMember { dir: "crates/b".into(), lib_names: vec!["b".into()], deps: Vec::new(), roots: Vec::new() },
    ];
    let r = SynResolver::new(d.path(), members);
    // The answer at the `nth` occurrence of `token` on a's line holding `marker`.
    let at = |marker: &str, token: &str, nth: usize| -> Vec<(String, u32)> {
        let (l, text) = match a_lib.lines().enumerate().find(|(_, t)| t.contains(marker)) {
            Some(x) => x,
            None => panic!("no line holds {marker}"),
        };
        let c = match text.match_indices(token).nth(nth) {
            Some((i, _)) => i,
            None => panic!("{token} is not on line {l}"),
        };
        r.use_target("crates/a/src/lib.rs", l as u32, c as u32)
    };
    let geo = vec![("crates/a/src/geo.rs".to_string(), 1)];
    assert_eq!(at("use crate::geo::area", "area", 0), geo);
    assert!(at("use crate::geo::area", "geo", 0).is_empty(), "a module segment names no function");
    assert!(at("use crate::geo::area", "crate", 0).is_empty());
    assert_eq!(at("tools::{one", "one", 0), vec![("crates/b/src/tools.rs".to_string(), 1)]);
    assert_eq!(at("tools::{one", "two", 0), vec![("crates/b/src/tools.rs".to_string(), 2)]);
    assert_eq!(at("tools::{one", "second", 0), vec![("crates/b/src/tools.rs".to_string(), 2)]);
    assert!(at("tools::{one", "tools", 0).is_empty());
    assert_eq!(at("pub use b::deep", "deep", 0), vec![("crates/b/src/inner.rs".to_string(), 1)]);
    assert_eq!(at("super::geo::area", "area", 0), geo);
    assert_eq!(at("super::geo::area", "region", 0), geo);
    assert!(at("std::fmt::Debug", "Debug", 0).is_empty());
    assert!(at("pub fn caller", "caller", 0).is_empty(), "not a use line");
}

/// Methodology (GitHub #2070): a call site is answered from the compiler's
/// callees only when the compiler's calls of its name settle it. Fixture:
/// one crate with `Field::{as_slice, new}`, and the calls rustc would
/// record for three functions (written by hand, as `edges_of_shards`
/// records them):
/// - `vol` calls `v.as_slice()` on a `Vec` and `f.as_slice()` on a `Field`,
///   `Vec::<u8>::new()`, `Vec::new()` and `Field::new()`: one `as_slice`
///   and two `new` went to std, one of each to `Field`. Before, both
///   `as_slice` lines were `Field::as_slice`. Now the two method sites are
///   unresolved (which is which is not known); `Vec::new()` is outside and
///   `Field::new()` is `Field::new`, by their written types.
///   `Vec::<u8>::new()` is unresolved, not outside: `qualifier` stops at
///   a turbofish's `>`, so its type is not read.
/// - `only` calls `f.as_slice()` once, compiled once: still `Field`'s.
/// - `two` writes `f.as_slice()` twice, compiled once (one in configured-out
///   code): both unresolved.
///
/// `count_call_sites` counts calls, turbofish calls and spaced calls, not a
/// declaration, a macro or a longer name; `compiler_decides` needs one
/// placement holding at least as many calls as sites.
///
/// Prediction (before the first run, 2026-12-09): passes, with
/// `Vec::<u8>::new()` outside.
///
/// Result (2026-12-09): it was unresolved (the turbofish, above); the
/// test now holds that and adds the plain `Vec::new()`, which is outside.
/// Passes.
#[test]
fn a_call_site_is_answered_from_the_compiler_only_when_its_calls_settle_it() {
    assert_eq!(count_call_sites(["a.f(1); b.f::<Vec<u8>>(2); fn f() {} f!(x); xf(1); f (3)"].into_iter(), "f"), 3);
    let mut calls = BTreeMap::new();
    calls.insert("a.rs:3".to_string(), 2u32);
    assert!(compiler_decides(&calls, "a.rs:3", 2));
    assert!(!compiler_decides(&calls, "a.rs:3", 3), "more sites than compiled calls");
    calls.insert(String::new(), 1);
    assert!(!compiler_decides(&calls, "a.rs:3", 1), "a std call of the same name");

    let d = match tempfile::tempdir() {
        Ok(d) => d,
        Err(e) => panic!("a tempdir is needed for the fixture: {e}"),
    };
    let lib = "pub struct Field;\nimpl Field {\n    pub fn as_slice(&self) -> u8 { 0 }\n    pub fn new() -> Field { Field }\n}\npub fn vol(f: &Field, v: &Vec<f64>) {\n    let a = v.as_slice();\n    let b = f.as_slice();\n    let x = Vec::<u8>::new();\n    let z = Vec::new();\n    let y = Field::new();\n}\npub fn only(f: &Field) -> u8 {\n    f.as_slice()\n}\npub fn two(f: &Field) {\n    let a = f.as_slice();\n    let b = f.as_slice();\n}\n";
    let rel = "crates/a/src/lib.rs";
    match std::fs::create_dir_all(d.path().join("crates/a/src")) {
        Ok(()) => {}
        Err(e) => panic!("{e}"),
    }
    match std::fs::write(d.path().join(rel), lib) {
        Ok(()) => {}
        Err(e) => panic!("{e}"),
    }
    let mut r = SynResolver::new(d.path(), vec![SynMember { dir: "crates/a".into(), lib_names: vec!["a".into()], deps: Vec::new(), roots: Vec::new() }]);
    let line1 = |needle: &str| line_of(lib, needle) + 1;
    let as_slice = (rel.to_string(), line1("fn as_slice"));
    let new = (rel.to_string(), line1("fn new"));
    let key = |t: &(String, u32)| format!("{}:{}", t.0, t.1);
    let mut table = HashMap::new();
    let mut names: crate::commands::mir_calls::CallNames = HashMap::new();
    let mut record = |caller: u32, callees: &[&(String, u32)], name_counts: &[(&str, &str, u32)]| {
        table.insert((rel.to_string(), caller), callees.iter().map(|c| (*c).clone()).collect::<BTreeSet<_>>());
        let at = names.entry((rel.to_string(), caller)).or_default();
        for (name, place, n) in name_counts {
            at.entry(name.to_string()).or_default().insert(place.to_string(), *n);
        }
    };
    let (ka, kn) = (key(&as_slice), key(&new));
    record(line1("pub fn vol"), &[&as_slice, &new], &[("as_slice", "", 1), ("as_slice", &ka, 1), ("new", "", 2), ("new", &kn, 1)]);
    record(line1("pub fn only"), &[&as_slice], &[("as_slice", &ka, 1)]);
    record(line1("pub fn two"), &[&as_slice], &[("as_slice", &ka, 1)]);
    r.set_mir(table);
    r.set_mir_names(names);
    let file = d.path().join(rel);
    let ask_at = |r: &mut SynResolver, caller: &str, marker: &str, token: &str, nth: usize| -> Vec<(String, u32)> {
        r.set_mir_caller(rel, line1(caller));
        let (l, text) = match lib.lines().enumerate().filter(|(_, t)| t.contains(marker)).nth(nth) {
            Some(x) => x,
            None => panic!("no line holds {marker}"),
        };
        let c = match text.find(token) {
            Some(c) => c as u32,
            None => panic!("{token} not on its line"),
        };
        let sites = r.definitions(&file, &[[l as u32, c]]).pop().unwrap_or_default();
        sites
            .into_iter()
            .map(|(p, line, _)| match p.strip_prefix(d.path()) {
                Ok(x) => (x.to_string_lossy().replace('\\', "/"), line),
                Err(_) => ("<outside>".to_string(), 0),
            })
            .collect()
    };
    let field = |needle: &str| vec![(rel.to_string(), line_of(lib, needle))];
    assert!(ask_at(&mut r, "pub fn vol", "v.as_slice()", "as_slice", 0).is_empty(), "the Vec line is not Field's");
    assert!(ask_at(&mut r, "pub fn vol", "f.as_slice()", "as_slice", 0).is_empty(), "nor, unsettled, the Field line");
    assert!(ask_at(&mut r, "pub fn vol", "Vec::<u8>::new()", "new", 0).is_empty(), "a turbofish hides the type");
    assert_eq!(ask_at(&mut r, "pub fn vol", "Vec::new()", "new", 0), vec![("<outside>".to_string(), 0)]);
    assert_eq!(ask_at(&mut r, "pub fn vol", "Field::new()", "new", 0), field("fn new"));
    assert_eq!(ask_at(&mut r, "pub fn only", "    f.as_slice()", "as_slice", 0), field("fn as_slice"));
    assert!(ask_at(&mut r, "pub fn two", "let a = f.as_slice()", "as_slice", 0).is_empty());
    assert!(ask_at(&mut r, "pub fn two", "let b = f.as_slice()", "as_slice", 0).is_empty());
    assert_eq!(r.mir_mixed, 7);
}

/// Methodology (GitHub #2069): a std function printed bare
/// (`available_parallelism`) is not placed on a workspace stub of the same
/// name that this compilation configures out. Fixture: as
/// `outram-mc-libs/src/lib.rs`, a `mod thread` holding `pub(crate) use
/// std::thread::available_parallelism;` under `cfg(feature = "std")` and a
/// stub `fn available_parallelism` under `cfg(not(feature = "std"))`; the
/// crate compiled with `feature="std"` on a Linux host. Before, `own_free`
/// fell back to the stub when every candidate was configured out (5 such
/// edges in the workspace graph). Now the call is outside; with the
/// feature off, the stub is compiled and is the answer.
///
/// Prediction (before the first run, 2026-12-09): passes.
///
/// Result (2026-12-09): the first run failed in the test, not the code:
/// it turned the feature off on the same resolver, and `set_crate_cfg`
/// adds to a crate's set. With a fresh resolver for that half, passes.
#[test]
fn a_std_call_is_not_placed_on_a_configured_out_stub() {
    let d = match tempfile::tempdir() {
        Ok(d) => d,
        Err(e) => panic!("a tempdir is needed for the fixture: {e}"),
    };
    let lib = "pub(crate) mod thread {\n    #[cfg(feature = \"std\")]\n    pub(crate) use std::thread::available_parallelism;\n    #[cfg(not(feature = \"std\"))]\n    pub(crate) fn available_parallelism() -> usize {\n        1\n    }\n}\npub fn cores() -> usize {\n    0\n}\n";
    let rel = "crates/a/src/lib.rs";
    match std::fs::create_dir_all(d.path().join("crates/a/src")) {
        Ok(()) => {}
        Err(e) => panic!("{e}"),
    }
    match std::fs::write(d.path().join(rel), lib) {
        Ok(()) => {}
        Err(e) => panic!("{e}"),
    }
    let mut r = SynResolver::new(d.path(), vec![SynMember { dir: "crates/a".into(), lib_names: vec!["a".into()], deps: Vec::new(), roots: Vec::new() }]);
    r.set_host_cfg("target_arch=\"x86_64\"\nunix\n");
    r.set_crate_cfg(rel, "", "", &["feature=\"std\"".to_string()]);
    assert_eq!(r.mir_callee(rel, "available_parallelism"), MirTarget::Outside);
    // With the feature off (a fresh resolver: `set_crate_cfg` adds to a
    // crate's set), the stub is what is compiled.
    let mut r = SynResolver::new(d.path(), vec![SynMember { dir: "crates/a".into(), lib_names: vec!["a".into()], deps: Vec::new(), roots: Vec::new() }]);
    r.set_host_cfg("target_arch=\"x86_64\"\nunix\n");
    r.set_crate_cfg(rel, "", "", &[]);
    assert_eq!(r.mir_callee(rel, "available_parallelism"), MirTarget::Here(rel.to_string(), line_of(lib, "fn available_parallelism") + 1));
}
