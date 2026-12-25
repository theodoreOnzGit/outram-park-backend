# Seker bed of HTR-10 (N = 12): OpenMC code-to-code check

**Status (2026-12-24): with a hexagonal tile lattice (`LAYOUT=tiles`) OpenMC
loads the whole bed in 0.94 GB and its geometry agrees with the rules.** The
box lattice tried on 2026-12-23 ran out of memory (below). No k is recorded
yet.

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

## Hexagonal tile layout (2026-12-24)

`LAYOUT=tiles` places the balls in a `HexLattice` of the bed's own tile. A
tile's universe holds every ball that reaches into it, clipped by the lattice
element, and tiles with the same balls share one universe. One TRISO lattice
and one fuel pebble universe are shared, as before.

Added to `check`: 200,000 random points in the cavity (half of them near ball
centres), each compared with the material the rules give there, down to the
TRISO layer (`numpy` seed 1). Pass: no point differs.

| quantity | result |
|---|---|
| occupied tiles / distinct universes / distinct spheres | 2178 / 1567 / 39 |
| `model.xml` | 3.5 MB (box layout: 44 MB) |
| peak memory, load and check | 0.94 GB (box layout: killed at 13.6 GB) |
| ball sets, only in one of the two | 0 fuel, 0 moderator, 0 rejected |
| kept ball centres with the wrong material | 0 of 20682 |
| rejected centres that are helium | 1899 of 1899 |
| random points with the wrong material | 0 of 200000 |

The points hit helium 99130, shell graphite 76289, matrix graphite 23353,
pyrolytic carbon 510, buffer carbon 302, silicon carbide 223, UO2 193.

**Eigenvalue run** (`run`, `LAYOUT=tiles`): 5000 particles, 60 batches, 20
inactive, 4 threads, 300.15 K with temperature interpolation.

| quantity | result |
|---|---|
| combined k | 1.02858 +/- 0.00155 |
| leakage fraction | 0.00241 +/- 0.00010 |
| lost particles | none |
| rate, active batches | 2328 particles/s |
| transport time | 130 s |
| peak memory of the run | 0.71 GB |

This k has not been compared with anything: Outram Park was not run on the
same bed in this check, and the reflector here is the simplified one.

So the 2026-12-23 failure was the box layout, not surface tracking. What the
box layout spends the memory on is still not diagnosed.

Not covered by this: pebble-wise or particle-wise burnup (each would need its
own materials per ball or particle), and a bed whose pebbles each have their
own random TRISO packing. Neither was tried.

Host and data as below, except OpenMC 0.16.0 (`d2a8093`), and the
ENDF/B-VIII.0 HDF5 library the ICSBEP parity workflow downloads (sha256
`200cc6b9...b970`).

## Decision

Not pursued further (maintainer, 2026-12-23): Outram Park has its own delta
tracking, and what matters is that it matches surface tracking on small
geometries. A leaner OpenMC build (one hexagonal tile universe per pattern of
missing balls) was suggested and **not tried**.

## OpenMC and OutramMC on the same `model.xml`, over the loading heights (2026-12-24)

**Method.** `openmc_inputs/seker_bed.py` (hex tile layout) writes `model.xml`
from the export of each N = 9..20. Three runs read that one file, one after
another on one GitHub Actions runner (`.github/workflows/seker-fingerprint.yml`):

1. OpenMC 0.16.0 (`617d35a`) with PETIR answering its maths calls;
2. the same OpenMC with the system libm;
3. OutramMC, surface tracked (`examples/seker_bed_xml_keff.rs`).

Settings, the same for all three: 10 000 particles, 5 inactive and 135 active
generations, seed 1, one thread, ENDF/B-VIII.0 HDF5, resonance scattering
`rvs`, temperature `nearest` (294 K data) with 300.15 K materials. The earlier
run above used `interpolation`; OutramMC's surface tracking has no temperature
interpolation, so `nearest` is used for all three.

Per generation each run records `k`, the collision, absorption and track-length
estimators, OpenMC's combined estimate (from the fourth active generation), a
SHA-256 of the fission bank and of the next source, and the seconds.
`openmc_inputs/tally_tap.c` reads OpenMC's per-batch estimators before OpenMC
clears them in inactive batches.

**Short check before the sweep** (N = 12, 500 particles, 3 inactive and 5
active, this session's container): OutramMC and OpenMC with PETIR's maths gave
identical results, bit for bit: all 16 banks, and `k`, the three estimators and
the combined estimate of every generation.

**Pictures** of the geometry OutramMC assembles from `model.xml` (N = 12):
`pictures_from_model_xml/`.

**Sweep results:** not yet recorded.

## The full model (2026-12-25)

The sweep above uses the bed with a uniform reflector. The full model is
`nee_soon`'s `assemble_explicit_triso`: zoned reflector densities, coolant,
control-rod, irradiation and absorber-ball channels, cone and discharge tube.
`nee_soon`'s `htr10_openmc_xml_export` writes it as `model.xml`
(`openmc_xml::write_geometry`), and re-reads the file and compares materials at
400 000 points before saving it (N = 12: all agree). The workflow now runs the
same three codes on that file, with the same settings. Materials are the
model's own (30 % porous graphite, SiC and UO2 S(a,b), natural boron, helium,
rod metals) on ENDF/B-VIII.0 HDF5.

**Short check, 2026-12-25** (N = 12, 500 particles, 3 inactive and 5 active,
seed 1, one thread; 4-core cloud container, CPU only): **the two codes do not
match on the full model.** OpenMC (PETIR maths) and OutramMC start from the
identical source and the fission banks differ from batch 1 (1 of 16 banks
identical, 0 of 8 generation lines). Removing the S(α,β) tables, or resonance
scattering, from the input did not restore agreement. **The cause is not
found.** The sweep on this model has not been run. Paused by the maintainer:
complex-model comparison follows once the pieces underneath each have bit
parity with OpenMC.

