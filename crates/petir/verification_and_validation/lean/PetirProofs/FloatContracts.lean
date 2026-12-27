import Mathlib

namespace PetirProofs

/-- Pure-real approximation contracts; no claims about Rust f64 code. -/
def ExpBound (approx : ℝ → ℝ) (domain : Set ℝ) (eps : ℝ) : Prop :=
  ∀ x ∈ domain, |approx x - Real.exp x| ≤ eps

def LogBound (approx : ℝ → ℝ) (domain : Set ℝ) (eps : ℝ) : Prop :=
  ∀ x ∈ domain, 0 < x → |approx x - Real.log x| ≤ eps

theorem exp_reconstruct (a b : ℝ) :
    Real.exp (a + b) = Real.exp a * Real.exp b := by
  exact Real.exp_add a b

theorem exp_bound_nonnegative {approx : ℝ → ℝ} {D : Set ℝ} {eps : ℝ}
    (h : ExpBound approx D eps) {x : ℝ} (hx : x ∈ D) : 0 ≤ eps := by
  have hh := h x hx
  exact le_trans (abs_nonneg _) hh

theorem exp_bound_interval {approx : ℝ → ℝ} {D : Set ℝ} {eps : ℝ}
    (h : ExpBound approx D eps) {x : ℝ} (hx : x ∈ D) :
    Real.exp x - eps ≤ approx x ∧ approx x ≤ Real.exp x + eps := by
  have hh := h x hx
  rcases abs_le.mp hh with ⟨hl, hr⟩
  constructor <;> linarith

theorem log_bound_interval {approx : ℝ → ℝ} {D : Set ℝ} {eps : ℝ}
    (h : LogBound approx D eps) {x : ℝ} (hx : x ∈ D) (hp : 0 < x) :
    Real.log x - eps ≤ approx x ∧ approx x ≤ Real.log x + eps := by
  have hh := h x hx hp
  rcases abs_le.mp hh with ⟨hl, hr⟩
  constructor <;> linarith

end PetirProofs
