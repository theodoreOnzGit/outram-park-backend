"""Dump OpenMC v0.16.0's batch-1 k estimators, tally sums and state point
for the Godiva deck of `dump_banks.py` (gh:#2151).

Same model, seed and source as `dump_banks.py`, but **1 batch, 0 inactive**,
so batch 1 is accumulated into the global tallies and the user tally. The
banks of batch 1 are those of `dump_banks.py` (keff is 1.0 for the first
batch either way). Adds one tally: an energy filter with edges
[1e-5, 1e5, 1e6, 1e7, 2e7] eV, scores `flux` and `nu-fission` (OpenMC's
default analog/track-length choice: track length for both).

Writes `openmc_batch1.txt` in the working directory, one value per line as
`<name> <index> <hex bits>`:

  global <i> <col>   raw `openmc_global_tallies` (i: 0 collision, 1
                     absorption, 2 track length, 3 leakage; col: value,
                     sum, sum_sq)
  tally <bin*2+score> sum / sum_sq
  k_generation 0     from statepoint.1.h5
  sp_source <idx>    statepoint.1.h5 source bank (r, u, E, wgt, dg)
  sp_tally ...       the tally read back from statepoint.1.h5

Usage: OPENMC_CROSS_SECTIONS=.../cross_sections.xml python3 dump_batch1.py
"""
import ctypes
import os
import struct

import numpy as np
import openmc
import openmc.lib
from openmc.lib.core import _dll

N_PARTICLES = int(os.environ.get("BANK_PARITY_PARTICLES", "200"))
R = 8.7407
EDGES = [1e-5, 1e5, 1e6, 1e7, 2e7]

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
settings.batches = 1
settings.inactive = 0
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
settings.sourcepoint = {"batches": [1], "write": True}
settings.output = {"summary": False, "tallies": False}

tally = openmc.Tally(name="spectrum")
tally.filters = [openmc.EnergyFilter(EDGES)]
tally.scores = ["flux", "nu-fission"]
openmc.Model(geometry=geometry, materials=openmc.Materials([mat]), settings=settings,
             tallies=openmc.Tallies([tally])).export_to_model_xml()


def bits(x):
    return "%016x" % struct.unpack("<Q", struct.pack("<d", float(x)))[0]


out = [f"# OpenMC {openmc.__version__}, Godiva, seed 1, {N_PARTICLES} particles, 1 batch (0 inactive)"]
openmc.lib.init(["-s", "1"])
openmc.lib.simulation_init()
openmc.lib.next_batch()
ptr = ctypes.POINTER(ctypes.c_double)()
_dll.openmc_global_tallies(ctypes.byref(ptr))
g = np.ctypeslib.as_array(ptr, (4, 3))
for i in range(4):
    for c in range(3):
        out.append(f"global {i} {c} {bits(g[i, c])}")
t = list(openmc.lib.tallies.values())[0]
res = t.results  # (n_filter_bins, n_scores, 3): value, sum, sum_sq
for b in range(res.shape[0]):
    for s in range(res.shape[1]):
        out.append(f"tally {b} {s} {bits(res[b, s, 1])} {bits(res[b, s, 2])}")
openmc.lib.simulation_finalize()
openmc.lib.finalize()

with openmc.StatePoint("statepoint.1.h5") as sp:
    for i, k in enumerate(sp.k_generation):
        out.append(f"k_generation {i} {bits(k)}")
    for i, s in enumerate(sp.source):
        f = [bits(x) for x in (*s["r"], *s["u"], s["E"], s["wgt"])]
        out.append(f"sp_source {i} {' '.join(f)} {int(s['delayed_group'])}")
    st = sp.get_tally(name="spectrum")
    for b in range(st.sum.shape[0]):
        for s in range(st.sum.shape[2]):
            out.append(f"sp_tally {b} {s} {bits(st.sum[b, 0, s])} {bits(st.sum_sq[b, 0, s])}")
with open("openmc_batch1.txt", "w") as f:
    f.write("\n".join(out) + "\n")
print("global tallies sum/200:", g[:, 1] / N_PARTICLES)
