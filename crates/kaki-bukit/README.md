# KAKI BUKIT

**K**ernel for
**A**gent-based
**K**ey-resource
**I**nventory —
**B**ackend for
**U**tility,
**K**ey
**I**nfrastructure and
**T**ransactions

An independent, `no_std` pure-Rust translation of **CYCLUS**, the agent-based
nuclear fuel-cycle simulator, and **CYCAMORE**, its library of fuel-cycle
facility agents.

> **Named 2026-09-18** by the maintainer, replacing the provisional
> `outram-park-fork-cyclus` the porting branch carried (its own workspace entry
> said "naming provisional per maintainer"). KAKI BUKIT follows the Singapore
> place-name convention the ecosystem uses for first-party crates — Tampines,
> Bedok, Changi, Boon Lay, Farrer Park, Nee Soon, Kovan, Dhoby Ghaut — rather
> than the `outram-park-fork-*` prefix reserved for ports that stay close to
> their upstream's shape. See `docs/ecosystem-naming.md`.

> ⚠️ **Unverified until validated.** All code in this workspace is
> **unverified and untrusted** unless a specific verification & validation
> (V&V) case demonstrates otherwise. This crate is an **AI-assisted draft with
> no human V&V**. Not for nuclear facility operation, reactor control,
> safety-critical decision-making, or licensing decisions.

> **Not affiliated with the Cyclus project.** This is an independent fork, not
> endorsed by or supported by the Cyclus developers, CNERG, or the University
> of Wisconsin. See `NOTICE`.

> ~~**Name is provisional.** The maintainer has deferred the naming decision;
> `kaki-bukit` follows the workspace's `outram-park-fork-<project>`
> convention in the meantime.~~ **CORRECTED 2026-11-27** — the name is not
> provisional and does not follow the `outram-park-fork-*` convention: the
> note above records the maintainer naming it KAKI BUKIT on 2026-09-18, and
> the package name in `Cargo.toml` is `kaki-bukit`.

What this crate makes **studyable and challengeable** is Cyclus's dynamic
resource exchange, the market of requests, bids and trades recomputed every
time step, translated file by file so that each Rust routine can be read
beside the C++ it came from (every ported file names its upstream file and
commit). The places where the translation departs from upstream are listed
one by one in [`docs/port-notes.md`](docs/port-notes.md), including the
upstream quirks it reproduces on purpose, so a reader can check each choice.

## Knowledge in this crate

See the workspace [vision](../../VISION.md).

