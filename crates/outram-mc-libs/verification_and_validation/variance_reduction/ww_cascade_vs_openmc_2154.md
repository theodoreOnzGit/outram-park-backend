# Shielded room: the window-arm cascade happens in OpenMC too (gh:#2154, 2026-12-20)

> **WARNING.** With the default MAGIC window set (one iteration, 791 of 1178
> cells), `shielded_room_weight_window` does not finish its first
> 1000-particle window chunk; runs were killed at 13, 25 and 90 minutes. The
> same windows make **OpenMC v0.16.0** slow in the same way. This is the
> weight-window game on this window set, not a defect of this port's
> transport. Do not read the test's runtime as a measure of either code.

## Question

Is the hang an `outram-mc-libs` defect, or does OpenMC play the same game the
same way on the same windows?

## Prediction (written before the OpenMC run)

If the cost is a lawful split cascade, OpenMC on the same windows should also
grow steeply between 10 and 1000 particles. If OpenMC finishes 1000 particles
in tens of seconds, our weight-window game differs from upstream's.

## Method

- **Windows.** The test's own set, written after MAGIC by
  `OUTRAM_WW_DUMP=<file> OUTRAM_WW_DUMP_ONLY=1`. The set: 31 x 38 x 1 mesh over
  1550 x 1900 x 700 cm, one energy group (0 to 20 MeV), upper/lower = 5,
  survival ratio 3, `max_split` 10, `max_lb_ratio` off, weight cutoff 1e-38.
  The 10- and 100-particle runs rebuilt the windows and they compared
  byte-identical (`cmp`).
- **Model.** `openmc_inputs_2154/shielded_room.py` rebuilds the test's model,
  not the notebook's. It uses the same planes and fourteen cells, principal
  isotopes only (K, Ca folded into Si; N, Ar into O) and the same atom
  densities. The source is a 2.5 MeV isotropic point at (550, 825, 350). The
  run is fixed source, 10 batches, one thread, with `weight_windows_on`.
- **Data.** ENDF/B-VIII.0 tapes from `reference-data/endf/` (the same ones this
  port reads). NJOY2016 2016.79 `ac5adf5` was run as RECONR, BROADR (293.6 K),
  ACER (decks `openmc_inputs_2154/*.njoy`; the existing `reference-njoy` chain
  without PURR, since none of these nuclides has a URR). They were converted to
  HDF5 by `openmc.data.IncidentNeutron.from_ace` (`mklib.py`).
- **Ours.** `OUTRAM_WW_TIME_N=<n>` (since removed with the protocol change below) timed `n` particles in 10 batches on the
  same windows (seed 7919).
- **Check that the two models agree.** Analog flux per source particle:
  OpenMC **1712.1 ± 12.5** (1000 particles), ours **1711.2** (50 000
  particles, 8.556e7 / 50 000), and 1712.43 recorded in 2026-09. They agree.

## Results

| particles | OpenMC v0.16.0 (with windows) | outram-mc-libs (with windows) |
|---|---|---|
| 10 | 0.61 s | 0.46 s |
| 100 | **618.1 s** | 11.2 s |
| 1000 | **2716.6 s** (finished) | not finished: killed at 13, 25 and 90 min |
| 1000, analog | 0.61 s | — (50 000 analog: 43–48 s) |

OpenMC's 100-particle window run gave a flux per source particle of
1663.8 ± 24.3, against the analog 1712.1 ± 12.5 (−2.8 %, 1.8 σ).

Hardware: Intel Xeon @ 2.30 GHz, 4 logical cores (container, possibly
shared), 15 GB RAM, Linux 6.18, CPU only, one thread for each code. The
outram 0.46 s and 11.2 s figures exclude ENDF reconstruction and MAGIC.

## Interpretation

- **The prediction held.** OpenMC goes from 0.06 s to 6.2 s per particle
  between 10 and 100 particles on these windows, so its cost explodes too. The
  hang belongs to this window set under OpenMC's rules, which allow up to
  `max_history_splits = 10^7` splits per history (`weight_windows.cpp:1018`).
  It is not a port defect.
