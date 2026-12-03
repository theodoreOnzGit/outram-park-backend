# Mean-line axial turbine (TurboFlow port): V&V record (gh:#2043)

> **Research, education and V&V only.** AI-written port and record, not
> reviewed by a human. Plan and gates, fixed before the port:
> [`PLAN.md`](PLAN.md). Reference harness: `crates/tampines/dev/turboflow_reference/`.

Code: `crates/tampines/src/turbomachinery/meanline_axial/`. Reference:
TurboFlow `cd4b28b`, run unmodified (Python 3.11.18, numpy 1.26.4, scipy
1.17.1, CoolProp 6.8.0).

Reproduce: `cargo test --release -p tampines --lib -- turbomachinery --nocapture`.

## G2: geometry (gh:#2045), 2026-12-03

**Methodology.** For the three Kofskey configurations, every key of
`calculate_full_geometry` (areas, mean, hub, tip and shroud radii at inlet,
throat and outlet, heights, flaring and gauging angles, and the ratios),
cascade by cascade, plus `number_of_stages`. Relative difference; gate 1e-12.
Test: `geometry::tests::full_geometry_matches_turboflow`.

**Result. PASS.** 330 values compared. The worst relative difference is
**2.6e-16**, one ulp (Kofskey 1974 rotor gauging angle, -55.607625027062460
against -55.607625027062475). The cause is `acos` from glibc libm (numpy)
against musl `libm` (PETIR). Every other value is bit-identical.

**What it adds to the turbine (gh:#166).** Areas follow each row's own
annulus. On the two-stage machine the annulus area grows from 21 468 mm² at
the first stator inlet to 32 678 mm² at the last rotor outlet.

**Pictures, for review** (drawn from the assembled `TurbineGeometry`, not
from the inputs): `meridional_kofskey1972_1stage.png`,
`meridional_kofskey1972_2stage.png` and `meridional_kofskey1974.png`, with
their SVGs.
- **What each shows:** each row's hub and tip lines, the shroud line where
  there is tip clearance (dashed), and the throat station with its mean
  radius.
- **Checked by eye:**
  - stators and rotors alternate;
  - the annulus opens toward the exhaust;
  - rotor clearances of 0.30 mm and 0.38 mm sit above the blade tip;
  - the throat sits at 5/6 of each row's axial chord.
- **Not checked:** the axial gaps between rows. They are a drawing choice (the
  geometry carries no axial spacing), stated on the image.

## G1: fluid-property layer (gh:#2046), 2026-12-03

**Methodology.** Code: `meanline_axial::fluid::TurboFluid`. It covers
TurboFlow's five input pairs: `PT`, `PSmass`, `HmassP`, `DmassHmass` and
`HmassSmass`.
- **Starts:** each pair starts from the fork's own flash. The fork has no
  `(h, s)` flash, so that pair starts from a Newton iteration on pressure
  along the isentrope.
- **Polish:** every pair is then polished by Newton in CoolProp's own
  variables `(T, rho)`, with analytic Helmholtz partials, to round-off.
- **Comparison:** at every station of every reference point (120 states, air
  and water, static and stagnation), the `(h, s)` flash and all 20 properties
  TurboFlow records against CoolProp 6.8.0. Test:
  `fluid::tests::g1_fluid_layer_against_coolprop`.
- **Gate:** G1 is reported, not gated, per the plan.

**Result.**

| Property | Worst relative difference |
|---|---|
| Every property except the two below | **6.6e-15** (a few ulp) |
| Water's generalized quality | **6.5e-11** (the fork's saturation solve) |
| Water's thermal conductivity | **8.5e-5** |

Water's conductivity differs because the fork deliberately omits water's
IAPWS `lambda_2` critical enhancement (`outram-park-fork-coolprop/src/transport.rs`).
TurboFlow's axial turbine never reads conductivity, so G3 excludes water's
conductivity columns for that reason.

