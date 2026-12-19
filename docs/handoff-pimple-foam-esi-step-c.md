# Hand-off: the ESI `pimpleFoam` step (gh:#2148)

**State at `9f54e91d9` on `develop`, 2026-12-19**
(`outram-park-backend`). Research, education and V&V only.

This replaces the step C hand-off written earlier the same day (`8318f42c1`,
revised in `85ac7b7af` and `5141f2409`; `git log -p` on this file has them).
Since then, step C has been almost finished by three agents working in
parallel: the maintainer (`44db9777e`, `7c55acf93`), Claude (`2494263b6`,
`5141f2409`, `f3a9a9157`) and Gemini (`0d5fa2845`). **Pull before you
start, and say on gh:#2148 what you are taking.** Two agents had picked up
the same item before.

**Read this whole file, then the repository's `AGENTS.md` and
`crates/outram-foam-appbuilder-lib/AGENTS.md`, before changing code.** They
bind every agent. The root `CLAUDE.md`'s Part 1 holds the physics and
process rules ("Get the PROCESS right first", the V&V documentation rule,
"a doc claim contradicted by the code is a defect"); they apply whoever
does the work.

## 1. What the maintainer asked for

> "Step esi shld be default now, rename it to step and deprecate the old one,
> let's get bit identity for the gaps"

Asked how a call outside the ESI step's scope should behave, the maintainer
chose **"Error, migrate callers"**:

- `PimpleFoam::step()` and `step_flow()` are the ESI path only (done,
  `44db9777e`).
- A case outside its scope returns `AppBuilderError::UnsupportedScheme`. It
  never falls back silently to the old maths.
- A caller that still needs an uncovered feature switches **explicitly** to
  the deprecated `step_legacy()` / `step_flow_legacy()`, under
  `#[allow(deprecated)]` with a comment naming the feature it waits for. It
  moves back once that feature lands.

## 2. What the ESI step covers, and the evidence

Code: `crates/outram-foam-appbuilder-lib/src/solvers/pimple_foam/esi.rs`
(`PimpleFoam::step_esi`, which `step()` and `step_flow()` call). It builds
upstream's `fvMatrix` (diag, upper, lower, source, per patch
`internalCoeffs`/`boundaryCoeffs`) and follows v2506 `pimpleFoam`'s
operation order line by line. **The scope list in the module documentation
is the authority; keep it current.**

Every row is bit-identical (`to_bits`) to the real v2506 `pimpleFoam`
built here, in every compared value and every initial residual:

| feature | commit | case and test | values / residuals |
|---|---|---|---|
| Euler, Gauss linear, orthogonal Laplacian, closed box | `c979d63dd` | cavity, `upstream_cavity_esi_pimple` | 16 520 / 400 |
| zeroGradient U, fixedValue p, Gauss upwind | `d51eaa137` | channel dt 0.002 and dt 0.02 to t 0.4, `upstream_channel_esi_pimple` | 41 790 / 400 and 35 820 / 80 |
| corrected / uncorrected Laplacian, nNonOrthogonalCorrectors | `69ab59e73` | 5k pipe O-grid, nno 0 and 1, `upstream_pipe_esi_pimple` | 183 060 / 1 000 and 1 400 |
| `Gauss linearUpwind grad(U)` | `69ab59e73` | pipe, nno 1 | 183 060 / 1 400 |
| `Gauss linear limited c`, c in [0, 1] | `44db9777e`, fixed `5141f2409` | pipe at c 0.333 and 1 (Claude); c 0.5 with linearUpwind, 20 steps (Gemini, `0d5fa2845`) | 183 060 / 1 400; 183 060 / 140 |
| `relTol`, `UFinal`, `pFinal` | `44db9777e`, fixed `5141f2409` | pipe, p relTol 0.05 / pFinal 0, U relTol 0.1 / UFinal 0 | 183 060 / 1 400 |
| `backward` ddt | `f3a9a9157` | channel dt 0.002; pipe nno 1 | 41 790 / 400; 183 060 / 1 400 |

Refused with `UnsupportedScheme`, each pinned by a test:
- `consistent` and `frozenFlow`;
- a limited coefficient outside [0, 1] (upstream: FatalIOError);
- the Euler-only `ddtCorr` ablation with backward ddt.

Also refused, from the scope list rather than by a dedicated test:
- ddt other than Euler or backward;
- convection other than Gauss linear, upwind or linearUpwind;
- any gradient scheme but `Gauss linear`;
- a turbulence model, or `without_explicit_laminar_stress`;
- `nOuterCorrectors > 1`;
- cyclic, AMI or processor patches.

