//! # kovan-cli
//!
//! The **agent-facing** entry point to KOVAN. It exposes the knowledge-layer
//! operations as plain subcommands with line-oriented output, so a coding
//! agent (Claude Code and friends) can drive KOVAN deterministically and
//! parse the results. Humans get the richer `kovan-tui` instead, and the
//! GUI is `kovan` (see `src/bin/kovan.rs`).
//!
//! **Renamed from plain `kovan` to `kovan-cli` on 2026-08-21**, per the final
//! interface spec on GitHub issue #30: exactly three binaries — `kovan`
//! (GUI), `kovan-cli` (this one), `kovan-tui` (terminal UI). The `digitise`
//! subcommand below absorbed the standalone `kovan-digitise` binary the same
//! day, for the same reason.
//!
//! ```text
//! kovan-cli discover --root . --kind source
//! kovan-cli search   --path src/lib.rs --pattern "fn \w+"
//! kovan-cli search   --root . --kind source --pattern "fn \w+"
//! kovan-cli scan     --root . --lang rust
//! kovan-cli methods
//! kovan-cli symbols  . --lang rust
//! kovan-cli symbols  . --lang rust --markdown
//! kovan-cli summary  . --lang rust
//! kovan-cli gen root newton-raphson
//! kovan-cli lit import paper.pdf --json-out doc.json
//! kovan-cli lit bibtex doc.json
//! kovan-cli lit outline paper.pdf
//! kovan-cli zotero formats
//! kovan-cli zotero import ~/Zotero --to ~/my-kovan-folder --dry-run
//! kovan-cli zotero import library.bib --to ~/my-kovan-folder
//! kovan-cli zotero export --format ris --from ~/my-kovan-folder -o library.ris
//! kovan-cli zotero duplicates ~/my-kovan-folder
//! kovan-cli zotero search ~/my-kovan-folder "pebble bed"
//! kovan-cli setup --dry-run
//! kovan-cli digitise --image fig7.png --x-scale log --x-range 1,1e6 \
//!     --y-scale log --y-range 0.1,10 --figure "Fig. 7" --json fig7.json
//! kovan-cli cost src/lib.rs --by-line
//! kovan-cli outline src/lib.rs --lang rust
//! kovan-cli slice src/lib.rs 10 40
//! kovan-cli skill-gen --out kovan_skill.md
//! kovan-cli def foo --file src/lib.rs
//! kovan-cli sig foo --file src/lib.rs
//! kovan-cli refs foo --file src/lib.rs
//! kovan-cli code-walk --from crates/x/examples/demo.rs::main --to crates/x/src/geom.rs::Sphere::distance
//! kovan-cli code-walk --from crates/x/src/keff.rs::transport_history --depth 2 --format json
//! kovan-cli code-walk-check crates/x/docs/lessons --update
//! kovan-cli test -j 1 -p bishan        # partial; the full suite is `kovan-cli test`
//! kovan-cli lsp-daemon-stop --root .
//! kovan-cli project regen /path/to/my-kovan-folder
//! kovan-cli review justify crates/x/src/lib.rs::f --verdict ok --evidence "kovan-cli test: 3 passed"
//! kovan-cli review justifications f
//! ```
//!
//! `discover`, `search`, `scan`, and `methods` wrap `kovan-discovery` and
//! `kovan-codegen`'s catalogue directly. `symbols`/`summary` wrap
//! `kovan-semantics`'s ripgrep-first extractor. `lit` wraps `kovan-literature`'s
//! PDF → Markdown → `KovanDocument` → BibTeX pipeline. `zotero` wraps
//! [`kovan::zotero`] — Zotero import into a Kovan folder and export to every
//! ported Zotero translator (GitHub #752, see `commands::zotero`). `gen` wraps
//! `kovan-codegen::generate`; entries not yet backed by a template report
//! `CodegenError::Unimplemented` as a CLI error (see `kovan-cli methods` for
//! which ones those are). `digitise` wraps
//! [`kovan::digitiser::frontend::AutoArgs`] — the fully automatic graph
//! digitiser pipeline (image in, provenance-carrying data points out, always
//! `UNREVIEWED`); human verification is `kovan-tui`'s Digitiser tab's job.
//! `setup` is a standalone, explicit, online, desktop-scope convenience — see
//! `commands::setup` — that installs a curated list of external CLI tools via
//! `cargo install`; nothing else in this crate calls it or depends on it
//! running. `cost`/`outline`/`slice`/`skill-gen` are GitHub issue #32's
//! token-savings commands — `cost` wraps `kopitiam-tokenizer` directly
//! (a real dependency, not a port — see `commands::cost`), `outline` reuses
//! `kovan-semantics`'s ripgrep-first extractor on one file, `slice` is a
//! plain line-range read, and `skill-gen` writes a Claude Code Skill-format
//! Markdown file describing all of the above for an agent to read.
//! `def`/`sig`/`refs` are that same issue's follow-up — rust-analyzer-backed
//! semantic queries wired directly to `kopitiam-semantic`'s
//! `RustAnalyzerSession` (see `commands::semq`); they need `rust-analyzer` on
//! `PATH`. ~~`callers`/`callees`/`impls` are deliberately not implemented yet
//! (`op-l3uz`).~~ **CORRECTED 2026-10-04**: callees now exist as `code-walk`
//! (GitHub issue #523; concept paths and exhaustive call trees, see
//! `commands::code_walk`), with `code-walk-check` as the lessons' staleness
//! gate; `callers` and `impls` are still not implemented. `project regen` wraps [`kovan::project::regenerate_and_write`]
//! — the "kovan folder" `kovan.toml` index generator (GitHub issue #30's
//! project-folder format, op-63u0's design, op-b1y5's implementation); the
//! file is always fully regenerated, never hand-merged — see that module's
//! docs for why.
//!
//! See each `commands::*` submodule for the implementation of one subcommand
//! (or command group) at a time — this file is only the `clap` surface and
//! dispatcher.

use std::path::PathBuf;

use clap::{Parser, Subcommand};

use kovan::commands;
use commands::gen::GenCommand;
use commands::ci::CiCommand;
use commands::lit::LitCommand;
use commands::project::ProjectCommand;
use commands::tokens::TokensCommand;
use commands::zotero::ZoteroCommand;
use commands::{KindArg, LangArg};
use kovan::digitiser::frontend::AutoArgs;

