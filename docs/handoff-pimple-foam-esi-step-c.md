# Hand-off: make the ESI `pimpleFoam` step the default (gh:#2148 step C)

**Written 2026-12-19** at commit `69ab59e73` on `develop`
(`outram-park-backend`), for the agent taking over (Gemini). Research,
education and V&V only.

> **CHANGED 2026-12-19, later the same day.** The maintainer's commits
> `44db9777e` and `7c55acf93` landed in parallel with this hand-off. They
> already did the rename and deprecation (C4), `relTol` and the Final solvers
> (C1) and the limited Laplacian (C3), and moved four tests to
> `step_legacy()`. Those parts are **written but not checked against
> upstream**. Section 3 now says, for each item, what is in and what is left
> to verify. Commit `2494263b6` put the three upstream ESI tests' legacy arms
> back on `step_legacy()`; after the rename they had been comparing ESI with
> upstream twice without saying so.

**Read this whole file, then the repository's `AGENTS.md` and
`crates/outram-foam-appbuilder-lib/AGENTS.md`, before changing code.** They
bind every agent, not only Claude. The root `CLAUDE.md` holds the physics
and process rules ("Get the PROCESS right first", the V&V documentation rule,
"A doc claim contradicted by the code is a defect"). Read its Part 1 as well:
its rules apply to this work whoever does it.

## 1. What the maintainer asked for

> "Step esi shld be default now, rename it to step and deprecate the old one,
> let's get bit identity for the gaps"

Asked how a call outside the ESI step's scope should behave, the maintainer
chose **"Error, migrate callers"**:

- The new `step()` is the ESI path only.
- A case it does not cover returns `AppBuilderError::UnsupportedScheme`. It
  never falls back silently to the old maths.
- A caller that still needs an uncovered feature switches **explicitly** to
  the deprecated `step_legacy()`, under `#[allow(deprecated)]` with a comment
  saying which feature it waits for. It moves back once that feature lands.

Tracking issue: **gh:#2148**. Its comments record steps A and B. Comment
progress there.

## 2. Where things stand

`PimpleFoam::step_esi()` (which `step()` and `step_flow()` now call) lives in
`crates/outram-foam-appbuilder-lib/src/solvers/pimple_foam/esi.rs`. It
assembles upstream's `fvMatrix` structure: `diag`, `upper`, `lower`,
`source`, and per patch `internalCoeffs` and `boundaryCoeffs`. It follows
ESI v2506 `pimpleFoam`'s operation order line by line.

