"""Dump OpenMC v0.16.0's banks after every batch of a Godiva k run (gh:#2150).

Writes `openmc_banks.txt` in the working directory: the source bank before
batch 1 and, after each batch, the fission bank (sorted by OpenMC's
`sort_bank`) and the source bank `synchronize_bank` combed from it. One site
per line:

    <bank> <batch> <index> rx ry rz ux uy uz E wgt delayed_group parent_id progeny_id

`<bank>` is `source` (before batch 1, batch 0), `fission` or `next`; every
float is its IEEE-754 bit pattern in hex, so the comparison is bit for bit.

Usage: OPENMC_CROSS_SECTIONS=.../cross_sections.xml python3 dump_banks.py
"""
import ctypes
import struct
import os

import numpy as np
import openmc
import openmc.lib
from openmc.lib.core import _SourceSite, _dll

N_PARTICLES = int(os.environ.get("BANK_PARITY_PARTICLES", "200"))
BATCHES = int(os.environ.get("BANK_PARITY_BATCHES", "3"))
INACTIVE = int(os.environ.get("BANK_PARITY_INACTIVE", "1"))
R = 8.7407  # Godiva radius, cm (ICSBEP HEU-MET-FAST-001)

xs = os.environ["OPENMC_CROSS_SECTIONS"]
openmc.config["cross_sections"] = xs

mat = openmc.Material(name="Godiva HEU")
mat.set_density("atom/b-cm", 4.9184e-4 + 4.4994e-2 + 2.4984e-3)
mat.add_nuclide("U234", 4.9184e-4, "ao")
mat.add_nuclide("U235", 4.4994e-2, "ao")
mat.add_nuclide("U238", 2.4984e-3, "ao")
mat.temperature = 293.6
sph = openmc.Sphere(r=R, boundary_type="vacuum")
geometry = openmc.Geometry([openmc.Cell(fill=mat, region=-sph)])

settings = openmc.Settings()
settings.run_mode = "eigenvalue"
settings.seed = 1
settings.particles = N_PARTICLES
settings.batches = BATCHES
settings.inactive = INACTIVE
settings.generations_per_batch = 1
settings.temperature = {"default": 293.6, "method": "nearest"}
settings.ptables = True
settings.survival_biasing = False
settings.source = openmc.IndependentSource(
    space=openmc.stats.Box([-R, -R, -R], [R, R, R]),
    angle=openmc.stats.Isotropic(),
    energy=openmc.stats.Discrete([float(os.environ.get("BANK_PARITY_SOURCE_EV", "2.0e6"))], [1.0]),
    constraints={"fissionable": True},
)
settings.output = {"summary": False, "tallies": False}
openmc.Model(geometry=geometry, materials=openmc.Materials([mat]), settings=settings).export_to_model_xml()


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
out = [f"# OpenMC {openmc.__version__}, Godiva, seed 1, {N_PARTICLES} particles, "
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
with open("openmc_banks.txt", "w") as f:
    f.write("\n".join(out) + "\n")
print("fission bank sizes", sizes)