**Two findings on the way:**
1. **The fork's `(p, s)` and `(p, h)` flashes stop at a temperature step of
   1e-11 T** (`flash.rs`, `solve_pt_outer`). That leaves about 1e-12 in T, and
   it is why every pair is polished: without the polish, an outer Newton on
   `h(p, s)` cannot converge below that noise. This was found when the first
   `(h, s)` flash failed to converge.
2. **At 1 bar, a superheated-steam entropy can fall inside the dome**, which
   the fork's `(p, s)` flash refuses. So the `(h, s)` start tries 1, 10, 100
   and 0.1 bar in turn.

No-std check: `cargo check --release -p tampines --lib --no-default-features
--target x86_64-unknown-none` passes.

## G3: residual system at identical unknowns (gh:#2047–#2050), 2026-12-03

**Methodology.** For each of the 14 reference points the port builds the
same geometry, operating point and options, and evaluates the residual system
at TurboFlow's root `x` and at `0.97 x`. It compares the reference values, the
residual vector (by name, scale 1), and every numeric column of the `plane`
and `cascade` tables. Each entry is judged against `max(|ref|, max |column|)`
(loss errors, which are residuals, on scale 1). At the root it also compares
`overall` and `stage`. Skipped: `converged*` and `identifier*`, and water
conductivity (G1). Gate: 1e-9 relative.
Test: `turbine_tests::g3_residual_system_matches_turboflow_at_identical_unknowns`.

**Result.** **23 371 quantities compared; 23 331 within 1e-9** (worst
9.9e-10). **40 are over the gate.** All 40 fall in three families, and each
family has a cause measured from the references themselves:

| Family | Cases | Gap | Measured cause | Gap / cause |
|---|---|---|---|---|
| `cascade.dh_s` | air, 11 cases | 2.6e-6 to 8.2e-6 J/kg (up to 3.2e-9 rel.) | CoolProp's `(h, s)` flash misses the requested entropy by 1.6e-12 to 4.6e-12 relative (plane `s` against TurboFlow's own `s_out`). At fixed `h` that moves `p`, and `dh_s = h - h(p, s_in)` by about `T ds` ≈ 2e-6 J/kg | 0.77 to 2.73 |
| `cascade.dh_s`, `overall.PR_tt`, stagnation compressibilities and bulk moduli | steam | `dh_s` up to 4.9e-5 J/kg (3.8e-9 rel.); `PR_tt` 1.1e-9 rel. | The same closure is 7.1e-11 relative on steam (5e-7 J/(kg K)), and it predicts `dp/p = ds/(Z R)` = 1.1e-9 | 0.06 to 1.94 (`PR_tt`: 1.00) |
| residual `L*` (critical mass flow) | `k1_choke_critical_mass_flow_rate`, `k2_design`, `k74_design` | 2.2e-9 to 1.2e-6 abs. | TurboFlow's **own** `L*` moves by up to 2.3e-6 when its inputs change by 1e-12 relative (3.4e-6 with a 1e-10 probe), a physically null change (`dev/turboflow_reference/noise_floor.py`, stored in `reference/noise_floor.json`). `L*` is a combination of finite differences with a 1e-4 step, which amplifies the flash closure | 0.01 to 0.73 |