**Run the tests** with `cargo test --release -p outram-foam-appbuilder-lib
--test <name>` (everything is release, always):
`upstream_cavity_esi_pimple` (3), `upstream_channel_esi_pimple` (6),
`upstream_pipe_esi_pimple` (9, plus 1 `#[ignore]`d, about 6 min).

**Records:**
- `crates/outram-foam-appbuilder-lib/verification_and_validation/pimple_foam_vs_openfoam.md`,
  the five "ESI v2506 `pimpleFoam`" sections;
- `.../pimple_foam_esi_gh2148/`: README, `channel/` and `pipe/` (each with
  `PREDICTIONS.md`, outcomes included, and `reference/`), `scripts/`
  (`run_channel.sh <tag>`, `run_pipe.sh <tag>`; overrides `DDT`, `LAP`,
  `SOLN`), `upstream_build/`, `pimple_dump_probe/`.

## 3. What is left

### 3a. Decisions for the maintainer (ask; do not decide)

1. ~~**A `p` entry that names GAMG.** A non-final p solve reads `solvers["p"]`
   only when it names PCG (`PimpleFoam::p_non_final_controls`). Otherwise
   it uses `p_linear_solver` with relTol 0. `FvSolution::default()` names
   GAMG (relTol 0.01), so default callers take that path. The options are
   to refuse, to port GAMG (gh:#2148 item 6), or to keep the fallback and
   document it.~~ **DONE 2026-12-19** (maintainer: "Port GAMG, wire it in"):
   GAMG is ported (`outram_foam_basic_lib::ldu_matrix::solvers::gamg_openfoam`)
   and bit-identical to v2506 on the pipe (`5k_gamg_nno1`). `PimpleFoam::p_solver`
   runs it for a `GAMG` entry with `smoother GaussSeidel`. It refuses any other
   smoother, and it refuses a `GAMG` entry with none, as upstream does. That
   bare entry is what `FvSolution::default()` writes; `f28bd8771` made the
   default's callers call `apply_esi_pcg_solvers`.
2. ~~**Missing `UFinal` / `pFinal`.** The step falls back to
   `u_linear_solver` / `p_linear_solver` with relTol 0, where upstream
   stops with a fatal error. `FvSolution::default()` has neither entry.
   This is documented on `step_esi`, but not refused.~~ **DONE 2026-12-19**
   (`f28bd8771`): missing `UFinal`, `pFinal` or required `p` entries are
   refused. Callers built from `FvSolution::default()` call
   `PimpleFoam::apply_esi_pcg_solvers`.
3. **Energy.** `step()` is the ESI flow followed by `solve_energy`. The
   energy solve has not been compared with upstream in ESI order, and the
   `step()` doc comment does not say so yet.

### 3b. Caller migration (decision already made: error, then migrate)

| caller | today | to do |
|---|---|---|
| `cases::laminar_pipe`, `cases::lid_driven_cavity`, `wasm_pimple_3d_pipe`, `case_runner.rs`, `outram-foam-cli pimple_foam` | ESI via `step()` | nothing; an uncovered case errors, by design |
| `cases::double_pipe`, `solvers::cht_multi_region_foam` (call `step_flow()`, then their own energy) | ESI via `step_flow()` | check they need nothing `step_flow_legacy` did extra |
| dhoby-ghaut Foam Studio `engine.rs` (`run.step()`, about line 1750), settings `linearUpwindLimited` / `cellLimited` grad | ESI; **errors at run time** on a limited grad | move those settings to `step_legacy()` with a comment, or port `cellLimited Gauss linear` |
| Foam Studio `coil.rs` (`run.step()`, line 251); the coil record's `GaussLinearDeferred` ablation row (`main.rs:611`) | ESI; **the deferred row errors** | `step_legacy()` for good: not an OpenFOAM scheme |
| digital twin `hf_lf_double_pipe` (through `double_pipe`) | ESI | regenerate its committed dataset and record the moves |
| test `fv_scheme_selection` | both schemes on ESI (`f3a9a9157`) | nothing |
| tests `bdf2_temporal_order`, `turbulence_coupling`, `upstream_cavity_gh1363` | `step_legacy()` | stay: gh:#1067 pins measured on legacy; turbulence; icoFoam ablation |
| legacy arms of the three upstream ESI tests | `step_legacy()` | stay: they measure the legacy step on purpose |

Re-check with rust-analyzer `findReferences` on `PimpleFoam::step`,
`step_flow` and `run` before editing.

### 3c. Numbers that moved when `step()` became ESI

`44db9777e` changed what every `step()` caller computes, and nobody
re-measured those numbers. One is known:
`fv_scheme_selection`'s Ghia Re = 100 RMS went from 0.0363 (Euler, legacy)
to **0.0219** (ESI), recorded in that test's doc. Any other recorded number
from a `step()` caller is suspect until re-run, for example:
- the cavity and Ghia records in `verification_and_validation/`;
- the laminar pipe's Hagen–Poiseuille numbers;
- Foam Studio's coil record;
- the `hf_lf_double_pipe` dataset.

The root rule applies: re-measure, record old and new values, and never
re-pin to make a test pass.

### 3d. Later scope (gh:#2148 item 6, not step C)

~~GAMG,~~ (done 2026-12-19) `nOuterCorrectors > 1`, turbulence models, `cellLimited` gradients,
cyclic/AMI/processor patches, `adjustTimeStep`. No production caller uses
the first three today.

### 3e. Housekeeping still open

- The full workspace suite (`cargo test --workspace --lib --tests
  --release`) has **not** been run since `44db9777e`. Run it before calling
  step C done.
- `upstream_cavity_esi_pimple`'s `Cmp` struct has a field `n` that is never
  read (a warning since `c979d63dd`).
- The upstream build scripts (`upstream_build/`) have not been run end to
  end from an empty folder.
- `step_esi()` is public and not deprecated. Decide whether it stays as an
  explicit name or becomes an alias.

## 4. Findings worth knowing

- gh:#1162 (divergence at dt 0.02) and gh:#1167 (the 20k pipe with 0
  non-orthogonal correctors) are **upstream behaviour**: v2506 diverges on
  both. Both issues are closed.
