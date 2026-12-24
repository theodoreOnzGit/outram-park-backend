# OpenMC's `deplete_with_transport` regression test (gh:#2201)

**Status (2026-12-24): reference generated, port not written yet.** No
comparison has been made.

**Reference.** `openmc_inputs/dump_reference.py` runs the test's model (OpenMC
v0.16.0 `617d35a`, ENDF/B-VIII.0, PETIR's maths preloaded): CoupledOperator,
direct reaction rates, Predictor, three 15-day steps. `openmc_outputs/`
holds k, atoms and rates per step. k = 1.15629, 1.13631, 1.17814, 1.22448;
every step reuses seed 1.

**What the port needs** (read from the statepoint): materials list their
nuclides in chain order first and then the rest (Xe135, Xe136, Gd157, Gd156,
U234, U235, U238, O16, ...), 40 nuclides loaded in that order; the chain has
only (n,gamma) and fission.
