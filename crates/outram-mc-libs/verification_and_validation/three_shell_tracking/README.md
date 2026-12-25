# Three-shell sphere: surface, hybrid and OpenMC (gh:#722)

**Status (2026-12-25): k agrees with surface tracking and OpenMC; no speed-up
resolved; two bit-identity pins of the old hybrid walk fail and are not yet
re-pinned.**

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

## After the fix (stop at the delta region's boundary)

Old and new binaries run back to back, one thread, nothing else running:

| pair | before: surface / hybrid (s) | after: surface / hybrid (s) |
|---|---|---|
| 1 | 50.80 / 157.40 | 59.65 / 156.25 |
| 2 | 58.29 / 155.37 | 56.64 / 142.22 |

- Hybrid mean 156.4 s before, 149.2 s after. The surface-tracking path did not
  change and still varied from 51 to 60 s, so a 5 % difference is **not
  resolved**. The prediction made before the run (100 to 130 s) was wrong.
- Virtual collisions 581,374,765 -> 441,097,178 (-24 %).
- Hybrid k 1.14570 +/- 0.00212; surface 1.14689 +/- 0.00258.
- Hybrid is still about 2.5 times slower than surface tracking here. The
  dilute shell is 78 % of the volume and almost every site in it is virtual.
  Why 24 % fewer virtual collisions bought so little time is **not yet
  profiled**.

## Tests (release, 2026-12-25)

`delta_collision_estimator`, `hybrid_tracking_equivalence`,
`mesh_surface_delta_and_filters_1713`, `model_pebble`,
`stats_move_fingerprints`, `tally_derivatives_wired`,
`tracking_method_regions`, `urr_tally_end_to_end_953`: pass.

Two fail, both on the hybrid random walk this change moves:

| test | recorded before | now |
|---|---|---|
| `delta_tracking_bit_identity::hybrid_csg_paths_are_bit_identical` (500-ish history WMP model) | k 1.29792 +/- 0.01736, virtual 1,422,770 | k 1.24198 +/- 0.00942, virtual 1,290,959 (2.8 combined sigma) |
| `delta_tracking_audit::unbound_cells_leave_the_delta_driver_bit_identical` | k 1.093996, virtual 2,549,356 | k 1.084540, virtual 1,675,996 |

No test yet exercises the fallback for a surface-tracked island inside a delta
region.

## Handover: left for testing on develop (maintainer, 2026-12-25)

- The two pins above are **not** re-pinned and fail. New hybrid values, printed
  before the merge with develop: `hybrid_seq_no_tally` `0x69751c3c47b3520e`,
  `hybrid_seq_tentative` `0x637a12f4bb1ebd50`, `hybrid_seq_real`
  `0xf2329ed7bd573ae1`, `hybrid_seq_progress` `0xf32372816f18232d`,
  `hybrid_par2_tentative` `0x70cb3bf143f6c652`; audit k
  `0x3ff15a46841956c6`, virtual 1 675 996.
- The 2.8 sigma hybrid shift has not been checked at larger statistics.
- The surface-island fallback has no test.
- Seen while writing the benchmark: `Nuclide::from_hdf5` panics at
  `material/nuclide.rs` (`copy_from_slice: source slice length (0)`) on an
  official ENDF/B-VIII.0 HDF5 file (U235, U238, C12 set). This blocks a
  same-data surface comparison with OpenMC.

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
