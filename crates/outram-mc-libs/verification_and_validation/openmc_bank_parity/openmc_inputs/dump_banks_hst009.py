"""Dump OpenMC v0.16.0's banks after every batch of a HEU-SOL-THERM-009
case-1 k run (gh:#2150): the model of `outram_mc_libs::vv::hst009` (three
spheres, 12 nuclides, H-1 bound in water), on this workspace's data. Same
record format as `dump_banks.py`, written to `openmc_banks_hst009.txt`.

Usage: python3 dump_banks_hst009.py <dir of this workspace's ACE files>
<HinH2O thermal ACE>, in an empty directory.
"""
import ctypes
import os
import struct
import sys

import numpy as np
import openmc
import openmc.data
import openmc.lib
from openmc.lib.core import _SourceSite, _dll

N_PARTICLES = int(os.environ.get("BANK_PARITY_PARTICLES", "200"))
BATCHES = int(os.environ.get("BANK_PARITY_BATCHES", "3"))
INACTIVE = int(os.environ.get("BANK_PARITY_INACTIVE", "1"))
ace_dir, thermal_ace = sys.argv[1:3]
# `vv::hst009::MATERIALS`, in its order (OpenMC's nuclide numbering).
MATERIALS = [
    ("uranium oxyfluoride solution", [
        ("U234", 1.7561e-05), ("U235", 1.6626e-03), ("U238", 9.4079e-05), ("F19", 3.5663e-03),
        ("O16", 3.334735656e-02 + 1.264344e-05), ("H1", 5.9587e-02), ("U236", 8.8837e-06)]),
    ("1100 aluminium tank", [
        ("Al27", 5.9699e-02), ("Si28", 5.09126279536e-04), ("Si29", 2.5851979832e-05),
        ("Si30", 1.7041740632e-05), ("Mn55", 1.4853e-05)]),
    ("water reflector", [("H1", 6.6659e-02), ("O16", 3.3316368309e-02 + 1.2631691e-05)]),
]
NUCLIDES = list(dict.fromkeys(n for _, m in MATERIALS for n, _ in m))
assert len(NUCLIDES) == 12, NUCLIDES
os.makedirs("lib", exist_ok=True)
library = openmc.data.DataLibrary()
for n in NUCLIDES:
    openmc.data.IncidentNeutron.from_ace(f"{ace_dir}/{n}.ace").export_to_hdf5(f"lib/{n}.h5", "w")
    library.register_file(f"lib/{n}.h5")
sab = openmc.data.ThermalScattering.from_ace(thermal_ace, name="c_H_in_H2O")
sab.export_to_hdf5("lib/c_H_in_H2O.h5", "w")
library.register_file("lib/c_H_in_H2O.h5")
library.export_to_xml("lib/cross_sections.xml")

mats = []
for name, nuclides in MATERIALS:
    m = openmc.Material(name=name)
    m.set_density("sum")
    for n, ao in nuclides:
        m.add_nuclide(n, ao, "ao")
    m.temperature = 293.6
    if any(n == "H1" for n, _ in nuclides):
        m.add_s_alpha_beta("c_H_in_H2O")
    mats.append(m)
materials = openmc.Materials(mats)
materials.cross_sections = os.path.abspath("lib/cross_sections.xml")
materials.export_to_xml("materials.xml")
s1 = openmc.Sphere(r=11.5177)
s2 = openmc.Sphere(r=11.6764)
s3 = openmc.Sphere(r=35.0, boundary_type="vacuum")
openmc.Geometry([
    openmc.Cell(fill=mats[0], region=-s1),
    openmc.Cell(fill=mats[1], region=+s1 & -s2),
    openmc.Cell(fill=mats[2], region=+s2 & -s3),
]).export_to_xml("geometry.xml")

settings = openmc.Settings()
settings.run_mode = "eigenvalue"
settings.seed = 1
settings.particles = N_PARTICLES
settings.batches = BATCHES
settings.inactive = INACTIVE
settings.generations_per_batch = 1
# The thermal table is NJOY's 283.6 K one, 10 K below the materials.
settings.temperature = {"default": 293.6, "method": "nearest", "tolerance": 15.0}
settings.ptables = True
settings.survival_biasing = False
settings.source = openmc.IndependentSource(
    space=openmc.stats.Box([-11.5177] * 3, [11.5177] * 3),
    angle=openmc.stats.Isotropic(),
    energy=openmc.stats.Discrete([2.0e6], [1.0]),
    constraints={"fissionable": True},
)
settings.output = {"summary": False, "tallies": False}
settings.export_to_xml("settings.xml")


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
out = [f"# OpenMC {openmc.__version__}, HEU-SOL-THERM-009 case 1, seed 1, {N_PARTICLES} particles, "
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
with open("openmc_banks_hst009.txt", "w") as f:
    f.write("\n".join(out) + "\n")
print("fission bank sizes", sizes)
