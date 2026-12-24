# Seker bed of HTR-10 (N = 12): OpenMC code-to-code check

**Status (2026-12-23): ball lists agree; OpenMC ran out of memory, so there is
no geometry check, picture or k from OpenMC.**

## Methodology

`openmc_inputs/seker_bed.py` regenerates the bed from the rules, without
reading Outram Park's ball list, and compares the two sets of centres (rounded
to 1e-6 cm) with `--example seker_bed_export`'s output. Atom densities and the
TRISO pitch are taken from the export. Pebbles are placed with
`openmc.model.create_triso_lattice` (30 x 30 x 80). Pass: no centre in one set
only, and the same particle count.

## Results

| set | script | Outram Park | in one only |
|---|---|---|---|
| fuel balls | 9508 | 9508 | 0 |
| moderator balls | 11174 | 11174 | 0 |
| rejected balls | 1899 | 1899 | 0 |
| TRISO particles | 79249180 | 79249180 (census) | |

Particles for the script are 8335 (counted in its own lattice) x 9508.

The `check` mode then wrote `model.xml` (44 MB: 237470 cells, 165472 surfaces,
72006 universes; 17.7 s) and was killed (signal 9) before the geometry result
printed, at a peak of 13577 MB after 1360 s. That is in `openmc.lib.init()` or
in the material lookups after it; no log separates the two. The peak includes
the Python objects for the bed, in the same process. Cause not diagnosed.
`run` mode not attempted.

Host: Intel Xeon @ 2.10 GHz, 4 logical cores, 15 GB RAM, Linux 6.18, CPU only,
cloud container. OpenMC 687f630 (dev), ENDF/B-VIII.0 HDF5 library from
openmc.org.

## Decision

Not pursued further (maintainer, 2026-12-23): Outram Park has its own delta
tracking, and what matters is that it matches surface tracking on small
geometries. A leaner OpenMC build (one hexagonal tile universe per pattern of
missing balls) was suggested and **not tried**.

## Re-run of the export on `develop` (2026-12-24)

On `develop` the bed model is `pebble_beds::htr10::seker` (moved from
`examples/common/`, commit ba8d7c2bc). With the example's imports updated,
`balls.csv`, `meta.csv` and `materials.csv` are byte-identical to the run
above. The OpenMC script was not re-run; its inputs did not change.
