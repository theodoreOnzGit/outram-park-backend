# Predictions: ESI step on the pipe O-grid against v2506 `pimpleFoam` (gh:#2148 step B, gh:#1167)

Written 2026-12-19, **before** the upstream pipe was run or the ESI step was
extended to the corrected Laplacian. Research, education and V&V only.

Case: `pipe/`. The gh:#1161 stage 0 pipe: D = 20 mm, L = 200 mm, nu = 1e-6,
uniform inlet U = 5 mm/s (`fixedValue`, `zeroGradient` p), outlet
`zeroGradient` U with `fixedValue` p = 0, `noSlip` wall, from rest. Meshes:
`PipeOGrid` 6/4/40 (5 280 cells) and 8/6/80 (20 480 cells), blockMesh'd by
upstream. Euler, `Gauss upwind`, `Gauss linear corrected` Laplacian and
`corrected` snGrad, laminar Stokes, PIMPLE 1 x 2, U `symGaussSeidel` and p
`PCG`/`DIC` at 1e-14. dt for an axial Courant number of 4 on the developed
centreline (`dt = 4 dz / 2U`): 2 s on 5k, 1 s on 20k.

| id | prediction | reasoning |
|---|---|---|
| P1 | Once the ESI step carries the corrected Laplacian (implicit `nonOrthDeltaCoeffs`, the explicit `faceFluxCorrection` in the source, and for p the `faceFluxCorrectionPtr` added to `flux()`), it is **bit-identical** to upstream on 5k, with 0 and with 1 non-orthogonal corrector, in every value and initial residual over the compared steps. | The pieces exist bit-identically in basic-lib (`laplacian_corrected`, `non_orth_correction_vectors`, `sn_grad_correction_with_grad`); the risk is the order of the source terms, which the dump probe can settle. |
| P2 | **Upstream shows the #1167 slowdown.** On 20k at Co = 4, upstream with 0 correctors needs several times the steps to reach the stage 0 steady criterion (max cell \|dU\|/U per flow-through time < 1e-3) that it needs with 1 corrector. | The lag is upstream's structure: with 0 correctors the explicit correction in the p equation uses p from the previous corrector. #1161 found 301 against 34 steps in the port, whose structure follows upstream's. |
| P3 | The legacy step's step counts on 20k (#1161: 301 with 0 correctors, 34 with 1) are within 10 % of upstream's. | Same structure; the legacy differences found so far (outlet ddtCorr, gh:#2148 step A) are transient and decay. |

## Outcomes (measured 2026-12-19, release, x86_64; added after the runs)

| id | outcome |
|---|---|
| P1 | **Held.** On 5k the ESI step is bit-identical to upstream with 0 and with 1 non-orthogonal corrector. Each run compares 183 060 values (5 snapshots: U, p and phi inside, and phi on the inlet and outlet) and every initial residual over 200 steps (1 000 and 1 400). It held on the first run of the extended step. Added after P1, without its own prediction: `Gauss linearUpwind grad(U)` with 1 corrector, also bit-identical (183 060 values, 1 400 residuals). |
| P2 | **Falsified, in the worse direction.** Upstream does not slow down with 0 correctors on 20k: it **diverges**. Its Courant max is 4.4 at step 20, 54 at step 50 and 1e87 at step 75, and step 76 ends in a floating-point exception. With 1 corrector it is steady at step 34. On 5k it shows no slowdown: 21 steps with 0 correctors, 20 with 1. |
| P3 | **Mixed.** With 1 corrector on 20k, the legacy step is steady at 34 steps, as upstream (34). With 0 correctors, at the 1e-14 tolerances and upstream's initial `phi = flux(U)`, it goes non-finite at step 60 (upstream: 76). The ESI step goes non-finite at step 76, as upstream. So the #1161 record of "301 steps" was not reproduced under these settings. Re-running #1161's own harness (default solver tolerances, `laminar_pipe::PipeFlow`) on 20k did not finish within the 58 min timeout. The 5k rows reproduced exactly (19 and 22 steps); the 20k corrected row is **not re-measured to completion**. |

# Predictions: the step C paths from `44db9777e` against v2506 (gh:#2148 step C)

Written 2026-12-19, **before** these upstream runs. The maintainer's commit
`44db9777e` added `Gauss linear limited c` and `relTol` with the
`UFinal`/`pFinal` dictionaries to the ESI step. No upstream reference
existed for either. Same 5k pipe, dt 2 s, one non-orthogonal corrector,
`Gauss upwind`, 200 steps; only the item named changes.

| id | case | prediction | reasoning |
|---|---|---|---|
| P4 | `5k_lim0333_nno1`: `laplacianSchemes Gauss linear limited 0.333` | **Bit-identical** in every value and initial residual. | `esi.rs` computes `min(c*\|snGrad\|/((1-c)*\|corr\| + SMALL), 1)*corr` as `limitedSnGrad.C` does: `nonOrthDeltaCoeffs`, `mag` of the vector for U, the same operand order. |
| P5 | `5k_lim1_nno1`: `limited 1` | **Bit-identical, but for a reason that could fail on another case.** | `esi.rs` maps `c >= 1` to plain corrected. Upstream still applies `min(\|snGrad\|/SMALL, 1)`, which is below 1 only where `\|snGrad\| < 1e-15`. On this pipe that happens only where the correction is itself 0 (the uniform initial field), so the product agrees. A field with a face difference below 1e-15 and a nonzero correction would differ. |
| P6 | `5k_rel_nno1`: p `relTol 0.05`, pFinal `relTol 0`; U `relTol 0.1`, UFinal `relTol 0` (all tolerance 1e-14) | With the code as it is, **not bit-identical from step 1**: the non-final p solves read `p_linear_solver` (relTol 0), not `solvers["p"]`, so they iterate to 1e-14 where upstream stops at 0.05 of the initial residual. The U solves agree (both read `UFinal`, the only outer iteration being final). Once the non-final p solve reads `solvers["p"]`, **bit-identical**. | `pcg_openfoam_rel`'s stopping test matches `SolverPerformance::checkConvergence` (`SolverPerformance.C:78–85`), read before this prediction. |

## Outcomes of P4–P6 (measured 2026-12-19, release, x86_64; added after the runs)

| id | outcome |
|---|---|
| P4 | **Held.** `limited 0.333`: bit-identical as `44db9777e` wrote it, 183 060 values and 1 400 initial residuals over 200 steps. |
| P5 | **Falsified.** `limited 1` run as plain corrected was **not** bit-identical: 1 166 of 183 060 values, worst 9.5e-12 of the field maximum, the first residual difference at step 1's second p solve (the first one with a non-zero p). The limiter is below 1 on faces whose \|snGrad p\| is under 1e-15 while the correction is round-off but non-zero, so "only where the correction is itself 0" was wrong. **Fixed** by applying the limiter for every c in [0, 1], as `limitedSnGrad.C` does (c outside is refused, as upstream's constructor refuses it): now bit-identical. |
| P6 | **Held, both halves.** Before the change, 4 of 1 400 residuals bit-identical. After the non-final p solve reads `solvers["p"]` (when it names PCG): bit-identical, 183 060 values and 1 400 residuals. Upstream's log confirms the selection: non-final p solves stop at 0.05 of the initial residual, the pFinal one and every U solve at 1e-14. Iteration counts are in `reference/iterations_5k_rel_nno1.txt`; the test compares residuals, not counts, and a different count would show as a different residual on the next solve. |