| Knowledge artifact | In this crate |
|---|---|
| Scientific literature | Ports CYCLUS (commit `d4faab7ce0566ccb8febfcf50915cdeedee59db0`) and CYCAMORE (commit `fee8c80190e0b91dafccae6b1a3129dc544441e8`), both BSD-3-Clause, and PyNE's `nucname` (BSD-2-Clause); provenance in [`upstream_source/README.md`](upstream_source/README.md) and `NOTICE`. Decay uses PETIR's CRAM48 (OpenMC's order-48 CRAM). |
| Mathematical equations | The enrichment value function $V(f)$ and separative work, the Bateman decay system in matrix form, and Kahan-compensated summation, below and in the module docs of `src/toolkit/enrichment.rs`, `src/decay.rs` and `src/arithmetic.rs`. The exchange (requests, bids, capacity constraints, greedy solver) is described in `src/exchange/`. |
| Source code | Kernel: `nuclide`, `composition`, `comp_math`, `material`, `product`, `resource`, `decay`, `limits`, `arithmetic`. Exchange: `src/exchange/` (graph, request, bid, portfolio, constraint, translate, greedy solver, preconditioner, trade). Simulation: `sim`, `context`, `agent`. Archetypes: `src/agents/` (every CYCAMORE archetype at `fee8c80`: `Source`, `Sink`, `Reactor`, `Enrichment`, `FuelFab`, `Separations`, `Storage`, `Mixer`, `Conversion`; institutions and region `DeployInst`, `ManagerInst`, `GrowthRegion` in `hierarchy`). Packaging: `package`. Random numbers: `random`. Toolkit: `src/toolkit/`. |
| Interactive simulations | None yet. The worked example is the integration test `tests/fuel_cycle.rs` (`mine_to_repository`: a twelve-step Region > Institution > Facility run through the real exchange). |
| Visualisations | None yet. |
| Verification and validation evidence | Closed-form verification in the unit tests (analytic exponential and two-species Bateman decay, separative work, hand-worked matching, mass conservation). Differential against a CYCLUS 1.6.0 binary, recorded 2026-11-13 (gh:#1431): [`verification_and_validation/cyclus_differential_gh1431/README.md`](verification_and_validation/cyclus_differential_gh1431/README.md), tests `tests/cyclus_differential.rs` and `tests/cyclus_differential_toolkit.rs`. Five Source/Sink exchange scenarios: 173 of 173 transaction rows bit-identical; enrichment kernels 70 of 70 bit-identical; CRAM48 vs CYCLUS's CRAM14 decay: 19 of 20 values within 2.4e-11 relative, the 20th at 2.84e-8. The binary is 1.6.0, not the pinned commits. Reactor against CYCLUS `d4faab7` + CYCAMORE `fee8c80` built from source (gh:#2006): 16 decks, 377 of 377 transaction rows and 758 of 758 reactor events bit-identical ([`verification_and_validation/cycamore_differential/reactor.md`](verification_and_validation/cycamore_differential/reactor.md), `tests/cycamore_differential_reactor.rs`). **Since 2026-12-01:** every CYCAMORE archetype, packaging, the random buy-policy modes, the exchange solver, the RNG and the kernel/toolkit modules are compared against CYCLUS/CYCAMORE built from source at the pinned commits; index and caveats in [`verification_and_validation/cycamore_differential/README.md`](verification_and_validation/cycamore_differential/README.md). No validation against measured fuel-cycle data. |
| Human reviews and corrections | 0 functions carry a kovan human-review stamp. No entry in `docs/human-corrections-to-ai-work.md`. Struck-through corrections below: the decay default (Uniform Taylor to CRAM48, gh:#999) and "no comparison against a Cyclus run" (gh:#1431). |

~~**Status:** the exchange for Source/Sink and the toolkit and decay kernels
have code-to-code evidence against CYCLUS 1.6.0, and `Reactor` against
CYCLUS/CYCAMORE at the pinned commits (gh:#2006); the eight unported CYCAMORE
archetypes have none, and nothing is validated.~~
**Status (CORRECTED 2026-12-01, #2003–#2017):** every CYCAMORE archetype is
ported and, with the kernel, packaging and RNG, has code-to-code evidence
against CYCLUS/CYCAMORE built at the pinned commits, bit-identical except the
documented cases in [`verification_and_validation/cycamore_differential/README.md`](verification_and_validation/cycamore_differential/README.md) (heap-address tie-breaks, one Cbc tie, and
five packaging rows within 9e-16 from heap-address arc order, flagged on #1614). Not ported: the Coin-OR MILP
exchange solver (#2015). Nothing is validated against measured data.

## What a fuel-cycle simulation is, and what makes Cyclus different

A nuclear fuel cycle is a set of facilities — mines, conversion and enrichment
plants, fuel fabricators, reactors, reprocessing plants, repositories — that
pass material between one another over discrete time steps. Most fuel-cycle
codes hard-wire those flows: this mine feeds that enrichment plant, which feeds
that reactor.

Cyclus does not. Each time step it runs a **dynamic resource exchange**:

1. Every consumer posts a **request** for a commodity, with a preference for
   each potential supplier.
2. Every producer answers with **bids**, each carrying its own capacity
   constraints.
3. A solver picks a set of **trades** that respects every constraint and
   maximises preference-weighted flow.

The facilities are agents; the market between them is recomputed from scratch
every step. That exchange is the heart of the code, and the heart of this
translation — see the [`exchange`](src/exchange/) module.

## Why `no_std`, and why every number comes from PETIR

This crate is `#![no_std]`, depending only on `alloc` and on
[`petir`](../petir), the workspace's `no_std` numerics library. ~~There is no
`std` anywhere,~~ **CORRECTED 2026-11-27** — the library never uses `std`,
except that an optional, off-by-default `std` feature adds
`impl std::error::Error for CyclusError` (`src/error.rs`) — and there is no C
dependency of any kind.

Two things follow, and both were the point:

- **It runs where a fuel-cycle code normally cannot.** Embedded in a
  controller, compiled to `wasm32` for a browser, or on Android — with no
  second implementation of anything to keep in sync.
- **Results are bit-identical across platforms.** PETIR's transcendental
  functions are one fixed pure-Rust implementation, where `std` dispatches to
  whatever libm the platform ships and those differ in the last ulp. For a
  code whose output is a mass balance someone will cite in a paper, run-to-run
  and machine-to-machine reproducibility is worth the constraint.

Concretely, PETIR supplies the natural logarithm behind the enrichment value
function

$$V(f) = (1 - 2f) \ln\left(\frac{1}{f} - 1\right)$$

the matrix algebra behind the decay solve

$$\frac{d\vec{N}}{dt} = \mathbf{A}\,\vec{N} \quad (\text{Bateman, in matrix form})$$

and the Kahan-compensated summation behind every composition total.

## Scope: what is NOT ported, and why

This crate is the **simulation kernel only**. The following upstream
subsystems are deliberately absent. Their absence is a design decision, not an
unfinished task:

| Upstream subsystem | Why it is not here |
|---|---|
| `hdf5_back`, `sqlite_back`, `recorder` | Output persistence, via C libraries. Cannot be `no_std`. |
| `xml_file_loader`, `xml_parser`, `infile_tree` | Input decks, via libxml2. Same reason. |
| `prog_solver`, `prog_translator`, `OsiCbcSolverInterface` | The mixed-integer LP exchange solver, via Coin-OR/Cbc — a C++ dependency an order of magnitude larger than this crate. The **greedy solver, which is upstream's default, is ported.** |
| `dynamic_module`, `discovery` | Loading agent archetypes from shared libraries at run time. Rust resolves the equivalent at compile time through an enum. |
| `pyhooks`, `pymodule`, `pyinfile` and the Cython layer | Python bindings. |
| `Decayer`'s bundled decay-chain data | Deprecated upstream in favour of PyNE's decay. More importantly, the workspace rule is that nuclear data lives in `njoy-outram-park-fork`, so decay here runs over a **caller-supplied** chain and this crate ships no nuclear data at all. |
| PyNE's atomic-mass table | Same rule. Conversion between atom and mass bases takes an explicit `AtomicMasses` argument. |

A downstream crate that wants persistence or XML input adds it on top. The
kernel does not need to know.

## How the C++ was translated

The workspace forbids trait objects, `Box<T>` and lifetime parameters. Cyclus
is built from all three, so the translation is not mechanical. The
substitutions are uniform enough to state once:

| Upstream C++ | Here |
|---|---|
| `virtual` dispatch over `Agent*` | an `AgentKind` enum, matched at each call |
| `boost::shared_ptr<ExchangeNode>` | `NodeId`, an index into an arena |
| `Resource::Ptr` | `Resource`, an owned enum |
| `std::map<Nuc, double>` | `CompMap`, a `BTreeMap` — ordered, so results reproduce |
| thrown exceptions | `Result<T>` |
| `boost::math::float_distance` | a hand-rolled `limits::float_distance` |
| a `shared_ptr<Converter>` functor | a `Converter` enum |

Enum dispatch is not a workaround here, it is a better fit: the set of
resource types and agent archetypes is closed, so exhaustiveness becomes a
compile error rather than a runtime string comparison.

Every ported file carries a `PROVENANCE` header block naming the upstream file
and commit, so any routine can be opened next to its source and read line for
line.

## Build and test

```bash
cargo build --release -p kaki-bukit
cargo test  --release -p kaki-bukit --lib --tests
```

The `no_std` claim is checked by building for targets that have no `std` to
fall back on:

```bash
rustup target add thumbv7em-none-eabihf wasm32-unknown-unknown
cargo build --release -p kaki-bukit --target thumbv7em-none-eabihf
cargo build --release -p kaki-bukit --target wasm32-unknown-unknown
```

## What is implemented

| Layer | State |
|---|---|
| Kernel: nuclides, compositions, materials, products, resources | complete |
| Resource exchange: graph, portfolios, constraints, translator, greedy solver + preconditioner | complete |
| Toolkit: material queries, enrichment, resource buffers, commodities, symbolic functions, geodesic positions, inventory tracking | complete |
| Decay: ~~Uniform Taylor matrix exponential~~ **PETIR CRAM48 by default, Uniform Taylor as an explicit choice (gh:#999, 2026-10-20)** over a caller-supplied chain | complete — but see the fidelity note below |
| Simulation: clock, six-phase loop, agent hierarchy, recipes, build/decommission scheduling | complete |
| CYCAMORE archetypes: `Source`, `Sink`, `Reactor` | complete (`Reactor`: ~~no packaging,~~ no position or `CommodityProducer` registration; see `src/agents/reactor.rs`. **CORRECTED 2026-12-01 (gh:#2017):** packaging — `Package`/`TransportUnit`, `keep_packaging` — is ported; ~~only the RNG-driven `uniform`/`normal` package strategies wait on gh:#2016~~ the RNG-driven `uniform`/`normal` strategies too, since 2026-12-01 (gh:#2016)) |
| CYCAMORE archetypes: `Storage`, `Enrichment`, `Separations`, `FuelFab`, `Mixer`, `DeployInst`, `ManagerInst`, `GrowthRegion` | ~~**not yet ported**~~ **CORRECTED 2026-12-01:** ported, with `Conversion`; each has a differential against the pinned build — see the table in `src/agents/mod.rs` |

The unported archetypes are **absent rather than stubbed**. A stub that
silently trades nothing would let a simulation run and produce a plausible,
wrong answer; a missing enum variant is a compile error.

## Verification & validation status

**Nothing in this crate is validated.** What exists is verification against
closed-form results, and it is recorded in the doc comment of each test:

- Decay is checked against the analytic single-species exponential and the
  closed-form two-species Bateman solution.
- Enrichment is checked against the closed-form separative-work expression.
- The exchange solver is checked against hand-worked matching cases.
- Resource operations are checked for exact mass conservation.

**Decay is a known fidelity gap, not merely unvalidated.** This crate ports
upstream's `UniformTaylor` solver, but that solver is only reachable from
`Decayer`, which is deprecated upstream and never instantiated. Upstream's live
decay path is CRAM (`pyne_cram_expm_multiply14`). ~~Decay results here will
therefore **not** reproduce a modern Cyclus run, and the Uniform Taylor
truncation error is one-signed, costing 0.095 % of the atom inventory per year
at upstream's default tolerance. Use the `_with_tol` variants where a mass
balance matters. Full detail and the reuse path — `outram-park-fork-onix`
already has CRAM — are in `docs/port-notes.md`.~~ **CORRECTED 2026-10-20
(gh:#999):** decay now defaults to **PETIR's CRAM48** (OpenMC's order-48 CRAM),
which is closer to upstream's CRAM14 than Taylor was and conserves atoms to
round-off; the ported Uniform Taylor (and its one-signed 0.095 %/yr loss at
`tol = 1e-3`) is reachable as `DecaySolver::UniformTaylor` or the `_with_tol`
variants, and the comparison tests check one against the other. CRAM48 is
still not PyNE's CRAM14; the expected difference is ~1e-13 of the inventory
(see `docs/port-notes.md`). ~~No result here has been compared against a Cyclus
run.~~ **CORRECTED 2026-11-13 (gh:#1431):** the default (CRAM48) was compared
with CYCLUS 1.6.0's live `Composition::Decay` (CRAM14) on a five-nuclide
composition: 19 of 20 values agree to <= 2.4e-11 relative, and the 20th (a
9.3e-8 trace of Y-90) to 2.8e-8, where the port is the one within 1e-12 of the
analytic Bateman solution. See `verification_and_validation/cyclus_differential_gh1431/README.md`.

~~There is **no comparison against a Cyclus run**, and that is the single most
valuable thing that could be added.~~ **CORRECTED 2026-11-13 (gh:#1431):** the
first comparison against a CYCLUS 1.6.0 run exists (conda-forge binary):
five Source/Sink exchange scenarios (all 173 transaction rows bit-identical)
and the enrichment, Kahan, `comp_math` and decay kernels. It covers only what
the port implements: no ~~Reactor~~ (**ported 2026-12-01**, gh:#2006, differential in `verification_and_validation/cycamore_differential/reactor.md`), Enrichment facility, FuelFab, Separations,
Storage or Mixer exists to compare. Method, tables and caveats (the binary is
1.6.0, not the pinned commits): `verification_and_validation/cyclus_differential_gh1431/README.md`.

## Bookkeeping status

> Maintainer sign-off tracker (see the workspace `CLAUDE.md` "Bookkeeping
> pass" command). A crate is **complete** only once the maintainer has
> personally signed off on BOTH axes below.

| Axis | Status |
|---|---|
| Verification & Validation (V&V) — human-reviewed | ❌ Not yet manually checked |
| Human / user interface — human-reviewed | ❌ Not yet manually checked |

**Status: INCOMPLETE** until both axes are manually checked and cleared by the maintainer.

## Licence

~~GPL-3.0-only~~ **AGPL-3.0-only** (relicensed 2026-10-20, gh:#973). Derived from CYCLUS and CYCAMORE (both BSD-3-Clause) and from
PyNE's `nucname` (BSD-2-Clause). The relicensing is **one-way**. See `NOTICE`
and `upstream_source/README.md`.
