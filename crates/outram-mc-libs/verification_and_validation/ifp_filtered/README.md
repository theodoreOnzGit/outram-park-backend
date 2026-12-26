# IFP tallies behind ordinary filters, against OpenMC (gh:#2234, phase 5)

Research, education and V&V only.

## Methodology

`openmc_inputs/make_reference.py` builds a small model with OpenMC v0.16.0
(`617d35a`): an HEU ball (6 cm) in water with bound hydrogen (vacuum at 11 cm),
500 particles, 12 inactive + 6 active batches, ENDF/B-VIII.0. It writes
`model.xml` and runs it through libopenmc with PETIR's maths shim on one
thread. Four tallies carry IFP scores:

| tally | filters | scores |
|---|---|---|
| 1 | cell | time numerator, beta numerator, denominator |
| 2 | energy (3 groups) | time numerator, beta numerator, denominator |
| 3 | material, delayed group | beta numerator |
| 4 | regular mesh 2x2x2 | denominator |

`tests/ifp_filtered_openmc.rs` builds the same model with `outrammc` and
requires the same `model.xml` byte for byte, the same `k` by generation and
the same digest of every tally bin's (sum, sum of squares).

## Results, 2026-12-26

Identical: `model.xml`, `k` of all 18 generations and all 29 tally bins of the
four tallies.

Three things were wrong before and are fixed:

- IFP scores ignored every filter except delayed group, so tallies 1, 2 and 4
  put everything in the first bin.
- The XML writer wrote delayed groups 0-based; OpenMC writes them 1-based.
- The XML writer wrote `<estimator>` for tallies whose collision estimator
  OpenMC sets itself (IFP scores, a reaction filter).

Also changed: `Tally::new` picks the collision estimator for IFP scores, as
OpenMC does, and `validate` allows `ifp-beta-numerator` behind a delayed-group
filter (`src/tallies/tally.cpp:583`).

Not covered: IFP in fixed-source or delta-tracked runs, and more than one IFP
tally in a single run (`run_tallies` refuses it; the test runs each tally on
its own).
