# Particle restart re-run against `openmc -r` (gh:#2234, phase 5)

Research, education and V&V only.

## Methodology

`openmc_inputs/make_reference.py` writes `model.xml` (an HEU ball of 6 cm in
water with bound hydrogen, vacuum at 11 cm) and, for each of five source
sites, a particle restart file holding the datasets `read_particle_restart`
reads. It runs `openmc -r restart.h5 -t -s 1` (v0.16.0, `617d35a`, PETIR's
maths shim, one thread, ENDF/B-VIII.0) and records the number of track states
and the FNV-1a digest of (r, u, E, time) over them.

`tests/particle_restart_rerun_openmc.rs` runs the same sites with
`Model::run_particle_restart` and requires the same count and digest.

| run mode | batch | id | energy [eV] | states |
|---|---|---|---|---|
| eigenvalue | 3 | 7 | 2.0e6 | 4 |
| eigenvalue | 5 | 41 | 2.0e3 | 11 |
| eigenvalue | 2 | 300 | 0.0253 | 11 |
| fixed source | 3 | 7 | 2.0e6 | 4 |
| fixed source | 1 | 12 | 0.0253 | 82 |

## Results, 2026-12-26

All five identical, bit for bit.

One behaviour of upstream to know: a restart run makes **no fission site**,
in either run mode (its run mode is "particle", which
`sample_neutron_reaction` creates fission neutrons for in neither branch), so
a restarted history can differ from the history it was taken from after its
first collision with a fissionable nuclide. The first version of this port
drew the fission neutron as a full-bank eigenvalue run does and was one
collision off.

Not covered: a shared secondary bank, survival biasing, weight windows, and
reading OpenMC's restart file (the record here is `LostParticle`).
