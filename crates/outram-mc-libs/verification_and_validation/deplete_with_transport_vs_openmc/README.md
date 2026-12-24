# OpenMC's `deplete_with_transport` regression test (gh:#2201)

**Methodology.** The test's 3 x 3 array of segmented UO2 and UO2-Gd2O3 pins
(72 depletable materials), 100 particles, 10 active batches,
`CoupledOperator` with direct reaction rates and `round_number`, Predictor
with CRAM48, three 15-day steps on `chain_simple.xml`. The reference is
OpenMC v0.16.0 `617d35a` itself on ENDF/B-VIII.0 with PETIR's maths preloaded
(`openmc_inputs/dump_reference.py`, output in `openmc_outputs/`). Ours is
`tests/openmc_deplete_with_transport.rs`. `k` is compared bit for bit; atoms
and rates within 1e-9 relative.

**Results (2026-12-24).**

| quantity | compared | worst relative difference |
|---|---|---|
| `k` | 4 steps | 0 (bit-identical) |
| atoms | 2592 | 5.5e-15 |
| reaction rates | 5184 | 1.2e-15 |

The atom differences come from CRAM's linear solver eliminating in a
different order from SciPy's; rounding the densities to eight decimals
absorbs them, so every step's transport is identical and the rates differ only
in the power normalisation.

**What it took** (each was a real difference in the tracks or rates):

1. A 17-digit lattice corner moved by one step through `uom`'s metres
   (`RectLattice::from_cm`).
2. OpenMC renormalises densities (`value / sum * sum`) when they are set.
3. Tally-only nuclides (`I135`, `Cs135`) must load before the S(a,b) copy of
   `H1`, or their probability-table streams shift (`Model::also_load`).
4. `openmc.lib.reset` keeps the generation counter and `k`, so each step draws
   new streams and starts from the last `k`
   (`CoupledOperator::with_upstream_seed`, `KeffSettings::initial_k`).
