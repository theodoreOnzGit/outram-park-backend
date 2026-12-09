# Compiler-verified callees from stable rustc's MIR (GitHub #2065)

`kovan-cli index --mir` builds the call graph with every callee chosen by the
compiler, without rust-analyzer and without a nightly toolchain. It is the
"syn + rustc" index the maintainer asked for on 2026-12-07: call sites come
from the source (as in the structural index), and the callee of each comes
from what stable rustc compiled. `kovan-cli mir-calls` is the measuring
instrument for it. The code is `src/commands/mir_calls.rs` (generation,
adapter, comparisons) and `src/commands/code_walk/syn_resolver.rs`
(`mir_callee`, `mir_caller`: placing the compiler's paths on declarations).

## How it works

1. **Generation.** `cargo check --release --workspace --all-targets` runs with
   kovan-cli as `RUSTC_WRAPPER`. Every check-mode compilation gets
   `--emit=mir`, a stable flag. Dependencies need it too: without it their
   metadata lacks the optimised MIR of their inline functions, and a
   workspace crate's `--emit=mir` fails ("missing optimized MIR for
   `libm::fma`"). Workspace crates also get `-C opt-level=0` so MIR inlining
   cannot remove a call, and examples get `--test` so their test modules are
   compiled (with a fallback when that test code does not compile). Every
   target's `required-features` are turned on, except the system-BLAS
   benchmark. No LLVM code is generated. **A second pass compiles the wasm
   side** (added 2026-12-07) when `wasm32-unknown-unknown` is installed:
   `cargo check --target wasm32-unknown-unknown --keep-going` over the
   libraries holding wasm-only code and every Pages demo (the `-p` and
   `--example` of each `crates/*/web/*/build.sh`, as
   `scripts/check-wasm-demos.sh` reads them); workspace crates compiled
   there only as dependencies get shards too (`KOVAN_MIR_WORKSPACE`). A unit
   that does not build for wasm is left out and said so. **A third pass
   turns every member's feature on** (added 2026-12-08, on by default,
   `KOVAN_MIR_FEATURES=0` leaves it out): the code behind features the
   default build leaves off, which rust-analyzer indexes too. Its shards are
   marked `pass: "features"` and placed with that pass's features.
