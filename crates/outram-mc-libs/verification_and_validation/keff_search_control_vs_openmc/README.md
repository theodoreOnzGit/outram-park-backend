# OpenMC's `deplete_with_keff_search_control` regression test (gh:#2201)

**Methodology.** The test's pin with a translatable and a rotatable universe,
1000 particles, 10 inactive + 40 active batches, one 1-day Predictor/CRAM48
step at 174 W on `chain_simple.xml`, a GRsecant search before the step and
again at the end. Three parametrisations: translation, rotation, U235
refuelling. Reference: OpenMC v0.16.0 `617d35a` on ENDF/B-VIII.0 with PETIR's
maths preloaded (`openmc_inputs/dump_reference.py`, outputs in
`openmc_outputs/`). Ours:
`tests/openmc_deplete_with_keff_search_control.rs`. Compared: each search
evaluation (parameter, batches, `k - 1`, sigma), roots, each step's `k`, the
chain nuclides' atoms.

**Results (2026-12-24).** All compared numbers are bit-identical in all three
cases (refuelling takes three evaluations per search, so two GRsecant fits).

| case | k, step 0 | k, step 1 |
|---|---|---|
| translation | 0.9786946634063319 | 0.9801444528923685 |
| rotation | 0.9521786656258765 | 0.9406604600963838 |
| refuel | 1.0814518732168175 | 1.0854384993628459 |

**Upstream discards the step's burnup.** `_KeffSearchControl.run(x)` searches
and then writes the materials' densities back into `x` without first pushing
`x` into the materials (`openmc/deplete/keff_search_control.py`, v0.16.0). The
final search therefore overwrites the depleted vector with the previous
transport's composition: in every reference case the chain nuclides are
unchanged after the step (refuelling changes U235 only). The port reproduces
this in `CoupledOperator::atoms_from_materials`; the crate's own keff-search
hooks (`depletion::keff_search`) search on the depleted inventory.

**What bit identity needed:**

1. The search evaluations share the operator's generation counter and `k`
   guess (`CoupledOperator::run_in_session`).
2. The operator's tallies load six more chain nuclides after the first search,
   and the probability-table stream advances by the number loaded.
3. Non-chain nuclides are rewritten from the operator's own (Python-computed)
   densities, a few ulp from the library's.
