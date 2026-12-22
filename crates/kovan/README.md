# kovan

**KOVAN** — **K**nowledge **O**riented **V**&V **A**nalysis for **N**uclear
**S**ciences.

> **On crates.io (2026-10-07):** the KOVAN app is published as
> `knowledge-oriented-vv-analysis-for-nuclear-sciences-kovan`, its backronym
> spelled out (`kovan` on crates.io is an unrelated crate). Install it with
> `cargo install knowledge-oriented-vv-analysis-for-nuclear-sciences-kovan`;
> the binaries are still `kovan`, `kovan-cli` and `kovan-tui`, and the library
> is still `kovan`.

> ⚠️ **Research, education and V&V only.** Not for nuclear facility operation,
> reactor control, licensing, safety-critical decisions or emergency response.
> See the workspace `RESPONSIBLE_USE.md`.

**Scope.** KOVAN is OUTRAM PARK's knowledge-management application: a
literature mind map and PDF reader, a graph and table digitiser, the code
map, the call graph, and the Code Review in which humans sign review stamps
on functions. **The one question it answers:** how does a piece of the
literature connect to the code that implements it, and how far has a human
checked that code?

**Knowledge it makes studyable.** KOVAN is where the vision's artifacts are
joined: a paper in the standard corpus (133 `CorpusLiterature` entries
hardcoded in `../kovan-notes/src/corpus.rs`) sits on the same concept tree as the modules
tagged with that concept; a figure digitised from it keeps its provenance;
and every function in the workspace has a call graph, its tests and a
review state that a person can open, read and challenge. A human review is
a signed `review.md` entry tied to the function's hash, so a stamp goes
stale the moment the code changes. KOVAN presents this evidence; it is
not itself evidence that any physics is right.

**Status:** AI draft (`maturity = 1` in `Cargo.toml`); no function in this
crate carries a human review stamp.

## Knowledge in this crate

See the workspace [vision](../../VISION.md).

