# What `from_njoy` adds, against OpenMC (gh:#2253, gh:#2254)

Code-to-code verification of `hdf5::from_njoy` (`IncidentNeutron::from_njoy`,
`ThermalData::use_endf_data`) against OpenMC 617d35a's
`IncidentNeutron.from_njoy` / `ThermalScattering.from_njoy` with NJOY2016.80,
and against OpenMC's official ENDF/B-VIII.0 HDF5 library.

## Methodology

- The three-way comparison of `../hdf5_official/sweep.py`: A the official file,
  B OpenMC's `from_njoy`, C this crate (one deck per temperature run by
  `njoy-deck --njoy2016.80-izap`, then `examples/ace_to_hdf5.rs` with `--njoy`
  or `--endf`). Every group, dataset, attribute, dtype, shape and byte is
  compared.
- Gate: `tests/hdf5_from_njoy.rs`. U-234 at 293.6 K, from the committed deck
  `u234_293p6K.deck`, must digest as the file OpenMC writes (FNV-1a over every
  item). The Sher-Beck branch of MF=1/MT=458, which no held evaluation takes,
  is checked on a synthetic section against upstream's formulae.
- Pass criterion: bit identity. No tolerance.

## Results (2027-01-01)

**Interim: the comparison is still running.** Identical to the official file:
H1, Al26m, Ag118m, Am244m (2048 items, a fissile nuclide) and c_H_in_C5O2H8
(37 items, with `divide_incoherent_elastic`). The gate's four tests pass
(U-234: 2170 items identical to OpenMC's file). B11's MT=901 differs from the
official file by 1 in the seventh figure at some points: NJOY2016.80 itself
gives that difference between a one-temperature deck and OpenMC's
all-temperatures deck. Not yet run: the full `njoy` test suite.