2. **One adapter reads rustc's MIR text** (`MirAdapter::TextV1`) into kovan's
   own per-compilation shard (`MirShard`, schema ~~4~~ ~~6~~ ~~8~~ 9, in
   `target/kovan-mir/shards`). The adapter reads only function headers, call
   terminators, function-pointer coercions, ~~and nothing else~~ the
   function items named in a local's type (`let _3: &fn(u8) -> u8
   {target};`, a function passed by reference) and the promoted constants
   rustc prints after a body (`const caller::promoted[0]`, a function value
   inside `&Spec { f: target }`), whose calls are the body's.
3. **A canary checks the adapter before every run.** A built-in crate with
   known calls is compiled by the toolchain in use; if no adapter reads all of
   them, generation refuses and the structural index stands. A new MIR format
   gets a new adapter beside the old one. It caught one bug while this was
   written: the `>` of `fn(u8) -> u8` read as a closing bracket.
4. **Placing.** The compiler gives the type and method
   (`<geo::P as Tr>::go`, `ResonanceInfo::resolved_slbw_ranges`); kovan's
   declaration table gives the file and line. A declaration carries its
   module path (file modules, inline `mod`, nested functions, `#[path]`
   mounts, target roots), its `cfg` (its own, its enclosing blocks' and its
   module declaration's, decided by `rustc --print cfg` and the crate's
   features), its impl header (trait type arguments, reference-ness) and
   whether it is exported (`pub`, and its modules `pub` or the item
   re-exported; only a library's items). Anything that does not fit exactly
   one declaration is left unresolved, never guessed.

   rustc prints paths the way its own printer does, and placing follows
   that printer's rules (added 2026-12-07, each with a fixture test in
   `syn_resolver_tests.rs`):
   - **trimmed paths.** A name unique among a compilation's own items, or
     among the visible items of the crates it loads, is printed bare
     (`fn log_energy_grid(` for `physics::reactor_physics::log_energy_grid`;
     `Matrix::get`). A crate is loaded only when the compilation names it, so
     of several crates' items the one in a crate the caller's file names is
     the one meant (`diffusion_coefficient` from a lesson naming `boon_lay`
     but not `outram_foam_appbuilder_lib`). The library and each
     `src/bin/<name>` binary are separate compilations;
   - **visible paths.** A dependency's item is printed by its visible path:
     through a `pub use` inside an inline module (`changi::prelude::..`),
     and a type by the name it is re-exported under (`CompressibleFluidArray`
     for `OPCPFluidArray`);
   - **mounted files.** A file `#[path]`-mounted from another crate's folder,
     from a folder no target reads, or under several names
     (`seker_layer_model` and `layer`), is declared under each mount;
   - **scope.** A `cfg(test)` item of a library is reachable only from its
     own test build, another crate's binary never, a `tests/<folder>/` module
     only from the targets declaring `mod <folder>;`, and a crate's own
     module named `core` is not std's;
   - **per compilation** (schema 7–8). A shard records its `--target` and
     its `--extern` crates: its `cfg` is evaluated against that target's
     `rustc --print cfg` (so of a wasm and a native `save_file` the one it
     built), only declarations it compiles are candidates (never the
     wasm-only `wasm_par` stand-in from a host build), and it reaches only
     the workspace libraries in the closure of its externs for that target
     (a wasm build never reaches a host-only dependency);
   - **the caller's own spelling.** Of several fitting declarations: the
     one the caller file's own written path reaches
     (`dhoby_ghaut::web_demo::lesson::parse::<R>(..)`), or its own `use` of
     a type (through the target root's imports: `use sembawang::bwr_mark1
     as physics;`), or the one in the caller's own compilation (an
     example's `app::App` beside the crate binary's).
5. **The graph.** The same builder as the structural index walks each
   function's call sites and answers each from that function's compiler
   callees. A site whose name fits several of them (`a.get()` and `b.get()`
   of two types) is answered with all of them, counted apart. Compiler
   callees no site spells (operators on workspace types, functions passed by
   path) are added after the walk.

Incremental: cargo recompiles only what changed, and a shard is rewritten
only with its compilation. A shard written by another adapter, rustc or
schema is recompiled; a build folder made another way is emptied first.

## Verification

**Methodology.** A `git clone --shared` of this repository at `ccacb358e`
(72,488 functions, 51 crates), in a 4-core, 15 GB cloud container, rustc and
rust-analyzer 1.99.1. Two references, both from rust-analyzer:

- **The SCIP index itself** (`--compare index.scip`): every reference inside
  a function body to a symbol defined on a function's line is an edge.
  References between two different test targets are dropped: test crates'
  same-named items share a symbol in a merged index.
- **The call graph kovan builds from that index** (`cg-scip.json`), compared
  with `kovan-cli call-graph-diff`: the instrument the structural index was
  measured with.

Each edge one side has and the other lacks was then sorted by what the other
side records at that call (`classify_against_index`, and for the graph a
script over the raw placement dump, `KOVAN_MIR_DUMP`).

**Results (2026-12-08, with the all-features pass; quote these).** Same
clone and reference; 1,347 default, 52 wasm32 and 1,340 all-features shards
(3 compilations fail with every feature on: outram-mc-libs' tests and
`triso_gpu_benchmark`, cfmesh's `mesh_studio`; their default shards stand).

| | Edges in both | Reference only | MIR only | Recall of the reference |
|---|---|---|---|---|
| Call graph (`call-graph-diff`, SCIP graph as reference) | 163,954 | 220 | 32,208 | **99.87 %** |
| Function edges against the SCIP index | | | | 99.47 % |

The 220: 120 the compiled code does not hold (dead branches, `cfg`'d match
arms, locals taken for functions), 42 resolved outside the workspace (39 of
them rust-analyzer's `f64::sqrt` and `format!` misreads), 34 another workspace
function (rust-analyzer's, sampled), 23 callers no pass compiled (17 the
example tests of #2066 at this clone's commit, since fixed on the branch; the
rest the three all-features failures above and GPU-only tests), 1 ambiguous.
The all-features pass added 215 MIR-only edges, read and right: the GPU
paths (`compute::gpu::dispatch`), raffles' GNN, njoy's downloader, the
`parallel` sums, kembangan's `rustbca-std` driver.

| Cost (same container, `KOVAN_CARGO_JOBS=2`) | |
|---|---|
| Generation, every pass from nothing (schema change) | 1,490 s |
| Placing the shards' calls | 123 s |

**Results (2026-12-07, after the parity work; superseded by the table
above).** Same clone, same
reference, after the adapter, placement and wasm changes listed above (each
measured on its own; MIR-only edges that each change added were read and
found right, those it removed wrong). Final run: kovan at "the caller's
written path, its own compilation, one trait's impls"; 1,347 host and 52
wasm32 shards.

| | Edges in both | Reference only | MIR only | Recall of the reference |
|---|---|---|---|---|
| Call graph (`call-graph-diff`, SCIP graph as reference) | ~~163,910~~ ~~163,926~~ 163,948 | ~~264~~ ~~248~~ 226 | ~~31,634~~ ~~31,642~~ 31,995 | ~~99.84 %~~ ~~99.85 %~~ **99.86 %** |
| Function edges against the SCIP index | | | | ~~99.37 %~~ ~~99.38 %~~ 99.43 % |
| Structural index (syn) against the SCIP graph, for comparison (measured at "a let-bound local shadows a function") | 107,629 | 56,545 | 10,404 | 65.56 % |

(The struck values are this section's earlier versions, published the same
day before the later fixes and the wasm pass.)

The structural row moved too: two defects found here were shared by every
backend. An attribute holding a bracket in a string
(`#[should_panic(expected = "outside [0, 1)")]`) blanked the rest of its file,
hiding 6 functions; and a call of a `let`-bound closure
(`let floats = |k| ..; floats(..)`) was placed on a free function of that
name. The reference graph was built before both fixes, so it lacks those 6
functions' edges.

**The 226 edges only the SCIP graph has**, by what the compiler's output says
about that call (`arbiter.py` over `KOVAN_MIR_DUMP`):

| Verdict | Edges | Reading |
|---|---|---|
| The compiler has no call of that name in that function | 124 | Calls absent from the compiled code. All 66 calls were read on 2026-12-07: dead branches MIR removes even at `opt-level=0` (`let calc = false; if calc { .. }`), match arms under a disabled `cfg` (`#[cfg(feature = "parallel")] ComputeBackend::CpuMulti => ..`, which rust-analyzer resolves), calls inside `cfg(target_arch = "wasm32")` blocks of functions also built natively, and rust-analyzer misreads. The 58 function values sampled are locals the reference took for functions (`k`, `m`, `jobs`) or `let _ = f;` statements MIR drops |
| The compiler resolved it outside the workspace | 42 | 39 rust-analyzer misreads (29 inherent `f64::sqrt` put on petir's trait, 10 `format!` taken for a workspace `format`); 3 MIR-side (2 `Mul<Radioactivity>` impls, whose argument is uom's alias, which placing cannot see; one `cfg(test)` alternative) |
| The caller was not compiled | 31 | MIR-side gap, none of it code a default build compiles: 17 are example tests that do not compile at all (#2066: `delta_tracking_web/tests.rs:23` misses `urr_seed`; an `mc_studio` test calls `r_powi` without its trait), 14 are behind features neither this build nor the reference's own project file turns on (kembangan's `rustbca-std`, outram-foam-basic-lib's `parallel` and GPU tests, the system-BLAS bench, GPU examples); rust-analyzer's index holds references inside such items anyway |
| The compiler calls another workspace function of that name | 28 | sampled ones rust-analyzer's (12 are its four `RungBuilder` impls where the compiler calls `DataBuilder`'s) |
| MIR left it ambiguous | 1 | MIR-side gap (`parse::<rungs::Rung>` in one demo) |

So every call a default build compiles is placed except 4 (1 ambiguous, 3
outside): 0.002 % of the reference. The rest is code no build of this
configuration compiles, or rust-analyzer's mistakes.

**Tried and rejected (2026-12-07): answering the compiler's missing calls
from the source.** For calls with no compiler callee of that name, the
structural answer was tried (bare calls only, the caller's crate or an
imported name, parameters and closure arguments excluded). Of 113 edges it
added, 30 were rust-analyzer's and the others read were wrong (`m(x)` from a
tuple-bound closure placed in petir's `sparse`). The compiler index stays
what the compiler built.

Against the index (`--compare`): ~~165,514~~ 165,597 edges in both,
~~1,038~~ 955 only in the index (99.43 % recall), 32,598 only in MIR, by
what the index holds at the call: nothing 31,177; another function 82;
another function at some calls, nothing at others 902; the same function
attributed to a function around it 249; no token of that name 188.

**Results (2026-12-07, first measurement; superseded by the table above,
kept as the record of where the work started).**

| | Edges in both | Reference only | MIR only | Recall of the reference |
|---|---|---|---|---|
| Call graph (`call-graph-diff`, SCIP graph as reference) | 162,784 | 1,390 | 31,783 | 99.15 % |
| Function edges against the SCIP index | | | | 98.85 % |
| Structural index (syn) against the SCIP graph, for comparison | 107,486 | 56,688 | 11,596 | 65.5 % |

**The 1,390 edges only the SCIP graph had then**, by what the compiler's
output says about that call:

| Verdict | Edges | Reading |
|---|---|---|
| The compiler has no call of that name in that function | 941 | rust-analyzer's: an inherent method shadows a trait's (`x.cosh()` on `f64` is std's, not petir's `Real::cosh`), a nested function's calls attributed to the outer one, `format!` taken for a workspace `format` |
| The compiler calls another workspace function of that name | 128 | disagreements; the compiler chose the callee, kovan placed it |
| MIR left it ambiguous | 173 | MIR-side gap |
| The compiler resolved it outside the workspace | 77 | mostly MIR-side gaps; some are again rust-analyzer's (29 inherent `f64::sqrt` calls it puts on petir's trait) |
| The caller was not compiled, or its MIR header not placed | 71 | MIR-side gap (feature-gated or uncompilable code, derive-generated callers) |

