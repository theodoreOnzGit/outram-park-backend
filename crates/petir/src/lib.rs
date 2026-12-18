// PETIR — Polynomials, Equations, Transforms, Integration, Roots.
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.
// GPL-3.0-only. Contains work derived from the GNU Scientific Library
// (GPL-3.0-or-later); see NOTICE for provenance and per-file attribution.

#![no_std]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

//! **PETIR** — **P**olynomials, **E**quations, **T**ransforms, **I**ntegration
//! and **R**oots: the workspace's core numerics library.
//!
//! <!-- vv-unverified-banner -->
//! > ⚠️ **Unverified until validated.** All code in this workspace is
//! > **unverified and untrusted** unless a specific verification & validation
//! > (V&V) case demonstrates otherwise. Not for nuclear facility operation,
//! > reactor control, safety-critical, or licensing decisions.
//!
//! # What this crate is, and what it refuses to be
//!
//! Every numerical routine here is **ported from an upstream library that has
//! its own test suite**, never written from a textbook formula. That is the
//! governing constraint of the crate (`bn:op-chyp` decision 2), and it is a
//! provenance argument rather than a stylistic one: a kernel written from a
//! formula has no lineage and no reference suite, so a reviewer has nothing to
//! diff it against. A port can be opened next to its upstream file and read
//! line for line, and it inherits that upstream's V&V.
//!
//! The primary source is the **GNU Scientific Library** (GPL-3.0-or-later,
//! verified from its per-file headers — see `NOTICE`). SLATEC (public domain)
//! is used where GSL lacks a routine. Two in-workspace upstreams also feed it:
//! `outram-foam-basic-lib` (whose dense-matrix, polynomial and
//! special-function kernels are lifted **verbatim**, so they still diff clean
//! against their source) and
//! `chem-eng-real-time-process-control-simulator` (the transfer-function
//! blocks, themselves ported from the GNU Octave control package).
//!
//! ## Every routine declares its lineage
//!
//! Because the constraint above is only meaningful if it is checkable, each
//! module says which of three categories it falls in, and a reader should know
//! the difference:
//!
//! | Lineage | Meaning | Example |
//! |---|---|---|
//! | **Ported** | Read from a vendored upstream source at a recorded commit, with the upstream file and line named | [`specfunc::ln_gamma`] from GSL `specfunc/gamma.c` |
//! | **Lifted verbatim** | Copied byte-for-byte from an in-workspace crate, with only mechanical `std` → `core`/`alloc` edits, each one listed in the file's PROVENANCE block | [`linalg::SquareMatrix`], all of [`poly`]'s closed-form root finders |
//! | **Delegated** | Forwarded to a dependency that already implements it to a known standard | [`specfunc::erf`], which forwards to `libm`'s fdlibm |
//!
//! A routine in none of those categories does not belong in this crate.
//!
//! # `no_std`
//!
//! This is the workspace's first `no_std` crate, for portability: embedded,
//! wasm, Android. It is `#![no_std]` unconditionally — there is no `std`
//! feature to turn on, because a numerical kernel that only sometimes builds
//! for a microcontroller is one refactor away from not building for one at
//! all. Verified by building for `thumbv7em-none-eabihf` (bare-metal
//! Cortex-M4F) and `wasm32-unknown-unknown`, neither of which has a `std` to
//! fall back on.
//!
//! Consequences that are load-bearing rather than incidental:
//!
//! - **`alloc` is required.** GSL's `gsl_cheb_alloc` sizes its coefficient
//!   array at runtime, and adaptive degree selection is meaningless without a
//!   heap. A const-generic fixed-degree variant may appear later behind a
//!   feature, but is not the primary API.
//! - **`libm` supplies the transcendentals**, which are `std`-only — see
//!   [`real::Real`] for the shim that restores method syntax so ported bodies
//!   need no rewriting. One fixed implementation also means results are
//!   **bit-identical across platforms**, where `std` dispatches to whatever the
//!   system C library ships and those differ in the last ulp.
//! - **Errors are returned, never fatal.** GSL's `gsl_error` calls an
//!   installed handler that aborts the process by default; see [`PetirError`].
//! - **Callbacks are generic `F: Fn(f64) -> f64`**, not `dyn Fn` — GSL's
//!   `gsl_function` is a C function pointer plus a `void*` params block, and
//!   the generic bound is both the natural Rust equivalent and what the
//!   workspace's no-trait-objects rule wants.
//!
//! # Units: bare `f64`, with one deliberate exception
//!
//! The numerics are **dimensionless**. [`linalg`], [`poly`], [`specfunc`] and
//! everything that follows them take and return bare `f64`, per the epic's
//! settled decision — `uom` belongs at the physics crates' API boundaries, not
//! inside a Chebyshev evaluator.
//!
//! The exception is [`transfer_fn`], where units are genuinely load-bearing: a
//! sample time *is* a [`Time`](uom::si::f64::Time) and a dimensionless signal
//! *is* a [`Ratio`](uom::si::f64::Ratio) in the `chem-eng` blocks being ported,
//! and stripping them would be a regression against the source rather than a
//! simplification. It sits behind the default-on `transfer-fn` feature, so a
//! caller who wants only the numerics — `njoy-outram-park-fork` and `raffles`
//! are the motivating cases, both explicitly dependency-lean — gets no `uom` in
//! their dependency graph at all.
//!
//! Note that even there, **polynomial coefficients stay bare `f64`**. The
//! coefficient of `s^k` carries units of `s^k`, so they differ term by term and
//! no single `uom` quantity can type a coefficient vector; forcing one would
//! misstate the physics rather than protect it.
//!
//! # Two upstreams, two conventions — read this before mixing them
//!
//! GSL and Octave disagree about polynomial coefficient order: GSL writes them
//! **ascending** (`c[0]` is the constant term), Octave **descending** (`c[0]`
//! multiplies the highest power). PETIR keeps *both*, each in its own
//! namespace, rather than picking a winner — a ported GSL routine and a ported
//! `.m` routine should each read like its source, or the port stops being
//! checkable. Every function that takes coefficients says which order it means.
//! Reversing them silently reverses the polynomial, so this is the one place in
//! the crate where a careless call compiles and is wrong.
//!
//! # What is here today
//!
//! | Module | Lineage | Covers |
//! |---|---|---|
//! | [`cheb`] | ported | The whole of GSL's `cheb/`: interpolation at the Chebyshev nodes, least-squares fitting at arbitrary points, evaluation with error estimate and by precision mode, exact derivative and integral |
//! | [`cheb_slice`] | ported | Adapter between GSL's and `tampines`' Chebyshev coefficient conventions, plus 2-D tensor-product evaluators |
//! | [`expint`] | ported | Exponential integral `E_1` and its scaled form |
//! | [`gamma_inc`] | ported | Regularised lower incomplete gamma, GSL's branch structure (see also the OpenFOAM-lifted `specfunc::inc_gamma`) |
//! | [`depletion`] | ported (OpenMC, not GSL) | OpenMC's eight depletion time integrators, IPF CRAM and the dense burnup matrix; CRAM and the matrix moved here from `outram-mc-libs` 2026-10-17 |
//! | [`deriv`] | ported | Numerical differentiation: central, forward and backward rules with automatic step refinement and an error estimate |
//! | [`integration`] | ported | Adaptive Gauss-Kronrod quadrature (QUADPACK): six rules, `qag` adaptive driver, extrapolating `qags`, `qagi`/`qagiu`/`qagil` for infinite ranges, `qagp` (break points), `qawc` (Cauchy principal value), `qaws` (algebraic-logarithmic weights), non-adaptive `qng`, Romberg, and fixed-order Gauss-Legendre (`glfixed`) (gh:#1340); round 3 (2026-11-17): `qawo`/`qawf` (oscillatory, Fourier), `cquad`, and the nine IQPACK fixed-order types (`FixedWorkspace`) |
//! | [`interp`] | ported | Interpolation of tabulated data: linear and natural cubic spline, with derivatives |
//! | [`interp2d`] | ported | Bilinear and bicubic interpolation on a rectangular grid with first and second partial derivatives (gh:#1341) |
//! | [`interp_cspline_poly`] | ported | Periodic cubic spline and the single interpolating polynomial, with first and second derivative and integral (gh:#1341) |
//! | [`interp_piecewise`] | ported | Steffen (monotone), Akima and periodic Akima interpolation with first and second derivative and integral (gh:#1341) |
//! | [`interp_egs`] | ported (EGSnrc, not GSL; AGPL-3.0-or-later) | EGSnrc's `EGS_Interpolator`: precomputed linear interpolation on uniform bins, from a table, a function, existing coefficients, or adaptively; out-of-range clamped (gh:#1289) |
//! | [`linalg`] | lifted + ported | Dense `n x n` Crout LU, determinant, log-determinant, inverse, level-1 BLAS, symmetric tridiagonal, and rectangular Householder QR with a least-squares solve |
//! | [`min`] | ported | One-dimensional minimisation over a bracketing triple: golden section and Brent |
//! | [`ode`] | ported | Initial-value ODE integration: RK4, embedded RKF45, and an adaptive driver; implicit backward Euler and BDF2 with a modified-Newton inner solve ([`ode::implicit`], GSL `modnewton1`/`rk1imp` + OpenFOAM `backwardDdtScheme` coefficients, gh:#1065) |
//! | [`multiroots`] | ported | GSL's forward-difference Jacobian `gsl_multiroot_fdjacobian` (the multiroot solvers themselves are not ported) |
//! | [`newton_krylov`] | ported (workspace `gmres_op` and pflotran driver, PETSc `MatMult_MFFD`/`SNESConvergedDefault`; not GSL) | Jacobian-free Newton–Krylov: finite-difference `J v`, restarted GMRES, optional dense-LU right preconditioning, absolute/relative/step tests (gh:#1066) |
//! | [`poly`] | lifted + ported | Horner evaluation and derivatives, Newton divided differences, exact linear/quadratic/cubic roots |
//! | [`specfunc`] | ported + lifted + delegated | Error-function family incl. the scaled `erfcx`, gamma family with GSL's Padé branches, incomplete gamma and its inverse |
//! | [`transfer_fn`] | ported | Continuous and discrete SISO transfer functions, `c2d`/`d2c` (GNU Octave control package, via `chem-eng`) |
//! | [`roots`] | ported | Bracketing (bisection, false position, Brent) and derivative-based (Newton, secant, Steffenson) one-dimensional root finders, with GSL's three convergence tests |
//! | [`fast_exp`], [`fast_log`], [`fast_pow`] | ported | ARM optimized-routines `exp`, `log`, `pow` — bit-identical to upstream |
//! | [`real`] | — | The `no_std` float-math shim |
//! | [`rng`] | ported (OpenMC, not GSL) | OpenMC's 64-bit LCG with PCG output permutation and O(log n) jump-ahead; moved here from `outram-mc-libs` 2026-10-02 |
//! | [`rng`] (`ChaCha8Rng`, `Uniform`, `Normal`) | ported (`rand` 0.10.3 / `rand_distr` 0.6.0 / `chacha20` 0.10.2, not GSL) | the `rand` pieces `boon-lay`'s RustBCA copy uses, bit-identical to those crates (gh:#995, 2026-10-20; `tests/rng_vs_rand.rs`) |
//! | [`scalar`] | lifted | Guard constants and machine epsilons |
//!
//! The epic's original scope is now COVERED. What remains are deliberate
//! subsets rather than gaps, and each is named where it matters: the
//! ~~infinite-range~~ (**CORRECTED 2026-11-13, gh:#1340:** `qagi`, `qagiu`, `qagil` are ported) and weighted quadrature variants ([`integration`]; QAGS was
//! ported 2026-09-28), ~~implicit
//! and stiff ODE methods ([`ode`])~~ (**CORRECTED 2026-11-01**: backward
//! Euler and BDF2 are now in [`ode::implicit`], gh:#1065; GSL's adaptive
//! stiff steppers `msbdf`, `bsimp`, `rk2imp`/`rk4imp` remain unported), ~~Akima and Steffen interpolation~~ **CORRECTED 2026-11-13 (gh:#1341):** Steffen and Akima (plain and periodic) are in [`interp_piecewise`], and the periodic *cubic* spline and polynomial are in [`interp_cspline_poly`] and the 2-D bilinear and bicubic in [`interp2d`], general-degree complex polynomial roots
//! ([`poly`]), and rank-deficient least squares (`bn:op-4m4b` — the QR here
//! is unpivoted, so a dependent design matrix is reported rather than solved).
//! Each is tracked as a bead rather than stubbed, because an empty module that
//! looks like an API is worse than an absent one.
//!
//! Chebyshev **least-squares regression at arbitrary points** is now DONE —
//! [`ChebSeries::fit`] solves the overdetermined system in the Chebyshev basis
//! through the Householder QR in [`linalg::qr`], which is what `bn:op-bcy5`
//! asked for.
//!
//! **Adaptive degree selection by tail-chopping** (`bn:op-0sl9`) is still not
//! done, and is blocked on a *source* rather than on effort. GSL has no
//! adaptive-degree routine — `gsl_cheb_alloc` takes the order and that is
//! that — so there is nothing in the vendored tree to port, and deriving a
//! chopping rule from its description is exactly what the crate's porting
//! rule forbids. SLATEC's `INITS`/`INITDS` is the named candidate and lives on
//! netlib, which this build environment's gateway refuses (`403` to
//! `CONNECT www.netlib.org:443`, re-checked 2026-09-15). Until a source can be
//! vendored the honest state is "not done", not a hand-rolled rule.
//!
//! # Example
//!
//! ```
//! use petir::linalg::SquareMatrix;
//!
//! // Solve [[2, 1], [1, 3]] x = [5, 10]  ->  x = [1, 3]
//! let mut a = SquareMatrix::new(2);
//! a.set(0, 0, 2.0); a.set(0, 1, 1.0);
//! a.set(1, 0, 1.0); a.set(1, 1, 3.0);
//! let x = a.solve(&[5.0, 10.0]).unwrap();
//! assert!((x[0] - 1.0).abs() < 1e-12);
//! assert!((x[1] - 3.0).abs() < 1e-12);
//! ```

