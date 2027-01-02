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

Research, education and V&V only. This compares against the official library
on the files that had differed, not on all 556 neutron files.

**Gate:** the four tests in `tests/hdf5_from_njoy.rs` pass (U-234: 2170 items
identical to OpenMC's own `from_njoy` file).

**Neutron, 26 files** (H1, B11, U234, U235 and the metastables): 257,054
items identical, 6 differ.

- 24 files identical.
- B11: 5 MT=901 values differ by 1 in the seventh figure. NJOY2016.80 itself
  gives that difference between a one-temperature deck and OpenMC's
  all-temperatures deck.
- U235: 1 MT=810 value, relative 2.0e-7. **Not a deck difference:** a defect
  in the port's BROADR, fixed in this change (below). The HDF5 file was not
  rebuilt after the fix; the ACE tables it is made from are now identical.

**Thermal, 10 files** (`divide_incoherent_elastic = True`): 7 identical; 3
(c_H_in_CH4_solid, c_H_in_H2O_solid, c_O_in_H2O_solid) differ only as
upstream_drift (28 items: the port equals NJOY2016.80 run today, the official
file does not). 2227 items identical.

**The U235 BROADR defect.** `bsigma` accumulated each panel as
`sbt += s*s1 + slope*s2`, which adds the two terms to each other first;
NJOY2016 evaluates `(sbt + s*s1) + slope*s2`. On U235 MT=810 at 2500 K,
788.3762 eV, the unrounded sums were 5.10779149990001026e-9 (port) and
5.10779149989999868e-9 (NJOY2016.80), either side of `sigfig`'s rounding
edge, so the printed values were 5.107792e-9 and 5.107791e-9. After the fix
all six ACE tables of OpenMC's U235 deck are identical to NJOY2016.80's
(date line excepted). **2027-01-02:** the whole-library sweep was re-run with
the fix and U235's HDF5 file is identical to the official one
([`../hdf5_official/README.md`](../hdf5_official/README.md)).

**Full `njoy` test suite** (with the fix): 1,741 passed, 0 failed, 21 ignored.
Two of the 1,741 first failed with "No space left on device" in this
container and pass with their temporary files elsewhere.
