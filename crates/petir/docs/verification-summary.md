# PETIR verification summary

> **Status: verification, not validation.** Everything below establishes that
> PETIR computes what its upstreams compute. None of it compares PETIR against
> a published physical benchmark. Per
> [`VERIFICATION_AND_VALIDATION.md`](../../../VERIFICATION_AND_VALIDATION.md),
> verification asks "implemented correctly?" and validation asks "represents
> physical reality well enough?" — only the first is answered here.
>
> Generated for the record on 2026-09-15, the day the crate was declared
> mature. Numbers are measured, not estimated; each row names the test that
> produces it, and every test is runnable with `cargo test -p petir --release`.

## Method

Where a comparison says "code-to-code", it means the upstream library was
**compiled and executed**, and its output committed under
[`reference-data/gsl/`](../../../reference-data/gsl/) together with the C
driver that produced it, so the comparison can be regenerated rather than
trusted. GSL 2.8 was built from the vendored tree at commit
`cf180cd7fbd06039a577f9c9ff0b428784765ac1` with
`./configure --disable-shared --enable-static && make`, gcc `-O2`, glibc on
`x86_64-unknown-linux-gnu`.

"Bit-identical" counts values where the IEEE-754 bit patterns match exactly.
Where they do not, the worst *relative* difference is reported.

### Why iterate sequences rather than converged answers

For the iterative routines the reference records **every iterate**, not the
final result. Any correct bisection converges to the same root, and so does any
correct Brent — comparing final answers would pass against a port of a
different algorithm, or against one that had silently substituted a better
method. The trajectory is what identifies the algorithm actually implemented.

The ODE comparison follows the same principle by checking the **per-step error
estimate** alongside the state: two integrators can agree on `y` and disagree
entirely on `yerr`, and `yerr` is what a step controller acts on.

## Results against GSL 2.8, compiled and run

