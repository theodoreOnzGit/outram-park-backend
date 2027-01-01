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

## Water-moderated transport (2026-12-29)

`openmc_inputs/transport_water.py`: a uranium-water sphere (r = 16 cm;
U234, U235, U238, H1, O16 at 293.6 K, with the H-in-H2O thermal table),
5000 particles, 30 batches, 5 inactive, seed 1, OpenMC v0.16.0 with the PETIR
shim, one thread, once on each file set. The ACE tables are this workspace's
NJOY port's (`write_ace_library`); njoy's files are written by the
`ace_to_hdf5` example.

**Result: identical** 30 generation k values, combined k
(1.02575 ± 0.00418 in both), source bank and global tallies. The six file
pairs also compare item by item with `compare.py`: 2481, 15602, 10067, 89,
4156 and 25 items, 0 differing.

This covers what the uranium sphere above did not (thermal scattering and
light nuclides). It is a hand-run record; no Rust test repeats it.

## Further laws (2026-12-26)

Same two converters, compared item by item with h5py. The ACE tables are this
workspace's NJOY port's, not NJOY2016's: what is compared is the conversion of
one table by two converters.

| tables (293.6 K) | laws they add | result |
|---|---|---|
| Al27, B10, B11, Cr50, Cr52, Cr53, Cr54, Cu63, Cu65, Fe54, Fe56, Fe57, H1, Mg24, Mg25, Mg26, Mn55, O16, Si28, Si29, Si30, Ti46, Ti47, Ti48, Ti49, Ti50, U234 | Kalbach-Mann (Al27, O16, B11 and others) | 27 of 27 identical |
| H2 (ENDF/B-VIII.0) | N-body phase space | identical |
| U238 (JENDL-3.3) | evaporation | identical |

Natural carbon (ENDF/B-VII.0) is identical too (638 items) when written
with `write_nuclide_as_openmc`. `write_nuclide` still refuses it: MT=57's
`level` law has its threshold (1.447204e7 eV) below the first non-zero grid
point (1.45e7 eV), and such a file can crash OpenMC in transport. Whether
OpenMC's own file for this table does so has not been tested.

No tape here uses the Maxwell or Watt laws, so both were made by editing the
U238 (JENDL-3.3) table's evaporation law (`openmc_inputs/edit_ace_laws.py`):
law 7 has the same layout; law 11 takes a(E) = T(E) and b = 2 /MeV. These are
synthetic tables, a test of the conversion only. Maxwell: 1591 items, 0
differing. Watt: 1595 items, 0 differing.

Also 2026-12-26, identical to OpenMC:

- **Incoherent thermal elastic:** H in ZrH at 296 K, made by this
  workspace's LEAPR, THERMR and ACER (`write_ace_library --thermal-leapr
  HinZrH:HinZrH:n-001_H_001-ENDF8.0-Beta6.endf:hzrh`), 28 items.
- **A table with only a total ν̄, tabulated (1469 items) or polynomial
  (1467 items):** U238 (JENDL-3.3) edited with `edit_ace_laws.py ... total`
  or `poly`. Synthetic tables, a test of the conversion only.

~~Still not exercised: mixed thermal elastic (no tape here carries it), a
prompt-only ν̄, and energy-dependent delayed fractions.~~ **CORRECTED
2026-12-27:** all three are exercised below, on edited tables.

### Prompt-only ν̄ and energy-dependent delayed fractions (2026-12-27)

U235 (ENDF/B-VIII.0, 293.6 K, NJOY2016 table) edited with
`edit_ace_laws.py ... prompt` (only the prompt ν̄; delayed blocks kept) and
`... edep` (each delayed group's last probability scaled by 0.9). Synthetic
tables, a test of the conversion only.

| table | writer | items in OpenMC's file | differing |
|---|---|---|---|
| energy-dependent fractions | `write_nuclide` | 15602 | 0 |
| prompt-only ν̄ | `write_nuclide_as_openmc` | 15593 | 0 |

The `edep` file differs from the unedited table's in 6 delayed-yield
datasets, so the edit reached the conversion. The prompt-only table has no
`total_nu` group in OpenMC's file; `write_nuclide` still refuses it, and
`write_nuclide_as_openmc` now writes it
(`a_prompt_only_nubar_is_written_only_as_openmc`). Whether OpenMC transports
that file correctly was not tested.

### Mixed thermal elastic (2026-12-27)

The Al27 thermal table (coherent elastic) with a made-up incoherent elastic
block appended and NXS(5) set to 5 (`edit_ace_laws.py ... mixed`). OpenMC
reads it as `MixedElasticAE`. `write_thermal` against OpenMC's export: **52
items, 0 differing** (compare.py). A synthetic table, a test of the
conversion only; no Rust test repeats it, and it was not transported.

## The whole ENDF/B-VIII.0 library (2026-12-30, gh:#2248)

`library_sweep.py` takes every tape of the NNDC neutron (557) and thermal
(34) sublibraries, makes an ACE table with NJOY2016 (`ac5adf5`) through
OpenMC's own drivers (`make_ace` at 293.6 K; `make_ace_thermal` at the
tape's first tabulated temperature), converts it with OpenMC `617d35a` and
with `ace_to_hdf5` (`write_nuclide_as_openmc`, `write_thermal`), and runs
`compare.py`. `tests/hdf5_library_sweep.rs` (ignored) repeats it.

Inputs: `ENDF-B-VIII.0_neutrons.zip`, sha256
`a1cced11710eb36690c5ad7b64d414465c5849f5428904049c864e9beca28894`;
`ENDF-B-VIII.0_thermal_scatt.zip`, sha256
`042552d380e7fc3a1e7db948523b317ebaff260a08f5c8a786e94918e6e838f8`.

**Result: 590 of 591 tables identical**, 555 + 34 by the sweep (3 147 088
items, 0 differing) and B-10 as below (2 315 items, 0 differing).

| tape | why the sweep cannot compare it |
|---|---|
| `n-000_n_001` | OpenMC's reader stops on NJOY's table (`could not convert string to float: 'ENDF/B-8.0:'`). Not compared. |
| `n-005_B_010` | NJOY2016 stops writing Type 1 (`error in change: Undefined law for dlwh block: 0`). |

B-10: the committed NJOY2016 Type-2 table
(`reference-data/acer/five_route/B10_293.6K_njoy2016.ace.gz`: RECONR, BROADR,
PURR, ACER, no HEATR) rewritten as text by `examples/ace_to_type1.rs`
(sha256 `6021c4af...0e5957`), then both converters and `compare.py`. Both
start from this crate's reading of NJOY's table, and it is not the HEATR +
GASPR table of the other rows.

Found by the sweep: C-12, Ne-20 and Al-26m1 were refused, because
`ace_to_hdf5` called `write_nuclide`, which refuses a `level`-law threshold
OpenMC writes. It now calls `write_nuclide_as_openmc`. Whether OpenMC
transports those three files safely was not tested.

## Not covered

- ~~**A table with only a total or only a prompt ν̄**, a polynomial ν̄, and
  delayed-group probabilities that vary with energy: ported, **not known to be
  exercised**.~~ **CORRECTED 2026-12-26:** total-only and polynomial ν̄ are
  exercised above; ~~prompt-only and energy-dependent probabilities are
  not~~ (both exercised 2026-12-27).
- **Thermal** ~~incoherent and mixed elastic: ported, not exercised~~
  elastic: incoherent exercised 2026-12-26, mixed 2026-12-27 (edited table). A table name upstream would
  guess by fuzzy match is refused (pass the name).
- Laws exercised by Li6, Li7, Be9 and F19: `level`, `continuous`, `discrete_photon`
  and `correlated` (Be9, F19). ~~Maxwell, evaporation, Watt, `kalbach-mann` and
  `nbody` are ported but **not exercised**, so not verified.~~ **CORRECTED
  2026-12-26:** `kalbach-mann`, `nbody` and evaporation are exercised above.
  Maxwell and Watt are exercised on edited tables only (above).
- HDF5's own storage layout (chunking, object order, string padding) is not
  compared.
