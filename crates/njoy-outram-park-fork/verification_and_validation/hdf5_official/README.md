# This port against OpenMC's official ENDF/B-VIII.0 HDF5 library (gh:#2251)

Research, education and V&V only.

**Status 2027-01-01:** method fixed; full run in progress. A report, not a
gate: no library or port code is changed to make files agree.

## Method

- **Official library:** `endfb-viii.0-hdf5.tar.xz` from openmc.org "Official
  Data Libraries", `https://anl.box.com/shared/static/uhbxlrx7hvxqw27psymfbhi7bx7s6u6a.xz`,
  3 383 607 420 bytes, SHA-256
  `200cc6b97aa8cacc3f70ebc169bb91cf39381875fc80fb91ec5d84292da9b970`.
- **Tapes:** NNDC ENDF/B-VIII.0 neutron and thermal sublibraries (SHA-256 in
  `.github/workflows/njoy-hdf5-official.yml`).
- **Three files per nuclide** ([`sweep.py`](sweep.py)): A, the official file;
  B, OpenMC 0.16.0's `from_njoy` with NJOY2016.80 at the official file's own
  temperatures; C, the port, one run per temperature of `njoy-deck` on the
  deck OpenMC writes, then the `ace_to_hdf5` example.
- **Compared:** every group, dataset and attribute of A: dtype, shape and
  bytes. No tolerance.
- **NJOY2016.80 izap carry-over:** the port runs with `--njoy2016.80-izap`,
  as B does by construction.
- Run: `git push -f origin develop:ci-run/njoy-hdf5-official/develop`.

## Results

Pending.
