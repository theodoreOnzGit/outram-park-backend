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
