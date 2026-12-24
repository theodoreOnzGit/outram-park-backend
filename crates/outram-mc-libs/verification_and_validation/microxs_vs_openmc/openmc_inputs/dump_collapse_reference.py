"""Reference for the "flux" and "hybrid" modes of OpenMC's `microxs`
regression test (gh:#2201), v0.16.0 `617d35a`, ENDF/B-VIII.0 HDF5.

usage: LD_PRELOAD=<petir shim> OMP_NUM_THREADS=1 OPENMC_CROSS_SECTIONS=...
  python dump_collapse_reference.py <openmc executable> <chain_simple.xml>
"""
import sys

import openmc
from openmc.deplete import get_microxs_and_flux
from openmc.mgxs import GROUP_STRUCTURES

exe, chain = sys.argv[1], sys.argv[2]
fuel = openmc.Material(name="uo2")
fuel.add_nuclide("U235", 1.0)
fuel.add_nuclide("O16", 2.0)
fuel.set_density("g/cc", 10.4)
sphere = openmc.Sphere(r=10.0, boundary_type="vacuum")
model = openmc.Model(openmc.Geometry([openmc.Cell(region=-sphere, fill=fuel)]))
model.settings.particles = 1000
model.settings.inactive = 5
model.settings.batches = 10
mesh = openmc.RegularMesh()
mesh.lower_left = (-10.0, -10.0)
mesh.upper_right = (10.0, 10.0)
mesh.dimension = (1, 1)

print("ENERGIES", " ".join(float(e).hex() for e in GROUP_STRUCTURES["CASMO-40"]))
hybrid = {"nuclides": ["U235"], "reactions": ["fission"]}
for domain, mode, opts in (("materials", "flux", None), ("materials", "hybrid", hybrid), ("mesh", "flux", None)):
    domains = mesh if domain == "mesh" else list(model.geometry.get_all_materials().values())
    fluxes, micros = get_microxs_and_flux(
        model, domains, ["U235", "O16", "Xe135"], chain_file=chain,
        reaction_rate_mode="flux", energies="CASMO-40", reaction_rate_opts=opts,
        run_kwargs={"openmc_exec": exe, "output": False})
    xs = micros[0]
    print("FLUX", domain, mode, float(fluxes[0].sum()).hex())
    for i, nuclide in enumerate(xs.nuclides):
        for j, reaction in enumerate(xs.reactions):
            print("XS", domain, mode, nuclide, reaction.replace(",", ";"), float(xs.data[i, j, 0]).hex())
