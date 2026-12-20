"""OpenMC v0.16.0's k bookkeeping over a longer Godiva run (gh:#2150): every
batch's `k_generation` and, at the end, the combined estimate
(`openmc.lib.keff()`, i.e. `openmc_get_keff`) and the raw global tallies.

Same deck as `dump_banks.py` with `BANK_PARITY_BATCHES` batches (default 10)
and `BANK_PARITY_INACTIVE` inactive (default 2). Writes `openmc_combined.txt`:

  k_generation <i> <hex>
  global <i> <col> <hex>      raw `openmc_global_tallies`
  combined <hex k> <hex std>

Usage: OPENMC_CROSS_SECTIONS=.../cross_sections.xml python3 dump_combined.py
"""
import ctypes
import os
import struct

import numpy as np
import openmc
import openmc.lib
from openmc.lib.core import _dll

N_PARTICLES = int(os.environ.get("BANK_PARITY_PARTICLES", "200"))
BATCHES = int(os.environ.get("BANK_PARITY_BATCHES", "10"))
INACTIVE = int(os.environ.get("BANK_PARITY_INACTIVE", "2"))
R = 8.7407

openmc.config["cross_sections"] = os.environ["OPENMC_CROSS_SECTIONS"]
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
    energy=openmc.stats.Discrete([2.0e6], [1.0]),
    constraints={"fissionable": True},
)
settings.output = {"summary": False, "tallies": False}
openmc.Model(geometry=geometry, materials=openmc.Materials([mat]), settings=settings).export_to_model_xml()


def bits(x):
    return "%016x" % struct.unpack("<Q", struct.pack("<d", float(x)))[0]


out = [f"# OpenMC {openmc.__version__}, Godiva, seed 1, {N_PARTICLES} particles, "
       f"{BATCHES} batches ({INACTIVE} inactive)"]
openmc.lib.init(["-s", "1"])
openmc.lib.simulation_init()
for _ in range(BATCHES):
    openmc.lib.next_batch()
kc = (ctypes.c_double * 2)()
_dll.openmc_get_keff(kc)
ptr = ctypes.POINTER(ctypes.c_double)()
_dll.openmc_global_tallies(ctypes.byref(ptr))
g = np.ctypeslib.as_array(ptr, (4, 3)).copy()
openmc.lib.simulation_finalize()
openmc.lib.finalize()
with openmc.StatePoint(f"statepoint.{BATCHES}.h5") as sp:
    for i, k in enumerate(sp.k_generation):
        out.append(f"k_generation {i} {bits(k)}")
for i in range(4):
    for c in range(3):
        out.append(f"global {i} {c} {bits(g[i, c])}")
out.append(f"combined {bits(kc[0])} {bits(kc[1])}")
with open("openmc_combined.txt", "w") as f:
    f.write("\n".join(out) + "\n")
print("combined k", kc[0], "+/-", kc[1])
