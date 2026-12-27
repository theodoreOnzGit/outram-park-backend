import Mathlib

namespace PetirProofs

/-- Absolute distance on natural-number encodings. -/
def distance (a b : Nat) : Nat := (a - b) + (b - a)

theorem distance_self (a : Nat) : distance a a = 0 := by
  simp [distance]

theorem distance_symm (a b : Nat) : distance a b = distance b a := by
  simp [distance, Nat.add_comm]

theorem distance_eq_zero_iff (a b : Nat) : distance a b = 0 ↔ a = b := by
  constructor
  · intro h
    unfold distance at h
    have h1 : a - b = 0 := by omega
    have h2 : b - a = 0 := by omega
    omega
  · intro h
    subst b
    simp [distance]

theorem distance_triangle (a b c : Nat) :
    distance a c ≤ distance a b + distance b c := by
  dsimp [distance]
  omega

/-- Maps IEEE binary64 encodings to an ordered integer domain.
    Preconditions: `bits < 2^64`; NaNs are not numerically ordered. -/
def orderedBits (bits : Nat) : Nat :=
  if bits < 2^63 then bits + 2^63 else (2^64 - 1) - bits

def ulpDistance (a b : Nat) : Nat :=
  distance (orderedBits a) (orderedBits b)

theorem ulp_self (a : Nat) : ulpDistance a a = 0 := by
  simp [ulpDistance, distance_self]

theorem ulp_symm (a b : Nat) : ulpDistance a b = ulpDistance b a := by
  simp [ulpDistance, distance_symm]

theorem ulp_triangle (a b c : Nat) :
    ulpDistance a c ≤ ulpDistance a b + ulpDistance b c := by
  exact distance_triangle _ _ _

/-- Zero-sign equivalence is a separate comparison policy, not a property
    of the raw ULP encoding. -/
def zeroEquivalent (a b : Nat) : Bool :=
  (a == 0 || a == 2^63) && (b == 0 || b == 2^63)

end PetirProofs
