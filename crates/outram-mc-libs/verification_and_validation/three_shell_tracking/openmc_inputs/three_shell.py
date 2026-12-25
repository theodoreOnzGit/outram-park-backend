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
