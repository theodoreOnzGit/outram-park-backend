# OpenMC XML export, byte for byte (gh:#2234)

AI-written; not yet reviewed by a human.

## Methodology

- **Computed:** the text `outrammc` writes (`model_xml`, `materials_xml`,
  `geometry_xml`, `settings_xml`; `src/pyapi/xml_export.rs`).
- **Reference:** the files OpenMC v0.16.0 (`617d35a`, `upstream/openmc`) writes
  for the same models, made by `openmc_inputs/make_reference.py` with OpenMC's
  Python API. No cross-section library: nothing is transported.
- **Pass:** equal bytes (`tests/openmc_xml_export.rs`).

To regenerate, from `openmc_inputs/`:
`PYTHONPATH=<workspace>/upstream/openmc python make_reference.py`
(needs OpenMC's Python dependencies and an `openmc` package version visible to
`importlib.metadata`).

## Results (2026-12-26)

~~8 of 8~~ ~~9 of 9~~ 10 of 10 files identical (`source_distributions.xml` added the same
day, `source_more.xml` after it).

| File | What it exercises |
|---|---|
| `pin_cell.xml` + three separate files | materials, `sab`, volume, temperature, rect lattice with outer, box source with `fissionable` |
| `shapes.xml` | every surface type, unions, complements, translation, rotation, void, 3-D lattice, hex lattices, fixed source |
| `boundaries.xml` | periodic pair, albedo, white, escaped names, Watt source, `ptables`, generations per batch |
| `tallies.xml` | regular mesh, eleven filter types, the named scores, a nuclide list, analog and collision estimators |
| `source_distributions.xml` | cartesian, cylindrical and spherical source spaces, a monodirectional angle, uniform and Maxwell energies, a source time, three sources |
| `source_more.xml` | point clouds (one biased), a mu-phi angle, discrete (biased), tabular, power-law, normal and mixture distributions, and `<bias>` distributions |
| `hex_padding.xml` | hex lattices of 2 to 5 rings, both orientations, ids of 1 and 3 digits |

No pictures: the geometries are parser fixtures that are never transported.

## Not covered

- **Tallies:** triggers, derivatives, the elastic-only scatter score, meshes
  other than regular and the other filter types are refused. Filter and mesh
  ids are numbered by first use; a Python script that makes its filters in
  another order numbers them differently.
- **Most non-default settings** (survival biasing, cutoffs, temperature,
  triggers, weight windows): refused.
- ~~**Source distributions** other than point or box in space and monoenergetic
  or Watt in energy: refused.~~ **CORRECTED 2026-12-26:** cartesian,
  cylindrical and spherical spaces, a monodirectional angle, and uniform,
  Maxwell and Watt energy and time are written. ~~Still refused: discrete,
  tabular, power-law, normal and mixture distributions (ours keep derived forms,
  not the values given), biased ones, polar-azimuthal angles, point clouds and
  mesh sources.~~
  **CORRECTED 2026-12-26:** all but mesh sources are now written. The
  distributions keep the values they were built from beside the derived tables.
  This crate has no mesh-source or decay-spectrum type, so there is nothing
  to write for them. Refused: `AngleKind::PolarAzimuthal` (it
  holds `ScalarDist`s, not OpenMC's distributions).
- **Automatic ids** match Python only when every constructed object ends up in
  the model (Python also counts unused ones).
- **A setting assigned its default value** is not written; Python writes it.
- **`rectangular_prism`** was not compared: its surface order may differ from
  OpenMC's `RectangularPrism`.
- ~~The XML of our own reactor models has not been compared with OpenMC.~~
  **CORRECTED 2026-12-27:** EBR-II and the MSRE only, as round trips (below).

## Reactor model: EBR-II, round trip (2026-12-27)

`nee_soon::ebr2_core`'s default study (7 materials, hex lattice, 1000
particles x (2+3), seed 7) written by `model_xml`, read by OpenMC v0.16.0's
`Model.from_model_xml` and written again by `export_to_model_xml`: **identical,
333 lines**.

This is weaker than the table above. OpenMC reads our file rather than
building the model itself, so it shows that the text is in the form OpenMC's
writer produces, not that our ids, orders or values are what a Python script
for this model would give. No test repeats it, and nothing was transported.

