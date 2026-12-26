# Nuclide HDF5 from ACE, against OpenMC (gh:#2234)

Research, education and verification use only.

## Methodology

The same NJOY2016 ACE table (`reference-data/ace/reference-njoy/endf-b-viii.0/900K`)
is converted twice:

- OpenMC (commit `617d35a`):
  `IncidentNeutron.from_ace(t).export_to_hdf5(path)`
  (`openmc_inputs/make_references.py`);
- this crate: `write_nuclide(path, &nuclide_from_ace(&t)?)`.

**Pass criterion: bit identity.** Every group, dataset and attribute present in
both, with equal type, shape and bytes. `compare.py` checks it with the HDF5 C
library (h5py); `tests/nuclide_h5_from_ace.rs` checks it in Rust for Li6, Li7
and Be9 against the files in `openmc_outputs/` (it does not check attribute
ranks, which `compare.py` does).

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

The five zirconium tables carry unresolved-resonance probability tables.
Porting them found that the writer declared the `urr` table as `(N, bands, 6)`
where OpenMC stores `(N, 6, bands)`; fixed.

Negative control: one value of Li7's file moved by one ulp is reported (1 of
1406).

Be9 first differed in five reaction labels (`(n,p0)`, `(n,d0)`, ...): the
writer's label table was incomplete. Fixed before these results.

## Not covered

- **Fissionable tables** (ν̄, delayed neutrons): refused.
- **Thermal scattering** files.
- Laws exercised by Li6, Li7, Be9 and F19: `level`, `continuous`, `discrete_photon`
  and `correlated` (Be9, F19). Maxwell, evaporation, Watt, `kalbach-mann` and
  `nbody` are ported but **not exercised**, so not verified.
- HDF5's own storage layout (chunking, object order, string padding) is not
  compared.
