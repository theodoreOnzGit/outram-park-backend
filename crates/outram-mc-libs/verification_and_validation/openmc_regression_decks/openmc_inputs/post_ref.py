"""OpenMC's tally post-processing for the `tally_aggregation` and
`tally_arithmetic` tests, on a run of the given deck: one `DIGEST` line per
derived tally, FNV-1a over its means then its standard deviations, as bytes.

usage: post_ref.py <deck.xml> <libopenmc.so> <shim.so> <test name>
"""
import os
import pathlib
import shutil
import struct
import sys
import tempfile

import openmc

sys.dont_write_bytecode = True
sys.path.insert(0, str(pathlib.Path(__file__).parent))
from restart_check import run


def fnv(values):
    h = 0xCBF29CE484222325
    for v in values:
        for byte in struct.pack("<d", float(v)):
            h = ((h ^ byte) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return h


def derived(sp, name):
    if name == "tally_arithmetic":
        a, b = sp.get_tally(id=1), sp.get_tally(id=2)
        yield a * b
        for nuclides in ("tensor", "entrywise"):
            for scores in ("tensor", "entrywise"):
                yield a.hybrid_product(b, "*", "entrywise", nuclides, scores)
    else:
        t = sp.get_tally(id=1)
        yield t.summation(filter_type=openmc.EnergyFilter)
        yield t.summation(filter_type=openmc.DistribcellFilter)
        yield t.summation(nuclides=t.nuclides)
        yield t.summation(scores=t.scores)


def main():
    deck, lib, shim, name = sys.argv[1:]
    with tempfile.TemporaryDirectory() as tmp:
        work = pathlib.Path(tmp)
        shutil.copy(deck, work / "model.xml")
        run(work, os.path.abspath(lib), os.path.abspath(shim))
        path = max(work.glob("statepoint.*.h5"), key=lambda p: int(p.name.split(".")[1]))
        with openmc.StatePoint(path) as sp:
            for t in derived(sp, name):
                values = list(t.mean.ravel()) + list(t.std_dev.ravel())
                print("DIGEST", len(values) // 2, f"0x{fnv(values):016x}")


if __name__ == "__main__":
    main()
