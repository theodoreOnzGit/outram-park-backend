# This port against OpenMC's official ENDF/B-VIII.0 HDF5 library (gh:#2251)

Research, education and V&V only.

**Status 2027-01-02:** re-run on the current code (see "Results (2027-01-02)").
A report, not a gate: no library or port code was changed to make files agree.
Defects the first run found were fixed in separate issues (see "After the
sweep").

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

## Results (2027-01-02)

Research, education and V&V only. Actions run `53224873183`, commit
`fc957ebed`: the port takes `from_njoy`'s route (gh:#2253, gh:#2254) and has
the BROADR fix (gh:#2255). Same method as above; the workflow does **not** set
`OUTRAM_SWEEP_DIVIDE`, so both B and C use `divide_incoherent_elastic = False`.
Per-nuclide counts: [`results_2027_01_02.tsv`](results_2027_01_02.tsv).

| files | count | identical | differ | not compared |
|---|---|---|---|---|
| neutron | 556 | 539 | 16 | 1 (B10) |
| thermal | 34 | 30 | 4 | 0 |

Items of the official files, over the 589 files compared (3 776 457):

| class | 2027-01-01 | 2027-01-02 |
|---|---|---|
| identical | 3 752 510 | 3 775 735 |
| port_missing | 22 520 | 0 |
| port | 710 | 5 |
| upstream_drift | 697 | 717 |
| mixed | 12 | 0 |
| drift_missing | 8 | 0 |

No item is in the port's file only (300 before).

- **`port`, 5 items:** B11 MT=901, relative 2.4e-7. NJOY2016.80 itself gives
  this difference between a one-temperature deck and OpenMC's all-temperatures
  deck, and the sweep runs the port one temperature per deck.
- **`upstream_drift`, 717 items in 19 files:** the port equals NJOY2016.80 run
  today and the official file does not. Neutron: Ca40 (608), Xe123, Re185,
  Re187, Ta180, Ta181, Hf181, Hf182, Ne20, Yb170-174, Yb176. Thermal:
  c_O_in_H2O_solid (19), c_H_in_CH2 (11), c_H_in_H2O_solid (8),
  c_H_in_C5O2H8 (1). The count is the 705 drift items of the first run plus
  the 12 that were `mixed`.
- **The two CH2 / C5O2H8 entries are this run's setting**, not NJOY's drift:
  both were identical in the targeted comparison run with
  `divide_incoherent_elastic = True`
  ([`../hdf5_from_njoy/README.md`](../hdf5_from_njoy/README.md)), where
  c_H_in_CH4_solid (identical here) differed instead. So the official thermal
  files do not all match one value of that setting.
- **U235** is identical, including the MT=810 value the BROADR fix concerns.

## Results (2027-01-01), the first run

Actions run `53084380520`, the port as it was before gh:#2253 and gh:#2254.
Official files: HDF5 layout `version = [3, 0]`. Per-nuclide counts:
[`results_2027_01_01.tsv`](results_2027_01_01.tsv).

| files | count | result |
|---|---|---|
| neutron | 556 | 555 differ, 1 not compared (B10) |
| thermal | 34 | 24 identical, 10 differ |

Items of the official files, over the 589 files compared (3 776 457):

| class | items |
|---|---|
| identical | 3 752 510 |
| port_missing | 22 520 |
| port | 710 |
| upstream_drift | 697 |
| mixed | 12 |
| drift_missing | 8 |

Another 300 items are in the port's file only (thermal `elastic`, below).

### Every differing item

| class | where | files | items | cause | follow-up |
|---|---|---|---|---|---|
| port_missing | `reaction_901`, `reaction_002/0K`, `energy/0K` | 555 neutron | 19 972 | added by `from_njoy`, not by `from_ace` | gh:#2253 |
| port_missing | `fission_energy_release` | 79 fissile | 2 398 | as above | gh:#2253 |
| port | `reaction_301` (up to 8.5e-2) | 79 fissile | 474 | `from_njoy` replaces MT=301 | gh:#2253 |
| port, port_missing, mixed | thermal `elastic` (and the 300 port-only items) | 10 thermal | 375 | `from_njoy` takes incoherent elastic from the ENDF file; the official library also used `divide_incoherent_elastic` | gh:#2254 |
| port | root `@metastable` | 22 | 22 | defect of `sweep.py` (it did not add 400 to a metastable ZAID as `make_ace` does); fixed, not a port defect | none |
| port | U235 `reaction_810` (2.0e-7) | 1 | 1 | BROADR summed each panel in a different order from NJOY2016 (see "After the sweep") | fixed, gh:#2255 |
| upstream_drift, drift_missing | Ca40, Re185, Re187, Ta180, Ta181, Hf181, Hf182, Xe123, Ne20, Yb and ice (`kTs`, `inelastic`) | see tsv | 705 | the port equals NJOY2016.80 run today; the official file does not | none: not the port |

**B10** is not compared: NJOY2016.80 itself stops on its deck (`STOP 77`,
"Undefined law for dlwh block: 0"), and the port stops the same way.

## After the first sweep

The 2027-01-01 table is the sweep as run, before any fix. gh:#2253 and gh:#2254
are implemented, and the comparison of the affected files on the new route is
in [`../hdf5_from_njoy/README.md`](../hdf5_from_njoy/README.md). The U235
MT=810 item was a defect in the port's BROADR kernel (operation order), fixed
under gh:#2255; the six ACE tables of OpenMC's U235 deck are now identical to
NJOY2016.80's.

## Not covered

- Only ENDF/B-VIII.0; no photon or WMP libraries.
- The port was run one temperature per deck; OpenMC runs one deck for all
  temperatures. ~~The port's deck driver cannot yet do that~~ **CHANGED
  2027-01-01** (gh:#2255): it can now, and on a two-temperature Zn-70 deck
  both ACE tables are byte-identical to NJOY2016.80's
  (`tests/ace_deck_parity_vs_njoy2016.rs`, `zn70_two_temperatures`). The
  sweep has not been re-run that way (the 2027-01-02 run included).