- **Do not read the 618 s against 11.2 s as "ours is faster".** Each is one
  random walk with a different seed, and the cost is dominated by a few
  histories that cascade. With tails this heavy, one sample per code says
  nothing about their means. Our 1000-particle chunk, which also never
  finishes, is the same tail.
- **Why the windows cascade.** MAGIC places windows from a starved deep-flux
  estimate, which gives very low lower bounds deep in the shield. A particle
  that arrives there splits up to 10 times per event, and every child splits
  again one cell further on. The 50 cm mesh (5–10 mean free paths per cell,
  see the test's `mesh()` docs) makes each step a large one. This matches the
  2026-09-24 hypothesis in the test, now supported by OpenMC.

## The notebook's own protocol, run in OpenMC on the same model

The notebook (`openmc-notebooks` `bb39f25`,
`shielded_room_weight_window.ipynb`) does **not** use the test's settings, and
it has no 1000-particle window run:

| | notebook | this test |
|---|---|---|
| mesh | **500 x 500 x 1** (3.1 x 3.8 cm cells) | 31 x 38 x 1 (50 cm cells) |
| generating run | analog, 6000 x 5 batches, one `update_magic` | the 50 000-particle analog arm plus one MAGIC iteration |
| window run | **300 x 5 = 1500 particles** | 1000-particle chunks until a 400 s budget |

`openmc_inputs_2154/shielded_room_notebook.py` runs that protocol through
`openmc.lib` on the test's model and data. It generates in **4.5 s** (windows
in 123 995 of 250 000 cells) and runs **1500 particles with windows in
218.5 s**, 0.15 s per particle. That is about 40x cheaper per particle than
OpenMC on the test's 50 cm windows (6.2 s at 100 particles), and it finishes.

Threads: OpenMC's default OpenMP threads (4 logical cores), sharing the host
with the 1000-particle run below. The notebook's own "about 20 seconds" was
measured on the author's laptop, so it cannot be compared with this figure.

**Reading.** The notebook avoids the cascade through its fine mesh, which is
what the test's `mesh()` docs say a weight-window mesh needs (the flux should
change by less than the window ratio across one cell). The test's 50 cm
default is the departure from the notebook, and it is what makes the window
arm explode, in either code.

## The test on the notebook's mesh (2026-12-20, maintainer: "change the test mesh to the notebook's 500x500")

**Prediction (written before the run):** the window arm fits its 400 s
budget, from OpenMC's 0.15 s per particle on the notebook's windows.
**It did not hold.**

| MAGIC iterations | cells with a window | 10-particle probe | projected 1000-particle chunk |
|---|---|---|---|
| 1 (test default) | 163 357 / 250 000 (iteration cost 576 s) | 41.9 s | ≥ 4189 s |
| 0 (notebook protocol) | 127 351 / 250 000 | 7.8 s | ≥ 782 s |

In both cases the arm is skipped as over budget and the test reports a pass.
**That pass tests nothing about the windows.**

The 0-iteration cost, about 0.78 s per particle, is of the same order as
OpenMC's 0.15 s per particle on 4 OpenMP threads (about 0.6 s on one thread).
That is a rough equivalence, not a measured one-thread comparison.

**The 1000-particle OpenMC run on the 50 cm windows finished in 2716.6 s**
(2.7 s per particle), while ours was killed at 25 min (alone) and 90 min
(sharing the CPU). Each figure is one heavy-tailed sample. This **hints that
ours costs more per particle on these windows**, but does not show it. It
needs a seed ensemble.

## The test now follows the notebook throughout (2026-12-20, maintainer)

The test runs the notebook's steps: a 500 x 500 x 1 mesh; 40 000 x 5 analog;
a separate 6000 x 5 analog generating run; one `update_magic` (threshold 1,
ratio 5); then 300 x 5 with windows. There is no budget, probe or chunking.

**Prediction (written before the run):** the window arm finishes in 5–20 min
and stays within the 25 % unbiasedness bound. It finished, but in 39 min, so
the time half of the prediction failed.

