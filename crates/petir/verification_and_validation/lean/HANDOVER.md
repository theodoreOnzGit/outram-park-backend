# PETIR Lean verification — stage 1 handover (2026-12-27)

## Status: NOT COMPLETE; NOT COMPILED

This archive is an expanded **proof draft**, not a claim of end-to-end formal verification. Lean/Lake are not installed in the producing environment and network DNS prevents installation. No `lake build` was run. The mathematical lemmas are intended to be completed/checked by the recipient. There is no `sorry` or `axiom` in these files, but compilation and kernel checking are mandatory before counting them as proofs.

## Actual develop source inspected
- `crates/petir/src/real.rs`: exp/ln/powf route to ARM ports; other functions use libm or CORE-MATH hypot.
- `crates/petir/src/fast_exp.rs`, `fast_log.rs`: ARM optimized-routines table/polynomial ports.
- `crates/petir/src/openfoam/scalar_matrices.rs`: ESI v2506 Gaussian elimination with partial pivoting, `1e-20` rejection threshold.
- `crates/petir/src/sparse/superlu.rs`: complex sparse SuperLU from SciPy 1.18.1 with reference-BLAS operation ordering.
- Sparse modules: `amd`, `colamd`, `etree`, `lu`, `lu_supernodal`, `cholesky`, `cholesky_supernodal`, `triangular`.
- `faer_dense`: `kernels`, `simd`, `svd`.

Source: https://github.com/theodoreOnzGit/outram-park-backend/tree/develop/crates/petir/src

## Immediate instructions for Sonnet 5.6
1. Pin a compatible Lean/Mathlib release. Run `lake update`, `lake exe cache get`, `lake build`. Fix API errors without changing theorem statements to trivialities. Record exact toolchain and output. `#print axioms` on each exported theorem; reject `sorryAx` and unexpected assumptions. `native_decide` must not be used as an unexamined proof shortcut.
2. Establish a **predeclared**, dated test/proof plan with immutable error metrics, domains, platforms, and stopping criteria before running tests. No post-hoc tolerance relaxation.
3. Existing Lean lemmas cover only elementary Nat distance, abstract real error-contract consequences, and exact residual algebra. They DO NOT prove PETIR exp/ln accuracy, Rust f64 correspondence, Gaussian elimination, or SuperLU correctness.
4. Implement the next theorem on a **formal exact-arithmetic Gaussian elimination model**. State pivot nonzero and dimension hypotheses, prove elimination preserves the solution set, and prove back substitution. Then model the actual OpenFOAM `1e-20` pivot-rejection semantics separately.
5. For SuperLU, verify CSC storage invariants, valid permutations, triangular solve and complex arithmetic first. Derive the exact factorization relation using **actual code's** row/column orientation, not a guessed `PAQ=LU`. Follow with backward-error bounds and fidelity tests.
6. For ARM exp/ln, formalize exact coefficients/tables and range-reduction bounds. Use real analysis for approximation and an IEEE binary64 rounding model for numerical claims. Do not infer correctness from the fact that Mathlib's `Real.exp` is correct.
7. Keep existing C-vs-Rust bitwise differential tests, add independent `std::f64` and MPFR oracles, boundary tests, cross-platform checks. Test reports must distinguish observed max ULP from proven max ULP. Note `std` varies by platform and is not an exact oracle.
8. Create `ProofInventory.md` covering each public PETIR function, with status `not modeled / modeled / proof checked / implementation linked`, source SHA, theorem, assumptions, and evidence.
9. Lean remains verification-only; do not alter PETIR `no_std + alloc` runtime.

## Acceptance gates
- `lake build` succeeds, no `sorry`, `admit`, unapproved axioms, or silent placeholders.
- Every claimed theorem is nontrivial and tied to a declared specification.
- All implementation-level claims require an audited bridge to Rust; abstract Lean lemmas alone are NOT such a bridge.
- Every solver test includes ill-conditioned, singular, near-threshold, permutation and boundary cases.
- Report limitations prominently; never label an incomplete proof as verified.

## Why not claim completion?
The requested full scope spans many independent algorithms, and a sound machine-checked implementation-level proof requires a verified semantics for Rust floating-point and exact translation correspondence. Those are substantial research tasks, not something established by a few abstract lemmas.
