import Mathlib

namespace PetirProofs

variable {n : Type*} [Fintype n] [DecidableEq n]

/-- A postcondition, NOT a verification of any PETIR implementation. -/
def Solves (A : Matrix n n ℝ) (x b : n → ℝ) : Prop :=
  A.mulVec x = b

theorem residual_zero {A : Matrix n n ℝ} {b x : n → ℝ}
    (h : Solves A x b) : A.mulVec x - b = 0 := by
  change A.mulVec x = b at h
  rw [h]
  simp

/-- Exact factorization implies a solution when the factored matrix
    acts on x as b. This avoids silently assuming a permutation convention. -/
theorem factorization_solve {A L U : Matrix n n ℝ} {x b : n → ℝ}
    (hfactor : A = L * U)
    (hsolve : (L * U).mulVec x = b) : Solves A x b := by
  unfold Solves
  rw [hfactor]
  exact hsolve

/-- Zero residual follows from a solution; it is not a floating-point
    backward-error guarantee. -/
theorem exact_residual_iff {A : Matrix n n ℝ} {b x : n → ℝ} :
    A.mulVec x - b = 0 ↔ Solves A x b := by
  unfold Solves
  constructor
  · intro h
    exact sub_eq_zero.mp h
  · intro h
    rw [h]
    simp

end PetirProofs
