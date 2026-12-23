# SPDX-License-Identifier: AGPL-3.0-only
"""OpenMC's side of the ICSBEP bit-parity run (gh:#2197).

For each model: 10 batches (5 inactive) of 100 particles, seed 1, one thread,
with `LD_PRELOAD` set by the caller to PETIR's maths shim
(`reference-data/ace/openmc-bit-parity/shim/src/lib.rs`). Every batch's fission
bank, next source, track states and generation k are written bit for bit to
`<out>/<model>.txt`. Drives `libopenmc.so` through its C API, so it needs no
`openmc` Python package; needs numpy and h5py.

Resonance scattering (rvs) is switched on: OpenMC leaves it off unless a deck
asks, and outram-mc applies it wherever 0 K data exists.

    python3 dump_parity.py --lib <libopenmc.so> --xs <cross_sections.xml> \
        --work <dir> --out <dir> --shard 0 --shards 12
"""
import argparse
import ctypes
import os
import struct
import subprocess
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

import run_openmc

PARTICLES, INACTIVE, ACTIVE = 100, 5, 5
BATCHES = INACTIVE + ACTIVE


def every_model():
    """All models, including the four benchmarks run elsewhere too, and the
    archived deck `leu-comp-therm-008/openmc/case-1/original`, whose geometry
    file is `geometry_orig.xml`."""
    root = run_openmc.MODELS
    return sorted(p.parent.relative_to(root).as_posix() for p in root.rglob("materials.xml")
                  if run_openmc.geometry_file(p.parent).exists())


def prepare(model, work):
    run_openmc.PARTICLES, run_openmc.INACTIVE, run_openmc.ACTIVE = PARTICLES, INACTIVE, ACTIVE
    run_openmc.prepare(model, work)
    settings = ET.parse(work / "settings.xml")
    root = settings.getroot()
    for tag in ("resonance_scattering", "state_point", "source_point", "track"):
        for old in root.findall(tag):
            root.remove(old)
    resonance = ET.SubElement(root, "resonance_scattering")
    ET.SubElement(resonance, "enable").text = "true"
    ET.SubElement(resonance, "method").text = "rvs"
    settings.write(work / "settings.xml")


def one(args):
    """Run one prepared model in this process (the C API is once per process)."""
    import h5py
    import numpy as np

    # include/openmc/particle_data.h, struct SourceSite (OpenMC v0.16.0).
    site = np.dtype([
        ("r", "<f8", 3), ("u", "<f8", 3), ("E", "<f8"), ("time", "<f8"), ("wgt", "<f8"),
        ("delayed_group", "<i4"), ("surf_id", "<i4"), ("particle", "<i4"),
        ("parent_nuclide", "<i4"), ("parent_id", "<i8"), ("progeny_id", "<i8"),
        ("wgt_born", "<f8"), ("wgt_ww_born", "<f8"), ("n_split", "<i8"),
        ("n_collision", "<i4"),
    ], align=True)
    assert site.itemsize == 136, site.itemsize
    lib = ctypes.CDLL(args.lib)

    def check(code, what):
        if code != 0:
            raise RuntimeError(f"{what} returned {code}")

    def bank(name):
        pointer = ctypes.c_void_p()
        count = ctypes.c_int64()
        check(getattr(lib, name)(ctypes.byref(pointer), ctypes.byref(count)), name)
        if count.value == 0:
            return np.zeros(0, site)
        raw = ctypes.string_at(pointer.value, count.value * site.itemsize)
        return np.frombuffer(raw, site)

    def bits(x):
        return "%016x" % struct.unpack("<Q", struct.pack("<d", float(x)))[0]

    def lines(name, batch, sites):
        for i, s in enumerate(sites):
            fields = [bits(x) for x in (*s["r"], *s["u"], s["E"], s["wgt"])]
            yield (f"{name} {batch} {i} {' '.join(fields)} {int(s['delayed_group'])} "
                   f"{int(s['parent_id'])} {int(s['progeny_id'])}")

    os.chdir(args.one)
    # -t: a track file of every history (up to OpenMC's default of 1000).
    argv = (ctypes.c_char_p * 4)(b"openmc", b"-s", b"1", b"-t")
    check(lib.openmc_init(4, argv, None), "openmc_init")
    check(lib.openmc_simulation_init(), "openmc_simulation_init")
    out = list(lines("source", 0, bank("openmc_source_bank")))
    status = ctypes.c_int()
    for batch in range(1, BATCHES + 1):
        check(lib.openmc_next_batch(ctypes.byref(status)), "openmc_next_batch")
        out += lines("fission", batch, bank("openmc_fission_bank"))
        out += lines("next", batch, bank("openmc_source_bank"))
    check(lib.openmc_simulation_finalize(), "openmc_simulation_finalize")
    check(lib.openmc_finalize(), "openmc_finalize")
    with h5py.File(f"statepoint.{BATCHES:02d}.h5") as statepoint:
        out += [f"k {b} {bits(k)}" for b, k in enumerate(statepoint["k_generation"][:], 1)]
    # One line per track state, in history order (secondaries follow their
    # primary): `t batch particle x y z u v w E`.
    with h5py.File("tracks.h5") as tracks:
        def order(name):
            return tuple(int(x) for x in name.split("_")[1:])
        for name in sorted(tracks, key=order):
            batch, _, particle = order(name)
            for s in tracks[name][:]:
                fields = [bits(x) for x in (*s["r"].tolist(), *s["u"].tolist(), s["E"])]
                out.append(f"t {batch} {particle} {' '.join(fields)}")
    Path(args.ref).write_text("\n".join(out) + "\n")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--lib", required=True)
    parser.add_argument("--xs", required=True)
    parser.add_argument("--work", required=True)
    parser.add_argument("--out", required=True)
    parser.add_argument("--shard", type=int, default=0)
    parser.add_argument("--shards", type=int, default=1)
    parser.add_argument("--match", default="", help="only models containing this")
    parser.add_argument("--one", help=argparse.SUPPRESS)
    parser.add_argument("--ref", help=argparse.SUPPRESS)
    args = parser.parse_args()
    if args.one:
        one(args)
        return
    out = Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, OPENMC_CROSS_SECTIONS=str(Path(args.xs).resolve()))
    models = [m for i, m in enumerate(every_model())
              if i % args.shards == args.shard and args.match in m]
    failed = 0
    for model in models:
        work = Path(args.work).resolve() / model.replace("/", "__")
        prepare(model, work)
        ref = out / (model.replace("/", "__") + ".txt")
        done = subprocess.run(
            [sys.executable, __file__, "--lib", str(Path(args.lib).resolve()),
             "--xs", args.xs, "--work", args.work, "--out", args.out,
             "--one", str(work), "--ref", str(ref)],
            env=env, capture_output=True, text=True)
        for output in work.glob("*.h5"):
            output.unlink()
        if done.returncode != 0:
            failed += 1
            ref.unlink(missing_ok=True)
            (out / (model.replace("/", "__") + ".failed")).write_text(
                (done.stdout + done.stderr)[-2000:])
            print(model, "OPENMC FAILED", (done.stderr or done.stdout)[-400:], flush=True)
    print(f"{len(models) - failed} of {len(models)} models recorded")


if __name__ == "__main__":
    main()
