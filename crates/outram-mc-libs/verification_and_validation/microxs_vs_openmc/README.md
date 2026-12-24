# OpenMC's `microxs` regression test (gh:#2201)

**Methodology.** `tests/regression_tests/microxs/test.py` (OpenMC v0.16.0
`617d35a`): a bare 10 cm UO2 sphere, one-group (n,gamma) and fission cross
sections of U235, O16 and Xe135, by material and by a one-element mesh.
Upstream's CSV values are ENDF/B-VII.1, so the reference is OpenMC run on the
ENDF/B-VIII.0 HDF5 library with PETIR's maths preloaded
(`openmc_inputs/dump_reference.py`, output in `openmc_outputs/`). Ours is
`tests/openmc_microxs_regression.rs`, compared bit for bit.

**Results (2026-12-24).** `reaction_rate_mode = "direct"`: flux and every cross
section identical, both domains. The first run differed by 6e-9 because the
densities were taken from Python's mass table; the solver converts g/cm3 with
the library's atomic weight ratios, and with those it is identical.

**Not done:** the "flux" and "hybrid" modes (CASMO-40 flux collapse).

## "flux" and "hybrid" modes (2026-12-24)

CASMO-40 group fluxes collapsed on the pointwise data
(`openmc_inputs/dump_collapse_reference.py`,
`openmc_outputs/collapse_reference.txt`): materials/flux, materials/hybrid
(U235 fission tallied directly) and mesh/flux. All 21 numbers bit-identical
(`microxs_flux_and_hybrid_match_openmc`). The group flux sums needed NumPy's
pairwise summation order (`depletion::microxs::numpy_sum`).