extern crate alloc;

// `std` is named in exactly one place, and it is gated out of every default
// build. Two things need it: the test harness, and the optional `wgpu`
// feature's device runner (`wgsl::gpu`).
//
// The `feature = "wgpu"` arm is load-bearing and must not be trimmed to
// `cfg(test)`. That is precisely the mistake the removed `platform-libm`
// feature made (bn:op-7kwt): it declared a `std` feature while this line was
// gated on `cfg(test)` alone, so `std` never arrived for a non-test build and
// the feature had been dead since the crate went `no_std`. `cargo check -p
// petir --all-features --all-targets` is the sweep that caught it and the one
// that keeps this honest.
// CHANGED 2026-12-18 (gh:#2083): `feature = "std"` too, for `exec::block_on`.
#[cfg(any(test, feature = "wgpu", feature = "std"))]
extern crate std;

// Crate-internal plumbing: a flattening multi-way `zip`, so the ported kernels
// can write parallel-array loops without a subscript. Not part of the public
// API and not a numerical routine -- see the module docs.
mod zip;

pub mod cheb;
pub mod cheb_slice;
pub mod depletion;
pub mod deriv;
pub mod egsnrc;
pub mod error;
pub mod expint;
/// faer's dense SVD (`Mat::svd()`), ported bit for bit from `faer` 0.24.4
/// (MIT) at the maintainer's direction on gh #996.
pub mod faer_dense;
/// Running a future without an async runtime (`std` feature; gh:#2083).
#[cfg(feature = "std")]
pub mod exec;
pub mod fast_exp;
pub mod fast_log;
pub mod fast_pow;
pub mod gamma_inc;
/// Closest point on a triangle (Ericson 2005, §5.1.5), moved in from four
/// crates (gh:#2083).
pub mod geometry;
/// Correctly rounded `hypot` (`f64`, `f32`), ported from CORE-MATH (gh:#997).
pub mod hypot;
pub mod integration;
pub mod interp;
/// EGSnrc's fast uniform-bin interpolator (`EGS_Interpolator`), ported from
/// EGSnrc (AGPL-3.0-or-later) on gh:#1289.
pub mod interp_egs;
/// Steffen (monotone) and Akima piecewise-cubic interpolation, ported from
/// GSL 2.8 (gh:#1341).
pub mod interp_piecewise;
/// Periodic cubic spline and polynomial interpolation, ported from GSL 2.8
/// (gh:#1341).
pub mod interp_cspline_poly;
/// Bilinear and bicubic interpolation on a rectangular grid, ported from GSL
/// 2.8 (gh:#1341).
pub mod interp2d;
/// The bicubic polynomial sums of `interp2d`, generated from GSL's
/// `bicubic.c` by `reference-data/gsl/gen_bicubic_rs.py`.
#[rustfmt::skip]
mod interp2d_bicubic;
pub mod linalg;
/// `f64` transcendentals as methods (the `RealMath` trait), so a crate can
/// adopt the deterministic route by renaming rather than rewriting.
/// ~~Carries the `platform-libm` escape hatch; see its module docs before
/// using it.~~ **CORRECTED 2026-10-16** — that hatch was removed 2026-09-17;
/// the module docs record why. Since 2026-10-16 it also carries `r_powi` and
/// the `libm`-delegated trig, hyperbolic, `log10`, `cbrt`, `exp_m1`, `ln_1p`
/// and `hypot` methods.
pub mod mathf;
pub mod min;
pub mod multiroots;
pub mod newton_krylov;
/// NJOY2016's maths routines (`mathm.f90`), bit-identical to upstream.
pub mod njoy;
pub mod ode;
/// OpenFOAM maths shared by the workspace (gh:#2081): one copy here,
/// re-exported by `outram-foam-basic-lib` as `openfoam_math`.
pub mod openfoam;
pub mod poly;
pub mod real;
pub mod rng;
pub mod roots;
pub mod scalar;
/// Sparse direct solvers (LU with COLAMD, Cholesky with AMD), ported from
/// `faer` 0.24.4 (MIT) at the maintainer's direction on gh #994.
pub mod sparse;
pub mod specfunc;
pub mod ssprk;
#[cfg(feature = "transfer-fn")]
pub mod transfer_fn;
#[cfg(feature = "uom")]
pub mod uom_math;
/// Serial stand-ins for `rayon` on `wasm32` and `no_std` (gh:#2083).
pub mod wasm_par;
/// **WGSL kernels** — PETIR's pointwise numerics as GPU shader source, in
/// `f32`, with an `f32` CPU mirror of each and (behind the off-by-default
/// `wgpu` feature) a headless runner. The shader text and the mirrors are
/// `no_std` and dependency-free; only the runner needs `std`.
pub mod wgsl;

pub use cheb::{ChebFit, ChebSeries, Precision};
pub use cheb_slice::{
    basis, basis_into, eval2_dense, eval2_sparse, eval_gsl, eval_plain, scale, try_eval2_sparse,
};
pub use expint::{expint_e1, expint_e1_scaled};
pub use gamma_inc::{gamma_inc_lower, gamma_inc_p};
pub use error::{PetirError, Result};
pub use real::{erf, erfc, lgamma, tgamma, Real};
