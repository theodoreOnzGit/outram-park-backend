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
