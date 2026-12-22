"""Dump OpenMC v0.16.0's banks after every batch of the explicit FHR TRISO
pebble (gh:#2150): the deck of `ring_rpt/openmc_inputs` (`triso_pebble.py`,
`triso.py`), with this port's particle centres, atom densities and ACE files.

Usage, in an empty directory:
    python3 dump_banks_fhr_triso.py <dir written by OUTRAM_KEEP_ACE_DIR>
of the test `fhr_triso_banks_match_openmc_batch_by_batch`. Writes
`openmc_banks_fhr_triso.txt`, in the record format of `dump_banks.py`.
"""
import ctypes
import os
import struct
import sys

import numpy as np
import openmc
import openmc.data
import openmc.lib
import openmc.model
from openmc.lib.core import _SourceSite, _dll

N_PARTICLES, BATCHES, INACTIVE = 200, 3, 1
inputs = sys.argv[1]


def real(h):
    return struct.unpack(">d", bytes.fromhex(h))[0]


NUCLIDES = ["U235", "U238", "O16", "C12", "C13", "Si28", "Si29", "Si30", "F19", "Li7", "Li6", "Be9"]
os.makedirs("lib", exist_ok=True)
library = openmc.data.DataLibrary()
for n in NUCLIDES:
    openmc.data.IncidentNeutron.from_ace(f"{inputs}/{n}.ace").export_to_hdf5(f"lib/{n}.h5", "w")
    library.register_file(f"lib/{n}.h5")
sab = openmc.data.ThermalScattering.from_ace(f"{inputs}/graphite.ace", name="c_Graphite")
sab.nuclides = ["C12", "C13"]
sab.export_to_hdf5("lib/c_Graphite.h5", "w")
library.register_file("lib/c_Graphite.h5")
library.export_to_xml("lib/cross_sections.xml")

mats = []
for k, line in enumerate(open(f"{inputs}/materials.txt")):
    name, *parts = line.split()
    m = openmc.Material(material_id=k + 1, name=name)
    total = 0.0
    for p in parts:
        nuclide, h = p.split(":")
        m.add_nuclide(nuclide, real(h))
        total += real(h)
    m.set_density("sum")
    if name in ("buffer", "IPyC", "OPyC", "graphite"):
        m.add_s_alpha_beta("c_Graphite")
    mats.append(m)
kernel, buffer, ipyc, sic, opyc, graphite, flibe = mats
materials = openmc.Materials(mats)
materials.cross_sections = os.path.abspath("lib/cross_sections.xml")
materials.export_to_xml()

T = 600.0
fuel_sph = openmc.Sphere(r=1.9)
pebble_sph = openmc.Sphere(r=2.0)
outermost = openmc.Sphere(r=4.0, boundary_type="vacuum")
root_sph = openmc.Sphere(r=3.0, boundary_type="reflective")
layers = [openmc.Sphere(r=1e-4 * r) for r in [215.0, 315.0, 350.0, 385.0, 700.0]]
particle = openmc.Universe(cells=[openmc.Cell(fill=kernel, region=-layers[0])] + [
    openmc.Cell(fill=m, region=+layers[i] & -layers[i + 1])
    for i, m in enumerate([buffer, ipyc, sic, opyc])])
centres = [[real(h) for h in line.split()] for line in open(f"{inputs}/centres.txt")]
trisos = [openmc.model.TRISO(425e-4, particle, c) for c in centres]
lower = np.array([-1.9] * 3)
pitch = np.array([(1.9 - -1.9) / 4] * 3)
lattice = openmc.model.create_triso_lattice(trisos, lower, pitch, (4, 4, 4), graphite)
lattice_univ = openmc.Universe(cells=[openmc.Cell(region=-fuel_sph, fill=lattice)])
pebble = openmc.Universe(cells=[
    openmc.Cell(fill=lattice_univ, region=-fuel_sph),
    openmc.Cell(fill=graphite, region=-pebble_sph & +fuel_sph),
    openmc.Cell(fill=flibe, region=+pebble_sph & -outermost)])
root = openmc.Universe(cells=[openmc.Cell(fill=pebble, region=-root_sph)])
geometry = openmc.Geometry(root)
for c in geometry.get_all_material_cells().values():
    c.temperature = T
geometry.export_to_xml()

settings = openmc.Settings()
settings.run_mode = "eigenvalue"
settings.seed = 1
settings.particles = N_PARTICLES
settings.batches = BATCHES
settings.inactive = INACTIVE
settings.generations_per_batch = 1
settings.temperature = {"default": T, "method": "nearest", "tolerance": 15.0}
settings.ptables = True
settings.survival_biasing = False
settings.source = openmc.IndependentSource(
    space=openmc.stats.Box([-1.9] * 3, [1.9] * 3),
    angle=openmc.stats.Isotropic(),
    energy=openmc.stats.Discrete([2.0e6], [1.0]),
    constraints={"fissionable": True},
)
settings.output = {"summary": False, "tallies": False}
settings.export_to_xml()


def fission_bank():
    ptr = ctypes.POINTER(_SourceSite)()
    n = ctypes.c_int64()
    if _dll.openmc_fission_bank(ctypes.byref(ptr), ctypes.byref(n)) != 0:
        raise RuntimeError("openmc_fission_bank failed")
    return np.ctypeslib.as_array(ptr, (n.value,)).view(np.dtype(_SourceSite))


def bits(x):
    return "%016x" % struct.unpack("<Q", struct.pack("<d", float(x)))[0]


def lines(name, batch, bank):
    out = []
    for i, s in enumerate(bank):
        f = [bits(x) for x in (*s["r"], *s["u"], s["E"], s["wgt"])]
        out.append(f"{name} {batch} {i} {' '.join(f)} {int(s['delayed_group'])} "
                   f"{int(s['parent_id'])} {int(s['progeny_id'])}")
    return out


openmc.lib.init(["-s", "1"])
openmc.lib.simulation_init()
out = [f"# OpenMC {openmc.__version__}, explicit FHR TRISO pebble, seed 1, {N_PARTICLES} particles, "
       f"{BATCHES} batches ({INACTIVE} inactive)"]
out += lines("source", 0, openmc.lib.source_bank())
sizes = []
for b in range(1, BATCHES + 1):
    openmc.lib.next_batch()
    fb = fission_bank()
    sizes.append(len(fb))
    out += lines("fission", b, fb)
    out += lines("next", b, openmc.lib.source_bank())
openmc.lib.simulation_finalize()
openmc.lib.finalize()
with open("openmc_banks_fhr_triso.txt", "w") as f:
    f.write("\n".join(out) + "\n")
print("fission bank sizes", sizes)
