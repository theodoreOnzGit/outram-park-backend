# PETIR

**P**olynomials, **E**quations, **T**ransforms, **I**ntegration and **R**oots —
the OUTRAM PARK workspace's core numerics library, and its first `no_std` crate.

<!-- vv-unverified-banner -->
> ⚠️ **Unverified until validated.** All code in this workspace is **unverified
> and untrusted** unless a specific verification & validation (V&V) case
> demonstrates otherwise. V&V cases are human-reviewed and are intended for
> journal / arXiv publication — that is the trust workflow. See the workspace
> `VERIFICATION_AND_VALIDATION.md` and `RESPONSIBLE_USE.md`. Not for nuclear
> facility operation, reactor control, safety-critical, or licensing decisions.

Named for Petir on the Bukit Panjang LRT, following the workspace's
Singapore-place-name convention. *Petir* is Malay for lightning, which suits a
library of iterative routines better than it has any right to.

What this crate makes studyable and challengeable is the numerics that every
other crate leans on, each routine opened beside the upstream file it was
ported from: GSL 2.8's Chebyshev series, quadrature, root finders and linear
algebra, OpenMC's depletion integrators and CRAM, CORE-MATH's correctly
rounded `hypot`, faer's sparse solvers. A reader can check a routine against
its source line by line, and check its output against the compiled upstream:
the references and the C drivers that produced them are committed, so every
"bit-identical" claim below can be re-run rather than trusted.

**Status, stated plainly:** declared mature by the maintainer on 2026-09-15,
on the bar of agreement with GSL 2.8 compiled and run (see `AGENTS.md`,
"Maturity"). That is verification only: nothing here is compared with a
published physical benchmark, and both bookkeeping axes are unsigned.

## Knowledge in this crate

See the workspace [vision](../../VISION.md).

