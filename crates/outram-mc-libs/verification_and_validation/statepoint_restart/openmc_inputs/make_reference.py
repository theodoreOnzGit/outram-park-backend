# SPDX-License-Identifier: AGPL-3.0-only
"""OpenMC's side of `tests/statepoint_restart_openmc.rs` (gh:#2234).

For one and two generations per batch: OpenMC runs 10 batches of a bare HEU
sphere and keeps its state points at batches 2 (inactive) and 7 (active);
it restarts from its own at 7, and from the one Outram wrote at 7
(`ours_*.h5`, made by the test with `OUTRAM_WRITE_STATEPOINT`). The record is
k by generation, combined k and the tally digest of each run ("none" where
OpenMC wrote no tally results).

usage: make_reference.py <openmc> <libpetir_libm_shim.so>
(OPENMC_CROSS_SECTIONS set to the ENDF/B-VIII.0 HDF5 library, LD_LIBRARY_PATH
to libopenmc's folder)
"""
import os
import pathlib
import shutil
import struct
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent


def model(openmc, per_batch):
    openmc.reset_auto_ids()
    fuel = openmc.Material()
    fuel.add_nuclide("U235", 4.4994e-2)
    fuel.add_nuclide("U238", 2.4984e-3)
    ball = openmc.Sphere(r=8.7, boundary_type="vacuum")
    cell = openmc.Cell(fill=fuel, region=-ball)
    settings = openmc.Settings()
    settings.particles = 500
    settings.batches = 10
    settings.inactive = 4
    settings.generations_per_batch = per_batch
    settings.source = openmc.IndependentSource(space=openmc.stats.Point())
    settings.statepoint = {"batches": [2, 7, 10]}
    tally = openmc.Tally(tally_id=1)
    tally.filters = [openmc.CellFilter([cell]), openmc.EnergyFilter([0.0, 1.0e5, 2.0e6, 20.0e6])]
    tally.scores = ["flux", "fission", "absorption"]
    return openmc.Model(geometry=openmc.Geometry([cell]), settings=settings,
                        tallies=openmc.Tallies([tally]))


def digest(values):
    h = 0xCBF29CE484222325
    for v in values:
        for byte in struct.pack("<d", float(v)):
            h = ((h ^ byte) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return h


def record(openmc, path):
    with openmc.StatePoint(path, autolink=False) as sp:
        k = " ".join(f"{struct.unpack('<Q', struct.pack('<d', x))[0]:016x}" for x in sp.k_generation)
        combined = digest([sp.keff.n, sp.keff.s])
        if sp.tallies_present:
            results = sp.tallies[1]
            pairs = zip(results.sum.ravel(), results.sum_sq.ravel())
            sums = f"{digest(v for pair in pairs for v in pair):016x}"
        else:
            sums = "none"
    return f"k {k}\ncombined {combined:016x}\ntally {sums}\n"


def main():
    openmc_exe, shim = (str(pathlib.Path(a).resolve()) for a in sys.argv[1:3])
    env = dict(os.environ, LD_PRELOAD=shim, OMP_NUM_THREADS="1")
    import openmc

    def run(cwd, *extra):
        done = subprocess.run([openmc_exe, "-s", "1", *extra], cwd=cwd, env=env,
                              capture_output=True, text=True, timeout=1200)
        if done.returncode:
            sys.exit(done.stdout + done.stderr)

    out = []
    for per_batch in (1, 2):
        with tempfile.TemporaryDirectory() as tmp:
            tmp = pathlib.Path(tmp)
            model(openmc, per_batch).export_to_model_xml(tmp / "model.xml")
            run(tmp)
            whole = record(openmc, tmp / "statepoint.10.h5")
            out.append(f"gpb {per_batch} uninterrupted\n{whole}")
            for at in ("02", "07"):
                shutil.copy(tmp / f"statepoint.{at}.h5", HERE / f"openmc_gpb{per_batch}.{at}.h5")
            for name in (f"openmc_gpb{per_batch}.02.h5", f"openmc_gpb{per_batch}.07.h5",
                         f"ours_gpb{per_batch}.07.h5"):
                if not (HERE / name).exists():
                    continue
                shutil.copy(HERE / name, tmp / "restart.h5")
                (tmp / "statepoint.10.h5").unlink(missing_ok=True)
                run(tmp, "-r", "restart.h5")
                out.append(f"gpb {per_batch} restart {name}\n{record(openmc, tmp / 'statepoint.10.h5')}")
    (HERE / "openmc_record.txt").write_text("".join(out))
    print("".join(out))


if __name__ == "__main__":
    main()
