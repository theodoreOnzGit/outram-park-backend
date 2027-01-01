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

With `--full` it records the full-length run (10000 particles, 25 inactive and
100 active batches) instead, as a compact reference kept in
`reference-data/ace/openmc-bit-parity/references`: per batch `k` and the SHA-256
of every fission and next-source site, then the final estimators. A site is
hashed as little-endian x y z u v w E weight (f64), delayed group (i32) and, in
the fission bank, parent (i64) and order within the parent (i64).

To localise a difference, `--full --detail N` also writes `<ref>.detail` with
every source and fission site of batch `N` (and stops there), and
`--track P` adds the track states of that batch's particle `P`, counted from 1
(a site's `parent_id`, which counts from 0, plus one).

    python3 dump_parity.py --lib <libopenmc.so> --xs <cross_sections.xml> \
        --work <dir> --out <dir> --shard 0 --shards 12
"""
import argparse
import ctypes
import hashlib
import json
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


FULL = (10000, 25, 100)


def fingerprint(sites, ids):
    """SHA-256 of a bank; see the module docstring for the byte layout."""
    import numpy as np

    fields = [("f", "<f8", 8), ("g", "<i4")]
    if ids:
        fields += [("parent", "<i8"), ("rank", "<i8")]
    packed = np.zeros(len(sites), np.dtype(fields))
    packed["f"][:, 0:3] = sites["r"]
    packed["f"][:, 3:6] = sites["u"]
    packed["f"][:, 6] = sites["E"]
    packed["f"][:, 7] = sites["wgt"]
    packed["g"] = sites["delayed_group"]
    if ids:
        parent = sites["parent_id"]
        index = np.arange(len(sites))
        first = np.ones(len(sites), bool)
        first[1:] = parent[1:] != parent[:-1]
        packed["parent"] = parent
        packed["rank"] = index - np.maximum.accumulate(np.where(first, index, 0))
    return f"{len(sites)} {hashlib.sha256(packed.tobytes()).hexdigest()}"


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
    if args.track:
        settings = ET.parse("settings.xml")
        ET.SubElement(settings.getroot(), "track").text = f"{args.detail} 1 {args.track}"
        settings.write("settings.xml")
    # -t: a track file of every history (up to OpenMC's default of 1000).
    options = [b"openmc", b"-s", b"1"] + ([] if args.full else [b"-t"])
    argv = (ctypes.c_char_p * len(options))(*options)
    check(lib.openmc_init(len(options), argv, None), "openmc_init")
    check(lib.openmc_simulation_init(), "openmc_simulation_init")
    if args.full:
        out = [f"source 0 {fingerprint(bank('openmc_source_bank'), False)}"]
    else:
        out = list(lines("source", 0, bank("openmc_source_bank")))
    status = ctypes.c_int()
    detail = []
    for batch in range(1, BATCHES + 1):
        if batch == args.detail:
            detail += lines("source", batch, bank("openmc_source_bank"))
        check(lib.openmc_next_batch(ctypes.byref(status)), "openmc_next_batch")
        if args.full:
            out.append(f"fission {batch} {fingerprint(bank('openmc_fission_bank'), True)}")
            out.append(f"next {batch} {fingerprint(bank('openmc_source_bank'), False)}")
            if batch == args.detail:
                detail += lines("fission", batch, bank("openmc_fission_bank"))
                break
        else:
            out += lines("fission", batch, bank("openmc_fission_bank"))
            out += lines("next", batch, bank("openmc_source_bank"))
    check(lib.openmc_simulation_finalize(), "openmc_simulation_finalize")
    check(lib.openmc_finalize(), "openmc_finalize")
    if args.detail:
        if args.track:
            with h5py.File("tracks.h5") as tracks:
                for s in tracks[f"track_{args.detail}_1_{args.track}"][:]:
                    fields = [bits(x) for x in (*s["r"].tolist(), *s["u"].tolist(), s["E"])]
                    detail.append(f"t {args.detail} {args.track} {' '.join(fields)}")
        Path(args.ref + ".detail").write_text("\n".join(detail) + "\n")
        return
    with h5py.File(f"statepoint.{BATCHES:02d}.h5") as statepoint:
        out += [f"k {b} {bits(k)} {float(k)!r}"
                if args.full else f"k {b} {bits(k)}"
                for b, k in enumerate(statepoint["k_generation"][:], 1)]
        if args.full:
            mean, std = statepoint["k_combined"][:]
            out.append(f"combined {float(mean)!r} {float(std)!r}")
            for key in ("k_col_abs", "k_col_tra", "k_abs_tra"):
                if key in statepoint:
                    out.append(f"{key} {float(statepoint[key][()])!r}")
            # `GlobalTally` order (`include/openmc/constants.h`); the columns
            # of the dataset are value, sum, sum of squares.
            for name, row in zip(("collision", "absorption", "tracklength", "leakage"),
                                 statepoint["global_tallies"][:]):
                cells = [row[c] for c in row.dtype.names] if row.dtype.names else list(row)
                out.append(f"global {name} {float(cells[1])!r} {float(cells[2])!r}")
            print(f"k = {float(mean):.5f} +/- {float(std):.5f}")
    if args.full:
        head = {"openmc": "0.16.0 617d35a, resonance scattering rvs, 1 thread, PETIR shim",
                "petir": subprocess.run(
                    ["git", "-C", str(run_openmc.ROOT), "rev-parse",
                     "HEAD:crates/petir/src", "HEAD:crates/petir/Cargo.toml"],
                    check=True, capture_output=True, text=True).stdout.split(),
                "data": "endfb-viii.0-hdf5", "particles": PARTICLES,
                "inactive": INACTIVE, "active": ACTIVE, "seed": 1}
        out.insert(0, "# " + json.dumps(head))
    # One line per track state, in history order (secondaries follow their
    # primary): `t batch particle x y z u v w E`.
    if args.full:
        Path(args.ref).write_text("\n".join(out) + "\n")
        return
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
    parser.add_argument("--full", action="store_true", help="the full-length reference")
    parser.add_argument("--detail", type=int, default=0, help="see the docstring")
    parser.add_argument("--track", type=int, default=0, help="see the docstring")
    parser.add_argument("--one", help=argparse.SUPPRESS)
    parser.add_argument("--ref", help=argparse.SUPPRESS)
    args = parser.parse_args()
    global PARTICLES, INACTIVE, ACTIVE, BATCHES
    if args.full:
        PARTICLES, INACTIVE, ACTIVE = FULL
        BATCHES = INACTIVE + ACTIVE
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
             "--one", str(work), "--ref", str(ref)] + (["--full"] if args.full else [])
            + ["--detail", str(args.detail), "--track", str(args.track)],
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