## Reactor model: MSRE, round trip (2026-12-27)

`nee_soon::msre_n1`'s default plan, in `Core` with the full thermal shield,
rods at 20 in, out and 40 in, and the salt level at 100 cm
(`StudyPlan::openmc_materials`, `Core::openmc_geometry`), written by
`model_xml`, read and written again by OpenMC v0.16.0 the same way:
**identical** (empty `diff`, 375 lines).

Two limits. It is a round trip, as above. And this file **does not run in
OpenMC**: the model names the INOR-8 nuclides processed at the solid's
temperature with an `s` suffix (`Fe58s`, `Ni58s`, ...), which OpenMC warns are
not GNDS names and no standard library holds.

## Reactor models: HTTR and the surface-tracked Seker bed, round trip (2026-12-28)

Read by OpenMC v0.16.0's `Model.from_model_xml` and written again by
`export_to_model_xml`; all byte-identical:

| file | written by | lines |
|---|---|---|
| HTTR fuel pin | `tests/httr_ladder_openmc.rs` (`HTTR_LADDER_EXPORT`) | 15493 |
| HTTR fuel block | same | 15539 |
| HTTR 7-column cluster | same | 62404 |
| HTTR full core | same | 186613 |
| Seker bed, one layer, surface tracked | `examples/seker_bed_surface_xml.rs` | 8174 |
| HTR-10 core, 9 layers, surface tracked | `nee_soon` `tests/htr10_core_openmc_xml.rs` (`HTR10_XML_EXPORT`) | 40658 |

The HTR-10 core needed two changes: `htr10_openmc_core_geometry`, which keeps
the `openmc` materials (~~materials bind thermal tables per nuclide entry,
which the writer refuses~~ **CORRECTED 2026-12-28:** the `openmc` material set
states its tables per material), and a repeated cell id in all-helium bed
tiles, which OpenMC refuses.

The HTTR files differed at first: the exporter wrote `7 (-8 12 -13)` where
OpenMC writes `7 -8 12 -13`. It ported `Intersection.__and__` (`region.py`)
but not `Halfspace.__and__` (`surface.py`), which flattens a half-space in
front of an intersection, and `|` alike. Fixed; OpenMC's transport results on
the new files are the same as on the old. Same limit as above: a round trip,
and nothing here repeats it automatically.

## Library benchmark models, byte for byte (2026-12-28)

`godiva.xml` and `jemima.xml`: `vv::godiva` and `vv::jemima` written by
`model_xml`, against the same models written with OpenMC v0.16.0's own Python
API (`openmc_inputs/make_reference.py`). **Identical.** Unlike the round trips
above, `tests/openmc_xml_export.rs` repeats this on every run. HST-009 is not
compared: its `vv` geometry does not declare the water S(a,b) table, which
the drivers bind separately, so its XML would describe a different model.

## HTR-10 group-constant (MGXS) cells, round trip (2026-12-29)

`nee_soon::htr10_mgxs::cells`, **surface-tracked** builds
(`majorant_index = usize::MAX`), written by `model_xml` through a temporary
hook and read and written again by OpenMC v0.16.0; nothing repeats this
automatically.

| cell | lines | result |
|---|---|---|
| single graphite pebble | 370 | identical |
| single fuel pebble | 1120 | identical |
| Seker cluster, 1 ring | 1331 | one line differs: we write `n_axial="1"` on a one-level hex lattice; OpenMC's reader collapses such a stack (`lattice.py:1549`) and drops it. OpenMC's own Python API writes `n_axial="1"` for a lattice built with one level (checked), so this is the round trip, not the writer |

The default (delta-tracked) cells are refused, as OpenMC has no delta
tracking.

## All reactor round trips repeated (2026-12-29)

At the commit that adds this section, with `openmc_inputs/roundtrip.py` and
OpenMC v0.16.0: **all identical**.

| file | written by | lines |
|---|---|---|
| EBR-II | `nee_soon` `tests/openmc_xml_reactor_exports.rs` (`OPENMC_XML_EXPORT`) | 333 |
| MSRE (full shield, rods 20 in / out / 40 in, salt to 100 cm) | same | 373 |
| HTTR pin, block, cluster, full core | `tests/httr_ladder_openmc.rs -- --ignored` (`HTTR_LADDER_EXPORT`) | 15493, 15539, 62404, 186613 |
| HTR-10 core, 9 layers, surface tracked | `tests/htr10_core_openmc_xml.rs` (`HTR10_XML_EXPORT`) | 40658 |
| Seker bed, one layer, surface tracked | `examples/seker_bed_surface_xml.rs` | 8174 |

