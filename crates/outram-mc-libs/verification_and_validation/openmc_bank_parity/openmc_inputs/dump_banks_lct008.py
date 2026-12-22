"""Dump OpenMC v0.16.0's banks after every batch of a LEU-COMP-THERM-008
case-1 k run (gh:#2150): the benchmark's own `geometry.xml`, and its
`materials.xml` cut to the 11-nuclide tier this workspace's
`lct008_keff --cheap-nuclides` runs, on the same data. Same record format as
`dump_banks.py`, written to `openmc_banks_lct008.txt`.

Usage: python3 dump_banks_lct008.py <dir of this workspace's ACE files>
<HinH2O thermal ACE> <icsbep/leu-comp-therm-008 dir>, in an empty directory.
"""
import ctypes
import os
import shutil
import struct
import sys
import xml.etree.ElementTree as ET

import numpy as np
import openmc
import openmc.data
import openmc.lib
from openmc.lib.core import _SourceSite, _dll

N_PARTICLES = int(os.environ.get("BANK_PARITY_PARTICLES", "200"))
BATCHES = int(os.environ.get("BANK_PARITY_BATCHES", "3"))
INACTIVE = int(os.environ.get("BANK_PARITY_INACTIVE", "1"))
NUCLIDES = ["H1", "B10", "O16", "U234", "U235", "U238", "Al27", "Si28", "Si29", "Si30", "Mn55"]

ace_dir, thermal_ace, case_dir = sys.argv[1:4]
os.makedirs("lib", exist_ok=True)
library = openmc.data.DataLibrary()
for n in NUCLIDES:
    openmc.data.IncidentNeutron.from_ace(f"{ace_dir}/{n}.ace").export_to_hdf5(f"lib/{n}.h5", "w")
    library.register_file(f"lib/{n}.h5")
sab = openmc.data.ThermalScattering.from_ace(thermal_ace, name="c_H_in_H2O")
sab.export_to_hdf5("lib/c_H_in_H2O.h5", "w")
library.register_file("lib/c_H_in_H2O.h5")
library.export_to_xml("lib/cross_sections.xml")

materials = ET.parse(f"{case_dir}/materials.xml")
for m in materials.getroot().findall("material"):
    for nuclide in m.findall("nuclide"):
        if nuclide.get("name") not in NUCLIDES:
            m.remove(nuclide)
cs = ET.SubElement(materials.getroot(), "cross_sections")
cs.text = os.path.abspath("lib/cross_sections.xml")
materials.write("materials.xml")
shutil.copy(f"{case_dir}/geometry.xml", "geometry.xml")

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
    space=openmc.stats.Box([-12.2682, -12.2682, -50.0], [12.2682, 12.2682, 50.0]),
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
out = [f"# OpenMC {openmc.__version__}, LEU-COMP-THERM-008 case 1, seed 1, {N_PARTICLES} particles, "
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
with open("openmc_banks_lct008.txt", "w") as f:
    f.write("\n".join(out) + "\n")
print("fission bank sizes", sizes)
