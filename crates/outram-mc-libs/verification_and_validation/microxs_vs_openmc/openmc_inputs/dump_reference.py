"""Reference for OpenMC's `microxs` regression test (gh:#2201).

The test's model (`tests/regression_tests/microxs/test.py`, OpenMC v0.16.0
`617d35a`) run with the ENDF/B-VIII.0 HDF5 library in "direct" mode, by
material and by mesh, printing each one-group cross section and the group flux
with `repr`.

usage: LD_PRELOAD=<petir shim> OMP_NUM_THREADS=1 OPENMC_CROSS_SECTIONS=...
  python dump_reference.py <openmc executable> <chain_simple.xml>
"""
import sys

import openmc
from openmc.deplete import get_microxs_and_flux

fuel = openmc.Material(name="uo2")
fuel.add_nuclide("U235", 1.0)
fuel.add_nuclide("O16", 2.0)
fuel.set_density("g/cc", 10.4)
sphere = openmc.Sphere(r=10.0, boundary_type="vacuum")
model = openmc.Model(openmc.Geometry([openmc.Cell(region=-sphere, fill=fuel)]))
model.settings.particles = 1000
model.settings.inactive = 5
model.settings.batches = 10

exe, chain = sys.argv[1], sys.argv[2]
mesh = openmc.RegularMesh()
mesh.lower_left = (-10.0, -10.0)
mesh.upper_right = (10.0, 10.0)
mesh.dimension = (1, 1)
for domain, domains in (("materials", list(model.geometry.get_all_materials().values())), ("mesh", mesh)):
    fluxes, micros = get_microxs_and_flux(
        model, domains, ["U235", "O16", "Xe135"], chain_file=chain,
        reaction_rate_mode="direct", run_kwargs={"openmc_exec": exe, "output": False})
    xs = micros[0]
    print("FLUX", domain, repr(float(fluxes[0].sum())))
    for i, nuclide in enumerate(xs.nuclides):
        for j, reaction in enumerate(xs.reactions):
            print("XS", domain, nuclide, reaction.replace(" ", ""), repr(float(xs.data[i, j, 0])))
print("DENSITY", " ".join(f"{n}={d!r}" for n, d in fuel.get_nuclide_atom_densities().items()))
# The atom densities the C++ solver computed from g/cm3, which use the
# library's atomic weight ratios, not Python's mass table.
import h5py

model.run(openmc_exec=exe, output=False)
with h5py.File("summary.h5") as summary:
    group = summary["materials/material %d" % fuel.id]
    names = [n.decode() for n in group["nuclides"][()]]
    for name, density in zip(names, group["nuclide_densities"][()]):
        print("CDENSITY", name, repr(float(density)))
