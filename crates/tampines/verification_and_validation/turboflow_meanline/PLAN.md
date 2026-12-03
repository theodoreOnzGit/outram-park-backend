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
| G4 | Converged solve (#2050) | the port solves from TurboFlow's own initial guess; compare `x` and `overall` (mass flow, efficiencies, power) | **1e-6 relative**, TurboFlow's solver tolerance on the residual norm |
| G5 | Validation (#2051) | the port against the Kofskey measurements (mass flow, efficiency, exit angle) over each published map | **Not a pass/fail gate.** Predictions written beside this plan before the run; TurboFlow's own error quoted beside the port's |

A difference larger than a gate is a defect in the port, or a difference in
the fluid layer that G1 must explain. It is never fixed by moving a gate.

## Order

#2045 geometry, #2046 fluid layer, #2047 flow model, #2048 deviation, #2049
losses, #2050 choking and the solve, #2051 validation. Push to `develop` after
each child.