| Knowledge artifact | In this crate |
|---|---|
| Scientific literature | The standard corpus's metadata, compiled in (`../kovan-notes/src/corpus.rs`, 133 `CorpusLiterature` entries; PDFs in `crates/kovan-literature/reactor-literature/`); the concept tree it draws comes from `kovan-literature`. Upstream: `kopitiam-pdf` 0.2.5 (AGPL-3.0-only, itself over MuPDF; see [`NOTICE`](NOTICE)) for the PDF reader. The IV&V rung cites NUREG/BR-0167 §3.1. |
| Mathematical equations | None of physics. The digitiser's pixel-to-data calibration (linear or logarithmic per axis) is in `src/digitiser/calibration.rs`; its error metrics are stated in `tests/digitiser_synthetic.rs`. |
| Source code | `src/app/` (the GUI), `src/tui/`, `src/commands/` (`kovan-cli`), `src/digitiser/`, `../kovan-review/src/stamping/` (review stamps, carry-forward, user management), `../kovan-notes/src/corpus.rs`, `src/mindmap*.rs`, `../kovan-review/src/scip.rs`, `../kovan-notes/src/zotero/`, and the three binaries in `src/bin/`. |
| Interactive simulations | None of physics. Interactive tools: the `kovan` GUI (Mindmap, Code Map and Code Review tabs), `kovan-tui`, and `kovan-cli`; the browser Code Review is `kovan-web`. |
| Visualisations | The literature mind map, the code map (`kovan-cli code-map`, drawn by `kovan_common::code_map::svg`) and the call graph, generated rather than committed; example `examples/digitiser_synthetic_demo.rs`. |
| Verification and validation evidence | `tests/digitiser_synthetic.rs` (self-consistency, measured 2026-08-11: max error 0.138 % of span on linear-linear and log-linear, 0.002765 decades on log-log; says nothing about real scanned figures); [`docs/call-graph-scip-vs-lsp.md`](docs/call-graph-scip-vs-lsp.md) (2026-10-07: SCIP reproduces 99.66 % of the LSP backend's 101,391 edges); `tests/zotero_cli.rs` (schema-compatibility proof); `tests/call_graph_*.rs`, `tests/code_walk_rust_analyzer.rs`, `tests/code_map_tags.rs`, `tests/no_macro_declared_modules.rs` (see Testing, below). |
| Human reviews and corrections | 0 functions carry a kovan human-review stamp. No entry in `docs/human-corrections-to-ai-work.md`. This README keeps its corrections struck through (licence, rung count, the module moves to `kovan-common`). |

The digitiser has self-consistency evidence only and the call-graph backend
a code-to-code comparison; the rest is unit- and end-to-end-tested, and
nothing is human-reviewed.

## What the crate is

The startup screen carries this expansion (`src/app/home.rs`); everywhere else
the plain "KOVAN" is used, per GH issue #35's 2026-09-01 checkpoint §1.

Exactly three binaries in one crate, per the final interface spec on GitHub
issue #30 (2026-08-21): `kovan` (human-facing GUI — ~~the graph digitiser
window~~ **CORRECTED 2026-11-27:** one window with ~~three major tabs, Mindmap,
Code Map and Code Review~~ five major tabs (**CORRECTED 2026-12-16**, #2103):
Consolidate Knowledge, Read Literature, Craft Report, Code Map and Code
Review, of which the digitiser is one page; see
"`kovan`'s GUI, beyond the digitiser window" below and `src/app/tab_groups.rs`), `kovan-cli` (agent-facing CLI), `kovan-tui` (human-facing terminal
UI). `kovan-cli`/`kovan-tui` wrap the same deterministic, offline sibling
`kovan-*` crates — `kovan-discovery`, `kovan-literature`, `kovan-semantics`,
`kovan-codegen`, `kovan-metrics`; the graph digitiser is this crate's own
code (`src/digitiser/`), reachable from all three binaries: `kovan` (GUI
review), `kovan-cli digitise` (fully automatic), and `kovan-tui`'s Digitiser
tab (automatic pass + terminal review).

Consolidated 2026-08-21 from the former separate `kovan-cli` and `kovan-tui`
crates — see `DECISIONS.md` for the merge rationale and each front end's
original design history. The graph digitiser joined the same day, moved
here from `kovan-literature` — see the License section below and `NOTICE`.
The binaries were briefly five (`kovan`, `kovan-tui`, `kovan-gui`,
`kovan-digitise`, `kovan-digitise-tui`) before collapsing to the three above
later the same day, per issue #30's final spec: `kovan-gui` was renamed to
plain `kovan`, the old `kovan` (CLI) was renamed to `kovan-cli` and gained a
`digitise` subcommand absorbing `kovan-digitise`, and `kovan-tui` gained a
Digitiser tab absorbing `kovan-digitise-tui`'s interactive review screen.

See [`docs/kovan.md`](../../docs/kovan.md) for KOVAN's overall design
principles (deterministic-first, local-first, leak-before-break, Android-first) and mission.

> Unverified until validated — see the workspace root `RESPONSIBLE_USE.md`.
> This crate is at the "Prototype" / "Unit Tested" V&V stage: wired to real
> library functionality and covered by unit + end-to-end tests, but not yet
> exercised against a real literature/repository corpus by a human reviewer.

## The Markdown schema (notes, lessons, walkthroughs, recipes)

Every Kovan document is plain Markdown: a `#` heading followed by a fenced
`toml` block with a `[kovan]` table is an **artifact**; `##` is prose; `###`
is data (CSV series or embedded code); the last `##` is the review sign-off.
The same rules cover literature notes, lessons, deep dives, review
walkthroughs and recipes (GitHub #743). The kinds are `paper`, `note`,
`annotation`, `source_reference`, `formula`, `digitised_table`,
`digitised_graph`, `relation`, `mindmap` and, since 2026-10-06,
`lesson_section`, `walk_step`, `code_walk` and `recipe_step`.
`[kovan] origin = "ai" | "human"` (human when absent) records who wrote it,
and `[[relation]]` tables anchor an artifact to literature or to code
(`code:<file>::<Type::name>[@L<line>]`, optional `page`, `quote`, `commit`).
Existing notes parse and re-serialise unchanged. The reference with worked
examples is `docs/site/kovan-schema/index.html`, published on the workspace's
GitHub Pages site; the parser's own docs are in ~~`src/artifact.rs`~~
`crates/kovan-core/src/artifact/literature.rs` (**CORRECTED 2026-12-15**:
moved to kovan-core by #2119; `kovan::artifact` re-exports it).

## License — AGPL-3.0-only (~~differs from the workspace default~~ **the workspace default since 2026-10-20, gh:#973**)

`kovan` is licensed **AGPL-3.0-only**, ~~not the workspace's usual
GPL-3.0-only — the one deliberate exception in this repository~~ (**CORRECTED 2026-10-20:** all 48 crates are AGPL-3.0-only now). It depends
on [`kopitiam-pdf`](https://github.com/theodoreOnzGit/kopitiam) (also
AGPL-3.0-only), the pure-Rust PDF page rasterizer this crate's PDF-reader
work (GitHub issue #30) is built on. See [`NOTICE`](./NOTICE) for the full
relicense record, `kopitiam-pdf`'s provenance, and — importantly — the
workspace-boundary rule it sets: no other crate in this repository may take
`kovan` as a dependency without re-examining that boundary first.

## Credit: Scilab and Xcos

The Codegen tab's layout takes ideas from **Scilab** and its block-diagram
editor **Xcos** (Dassault Systèmes and the Scilab contributors; originally
INRIA), <https://www.scilab.org>: a palette of blocks beside the canvas,
diagrams read from left to right, and an overview of the whole diagram.
**Ideas only: no Scilab or Xcos code, icons or other files are used**, and
kovan is not affiliated with or endorsed by them. Scilab is free software
under its own licence, GPLv2.

## Code on the Mindmap

A concept's **Add hyperlink** also offers the functions and types of the
mounted code repositories. Double-click a code card to open it in Code
Review; calls between linked cards are drawn from Code Review's built graph,
and a card whose function is gone is marked missing.

## Credit: texlab

The equation writer's LaTeX completion (type `\` or `\begin{` in Insert
mode; Enter accepts) is ported from **texlab**
(<https://github.com/latex-lsp/texlab>, Eric and Patrick Förster and
contributors, GPL-3.0). Details and the data's provenance: `NOTICE`.

## The concept tree: four levels

**Decided by the maintainer on 2026-10-06 (GitHub #724, #726, #727, #729).**
Kovan organises nuclear knowledge in one concept tree, shared by its two
master tabs: **Literature** (the default) and **Code Review**. Every node is
a concept; code never appears as a node.

| Level | What it is | Where it comes from | Path segment | Who changes it |
|---|---|---|---|---|
| **1** | The **19 IAEA infrastructure issues** | IAEA Nuclear Energy Series NG-G-3.1 (Rev. 1), *Milestones in the Development of a National Infrastructure for Nuclear Power*, 2015, §3.1–3.19 | numbered so `NN` is §3.NN: `02-nuclear-safety` | frozen |
| **2** | **Regulatory review categories**: the chapters a regulator reviews under each issue | NUREG-0800 (SRP), NUREG-1537 Part 1, NUREG-1520, NUREG-1555, NUREG-0654/FEMA-REP-1, RG 1.232, ORNL/TM-2018/976 (MSR), 10 CFR 50/52/53; where the NRC is silent, the Milestones text itself | plain words, no number: `nuclear-design` | the maintainer, rarely |
| **3** | **Concepts**, nesting as deep as needed | the sub-sections of those documents, plus concepts outram-park's code needs that they only imply (`origin = "outram-park"`, each with a `why`) | plain words: `neutron-transport/delta-tracking/majorant` | agents propose, the maintainer approves; backwards compatible once published |
| **4** | **Implementations**: which code implements a concept | generated by kovan from `kovan-concept: <path>` lines in each module's doc comment; world implementations (OpenMC, NJOY2016, GeN-Foam, …) listed first and credited, outram-park's after, each with its maturity rung | crate and module | the code itself; bleeding edge, follows `develop` |

A full path reads:

```text
02-nuclear-safety/nuclear-design/neutron-transport/delta-tracking/majorant
└ L1 (IAEA §3.2)  └ L2 (SRP 4.3,    └ L3 concept ……………………………
                    NUREG-1537 4.5)
```

**Rules that bind the tree**

- **Every node cites its source** by document and section (and page where
  the document gives one). A source names a `[[document]]` whose file is in
  the standard corpus (`reactor-literature/kovan-standard-open-corpus/`) or,
  for documents that may not be redistributed (the IAEA ones), the
  maintainer's private corpus, cited only.
- **One home, many links.** Each concept has one home path; `cross_links`
  (dotted on the map) name every other node it belongs to. An
  **aspiration** link (dashed) marks what outram-park work aims to support but
  is not validated, risk-assessed or licensed for, with its prerequisites
  stated.
- **Empty is greyed, not hidden.** A node with nothing classified under it is
  greyed; a "show empty nodes" toggle hides or reveals them. "Greyed" is per
  tab: no literature in Literature, no outram-park implementation in Code
  Review.
- **outram-park appears in Literature only through peer-reviewed
  publications** (today: TUAS, Ong, Xiao & Peterson 2025,
  doi:10.1016/j.jandt.2025.03.006), which enter the standard corpus. Unpublished
  work is visible only in Code Review.
- **Implementation maturity** (level 4) is shown as one of ~~four~~ five
  rungs: (1) AI translated or constructed, (2) AI V&V, (3) human reviewed,
  (4) human V&V (a human builds a code-to-code verification or validation case
  through the API or GUI), **(5) independent V&V (IV&V)** (**CORRECTED
  2026-10-08**, GitHub #809: the review engine derives rung 5, which this
  list omitted): a rung-4 V&V case written and verified by hand by a
  qualified reviewer from an organisation "both technically and managerially
  separate from the organization responsible for developing the software"
  (NUREG/BR-0167 §3.1 p. 6), shown by registry organisations and the
  reviewer's signed separation attestation with a GitHub issue as its audit
  record. ~~Rung 5 was a second independent review stamp~~ (the 2026-10-07
  rule, never used). Rules: `kovan_common::review::ivv`. Handwritten code
  starts at rung 3.
- **Compatibility.** Levels 1–2 change rarely; level 3 never breaks a
  published path (a move leaves an alias, a deletion becomes `deprecated`);
  level 4 follows the code and is regenerated, with a staleness check.

**Where it lives: in `kovan-literature`** (`crates/kovan-literature/`, beside the
corpus it cites; that crate builds for `wasm32-unknown-unknown`, which the
browser build of Code Review needs, and this crate does not)

| File | Holds | Checked by |
|---|---|---|
| `../kovan-literature/src/concept_skeleton.toml` | levels 1–2 and the `[[document]]` list | `tests/concept_skeleton.rs`: 19 L1 nodes in IAEA order, unique paths, parents exist, L2 unnumbered, every source a declared document, every standard-tier file present in the corpus, every cross-link resolves |
| `../kovan-literature/src/concept_proposals.toml` | level-3 concepts (`status`: proposed / approved / deferred) and the seed `kovan-concept` tags for level 4 | `tests/concept_proposals.rs`: parents and sources exist, origins valid, cross-links and aspirations resolve, every tagged module exists on `develop` |
| `../kovan-literature/docs/concept-proposals.md` | the review document, generated from the TOML (`KOVAN_REGENERATE_PROPOSALS=1 cargo test --release -p kovan-literature --test concept_proposals`) | the same test fails if it is stale |

**Status (2026-10-06).** Levels 1–3 are reviewed and approved: 19 issues,
89 level-2 categories and ~~263 concepts~~ (3 deferred awaiting sources), with
over 90 cross-links. **CORRECTED 2026-11-27** — `concept_proposals.toml` now
holds 309 `[[concept]]` entries (306 `approved`, 3 `deferred`) and 192
proposed `[[implementation]]` entries; the skeleton still has 108 nodes
(19 + 89). Counted in the TOML files; cross-links not re-counted. ~~**Kovan does not read the tree yet**~~ **Since
2026-10-06 Kovan's standard mind map is levels 1–3 of this tree**, replacing
the 44 hand-written `nuclear-engineering/...` topics: `kovan-literature`'s
`concept_tree` module parses both TOML files once into a typed `ConceptTree`,
and Kovan's `corpus.rs` draws it under one virtual root, "Nuclear knowledge
(IAEA Milestones)" (id `corpus:concept/iaea_milestones`), in the map's
existing style. Node ids are the concept paths themselves, so a `kovan.toml`
classification such as `02-nuclear-safety/nuclear-design/neutron-transport`
resolves directly; cross-links are drawn as built-in, read-only link cards;
deferred concepts are in the tree and flagged. Every `[[document]]` the tree
cites is a standard-corpus literature entry (its metadata is compiled into
Kovan; the PDF opens from the `reactor-literature` checkout when one is
present), the two IAEA ones as citation-only entries, so the map needs
neither the corpus checkout nor the private repository. A user's own
`topics/` folders (including old `nuclear-engineering/...` ones) keep working
as the user's topics. With a Kovan folder open, the Mindmap opens one level up
(#1900), on the top level, where the "Nuclear knowledge (IAEA Milestones)"
card (which drills into the 6/7/6 chart) and the folder's own topics, such
as nuclear-engineering, sit side by side; with no folder it opens on the 19
IAEA topic areas as before. Still to do: ~~the Code Review tab,~~ level-4 generation
from code tags, the drift report, the maturity rungs (#729), the "show empty
nodes" toggle (the model's `corpus::has_literature` /
`has_classified_literature` are the hook), and source hyperlinks on cards.
**CORRECTED 2026-11-27** — the Code Review tab exists (`View::CodeReview`,
`src/app/nav.rs`). The other items were not re-checked.

## Install / run

**Prebuilt binaries (2026-12-18).** The manual `kovan binaries` workflow
(`.github/workflows/kovan-binaries.yml`) builds `kovan`, `kovan-cli` and
`kovan-tui` for Linux x86-64 (glibc 2.35+), Windows x86-64 and macOS Apple
silicon, as run artifacts kept 90 days (it does not touch releases). Start it
from Actions → "kovan binaries" → "Run workflow", or `gh workflow run
kovan-binaries.yml --ref main [-f ref=v0.0.8]`; the root README says how to
download them and attach them to a release. The macOS build is not
notarised: run `xattr -dr com.apple.quarantine <folder>` once.

From source:

```bash
# CLI (agent-facing)
cargo install --path crates/kovan --bin kovan-cli
kovan-cli --help

# or without installing to ~/.cargo/bin:
cargo build --release -p knowledge-oriented-vv-analysis-for-nuclear-sciences-kovan --bin kovan-cli
./target/release/kovan-cli --help

# TUI (human-facing)
cargo build --release -p knowledge-oriented-vv-analysis-for-nuclear-sciences-kovan --bin kovan-tui
./target/release/kovan-tui

# GUI (the graph digitiser window — see "Graph digitiser" below)
cargo build --release -p knowledge-oriented-vv-analysis-for-nuclear-sciences-kovan --bin kovan --features gui
./target/release/kovan
```

Optionally, bring your shell up to a useful baseline for working in this
repository:

```bash
kovan-cli setup             # installs any of a curated tool list (rg, fd, bat, ...) missing from PATH
kovan-cli setup --dry-run   # report what would be installed, without installing anything
```

`kovan-cli setup` is an explicit, online, desktop-scope convenience — see
"`setup`" below. It never runs automatically and has no bearing on the rest
of this crate's offline/Android-clean operation (see "Android").

### Windows: local drives only, not network shares

**On Windows, kovan is not supported on a network share** (a `\\host\share`
path, mapped to a drive letter or not). Keep the workspace, the kovan folder
and the literature on a local drive; any drive letter works.

The reason is the path form (GitHub #834). On Windows a resolved path comes
back as `\\?\C:\...`. kovan resolves paths with `dunce::canonicalize`, which
returns the ordinary `C:\...` for a local drive and leaves a share as
`\\?\UNC\host\share\...`. Given a `\\?\` workspace root, `cargo metadata`
spells the members two ways and `rust-analyzer scip` indexed 31 of this
workspace's 48 crates (measured 2026-10-11; with the plain root, 48 of 48).
A share has not been tested and is expected to fail the same way. Linux and
macOS have one path form and are not affected.

### Linux: dropping PDFs onto the window under Wayland

On KDE Plasma under Wayland, dropping a PDF onto the window does nothing
(maintainer report, 2026-12-16; GitHub #2092). It works on Windows. Use
**Import** instead, or start kovan under XWayland with
`WAYLAND_DISPLAY= kovan` (not yet tried on Plasma). The cause is most likely
winit's Wayland backend, under egui, not kovan; it is not being fixed here.

## `kovan-cli` — CLI commands

```text
kovan-cli discover --root . --kind source
kovan-cli search   --path src/lib.rs --pattern "fn \w+"
kovan-cli search   --root . --kind source --pattern "fn \w+"
kovan-cli scan     --root . --lang rust
kovan-cli methods
kovan-cli symbols  . --lang rust
kovan-cli symbols  . --lang rust --markdown
kovan-cli summary  . --lang rust
kovan-cli gen root newton-raphson
kovan-cli lit import paper.pdf --json-out doc.json
kovan-cli lit bibtex doc.json
kovan-cli lit outline paper.pdf
kovan-cli zotero formats
kovan-cli zotero import ~/Zotero --to ~/my-kovan-folder --dry-run
kovan-cli zotero import ~/Zotero --to ~/my-kovan-folder
kovan-cli zotero import library.ris --to ~/my-kovan-folder
kovan-cli zotero export --format bibtex --from ~/my-kovan-folder -o library.bib
kovan-cli zotero duplicates ~/my-kovan-folder
kovan-cli zotero search ~/my-kovan-folder "pebble bed"
kovan-cli setup --dry-run
kovan-cli digitise --image fig7.png --x-scale log --x-range 1,1e6 \
    --y-scale log --y-range 0.1,10 --figure "Fig. 7" --json fig7.json
kovan-cli code-walk --from crates/x/examples/demo.rs::main --to crates/x/src/geom.rs::Sphere::distance
kovan-cli code-walk-check crates/x/docs/lessons --update
kovan-cli code-map --format svg -o code_map.svg
kovan-cli code-map --format json -o code_map.json
kovan-cli call-graph --crates outram-park-digital-twin-engine,boon-lay -o call_graph.json
kovan-cli review ivv
kovan-cli review carry-forward --from refs/pull/12/head
kovan-cli review justify crates/x/src/lib.rs::f --verdict ok --evidence "kovan-cli test: 3 passed"
kovan-cli review justifications f
```

Every command's own `--help` documents its flags; the summary below is the
map of what wraps what.

### `discover` / `search` / `scan` — `kovan-discovery` / `kovan-semantics`

- `discover --root <dir> [--kind source|markdown|pdf|metadata]` — walk `root`
  honouring `.gitignore`, print one matching path per line (sorted,
  deterministic).
- `search` — regex search, two modes:
  - `--path <file> --pattern <re>` — search a single file.
  - `--root <dir> [--kind <k>] --pattern <re>` (root defaults to `.`, kind to
    `source`) — search every file of that kind under `root`
    ([`kovan_discovery::search_repository`]).
  - `--path` wins if both are given. Both print ripgrep-style
    `path:line:column: text`.
- `scan --root <dir> --lang rust|cpp|python|fortran` — the cheap
  ripgrep-first "probable definition line" pre-filter
  ([`kovan_semantics::rough_definition_scan`]); prints `path:line: text`.

### `symbols` / `summary` — `kovan-semantics`

- `symbols <root> --lang <lang> [--markdown] [--out <path>] [--name <name>]`
  — catalogue the repository's symbols
  ([`kovan_semantics::catalogue_symbols_detailed`]). Default output is
  line-oriented (`path:line: kind qualified_name`); `--markdown` (or passing
  `--out`) renders the full `symbols.md` artifact
  (`docs/kovan.md`, "Outputs") instead.
- `summary <root> --lang <lang> [--id <id>] [--name <name>] [--out <path>]`
  — render `repository-summary.md`. There is no persisted `KovanRepository`
  catalogue yet, so the repository record is synthesised from `root`'s
  directory name (or `--id`/`--name`) and `--lang`.

Both commands are as fast/approximate as the underlying ripgrep-first
extractor — see `kovan-semantics`'s crate docs for known limits (textual
brace/keyword tracking, no macro expansion).

### `gen` — `kovan-codegen`

`gen <family> <method> [--out <path>]`, one nested subcommand per method
family (mirrors `kovan-cli methods`'s grouping):

```text
kovan-cli gen root       <bisection|regula-falsi|illinois|pegasus|secant|newton-raphson|brent>
kovan-cli gen linear     <jacobi|gauss-seidel|sor|conjugate-gradient|bi-cg-stab|gmres|lu|qr|cholesky>
kovan-cli gen nonlinear  <newton|quasi-newton|broyden|trust-region>
kovan-cli gen ode        <euler|rk2|rk4|dormand-prince|backward-euler|crank-nicolson>
kovan-cli gen pde        <poisson1d-finite-difference|diffusion1d-finite-volume|boundary-condition-scaffold>
```

Prints the generated Rust source to stdout, or writes it to `--out <path>`.
Catalogue entries not yet backed by a template (see `kovan-cli methods` for which
ones) fail with a `CodegenError::Unimplemented` message on stderr and a
non-zero exit code — this is expected, not a bug in the CLI.

### `methods` — the full `kovan-codegen` catalogue

Lists every method in every family with a `ready`/`not-implemented` tag
(whether [`kovan_codegen::generate`] actually emits source for it yet).

### `lit` — `kovan-literature`

Implements the canonical workflow from `docs/kovan.md`, "Literature
Workflow": `PDF → Markdown → KovanDocument → BibTeX`. The Rust
`KovanDocument` struct is authoritative; `lit bibtex` only ever *renders*
from it, never the reverse.

- `lit import <pdf> [--json-out <path>] [--markdown-out <path>]` — extract
  metadata and generate the Markdown body
  ([`kovan_literature::extract_metadata`]), print a line-oriented summary
  (`id`, `slug`, `visibility`, `document_type`, `title`, `authors`, `year`,
  `doi`, `keywords`, `markdown_chars`, `markdown_lines`). `--json-out` writes
  the full `KovanDocument` as pretty JSON (the canonical on-disk form,
  re-readable by `lit bibtex`); `--markdown-out` writes just the generated
  Markdown body.
- `lit bibtex <input>` — emit a BibTeX entry. If `<input>` ends in `.json`,
  it is read back as a `KovanDocument` (e.g. one written by
  `lit import --json-out`); otherwise it is treated as a source PDF and its
  metadata is extracted first. Prints the entry to stdout.
- `lit outline <pdf>` — print the Markdown heading outline of a PDF, one
  heading per line (`#`-repeated-by-level, a space, the heading text). Can be
  empty for a PDF with no high-confidence headings — that is a correct,
  documented result of `kovan-literature`'s deliberately conservative heading
  detection (see its crate docs), not a CLI bug.

### `zotero` — Zotero import and export (`commands::zotero`, `kovan::zotero`, GitHub #752)

Wires the Zotero port (epic #747) into a Kovan folder. Nothing here
re-implements Zotero: the data folder is read by
`kovan_literature::zotero::local_library`, files by the ported Zotero
translators (`kovan_literature::zotero::translators::Translator`), items
become `KovanDocument`s through kovan-common's conversion, the loss report
is kovan-metrics', duplicates are kovan-semantics' port of Zotero's
duplicate detection and the search is kovan-discovery's port of the quick
search. The CLI only acts on the paths you give it.

- `zotero formats` — every translator, one per line:
  `format-name<TAB>import|export|import,export<TAB>label<TAB>.ext`. Listed
  from `Translator::ALL`, so a newly ported translator appears with no CLI
  change.
- `zotero import <source> --to <kovan folder>` — `<source>` is a Zotero data
  folder (the folder holding `zotero.sqlite`; read through an in-memory
  copy, so Zotero may stay open, but close it for an exact snapshot) or a
  file in any importable format (detected as the translation-server does,
  or named with `--format`). Options: `--include-trashed`,
  `--copy-attachments` (copy each PDF into the folder's proprietary
  repository; default: reference it where Zotero keeps it), `--dry-run`
  (print the counts, write nothing), `--init` (create the Kovan folder),
  `--topic <path>` (file the papers under a topic; default `unsorted`),
  `--base-attachment-path <dir>` (Zotero's linked-attachment base
  directory). Prints `papers`, `already_present`, `renamed`, `written`,
  `attachments_copied`/`_referenced` and the report path.
- `zotero export --format <name> [--from <kovan folder | .json | folder>...]
  [-o <file>] [--force]` — every export translator. A paper imported from
  Zotero exports **losslessly** (its stored Zotero item); a `.json`
  `KovanDocument` goes through the KovanDocument → Zotero item conversion;
  a paper ingested from a PDF (no document file) goes through its
  bibliography entry and the ported BibTeX import. `-o` is never
  overwritten without `--force`; without `-o` the export goes to stdout.
- `zotero duplicates <corpus>...` — report the sets of probable duplicates
  (report only; nothing is merged).
- `zotero search <corpus> <text> [--mode title-creator-year|fields|everything]`
  — Zotero's quick search; prints `citekey<TAB>title` per match.

**Where imported items land** — the layout ingestion already uses, so the
index, Wiki, mind map and PDF reader see them unchanged:

```text
<kovan folder>/
├── bibliography.bib                      one entry per paper, appended (existing bytes kept)
├── papers/<year|undated>/<citekey>/
│   ├── kovan.toml                         paper entity: access "restricted", topic "unsorted"
│   ├── <citekey>.md                       the usual Markdown stub
│   └── <citekey>.kovan-document.json      the full KovanDocument, Zotero item included (new, additive)
├── literature/proprietary/<citekey>.pdf   only with --copy-attachments
└── zotero-imports/<UTC time>.md           the import report
```

The citekey is the item's `citationKey`, else `<first author><year>`
(sanitised), with `a`, `b`, … appended when taken. **Never overwrites**:
every file is created new, a document already in the folder (same
`zotero:<KEY>` id) is reported and skipped, and the bibliography is appended
to rather than re-rendered. **Schema-safe** (maintainer rule, #747): no
existing file format changed; the document file is kovan-common's existing
`KovanDocument` JSON. **Data policy:** a target inside the outram-park-backend
repository or a `reactor-literature` folder is refused unless
`--allow-inside-repo` is given; imported papers are `restricted`.

#### Importing your Zotero library

1. Find your Zotero data folder: Zotero, *Settings → Advanced → Files and
   Folders → Data Directory Location* (usually `~/Zotero`).
2. Preview: `kovan-cli zotero import ~/Zotero --to ~/my-kovan-folder --dry-run`
   (add `--init` if `~/my-kovan-folder` is not a Kovan folder yet). Nothing
   is written.
3. Import: the same command without `--dry-run`. Read the report it names
   under `zotero-imports/`: what was imported, skipped (trash, standalone
   notes, annotations, collections, saved searches) and which fields kovan's
   own document fields do not carry (all of them are still in the document
   file, so an export gives them back).
4. Re-running is safe: items already imported are skipped.
5. Export any time: `kovan-cli zotero export --format ris --from ~/my-kovan-folder -o all.ris`.

To check the import against your real library without writing into any
Kovan folder, run the opt-in test, which imports into a temporary folder
(deleted afterwards) and prints counts only:

```bash
KOVAN_ZOTERO_DATA_DIR=~/Zotero cargo test --release -p knowledge-oriented-vv-analysis-for-nuclear-sciences-kovan --test zotero_cli \
    opt_in_real_library_import_counts -- --nocapture
```

### `setup` — curated external CLI tools (`commands::setup`)

`setup [--dry-run] [--force]` installs a small, hard-coded, easily-extended
list of useful external Rust CLI tools via `cargo install`, skipping any
whose binary is already on `PATH`:

| crate (`cargo install <crate>`) | binary | purpose |
|---|---|---|
| `eza` | `eza` | modern `ls` replacement (colour, git status, tree view) |
| `ripgrep` | `rg` | fast recursive regex search — what `kovan-discovery`/`kovan-semantics` shell out to |
| `fd-find` | `fd` | fast, user-friendly `find` replacement |
| `bat` | `bat` | `cat` with syntax highlighting and git-diff markers |
| `tokei` | `tokei` | fast source-code line counter / per-language breakdown |
| `gitoxide` | `gix` | pure-Rust git implementation CLI (cross-platform, no system libgit2) |

- `--dry-run` — report which tools are already present vs. would be
  installed; installs nothing.
- `--force` — reinstall even if the binary is already on `PATH`.
- A missing `cargo`, a network failure, or a non-zero `cargo install` exit
  are all caught per-tool and reported (`[FAILED] <tool> — <reason>`) rather
  than panicking; one failing tool never stops the rest. The command exits
  non-zero only if at least one requested install genuinely failed.

**`setup` is explicit, online, and desktop-scope** — no other `kovan-cli`
subcommand calls it, it is never run automatically, and it does not affect
the rest of this crate's offline/Android-clean core operation (below). On
Android it detects PATH presence normally but no-ops the actual install
(there is no meaningful `cargo install`-a-dev-tool host on-device).

### `code-walk` / `code-walk-check` — call chains for the lessons (`commands::code_walk`)

Rust-analyzer-backed (needs `rust-analyzer` on PATH; uses the same warm
`lsp-daemon` as `def`/`sig`/`refs`). GitHub issue #523.

```text
# concept path: the shortest chain(s) of workspace calls between two functions
kovan-cli code-walk --from crates/outram-mc-libs/examples/godiva_keff_endf_local.rs::main \
    --to crates/outram-mc-libs/src/physics/keff.rs::transport_history
# exhaustive tree: everything an entry point reaches within --depth hops
kovan-cli code-walk --from crates/outram-mc-libs/src/physics/keff.rs::transport_history --depth 2
# formats: --format markdown (default) | mermaid | both | json
# a hop filled in by hand (repeatable):
kovan-cli code-walk --from A.rs::f --to B.rs::g --hand "A.rs::f -> B.rs::Impl::m | trait dispatch, read by hand"
# lessons: regenerate every <!-- code-walk: ... --> block, fail if stale
kovan-cli code-walk-check crates/outram-mc-libs/docs/lessons [--update]
```

- A function is `path/to/file.rs::name`, or `path/to/file.rs::Type::name`
  when the bare name is ambiguous in that file. Only workspace code is
  walked; calls into std and dependencies are filtered out (counted in the
  JSON as `external_calls`).
- Each hop: a permalink (`.../blob/@@COMMIT@@/<file>#L<n>`, filled in by
  `scripts/build-pages.sh`), the signature, the first doc sentence, and the
  line it is called from. In tree mode each function is expanded once; later
  calls to it are back-references.
- **Code inline in lessons (since 2026-10-05).** A concept path written into
  a lesson block is rendered as numbered steps, each followed by its code as
  mdBook `{{#include <file>:<start>:<end>}}` (relative to the page): the whole
  function for the last hop (up to 40 lines), and for each caller its
  signature and the lines around the call (or everything down to the call
  when that fits in 30 lines). The reader sees the code without clicking.
  Each snippet carries `<!-- snippet-check: <file>:<line> <text> -->`
  comments, which `scripts/build-pages.sh` verifies without rust-analyzer: a
  range that drifted since the walk was regenerated fails the site build.
  ~~The command line (`code-walk`) and tree-mode blocks (the exhaustive call
  tree, an architecture map) stay link-only.~~ **Since 2026-10-06**
  (maintainer request: every walk on the site shows its code inline as well
  as its links) tree-mode blocks in a lesson show each expanded function's
  code too, with the same ranges and `snippet-check` comments: the signature
  and the lines around each call the tree shows, or the whole function (up to
  40 lines) when it calls nothing shown. A tree is rendered as blocks indented
  by depth rather than a Markdown list, because an included line starts at
  column 0 and would end a list item. Each function's code sits in a
  `<details>` toggle, open for a tree of 15 functions or fewer and folded for
  a larger one so the page stays usable on a phone. The command line
  (`code-walk`) stays link-only.
- **Gaps are explicit.** A call the tool cannot follow is printed as
  `UNRESOLVED(<kind>)` (JSON: `gaps[].kind`): `trait` (resolves to a trait
  method declaration), `closure` (a closure, fn-typed binding or
  `(expr)(..)` call), `macro` (a workspace macro), `no-definition`
  (rust-analyzer found nothing), `other`. Calls *inside* closures, including
  `rayon` closures, are followed; a function passed by name (`.map(f)`) is
  resolved as a function value.
- **Lesson blocks** keep the walk's parameters and the hand-filled hops in the
  opening comment, which the tool never rewrites; only the text between it and
  `<!-- /code-walk -->` is regenerated:

  ```text
  <!-- code-walk: from=crates/x/examples/demo.rs::main to=crates/x/src/geom.rs::Sphere::distance
  hand: crates/x/src/keff.rs::step -> crates/x/src/geom.rs::Sphere::distance | Godiva is a Sphere
  -->
  <!-- /code-walk -->
  ```

  Keys: `from=` (required), `to=` (omit for the tree), `depth=`,
  `format=markdown|mermaid|both`, `max-paths=`. `code-walk-check` fails when
  a block's regenerated output differs (a hop moved, appeared or vanished), a
  path no longer connects, or a hand-filled hop names a function that is
  gone; it notes a hand hop the tool now resolves itself. `--update` writes
  the regenerated blocks instead of failing on a difference.
  `scripts/build-pages.sh` runs the check when a deep dive has a block.
- Ported from `kopitiam callees` (the maintainer's kopitiam, commit
  `dfdf1c4`): breadth-first instead of depth-first, callee bodies found from
  source text instead of `documentSymbol` (whose flat shape here broke
  kopitiam's recursion past hop 1), comments/literals/attributes blanked
  before scanning, every call site resolved. `callers` and `impls` are not
  implemented.

### Human review stamps — signed `review.md` entries, stamped in desktop kovan (GitHub #739, #740)

**CORRECTED 2026-10-10** (#825, maintainer: "there's no review to be
backwards compatible with"): ~~`kovan-cli stamps-check` / `stamps-levels` /
`stamp` and `review/stamps.toml`~~ were removed with `src/review_stamps/`
(the `git` helpers stamping still uses moved to `../kovan-review/src/stamping/git.rs`).
~~`review/stamps.toml` at the workspace root records one `[[stamp]]` per
function~~ A review stamp is a **signed** entry in the function's folder
`review.md`, one per function a **human** reviewed (rung 3) or whose V&V a
human checked (rung 4), hashed over its code and `///` docs
(`kovan_common::review`). Its signature is over the one v3 signed-bytes
format, pinned by a committed fixture (`kovan_common::review::signing`).
Rung 5 (IV&V, GitHub #809) is never a stamp's rung: the review engine
derives it per function (`kovan_common::review::ivv`).
**AI agents never stamp**; stamping is the maintainer's, ~~in desktop kovan
(#740) or~~ with `kovan-cli stamp ... --i-am-the-reviewer`. **CORRECTED
2026-10-10** (#770): desktop kovan's Code Review tab does not write
`review/stamps.toml`; its Stamp button opens the stamp dialog, which writes
a **signed** entry into the function's folder `review.md` (key set-up on
first use, the review wizard, the passphrase; `../kovan-review/src/stamping/`), and the
tab's states come from `review.md` (`stamping::stamp_states`). ~~The
`call-graph --split-dir` data still carries the `stamps.toml` states; the
tab replaces them once loaded.~~ Since 2026-10-10 (maintainer) the
`call-graph --split-dir` data, and so web-kovan on Pages, carries the
`review.md` states too; ~~`review/stamps.toml` is read only by
`stamps-check`, `stamps-levels` and `stamp`~~ (removed, #825). ~~kovan commits nothing: commit `review.md`
yourself (#771).~~ **CORRECTED 2026-10-10** (#771): the tab's **⚑ need you**
panel lists what needs you (directly stale stamps on top, re-confirms,
fixes, moves with batch acknowledge, deletions, and new functions folded
into one row per commit, filtered by agent or human authorship from the
commit trailers), a **Recently reviewed** corner tab and each crate's
maturity in plain English. **Commit and push** (in the panel and on the
stamp dialog's last step) commits only the `review.md` files, and the
`kovan_root.toml` when the dialog registered a key, that kovan wrote in
this session, with a generated message and no agent trailer, and pushes the
current branch; `main` is refused, and a rejected push is merged and pushed
again, never reset (#502's `push_keeping_local`). Logic: `../kovan-review/src/stamping/`
(`queue`, `new_code`, `relocate`, `recent`, `commit_push`, `authorship`).

**Review mode (2026-10-10, #770, #740).** On the Code Review tab, select a
function and press **Review >** (or **Review this walk >** for everything
under it, bottom-up, with the walk's size and a huge-walk warning shown
first). The map gives way to the function's source, or its unified diff
since the last review (and each changed callee's diff for an inherited
stale), with the folder's `review.md` on the right: only this function's
entries are editable, and only their comments. Line numbers select lines
for a highlight (an annotation entry anchored with Hypothesis selectors);
Upstream opens the ported-from file in the browser; Quick fix edits the
function's own lines in kvim. ~~Stamp is refused while a callee lacks a valid
stamp (bottom-up is enforced)~~ **CORRECTED 2026-11-01** (GitHub #1106,
tentative stamps): Stamp is allowed while a callee lacks a valid stamp; the
stamp reads **tentative: waiting on stamps underneath** and turns valid by
itself, with no re-stamp, once everything underneath it (transitively) is
valid; a recursion group turns valid together. It does not count until
then. Stamp is refused when the code changed while it was reviewed. Save keeps what was written to `review.md`; Cancel puts it back
as it was on entering. Logic: `../kovan-review/src/stamping/review_mode/`; drawing:
`src/app/review_mode_panel.rs`.

Added 2026-10-13 (#857): the reviewed source is drawn with syntax colours
(also in kovan-web's source panel), and the quick-fix editor is a code
buffer: syntax colours, new lines indented with spaces for Rust, and names
completed on Ctrl+N / Ctrl+P (Enter accepts, Esc closes; the list never
opens by itself. ~~It opened as you typed, with Tab to accept~~, changed
the same day on the maintainer's word).
In it `:w` saves and stays open, `:q` closes, `:wq` saves and closes.
Right-click a function whose stamp is stale only because something it
calls or uses changed (a function, a type or a constant) and choose
**Quick stamp**: it shows what changed there and renews the stamp with the
same answers, without the wizard. It is refused while a reaching test
fails; ~~or while the changed item has no valid review of its own~~ (since
2026-11-01, #1106, it is then allowed and reads tentative).
**No language server is started**: colours come from the `kopitiam-syntax`
line lexer and completion from the cached index (`kovan.toml`), so
completion knows names in this workspace, nearest first, but not types:
after `x.` it does not narrow to the methods of `x`'s type, it knows
nothing from `std` or crates.io, and there are no live diagnostics.

Added 2026-10-12 (#839): right-click a function with a valid stamp and
choose **Add connection…** to connect it to a concept of the standard
corpus. The link is written to the code repository's
`docs/mindmap/connections.toml` (created on the first one; a corrupted
file is replaced fresh, never repaired) and joins the files Commit and push
commits. It is unsigned and not part of the stamp (`../kovan-review/src/code_connections.rs`,
`src/app/connection_picker.rs`). The review wizard offers, and starts
with, "this is a test" answers for a test function (limits, error
handling, test reach, V&V evidence); they are refused on any other
function.

Added 2026-10-13 (#843, first step): a module's **types and constants**
(structs, enums, unions, traits, type aliases, constants and statics) are
on the Code Review map beside its functions, each card saying what it is
in plain words (record, list of cases, interface, shorthand name, named
number); selecting one shows its definition. `kovan-cli index` and
`--refresh` write them into `kovan.toml` with `item` and `shape`; a
struct's or enum's hash also covers the methods written for it in the same
file, so a method change makes its review stale. Not built yet: the
questions a review of one asks (asking to stamp one is refused with that
reason), ~~which functions use which type,~~ and methods written for a type
in another file. **Added 2026-10-13 (step 2):** the index run reads from
rust-analyzer's SCIP index which workspace types and constants each
function names and writes them as `uses` in `kovan.toml` (and in the map
data, where a type unfolds to the functions that use it). The bottom-up
rule covers them: ~~a function cannot be stamped until~~ a function's stamp
is tentative until (#1106, 2026-11-01) the types it uses have a valid
review, and a new stamp records their hashes, so a later change to
a type asks for a re-confirm of its users. A review written before this
keeps its state. A type's `reached_by` lists the tests that use it.
**Added 2026-10-13 (step 3):** types and constants are stamped through the
same wizard with their own questions (~~asking to stamp one is refused~~),
worded without software jargon and each with an engineering example: does
it hold what its description says, can it hold a physically impossible
value (records and lists of cases), is every case listed (lists of cases),
where does the value come from (named numbers), what must every model
behind it guarantee (interfaces), does a test use it. "What happens when
something goes wrong" and "numerical hazards" are not asked of them.

**Rung 4 checks two axes (#855, 2026-10-13):** choosing "a human wrote the
V&V case and verified its result by hand" makes the review a rung 4 review,
and five more questions appear: three on physical accuracy (do the reaching
tests pass, pre-filled from the recorded full test run; would the test fail
if the physics were wrong; is the tolerance justified) and two on usability
(could you use it without reading its source; could you give it a wrong
quantity by accident). An answer that fails an axis leaves the stamp at
rung 3. A rung 4 review written before these questions keeps rung 4 and is
listed in the need-you queue as "rung 4 axes not recorded" until it is
stamped again.

**A skipped number guard can be waived, at a cost (2026-10-14):** "Are the
allowable input ranges guarded?" has one more answer, "No guard, accepted
for research use (not for a safety decision), because: ____". It needs a
typed reason every time. The stamp is allowed, but it is capped at rung 3
whatever the V&V answers say, and the function is listed in the need-you
queue as "a check was waived: capped at rung 3" until a guard is added and
it is stamped again. "A guard is missing" still refuses the stamp. Basis,
read in the standard corpus: NUREG/BR-0167 grades software by use (§1.2;
Level 1 is software "used in a safety decision by the NRC") and lists
"proper handling of boundary conditions, including extreme inputs" among
the objectives of requirements-driven testing (§3.2.4.1, p. 11), so code without
a guard is reviewed and not V&V'd; DOE G 414.1-4 F.5.6 asks safety
software to document "allowable or prescribed ranges for inputs and
outputs". The older "Other: ____" and "No limits apply, explained: ____"
answers are unchanged and carry no cap.

**Code reviews on the mindmap (#844, 2026-10-13):** when the Kovan folder
mounts a code repository (Repository management, `[[repos.code]]`), each
entry a reviewer tied to a standard corpus concept is listed on that
concept's right-click menu, beside its literature artefacts: the entry, the
repository, and the review in words ("rung 3, valid", "changed since
review"). Choosing one opens Code Review on that repository at that entry.
An entry is tied to a concept in Code Review, by **Add connection…** or by
the concept link chosen while stamping; both are stored in the code
repository, nothing in the Kovan folder. The list is collected on a
background thread and again after Code Review was shown
(`src/code_review_artifacts.rs`). Map data written before this change is rebuilt the next time
the Code Review view opens (no rust-analyzer run needed).

Added 2026-10-12 (#838): after a **squash merge or rebase**, the commit a
stamp certifies is no longer in the branch's history, and the stamp shows
as unverified with that reason (a shallow clone shows the same; there the
remedy is a full fetch). The need-you panel lists one **Re-anchor** row per
module (source file). Its window shows your reviews of that module whose
code, doc comment, callees and `Cargo.lock` are unchanged, and signs them
all again at `HEAD` with one passphrase entry, checklists carried over; a
function that changed is listed with the reason and needs Stamp. Commit
the result after the squash (`../kovan-review/src/stamping/reanchor.rs`,
`../kovan-review/src/stamping/reanchor_flow.rs`). ~~**Do not squash or rebase a branch that
holds stamps unless you mean to re-anchor them.**~~ **CORRECTED 2026-10-22**
(#838, #1018): a squash, merge, rebase or cherry-pick no longer needs a
re-anchor when the code is unchanged. `kovan-cli review carry-forward`
writes an unsigned carry-forward record that anyone can re-check, and the
stamp's key moves to the new commit with its signature untouched (see
"`review carry-forward`" below). A stamp whose anchor is gone and whose code
changed shows as changed since review, not unverified.

Added 2026-10-22 (#1020): **the signing key is unlocked once per
session.** The first signing (a stamp, a re-confirm, a re-anchor, an
organisation record or an attestation) asks for the passphrase; kovan then
keeps the unlocked key in memory, never on disk, and later signings ask for
nothing. It locks after 30 minutes without signing (set in the Code Review
tab's **Signing key…** window, saved in kovan's config folder), on
**Lock now** (the strip shows the lock state), and when kovan closes. The
same window **exports** your key, a byte-for-byte copy of its encrypted
`.kovankey` file, to a file you choose, and **imports** one on another
machine: it checks the file's header against its encryption with your
passphrase, accepts only a key the workspace's `kovan_root.toml` already
lists, and never overwrites a different key file. Both sides show the key's
`SHA256:` fingerprint, so you can check it is the same key; there is nothing
new to endorse. kovan sends the file nowhere: carrying it is yours
(`kovan_common::review::signing::session`, `Keystore::export`/`import`,
`../kovan-review/src/stamping/key_panel.rs`).

Added 2026-10-10 (#770): an inherited-stale function (only callees
changed) offers **Re-confirm**: the dialog shows each changed callee's
diff and signs your previous answers again at `HEAD`, without the wizard
(disabled while a reaching test fails; the comments note the re-confirm;
`../kovan-review/src/stamping/reconfirm.rs`). The wizard's **concept finder** links the
concept a function implements (`[[relation]] kind = "implements"`, the
standard concept tree plus the workspace's own topics, seeded concepts
first); a stamp needs either a concept or a no-concept reason, and the
review panel shows the linked concept with its implemented formula, or "no
formula recorded for this concept" (`../kovan-review/src/stamping/concepts.rs`). Review
mode **watches the function's file**: a saved fix re-evaluates the state,
so an open needs fix turns into "fixed, awaiting re-review" without
reopening it (`../kovan-review/src/stamping/review_mode/watch.rs`).

- The hash covers the function's code tokens (parsed with `syn`) and its
  `///` doc text; `//` comments, whitespace and the function's position do
  not count. The exact rule is in ~~`src/review_stamps/parse.rs`~~
  `crates/kovan-common/src/review/rust_items.rs` and
  `crates/kovan-common/src/review/hash.rs` (moved 2026-10-07, #764).
- ~~`stamps-check` prints `VALID`, or `VOID` with the reason, and exits
  non-zero on any `VOID`; `stamps-levels` reports which rung-3/4 tags stamps
  support.~~ Removed (#825). The staleness engine judges every signed
  stamp (`kovan_common::review::engine`); `kovan-cli review ivv` prints
  rung 5.
- One standing review per function and reviewer: a re-review replaces it in
  place, and the earlier one lives only in git history.

### Code Review ▸ User management: reviewers, keys, agents (GitHub #1019)

A tab in Code Review, beside the code map, listing every reviewer and key
in `kovan_root.toml` and every agent that wrote a justification.

- **The list:** each reviewer's role, scope, keys and status, with a warnings
  strip (`Registry::warnings`).
- **One reviewer's page:** who admitted them and when; their standing
  history; each key's fingerprint and replayed history; their stamps and
  coverage.
- **Agents** (`agent:…`) are listed apart and never count as review.
- **My keys on this machine:** the Signing-key panel (#1020), drawn inline.

Every action signs with the session key, and the passphrase is asked only
while it is locked:

- **Admit** (validate a reviewer's own key): as Reviewer, Novice reviewer or
  Maintainer. ~~Any admitted maintainer~~ ~~**Since 2026-11-04 (GitHub
  #1211) the founder only**~~ **CORRECTED 2026-11-05 (GitHub #1249): a
  founder or any admitted maintainer**; admissions signed earlier by any
  maintainer still count.
- **Issue a validated keyfile** (~~founder only, #1211~~ a founder or any
  admitted maintainer, #1249): generate a key for another person, admit it
  in the same write, and save it encrypted under a passphrase the signer
  types (save picker), to hand over; it imports with "Import a key".
- **Organisations & IV&V** (#1211, formerly a separate window): the
  founder signs or retires organisation records (retire appends a signed
  `[[code_review.organisation_retirement]]`; the record stays listed,
  marked retired, and no longer counts); a reviewer signs their separation
  attestation.
- **Key actions:** endorse, retire, un-retire, revoke or mark compromised.
  ~~Retire is unsigned~~ **Since 2026-11-05 (GitHub #1249) retire is
  signed** by the key's owner, a founder or a maintainer. From
  `SIGNED_KEY_RETIREMENT_FROM` (2026-11-06) an unsigned retirement has no
  effect and shows as a warning; an older unsigned one keeps counting and
  is flagged forever.
- **Revoke** a reviewer.
- **Change standing**, as signed `[[code_review.roster_event]]` entries
  (`kovan-roster-event-v1`): edit scope, make maintainer or step down, hand
  over maintainer (optionally stepping down), mark novice, promote to
  trusted.

The admission is never rewritten. A stamp is judged by the role and scope in
force on its own date, so a later change never alters an old stamp's
verdict. A novice's stamp alone shows **"1 of 2: awaiting a trusted
reviewer"** until a trusted reviewer or a maintainer also stamps the
function. The rules are in `kovan_common::review::signing::registry`'s module
doc.

~~**After a founder hands over and steps down,** nobody can admit or sign
organisation records from kovan (#1211 makes them founder-only, and the
founder signs as a maintainer) until founder succession (GitHub #1022).~~
**CORRECTED 2026-11-05 (GitHub #1249):** any maintainer admits, so a
handover no longer stops admissions; organisation records stay
founder-only.

~~**If no maintainer is available,** there is no bypass of the signatures. The
repository owners' route is a reviewed commit declaring a new founder. That
re-roots trust today; a founder-succession record that keeps the old chain
valid is GitHub #1022.~~ **CORRECTED 2026-11-05 (GitHub #1248):**

- **Founders are a list** (`[code_review] founders = [...]`; the old
  `founder = "…"` reads as a one-person list). Any current founder signs
  organisation records.
- **Founders & lineage** (a section of User management): a founder adds
  another founder or retires one (themselves included), each a signed
  `[[code_review.founder_change]]`. A retired founder keeps founder standing
  for everything dated before the retirement, so the old chain still
  verifies. The section shows the founders, the retired founders and the
  **lineage fingerprint** (SHA-256 of the first founders and every founder
  change that took effect; derived, no new file).
- **No founder with an active key?** The maintainers with an active key on
  the opening day elect one (`[[code_review.founder_ballot]]`,
  `[[code_review.founder_vote]]`): more than half of them; with a single
  maintainer only after 14 days; ballots run 30 days, and at the close the
  earliest-admitted voter's candidate wins if it is one of the two leading.
  A ballot is refused or void while any founder has an active key, and
  every ballot shows in the warnings strip.
- **Nobody at all with an active key?** Only then does an unsigned
  `[[code_review.founder_change]]` made by a reviewed commit count, shown
  forever as "trust root replaced by repository commit".
- Forks, recognising other lineages and the recognised-lineages table are
  deferred (GitHub #1248, "Scope split").

### `review justify` / `review justifications` — agents' unsigned justifications (`stamping::justify`, GitHub #1019)

`kovan-cli review justify <function> --verdict ok|not-ok|unsure --evidence
"<text>" [--evidence …] [--by agent:<name>] [--workspace <dir>]` writes an
AI agent's justification of one function, why it looks correct or not and
the evidence, into the function's folder `review.md`. `<function>` is its
`fn:` id or `file.rs::Type::name`; `--by` defaults to `agent:claude` and
must be an `agent:` id (a human reviewer id is refused). The entry:

````markdown
# Justification (agent-drafted, unsigned): twice (agent:claude)

```toml
[kovan]
id = "justification-twice-claude-3f2a9c0d"
kind = "justification"
origin = "agent"
created = "2026-10-22T10:00:00+08:00"
modified = "2026-10-22T10:00:00+08:00"
target = "fn:3f2a9c0d1e4b5a67"

[justification]
path = "crates/demo/src/lib.rs::twice"
by = "agent:claude"
agent_drafted = true
verdict = "ok"
date = "2026-10-22"
commit = "<HEAD, 40 hex>"
hash = "sha256:<the function's hash at HEAD>"
evidence = ["kovan-cli test: 3 passed"]
```

## Agent-drafted, unsigned
…it never counts towards "reviewed", alone or as a second sign-off…
## Verdict: ok
## Evidence
- kovan-cli test: 3 passed
````

It is **never signed**: kovan-cli has no key, no keystore and no signing
command, and the entry type has no signature field. The staleness engine
ignores the kind, so it never makes a function reviewed, never blocks it
and is never a second sign-off; a human may cite it when signing their own
stamp in desktop kovan. One standing justification per agent per function:
a second call replaces the first, which lives on in git history. The
function's file must be committed (the entry records `HEAD` and the hash
there). It is its own kind rather than an unsigned `needs_fix`, because an
open needs-fix blocks its function and is a human's
(`kovan_common::review::review_md`, "Why `justification` is its own kind").

`kovan-cli review justifications [<function>]` lists them, read-only, each
labelled agent-drafted and unsigned, with whether the function's code
changed since, and any unreadable justification with the parser's reason.

### `review ivv` — rung 5, independent V&V, per function (`commands::review_ivv`, GitHub #810)

`kovan-cli review ivv [<function>] [--workspace <dir>]` prints, from
`review.md` judged with signatures enforced, each reviewed function's rung-5
headline (passed, not reached, or "independent V&V not counted"), every
review with its reasons in plain English, the separation attestation's
audit record labelled "audit record (not verified by kovan)" (never
fetched), the `kovan_root.toml` records that do not verify, and the rung-5
rows of the need-you queue. It is read-only: kovan-cli has no signing
command. The same summary is drawn in the review bar of kovan-web and of
desktop kovan's Code Review tab.

Signing happens in desktop kovan. ~~The Code Review tab's **Organisations &
IV&V** window lets a maintainer sign developing-organisation and
reviewer-organisation records~~ **CORRECTED 2026-11-04** (GitHub #1211):
the **Organisations & IV&V** sections of Code Review ▸ User management let
~~the **founder**~~ **any founder** (GitHub #1248) sign, and retire, developing-organisation and
reviewer-organisation records (records signed earlier by another
maintainer still count, and are marked so), and an independent reviewer sign a separation
attestation naming a GitHub issue as its audit record. The stamp dialog lets
the reviewer pick which of their own signed attestations a review relies on
(none by default). Every record is appended to `kovan_root.toml` as text,
with comments kept. ~~Kovan does not resolve concept areas yet, so desktop
kovan, kovan-web and this command show "the function has no known concept
area" on every review, and no function reaches rung 5 there.~~
**CORRECTED 2026-10-10** (#770, #810): a function's concept areas are the
concepts its reviews link with an `implements` relation, chosen in the stamp
dialog's concept finder (a qualification covers a concept at its node or
any ancestor). A function whose reviews link no concept still shows "the
function has no known concept area" and cannot reach rung 5.

### `review carry-forward` — stamps survive squash, merge, rebase and cherry-pick (`stamping::carry_forward`, GitHub #838, #1018)

`kovan-cli review carry-forward [--from <ref>] [--to <ref>] [--workspace <dir>]`
is run after reviewed code reaches a branch (by CI on a push to `develop` or
`main`, or by hand). For every signed stamp whose commit is not in the
history of `--to` (default `HEAD`), it hashes the function at `--to`; when
that equals the signed `hash`, it writes an **unsigned** record `{stamp,
target, path, hash, from, to}` to `kovan_carry_forward/<to>.toml` at the
workspace root, and the stamp's key moves to `to`. The signed stamp is never
edited. A function that changed gets no record and goes stale. A regular
merge keeps the original commit in history and writes nothing. Commit the
file afterwards. `--from <ref>` (the review branch, or `refs/pull/<n>/head`)
limits the run to stamps from there and fetches it when missing, which also
brings the original commits back for the signing-time check (#783); without
them that check reads "not checkable (squashed)". Each hop of review branch
→ `develop` → `main` is its own record.

`kovan-cli review carry-forward --check` re-verifies every record with no
key and exits non-zero when one does not verify: a record whose hash is not
the signed one, which names another function, or whose function at `to`
hashes otherwise is rejected and carries nothing. The record format and
why one file per `to` commit is in `kovan_common::review::carry_forward`.

### `site-index` — full-text search of the built Pages site (`site_search`, GitHub #876 item 8)

```bash
kovan-cli site-index target/pages      # writes target/pages/search-text.json
```

Walks the built site, skipping `api/`, `code-review/` and mdBook's
`print.html`, `404.html` and `toc.html`. For each page it reads `<main>`, with
the sidebar, scripts and the site banner removed, and writes the pages, a
first-paragraph preview and an inverted index (term → `[page, weight]`,
weighted title > heading > body). The landing page's search box
(`docs/site/search.js`) answers a query from it by prefix-AND.
`scripts/build-pages.sh` runs it after every page is built. The tokeniser is
shared with `search.js` through `docs/site/search-tokenise-fixture.json`,
which is checked on both sides.

### `code-map` — the workspace's code map (`commands::code_map`, GitHub #734)

Every crate placed by the `[package.metadata.kovan]` tag in its
`Cargo.toml` (row, topic, fidelity, maturity, higher-rated modules and,
optionally, the crate's backronym (#815); the tags are documented in
`tests/code_map_tags.rs`), with its required dependencies.
`--format json` (default) writes the data, `--format svg` the drawn map:
the outram-park root, one box per row-4 app, the topic boxes as columns
through rows 3 and 2 with fidelity high to low left to right, the shared
utilities base and the knowledge-management side box. Built from
`cargo metadata --no-deps`; **rust-analyzer is not used**. The same
`Cargo.toml`s give byte-identical files. The library is `kovan::code_map`
(model, `layout::layout`, `svg::render`), plain serde + std. The Pages
build (`scripts/build-pages.sh`) writes both files for the site's
`code-map/` page; the desktop app's **Code Map** view draws the same layout.
Since #780 that view opens any Rust workspace or crate (untagged crates are
greyed placeholders in the base row) and keeps a recent-workspaces list of
its own; `kovan-cli code-map` still requires the tags.

### `call-graph` — crate → module → function call graph with source (`commands::call_graph`, GitHub #737)

The data behind the code-review UI (#735): per crate its lib target and every
example, each a tree of modules (one per source file, read from the `mod`
declarations, so multi-file examples like `examples/htgr_sim_v1/` are trees
too), each module's functions (free, inherent, trait impl, trait declaration)
with file, start/identifier/end lines, signature, first doc sentence and
source text; every resolved call with all its call-site lines (within and
across crates; targets outside `--crates` are listed in `outside`); each
function's `UNRESOLVED(<kind>)` calls; and module→module and crate→crate
aggregates with site and pair counts. Calls are resolved by rust-analyzer
with `code-walk`'s machinery (`Workspace::expand`), so nothing is guessed.
Function ids are `code-walk`'s `file.rs::name` / `file.rs::Type::name` (a
`#k` suffix only when that is not unique in its file), the key review stamps
use. The same commit gives byte-identical JSON. The model is
`kovan::call_graph` (plain serde + std).

**Schema 2 (#746, additions only).** Integration-test targets (`tests/*.rs`)
are built too, in `CrateGraph::tests`; each non-test function lists the
tests and examples that reach it through resolved calls, nearest 10 by hop
count with totals (`reached_by`, a lower bound: unresolved calls are not
followed); each file records its upstream counterpart from its attribution
header (`upstream`, with a link only when a github/gitlab repository and a
commit are both recorded, never guessed), its newest 10 commits from one
history pass (`history`) and its `kovan-concept:` tags; each function lists
the lesson, deep-dive and tutorial pages whose code-walk blocks pass
through it (`cited_by`, with the Pages-site path and heading anchor); the
document records the `commit` it was built at. On the measured pair:
14.0 MB, 37 s warm.

Measured 2026-10-06 (16-core desktop, rust-analyzer 1.98.0) on
`outram-park-digital-twin-engine` (lib + 4 examples) and `boon-lay` (lib + 5
examples): 3632 functions, 7288 calls (10536 sites), 1728 unresolved, 37641
definition queries; 127 s with a cold rust-analyzer (about 60 s of it
indexing), 50 s warm; 10.5 MB of JSON. The whole workspace is
correspondingly slower, so restrict with `--crates`.

**SCIP backend (#757, schema 3).** `--backend scip` runs `rust-analyzer
scip` once over the whole workspace into `target/kovan-scip/index.scip`
(never committed) and resolves every call from that index in memory;
`--scip <file>` reuses an index written earlier. The function list, ids and
every other field still come from the source scanner, and the index is
asked the same positions the LSP is, so the two backends share every
classification. SCIP also finds what the text scanner cannot: calls through
**operators** (call kind `operator`, `a + b` on a workspace `impl Add`) and
functions **passed as paths** (`.map(T::f)`, kind `fn_value`). Schema 3
adds that kind and `generator` (`{backend, rust_analyzer}`: SCIP is an
unstable rust-analyzer subcommand, so the version that wrote the index is
recorded); schema-2 documents still load and merge. `kovan-cli
call-graph-diff A B` compares two documents edge by edge. Agreement with the
LSP backend and the timings: `docs/call-graph-scip-vs-lsp.md`.

### `index` — per-folder `kovan.toml` and per-crate link index (`commands::index`, GitHub #767)

One `rust-analyzer scip` run (or `--scip <file>`) becomes every folder's
`kovan.toml` (stable `fn:` ids recovered from `review.md`, hashes, callees,
every reaching test, `physical_interface`, the carried-over `[test_run]`)
and each crate's `kovan_links.json` (go-to-definition and references
without rust-analyzer). Missing, malformed, conflicted, stale or
hand-edited `kovan.toml` files are regenerated and orphans removed, each
listed with its reason; `review.md` is never written. The output is
byte-identical for the same inputs (`--check` fails when anything would
change). rust-analyzer is needed only to regenerate: without it the
command stops with a typed error and `--refresh` updates hashes of edited
files with the `syn` hasher, marking what it cannot recompute "index out of
date". `--draft-upstream` prints proposed `[upstream]` entries from
provenance headers for a human to confirm. Formats, the id rule and the
2026-10-07 measurements (njoy-outram-park-fork link file 0.58 MB gzipped;
5 s from an existing index): [`docs/code-index.md`](docs/code-index.md).

**A fresh clone without the derived cache** (`target/kovan/derived/`, #1776)
can download the nightly one instead of indexing:
`kovan-cli derived-cache-fetch`, or **Download the nightly cache** in the
Code Map view's "Index fresh…" dialog. It takes the newest
`kovan-derived-<commit>` release of the GitHub `origin` (one per nightly:
the repository's releases are immutable). Functions changed since that
commit read "index out of date" until an index runs.

`--fresh --workspace <dir>` (GitHub #780) indexes ANY Rust workspace or
single crate into that repository itself, and is what the desktop Code Map
view's **"Index fresh…"** button runs: it also creates `kovan_root.toml`
when missing (a valid one is kept; a corrupt one is never silently
overwritten: `--corrupt-root restore|fresh`, the bad file kept as
`kovan_root.toml.corrupt-<date>`) and a `review.md` skeleton in each
indexed folder that has none. Nothing is committed.

### Determinism & offline guarantees

Every `kovan-cli` subcommand **except `setup`** is deterministic and fully
offline, inheriting the guarantees of the library crate it wraps (see each
`kovan-*` crate's own `README.md`/crate docs for the specifics:
`kovan-discovery`'s sorted-output contract, `kovan-literature`'s
byte-for-byte PDF pipeline, `kovan-codegen`'s byte-identical generation). The
CLI itself adds no additional non-determinism — it only formats and prints
what the library call returned. `setup` is the one deliberate exception: it
reads the live `PATH` and, unless `--dry-run`, reaches the network via
`cargo install`.

## `kovan-tui` — screens

Seven tabs, switched with `1`-`7` or `Tab`/`Shift+Tab`. `q`/`Esc` quits from
any tab (except while a text field is being edited, where `Esc` only cancels
the edit, and except while the Ingest or Digitiser tab has work in flight —
see below). **Genuinely Android/Termux-usable, not just buildable** — see
"Android" below.

| # | Tab | Backing crate | What it does |
|---|-----|----------------|---------------|
| 1 | **Overview** | — | Static module map — the landing screen. |
| 2 | **Browser** | `kovan-discovery` | Walk a repository root, filter by `FileKind` (source/markdown/pdf/metadata/all), navigate the discovered files. |
| 3 | **Symbols** | `kovan-semantics` | Catalogue a repository's symbols with the ripgrep-first extractor; toggle between the raw symbol list and a live preview of the generated `symbols.md` Markdown artifact. |
| 4 | **Methods** | `kovan-codegen` | Browse the numerical-method catalogue by family (root finders / linear / nonlinear / ODE / PDE) and preview a method's generated Rust source. |
| 5 | **Literature** | `kovan-literature` | List PDFs / Markdown / BibTeX under a literature root and preview each: metadata extraction for PDFs, heading outline for Markdown, raw text for BibTeX. |
| 6 | **Ingest** | `kovan-literature` | Import a PDF interactively: pick it from a directory listing, watch extraction run on a worker thread, **review and correct the extracted metadata**, then save the Markdown / `KovanDocument` JSON / BibTeX. |
| 7 | **Digitiser** | this crate's own `digitiser` | Digitise a plot image interactively: fill in a Setup form (image path, axis scales/ranges, figure/labels), watch the automatic trace run on a worker thread, **review/correct the traced points**, then save the dataset JSON/CSV. Absorbed the standalone `kovan-digitise-tui` binary on 2026-08-21. |

Tabs 1-5 are **read-only viewers** — they read the filesystem through the
sibling crates and render their deterministic output; they never write to the
repositories or literature trees they browse (KOVAN's "not a repository
modification agent" non-goal, `docs/kovan.md` § "Non-Goals"). **Ingest and
Digitiser are the two screens that write**, and only on an explicit save key
(`s` for Ingest, `S`/`s` for Digitiser) to output paths the user can see and
edit; neither modifies its source (PDF / plot image) or touches a repository
being browsed. See the former `kovan-tui` `README.md` content preserved via
`DECISIONS.md`'s pre-merge history for the full Ingest workflow write-up
(pick → wait → review/correct → save) and the real-report example
(`ANL-7416 Supplement 2`) motivating the review step; see "Graph digitiser"
below for the Digitiser tab's engine and the same pattern applied there.

### Key bindings

Global (when no field is being edited):

- `1`-`7` / `Tab` / `Shift+Tab` — switch tabs.
- `q` / `Esc` — quit. On the Ingest or Digitiser tab this is refused while
  work is running or an unsaved review is on screen; press `x` to discard
  first.

Browser / Symbols / Literature (each owns one root-path text field):

- `e` — start editing the root path.
- While editing: type to append, `Backspace` to delete, `Enter` to confirm
  (and run the scan), `Esc` to cancel (keeps the previous value).
- `Left` / `Right` — cycle the kind/language filter.
- `Up` / `Down` — move the list selection.

Screen-specific:

- **Browser**: `Enter` (not editing) re-runs the scan with the current
  root/filter.
- **Symbols**: `Enter` (not editing) re-runs the catalogue; `m` toggles
  between the symbol list and the `symbols.md` Markdown preview (`Up`/`Down`
  scroll the Markdown preview instead of the list while it's showing).
- **Methods**: `Left`/`Right` cycle the method family, `Up`/`Down` move the
  method selection, `Enter` generates and previews the selected method's
  source, `PageUp`/`PageDown` scroll the preview.
- **Literature**: `Enter` (not editing) previews the selected entry instead of
  re-scanning — `r` re-scans. `PageUp`/`PageDown` scroll the preview. `i`
  imports the selected PDF on the Ingest tab.
- **Ingest**, picking a file: `e` edit the directory, `f` edit the filename
  filter, `r` rescan, `Up`/`Down` select, `Enter` import.
- **Ingest**, importing: `x` abandon the wait.
- **Ingest**, reviewing: `Up`/`Down` move between fields, `e` (or `Enter`) edit
  the focused field, `Left`/`Right` cycle the document type (that row only),
  `s` save, `x` discard, `PageUp`/`PageDown` scroll the record pane.
- **Digitiser**, Setup: `Up`/`Down`/`Tab`/`Shift+Tab` move between fields, `e`
  edit the focused field, `Enter` starts the automatic pass (needs at least
  image path, figure, x/y range filled in).
- **Digitiser**, running: `x` abandon.
- **Digitiser**, reviewing: `Tab`/`Left`/`Right` select a point, `Up`/`Down`
  nudge it in y, `h`/`l` nudge in x (hold `Shift` for a 5px step), `d`
  delete, `a` duplicate the selected point as hand-placed, `v` mark
  reviewed, `e` edit the JSON save path, `S`/`s` save, `x` discard.

## Graph digitiser — `kovan` / `kovan-cli digitise` / `kovan-tui`'s Digitiser tab

**Moved into this crate from `kovan-literature` on 2026-08-21** (engine at
`src/digitiser/`) — see `NOTICE` for why: only the digitiser needs
`kopitiam-pdf` (GitHub issue #30's PDF-native work), which is why this
crate alone is relicensed AGPL-3.0-only, and `kovan-literature` — used well
beyond the GUI — must not be dragged into that. (~~must not be dragged into
that~~ **2026-10-07:** `kovan-literature` and the rest of the kovan family are
AGPL-3.0-only too, by maintainer direction; see `NOTICE`. The digitiser stays
here.) See the workspace
`CLAUDE.md` "Graph digitisation: dogfood kovan-digitise" for the
mandated-tool context; that section's `-p kovan-literature` invocations now
read `-p knowledge-oriented-vv-analysis-for-nuclear-sciences-kovan`.

Extract `(x, y)` data points from a plot image with a full calibration +
provenance record (`DigitisedDataset`): load an image, calibrate the axes
(linear or log, independently per axis), auto-trace or hand-place points,
review/correct, export. Three front ends over one engine, all in this same
crate — collapsed from five standalone binaries to three later the same day
(2026-08-21), per GitHub issue #30's final interface spec:

- **`kovan-cli digitise`** — fully automatic, scriptable subcommand (the
  agent path). Absorbed the former standalone `kovan-digitise` binary; no
  feature needed (`clap` is already a hard dependency of `kovan-cli`).
- **`kovan-tui`'s Digitiser tab** — automatic pass, then a `ratatui`
  terminal review screen (`src/tui/digitiser.rs`). Absorbed the former
  standalone `kovan-digitise-tui` binary's review mechanics unchanged
  (nudge/delete/duplicate/mark-reviewed/save); only the phase machine and
  key/draw dispatch were adapted to fit alongside `kovan-tui`'s other tabs.
- **`kovan`** — ~~automatic pass, then an egui review window
  (graphreader-style: drag/add/delete points by mouse).~~ **CORRECTED
  2026-12-17:** the GUI has had no automatic pass since 2026-09-23 (#290;
  `src/digitiser/mod.rs` says so). Every point is placed by hand: **Draw
  trace** (draw along a curve, the stroke snaps onto the ink), **Add
  points**, **Edit/drag**, the **Eraser** (and right-drag in a drawing
  mode), and since 2026-12-17 **Freehand** (#2141): draw over the curve
  with a pen (colour and width yours, display only) and the points are the
  path you drew, with no snapping, for dense, overlapping or noisy curves
  where snapping picks the wrong line. Every pointer event is recorded,
  then simplified so that each drawn position stays within the
  **tolerance** (0.5 px by default, the reading uncertainty of a placed
  point) of the points kept; bends, extrema and oscillations keep their
  points, straight runs collapse to their ends, and the points stay in
  drawing order, so a curve that doubles back keeps its shape. "Also add
  points every … px" resamples along the kept path, keeping every bend.
  "Smooth the drawn line" smooths the ink only, never the points. Two
  strokes are never joined; erasing removes points and breaks the ink
  there. A series with freehand points has `freehand-reconstructed` in its
  `digitised_by`, which the CSV, the JSON and the saved artifact all
  carry. The ink is drawn by the `freedraw` crate from the same
  trajectory. Each point records which stroke drew it (`stroke`, an
  optional field the maintainer approved on GitHub #2142; old records load
  unchanged and a point without one is written as before), and the JSON
  export carries it. Every CSV lists its rows **sorted by x** (maintainer,
  2026-12-17), so a spreadsheet plots it as a curve whatever order it was
  drawn in; the digitisation saved into a paper keeps its CSV `x, y` and
  records the strokes beside it in the `[extraction]` table, as
  `freehand = ["1:0 1:1 1:3 …"]` (for each CSV row, point `k` of stroke
  `s`, or `-`). Re-opened, each stroke comes back whole, in drawing order,
  with its ink. The digitiser has no undo. This is the
  renamed-from-`kovan-gui` binary itself — built by default on desktop (its
  `gui` feature is a default feature) but never on Android (see "Android"
  below for why):

  ```bash
  cargo run --release -p knowledge-oriented-vv-analysis-for-nuclear-sciences-kovan --bin kovan --features gui [image-path]
  ```

  Used to have a same-behaviour twin, `kovan-digitise-gui`, back when
  `kovan-literature` owned this engine — retired in the move rather than
  carried forward as a second name for the same binary.

See [`kovan::digitiser`] module docs for the interaction model,
calibration/provenance guarantees, and known limits (no tick-label OCR —
axis reference values must be supplied by the caller).

### `kovan`'s GUI, beyond the digitiser window

The `kovan` binary is one window with a top-bar view switch, growing beyond
the plot digitiser per GitHub issue #30's wider "PDF-native literature
workbench" ask (epic `op-9c2e`) — the pieces landed so far:

- ~~**Top bar: three major tabs** (maintainer, 2026-10-12;
  `src/app/tab_groups.rs`). The top row has **Mindmap**, **Code Map** and
  **Code Review**; a second row shows the tabs under the selected one.
  Mindmap: Home, Wiki, Repository management (~~Save Repository~~, renamed
  2026-10-12), Digitiser, Table Digitiser, PDF
  Reader, Kvim Editor, Bibliography.~~ **CORRECTED 2026-12-16 (#2103):
  five major tabs** (`src/app/tab_groups.rs`), each opening on its main
  page, with a second row of tabs under it:
  **Consolidate Knowledge** (the Mindmap; Open library, Repository
  management), **Read Literature** (the PDF Reader; Graph Digitiser, Table
  Digitiser, Kvim Editor), **Craft Report** (~~a list of the report-writing
  stages, each "coming soon"~~ the reports and their stages, see "Craft
  Report" below; Bibliography), **Code Map** and **Code
  Review**. The Wiki is deprecated: no tab reaches it, and opening a
  library lands on the Mindmap. Open library no longer lists recent
  folders (deprecated: "too much info"); Kovan still reopens the last one
  at start-up. Code Map: a "Go to Code Review" button.
  Code Review: PDF Reader, Bibliography (the same pages as elsewhere;
  the major tab they were opened from stays selected) and a "Back to map"
  button to the Code Map.
- **Equations** (2026-12-21, maintainer). A concept's right-click menu
  on the Mindmap (and the empty canvas's) has **Add equation here…**: the
  equation editor opens in place of the map, Kvim on the left and a live
  Typst + MiTeX preview on the right, **Save and go back** at the top
  left. An equation is its own folder, `equations/<slug>/`: `kovan.toml`
  (`kind = "equation"`, its title, and the topic or project it was added
  under), `kovan.md` (one `kind = "formula"` artifact naming the file, so
  relations anchor on it as on any artifact) and `<slug>.tex`, a
  standalone LaTeX document that compiles with `pdflatex` on its own and
  is the authority. An equation is a node: a violet ∑ card in its
  concept's star (unfiled ones at the top of the map), double-click or
  **Edit equation** to open it; a concept's menu also lists its equations.
  It is a connection target (`library:equation/<slug>`, graph form
  `equation:<slug>`): the PDF reader's **Add connection…** and the map's
  **Add hyperlink…** offer it, and following one opens it in the editor.
  Renaming, moving or deleting its concept carries its filing along
  (deleting leaves it unfiled, never deleted; #2167). **Delete
  equation** (in its editor, or "Delete equation…" on its card) asks
  first, then removes its whole folder and every connection to it in one
  write; it cannot be undone. **Cancel** (in the editor, here and in
  Craft Report) leaves without saving; with unsaved changes the first
  press warns and the second discards them. **Copy LaTeX** copies the
  whole source. The editor is kvim with the Neovim extras the terminal
  kvim has (`src/app/kvim_editor/vim.rs`): line numbers with
  `relativenumber`, the mode at the bottom left, `zz` `zt` `zb` `<C-e>`
  `<C-y>`, `scrolloff` of 10 lines, `"+y`/`"+p` through the system
  clipboard (Windows included), `f` hop labels, and search and ex
  commands in Visual mode: `:` opens `:{first},{last}` for the selected
  lines (kvim's ranges take numbers, not `'<,'>`), so `:s///` acts on
  the selection; `/`, `?`, `n`, `N`, `*` and `#` extend the selection. The preview follows
  the caret once typing pauses (0.3 s): it moves only when the caret's
  paragraph leaves the middle 60 % of the window, glides to centre it,
  and marks it with a faint band. Clicking a paragraph in the preview
  puts the editor's caret on its line (in a multi-line paragraph, the
  line at the height clicked). Editor and preview both scroll half a
  window past the end, so `zz` centres the last lines. Additive: a library
  without `equations/` is unchanged.
  Craft Report's **Write equation** uses the same editor
  (`src/app/equation_editor.rs`) and the same `.tex` format
  (`kovan_core::research::equation`); there the file is a dataset in the
  report's `data/`.
- **Craft Report** (2026-12-16, epic #2115; `src/app/craft_report.rs`
  over `kovan_core::research::report` and `kovan_notes::report`). The entry
  screen creates a report from a working title and one of three presets
  (Scientific Journal, Business / Management Report, Research Funding /
  Progress Report) or reopens one by fuzzy search (#2105). A report is
  `reports/<slug>/` in the library: a project `kovan.toml` and
  `report.md`, ordinary `note` artifacts with a `[report]` table, so **no
  schema changed**; it is kept out of `projects/` so it stays off the
  concept map. Stages: **1 Dump Results** (import CSVs into `data/`, graph
  or table preview with linear, semi-log or log-log axes, settings saved;
  #2106; since 2026-12-17 each dataset has a Delete that asks first and
  removes it, its links and its file in `data/` in one write; the
  confirmation warns that Undo cannot restore it, and the report's Undo
  history is cleared; **CHANGED 2026-12-16, #2136:** ~~the import dialog could not show
  CSVs (its filter was never registered)~~ fixed; **CSV and PNG** results,
  picked or dropped on the stage, are copied unchanged into `data/` as
  report artifacts, the same bytes twice selecting the first; CSVs from
  spreadsheets and codes are read (BOM, `;` or tab, quotes, decimal
  commas, `#` comment lines); the table is a real grid; a PNG is shown as
  it is; **Export graph as PNG…** saves the graph where you choose and
  writes nothing else; list and preview stack on a narrow window;
  **data series as in a spreadsheet chart** (maintainer: "Has to be like
  libre office where I can have multiple data series"): each series has
  its own name, x and y columns, rows and an optional label column and
  value, so paired columns (`t1,T1,t2,T2`), runs stacked in one column
  (**Split where x restarts**) and long tables (**Split by column…**) all
  plot; saved with the preview as an optional `series` list, an additive
  schema change approved by the maintainer; a preview without one reads
  and writes as before; **since 2026-12-17** (#2136, maintainer
  acceptance) a CSV's graph starts with **no series**, saying "Add a
  series to begin plotting.", and plots only the columns or series the
  researcher picks; a saved choice is restored as saved; a preview with
  no y columns and no series, which until then plotted every column but
  x, now plots nothing until one is picked); **2a Craft Narrative** (each preset's wizard, whose answers are
  the storyline's subnodes, and the horizontal storyline with a
  headlines-only review; #2107, #2116; a Scientific Journal has three
  wizards since #2135, side by side in writing order (Introduction /
  literature review, Results and discussion, Methods and methodology) and
  stacked when the window is too narrow, and three linear storylines,
  one row each, left to right, in paper order: introduction, methods,
  results; reports written before keep their narrative as the
  introduction); **2b Literature Review** and **3
  Results & Discussion** (per claim: supporting, contradicting and related
  evidence, linked from the library's papers and artifacts or the report's
  own datasets, opened in the reader, moved between claims; #2108,
  #2110); **4 Final Framing** (introduction and conclusion wizards, the
  abstract beside the outline; #2111); **5 Respond to Peer Review**
  (keep the reviewer document unchanged, split pasted comments, triage,
  tasks, Archive Before Revision, point-by-point export; #2117). **Export
  guide** writes the Research Narrative Guide or Presentation Brief
  (#2113). **Give Peer Review** (#2118) keeps its comments in a folder
  outside the library, in a window beside the reader, and opens the
  manuscript without offering to ingest it. ~~Not built yet, and marked on
  the page: drag and drop (arrows instead), Save to / Link to Concept Map
  (#2109), concept-aware reuse (#2112), and reading a reviewer's DOCX or
  PDF into comments (the text is pasted).~~ **BUILT 2026-12-16:** drag ☰
  to make a node a subnode or reorder main nodes, and drag evidence onto
  another claim (the arrows stay). **Save to Concept Map** (after a
  confirmation: it cannot be undone) stores every ~~narrative~~ storyline
  node as a topic under `topics/reports/<slug>/` (**CHANGED 2026-12-16,
  #2135:** a Scientific Journal's methods and results storylines too, each
  under a topic named for its section; the introduction's nodes stay
  directly under the report), its evidence as relations; the
  button then reads **Go to KOVAN Concept Map**. Afterwards a new node is
  stored too, a heading edit renames its concept, and new evidence is
  linked on the map; deleting a node leaves its concept. **Store Concept**
  stores one node; **Link to Existing Concept Map** refers a claim to
  concepts already on the map (#2109). Small hints say where a concept
  was introduced earlier and flag a second long explanation unless it is
  marked a reminder (#2112). A reviewer's DOCX, PDF or text file is read
  locally into the paste box, and a DOCX's Word comments into the list to
  add. A paper ingested from 2b is linked to the selected claim as
  `related_to`. **Undo / Redo** (beside the title) step the report document
  back and forth, up to 100 steps; a step that changed the concept map
  clears them. ~~Dragging a question's node under another node greys the
  wizard out (it finds questions as main nodes) until Undo or dragging it
  back;~~ **CHANGED 2026-12-16:** the wizard stays usable for the report's
  whole life: a template main node that is no longer in the storyline is
  listed under **Template nodes not in the storyline** with **Add this
  node**, which puts back an empty main node at its template place
  (nothing else moves; drag subnodes into it yourself), and its question
  says to add it first. Dropping a node on empty storyline makes it the
  last main node. The **Home | Peer Review | Bibliography** row under
  Craft Report leads to All Reports, the Give and Respond peer-review
  workspace, and the bibliography (#2125). **Since 2026-12-17** each
  report under All Reports → Existing Reports has its own Delete, which
  asks first: it deletes the report's folder `reports/<slug>/` (the
  report, its datasets, reviewer documents and archived versions) in one
  write through the one writer and closes the report if it was open;
  concepts already saved to the concept map stay, Undo cannot restore it,
  and a committed version stays in Git. The storyline's controls are
  bugis's shared icons (grip, ◀ ▶ ▲ ▼, +, delete), 30 pt targets, each
  with a tooltip. Fonts come from bugis: egui's bundled fonts, then
  ~~kopitiam-neovim's JetBrains Mono Nerd Font (desktop)~~ the JetBrains
  Mono Nerd Font from kopitiam-fonts (every target, browser included,
  since 2026-12-17, gh:#2128) and egui's Hack as fallbacks, so no system font is needed (KOVAN 2027 storyline icon fix).
  Long headings and subnodes wrap inside their card, which grows
  downwards; a click puts the caret where it lands (nothing is selected
  for you), Enter or clicking away saves, and a node added with **+** or
  **+ subnode** starts empty with the cursor in it.
  Click a report's title to rename it (Enter saves, Escape cancels; its
  folder and contents stay). A main node's **Literature** opens 2b
  Literature Review with that node selected. In the PDF reader, Page
  context offers **Ingest PDF** for a PDF that is not a paper yet, and
  comes back to the same page (#2131).
  The reader's annotation form (#2104) begins with **Title** (the saved
  artifact's heading, `Annotation (pN) — <title>`) and **This is
  important for…**: the library's fuzzy finder over concepts, papers and
  artifacts, **Create concept** when none fits (a top-level topic on the
  Concept Map, made without leaving the reader), and the relation, which
  you choose from the grouped dropdown (no default). Left empty, the
  annotation stays unlinked. A text selection's **Annotate…** opens the
  same form with the passage as the note (it used to save straight away
  as an untitled note). A box's **Digitise graph** and **Read table**
  open the same form too: the Title is the figure (required for a graph,
  replacing the old "what figure is this?" prompt) or the table's name
  (then not asked again), and the saved graph or table is linked to what
  you chose when the digitiser saves it.
  **Ideate** (#2104, 2026-12-18), on the reader's toolbar, opens a hub
  for the open paper: its **Connections** (kind dropdown, Go to, Delete,
  which asks first), **Connect to…** (the same finder, Create concept and
  a chosen relation), and **Concepts** (create; rename or delete one the
  paper is filed under or connected to, the Mindmap's operations). A
  concept's delete ~~keeps the connections that name it~~ also deletes
  every connection to it or anything under it, from the Mindmap or Ideate
  (CHANGED 2026-12-18, gh:#2146); its confirmation counts them.
  **Websites (#2144, 2026-12-18):** print the page to PDF and ingest it;
  in the Ingest form tick **This PDF is a printed web page** and give its
  address, title, publisher (person or organisation, optional), the date
  you read it (today by default) and the year (the year read, if empty).
  The bibliography gets a `@misc` any BibTeX style reads, with `url`,
  `urldate` (biblatex), `howpublished = {\url{…}}` and `note = {Accessed
  …}`; the PDF is stored and annotated as any paper. Nothing is fetched
  from the web.
  **Export Bibliography** (far right of the 2b/3 toolbar) saves the
  BibTeX of every paper and artifact the report cites, each once and in
  the order first cited, from the library's bibliography, and names any
  cited key the library lacks (#2132). ~~It writes the report's
  `exports/references.bib` and the clipboard~~ **CHANGED 2026-12-16
  (maintainer: "I'd rather have file dialog"):** a save dialog asks where,
  opening in the folder last saved to, else the report's folder, with
  `<report>.bib` suggested.
  Nothing is written for the researcher, and nothing is sent anywhere.
  **Mindmap drag and drop (2026-12-17):** drag one of your own concept
  cards onto another concept of the same kind (a topic onto a topic, a
  project onto a project) to move it under that concept. The card it
  would land on is outlined and labelled "move here: under …"; letting
  go asks **Move "A" under "B"?**, with the plan's own counts, and Move
  does what the right-click **Move…** does: everything under it moves
  too, and every reference follows. Dropped anywhere else, a card is
  pinned as before. The map's zoom holds still while a card is dragged.
  The purple parent card ("↑ up one level") is a drop target too: drop
  a concept on it to move it up under the parent, through the same
  confirmation. A click on the purple card still goes up a level.
- **File picker** (`Browse…` next to the digitiser's image path field, and
  `Open PDF…` in the PDF reader) — a shared
  [`egui-file-dialog`](https://crates.io/crates/egui-file-dialog) instance
  with Image (`png`/`jpg`/`jpeg`) and PDF filters, reused rather than
  hand-rolled (op-689u). Desktop-only, target-gated off Android alongside
  `eframe`/`egui`.
- **PDF reader** (~~top bar → "PDF Reader"~~ **CORRECTED 2026-10-12**: second row, under the Mindmap or Code Review major tab; **CORRECTED 2026-12-16**: the main page of Read Literature, and a second-row tab under Code Review) — open a PDF, page through it,
  zoom (op-95x6). Renders through `kopitiam_pdf::mupdf::rasterize_page`
  (op-6ez3's page-rendering-engine decision — see this crate's `Cargo.toml`
  for the record), one page rasterized and cached at a time so opening a
  large document stays cheap. Display-only for now — it does not (yet) feed
  a cropped page region into the digitiser as a plot-image source; that
  draw-box-then-digitise interaction is separate, not-yet-implemented work
  (op-p17q for plots, op-hnhp for OCR'd tables — the latter blocked on an
  OCR-tooling decision, op-9bvi, not yet made). ~~(above)~~ **CORRECTED
  2026-09-28**: both exist now. The reader crops a region into the digitiser,
  and tables are digitised with no OCR, in a spreadsheet grid beside the PDF
  (GH #353).
- **Repository management** (GitHub #840, #841; 2026-10-12; second row,
  under the ~~Mindmap~~ Consolidate Knowledge major tab; `../kovan-review/src/repo_management.rs`,
  `src/app/repo_management_view.rs`). Lists the Kovan folder's
  repositories and has **Add repository…**: an open corpus, a proprietary
  corpus or a Rust code repository, added as a git submodule when it is
  kovan compatible (code: a `Cargo.toml` at its root; a corpus: not a Rust
  code repository; proprietary: the remote is not public). Several of each
  kind are allowed. Code repositories are the **code corpus**
  (`[[repos.code]]` in `kovan_root.toml`). **Save Repository never commits
  or pushes a code repository.** Each one has **Force add, commit and
  push…**, which shows a warning, the branch and every change it would add,
  and asks before doing it; it never pushes `main`, never force-pushes and
  never adds ignored files. **Undo changes…** (2026-12-16) puts the Kovan
  folder back to its last Save Repository, like `git reset --hard` plus
  deleting new files (`kovan::repository::discard_changes`): it lists every
  file that would be lost and asks first; ignored files and the corpus and
  code repositories inside are not touched. It cannot be undone.
- **Save Repository** (~~top bar → the Save Repository tab~~ **CORRECTED 2026-10-12**: the main button of the Repository management page) — commits every
  proprietary and open corpus repository and the Kovan folder, with an
  optional note, then (default ON, "Push after save" checkbox, persisted as
  `[save] push_after_save` in `kovan_root.toml`) pushes each corpus
  repository to its own configured remote and then the Kovan folder:
  fast-forward only, never forced, never to a remote other than the one
  configured for that repository, and a proprietary repository never to a
  public one. Per-repository results are shown under the button. See
  `DECISIONS.md` (2026-09-28, 2026-09-30) and `../kovan-notes/src/save_push.rs`.
- **Several repositories per corpus tier** (GitHub issue #458) — a Kovan
  folder may hold any number of standard, open and proprietary repositories
  (for example one per topic, once a repository nears GitHub's recommended
  1 GB). Each is a `[[repos.<tier>]]` entry in `kovan_root.toml`; the older
  single-repository settings stay each tier's first repository, so an
  existing folder needs no change:

  ```toml
  [[repos.open]]
  name = "open-thermal-hydraulics"
  remote = "https://github.com/example/open-th.git"
  path = "literature/open-th"
  default = true        # the Ingest form's preselected open repository

  [[repos.proprietary]]
  name = "proprietary-books"
  remote = "https://github.com/example/private-books.git"
  path = "literature/proprietary-books"
  ```

  The Ingest form picks the repository (restricted documents only ever go
  to a proprietary one) and records it in the paper's `[source] repo`.
  Standard repositories are read-only unless `writable = true`. See
  `../kovan-notes/src/corpus_tiers.rs`.
- **Gruvbox theming** (top bar → theme dropdown) — Gruvbox Dark / Gruvbox
  Light, ported from `tampines-steam-tables-gui`'s `theme.rs` (op-t5sq); see
  that crate's own attribution for the palette's MIT provenance
  ([morhetz/gruvbox](https://github.com/morhetz/gruvbox)).
- **UI scale** (top bar → A− / percentage / A+, beside the theme; #2129)
  — text, panels and spacing together, 100 to 200 %; egui's Ctrl + /
  Ctrl − / Ctrl 0 work too, and clicking the percentage resets it. Saved in
  kovan's platform config folder (`ui.toml`, beside `recent_roots.toml`),
  never in the research library. The browser build does not remember it
  yet. Shared with dhoby-ghaut as `bugis::ui_scale`.
- **Bookmarks** (top bar → "Bookmarks", beside Setup; GitHub #1210) —
  "Bookmark this page" keeps the current page (view, concept, paper), the
  open paper's PDF at the page in view, or the function selected in the
  Code Review; a fuzzy-find box ranks them by name and target; each can be
  renamed and deleted, and a click jumps there as a Back/Forward step.
  Kept in the Kovan folder as `bookmarks/<user>.toml`, one file per user:
  the reviewer id of the first key in kovan's keystore, else
  `login:<OS login>`. A file that cannot be read is reported and left as
  it is. See `../kovan-review/src/bookmarks.rs`.

Still open on the `op-9c2e` epic and not implemented: the bibliography
management window, the "kovan folder" project format (`kovan.toml`), and
structured markdown section editing — each needs a design/decision pass
before implementation (retired tracker epic `op-9c2e`).

## Android

**`kovan-cli` and `kovan-tui` are both non-GUI and genuinely
Android/Termux-usable, not just buildable** — every screen and subcommand,
including the Digitiser tab, actually runs there:

```bash
cargo check --release -p knowledge-oriented-vv-analysis-for-nuclear-sciences-kovan --bin kovan-cli --target aarch64-linux-android
cargo check --release -p knowledge-oriented-vv-analysis-for-nuclear-sciences-kovan --bin kovan-tui --target aarch64-linux-android
cargo check --release -p knowledge-oriented-vv-analysis-for-nuclear-sciences-kovan --all-targets --target aarch64-linux-android
```

> **CORRECTED 2026-09-18 — the third command above did NOT pass until that
> date.** `pub mod mindmap;` was declared unconditionally in `src/lib.rs` while
> its contents use `egui` and `egui_graphs`, both `optional = true` behind the
> `gui` feature. So the crate failed for Android with 13 errors
> (`cannot find module or crate egui` / `egui_graphs`), directly contradicting
> this section and the workspace `CLAUDE.md`'s claim that the GUI is gated off
> Android "so it never affects the other two's Android build".
>
> It now carries the same `#[cfg(all(feature = "gui", not(target_os =
> "android")))]` gate as `app`, and all three commands pass.
> `mindmap_layout` and `mindmap_model` are deliberately left ungated — they are
> the headless path and mention `egui` only in prose.
>
> **Why it went unnoticed:** the two `--bin` commands above were the ones
> actually run, and they pass, because neither binary reaches `mindmap`. Only
> `--all-targets` compiles the library's full module tree. This is the same
> `--lib`-versus-`--all-targets` gap the workspace `CLAUDE.md` already records
> for the `godiva_gpu_benchmark` example. Now enforced continuously by
> `.github/workflows/fast-tests.yml`.

`ratatui` (and its bundled `crossterm`) is an **unconditional** dependency of
this crate — not target-gated off Android. Until 2026-08-21 it *was*
Android-gated, and `#[cfg(not(target_os = "android"))] pub mod tui;` in
`src/lib.rs` was a hard technical necessity as a result (the `tui` module
couldn't reference `ratatui` types on a target that didn't have `ratatui`
as a dependency at all) — `kovan-tui`'s binary compiled to a desktop-only
redirect stub on Android. `ratatui` was made unconditional the same day so
the former `kovan-digitise-tui` binary's Android-functional review screen
would keep working once it moved into `kovan-tui` as the Digitiser tab —
and that same change removed the *technical* reason for gating `pub mod
tui;` at all. The gate was dropped in the same change: `kovan-tui` is now a
single, ungated `main()` with no Android stub, and the whole seven-tab TUI
— not just the digitiser — is Android-buildable and Android-runnable.
Confirmed 2026-08-21: `cargo check -p knowledge-oriented-vv-analysis-for-nuclear-sciences-kovan --all-targets --target
aarch64-linux-android` is clean. This directly serves GitHub issue #30's
stated reason for wanting exactly `kovan`/`kovan-cli`/`kovan-tui`: Android
usability.

`kovan` (the GUI) is desktop-only by design (egui/eframe are Android-hostile)
and sits behind the `gui` feature — a **default** feature everywhere except
Android, where its `eframe`/`egui` dependencies are additionally
target-gated off, so building this crate with its default feature set —
what a plain `cargo build -p knowledge-oriented-vv-analysis-for-nuclear-sciences-kovan` or an Android/Termux build does — never
pulls egui/eframe into the dependency graph there. `kovan` itself has no
Android build (the redirect message it *would* print lives inside
[`kovan::digitiser::gui::run`], since that function is used on Android by
nothing — no binary in this crate calls it there).

## Testing

```bash
cargo test --release -p knowledge-oriented-vv-analysis-for-nuclear-sciences-kovan
```

- `src/bin/kovan-cli.rs` unit tests — `clap` argument-parsing coverage for
  every subcommand (via `Cli::try_parse_from`), plus small pure-function
  tests in each `commands::*` module.
- `tests/cli_e2e.rs` — black-box end-to-end tests that spawn the compiled
  `kovan-cli` binary against synthetic, throwaway fixtures (a tempdir Rust
  "repository", and a minimal synthetic PDF built with `lopdf` — mirroring
  `kovan-literature`'s own private test-PDF helper so no real, possibly
  proprietary PDF ever ships as a fixture) and assert on stdout/stderr/exit
  code. Targets `kovan-cli` specifically — `kovan` is the GUI binary and
  needs a display, so it cannot run headlessly here.
- `tests/zotero_cli.rs` — `kovan-cli zotero` end to end (GitHub #752):
  a Zotero data folder built from upstream's own schema files imported,
  loaded back losslessly, exported in every export format and re-imported;
  never-overwrite, refuse-inside-repo, and a folder written before the
  change left byte-identical (the schema-compatibility proof). The opt-in
  `opt_in_real_library_import_counts` reads `KOVAN_ZOTERO_DATA_DIR`.
- `tests/code_map_tags.rs` — every member's code-map tag is well formed,
  agrees with the dependency graph, and the real workspace lays out with no
  overlapping cards, each crate once, fidelity in order and raffles across
  the Risk box. The parser, layout and SVG determinism are unit-tested in
  ~~`src/code_map/`~~ `crates/kovan-common/src/code_map/` (**moved
  2026-10-06**, #736, for web-kovan; `kovan::code_map` re-exports it).
- `tests/call_graph_rust_analyzer.rs` — `call-graph` end to end against a
  real rust-analyzer on a throwaway two-crate workspace: lib and multi-file
  example module trees, a `#[cfg(test)]` module, a cross-crate method call
  from an example with both call-site lines, a function value, a trait gap,
  the module and crate aggregates, and byte-identical output on a second
  run; schema 2's integration-test target, reach, header link and lesson
  citation. Skips when `rust-analyzer` is not on PATH. Assembly
  order-independence, the module-file rules, reach, header parsing,
  citations and history parsing are unit-tested in ~~`src/call_graph/`~~
  `crates/kovan-common/src/call_graph/` (**moved 2026-10-06**, #736;
  `kovan::call_graph` re-exports it).
- `tests/call_graph_scip.rs` — `call-graph --backend scip` against
  `--backend lsp` on a throwaway workspace (#757): every LSP edge is in the
  SCIP graph with the same lines, and the SCIP graph adds exactly the
  operator call and the function passed as a path; a call through a
  fn-typed parameter is `UNRESOLVED(closure)` in both (not a recursive
  edge), a derived `default()` is `UNRESOLVED(other)` in both, and a symbol
  defined in both the lib and an example resolves per target. The SCIP
  reader and the comparison are unit-tested in `../kovan-review/src/scip.rs` and
  `crates/kovan-common/src/call_graph/compare.rs`.
- `tests/upstream_header_survey.rs` (`--ignored`, a measuring instrument) —
  the attribution-header parser over every `.rs` file in `crates/`, with
  per-crate counts and every unparsed header.
- `tests/code_walk_rust_analyzer.rs` — `code-walk` and `code-walk-check`
  end to end against a real rust-analyzer on a throwaway crate (shortest
  chain, method resolution, trait and closure gaps, a lesson block with a
  hand-filled hop, failure when that hop's target is renamed). Skips, and
  says so, when `rust-analyzer` is not on PATH. The graph searches themselves
  are unit-tested on synthetic graphs in `../kovan-review/src/commands/code_walk/graph.rs`.
- `src/tui/**` unit tests — state-update ("reducer") tests that construct a
  tab's state struct and call its `handle_key(key, ..)` directly, plus
  `ratatui::backend::TestBackend` render tests, plus fixture-backed tests
  driving the real sibling-crate calls against throwaway trees (no mocking).

## Layout

~~The tree below is the crate's layout.~~ **CORRECTED 2026-11-27** — the tree
is the 2026-08-21 layout and is out of date (checked with `ls src`): the GUI
is `src/app/` (45 entries), not `src/digitiser/gui/desktop/`, which no longer
exists (`digitiser/gui/` holds only `mod.rs`); `src/commands/` holds about
forty commands (`call_graph`, `code_map`, `index`, `review_ivv`, `kloc`,
`tokens`, ~~`api_docs`~~ (removed 2026-12-15, gh:#2120), …), not ten; and the crate also has `../kovan-review/src/stamping/`,
`../kovan-notes/src/corpus.rs`, `src/mindmap*.rs`, `../kovan-review/src/scip.rs`, `../kovan-notes/src/zotero/` and others.
The tree is kept as the historical layout.

```text
src/
├── lib.rs                library re-exports shared by the three binaries
├── commands/             kovan-cli command implementations
│   ├── mod.rs              shared clap-facing enums (KindArg, LangArg)
│   ├── discover.rs         `kovan-cli discover`
│   ├── search.rs           `kovan-cli search` (single-file + repository modes)
│   ├── scan.rs             `kovan-cli scan`
│   ├── methods.rs          `kovan-cli methods`
│   ├── symbols.rs          `kovan-cli symbols` / `kovan-cli summary`
│   ├── gen.rs              `kovan-cli gen <family> <method>`
│   ├── lit.rs              `kovan-cli lit import|bibtex|outline`
│   ├── zotero.rs           `kovan-cli zotero formats|import|export|duplicates|search`
│   └── setup.rs            `kovan-cli setup` (curated external-tool installer)
├── digitiser/             graph digitiser engine, shared by all three binaries
│   ├── mod.rs              `DigitiserError`, module map
│   ├── raster.rs           image loading (`PlotRaster`)
│   ├── calibration.rs      pixel <-> data coordinate mapping (linear/log per axis)
│   ├── detect.rs           automatic plot-frame detection
│   ├── trace.rs            automatic curve tracing (strategies, colour selectors)
│   ├── dataset.rs          `DigitisedDataset` and its provenance types
│   ├── auto.rs             the one-shot automatic pipeline
│   ├── frontend.rs         shared `AutoArgs` clap surface (`kovan-cli digitise`, `kovan-tui`'s Digitiser tab)
│   ├── synthetic.rs        deterministic test-fixture rendering
│   └── gui/                *(behind the `gui` feature)* the `kovan` binary's egui app
│       ├── mod.rs            `run()`: Android redirect stub / desktop `eframe::run_native`
│       └── desktop/          desktop-only (Android-gated at the `mod desktop;` declaration)
│           ├── mod.rs          `DigitiseApp`: view switch, side panel, image panel
│           ├── theme.rs        Gruvbox Dark/Light `egui::Visuals` (op-t5sq)
│           └── pdf_reader.rs   integrated PDF reader panel, over `kopitiam_pdf::mupdf` (op-95x6)
├── tui/                  kovan-tui screens (Android/Termux-usable, see "Android")
│   ├── mod.rs              App state, key-event dispatch, terminal setup/teardown
│   ├── text_input.rs       tiny shared single-line text buffer (root-path fields)
│   ├── overview.rs         Overview tab
│   ├── browser.rs          Browser tab (kovan-discovery)
│   ├── symbols.rs          Symbols tab (kovan-semantics)
│   ├── methods.rs          Methods tab (kovan-codegen)
│   ├── literature.rs       Literature tab (kovan-literature)
│   ├── ingest/             Ingest tab (kovan-literature)
│   │   ├── mod.rs            phase state machine, PDF picker, worker thread
│   │   ├── review.rs         metadata review form, slug/id regeneration, saving
│   │   └── draw.rs           rendering for each phase
│   └── digitiser.rs        Digitiser tab: Setup form, worker thread, review screen (over `../digitiser/`)
└── bin/
    ├── kovan.rs            GUI: thin wrapper over `digitiser::gui::run`
    ├── kovan-cli.rs        CLI: clap surface + dispatcher (incl. `digitise`)
    └── kovan-tui.rs        TUI: entry point (`kovan::tui::run()`)
```

One module per command/screen, so each binary stays a thin dispatcher — the
~~workspace's file-size-cap rule (`CLAUDE.md`) applies to this crate too; every
file here is well under the 1000-line cap.~~ **CORRECTED 2026-11-27** — 28
files under `src/` are over 1000 lines (the largest, `src/app/pdf_reader.rs`,
6589; counted with `wc -l`), and no file-size cap is stated in the root
`CLAUDE.md`, `AGENTS.md` or `docs/claude-md/` today (searched with `grep`).

See `DECISIONS.md` for command/screen design rationale, what was left out,
and the 2026-08-21 crate-consolidation rationale.

## Bookkeeping status

> Maintainer sign-off tracker (see the workspace `CLAUDE.md` "Bookkeeping
> pass" command). A crate is **complete** only once the maintainer has
> personally signed off on BOTH axes below.

| Axis | Status |
|---|---|
| Verification & Validation (V&V) — human-reviewed | ❌ Not yet manually checked |
| Human / user interface — human-reviewed | ❌ Not yet manually checked |

**Status: INCOMPLETE** until both axes are manually checked and cleared by the maintainer.
