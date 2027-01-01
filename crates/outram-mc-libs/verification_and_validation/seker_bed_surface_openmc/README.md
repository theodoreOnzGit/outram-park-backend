# Surface-tracked Seker bed against OpenMC (gh:#2234)

Research, education and V&V only.

## Method

`pebble_beds::htr10::seker::bed_surface_tracked`, one layer (no `dh` universe,
so OpenMC can run it), written by
`examples/seker_bed_surface_xml.rs`. OpenMC 0.16.0 (`617d35a`, PETIR maths
shim) and `examples/seker_bed_xml_keff.rs` run that one `model.xml`: 1000
neutrons, 3 inactive and 7 active generations, seed 1, one thread, ENDF/B-VIII.0
HDF5, 300.15 K, resonance scattering off (OpenMC's default, and the file sets
none).

One line was added to the file both codes ran,
`<source_rejection_fraction>1e-06</source_rejection_fraction>`: under 5 % of the
source box is fissionable, and OpenMC stops at its default limit. OutramMC has
no such check and ran the unedited file. That missing check is an open parity
gap; it does not change transport.

```bash
cargo run --release -p outram-mc-libs --example seker_bed_surface_xml -- model.xml 1 1000 10 3
python ../seker_bed_openmc/openmc_inputs/seker_fingerprint.py --model model.xml --layers 1 \
    --lib libopenmc.so --shim libpetir_libm_shim.so --tap libtally_tap.so \
    --xs cross_sections.xml --work work --out rec
cargo run --release -p outram-mc-libs --example seker_bed_xml_keff -- model.xml HDF5_DIR outrammc.txt
```

## Results (2026-12-28): bit-identical

- **Against OpenMC:** all 40 `source`, `k`, `fission`, `next` and `gen` lines
  are identical (`openmc_petir_shim.txt`, `outrammc.txt`).
- **XML round trip:** the bed run from the Rust objects, with no file read,
  gives the same 40 lines (`tests/seker_bed_surface_openmc.rs`, ignored test,
  needs the HDF5 library).
- With the system maths library instead of the shim, OpenMC's 40 lines all
  differ from the first source bank on, as separate random walks do.

## Timing: OutramMC about 19 % slower, not traced to one cause

| run | 1 | 2 | 3 | 4 |
|---|---|---|---|---|
| OutramMC, transport s | 12.7 | 12.6 | 13.2 | 16.0 |
| OpenMC, transport s | 10.5 | 10.6 | 11.3 | 13.4 |

Intel Xeon @ 2.60 GHz cloud container, 4 logical cores (shared VM), 15 GB,
Linux 6.18, CPU only, one thread. A `perf` profile of each puts the extra 2 s
across geometry (about 0.6 s), thermal scattering (0.4 s), cross-section lookup
(0.2 s) and the history loop; no single routine accounts for it.

## Pictures

Drawn from the assembled `model.xml`: `core_xz.png` (whole model), `bed_xz.png`,
`balls_xy.png`, `particles_xy.png` (TRISO particles in one ball).
