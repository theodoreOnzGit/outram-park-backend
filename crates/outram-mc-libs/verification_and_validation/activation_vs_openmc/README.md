# Activation vs OpenMC (`test_deplete_activation.py`, gh:#2201)

## Methodology

A W186 vacuum sphere (radius 3 cm) with a 1 MeV point source, one predictor
step of 2 days at the source rate that halves W186, in upstream's four
reaction-rate modes. `openmc_inputs/dump_reference.py` run against OpenMC
v0.16.0 (PETIR libm, one thread, ENDF/B-VIII.0) writes
`openmc_outputs/reference.txt`. Test: `tests/openmc_deplete_activation.rs`.
Pass: the plain capture tally bit-identical, atoms within 1e-9.

Upstream draws the radius and time at random and checks the halving within
1e-5 to 0.1; here both are fixed and the comparison is with OpenMC's own run.

## Results (2026-12-24)

| Mode | Atoms after the step, relative difference |
|---|---|
| direct | 1.8e-15 |
| flux (99 groups) | 0 |
| flux with `reactions` | 1.8e-15 |
| flux with `reactions` and `nuclides` | 1.5e-16 |

Capture tally bit-identical. The last mode also loads H3, which shifts the
URR random stream in both codes. `test_decay` and
`test_flux_rr_missing_nuclide` pass on upstream's criteria.
