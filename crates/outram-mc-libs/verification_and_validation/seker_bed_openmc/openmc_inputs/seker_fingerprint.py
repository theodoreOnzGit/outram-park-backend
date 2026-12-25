# SPDX-License-Identifier: AGPL-3.0-only
"""OpenMC on the full HTR-10 model: `k` of every generation by every estimator,
a fingerprint of every bank, and the wall time, with and without PETIR's maths.

    python3 seker_fingerprint.py --model model.xml --layers N --xs cross_sections.xml \\
        --lib libopenmc.so --shim libpetir_libm_shim.so --tap libtally_tap.so \\
        --work DIR --out DIR

`model.xml` is written by `nee_soon`'s `htr10_openmc_xml_export`. The same
`libopenmc.so` runs it twice, one thread, seed 1: with `LD_PRELOAD` set to
PETIR's shim, and with the system libm. Particles and batches are the model's own.

Per generation the record has `k` (bit pattern: OpenMC's `k_generation`, the
track-length estimate), the SHA-256 of the fission bank and of the next source
(layout in `dump_parity.py`), and a `gen` line: collision, absorption and
track-length estimators (each batch's value over the source weight, taken by
`tally_tap.c` because OpenMC clears its sums in inactive batches),
OpenMC's combined estimate over the active generations so far
(`openmc_get_keff`), and seconds.
"""
import argparse
import ctypes
import json
import os
import shutil
import struct
import subprocess
import sys
import time
import xml.etree.ElementTree as ET
from pathlib import Path

HERE = Path(__file__).resolve().parent
DUMPER = HERE.parents[1] / "icsbep" / "openmc_suite" / "openmc_inputs"
SEED = 1
VARIANTS = ("openmc_petir_shim", "openmc_system_libm")


def child(args):
    """Run one prepared model in this process (the C API is once per process)."""
    import numpy as np

    sys.path.insert(0, str(DUMPER))
    from dump_parity import fingerprint

    # include/openmc/particle_data.h, struct SourceSite (OpenMC v0.16.0).
    site = np.dtype([
        ("r", "<f8", 3), ("u", "<f8", 3), ("E", "<f8"), ("time", "<f8"), ("wgt", "<f8"),
        ("delayed_group", "<i4"), ("surf_id", "<i4"), ("particle", "<i4"),
        ("parent_nuclide", "<i4"), ("parent_id", "<i8"), ("progeny_id", "<i8"),
        ("wgt_born", "<f8"), ("wgt_ww_born", "<f8"), ("n_split", "<i8"),
        ("n_collision", "<i4"),
    ], align=True)
    assert site.itemsize == 136, site.itemsize
    start = time.time()
    lib = ctypes.CDLL(args.lib, mode=ctypes.RTLD_GLOBAL)
    # The batch's collision, absorption and track length, from the preload.
    tap = (ctypes.c_double * 3).in_dll(ctypes.CDLL(None), "seker_tap_estimates")

    def check(code, what):
        if code != 0:
            raise RuntimeError(f"{what} returned {code}")

    def bank(name):
        pointer = ctypes.c_void_p()
        count = ctypes.c_int64()
        check(getattr(lib, name)(ctypes.byref(pointer), ctypes.byref(count)), name)
        if count.value == 0:
            return np.zeros(0, site)
        return np.frombuffer(ctypes.string_at(pointer.value, count.value * site.itemsize), site)

    os.chdir(args.one)
    options = [b"openmc", b"-s", b"1"]
    check(lib.openmc_init(len(options), (ctypes.c_char_p * 3)(*options), None), "openmc_init")
    check(lib.openmc_simulation_init(), "openmc_simulation_init")
    # The run is the model's own: read its settings, so the two cannot differ.
    settings = ET.parse("model.xml").getroot().find("settings")
    particles, batches, inactive = (
        int(settings.findtext(tag)) for tag in ("particles", "batches", "inactive"))
    out = open(args.ref, "w")

    def line(text):
        out.write(text + "\n")
        out.flush()
        print(text, flush=True)

    head = {"openmc": "0.16.0 617d35a, resonance scattering rvs, 1 thread",
            "maths": args.maths, "case": args.case,
            "layers": args.layers, "data": "endfb-viii.0-hdf5", "particles": particles,
            "inactive": inactive, "active": batches - inactive, "seed": SEED}
    line("# " + json.dumps(head))
    line(f"load_seconds {time.time() - start:.1f}")
    line(f"source 0 {fingerprint(bank('openmc_source_bank'), False)}")
    status = ctypes.c_int()
    combined = (ctypes.c_double * 2)()
    transport = time.time()
    for batch in range(1, batches + 1):
        clock = time.time()
        check(lib.openmc_next_batch(ctypes.byref(status)), "openmc_next_batch")
        seconds = time.time() - clock
        estimate = list(tap)
        k = estimate[2]
        line(f"k {batch} {struct.unpack('<Q', struct.pack('<d', k))[0]:016x} {k!r}")
        line(f"fission {batch} {fingerprint(bank('openmc_fission_bank'), True)}")
        if batch < batches:
            line(f"next {batch} {fingerprint(bank('openmc_source_bank'), False)}")
        total = "- -"
        if batch > inactive + 3:
            check(lib.openmc_get_keff(combined), "openmc_get_keff")
            total = f"{combined[0]!r} {combined[1]!r}"
        label = "active" if batch > inactive else "inactive"
        line(f"gen {batch} {label} {k!r} {estimate[0]!r} {estimate[1]!r} {estimate[2]!r} "
             f"{total} {seconds:.3f}")
    line(f"transport_seconds {time.time() - transport:.1f}")
    check(lib.openmc_simulation_finalize(), "openmc_simulation_finalize")
    check(lib.openmc_finalize(), "openmc_finalize")
    line(f"total_seconds {time.time() - start:.1f}")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--lib", required=True)
    parser.add_argument("--shim")
    parser.add_argument("--tap")
    parser.add_argument("--xs")
    parser.add_argument("--model", required=False, help="model.xml to run")
    parser.add_argument("--case", default="HTR-10 full model (nee_soon assemble_explicit_triso)")
    parser.add_argument("--work")
    parser.add_argument("--out")
    parser.add_argument("--layers", type=int, default=12)
    parser.add_argument("--one", help=argparse.SUPPRESS)
    parser.add_argument("--ref", help=argparse.SUPPRESS)
    parser.add_argument("--maths", help=argparse.SUPPRESS)
    args = parser.parse_args()
    if args.one:
        child(args)
        return
    work = Path(args.work).resolve()
    out = Path(args.out).resolve()
    work.mkdir(parents=True, exist_ok=True)
    out.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, OPENMC_CROSS_SECTIONS=str(Path(args.xs).resolve()),
               PYTHONDONTWRITEBYTECODE="1")
    env.pop("LD_PRELOAD", None)
    shutil.copyfile(args.model, work / "model.xml")
    for variant in VARIANTS:
        run_env = dict(env)
        preload = [str(Path(args.tap).resolve())]
        if variant == "openmc_petir_shim":
            preload.insert(0, str(Path(args.shim).resolve()))
        run_env["LD_PRELOAD"] = ":".join(preload)
        subprocess.run(
            [sys.executable, __file__, "--lib", str(Path(args.lib).resolve()),
             "--one", str(work), "--ref", str(out / f"{variant}.txt"),
             "--layers", str(args.layers), "--case", args.case,
             "--maths", variant.removeprefix("openmc_")],
            env=run_env, check=True)


if __name__ == "__main__":
    main()
