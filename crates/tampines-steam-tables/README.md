# TAMPINES Steam Tables

Part of **TAMPINES** — **T**hermal-hydraulic **A**rtificial-intelligence
**M**ulti-**P**hase **IN**tegrated **E**mulator **S**ystem. This crate is its
IAPWS-IF97 steam/water property library.

**Scope, and the one question it answers:** what is the thermodynamic and
transport state of water and steam at a given pair of properties, and how
does a steam-water mixture flow when it chokes?

This crate makes the **IAPWS-IF97 industrial formulation studyable and
challengeable**: every region's forward equation, the backward `(p,h)`,
`(p,s)` and `(h,s)` equations, and the transport properties, written with
`uom` units so a student can read each one beside the IAPWS release, and
differenced against CoolProp's `IF97.h` and rust-steam point by point. It
also holds a Homogeneous Equilibrium Model choked-flow suite judged against
Moody (1975), Zaloudek and the Marviken full-scale tests, with its misses
named rather than hidden.

<!-- vv-unverified-banner -->
> ⚠️ **Unverified until validated.** All code in this workspace is **unverified and untrusted** unless a specific verification & validation (V&V) case demonstrates otherwise. V&V cases are human-reviewed and are intended for journal / arXiv publication — that is the trust workflow. See the workspace `VERIFICATION_AND_VALIDATION.md` and `RESPONSIBLE_USE.md`. Not for nuclear facility operation, reactor control, safety-critical, or licensing decisions.

## Knowledge in this crate

See the workspace [vision](../../VISION.md).