| id | case | prediction | reasoning |
|---|---|---|---|
| P7 | `5k_bw_nno1`: `ddtSchemes default backward` (written 2026-12-19, before the run) | **Bit-identical** once the backward terms are ported as `channel/PREDICTIONS.md` Q5 describes. | The backward terms do not interact with the non-orthogonal correction. |

| id | outcome (measured 2026-12-19, release) |
|---|---|
| P7 | **Held on the first run.** `5k_bw_nno1` is bit-identical: 183 060 values and 1 400 residuals. At step 1, upstream's own backward and Euler runs differ by up to 2.7e-13 of the maximum (the `GREAT = 1e15` first step), so a port that ran step 1 as Euler would have failed here. |

| id | case | prediction | reasoning |
|---|---|---|---|
| P8 | `5k_gamg_nno1`: p `GAMG` / `GaussSeidel`, tolerance 1e-10, relTol 0.01; pFinal the same with relTol 0; U as before at 1e-14 (written 2026-12-19, before the run and before the port) | Once a line-for-line port of v2506 `GAMGSolver` (faceAreaPair agglomeration with the (1, 1.01, 1.02) perturbation, `nPreSweeps 0`, scaled corrections, `GaussSeidel` smoothing, PCG/DIC on the coarsest level at the GAMG tolerances) is wired into the ESI step, **bit-identical** in every value and initial residual. Risk: the static `forward_` flag and the agglomeration cache, if the Rust rebuild does not start where upstream's single build did. | Every operation in `GAMGSolverSolve.C`, `GAMGSolverScale.C`, `GAMGSolverAgglomerateMatrix.C`, `pairGAMGAgglomerate.C`, `GAMGAgglomerateLduAddressing.C`, `faceAreaPairGAMGAgglomeration.C` and `GaussSeidelSmoother.C` was read before the port. The agglomeration is built once per mesh upstream; it depends only on geometry, so rebuilding it each solve gives the same levels. |

| id | outcome (measured 2026-12-19, release) |
|---|---|
| P8 | **Held on the first run.** `5k_gamg_nno1` is bit-identical: 183 060 values and 1 400 residuals over 200 steps (`pipe_5k_gamg_nno1_is_bit_identical_to_pimplefoam`). Control: the same harness with p on PCG/DIC at the same tolerances fails at step 1, worst difference 9.7e-5 of the maximum in p, so the comparison can tell the two solvers apart. The agglomeration is rebuilt once per step with the sweep starting forward, which reproduces upstream's single cached build. |