The test judges each family against 10x its measured cause. **The gate is not
met as written for these 40.** ~~That judgement is a proposal for the
maintainer (PLAN.md, amendments).~~ Judging them against their measured cause
was **accepted by the maintainer on 2026-12-03** (gh:#2050).

**What was tried and rejected.** (1) A *uniform* 3e-12 shift of every entropy
in the port. It was predicted to reproduce the gaps, and it did not: `dh_s`
moved 3e-12, `L*` at most 1.8e-10. A uniform shift cancels; CoolProp's closure
differs flash by flash (`turbine_tests::g3_noise_floor_from_flash_closure`).
(2) A noise-floor probe at 1e-14. It under-samples: CoolProp takes the same
iterations, so its closure barely moves. On `k74_design` off-root it gave
5.8e-8 for `L*_1`, against 2.3e-6 at 1e-12, and the port's gap there
(1.2e-6) was over 10x the first and under the second. The probe step was
changed **after** seeing that failure. The reason is stated here so a
reviewer can judge it.

**Port defect found by G3 and fixed in this change.** The `(h, s)` flash
start (`fluid.rs`) refused the steam case. Its isentrope Newton step was
clamped to `0.1 p`, which landed inside the two-phase dome. A step the
`(p, s)` flash refuses is now halved towards the last good pressure.

## G4: converged solve (gh:#2050), 2026-12-03

**Result. PASS** against re-converged TurboFlow roots (amended protocol,
PLAN.md, written before this run). The port solves from `0.97 x` to max
|residual| <= 1e-11. TurboFlow is restarted once from its stored root
(`dev/turboflow_reference/reconverge_roots.py`, its default `hybr` at
tolerance 1e-6). All 14 cases are **within 1e-6**: worst `x` **6.0e-8**
(`k2_design`, `w_crit_throat_4`), worst `overall` **1.5e-7** (`k2_design`,
`exit_flow_angle`). Off the critical-mass-flow cases, every case is within
1.1e-9 on `x` and 1.2e-9 on `overall`. The prediction (all within 1e-6,
critical-mass-flow cases near 1e-7 or below) held.
Test: `turbine_tests::g4_converged_solve_matches_turboflow`.

| Case | Port iterations | TurboFlow max \|res\| (re-converged) | Worst `x` | Worst `overall` |
|---|---|---|---|---|
| k1_design | 5 | 1.2e-10 | 9.8e-10 | 4.4e-11 |
| k1_pr1.6 | 4 | 3.2e-11 | 1.1e-9 | 1.8e-10 |
| k1_pr3.0 | 4 | 1.6e-10 | 8.2e-10 | 8.8e-11 |
| k1_pr4.5 | 4 | 1.2e-10 | 8.2e-10 | 3.6e-11 |
| k1_loss_kacker_okapuu | 4 | 1.4e-10 | 6.9e-10 | 1.8e-10 |
| k1_loss_moustapha | 4 | 2.1e-10 | 5.3e-10 | 8.8e-11 |
| k1_dev_ainley_mathieson | 4 | 1.3e-10 | 9.9e-10 | 8.4e-11 |
| k1_dev_zero_deviation | 4 | 9.8e-11 | 9.2e-10 | 4.0e-11 |
| k1_choke_critical_mass_flow_rate | 6 | 7.1e-8 | 4.9e-8 | 1.6e-8 |
| k1_choke_critical_mach_number | 5 | 1.2e-10 | 9.8e-10 | 4.4e-11 |
| k1_choke_critical_isentropic_throat | 4 | 1.4e-10 | 8.4e-10 | 6.7e-11 |
| k2_design | 8 | 9.3e-8 | 6.0e-8 | 1.5e-7 |
| k74_design | 9 | 7.4e-7 | 1.8e-8 | 2.0e-9 |
| k1_steam | 5 | 7.7e-12 | 7.4e-10 | 1.2e-9 |

**Why the protocol changed.** The first G4 run (below, struck through)
compared against the roots `generate.py` stored. Those come from one `hybr`
pass from a random start, which stopped up to 1.4e-6 short on the
critical-mass-flow cases. Restarting TurboFlow from its own root lands
1.7e-8 to 6.0e-8 from the port's root. Tighter TurboFlow tolerances (1e-9,
1e-11) report failure there: its `L*` noise stops it near a residual of 3e-8.
The reference was under-converged; the gate stays at 1e-6.

### ~~First run, against the stored single-pass roots~~ (superseded 2026-12-03)

~~**Methodology.** `MeanlineProblem::solve` starts from `0.97 x` and runs Newton~~
~~with a forward-difference Jacobian and backtracking to max |residual| <=~~
~~1e-11, at most 50 iterations. TurboFlow's own start is random and its~~
~~`hybr` is not ported (PLAN.md, amendment written before the run). It~~
~~compares the converged `x` (relative to `max(|x|, 1e-3)`) and every `overall`~~
~~quantity with TurboFlow's root. Gate: 1e-6 relative.~~
~~Test: `turbine_tests::g4_converged_solve_matches_turboflow`.~~