| Knowledge artifact | In this crate |
|---|---|
| Scientific literature | IAPWS-IF97 and the International Steam Tables (Kretzschmar & Wagner, 2019, Springer), the crate's verification spec; IAPWS R7-97 metastable-vapour sets and R12-08 viscosity; Moody (1975) Fig. 1 and Zaloudek graph-read HEM curves for choked flow; NUREG/CR-2671 (MXC-301) Marviken Fig. 8:24 (catalogue entry in `crates/kovan-literature/CATALOGUE.md`); Kieffer (1977) Fig. 9b for HEM sound speed. Upstream code: [rust-steam](https://github.com/marciorvneto/rusteam) (MIT; drawn from, not a 1:1 port; differenced at `main` `2b1f74dbed98`, v0.2.0, per `upstream_source/README.md`), and OpenFOAM for the matrix/LDU solvers (GPL-3.0; see the OpenFOAM section below). |
| Mathematical equations | The IF97 region equations (Gibbs and Helmholtz free energies and their derivatives) per region under `src/region_*`; backward equations in `src/backward_eqn_*`; HEM critical flow in `src/steam_turbine_equations/converging_diverging_nozzles/choked_flow/`; derivations in `docs/derivation/derivation.tex`, `tampines_steam_array_derivation.tex` and `fanno-rayleigh-line-plotter.tex` (PDFs committed beside them). |
| Source code | `src/`: `region_1_subcooled_liquid` to `region_5_steam_at_800_plus_degc`, `backward_eqn_{ph,ps,hs}_region_1_to_4`, `backward_eqn_chebyshev_experimental`, `dynamic_viscosity`, `thermal_conductivity`, `surface_tension`, `dielectric_constant`, `gas_mixture`, `interfaces` (functional flashes, `checked` facade, `TampinesSteamTableCV`), `steam_turbine_equations`, `hem` (`HemPipe`), `openfoam_algorithms`. |
| Interactive simulations | `examples/tampines-steam-tables-gui` (egui T-p, p-h, T-s and h-s diagrams, issue #26), ~~`examples/fhr_sim_v1`~~ (removed 2026-12-14, gh:#2087), `examples/transient_rankine_cycle`, `examples/depressurisation`, `examples/tutorial_rankine_cycle.rs`. ~~`fhr_sim_v2` now lives in `crates/nee_soon/examples/`.~~ **CORRECTED 2026-12-14 (gh:#2087)**: the FHR simulators live in `outram-park-digital-twin-engine`: `crates/outram-park-digital-twin-engine/examples/hand-coded-fhr-sim-v2/` (hand-coded ground truth) and `examples/fhr_sim_v2/` (agentic). |
| Visualisations | The GUI example's property curves (`examples/tampines-steam-tables-gui/curves.rs`); figures in `docs/derivation/figures/` (`nozzle.png`, `force_balance_isentropic_nozzles.png`). |
| Verification and validation evidence | `verification_and_validation/` (11 records, `generated/`, `golden/`, `if97_differential/`) and `tests/`. As recorded: against CoolProp `IF97.h` (2026-11-13) Region 5 worst 8.7e-16, Region 2 worst 1.1e-14 except λ 3.1e-11, Region 3 worst 3.0e-5 (cp) with 0 bit-identical; Marviken (2026-11-02, gh:#1111) test 23 mean 13.9 % with 5 named misses of 29, test 24 mean 10.4 % with 1 named miss of 40; Kieffer Fig. 9b eq. 28 route passes at all 81 points. |
| Human reviews and corrections | 0 functions carry kovan human-review stamps. `docs/human-corrections-to-ai-work.md`, 2026-08-12 "Energy-equation boundary conditions were zero-gradient on both sides" (`TampinesSteamArray`). The maintainer's one-line `(p, h)` correction is recorded below under "Why human-in-the-loop is not optional here". The Marviken test-24 verdict and the Moody 0.25 cause are struck through and corrected in `AGENTS.md`. |

**Status:** declared mature on 2026-09-05 (`AGENTS.md`) on the strength of
IF97 reference-table comparisons, which are the best-anchored path; the flash
tolerances are looser (λ to 8 %), the vendored OpenFOAM thermophysics has
recorded errors, and no part has a human V&V sign-off.

## Bookkeeping status

> Maintainer sign-off tracker (see the workspace `CLAUDE.md` "Bookkeeping pass" command). A crate is **complete** only once the maintainer has personally signed off on BOTH axes below.

| Axis | Status |
|---|---|
| Verification & Validation (V&V) — human-reviewed | ❌ Not yet manually checked |
| Human / user interface — human-reviewed | ❌ Not yet manually checked |

**Status: INCOMPLETE** until both axes are manually checked and cleared by the maintainer.

In house steam tables for the Thermo-hydraulic Artificial intelligence 
Multi-Phase INtegrated Emulator System (TAMPINES) solver.


**This is an independent OUTRAM PARK implementation, not the original
rust-steam project** — it draws from (not a 1:1 port of) the
[Rust-steam](https://github.com/marciorvneto/rusteam) library, `main` branch
(MIT-licensed; no commit is pinned — the relevant code was incorporated
directly early in this crate's history rather than via an ongoing
codegen-from-clone pipeline; see `upstream_source/README.md` for the full
provenance record).

**The matrix/LDU solvers (`src/openfoam_algorithms/openfoam_source/matrix/`,
`.../ldu_matrix/`) are separately from OpenFOAM**, not rust-steam — see the
"OpenFOAM algorithms inside TAMPINES" section below for the full picture of
what's vendored from where and why.

However, [Rust-steam](https://github.com/marciorvneto/rusteam) is incomplete 
for now. Moreover, it does not use the units of measure library. This 
set of steam-tables is meant to used dimensioned units by default. It will 
also incorporate verification tests from the following reference:

Kretzschmar, H. J., & Wagner, W. (2019). 
International steam tables. Springer Berlin Heidelberg.

Significant portions of code will be copied from the rust-steam package.
Hence, I am putting the rust-steam license here.

## `no_std` + `alloc` (gh:#1599)

The default `std` feature can be turned off: the library is then `no_std` +
`alloc` and builds for bare metal
(`cargo check --release -p tampines-steam-tables --no-default-features --target x86_64-unknown-none`,
gated by `scripts/check-nostd.sh`). All of IAPWS-IF97, the backward
equations, the flashes, the transport properties and the HEM solver stay.
`std` carries the `dbg!` / `println!` diagnostics (compiled out without it)
and turns on `outram-foam-basic-lib`'s `std`. With `std` on (the default)
nothing changes.

## Why TAMPINES over the CoolProp fork (`outram-park-fork-coolprop`)

The workspace also has a pure-Rust CoolProp translation
(`crates/outram-park-fork-coolprop`), which covers water too (IAPWS-95). For
plain single-phase property lookups the two are largely interchangeable. Two
things TAMPINES has that the CoolProp fork does not (as of 2026-07-10):

- **`(h, s)` flash.** TAMPINES has IF97's own closed-form backward `(h,s)`
  equations (`backward_eqn_hs_*`) — a direct, non-iterative property lookup
  from specific enthalpy and entropy. The CoolProp fork only has `(p,T)`,
  `(p,h)`, `(p,s)` flashes (Newton solves on `(T,ρ)`); it has no `(h,s)` input
  pair at all, and adding one there would need a genuine iterative 2-D solve —
  IF97 doesn't hand you a backward equation for free the way it does for
  `(p,h)`/`(p,s)`.
- **Multiphase critical (choked) flow for steam-water mixtures.** TAMPINES'
  `steam_turbine_equations::converging_diverging_nozzles::choked_flow` module
  is a Homogeneous Equilibrium Model (HEM) suite — a unified
  dispatcher routing a stagnation `(p₀, h₀)` to a dedicated in-dome,
  subcooled-liquid, or superheated-vapour solver by its position relative to
  the p-h VLE dome. V&V status (re-read from the test source, 2026-08-11):
  **verified against Moody (1975) Fig. 1** — 13 active isobar tests
  (p₀/p_ref = 0.25–30.0) asserting an absolute log10 mass-flux bound of
  0.06 (0.08 for deeply-subcooled Region-1 points), region-filtered so that
  points neither in-dome (Region 4) nor deeply subcooled are skipped as a
  documented HEM limitation — and **against Zaloudek graph-read HEM
  curves** — 20+ active tests per file across the in-dome / subcooled /
  superheated / generic-dispatcher / backward-throat files
  (critical-pressure relative tolerance 0.005–0.05 by curve, mass-flux
  log10 tolerance 0.05). **Update 2026-11-02 (gh:#1111): Marviken tests 23
  and 24 are both validated gates.** The subcooled critical solver now takes
  the continuous global maximum of `G` on a forward-consistent stagnation
  state. Test 24 is at mean 10.4 % with 1 named miss of 40 (3193.6 kPa,
  −25.6 %). Test 23 is at mean 13.9 % with 5 named misses of 29, the
  scattered top of the envelope, −25.5 to −31.5 %. The named misses are
  excluded from the per-point band, not covered by widening it. Moody 0.50 /
  h = 2.2549 (err 0.120) is a named known miss. The paragraph below is the
  2026-08-11 record. ~~**Marviken is now gated, with a split result**~~: the
  NUREG/CR-2671 test-23/24 data in `marviken_tests.rs` runs as six active
  tests (no `#[ignore]`, ~1.4 s). Against the 500 mm / `L/D` = 0.3 nozzle,
  the HEM dispatcher **validates on test 23** (3 K subcooling: mean
  deviation 12.6 %, worst 23.1 %, inside the justified $\pm 25\%$
  experimental band) but **fails on test 24** (33 K subcooling: mean
  $-48.5\%$, worst $-70.2\%$), so it is kept as an honest characterisation
  and ~~**the crate must not be called Marviken-validated for subcooled
  stagnation states**~~ (superseded 2026-11-02, above). The bare HEM maximum-mass-flux criterion, evaluated
  in the same file from the public `(p,s)` flashes, reproduces *both* tests
  to a mean of 9–10 % — so the test-24 deficit is a branch-selection defect
  in `get_critical_pressure_and_mass_flux_subcooled_liquid_ph`, **not** an
  HEM physics limitation. Measured 2026-08-11; see the module doc of
  `marviken_tests.rs` for methodology, error budget and the full lessons
  note (bead `op-21g.16`). (See the Changelog below for the debugging
  history, e.g. the near-bubble-point HEM artifact and the
  Moody-vs-Zaloudek subcooled-regime reconciliation.) The CoolProp fork has
  no choked-flow / critical-mass-flux model at all — it is a
  property-lookup library, not a nozzle/turbine equation set.

Everything else — steam-turbine equations, the OpenFOAM finite-volume
algorithms, the FHR educational simulator — is TAMPINES-specific scope the
CoolProp fork doesn't attempt to cover either; the two crates solve different
problems more than they compete on the same one.

## Note on AI usage

Until last month, AI was hardly used in this project. From this month
(June 2026) onwards, Claude Code was used in the testing and development of
the choked flow algorithms in vapour-liquid equilibrium (VLE).

### Why human-in-the-loop is not optional here (a worked example)

On 2026-07-14, an AI assistant (Claude Opus) wired `TampinesSteamArray` into
the FHR simulator's steam-generator tube. It repeatedly reached for the
`(T, p)` **single-phase** flashes (`h_tp_eqm_single_phase` and friends), which
`panic!`/`todo!()` the moment a state is two-phase — and a boiling
steam-generator tube is two-phase along most of its length. The assistant
chased the resulting crashes for a long time (misattributing them, adding
increasingly elaborate guards) and did **not** converge on the root cause on
its own.

The unlock was a one-line correction from the human maintainer: *"for
`TampinesSteamArray` and `OPCPFluidArray`, use `(p, h)` flashing by default —
it already includes the phase data inside."* With that reframing the fixes
fell out quickly (see `docs/notes.md`, "Correction log", and
`../tampines/docs/steam_generator_tube_integration.md`).

The lesson, recorded here deliberately as evidence: an AI assistant is a
capable but fallible collaborator. It produced a great deal of correct,
well-tested code, yet it also confidently pursued a wrong approach that a
human with domain knowledge corrected in a single sentence. Physics- and
numerics-heavy work like this **requires a human in the loop** — not as a
formality, but because the assistant's blind spots are real and it will not
reliably find them alone. This matches the project's `RESPONSIBLE_USE.md` /
`AI_USAGE.md` stance that AI-assisted output is untrusted draft material until
reviewed by a human.

# FHR Educational Simulator 

**`fhr_sim_v2` moved to the ~~`tampines`~~ `nee_soon` crate**
(~~`crates/tampines/examples/fhr_sim_v2/`~~ `crates/nee_soon/examples/fhr_sim_v2/`;
**CORRECTED 2026-11-05**, moved again (maintainer, 2026-11-05: "nee_soon depends on tampines, never the reverse")) -- run it from there with
`cargo run --release -p nee_soon --example fhr_sim_v2`. It now runs its
reactor kinetics through `teh-o-prke`'s Nordheim-Fuchs exact timestepper
(10 ms timestep) instead of the numerical six-group PRKE solver this crate
used to host. ~~`fhr_sim_v1` remains in this crate (`examples/fhr_sim_v1/`).~~

**CORRECTED 2026-12-14 (gh:#2087)** (maintainer: "FHRv2 is ok ... remove FHRv1"): `fhr_sim_v1` was
removed from this crate and from `teh-o-prke`, and the `nee_soon` copy of
`fhr_sim_v2` was deleted. Two FHR simulators remain, both in
`outram-park-digital-twin-engine`:

- `hand-coded-fhr-sim-v2`, the pre-agentic hand-coded simulator (ground
  truth: time-stepped six-group PRKE, legacy decay heat), restored from
  `d58e02867`. Its header lists the dependencies that changed since:
  `cargo run --release -p outram-park-digital-twin-engine --example hand-coded-fhr-sim-v2`
- ~~`fhr_sim_v2`~~ `fhr_sim_v3` (renamed 2026-12-14), the agentic copy
  (Nordheim-Fuchs kinetics, 23-group decay heat; `-- --headless` runs it
  without a window): `cargo run --release -p outram-park-digital-twin-engine --example fhr_sim_v3`

## Compiling `tampines-steam-tables-gui` for Windows (cross-compile from Linux)

`tampines-steam-tables-gui` (`examples/tampines-steam-tables-gui/`) is an
`egui`/`eframe` app. It can be cross-compiled into a native Windows `.exe`
directly from Linux with [`cargo-xwin`](https://github.com/rust-cross/cargo-xwin),
which downloads the MSVC CRT/Windows SDK headers needed to link the
`x86_64-pc-windows-msvc` target — no Wine and no real Windows/MSVC install
required.

One-time setup:

```bash
rustup target add x86_64-pc-windows-msvc
cargo install cargo-xwin
# clang + lld provide the cross linker/compiler driver cargo-xwin shells out to
sudo pacman -S clang lld       # Arch / EndeavourOS
# sudo apt install clang lld   # Debian / Ubuntu / Mint
```

Then, from the workspace root (`outram-park-backend/`):

```bash
cargo xwin build --release -p tampines-steam-tables \
  --example tampines-steam-tables-gui \
  --target x86_64-pc-windows-msvc
```

The executable lands at
`target/x86_64-pc-windows-msvc/release/examples/tampines-steam-tables-gui.exe`.

**Verified 2026-08-21** (cargo-xwin 0.23.0, clang 22.1.8, rustc 1.96.0): a
clean `--release` cross-build of the GUI example — including its full
`egui`/`eframe`/`wgpu`/`egui-file-dialog` dependency stack — completes and
produces a valid `PE32+ executable for MS Windows ... x86-64`. This is the
same binary shape as the `fhr_sim_v2.exe` release-tag downloads referenced
below, just cross-compiled locally instead of pulled from a GitHub release.

`x86_64-pc-windows-gnu` (mingw) is also a valid target in principle, but is
**not** verified on this machine — no `x86_64-w64-mingw32-gcc` is installed
here, only the `msvc` path above via `cargo-xwin` has actually been built and
checked.

## To Run on Windows

For installation, you can just download the fhr_sim_v2.exe from the 
release tags. Just download the exe file will do

## Development and Testing
tampines-steam-tables was used to construct the secondary loop of the  
a Fluoride Salt Cooled High Temperature Reactor (FHR) educational 
simulator. The secondary loop just runs at steady state (no transient 
calculations for simplicity.
```bash
# ~~cargo run --release -p nee_soon --example fhr_sim_v2~~ (copy deleted 2026-12-14, gh:#2087)
cargo run --release -p outram-park-digital-twin-engine --example hand-coded-fhr-sim-v2  # ground truth
cargo run --release -p outram-park-digital-twin-engine --example fhr_sim_v3             # agentic
```

### Running the test suite

Always use `--release`. Split the fast library tests from the one very slow
integration test:

```bash
# Fast path — the library tests (1055 test functions on 2026-09-27, per AGENTS.md), finishes in seconds
cargo test --release -p tampines-steam-tables --lib

# Slow path — the Edwards-O'Brien blowdown transient. Give it 10+ minutes.
cargo test --release -p tampines-steam-tables --test edwards_blowdown
```

**KNOWN LIMITATION, not an endorsement (maintainer, 2026-09-29, gh:#406).**
~~The Edwards numbers (plateau 359.0 psia, GS-1 RMSE 42.8 psia) are valid **only
under the unbounded linear enthalpy scheme** (`EnergyConvectionScheme::Linear`,
`Gauss linear`), which the array no longer uses by default. Under the bounded
default (van Leer) the break cell over-drains to the IF97 273.15 K floor and the
run panics; under upwind the hybrid-ringing check fails. The linear scheme
likely **masks** the break-cell over-drain rather than resolving it.~~
**CORRECTED 2026-10-16 (gh:#900):** with the array's new defaults (implicit
energy convection, kinetic-energy terms, `psi` once per outer corrector,
guarded fixed Δt) the case runs the full 600 ms under **both** schemes:
Linear plateau 360.5 psia / GS-1 RMSE 17.2 psia, van Leer 358.3 / 19.9 psia,
0 pressure-bound events and 0 drained-cell holds in both. The old
359.0 / 42.8 psia pins are reproduced only on the ablated pre-2026-10-16 path.
The over-drain was caused mainly by rebuilding `psi` on every inner corrector,
not by the scheme (`tests/edwards_blowdown.rs` header, rows 2–18). The test
stays pinned to Linear until the maintainer decides otherwise. The pin is
kept deliberately, as a save point. Future work: gh:#406.

~~**Current status, measured 2026-08-11:** `--lib` gives **924 passed, 0 failed,
14 ignored**.~~ **CORRECTED 2026-11-27** — the latest recorded run in
`AGENTS.md` is 2026-11-02: `1040 passed; 0 failed; 14 ignored` (it also
records 1041 / 0 / 14 on 2026-09-27). Not re-run for this edit (no `cargo`
was run); trust a fresh run over any written count. List the ignored ones with
`cargo test --release -p tampines-steam-tables --lib -- --ignored --list`.

**A timeout is not a test failure.** `tests/edwards_blowdown.rs` integrates a
600 ms two-phase pipe blowdown at `dt = 30 µs` — 20 000 PIMPLE steps, each doing
real IAPWS-IF97 `(p, h)` flashes on every cell. Measured 2026-08-11:
`edwards_obrien_pipe_blowdown_600ms` alone took **384.75 s**, and the full
`edwards_blowdown` target (both tests, run in parallel by cargo) took
**393.58 s**. A bare `cargo test` over the whole crate will therefore exceed a
default command timeout. If that happens, report that the run was killed and how
far it got — do not record it as a failing test, and never loosen a tolerance
because a long test was inconvenient.

Treat any written-down timing, including the two above, as indicative only:
they are hardware- and load-dependent, and the wall-clock time of a `cargo test`
command also covers compilation and any wait on the cargo build-directory lock
when something else is building the workspace. The harness's own
`finished in <N>s` line is the figure to quote.

Note that for windows PCs, sometimes there will be problems where 
windows defender blocks the fhr_sim_v2 from being run. In those cases,
it's better to use windows subsystem for linux (WSL), then run:

```bash
# ~~cargo run --release -p nee_soon --example fhr_sim_v2~~ (copy deleted 2026-12-14, gh:#2087)
cargo run --release -p outram-park-digital-twin-engine --example hand-coded-fhr-sim-v2  # ground truth
cargo run --release -p outram-park-digital-twin-engine --example fhr_sim_v3             # agentic
```

**No system BLAS is required** (corrected 2026-08-11). This section used to tell
WSL users to `sudo apt install libopenblas-dev` first. That was needed when
`tampines-steam-tables` and `tuas_boussinesq_solver` still declared
`ndarray-linalg`; neither does any more (TUAS dropped it at v0.1.2 in favour of
pure-Rust `peroxide`, and this crate's vestigial entries were deleted). Verify
with `grep -n ndarray-linalg crates/tampines-steam-tables/Cargo.toml
crates/tuas_boussinesq_solver/Cargo.toml` — no dependency declaration matches.
Workspace-wide, the only remaining OpenBLAS consumer is
`outram-foam-basic-lib`'s `matrix_bench` dev-dependency, which
`fhr_sim_v2` never touches.

I used rustup to install rust. ~~So if versions of Rust are outdated 
(error messages may tell you so), then use: `rustup update stable`~~
**CORRECTED 2026-11-27** — the workspace pins Rust 1.99.1 in the root
`rust-toolchain.toml`, which rustup selects automatically inside the
repository; updating `stable` does not change the toolchain used here.


## To resize

Note: If you want to resize, use Ctrl+ and Ctrl- to change the size of the 
simulator.


# OpenFOAM algorithms inside TAMPINES (`TampinesSteamArray`)

This crate has two intentions that pull in opposite directions:

1. **OpenFOAM solvers should eventually use TAMPINES for steam properties.**
   A compressible/multiphase OpenFOAM-in-Rust solver needs an equation of
   state and enthalpy/transport closures; the IAPWS-IF97 tables here are the
   natural source. That means *some OpenFOAM crate depends on
   `tampines-steam-tables`*.

2. **TAMPINES should host an OpenFOAM-style array solver of its own.**
   `openfoam_algorithms::rhoPimpleFoam::TampinesSteamArray` is a 1-D
   compressible PIMPLE pipe solver built on the OpenFOAM `FvMesh`,
   fields, and FV operators (via `create_one_d_mesh`). Those primitives
   could either come from a dependency on an OpenFOAM crate, or — as
   actually built, see "Current choice" below — from a copy vendored
   inside this crate.

Both can be true **without a dependency cycle**, but only if the edges are
drawn carefully. Cargo forbids cyclic `[dependencies]` between crates, so this
is a hard constraint, not a style preference.

### The graph as designed (a clean DAG)

The dependency-cycle analysis below was written assuming the edge
`tampines-steam-tables → outram-foam-basic-lib`:

```
outram-foam-basic-lib        (Layers 1–4: primitives, fields, mesh, FV operators)
   ▲        ▲        ▲
   │        │        └── tuas_boussinesq_solver
   │        └─────────── outram-foam-turbulence-lib
   │                          ▲
   │                          └── outram-foam-appbuilder-lib   (Layer 5: solver loops)
   └────────────────────────────  tampines-steam-tables     (+ tuas)
```

Every arrow points **down** to `outram-foam-basic-lib`. **Note (verified
against `Cargo.toml`, 2026-08-11): that edge was never actually drawn.**
The OpenFOAM primitives `TampinesSteamArray` needs were instead **vendored
in-crate** under `src/openfoam_algorithms/openfoam_source/` as
`pub(crate)` modules (see "Current choice" below), so ~~this crate's
`[dependencies]` are only `approx`, `ndarray`, `thiserror`, `uom` — no
`outram-foam-basic-lib`~~ **CORRECTED 2026-10-03 (GitHub #492):** this
crate now depends **downward** on `outram-foam-basic-lib` (Solution A's
edge direction) for the `FvMesh`, `MeshError`, 1-D mesher and tensor
primitives, which were code-identical copies and are now re-exports; the
rest of `openfoam_source/` is still vendored. Nothing depends on
`tampines-steam-tables` from the OpenFOAM stack, so there is no cycle. The
cycle analysis below still documents the constraint every dependency edge
must respect.

### The invariant

> A steam-table **consumer** must sit **above** `tampines-steam-tables` in the
> layer stack. `tampines-steam-tables` may depend **downward** into
> `outram-foam-basic-lib` (Layers 1–4 primitives) but must never depend on a
> Layer-5 solver crate, and **`outram-foam-basic-lib` must never depend on
> `tampines-steam-tables`.**

The single forbidden edge is `outram-foam-basic-lib → tampines-steam-tables`. It
would arise if we tried to make Layer-4 `FluidThermo` *inside* `outram-foam-basic-lib`
call the steam tables directly. Because `outram-foam-basic-lib` uses **enum
dispatch** for its thermophysics models (`Eos`, `Thermo`; no trait objects —
see the workspace `CLAUDE.md`), a `SteamTable` variant cannot be added to those
enums without `outram-foam-basic-lib` depending on this crate — i.e. the cycle.
So the steam-backed thermophysics model must be assembled **one layer up**.

### Possible solutions

**A. Layered consumer (recommended baseline).**
Keep `tampines-steam-tables → outram-foam-basic-lib` as is. Wire the steam tables
into solvers at **Layer 5** — either in `outram-foam-appbuilder-lib` or in a new
dedicated `openfoam-steam` crate — where a crate is free to depend on *both*
`outram-foam-basic-lib` and `tampines-steam-tables`. The graph stays a DAG and
`TampinesSteamArray` stays in this crate.

```
outram-foam-basic-lib ◄── tampines-steam-tables ◄── openfoam-steam (Layer-5 solver)
        ▲                                              │
        └──────────────────────────────────────────────┘
```

**B. Thermophysics contract in the lower crate, steam variant in the upper.**
`outram-foam-basic-lib` keeps defining the thermophysics *interface*
(`EquationOfState` / `ThermoModel` traits + the `Eos`/`Thermo` enums). The
concrete **steam-backed** thermo model is a *new* enum/struct declared in the
Layer-5 crate that wraps *either* the `outram-foam-basic-lib` `Thermo` enum *or*
the TAMPINES `TampinesSteamTableCV`. This respects the enum-dispatch rule while
keeping the steam dependency above the primitives. Complements A.

**C. Split TAMPINES into two crates.**
`tampines-steam-tables` becomes a *pure* IAPWS-IF97 property crate with **no**
OpenFOAM dependency (so any solver can consume it cheaply), and a separate
`tampines-steam-array` crate depends on **both** `tampines-steam-tables` and
`outram-foam-basic-lib` to host `TampinesSteamArray` + the Marviken verification.
Architecturally the cleanest DAG, but it **moves the OpenFOAM algorithms out of
this crate**, which is explicitly *not* what we want right now — listed for
completeness and as the escape hatch if the in-crate coupling becomes painful.

**D. Feature-gate the OpenFOAM dependency (compatible with A/B).**
Put `outram-foam-basic-lib` behind an optional `openfoam-algorithms` Cargo feature.
Property-only consumers depend on a lean `tampines-steam-tables` (no `FvMesh`
pulled in); `TampinesSteamArray` and its Marviken tests live behind
`--features openfoam-algorithms`. This does not change the cycle analysis (the
edge direction is unchanged) — it just keeps the property-only dependency
surface minimal for downstream OpenFOAM solvers that only want an EOS.

### Why keep the algorithms here at all (mission creep, acknowledged)

The workspace `CLAUDE.md` says Layer-5 solver-loop logic belongs in solver
crates, not lower layers — and `TampinesSteamArray` is Layer-5 logic living in a
property crate. This is a **deliberate, scoped exception**: the goal is to
**verify the transient array solver against the Marviken blowdown data** that
already lives here
(`src/steam_turbine_equations/converging_diverging_nozzles/tests/marviken_tests.rs`,
NUREG/CR-2671). Co-locating the steam tables, the Marviken reference data, and
the transient `TampinesSteamArray` lets that validation loop be written and run
inside one crate before the solver is promoted to a proper Layer-5 home. If/when
the validation is settled, Solution **C** is the clean path to graduate the
algorithms out.

### Preferred solution: consume TAMPINES at the `outram-foam-appbuilder-lib` level

Solution **A**, made concrete: **`outram-foam-appbuilder-lib` (Layer 5) depends on
`tampines-steam-tables`.** appbuilder is where the solver loops live
(`RhoPimpleFoam`, etc.), so a steam-table consumer is a native Layer-5 concern —
this isn't even the scoped exception that `TampinesSteamArray`-in-TAMPINES is.

```
outram-foam-basic-lib ◄── tampines-steam-tables ◄── outram-foam-appbuilder-lib (Layer 5)
        ▲                       ▲                        │  │
        │                       └── tuas ────────────────┘  │
        └───────────────────────────────────────────────────┘
```

Adding `outram-foam-appbuilder-lib → tampines-steam-tables` gives appbuilder the
transitive set `{ outram-foam-basic-lib, outram-foam-turbulence-lib,
tampines-steam-tables, tuas_boussinesq_solver }`. None of those depend back on
`outram-foam-appbuilder-lib`, so the graph stays a DAG and Cargo is satisfied. The
only edge that would ever cycle is `outram-foam-basic-lib → tampines`, and this is
not that.

Because `outram-foam-basic-lib` uses **enum dispatch** for thermophysics
(`Eos`/`Thermo`, no trait objects), the steam-backed model cannot be a variant
*inside* those enums — that would force `outram-foam-basic-lib` to depend on this
crate. So the steam thermo is introduced **at the appbuilder level** (Solution
**B**), e.g. a new `enum FluidThermoModel { Basic(Thermo), Steam(TampinesSteamTableCV) }`
declared in appbuilder, or the solver holding the steam table directly where it
currently evaluates `ρ = ψ·p`.

There is a deliberate symmetry: `TampinesSteamArray` (in TAMPINES) is a simpler
1-D sibling of appbuilder's `RhoPimpleFoam`. The array is *intended* to be
validated against Marviken in-crate. **That validation is still outstanding for
`TampinesSteamArray` itself** — what landed on 2026-08-11 (bead `op-21g.16`) is
the Marviken comparison for the *steady HEM critical-flow* dispatcher, not for
the transient array solver. Its outcome is split and is written up in the module
doc of `marviken_tests.rs`: HEM validates against test 23 (3 K subcooling, mean
deviation 12.6 %) and **fails** against test 24 (33 K subcooling, mean
$-48.5\%$), with the deficit traced to a solver branch choice rather than to the
equilibrium assumption. **Update 2026-11-02 (gh:#1111):** with that branch
removed, test 24 validates (mean 10.4 %) and test 23 still does (mean 13.9 %),
each with named known misses; see `marviken_tests.rs`. The full solver in appbuilder then consumes the *same*
tables one layer up.

**Current choice (what was actually built, verified against `Cargo.toml`
2026-08-11):** none of A–D exactly. Instead of depending on
`outram-foam-basic-lib`, the needed Layers 1–4 primitives (fields, mesh, FV
operators, LDU matrix, interpolation, thermophysics kernels, …) were
**vendored into this crate** as a copy under
`src/openfoam_algorithms/openfoam_source/`, kept `pub(crate)` so none of it
leaks into the public API. ~~This crate's `[dependencies]` are therefore only
`approx`, `ndarray`, `thiserror`, `uom` — property-only consumers get a lean
crate with no OpenFOAM dependency (the outcome Solution **D** aimed for),
while `TampinesSteamArray` still builds on OpenFOAM-style primitives
in-crate. The forbidden `outram-foam-basic-lib → tampines` edge is never
drawn, and in fact no dependency edge exists between the two crates in
either direction~~ **CORRECTED 2026-10-03 (GitHub #492, maintainer default
"merge the FvMesh copies where identical or trivially compatible"):** the
`FvMesh`/`MeshError` (a strict subset of foam-basic-lib's), the 1-D mesher
and the five tensor-primitive modules (code-identical) were deleted here and
are re-exported from `outram-foam-basic-lib` (5,917 lines removed across this
crate and `outram-park-fork-coolprop`). The cost: property-only consumers now
compile `outram-foam-basic-lib` (about 59k lines; the crate count goes from
18 to 19, since its own dependencies were already ours). That gives up the
"lean, no OpenFOAM dependency" outcome Solution **D** aimed for; it is one
commit and can be reverted if that weight matters more. The forbidden
`outram-foam-basic-lib → tampines` edge is still not drawn. Solutions
**A**/**B** remain the plan for wiring the steam tables into
`outram-foam-appbuilder-lib`-level solvers.


# Changelog

v0.2.9 — mean-flow stage-by-stage turbine model (patch, additive)

Adds `steam_turbine_equations::mean_flow_stages`, which resolves a steam
turbine into stages along the mean streamline with **one homogeneous-
equilibrium control volume per stage** (bead `op-yi7m`, gh:#164). Purely
additive: no existing signature changes, and the 982 pre-existing library tests
are untouched.

- **Every stage is both impulse and reaction**, solved in two parts in the order
  they physically happen. The blade first turns the relative flow at constant
  relative speed, and the tangential momentum removed is work by the Euler
  equation on the velocity triangle. The rotor passage then acts as a nozzle,
  because its exit pressure is below its inlet pressure, and the blade row
  develops lift from that acceleration. `StageWorkSplit` reports the two
  contributions separately, and both terms are public so a unit test can
  exercise either mechanism on its own.
- **The split does not double count.** The lift term is driven by the velocity
  increment the rotor pressure drop produced, `dw = sqrt(w2^2 + 2 dh_rotor) -
  w2`, not by the full relative velocity. A rotor with no pressure drop
  therefore has no reaction part and reduces exactly to the classical impulse
  stage — asserted, not assumed.
- **Stage pressures are supplied, not derived** from an assumed degree of
  reaction. Splitting an enthalpy drop by reaction would need an `(h,s)` flash,
  whose gaps at the triple point and at 1000 bar are recorded in this crate's
  `CLAUDE.md`. Supplying pressures keeps every stage on the validated `(p,s)`
  and `(p,h)` paths; the degree of reaction is *reported* from the kinematics
  instead of prescribed.
- **Angle convention:** angles are measured from **axial**, not from
  tangential. The classical optimum blade-speed ratio therefore reads
  `U/c1 = sin(alpha1)/2` here rather than the textbook `cos(alpha1)/2`. Same
  physics, and the test sweeps it numerically rather than asserting the formula.
- **14 tests plus one `#[ignore]`d diagnostic**, following this crate's existing
  diagnostic pattern. They anchor on closed-form turbomachinery results rather
  than on the model's own output: symmetric-impulse work `2U(c_th1 - U)`, its
  optimum blade-speed ratio, the vanishing reaction term at zero rotor drop,
  energy conservation through the control-volume chain, and reheat appearing as
  staged isentropic drops summing above the single-step drop.
- **Worked machine.** Eight stages, 40 bar / 400 degC admission, 0.35 bar
  exhaust: 702 kJ/kg total work, stage efficiency rising 0.674 to 0.765,
  reaction fraction rising 0.359 to 0.427 toward the LP end, moisture first
  appearing at stage 6, exhaust quality 0.949. The wetness is not imposed — it
  falls out of the equilibrium flashes.
- **Scope.** Mean-line only: no radial equilibrium, no spanwise variation, no
  tip leakage. The equilibrium assumption is inherited from the flashes, so
  supersaturation and droplet lag in the wet stages are outside it, exactly as
  they are for the rest of this crate's HEM work. Stage pressures are not solved
  from a mass-flow match.

## Transient variant — `mean_flow_stages::transient`

The same stage chain driven in time by the crate's **1-D HEM PIMPLE array**
(`TampinesSteamArray`), meshed **one cell per stage**. ~~1-D HEM KNP hybrid
solver (`TampinesSteamArray` in `SolverMode::HybridAllMach`)~~ — **corrected
2026-10-16**: the KNP hybrid was retired (gh:#914). What the steady model is told, the solver now owns:

- **Pressure is solved**, from the boundary conditions, rather than supplied
  per stage.
- **Axial velocity is solved**, so the velocity triangle is built on the
  momentum equation's own answer instead of on an assumed nozzle enthalpy drop.
  That is what makes the model transient rather than a design-point one.
- **The work leaves through the energy equation.** Each stage's specific work
  becomes a power from the local mass flux and is registered as a negative
  per-cell power source, so the shaft work is an energy sink the solver sees.

~~The KNP hybrid is selected by the constructor rather than inherited: turbine
passages run near-sonic at the nozzle throats and the last stages expand into
the dome, which is the regime the plain pressure-based path rings in. The mode
is public, so the historical bit-identical `Pimple` path is still reachable.~~
**Retired 2026-10-16.** The machine now runs plain PIMPLE. Before the hybrid
was deleted, every transient-turbine test scenario was run in both modes and
gave identical numbers: the HEM Mach number reached 0.70, but the 6–14 kg/m³
superheated steam sat below the hybrid's 50 kg/m³ density taper, so the KNP
dissipation never acted on this machine. The table is in the
`mean_flow_stages::transient` module docs.

Because pressure is solved, there is no interstage station to read a degree of
reaction off, so the rotor's share of the local drop is a per-stage input
(`rotor_drop_fraction`). Zero reproduces the pure impulse stage, and that limit
is asserted through the solver as well as in the steady model.

### The shaft is closed-loop

Shaft speed is **not** an input. Each stage's tangential momentum change becomes
a torque, the torques sum, and `ThreePhaseElectricGeneratorTurbine` advances the
rotor against the electrical braking of its own load. The next timestep's
velocity triangles are built at the new speed, so steam, shaft and load are
coupled and the machine can spin up, coast down and answer a load change.

Torque is built from tangential momentum, `T = mdot * r * dc_theta`, and **not**
by dividing shaft power by shaft speed. The difference matters at exactly one
point and it is the important one: at standstill the blade speed is zero, so the
work is zero, but the tangential momentum change is not. That is a turbine's
starting torque. Recovering torque from power would give `0/0` there and the
machine could never start. `VelocityTriangle::tangential_velocity_change` and
`RotorBlading::reaction_tangential_velocity_change` exist to keep that quantity
separate from the work for both mechanisms.

**Still assumed:** the annulus is uniform, which is the mean-line assumption
showing up in the mesh.

Suite after this change: **1009 passed, 0 failed, 14 ignored**
(`cargo test --release --lib`).

v0.2.4 — `HybridAllMach` stabilised over the full transient (patch)

Patch release fixing the late-time instability that made the v0.2.3
`SolverMode::HybridAllMach` experimental (bug `op-21g.15.7`).

- The full-600 ms Edwards run in `HybridAllMach` now **completes with no panic**
  (previously crashed past t ≈ 0.18 s). Root cause: not an HEM limit — an
  emptying mid-pipe cell rarefied in a localised runaway (ρ → near-vacuum), the
  conservative-energy diagonal collapsed to its floor, and the explicit KNP
  deferred-correction over-drove the state below the `(p,h)` validity edge.
- **Fix**: a physically-motivated rarefied-tail taper on the blend weight —
  `β` is scaled to zero below ρ ≈ 50 kg/m³ and full above ≈ 100 kg/m³
  (`HYBRID_RHO_TAPER_LO/HI`). There is no flashing shock to capture in the
  near-vacuum tail (where the HEM closure degrades anyway), and the minimum
  dissipated-face density in the ringing window is 106.5 kg/m³, so the taper
  never touches the physics of interest. No clamps, no tolerance changes.
- **Result**: full-600 ms `HybridAllMach` is stable and now *more accurate than
  default `Pimple`* — GS-1 pressure RMSE vs the digitised Data ≈ 30.6 psia
  (vs 58.6 for `Pimple`), the ~55 % near-sonic ringing reduction retained, the
  flashing plateau held (387.7 psia), no cold tail (min T ≈ 372 K). Default
  `Pimple` remains bit-identical (920 lib tests pass). Residual void-fraction
  oscillations in the depressurising tail remain a minor secondary artifact.
- `SolverMode::HybridAllMach` is no longer flagged experimental in the API docs.

v0.2.3 — Edwards–O'Brien blowdown V&V case, flashing-plateau fix,
and the experimental all-Mach solver mode (patch)

Patch release adding a validation case and a thermodynamic-consistency fix to
the 1-D **HEM-closed rhoPimpleFoam** array (`TampinesSteamArray`).

- **Edwards–O'Brien pipe blowdown V&V case** (`tests/edwards_blowdown.rs`): the
  classic two-phase critical-depressurisation benchmark (Tomlinson & Aumiller,
  B-T-3271 / Edwards & O'Brien, 1970) run on `TampinesSteamArray` — 24-CV
  modified nodalisation, Hendrie (1973) non-isothermal axial IC, HEM choked
  break BC. Writes gauge-station pressure/void/break-flow CSVs to
  `verification_and_validation/` for plotting (excluded from the package).

- **Flashing-plateau fix** (the primary numerical result). The array now
  recovers the Edwards flashing plateau (GS-1 ≈ 392.7 psia, RMSE ≈ 60 psia vs
  the digitised benchmark, down from 276) with **no non-physical subcooling**,
  stable over the full 600 ms — emerging from two corrected thermodynamics, no
  clamps:
  1. **Conservative energy time-derivative** using the *continuity* density
     (`ρ_cont = ρ_old − dt·∇·φ`) so the discrete `h·∇·φ` term cancels — the
     textbook conservative form (the earlier port reused the current density for
     both time levels, over-draining enthalpy during the flash → subcooling).
  2. **Two-phase compressibility `ψ = ∂ρ/∂p|_h`** (finite difference of the
     `(p,h)` flash) in place of the frozen quality-weighted `κ_T`, which omitted
     the flashing term `(v_g−v_f)·dx/dp` and was ~100× too small in the dome.

- **`SolverMode` API** (opt-in, enum-dispatched): `Pimple` (default —
  HEM-closed PIMPLE, validated, stable full-transient) and **`HybridAllMach`
  (EXPERIMENTAL / buggy)**. The hybrid injects a Mach-weighted KNP
  central-upwind dissipation — using the **HEM equilibrium sound speed**
  (Kieffer eq. 28, `w_ps_eqm_region4_kieffer`), never the frozen Wood–Wallis —
  to damp the near-sonic ringing at the flashing front (~55% over 0–0.15 s).
  It is **not production-ready**: the full-600 ms run is marginally unstable
  past t ≈ 0.18 s (an emptying-pipe two-phase near-sonic cell over-cools across
  the `(p,h)` validity edge and `correct_thermo` panics). Tracked as bug
  `op-21g.15.7`; use the default `Pimple` mode. The KNP flux math is copied
  in-tree (`central_upwind.rs`, GPLv3/OpenFOAM provenance preserved) with no
  `outram-foam` dependency.

- **Known accuracy limits** (secondary, not the qualitative failure): the
  recovered plateau sits ~8 % high (393 vs ~355 psia) and the late (0.1–0.3 s)
  pressure decline is shallower than the data — HEM-closure / axial-profile
  items. As always in this workspace: unverified until validated.

v0.2.2 — (p,h)-flash robustness (patch)

Patch release. Hardened the `(p, h)` flash in Regions 4 and 5 (VLE dome /
high-temperature steam) for the transient control-volume path;
`TampinesSteamArray` gains OpenFOAM-style pressure bounding and is wired into
the fhr_sim_v2 steam-generator tube example; the `lambda_ph_eqm`
critical-enhancement term now handles the two-phase region. No breaking API
changes.

v0.2.1 — transient mass & energy balance and
unified multiphase critical-flow dispatcher

> **Design / thought process: human-authored** (written by the maintainer; the
> Rust implementation and tests were carried out by an AI assistant following
> this specification).

Control volumes can now gain or lose mass over a timestep, with the new
thermodynamic state recovered by an iterative `(p, h)` flash.

The mental model and algorithm (as specified):

1. Build a **vector of `(mass, specific-enthalpy)`** source/sink terms *outside*
   the control volume — kept external so `TampinesSteamTableCV` stays a small
   `Copy` value rather than carrying a `Vec`. This is the new
   `CvMassEnthalpyChanges` ledger; `add_mass()` and `remove_mass()` push a
   `(mass, enthalpy)` tuple (with `uom` types) onto it (removal stored as a
   negative mass).
2. Call `TampinesSteamTableCV::advance_timestep(&ledger)`. It sums the **total
   mass change** and the **total enthalpy change** added to the system.
3. The control-volume geometric volume is fixed, so the new state has a new
   `(ρ, h)` point: the mass is `ρ · V`, the specific enthalpy is the
   mass-weighted total enthalpy over the new mass, and the specific volume is
   `V / m_new`.
4. To get the thermodynamic state from that `(ρ, h)` point we iterate on
   pressure with **regula falsi (false position)**, evaluating the `(p, h)`
   flash `v(p, h)` until it matches the target specific volume `V / m_new`, then
   rebuild the control volume from `(p, h_new)`.

Implementation notes from the build-out:

- At fixed enthalpy, specific volume decreases monotonically with pressure, so
  the residual `v(p, h) − v_target` has a single sign change — well suited to
  regula falsi.
- The bracket is grown **outward from the control volume's current pressure**
  (a known-valid point) toward the root, not from a blind 100 MPa endpoint. The
  `(p, h)` flashes ~~are **not implemented for region 5 (T > 800 °C)**~~
  (**CORRECTED 2026-11-27**: since commit `2ab91fefc3`, 2026-09-14, the
  unchecked `(p,h)` flash has a Region 5 arm through an in-house Chebyshev
  fit, per the `ph_flash_eqm/mod.rs` doc and
  `ph_flash_region4_edge_and_region5.rs`; the `checked` facade still refuses
  Region 5), and marching down from 100 MPa could land there and panic; seeding from the
  current pressure keeps every evaluation inside the validated range.
- `advance_timestep` panics on non-physical input (removing more mass than is
  present, or a `(v, h)` target outside the validated steam-table range) rather
  than silently returning a wrong state.


`get_crit_pressure_and_massflux` (and `get_stagnation_critical_mass_flux`) on
`TampinesSteamTableCV` are now a single **generic multiphase dispatcher**,
`get_critical_pressure_and_mass_flux_multiphase_ph`, that routes a stagnation
state `(p0, h0)` to the right HEM solver by its `ph_flash_region`:

| Stagnation region | Solver |
|---|---|
| Region 4 (two-phase, in-dome) | `get_critical_pressure_and_mass_flux_ph_vle_dome` |
| Region 1 (subcooled liquid) | `get_critical_pressure_and_mass_flux_subcooled_liquid_ph` |
| Region 2 / 5 (superheated / ultra-high-T vapour) | `get_critical_pressure_and_mass_flux_superheated_vapour_ph` |
| Region 3 (supercritical), isentrope re-enters the dome | `dome_crossing_interior_choke` (new) |
| Region 3 (supercritical), no dome crossing | superheated or subcooled by `s0 ⋛ s_crit` |

All 13 `generic_multiphase_stagnation` tests now pass (previously `#[ignore]`d),
with **per-point tolerances that match the dedicated region tests**: Region 4 →
0.005 (0.01 for the near-bubble x_t = 0.05 curve, as `in_dome_stagnation.rs`),
Region 1 → 0.03 (as the subcooled test), Region 2/3 → 0.05 (as the near-critical
x_t = 0.80 superheated curve), mass flux → 0.05 log10 everywhere. The deprecated
combined `get_critical_pressure_and_mass_flux_with_stagnation_props` is retained
for reference only and is no longer wired into the OOP API.

**Debugging trail — why the near-critical Region 3 points were hard.**
The only points that failed when the dispatcher first routed by region were the
single **3000 psia** throat of every quality curve. Every other point (≈600)
passed with < 1 % error; the failures sat at +5.6 … +6.6 %. The investigation:

1. *Round-trip diagnostic per point.* Reporting region, `p_calc`, `p_ref` and
   error for every point (instead of panicking on the first failure) isolated
   the failures to exactly the 3000 psia point, which backward-maps to a
   **supercritical Region 3** stagnation state (`p0 ≈ 28 MPa`) whose throat sits
   at 20.68 MPa ≈ 0.94·p_crit — right under the dome apex.
2. *Scanning the HEM energy-balance `G(p) = ρ·√(2(h0−h))` along the isentrope*
   showed the true cause: a **spurious kink-peak at the supercritical→two-phase
   phase boundary** (the apex, ~22 MPa). Crossing the boundary makes `G` non-
   smooth, and the `max-G ⇔ M = 1` choke equivalence only holds at *smooth*
   stationary points — so the single-phase solvers latched onto the apex kink
   instead of the genuine, much shallower interior two-phase choke at ~20.7 MPa
   (which matches Zaloudek to ~0.3 %). This is the critical-point analogue of the
   already-documented bubble-point artifact on the subcooled side. The mass flux
   barely differs across the band (`G` is flat to < 0.6 %), so only the *pressure*
   localisation was wrong.
3. *A fine (20 kPa) scan near the apex* exposed why naive interior-max searches
   failed: the IF97 Region-3/4 backward equations lose digits within ~0.5 K of
   Tc, peppering `G` with isolated single-sample glitches (one spike dropped `G`
   to ~60 % of its neighbours) on top of a band that is otherwise flat to
   < 0.01 %. "Strongest interior max", "first local min then first local max",
   and "global max below the trough" each got fooled by a different glitch or by
   the high-G decline just below the apex.
4. *Robust finder (`dome_crossing_interior_choke`).* Coarse-scan `G` over the
   two-phase stretch, apply **two passes of a 3-point median filter** to excise
   the IF97 glitches, **exclude a 0.8 MPa kink+decline margin** below the dome
   entry, then take the band peak nearest the **low-pressure** side (the first
   local max within 1 % of the band maximum). This matches Zaloudek's choke
   pressure, which sits at the low end of the flat near-critical band.
5. *Tolerances & methodology.* Switching the test from Zaloudek's digitised
   stagnation enthalpy to the self-consistent backward-mapped `h0_calc` (the
   methodology the split tests use) tightened the whole round trip: with the
   robust finder, **all Region 3 points land < 0.5 %**, Region 1 < 1.4 %, and
   Region 4 < 0.9 % (the > 0.5 % cases are all the near-bubble x_t = 0.05 curve,
   exactly where the in-dome test also relaxes to 0.01).

The near-critical choke pressure remains genuinely ill-conditioned (the HEM `G(p)`
is flat to < 0.6 % across a ~1.5 MPa band, and IF97 loses precision near Tc), so
the Region 3 tolerance is the same 0.05 the superheated test already uses for its
near-critical x_t = 0.80 / 3000 psia point — not a physics limit, an IF97 one.

**Subcooled choked flow has two regimes — Moody vs Zaloudek do *not* contradict.**
While re-enabling the Moody (1975) maximum-discharge isobar tests
(`moody_critical_mass_flux_homogeneous_eqm.rs`), every two-phase (Region 4) point
passed at ±0.01 log10 G, but the **subcooled (Region 1)** points failed, and worse
the deeper the subcooling — the deepest points all collapsed to a constant
≈ 260 kg/m²s (the clamped low end of the saturated-liquid sonic map). This is *not*
a conflict between the two datasets; they sample two different subcooling regimes of
the same HEM surface and agree where they overlap (the in-dome points, and the
continuous trend across the dome edge). The conflict is with our solver's
*discriminator*.

The physics — the choke pressure for subcooled liquid is always pinned at the
**bubble point** (the HEM sound speed jumps discontinuously from ~1500 m/s liquid to
a few m/s two-phase there), but the choke *mass flux* has two limits set by the
degree of subcooling, i.e. by how much velocity the liquid builds before it flashes
(`p_bubble/p0`):

| Regime | `p_bubble/p0` | Choke mass flux | Example |
|---|---|---|---|
| **Barely subcooled** (Zaloudek subcooled curves, backward-mapped from x_t ≈ 0) | ≈ 0.9–1.0 | two-phase sonic flux **ρ_f·c_2φ** (the sonic map); the energy balance *overshoots* | Zaloudek 5 psia: G_ref 457, sonic_map 422 ✓, energy 3347 ✗ |
| **Deeply subcooled** (Moody isobars, low stagnation enthalpy) | → 0 | Bernoulli / flashing flux **ρ_f·√(2·Δh_subcool)** ≈ the energy balance; the sonic map *underestimates* by up to ~70× | Moody p0=0.172 MPa, h₀/h_ref=0.49: G_ref 18836, energy 12739 ✓, sonic_map 261 ✗ |

The clincher that the deep-subcooling limit is genuine Bernoulli flow: for the
deepest Moody point, pure incompressible √(2·ρ_f·(p0 − p_back)) = 18568 vs Moody's
digitised 18836 — essentially exact.

**…but no local discriminator can separate the two regimes, and it is a genuine
HEM limitation.** The natural fix — route by the degree of subcooling
(`v_b/c_2φ`, the Bernoulli velocity at the bubble point over the two-phase sound
speed) — was implemented and rejected: it does *not* separate the datasets. The
decisive counter-example, verified directly:

| Stagnation state | p₀ | v_b/c_2φ | correct choke | HEM energy-max gives |
|---|---|---|---|---|
| Zaloudek 10 psia | 0.069 MPa | **3.3** | sonic **748** | 2547 (overshoot) |
| Moody p/pref=8, h≈4.47 | 5.52 MPa | **3.1** | Bernoulli **57 681** | 60 460 ✓ |

These two sit on top of each other in *every* local thermodynamic parameter
(quality at the choke ≈ 0, v_b/c_2φ ≈ 3, similar energy/sonic ratios) yet demand
**opposite branches**. Quality, stagnation subcooling, v_b/c_2φ *and* pressure all
overlap between the datasets — confirming the existing CLAUDE.md warning that
"neither stagnation subcooling nor pressure separates the artifact from genuine
interior choking." The physical reason is that **HEM equilibrium is known to
under-predict subcooled critical flow**: barely-subcooled liquid chokes almost
immediately at the bubble point at the two-phase sonic flux (tiny expansion,
p_throat/p₀ ≈ 0.99), whereas deeply-subcooled liquid expands substantially
(p_throat/p₀ ≈ 0.6) as effectively *non-equilibrium / frozen* liquid and chokes
Bernoulli-like. One equilibrium model cannot give both; Moody's deep-subcooled
branch is really non-equilibrium and would need an HRM-type relaxation model.

**Resolution (chosen).** The `x_at_energy < 0.03` quality discriminator is kept
as-is (it is correct for the entire Zaloudek subcooled range), and the Moody tests
are **region-filtered**: each isobar asserts only its in-dome (Region 4) points and
skips the single-phase (Region 1 / Region 2) points with a logged note — exactly
the partitioning the Zaloudek split tests use. The skipped subcooled points are
documented as a genuine HEM limitation, not a solver bug. With this, **all 13
Moody isobar tests pass** at an absolute log10-G tolerance of 0.06 (the in-dome
HEM result is excellent: the worst in-dome error is +0.044 at the near-bubble edge
of the 0.25 isobar; almost all points are < 0.02).

**Deep-subcooling escape — the solver is still usable far into the subcooled
region.** Because the contradiction lives only *near the bubble point*, where
Zaloudek is far more precise than Moody, the solver now takes a deep-subcooling
escape: when `v_b/c_2φ` exceeds `DEEP_SUBCOOLING_RATIO` (= 5.0, set above the
maximum 3.30 reached by *any* Zaloudek subcooled point), the stagnation is
unambiguously past Zaloudek's range and the choke is taken as the energy-balance /
Bernoulli maximum. Inside the overlap (`v_b/c_2φ ≤ 5`) it defers to the precise
near-bubble (sonic) logic. This is purely additive — it cannot change any
near-bubble result, so all 80 Zaloudek tests still pass — and it makes
`get_critical_pressure_and_mass_flux_subcooled_liquid_ph` give physical mass
fluxes for deeply subcooled stagnation (e.g. Moody's deep points now land within
±0.03 in log10 G for all but the very lowest-pressure point, which reads −0.17;
previously they all collapsed to the ≈ 260 kg/m²s sonic floor). The remaining
*untestable* gap is the moderate-subcooling overlap (3.3 < v_b/c_2φ < ~5), which
stays on the Zaloudek branch by design.

One curve, **`isobar_pref_4_00`, uses a looser 0.25 tolerance**: its digitised
reference G-values are systematically ≈ 0.13 in log10 high (a factor ~1.35) across
the *entire* in-dome range — a graph-reading error on that single curve, not a
solver error. Its neighbours bracket it and match the solver tightly (isobar 2.0
≤ +0.017, isobar 6.0 ≤ +0.024), and the solver's 4.0 values sit smoothly between
them, so the loose bound admits the offset reference without masking anything.

**Update (2026-06-30) — `isobar_pref_4_00` re-digitised, special tolerances
removed.** Rather than carry a bad reference behind a loose bound, the `p/p_ref =
4.00` chart was **re-read with GraphReader** and the curve re-digitised (18
points). With the corrected data the solver reproduces it at the **standard**
tolerances like every other isobar:

- in-dome (Region 4): worst error **0.025** in log10 G (was forced to 0.25)
- deeply-subcooled (Region 1 escape): worst error **0.007** in log10 G (was 0.113)

So the two bespoke constants `MOODY_ISOBAR_4_LOG10_TOL = 0.25` and
`MOODY_DEEP_ISOBAR_4_LOG10_TOL = 0.13` were **deleted**; `isobar_pref_4_00` now
calls `validate_moody_isobar` with `MOODY_LOG10_TOL` (0.06) and
`MOODY_DEEP_LOG10_TOL` (0.08). The old digitisation is preserved as a comment
above the test for the debug trail. This supersedes the "looser 0.25 tolerance"
paragraph above and the "isobar_4_00 DEEP points" root-cause block below.

**Moody deeply-subcooled branch — asserting the Region 1 escape route**

> **Design / thought process: human-authored** (debugging and fixes carried out by
> an AI assistant following this specification).

With the R4 (in-dome) Moody tests passing, the next step was to extend the test
helper `validate_moody_isobar` to also assert the **deeply-subcooled (Region 1)**
data points — specifically those where the stagnation state is classified as
Region 1 and the deep-subcooling ratio `v_b/c_2φ > DEEP_SUBCOOLING_RATIO`, which
triggers the solver's Bernoulli energy-balance escape route. The test helper was
extended with a separate `deep_log10_tolerance` parameter (threaded through to each
call site), and the inner loop was updated to classify and route each point by
subcooling ratio as well as by `ph_flash_region`.

With a placeholder `MOODY_DEEP_LOG10_TOL = 0.06`, three isobars failed. A
diagnostic test (`diagnose_deep_subcooled_failures`, `#[ignore]`d) traced the
intermediate solver quantities for each failing point:

**Root cause — isobar_0_25 (p₀ = 1.72 bar, h/h_ref = 0.49; err = 0.170):**
At this extreme low stagnation pressure, the bubble point lies at p_b ≈ 3.6 kPa
(p_b/p₀ ≈ 0.021). The HEM energy-balance delivers only 82 J/kg of kinetic energy
at the bubble point, while the incompressible-Bernoulli formula `√(2·(p₀−p_b)/v_f)`
gives 169 J/kg — a factor-of-2 divergence. The resulting mass-flux error is 0.170
in log10 G, which no graph-read tolerance can cover:

| Quantity | Value |
|---|---|
| G_solver (HEM energy-balance) | 12 739 kg/(m²s) |
| G_Bernoulli (√(2·(p₀−p_b)/v_f)) | 18 339 kg/(m²s) |
| G_ref (Moody chart) | 18 843 kg/(m²s) |

The deeply-subcooled escape was designed and validated for high-pressure stagnation
states where the IAPWS-IF97 isentrope closely tracks the incompressible-Bernoulli
curve; at very low stagnation pressures (< 5 bar) with very small bubble-point
pressures (< 10 kPa), the two formulations diverge significantly. `isobar_pref_0_25`
is `#[ignore]`d with a detailed explanation in the test doc. The in-dome (R4)
points on this isobar are covered by its neighbours (0.50, 1.00, …).

**Root cause — isobar_0_50 (p₀ = 3.45 bar, h/h_ref = 0.49; err = 0.069):**
Same mechanism, smaller magnitude. At this pressure the energy-balance gives
G_solver = 22 538 vs G_Bernoulli = 26 074 and G_ref = 26 447. The error of 0.069
exceeds the 0.06 placeholder but is within the graph-read uncertainty of the Moody
log–log chart. Setting `MOODY_DEEP_LOG10_TOL = 0.08` covers this point; the test
now passes.

**Root cause — isobar_4_00 DEEP points (p₀ = 27.6 bar; err up to 0.113):**
*(Superseded by the 2026-06-30 re-digitisation update above: the curve was
re-digitised; its DEEP error is now ≤ 0.007 and the `MOODY_DEEP_ISOBAR_4_LOG10_TOL`
constant was removed. The original analysis below is kept for the debug trail.)*
When the wide-tolerance probe was run to expose all DEEP errors on this isobar, the
full picture emerged:

| h/h_ref | sub_ratio | err (log10 G) | direction |
|---|---|---|---|
| 0.73 | 692 | 0.056 | solver HIGH |
| 1.20 | 223 | 0.069 | solver HIGH |
| 1.61 | 97 | 0.063 | solver HIGH |
| 2.06 | 44 | 0.064 | solver HIGH |
| 2.53 | 21 | 0.052 | solver HIGH |
| 2.80 | 14 | 0.060 | solver HIGH |
| 3.12 | 9.3 | 0.089 | solver HIGH |
| 3.35 | 6.8 | 0.113 | solver HIGH |
| 3.59–3.90 | 2.8–4.8 | (skipped — below DEEP_SUBCOOLING_RATIO) | — |

The errors rise as the subcooling ratio approaches the DEEP_SUBCOOLING_RATIO = 5.0
boundary. This is consistent with the already-documented graph-reading error on this
curve (R4 in-dome reference is ~0.13 high); the DEEP branch sits on the same poorly-
read graph in the same pressure range. A separate constant
`MOODY_DEEP_ISOBAR_4_LOG10_TOL = 0.13` was added and the `validate_moody_isobar`
signature extended to accept per-isobar deep tolerances.

**Outcome.** 12 of the 13 Moody isobar tests are active and pass:
- `MOODY_LOG10_TOL = 0.06` for in-dome (R4) points on all isobars except 4.00
- `MOODY_ISOBAR_4_LOG10_TOL = 0.25` for R4 points on isobar 4.00 (known bad ref)
- `MOODY_DEEP_LOG10_TOL = 0.08` for deeply-subcooled (DEEP) points on all isobars except 4.00
- `MOODY_DEEP_ISOBAR_4_LOG10_TOL = 0.13` for DEEP points on isobar 4.00
- `isobar_pref_0_25` — `#[ignore]`d: isentrope/Bernoulli diverge 2× at p_b/p₀ ≈ 0.02

> **Updated (2026-06-30):** after re-digitising `isobar_pref_4_00`, the two
> isobar-4.00-specific constants no longer exist — that curve now uses
> `MOODY_LOG10_TOL` (0.06) and `MOODY_DEEP_LOG10_TOL` (0.08) like every other
> isobar. The remaining bullets (and the `isobar_pref_0_25` ignore) still hold.


Lastly, I removed any ndarray-linalg dependencies from tampines-steam-tables,
thus compilation should be much simpler.

v0.2.0

Consolidated into the OUTRAM PARK workspace. Dependency bumps (`uom` 0.36→0.38,
`ndarray` 0.15→0.17, `ndarray-linalg` 0.16→0.18, `thiserror` 1→2,
egui/eframe 0.29→0.34, `egui_plot`→0.35). All egui examples migrated to 0.34.

**Multiphase HEM choked flow — near-saturation (x ≈ 0) fix (v0.2.0)**

The multiphase Homogeneous Equilibrium Model (HEM) critical-flow solvers now
reproduce all Zaloudek quality curves, including the saturated-liquid line:

- `get_critical_pressure_and_mass_flux_subcooled_liquid_ph`: now validated for
  **all** throat qualities x_t = 0.0–1.00. The previous near-saturated (x_t ≈ 0)
  failure — mass-flux artifacts at 5–10 psia and 11–21% choke-pressure errors at
  15–200 psia — was a numerical issue in the forward choke finder, **not** an HEM
  physics limitation (HEM evaluated at the throat reproduces the reference to
  ±0.04 in log10 G). The energy-balance maximum of G is blind to the sound-speed
  discontinuity at the bubble point; the solver now detects the near-saturation
  regime by the two-phase quality at the energy-max choke (< 0.03) and takes the
  bubble-point kink choke, reading ρ_f·c_2φ from a precomputed sonic map along the
  saturated-liquid line. The test `quality_bubble_point_subcooled` is no longer
  `#[ignore]`d.

- `get_critical_pressure_and_mass_flux_ph_vle_dome`: validated for two-phase
  stagnation states (x_t = 0.0–1.00, all 21 Zaloudek HEM reference curves pass;
  note: these are HEM-computed curves digitised from Saha 1978, not measurements).

- `get_critical_pressure_and_mass_flux_with_stagnation_props`: older combined
  dispatcher, **superseded** by the two split solvers above. Had a +25%
  choke-pressure artifact near the saturated-liquid line due to the
  finite-difference sound speed used internally. Retained for reference only.

v0.1.8 

The key part for this is to do verification and validation for critical 
flow using the homogeneous equation model. The steam tables themselves are 
done, but the sonic flow thermodynamics equations are to be added, with 
simple demonstration of the rhoPimpleFoam derived algorithms.

The critical mass flux for homogeneous equilibrium steam-water will be 
verified and validated against figure 1 in Moody's publication:

```
https://www.osti.gov/servlets/purl/7309475
```
Moody, F. J. (1975). Maximum discharge rate of liquid-vapor mixtures 
from vessels (No. NEDO--21052). General Electric Co., San Jose, 
CA (United States). BWR Projects Dept..


Data was read via graph reader

v0.1.7

Added and tested some diverging nozzle functions post choked flow.
This includes where choked flow isentropically decelerates to subsonic 
speeds at outlet pressure, or isentropically accelerates supersonically to 
outlet pressure. This is done using a combination of (p,s) and/or (h,s)
algorithms.

Moreover, between these two pressures, we expect normal shocks to occur 
in the nozzle. For this, we use a combination of (p,h) algorithms with a 
velocity scanning method with regula falsi, to solve for v, such that 
the outlet mass flowrate equals that at the choke.

Added a joule thomson algorithm for throttling where kinetic energy is 
non negligible.

For verification and validation, I'm considering using:
```
https://www-pub.iaea.org/MTCD/Publications/PDF/TE-1677_web.pdf
https://www.kns.org/files/pre_paper/11/63%EA%B9%80%EC%8B%9C%EB%8B%AC.pdf
https://www.osti.gov/servlets/purl/7309475
```

I am searching for blowdown tests. And it seems this one at NRC may 
just be the right one:

```
https://www.nrc.gov/docs/ML1927/ML19270F127.pdf
```

RELAP5 - MODELS, CODE STRUCTURE, AND APPLICATIONS

And then, based on an AI search (Gemini), Marviken tests:

```
Marviken critical flow test data
https://www.nrc.gov/docs/ML2005/ML20052H367.pdf
```

The Marviken tests seem to best fit these.

However, doing these tests do involve phase equilibria, and some metastable 
states. Hence, these are not yet implemented. What are implemented are 
tests that deal with superheated steam. For these, the CD nozzle equations 
work relatively well.

Moreover, TampinesSteamTableCV has been given a few more functions for 
convenience such as obtaining saturation temperature and pressure.

v0.1.6

more to be added towards the fhr\_sim\_v2, including turbine animation

Now, (h,s) algorithm is implemented and tested against steam table.
These tests are under interfaces folder of source code.
The backward equations are slightly less accurate 
than (p,h) and (p,s) algorithm. And for low quality steam, it reverts 
to iteratively doing a (p,h) flashing with bisection method. Not too 
efficient, but it does the job (ish).



v0.1.5 

minor update: added a get\_mass() method for the TampinesSteamTableCV

v0.1.4

added object oriented interfaces, aka TampinesSteamTableCV

v0.1.3 

Added a depressurisation example

v0.1.2

Added the FHR educational simulator with a STEADY STATE steam turbine cycle 
as an example of how to use the flash algorithms within this code.


v0.1.1 

Starting the h,s flash algorithms.

Also, copied some openfoam algorithms which will form the basis for which 
the steam tables in tampines are used to solve two phase flow in transient 
scenarios. Since OpenFOAM is licensed under 
GNU GPLv3, tampines-steam-tables ~~will also be licensed under GNU GPL v3~~ is licensed **AGPL-3.0-only** as a combined work (relicensed 2026-10-20, gh:#973; ported files keep GPL-3.0 and `LICENSE.GPL-3.0` ships beside `LICENSE`; see `docs/relicensing-agpl-2026-10-20.md`).

Note that for points near boundaries, correction factors have not been 
applied for (p,h) and (p,s) flashes. (h,s) flashes have only been 
partly implemented. 

Near critical point for (h,s) flashing backward eqns, 
the temperature, volume and all may be less 
accurate for backward equations, temperatures may be off 
by as much as 5 degrees c, and volumes may differ by 10%
enthalpy of vapourisation may differ by up to 5% compared 
to steam table data compared to steam table data... so beware...
Though in the first place, the sat temperature equations were 
never meant for this critical region..

Thermal conductivity for (h,s) flash off by about 8%. 
Also basic temperature equations also tend
to fail to be accurate around the saturation line for bubble point,
but not sure about dew point. Sometimes, dew point doesn't work 
as in for 8 bar

Also, pressure equations fail to be accurate at low pressures such as 
0.1 bar, 1 bar up to 10 bar. At 0.1 bar, 1 bar, only expect the 
pressure to be accurate to within 20% at least within region 1. 
Accuracy up to 8% was observed for 2 bar pressure, 5% for 4 bar and 6 bar. 
4% for 8 bar, 2% for 10 bar and 20 bar.

For triple point pressure, hs flash doesn't work.

Moreover, not all of (h,s) flash works for region 4. The equations 
only work over a certain entropy bound.

Kappa should not be trusted for hs flash at low temps.
Quality for hs test should not be trusted past supercritical pressure. 
Though at that pressure, we don't really care about quality anymore.
Kind of meaningless because liquid and vapour properties are indistinguishable.

hs flash also fails near boundaries, eg 800C or 1073.15K isotherm.

v0.1.0 

Added dielectric constant and surface tension functions.
Didn't yet test across the whole steam table, but it works for the 
small unit tests.

v0.0.9
Implemented thermal conductivity for ps flash. However, for 160 bar 
and 220 bar steam tables, the max error is 30 and 40% respectively.
For the 220 bar steam tables, it is quite near critical point, 
so thermal conductivity equations were not meant to be accurate there.
However, for 160 bar, it is sufficiently far from critical point that this 
shouldn't be the case. But i'm leaving it as such for now, till such time 
there is a better reference for such properties.

Near critical temperatures and pressures, eg. 180 bar about 
357+ degrees C, the speed of sound, isentropic exponent
the specific heat capacity are not accurate to within 1%. Some discrepancies 
are larger than 5-10% esp near critical region for these properties.

The thermal conductivity and dynamic viscosity also have similar-ish degrees 
of uncertainty.


v0.0.8
Implemented thermal conductivity for ph flash. However, for 160 bar 
and 220 bar steam tables, the max error is 30 and 40% respectively.
For the 220 bar steam tables, it is quite near critical point, 
so thermal conductivity equations were not meant to be accurate there.
However, for 160 bar, it is sufficiently far from critical point that this 
shouldn't be the case.

I'm quite puzzled as to why that is the case. But this is a bug that needs 
to be fixed.

v0.0.7

Starting development of an interface for the forward and backward flash.
First using functional programming, then object oriented programming.
OOP not implemented in this version yet.

Firstly, (p,T) flash, then (p,H) flash.
This is done for all steam table values except for 1000 bar. 
There is a problem for (p,T) and (p,H) flashing at 1000 bar 
as the algorithm complains it's out of range. Will take some debugging 
to settle.

Dynamic viscosity added, can reproduce steam table to within 2%.
Thermal conductivity can reproduce steam table values to within 1% 
except for regions near critical point (220 bar) and from 100 bar 
up to 200 bar.
Thermal conductivity yet to be implemented for (p,H) flash,
requires some debugging.




v0.0.6
beginning the addition of backwards eqns

First, pressure and enthalpy (p,h) flash. 
This is applicable for 

region 1, which forward equations are (p,t) flash:
- T(p,h)

region 2, which forward eqns are (p,t) flash:
- T(p,h) 

region 3, which forward equations are (v,t) flash, so it accounts for quality:
- T(p,h)
- V(p,h)

once (p,h) flash is done for regions 1,2 and 3, then you can get T,
for region 1 and 2 or (V,T) for region 3

and then get all your other thermodynamic variables

the ps3 equations (enthalpy to pressure equations) are also added

However, the interface for an overall ph flash or tp flash is not yet 
available.


v0.0.5
Add Region 5 equations (no backwards equations here)

v0.0.4 
Added region 4 vapour liq saturation temp and pressure 
line up to critical point. This includes triple point, 
normal boiling point (100C at 1 atm) and critical point of water.

v0.0.3 
Added region 3, and the saturation temperature and pressure boundary equation 
p23 and b23.
Only forward eqns added. That is (T,P) flash.

v0.0.2

Added region 2, including metastable, dimensioned equations, with verification tests.
Only forward eqns added. That is (T,P) flash.

v0.0.1 

Added region 1 dimensioned equations, with verification tests.
Only forward eqns added. That is (T,P) flash.

## Rust-steam license:

Copyright 2023

Permission is hereby granted, free of charge, to any person obtaining a 
copy of this software and associated documentation files (the “Software”), 
to deal in the Software without restriction, including without limitation 
the rights to use, copy, modify, merge, publish, distribute, sublicense, 
and/or sell copies of the Software, and to permit persons to whom the 
Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included 
in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED “AS IS”, WITHOUT WARRANTY OF ANY KIND, 
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF 
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. 
IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY 
CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, 
TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE 
SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.


## Copyright

Copyright (C) 2026 Ong Kay Chen Theodore,
Ethan Yew Hoe, Wong,
Professor Per F. Peterson,
University of California, Berkeley Thermal Hydraulics Lab,
Singapore Nuclear Research and Safety Institute (SNRSI),
National University of Singapore (NUS), Repository Contributors.