| Knowledge artifact | In this crate |
|---|---|
| Scientific literature | Ported upstreams, each named with its commit and licence in `NOTICE` and `upstream_source/README.md`: GSL 2.8 (GPL-3.0-or-later, commit `cf180cd7`), QUADPACK through GSL, OpenMC `openmc/deplete/` and `random_lcg.cpp` (MIT), ONIX's CRAM16 (MIT), ARM optimized-routines, CORE-MATH (MIT), Reference-LAPACK 3.12.1, faer 0.24.4 with SuiteSparse AMD/COLAMD, PyClaw (BSD-3), EGSnrc's interpolator, RANMAR/RANLUX and alias table (AGPL-3.0), GNU Octave's control package and `expm.m`, `roots` 0.0.8 and `peroxide` 0.41.2. Nothing in `crates/kovan-literature/CATALOGUE.md` names this crate. |
| Mathematical equations | Module docs of each routine (Clenshaw recurrence, Gauss-Kronrod rules, Brent's method, CRAM rational approximations, BDF2, SSP Runge-Kutta, Householder QR), and this README's Chebyshev section on conditioning. No separate derivation document. |
| Source code | The modules in "What is here today" below, plus `interp_piecewise`, `interp_cspline_poly`, `interp2d`, `egsnrc`, `mathf`, `uom_math` and `wgsl` (`src/lib.rs`). |
| Interactive simulations | None yet. |
| Visualisations | None yet. |
| Verification and validation evidence | `docs/verification-summary.md` (2026-09-15, against GSL 2.8 compiled and run, references under `reference-data/gsl/`) and the maturity table in `AGENTS.md`, e.g. `linalg::lu_decomp` 1637/1637 bit-identical, `roots`, `min`, `interp` and RKF45 `ode` 100 % on every iterate. `verification_and_validation/` holds the later records (maximum error against `std` on nine platforms in `std_max_error.md`, depletion, the EGSnrc primitives, integration and interpolation families gh:#1340/#1341, special functions, `sin` correct rounding, the OpenMC LCG). Per-module results are in the table below, e.g. `hypot` 0 misroundings on 8 044 838 inputs against MPFR, `ssprk` bit-identical to PyClaw on 96/96 values. About 80 test files under `tests/`. |
| Human reviews and corrections | 50 functions carry a kovan human-review stamp. No entry in `docs/human-corrections-to-ai-work.md` names this crate. Struck-through corrections in this README record the subsets later ported (QAGS, QAGI, Akima, Steffen, implicit ODE), the `faer` agreement moving from 4.9e-14 to bit-identical, and the `std` feature; "Three upstream node values were wrong" records an error found in `peroxide`. |

**Status in one sentence:** most modules are verified code to code against
their compiled upstreams; none is validated against a physical benchmark.

## What it is

A `no_std` port of parts of the [GNU Scientific Library](https://www.gnu.org/software/gsl/),
together with numerical kernels lifted from elsewhere in this workspace,
transfer-function blocks derived from the GNU Octave control package, and —
since 2026-10-02 — the workspace's **random-number generator**, OpenMC's 64-bit
LCG (`rng::lcg`, with its WGSL twin `wgsl::LCG`), moved here from
`outram-mc-libs` so that `raffles` and other non-transport crates can use it.

It exists because there was no core maths crate. `outram-foam-basic-lib` had
become one by accretion — roughly 27k lines of general numerics under an
OpenFOAM-branded name — and two consumers that need those numerics
(`njoy-outram-park-fork` and `raffles`) are deliberately dependency-lean and
cannot take a finite-volume CFD library to get them.

## The governing rule: ported, never invented

> Every numerical routine here is **ported from an upstream library that has its
> own test suite**, never written from a textbook formula.

This is the crate's constraint, not a style preference. A kernel written from a
formula has no lineage and no reference suite, so a reviewer has nothing to diff
it against. A port can be opened next to its upstream file and read line for
line, and it inherits that upstream's V&V.

Because a rule is only worth having if it is checkable, **every module declares
which of three lineages it belongs to**:

| Lineage | Meaning |
|---|---|
| **Ported** | Read from a vendored upstream at a recorded commit; the upstream file and line are named in the doc comment |
| **Lifted verbatim** | Copied byte-for-byte from an in-workspace crate, with only mechanical `std` → `core`/`alloc` edits, each listed in the file's PROVENANCE block |
| **Delegated** | Forwarded to a dependency that already implements it to a known standard |

`tests/verbatim_provenance.rs` enforces the middle row mechanically: it
re-applies the documented substitutions to each source and compares, so a lift
that drifts from its origin fails the build rather than rotting quietly.

## What is here today

| Module | Lineage | Covers |
|---|---|---|
| `cheb`, `cheb_slice` | ported | **The whole of GSL's `cheb/`** — interpolation at the Gauss nodes, least-squares fitting at arbitrary points, Clenshaw evaluation with an error estimate, precision-mode evaluation, series derivative and integral, and borrowed-slice evaluators for both coefficient conventions |
| `depletion` | ported (OpenMC, not GSL) | **Depletion numerics** (`openmc/deplete/`, MIT): all eight time integrators (Predictor, CE/CM, CF4, CE/LI, EPC-RK4, LE/QI, SI-CE/LI, SI-LE/QI) generic over a `TransportOperator` trait, upstream's `integrate()` drivers, IPF CRAM16/48 with substeps, and the dense burnup matrix. CRAM and the matrix **moved here from `outram-mc-libs` 2026-10-17**, bit-identical (gh:#950). Integrator logic bit-identical to OpenMC's own running code on all 40 records of a fixed-rate reference (`tests/depletion_vs_openmc.rs`); observed orders 0.99 / 2.00 / 3.98 / 2.01 / 2.00 / 3.01 / 2.00 / 2.99 against predicted 1 / 2 / 4 / 2 / 2 / 3 / 2 / 3 (`tests/depletion_integrator_orders.rs`). Every deviation is flagged in the module docs. Also **ONIX's partial-fraction CRAM16** (`cram16_pfd`, `onix/salameche/cram.py`, MIT), moved in from `outram-park-fork-onix` 2026-10-20 (gh:#999), bit-identical to the pre-move code on all seven pinned cases and within 6.9e-15 of the IPF form |
| `deriv` | ported | Numerical differentiation: central, forward and backward rules with automatic step refinement and an error estimate |
| `integration` | ported | Adaptive Gauss-Kronrod quadrature (QUADPACK): six rules, the `qag` adaptive driver and the extrapolating `qags` and the infinite-range `qagi`/`qagiu`/`qagil` (GSL); plus non-adaptive **Gauss-Legendre** to order 30 and **Newton-Cotes** (`peroxide`). **Added since (gh:#1340, each compared with compiled GSL 2.8):** `qng`, `qagp`, `qawc`, `qaws`, `qawo`/`qawf`, `cquad`, Romberg, `glfixed` and the nine IQPACK fixed-order types |
| `interp` | ported | Interpolation of tabulated data: linear and natural cubic spline, with derivatives and definite integrals (`eval_integ`, added 2026-10-20) |
| `interp_egs` | ported (EGSnrc `egs_interpolator`, AGPL-3.0-or-later) | EGSnrc's fast uniform-bin linear interpolator with precomputed coefficients, clamped out of range; bit-identical to compiled upstream (gh:#1289) |
| `linalg` | lifted + ported | Dense `n×n` Crout LU with scaled partial pivoting, determinant, log-determinant, explicit inverse, level-1 BLAS, symmetric tridiagonal solve, rectangular Householder **QR with least-squares solve**, and GSL's own LU with unscaled partial pivoting and its solve (`lu_decomp`, bit-identical to compiled GSL 2.8, gh:#992); since gh:#993 also **Cholesky**, **SVD**, **symmetric eigenvalues/vectors** and **nonsymmetric eigenvalues** (GSL), an **Octave-style `Matrix` vocabulary**, and **`expm`** (GNU Octave) |
| `min` | ported | One-dimensional minimisation over a bracketing triple: golden section and Brent |
| `ode` | ported | Initial-value ODE integration: RK4, embedded RKF45, and an adaptive driver; **`ode::implicit`** (added 2026-11-01, gh:#1065): backward Euler and variable-step BDF2 with a backward-Euler start, Newton inner solve ported from GSL's `modnewton1` / `rk1imp`, BDF2 coefficients from OpenFOAM's `backwardDdtScheme`; observed orders 0.9999 / 2.0036 on an analytic linear system, Robertson to t = 40 within 2.1e-6 (BDF2, 2496 steps) of a Radau reference (`tests/ode_implicit_order_and_robertson.rs`) |
| `multiroots` | ported | GSL's `gsl_multiroot_fdjacobian` (forward-difference Jacobian); the multiroot solvers are not ported. **Added 2026-11-01** |
| `newton_krylov` | ported (workspace `gmres_op` + pflotran Newton driver, PETSc `MatMult_MFFD` / `SNESConvergedDefault`; not GSL) | Jacobian-free Newton–Krylov: Walker–Pernice finite-difference `J v`, restarted right-preconditioned GMRES, optional dense-LU preconditioning from a caller's approximate Jacobian, absolute / relative / step-length tests. Bratu and a nonlinear heat equation agree with assembled-Jacobian Newton to ≤ 1.3e-12; preconditioning cuts GMRES iterations 10–66x (`tests/jfnk_bratu_and_nonlinear_heat.rs`). **Added 2026-11-01** (gh:#1066) |
| `poly` | lifted + ported | Horner evaluation and derivatives, Newton divided differences, exact linear / quadratic / cubic root finders (OpenFOAM); closed-form **quartic** and biquadratic, and **all roots of any degree** by companion-matrix eigenvalues (the `roots` crate); polynomial **algebra** — multiply, long-divide, translate — with Lagrange interpolation and the **Legendre / Chebyshev / Hermite / Bessel** families (`peroxide`). See Prior art |
| `roots` | ported | Bracketing (bisection, false position, Brent) and derivative-based (Newton, secant, Steffenson) root finders, with GSL's three convergence tests |
| `specfunc`, `expint`, `gamma_inc` | ported + lifted + delegated | Error-function family including the scaled `erfcx`, gamma family with GSL's Padé branches at the zeros, incomplete gamma and its inverse, exponential integral `E_1` |
| `transfer_fn` | ported | Continuous and discrete SISO transfer functions, `c2d` / `d2c`, and the O(1) fixed-state recurrence blocks |
| `fast_exp`, `fast_log`, `fast_pow` | ported | ARM optimized-routines `exp`, `log` and `pow` — bit-identical to upstream |
| `real` | — | The `no_std` float-math shim |
| `wasm_par` | moved in (workspace code, not numerics) | Serial stand-in for the `rayon` slice API, for wasm32 and `no_std` builds of five crates. **Moved here 2026-12-18** (gh:#2083) from byte-identical copies |
| `geometry` | moved in (Ericson 2005 §5.1.5, not a library port) | `closest_point_on_triangle`, the one copy of four crates' identical implementation. **Moved here 2026-12-18** (gh:#2083) |
| `exec` (`std`) | moved in (workspace code, not numerics) | `block_on`, the GPU-future poller eight crates carried. **Moved here 2026-12-18** (gh:#2083) |
| `hypot` | ported (CORE-MATH, not GSL) | **Correctly rounded** `hypot` / `hypotf` (`cr_hypot`, `cr_hypotf`, MIT), the target of every PETIR `hypot` route. 0 misroundings against MPFR on 8 044 838 inputs (`tests/hypot_correct_rounding.rs`). **Added 2026-10-20** at maintainer direction (gh:#997) |
| `rng` | ported (OpenMC, not GSL) | OpenMC's 64-bit LCG with its PCG-RXS-M-XS output permutation, O(log n) `future_seed` jump-ahead and `init_seed` stream derivation (`random_lcg.cpp`, MIT). **Moved here from `outram-mc-libs` 2026-10-02**, bit-identical (pinned by a test); `outram_mc_libs::rng::lcg` re-exports it. Its WGSL state advance is `wgsl::LCG` (`lcg.wgsl`), the one copy that `outram-mc-libs`' batched GPU kernels compose |
| `rng` (`ChaCha8Rng`, `Uniform`, `Normal`) | ported (`rand` 0.10.3, `rand_distr` 0.6.0, `chacha20` 0.10.2; MIT) | The `rand` pieces ~~`boon-lay`'s~~ **CORRECTED 2026-11-27** — `kembangan`'s (the copy moved there 2026-11-22, gh:#1699; `kembangan/Cargo.toml` names `petir::rng`) RustBCA copy uses: ChaCha8 with `rand_core`'s PCG32 `seed_from_u64`, `random::<f64>()`, `Uniform<f64>`, the ziggurat `Normal<f64>`. **Added 2026-10-20 (gh:#995)**; draw-for-draw identical to the upstream crates over 48 million draws (`tests/rng_vs_rand.rs`, reference in `reference-data/rand/`) |
| `ssprk` | ported (PyClaw, not GSL) | Strong-stability-preserving Runge–Kutta steps for method-of-lines use: Shu–Osher **SSP22** and **SSP33**, Ketcheson's **SSP104** (`sharpclaw/solver.py`, BSD-3). Bit-identical to PyClaw's own `step()` on 96/96 values (`tests/ssprk_vs_pyclaw.rs`); observed orders 2.01 / 3.01 / 4.01; TVD to the SSP coefficient with a negative control just above it (`tests/ssprk_order_and_tvd.rs`). **Added 2026-10-16** at maintainer direction |
| `sparse` | ported (faer, not GSL) | Sparse direct solvers: LU with partial pivoting and a **COLAMD** column ordering, Cholesky `LLᵀ` with an **AMD** ordering, elimination trees, sparse triangular solves (faer 0.24.4, MIT; AMD/COLAMD via SuiteSparse, BSD-3). Simplicial and (since the same day) **supernodal** paths, chosen by faer's own rule or forced with `SymbolicKind`; faer's dense SIMD kernels replayed in scalar code. ~~where faer itself picks its supernodal path the solutions agree to ≤ 4.9e-14 relative~~ **Every solution bit-identical to faer on both paths and on faer's own choice**, orderings identical (`tests/sparse_vs_faer.rs`). The supernodal path is *slower* here than the simplicial one (no SIMD; see the module docs). **Added 2026-10-20** at maintainer direction (gh #994) |
| `faer_dense` | ported (faer, not GSL) | faer 0.24.4's dense SVD (`Mat::svd()`) for square `n <= 16`: Householder bidiagonalisation, bidiagonal QR, reflector back-transformation, with faer's SIMD kernels modelled lane by lane in scalar code (pulp V3, AVX2+FMA; no `core::arch`). **Bit-identical** to faer on 6 134 `outram-blender` covariances, 26 000 random matrices of orders 1..=16 and 17 structured cases (`tests/faer_dense_svd_vs_faer.rs`). Distinct from `linalg::svd` (GSL), not a replacement for it. **Added 2026-10-20** at maintainer direction (gh #996) |
| `scalar` | lifted + additions | OpenFOAM guard constants, extended here with GSL's epsilon constants (`bn:op-l87q`) |

**CORRECTED 2026-11-27** — the table above is not the whole module list.
`src/lib.rs` also declares `interp_piecewise` (Akima, Steffen; GSL 2.8,
gh:#1341), `interp_cspline_poly` (periodic cubic spline and polynomial
interpolation, gh:#1341), `interp2d` (bilinear and bicubic, gh:#1341),
`egsnrc` (the EGSnrc label for the RANMAR/RANLUX, alias-table and
interpolator ports), `mathf` (the `RealMath` transcendentals), `uom_math` and
`wgsl` (checked against the `pub mod` lines of `src/lib.rs`). Since
2026-12-18 it also declares `njoy`: NJOY2016's `mathm.f90` SLATEC `derfc`
and `legndr` (`legndr_kinematics`; modified BSD-3, LANL), plus GROUPR matrix's
textbook Legendre form (`legndr_groupr_matrix`), moved from
`njoy-outram-park-fork`.

**Deliberate subsets rather than gaps**, each named where it matters and
tracked as a bead: ~~QAGS and~~ ~~the infinite-range~~ (**QAGI, QAGIU, QAGIL ported 2026-11-13**, gh:#1340) and weighted quadrature
variants (QAGS **ported 2026-09-28**); ~~implicit and stiff ODE methods~~ GSL's adaptive stiff ODE steppers (**CORRECTED 2026-11-01**: fixed-grid backward Euler and BDF2 are in `ode::implicit`, gh:#1065); ~~Akima, Steffen~~ (**ported 2026-11-13**, `interp_piecewise`, gh:#1341) and ~~periodic cubic splines~~ (**CORRECTED 2026-11-27**: ported in `interp_cspline_poly`, gh:#1341, per its doc comment in `src/lib.rs`);
general-degree complex polynomial roots; and rank-deficient least squares (the
QR is unpivoted, so a dependent design matrix is *reported*, not solved —
`op-4m4b`). An empty module that looks like an API is worse than an absent one.

One gap is blocked on a **source**, not on effort: **adaptive Chebyshev degree
by tail-chopping** (`op-0sl9`). GSL has no adaptive-degree routine, so there is
nothing vendored to port, and deriving a chopping rule from a description is
what this crate's porting rule exists to prevent. SLATEC's `INITS`/`INITDS` is
the named candidate and lives on netlib, which this environment's gateway
refuses outright (`403` to `CONNECT www.netlib.org:443`). "Not done" is the
honest state.

## Two ways to build a Chebyshev series, and which to use

| | `ChebSeries::new` | `ChebSeries::fit` |
|---|---|---|
| Input | a function you can **call** | data you **already have** |
| Abscissae | the Chebyshev nodes, chosen for you | wherever your samples are |
| Method | cosine transform (`cheb/init.c`) | Householder QR (`linalg/qr.c`) |
| Samples needed | exactly `order + 1` | at least `order + 1`, usually many more |
| Gives you | the interpolant | coefficients, residual, RMS, rank indicator |

`new` is exact and fast and should be the default when you can evaluate the
function at will. `fit` is for measured or expensively-simulated data, and for
samples someone else's sampler chose.

**Fitting is done in the Chebyshev basis rather than the monomial one on
purpose.** A monomial design matrix is a Vandermonde matrix whose condition
number grows exponentially with degree, so a `polyfit` past degree ~10 is
dominated by rounding. The Chebyshev basis is near-orthogonal on the interval,
which is what keeps the same fit solvable much further up. For the same
reason the solve goes through QR rather than the normal equations `AᵀA c =
Aᵀy`: forming `AᵀA` squares the condition number, turning an ordinary `1e8`
problem into an unsolvable `1e16` one.

Given `order + 1` samples taken exactly at the Chebyshev nodes the two paths
must agree, and they do — to 2.13e-14 pointwise at order 12 on `exp(x)sin(3x)`
over `[-2, 3]`. They share no code below the basis recurrence, so that
agreement cross-checks both.

### GSL's `cheb/` is covered completely

All fourteen public entry points of `gsl_chebyshev.h` are accounted for, and
`the_gsl_chebyshev_header_has_no_entry_point_petir_lacks` reads the vendored
header on every run so the claim cannot rot. `gsl_cheb_alloc` and
`gsl_cheb_free` are the only two without an equivalent: a `ChebSeries` owns its
coefficients and the compiler drops it, so there is nothing for them to do.

`gsl_cheb_eval_mode` / `_mode_e` are ported as `eval_mode` / `eval_mode_err`,
with `gsl_mode_t` becoming the `Precision` enum. A caveat worth stating,
because the API implies more than it delivers: **`gsl_cheb_alloc` sets
`order_sp = order` and nothing in GSL ever changes it**, so the reduced
precision modes are identical to full evaluation unless you call
`set_order_sp` yourself. That is upstream's behaviour reproduced faithfully,
not a gap in the port — GSL's own header says the reduced order is
"specific to the approximated function" and leaves it to the caller.

## Errors are returned, and no routine panics on an index

Two gates in `tests/no_panic_gate.rs` hold this up, and they cover different
things:

1. **No explicit panicking construct** in library code — no `panic!`,
   `unwrap()`, `expect(..)`, `unreachable!`, `todo!` or `assert*!`.
2. **No subscript that can fail at run time**, anywhere in the crate — the
   verbatim lifts included. The only form allowed is a literal index into a
   `const` array whose length is also a literal, which rustc's deny-by-default
   `unconditional_panic` lint checks at compile time; the test parses those
   declarations itself and compares the index against the length, rather than
   trusting that a literal looks safe. Everything else goes through `get` /
   `first` / `last` / `split_first` / `split_last`, a slice pattern, or a
   `zip` — which is what the crate-internal `zip2` … `zip8` functions (`crate::zip`) exist for, so a
   five-way parallel-array loop does not have to bind `((((a, b), c), d), e)`.

Why it is worth the trouble: on `thumbv7em-none-eabihf` a panic is not a stack
trace and a non-zero exit, it is the end of the program in a device that may be
controlling something.

The lifts needed no exemption in the end, but only because the subscripts they
carried were fixed **upstream** — in `outram-foam-basic-lib` and
`chem-eng-real-time-process-control-simulator` — and then re-lifted. That is
the route any future one has to take: editing a lift here would break the
byte-identical property it exists for.

Neither gate covers allocation failure (`Vec` aborts; `alloc` has no stable
fallible API) or `usize` overflow under `debug_assertions`. Saying so is the
point: a crate claiming "no panics" while those held would be overclaiming.

## `no_std` is the contract

The crate is `#![no_std]` unconditionally. ~~There is no `std` feature to turn
on,~~ because a numerical kernel that only sometimes builds for a
microcontroller is one refactor away from not building for one at all.
**CHANGED 2026-10-20 (gh #994):** there is now an opt-in `std` feature, but it
changes nothing in PETIR itself — see the `faer` backend below.

### Optional features

| feature | default | what it does |
|---|---|---|
| `transfer-fn` (implies `uom`) | on | `transfer_fn`, with `uom` sample times |
| `wgpu` | off | the GPU runner `wgsl::gpu` (needs `std`) |
| `faer` | off | `sparse::SparseBackend::Faer`: the real `faer` 0.24.4 as a second sparse LU/Cholesky backend |
| `std` | off | ~~only `faer/std`~~ `faer/std`, so faer can detect the CPU at run time, and `exec::block_on` (CHANGED 2026-12-18, gh:#2083) |

**Caveats of the `faer` backend** (maintainer direction, gh #994, 2026-10-20):

1. It is **`no_std` + `alloc`**: it builds for `thumbv7em-none-eabihf`, wasm
   and Android.
2. **Without `std`, faer cannot detect the CPU at run time**, so it runs its
   baseline kernels unless the build enables target features
   (`RUSTFLAGS="-C target-cpu=native"`, or `-C target-feature=+avx2,+fma`).
   Turn on `std` too where `std` is available. Measured (bedok subset, one thread, i9-13900K, 2026-10-20 — `matlab_parity_iaea3ds` / `neacrpd1t` `the_transient_marches_without_diverging`: faer + `std` 7.2 s / 116 s; faer without `std` 16.7 s / 265 s; faer without `std` built with `-C target-cpu=native` 12.9 s / 205 s; `Ported` 137 s / 2103 s).
3. **Its results depend on the CPU and instruction set**, so they are not
   bit-identical across machines. **`SparseBackend::Ported` (the default) is
   the deterministic choice.** On an AVX2+FMA x86-64 the two agree bit for bit
   (`tests/sparse_vs_faer.rs`).

~~Verified on every commit:~~ **CORRECTED 2026-11-27** — not every one of
these runs in CI. On pushes to `develop`, `fast-tests.yml` runs
`scripts/check-nostd.sh` (which lists `petir`) and the Android checks; no
workflow builds `petir` for `thumbv7em-none-eabihf` or `wasm32-unknown-unknown`
(checked by grepping `.github/workflows/`). The commands, to run by hand:

```bash
cargo build --release -p petir --target thumbv7em-none-eabihf  # bare-metal Cortex-M4F
cargo build --release -p petir --target wasm32-unknown-unknown
cargo check --release -p petir --all-targets --target aarch64-linux-android
cargo build --release -p petir --no-default-features           # numerics only, no uom
```

Consequences that are load-bearing rather than incidental:

- **`alloc` is required**, not bare `no_std` — a runtime-sized coefficient array
  is meaningless without a heap.
- **`libm` supplies the transcendentals.** `core` has `abs`, `min`, `max` and
  `signum` but not `sqrt`, `exp`, `ln` or `powf`. `real::Real` restores them as
  methods, so ported bodies need no rewriting. One fixed implementation also
  means results are bit-identical across platforms.
- **Errors are returned, never fatal.** GSL's `gsl_error` calls a handler that
  aborts the process by default; `PetirError` exists instead, and each variant
  names the GSL code it stands in for.
- **Callbacks are generic `F: Fn(f64) -> f64`**, never `dyn Fn`.

## Units: bare `f64`, with one deliberate exception

The numerics are dimensionless. `linalg`, `poly`, `specfunc` and everything that
follows them take and return bare `f64` — `uom` belongs at the physics crates'
API boundaries, not inside a polynomial evaluator.

The exception is `transfer_fn`, where a sample time genuinely *is* a `Time` and a
dimensionless signal *is* a `Ratio` in the blocks being ported. It sits behind
the default-on `transfer-fn` feature, so a caller who wants only the numerics
gets no `uom` in their dependency graph at all.

Even there, **polynomial coefficients stay bare `f64`**: the coefficient of
$s^{k}$ carries units of $s^{k}$, so they differ term by term and no single `uom`
quantity can type a coefficient vector.

### A `no_std` `uom` gotcha worth knowing

`uom` gates `Quantity::sqrt`, `exp` and the rest of the floating-point family on
**its own `std` feature** — with `std` off it aliases `uom::num::Float` to
`num_traits::FloatCore`, which has none of them. In a `no_std` build those
methods simply do not exist, and a call fails with `no method named 'sqrt' found
for struct Quantity`, an error that points at `uom` and gives no hint about
feature flags.

Adding `num-traits` with its `libm` feature does **not** fix it: `uom` never
looks at num-traits' features, only at its own. `transfer_fn::ratio_ext`
restores `sqrt` and `exp` for dimensionless `Ratio` instead.

**Since 2026-10-20 (gh:#985) the whole workspace builds `uom` without `std`**,
and `petir::uom_math` restores all 27 dropped methods on PETIR maths under
`r_` names: `QuantityMath` (`r_sqrt`, `r_cbrt`, `r_powi`, `r_hypot`,
`r_mul_add`, `r_atan2`, on any quantity, with uom's own dimension
bookkeeping), `RatioMath` (`r_exp`, `r_ln`, the logarithms, inverse trig) and
`AngleMath` (trig and hyperbolic). Rename `.sqrt()` to `.r_sqrt()` and import
the trait.

## Two upstreams, two conventions

GSL writes polynomial coefficients **ascending** (`c[0]` is the constant term);
Octave writes them **descending**. PETIR keeps both, each in its own namespace,
so a ported routine reads like its source. Every function that takes
coefficients says which order it means — reversing them silently reverses the
polynomial, and it is the one place in this crate where a careless call compiles
and is wrong.

## Prior art in Rust

PETIR is not the first attempt to bring these algorithms to Rust, and two
crates got here earlier:

- **[peroxide](https://github.com/Axect/Peroxide)** (MIT OR Apache-2.0) by
  Tae Geun Kim — a full numeric stack: linear algebra including a `QR`
  decomposition, ODE integration, interpolation and splines, quadrature, root
  finding, optimisation, Chebyshev polynomials and nodes, plus eigenvalues,
  sparse matrices, automatic differentiation and a dataframe that PETIR has
  no equivalent for.
- **[roots](https://github.com/vorot/roots)** (BSD-2-Clause) by Mikhail
  Vorotilov — closed-form polynomial solvers **up to quartic**, and the
  bracketed iterative finders.

The newest work here overlaps them most directly: the QR, the least-squares
path and the Chebyshev machinery are ground peroxide had already covered.
Arriving at the same place later by a different route is not discovery, and
both crates were early to this in Rust when the ecosystem was still thin.

### Three modules are genuinely derived from them

| module | from | licence |
|---|---|---|
| `src/poly/quartic.rs` | `roots` 0.0.8 — closed-form quartic and biquadratic | BSD-2-Clause |
| `src/poly/companion.rs` | `roots` 0.0.8 — companion-matrix eigenvalue root finder | BSD-2-Clause |
| `src/poly/dense.rs` | `peroxide` 0.41.2 — polynomial algebra, Legendre/Chebyshev/Hermite/Bessel | MIT (of MIT OR Apache-2.0) |
| `src/integration/gauss_legendre*.rs` | `peroxide` 0.41.2 — Gauss-Legendre and Newton-Cotes quadrature, and the order-2-to-30 node/weight tables | MIT (of MIT OR Apache-2.0) |

A further non-GSL port, `src/ssprk.rs` from **Clawpack / PyClaw** (BSD-3-Clause,
Clawpack Developers), was added on 2026-10-16 at the maintainer's direction; see
`NOTICE` and the crate `CLAUDE.md`. Another, `src/depletion/` from **OpenMC**
(`openmc/deplete/`, MIT), was added on 2026-10-17 at the maintainer's
direction (gh:#950). `src/hypot.rs` from **CORE-MATH** (MIT, Alexei
Sibidanov) was added on 2026-10-20 at the maintainer's direction (gh:#997),
and `src/linalg/gebal.rs` from **Reference-LAPACK 3.12.1** (`DGEBAL`,
`DGEBAK`, reference BLAS `DNRM2`/`IDAMAX`; modified BSD) on the same day
(gh:#998), so `linalg::expm` balances exactly as GNU Octave's `expm.m`. ONIX's
partial-fraction CRAM16, `src/depletion/onix_cram.rs` from **ONIX** (MIT,
Julien de Troullioud de Lanversin), moved in from `outram-park-fork-onix` on
2026-10-20 at the maintainer's direction (gh:#999).
`src/sparse/` from **faer** 0.24.4 (MIT, and
through it SuiteSparse AMD/COLAMD, BSD-3) was added on 2026-10-20 at the
maintainer's direction (gh:#994), its supernodal paths the same day with the
arithmetic of faer's dense kernels and of **nano-gemm** 0.2.2,
**private-gemm-x86** 0.1.22 and **pulp** 0.22.3 (all MIT, sarah quiñones). `src/faer_dense/`, faer 0.24.4's dense SVD
(with faer-traits' `hypot` and a scalar model of pulp's AVX2 lanes, all MIT),
was added the same day at the maintainer's direction (gh:#996).

All were ported on 2026-09-15, with the full upstream notice and
copyright kept in each file's header where source redistribution requires them.
Both **BSD-2-Clause into ~~GPL-3.0-only~~ AGPL-3.0-only and MIT into ~~GPL-3.0-only~~ AGPL-3.0-only are one-way** (**CORRECTED 2026-11-27**: the crate is AGPL-3.0-only, see Licence below):
this code cannot flow back to either crate under its original licence without
its author's agreement.

`companion.rs` carries the longest chain in the crate, and every link in it
asked to be named — Martin and Wilkinson's 1971 Algol `hqr2`, EISPACK, JAMA's
public-domain Java, **Stepan Yakovenko**, whose hand-transpilation header asks
*"hopefully someone will appreciate my one day of manual code conversion
nightmare and mention me in the source code"*, and **Mikhail Vorotilov**, who
added it to `roots` at his request. All five are named in the file.

**Three upstream node values were wrong and are corrected here.** An audit of
all 928 tabulated Gauss-Legendre values against Bonnet's recurrence
(`tests/gauss_legendre_table_audit.rs`) found three bad nodes in `peroxide` —
one of them a single-digit typo costing its 12-point rule about ten
significant figures. The corrections agree with the standard published tables;
every weight was correct. Reported upstream.

Outside those files, **no code in PETIR is copied from, translated from,
or derived from either crate.** Every other routine traces to the upstream in
its own file header, and `tests/verbatim_provenance.rs` plus the code-to-code
reference sets hold that claim to account. Neither crate is a *dependency* —
all three modules were ported, not linked.

**Every port is additive, and that is the rule.** Each fills a gap GSL does
not cover: no closed form exists past the quartic; GSL's general-degree solver
is four files over a complex layer this crate does not have; and GSL has no
polynomial algebra at all. None of them replaces anything verified — PETIR's
maturity rests on **bit-identity with GSL 2.8 compiled and run**, and
re-porting a GSL-verified routine from either crate would break those
comparisons by construction for no capability gain.

Two things were deliberately **not** taken. `roots`' `find_roots_sturm` is
broken — measured against upstream compiled and run, it never returns more
than three roots at any degree and reports no error when it drops the rest;
a test pins that so a future upstream fix gets noticed. And `peroxide` remains
impossible as a *dependency* (it pulls `blas`, `lapack`, `netcdf`, `arrow`),
which has no bearing on porting a pure-Rust routine out of it.

PETIR otherwise exists alongside them because it is `no_std` unconditionally
and carries provenance to a specific upstream commit for every routine —
constraints particular to this workspace, not deficiencies in either crate.

The full acknowledgement, including a module-by-module overlap table and the
derivation record, is in [`NOTICE`](NOTICE).

## Licence

~~GPL-3.0-only~~ **AGPL-3.0-only** combined work (relicensed 2026-10-20, gh:#973; ported files keep GPL-3.0 and `LICENSE.GPL-3.0` ships beside `LICENSE`; see `docs/relicensing-agpl-2026-10-20.md`). GSL is GPL-3.0-**or-later**, verified on 2026-09-14 by reading its
per-file headers — not its `COPYING`, whose "version 3 or later" line belongs to
the *How to Apply These Terms* appendix and is boilerplate rather than GSL's own
grant. Porting GPL source creates a derivative work, so the flow is **one-way**:
code here cannot go back upstream under another licence.

Full provenance — upstream commit SHA, `COPYING` digest, per-module copyright
holders — is in [`NOTICE`](NOTICE) and
[`upstream_source/README.md`](upstream_source/README.md).

## Bookkeeping status

> Maintainer sign-off tracker (see the workspace `CLAUDE.md` "Bookkeeping
> pass" command). A crate is **complete** only once the maintainer has
> personally signed off on BOTH axes below.

| Axis | Status |
|---|---|
| Verification & Validation (V&V) — human-reviewed | ❌ Not yet manually checked |
| Human / user interface — human-reviewed | ❌ Not yet manually checked |

**Status: INCOMPLETE** until both axes are manually checked and cleared by the maintainer.
