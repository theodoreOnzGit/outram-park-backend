# SPDX-License-Identifier: AGPL-3.0-only
"""OpenMC on the HTR-10 Seker bed: `k` of every generation by every estimator,
a fingerprint of every bank, and the wall time, with and without PETIR's maths.

    python3 seker_fingerprint.py --export DIR --layers N --xs cross_sections.xml \\
        --lib libopenmc.so --shim libpetir_libm_shim.so --tap libtally_tap.so \
        --work DIR --out DIR

`model.xml` is either given (`--model`: the full model, written by
`nee_soon`'s `htr10_openmc_xml_export`) or written by `seker_bed.py`
(LAYOUT=tiles, RVS=1) from the export of the same N. The same `libopenmc.so`
then runs it twice, one thread, seed 1: with
`LD_PRELOAD` set to PETIR's shim, and with the system libm. Run settings are
`SETTINGS` below; OutramMC reads the same `model.xml`
(`--example seker_bed_xml_keff`).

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
from pathlib import Path

HERE = Path(__file__).resolve().parent
DUMPER = HERE.parents[1] / "icsbep" / "openmc_suite" / "openmc_inputs"
SETTINGS = {"PARTICLES": 10000, "BATCHES": 140, "INACTIVE": 5}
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
    particles, batches = SETTINGS["PARTICLES"], SETTINGS["BATCHES"]
    inactive = SETTINGS["INACTIVE"]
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
    parser.add_argument("--export")
    parser.add_argument("--model", help="a ready model.xml, instead of --export")
    parser.add_argument("--case", default="HTR-10 Seker bed, hex tile layout")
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
               LAYERS=str(args.layers), LAYOUT="tiles", RVS="1",
               PYTHONDONTWRITEBYTECODE="1", **{k: str(v) for k, v in SETTINGS.items()})
    env.pop("LD_PRELOAD", None)
    if args.model:
        shutil.copyfile(args.model, work / "model.xml")
    else:
        subprocess.run([sys.executable, str(HERE / "seker_bed.py"),
                        str(Path(args.export).resolve()), "xml"], cwd=work, env=env, check=True)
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