| quantity | value |
|---|---|
| analog, 200 000 particles | 268.9 s, 0 / 14 336 deep cells |
| generation, 30 000 + `update_magic` | 45.7 s, windows in **124 488** / 250 000 cells (OpenMC, same protocol: 123 995) |
| with windows, 1500 particles | **2368.2 s**, **149 / 14 336** deep cells |
| flux per source particle | analog 1720.86, windows 1729.95 (**+0.53 %**; bound 25 %) |
| cost per particle | analog 1.34 ms, windows 1579 ms |
| FOM ratio (windows / analog), geometric mean | 0.015x (0–400 cm), 0.009x (400–900), 0.072x (900–1450), 0.238x deep (1 cell) |
| cells only the window arm resolves | 24 800 |
| whole test | 2700 s |

**Reading.**
- The notebook's claim, that neutrons got further through the geometry with
  windows, **is reproduced**: 149 deep cells against none.
- The windows **do not pay per unit compute** anywhere both arms resolve
  (FOM ratio below 1 in every band). Their value is the 24 800 cells that
  only the window arm reaches.
- **Cost against OpenMC.** OpenMC ran the same protocol's window run in 218.5
  s on 4 OpenMP threads, about 870 s on one thread. Ours took 2368 s on one
  thread, roughly **2.7x** slower. Each code ran its own windows from its own
  generating run, and each figure is one sample, so this is an estimate, not
  a measured ratio. It is consistent with the 1000-particle hint above.
  Tracked on gh:#2154.

Hardware: Intel Xeon @ 2.30 GHz, 4 logical cores (shared with other runs at
times), 15 GB, Linux 6.18, CPU only; the test's transport is single-threaded.

## Not done

- No seed ensemble for either code, so there is no mean cost or distribution
  to compare.
- No count of splits per history.

## Where the windowed transport loses time against OpenMC (2026-12-20)

**Question.** Under the notebook protocol our window arm took 2368 s for
1500 particles. OpenMC took about 870 s (one-thread equivalent) for the same
count, but on its own windows. Is that gap algorithmic, and where is it?

**Method.**
- Both codes ran on **identical windows**: our MAGIC windows on the 500 × 500
  mesh (124 488 cells), dumped with `OUTRAM_WW_DUMP` and read by
  `openmc_inputs_2154/shielded_room.py`.
- Each code ran 150 particles in 5 batches, on one thread.
- `perf record -F 499 -g` sampled each run.
- Hardware: Intel Xeon @ 2.30 GHz, 4 logical cores, 15 GB, Linux 6.18.
- Data: the same 8 nuclides from NJOY2016 RECONR + BROADR at 293.6 K.
- OpenMC also scored an `events` tally.

**Results (single samples).**

| | ours | OpenMC v0.16.0 |
|---|---|---|
| window-arm transport, 150 particles | **157.8 s** | **19.0 s** (7.89 particles/s; 20.3 s wall) |
| flux per source particle | (5 realizations, see test log) | 1708.5 |
| events per source particle | not counted | 123 035 |

On identical windows we are **8.3× slower per particle**. The earlier "2.7×"
compared different windows and an OpenMP run scaled to one thread; quote
8.3× instead.

**Hot functions, ours** (share of samples):

| function | share |
|---|---|
| cross-section lookup: `eval_section_located` 25.0, `eval_section_x` 8.7, reconr `eval_section` 7.9, `table_xs_at_energy` 6.9, `UnionGrid::locate` 5.4 | **≈ 54 %** |
| mesh tally: `MeshKind::bins_crossed` 12.2, its `Vec` from_iter 9.4, malloc/free/calloc ≈ 6.3, `get_bin` 0.7 | **≈ 29 %** |
| free-gas target velocity | 2.9 % |
| CSG `Cell::contains` | 2.5 % |

**Hot functions, OpenMC:** `Nuclide::calculate_xs` 15.1 %,
`score_general_ce_nonanalog` 6.3 %, `Material::calculate_neutron_xs` 4.9 %.
The mesh raytrace (`distance_to_grid_boundary`, `raytrace_mesh`,
`get_index_in_direction`) is ≈ 6.7 %, and the window lookup is 1.5 %.

