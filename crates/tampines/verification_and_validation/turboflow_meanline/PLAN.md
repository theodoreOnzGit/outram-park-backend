# Mean-line axial turbine port: predeclared plan (gh:#2043)

> **Research, education and V&V only.** AI-written, 2026-12-03; not reviewed
> by a human. Written **before any Rust of the port exists**. Gates do not
> move after a run; if a gate fails, the port (or the protocol) is wrong.

## What is ported, and from where

TurboFlow (`turbo-sim/TurboFlow`, commit `cd4b28b`, 2026-11-05), MIT licence,
(c) 2024 Lasse Borg Anderson, Roberto Agromayor, Fredrik Haglind, Lars Nord.
Method paper: Anderson et al. (2024), *J. Turbomach.* 147, 041002,
doi:10.1115/1.4066741. Only the axial turbine performance analysis is ported:
geometry, velocity triangles, cascade inlet/throat/exit/interspace, blockage,
deviation, loss models and choking. TurboFlow's centrifugal compressor, design
optimisation and plotting are not ported.

Destination: `crates/tampines/src/turbomachinery/meanline_axial/`, **beside**
`tampines_steam_tables::steam_turbine_equations::mean_flow_stages` (gh:#164),
which is not changed (decision recorded on gh:#2043).

## The reference

`crates/tampines/dev/turboflow_reference/generate.py` runs TurboFlow
unmodified from a clone outside the repository and writes
`reference/*.json` (committed). Each file records its environment:
Python 3.11.18, numpy 1.26.4, scipy 1.17.1, CoolProp 6.8.0
(`442e8bd2`), Linux x86-64.

- `geometry_<config>.json`: the geometry input and `calculate_full_geometry`'s
  output for the three Kofskey configurations.
- `point_<case>.json`: a converged operation point. It holds the unknown vector
  `x` (TurboFlow's scaled variables, with their keys), the residual vector, and
  TurboFlow's own result tables at the root (`plane`, `cascade`, `stage`,
  `overall`). It also holds the residual and tables at an **off-root** point,
  `0.97 x`, so the residual mapping is tested away from zero too.
- Cases: Kofskey 1972 one stage at the design point and at total-to-static
  pressure ratios 1.6, 3.0 and 4.5 (subsonic to choked); the Kacker-Okapuu and
  Moustapha loss models and the Ainley-Mathieson and zero-deviation models at
  the design point (Benner and Aungier are the configuration's own); all three
  choking criteria; the Kofskey 1972 two-stage and Kofskey 1974 design points;
  and a steam case on the one-stage geometry (water, 573.15 K, 10 bar, pressure
  ratio 2), which is code-to-code only.

## Gates (fixed now)

| # | Layer | Compared | Gate |
|---|---|---|---|
| G1 | Fluid properties (#2046) | `outram-park-fork-coolprop` air and water against CoolProp 6.8.0 at each reference state: the state at `(T, rho)`, then each flash TurboFlow uses (`(h, s)`, `(p, s)`, `(h, p)`, `(p, T)`, `(rho, h)`) | **Reported, not gated** at 1e-9. A pre-check on 2026-12-03 gave air: every property within 5e-16 relative at `(T, rho)`. Water thermal conductivity differs by up to 2.1e-3 (critical enhancement); viscosity within 4e-12 |
| G2 | Geometry (#2045) | every key of `calculate_full_geometry` | **1e-12 relative** (only `pi`, `cos`, `arccos`, `arctan` in degrees: round-off) |
| G3 | Residual at identical unknowns (#2047-#2050) | TurboFlow's residual vector and every numeric column of `plane` and `cascade`, at the root and off it, for every case | **1e-9 relative** on each quantity, against max(\|ref\|, the quantity's scale). Each column over 1e-12 is reported with its cause |
| G4 | Converged solve (#2050) | the port solves ~~from TurboFlow's own initial guess~~ **from the off-root point `0.97 x`** (amended 2026-12-03, before any G4 run: see below); compare `x` and `overall` (mass flow, efficiencies, power) | **1e-6 relative**, TurboFlow's solver tolerance on the residual norm |
| G5 | Validation (#2051) | the port against the Kofskey measurements (mass flow, efficiency, exit angle) over each published map | **Not a pass/fail gate.** Predictions written beside this plan before the run; TurboFlow's own error quoted beside the port's |

A difference larger than a gate is a defect in the port, or a difference in
the fluid layer that G1 must explain. It is never fixed by moving a gate.

### Amendments (2026-12-03)

**G3, three families over 1e-9, judged against a measured cause** (written
**after** the G3 run, to report it). The G3 run found every quantity within 1e-9 except `cascade.dh_s`, the
critical-mass-flow residual `L*`, and, on steam only, pressure-scaled
quantities (`overall.PR_tt`, stagnation compressibilities). The gate is
**not** met for them and is not moved. Each was traced to CoolProp's `(h, s)`
flash closure, measured from the references themselves (README, G3), and the
test judges each against 10x its measured cause. ~~**This is a proposal pending
the maintainer.**~~ **Accepted by the maintainer, 2026-12-03** (gh:#2050).

**G4 start point and solver** (written **before** any G4 run). ~~The port solves from TurboFlow's own initial
guess.~~ TurboFlow's initial guess is not in the references: its default is a
Latin-hypercube heuristic with random samples, so it cannot be reproduced. The
port starts from the off-root point `0.97 x` already in each reference. The
solver is Newton with a forward-difference Jacobian (PETIR's GSL
`fdjacobian`) and backtracking, because the workspace has no port of MINPACK's
`hybrd` (TurboFlow's default `root(method='hybr')`); the root does not depend
on the solver. Stopping: max |residual| <= 1e-11, at most 50 iterations.

**G4 predictions, written before the run.** (1) Every case converges in under
15 Newton iterations. (2) On the 11 cases without the critical-mass-flow
criterion, `x` and `overall` agree with TurboFlow to better than 1e-7: the
references stop at max |residual| <= 2.6e-7 and the port's root is the exact
one, so the gap is TurboFlow's own convergence error, mapped through a
Jacobian of order 1. (3) On the three critical-mass-flow cases (`k1_choke_
critical_mass_flow_rate`, `k2_design`, `k74_design`) the gap is larger, up to
1e-6 on `x` and possibly beyond it on `v_crit_in` and `s_crit_throat`,
because TurboFlow's `L*` carries a noise floor up to 3.4e-6 (G3).

## Order

#2045 geometry, #2046 fluid layer, #2047 flow model, #2048 deviation, #2049
losses, #2050 choking and the solve, #2051 validation. Push to `develop` after
each child.

### G4 amendment: re-converged TurboFlow roots (2026-12-03, before the G4 re-run)

The first G4 run missed 1e-6 on two critical-mass-flow cases. The gap
equalled TurboFlow's own stopping error. Restarting TurboFlow's solver
(`hybr`, its default tolerance 1e-6) **from its own stored root** lands
1.7e-8 to 6.0e-8 from the port's root on both cases. Tighter tolerances
(1e-9, 1e-11) do not converge further: TurboFlow reports failure there,
stopped by its own `L*` noise at a residual of about 3e-8. So the stored
roots are under-converged, which is a defect of the reference procedure
(one `hybr` pass from a random start). **Changed:** G4 compares against
`root_reconverged`: TurboFlow restarted once from its stored root at its
default options, written by `dev/turboflow_reference/reconverge_roots.py`
into each `point_*.json`. Nothing G3 reads is changed. **Unchanged:** the
gate, 1e-6 relative on `x` and `overall`. **Prediction:** all 14 cases within
1e-6; the two critical-mass-flow cases near 1e-7 or below.

## G5 protocol and predictions (written 2026-12-03, before any G5 run)

**Data.** The digitised Kofskey measurements TurboFlow ships
(`validation_cases/axial_turbine/*/experimental_data/*_raw.xlsx`, MIT, from
the public NASA reports Kofskey & Nusbaum 1972, NASA TN D-6967, and Kofskey
et al. 1974, NASA TM X-2961/E-7776). Raw points only, not TurboFlow's
interpolated sheets. They are extracted to `reference/` with their
provenance. First the one-stage Kofskey 1972 turbine, at speed lines 70, 90,
100 and 110 % (TurboFlow's own `quantify_error.py` choice): mass flow,
torque, total-to-static efficiency and absolute exit flow angle at each
measured `(PR_ts, speed)`. Then the two-stage turbine (mass flow, torque,
exit angle).

**Port runs.** At each measured point, `MeanlineProblem::solve` is run,
continuing along each speed line from the converged neighbour. The first
point of a line starts from the design root. **TurboFlow runs** at the same
points, through `compute_performance`, so its own error stands beside the
port's.

**Error measures (TurboFlow's).** Mass flow and torque:
`(exp - sim) / exp` in %. Efficiency: in percentage points. Exit angle: in
degrees. Reported per speed line: the mean and worst, and the share of points
within 2.5, 5 and 10 % (`quantify_error.py`).

**Predictions.**
1. Wherever both converge, the port and TurboFlow agree to 1e-5 relative on
   every reported quantity (G4 gave up to 4.4e-6).
2. One stage, mass flow: at least 80 % of points within 2.5 %, all within
   5 %.
3. One stage, torque: at least 70 % within 5 %. The worst is at 70 % speed.
4. One stage, exit angle: mean |error| under 5 degrees, worst under 15.
5. One stage, efficiency: within 5 points at 90-110 % speed for most
   points. Worse at 70 %.
6. The port's Newton converges on at least 95 % of points. Failures, if
   any, are beyond choking at the highest pressure ratios.
7. Two stage: mass flow within 5 % on most points; larger errors than one
   stage on torque and angle.

**Not a pass/fail gate.** Any miss of a prediction is reported as it is.

## G5, Kofskey et al. (1974) (gh:#2052): protocol and predictions (written 2026-12-03, before any run)

**Data.** `Kofskey1974/experimental_data/experimental_data_Kofskey1974_raw.xlsx`,
sheet `Interpolated pr_ts`, speed lines 70, 90, 100 and 105 % (TurboFlow's
`quantify_error.py` choice). The report gives *equivalent* mass flow and
torque against the total-to-total pressure ratio. TurboFlow converts them to
the test inlet (108.2 kPa, 310 K) with constant factors: 1.029874 on mass
flow, 1.067529 on torque. It also interpolates the total-to-static ratio
(`pressure_ratio_ts_interp`). Checked here against the NASA definitions
`w_eq = w sqrt(theta) / delta` and `tau_eq = tau / delta`, with
`delta = p0 / 101 325 Pa` and `theta = T0 / 288.15 K`. These give 1.0295 and
1.0679, the same to 0.03 %; the residue is the `epsilon` and critical-velocity
corrections. The exit angle and efficiency come from the same sheet's
measured `pressure_ratio_ts` columns.

**Predictions.**
1. The port and TurboFlow agree to 1e-5, angles on a 1-degree floor, wherever
   both converge.
2. Mass flow within 5 % at most points.
3. Torque within 10 % at most points, worse than on the 1972 one-stage
   machine.
4. Exit angle: mean |error| under 5 degrees.
5. Efficiency within 5 points at most points.
6. With the upward and downward sweeps, the port converges on at least 95 %
   of points.
