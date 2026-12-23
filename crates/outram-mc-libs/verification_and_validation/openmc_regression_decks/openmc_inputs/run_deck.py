"""Run one of OpenMC's regression-test decks through libopenmc (gh:#2201).

The deck is the test's own `inputs_true.dat` (OpenMC v0.16.0, `617d35a`), with
two changes, both printed: the summary file is switched back on, to read the
atom densities OpenMC computed, and natural carbon `C0` becomes `C12`, which
the ENDF/B-VIII.0 HDF5 library has and `C0` is not.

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
library = ctypes.CDLL(sys.argv[2])
argv = (ctypes.c_char_p * 3)(b"openmc", b"-s", b"1")
for name, args in (("openmc_init", (3, argv, None)), ("openmc_run", ()), ("openmc_finalize", ())):
    code = getattr(library, name)(*args)
    if code != 0:
        raise RuntimeError(f"{name} returned {code}")
batches = int(re.search(r"<batches>(\d+)</batches>", deck).group(1))
with h5py.File("summary.h5") as summary:
    for key in sorted(summary["materials"]):
        material = summary["materials"][key]
        names = [n.decode() for n in material["nuclides"][()]]
        print("MATERIAL", key, " ".join(f"{n}={float(d)!r}" for n, d in zip(names, material["nuclide_densities"][()])))
with h5py.File(f"statepoint.{batches:0{len(str(batches))}d}.h5") as statepoint:
    for k in statepoint["k_generation"][:]:
        print("K", "0x%016x" % struct.unpack("<Q", struct.pack("<d", float(k)))[0], repr(float(k)))
