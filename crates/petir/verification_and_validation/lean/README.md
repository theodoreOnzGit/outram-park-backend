# Lean 4 proof draft for PETIR (stage 1)

**Provenance.** Written by **ChatGPT** (OpenAI), supplied by the maintainer on
2026-12-27 as `petir_lean_stage1.zip` and recorded here at their request. All
files except this one are as received, apart from one line added to
`PetirProofs/ULP.lean` so that it compiles (below). `HANDOVER.md` and `ProofInventory.md`
are ChatGPT's own text, including the proposed next steps; they are a record,
not instructions that bind anyone. **AI output, not reviewed by a human.**

**What it proves.** Elementary facts only: a distance on natural numbers and on
binary64 encodings (self, symmetry, triangle), consequences of an assumed error
bound for `exp` and `log` over the reals, and exact residual algebra for
`A x = b`.

**What it does not prove.** Nothing about PETIR's Rust code: not the accuracy of
`exp`, `ln` or `powf`, not IEEE ordering, not Gaussian elimination, not SuperLU.
Its `ulpDistance` is not the one `tests/std_max_error.rs` computes (that one is
on ordered signed integers), and no link between the two is proved.

**Build status.** As received it had never been compiled, and it did not:
`distance_eq_zero_iff` failed (`omega` does not unfold `distance`). Claude added
`unfold distance at h`; no statement changed. CI
(`.github/workflows/petir-lean.yml`) builds it with the pinned toolchain and
Mathlib `v4.17.0` and prints each theorem's axioms.

**Licence note.** Mathlib (Apache-2.0) is fetched at build time and not
vendored. Lean is used for verification only; PETIR's build does not see it.
