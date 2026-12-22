"""Dump OpenMC v0.16.0's banks after every batch of a Jemima
(IEU-MET-FAST-002) k run (gh:#2150). `dump_banks.py` with Jemima's deck, the
one of `openmc_tracks_parity/jemima`; same format, written to
`openmc_banks_jemima.txt`.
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

xs = os.environ["OPENMC_CROSS_SECTIONS"]
openmc.config["cross_sections"] = xs

def material(name, densities):
    m = openmc.Material(name=name)
    m.set_density("atom/b-cm", sum(densities))
    for nuclide, ao in zip(("U234", "U235", "U238"), densities):
        m.add_nuclide(nuclide, ao, "ao")
    m.temperature = 293.6
    return m


core = material("oralloy core", (8.4430e-05, 7.7777e-03, 3.9671e-02))
refl = material("natural uranium reflector", (2.6433e-06, 3.4603e-04, 4.7711e-02))
z_bot = openmc.ZPlane(z0=0.0, boundary_type="vacuum")
z_lo = openmc.ZPlane(z0=7.62)
z_hi = openmc.ZPlane(z0=39.571)
z_top = openmc.ZPlane(z0=47.0894, boundary_type="vacuum")
r_core = openmc.ZCylinder(r=19.05)
r_out = openmc.ZCylinder(r=26.6446, boundary_type="vacuum")
geometry = openmc.Geometry([
    openmc.Cell(fill=refl, region=+z_bot & -z_lo & -r_out),
    openmc.Cell(fill=core, region=+z_lo & -z_hi & -r_core),
    openmc.Cell(fill=refl, region=+z_lo & -z_hi & +r_core & -r_out),
    openmc.Cell(fill=refl, region=+z_hi & -z_top & -r_out),
])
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
    space=openmc.stats.Box([-19.05, -19.05, 7.62], [19.05, 19.05, 39.571]),
    angle=openmc.stats.Isotropic(),
    energy=openmc.stats.Discrete([2.0e6], [1.0]),
    constraints={"fissionable": True},
)
settings.output = {"summary": False, "tallies": False}
openmc.Model(geometry=geometry, materials=openmc.Materials([core, refl]), settings=settings).export_to_model_xml()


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
out = [f"# OpenMC {openmc.__version__}, Jemima, seed 1, {N_PARTICLES} particles, "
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
with open("openmc_banks_jemima.txt", "w") as f:
    f.write("\n".join(out) + "\n")
print("fission bank sizes", sizes)
