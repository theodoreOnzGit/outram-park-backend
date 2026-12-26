# `Material` composition against OpenMC (gh:#2234)

Research, education and V&V only.

## Methodology

`outrammc::Material::{add_nuclide, add_nuclide_percent, add_element,
set_density, atom_densities}` against OpenMC v0.16.0 (`617d35a`)
`openmc.Material.get_nuclide_atom_densities()`. The reference script is
`openmc_inputs/reference.py` (no `cross_sections.xml` configured; numpy 2.5.5,
CPython 3.13); its output is `reference.txt`. Eight materials cover natural
expansion, uranium enrichment, two-isotope enrichment by atom and by weight,
atom and weight percent, and the `g/cm3`, `kg/m3`, `atom/b-cm`, `atom/cm3` and
`sum` units. Pass criterion: same nuclides, same order, every density bit for
bit. Test: `tests/material_composition_vs_openmc.rs`.

## Results

2026-12-26: all eight materials identical.

## Limits

- `add_element` always expands to every natural isotope, as OpenMC does with no
  `cross_sections.xml`; with one configured OpenMC folds absent isotopes.
- `add_elements_from_formula`, `mix_materials`, `'macro'` density and
  `add_components` are not ported.
- The atomic masses (`src/material/atomic_mass.rs`, 3564 entries) were written
  out from `openmc.data` 0.16.0.
