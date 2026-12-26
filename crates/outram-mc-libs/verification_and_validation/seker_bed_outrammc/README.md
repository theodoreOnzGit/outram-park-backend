# The Şeker bed written with `outrammc`, against the assembly builder's

Research, education and V&V only.

**Methodology.** One Şeker layer with TRISO fuel balls is built twice:
`pebble_beds::htr10::seker::bed` (`outrammc` universes and a `HexLattice`) and
the assembly builder (`examples/common/seker_bed_model.rs`). Both runs use the
same nuclides. `tests/seker_bed_outrammc_vs_assembly.rs` requires identical
atom densities, the same material at 200 000 random points and identical `k`
in every generation. `examples/seker_bed_outrammc_images.rs` draws four slices
of each assembled geometry and compares the raw pixels.

**Results (2026-12-26).** 9 materials identical to the bit; 0 of 200 000
points differ; `k` identical in all 5 generations (400 neutrons, 2 inactive,
3 active); raw pixels identical in all four slices.

`before_after.png` is the example's eight images laid side by side (builder left,
`outrammc` right); the single images are not kept.

![before and after](before_after.png)

**What was checked in the picture:** the cavity, cone, discharge tube and
reflector outline; the balls kept at the wall and cone; fuel balls above the
floor only; whole TRISO particles inside the 2.5 cm fuel zone; the five
particle layers. **Not checked here:** a bed of more than one layer (the
HTR-10 ladder compares 7 and 19 layers with OpenMC, from its own copy of the
geometry).
