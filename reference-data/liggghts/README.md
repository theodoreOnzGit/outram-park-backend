# LIGGGHTS-PUBLIC reference data

Cross-code reference trajectories for `crates/outram-park-fork-liggghts`,
produced by **building and running upstream LIGGGHTS-PUBLIC**, not by quoting
numbers from its documentation. This closes the evidence gap that crate's
`CLAUDE.md` recorded at its 2026-09-06 maturity declaration:

> There is no cross-code comparison against upstream LIGGGHTS and no
> experimental comparison in this repository.

Same pattern as `reference-data/gsl/` (the `petir` crate): the upstream tool is
compiled from source, run, and its output committed here so the comparison
**regenerates** rather than being trusted.

## Provenance

| | |
|---|---|
| Upstream project | LIGGGHTS-PUBLIC (DCS Computing GmbH / JKU Linz) |
| Source | `https://github.com/CFDEMproject/LIGGGHTS-PUBLIC` |
| Commit | `3d5c00f20519e6bb6eb6756f51f1ad36564e649d` ("Remove logos", 2024-06-07) |
| Internal version string | `LAMMPS_VERSION "23 Nov 2013"` (LIGGGHTS' LAMMPS base) |
| Licence | GNU GPL, **version 2 or later** — used here under the "or later" option as GPL-3.0 |
| Build | `make stubs` then `make serial` (g++ 15.2.1, `-O2 -fPIC`, MPI stubs, no VTK) |
| Date generated | 2026-09-15 |
| Host | x86-64 Linux, Intel Xeon @ 2.80 GHz, **4 cores** (`nproc`, 2026-09-17) |

LIGGGHTS® and CFDEM® are registered trademarks of DCS Computing GmbH. This
project is an independent fork and is not affiliated with or endorsed by DCS
Computing GmbH.

## Output-precision patch — READ THIS

Stock LIGGGHTS writes `dump custom` fields with `"%g "`, i.e. **6 significant
figures**. At that precision a comparison saturates at ~`1e-6` relative and
cannot distinguish "our port agrees with LIGGGHTS" from "our port agrees with
LIGGGHTS' printf". Two lines in `src/dump_custom.cpp` were therefore changed to
print full `double` precision:

```diff
-  format_default = new char[3*size_one+1];
+  format_default = new char[8*size_one+1];
   for (int i = 0; i < size_one; i++) {
     if (vtype[i] == INT) strcat(format_default,"%d ");
-    else if (vtype[i] == DOUBLE) strcat(format_default,"%g ");
+    else if (vtype[i] == DOUBLE) strcat(format_default,"%.17g ");
```

The second hunk is the change; the first only enlarges the format buffer so the
longer specifier fits (without it LIGGGHTS segfaults on the first dump — it was
sized for exactly `"%g "` per field).

**This affects only how many digits are printed.** It touches no force model, no
integrator, and no data path — every computed value is the same `double` it was
before. It is recorded here because a reference dataset whose generator was
modified must say so, and because reproducing these files requires the same
patch.

## PETIR-shimmed references (`*_petir.csv`, `*_bits.csv`), 2026-12-30

The port computes `sin`, `cos`, `exp`, ... with PETIR; LIGGGHTS links glibc.
Where that alone made a comparison differ in the last bits, a second reference
holds the maths library fixed (gh:#2241): `build_liggghts_petir.sh` builds
`3d5c00f2` and PETIR's shim, and the deck is run with the shim in
`LD_PRELOAD`. g++ 13.3.0, x86_64 Linux.

- **Control:** without the preload that build reproduces every committed CSV
  it was checked against (the movers, `mesh_servo_var`, the Washino decks)
  byte for byte.
- **Which decks the maths library moves:** of all `in.*` decks run both ways,
  only the movers `viblin`, `riggle`, `vibrot`, `linear/variable` (in its
  force columns only, which are not converted or compared), `rotate/variable`,
  `mesh_servo_var` and the four two-sphere and wall Washino decks write
  different dumps. `in.cap_washino_bed` moves too. Decks that need a `.data`
  file or the superquadric build were run afterwards with them; see the
  list below.
- `*_bits.csv` are whole decks with full-precision frames added
  (`in.*_bits`, converted by `dump2long.sh`), gh:#2240.
- The shim has no `asin` or `log10`, which this LIGGGHTS build imports.
- The HTR-10 files: `htr10_floor_bits.csv` (`in.htr10`, both dumps),
  `htr10_conus_slump_bits.csv` (steps 2 000, 6 000, 20 000 of
  `in.htr10_conus`) and `htr10_conus_mu*_bits.csv` (the friction cells,
  `in.htr10_conus_*_bits`).

## Cases

The small deterministic cases (`headon_*`, `oblique_*`, `wall_bounce`,
`rolling_pair`) all use monodisperse spheres, `d = 10 mm`, `ρ = 2500 kg/m³`,
`E = 10 MPa`, `ν = 0.3`. The three bulk cases do not — `pebble_bed` and
`repose_lift` use `d = 10 mm` at their own stiffness, and `htr10` uses the
HTR-10 design point (`d = 60 mm`, `ρ = 1730 kg/m³`, `E = 5e8 Pa`, `ν = 0.2`);
each input file states its own. Common to all: SI units, `fix nve/sphere`,
`pair_style gran`.

| File | Input | Physics exercised | `dt` | Steps | Sample |
|---|---|---|---|---|---|
| `headon_hertz.csv` | `in.headon_hertz` | Hertz normal + damping, `e = 0.9` | `1 µs` | 2500 | every 10 |
| `headon_hooke.csv` | `in.headon_hooke` | Hooke normal, `v_char = 2 m/s` | `1 µs` | 2500 | every 10 |
| `oblique_hertz.csv` | `in.oblique_hertz` | tangential **history** spring, Coulomb slip `µ = 0.5`, contact torque / spin-up | `1 µs` | 2500 | every 10 |
| `wall_bounce.csv` | `in.wall_bounce` | primitive `zplane` wall contact + gravity, repeated bounces | `1 µs` | 400 000 | every 200 |
| `rolling_pair.csv` | `in.rolling_pair` | **CDT rolling resistance** (`µ_r = 0.1`), counter-spinning pair | `1 µs` | 2000 | every 10 |
| `oblique_nohist.csv` | `in.oblique_nohist` | `tangential **no_history**` — the model the stateless `contact`+`simulation` path implements | `1 µs` | 2500 | every 10 |
| `oblique_hooke_rolling.csv` | `in.oblique_hooke_rolling` | **Hooke** normal (`v_char = 2 m/s`) + tangential **history** + **CDT rolling** (`µ_r = 0.1`), same oblique geometry as `oblique_hertz` (gh:#1406, 2026-11-10) | `1 µs` | 2500 | every 10 |
| `twotype_headon.csv`, `twotype_oblique.csv` | `in.twotype_headon`, `in.twotype_oblique` | **two atom types** (type 1: `d = 10 mm`, `ρ = 2500`, `E = 1e7`, `ν = 0.3`; type 2: `d = 12 mm`, `ρ = 4000`, `E = 3e7`, `ν = 0.2`), `e` matrix `[[0.9, 0.7], [0.7, 0.5]]`, `µ` matrix `[[0.5, 0.3], [0.3, 0.2]]` — the `global_properties` mixing rules (gh:#1406, 2026-11-10) | `1 µs` | 2500 | every 10 |
| `rotating_plate.csv`, `plate_square.stl` | `in.rotating_plate` | **rotating mesh wall** (`fix move/mesh rotate`, `period 0.5 s`): one `d = 10 mm` sphere bouncing three times on a `0.3 m` square plate (2 facets) rotating about `z`; Hertz + history, gravity (gh:#1406 prio 2, 2026-11-10) | `10 µs` | 10 000 | every 40 |
| `pebble_bed_init.csv`, `pebble_bed_settled.csv` | `in.pebble_bed` | bulk settling in a cylinder, 354 pebbles, packing fraction | `5 µs` | 400 000 | first + final state |
| `ablate_<cell>.csv` (`mu10_mur00`, `mu10_mur10`, `mu40_mur00`, `mu40_mur10`) | `in.ablate`, `in.ablate_cdt`, `run_ablate.sh` | **friction-ablation cells run in LIGGGHTS**: the 354-pebble bed from `pebble_bed_init.csv` settled 400 000 steps at the cell's `mu`, `mu_r` (CDT when > 0); gh:#1406, 2026-11-11 | `5 µs` | 400 000 | every 50 000 |
| `heat_pair.csv`, `heat_bed.csv` | `in.heat_pair`, `in.heat_bed`, `dump2heat.sh` | `fix heat/gran/conduction` (gh:#1412): two spheres at `DeltaT`; the settled bed with a `T(z)` gradient (steps 0, 1, 10, 100) | `1 µs` / `5 µs` | 2500 / 100 | every 10 / see file |
| `stiff_hertz.csv`, `stiff_hooke.csv`, `stiff_hooke_abs.csv` | `in.stiff_*` | `hertz/stiffness`, `hooke/stiffness` (relative and absolute damping), oblique collision (gh:#1410) | `1 µs` | 2500 | every 10 |
| `hyst_fast.csv`, `hyst_slow.csv` | `in.hyst_*` | `hooke/hysteresis`, oblique collision (gh:#1410) | `1 µs` | 2500 / 5000 | every 10 / 20 |
| `lift_init.csv`, `lift_heap.csv` | `in.repose_lift` | **angle of repose** by the lifting-cylinder method, 656 pebbles | `5 µs` | 1 700 000 | post-settle + final |
| `lift_cylinder.stl` | — | the cylinder geometry **both codes read**: `R = 0.050 m`, 1280 facets, inward normals | — | — | — |
| `htr10_init.csv`, `htr10_settled.csv` | `in.htr10` | **HTR-10 full core**: 27 000 pebbles at the published reactor geometry (`D/d = 30`), Hertz + history + CDT rolling | `35 µs` | 60 000 insert + 50 000 settle | post-insertion + final |
| ~~`htr10_settled_ours.csv`~~ **MOVED 2026-10-21 (gh:#1008)** to `crates/outram-park-fork-liggghts/examples/data/htr10_settled_ours.csv` (not on crates.io) | — | **this port's own settled state**, not LIGGGHTS' — written by `tests/htr10_pebble_bed.rs` so the two beds can be diffed without re-running either code | — | — | final |
| `htr10_discharge.stl` | — | the HTR-10 **bottom conus + fuel discharge tube**: `R = 0.90 m` inlet, `36.946 cm` conus height, `0.25 m` tube radius, 480 facets, inward normals. Generated by `make_htr10_discharge_stl.sh` beside it, from the published dimensions in `docs/reactor-scoping/htr10-neutronics.md` | — | — | — |
| `htr10_recirculation.csv` | — | **this port's own output**, not LIGGGHTS': per-batch solid fraction during slow defuelling, written by `tests/htr10_recirculation.rs` | — | — | per batch |
| `htr10_settled.data` | — | `htr10_settled.csv` converted for LIGGGHTS `read_data` by `csv2data.sh` beside it — how a bed settled by **either** code is handed back to LIGGGHTS as an initial condition | — | — | — |
| `htr10_conus_t2000_liggghts.csv`, `htr10_conus_t20000_liggghts.csv`, `htr10_conus_settled_liggghts.csv` | `in.htr10_conus` | **HTR-10 conus slump**: the settled core bed drains onto the published bottom conus + discharge tube (mesh wall) and valve plane, the flat floor removed. The deck dumps every 2000 steps; the `t6000`/`t12000` frames are **gitignored** as derived data — the two committed frames carry both asserted claims. Regenerate any frame with `dumpframe.sh` | `35 µs` | 20 000 | every 2000 |
| `htr10_conus_presettled_<label>.csv` | — | **this port's own output**: the bed settled into the conus at one friction setting, cached so a re-run of that setting skips ~10 min of settling | — | — | final |
| `htr10_phi_vs_step_<label>.csv` | — | **this port's own output**: **packing fraction vs DEM step** through the conus slump at one friction setting. Written by `examples/htr10_recirculation_sweep.rs --trace-only` | `35 µs` | to equilibrium | every 500 |
| `htr10_recirc_<label>_s8k.csv` | — | **this port's own output**: the **rate-independence control** — the same recirculation at a **4x longer settle window** (8 000 steps), which is the run that is genuinely quasi-static (worst core `KE/E_drop` 2.2e-4 / 4.8e-4). Its final beds and seeded pre-settle copies are gitignored as reproducible derived data | — | 10 batches | per batch |
| `htr10_recirc_<label>.csv`, `htr10_recirc_<label>_bed.csv` | — | **this port's own output**: per-batch solid fraction during slow defuelling at one friction setting, and the final bed. Written by `examples/htr10_recirculation_sweep.rs` | — | — | per batch / final |
| `htr10_rdf.csv` | — | **analysis output** (this port's `src/rdf.rs`, CPU path): radial distribution function `g(r)` vs pair separation for every HTR-10 bed above, one tidy row per (case, bin). Written by `tests/htr10_rdf.rs` | — | — | 250 bins to `5 d` |
| `ms_drop.csv`, `ms_collide.csv`, `ms_massflow.csv`, `ms_massflow_thermo.txt` | `in.ms_drop`, `in.ms_collide`, `in.ms_massflow` (from `make_multisphere_decks.sh`) | **multisphere rigid clumps** (gh:#1415). One clump drops onto a plane; two clumps collide; four clumps fall through `plate_square.stl`, counted by `massflow/mesh`. Long layout of `pour2csv.sh` (`step,id,x,y,z,vx,vy,vz,omegax,omegay,omegaz`); the thermo file holds the first line per step of `step atoms f_mf[1..4]` (`%.17g`) | `10 µs` | 15 000 / 15 000 / 12 000 | 9 / 10 / 7 frames, thermo every 500 |
| `ms_ke_thermo.txt`, `ms_flags.csv`, `ms_orient.csv`, `ms_lost.csv`, `ms_lost_thermo.txt` | `in.ms_ke`, `in.ms_flags`, `in.ms_orient`, `in.ms_lost` (from `make_multisphere_decks.sh`, 2026-11-14) | **multisphere, second pass** (gh:#1415): `compute ke/multisphere` + `erotate/multisphere` on `ms_collide`; template `fflag`/`tflag`; `orientation random`; a clump lost through an `f` box face (with `fix nve/sphere`). Frames in `pour2csv.sh` layout; thermo files hold the first line per step of `step atoms c_ke c_er` (`%.17g`) | `10 µs` | 15 000 / 10 000 / 10 000 / 6 000 | thermo every 250; 8 frames; 7 frames; 7 frames + thermo every step |
| `ms_file.csv`, `ms_clump1.txt` | `in.ms_file` (from `make_multisphere_decks.sh`, 2026-11-14; copy `ms_clump1.txt` into the run directory) | **multisphere `spheres file ... scale 0.0011`** (gh:#1415): `ms_drop` with the type 1 template read from the clump file (mm, with a comment and a blank line). `pour2csv.sh` layout | `10 µs` | 15 000 | 9 frames |

**Two column layouts, by case type.** The deterministic trajectory cases
(`headon_*`, `oblique_*`, `wall_bounce`, `rolling_pair`) are one row per
sampled step, laid out wide: `step`, then per atom id in ascending order,
`x y z vx vy vz omegax omegay omegaz` (SI). The snapshot cases
(`pebble_bed_*`, `lift_*`, `htr10_*`) are one row per particle:
`id,x,y,z,vx,vy,vz` (SI, no spin — the settled beds are compared
statistically, not orientation by orientation). Header row names every column
in both.

The three bulk cases (`in.pebble_bed`, `in.repose_lift`, `in.htr10`) commit a **start and an
end state** rather than a trajectory: their initial condition comes from
LIGGGHTS' own random `fix insert/pack`, and reproducing that RNG stream is not
the point. The Rust side starts from the committed LIGGGHTS state so both codes
integrate the identical configuration, and the comparison is statistical (see
`crates/outram-park-fork-liggghts/docs/verification-and-validation.md`).

`in.repose_lift` is the one case that needs a **mesh** wall. A LIGGGHTS
*primitive* wall cannot move — `fix_wall_gran`'s `shear` imposes a tangential
surface velocity without translating the geometry — so the lifting cylinder is
a triangulated surface driven by `fix move/mesh`, following
`examples/LIGGGHTS/Tutorials_public/movingMeshGran`. `lift_cylinder.stl` is
read by **both** codes: LIGGGHTS via `fix mesh/surface file`, this crate via
`MeshWall::from_ascii_stl`.

## Regenerating

The build recipe, with the commit, access date and a record that it reproduces
the committed trajectories byte for byte, is in
`crates/outram-park-fork-liggghts/upstream_source/README.md`. `run_deck.sh`
runs one small deck and writes its CSV.

```bash
git clone https://github.com/CFDEMproject/LIGGGHTS-PUBLIC.git
cd LIGGGHTS-PUBLIC && git checkout 3d5c00f2
# apply the two-line precision patch above to src/dump_custom.cpp
cd src/STUBS && make && cd .. && make -j serial
./lmp_serial -in <path-to>/in.headon_hertz      # etc.
```

The dumps are converted to the two CSV layouts by the two scripts committed
beside the data:

```bash
./dump2traj.sh  dump.headon_hertz  headon_hertz.csv          # wide trajectory layout
./dump2csv.sh   dump.htr10_settled htr10_settled.csv         # per-particle snapshot layout
./dumpframe.sh  dump.htr10_conus 6000 htr10_conus_t6000_liggghts.csv   # ONE frame of a running dump
```

`dump2csv.sh` handles the single frame a `write_dump` emits; `dumpframe.sh`
pulls one timestep out of a multi-frame running `dump`, so a trajectory can be
compared frame by frame rather than only at its endpoint. It is verified
against `dump2csv.sh`: extracting the last frame of `dump.htr10_conus` and
converting `dump.htr10_conus_settled` give **byte-identical** files.

The reverse direction — CSV back into LIGGGHTS — is `csv2data.sh`, which emits
a `read_data` file for `atom_style granular`:

```bash
./csv2data.sh htr10_settled.csv htr10_settled.data 0.06 1730 -0.70 6.00
```

This is what lets a case start **both** codes from the identical
configuration instead of from each code's own random insertion.

Both are a **pure reshape** — fields are copied exactly as LIGGGHTS printed
them, with no rounding and no reformatting (the precision patch above already
makes the dumps full `double`). `dump2traj.sh` additionally drops the force
columns some dumps carry, which are not compared.

~~The dumps are converted ... by the loader in `tests/liggghts_cross_code.rs`'
sibling generator~~ **CORRECTED 2026-09-17** — no such generator existed. The
conversion had been done ad hoc and was not committed anywhere, so the
"regenerates rather than being trusted" promise at the top of this file did not
actually hold for the CSV step. The two scripts above close it, and were
checked by regenerating **11 of the 12 committed CSVs and diffing: every one
byte-for-byte identical**. The one not re-checked is `htr10_init.csv`, whose
source dump had already been overwritten by a later run at a different
stiffness; it comes from `dump2csv.sh`, which is byte-verified on all five
other snapshot files.

## Data policy

LIGGGHTS-PUBLIC is open-source software under GPL-2-or-later, and these files
are **output we generated ourselves** by running it on synthetic inputs written
for this purpose. No third-party, proprietary, confidential, or operational
data is involved (workspace `DATA_POLICY.md`).