/// KOVAN — deterministic knowledge tooling for the Outram Park ecosystem.
#[derive(Parser)]
#[command(name = "kovan-cli", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Discover files under a root, honouring .gitignore.
    Discover {
        /// Root directory to walk.
        #[arg(long, default_value = ".")]
        root: PathBuf,
        /// Restrict to a file kind.
        #[arg(long, value_enum)]
        kind: Option<KindArg>,
    },
    /// Regex search — a single file (`--path`) or a whole repository
    /// (`--root`/`--kind`; root defaults to `.`, kind to `source`). `--path`
    /// wins if both are given.
    Search {
        /// File to search (single-file mode).
        #[arg(long)]
        path: Option<PathBuf>,
        /// Root directory to search (repository mode).
        #[arg(long)]
        root: Option<PathBuf>,
        /// File kind to search, in repository mode (default: source).
        #[arg(long, value_enum)]
        kind: Option<KindArg>,
        /// Regular expression.
        #[arg(long)]
        pattern: String,
    },
    /// Ripgrep-first scan of a repository for probable definitions.
    Scan {
        /// Root directory of the repository.
        #[arg(long, default_value = ".")]
        root: PathBuf,
        /// Source language.
        #[arg(long, value_enum)]
        lang: LangArg,
    },
    /// Which workspace crates a diff affects, closed over reverse
    /// dependencies — the CI crate selector. Prints `-p a -p b`, or nothing
    /// at all when the whole workspace is selected, so a caller can splice
    /// the output onto a `cargo` command unconditionally.
    Affected {
        /// The ref to diff against, e.g. `origin/develop` or a merge SHA.
        #[arg(long)]
        base: String,
        /// Workspace root (default: discovered).
        #[arg(long)]
        root: Option<PathBuf>,
        /// `cargo-args` (default) or `list`.
        #[arg(long, default_value = "cargo-args")]
        format: String,
    },
    /// List the numerical-method codegen catalogue.
    Methods,
    /// Bundle the workspace's API docs into a flat, upload-ready set of files
    /// for an external chat agent with a fixed context budget.
    ///
    /// Always writes `AGENTS.md` (the workspace's coding rules) and `_INDEX.md`
    /// (a condensed signature index of every documented crate); `--crates` adds
    /// the verbatim `<crate>-api.md` of the crates named. Output is flat because upload
    /// dialogs take files but not folders.
    AgentDocsGen {
        /// Workspace root (the directory containing `crates/`). Discovered
        /// automatically when omitted: the current directory or an ancestor,
        /// then `~`, `~/Documents`, `~/Documents/research`.
        #[arg(long)]
        root: Option<PathBuf>,
        /// Crate directories whose full `<crate>-api.md` to include, comma-separated.
        #[arg(long, value_delimiter = ',')]
        crates: Vec<String>,
        /// Where to write the bundle (default: `<root>/agent-docs`).
        #[arg(long)]
        out: Option<PathBuf>,
        /// Context budget in ESTIMATED tokens (default 200000).
        #[arg(long)]
        budget: Option<u64>,
        /// Generate `docs/<crate>-api.md` for selected crates that lack one. Needs a
        /// nightly toolchain and `rustdoc-md`; not offline and not
        /// deterministic, so it never runs unless asked for.
        #[arg(long)]
        regenerate_missing: bool,
        /// Print the crate inventory and per-crate token estimates, and write
        /// nothing. Run this first to choose a selection.
        #[arg(long)]
        list: bool,
    },
    /// Regenerate a crate's `docs/<crate>-api.md` -- the committed markdown mirror of
    /// its public API -- via nightly rustdoc JSON piped through `rustdoc-md`.
    ///
    /// Replaces the retired `scripts/gen_api_docs.py`. Needs a nightly
    /// toolchain and `rustdoc-md` on PATH; both are mandatory workspace tooling.
    ApiDocs {
        /// Crate directory name under `crates/`, e.g. `outram-foam-basic-lib`.
        /// Omit when using `--all`.
        krate: Option<String>,
        /// Regenerate every crate that already has a `docs/<crate>-api.md`, instead of
        /// one named crate.
        #[arg(long)]
        all: bool,
        /// With `--all`, also generate mirrors for crates that have none yet.
        #[arg(long, requires = "all")]
        include_missing: bool,
        /// Workspace root (the directory containing `crates/`). Discovered
        /// automatically when omitted.
        #[arg(long)]
        root: Option<PathBuf>,
        /// Include private items (`--document-private-items`).
        #[arg(long)]
        private: bool,
    },
    /// Reproduce the paper's productivity accounting: pre-agentic baseline,
    /// agentic output, CSVs, LaTeX tables and the SVG figure.
    ///
    /// Replaces the retired `scripts/kloc_accounting.py`. Measures committed
    /// state at named refs, never a working directory.
    Kloc {
        /// Workspace root (used to site the default output directory).
        /// Discovered automatically when omitted.
        #[arg(long)]
        root: Option<PathBuf>,
        /// Where to write the artifacts (default: `<root>/docs/kloc-accounting`).
        #[arg(long)]
        out: Option<PathBuf>,
        /// Clone any repository not found locally into the vendor directory.
        #[arg(long)]
        clone: bool,
        /// Ignore local checkouts and measure only the vendor clones. This is
        /// the reproduction path: it needs nothing but git and network access.
        #[arg(long)]
        from_github: bool,
        /// Fetch the vendor clones before measuring.
        #[arg(long)]
        fetch: bool,
        /// Compare the measurements against the manuscript's published figures.
        #[arg(long)]
        check: bool,
        /// Skip the SVG figure.
        #[arg(long)]
        no_figure: bool,
    },
    /// The push CI's compile gate and test selection: `top-crates`, `smoke`,
    /// `known-failures` (GitHub #414, #416).
    #[command(subcommand)]
    Ci(CiCommand),
    /// Literature pipeline: PDF import, BibTeX, Markdown outline
    /// (`kovan-literature`).
    #[command(subcommand)]
    Lit(LitCommand),
    /// Zotero: import a Zotero library or file into a Kovan folder, export
    /// to every Zotero format, list formats, duplicates, quick search
    /// (GitHub #752), and identifier lookup (`zotero lookup`, GitHub #756;
    /// uses the network, only when run).
    #[command(subcommand)]
    Zotero(ZoteroCommand),
    /// The "kovan folder" project format (op-63u0's design): rescan a
    /// project and rewrite its `kovan.toml` index.
    #[command(subcommand)]
    Project(ProjectCommand),
    /// Catalogue a repository's symbols (`kovan-semantics`, ripgrep-first).
    Symbols {
        /// Root directory of the repository.
        #[arg(default_value = ".")]
        root: PathBuf,
        /// Source language.
        #[arg(long, value_enum)]
        lang: LangArg,
        /// Render the full `symbols.md` artifact instead of line-oriented output.
        #[arg(long)]
        markdown: bool,
        /// Write the `symbols.md` artifact here (implies `--markdown`).
        #[arg(long)]
        out: Option<PathBuf>,
        /// Repository display name for the Markdown heading (default: the
        /// root directory's name).
        #[arg(long)]
        name: Option<String>,
    },
    /// Render `repository-summary.md` for a repository (`kovan-semantics`).
    Summary {
        /// Root directory of the repository.
        #[arg(default_value = ".")]
        root: PathBuf,
        /// Source language.
        #[arg(long, value_enum)]
        lang: LangArg,
        /// Repository ID (default: the display name, lowercased and
        /// space-hyphenated).
        #[arg(long)]
        id: Option<String>,
        /// Repository display name (default: the root directory's name).
        #[arg(long)]
        name: Option<String>,
        /// Write `repository-summary.md` here instead of stdout.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Generate numerical-method Rust source (`kovan-codegen`).
    #[command(subcommand)]
    Gen(GenCommand),
    /// Install a curated list of useful external CLI tools via `cargo
    /// install`, skipping any already on PATH. Explicit, online,
    /// desktop-scope convenience — never run automatically, and has no
    /// bearing on the rest of `kovan`'s offline/Android-clean operation
    /// (see `commands::setup`).
    Setup {
        /// Report what would be installed without installing anything.
        #[arg(long)]
        dry_run: bool,
        /// Reinstall even if the tool's binary is already on PATH.
        #[arg(long)]
        force: bool,
    },
    /// Per-commit API-token accounting (`kovan-metrics`). The write-side
    /// subcommands are driven by the git hooks and never fail a commit.
    #[command(subcommand)]
    Tokens(TokensCommand),
    /// Pre-merge-to-`main` accounting report: tokens spent and lines/KLOC
    /// written across a window of history (`kovan-metrics`).
    Historian {
        /// Window start, `DDMMYY` (day-month-year, 2-digit year). Omit for
        /// "everything on --branch not yet on --base".
        #[arg(long = "from")]
        from: Option<String>,
        /// Window end, `DDMMYY` (default: today, when --from is given).
        #[arg(long = "to")]
        to: Option<String>,
        /// Branch to report on.
        #[arg(long, default_value = "develop")]
        branch: String,
        /// Base branch for the default "not yet in base" window.
        #[arg(long, default_value = "main")]
        base: String,
        /// Explicit output path (default:
        /// `docs/historian/historian_<from>_to_<to>.md`).
        #[arg(long)]
        outfile: Option<PathBuf>,
    },
    /// Fully automatic graph digitiser: plot image in, provenance-carrying
    /// data points out. Absorbed from the former standalone `kovan-digitise`
    /// binary on 2026-08-21 (GitHub issue #30's 3-binary consolidation).
    ///
    /// The emitted dataset is always marked `UNREVIEWED` — human
    /// verification is `kovan-tui`'s Digitiser tab's job.
    Digitise {
        #[command(flatten)]
        auto: AutoArgs,
        /// Write the dataset as JSON to this path.
        #[arg(long)]
        json: Option<String>,
        /// Write the dataset as CSV (provenance embedded as `#` header lines).
        #[arg(long)]
        csv: Option<String>,
        /// Print a one-line summary to stderr instead of staying silent.
        #[arg(long)]
        verbose: bool,
    },
    /// Estimate a file's token cost (GitHub issue #32) — a dependency-free,
    /// per-Unicode-script BPE approximation (`kopitiam-tokenizer`), read
    /// before deciding whether to read the whole file.
    Cost {
        /// File to estimate.
        path: PathBuf,
        /// Also print a per-line breakdown.
        #[arg(long)]
        by_line: bool,
    },
    /// Declarations-only skeleton of one file (GitHub issue #32) —
    /// ripgrep-first, reusing `kovan-semantics`'s repository-wide extractor
    /// on a single file.
    Outline {
        /// File to outline.
        path: PathBuf,
        /// Source language.
        #[arg(long, value_enum)]
        lang: LangArg,
    },
    /// Print one line range of a file instead of the whole thing (GitHub
    /// issue #32) — the third leg of the `cost -> outline -> slice` loop.
    Slice {
        /// File to slice.
        path: PathBuf,
        /// First line (1-based, inclusive).
        start: usize,
        /// Last line (1-based, inclusive).
        end: usize,
    },
    /// Write a Claude Code Skill-format Markdown file documenting
    /// `kovan-cli` for an AI agent (GitHub issue #32).
    SkillGen {
        /// Output path (default: `kovan_skill.md`).
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Rust-analyzer-backed: where a symbol is defined, plus its signature
    /// (GitHub issue #32's follow-up — wires `kopitiam-semantic` in
    /// directly). Needs `rust-analyzer` on PATH.
    Def {
        #[command(flatten)]
        locator: Locator,
    },
    /// Rust-analyzer-backed: the signature alone.
    Sig {
        #[command(flatten)]
        locator: Locator,
    },
    /// Rust-analyzer-backed: every reference site, as
    /// `file:line:character` coordinates.
    Refs {
        #[command(flatten)]
        locator: Locator,
    },
    /// Rust-analyzer-backed call walk (GitHub issue #523): the shortest
    /// chain(s) of workspace calls from `--from` to `--to`, or, without
    /// `--to`, everything `--from` reaches within `--depth` hops. Functions
    /// are `path/to/file.rs::name` or `path/to/file.rs::Type::name`. Calls
    /// that cannot be followed (trait methods, closures, workspace macros)
    /// are marked UNRESOLVED(<kind>), never guessed. Needs `rust-analyzer`.
    CodeWalk {
        /// Entry point, e.g. `crates/x/examples/demo.rs::main`.
        #[arg(long)]
        from: String,
        /// Concept function; omit for the exhaustive tree.
        #[arg(long)]
        to: Option<String>,
        /// Max hops searched (path mode, default 12) or shown (tree mode,
        /// default 3).
        #[arg(long)]
        depth: Option<usize>,
        #[arg(long, value_enum, default_value_t = commands::code_walk::Format::Markdown)]
        format: commands::code_walk::Format,
        /// Most shortest chains to report.
        #[arg(long, default_value_t = 8)]
        max_paths: usize,
        /// A hop filled in by hand, `<from> -> <to> | <note>` (repeatable).
        #[arg(long)]
        hand: Vec<String>,
        /// Directory containing the workspace `Cargo.toml`.
        #[arg(long, default_value = ".")]
        root: PathBuf,
        /// Repository the permalinks point into (`/blob/@@COMMIT@@/...`).
        #[arg(long, default_value = commands::code_walk::render::DEFAULT_REPO_URL)]
        repo_url: String,
    },
    /// Full-text search index of a built Pages site (gh:#876 item 8): walks
    /// the site directory and writes `<site>/search-text.json`, which the
    /// landing page's search box reads (`kovan::site_search`).
    SiteIndex {
        /// The built site, e.g. `target/pages` (`scripts/build-pages.sh`).
        site: PathBuf,
    },
    /// The workspace's code map (GitHub #734): every crate placed by its
    /// `[package.metadata.kovan]` tag, with its required dependencies, from
    /// `cargo metadata` (no rust-analyzer). `--format json` writes the data,
    /// `--format svg` the drawn map; the same Cargo.tomls give byte-identical
    /// output.
    CodeMap {
        /// Workspace root; found from the current directory when omitted.
        #[arg(long)]
        workspace: Option<PathBuf>,
        #[arg(long, value_enum, default_value_t = commands::code_map::Format::Json)]
        format: commands::code_map::Format,
        /// Output file; stdout when omitted.
        #[arg(short, long)]
        out: Option<PathBuf>,
    },
    /// The workspace call graph (GitHub #737): crate -> module/example ->
    /// function, every resolved call with its call-site lines, unresolved
    /// calls per function, module and crate aggregates, and each function's
    /// source, as deterministic JSON for the code-review UI. Calls are
    /// resolved by rust-analyzer as in `code-walk`; nothing is guessed.
    /// The whole workspace is slow (one definition query per call-shaped
    /// token); `--crates` restricts the scope.
    CallGraph {
        /// Workspace root; found from the current directory when omitted.
        #[arg(long)]
        workspace: Option<PathBuf>,
        /// Comma-separated crate names; every member when omitted.
        #[arg(long)]
        crates: Option<String>,
        /// Output file; stdout when omitted.
        #[arg(short, long, conflicts_with = "split_dir")]
        out: Option<PathBuf>,
        /// Write one `<crate>.json` per crate (no source text) and an
        /// `index.json` (with review stamp states) into this directory, for
        /// web-kovan (GitHub #736), instead of one document.
        #[arg(long)]
        split_dir: Option<PathBuf>,
        /// Merge these call-graph documents (one per crate, written by
        /// earlier runs) instead of building: the incremental site build
        /// (#745). The result is the bytes one run over all of them gives.
        #[arg(long, num_args = 1.., conflicts_with = "crates")]
        merge: Vec<PathBuf>,
        /// Where definitions come from (GitHub #757): `lsp` asks
        /// rust-analyzer's LSP per call-shaped token (default); `scip` runs
        /// `rust-analyzer scip` once over the workspace (about 3 min on a 16-core desktop, 10 to 20 min on a laptop) into
        /// `target/kovan-scip/index.scip` and resolves every call from it,
        /// adding operator calls and functions passed as paths.
        #[arg(long, value_enum, default_value = "lsp")]
        backend: commands::call_graph::BackendArg,
        /// Use this SCIP index (written earlier by `rust-analyzer scip`)
        /// instead of generating one; implies `--backend scip`.
        #[arg(long)]
        scip: Option<PathBuf>,
    },
    /// Compares two call-graph documents edge by edge (GitHub #757): edges
    /// in both, in one only (by call kind), call-site line agreement and
    /// unresolved calls by kind, per crate. The V&V instrument for the SCIP
    /// backend against the LSP one.
    CallGraphDiff {
        /// The reference document (for example the LSP-built one).
        a: PathBuf,
        /// The document compared with it (for example the SCIP-built one).
        b: PathBuf,
        /// List up to this many differing edges of each kind.
        #[arg(long, default_value_t = 10)]
        list: usize,
    },
    /// Call edges from stable rustc's MIR (GitHub #2065): runs `cargo
    /// check` with kovan-cli as the rustc wrapper adding `--emit=mir`, places
    /// each compiler-resolved callee with the structural declaration table,
    /// and with `--compare` measures the edges against a call-graph document
    /// (the SCIP one).
    MirCalls {
        /// The workspace root.
        #[arg(long, default_value = ".")]
        root: PathBuf,
        /// Read MIR files already written here instead of running cargo.
        #[arg(long)]
        mir_dir: Option<PathBuf>,
        /// A call-graph JSON document to compare with.
        #[arg(long)]
        compare: Option<PathBuf>,
        /// Also write the compiler's diagnostics of the check to this file,
        /// as a JSON array (GitHub #2071). A check with errors still writes
        /// them, then stops with an error before placing calls.
        #[arg(long)]
        diagnostics: Option<PathBuf>,
    },
    /// One line `<crate> <key>` per workspace member: the cache key of its
    /// call-graph data in the incremental site build (#745). SHA-256 of the
    /// files `cargo package --list` ships, the keys of its workspace
    /// dependencies (transitively), the rust-analyzer version and the
    /// schema versions.
    CallGraphKeys {
        /// Workspace root; found from the current directory when omitted.
        #[arg(long)]
        workspace: Option<PathBuf>,
        /// Comma-separated crate names; every member when omitted.
        #[arg(long)]
        crates: Option<String>,
    },
    /// Plans the partitioned semantic index (GitHub #1668, #1671): every
    /// workspace member in exactly one partition whose dependency closure
    /// stays within `--max-closure` packages (memory grows with the
    /// closure). Writes the plan as JSON (stdout, or `--out`).
    /// Zips the derived kovan.toml cache (`target/kovan/derived/`, GitHub
    /// #1779) with a manifest naming `--commit` (default `HEAD`): what the
    /// nightly publishes for machines without the cache.
    DerivedCachePack {
        /// Workspace root; found from the current directory when omitted.
        #[arg(long)]
        workspace: Option<PathBuf>,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        commit: Option<String>,
    },
    /// Downloads a derived-cache zip (default: the `kovan-derived` release
    /// of the GitHub `origin`) into `target/kovan/derived/` (GitHub #1779),
    /// instead of a full `rust-analyzer scip` run. A fixed `kovan` user
    /// agent; nothing about the user is sent.
    DerivedCacheFetch {
        /// Workspace root; found from the current directory when omitted.
        #[arg(long)]
        workspace: Option<PathBuf>,
        #[arg(long)]
        url: Option<String>,
    },
    /// Splits every code-folder kovan.toml as it stands into the tracked
    /// fields and the derived cache (GitHub #1780, the one-time migration):
    /// no source read, no hash recomputed; each split is verified to load
    /// back the same index before it is written.
    DerivedCacheMigrate {
        /// Workspace root; found from the current directory when omitted.
        #[arg(long)]
        workspace: Option<PathBuf>,
    },
    IndexPlan {
        /// Workspace root; found from the current directory when omitted.
        #[arg(long)]
        workspace: Option<PathBuf>,
        /// Largest closure (packages) a partition may load. A member whose
        /// own closure is larger gets a partition alone, and is listed.
        #[arg(long, default_value_t = 750)]
        max_closure: usize,
        /// Most members in one partition.
        #[arg(long, default_value_t = 2)]
        max_members: usize,
        #[arg(long)]
        out: Option<PathBuf>,
        /// Print the partitions as a GitHub Actions matrix
        /// (`{"include":[{"id":..,"crates":"a,b","key":..}]}`, with each
        /// partition's cache key) instead.
        #[arg(long)]
        matrix: bool,
    },
    /// Indexes one partition (GitHub #1669): `rust-analyzer scip` over a
    /// project holding only the partition's dependency closure, writing
    /// `partition.scip` and `partition.json` (members, closure, cache key,
    /// time, peak memory, documents) into `--out`. Never loads the rest of
    /// the workspace. Unix.
    IndexPartition {
        /// Workspace root; found from the current directory when omitted.
        #[arg(long)]
        workspace: Option<PathBuf>,
        /// Comma-separated workspace members.
        #[arg(long)]
        crates: String,
        #[arg(long)]
        out: PathBuf,
        /// Stop rust-analyzer past this resident memory (MiB; 0: none).
        #[arg(long, default_value_t = 0)]
        memory_mib: u64,
        /// Stop rust-analyzer after this many seconds (0: none).
        #[arg(long, default_value_t = 0)]
        timeout: u64,
        /// Only print the partition's cache key (GitHub #1672) and stop.
        #[arg(long)]
        key_only: bool,
    },
    /// Writes a portable, machine-local `rust-project.json` containing only
    /// the named crate(s) and their dependency closure, so editors such as
    /// Neovim (`rust-analyzer` via `linkedProjects`) can work on one crate
    /// without loading the entire workspace.
    RustProject {
        /// Comma-separated workspace crate name(s), e.g. `outram-mc-libs`.
        crates: String,
        /// Workspace root; found from the current directory when omitted.
        #[arg(long)]
        workspace: Option<PathBuf>,
        /// Output path (default: `<workspace>/target/kovan-scip/rust-project-<crate>.json`).
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Merges partition indexes (GitHub #1670) into one SCIP file that
    /// `call-graph --scip` and `index --scip` read as before. Refuses mixed
    /// rust-analyzer versions, overlapping partitions and (unless
    /// `--allow-incomplete`) a plan member with no successful partition.
    ScipMerge {
        /// Workspace root; found from the current directory when omitted.
        #[arg(long)]
        workspace: Option<PathBuf>,
        /// The plan to check coverage against.
        #[arg(long)]
        plan: Option<PathBuf>,
        #[arg(long)]
        out: PathBuf,
        /// Write what succeeded even when coverage is incomplete (said
        /// loudly; never for publishing).
        #[arg(long)]
        allow_incomplete: bool,
        /// Partition folders (each with partition.json and partition.scip).
        dirs: Vec<PathBuf>,
    },
    /// Regenerates every `<!-- code-walk: ... -->` block in the Markdown
    /// under the given paths and fails if one is stale, a concept path no
    /// longer connects, or a hand-filled hop names a function that no longer
    /// exists (GitHub issue #523; the lessons' staleness gate). `--update`
    /// writes the regenerated walks instead of failing on a difference.
    CodeWalkCheck {
        /// Markdown files or directories to scan.
        #[arg(required = true)]
        paths: Vec<PathBuf>,
        #[arg(long)]
        update: bool,
        #[arg(long, default_value = ".")]
        root: PathBuf,
        #[arg(long, default_value = commands::code_walk::render::DEFAULT_REPO_URL)]
        repo_url: String,
    },
    /// Regenerates the CSL citations of the Markdown under the given paths
    /// (GitHub #789): every `[...](#ref-KEY)` link becomes the citation the
    /// style renders (APA 7 by default) and each page's reference list is
    /// rebuilt from the `.bib`. Fails if a page is stale or cites an unknown
    /// key; `--update` writes the regenerated pages instead.
    /// `--csl-json-out` writes the `.bib` as CSL-JSON and does nothing else.
    References {
        /// Markdown files or directories to scan (`SUMMARY.md` is skipped).
        paths: Vec<PathBuf>,
        #[arg(long)]
        update: bool,
        #[arg(long, default_value = "docs/site/references.bib")]
        bib: PathBuf,
        /// A CSL style file (independent style); APA 7 when omitted.
        #[arg(long)]
        style: Option<PathBuf>,
        #[arg(long)]
        csl_json_out: Option<PathBuf>,
    },
    /// Builds the code index (GitHub #767): every folder's `kovan.toml`
    /// (function ids, hashes, callees, reaching tests; the `[test_run]` is
    /// carried over). ~~One `rust-analyzer scip` run~~ CHANGED 2026-12-07
    /// (#2065): by default the callees are found STRUCTURALLY from the
    /// source (syn, by name and path; no rust-analyzer, ambiguous calls left
    /// unresolved). `--semantic` (or `--scip <file>`) runs the semantic index
    /// instead (`rust-analyzer scip`, 10–12 GiB per partition here), which
    /// also writes each crate's `kovan_links.json` (go-to-definition and
    /// references without rust-analyzer). Missing,
    /// malformed, conflicted, stale or hand-edited `kovan.toml` files are
    /// regenerated, orphans removed, `review.md` never written.
    /// `--refresh` needs no rust-analyzer: it updates hashes of edited files
    /// and marks what it cannot recompute "index out of date".
    Index {
        /// Workspace root; found from the current directory when omitted.
        #[arg(long)]
        workspace: Option<PathBuf>,
        /// Comma-separated crate names; every member when omitted.
        #[arg(long)]
        crates: Option<String>,
        /// Use this SCIP index instead of running `rust-analyzer scip`
        /// (implies `--semantic`).
        #[arg(long)]
        scip: Option<PathBuf>,
        /// Semantic validation: run `rust-analyzer scip` (partitioned, one
        /// partition at a time, up to 10–12 GiB each on this workspace)
        /// instead of the structural (syn) index (GitHub #2065).
        #[arg(long, conflicts_with = "refresh")]
        semantic: bool,
        /// Compiler-verified callees without rust-analyzer: stable rustc's
        /// MIR (`cargo check --emit=mir` with kovan-cli as the rustc
        /// wrapper, about 2 GB, incremental), call sites from the source
        /// (GitHub #2065; `crates/kovan/docs/mir-calls.md`).
        #[arg(long, conflicts_with_all = ["refresh", "semantic", "scip"])]
        mir: bool,
        /// No rust-analyzer: refresh the existing kovan.toml files from the
        /// source with the syn hasher.
        #[arg(long, conflicts_with = "scip")]
        refresh: bool,
        /// Write nothing; fail when any file would change (CI).
        #[arg(long)]
        check: bool,
        /// Also print proposed `[upstream]` review.md entries from the
        /// files' provenance headers, for a human to confirm (never written).
        #[arg(long)]
        draft_upstream: bool,
        /// Pin the installed rust-analyzer's version in kovan_root.toml (nothing
        /// else changes the pin; every run appends the version it used to
        /// `[[code_review.rust_analyzer_used]]`, as text, when it is new).
        #[arg(long)]
        pin_rust_analyzer: bool,
        /// Index ANY Rust workspace or single crate fresh (GitHub #780):
        /// also creates `kovan_root.toml` when missing (a valid one is kept)
        /// and a `review.md` skeleton in each indexed folder without one.
        /// Needs `--workspace`. Nothing is committed.
        #[arg(long, requires = "workspace", conflicts_with_all = ["refresh", "check", "crates", "pin_rust_analyzer"])]
        fresh: bool,
        /// With `--fresh`: the founder for a new `kovan_root.toml`
        /// (`github:<user>`, `gitlab:`, `orcid:` or an email). Default: the
        /// one identity in kovan's keystore, else left UNSET.
        #[arg(long, requires = "fresh")]
        founder: Option<String>,
        /// With `--fresh`, when `kovan_root.toml` is corrupt: `restore` the
        /// last committed version that parses, or start `fresh`. Either way
        /// the bad file is kept as `kovan_root.toml.corrupt-<date>`.
        #[arg(long, requires = "fresh", value_parser = ["restore", "fresh"])]
        corrupt_root: Option<String>,
    },
    // ~~The `Test` doc comment sat above `Index`, so `test --help` was
    // empty and `index --help` showed the test text~~ CORRECTED 2026-10-10
    // (#810): each variant carries its own doc.
    /// Runs `cargo test --workspace --lib --tests --release` (plus
    /// `--no-fail-fast`) and records the passing set, the commit and the
    /// Cargo.lock hash as test evidence (GitHub #766). Extra arguments go to
    /// cargo (`-j 1`, `-p x`, `-- filter`); anything that narrows the run
    /// records it as PARTIAL, never counted. ~~Counted runs write
    /// `kovan_test_evidence.toml`~~ (corrected 2026-10-07): a counted run is
    /// written into every folder's `kovan.toml` `[test_run]`; every run's
    /// raw record goes to `target/kovan/test_evidence_last.toml`.
    /// The full suite takes hours (long tests are on by default).
    Test {
        /// Workspace root; found from the current directory when omitted.
        #[arg(long)]
        root: Option<PathBuf>,
        /// Run even with uncommitted build inputs (recorded dirty, not counted).
        #[arg(long)]
        allow_dirty: bool,
        /// Write the evidence here instead.
        #[arg(long)]
        out: Option<PathBuf>,
        /// Run only the reaching tests of the stamps pending a workspace
        /// test (GitHub #1052), recorded as a targeted run in each folder's
        /// `[targeted_run]`. It clears a pending stamp when every reaching
        /// test of the function was run and none failed. Takes no cargo
        /// arguments.
        #[arg(long)]
        pending_stamps: bool,
        /// Arguments passed to `cargo test`, after kovan-cli's own flags.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        cargo_args: Vec<String>,
    },
    /// Review reports from `review.md` (GitHub #810), agents' unsigned
    /// justifications (GitHub #1019) and the unsigned carry-forward records
    /// (#838). Never signs: kovan-cli has no signing command, and what it
    /// writes (an agent-drafted justification, a carry-forward record) is
    /// unsigned and never counts as review on its own.
    Review {
        #[command(subcommand)]
        command: ReviewCommand,
    },
    /// Internal: runs the keep-warm rust-analyzer daemon in the foreground
    /// for one workspace root (op-fdph). Spawned automatically and detached
    /// by `def`/`sig`/`refs`'s client-side logic the first time one of them
    /// is asked about a given root — not meant to be invoked directly by a
    /// human or agent. Unix-only (Linux/macOS/Android); a no-op error on
    /// other platforms, which always use the spawn-per-call path instead.
    /// Runs until stopped with `kovan-cli lsp-daemon-stop` — no idle timeout.
    #[command(hide = true)]
    LspDaemonServe {
        #[arg(long)]
        root: PathBuf,
    },
    /// Stops the keep-warm rust-analyzer daemon (op-fdph) for one workspace
    /// root, if one is running. Not an error if none is — that's the
    /// already-stopped state.
    LspDaemonStop {
        /// Directory containing the workspace `Cargo.toml`.
        #[arg(long, default_value = ".")]
        root: PathBuf,
    },
}

/// `kovan-cli review ...` (GitHub #810).
#[derive(Subcommand)]
enum ReviewCommand {
    /// Rung 5, independent V&V (IV&V), per function: passed or not, every
    /// review's reasons in plain English, the separation attestation's
    /// audit record (a GitHub issue URL, labelled "not verified by kovan":
    /// never fetched), the "independent V&V not counted" flag, the
    /// kovan_root.toml records that do not verify, and the rung-5 rows of
    /// the need-you queue. Read-only, offline.
    Ivv {
        /// Only functions whose `fn:` id, call-graph id or `file.rs::qual`
        /// path contains this.
        function: Option<String>,
        /// Workspace root; found from the current directory when omitted.
        #[arg(long)]
        workspace: Option<PathBuf>,
    },
    /// Write an agent's **unsigned, agent-drafted** justification of one
    /// function into its folder's `review.md` (GitHub #1019): a verdict and
    /// the evidence it rests on, recorded with the function's `fn:` id,
    /// `HEAD` and its code hash there. Replaces the same agent's earlier
    /// justification of the function. Never signs, needs no key, and never
    /// counts as review (alone or as a second sign-off). The function's file
    /// must have no uncommitted change.
    Justify {
        /// The function: its `fn:` id, or `file.rs::Type::name` (the
        /// call-graph id, `#k` kept for twins).
        function: String,
        /// ok, not-ok or unsure.
        #[arg(long, value_enum)]
        verdict: VerdictArg,
        /// One piece of evidence (tests run, upstream line compared, a V&V
        /// result); one line, repeat for more. At least one.
        #[arg(long, required = true)]
        evidence: Vec<String>,
        /// The agent, `agent:<name>`. A human reviewer id is refused.
        #[arg(long, default_value = "agent:claude")]
        by: String,
        /// Workspace root; found from the current directory when omitted.
        #[arg(long)]
        workspace: Option<PathBuf>,
    },
    /// After a squash, merge, rebase or cherry-pick (GitHub #838, #1018):
    /// for every signed stamp whose commit is not in the history of `--to`,
    /// write an unsigned carry-forward record to
    /// kovan_carry_forward/<to>.toml when the function at `--to` hashes
    /// exactly to the signed hash; the stamp's key moves there, and the
    /// signed stamp is untouched. A function that changed gets no record
    /// (it goes stale). Commit the file afterwards. `--check` re-verifies
    /// every record instead and fails on any that does not verify.
    CarryForward {
        /// Where the reviewed code came from (the review branch, or
        /// `refs/pull/<n>/head`); fetched from origin when missing. Limits
        /// the run to stamps whose key is that commit or an ancestor.
        #[arg(long)]
        from: Option<String>,
        /// The commit that brought the code in (default HEAD); must be HEAD
        /// or an ancestor of it.
        #[arg(long)]
        to: Option<String>,
        /// Re-check every record; write nothing.
        #[arg(long, conflicts_with_all = ["from", "to"])]
        check: bool,
        /// Workspace root; found from the current directory when omitted.
        #[arg(long)]
        workspace: Option<PathBuf>,
    },
    /// List agents' justifications (GitHub #1019), each labelled
    /// agent-drafted and unsigned, with whether the code changed since.
    /// Read-only.
    Justifications {
        /// Only functions whose `fn:` id or `file.rs::qual` path contains
        /// this.
        function: Option<String>,
        /// Workspace root; found from the current directory when omitted.
        #[arg(long)]
        workspace: Option<PathBuf>,
    },
}

/// `--verdict` of `review justify`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
enum VerdictArg {
    Ok,
    NotOk,
    Unsure,
}

impl VerdictArg {
    fn verdict(self) -> kovan_common::review::review_md::Verdict {
        use kovan_common::review::review_md::Verdict;
        match self {
            Self::Ok => Verdict::Ok,
            Self::NotOk => Verdict::NotOk,
            Self::Unsure => Verdict::Unsure,
        }
    }
}

/// Shared arguments for the name-based semantic queries (`def`/`sig`/`refs`)
/// — the symbol name plus the file whose `documentSymbol` tree declares it
/// and the workspace root to start rust-analyzer in.
#[derive(clap::Args)]
struct Locator {
    /// The symbol name to resolve (bare or `::`-qualified).
    symbol: String,
    /// The file whose `documentSymbol` tree declares `symbol`.
    #[arg(long)]
    file: PathBuf,
    /// Directory containing the workspace `Cargo.toml`.
    #[arg(long, default_value = ".")]
    root: PathBuf,
}

fn main() -> std::process::ExitCode {
    // As `RUSTC_WORKSPACE_WRAPPER` for `mir-calls` (#2065): run rustc and
    // pass its exit code through, before any argument parsing.
    if let Some(code) = commands::mir_calls::wrapper_main() {
        return std::process::ExitCode::from(code.clamp(0, 255) as u8);
    }
    let cli = Cli::parse();
    match run(cli.command) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("kovan: error: {msg}");
            std::process::ExitCode::FAILURE
        }
    }
}

fn run(command: Command) -> Result<(), String> {
    match command {
        Command::Discover { root, kind } => {
            commands::discover::run(root, kind);
            Ok(())
        }
        Command::Search {
            path,
            root,
            kind,
            pattern,
        } => commands::search::run(path, root, kind, &pattern),
        Command::Scan { root, lang } => commands::scan::run(root, lang),
        Command::Affected { base, root, format } => {
            // Reuse the existing discovery so this works from any
            // subdirectory, same as every other command here.
            let (root, how) = commands::workspace::resolve(root.as_deref())
                .map_err(|e| e.to_string())?;
            eprintln!("workspace: {} ({how})", root.display());
            commands::workspace::fetch_literature(&root);
            let format = match format.as_str() {
                "list" => commands::affected::Format::List,
                _ => commands::affected::Format::CargoArgs,
            };
            commands::affected::run(&root, &base, format).map_err(|e| e.to_string())
        }
        Command::Methods => {
            commands::methods::run();
            Ok(())
        }
        Command::Ci(cmd) => commands::ci::run(cmd),
        Command::Lit(cmd) => commands::lit::run(cmd),
        Command::Zotero(cmd) => commands::zotero::run(cmd),
        Command::Project(cmd) => commands::project::run(cmd),
        Command::Symbols {
            root,
            lang,
            markdown,
            out,
            name,
        } => commands::symbols::run_symbols(root, lang, markdown, out, name),
        Command::Summary {
            root,
            lang,
            id,
            name,
            out,
        } => commands::symbols::run_summary(root, lang, id, name, out),
        Command::Gen(cmd) => commands::gen::run(cmd),
        Command::AgentDocsGen {
            root,
            crates,
            out,
            budget,
            regenerate_missing,
            list,
        } => {
            let (root, root_how) =
                commands::workspace::resolve(root.as_deref()).map_err(|error| error.to_string())?;
            println!("workspace {} ({root_how})", root.display());
            commands::workspace::fetch_literature(&root);
            let (out_dir, how) = commands::agent_docs_gen::resolve_out_dir(out.as_deref())
                .map_err(|error| error.to_string())?;
            println!("writing to {} ({how})", out_dir.display());
            commands::agent_docs_gen::run(
                &root,
                &out_dir,
                &crates,
                budget,
                regenerate_missing,
                list,
            )
            .map_err(|error| error.to_string())
        }
        Command::ApiDocs {
            krate,
            all,
            include_missing,
            root,
            private,
        } => {
            let (root, how) =
                commands::workspace::resolve(root.as_deref()).map_err(|error| error.to_string())?;
            println!("workspace {} ({how})", root.display());
            commands::workspace::fetch_literature(&root);
            commands::api_docs::run(&root, krate.as_deref(), all, include_missing, private)
                .map_err(|error| error.to_string())
        }
        Command::Kloc {
            root,
            out,
            clone,
            from_github,
            fetch,
            check,
            no_figure,
        } => {
            let (root, how) =
                commands::workspace::resolve(root.as_deref()).map_err(|error| error.to_string())?;
            println!("workspace {} ({how})", root.display());
            commands::workspace::fetch_literature(&root);
            let out_dir = out.unwrap_or_else(|| commands::kloc::default_out_dir(&root));
            commands::kloc::run(out_dir, clone, from_github, fetch, check, no_figure)
                .map_err(|error| error.to_string())
        }
        Command::Setup { dry_run, force } => commands::setup::run(dry_run, force),
        Command::Tokens(cmd) => commands::tokens::run(cmd),
        Command::Historian {
            from,
            to,
            branch,
            base,
            outfile,
        } => commands::historian::run(from, to, branch, base, outfile),
        Command::Digitise {
            auto,
            json,
            csv,
            verbose,
        } => run_digitise(auto, json, csv, verbose),
        Command::Cost { path, by_line } => commands::cost::run(path, by_line),
        Command::Outline { path, lang } => commands::outline::run(path, lang.into()),
        Command::Slice { path, start, end } => commands::slice::run(path, start, end),
        Command::SkillGen { out } => commands::skill_gen::run(out),
        Command::Def { locator } => {
            commands::semq::run_def(locator.symbol, locator.file, locator.root)
        }
        Command::Sig { locator } => {
            commands::semq::run_sig(locator.symbol, locator.file, locator.root)
        }
        Command::Refs { locator } => {
            commands::semq::run_refs(locator.symbol, locator.file, locator.root)
        }
        Command::CodeWalk {
            from,
            to,
            depth,
            format,
            max_paths,
            hand,
            root,
            repo_url,
        } => commands::code_walk::run(from, to, depth, format, max_paths, hand, root, repo_url),
        Command::SiteIndex { site } => {
            kovan::site_search::write_index(&site).map(|(docs, terms)| eprintln!("site index: {docs} pages, {terms} terms -> {}", site.join("search-text.json").display()))
        }
        Command::CodeMap { workspace, format, out } => {
            let (root, _) = commands::workspace::resolve(workspace.as_deref())
                .map_err(|error| error.to_string())?;
            commands::code_map::run(&root, format, out)
        }
        Command::CallGraph { workspace, crates, out, split_dir, merge, backend, scip } => {
            let (root, _) = commands::workspace::resolve(workspace.as_deref())
                .map_err(|error| error.to_string())?;
            let crates = crates.as_deref().map(commands::call_graph::parse_crates);
            if !merge.is_empty() {
                return commands::call_graph::run_merge(&root, &merge, out, split_dir);
            }
            let backend = match (backend, scip) {
                (_, Some(file)) => commands::call_graph::CallBackend::Scip(Some(file)),
                (commands::call_graph::BackendArg::Scip, None) => commands::call_graph::CallBackend::Scip(None),
                (commands::call_graph::BackendArg::Lsp, None) => commands::call_graph::CallBackend::Lsp,
                (commands::call_graph::BackendArg::Syn, None) => commands::call_graph::CallBackend::Syn,
                (commands::call_graph::BackendArg::Mir, None) => commands::call_graph::CallBackend::Mir(None),
            };
            match split_dir {
                Some(dir) => commands::call_graph::run_split(&root, crates, &dir, &backend),
                None => commands::call_graph::run(&root, crates, out, &backend),
            }
        }
        Command::MirCalls { root, mir_dir, compare, diagnostics } => commands::mir_calls::run(&root, mir_dir, compare, diagnostics),
        Command::CallGraphDiff { a, b, list } => commands::call_graph::run_diff(&a, &b, list),
        Command::CallGraphKeys { workspace, crates } => {
            let (root, _) = commands::workspace::resolve(workspace.as_deref())
                .map_err(|error| error.to_string())?;
            commands::call_graph::run_keys(&root, crates.as_deref().map(commands::call_graph::parse_crates))
        }
        Command::DerivedCachePack { workspace, out, commit } => {
            let (root, _) = commands::workspace::resolve(workspace.as_deref())
                .map_err(|error| error.to_string())?;
            let commit = match commit {
                Some(c) => c,
                None => git_out(&root, &["rev-parse", "HEAD"])?,
            };
            let m = commands::derived_cache::pack(&root, &commit, &out)?;
            println!("derived-cache: {} file(s) at {} -> {}", m.files, m.commit, out.display());
            Ok(())
        }
        Command::DerivedCacheMigrate { workspace } => {
            let (root, _) = commands::workspace::resolve(workspace.as_deref())
                .map_err(|error| error.to_string())?;
            let m = commands::derived_cache::migrate(&root)?;
            println!("derived-cache-migrate: {} code-folder kovan.toml file(s), {} rewritten to the tracked fields", m.files, m.rewritten);
            Ok(())
        }
        Command::DerivedCacheFetch { workspace, url } => {
            let (root, _) = commands::workspace::resolve(workspace.as_deref())
                .map_err(|error| error.to_string())?;
            derived_cache_fetch(&root, url)
        }
        Command::IndexPlan { workspace, max_closure, max_members, out, matrix } => {
            let (root, _) = commands::workspace::resolve(workspace.as_deref())
                .map_err(|error| error.to_string())?;
            let plan = commands::index_partition::run_plan(&root, max_closure, max_members)?;
            let text = if matrix {
                let keys = commands::index_partition::partition_keys(&root, &plan)?;
                commands::index_partition::matrix_json(&plan, &keys)
            } else {
                serde_json::to_string_pretty(&plan).map_err(|e| e.to_string())?
            };
            match out {
                Some(p) => std::fs::write(&p, text).map_err(|e| format!("{}: {e}", p.display())),
                None => {
                    println!("{text}");
                    Ok(())
                }
            }
        }
        Command::IndexPartition { workspace, crates, out, memory_mib, timeout, key_only } => {
            let (root, _) = commands::workspace::resolve(workspace.as_deref())
                .map_err(|error| error.to_string())?;
            let members = commands::call_graph::parse_crates(&crates);
            if key_only {
                println!("{}", commands::index_partition::partition_key_for(&root, &members)?);
                return Ok(());
            }
            let limits = commands::index_partition::Limits { memory_mib, timeout_s: timeout };
            let r = commands::index_partition::run_partition(&root, &members, &out, limits, &Default::default())?;
            eprintln!(
                "index-partition: {} in {:.0} s, peak {} MiB, documents {:?}{}",
                if r.ok { "complete" } else { "INCOMPLETE" },
                r.wall_s,
                r.peak_rss_mib.map_or("?".into(), |m| m.to_string()),
                r.documents,
                r.stopped.as_deref().map(|s| format!(", stopped: {s}")).unwrap_or_default()
            );
            if r.ok {
                Ok(())
            } else {
                Err(format!("partition {} incomplete; see {}", r.members.join(","), out.join("partition.json").display()))
            }
        }
        Command::RustProject { crates, workspace, out } => {
            let (root, _) = commands::workspace::resolve(workspace.as_deref())
                .map_err(|error| error.to_string())?;
            let members = commands::call_graph::parse_crates(&crates);
            let path = commands::index_partition::write_editor_rust_project(&root, &members, out.as_deref())?;
            println!("{}", path.display());
            Ok(())
        }
        Command::ScipMerge { workspace, plan, out, allow_incomplete, dirs } => {
            let (root, _) = commands::workspace::resolve(workspace.as_deref())
                .map_err(|error| error.to_string())?;
            commands::index_partition::run_merge(&root, &dirs, plan.as_deref(), &out, allow_incomplete).map(|_| ())
        }
        Command::CodeWalkCheck {
            paths,
            update,
            root,
            repo_url,
        } => commands::code_walk::run_check(paths, update, root, repo_url),
        Command::References {
            paths,
            update,
            bib,
            style,
            csl_json_out,
        } => commands::references::run(commands::references::ReferencesArgs {
            paths,
            update,
            bib,
            style,
            csl_json_out,
        }),
        Command::Review {
            command: ReviewCommand::Ivv { function, workspace },
        } => {
            let (root, _) = commands::workspace::resolve(workspace.as_deref())
                .map_err(|error| error.to_string())?;
            commands::review_ivv::run(&root, function.as_deref())
        }
        Command::Review {
            command:
                ReviewCommand::Justify {
                    function,
                    verdict,
                    evidence,
                    by,
                    workspace,
                },
        } => {
            let (root, _) = commands::workspace::resolve(workspace.as_deref())
                .map_err(|error| error.to_string())?;
            let req = kovan::stamping::justify::JustifyRequest {
                function,
                by,
                verdict: verdict.verdict(),
                evidence,
            };
            let (entry, w) = kovan::stamping::justify::justify(&root, &req)?;
            println!(
                "{} {} ({}): unsigned, agent-drafted justification, verdict {}; never counts as review",
                if w.replaced { "replaced" } else { "wrote" },
                w.review_md.display(),
                entry.kovan.id,
                entry.justification.verdict.as_str()
            );
            Ok(())
        }
        Command::Review {
            command: ReviewCommand::Justifications { function, workspace },
        } => {
            let (root, _) = commands::workspace::resolve(workspace.as_deref())
                .map_err(|error| error.to_string())?;
            print!(
                "{}",
                kovan::stamping::justify::render_justifications(&root, function.as_deref())?
            );
            Ok(())
        }
        Command::Review {
            command:
                ReviewCommand::CarryForward {
                    from,
                    to,
                    check,
                    workspace,
                },
        } => {
            let (root, _) = commands::workspace::resolve(workspace.as_deref())
                .map_err(|error| error.to_string())?;
            let out = kovan::stamping::carry_forward::run(&root, from.as_deref(), to.as_deref(), check)?;
            print!("{out}");
            Ok(())
        }
        Command::Test {
            root,
            allow_dirty,
            out,
            pending_stamps,
            cargo_args,
        } => {
            let (root, _) = commands::workspace::resolve(root.as_deref())
                .map_err(|error| error.to_string())?;
            if pending_stamps {
                commands::test_evidence::run_pending_stamps(&root, &cargo_args, allow_dirty, out)
            } else {
                commands::test_evidence::run(&root, &cargo_args, allow_dirty, out)
            }
        }
        Command::Index {
            workspace,
            crates,
            scip,
            semantic,
            mir,
            refresh,
            check,
            draft_upstream,
            pin_rust_analyzer,
            fresh,
            founder,
            corrupt_root,
        } => {
            let root = kovan::index_fresh::resolve_index_root(workspace.as_deref())?;
            if fresh {
                return kovan::index_fresh::run_cli(&root, founder, corrupt_root.as_deref(), scip, semantic, mir);
            }
            let opts = commands::index::IndexOptions {
                crates: crates
                    .as_deref()
                    .map(commands::call_graph::parse_crates)
                    .unwrap_or_default(),
                scip,
                semantic,
                mir,
                refresh,
                check,
                draft_upstream,
                pin_rust_analyzer,
            };
            commands::index::run(&root, &opts).map_err(|e| e.to_string())
        }
        Command::LspDaemonServe { root } => commands::lsp_daemon::serve(root),
        Command::LspDaemonStop { root } => commands::lsp_daemon::stop(root),
    }
}

/// Run the automatic digitiser pipeline and write/print its output. Mirrors
/// the former standalone `kovan-digitise` binary's `main` exactly.
fn run_digitise(
    auto: AutoArgs,
    json: Option<String>,
    csv: Option<String>,
    verbose: bool,
) -> Result<(), String> {
    let (_raster, dataset) = auto.run().map_err(|e| e.to_string())?;
    if verbose {
        let frame = dataset
            .trace
            .as_ref()
            .map(|t| format!("{:?} (auto: {})", t.frame, t.frame_auto_detected))
            .unwrap_or_else(|| "none".to_string());
        eprintln!(
            "kovan-cli digitise: {} points traced, frame {frame}, review status: UNREVIEWED",
            dataset.points.len()
        );
    }
    if dataset.points.is_empty() {
        eprintln!(
            "kovan-cli digitise: warning: no curve points found — check --threshold/--curve-rgb \
             and that the image really contains a curve inside the axis frame"
        );
    }
    let mut wrote = false;
    if let Some(p) = &json {
        dataset
            .write_json(std::path::Path::new(p))
            .map_err(|e| e.to_string())?;
        wrote = true;
    }
    if let Some(p) = &csv {
        dataset
            .write_csv(std::path::Path::new(p))
            .map_err(|e| e.to_string())?;
        wrote = true;
    }
    if !wrote {
        // No output file requested: JSON on stdout, scriptable.
        println!("{}", dataset.to_json_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Cli {
        let mut full = vec!["kovan-cli"];
        full.extend_from_slice(args);
        Cli::try_parse_from(full).expect("args should parse")
    }

    #[test]
    fn test_passes_cargo_arguments_through() {
        let cli = parse(&["test", "--allow-dirty", "-j", "1", "-p", "bishan", "--", "flash"]);
        match cli.command {
            Command::Test {
                allow_dirty,
                cargo_args,
                root,
                out,
                pending_stamps,
            } => {
                assert!(allow_dirty && root.is_none() && out.is_none() && !pending_stamps);
                assert_eq!(cargo_args, vec!["-j", "1", "-p", "bishan", "--", "flash"]);
            }
            _ => panic!("wrong variant"),
        }
    }

    #[test]
    fn test_parses_pending_stamps() {
        match parse(&["test", "--pending-stamps"]).command {
            Command::Test {
                pending_stamps,
                cargo_args,
                ..
            } => assert!(pending_stamps && cargo_args.is_empty()),
            _ => panic!("wrong variant"),
        }
    }

    #[test]
    fn discover_parses_with_defaults() {
        let cli = parse(&["discover"]);
        match cli.command {
            Command::Discover { root, kind } => {
                assert_eq!(root, PathBuf::from("."));
                assert!(kind.is_none());
            }
            _ => panic!("wrong variant"),
        }
    }

    #[test]
    fn search_single_file_mode_parses() {
        let cli = parse(&["search", "--path", "src/lib.rs", "--pattern", "fn \\w+"]);
        match cli.command {
            Command::Search {
                path,
                root,
                pattern,
                ..
            } => {
                assert_eq!(path, Some(PathBuf::from("src/lib.rs")));
                assert!(root.is_none());
                assert_eq!(pattern, "fn \\w+");
            }
            _ => panic!("wrong variant"),
        }
    }

    #[test]
    fn search_repository_mode_parses() {
        let cli = parse(&[
            "search",
            "--root",
            ".",
            "--kind",
            "source",
            "--pattern",
            "x",
        ]);
        match cli.command {
            Command::Search {
                path, root, kind, ..
            } => {
                assert!(path.is_none());
                assert_eq!(root, Some(PathBuf::from(".")));
                assert!(kind.is_some());
            }
            _ => panic!("wrong variant"),
        }
    }

    #[test]
    fn search_requires_pattern() {
        assert!(Cli::try_parse_from(["kovan-cli", "search", "--path", "x"]).is_err());
    }

    #[test]
    fn methods_takes_no_arguments() {
        assert!(matches!(parse(&["methods"]).command, Command::Methods));
    }

    #[test]
    fn symbols_requires_lang() {
        assert!(Cli::try_parse_from(["kovan-cli", "symbols", "."]).is_err());
    }

    #[test]
    fn symbols_parses_with_root_and_flags() {
        let cli = parse(&["symbols", "some/repo", "--lang", "rust", "--markdown"]);
        match cli.command {
            Command::Symbols { root, markdown, .. } => {
                assert_eq!(root, PathBuf::from("some/repo"));
                assert!(markdown);
            }
            _ => panic!("wrong variant"),
        }
    }

    #[test]
    fn summary_defaults_root_to_dot() {
        let cli = parse(&["summary", "--lang", "cpp"]);
        match cli.command {
            Command::Summary { root, .. } => assert_eq!(root, PathBuf::from(".")),
            _ => panic!("wrong variant"),
        }
    }

    #[test]
    fn lit_import_parses() {
        let cli = parse(&["lit", "import", "paper.pdf", "--json-out", "doc.json"]);
        match cli.command {
            Command::Lit(LitCommand::Import { pdf, json_out, .. }) => {
                assert_eq!(pdf, PathBuf::from("paper.pdf"));
                assert_eq!(json_out, Some(PathBuf::from("doc.json")));
            }
            _ => panic!("wrong variant"),
        }
    }

    #[test]
    fn zotero_import_and_export_parse() {
        let cli = parse(&[
            "zotero",
            "import",
            "lib.ris",
            "--to",
            "k",
            "--dry-run",
            "--topic",
            "a/b",
            "--topic",
            "c",
        ]);
        match cli.command {
            Command::Zotero(ZoteroCommand::Import {
                source,
                to,
                dry_run,
                topics,
                format,
                ..
            }) => {
                assert_eq!(source, PathBuf::from("lib.ris"));
                assert_eq!(to, PathBuf::from("k"));
                assert!(dry_run);
                assert_eq!(topics, vec!["a/b".to_string(), "c".to_string()]);
                assert_eq!(format, None);
            }
            _ => panic!("wrong variant"),
        }
        let cli = parse(&[
            "zotero", "export", "--format", "ris", "--from", "a", "b", "-o", "x",
        ]);
        match cli.command {
            Command::Zotero(ZoteroCommand::Export { from, out, .. }) => {
                assert_eq!(from, vec![PathBuf::from("a"), PathBuf::from("b")]);
                assert_eq!(out, Some(PathBuf::from("x")));
            }
            _ => panic!("wrong variant"),
        }
        assert!(Cli::try_parse_from(["kovan-cli", "zotero", "import", "x"]).is_err());
    }

    #[test]
    fn lit_bibtex_parses() {
        let cli = parse(&["lit", "bibtex", "doc.json"]);
        assert!(matches!(
            cli.command,
            Command::Lit(LitCommand::Bibtex { .. })
        ));
    }

    #[test]
    fn gen_root_parses_method_and_out() {
        let cli = parse(&["gen", "root", "newton-raphson", "--out", "nr.rs"]);
        match cli.command {
            Command::Gen(GenCommand::Root { out, .. }) => {
                assert_eq!(out, Some(PathBuf::from("nr.rs")));
            }
            _ => panic!("wrong variant"),
        }
    }

    #[test]
    fn gen_pde_parses() {
        let cli = parse(&["gen", "pde", "poisson1d-finite-difference"]);
        assert!(matches!(cli.command, Command::Gen(GenCommand::Pde { .. })));
    }

    #[test]
    fn gen_requires_a_method() {
        assert!(Cli::try_parse_from(["kovan-cli", "gen", "root"]).is_err());
    }

    #[test]
    fn setup_parses_with_defaults() {
        let cli = parse(&["setup"]);
        match cli.command {
            Command::Setup { dry_run, force } => {
                assert!(!dry_run);
                assert!(!force);
            }
            _ => panic!("wrong variant"),
        }
    }

    #[test]
    fn setup_parses_dry_run_and_force() {
        let cli = parse(&["setup", "--dry-run", "--force"]);
        match cli.command {
            Command::Setup { dry_run, force } => {
                assert!(dry_run);
                assert!(force);
            }
            _ => panic!("wrong variant"),
        }
    }

    /// `review ivv [<fn>] [--workspace]` parses (GitHub #810).
    #[test]
    fn review_ivv_parses() {
        match parse(&["review", "ivv", "twice", "--workspace", "/tmp/w"]).command {
            Command::Review {
                command: ReviewCommand::Ivv { function, workspace },
            } => {
                assert_eq!(function.as_deref(), Some("twice"));
                assert_eq!(workspace, Some(PathBuf::from("/tmp/w")));
            }
            _ => panic!("wrong variant"),
        }
        assert!(matches!(
            parse(&["review", "ivv"]).command,
            Command::Review {
                command: ReviewCommand::Ivv { function: None, .. }
            }
        ));
    }

    /// `review carry-forward [--from] [--to] [--check]` parses (GitHub
    /// #838); `--check` does not combine with `--from`/`--to`.
    #[test]
    fn review_carry_forward_parses() {
        match parse(&["review", "carry-forward", "--from", "refs/pull/7/head", "--to", "HEAD~1"]).command {
            Command::Review {
                command: ReviewCommand::CarryForward { from, to, check, workspace },
            } => {
                assert_eq!(from.as_deref(), Some("refs/pull/7/head"));
                assert_eq!(to.as_deref(), Some("HEAD~1"));
                assert!(!check && workspace.is_none());
            }
            _ => panic!("wrong variant"),
        }
        assert!(matches!(
            parse(&["review", "carry-forward", "--check"]).command,
            Command::Review {
                command: ReviewCommand::CarryForward { check: true, .. }
            }
        ));
        assert!(Cli::try_parse_from(["kovan-cli", "review", "carry-forward", "--check", "--to", "x"]).is_err());
    }

    /// `review justify` parses its verdicts, repeated evidence and default
    /// agent, and refuses a call without evidence or with an unknown
    /// verdict; `review justifications` parses (GitHub #1019). There is no
    /// signing flag to parse: `--key` and `--sign` are refused.
    #[test]
    fn review_justify_parses() {
        match parse(&[
            "review", "justify", "fn:0123456789abcdef", "--verdict", "not-ok", "--evidence", "a b",
            "--evidence", "c d",
        ])
        .command
        {
            Command::Review {
                command:
                    ReviewCommand::Justify {
                        function,
                        verdict,
                        evidence,
                        by,
                        workspace,
                    },
            } => {
                assert_eq!(function, "fn:0123456789abcdef");
                assert_eq!(verdict.verdict(), kovan_common::review::review_md::Verdict::NotOk);
                assert_eq!(evidence, ["a b", "c d"]);
                assert_eq!(by, "agent:claude");
                assert_eq!(workspace, None);
            }
            _ => panic!("wrong variant"),
        }
        for (arg, v) in [("ok", "ok"), ("unsure", "unsure")] {
            match parse(&["review", "justify", "f.rs::g", "--verdict", arg, "--evidence", "xy", "--by", "agent:other"])
                .command
            {
                Command::Review {
                    command: ReviewCommand::Justify { verdict, by, .. },
                } => assert_eq!((verdict.verdict().as_str(), by.as_str()), (v, "agent:other")),
                _ => panic!("wrong variant"),
            }
        }
        for bad in [
            &["review", "justify", "f.rs::g", "--verdict", "ok"][..],
            &["review", "justify", "f.rs::g", "--verdict", "fine", "--evidence", "xy"],
            &["review", "justify", "f.rs::g", "--verdict", "ok", "--evidence", "xy", "--key", "k1"],
            &["review", "justify", "f.rs::g", "--verdict", "ok", "--evidence", "xy", "--sign"],
        ] {
            assert!(Cli::try_parse_from(std::iter::once("kovan-cli").chain(bad.iter().copied())).is_err(), "{bad:?}");
        }
        assert!(matches!(
            parse(&["review", "justifications", "twice"]).command,
            Command::Review {
                command: ReviewCommand::Justifications { function: Some(_), .. }
            }
        ));
    }

    /// The `test` and `index` help texts are each their own (the `Test`
    /// doc comment once sat above `Index`; fixed 2026-10-10, #810).
    #[test]
    fn test_and_index_help_are_their_own() {
        use clap::CommandFactory;
        let cmd = Cli::command();
        let about = |name: &str| {
            cmd.find_subcommand(name)
                .and_then(|c| c.get_about().map(|a| a.to_string()))
                .unwrap_or_default()
        };
        assert!(about("test").starts_with("Runs `cargo test"), "{}", about("test"));
        assert!(about("index").starts_with("Builds the code index"), "{}", about("index"));
    }
}

/// `git <args>` in `root`, trimmed stdout. CLI glue.
fn git_out(root: &std::path::Path, args: &[&str]) -> Result<String, String> {
    let o = std::process::Command::new("git").args(args).current_dir(root).output().map_err(|e| format!("git: {e}"))?;
    if !o.status.success() {
        return Err(format!("git {}: {}", args.join(" "), String::from_utf8_lossy(&o.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
}

/// `derived-cache-fetch`: CLI glue over `commands::derived_cache::fetch`
/// (its unpacking is tested; the download is not run in tests).
#[cfg(all(feature = "lookup-net", not(target_os = "android")))]
fn derived_cache_fetch(root: &std::path::Path, url: Option<String>) -> Result<(), String> {
    let url = match url {
        Some(u) => u,
        None => {
            let origin = git_out(root, &["remote", "get-url", "origin"])?;
            commands::derived_cache::default_url(&origin)
                .ok_or_else(|| format!("origin {origin:?} is not a GitHub repository: pass --url"))?
        }
    };
    let m = commands::derived_cache::fetch(root, &url)?;
    let head = git_out(root, &["rev-parse", "HEAD"]).unwrap_or_default();
    let behind = git_out(root, &["rev-list", "--count", &format!("{}..HEAD", m.commit)]).ok();
    println!(
        "derived-cache: {} file(s) from {} (built at {}{}); functions changed since read \"index out of date\" until `kovan-cli index`",
        m.files,
        url,
        m.commit,
        match behind {
            Some(_) if m.commit == head => " = HEAD".to_string(),
            Some(n) => format!(", {n} commit(s) behind HEAD"),
            None => ", not in this clone's history".to_string(),
        }
    );
    Ok(())
}

/// Without the network feature there is no download.
#[cfg(not(all(feature = "lookup-net", not(target_os = "android"))))]
fn derived_cache_fetch(_root: &std::path::Path, _url: Option<String>) -> Result<(), String> {
    Err("derived-cache-fetch needs kovan built with the `lookup-net` feature".into())
}