**Algorithmic differences found by reading both sources.**

1. **The regular-mesh track split costs O(mesh size) per segment, not O(bins
   crossed).** `MeshKind::bins_crossed` (`src/tally/mesh.rs:1375`) does three
   things on every flight segment:
   - it rebuilds all 501 plane positions per axis, which is three `Vec`
     allocations;
   - it tests every plane against the segment (1503 divisions);
   - it sorts the cuts and bins each piece at its midpoint with `get_bin`.

   OpenMC's `StructuredMesh::raytrace_mesh` (`src/mesh.cpp`) walks from cell
   to cell (a DDA). It computes only the next plane on each axis, with no
   allocation. On a 500 × 500 mesh this is the whole 29 %. The fix is to port
   the DDA, or at least to cache the edges on the mesh and search only the
   index range between `r0` and `r1`. The bins and the lengths are the same
   either way, so the fix is checkable for bit-identity against the current
   route.
2. **Cross sections are recomputed, with every channel, several times per
   flight.**
   - At locate, `macro_xs_total_urr` evaluates every nuclide's total.
   - For the tally, `macro_xs_urr` (`transport_csg.rs:2918`) evaluates the full
     `MicroXS` of every nuclide again: total, elastic, fission, each inelastic
     level, (n,2n), (n,3n), MT5, absorption, the "other" channels and
     ν-fission. It does this for every segment, even though the only score is
     flux.
   - The collision evaluates them again.

   OpenMC evaluates each nuclide once per energy. `calculate_xs` caches on
   `micro.last_E` / `last_sqrtkT`, and it reads total, absorption, fission and
   ν-fission precomputed on the nuclide's own grid: four interpolations at one
   grid index. Inelastic levels are evaluated only when a collision samples
   them.
   - Ours re-interpolates many sections per lookup, and each goes through
     `eval_section_located` with a range-check fallback.
   - It repeats this on every surface crossing, although the energy is
     unchanged. A windowed history crosses many surfaces and splits often, so
     the energy rarely changes between lookups.

   The fixes:
   - a per-history micro-xs cache keyed on `(E, T)`, as OpenMC does;
   - skip the full `MicroXS` when no tally score needs more than flux.

   Expected sign: faster with identical numbers. The cache returns the same
   values.
3. **Malloc pressure (≈ 6 %).** This comes mostly from item 1's per-segment
   `Vec`s. Removing item 1 should remove it.
4. Not a cost, but a reporting defect: our `total_histories` counts bank pops
   only, so split daughters are invisible in the work count (150 for 150
   sources). The print now says so. Comparing work per particle with OpenMC's
   `events` needs a split counter.

**Interpretation.** Items 1 and 2 together account for about 80 % of our
samples. OpenMC spends about 30 % on the same two jobs. Neither is a physics
difference: both are the same quantities computed more often or with a worse
search. They explain the gap's order of magnitude. **Not yet measured:** the
speed-up after each fix. Predicted:
- item 1 brings the mesh share near OpenMC's 7 %, about 1.4× overall;
- item 2 (cache + flux-only scoring) roughly halves the lookup share;
- together, about 3×.

That would leave an unexplained ≈ 2–3× to profile after the fixes.

### Fixes for items 1 and 2 (2026-12-20)

- **Item 1.** `regular_bins_crossed` (`src/tally/mesh.rs`) tests only the
  planes from two cells below to two cells above the segment's extent on each
  axis. Plane positions and cut parameters use the same arithmetic as the full
  scan. `regular_bins_crossed_matches_full_scan` compares the two bit for bit
  on 20 000 random segments over a 500 × 500 mesh, including axis-parallel
  segments and starts exactly on a plane.
  - This is a range-limited scan, not OpenMC's cell walk. Porting the walk
    would change the arithmetic, so bit-identity would be lost.
