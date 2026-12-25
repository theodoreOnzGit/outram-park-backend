# OpenMC's lattice decks, run by both codes (gh:#2201)

Test: `tests/openmc_regression_decks.rs`. Map of all of OpenMC's regression
tests against ours: [`test_map.md`](test_map.md).

## Methodology

OpenMC v0.16.0's own `inputs_true.dat` for `lattice_multiple` and
`lattice_hex_coincident`, run through `libopenmc` on one thread with PETIR's
maths shim (`openmc_inputs/run_deck.py`), and rebuilt by hand in Rust. Both on
the ENDF/B-VIII.0 HDF5 library; natural carbon becomes C12 in both. Pass:
every generation's `k`, bit for bit.

## Results, 2026-12-23 (x86_64 Linux, 4 cores)

Both bit-identical. Neither was on the first attempt for the hex deck, and our
own TRISO-in-hex model was not either. What was wrong:

| defect | effect | fix |
|---|---|---|
| The analog absorption variate was drawn when the absorption cross section was zero (He-4); OpenMC skips it | random stream one draw off after such a collision | `scatter_ladder_xi` |
| A hex lattice distance rebuilt the position as tile-local plus offset | a few units in the last place at tile edges | call it as OpenMC does |
| The box source gave up after 10 000 rejections; OpenMC allows 10^6 | 383 of 400 source sites on the TRISO model, so `k` was biased low by the same fraction once `k` was divided by 400 again | OpenMC's limit |

The second changes only last digits. The first changes the random walk, not
the physics it samples. The third was wrong.

