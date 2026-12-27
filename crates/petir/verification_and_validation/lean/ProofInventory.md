# Initial proof inventory — all implementation links UNPROVED

| Area | Source | Proposed theorem | Current status |
|---|---|---|---|
| ULP checker | PETIR verification tooling | ordered binary64 encodings preserve finite numerical ordering; distance metric | Nat distance lemmas drafted; IEEE ordering unproved |
| exp | `fast_exp.rs` | rigorous approximation + rounding bound over domain | contract drafted only |
| ln | `fast_log.rs` | rigorous approximation + rounding bound including near-1 | contract drafted only |
| powf | `fast_pow.rs` | piecewise special-case semantics + error bound | not modeled |
| Other real functions | `real.rs` | individual domain/accuracy contracts | not modeled |
| OpenFOAM solve | `openfoam/scalar_matrices.rs` | elimination invariant, exact solve, backward error | abstract residual lemma only |
| SuperLU | `sparse/superlu.rs` | CSC, pivot/permutation, LU, triangular solves, backward error | not modeled |
| Sparse algorithms | `sparse/*.rs` | structure, ordering, Cholesky/LU and residuals | not modeled |
| Dense kernels/SVD | `faer_dense/*.rs` | algebraic identities, orthogonality, residuals | not modeled |

No theorem here establishes the correctness of the actual Rust executable.