- **Item 2.** `XsMemo` (`src/physics/transport_csg.rs`) remembers the last
  `(material, E bits, urr_seed)` result for each of the three material
  lookups in the flight loop: total, full set, and total plus ν-fission.
  Each lookup is a pure function of that key, so a stored value is
  bit-identical. This follows OpenMC's `last_E` cache.
  - The full set is still evaluated once per energy for a flux-only tally.
    Skipping it is not done yet.

**Results.** Same windows, 150 particles, the `cargo test` run of
outram-mc-libs sharing the 4 cores, so the "after" times are upper bounds:

| | before | after |
|---|---|---|
| analog arm, 200 000 particles | 216.2 s | 154.7 s |
| generation | 32.9 s | 24.0 s |
| window arm, 150 particles | 157.8 s | **102.2 s** (1.54×) |
| windows file (`OUTRAM_WW_DUMP`) | | byte-identical (`cmp`) |
| total flux, analog and window arms | 3.442e8 / 2.575e5 | same |

**Interpretation.** The prediction was about 3× and the measured gain is
1.54×, with the CPU shared, so the prediction missed. We remain about 5.4×
slower than OpenMC (19.0 s). Not yet measured: a clean timing on an idle
machine, and a new profile to find the rest.

### Fix 3: the full cross-section set only when a score reads it (2026-12-20)

`tally_reads_macro_xs` (`src/physics/transport_csg.rs`) checks whether any
track-length score needs the full set. It does when any score is not flux,
or when k estimators are scored. A flux-only run now skips building it, and
flux never reads it.

| same windows, 150 particles | window arm | analog arm, 200 000 particles |
|---|---|---|
| original | 157.8 s | 216.2 s |
| after fixes 1 + 2 (CPU shared) | 102.2 s | 154.7 s |
| after fix 3 (machine idle) | **57.5 s** | 84.8 s |

- The windows file is byte-identical (`cmp`) and the total fluxes are
  unchanged.
- The window arm is now ≈ 3.0× OpenMC's 19.0 s.
- Part of the last step is the idle machine, not the fix. A clean before and
  after on an idle machine was not run.

### Items 1–5 as the default (2026-12-21)

The changes are in `f80dd67b7`:
- OpenMC's tabulated columns and `(1-f) y0 + f y1` on every tier, with zero
  below a threshold and no search there;
- OpenMC's `raytrace_mesh` track walk on regular and rectilinear meshes;
- a per-history, per-nuclide micro cache, with the uncached lookups removed;
- `prob >= cutoff`.

Run on an idle machine (Xeon 2.30 GHz, one thread), 150 window particles in
5 batches:

| | original | after fix 3 | now | OpenMC v0.16.0 |
|---|---|---|---|---|
| window arm | 157.8 s | 57.5 s | **30.1 s** | 19.0 s |
| analog arm, 200 000 particles | 216.2 s | 84.8 s | **42.6 s** | not run |

- The window arm is 5.2× faster than the original and 1.6× OpenMC's time.
- The windows file is **no longer** byte-identical to the earlier runs'
  (124 421 cells carry a window, against 124 488). That is expected: the
  mesh walk and the cross-section arithmetic both changed, which moves the
  analog flux that MAGIC reads by round-off.
- The total fluxes printed to 4 figures are unchanged (3.442e8 and 2.575e5).
- The OpenMC time was measured on the earlier windows file, not this one.

**Profile now** (`perf`, window arm):

| | share |
|---|---|
| free-gas target velocity (`sample_target_velocity_openmc`) | 14.6 % |
| CSG `Cell::contains` | 11.4 % |
| union-grid `locate` | 9.2 % |
| `table_xs_at_energy` + `total_at_energy` + `xs_at_energy` + `interpolate_columns` | 13.3 % |
| malloc/free | ≈ 8.6 % |
| `bins_crossed` | 4.1 % |

For comparison, OpenMC spent 3.2 % on its target-velocity sampler and
1.9 % on `Region::distance_to_nearest_surface`. The next candidates are:
- the target-velocity sampler, against OpenMC's `sample_cxs_target_velocity`;
- cell containment and neighbour lists;
- the per-segment allocations still left.
