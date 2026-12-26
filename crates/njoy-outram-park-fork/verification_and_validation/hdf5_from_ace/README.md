# HDF5 from ACE, against OpenMC (gh:#2234)

Research, education and verification use only.

## Methodology

The same NJOY2016 ACE table (`reference-data/ace/reference-njoy/endf-b-viii.0`; Li, Be, F and Zr at
900 K, U at 293.6 K, thermal as named)
is converted twice:

- OpenMC (commit `617d35a`):
  `IncidentNeutron.from_ace(t).export_to_hdf5(path)`
  (`openmc_inputs/make_references.py`);
- this crate: `write_nuclide(path, &nuclide_from_ace(&t)?)`;
- thermal tables: `ThermalScattering.from_ace(t).export_to_hdf5(path)` against
  `write_thermal(path, &thermal_from_ace(&t, None)?)`.

**Pass criterion: bit identity.** Every group, dataset and attribute present in
both, with equal type, shape and bytes. `compare.py` checks it with the HDF5 C library (h5py).
`tests/nuclide_h5_from_ace.rs` repeats it in Rust: item by item for Li6, Li7,
Be9 and U236 against the files in `openmc_outputs/`, and for all 16 tables by
a digest of the file OpenMC wrote. The Rust test does not check attribute
ranks, which `compare.py` does.

## Results (2026-12-26, h5py 3.16.0)

| table | items in OpenMC's file | differing |
|---|---|---|
| Li6 | 1299 | 0 |
| Li7 | 1406 | 0 |
| Be9 | 466 | 0 |
| F19 | 8476 | 0 |
| Zr90 | 3998 | 0 |
| Zr91 | 5975 | 0 |
| Zr92 | 6638 | 0 |
| Zr94 | 10444 | 0 |
| Zr96 | 1978 | 0 |
| U234 | 2481 | 0 |
| U235 | 15602 | 0 |
| U236 | 2473 | 0 |
| U238 | 10067 | 0 |
| Al27 thermal (coherent elastic, continuous) | 38 | 0 |
| H in H2O thermal, iwt0 (discrete) | 25 | 0 |
| H in H2O thermal, iwt2 (continuous) | 29 | 0 |

The five zirconium tables carry unresolved-resonance probability tables.
Porting them found that the writer declared the `urr` table as `(N, bands, 6)`
where OpenMC stores `(N, 6, bands)`; fixed.

Negative control: one value of Li7's file moved by one ulp is reported (1 of
1406).

Be9 first differed in five reaction labels (`(n,p0)`, `(n,d0)`, ...): the
writer's label table was incomplete. Fixed before these results.

## Transport from both sets of files (2026-12-26)

`openmc_inputs/transport_both.py`: bare uranium sphere (r = 8.7407 cm, U234,
U235, U238 at 293.6 K), 5000 particles, 30 batches, 5 inactive, seed 1.
OpenMC v0.16.0 with the PETIR shim, one thread, once on each file set.

**Result: identical** 30 generation k values, combined k
(1.00277 ± 0.00276 in both), source bank and global tallies. This exercises
the three uranium files only; no thermal or light-nuclide file was
transported.

## Not covered

- **A table with only a total or only a prompt ν̄**, a polynomial ν̄, and
  delayed-group probabilities that vary with energy: ported, **not known to be
  exercised**.
- **Thermal** incoherent and mixed elastic: ported, not exercised. A table
  name upstream would guess by fuzzy match is refused (pass the name).
- Laws exercised by Li6, Li7, Be9 and F19: `level`, `continuous`, `discrete_photon`
  and `correlated` (Be9, F19). Maxwell, evaporation, Watt, `kalbach-mann` and
  `nbody` are ported but **not exercised**, so not verified.
- HDF5's own storage layout (chunking, object order, string padding) is not
  compared.
