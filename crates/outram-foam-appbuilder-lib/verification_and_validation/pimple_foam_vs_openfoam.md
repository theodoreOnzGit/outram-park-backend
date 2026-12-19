# `pimple_foam` vs upstream icoFoam, lid-driven cavity (gh:#1363, row 1)

**Research, education and V&V only.** Not for reactor operation, licensing or
safety decisions (`RESPONSIBLE_USE.md`). AI-run; not yet reviewed by a human.

## Which upstream
The port's doc comments cite the ESI path `applications/solvers/incompressible/pimpleFoam`
but its ddtCorr and PISO text were translated from the Foundation line
(`fvc::ddt_corr` cites OpenFOAM-dev `EulerDdtScheme::fvcDdtPhiCorr`). The upstream
run here is therefore **OpenFOAM-dev 852527377c7e (Foundation)
`applications/legacy/incompressible/icoFoam`**, the real binary, built against the
already-built finiteVolume/meshTools (`scripts/run_cavity.sh`). pimpleFoam laminar
with `nOuterCorrectors 1` is icoFoam (the port's own statement). Dev's pimpleFoam
(`incompressibleFluid` module via foamRun) needs the momentumTransportModels libraries
and is not built (disk). The case is the dev tutorial `legacy/incompressible/icoFoam/cavity/cavity`
(1 m x 1 m x 0.1 m, 20 x 20 x 1, nu = 0.01, dt = 0.005, 100 steps to t = 0.5, Euler,
`Gauss linear` div(phi,U), `Gauss linear orthogonal` laplacian, PISO 2 correctors, no
non-orthogonal corrector, pRefCell 0 / pRefValue 0) with ONLY the linear-solver
settings tightened: p PCG/DIC, U smoothSolver symGaussSeidel, tolerance 1e-14,
relTol 0, maxIter 10000 (upstream converged in <= 50 iterations p, ~60 U every
step; log committed). Mesh: dev `blockMesh` output, committed under
`upstream_openfoam_gh1363/cavity/constant/polyMesh`, read by the port unchanged.

## Method
`tests/upstream_cavity_gh1363.rs` reads the committed polyMesh, the 0/ fields and
the committed reference (U, p per cell at steps 1, 2, 5, 10, 25, 50, 100 written at
17 significant digits, which round-trips; initial residuals for all 100 steps),
runs `PimpleFoam` with `Gauss linear` convection, Euler ddt, orthogonal Laplacian,
2 correctors, and counts bit-identical cells and the worst relative difference
(normalised by the field's max |value| at that step, and per cell) for Ux, Uy, p.
Uz is compared as an absolute magnitude (empty direction: upstream does not solve it).
Initial residuals: upstream's `lduMatrix::solver::normFactor` definition is
reimplemented on the port's matrix (`sum|b - Ax| / (sum|Ax - xavg*sumA| + |b - xavg*sumA|)`).

## Predictions (written 2026-11-11, BEFORE the port was run)
Read: dev `icoFoam.C`, `EulerDdtScheme::fvcDdtPhiCorr`, `ddtScheme::fvcDdtPhiCoeff`
(flux-normalised coupling coefficient, zero on non-coupled boundaries; the port's
`fvc::ddt_corr` has the same formula), and the port's `step_flow`.
- The algorithm is the same (momentum predictor with -grad p, `HbyA`, `phiHbyA =
  flux(HbyA) + rAUf*ddtCorr`, constrainHbyA, Laplacian pEqn, `phi = phiHbyA - flux`,
  `U = HbyA - rAU grad p`). I expect NO structural defect on this case.
- **Bit-identity is not expected for p or U, even at step 1.** The linear solvers
  differ (port: CG with its own preconditioner and a Gauss-Seidel whose sweep order
  is not stated to be symmetric; upstream: DIC-PCG and symGaussSeidel), so the
  converged solutions differ at the level of the 1e-14 stopping tolerance times the
  condition number, plus assembly-order rounding (`rAU = V/A` against `1/(D/V)`,
  `h*(1/a)`). Prediction: 0 of 400 cells bit-identical in Ux, Uy, p (exact zeros apart).
- **Step 1:** worst relative difference (against field max) <= 1e-10 in U and p; I
  expect 1e-13 to 1e-11.
- **Step 100 (t = 0.5):** <= 1e-9 (the flow is dissipative, so differences are not
  amplified; I expect growth of at most one decade over the run).
- **Initial residuals:** the first-step Ux = 1 and p(corrector 1) = 1 should match to
  1e-12 relative; later steps agree to 1e-8 relative or better on residuals that are
  themselves >= 1e-6; once an upstream residual is < 1e-9 it is round-off noise and
  is not compared. A mismatch beyond that would point to a different normalisation
  or a different assembly.
- **Uz:** exactly zero in the port; upstream prints O(1e-20) noise in the empty direction.
- If the agreement is looser than 1e-8 the first suspect is the boundary treatment of
  the moving lid in `fvm::div` (Gauss linear on the lid face), then `ddtCorr` on
  boundary faces.

## Results (measured 2026-11-11, release; `tests/upstream_cavity_gh1363.rs`)

**Process note.** The committed reference was regenerated once after the first
port run: the first extraction held U and p only; after the first port run
showed a step-2 disagreement, `phi` (face flux) was added to the reference to
locate it. Nothing in the upstream run changed (same binary, same inputs).

### First run, as the code stood before this work: the prediction MISSED
| | step 1 | step 2 | step 100 |
|---|---|---|---|
| Ux, Uy, p worst difference / field max | 7e-15, 1e-14, 4e-14 (as predicted) | **1.4e-3, 3.0e-3, 5.0e-3** | **1.4e-3, 2.8e-3, 3.5e-3** |

Step 1 agreed to ~1e-14, step 2 did not, and the initial Ux residual of step 2
differed (0.14805 against upstream 0.14858) before the pressure solve, so the
momentum matrix differed. `phi` agreed after step 1 (6e-15), so the difference was
in the operator, not the state: **defect D1**, below. The prediction "<= 1e-9 at
t = 0.5" was wrong for the code as it stood, and right after the fix.

### After the fixes (D1, D2): what the test pins
Worst `|port - upstream| / max|upstream field|` over the 7 snapshots (steps 1, 2, 5,
10, 25, 50, 100), cell by cell:

| quantity | step 1 | step 2 | step 100 | worst, any step |
|---|---|---|---|---|
| Ux | 3.0e-15 | 2.0e-14 | 2.5e-14 | 6.0e-14 |
| Uy | 8.9e-15 | 4.2e-14 | 5.0e-14 | 1.3e-13 |
| p | 2.5e-14 | 5.7e-14 | 4.5e-14 | 1.1e-13 |
| phi (760 faces) | 4.2e-15 | 1.3e-14 | 2.5e-14 | 9.4e-14 |

Bit-identical cells: 0 to 5 of 400 per field and step (coincidence, as predicted
that none would be). Worst per-cell relative difference on cells above 1e-6 of
the field max: Ux 4.7e-9, Uy 2.6e-10, p 2.2e-9 at their worst steps (cells where
the field is small). |Uz| of the port: <= 1.4e-15 (predicted exactly zero: wrong,
it is round-off from `Sf_z` of the empty faces; upstream prints ~1e-20).
**The test asserts worst < 3e-13 of field max** (measured 1.3e-13) and fewer than 10 %
of cells bit-identical. The bound is not relaxed.

Initial residuals (upstream normalisation, 100 steps x Ux, Uy, p1, p2 = 400
numbers; 183 of them above 1e-6 are compared): step 1 Ux = 1 and p(1) = 1 exactly
on both sides; worst
relative difference over the 183: **U 7.6e-9, p 3.5e-8** (asserted < 1e-7). Below 1e-6
the residual is dominated by the ~1e-14 state difference, not compared.

**Cause of the remaining ~1e-14, stated as a hypothesis, not proven:** the linear
solvers differ (the port's CG with its preconditioner and its Gauss-Seidel,
against upstream DIC-PCG and symGaussSeidel), both stopped at a 1e-14 residual.
Not isolated: that would need the same solver on both sides, which means porting
upstream's `symGaussSeidel` and `DICPreconditioner`, not done this round.
Bit-identity at step 1 is therefore NOT reached.

### Defects found and fixed (all by translating upstream)
- **D1. `Gauss linear` convection was not upstream's operator.** The port built
  implicit UPWIND plus a lagged explicit central correction
  (`solvers::schemes::div_vec_scheme`, `DivScheme::GaussLinear`); upstream
  `gaussConvectionScheme::fvmDiv` with the `linear` weights is fully implicit
  (`lower = -w*phi`, `upper = lower + phi`, `negSumDiag`). Inside a time step these
  differ, so `A`, `H`, `rAU` and everything downstream differed. New
  `fvm::div_vec_linear` (basic-lib) carries it. ABLATION: the old behaviour is the
  first-run row above (1.4e-3 at step 2). The unit test that asserted the old
  deferred-correction form (`linear_div_adds_the_exact_central_difference_correction`)
  now asserts the implicit one; changed because the old assertion is not upstream's operator.
- **D2. Pressure reference pinned with a 1e30 penalty.** Upstream
  `fvMatrix::setReference` does `source[c] += diag[c]*value; diag[c] += diag[c]`.
  `PimpleFoam` now uses `FvMatrix::set_reference_openfoam`; the old
  `set_reference` (1e30) is unchanged for the other solvers. Effect measured:
  p differs from the penalty version by < 5e-14 of max; its real cost was that the
  pressure initial residual was meaningless (about 1e-35, from the 1e30 in the norm).

### Added for this comparison
`LduMatrix::openfoam_initial_residual` (upstream `normFactor`), `PimpleFoam::
with_solve_log` / `SolveRecord` (opt-in, off by default), `FvMatrix::set_reference_openfoam`,
`fvm::div_vec_linear`.

### Not covered
Non-orthogonal meshes, `Gauss linearUpwind`/`limitedLinear` (the latter is not in the
port), nOuterCorrectors > 1, turbulence, and Foundation `pimpleFoam` (the
`incompressibleFluid` module) itself: icoFoam is the same algorithm by the port's
own statement, which this record does not independently verify. `phi` boundary
values are zero on both sides and are not compared.

# ESI v2506 `pimpleFoam`, lid-driven cavity (gh:#1363, added 2026-12-19)

**Research, education and V&V only.** AI-run; not yet reviewed by a human.

## Which upstream
The real ESI OpenFOAM v2506 `pimpleFoam` binary, built in the container
(`/home/user/upstream-build/OpenFOAM-v2506`, `blockMesh`, `checkMesh` and
`pimpleFoam` only), run by `upstream_openfoam_gh1363/scripts/run_cavity_esi.sh`
on `upstream_openfoam_gh1363/cavity_esi/`: the same mesh (the committed dev
`blockMesh` polyMesh of `../cavity`), nu 0.01, dt 0.005, 100 steps to t = 0.5,
Euler, `Gauss linear` convection and `div((nuEff*dev2(T(grad(U)))))`,
`Gauss linear orthogonal` Laplacian, laminar `Stokes`, PIMPLE 1 outer x 2
correctors, no non-orthogonal corrector, pRefCell 0 / pRefValue 0, p
`PCG`/`DIC` and U `smoothSolver`/`symGaussSeidel` at 1e-14, relTol 0.
Reference committed in `cavity_esi/reference/`: U, p and phi at
t = 0.005, 0.01, 0.025, 0.05, 0.125, 0.25, 0.5 written at 17 digits
(round-trips), every step's four initial residuals (Ux, Uy, p1, p2) and the log.

## Method
`tests/upstream_cavity_esi_pimple.rs` runs the port on the committed polyMesh
and compares every cell of Ux, Uy, p and every internal face of phi at the
seven times (16 520 values), and the 400 initial residuals, bit for bit.
To find where the two diverged, a scratch copy of `pimpleFoam` with dump
statements after each assembled term (not committed; it reproduces the
reference) was compared term by term at steps 1 and 2.

## Predictions
Written before the reference was generated: `cavity_esi/PREDICTIONS.md`.

| id | prediction | outcome |
|---|---|---|
| P1 | not bit-identical; 1e-4 to 1e-2 of max, from the missing explicit `dev2` stress | **held in kind, larger than predicted**: the port's default step without the term differs by **8.3e-2** of max (Uy, step 2) |
| P2 | with the term, round-off but not bit-identical | **held**: the default `step()` with the term is **5.774e-13** of max worst over 100 steps, not bit-identical |
| P3 | bit-identity reachable once operation order is upstream's | **held**: `step_esi()` is bit-identical on 16 520 / 16 520 values and 400 / 400 initial residuals |
| P4 | p PCG/DIC identical given identical inputs | **held** |

## What changed in the port
1. **Default changed (correct physics is the default):** the laminar closure's
   `div_dev_reff` now carries ESI `Stokes`' explicit
   `-fvc::div(nu*dev2(T(grad U)))` (`fvc::div_dev2_t_grad`, new in
   `outram-foam-basic-lib`). `PimpleFoam::without_explicit_laminar_stress()`
   ablates it; the dev icoFoam comparison above uses that ablation, because
   icoFoam has no such term. Its numbers are unchanged.
2. **`PimpleFoam::step_esi()`** (`src/solvers/pimple_foam/esi.rs`): a
   translation of v2506 `pimpleFoam.C`/`UEqn.H`/`pEqn.H` in upstream's
   operation order: separate `internalCoeffs`/`boundaryCoeffs` per patch,
   `addBoundaryDiag`/`addBoundarySource` per valid component, `A()` from
   `cmptAv`, `H()` order, ESI `ddtCorr` (`(coeff*rDeltaT)*phiCorr`),
   `setReference` (`source += diag*v; diag += diag`), the `flux()` form.
   It covers exactly this case's selections and returns `UnsupportedScheme`
   for anything else.
3. **Solvers in upstream form** (`outram-foam-basic-lib`): `pcg_openfoam`
   and `sym_gauss_seidel`. The last 1-ulp residual difference (Ux, step 3)
   was the initial residual: upstream's `smoothSolver` takes it as
   `source - Amul(psi)`, not `lduMatrix::residual`; fixed.

## Results (measured 2026-12-19, release)
| comparison | result |
|---|---|
| `step_esi()`, fields (U, p, phi, 7 times) | **16 520 / 16 520 bit-identical** |
| `step_esi()`, initial residuals (100 steps x 4) | **400 / 400 bit-identical** |
| default `step()` with the explicit stress | worst **5.774e-13** of field max (gated < 1e-12) |
| default `step()` without it (ablation) | worst 8.3e-2 of field max at step 2 |

Interpretation: on this case the port's ESI path reproduces the real binary
exactly, and the ordinary `step()` (Gauss-Seidel smoother, its own operation
order) agrees to round-off. The 8.3e-2 is a physics term the laminar closure
did not have, not round-off; it is why the default changed.

### Not covered
Non-orthogonal meshes (the cavity is orthogonal, so `nNonOrth` and the
corrected Laplacian are untested here), nOuterCorrectors > 1, turbulence
closures other than laminar, other patch types.

# ESI v2506 `pimpleFoam`, open channel with upwind (gh:#2148 step A, gh:#1162; added 2026-12-19)

Research, education and V&V only.

## Method
- **Case:** `pimple_foam_esi_gh2148/channel/`.
  - 1 x 0.1 x 0.01 m channel, 50 x 20 x 1 cells.
  - Inlet: `fixedValue` U (0.1 0 0), `zeroGradient` p.
  - Outlet: `zeroGradient` U, `fixedValue` p = 0.
  - Walls: `noSlip`.
  - nu = 0.01.
- **Schemes:** Euler; `Gauss upwind` for `div(phi,U)`; `Gauss linear orthogonal` Laplacian; laminar Stokes.
- **Solution:** PIMPLE 1 x 2 x 0; U `smoothSolver`/`symGaussSeidel` and p `PCG`/`DIC`, both at 1e-14 with `relTol 0`.
- **Time steps:**
  - dt = 0.002 s: 100 steps, 7 snapshots.
  - dt = 0.02 s: the gh:#1162 setting. Snapshots to t = 0.4, because upstream breaks down after that.
- **Reference:** U, p and phi (internal, and the inlet and outlet faces) at 17 significant digits, plus every initial residual. Written by the real v2506 `pimpleFoam` built here, with `scripts/run_channel.sh` and `scripts/extract_fields.py`.
- **Predictions:** Q1–Q4 were written before the runs, in `channel/PREDICTIONS.md`, with their outcomes.
- **Test:** `tests/upstream_channel_esi_pimple.rs`.

## What changed in the port
`PimpleFoam::step_esi` now carries:
- `zeroGradient` U patches, with upstream's coefficient forms:
  - convection: `valueInternalCoeffs = 1`;
  - Laplacian: zero;
  - `ddtCorr` coupling coefficient: the standard one;
  - boundary values: `HbyA_b = rAU_P*H_P`, and U_b is the owner value.
- `fixedValue` p patches:
  - `gradientInternalCoeffs = -deltaCoeffs` and `gradientBoundaryCoeffs = deltaCoeffs*p_b`, applied by `addBoundaryDiag` and `addBoundarySource`;
  - `flux = internalCoeffs*p_P - boundaryCoeffs`;
  - no `setReference`.
- `Gauss upwind`, with weights `pos0(phi)`.

## Results (measured 2026-12-19, release)
| comparison | result |
|---|---|
| ESI step, dt = 0.002 | **bit-identical**: 41 790 / 41 790 values and 400 / 400 initial residuals |
| ESI step, dt = 0.02, to t = 0.4 | **bit-identical**: 35 820 / 35 820 values and 80 / 80 residuals |
| upstream, dt = 0.02 | **diverges**. Courant max 3.3 at t = 0.4, 146 at t = 0.7, 7e5 at t = 0.8; FPE at t = 1.12 |
| legacy `step()`, dt = 0.02 | diverges at the same rate as the ESI step (max \|U\| equal to 4 digits through t = 0.7) |
| legacy `step()`, dt = 0.002 | step 1: 2.0e-12 of max. Step 2: **2.6e-4** (p). Step 10: 1.7e-6. Step 100: 2e-11 |

**Interpretation**
- **gh:#1162 is upstream behaviour.** At viscous number 8 (dt = 0.02), upstream's own non-iterative PISO blows up on this case. The port reproduces it bit for bit for as long as both are finite.
- **The legacy step has a transient defect on open boundaries.**
  - Cause: `fvc::ddt_corr` returns a zero boundary field, so the outlet loses its `rAU*ddtCorr` flux.
  - Test of the cause: zeroing that coefficient in the ESI step reproduces the legacy difference to 1e-9 of itself.
  - The difference decays as `phi_old` approaches `Sf.U_old` at the outlet.
  - It is recorded, not fixed, because the legacy step is to be deprecated (gh:#2148).
- `Uz` is not in the legacy comparison. Upstream's `Uz` is round-off (at most 1e-14), so a ratio to its maximum measures nothing. The ESI step matches it bit for bit anyway.

# ESI v2506 `pimpleFoam`, pipe O-grid with the corrected Laplacian (gh:#2148 step B, gh:#1167; added 2026-12-19)

Research, education and V&V only.

## Method
- **Case:** `pimple_foam_esi_gh2148/pipe/`, the gh:#1161 stage 0 pipe.
  - D = 20 mm, L = 200 mm, nu = 1e-6.
  - Inlet: uniform 5 mm/s.
  - Outlet: `zeroGradient` U, p = 0.
  - Wall: `noSlip`.
  - Starts from rest.
- **Meshes:** `PipeOGrid` 6/4/40 (5 280 cells) and 8/6/80 (20 480 cells), blockMesh'd by upstream.
- **Schemes:**
  - Euler;
  - `Gauss upwind`, or `Gauss linearUpwind grad(U)`;
  - `Gauss linear corrected` Laplacian with `corrected` snGrad;
  - laminar Stokes.
- **Solution:** PIMPLE 1 x 2 with `nNonOrthogonalCorrectors` 0 or 1; U `symGaussSeidel` and p `PCG`/`DIC`, both at 1e-14.
- **Time step:** dt for axial Courant 4: 2 s on 5k, 1 s on 20k.
- **Reference:** written by the real v2506 `pimpleFoam` with `scripts/run_pipe.sh`.
  - 5k: U, p and phi at steps 1, 2, 5, 10 and 20, plus every initial residual.
  - All runs: the stage 0 steady metric per step (`scripts/steady_steps.py`: max cell \|dU\|/U per flow-through time).
- **Predictions:** P1–P3, written before the runs, in `pipe/PREDICTIONS.md`, with their outcomes.
- **Test:** `tests/upstream_pipe_esi_pimple.rs`.

## What changed in the port
`PimpleFoam::step_esi` now carries upstream's `gaussLaplacianScheme` correction, `linearUpwind` and the non-orthogonal loop:
- **Implicit part:** the internal `deltaCoeffs` are the snGrad scheme's `nonOrthDeltaCoeffs`. The boundary terms keep `patch().deltaCoeffs()`.
- **Explicit correction:** `gammaMagSf*(nonOrthCorrectionVectors & linear(grad))`.
  - For U it goes in the source; `grad(U)` is the Gauss linear tensor gradient.
  - For p it is `faceFluxCorrection`, which goes in the source and is added to `flux()`.
- **`linearUpwind`:** `fvm += surfaceIntegrate(phi*((Cf - C_upwind) & grad(U)_upwind))`.
- **Non-orthogonal loop:** `nNonOrthogonalCorrectors` p solves per PISO corrector. Each rebuilds the correction from the latest p, and `phi` is set on the last.

## Results (measured 2026-12-19, release)
| comparison | result |
|---|---|
| ESI step, 5k, upwind, 0 correctors, 200 steps | **bit-identical**: 183 060/183 060 values, 1 000/1 000 residuals |
| ESI step, 5k, upwind, 1 corrector, 200 steps | **bit-identical**: 183 060/183 060 values, 1 400/1 400 residuals |
| ESI step, 5k, linearUpwind, 1 corrector, 200 steps | **bit-identical**: 183 060/183 060 values, 1 400/1 400 residuals |
| upstream, 20k, 0 correctors | **diverges**: last finite step 75, FPE at step 76 |
| upstream, 20k, 1 corrector | steady at step 34 |
| ESI step, 20k, 0 / 1 correctors | non-finite at step 76 / steady at step 34 (as upstream) |
| legacy `step()`, 20k, 0 / 1 correctors (1e-14 tolerances) | non-finite at step 60 / steady at step 34 |
| upstream, 5k, 0 / 1 correctors | steady at step 21 / 20 |

**Interpretation**
- **gh:#1167 is upstream behaviour, and upstream fares worse than the slowdown recorded.** With upstream's default `nNonOrthogonalCorrectors 0`, at Co ≈ 4 on the 20k O-grid, v2506 itself diverges. One corrector converges in 34 steps, as in the port. So setting one corrector in `cases::laminar_pipe` and Foam Studio is what upstream needs too.
- The 20k step counts are pinned by `measure_20k_steady_counts_against_upstream` (`#[ignore]`, about 6 min). That test builds the mesh with the blockMesh port.


# ESI v2506 `pimpleFoam`, pipe: limited Laplacian and `relTol` / Final solvers (gh:#2148 step C; added 2026-12-19)

Research, education and V&V only.

## Method

The step B pipe, 5k O-grid, dt 2 s, one non-orthogonal corrector, `Gauss
upwind`, 200 steps, with one change per case:

- `5k_lim0333_nno1`: `laplacianSchemes Gauss linear limited 0.333`;
- `5k_lim1_nno1`: `limited 1`;
- `5k_rel_nno1`: `pipe/system/fvSolution.relTol`, with p `relTol 0.05`,
  pFinal `relTol 0`, U `relTol 0.1`, UFinal `relTol 0`, all at tolerance
  1e-14.

The references were made by the real v2506 `pimpleFoam`
(`scripts/run_pipe.sh <tag>`), with per-solve iteration counts in
`reference/iterations_*.txt`. Predictions P4–P6 were written before the
runs (`pimple_foam_esi_gh2148/pipe/PREDICTIONS.md`). The pass criterion is
bit identity (`to_bits`) of every value in 5 snapshots and of every initial
residual. Tests: `tests/upstream_pipe_esi_pimple.rs`.

## What changed in the port

- The limited Laplacian (from `44db9777e`) applies `limitedSnGrad`'s limiter
  for every coefficient in [0, 1], and refuses one outside that range.
  Before, c ≥ 1 ran as plain corrected and c ≤ 0 as uncorrected.
- A non-final p solve reads `solvers["p"]` when that entry names PCG
  (`PimpleFoam::p_non_final_controls`). Before, it always used
  `p_linear_solver` with relTol 0.

## Results (measured 2026-12-19, release)

| case | before the change | after |
|---|---|---|
| `limited 0.333` | bit-identical (183 060 values, 1 400 residuals) | same |
| `limited 1` | 1 166 / 183 060 values; worst 9.5e-12 of the field maximum | bit-identical |
| p relTol 0.05 / pFinal 0 | 4 / 1 400 residuals | bit-identical |

**Interpretation.** For these settings, the limited Laplacian and the
`relTol`/Final selection follow upstream bit for bit.

**Not covered:**
- a p entry naming GAMG, which `FvSolution::default()` does, and which the
  step does not run. It falls back to `p_linear_solver` with relTol 0.
- missing `UFinal`/`pFinal` entries. The step falls back to the defaults,
  where upstream stops with a fatal error.

# ESI v2506 `pimpleFoam`, backward ddt (gh:#2148 step C2; added 2026-12-19)

Research, education and V&V only.

## Method

Two cases, each changing only `ddtSchemes default backward`:
- the channel at dt 0.002, 100 steps (`channel_ch_bw_dt0002`);
- the 5k pipe with one non-orthogonal corrector, 200 steps (`5k_bw_nno1`).

References come from v2506 `pimpleFoam` (`scripts/run_channel.sh
ch_bw_dt0002`, `scripts/run_pipe.sh 5k_bw_nno1`). Predictions Q5, Q6 and P7
were written before the runs. Pass criterion: bit identity of every
snapshot value and every initial residual.

## What changed in the port

The ESI step accepts `DdtScheme::Backward`, ported from `backwardDdtScheme.C`:
- `diag = (coefft*rDeltaT)*V` and `source = rDeltaT*V*(coefft0*U0 -
  coefft00*U00)`;
- `ddtCorr = (coeff*rDeltaT)*((coefft0*phi0 - coefft00*phi00) - (Sf &
  linear(coefft0*U0 - coefft00*U00)))`, with `coeff` from the Euler-form
  `phiCorr`;
- on the first step, `deltaT0 = GREAT = 1e15`, and U00 and phi00 are copies
  of the old level.

The step now rolls `u_old_old` and `phi_old_old`. The Euler-only `ddtCorr`
ablation is refused with backward.

## Results (measured 2026-12-19, release)

- **Channel:** bit-identical, 41 790 values and 400 residuals.
- **Pipe:** bit-identical, 183 060 values and 1 400 residuals.
- **Euler against backward at step 1, both from upstream:** identical on the
  channel (`coefft` rounds to 1 at dt 0.002); up to 2.7e-13 of the maximum
  apart on the pipe (dt 2).

`tests/fv_scheme_selection.rs` now runs both schemes on the ESI step. Its
re-measured numbers are in its documentation.

# ESI v2506 `pimpleFoam`, p on GAMG (gh:#2148; added 2026-12-19)

## Method

- **Case:** the 5k pipe O-grid with one non-orthogonal corrector, upwind
  convection, Euler ddt, `pipe/system/fvSolution.gamg`. p is `GAMG` with
  `smoother GaussSeidel`, tolerance 1e-10 and relTol 0.01; pFinal is the
  same with relTol 0. Every other GAMG control is at its default. U is
  `smoothSolver`/`symGaussSeidel` at 1e-14 with relTol 0.
- **Reference:** v2506 `pimpleFoam` built in the container,
  `pipe/reference/pipe_5k_gamg_nno1.txt.gz`, written by
  `scripts/run_pipe.sh`. Upstream's step 1 took 22, 14, 22 and 62 V-cycles.
- **Pass criterion:** bit-identity of every value and every initial
  residual over 200 steps. The prediction (P8 in `pipe/PREDICTIONS.md`) was
  written before the port.
- **Test:** `tests/upstream_pipe_esi_pimple.rs`,
  `pipe_5k_gamg_nno1_is_bit_identical_to_pimplefoam`.

## What changed in the port

- **New `outram_foam_basic_lib::ldu_matrix::solvers::gamg_openfoam`.** It is
  a line-for-line port of the following v2506 code:
  - `faceAreaPairGAMGAgglomeration` weights, with the (1, 1.01, 1.02)
    perturbation;
  - `pairGAMGAgglomerate`, with the alternating sweep direction;
  - `agglomerateLduAddressing`;
  - the symmetric `agglomerateMatrix`;
  - `GAMGSolver::solve`, `Vcycle` and `scale`, at the default controls;
  - the `GaussSeidel` smoother;
  - PCG/DIC on the coarsest level.
- ~~**The older `gamg` is unchanged.** It is a different multigrid (dense-LU
  coarsest level, pre-smoothing, L2 test), and its callers keep their
  numbers.~~ **CHANGED 2026-12-19** (maintainer: "Delete the old GAMG and
  replace with this"): the older `gamg` is deleted. `FvMatrix::solve_gamg*`
  (`PressureSolver::Gamg`) now runs this port.
- **`PimpleFoam::p_solver` chooses the p solver for both solves.**
  - A `GAMG` entry with `smoother GaussSeidel` runs the port.
  - A `GAMG` entry with another smoother is refused.
  - A `GAMG` entry with no smoother is refused. Upstream rejects that
    dictionary too, and it is what `FvSolution::default()` writes. Since
    `f28bd8771` (merged the same day), callers built from the default call
    `apply_esi_pcg_solvers`.

## Results (measured 2026-12-19, release)

- **Pipe:** bit-identical, 183 060 values and 1 400 residuals.
- **Control:** the same run with p on PCG at the same tolerances misses at
  step 1, by up to 9.7e-5 of the maximum in p.
