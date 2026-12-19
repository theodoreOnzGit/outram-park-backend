# OpenMC `v0.16.0` Track-Parity Python Scripts (Linux only)

These scripts construct the four Outram Park arXiv Part II v3 (`arXiv:2609.15258v3`)
benchmark cases for OpenMC `v0.16.0` on Linux (OpenMC does not run on native Windows
PowerShell) and compare their exported track JSONs:

- `run_godiva.py` — Godiva (`HEU-MET-FAST-001`)
- `run_jemima.py` — Jemima (`IEU-MET-FAST-002`)
- `run_hst009.py` — HST-009 case 1 (`HEU-SOL-THERM-009`)
- `run_lct008.py` — LCT-008 case 1 (`LEU-COMP-THERM-008`, 35-nuclide model)
- `diff_tracks.py` — component-wise relative track comparator (`1e-30` floor)

The committed reference and OutramMC track JSONs live under
`../../verification_and_validation/openmc_tracks_parity/` (along with verbatim
snapshots of the original scripts under each `<case>/openmc_inputs/`).

## Usage (Linux)

```bash
export OPENMC_CROSS_SECTIONS=/path/to/endfb-viii.0-hdf5/cross_sections.xml
export OPENMC_EXEC=openmc                # optional; defaults to `openmc` on PATH
export OPENMC_PARITY_OUT=/tmp/godiva     # optional; defaults to ./<case>
python3 run_godiva.py
```

`run_lct008.py` resolves its input XMLs relative to this directory
(`../../verification_and_validation/icsbep/leu-comp-therm-008`).

## Packaging

`crates/outram-mc-libs/Cargo.toml` uses an explicit `include = [...]` allow-list
that excludes `tests/`, so none of these files are packaged by `cargo package` /
`cargo publish`.
