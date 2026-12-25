"""Run one of OpenMC's regression-test decks through libopenmc (gh:#2201).

The deck is the test's own `inputs_true.dat` (OpenMC v0.16.0, `617d35a`), with
two changes, both printed: the summary file is switched back on, to read the
atom densities OpenMC computed, and natural carbon `C0` becomes `C12`, which
the ENDF/B-VIII.0 HDF5 library has and `C0` is not.

After each batch but the last it also prints `BANK <digest>`: FNV-1a, 64 bit,
over the little-endian doubles (r, u, E, wgt) of every site of the source bank
OpenMC has just made for the next batch, in bank order.

usage: run_deck.py <inputs_true.dat> <libopenmc.so>   (run in an empty
directory, with OPENMC_CROSS_SECTIONS set and PETIR's maths shim preloaded)
"""
import ctypes
import pathlib
import re
import struct
import sys

import h5py

deck = pathlib.Path(sys.argv[1]).read_text()
if "<summary>false</summary>" in deck:
    deck = deck.replace("<summary>false</summary>", "<summary>true</summary>")
    print("CHANGE summary on")
if '"C0"' in deck:
    deck = deck.replace('"C0"', '"C12"')
    print("CHANGE C0 -> C12")
pathlib.Path("model.xml").write_text(deck)


class SourceSite(ctypes.Structure):
    """`openmc.lib.core._SourceSite` (v0.16.0, MIT)."""

    _fields_ = [("r", ctypes.c_double * 3), ("u", ctypes.c_double * 3), ("E", ctypes.c_double),
                ("time", ctypes.c_double), ("wgt", ctypes.c_double), ("delayed_group", ctypes.c_int),
                ("surf_id", ctypes.c_int), ("particle", ctypes.c_int32), ("parent_nuclide", ctypes.c_int),
                ("parent_id", ctypes.c_int64), ("progeny_id", ctypes.c_int64), ("wgt_born", ctypes.c_double),
                ("wgt_ww_born", ctypes.c_double), ("n_split", ctypes.c_int64), ("n_collision", ctypes.c_int)]