~~**Predictions (PLAN.md, before the run) against the result.**~~

| Prediction | Result |
|---|---|
| Every case converges in under 15 iterations | **Held**: 4 to 9 iterations, final max \|residual\| 8e-15 to 8e-12 |
| Better than 1e-7 off the critical-mass-flow cases | **Missed on one**: `k1_dev_zero_deviation` 2.3e-7 (`w_crit_throat_1`); the other 10 are at or below 4.3e-8 |
| Up to about 1e-6 on the critical-mass-flow cases | **Held in kind, over the gate on two**: `k1_choke_critical_mass_flow_rate` `x` 1.4e-6 (`s_out_2`); `k2_design` `overall.exit_flow_angle` 4.4e-6 (`x` 5.2e-7); `k74_design` 1.6e-7 |

| Case | Iterations | Worst `x` | Worst `overall` |
|---|---|---|---|
| k1_design | 5 | 2.6e-8 | 4.9e-9 |
| k1_pr1.6 | 4 | 9.8e-10 | 2.6e-10 |
| k1_pr3.0 | 4 | 8.3e-10 | 6.1e-11 |
| k1_pr4.5 | 4 | 9.3e-10 | 6.0e-11 |
| k1_loss_kacker_okapuu | 4 | 8.6e-10 | 1.7e-10 |
| k1_loss_moustapha | 4 | 5.7e-10 | 7.0e-11 |
| k1_dev_ainley_mathieson | 4 | 4.3e-8 | 2.9e-9 |
| k1_dev_zero_deviation | 4 | 2.3e-7 | 1.4e-8 |
| k1_choke_critical_mass_flow_rate | 6 | **1.4e-6** | 4.9e-7 |
| k1_choke_critical_mach_number | 5 | 2.6e-8 | 4.9e-9 |
| k1_choke_critical_isentropic_throat | 4 | 8.5e-10 | 2.7e-10 |
| k2_design | 8 | 5.2e-7 | **4.4e-6** |
| k74_design | 9 | 1.6e-7 | 7.2e-8 |
| k1_steam | 5 | 3.0e-9 | 1.2e-9 |

~~**Interpretation.** G3 shows the port reproduces TurboFlow's residuals at~~
~~TurboFlow's `x`, so a G4 gap can only be **where the root is**. TurboFlow~~
~~stopped with max |residual| up to 2.6e-7. Mapping its own residual and noise~~
~~floor through the port's Jacobian, `sum_j |J^-1_ij| (|r_j| + floor_j)`, bounds~~
~~how far its root can sit from the exact one. The worst gap divided by that~~
~~bound is **1.00** on both over-gate cases. Across all 14 cases it ranges from 0.6 to~~
~~2.8, and it is above 1 only where the gap itself is below 1e-9. The~~
~~gap *is* TurboFlow's stopping error. G4's 1e-6 on `x` assumed that a 1e-6~~
~~residual tolerance gives a 1e-6 root, which a Jacobian with large inverse~~
~~entries does not guarantee. The test passes a case within 1e-6 or within that~~
~~bound. As in G3, this is **a proposal for the maintainer**.~~

## Upstream behaviour ported as it is (gh:#2049, #2050)

1. **Benner incidence sign** (`loss_model_benner.get_incidence_loss`):
   `cascade_type = ['cascade_type']` is a list literal, so the sign factor
   is -1 for every cascade, rotors included. It is ported as `LossModel::Benner`.
   `LossModel::BennerRotorSignCorrected` is the fix, beside it and not
   compared with TurboFlow. On k1 design it changes only the rotor's
   incidence loss (`options_beyond_the_references`).
2. **Tuning factors do not reach `loss_total`.** They are applied after the
   model sums the total, so the solved loss error ignores them.
