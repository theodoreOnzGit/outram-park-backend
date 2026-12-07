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
   benchmark. No LLVM code is generated.
2. **One adapter reads rustc's MIR text** (`MirAdapter::TextV1`) into kovan's
   own per-compilation shard (`MirShard`, schema 4, in
   `target/kovan-mir/shards`). The adapter reads only function headers, call
   terminators and function-pointer coercions.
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
   re-exported). Anything that does not fit exactly one declaration is left
   unresolved, never guessed.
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

**Results (2026-12-07).**

| | Edges in both | Reference only | MIR only | Recall of the reference |
|---|---|---|---|---|
| Call graph (`call-graph-diff`, SCIP graph as reference) | 162,784 | 1,390 | 31,783 | **99.15 %** |
| Function edges against the SCIP index | | | | 98.85 % |
| Structural index (syn) against the SCIP graph, for comparison | 107,486 | 56,688 | 11,596 | 65.5 % |

**The 1,390 edges only the SCIP graph has**, by what the compiler's output says
about that call:

| Verdict | Edges | Reading |
|---|---|---|
| The compiler has no call of that name in that function | 941 | rust-analyzer's: an inherent method shadows a trait's (`x.cosh()` on `f64` is std's, not petir's `Real::cosh`), a nested function's calls attributed to the outer one, `format!` taken for a workspace `format` |
| The compiler calls another workspace function of that name | 128 | disagreements; the compiler chose the callee, kovan placed it |
| MIR left it ambiguous | 173 | MIR-side gap |
| The compiler resolved it outside the workspace | 77 | mostly MIR-side gaps; some are again rust-analyzer's (29 inherent `f64::sqrt` calls it puts on petir's trait) |
| The caller was not compiled, or its MIR header not placed | 71 | MIR-side gap (feature-gated or uncompilable code, derive-generated callers) |

So at most 321 edges (0.20 % of the reference) are calls rust-analyzer sees
and this index misses.

**The 31,783 edges only MIR has.** Against the index, at the call token:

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
| Call graph from the shards (`call-graph --backend mir`) | 250–275 s | 1.76 GB | 2.2 GB |
| For comparison, the semantic index (`--semantic`, 26 partitions) | about 82 min of rust-analyzer | 9.2 GB | |

**Interpretation.** The compiler's callees reach 99.15 % of rust-analyzer's
graph, and the edges they do not reach are mostly rust-analyzer's mistakes.
They also find 31,783 edges rust-analyzer does not, almost all calls whose
receiver rust-analyzer could not type, at a fifth of the memory. **Quote the
call-graph row**; the index row is the instrument used to sort the
differences, not a second result.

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

## Diagnosis

- `KOVAN_MIR_TRACE=<file>:<line>`: a caller's calls as the compiler printed
  them and where each was placed; `KOVAN_MIR_EXPLAIN=1` adds every
  declaration of the name with its module, cfg, reachability and export.
- `KOVAN_SCIP_AT=<file>:<line>`: the SCIP index's occurrences on a line.
- `KOVAN_MIR_DUMP=<dir>`: the differing edges, the ambiguous calls, the
  unplaced headers and every placement (`raw.tsv`).
