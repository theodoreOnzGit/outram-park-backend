# AGENTS.md — `petir`

Crate-specific guidance. The workspace `CLAUDE.md` still binds; this adds to it
and, where noted, is stricter.

## Read the epic first

The settled design decisions for this crate were recorded in the retired
tracker's epic `op-chyp`; the live epic is gh:#203. Read it before proposing
anything structural. The decisions, all of them maintainer-decided:

1. PETIR is a **`no_std` port of GSL**, plus selected GNU Octave maths.
2. **Numerics are PORTED from a real library with real V&V — never written from
   scratch by an AI.** This is the governing constraint and it outranks
   convenience.
3. Chebyshev comes from **GSL specifically** (`cheb.c` / `gsl_chebyshev.h`).
4. `no_std` is for **portability** — embedded, wasm, Android, anywhere.
5. **Raw `f64`, not `uom`**, in the numerics. See the carve-out below.

## A 1-ulp difference from the platform libm is accepted (maintainer, 2026-11-11)

**Maintainer direction (gh:#1385, gh:#1364): "Keep 1 ulp ... the point of
Petir is reproducibility and speed across platforms."**

PETIR's `pow` and trig functions are implemented without hardware FMA. That
way they give the same bits on every platform. glibc on an x86-64 CPU with
FMA rounds `a*b + c` once instead of twice, so its `pow`, `sin` and the like
can differ from PETIR's in the last bit.

- **Do not change PETIR to chase a platform's bits.** That includes swapping
  in the platform's `powf`, or adding an FMA path that only some targets have.
- **Accept, count and pin these differences** in the V&V record when a port is
  compared with an upstream built against glibc. Two examples:
  - cfMesh against DAFoam/v2506 (gh:#1385): asmoOctree has 1 point that
    differs. The elbow, cutCube pMesh and cutCube tetMesh are bit-identical
    once the platform `pow` is substituted.
  - blockMesh against OpenFOAM-dev (gh:#1364): 126 points differ, from trig.
- **Substituting the platform libm is a diagnostic only.** It may be used to
  prove that a residual comes from `pow` or trig. Never commit it. The
  `no_platform_libm` gate stays green.

## Rule 2 is the one that gets broken. Here is how not to break it

"Ported" means *you read the upstream source*. It does not mean you recalled a
formula, or reproduced a coefficient table you have seen before, or derived a
continued fraction that happens to be standard. Those are all writing from
scratch, and they produce code that looks identical to a port and carries none
of its value.

The upstream is vendored at `upstream_source/GSL` (gitignored; clone it with the
command in `upstream_source/README.md` if it is missing — a fresh container will
not have it). **If you cannot read the source, you cannot port the routine.**
Say so and stop, rather than producing something that will be mistaken for a
port later.

When you do port, the doc comment names the **upstream file and line**, and the
NOTICE names the copyright holder for that module — GSL's holders differ per
file, so re-read each header rather than copying one across.

### Four non-GSL ports exist, and they were maintainer-directed (~~three~~ ~~four~~ ~~five~~ ~~seven~~ ~~eight~~ ~~nine~~ ten more follow below)

Added 2026-09-15 at the maintainer's direction — "port select code from roots
and peroxide to complement petir's capabilities, credit the author's
upstream":

| module | upstream | licence |
|---|---|---|
| `src/poly/quartic.rs` | `roots` 0.0.8 (Mikhail Vorotilov) | BSD-2-Clause |
| `src/poly/companion.rs` | `roots` 0.0.8, and through it JAMA / EISPACK | BSD-2-Clause |
| `src/poly/dense.rs` | `peroxide` 0.41.2 (Tae Geun Kim) | MIT (of MIT OR Apache-2.0) |
| `src/integration/gauss_legendre*.rs` | `peroxide` 0.41.2 (Tae Geun Kim) | MIT (of MIT OR Apache-2.0) |

Five things about them bind future work:

- **Both flows are one-way.** BSD-2-Clause and MIT into GPL-3.0-only. Each
  file carries the full upstream notice and copyright in its header, as source
  redistribution requires. Do not strip them, do not "tidy" them into the
  NOTICE only, and do not contribute anything derived from them back upstream
  without the author's agreement.
- **`companion.rs` names five people, on purpose.** Stepan Yakovenko's own
  header asks to be mentioned in the source code. That request is honoured;
  do not remove it in a refactor.
- **Do not widen this into the GSL-verified modules.** Both upstreams have
  routines overlapping `crate::roots`, `crate::min`, `crate::integration` and
  `crate::interp`, but this crate's maturity rests on bit-identity with
  compiled GSL — five of seven numerics surfaces agree exactly, every
  iterate. `roots`' Brent is not GSL's Brent, so re-porting would break those
  comparisons by construction for no capability gain. Every port above is
  ADDITIVE, filling a gap GSL does not cover. A port that replaces a verified
  routine needs the maintainer, not an agent.
- **Do not port `roots`' `find_roots_sturm`.** It is broken, and this was
  measured, not assumed: against upstream compiled and run it never returns
  more than three roots at any degree (3, 3, 3, 1, 3, 1, 1 for degrees 4 to
  10) and reports no error when it drops the rest. `tests/roots_companion_code_to_code.rs`
  pins the measurement. If that test ever fails because upstream fixed it,
  reconsider — do not simply loosen it.

- **Do not "restore" the Gauss-Legendre tables to match upstream.** Six of
  the 928 values deliberately differ: three `peroxide` node values are wrong
  (order 11 once, order 12 twice, each mirrored by symmetry), one of them a
  single-digit typo costing its 12-point rule ten significant figures.
  `tests/gauss_legendre_table_audit.rs` verifies every value against Bonnet's
  recurrence and will fail if they are reverted. The corrections agree with
  the standard published tables. All weights are correct and were never
  touched.

### A fifth non-GSL port: OpenMC's RNG (2026-10-02)

`src/rng/lcg.rs` (OpenMC `random_lcg.cpp`, MIT) and `src/wgsl/shaders/lcg.wgsl`
were **moved in, not ported here**: both were ported in `outram-mc-libs` and
moved at the maintainer's direction so `raffles` could drop its dependency on
the transport crate. Bind future work as follows:

- **Not a single random number may change.** `rng::lcg`'s
  `moved_stream_is_pinned` holds values printed by the pre-move file. Every
  seed-pinned k_eff in `outram-mc-libs`, `boon-lay` and `nee_soon` depends on
  this stream. A change to `prn`'s bits is a maintainer decision, not a
  refactor.
- **`lcg.wgsl` is composed into `outram-mc-libs`' `batched_flight.wgsl` and
  `batched_event.wgsl`** at pipeline creation. Renaming `petir_lcg_next` or its
  helpers breaks that crate, and its device tests
  (`gpu_lcg_advance_directly.rs`) are the GPU gate for this shader.
- **`rng::distributions` was deliberately NOT moved** — see `src/rng/mod.rs`.

### A sixth non-GSL port: PyClaw's SSP Runge–Kutta (2026-10-16)

`src/ssprk.rs` ports PyClaw's `SSP22`, `SSP33` and `SSP104`
(`src/pyclaw/sharpclaw/solver.py`, commit `f522337e`, BSD-3-Clause, Clawpack
Developers). **Maintainer direction 2026-10-16 (D3, gh:#896/#903): "port an
SSP Runge–Kutta time integrator from OpenFOAM or wherever suitable."** That is
the approval this section requires for a non-GSL source. OpenFOAM was checked
first: OpenFOAM-10 and OpenFOAM-dev have no SSP/TVD RK, and OpenFOAM.com was
unreachable from the container, so it is *not re-checked*. GSL has none. It
binds future work as follows:

- **It is additive.** GSL has no SSP method, so nothing verified is replaced.
- **Bit-faithfulness is pinned against upstream's running code.**
  `tests/ssprk_vs_pyclaw.rs` compares against
  `reference-data/pyclaw/ssp-rk-pyclaw-reference.txt`, which PyClaw's own
  unmodified `step()` produced under NumPy (96/96 bit-identical). Do not
  "simplify" the arithmetic (`0.5*(q + r + dt*L)`, `q/25 + 0.36*s`, …). A
  reassociation changes the rounding and fails that test.
- **One documented deviation:** the first stage uses `L` directly, where
  upstream uses `(dt*L)/dt`, its cached `dq_dt`. The two are identical at a
  power-of-two `dt`, and were identical on every case measured.

### A seventh non-GSL port: OpenMC's depletion numerics (2026-10-17)

`src/depletion/` ports OpenMC's `openmc/deplete/` (commit `d7d3284a1`, MIT):
all eight integrators (`integrators.py`), the special matrices
(`_matrix_funcs.py`), the `Integrator` / `SIIntegrator` drivers (`abc.py`),
`deplete` (`pool.py`) and IPF CRAM with substeps (`cram.py`). **Maintainer
direction on gh:#950, 2026-10-17: "Integrators can go in PETIR", then "All
math moved to petir"** (confirmed: depletion's math only, nothing else
moves; ~~OpenFOAM's matrices and Krylov solvers stay in
`outram-foam-basic-lib`~~ **CORRECTED 2026-12-14:** that was #950's scope;
OpenFOAM maths may now come here, see "The `openfoam` module" below), and **"match upstream as much as possible, and flag
every simplification made for compute speed"**. That is the approval this
section requires for a non-GSL source. CRAM and the dense matrix were
**moved in** from `outram-mc-libs`, where they were first ported; the chain,
the matrix entries and the operators stay there. It binds future work as
follows:

- **The integrator logic is pinned bit for bit against OpenMC's own running
  `integrate()`.** `tests/depletion_vs_openmc.rs` compares 40 records against
  `verification_and_validation/depletion/openmc_inputs/integrators_reference.txt`
  (the Python that made it is beside it). Do not reorder the matrix
  combinations, the LE/QI coefficient expressions or the SI average
  (`1/j * new + (1 - 1/j) * bar`); a reassociation changes the rounding and
  fails that test.
- **CRAM's arithmetic is pinned against the pre-move code.**
  `outram-mc-libs/tests/depletion_move_fingerprints.rs` holds fingerprints
  printed before the move. Every seed-free depletion number in that crate
  depends on it.
- **CF4 follows upstream's CODE, not its docstring.** The two disagree on the
  order of the last two exponentials; the docstring order is second order
  (measured 2.000) and is what the pre-move `outram-mc-libs` CF4 did. Do not
  "fix" it back to the docstring.
- **Simplifications for speed: none.** Upstream's own redundant work is kept
  (LE/QI re-evaluates the operator at the beginning of each step after the
  first; every special matrix re-forms its operands). Any future speed
  simplification is flagged `**SIMPLIFICATION (speed):**` where it is made,
  with its measured effect on results and run time, and listed here and in
  the module docs; one that changes results beyond round-off is the
  maintainer's decision.
- **Use CRAM, not `linalg::expm`, for decay chains** (measured 2026-10-20,
  gh:#999, `tests/expm_vs_cram48_stiff_chain.rs`): on the uranium series
  CRAM48 stays within 2e-15 of the inventory from 1 s to 1e9 a, while
  `expm`'s error grows with its squaring count (1.6e-10 at 1 a, 5.6e-4 at
  1e6 a) and at 1e9 a returns 6.6e5 times the inventory, exactly as stock
  Octave `expm.m` does. That row is pinned as a measured failure.
- **The deviations** (all flagged `**DEVIATION:**` where made, and listed in
  `src/depletion/mod.rs`): dense matrix ~~and dense elimination instead of
  scipy sparse / SuperLU (measured ≤ 5.9e-15 relative against upstream's
  CRAM48)~~ (SuperLU ported 2026-12-26, the fifteenth port below); CRAM's early return for `dt == 0` or an all-zero matrix; a
  singular pivot is an error; `dt ** 2` as `dt * dt`; `-0.0` kept by the
  clip; `k`'s SI standard deviation by the independent-sum formula; and the
  scope cuts (no restart, transfer rates, external sources, MPI, results
  file or unit conversion).

### An eighth non-GSL port: the `rand` pieces RustBCA uses (2026-10-20)

`src/rng/{traits,chacha,uniform,normal,ziggurat_tables}.rs` port `rand`
0.10.3, `rand_core` 0.10.1, `rand_distr` 0.6.0 and `chacha20` 0.10.2 (MIT OR
Apache-2.0): `ChaCha8Rng` with `seed_from_u64` / `from_rng` / `set_stream`,
`random::<f64>()`, `Uniform<f64>` and the ziggurat `Normal<f64>`. **Maintainer
direction on gh:#995, 2026-10-20: the `rand` functionality RustBCA uses goes
into PETIR, and `boon-lay`'s RustBCA copy calls PETIR's version.** It binds
future work as follows:

- **Not a single random number may differ from upstream.**
  `tests/rng_vs_rand.rs` replays `reference-data/rand/` (made by the upstream
  crates themselves): 14 864 values and 48 digests over 48 million draws, all
  identical. Every seeded RustBCA result depends on it.
- **`exp`/`ln` in the normal sampler are `Real` (`libm`)**, as `rand_distr`
  declares itself. A build with `num-traits/std` (boon-lay's was) differs in
  9 of 8 million standard-normal draws, by 1 ulp, all in the tail; recorded in
  the test's docs.
- **No entropy here.** Seeding from the OS stays with the caller (boon-lay
  uses `getrandom` behind `rustbca-std`).
- **Additive:** only the types RustBCA uses. Port further `rand` pieces from
  the same registry sources, never from memory.

### A ninth non-GSL port: CORE-MATH's correctly rounded `hypot` (2026-10-20)

`src/hypot.rs` ports CORE-MATH's `cr_hypot` (`src/binary64/hypot/hypot.c`)
and `cr_hypotf` (`src/binary32/hypot/hypotf.c`), commit `7ebab739`, MIT,
Alexei Sibidanov. **Maintainer direction on gh:#997, 2026-10-20: "Port"**
(a correctly rounded `hypot`, after gh:#993 found the `libm` crate's is off
by one ulp on some inputs). That is the approval this section requires for a
non-GSL source. It binds future work as follows:

- **Every PETIR `hypot` route goes through it**: `real::hypot`/`hypotf`,
  `Real::hypot` and `RealMath::r_hypot` on both float types. Do not route
  one back to `libm::hypot`; `tests/hypot_correct_rounding.rs`'s
  `every_route_is_the_core_math_port` pins it.
- **Correct rounding is pinned against MPFR**, not asserted:
  `reference-data/core-math/` (8 044 838 inputs, 0 misroundings). A change
  that moves one bit fails the sweep hashes.
- **`wrapping_*` is the C semantics, not a style choice.** The hard path
  relies on 64-bit modular products; release overflow checks would panic on
  a plain `*`.
- **Deviations** (flagged in the file): round-to-nearest only (Rust cannot
  read the rounding mode) and no FP exception flags or `errno`. FMA comes
  from `libm::fma`, which is correctly rounded.
- **It made the GSL comparisons exact against STOCK GSL**: `qr`, `svd`,
  `eigen_symm` bit-identical on every value; `eigen_nonsymm` on 12 of 13
  cases, the 13th differing because glibc 2.44's own `hypot` misrounds.
- **GSL's own `gsl_hypot`** (`sys/hypot.c`, called by name in `francis.c`
  and `elljac.c`) is a different routine and stays ported as GSL wrote it.

### A tenth non-GSL port: LAPACK's `DGEBAL` / `DGEBAK` (2026-10-20)

`src/linalg/gebal.rs` ports Reference-LAPACK 3.12.1's `DGEBAL` and `DGEBAK`
and the reference-BLAS `DNRM2` (Blue's algorithm, `dnrm2.f90`) and `IDAMAX`
they call (modified BSD), plus Octave's `scaling_vector` /
`permuting_vector` (`aepbalance.h`) as `octave_balance`. **Maintainer
direction on gh:#998, 2026-10-20: "Dgebal also port"**, so that
`linalg::expm` balances exactly as `expm.m` does. That is the approval this
section requires for a non-GSL source. It binds future work as follows:

- **Do not merge it with GSL's `balance_matrix`.** The arithmetic differs
  (LAPACK: 2-norms through `DNRM2` including the diagonal, `IDAMAX`, safe-range
  guards, permutation first; GSL/EISPACK: off-diagonal 1-norms, no
  permutation). Each is bit-identical to its own upstream.
- **Bit-faithfulness is pinned against Reference-LAPACK run**:
  `tests/lapack_gebal_code_to_code.rs`, 26 024/26 024 values over 68 cases
  and every `JOB`, against the system `liblapack` (Arch `lapack 3.12.1`, the
  one Octave links), itself checked byte-identical to the v3.12.1 sources
  compiled with gfortran (`reference-data/lapack/build_and_run.sh`).
- **Fortran DO bounds are evaluated once, at loop entry.** The column
  search's inner `DO I = K, L` sees the CURRENT `K`; `loopbound6` in the
  reference fails if it is given the outer loop's `K` (negative control run
  2026-10-20). Do not "simplify" the loop.
- **`expm` now matches stock Octave**: `scaled3` 1.11e-11 -> 0 normwise.

### An eleventh non-GSL port: ONIX's partial-fraction CRAM16 (2026-10-20)

`src/depletion/onix_cram.rs` (`cram16_pfd`) ports ONIX's `CRAM16`
(`onix/salameche/cram.py:6-59`, commit `7328dc6`, MIT, Julien de Troullioud
de Lanversin). It was ported in `outram-park-fork-onix` (2026-08-04) and
**moved in** at the maintainer's direction on gh:#999, 2026-10-20: "The cram
from Onix can go to petir and attribute onix". That is the approval this
section requires for a non-GSL source. It binds future work as follows:

- **It is not a duplicate of `depletion::cram16`, and must not be merged
  into it.** Compared 2026-10-20: the same eight Pusa poles, but ONIX's
  20-digit literals and OpenMC's 16-digit ones differ by 1 to 3 ulps in four
  of sixteen components and in `alpha_0`; the residues belong to different
  algorithms (parallel partial-fraction sum against OpenMC's sequential
  IPF); pivoting is on `hypot` against `|z|^2`. The two agree to 6.87e-15 on
  unit inventories, 0 of 9 entries bit-equal
  (`onix_cram::tests::agrees_with_the_ipf_form_to_round_off`).
- **Not one bit may move.** `outram-park-fork-onix/tests/cram16_move_fingerprints.rs`
  holds seven fingerprints printed before the move; all seven were identical
  after it. Do not reorder the sum, the elimination or `2*s + alpha0*n0`.
- **Its pivot `|z|` is `real::hypot`** (CORE-MATH), where the pre-move code
  used `num_complex`'s `norm`, i.e. the platform `hypot`. The pins show no
  change on the cases measured; a different pivot on a near-tie is possible
  in principle and would move results by round-off.
- **ONIX's MIT notice is in the file header and in NOTICE** ("DERIVED WORK
  — ONIX"). Keep both.
- **`clamp_nonnegative` (ONIX `CRAM_density_check`) stayed in onix**: it is
  a physicality filter on the output, not part of the approximation.

### A twelfth non-GSL port: faer's sparse direct solvers (2026-10-20)

`src/sparse/` ports faer 0.24.4's simplicial sparse LU (`sp_lu`, COLAMD column
ordering) and simplicial sparse Cholesky (`sp_cholesky`, AMD ordering), with the
elimination-tree helpers and single-column sparse triangular solves (MIT; AMD
and COLAMD are faer's ports of SuiteSparse, BSD-3, notices kept in those files).
**Maintainer direction on gh #994, 2026-10-20: "if faer functions are needed,
export no_std versions of them through petir."** That is the approval this
section requires for a non-GSL source. GSL has no sparse direct solver, and
`outram-foam-basic-lib`'s Krylov solvers were checked first and fit neither
consumer (`bedok` needs a direct solve like MATLAB's `decomposition`;
`outram-blender`'s API reports a non-SPD system, which PCG cannot detect). It
binds future work as follows:

- **It is additive.** Nothing GSL-verified is replaced.
- **Pinned bit for bit against faer's own compiled code**, kept as a
  dev-dependency: `tests/sparse_vs_faer.rs` asserts identical COLAMD and AMD
  permutations and bit-identical solutions against faer's simplicial path.
  Do not reorder the triangular-solve accumulations, the reciprocal-multiply
  (`x * (1 / d)`, not `x / d`) or the pivot test (`partial_cmp` keeps NaN);
  any of these changes the rounding and fails that test.
- ~~**One deviation, flagged where made:** faer picks a *supernodal* numeric
  factorisation when flops per nonzero exceed 40, and its kernels use SIMD
  GEMM. This port is simplicial only. It agrees with faer's supernodal path
  to ≤ 4.9e-14 relative on the test matrices, and is **slower** on 3-D
  operators with heavy fill. [...] A supernodal port would need faer's dense
  kernels too; it is not done.~~ **CORRECTED 2026-10-20 (gh #994, "Port
  lah"):** the supernodal LU and `LLᵀ` are ported (`supernodal.rs`,
  `lu_supernodal.rs`, `cholesky_supernodal.rs`), and so are the dense kernels
  they call (`dense/`): faer's `f64` matmul dispatch with the arithmetic of
  `pulp`'s AVX2 matrix-vector/rank-1/dot kernels, `nano-gemm`'s microkernels
  and `private-gemm-x86`'s (`kc = 512`), faer's triangular solves,
  partial-pivoting LU and `LLᵀ`, all replayed lane by lane in scalar code,
  FMA through `Real::mul_add`. Path choice is faer's rule
  (`SymbolicKind::Auto`), with `SymbolicKind::{Simplicial, Supernodal}` to
  force either.
- **Pinned bit for bit against faer, both paths:** every solution of
  `tests/sparse_vs_faer.rs` is bit-identical to faer's for forced
  simplicial, forced supernodal and faer's AUTO choice, on all 13 matrices;
  the dense kernels are bit-identical to faer's own on 1 377 products, 528
  triangular solves, 8 LU and 11 `LLᵀ` factorisations
  (`src/sparse/dense/vs_faer.rs`). Do not "simplify" a kernel's operation
  order: lane accumulators, the dot product's `(l0+l2)+(l1+l3)` reduction,
  which steps are fused, the 64- and 512-deep blocks and faer's stride-driven
  kernel choice are all load-bearing. The pin assumes the CPU the replay
  reproduces (x86-64, AVX2+FMA, no AVX-512); PETIR's numbers never depend on
  the CPU. The bit-for-bit tests against faer are `#[ignore]`d off x86-64
  (2026-12-17: on an aarch64 phone faer's NEON kernels moved its own
  answers by about one ulp).
- **The supernodal path is SLOWER in PETIR, not faster** (measured
  2026-10-20, i9-13900K, one thread): on `bedok`'s n = 10 404 operator,
  simplicial 0.7 s, supernodal 7.5-8 s (2.1e9 FMAs at ~1.3 ns, each a
  `libm::fma` call), faer's AVX2 supernodal 0.17 s. Without SIMD or an
  inlinable hardware FMA (`unsafe` is forbidden, `core::f64::mul_add` is
  unstable on 1.99) the zero-padded dense flops cost more than the
  simplicial path saves. `Auto` therefore buys faer's *numbers*, not its
  speed. Do not swap `libm::fma` for `a * b + c` to gain speed: that breaks
  the pin by construction.
- **Duplicate triplets** are summed in input order (faer's unstable sort
  leaves that order unspecified). Neither consumer has duplicates.

### A thirteenth non-GSL port: faer's dense SVD (2026-10-20)

`src/faer_dense/` ports the path faer 0.24.4's `Mat::svd()` runs for a small
square `f64` matrix (`svd_imp`, `bidiag_in_place` + `bidiag_fused_op_simd`,
`qr_algorithm`, the block-size-1 Householder application), faer-traits
0.24.0's scalar `hypot`, and a scalar model of the `pulp` 0.22.3 `V3` lanes
faer's SIMD kernels run on (all MIT, sarah quiñones). **Maintainer direction on
gh #996, 2026-10-20: "Whatever faer does, port into petir"**, replacing the
earlier plan to move `outram-blender`'s `arap::closest_rotation` onto
`linalg::svd` (GSL). That is the approval this section requires for a
non-GSL source. It binds future work as follows:

- **It is additive and must not be merged with `linalg::svd`.** GSL's
  Golub–Reinsch and faer's bidiagonal QR are different algorithms with
  different sign conventions; each is pinned to its own upstream.
- **Pinned bit for bit against faer's compiled code** (dev-dependency):
  `tests/faer_dense_svd_vs_faer.rs`, 0 differing bits over 6 134 blender
  covariances (`reference-data/faer/`; **plus, since gh #1002 made
  outram-blender's suite deterministic on 2026-10-20, its 3 586 re-captured
  covariances, also 0**), 26 000 random matrices of orders
  1..=16 and 17 structured cases. Two negative controls (lane-sum order,
  unfused multiply-add) fail it by thousands of cases, so the gate can fail.
- **The lane model is the point.** Do not "simplify" `simd.rs`: which lane an
  element sits in, which accumulator a chunk feeds, the fused multiply-adds and
  `(l0 + l2) + (l1 + l3)` are what make it bit-identical. No `core::arch`, no
  CPU detection: the same bits on every target, equal to faer's on an
  AVX2+FMA x86-64; faer itself on AVX-512, aarch64 or SSE-only x86 may differ
  in the last bits.
- **Scope:** square, `1 <= n <= 16` (faer's Householder block size is 1
  there); larger `n` returns `Invalid` rather than running a different path.
  Errors: non-finite bidiagonal -> `Domain`, iteration budget -> `MaxIterations`
  (faer returns `NoConvergence` for both).
- **Its `n = 3` path has an `f32` WGSL twin** (gh #1005, 2026-10-20):
  `wgsl/shaders/svd3.wgsl` and `wgsl::mirror_svd3`, a transcription of
  `faer_dense::svd3` plus the Kabsch sign fix, for `outram-blender`'s
  opt-in GPU ARAP. Scalar reductions replace the lane model, so it is judged
  by rotation angle against a derived budget (`mirror_svd3::angle_budget`),
  not bit-identity. If `svd.rs` changes, change the shader and mirror with
  it.

### A fourteenth non-GSL port: implicit ODE steppers and JFNK (2026-11-01)

`src/ode/implicit.rs` (gh:#1065) and `src/newton_krylov/` (gh:#1066). The
maintainer's issues are the approval: #1065 "Prefer porting GSL's `msbdf` if
it composes; otherwise write it and cite the reference implementation"; #1066
"a JFNK driver in petir, reusing `gmres_op` and generalising the pflotran
driver rather than duplicating either". Lineage, file by file:

| piece | upstream | licence |
|---|---|---|
| Newton inner solve, backward-Euler step, error level | GSL `ode-initval2/modnewton1.c`, `rk1imp.c` (single step), `rksubs.c`, `cstd.c` | GPL-3.0-or-later |
| BDF2 coefficients and Euler start | OpenFOAM-dev `backwardDdtScheme.C` (commit `198dd0e1`) | GPL-3.0-or-later |
| finite-difference Jacobian | GSL `multiroots/fdjac.c` (`src/multiroots.rs`) | GPL-3.0-or-later |
| GMRES and the operator traits | this workspace's `outram-foam-basic-lib/src/linear_operator.rs` (`gmres_op`) | GPL-3.0 |
| Newton driver and Armijo line search | this workspace's `outram-park-fork-pflotran/src/solver/mod.rs` | GPL-3.0 |
| `J v` and its perturbation rule; stopping tests | PETSc `mffd.c` / `wp.c` (Walker–Pernice), `snesut.c` (commit `e413143d`) | BSD-2-Clause |

It binds future work as follows:

- **`msbdf` was checked and not used**: it is variable-order (1–5)
  Nordsieck with its own step/order control, so a fixed BDF2 on a caller's
  grid cut out of it would no longer be `msbdf`. If adaptive stiff
  integration is wanted, port `msbdf` whole.
- **The GMRES port is not yet pinned bit for bit against `gmres_op`**
  (the comparison has to live in `outram-foam-basic-lib`, which depends on
  PETIR). Every expression was kept; only `[]` became `get`/`get_mut` and
  `.sqrt()` became `Real::sqrt`. Do not "improve" its arithmetic before that
  pin exists.
- **The JFNK forcing term defaults to 1e-4, not 1e-8** (measured: at 1e-8
  every GMRES solve after the first Newton step hit its cap on both V&V
  problems, because the finite-difference product's noise sits above
  `1e-8 ||F||`). See `JfnkConfig::default`.
- **Deviations** are flagged `DEVIATION` in each file: no step doubling in
  backward Euler (GSL's `rk1imp` returns two half steps), an exact Euler
  start for BDF2 (OpenFOAM uses `dt0 = 1/DBL_EPSILON`), split Newton failure
  codes, no retried steps; no `diagonal` on the operator trait; GSL's
  `nrm2` in place of PETSc's BLAS norm; pflotran's halving line search in
  place of PETSc's cubic one; constant forcing term.
- **V&V**: `verification_and_validation/implicit_ode_and_jfnk.md`.

**`peroxide` as a DEPENDENCY remains ruled out** (it pulls
`blas`/`lapack`/`netcdf`/`arrow`, which the "Dependencies" section below
forbids). That is a separate question from porting a pure-Rust routine out of
it, which is fine and is what `dense.rs` did — do not conflate the two, as an
earlier session did.

### EGSnrc's fast interpolator (2026-11-05)

`src/interp_egs.rs` ports EGSnrc's `EGS_Interpolator`
(`HEN_HOUSE/egs++/egs_interpolator.{h,cpp}`, commit `bd49a47a`,
AGPL-3.0-or-later, NRC). **Maintainer direction: gh:#1289.** It binds future
work as follows:

- **It is additive and must not be merged with `interp`.** GSL's linear
  interpolant searches arbitrary knots and refuses extrapolation; EGSnrc's
  uses uniform bins, precomputed `a[i] + b[i]*x` and clamps out of range.
- **Pinned bit for bit against upstream compiled and run**:
  `tests/egs_interpolator_vs_egsnrc.rs`, 13 cases, every coefficient, every
  function-call abscissa and 5.9 million evaluation outputs identical
  (`verification_and_validation/egsnrc_interpolator/`). Do not reorder
  `values[j] - b[j]*(xmin + dx*j)`, `ax + bx*x` or `a[i] + b[i]*x`, and do
  not fuse them.
- **Upstream's function and `a`/`b` constructors are defective** (they pass
  `Xmax` for `Xmin` and always `egsFatal`; measured). The port follows the
  `initialize` methods; do not "restore" the constructors.

### The `openfoam` module: OpenFOAM maths, one copy (2026-12-14)

**Maintainer direction, gh:#2081, 2026-12-14:** "petir could have an
openfoam module, for some openfoam maths to go there, the rule is to
minimise duplication, and also allow other modules to use openfoam math
modules. you can reexport openfoam math modules in outram-foam-basic-lib".
That is the approval this section requires for OpenFOAM as a source.

- **`src/openfoam/`** holds OpenFOAM routines that more than one crate needs.
  The first is `scalar_matrices::solve_gaussian` (`Foam::solve`, ESI v2506
  `scalarMatricesTemplates.C`, gh:#1439), also callable as
  `SquareMatrix::solve_gaussian_openfoam`. `outram-foam-basic-lib` re-exports
  the module as `openfoam_math`.
- **`linalg::square_matrix` is now the only `SquareMatrix`** in the workspace.
  `outram-foam-basic-lib`, `tuas_boussinesq_solver` and `teh-o-prke`
  re-export it. It stopped being a verbatim lift (19 lifts became 18, in both
  `tests/verbatim_provenance.rs` and `tests/no_panic_gate.rs`), so defects
  are fixed here.
- **Keep it bit-faithful.** `teh-o-prke/tests/genfoam_pointkinetics_vs_upstream.rs`
  pins `solve_gaussian` 300/300 bit-identical against GeN-Foam. Do not
  reorder its arithmetic.
- **The finite-volume machinery stays in `outram-foam-basic-lib`**
  (`ldu_matrix`, the Krylov solvers, fields, meshes). Move a routine here
  only when a second crate needs it, and leave a re-export behind.
- **Still duplicated (follow-up on gh:#2081):** the other OpenFOAM lifts
  (`poly/{roots,linear_eqn,quadratic_eqn,cubic_eqn,polynomial}.rs`,
  `specfunc/{erf_inv,inc_gamma,inv_inc_gamma}.rs`) still exist in both
  crates, pinned by `tests/verbatim_provenance.rs`. Moving them here the same
  way is the next step.

### The `njoy` module: NJOY2016's maths, one copy (2026-12-18)

**Maintainer direction, 2026-12-18:** "njoy math can live as njoy mod in
petir" (after #2084 left NJOY's `erfc` in `njoy-outram-park-fork` for
code-to-code identity). That is the approval this section requires for NJOY
as a source.

- **`src/njoy/mathm.rs`** holds `mathm.f90`'s SLATEC `derfc` (`erfc_with`,
  `erfc`), `csevl` and `initds`, moved from `njoy-outram-park-fork`'s
  `broadr/joint.rs` (NJOY2016 `ac5adf5f`, modified BSD-3 LANL/DOE:
  `LICENSE.njoy` and NOTICE). njoy calls it for BROADR, GROUPR and ACER.
- **It is additive and must not be merged with `specfunc::erf`.** fdlibm and
  SLATEC are different algorithms; NJOY's bit-identity with NJOY2016 (pinned
  by njoy's `pendf_stages_vs_njoy2016` and `acer_*_vs_njoy2016` tests) needs
  SLATEC's.
- **The first-call constants are a value** (`ErfcConsts::compute`) because
  PETIR has no once-cell; njoy caches them. `sqrt` became `Real::sqrt`
  (correctly rounded, the same bits). Nothing else changed: keep it that way.
- ~~NJOY's other `mathm.f90` routine in njoy (`legndr`,
  `groupr::kinematics::shared`) has not moved~~ **CHANGED 2026-12-18
  (maintainer: "move legndr into petir njoy too", then "differentiate the
  two legendr functions, move to petir, one groupr matrix and the other
  kinematics"):** two Legendre forms live here, **not to be merged**:
  - `legndr_kinematics`: NJOY's `legndr` (difference form), called by
    njoy's `groupr::kinematics::shared::legndr` (GROUPR kinematics, ACER);
  - `legndr_groupr_matrix`: the textbook recurrence njoy's
    `groupr::matrix` was written with. It is that port's arithmetic, not
    upstream's (`getdis` calls `legndr`); merging it into
    `legndr_kinematics` would move GROUPR matrix values by round-off and is
    a measured change for its own issue.

### A fifteenth non-GSL port: SuperLU's sparse LU (2026-12-26)

`src/sparse/superlu.rs` ports the SuperLU vendored in SciPy 1.18.1 (BSD-3,
notice in the file), for `depletion::ipf_cram`. **Approval: the maintainer's
goal on gh:#2234 to close depletion's bit-identity gap with OpenMC** ("Phases 2
to 5 ... and the five gaps"; the gap is the CRAM elimination order); ~~flagged
for the maintainer's confirmation in that issue.~~ **Confirmed by the maintainer,
2026-12-26: "Keep superlu".** GSL has no sparse direct
solver, and `SparseLu` (faer's) eliminates in another order. It binds future
work as follows:

- **It is additive** beside `SparseLu`; its column ordering is
  `sparse::colamd` with SuperLU's dense threshold.
- **Pinned bit for bit against SciPy run**: `tests/superlu_vs_scipy.rs`,
  `reference-data/superlu/`. SciPy's OpenBLAS kernels vary by CPU, so the
  reference preloads reference-order BLAS (`ref_blas.c`). Do not reorder an
  update, a triangular solve or `z_div`.
- **The dense CRAM route is kept** as `ipf_cram_dense` /
  `CramSolver::solve_dense`.

### The three lineages, and saying which one you are in

Every module declares itself as **ported**, **lifted verbatim**, or
**delegated** (see the README table). A routine in none of those three does not
belong in this crate. If something genuinely has no suitable upstream, the
honest move is an issue saying so, not a hand-rolled implementation with a
confident doc comment.

A worked example of rule 2 being followed properly: `specfunc::ln_gamma` was
first written from a remembered Lanczos table, then checked against the vendored
`specfunc/gamma.c` — the coefficients and the formula matched, and reading the
source *also* revealed the two Padé branches at the zeros that the from-memory
version had omitted. The memory version would have passed its tests and been
silently worse. That is the failure mode rule 2 prevents.

## Verbatim lifts: `tests/verbatim_provenance.rs` is not optional

Files lifted from `outram-foam-basic-lib` ~~and
`chem-eng-real-time-process-control-simulator`~~ must keep diffing clean against
their sources. (**CHANGED 2026-12-14, gh:#2082:** `transfer_fn/` is PETIR's
own now. chem-eng's agentic transfer functions and `z_domain` are same-named
wrappers over it, so fix transfer-function maths here; `delay_access.rs`,
`decaying_exponentials.rs` and `recurrence_tests.rs` arrived with that move.) The test re-applies the documented `std` → `core`/`alloc`
substitutions and compares substantive lines.

- **Do not "improve" a lifted file.** Fix the bug upstream and re-lift, so both
  crates get the fix. A divergence that exists only here is a defect waiting to
  be rediscovered.
- **Do not add doc comments to lifted files** to satisfy `missing_docs`. The
  lint is suppressed at the `pub mod` declaration in the parent `mod.rs`, and
  what the fields mean is documented there. Documenting them properly means
  doing it upstream and re-lifting.
- If a divergence is genuinely necessary, record it in the file's PROVENANCE
  block **and** raise `allowed_deviations` in the test with a reason. ~~There are
  currently exactly two, both the `extern "C"` → `libm` FFI removal.~~
  **CORRECTED 2026-10-20:** every entry in `LIFTS` has `allowed_deviations: 0`
  (checked in `tests/verbatim_provenance.rs`); the FFI removal sits in `use`
  lines, which the comparison strips.
- **Re-lifted 2026-10-20 (gh:#985).** The PETIR-everywhere sweep renamed the
  sources' transcendentals to `petir::mathf::RealMath`'s `r_` methods, which
  broke the diff for 12 lifts. The lifts now call the same `r_` methods
  (`use crate::mathf::RealMath;`), so both copies run the same arithmetic.
  That moved the lifts' own route for `exp`, `ln` and `powf` from `libm` (via
  `Real`) to the ARM ports, and `sin_cos` from `libm::sincos` to
  `(r_sin, r_cos)`. Every petir test passed unchanged after the re-lift.
- **How the lifts meet gh #1001's UFCS rule (merge of 2026-10-21).** #1001
  turned `x.exp()` into `Real::exp(x)` across PETIR so a `std` crate in the
  build graph cannot shadow `Real`'s methods, and it collided with the
  re-lift above. Transcendentals keep the source's exact text, `x.r_exp()`:
  `r_` methods cannot be shadowed (`std` has none). `sqrt` and `mul_add` keep
  #1001's `Real::sqrt(x)` / `Real::mul_add(..)` (one canonical NaN, the
  maintainer's bit-identity direction), and a transcendental on the same line
  is written `RealMath::r_exp(x)`, the source's arithmetic. Those 28 lines in
  8 lifts are declared deviations (`UFCS_1001` in
  `tests/verbatim_provenance.rs`). To remove them, change the SOURCE and
  re-lift. The re-lift moved `std_shadowing_digest`'s `specfunc` and
  `transfer_fn` digests (recorded in that test).

## GPU policy: CI is GPU-INDEPENDENT (HARD RULE)

**Maintainer direction, 2026-09-19.** The `wgpu` feature and the `wgsl` module
exist under these requirements, which are not preferences:

- **CI must never fail merely because no GPU is exposed** — Windows, Linux or
  macOS.
- **GPU availability is detected at RUN TIME**, by `wgsl::gpu::GpuContext::probe`,
  which returns `Option`. `None` means *run the CPU path*, never an error.
- **CPU / reference tests are mandatory on every platform.** `wgsl::mirror` and
  `wgsl::mirror_erf` are `no_std`, feature-free and always compiled, and
  `tests/wgsl_validation.rs` needs neither a feature nor a device.
- **GPU tests are conditional** on an available adapter and `SKIP` cleanly
  without one — `tests/wgsl_gpu.rs`, which additionally requires the `wgpu`
  feature, so a default build does not even link it.

### The split that makes this work

| runs | needs a feature | needs a GPU |
|---|---|---|
| `wgsl` shader source + `wgsl::mirror*` (in-lib tests) | no | no |
| `tests/wgsl_validation.rs` — naga parse, baseline-capability check, CPU mirror | no | no |
| `tests/wgsl_gpu.rs` — dispatch and compare | **`wgpu`** | yes (else SKIP) |

**Shader VALIDATION must stay in the feature-free file.** It was briefly inside
the `wgpu`-gated one, which meant a default CI run validated no shader source
at all — the suite was green while checking nothing. If you add a shader, add
its entry-point call to `wgsl_validation.rs`'s match arms; the test panics on
an unregistered name rather than skipping it.

Verified 2026-09-19 across the whole matrix by hiding the Vulkan loader
(`VK_ICD_FILENAMES=/nonexistent VK_DRIVER_FILES=/nonexistent`): default
features with no GPU, `--features wgpu` with no GPU, and `--features wgpu` with
one, all green.

### A software ICD is a LOCAL convenience, never a CI dependency

`apt-get install mesa-vulkan-drivers` gives a software Vulkan device
(`llvmpipe`) so the shaders genuinely execute during development. Do not make
CI require it, and do not write a test that needs it.

## `no_std` is the contract, not a configuration

~~There is no `std` feature and there must not be one.~~ **CORRECTED
2026-10-20 (gh #994, maintainer: "You can give petir a std feature also"):**
an opt-in `std` feature exists ~~for ONE purpose: it turns on `faer/std` so the
opt-in `faer` backend gets runtime CPU detection~~. **CHANGED 2026-12-18
(gh:#2083, maintainer direction on #2080: "move to PETIR"):** it has two
purposes: `faer/std` (runtime CPU detection for the opt-in `faer` backend),
and `exec::block_on`, the one copy of the GPU-future poller that eight crates
used to carry (it parks a thread, so it needs `std`; `wgpu` implies `std`).
It never changes PETIR's
ported numerics (UFCS throughout, gh:#1001; check with
`scripts/check-std-shadowing.sh` under `--features std`), and `no_std` +
`alloc` stays the default. Before calling anything done:

```bash
cargo test  -p petir --release
cargo build --release -p petir --target thumbv7em-none-eabihf
cargo build --release -p petir --target wasm32-unknown-unknown
cargo check --release -p petir --all-targets --target aarch64-linux-android
cargo build --release -p petir --no-default-features
```

The host build passing means nothing on its own — `cargo test` links `std`, so
a `std::` path that sneaks in compiles fine there and fails only on the
bare-metal target.

### Float maths goes through `crate::real::Real`

`core` has `abs`, `min`, `max`, `signum`, `copysign`, `recip` and the
classification predicates. It does **not** have `sqrt`, `exp`, `ln`, `powf`,
`powi`, the trig or hyperbolic families, `floor`, `ceil`, `round`, `trunc`,
`fract`, `mul_add` or `rem_euclid`. `Real` supplies those from `libm`.

Import it as:

```rust
#[allow(unused_imports)]
use crate::real::Real;
```

The `allow` is required, not sloppiness: under a `std`-linked build (`cargo
test`) `f64`'s inherent methods shadow the trait ones and the import reads as
unused. Do not "clean it up".

**Call it as UFCS, `Real::exp(x)`, never `x.exp()` (gh #1001, 2026-10-20).**
~~The shadowing happens only under `cargo test`.~~ **CORRECTED:** it happens in
ANY build where some crate in petir's graph links `std`, which is nearly every
real graph (`num-traits/std` arrives through `uom`; `faer`, a dev-dependency
since #994, turns it on for every `cargo test -p petir`). An inherent method
always beats a trait method, so `alpha.hypot(xnorm)` silently called glibc's
`hypot`; the compiled rlib imported 95 C maths symbols. It also means every
number a petir UNIT test (`cfg(test)`, std-linked) measured through a method
call before 2026-10-20 went through the platform libm, not the shipped route;
the four that failed after the fix were corrected (gh #1001), the prose of the
others is not re-checked (follow-up issue). `crates/petir/clippy.toml` forbids
the method form of every `Real` method that std also defines except `floor`,
`ceil`, `round`, `trunc`, `fract` and `rem_euclid` (exact, NaN-transparent);
the lint only fires with std in the graph, so run
`scripts/check-std-shadowing.sh` (below) after touching numerics. `RealMath`'s
`r_` names cannot be shadowed and are fine as methods.

## The `uom` carve-out — narrow, and keep it narrow

The epic says raw `f64`. That holds for `linalg`, `poly`, `specfunc` and
everything that follows them, and it is not being relaxed.

~~`uom` appears **only** in `transfer_fn`, behind the default-on `transfer-fn`
feature,~~ **CORRECTED 2026-10-20 (gh:#985):** `uom` appears in `transfer_fn`
and in `uom_math`, both behind the `uom` feature (which the default-on
`transfer-fn` implies). `uom_math` holds no numerics of its own: it restores
the 27 quantity methods `no_std` uom drops, forwarding each `.value` to
`real::Real` / `mathf::RealMath`. `transfer_fn` uses uom because the blocks being ported genuinely type a sample time as `Time`
and a signal as `Ratio`, and stripping that would be a regression against the
source. Do not widen it into the numerics layers. Polynomial coefficients stay
bare `f64` even inside `transfer_fn` — the coefficient of `s^k` carries units of
`s^k`, so no single quantity can type a coefficient vector.

### Known `uom` limitation, so you do not rediscover it

`uom` aliases `uom::num::Float` to `num_traits::FloatCore` when its own `std`
feature is off, so **`Quantity::sqrt` / `exp` / `powf` do not exist in a `no_std`
build**. The error names `Quantity` and says nothing about features.

Adding `num-traits` with `libm` does **not** help — `uom` keys the alias on its
own `std` feature and never consults num-traits' features. This was tried.
`transfer_fn::ratio_ext::RatioExt` restores `sqrt` and `exp` for dimensionless
`Ratio`, which is where every affected call site actually was. ~~Keep it to
`Ratio`: a dimensioned `sqrt` must halve type-level exponents, and that is
`uom`'s macro's job, not something to hand-roll.~~

**CORRECTED 2026-10-20 (gh:#985).** The whole workspace now builds `uom`
without `std` (maintainer direction), so the dimensioned case is needed.
`uom_math` provides it without hand-rolling: `QuantityMath::r_sqrt` copies
uom 0.38's own `typenum` bounds (`PartialDiv<P2>` per base dimension) from
`src/system.rs`, so `Area` → `Length` and `Length.r_sqrt()` does not compile.
`RatioMath` and `AngleMath` cover the `Ratio` and `Angle` methods. Every name
is `r_`-prefixed: if `uom/std` were ever unified back on, a bare `sqrt` would
lose method resolution to uom's inherent one, silently. `RatioExt` keeps its
bare names only because the lifted transfer-function files spell the calls
that way.

## Dependencies

`libm` is inherited from the workspace. ~~**`uom` is not, and cannot be**: the root
entry carries default features (which include `std`), and Cargo's workspace
inheritance can only add features, never remove them, so a `no_std` `uom` is
unobtainable through inheritance. It is declared crate-locally with a duplicated
version string, and `tests/dependency_policy.rs` enforces that the two stay in
step. **Bump both in the same change.**~~ **CORRECTED 2026-10-20 (gh:#985):**
`uom` is inherited too, because the root entry is now itself `no_std`
(`default-features = false`). Inheritance still only adds features, so the
root line must never list `std`; `tests/dependency_policy.rs` checks that, and
that PETIR inherits rather than pins.

### PETIR's bits must not depend on the build graph (gh #1001, 2026-10-20)

Maintainer direction: bit-identical across builds, not "within tolerance".
Two things in the graph used to change PETIR's output, and both are now
guarded:

- **`std` anywhere in the graph** (see "Float maths goes through
  `crate::real::Real`" above): fixed by UFCS, 595 call sites in 61 files.
- **`libm`'s `arch` feature**, which feature unification turns on (`faer`,
  `naga` and most graphs enable libm's default features). On x86-64 it swaps
  `sqrt`/`sqrtf`/`fma`/`fmaf` between the instruction and software. Finite
  results are identical (0 differences in 10 million `sqrt` and `fma` inputs),
  but the NaN generated by `sqrt(-1)` or an invalid `fma` is `0xfff8...` from
  the instruction and `0x7ff8...` from software. `Real::sqrt` and
  `Real::mul_add` (both widths) return one canonical NaN, x86's default
  `0xfff8_0000_0000_0000` / `0xffc0_0000`, which is also what the committed
  GSL references hold (40 `-nan` in the SVD reference).
  gh #1001 first blamed `arch` for the `eigen_nonsymm` regression; that was
  measured and ruled out (the test passes with `arch` on and `faer` absent):
  the regression was the `std` shadowing.

**The guard.** `tests/std_shadowing_digest.rs` pins bit-exact digests of
seven groups of public routes (hypot, linalg, poly, specfunc, WGSL mirrors,
transfer functions, deriv/integration/ode), NaNs included. `cargo test`
always has `std` in the graph, so it cannot build the std-free graph;
`scripts/check-std-shadowing.sh` does (shell, needs `nm`): the clippy lint
with std forced in, the same digests from a throwaway crate in four graphs
(num-traits `std` on/off x libm `arch` / `force-soft-floats`), and an `nm`
check that the std-present rlib imports no inexact C maths routine. Run it
after touching numerics; all four graphs must print the pinned digests.

Nothing may be added that pulls system BLAS/LAPACK, a C or Fortran toolchain,
`std`, threads, or an allocator beyond `alloc`. No `rayon` — callers parallelise
above this crate.

**Three pieces moved in that are not library ports (2026-12-18,
gh:#2083).** None belongs to the three lineages below; each was a
byte-identical copy in several crates, and the maintainer directed them here
(#2080: "move to PETIR"):

- `wasm_par` is the serial stand-in for the slice of `rayon` five crates use
  on wasm32 and without `std` (`outram-mc-libs`, `boon-lay`,
  `outram-blender`, `outram-park-fork-liggghts`, `njoy-outram-park-fork`).
  It is `no_std`, threads nothing and adds no dependency: `par_iter` is
  `iter`. Each crate imports it as `crate::wasm_par` (`use petir::wasm_par;`
  at its root), so call sites did not change. Do not grow it into a thread
  pool.
- `exec::block_on` (`std` only, above) replaced eight identical pollers
  (`wgsl::gpu`, mc-libs, pflotran, blender, liggghts, foam-basic-lib twice,
  njoy, boon-lay); each crate keeps a one-line wrapper with its old signature.
- `geometry::closest_point_on_triangle` is the published algorithm of
  Ericson, *Real-Time Collision Detection* (2005), §5.1.5, which four crates
  (`outram-blender`, `outram-park-fork-cfmesh`, `outram-park-fork-liggghts`,
  `outram-foam-mesh`) had each implemented with the same arithmetic. It is a
  textbook listing, not a library's source, so rule 2's "ported" does not
  apply: keep its operation order, which is what keeps the four callers'
  bits. OpenFOAM's guarded `triangle::nearestPointClassify` (ported in
  `outram-foam-basic-lib`'s AMI) is a different routine and stays there.

**One opt-in exception: the `faer` feature** (off by default). Maintainer
direction on gh #994, 2026-10-20: "bring faer into petir under a feature,
then wire it into bedok", then "keep petir no_std + alloc" and "You can give
petir a std feature also". It makes the real `faer` 0.24.4 a normal
dependency (`default-features = false`, `sparse-linalg` only: no `std`, no
`rayon`, no `npy`, whose `psm` C build broke the Android check) behind
`sparse::SparseBackend::Faer`. Verified 2026-10-20 with `--features faer`:
`thumbv7em-none-eabihf` and `wasm32-unknown-unknown` build, the Android
`--all-targets` check passes, and `cargo tree` shows `pulp`, `gemm`,
`nano-gemm` and `dyn-stack` without their `std` features. Bind it as follows:

- **Results are CPU-dependent.** faer picks its dense kernels by instruction
  set, and without `std` it sees only the build's compile-time target
  features (baseline SSE2 unless `-C target-cpu=...`). That is in tension with
  #985's "deterministic maths always on"; the maintainer chose it explicitly,
  for speed. `SparseBackend::Ported` stays the default and the only backend
  without the feature, and nothing in PETIR's own numerics depends on it.
- **The `std` feature** only forwards to `faer/std` (runtime detection, and
  faer's `private-gemm-x86` kernels). PETIR stays `#![no_std]`.
- **Measured** (bedok subset, one thread, i9-13900K, 2026-10-20 — `matlab_parity_iaea3ds` / `neacrpd1t` `the_transient_marches_without_diverging`: faer + `std` 7.2 s / 116 s; faer without `std` 16.7 s / 265 s; faer without `std` built with `-C target-cpu=native` 12.9 s / 205 s; `Ported` 137 s / 2103 s). On this AVX2+FMA CPU the faer backend
  agrees with `Ported` bit for bit on every `tests/sparse_vs_faer.rs` matrix
  and on bedok's three printed subsets.

## Maturity

**DECLARED MATURE 2026-09-15 by the maintainer.** The workspace's
API-dogfooding rule therefore now applies to this crate — see "What maturity
obliges" below.

- 2026-09-15 — mature. Bar: **agreement with GSL 2.8 compiled and run.**
  Evidence class: cross-code. Measured, against a GSL built from the vendored
  tree with its output committed under `reference-data/gsl/`:

  | surface | bit-identical | worst relative difference |
  |---|---|---|
  | `cheb` pipeline (`init`/`eval`/`deriv`/`integ`) | 4707/6114 (77.0 %) | — |
  | `cheb::eval_mode`, default `order_sp` | 461/615 (75.0 %) | 1.06e-15 results, 1.05e-2 error estimates |
  | `cheb::eval_mode`, reduced `order_sp` | 357/369 (96.7 %) | — |
  | `linalg::qr` factorisation and least squares | ~~81/85 (95.3 %)~~ **85/85 (100 %) since the CORE-MATH `hypot`** (gh:#997, 2026-10-20) | ~~4.27e-16 factor, 4.94e-16 solution~~ 0 |
  | `linalg::lu_decomp` (**added 2026-10-20, after the declaration**, gh:#992) | 1637/1637 (100 %) | 0 |
  | `expint`, `gamma_inc` | see `gsl_expint.rs`, `gsl_gamma_inc.rs` | — |
  | `roots` (bracketing / polishing), `min`, `interp`, `ode` (RKF45) | 100 % — every iterate, value and error estimate | 0 |
  | `deriv` | 76/78 (97.4 %) | 3.27e-16 |
  | `integration` (6 Kronrod rules + QAG) | 27/28 (96.4 %) | 1.82e-16 |
  | `integration::qags` (**added 2026-09-28, after the declaration**, for `buangkok`'s plume shine) | 40/42 (95.2 %); statuses and iteration counts 21/21 | results 0; error estimates 1.43e-6 |
  | `fast_exp` / `fast_log` / `fast_pow` | 100 % vs ARM optimized-routines | 0 |
  | `hypot` / `hypotf` (**added 2026-10-20**, gh:#997; CORE-MATH port) | 100 % correctly rounded vs MPFR 4.2.2, 8 044 838 inputs | 0 |
  | `linalg::{cholesky, symmtd, eigen_symm, svd, eigen_nonsymm}` (**added 2026-10-20, after the declaration**, gh:#993) | 100 % vs GSL given PETIR's `hypot` (~~`reference-data/gsl/libm_shim.rs`~~ `petir_hypot_shim.rs` since gh:#997); Cholesky 100 % vs stock GSL for `n <= 24`; **since gh:#997, `symmtd`/`eigen_symm` and `svd` 100 % vs STOCK GSL, `eigen_nonsymm` 12 of 13 cases** | ~~stock GSL differs only through `hypot`~~ stock GSL differs only through glibc's own `hypot` misrounding (`eigen_nonsymm` `rand25`, 3.7e-15 of `max|lambda|`) and, for Cholesky above `n = 24`, GSL's Level-3 blocking |
  | `linalg::expm` (**added 2026-10-20**, gh:#993; GNU Octave `expm.m`, ~~balancing omitted~~ balancing ported gh:#998) | ~~127/220 vs Octave 11.3.0 without balancing~~ **128/220 vs stock Octave 11.3.0** | 3.2e-16 normwise; ~~1.1e-11 vs stock `expm` on a badly scaled matrix (the balancing)~~ **0 on the badly scaled matrix since gh:#998** |
  | `linalg::{dgebal, dgebak}` (**added 2026-10-20**, gh:#998; Reference-LAPACK 3.12.1) | 26 024/26 024 (100 %) vs Reference-LAPACK run | 0 |

  The declaration was made on the condition "if it agrees with GSL". It does.

### What the bar does NOT cover, and it matters

**Nothing here has been compared against a published benchmark.** Cross-code
agreement with GSL establishes that this is a faithful port of GSL; it does
*not* establish that GSL is right for your problem, and it is not validation
in the sense `VERIFICATION_AND_VALIDATION.md` uses. Do not describe any PETIR
result as validated.

**Both bookkeeping axes in `README.md` remain unsigned** (❌). Maturity and
bookkeeping sign-off are different things: the maintainer declared the former
on 2026-09-15 and described the latter as "almost" ready on the same day.
An assistant must not flip either axis — see the workspace `CLAUDE.md`.

**Evidence WAS uneven at the moment of declaration; it no longer is.**
Compiled-GSL references existed for `cheb`, `expint`, `gamma_inc` and
`linalg::qr`, while `roots`, `min`, `deriv`, `interp`, `integration` and `ode`
had only GSL's own assertions and analytical results. Those six were given
compiled references the same day
(`tests/gsl_numerics_code_to_code.rs`), and five of the seven surfaces came
back **bit-identical throughout** — every iterate of every root finder and
minimiser, every interpolated value, every RKF45 step and its error estimate.
The full table is in [`docs/verification-summary.md`](docs/verification-summary.md).

The ~~19~~ ~~18~~ 8 verbatim lifts (19 until 2026-12-14, gh:#2081; 18 until the ten chem-eng `transfer_fn` lifts became PETIR's own the same day, gh:#2082) are a separate lineage entirely (OpenFOAM via
`outram-foam-basic-lib`; ~~GNU Octave via `chem-eng`~~ the GNU Octave `transfer_fn` files are no longer lifts), pinned by
`tests/verbatim_provenance.rs` rather than by any GSL comparison.

### Why a consumer should reach for `real::Real` — a measured case

[`docs/why-petir-last-ulp-evidence.md`](docs/why-petir-last-ulp-evidence.md)
records the first demonstration on a real consumer that the "platform libms
disagree in the last ulp" claim has teeth. In `bedok`, seven `sinh`/`cosh`
calls reaching the system C library moved a nodal eigenvalue by **14.33 pcm**
between Linux and Windows — by changing the solve's convergence path, 211
iterations against 216 — and flipped three tests pinning a chaotic regime from
one garbage answer to another.

Two things in it are worth knowing before you port a consumer:

- **A `std` crate needs UFCS.** `use petir::real::Real;` plus `a.sinh()`
  compiles, runs, and silently keeps calling the platform libm, because
  `f64`'s inherent method wins. Write `Real::sinh(a)`. This is the same
  shadowing the `#[allow(unused_imports)]` note above describes, seen from the
  consumer's side, and there it is merely noisy — here it is a silent no-op.
- **The swap is not always a no-op.** It was bit-for-bit identical on the
  converged case and changed the answer where the solver was already chaotic.
  Expect to run the consumer's whole suite, not one test.

### What maturity obliges

The workspace rule "if it is too complex for Haiku, it is a bad API" now
binds this crate. The Rust half applies directly: any trait whose bound a
caller can plausibly fail should carry
`#[diagnostic::on_unimplemented]`. PETIR's public trait surface is small —
`real::Real` is the one callers name — so this is a bounded job rather than
the 65-trait audit `op-wiep` describes for the workspace.

Revising the bar is a maintainer decision; record it as a further dated entry
above and keep the superseded ones.

## Avoid writing macros (workspace rule, 2026-11-05)

Maintainer direction: macros make code harder to read and review. Do not
write new `macro_rules!` or proc macros in this crate; use functions,
generics, enums and plain `match` arms. Using std and dependency macros
(`vec!`, `format!`, derives) is fine. Full rule: root `CLAUDE.md`, "Avoid
writing macros".