3. **`efficiency_ts_drop_losses = 1 - efficiency_ts - drop_kinetic`**
   subtracts a percentage from a fraction (k1 design: -77.93).
4. **`critical_mass_flow_rate` reads the last finite-difference state.** The
   critical Mach number, the critical mass flow and every `critical_*` column
   come from the evaluation with `s_crit_throat` perturbed, not from `x_crit`.
5. **Moustapha's range checks** `raise Warning(...)` and abort the
   evaluation. The port returns `TampinesError::Unphysical`.
6. **`'crit' and cascade in key`** reduces to `cascade in key`. With ten or
   more cascades, `_1` also matches `_10`. No reference has more than four.

## G5: validation against Kofskey & Nusbaum (1972) (gh:#2051), 2026-12-03

**Methodology.** The measurements are the digitised points TurboFlow ships, taken from the
public NASA TN D-6967. They are the one-stage turbine (mass flow, torque,
total-to-static efficiency, absolute exit angle) and the two-stage turbine
(mass flow, torque, exit angle, sheet `scaled`), at speed lines 70, 90, 100
and 110 %, with one operating point per measured `(PR_ts, speed)`.
`dev/turboflow_reference/kofskey_validation.py` extracts them and runs
TurboFlow at every point (`reference/kofskey_validation.json`). The port
solves each point by continuation along its speed line
(`validation_tests.rs`, behind `long-tests`, about 8 minutes). Errors use
TurboFlow's measures: mass flow and torque in % of the measurement,
efficiency in points, angle in degrees and as TurboFlow's `cos` error in %.
**Not a pass/fail gate**: the predictions in PLAN.md were written before the
run.

**One stage** (124 points; port converged 124, three of them only on the
downward pass described below; TurboFlow 123). The rows below are the port's
numbers. At 90 % speed the port has the four points TurboFlow did not
converge on or covered only once; elsewhere its errors are TurboFlow's own
to the printed precision.

| Quantity | Speed % | Mean \|error\| | Worst | Within 2.5 / 5 / 10 % | n |
|---|---|---|---|---|---|
| Mass flow (%) | 70 / 90 / 100 / 110 | 1.13 / 0.93 / 1.03 / 1.08 | -2.12 / -1.94 / -2.05 / -1.91 | 100 / 100 / 100 at every speed | 8 / 9 / 10 / 10 |
| Torque (%) | 70 / 90 / 100 / 110 | 1.04 / 1.64 / 1.17 / 0.57 | +3.47 / +2.71 / +2.38 / +1.07 | 82, 77, 100, 100 within 2.5; all within 5 | 11 / 13 / 13 / 11 |
| Efficiency (points) | 70 / 90 / 100 / 110 | 1.31 / 1.87 / 1.71 / 1.10 | +2.16 / +2.50 / +2.82 / +1.90 | all within 5 | 19 / 22 / 23 / 21 |
| Exit angle (deg) | 70 / 90 / 100 / 110 | 1.45 / 1.08 / 1.17 / 3.47 | +2.69 / -1.46 / -4.03 / +6.63 | all within 10 | 10 / 10 / 9 / 10 |

**Two stage** (133 points; both converged on all). Again identical to
TurboFlow's errors. The sheet has no efficiency.

| Quantity | Speed % | Mean \|error\| | Worst | Within 2.5 / 5 / 10 % | n |
|---|---|---|---|---|---|
| Mass flow (%) | 70 / 90 / 100 / 110 | 1.56 / 0.98 / 0.82 / 0.74 | -2.18 / -1.37 / -0.98 / -0.97 | all within 2.5 | 8 / 6 / 6 / 8 |
| Torque (%) | 70 / 90 / 100 / 110 | 2.50 / 0.93 / 1.06 / 2.47 | -3.85 / -5.31 / -4.17 / +6.00 | 46, 92, 85, 71 within 2.5; all within 10 | 13 / 13 / 13 / 14 |
| Exit angle (deg) | 70 / 90 / 100 / 110 | 1.68 / 2.41 / 1.96 / 2.63 | +3.89 / -5.43 / -4.61 / -4.22 | all within 10 | 11 / 13 / 13 / 15 |

