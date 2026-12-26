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

8 of 8 files identical.

| File | What it exercises |
|---|---|
| `pin_cell.xml` + three separate files | materials, `sab`, volume, temperature, rect lattice with outer, box source with `fissionable` |
| `shapes.xml` | every surface type, unions, complements, translation, rotation, void, 3-D lattice, hex lattices, fixed source |
| `boundaries.xml` | periodic pair, albedo, white, escaped names, Watt source, `ptables`, generations per batch |
| `tallies.xml` | regular mesh, eleven filter types, the named scores, a nuclide list, analog and collision estimators |
| `hex_padding.xml` | hex lattices of 2 to 5 rings, both orientations, ids of 1 and 3 digits |

No pictures: the geometries are parser fixtures that are never transported.

## Not covered

- **Tallies:** triggers, derivatives, the elastic-only scatter score, meshes
  other than regular and the other filter types are refused. Filter and mesh
  ids are numbered by first use; a Python script that makes its filters in
  another order numbers them differently.
- **Most non-default settings** (survival biasing, cutoffs, temperature,
  triggers, weight windows) and source distributions other than point or box in
  space and monoenergetic or Watt in energy: refused.
- **Automatic ids** match Python only when every constructed object ends up in
  the model (Python also counts unused ones).
- **A setting assigned its default value** is not written; Python writes it.
- **`rectangular_prism`** was not compared: its surface order may differ from
  OpenMC's `RectangularPrism`.
- The XML of our own reactor models has not been compared with OpenMC.

## On `~(..)` (gh:#2233)

Python's `~` operator applies De Morgan before writing, so OpenMC's API writes
`~(..)` only for an explicit `openmc.Complement`. `outrammc` has no such type
and expands `!region` the same way, so the shapes OpenMC misreads cannot be
produced by this writer.