| step | commit | what | upstream check |
|---|---|---|---|
| cavity | `c979d63dd` | Euler, Gauss linear, orthogonal Laplacian, closed box | bit-identical, 16 520 values + 400 residuals |
| A | `d51eaa137` | zeroGradient U, fixedValue p, Gauss upwind | open channel: bit-identical (41 790 values + 400 residuals; 35 820 + 80 at the gh:#1162 dt) |
| B | `69ab59e73` | corrected / uncorrected Laplacian, nNonOrthogonalCorrectors, `Gauss linearUpwind grad(U)` | pipe O-grid: bit-identical (183 060 values + 1 000/1 400 residuals, three variants) |
| after B | `8318f42c1` | refuses `consistent` and `frozenFlow` instead of ignoring them | test `esi_step_refuses_consistent_and_frozen_flow` |
| C (maintainer) | `44db9777e` | `step()`/`step_flow()` call `step_esi()`; deprecated `step_legacy()`/`step_flow_legacy()`; `Gauss linear limited c`; `relTol`; `UFinal`/`pFinal` | **none yet**: no test reaches the limited or `relTol` paths |
| C (maintainer) | `7c55acf93` | `bdf2_temporal_order`, `fv_scheme_selection`, `turbulence_coupling`, `upstream_cavity_gh1363` call `step_legacy()` | their own tests, which passed after the merge |

The scope the ESI step accepts is written out in the module documentation
at the top of `esi.rs`. **That list is the authority; keep it current.**
Anything outside it returns `UnsupportedScheme`.

**Tests:** run them with
`cargo test --release -p outram-foam-appbuilder-lib --test <name>`.
Everything is release, always.
- `tests/upstream_cavity_esi_pimple.rs`;
- `tests/upstream_channel_esi_pimple.rs`;
- `tests/upstream_pipe_esi_pimple.rs`. Its
  `measure_20k_steady_counts_against_upstream` is `#[ignore]`d (about
  6 min).

**Records:**
- `crates/outram-foam-appbuilder-lib/verification_and_validation/pimple_foam_vs_openfoam.md`
  (three "ESI v2506 `pimpleFoam`" sections);
- the case folder `.../pimple_foam_esi_gh2148/` (README, `PREDICTIONS.md`
  per case, references, scripts, the upstream build scripts and the dump
  probe).

**Findings the next agent should know:**
- gh:#1162 (divergence at dt = 0.02) and gh:#1167 (non-orthogonal lag) are
  **upstream behaviour**: v2506 diverges on both. Both issues are closed.
- The legacy step's `fvc::ddt_corr` zeroes the `ddtCorr` coefficient on
  every boundary face. Upstream zeroes it only where U fixes the value. This
  is a tested defect, recorded in `ddt_corr.rs`. It was left unfixed because
  the legacy step is being deprecated.

## 3. Step C, in order

~~The order matters. Extend coverage first, then rename, so callers move
once.~~ **CHANGED 2026-12-19:** the rename came first (`44db9777e`). The work
left is to check C1 and C3 against upstream, to do C2, and to finish §4.

### C1. Linear-solver controls: `relTol` and the Final solvers (gh:#1291)

~~**Status (2026-12-19, `44db9777e`): written, not checked against upstream.**~~
**CHANGED 2026-12-19, later:** checked. The pipe at p relTol 0.05 / pFinal 0
(U relTol 0.1 / UFinal 0) is **bit-identical** to v2506 after one fix: a
non-final p solve now reads `solvers["p"]` when it names PCG
(`PimpleFoam::p_non_final_controls`). Test
`pipe_5k_rel_tol_nno1_is_bit_identical_to_pimplefoam`; record
`pimple_foam_vs_openfoam.md`, last section. The fallback question (missing
Final entries, a GAMG `p`) is still the maintainer's.

- **What is in:**
  - basic-lib `pcg_openfoam_rel` and `sym_gauss_seidel_rel`. Their stopping
    test, `residual < tol || (rel_tol > SMALL && residual <
    rel_tol*initial)`, matches upstream's `SolverPerformance::checkConvergence`
    (`SolverPerformance.C`, lines 78–85); I read that much.
  - Every U solve reads `solvers["UFinal"]`. That is upstream's choice
    because the ESI step refuses `nOuterCorrectors > 1`, so the one outer
    iteration is always the final one.
  - The p solve reads `solvers["pFinal"]` only on the last PISO corrector's
    last non-orthogonal iteration.
- **Left to check or decide:**
  - **A non-final p solve uses `p_linear_solver` (tolerance, `max_iter`) with
    `relTol` 0, and never reads `solvers["p"]`.** Upstream reads `p`, with its
    `relTol`. A case whose `p` has `relTol 0.05` therefore solves tighter here
    than upstream, and the iteration counts and fields differ. Ask the
    maintainer whether `solvers["p"]` should win when it is present.
  - When `UFinal` or `pFinal` is missing, the step falls back to
    `u_linear_solver`/`p_linear_solver` with `relTol` 0. Upstream stops with
    a fatal error. `FvSolution::default()` has no `pFinal` or `UFinal`, so the
    fallback is the ordinary path for most callers. Say so in the doc
    comment, or refuse; the maintainer decides.
  - No test reaches a `relTol` above 0. The "Check" below is still to do.
- **The gap, as it was before `44db9777e`:** today the ESI step reads `u_linear_solver` and
  `p_linear_solver`, which are `SolverSettings { tolerance, max_iter }`
  with **no `relTol`**. It stops on the absolute tolerance only.
  - `FvSolution::solvers` holds per-field `LinearSolverConfig`s, which do
    carry `rel_tol`, but `PimpleFoam` does not read them.
  - The default p solver there is GAMG with relTol 0.01, so most real
    callers run with `relTol` ≠ 0 upstream.
- **Upstream to read first:**
  - `src/OpenFOAM/matrices/lduMatrix/lduMatrix/lduMatrixSolver.C`
    (`converged`, the `relTol_` test);
  - `fvMatrixSolve.C` (which solver dictionary is selected);
  - `src/finiteVolume/cfdTools/general/solutionControl/pimpleControl`
    (`finalInnerIter`, `finalIter`);
  - pimpleFoam's `pEqn.H`: `p.select(pimple.finalInnerIter())`.
  - The Final dictionary (`pFinal`, `UFinal`) is used on the final corrector
    and the final non-orthogonal iteration, and for U on the final outer
    iteration.
  - Check the residual normalisation in `sym_gauss_seidel` and
    `pcg_openfoam` (basic-lib) against `lduMatrixSolver.C`. The initial
    residual took one fix already: the Amul form, `Σ|b - Ax| / normFactor`.
- **Check:** a channel or pipe case with relTol 0.01 / 0.05 and a `pFinal`
  with relTol 0, against upstream. Iteration counts must match per solve
  too, not only the residuals.

### C2. Backward ddt and SMALL (gh:#1086)

**CHANGED 2026-12-19: done.** The ESI step runs backward and is
bit-identical to v2506 on the channel (dt 0.002) and on the 5k pipe. The
first step uses `deltaT0 = GREAT`, which is **1e15** in v2506 (not 1e300),
so it is Euler only to a few ulp. `fv_scheme_selection` moved back to
`run()`. `bdf2_temporal_order` stays on `step_legacy()`: its pins were
measured there, and the Euler-only ablation exists only there. Moving it
would mean re-measuring the gh:#1067 studies.

As first written:

- **Upstream:** `backwardDdtScheme.C`, both `fvmDdt` and `fvcDdtPhiCorr`.
  - On the first time step there is no old-old field. Upstream's
    `deltaT0_()` then returns `GREAT`, so the coefficients reduce to Euler.
    Reproduce that exactly; don't special-case it differently.
  - The `ddtCouplingCoeff` uses `SMALL = 1e-15`. The ESI step's constant is
    already 1e-15. The legacy `ddt_corr.rs` uses 1e-37: leave that, it is
    legacy.
  - basic-lib has `fvc::ddt_corr_backward`, a port; check whether it is
    bit-identical before reusing it.
- **Check:** the cavity or channel with `ddtSchemes backward`, against
  upstream. This needs a new reference run (§5).

### C3. Limited Laplacian

~~**Status (2026-12-19, `44db9777e`): written, not checked against upstream.**~~
**CHANGED 2026-12-19, later:** checked. `limited 0.333` was bit-identical as
written. `limited 1` was not (the limiter is below 1 where `|snGrad| <
SMALL`); the ESI step now applies the limiter for every c in [0, 1] and
refuses c outside, and both are bit-identical. C3 is done.

As first written: `LaplacianScheme::GaussLinearLimited(c)` is accepted. `c <= 0` is uncorrected,
`c >= 1` corrected, and anything between limits both the U and the p
corrections. No test runs it, and no upstream reference exists yet.

- **Upstream:** `limitedSnGrad.C`, used for both the U and p corrections.
- **Reuse first:** basic-lib's `fvc::sn_grad_correction_with_grad` already
  has the scalar limiter. Check it against `limitedSnGrad.C` term by term,
  including what `mag()` means for a vector field. Foam Studio uses
  `GaussLinearLimited`.
- **Check:** the 5k pipe with `Gauss linear limited 0.333` (or 0.5).

### C4. Rename and deprecate

**Status (2026-12-19): done by `44db9777e`,** in the shape recommended below.
`step_esi()` stays public and undeprecated. The energy question below is
still open; the doc comment on `step()` does not yet say that energy is
unchecked against upstream.

The recommendation, as written before `44db9777e`:

`PimpleFoam::step()` today is `step_flow()` plus the energy solve
(`pimple_foam/mod.rs`, around line 555). Recommended shape:

- `step_flow()` becomes the ESI flow step (today's `step_esi` body).
- The old body becomes `#[deprecated] step_flow_legacy()`.
- `step()` keeps its shape (flow, then energy) and calls the new
  `step_flow()`.
- A `#[deprecated] step_legacy()` keeps the old flow plus energy.
- `step_esi()` stays as a thin deprecated alias, or is removed. Its tests
  call it by name.

**Open question for the maintainer (ask before deciding):** the energy
solve has **not** been compared with upstream in ESI order. Putting it on top
of the ESI flow is not a silent fallback, since the flow is upstream's. But
it means "`step()` is upstream's" covers the flow only until energy is
checked. Say this in the doc comment either way.

Then:
1. Migrate the callers (§4).
2. Run the full suite:
   `cargo test --workspace --lib --tests --release`.
3. Re-measure every pin that moves. Rounding moves are allowed: 1e-9
   direct, 1e-4 propagated, with old value, new value and cause recorded.
   Anything larger needs a reason, written where the pin lives with the old
   value struck through.
4. Never loosen a threshold to get green. The "Tests that must not regress"
   lists in the `AGENTS.md` files are untouchable.

## 4. Who calls what today, and where each should land

**CHANGED 2026-12-19, after `44db9777e`:** every caller of `step()`/`step_flow()`
now gets the ESI step. A case outside its scope **errors at run time**. That
includes Foam Studio's limited-`grad` settings and the coil record's
`GaussLinearDeferred` row: they have not been moved to `step_legacy()` yet.
Callers that call `step_legacy()` explicitly today: the tests
`bdf2_temporal_order`, `fv_scheme_selection`, `turbulence_coupling` and
`upstream_cavity_gh1363`, plus the legacy arms of the three upstream ESI
tests. No library or example calls it. Every "lands on" below is therefore
current state for "new `step()`" rows, and still to do for `step_legacy()`
rows outside the tests.

Found by survey on 2026-12-19, before `44db9777e`. Re-check with rust-analyzer `findReferences`
on `PimpleFoam::step` and `step_flow` before editing.

| caller | lands on | blocker if legacy |
|---|---|---|
| `cases::laminar_pipe`, `cases::lid_driven_cavity` | new `step()` | none once C1 is in (they use default tolerances) |
| `verification_and_validation/wasm_pimple_3d_pipe` | new `step()` | as above |
| `dhoby-ghaut` Foam Studio `coil.rs` | new `step()` | as above |
| `case_runner.rs`, `outram-foam-cli` `pimple_foam` binary | new `step()` | case-dependent: an uncovered case now errors, by design |
| `cases::double_pipe`, `solvers::cht_multi_region_foam` (both call `step_flow()` then their own energy solve) | new `step_flow()` | check `step_flow` does nothing extra for them first |
| Foam Studio `engine.rs`, settings `linearUpwindLimited` / limited | `step_legacy()` for now | `cellLimited Gauss linear` on `grad(U)` (not in scope); the limited Laplacian clears with C3 |
| digital twin `hf_lf_double_pipe` (via `double_pipe`) | follows `double_pipe` | regenerate its committed dataset and record the moves, as was done on 2026-12-19 |
| tests `bdf2_temporal_order`, `fv_scheme_selection` | new `step()` after C2 | backward ddt |
| test `turbulence_coupling` | `step_legacy()` | turbulence models |
| the coil record's `GaussLinearDeferred` ablation row | `step_legacy()` for good | not an OpenFOAM scheme |

**No production caller uses** GAMG, `nOuterCorrectors > 1` or a turbulence
model. Those are later work (gh:#2148 item 6), not step C.

## 5. Making a new upstream reference

1. **Build ESI v2506 once.** Follow
   `.../pimple_foam_esi_gh2148/README.md`, "Building upstream". The committed
   scripts have not been run end to end from an empty folder (said there).
2. **Copy a case folder** (`channel/` or `pipe/`), change only what the test
   is about, and add a `run` line to the matching `scripts/run_*.sh`.
   `run_pipe.sh <tag>` runs a single case.
3. **Write `PREDICTIONS.md` before the run:** sign and size, with the
   reasoning. Then add an "Outcomes" table after the run. Four of seven
   predictions so far were falsified, and that is recorded; it is the
   point.
4. **Write the test** on the pattern of `tests/upstream_pipe_esi_pimple.rs`.
   - Compare bit patterns (`to_bits`): every value of every snapshot, and
     every initial residual in order.
   - Print the first differing value per field.
5. **If it is not bit-identical,** build the dump probe
   (`pimple_dump_probe/`), run it on the case, and compare term by term from
   the top of `UEqn.H`. The first term that differs is where the port departs
   from upstream.

## 6. Traps already found (each one cost time)

- **Order of floating-point operations is part of the spec.**
  - Examples: `(coeff*rDeltaT)*phiCorr`, not `coeff*(rDeltaT*phiCorr)`;
    `V*(div/V)`, kept as written; the linear interpolation is
    `w*(a - b) + b`.
  - Port each expression in upstream's association order.
- **Signed zeros.** Upstream computes `-w*phi`, `-pGamma*0`, a negated
  matrix and so on; keep them. They rarely matter, but when they do the
  difference looks inexplicable.
- **`empty` patches have no faces upstream.** They must not enter
  `addBoundaryDiag`, `addBoundarySource`, `cmptAv` or the solved components.
  The `empty` direction's component is not solved.
- **Boundary `deltaCoeffs` stay `1/|n . (Cf - C)|`** (`patch().deltaCoeffs()`)
  even when the internal ones are `nonOrthDeltaCoeffs`.
- **`addBoundarySource` and `addBoundaryDiag` apply per valid component,**
  inside the solve. `H()` and `A()` use `cmptAv` of the internal
  coefficients.
- **On a `zeroGradient` U patch:**
  - the `ddtCorr` coefficient is the standard one, zero only where U fixes
    the value;
  - `HbyA_b = rAU_P*H_P` (extrapolated calculated).
- **`p` gets the `faceFluxCorrection`,** because p is `fluxRequired`; U does
  not. `flux()` adds it to the internal face flux after `upper*p_N -
  lower*p_P`.
- **Counting a symbol is not checking a default.** Read what a constructor
  actually sets (root `CLAUDE.md`, the URR story).

## 7. Housekeeping

- **Issues:** use `gh` on `theodoreOnzGit/outram-park-backend`. Propose a
  closure with evidence; close only when the maintainer says so.
- **Git:**
  - Commit to `develop`, and only when asked or when the repository's stop
    hook asks. Never push to `main`.
  - The "Bypassed rule violations" notice on push is expected (`AGENTS.md`).
  - Follow the commit-trailer and token-accounting rules in
    `docs/claude-md/accounting-and-historian.md`. This clone used "No token
    accounting on this clone."
- **Rust rules:**
  - every `Result` handled by an explicit `match` (no `?`, `unwrap` or
    `expect` in new library code);
  - no macros, no `dyn`, no `Box`;
  - every changed function reached by a test in the same change.
- **Kovan-reviewed functions are closed to modification.** Check a folder's
  `review.md` before editing. `pimple_foam`, `turbulence`, `fvc` and the
  solvers had no review blocks on 2026-12-19.
- **Licence:** `esi.rs` is a translation of OpenFOAM, so it keeps its
  `GPL-3.0-only` header and attribution block. New test files are
  `AGPL-3.0-only`.