**Predictions against results.**

| # | Prediction (PLAN.md, before the run) | Result |
|---|---|---|
| 1 | Port and TurboFlow agree to 1e-5 relative wherever both converge | **Missed as written.** The two-stage exit angle at 110 %/PR 4.635 is 0.0099 deg, and there the port and TurboFlow differ by 3.3e-7 deg, which reads 3.4e-5 relative. With the angle on a 1-degree floor (a change made **after** the run), the worst is 1.2e-6 (one stage) and 3.8e-6 (two stage). The test asserts the latter measure |
| 2 | One stage, mass flow: >= 80 % within 2.5 %, all within 5 % | **Held**: all within 2.5 % (worst -2.12 %) |
| 3 | One stage, torque: >= 70 % within 5 %; worst at 70 % speed | **First half held** (all within 5 %). **Second half held for the single worst** (+3.47 % at 70 %), but the worst *mean* is at 90 % (1.64 %) |
| 4 | One stage, exit angle: mean under 5 deg, worst under 15 | **Held**: mean at most 3.47, worst 6.63 deg (110 %) |
| 5 | One stage, efficiency within 5 points at 90-110 %; worse at 70 % | **First half held** (worst 2.82). **Second half missed**: 70 % has the second-smallest mean error |
| 6 | Port converges on >= 95 % of points; failures beyond choking | **Share held**: the upward sweep converged at 121/124 and 133/133 points. **Location missed**: the three upward failures were at 90 % speed, PR 2.591-2.592, *at* the choking switch, not beyond it. A downward sweep converged all three (below) |
| 7 | Two stage: mass flow within 5 %; torque and angle worse than one stage | **Mass flow held** (all within 2.18 %). **Torque held** (worst +6.00 %, means up to 2.50). **Angle mixed**: means are larger at 90-110 %, but the worst (-5.43 deg) is smaller than the one-stage worst |

**Interpretation.** The port reproduces TurboFlow's validation. Against the
measurements, mass flow is within 2.2 %, torque within 6 %, efficiency within
3 points and the exit angle within 7 degrees, on both machines. These are
TurboFlow's own errors. The port adds no error of its own beyond 4e-6. The three
points the upward sweep missed are explained below.

