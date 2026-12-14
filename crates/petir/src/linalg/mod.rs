// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 OUTRAM PARK contributors
//
// This file is part of PETIR, a component of OUTRAM PARK.
//
// PETIR is free software: you can redistribute it and/or modify it under the
// terms of the GNU General Public License as published by the Free Software
// Foundation, version 3 of the License.
//
// PETIR is distributed in the hope that it will be useful, but WITHOUT ANY
// WARRANTY; without even the implied warranty of MERCHANTABILITY or FITNESS
// FOR A PARTICULAR PURPOSE.  See the GNU General Public License for more
// details.
//
// You should have received a copy of the GNU General Public License along
// with PETIR.  If not, see <https://www.gnu.org/licenses/>.

//! Dense linear algebra — GSL's `blas/` and `linalg/` layers.
//!
//! # Contents
//!
//! - [`SquareMatrix`] — the row-major dense `n x n` matrix with Crout LU and
//!   back-substitution, lifted verbatim from `outram-foam-basic-lib`.
//! - [`blas1`] — the level-1 BLAS vector kernels GSL wraps
//!   (`ddot`, `dnrm2`, `dasum`, `daxpy`, `dscal`, `idamax`, `dswap`).
//! - [`lu`] — determinant, log-determinant and explicit inverse built on the LU
//!   factors, translating `gsl_linalg_LU_det` / `_lndet` / `_invert`.
//! - [`lu_decomp`] — GSL's own LU with unscaled partial pivoting
//!   (`gsl_linalg_LU_decomp`) and its solve (`gsl_linalg_LU_svx`).
//! - [`Matrix`] — the dense rectangular `m x n` matrix a least-squares problem
//!   needs, which the square lift cannot represent.
//! - [`householder`] and [`qr`] — Householder reflections and the QR
//!   factorisation built from them, with a least-squares solve, translating
//!   `linalg/householder.c` and `linalg/qr.c`.
//! - [`cholesky`] — `A = L L^T` with solve and inverse,
//!   `linalg/cholesky.c` (gh:#993).
//! - [`symmtd`] and [`eigen_symm`](mod@eigen_symm) — symmetric tridiagonal reduction and the
//!   symmetric eigensolver (values, vectors, sort), `linalg/symmtd.c`,
//!   `eigen/symm.c`, `symmv.c`, `qrstep.c`, `sort.c` (gh:#993).
//! - [`svd`] — Golub–Reinsch SVD and solve, `linalg/svd.c`, `svdstep.c`,
//!   `bidiag.c` (gh:#993).
//! - [`eigen_nonsymm`](mod@eigen_nonsymm) — balancing, Hessenberg reduction and Francis
//!   double-shift QR eigenvalues of a general real matrix (complex results as
//!   [`crate::depletion::Complex64`]), `eigen/nonsymm.c`, `francis.c`,
//!   `linalg/hessenberg.c`, `balancemat.c` (gh:#993).
//! - [`octave`] — an Octave-style vocabulary on [`Matrix`] (`eye`, `ones`,
//!   `diag`, `kron`, `transpose`, `trace`, `norm`, `inv`, `det`, `solve`,
//!   `mul`, ...) with a table mapping each Octave name to its PETIR method
//!   (gh:#993).
//! - [`expm`](fn@expm) — the matrix exponential, ported from GNU Octave's
//!   `expm.m` ~~without its LAPACK balancing step~~ (gh:#993), with that
//!   balancing step since gh:#998.
//! - [`gebal`] — LAPACK `DGEBAL` / `DGEBAK` (Reference-LAPACK 3.12.1, with
//!   reference BLAS `DNRM2` and `IDAMAX`) and Octave's `balance` built on
//!   them (gh:#998). Not GSL's `balance_matrix`, which is a different
//!   algorithm.
//!
//! Each gh:#993 port is bit-identical to compiled GSL 2.8 once GSL is given
//! the same `hypot` ~~(the `libm` crate's)~~ (**since 2026-10-20, gh:#997,
//! PETIR's correctly rounded CORE-MATH port**, which makes `qr`, `svd` and
//! `eigen_symm` bit-identical to STOCK GSL on every reference case); see
//! `reference-data/gsl/README.md` and `docs/verification-summary.md`.
//!
//! # No BLAS library is linked, and none may be
//!
//! Every kernel here is pure Rust. That is not a performance oversight, it is
//! the crate's contract: PETIR must build for `aarch64-linux-android`, for
//! `wasm32-unknown-unknown` and for bare-metal `thumbv7em-none-eabihf`, none of
//! which has a system BLAS to link, and the workspace rule forbids pulling a C
//! or Fortran toolchain in. Where a caller on a desktop target wants a tuned
//! BLAS, the right move is to use `ndarray-linalg` from a `std` crate — not to
//! add a backend here.
//!
//! # Scope
//!
//! Dense and real. Not covered: complex matrices, ~~SVD, eigenvalue
//! problems,~~ (**CORRECTED 2026-10-20, gh:#993**: SVD, the symmetric
//! eigenproblem and nonsymmetric eigenvalues are now ported, see Contents;
//! nonsymmetric eigenvectors and Schur vectors are not), banded or sparse storage, and **column-pivoted QR** — so rank-deficient
//! least squares is reported as an error rather than solved (`bn:op-4m4b`;
//! GSL's `linalg/qrpt.c` is the source if it is wanted). Those are tracked as
//! follow-on work rather than stubbed, because a half-implemented eigensolver
//! is worse than an absent one.

pub mod blas1;
pub mod cholesky;
mod elem;
pub mod eigen_nonsymm;
pub mod eigen_symm;
pub mod expm;
pub mod gebal;
pub mod householder;
pub mod lu;
pub mod lu_decomp;
pub mod octave;
pub mod matrix;
pub mod qr;
pub mod svd;
pub mod symmtd;
/// Row-major dense `n x n` matrix with Crout LU, ~~lifted verbatim from
/// outram-foam-basic-lib~~ first lifted from outram-foam-basic-lib, and since
/// 2026-12-14 the workspace's only copy, which that crate re-exports
/// (gh:#2081). `MatrixError::Singular`'s `col` field is the
/// zero-based column at which the pivot vanished; the lint is suppressed here
/// rather than in the lifted file, for the reason given in `crate::poly`.
#[allow(missing_docs)]
pub mod square_matrix;
pub mod tridiag;
/// Symmetric cyclic tridiagonal solver, GSL `tridiag.c` (gh:#1341).
pub mod tridiag_cyc;

pub use blas1::{asum, axpy, dot, iamax, nrm2, scal, swap};
pub use cholesky::Cholesky;
pub use eigen_nonsymm::{balance_matrix, eigen_nonsymm, hessenberg};
pub use eigen_symm::{eigen_symm, eigen_symmv, eigen_symmv_sort, EigenSort};
pub use expm::expm;
pub use gebal::{dgebak, dgebal, octave_balance, BackSide, BalanceJob, Balancing};
pub use svd::Svd;
pub use symmtd::SymmTd;
pub use lu::{det, inverse, ln_det};
pub use lu_decomp::{lu_decomp, lu_solve, lu_svx, LuPermutation};
pub use matrix::Matrix;
pub use octave::Norm;
pub use qr::{LeastSquares, QrDecomposition};
pub use tridiag::solve_symm_tridiag;
pub use tridiag_cyc::{solve_symm_cyc_tridiag, solve_symm_cyc_tridiag_with_status};
pub use square_matrix::{MatrixError, SquareMatrix};