def digest(library):
    pointer, n = ctypes.c_void_p(), ctypes.c_int64()
    if library.openmc_source_bank(ctypes.byref(pointer), ctypes.byref(n)) != 0:
        raise RuntimeError("openmc_source_bank failed")
    sites = ctypes.cast(pointer, ctypes.POINTER(SourceSite))
    h = 0xCBF29CE484222325
    for i in range(n.value):
        s = sites[i]
        for byte in struct.pack("<8d", *s.r, *s.u, s.E, s.wgt):
            h = ((h ^ byte) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return h


library = ctypes.CDLL(sys.argv[2])
# -t writes every particle track, capped at OpenMC's default of 1000 histories.
argv = (ctypes.c_char_p * 4)(b"openmc", b"-s", b"1", b"-t")


def call(name, *args):
    code = getattr(library, name)(*args)
    if code != 0:
        raise RuntimeError(f"{name} returned {code}")


batches = int(re.search(r"<batches>(\d+)</batches>", deck).group(1))
call("openmc_init", 4, argv, None)
if "<run_mode>fixed source</run_mode>" in deck:
    call("openmc_run")
else:
    call("openmc_simulation_init")
    status = ctypes.c_int(0)
    # Until OpenMC says it is done: a k trigger runs past `batches`.
    while True:
        call("openmc_next_batch", ctypes.byref(status))
        if status.value != 0:
            break
        print("BANK", "0x%016x" % digest(library), flush=True)
    # The deck may not ask for a state point at its last batch.
    call("openmc_statepoint_write", b"final.h5", None)
    call("openmc_simulation_finalize")
call("openmc_finalize")
with h5py.File("summary.h5") as summary:
    for key in sorted(summary["materials"]):
        material = summary["materials"][key]
        names = [n.decode() for n in material["nuclides"][()]]
        print("MATERIAL", key, " ".join(f"{n}={float(d)!r}" for n, d in zip(names, material["nuclide_densities"][()])))
    for key, cell in summary["geometry/cells"].items():
        if "density_mult" in cell:
            values = [float(d) for d in cell["density_mult"][()].reshape(-1)]
            if values != [1.0]:
                print("MULT", key.split()[1], " ".join(repr(d) for d in values))
final = pathlib.Path("final.h5")
if not final.exists():  # fixed source runs through `openmc_run`
    final = max(pathlib.Path(".").glob("statepoint.*.h5"), key=lambda p: int(p.name.split(".")[1]))
with h5py.File(final) as statepoint:
    tallies = statepoint["tallies"] if "tallies" in statepoint else {}
    for key in sorted(k for k in tallies if k.startswith("tally ")):
        results = tallies[key]["results"][()]
        h = 0xCBF29CE484222325
        for bin_ in results.reshape(-1, results.shape[-1]):
            for byte in struct.pack("<2d", float(bin_[0]), float(bin_[1])):
                h = ((h ^ byte) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
        print("TALLY", key.split()[1], "0x%016x" % h, results.shape[0] * results.shape[1])
    if "k_combined" in statepoint:
        k, std = (struct.unpack("<Q", struct.pack("<d", float(x)))[0] for x in statepoint["k_combined"][()])
        print("KCOMBINED", "0x%016x" % k, "0x%016x" % std)
    for h in statepoint["entropy"][:] if "entropy" in statepoint else []:
        print("ENTROPY", "0x%016x" % struct.unpack("<Q", struct.pack("<d", float(h)))[0])
    for k in statepoint["k_generation"][:] if "k_generation" in statepoint else []:
        print("K", "0x%016x" % struct.unpack("<Q", struct.pack("<d", float(k)))[0], repr(float(k)))


def track_digest():
    """FNV-1a over (r, u, E, time) of every state, histories in run order."""
    total, value = 0, 0xCBF29CE484222325
    with h5py.File("tracks.h5") as tracks:
        names = sorted(tracks, key=lambda n: tuple(int(x) for x in n.split("_")[1:]))
        for name in names:
            for state in tracks[name][()]:
                total += 1
                numbers = [*state["r"].tolist(), *state["u"].tolist(), state["E"], state["time"]]
                for byte in struct.pack("<8d", *numbers):
                    value = ((value ^ byte) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return total, value


def lost_digest():
    """FNV-1a over every particle restart file, by (batch, id): what
    `openmc.Particle` reads of the lost particle's source site."""
    records = []
    for path in pathlib.Path(".").glob("particle_*.h5"):
        with h5py.File(path) as f:
            records.append([float(f["current_batch"][()]), float(f["id"][()]), float(f["weight"][()]),
                            float(f["energy"][()]), *f["xyz"][()].tolist(), *f["uvw"][()].tolist(),
                            float(f["time"][()])])
    value = 0xCBF29CE484222325
    for numbers in sorted(records):
        for byte in struct.pack("<11d", *numbers):
            value = ((value ^ byte) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return len(records), value


def surface_source_digest():
    """FNV-1a over (r, u, E, time, wgt) of the surface source file, in file
    order (the order a `surf_source_read` run samples it in)."""
    with h5py.File("surface_source.h5") as f:
        sites = f["source_bank"][()]
    value = 0xCBF29CE484222325
    for s in sites:
        numbers = [*s["r"], *s["u"], s["E"], s["time"], s["wgt"]]
        for byte in struct.pack("<9d", *[float(x) for x in numbers]):
            value = ((value ^ byte) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return len(sites), value


if pathlib.Path("surface_source.h5").exists():
    n_sites, sites_value = surface_source_digest()
    print("SSOURCE", n_sites, "0x%016x" % sites_value)
def collision_track_digest():
    """FNV-1a over every field of every record of `collision_track.h5`."""
    with h5py.File("collision_track.h5") as f:
        sites = f["collision_track_bank"][()]
    value = 0xCBF29CE484222325
    for s in sites:
        numbers = [*s["r"], *s["u"], s["E"], s["dE"], s["time"], s["wgt"], s["event_mt"],
                   s["delayed_group"], s["cell_id"], s["nuclide_id"], s["material_id"],
                   s["universe_id"], s["n_collision"], s["particle"], s["parent_id"],
                   s["progeny_id"]]
        for byte in struct.pack("<20d", *[float(x) for x in numbers]):
            value = ((value ^ byte) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return len(sites), value


if pathlib.Path("collision_track.h5").exists():
    n_ct, ct_value = collision_track_digest()
    print("CTRACK", n_ct, "0x%016x" % ct_value)
n_lost, lost_value = lost_digest()
print("LOST", n_lost, "0x%016x" % lost_value)
n_states, digest_value = track_digest()
print("TRACKS", n_states, "0x%016x" % digest_value)
