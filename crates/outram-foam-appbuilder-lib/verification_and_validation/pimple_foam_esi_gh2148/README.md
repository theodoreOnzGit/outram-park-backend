# `PimpleFoam::step_esi` against ESI v2506 `pimpleFoam` (gh:#2148)

Research, education and V&V only.

The cases, references and scripts that hold `PimpleFoam::step_esi`
bit-identical to the real OpenFOAM.com (ESI) v2506 `pimpleFoam`. The
lid-driven cavity it started from lives in
`../upstream_openfoam_gh1363/cavity_esi/`. Results and methodology:
`../pimple_foam_vs_openfoam.md`, the three "ESI v2506 `pimpleFoam`" sections.

| folder | what |
|---|---|
| `channel/` | Open channel, upwind; gh:#1162 (step A). Predictions and outcomes in `channel/PREDICTIONS.md` |
| `pipe/` | The gh:#1161 pipe O-grid with the corrected Laplacian, upwind and linearUpwind; gh:#1167 (step B). Predictions and outcomes in `pipe/PREDICTIONS.md` |
| `scripts/` | `run_channel.sh` and `run_pipe.sh` regenerate each `reference/`. `extract_fields.py` writes the reference text, `steady_steps.py` the stage 0 steady metric |
| `upstream_build/` | How the upstream binaries were built (below) |
| `pimple_dump_probe/` | A copy of upstream `pimpleFoam` that dumps every intermediate term (below) |

Tests: `tests/upstream_channel_esi_pimple.rs` and
`tests/upstream_pipe_esi_pimple.rs`. Nothing here needs OpenFOAM to run the
tests: the references are committed.

## Building upstream (only to regenerate references or add a case)

1. Clone ESI v2506 from the GitHub mirror used across this workspace:
   `git clone --depth 1 --branch OpenFOAM-v2506 https://github.com/ZhangYanTJU/OpenFOAM-ESI.git $UPSTREAM_BUILD/OpenFOAM-v2506`.
   `UPSTREAM_BUILD` defaults to `/home/user/upstream-build`.
2. Run `upstream_build/build-of-src.sh`. It runs upstream's own
   `src/Allwmake -k`, then builds `blockMesh`, `checkMesh` and `pimpleFoam`.
   - MPI is replaced by a dummy (`WM_MPLIB=dummy`), and the build is double
     precision with 32-bit labels.
   - On 4 cores (2026-12-18) this script took 1 h 40 min, on top of an
     earlier partial build of about 50 min. Budget about 2.5 h from scratch.
   - The script as committed (with the `wmake` step and the
     `UPSTREAM_BUILD` paths) has **not** been run end to end from an empty
     folder; the build here was made in two stages before those edits.
3. `upstream_build/with-of.sh <command>` runs a command in that environment.
   The `scripts/run_*.sh` scripts use it.

Nothing of OpenFOAM is committed except the probe below.

## The dump probe

`pimple_dump_probe/` is upstream `pimpleFoam.C`, `UEqn.H` and `pEqn.H`,
unchanged except for `dump(...)` calls (`dump.H`). Each call writes one term
to `dump/<step>_<corrector>_<name>`, one `%.17g` value per line, for the
first `DUMP_STEPS` steps (default 1).

The dumped terms include:
- the `UEqn` diagonal, upper, lower, source and per-patch coefficients;
- `rAU`, `H`, `HbyA`, `phiHbyA` and `ddtCorr`;
- p, phi and U after each corrector;
- the mesh geometry.

Build it with `with-of.sh wmake` inside `pimple_dump_probe/`; the binary goes
to `$FOAM_USER_APPBIN/pimpleDump`. When the port and upstream differ, run the
probe on the case and compare term by term from the top of `UEqn.H` down: the
first term that differs is where to look. That is how the cavity reached bit
identity (gh:#1363).

The probe files keep upstream's licence header (GPL-3.0-or-later, OpenFOAM
Foundation and OpenCFD); the dump calls are ours.
