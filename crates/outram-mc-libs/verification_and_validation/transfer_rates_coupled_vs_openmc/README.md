# OpenMC's `deplete_with_transfer_rates` regression test (gh:#2201)

**Methodology.** A fuel sphere in water, both depletable, 150 particles, 10
active batches, one 1-day Predictor/CRAM48 step at 0 or 174 W on
`chain_simple.xml`, with `round_number` on. All twelve parametrisations:
removal, feed, transfer to the water, redox control, an external uranium
source, and their combinations. Reference: OpenMC v0.16.0 `617d35a` on
ENDF/B-VIII.0 with PETIR's maths preloaded (`openmc_inputs/dump_reference.py`,
outputs in `openmc_outputs/`). Ours:
`tests/openmc_deplete_with_transfer_rates.rs`. `k` is compared bit for bit;
both steps' atoms and reaction rates within 1e-9 relative.

**Results (2026-12-24).** `k` bit-identical in all twelve (the four zero-power
cases run no transport). Worst relative differences: atoms 2.1e-13, reaction
rates 7.2e-14 (CRAM's linear solver eliminates in a different order from
SciPy's).

**What it took.** OpenMC skips every fission score where the material the
particle is in has no macroscopic fission, even for a nuclide tally at unit
density; the tracker had scored a fission rate for uranium in the water. Fixed
in `score_flight`. It reached only tallies with `multiply_density` off.