The MGXS cells were not repeated: neither their source nor the writer has
changed in behaviour since their round trip above. The example
`htr10_cell_openmc_xml_export` is a different, hand-formatted writer for deck
generation; OpenMC reads its files but writes them out differently, so it is
not part of this comparison.

## Reactor models that cannot be exported (2026-12-27)

| model | why |
|---|---|
| Seker bed (`pebble_beds::htr10::seker::bed`) | its fuel balls are a double-heterogeneity universe; OpenMC has none. Tried: `model_xml` refuses with that message. The surface-tracked bed, `bed_surface_tracked`, does export (round trip above) |

Comparing these needs either a different model on the OpenMC side (an
explicit TRISO lattice) or an OpenMC extension, so none is planned here.

## On `~(..)` (gh:#2233)

Python's `~` operator applies De Morgan before writing, so OpenMC's API writes
`~(..)` only for an explicit `openmc.Complement`. `outrammc` has no such type
and expands `!region` the same way, so the shapes OpenMC misreads cannot be
produced by this writer.

## Internal path against the XML path (phase 4, XML half)

`tests/internal_vs_xml_path_2234.rs` (needs the ENDF/B-VIII.0 HDF5 library in
`OUTRAM_ICSBEP_XS`). A model built with `outrammc` is run directly, and again
after `model_xml` and `openmc_xml::read_model`. Required: the same bits in `k`
of every generation, the combined `k` and a material tally.

| model | 2026-12-26 |
|---|---|
| reflective water pin cell, bound H, fissionable box source | identical |
| graphite hex lattice with an outer universe, mixed boundaries, plain box source | identical |

500 particles, 6 batches. Both materials are at 300.15 K, because the XML
runner (`examples/seker_bed_xml_keff.rs`) takes thermal tables at that
temperature whatever the model says.

**Found by this test:** the writer put OpenMC's `fissionable` constraint on
every box source, while the run applies it only with
`options.source_only_fissionable`. The writer now follows the flag.

Not covered: the HDF5 files, which both paths read (writing them from ACE is
phase 3, ~~not done~~ **CORRECTED 2026-12-27:** done, gh:#2234).

## Phase 4, the path that skips HDF5 (2026-12-26)

`tests/internal_vs_hdf5_path_2234.rs`: three NJOY2016 ACE tables (U234, U235,
U238 at 293.6 K) loaded directly (`Nuclide::from_ace`) and through
`nuclide_from_ace`, `write_nuclide`, `read_nuclide`, `Nuclide::from_hdf5`.
Bare sphere r = 8.7407 cm, 2000 particles, 20 batches, 5 inactive.

**Result: same bits** in `k` of all 20 generations, the combined `k`
(1.0023521808837397 both ways) and a five-score material tally.

Not covered: thermal tables, and any nuclide other than these three.

## `export_to_xml` (2026-12-29)

`Materials`, `Geometry`, `Settings` and `Model` have OpenMC's `export_to_xml`.
`Model::export_to_xml(directory)` writes `settings.xml`, `geometry.xml`,
`materials.xml` and `tallies.xml`; plots are not written.
`tests/openmc_xml_export.rs` compares the written files with OpenMC 0.16.0's
byte for byte. `make_reference.py`, re-run on 2026-12-29, reproduced every
earlier reference file exactly and wrote `tallies_separate.xml`.

## Reading a deck into a runnable model (2026-12-29)

`Model::from_model_xml(path)` and `Model::from_xml(geometry, materials,
settings)` read OpenMC's decks; `load_data` then loads the nuclear data, as for
a model built in Rust. Tallies are not read, and only eigenvalue decks are.

**Results, 2026-12-29**, ENDF/B-VIII.0 HDF5 library:
`tests/internal_vs_xml_path_2234.rs` (both cases) gives k by generation, the
combined k and the material tally bins of `from_model_xml` bit-identical to the
model built in Rust.
