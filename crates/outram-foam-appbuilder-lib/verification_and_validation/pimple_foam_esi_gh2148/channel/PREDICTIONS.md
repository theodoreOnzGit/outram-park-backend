# Predictions: ESI step on the open channel against v2506 `pimpleFoam` (gh:#2148, #1162)

Written 2026-12-19, **before** the upstream channel was run or the ESI step
was extended to open boundaries. Research, education and V&V only.

Case: `channel/`. Plane Poiseuille, 1 m x 0.1 m, 50 x 20 x 1, nu 0.01,
inlet `fixedValue` U = 0.1 m/s with `zeroGradient` p, outlet `zeroGradient`
U with `fixedValue` p = 0, `noSlip` walls, Euler, `Gauss upwind`
convection, `Gauss linear orthogonal` Laplacian, laminar Stokes, PIMPLE
1 x 2, U `symGaussSeidel` and p `PCG`/`DIC` at 1e-14. Two time steps:
dt = 0.002 s (viscous number nu dt / dy^2 = 0.8, 100 steps) and
dt = 0.02 s (viscous number 8, the #1162 case, 100 steps).

| id | prediction | reasoning |
|---|---|---|
| Q1 | With `Gauss upwind` and the open-boundary coefficients ported in upstream's order, the ESI step is **bit-identical** to upstream at dt = 0.002 in every U, p and phi value (internal and boundary), and in every initial residual. | The cavity reached bit identity with the same matrix structure. The new pieces are coefficient forms: upwind weights `pos0(phi)`, zeroGradient `valueInternalCoeffs = 1`, fixedValue p `gradientInternalCoeffs = -deltaCoeffs`. None of them involves a new reduction order. |
| Q2 | **Upstream does not diverge at dt = 0.02** (#1162). U stays bounded, near 1.5 U on the centreline once developed. | The viscous term is implicit, and the momentum matrix is diagonally dominant at any dt with upwind convection. Nothing in upstream's PISO step has a viscous-number limit of order 1. |
| Q3 | If Q1 holds, the ESI step at dt = 0.02 stays bit-identical to upstream for all 100 steps, so it does not diverge either. The legacy `step()` diverges as #1162 recorded. The cause is somewhere it departs from upstream, to be found by comparing the two steps term by term. | Bit identity at one dt carries no dt-specific code path. |
| Q4 | The legacy step against upstream at dt = 0.002 differs at round-off only: below 1e-11 of max over 100 steps. | It was 5.8e-13 on the cavity. The open boundaries add terms, but no different discretisation. |

## Outcomes (measured 2026-12-19, release, x86_64; added after the runs)

| id | outcome |
|---|---|
| Q1 | **Held.** All 41 790 values (7 snapshots: U, p and phi internal, and phi on the inlet and outlet faces) and all 400 initial residuals are bit-identical (`channel_dt0002_is_bit_identical_to_pimplefoam`). It held on the first run of the extended step. |
| Q2 | **Falsified.** Upstream v2506 `pimpleFoam` itself diverges at dt = 0.02. Its Courant max is 0.27 at t = 0.1, 3.3 at t = 0.4, 146 at t = 0.7 and 7e5 at t = 0.8, and it ends in a floating-point exception at t = 1.12 (`reference/log.pimpleFoam_dt002.gz`). The reasoning missed that non-iterative PISO (1 outer, 2 correctors) is not unconditionally stable, whatever the diagonal dominance of the momentum matrix. |
| Q3 | **Half held.** The ESI step is bit-identical to upstream at dt = 0.02 for every value and residual up to t = 0.4, the last snapshot taken before upstream breaks down (35 820 values and 80 residuals; `channel_dt002_is_bit_identical_to_pimplefoam_while_upstream_diverges`). Past t = 0.4 it was not compared value by value; it diverges at the same rate (max \|U\| 5.7 at t = 0.4, 70 at t = 0.6, 3e3 at t = 0.7). **The second half is falsified:** the legacy `step()` diverges too, matching the ESI step's max \|U\| to 4 digits through t = 0.7. So the gh:#1162 divergence is upstream behaviour, not a port defect. |
| Q4 | **Falsified.** Step 1 is round-off (2.0e-12 of the field max). From step 2 the legacy step is off by up to 2.6e-4 (p), decaying to 2e-11 by step 100. Cause, tested: the legacy `fvc::ddt_corr` zeroes the `ddtCorr` coefficient on every boundary face, while upstream zeroes it only where U fixes the value. Zeroing it on the outlet in the ESI step reproduces the legacy difference to 1e-9 of itself. The cavity had no such patch, so it could not show this. |

# Predictions: `ddtSchemes backward` (gh:#2148 step C2)

Written 2026-12-19, **before** the backward runs or the ESI step's backward
port. Research, education and V&V only. Case `ch_bw_dt0002`: the channel at
dt 0.002 (100 steps, snapshots as `dt0002`), only `ddtSchemes default
backward` changed. The pipe has a twin, `5k_bw_nno1` (`pipe/PREDICTIONS.md`,
P7).

Upstream read first: `backwardDdtScheme.C` (`fvmDdt`, `fvcDdtPhiCorr(U,
phi)`, `deltaT0_(vf)`), `ddtScheme.C` (`fvcDdtPhiCoeff(U, phi)`), and
`doubleScalar.H`. Points that decide the order of operations:

- **The first step is not Euler.** `deltaT0_(vf)` returns `GREAT`, which is
  **1e15** in v2506 (not 1e300). So `coefft = 1 + dt/(dt + 1e15)` is a few
  ulp above 1, `coefft00 = dt²/(1e15(dt + 1e15))` is about 4e-36 and not
  zero, and `U.oldTime().oldTime()` is a copy of `U.oldTime()`.
- `fvmDdt`: `diag = (coefft*rDeltaT)*V`, and `source = rDeltaT*V*(coefft0*U0
  - coefft00*U00)`, a different association from Euler's `rDeltaT*U0*V`.
- `ddtCorr`: `fvcDdtPhiCoeff(U0, phi0)*rDeltaT*((coefft0*phi0 -
  coefft00*phi00) - (Sf & linear(coefft0*U0 - coefft00*U00)))`. The
  coupling coefficient keeps the Euler-style `phiCorr = phi0 - (Sf &
  linear(U0))`.

| id | prediction | reasoning |
|---|---|---|
| Q5 | Once the ESI step has these terms in this order, with `GREAT = 1e15` on the first step and U00/phi00 copies of U0/phi0 there, it is **bit-identical** to upstream on `ch_bw_dt0002`: every value of every snapshot and all 400 initial residuals. | Only the ddt terms and `ddtCorr` change, and both are local expressions. Step A's boundary handling (owner value on `zeroGradient`, coefficient 0 where U is fixed) carries over. |
| Q6 | If the first step is run as plain Euler (the shortcut `u_old_old = None` suggests), step 1 already differs, at the round-off level (≤ 1e-12 of the field maximum). | `coefft` differs from 1 by about 2e-15, so a ~1e-15 relative change in the ddt terms. |

## Outcomes of Q5–Q6 (measured 2026-12-19, release, x86_64; added after the runs)

| id | outcome |
|---|---|
| Q5 | **Held on the first run.** `ch_bw_dt0002`: every value of the 7 snapshots and all 400 initial residuals are bit-identical (`channel_backward_dt0002_is_bit_identical_to_pimplefoam`). |
| Q6 | **Falsified on the channel, held on the pipe.** Measured from upstream's own references at step 1, Euler against backward. On the channel (dt 0.002), all 5 970 values are equal: `1 + 0.002/(0.002 + 1e15)` rounds to exactly 1, and `coefft00 ≈ 4e-36` changes nothing. On the pipe (dt 2), 171 of 36 612 values are equal, worst 2.7e-13 of the field maximum. Whether `GREAT` shows depends on dt. |