So at most 321 edges (0.20 % of the reference) were then calls rust-analyzer
sees and this index misses. ~~The 941 "no call" edges were rust-analyzer's~~
CORRECTED 2026-12-07: not all of them. Many were MIR's: a nested function's
calls belong to the function around it in the reference (now merged), and
functions passed by reference or inside a promoted constant were not read
(now read); with the placement fixes the "no call" count fell to 123.

**The 31,783 edges only MIR had then.** Against the index, at the call token
(after the parity work: see above):

| What the SCIP index holds there | Edges |
|---|---|
| Nothing: rust-analyzer resolved no symbol (its inference gave up, as on `.set_timestep()` behind a `.lock().unwrap()`) | 30,852 |
| Another function, at every call | 91 |
| Another function at some calls, nothing at others | 914 |
| The same function, attributed to another function around it | 251 |
| No token of that name (an operator, a derive, a macro's expansion) | 184 |

Sampled disagreements were read by hand while this was built. Those that were
MIR's were fixed: a `#[path]` module mounting another crate's file, a wasm-only
shim of rayon's `ThreadPoolBuilder`, a bare name placed on a private item of
another target, a re-exported function placed by its folder. The remaining
ones sampled were rust-analyzer's, or the index's own token was a definition.

**Cost, same container, `KOVAN_CARGO_JOBS=2`.**

| Run | Time | Peak, one process | Peak, whole system |
|---|---|---|---|
| Generation from nothing | 20 min (1,167 s of `cargo check`) | 3.1 GB | 6.2 GB (overlapping a test build of mine: an upper bound) |
| Generation after a commit (incremental) | 189 s | 1.6 GB | 2.8 GB |
| Every workspace crate recompiled, dependencies kept (a shard schema change) | 370 s | 2.2–2.3 GB | 3.9–4.1 GB |
| Call graph from the shards (`call-graph --backend mir`) | 250–275 s (271 s after the parity work) | 1.76 GB | 2.2 GB |
| Placing the shards' calls (`mir-calls --compare`, after the parity work) | 30–40 s (53–67 s with the wasm shards) | | |
| Generation with the wasm pass, every workspace crate recompiled (schema change) | 857 s | | |
| Generation with the wasm pass, nothing changed | 85 s | | |
| For comparison, the semantic index (`--semantic`, 26 partitions) | about 82 min of rust-analyzer | 9.2 GB | |

**Interpretation.** The compiler's callees reach ~~99.15 %~~ ~~99.85 %~~
**99.86 %** of rust-analyzer's graph; of the 226 edges they do not reach, 4
are calls a default build compiles that this index does not place, and the
rest are rust-analyzer's mistakes or code no build of this configuration
compiles. They also find ~~31,783~~ ~~31,642~~ 31,995 edges rust-analyzer
does not, almost all calls whose
receiver rust-analyzer could not type, at a fifth of the memory. **Quote the
call-graph row of the first table**; the index row is the instrument used to
sort the differences, not a second result.

**Checked end to end (2026-12-07, same clone).** `kovan-cli index --mir
--check`: 6 min 16 s, peak 3.0 GB, 916 folders unchanged and 23 whose
recorded callees (from the earlier SCIP run) the compiler's differ from.
In the GUI (under Xvfb), "Index fresh…" with **Callees from: Compiler (rustc
MIR)** ran in the worker subprocess with progress and Cancel while the
window stayed usable, wrote the provenance marker `"backend": "mir"`, left
`kovan_root.toml`'s rust-analyzer history alone, and the Code Review view
then rebuilt its graph from the shards ("call graph from the COMPILER").

**Not yet measured:** the maintainer's desktop.

## Choosing it

"Index fresh…" in the Code Map view asks **Callees from** with one
dropdown, and lists the chosen backend's pros and cons
(`index_fresh::IndexBackendKind`):

| Backend | For | Against |
|---|---|---|
| Structural (syn), the default | no compiler, no rust-analyzer; about 2.4 GB and 6 min here; never guesses | not compiler-verified (65.5 % of rust-analyzer's edges); blind to methods on values other than `self` and to trait dispatch |
| Compiler (rustc MIR) | every callee the compiler's; 99 % of rust-analyzer's edges plus about 32,000 it cannot type; about 2 GB, incremental | the workspace must compile; first run about 20 min here; builds into `target/kovan-mir` |
| Semantic (rust-analyzer SCIP) | rust-analyzer's own view; also writes `kovan_links.json` | up to 10–12 GB per partition and about an hour here; needs rust-analyzer |

On the command line: `kovan-cli index` (structural), `kovan-cli index
--mir`, `kovan-cli index --semantic`, each also with `--fresh`.

## The compiler's diagnostics from the same check (GitHub #2071)

`mir_calls::generate_with_diagnostics` runs the check `generate` runs and
also returns rustc's diagnostics (`MirDiagnostic`: pass, package, target and
rustc's JSON message), so an editor needs no second `cargo check`. On the
command line: `kovan-cli mir-calls --diagnostics <file>` writes them as a
JSON array.

- **It uses `--message-format=json`.** `generate` keeps
  `json-render-diagnostics`, under which cargo renders the diagnostics to
  stderr itself and its stdout carries no `compiler-message` record
  (checked 2026-12-09): ~~the MIR check's stdout already holds them~~, as
  #2071 had it, is true only of `json`. The rendered text is echoed to
  stderr, so the log reads the same.
- **The default build runs with `--keep-going`**, and a failure is returned
  as `MirCheck::failed` rather than as an error. The shards are then
  incomplete, and the call graph should not be placed from them.
- **The passes overlap**, so one warning can come back once per pass. Each
  record says which pass it came from.
- **Pinned by** `tests/mir_diagnostics_2071.rs`: a fixture crate with an
  E0308 on line 1 and a warning on line 2 returns both, then fails; with the
  error fixed it returns the warning and succeeds. Both passed 2026-12-09,
  as predicted.

## Diagnosis

- `KOVAN_MIR_TRACE=<file>:<line>`: a caller's calls as the compiler printed
  them and where each was placed; `KOVAN_MIR_EXPLAIN=1` adds every
  declaration of the name with its module, cfg, reachability and export.
  Any other text prints the unplaced headers containing it, with their
  compilation.
- `KOVAN_SCIP_AT=<file>:<line>`: the SCIP index's occurrences on a line.
- `KOVAN_MIR_DUMP=<dir>`: the differing edges, the ambiguous calls, the
  unplaced headers and every placement (`raw.tsv`).