**The two-branch finding (2026-12-03).** At 90 % speed, PR 2.59, the
rotor's exit Mach number reaches the critical one (0.9391). The
`critical_mach_number` choking residual changes form there: below the
switch it is `cos(beta_model) - cos(beta)`, above it `Ma_throat* - Ma_crit`.
The two do not meet, so the residual is discontinuous. Swept upwards in
PR, the subsonic root ends at the switch and Newton (and a
Levenberg-Marquardt fallback, tried and reverted) stalls on the kink with a
residual of 1.6e-4. Swept downwards from PR 3.0, the choked branch carries
on below the switch to at least PR 2.588 (mass flow 2.736049 kg/s, equal to
TurboFlow's own there). The model therefore has two branches over a small
PR band, a property of TurboFlow's criterion rather than of the port.
TurboFlow, starting from the closest solved point, lands on the choked
branch, and itself fails at PR 2.5914. The validation now sweeps each speed
line upwards, then, where a point failed, downwards from the highest point
that converged.

## G5: validation against Kofskey et al. (1974) (gh:#2052), 2026-12-03

**Methodology.** As for 1972 (above), on the single-stage turbine of
Kofskey et al. (1974), NASA TM X-2961. The speed lines are 70, 90, 100 and
105 %, with 120 operating points. The report gives equivalent mass flow and
torque against PR_tt. TurboFlow converts them to the test inlet with factors
1.029874 and 1.067529 and interpolates PR_ts. Those factors agree with
`delta / sqrt(theta)` and `delta` from the NASA definitions to 0.03 %
(PLAN.md). There is no efficiency at these speed lines. The digitised angles
have the opposite sign convention to the model (+37 deg measured where the
model gives a negative angle), so the degree error is taken on magnitudes;
TurboFlow's `cos` error is sign-insensitive.

**Two roots at one operating point.** The first run disagreed with TurboFlow
by up to 2 deg along the 100 and 105 % lines. Below choking the mass flows
also differed by up to 2e-4; when choked they were equal (2.330112 kg/s),
while the angles still differed. At the design point, PR 2.144, the
port reaches two converged roots depending on where it starts. From the
design root it gets mass flow 2.326296 and angle 17.59 deg, which is
TurboFlow's, and G4. Swept up from PR 1.5 it gets 2.325825 and 17.14 deg. To
settle it, the harness now stores TurboFlow's unknowns, and wherever the two
disagree the test evaluates **the port's residual at TurboFlow's solution**.
At all 49 such points it is at most **7.1e-6**: TurboFlow's root is a root
of the port's system too. The bound, 1e-5, was set before that run. The model
has two branches there, and the port's upward sweep and TurboFlow's
closest-point continuation select different ones. At the other 71 points the
port and TurboFlow agree to **7.0e-6**. Which branch the turbine follows is
not something either code decides; the measured angles alone do not settle it.

**Results** (port, on its own branch; TurboFlow beside it where it differs).

| Quantity | Speed % | Mean \|error\| | Worst | Within 2.5 / 5 / 10 % | n |
|---|---|---|---|---|---|
| Mass flow (%) | 70 / 90 / 100 / 105 | 0.87 / 0.92 / 1.38 / 0.87 | +1.79 / +1.71 / +7.97 / +1.75 | all within 2.5 except one point at 100 % (+7.97) | 8 / 11 / 13 / 8 |
| Torque (%) | 70 / 90 / 100 / 105 | 7.13 / 6.77 / 5.98 (TurboFlow 5.91) / 5.16 (5.07) | -21.83 / -21.08 / +23.91 / -12.75 | within 10: 78 / 73 / 83 / 86 % | 9 / 11 / 12 / 7 |
| Exit angle magnitude (deg) | 70 / 90 / 100 / 105 | 5.34 / 4.15 / 3.14 (3.56) / 2.94 (3.44) | +8.60 / +8.47 / -6.65 (-7.94) / +4.54 (+5.90) | all within 10 | 9 / 11 / 13 / 8 |
| Exit angle, `cos` error (%) | 70 / 90 / 100 / 105 | 3.29 / 1.87 / 1.64 (1.77) / 1.10 (1.26) | -6.68 / -4.45 / +7.31 / +2.25 (+2.46) | all within 10 | 9 / 11 / 13 / 8 |

**Predictions against results.**

| # | Prediction (PLAN.md, before the run) | Result |
|---|---|---|
| 1 | Port and TurboFlow agree to 1e-5 wherever both converge | **Held on one root** (7.0e-6 over 71 points). At the other 49 they converged to different roots; at every one, TurboFlow's root is also a root of the port (residual 7.1e-6). Not foreseen |
| 2 | Mass flow within 5 % at most points | **Held**: 39 of 40 within 2.5 %; one point at 100 % is +7.97 % |
| 3 | Torque within 10 % at most points; worse than 1972 one stage | **Held**: 73-86 % of points within 10 %, worst ±24 % (1972: 3.5 %) |
| 4 | Exit angle mean \|error\| under 5 deg | **Missed at 70 %** (5.34 deg); held at 90-105 % |
| 5 | Efficiency within 5 points at most points | **Not tested**: no efficiency at these speed lines |
| 6 | Port converges on >= 95 % of points | **Held**: 120/120 |

**Interpretation.** On this machine, TurboFlow's model, and so the port,
predicts mass flow well (within 2 % but for one point). It predicts torque
poorly (errors to 24 %), as TurboFlow's own run shows. The two-branch
property found here, and the one at the 1972 choking switch, are properties
of TurboFlow's model that a user of either code should know: the answer near
choking can depend on the path to it.