- The legacy `fvc::ddt_corr` zeroes the `ddtCorr` coefficient on every
  boundary face; upstream zeroes it only where U is fixed. This is a tested
  defect, recorded in `ddt_corr.rs` and left in the deprecated path.
- The legacy `LaplacianCorrection::from_scheme` maps `limited 1` to
  corrected and `limited 0` to uncorrected. Upstream does not reduce
  exactly; the doc there is corrected.

## 5. How the work was done (keep doing it this way)

1. Read the upstream routine first (`$UPSTREAM_BUILD/OpenFOAM-v2506/src`).
2. Write the prediction (sign and size, with the reasoning) in the case's
   `PREDICTIONS.md`.
3. Make the upstream reference (§6).
4. Port in upstream's association order.
5. Compare bit patterns. On a mismatch, find the first differing term with
   the dump probe before changing anything.
6. Record the outcome, including the falsified ones, in `PREDICTIONS.md`,
   `pimple_foam_vs_openfoam.md`, the doc comments and gh:#2148.

## 6. Making a new upstream reference

1. **Build ESI v2506 once.** Follow
   `.../pimple_foam_esi_gh2148/README.md`, "Building upstream". The committed
   scripts have not been run end to end from an empty folder (said there).
2. **Copy a case folder** (`channel/` or `pipe/`), change only what the test
   is about, and add a `run` line to the matching `scripts/run_*.sh`.
   `run_pipe.sh <tag>` runs a single case.
3. **Write `PREDICTIONS.md` before the run:** sign and size, with the
   reasoning. Then add an "Outcomes" table after the run. Of the 13
   predictions so far (channel Q1–Q6, pipe P1–P7), seven were falsified or
   only partly held (Q2, Q3, Q4, Q6, P2, P3, P5), and that is recorded; it
   is the point.
4. **Write the test** on the pattern of `tests/upstream_pipe_esi_pimple.rs`.
   - Compare bit patterns (`to_bits`): every value of every snapshot, and
     every initial residual in order.
   - Print the first differing value per field.
5. **If it is not bit-identical,** build the dump probe
   (`pimple_dump_probe/`), run it on the case, and compare term by term from
   the top of `UEqn.H`. The first term that differs is where the port departs
   from upstream.

## 7. Traps already found (each one cost time)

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
- **`GREAT` is 1e15 in v2506, not 1e300** (`doubleScalar.H`; `VGREAT` is
  1e300). The first backward step uses it, so it is Euler to a few ulp, not
  exactly (2.7e-13 of max on the pipe at dt 2; exact on the channel at dt
  0.002, where `coefft` rounds to 1).
- **`limited 1` is not `corrected`.** `limitedSnGrad` always applies
  `min(c|snGrad|/((1-c)|corr| + SMALL), 1)`, which is below 1 where
  `|snGrad| < 1e-15`. Mapping c = 1 to plain corrected left 181 894 of 183 060 values different.
- **Read a convergence test before trusting it.** `relTol` stops a solve at
  `residual < relTol*initial` only when `relTol > SMALL`
  (`SolverPerformance.C:78-85`).
- **Counting a symbol is not checking a default.** Read what a constructor
  actually sets (root `CLAUDE.md`, the URR story).

## 8. Housekeeping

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
