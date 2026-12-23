"""OpenMC v0.16.0 deck for `stats_move_fingerprints.rs::hex_pebble_triso_geometry`.

TRISO particles on a 2x2x2 rectangular lattice, inside pebbles, on a three-ring
hexagonal lattice in a reflective cylinder. Carbon is C12 (the HDF5 library has
no natural carbon). Writes model.xml, runs libopenmc on one thread, prints each generation's k.
Run with PETIR's maths shim preloaded.

usage: nested_lattice.py <cross_sections.xml> <libopenmc.so>   (run in an empty
directory, with upstream/openmc on PYTHONPATH)
"""
import ctypes
import struct
import sys

import h5py
import openmc

openmc.config["cross_sections"] = sys.argv[1]


def material(*components):
    m = openmc.Material(temperature=900.0)
    for name, density in components:
        m.add_nuclide(name, density)
    m.set_density("sum")
    return m


kernel = material(("U235", 0.0047), ("U238", 0.0188), ("O16", 0.047))
buffer = material(("C12", 0.0501))
ipyc = material(("C12", 0.0953))
sic = material(("Si28", 0.0481), ("C12", 0.0481))
opyc = material(("C12", 0.0938))
matrix = material(("C12", 0.0852))
coolant = material(("C12", 0.0050))

spheres = [openmc.Sphere(r=r) for r in (0.025, 0.035, 0.039, 0.0425, 0.0465)]
shells = [kernel, buffer, ipyc, sic, opyc]
cells = [openmc.Cell(fill=shells[0], region=-spheres[0])]
for i in range(1, 5):
    cells.append(openmc.Cell(fill=shells[i], region=+spheres[i - 1] & -spheres[i]))
cells.append(openmc.Cell(fill=matrix, region=+spheres[4]))
triso = openmc.Universe(cells=cells)

triso_lattice = openmc.RectLattice()
triso_lattice.lower_left = (-0.4, -0.4, -0.4)
triso_lattice.pitch = (0.4, 0.4, 0.4)
triso_lattice.universes = [[[triso] * 2 for _ in range(2)] for _ in range(2)]
triso_lattice.outer = triso

pebble_surface = openmc.Sphere(r=0.8)
pebble = openmc.Universe(cells=[
    openmc.Cell(fill=triso_lattice, region=-pebble_surface),
    openmc.Cell(fill=coolant, region=+pebble_surface),
])
gas = openmc.Universe(cells=[openmc.Cell(fill=coolant)])


def ring(n, k):
    return [gas if (i + k) % 3 == 0 else pebble for i in range(n)]


hex_lattice = openmc.HexLattice()
hex_lattice.orientation = "y"
hex_lattice.center = (0.0, 0.0)
hex_lattice.pitch = (2.0,)
hex_lattice.universes = [ring(12, 0), ring(6, 1), [pebble]]
hex_lattice.outer = gas

cylinder = openmc.ZCylinder(r=3.6, boundary_type="reflective")
bottom = openmc.ZPlane(-1.0, boundary_type="reflective")
top = openmc.ZPlane(1.0, boundary_type="reflective")
root = openmc.Cell(fill=hex_lattice, region=-cylinder & +bottom & -top)

settings = openmc.Settings()
settings.particles = 400
settings.inactive = 8
settings.batches = 24
settings.seed = 1
# Fuel is under 5 % of the source box; the fraction only guards against a bad
# source and draws nothing.
settings.source_rejection_fraction = 1.0e-6
settings.temperature = {"default": 900.0, "method": "nearest"}
settings.resonance_scattering = {"enable": True, "method": "rvs"}
settings.source = openmc.IndependentSource(
    space=openmc.stats.Box((-2.0, -2.0, -0.8), (2.0, 2.0, 0.8)),
    constraints={"fissionable": True},
)

openmc.Model(openmc.Geometry([root]), settings=settings).export_to_model_xml()
library = ctypes.CDLL(sys.argv[2])
argv = (ctypes.c_char_p * 3)(b"openmc", b"-s", b"1")
for name, args in (("openmc_init", (3, argv, None)), ("openmc_run", ()), ("openmc_finalize", ())):
    code = getattr(library, name)(*args)
    if code != 0:
        raise RuntimeError(f"{name} returned {code}")
with h5py.File("statepoint.24.h5") as statepoint:
    for k in statepoint["k_generation"][:]:
        print("K", "0x%016x" % struct.unpack("<Q", struct.pack("<d", float(k)))[0], repr(float(k)))
