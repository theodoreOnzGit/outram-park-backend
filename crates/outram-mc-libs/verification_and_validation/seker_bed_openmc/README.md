# HTR-10 full model: OpenMC reference over the loading heights

**Scope.** `nee_soon`'s `assemble_explicit_triso` (zoned reflector, coolant,
control-rod, irradiation and absorber-ball channels, cone, discharge tube,
explicit TRISO) at N = 9..20, written as `model.xml` by
`htr10_openmc_xml_export` and run in OpenMC 0.16.0 (`617d35a`) twice: with
PETIR answering its maths calls, and with the system libm. Pictures of the
model: `crates/nee_soon/verification_and_validation/htr10_geometry_images/`.

**Method.** 10 000 particles, 5 inactive and 135 active generations, seed 1,
one thread, ENDF/B-VIII.0 HDF5, resonance scattering `rvs`, temperature
`nearest` at 300.15 K, the model's own materials and S(alpha,beta) tables.
Run by `.github/workflows/seker-fingerprint.yml`; the two runs of a height go
one after another on one runner. Per generation: `k`, the collision,
absorption and track-length estimators, the combined estimate (from the fourth
active generation), a SHA-256 of the fission bank and next source, and the
seconds. `openmc_inputs/tally_tap.c` reads the per-batch estimators before
OpenMC clears them in inactive batches.

**The export** is re-read and its material compared with the assembled model at
400 000 points on every run of the exporter.

**OutramMC does not yet match on this model** (short check, 2026-12-25: N = 12,
500 particles, 3 + 5 generations, 4-core cloud container, CPU only). The
source is identical and the fission banks differ from batch 1. Removing the
S(alpha,beta) tables or resonance scattering did not restore agreement. The
cause is not found. Paused by the maintainer until the pieces underneath each
have bit parity with OpenMC. `examples/seker_bed_xml_keff.rs` is the OutramMC
driver for the same file.

The earlier uniform-reflector bed deck and its records were deleted on
2026-12-25 (maintainer); git history keeps them.

**Results:** not yet recorded.