| surface | values | bit-identical | worst relative difference | test |
|---|---|---|---|---|
| `roots`, bracketing (bisection, false position, Brent) | 270 | 270 (100.0%) | 0 | `gsl_numerics_code_to_code.rs` |
| `roots`, polishing (Newton, secant, Steffenson) | 33 | 33 (100.0%) | 0 | `gsl_numerics_code_to_code.rs` |
| `min` (golden section, Brent) | 150 | 150 (100.0%) | 0 | `gsl_numerics_code_to_code.rs` |
| `interp` (linear, natural cubic spline) | 244 | 244 (100.0%) | 0 | `gsl_numerics_code_to_code.rs` |
| `interp::eval_integ` (linear, natural cubic spline; added 2026-10-20, gh:#989) | 566 | 566 (100.0%) | 0; all 10 GSL `EDOM` rows refused as `Domain` | `gsl_interp_integ_code_to_code.rs` |
| `ode` (RKF45, state and error estimate) | 120 | 120 (100.0%) | 0 | `gsl_numerics_code_to_code.rs` |
| `deriv` (central, forward, backward) | 78 | 76 (97.4%) | 3.27e-16 | `gsl_numerics_code_to_code.rs` |
| `integration` (6 Kronrod rules + QAG) | 28 | 27 (96.4%) | 1.82e-16 | `gsl_numerics_code_to_code.rs` |
| `integration::qags` (added 2026-09-28; 21 cases, every exit but `GSL_EFAILED`) | 42 | 40 (95.2%) | results 0; error estimates 1.43e-6 (a libm `pow` ulp amplified by `errsum` cancellation, reproduced by perturbing GSL itself) | `gsl_qags_code_to_code.rs` |
| `linalg::qr` (factorisation, `tau`, least squares) | 85 | ~~81 (95.3%)~~ **85 (100.0%)** since the CORE-MATH `hypot` (2026-10-20, gh:#997) | ~~4.27e-16~~ **0** (solution and residual 0 too) | `gsl_qr_code_to_code.rs` |
| `linalg::lu_decomp` (added 2026-10-20, gh:#992; factor, permutation, status, solve; 9 cases incl. a 30x30 through GSL's Level-3 path) | 1637 | 1637 (100.0%) | 0 | `gsl_lu_code_to_code.rs` |
| `linalg::cholesky` (added 2026-10-20, gh:#993; factor, solve, inverse; `n <= 24`, GSL's Level-2 range) | 1411 | 1411 (100.0%) | 0 | `gsl_cholesky_code_to_code.rs` |
| `linalg::cholesky`, 30x30 vs stock GSL (which blocks at Level 3 above `n = 24`; PETIR does not, a documented deviation) | 1830 | 741 (40.5%) | 1.39e-12 per entry (a near-cancelling inverse entry); normwise 3.8e-16 | `gsl_cholesky_code_to_code.rs` |
| `linalg::cholesky`, all six cases vs GSL rebuilt with its Level-3 recursion off (`level2_rebuild.sh`) | 3241 | 3241 (100.0%) | 0 | `gsl_cholesky_code_to_code.rs` |
| `linalg::{symmtd, eigen_symm}` (added 2026-10-20, gh:#993; decomposition, `Q`, eigenvalues and eigenvectors, unordered and sorted, nine cases) vs ~~GSL linked with the `libm` crate's `hypot`~~ **stock GSL** (since gh:#997; GSL linked with PETIR's `hypot` writes the same file byte for byte) | 6091 | 6091 (100.0%) | 0 | `gsl_eigen_symm_code_to_code.rs` |
| `linalg::svd` (added 2026-10-20, gh:#993; `U`, `S`, `V`, solve; twelve cases reaching every branch of `svdstep.c`) vs ~~GSL linked with the `libm` crate's `hypot`~~ **stock GSL** (since gh:#997, as above) | 1428 | 1428 (100.0%) | 0 | `gsl_svd_code_to_code.rs` |
| `linalg::svd` vs stock GSL (glibc `hypot`) | 57 singular values | ~~27 (47.4%)~~ **57 (100.0%)** since gh:#997 | ~~singular values 1.12e-15 normwise; vectors within 0.22 of their gap-scaled bound~~ **0** | `gsl_svd_code_to_code.rs` |
| `linalg::{hessenberg, balance_matrix, eigen_nonsymm}` (added 2026-10-20, gh:#993; thirteen cases, balanced and not, complex pairs, exceptional shifts, split deflation) vs GSL linked with ~~the `libm` crate's `hypot`~~ **PETIR's CORE-MATH `hypot`** (gh:#997; `eigen-nonsymm-gsl-2.8-petir-hypot-reference.txt`) | 2419 | 2419 (100.0%) | 0 | `gsl_eigen_nonsymm_code_to_code.rs` |
| `linalg::eigen_nonsymm` vs stock GSL (glibc `hypot`) | 320 eigenvalue components | ~~104 (32.5%)~~ **236 (73.8%)** in order since gh:#997; twelve of thirteen cases bit-identical | ~~4.54e-13 of `max|lambda|` as a multiset (Frank 8)~~ **3.73e-15** (`rand25`, where glibc 2.44 misrounds five `hypot` calls; see below) | `gsl_eigen_nonsymm_code_to_code.rs` |
| `linalg::eigen_symm` vs stock GSL (glibc `hypot`): sorted eigenpairs | 87 eigenvalues unordered | ~~37 (42.5%)~~ **87 (100.0%)** unordered since gh:#997 | ~~sorted eigenvalues 1.73e-15 normwise; eigenvectors within 0.55 of their gap-scaled perturbation bound~~ **0** | `gsl_eigen_symm_code_to_code.rs` |
| `cheb::eval_mode`, reduced order | 369 | 357 (96.7%) | — | `gsl_cheb_mode_code_to_code.rs` |
| `cheb::eval_mode`, default order | 615 | 461 (75.0%) | 1.06e-15 results | `gsl_cheb_mode_code_to_code.rs` |
| `cheb` pipeline (`init`/`eval`/`deriv`/`integ`) | 6114 | 4707 (77.0%) | — | `gsl_code_to_code.rs` |
| `linalg::solve_symm_tridiag` (added 2026-11-10, gh:#1338; GSL `gsl_linalg_solve_symm_tridiag`, n = 3, 5, 10, 50, 200, a near-singular n = 10 and a zero pivot; nonsymmetric and cyclic GSL routines are not ported) | 278 | 278 (100.0%) | 0; zero-pivot case agrees on the error | `gsl_tridiag_code_to_code.rs` |
| `poly::eval` (`gsl_poly_eval`; degrees 0, 4, 19) | 18 | 18 (100.0%) | 0 | `gsl_poly_code_to_code.rs` |
| `poly::DividedDifference::new` (`gsl_poly_dd_init`; 2 to 11 nodes, one shuffled) | 30 | 30 (100.0%) | 0 | `gsl_poly_code_to_code.rs` |
| `poly::DividedDifference::eval` (`gsl_poly_dd_eval`) | 23 | 23 (100.0%) | 0 | `gsl_poly_code_to_code.rs` |
| `poly::DividedDifference::to_taylor` (`gsl_poly_dd_taylor`; a different algorithm in PETIR, bit-identical on these inputs) | 56 | 56 (100.0%) | 0 | `gsl_poly_code_to_code.rs` |
| `poly::eval_derivs` (`gsl_poly_eval_derivs`; `lenres` below, equal and above `lenc`) | 70 | 56 (80.0%) | 3 ulp, 5.8e-16 relative (round-off from GSL's scale-after-Horner order versus PETIR's scale-the-coefficients order) | `gsl_poly_code_to_code.rs` |
| `multiroots::fdjacobian` (added 2026-11-10, gh:#1338; GSL `gsl_multiroot_fdjacobian` on `multiroots/test_funcs.c`: Rosenbrock, Roth, Powell badly scaled, Brown, Powell singular, Wood, Helical, 56 Jacobians at 4 scales x 2 `epsrel`, plus 2 `GSL_ESING` cases; `x`, `f`, `J` and status) | 678 | 678 (100.0%) | 0 | `gsl_multiroots_code_to_code.rs` |
| `multiroots`, a whole `dnewton` solve re-composed from petir's `fdjacobian` + LU vs GSL's `gsl_multiroot_fsolver_dnewton` (6 problems x 15 iterations; `x`, `f`, `dx`; the 12-line step is test-local) | 765 | 765 (100.0%) | 0 | `gsl_multiroots_code_to_code.rs` |
| `multiroots` solvers `dnewton`, `hybrid(s)`, `hybridj(s)`, `newton`, `gnewton`, `broyden` | -- | not ported | -- | -- |
| `ode::implicit::backward_euler_step` vs `rk1imp_apply`'s single step (file-static `y_onestep`; stiff linear, Van der Pol, Robertson; fixed steps, 3 tolerance sets; 3 GSL Newton failures reproduced at the same step) (added 2026-11-10, gh:#1338) | 514 | 514 (100.0%) | 0 | `gsl_ode_implicit_code_to_code.rs` |
| `ode::implicit::bdf2_step` vs GSL `modnewton1` + `rksubs` with `A = 1/coefft` (no GSL BDF2; checks the Newton composition, not the coefficients; 4 failures matched) | 404 | 404 (100.0%) | 0 | `gsl_ode_implicit_code_to_code.rs` |
| `ode::implicit::solve_*` whole stiff solves vs GSL trajectory | 160 | 96 (h = 0.5, exact grid: 80/80; h = 0.01: 16/80) | 1.4e-14 at h = 0.01 (grid rounding of `t_{k+1} - t_k`, not the algorithm) | `gsl_ode_implicit_code_to_code.rs` |
| `ode::implicit`: step doubling, error estimate `yerr`, `rk2imp`/`rk4imp`/`bsimp`/`msbdf` | -- | not ported (by design for the first two; `implicit.rs` docs) | -- | -- |
| complex poly eval, `gsl_poly_dd_hermite_init` | — | not ported | — | — |

### Not GSL: `ssprk` against PyClaw (added 2026-10-16)

| surface | values | bit-identical | worst relative difference | test |
|---|---|---|---|---|
| `ssprk` (SSP22, SSP33, SSP104; 40 steps, `dt = 2^-4` and `0.03`) vs PyClaw `f522337e` `SharpClawSolver.step` under NumPy 2.4.6 | 96 | 96 (100.0%) | 0 | `ssprk_vs_pyclaw.rs` |

Where agreement is not exact it is at the last ulp. ~~PETIR reaches its BLAS-1
kernels through `petir::linalg::blas1` rather than GSL's CBLAS; the two were
checked to be the same recurrences with the same association, but they are not
the same object code, and that is enough to move a last bit.~~ **CORRECTED
2026-10-20 (gh:#993)** for `linalg::qr`: the cause there is `hypot`, not the
BLAS-1 kernels. Relinking the QR driver with the `libm` crate's `hypot`
(the one PETIR calls; `reference-data/gsl/libm_shim.rs`) makes all 85 values
and every solution and residual entry bit-identical
(`gsl_qr_code_to_code.rs::the_port_matches_gsl_with_the_same_hypot_bit_for_bit`).
The same isolation makes the symmetric eigensolver bit-identical throughout
(below). The other surfaces' last-ulp differences are *not re-checked* this
way.

**UPDATED 2026-10-20 (gh:#997): PETIR's `hypot` is now CORE-MATH's correctly
rounded one** (`src/hypot.rs`; verified against MPFR on 8.04 million inputs
with zero misroundings, `tests/hypot_correct_rounding.rs`). Against STOCK
GSL, `linalg::qr`, `svd` and `eigen_symm` are now bit-identical on every value
(GSL relinked with PETIR's `hypot`, `reference-data/gsl/petir_hypot_shim.rs`,
writes byte-identical files). `eigen_nonsymm` is bit-identical to stock on
twelve of thirteen cases; on `rand25` the remaining difference is
**glibc's**: glibc 2.44's `hypot` is not correctly rounded, and returns one
ulp off on five distinct inputs that case reaches (each checked against
MPFR). The gh:#993 premise "glibc's `hypot` is correctly rounded" was wrong;
the same MPFR sweep finds glibc 2.44 misrounding 23 per million uniform
binary64 inputs and 6884 of CORE-MATH's 33174 worst cases.

| `hypot` itself (gh:#997) | inputs | correctly rounded | test |
|---|---|---|---|
| PETIR `hypot` (f64), CORE-MATH port | 4 035 478 | 4 035 478 (100%) | `hypot_correct_rounding.rs` |
| PETIR `hypotf` (f32), CORE-MATH port | 4 009 360 | 4 009 360 (100%) | `hypot_correct_rounding.rs` |
| glibc 2.44 `hypot` (for comparison) | 4 035 478 | 4 027 036 | driver summary |
| `libm` crate 0.2.16 `hypot` (PETIR's before gh:#997) | 4 035 478 | 3 878 304 | driver summary |

**Workspace consumers re-run (2026-10-20, `--release --lib --tests`, 2 threads).**
Every crate reaching `r_hypot` / `Real::hypot`:
- Passed in full: `chem-eng` 32, `kovan-common` 345, `outram-foam-basic-lib` 553,
  `outram-park-fork-coolprop` 324, `tampines-steam-tables` 1085.
- Passed, run as subsets: `outram-mc-libs` lib plus the three tests that reach
  it, 499; `kovan` digitiser 131; digital-twin-engine `excursion` 13.
- Failed, but not because of this change: `changi` (7 failures, all in the
  FLEXPART code-to-code tests; ~~still failing~~ **CORRECTED 2026-11-13
  (gh:#1428):** all 7 pass at the current tree, 295 of 295 tests in `changi`
  (`--release --lib --tests`). They were `cxy2ll`, `cg2cxy`, `outgrid_init.cell`,
  `outgrid_init_nest.cell`, `cbl`, `clustering` and the evaluation half of
  `calcpar_inputs_identical_in_both_builds`; the same day's commits
  `db1335541` and `11a678aed` closed them by moving the gates (derived bounds,
  and the maintainer's "less than 1e-10"), not by a code change. The cause was
  the PETIR libm, gh:#985, and the `nee_soon` claim below was not re-run) and `nee_soon` lib
  (`the_default_design_builds_the_geometry_unchanged`, 43 452 cells against a
  pinned 43 445). Both fail identically with the `hypot` routes pointed back
  at `libm` (A/B, same tree), so the cause predates gh:#997.

No test result moved with `hypot`.

**One entry needs its own note.** `cheb::eval_mode`'s error *estimate* differs
by up to 1.05e-2 where its result differs by 1.06e-15. Upstream's estimate is
`|c[order]| + sum|c[i]| * DBL_EPSILON`, dominated by the coefficient whose true
value is nearest zero and therefore the most exposed to rounding in the
transform that produced it. The two implementations disagree by ~1% about a
quantity that is itself 1.7e-15. That is a property of the estimator, not of
the evaluation.

## Results against other upstreams

| surface | upstream | agreement | test |
|---|---|---|---|
| `linalg::expm` (added 2026-10-20, gh:#993; ~~balancing step skipped, a documented deviation~~ balancing ported through `DGEBAL`, gh:#998) | GNU Octave 11.3.0 `expm.m`, run | ~~vs `expm.m` with balancing removed: worst 3.2e-16 normwise, 127/220 bit-identical; vs stock `expm`: identical to that except a badly scaled 3x3, 1.1e-11 (the balancing).~~ **Since gh:#998, vs stock `expm`: worst 3.2e-16 normwise (`dense6`), 128/220 bit-identical; the badly scaled 3x3 1.1e-11 -> 0, `chain4` 1.7e-18 -> 0.** vs PETIR's CRAM48 on a decay chain: 6.8e-16 | `octave_expm_code_to_code.rs` |
| `linalg::{dgebal, dgebak}` (added 2026-10-20, gh:#998; every `JOB`, both `SIDE`s, 68 cases incl. Octave's `expm` inputs, safe-range and subnormal entries, sparse permutation patterns) | Reference-LAPACK 3.12.1 + reference BLAS, run (system library, checked byte-identical to the v3.12.1 sources compiled with gfortran) | **26 024/26 024 bit-identical** | `lapack_gebal_code_to_code.rs` |
| `fast_exp`, `fast_log`, `fast_pow` | ARM optimized-routines | **100% bit-identical** | `fast_*_vs_arm_optimized_routines.rs` |
| `rng::lcg` (`prn`, `future_seed`, `init_seed`; the `future_prn` and `advance_prn_seed` compositions; added 2026-11-10, gh:#1338) | OpenMC `random_lcg.cpp`, commit `8f79d9d0` (MIT), compiled unmodified | **every value bit-identical**: 3000 draws, 24 `future_seed`, 56 `init_seed`, 32 particle-stream values, 16 stride-walk starts, 6 full-stream digests (10^6 draws each); worst difference 0. `init_particle_seeds` not ported, not compared | `lcg_vs_openmc_code_to_code.rs`; methodology in `verification_and_validation/upstream_openmc_lcg/README.md` |
| the ~~19~~ ~~18~~ 8 verbatim lifts (`linalg/square_matrix.rs` became the only copy on 2026-12-14, gh:#2081; the ten chem-eng `transfer_fn/` files the same day, gh:#2082) | `outram-foam-basic-lib` (OpenFOAM); ~~`chem-eng` (GNU Octave)~~ none from chem-eng since gh:#2082 | byte-identical after documented `std`→`core` substitutions, ~~0 allowed deviations on 17 of 19~~ allowed deviations as listed in `LIFTS` (Not re-checked in this edit) | `verbatim_provenance.rs` |
| `specfunc` (23 ported families, 86 238 values) vs GSL 2.8 compiled and run (added 2026-11-10, gh:#1338) | GSL 2.8 `gsl_sf_*_e`, `reference-data/gsl/specfunc-gsl-2.8-reference.txt` | **79 642/86 238 bit-identical (92.35 %)**, all < 1e-8 except rows inside GSL's own `err` (airy x < -1e8, `ci` x > 1e10: GSL's own `sin`/`cos` lose accuracy) and `ln_beta`/`beta`, gamma near negative integers (gh:#1420, gh:#1419, tests ignored); ellint 26 000/26 000; one port defect fixed (`synchrotron` `pow_int`); libm isolated with `petir_libm_shim.rs`; 24 tests pass, 2 ignored | `gsl_specfunc_code_to_code.rs` |
| `specfunc::inc_gamma` vs `gamma_inc` | two independent lineages within PETIR | agree to 4.82e-10 | `incomplete_gamma_cross_check.rs` |
| `poly::quartic` | the `roots` crate 0.0.8 (Mikhail Vorotilov, BSD-2-Clause) | upstream's own assertions replayed and passing; worst scaled residual **3.655e-18** over 7 quartics | `poly::quartic::tests` |
| `poly::companion` | the `roots` crate 0.0.8 **compiled and run** | **100 % bit-identical** — all 71 real roots, worst difference exactly 0 | `roots_companion_code_to_code.rs` |
| `poly::dense` orthogonal families | published coefficient tables | **exact** for Legendre, Chebyshev T/U, Hermite, Bessel through degree 4 | `poly::dense::tests` |
| `poly::dense` Legendre orthogonality | the analytical result `int P_i P_j = 2 delta_ij/(2n+1)` | off-diagonal **2.220e-16**; diagonal 0 at `n<=2` rising to **1.455e-11** at `n=10` | `poly::dense::tests` |
| `poly::dense::lagrange` vs `poly::eval::DividedDifference` | two independent interpolations, `peroxide` and GSL | agree to **8.882e-16** | `poly::dense::tests` |
| `legendre` roots vs `poly::companion` | two ports of two unrelated upstreams composed | Gauss-Legendre nodes to **1.110e-16** | `poly::dense::tests` |
| `integration::gauss_legendre` tables | Bonnet's recurrence, independent of the table | **0 bad entries of 928** after correcting 3 wrong upstream nodes; worst node movement 5.551e-16 | `gauss_legendre_table_audit.rs` |
| `integration::gauss_legendre` rule | the analytical degree-of-exactness property | exact to degree `2n-1` to **7.216e-15**, and confirmed NOT exact at `2n` | `integration::gauss_legendre::tests` |
| `gauss_legendre` vs `integration::kronrod` | `peroxide` vs QUADPACK/GSL, on polynomials both integrate exactly | agree to **1.266e-15** | `integration::gauss_legendre::tests` |
| `poly::quartic::roots_cubic` vs `poly::cubic_eqn` | two independent closed-form cubics, from `roots` and from OpenFOAM | agree to **1.554e-15** over 5 cubics | `poly::quartic::tests` |

## Deviations from upstream, deliberate and pinned

These were found by the comparisons above rather than by reading, which is
the argument for doing them.

1. **The secant solver refuses to divide by zero.** Once an iterate lands on
   the root exactly, the update's denominator vanishes; GSL divides anyway and
   repeats the iterate indefinitely, while PETIR returns
   `PetirError::ZeroDivide`. Pinned by asserting that every iterate PETIR
   produces matches GSL's *and* that it stops only after reaching the root.

2. **`ode::rk4_step` is not `gsl_odeiv2_step_rk4`.** GSL's public stepper
   step-doubles — one full step, two half-steps, their difference as an error
   estimate. PETIR ports the private `rk4_step` helper underneath it, a single
   classical step. Measured difference 1.27e-7 over 20 steps at `h = 0.05`,
   which is the `O(h^5)` the step-doubling explains. The test asserts the gap
   is *present* and of that size, so the explanation is measured rather than
   asserted.

3. **`linalg::tridiag` guards a 1x1 system.** GSL reads one past the end of an
   empty `offdiag` array — undefined behaviour in C that happens to be
   harmless because the value is never used. PETIR returns directly instead.

4. **Errors are returned, never fatal.** GSL's default error handler calls
   `abort()`. PETIR has no handler and no abort; every fallible operation
   returns `petir::Result`.

## What is NOT covered

- **The quartic has no reference-code comparison**, because there is nothing to
  compare it against: GSL's `poly/` carries `solve_quadratic.c` and
  `solve_cubic.c` and stops there, solving higher degrees numerically by
  balanced QR on the companion matrix (`zsolve.c`) instead. Its evidence is
  therefore upstream's own test assertions, a residual check, and cross-code
  agreement between the two independent cubics PETIR now carries — not the
  compiled-binary comparison the GSL surfaces above have.

- **`poly::companion` is bit-identical to upstream, which is not the same as
  being accurate.** The comparison establishes a faithful port, nothing more.
  Its own root errors grow from 3.9e-14 at degree 4 to 2.1e-9 at degree 10 —
  companion-matrix conditioning — and a double root is located only to about
  `sqrt(eps)`. Prefer `poly::quartic` wherever the degree allows.

- **Gauss-Legendre and Newton-Cotes give no error estimate and do not adapt.**
  They are not replacements for `qag`. Newton-Cotes additionally **diverges**
  on equally-spaced high-order interpolation — measured on Runge's function,
  the error grows to 5.9 at `n = 20` against an integral of 0.549. Use
  `n <= 8` or use Gauss-Legendre.

- **The Gauss-Legendre tables stop at order 30**, with no computed fallback
  above it, and carry 15 significant figures rather than 17.

- **`poly::dense`'s orthogonal families have no reference-code comparison
  either**, and their high-degree coefficients are not trustworthy. The
  Legendre orthogonality diagonal loses about one digit per two degrees
  (table above), which is inherent to holding coefficients that grow as `4^n`
  in `f64`. The exact agreement with published tables covers degree 4 and
  below only.

- **No published-benchmark comparison.** Nothing here is validation.
- **Six modules are ported from GSL but exercise only part of its surface** —
  ~~QAGS and~~ (QAGS ported 2026-09-28) the infinite-range and weighted quadrature variants, ~~implicit and
  stiff ODE methods~~ GSL's adaptive stiff ODE steppers (`msbdf`, `bsimp`,
  `rk2imp`/`rk4imp`; **CORRECTED 2026-11-01**: fixed-grid backward Euler and
  BDF2 now exist in `ode::implicit`, gh:#1065, V&V in
  `verification_and_validation/implicit_ode_and_jfnk.md`), Akima/Steffen/periodic splines, general-degree complex
  polynomial roots, and rank-deficient (column-pivoted) least squares are all
  absent. Each is tracked as an issue rather than stubbed.
- **Adaptive Chebyshev degree selection** is absent because GSL does not have
  it to port: `gsl_cheb_alloc` sets `order_sp = order` and upstream's own
  header says the reduced order is "specific to the approximated function" and
  leaves it to the caller.
- **Both bookkeeping axes in the README remain unsigned** by the maintainer.
- **Allocation failure and `usize` overflow in debug builds** are not covered
  by the no-panic gates; the gates' own documentation says so.

## Reproducing

```sh
cargo test  --release -p petir                      # 532 tests, 31 suites
cargo build --release -p petir --target thumbv7em-none-eabihf
cargo build --release -p petir --target wasm32-unknown-unknown
cargo check --release -p petir --all-targets --target aarch64-linux-android
cargo build --release -p petir --no-default-features
```

~~346 tests, 26 suites~~ **CORRECTED 2026-09-19** — measured 532 across 31
suites (97 of them doctests) after the Bessel, digamma and zeta ports and
their WGSL kernels landed. Every command above now carries `--release`, per
the workspace rule that everything builds in release and nothing in dev.

Regenerating the GSL references needs the vendored clone and a C compiler; each
file's recipe is in [`reference-data/gsl/README.md`](../../../reference-data/gsl/README.md).
