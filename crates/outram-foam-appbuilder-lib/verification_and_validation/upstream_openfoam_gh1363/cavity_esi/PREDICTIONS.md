# Predictions: `PimpleFoam` against ESI v2506 `pimpleFoam`, lid-driven cavity

Written 2026-12-19, **before** the ESI v2506 `pimpleFoam` cavity reference was
generated or the port was run against it (CLAUDE.md, "state its predicted sign
and magnitude before you measure"). Research, education and V&V only.

Case: `cavity_esi/` (the gh:#1363 dev cavity, 20 x 20 x 1, nu 0.01,
dt 0.005, 100 steps; `pimpleFoam` with laminar `Stokes`, PIMPLE 1 outer x 2
correctors, U `smoothSolver`/`symGaussSeidel` and p `PCG`/`DIC` at 1e-14).
Port state at prediction time: commit on `develop` after a6a875624.

| id | prediction | reasoning |
|---|---|---|
| P1 | **Not bit-identical on the first run**; worst difference of the order 1e-4 to 1e-2 of the field maximum, not 1e-13. | ESI's laminar `Stokes` is `linearViscousStress`: `divDevReff(U) = -fvc::div(nuEff*dev2(T(fvc::grad(U)))) - fvm::laplacian(nuEff, U)`. The port's laminar closure returns the Laplacian alone. The explicit term is the discrete `grad(div U)` of a cell-gradient field, not zero on a 20 x 20 mesh: a truncation-size term, not round-off. |
| P2 | With the explicit term added (same operation order as upstream), the residual drops to round-off (below 1e-12 of the field maximum) but stays **not bit-identical**. | The U solver: the port's `solve_with_guess` is `smoothSolver` + `GaussSeidel`, upstream uses `symGaussSeidel` (forward then backward sweep). Both converge to 1e-14, so the fields agree at the solver tolerance, but the iterates differ. The ddtCorr operation order differs too: upstream `(coeff*rDeltaT)*phiCorr`, port `(coeff*phiCorr)*rDt`. |
| P3 | Bit-identity is reachable only once the U smoother, the ddtCorr order and every assembled coefficient follow upstream's operation order; if it is reached, the step-1 fields are identical first and later steps stay identical (no chaotic amplification, the cavity at Re 10 is diffusive). | |
| P4 | p with DIC-PCG: identical once its matrix and source are identical (gh:#1362 established PCG/DIC bit-identity on a fixed matrix, 12000 of 12000). | |