**2026-12-24:** the two decks in `tests/openmc_regression_decks.rs` are now
written with the `outrammc` API and are still bit-identical. The API needed
`Geometry::materials` (OpenMC's `materials.xml` order): without it nuclides are
numbered by first use in the cells, each nuclide's URR random stream moves, and
the hexagonal deck diverges from its first generation.

## 2026-12-24: decks generated onto the `outrammc` API (gh:#2201)

**Method.** `openmc_inputs/gen_deck.py` runs a regression test's deck through
libopenmc (PETIR maths shim, one thread) for its atom densities and the k of
every generation, reads the geometry with OpenMC's Python API and writes
`tests/openmc_decks_generated.rs`. Pass criterion: every generation's k bit for
bit. A deck needing something the generator or the port does not express is
refused and listed, with the reason, in that file's header. ~~Tallies are not
compared here.~~ **CHANGED 2026-12-24:** track-length tallies are compared,
nuclide bins included, and surface and mesh-surface current tallies, rectilinear, cylindrical,
spherical, moved and mesh-born mesh filters, material-from filters and
(n,gamma) scores, and the collision estimator (all 64
decks identical).

**Results.** ~~35 decks generated, 33 identical. `quadric_surfaces` and
`salphabeta` differ; cause not yet found.~~ **CORRECTED 2026-12-24:** 64 decks
generated, all identical (`cargo test --release -p outram-mc-libs --test
openmc_decks_generated -- --ignored`, 64 passed).

**A defect this found.** `outrammc` lengths went through `uom`'s metres and
came back one rounding step off (`cm(-7.0)` placed a plane at
`-7.000000000000001`). The particle track on `complex_cell` then differed from
OpenMC's at its third state. Before the fix: 9 of 36 differed; after, 2 of 35
(one further deck, `lattice_distribrho`, is now refused: it sets cell
densities, which the generator had been dropping). Numbers written to more
than about 15 digits cannot be recovered from metres at all; `Cell::translation_at`
takes those in centimetres (`triso`).

**Later the same day.** Settings that only change output or diagnostics
(entropy mesh, state and source points, confidence intervals, trace, log grid
bins) no longer refuse a deck: 44 decks generated, 42 identical, the same two
differ. ~~Only `k` by generation is asserted; fission banks, tracks and tallies
are not yet compared for these decks.~~ **Added the same day:** the source bank
made after each generation but the last is asserted too (a 64-bit digest over
r, u, E and wgt of every site, in bank order); it matches in all 42. Particle
tracks and tallies are not yet compared for these decks.

**Tallies (added 2026-12-24, gh:#2201).** Each deck's track-length tallies
are now asserted too: an FNV-1a digest over every bin's `(sum, sum_sq)`, bit
for bit, against the OpenMC statepoint. Result: **15 tallies, all identical**
(material, cell, energy, regular mesh, and translated or rotated mesh filters).
The other tallies of these decks are listed, with the reason, at the top of
`tests/openmc_decks_generated.rs`: analog and collision estimators, per-nuclide
bins, surface current, and several filters and scores are not yet compared.
Three differences were found and fixed: a mesh tally rebuilt its segment from
the midpoint instead of using the flight's ends and direction (last bit); a
cell filter scored only the deepest matching level; and the port had no mesh
filter translation or rotation. Each batch is now normalised as
`value * (1 / n_particles)`, as upstream does, instead of dividing by the
source weight.

**Fixed source (added 2026-12-24, gh:#2201).** `void`, `filter_meshborn` and `fixed_source`
are now asserted through their tallies, bit for bit. Getting there fixed four
differences in the port's external source: the draw order is now space, angle,
energy (was space, energy, angle); the isotropic angle draws the azimuth
first; a sampled position outside the geometry is redrawn (it was
transported); and the source strength is applied in the tally normalisation
rather than in the particle weight. The generator also now writes any number
of 16 or more digits as it stands, because `uom`'s metres returned a 7.06 cm
radius one step off.

**k triggers (added 2026-12-24, gh:#2201).** Four trigger decks are asserted
bit for bit. The port's trigger tested the per-generation `k`; it now tests the
combined estimate, as upstream's `check_keff_trigger` does, and the check after
a run uses the same test (a run stopped by the trigger was reported as an empty
fission bank). The reference script now steps until OpenMC says it has finished
and writes its own final state point. ~~Decks with tally triggers are not ported.~~
**CHANGED 2026-12-25:** tally triggers are ported (`Tally::with_trigger`, one
triggered tally per run) and `trigger_tallies` is asserted. Its `k` trigger is
never met, so the tally trigger was also probed in temporary copies with a
loose `k` threshold (0.05): at tally thresholds 0.5 and 0.0095, OpenMC stops at
batch 10 and 15, and both runs match it bit for bit.

**Last two differences closed the same day; 44 of 44 identical** (k and source
bank). Causes, each shown by splitting the deck:

- `salphabeta`, S(a,b) `fraction` below 1: the port split the nuclide into a
  bound and a free one. OpenMC blends the cross sections inside one nuclide and
  picks free or bound at the collision; the port now does the same.
- `salphabeta`, `c_Zr_in_ZrH`: the port's bound copy drew its unresolved-
  resonance variate at its own position in the nuclide list; it now uses the
  original nuclide's.
- `quadric_surfaces`: the port composed every reflective surface through a
  corner into one reflection, a workaround for its old nudge. OpenMC reflects
  off the crossed surface only; the workaround is removed.

**Four more decks the same day: 48 of 48** (`infinite_cell`, `ptables_off`,
`survival_biasing`, `uniform_fs`). Two needed fixes:

- `uniform_fs`: OpenMC leaves the first generation unweighted and rescales the
  source weights to the particle count after it; the port did neither.
- `survival_biasing`: the port played roulette before the scatter; OpenMC plays
  it after, and has already advanced the unresolved-resonance stream.

**`periodic` and `periodic_hex` added: 50 of 50.** `Geometry::periodic_surfaces`
is new in the API. Two fixes: a periodic crossing now leaves the particle on the
partner surface (it was nudged off it), and the translation is built along the
plane's `(A, B, C)` as written, not the unit normal.

**Particle tracks (added 2026-12-24, gh:#2201).** Every generated deck also
compares particle tracks: position, direction, energy and time of each state
of OpenMC's first 1000 histories (`openmc -t`), as one digest. Weight is not
compared (OpenMC zeroes it on an absorbed particle's last state). Mesh-surface
tallies are removed from a deck before the reference run: they are not
asserted, and OpenMC leaves a leaking particle `TINY_BIT` further on when one
is active. All 59 decks are identical. Three differences were found and fixed:
the neutron speed was non-relativistic; a banked fission neutron was born at
time zero instead of its parent's time (plus the precursor decay time when
delayed); and IFP's lifetime was the history clock rather than the time since
the particle was made.

**IFP kinetics scores (2026-12-25, gh:#2201).** `ifp/total` and `ifp/groupwise`
are asserted: `k`, the fission bank and the `ifp-time-numerator`,
`ifp-beta-numerator` (also by delayed group) and `ifp-denominator` tallies are
bit-identical to OpenMC v0.16.0; 122 of 122 deck tests pass. Method: the deck's
`model.xml` run by both codes, OpenMC with PETIR's maths. The port carries each
source site's lineage in the sequential driver and scores at a collision that
banked a site, as `tally_scoring.cpp:943-1002` does. An IFP tally with any
filter other than a delayed-group filter is not supported. Two defects were
found: ancestor lifetimes were rounded to 1 ns, and the lineage recorded the new
neutron's delayed group where `ifp()` records the fissioning neutron's
(`step_scored`, so its `beta_eff` read one generation too shallow).

## Particle production, local and shared secondary banks (2026-12-25, gh:#2201)

Method: the `particle_production_fission/local` and `/shared` decks, tally sums
and tracks bit for bit against PETIR-shimmed OpenMC v0.16.0. Result: both pass
(124/124 deck tests). Two differences were found and fixed: the transport never
gave a particle-production filter its secondaries, and in the local mode the
extra `(n,xn)` neutrons were held apart from the fission sites instead of in
OpenMC's one bank, so they were followed in a different order.

## Windowed multipole (2026-12-25, gh:#2201)

Method: the `multipole` deck (cell temperatures 500, 700, 0 and 800 K over a
lattice, `temperature = {'multipole': True, 'tolerance': 1000}`), k, fission
bank, tallies and tracks bit for bit against PETIR-shimmed OpenMC v0.16.0.
OpenMC is given the port's own embedded WMP data:

```
cargo run --release -p njoy-outram-park-fork --example wmp_core_to_h5 -- <wmp dir>
python3 openmc_inputs/make_wmp_cross_sections.py <cross_sections.xml> <wmp dir> <out.xml>
```

and `gen_deck.py` runs with `OPENMC_CROSS_SECTIONS=<out.xml>`.

Result: all 98 526 track states and every other digest identical (126/126 deck
tests). Found and fixed on the way:

| Difference | First seen at |
|---|---|
| `SQRT_PI` was the correctly rounded value; OpenMC's `std::sqrt(PI)` is one bit lower | track state 15 |
| OpenMC's free-gas `kT` for a multipole nuclide is `sqrtkT * sqrtkT` | track state 66 |
| 0 K pole form: GCC complex division (Smith's method), not the textbook formula | track state 19 512 |

`diff_tally` also runs on this data. ~~Only its k is compared: every one of
its tallies has a derivative, which the generator does not yet express.~~
**CORRECTED 2026-12-25**, see below.

## Differential tallies (2026-12-25, gh:#2201)

Method: the `diff_tally` deck, whose 20 tallies differentiate with respect to
a material's mass density, a nuclide's atom density (O16, U235) and a
temperature (windowed multipole), with the collision and analog estimators.
`src/tally/differential.rs` ports `src/tallies/derivative.cpp`.

Result: k, fission bank, tracks and all 20 tallies bit-identical (126/126 deck
tests). One port error found: upstream's one-nuclide temperature `nu-fission`
factor is `dsig_f / sigma_f`, not divided by `nu sigma_f`.

## Lost particles (2026-12-25, gh:#2201)

Method: the three `particle_restart_*` decks, a sphere with no boundary
condition. OpenMC writes a restart file for each lost particle; the digest is
over (batch, id, weight, energy, position, direction, time) of every file, in
(batch, id) order, against the port's lost-particle records
(`CsgPowerIteration::lost_particles`, `FixedSourceResult::lost`). Running a
restart file again is not ported.

Result: the same 4, 5 and 5 particles lost, records bit-identical, with
tracks, k and fission banks (129/129 deck tests).

## Surface source write and read (2026-12-25, gh:#2201)

Method: the `surface_source` test's two h5 cases (void spheres, 10 000
histories). Write: the recorded sites (position, direction, energy, time,
weight), in file order, against OpenMC's `surface_source.h5`, with tracks and
the flux tally. Read: replay those sites. The read case replays the file that
the PETIR-shimmed OpenMC writes, **not** the test's own
`surface_source_true.h5`, which was made with another maths library. ~~MCPL
cases are not run.~~ **CORRECTED 2026-12-25:** the two MCPL cases are run by
`tests/openmc_surface_source_mcpl.rs`: the written file matches OpenMC's byte
for byte apart from the program name in its header, and the read case's tally
and tracks are bit-identical.

Result: all 1000 sites, both runs' tracks and flux tallies bit-identical
(131/131 deck tests). The `surface_source_write/case-*` decks' own files are
still not compared (their k, bank and tracks are).

## Weight windows with survival biasing; tally slice merge (2026-12-25, gh:#2201)

Decks `weightwindows/survival_biasing/{local,shared}` (14.1 MeV into
tungsten, fixed source, 250 histories) and `tally_slice_merge`, which were
missing from the deck list. Method as above: tracks, lost particles and
tallies against the PETIR-shimmed OpenMC. The generator adds energy bounds to
a parse-only copy of the deck, because OpenMC's Python reader cannot read a
window without them.

Result: 134/134 decks bit-identical. Before the fixes both weight-window decks
failed. Departures from OpenMC found and fixed, all in fixed source:

| port did | OpenMC does |
|---|---|
| wrote two track states when a window killed a particle (collision or surface) | one state, weight 0 |
| gave each window-split daughter a jumped-ahead random stream | daughters continue the parent's stream |
| kept split daughters apart from other secondaries | one last-in, first-out secondary bank |
| revived a banked secondary at weight 1 with fresh window anchors | banked weight; `wgt_born`, `wgt_ww_born`, `n_split` inherited |
| applied the birth window to every revived secondary | source particles only |
| restarted the URR stream and cross-section cache for each secondary | one per source history |
| scattered after survival biasing left exactly zero weight | the particle is dead, no scatter |
| no roulette for a neutron outside the window mesh | survival-biasing roulette |

The yield-weighted and (n,2n) secondaries of a fixed-source run now also go
to that one bank. Track weights of a last state are not compared (OpenMC
zeroes them on death).

## Collision-track files (2026-12-25, gh:#2201)

**Method.** For the seven `collision_track` cases, a second run records
collision tracks (`ExtraScoring::with_collision_track`, closing each
generation as the caller) and every field of every record is digested in file
order, against the same digest of OpenMC's `collision_track.h5`.

**Result:** 134/134 deck tests pass, the seven record files bit-identical.
The one departure was ids: the python-like API dropped a material's and a
universe's id, and did not carry `Cell::id` into the transport cell.
`Material::id`, `Universe::id` and the lowering now do
(`user_ids_reach_the_lowered_model`).

## Surface-source files of eigenvalue runs (2026-12-25, gh:#2201)

**Method.** For the `surface_source_write` cases, a second run records the
crossings of the active batches (`ExtraScoring::with_surface_source`, with
`SurfaceSource::with_cell` for `cell`/`cellfrom`/`cellto`, ported from
`add_surf_source_to_bank`) and digests position, direction, energy, time and
weight of every site in file order, against OpenMC's `surface_source.h5`.

**Result:** 134/134 deck tests pass. Most files hold the 300-site cap; three
hold 41, 50 and 74; five are empty in both codes. `surf_id` is not part of the
digest, and MCPL output is not exercised by these cases' digests.

## Shannon entropy (2026-12-25, gh:#2201)

**Method.** A deck with an `entropy_mesh` runs once more with
`Model::entropy_mesh`, and every generation's entropy is compared, by bits,
with the statepoint's `entropy`.

**Result:** the `entropy` deck (10 generations) is bit-identical. Two cases
that had been left out of the deck list, `filter_distribcell/case-4` and
`torus/large_major`, were added and match. Deck tests 136/136.

## Edges and corners of a reflective box (2026-12-25, gh:#2201)

**Method.** `openmc_inputs/corner_decks.py` writes one fixed-source deck per
ray (5 starts within 1e-7 cm of an edge or corner, 6 directions, water at
0.5 g/cm3); `gen_deck.py` turns them into `tests/openmc_corner_decks.rs`:

```bash
python corner_decks.py <empty dir>
python gen_deck.py <that dir> <libopenmc.so> <shim.so> \
    ../../../tests/openmc_corner_decks.rs $(ls <that dir>)
```

(then restore the file's header). **Result:** 30/30 bit-identical: tracks,
tallies and lost particles. A ray that hits an edge exactly is lost after
reflecting, in OpenMC and here alike. One departure was found and fixed: a
particle lost on leaving a surface wrote a second track state.

## Restart from a state point (2026-12-25, gh:#2201)

**Method.** `statepoint_restart` (10 batches, restarted after 7) and
`trigger_statepoint_restart` (restarted after 15, ends on a k trigger at 41).
OpenMC first: `openmc_inputs/restart_check.py` runs each deck with a state point
at that batch, restarts from it with `-r`, and compares batch count, k by
generation, combined k, global tallies and every tally's results as bytes.
The port: `assert_restart` in the generated deck test takes a state point
(`StatePointSlot`), resumes a second run from it (`KeffSettings::restart`) and
asserts the generations run, k by generation, combined k and the tally digest
against the same pinned OpenMC numbers as the full run.

**Result.** OpenMC's restart is bit-identical to its full run on both decks,
and so is the port's. `sourcepoint_restart`'s `test.py` only checks the run
that wrote the state point, which its deck already compares.

**Limits.** The state is passed in memory, not through a `statepoint.h5`
file. Only the single-thread CSG driver restarts; `run_par` ignores the two
settings. IFP lineage and the leakage spectrum are not saved.

## Tally sums and products (2026-12-25, gh:#2201)

**Method.** `tally_arithmetic`: the five products of its two tallies (default,
and the four tensor/entrywise choices of nuclides and scores).
`tally_aggregation`: the sums over the energy filter, the distribcell filter,
the nuclides and the scores. `openmc_inputs/post_ref.py` makes each with
OpenMC's Python (`Tally.hybrid_product`, `Tally.summation`) from its own
statepoint and digests the means then the standard deviations; the port makes
the same from its own tallies (`tally::hybrid::LabelledTally`).

**Result.** All nine derived tallies bit-identical. Not ported: derived
filters, sparse tallies, the `+ - / ^` products.

**Not compared, by maintainer decision** ("ignore ... openmc own plumbing for
now", 2026-12-24): the text and file outputs of the `output`, `model_xml` and
`cpp_driver` tests.
