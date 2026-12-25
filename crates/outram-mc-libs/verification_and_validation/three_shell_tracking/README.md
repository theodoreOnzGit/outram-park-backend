# Three-shell sphere: surface, hybrid and OpenMC (gh:#722)

**Status: work in progress (2026-12-25). The fix's tests have not been run and
its timing is not yet measured. Do not quote it as a result.**

## Methodology

A reflective sphere of radius 5 cm: fuel for r < 2 cm (U-235 4.0e-4, U-238
4.0e-3, C 5.0e-2 atoms/b-cm), graphite for 2 < r < 3 cm (C 8.0e-2), dilute
graphite for 3 < r < 5 cm (C 1.0e-5), all at 293.6 K. 5000 particles,
10 inactive + 50 active batches, one thread.

- Outram Park: `examples/three_shell_tracking_bench.rs`, ENDF/B-VIII.0 U-235
  and C-12 tapes and `n-092_U_238.endf` from `reference-data/endf/`, RECONR
  tolerance 0.001; majorant `Majorant::bounding` (1e-5 eV to 20 MeV, 1024 x 8,
  margin 0.01).
- OpenMC 687f630f8 (surface tracking), ENDF/B-VIII.0 HDF5 library, with the
  script below (`openmc_inputs/three_shell.py`).
- The two codes do not read the same processed data files.

Hardware: Intel Xeon @ 2.30 GHz, 4 logical cores (1 thread used), 15.7 GiB
RAM, Linux, CPU only.

## Results before the fix (stop at every surface)

| run | time (s) | k | collisions | virtual |
|---|---|---|---|---|
| Outram Park surface | 68.64 | 1.14689 +/- 0.00258 | 22,348,334 | 0 |
| Outram Park hybrid | 148.67 | 1.14614 +/- 0.00200 | 22,319,357 | 581,374,765 |
| OpenMC surface (transport) | 39.05 | 1.14590 +/- 0.00156 | | |

The three k agree within one combined standard deviation.

## After the fix

One run: hybrid 171.75 s, k 1.14570 +/- 0.00212, 441,097,178 virtual
collisions; surface in the same run 53.26 s. Surface varied from 53 to 69 s
between runs, so before and after are being re-run back to back.

## OpenMC driver

```python
"""The reflective three-shell sphere in OpenMC (surface tracking), one thread.

    OMP_NUM_THREADS=1 python three_shell.py H5_DIR [particles inactive active]

Same materials, data and temperature as
examples/three_shell_tracking_bench.rs.
"""
import sys
import time

import openmc

h5 = sys.argv[1]
n, inactive, active = (int(x) for x in (sys.argv[2:5] or (5000, 10, 50)))

lib = openmc.data.DataLibrary()
for name in ("U235", "U238", "C12"):
    lib.register_file(f"{h5}/{name}.h5")
lib.export_to_xml("cross_sections.xml")


def material(name, densities):
    m = openmc.Material(name=name)
    for nuclide, atoms in densities:
        m.add_nuclide(nuclide, atoms)
    m.set_density("atom/b-cm", sum(a for _, a in densities))
    m.temperature = 293.6
    return m


fuel = material("fuel", [("U235", 4.0e-4), ("U238", 4.0e-3), ("C12", 5.0e-2)])
graphite = material("graphite", [("C12", 8.0e-2)])
gas = material("dilute gas", [("C12", 1.0e-5)])
materials = openmc.Materials([fuel, graphite, gas])
materials.cross_sections = "cross_sections.xml"

r2, r3 = openmc.Sphere(r=2.0), openmc.Sphere(r=3.0)
r5 = openmc.Sphere(r=5.0, boundary_type="reflective")
geometry = openmc.Geometry([
    openmc.Cell(fill=fuel, region=-r2),
    openmc.Cell(fill=graphite, region=+r2 & -r3),
    openmc.Cell(fill=gas, region=+r3 & -r5),
])

settings = openmc.Settings()
settings.particles, settings.inactive, settings.batches = n, inactive, inactive + active
settings.seed = 5
settings.source = openmc.IndependentSource(space=openmc.stats.Box((-5, -5, -5), (5, 5, 5)))
settings.source_rejection_fraction = 0.05
settings.output = {"tallies": False, "summary": False}

openmc.Model(geometry, materials, settings).export_to_model_xml("model.xml")
start = time.time()
openmc.run(threads=1, output=False)
statepoint = f"statepoint.{inactive + active}.h5"
wall = time.time() - start
with openmc.StatePoint(statepoint) as sp:
    print(f"openmc   {sp.runtime['transport']:8.2f} s  k {sp.keff.n:.5f} +/- {sp.keff.s:.5f}"
          f"  (wall with data load {wall:.2f} s)")
```
