# SPDX-License-Identifier: AGPL-3.0-only
"""OpenMC's side of `tests/particle_restart_rerun_openmc.rs` (gh:#2234).

Writes `model.xml` (an HEU ball in water) with OpenMC's Python API, a particle
restart file for each particle below with h5py (the datasets
`read_particle_restart` reads), runs `openmc -r <file> -t` on each with
PETIR's maths shim on one thread, and records the number of track states and
the FNV-1a digest of (r, u, E, time) over them.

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

import h5py
import numpy
import openmc

HERE = pathlib.Path(__file__).resolve().parent

# run mode, batch, id, position [cm], direction, energy [eV]
PARTICLES = [
    ("eigenvalue", 3, 7, (0.5, -1.0, 2.0), (0.0, 0.6, 0.8), 2.0e6),
    ("eigenvalue", 5, 41, (1.0, 1.0, 1.0), (1.0, 0.0, 0.0), 2.0e3),
    ("eigenvalue", 2, 300, (7.0, 0.0, 0.0), (0.0, 0.0, 1.0), 0.0253),
    ("fixed source", 3, 7, (0.5, -1.0, 2.0), (0.0, 0.6, 0.8), 2.0e6),
    ("fixed source", 1, 12, (6.5, 0.0, 0.0), (-1.0, 0.0, 0.0), 0.0253),
]
PER_BATCH = 500


def model(run_mode):
    openmc.reset_auto_ids()
    fuel = openmc.Material()
    fuel.add_nuclide("U235", 4.4994e-2)
    fuel.add_nuclide("U238", 2.4984e-3)
    water = openmc.Material()
    water.add_nuclide("H1", 6.6e-2)
    water.add_nuclide("O16", 3.3e-2)
    water.add_s_alpha_beta("c_H_in_H2O")
    ball = openmc.Sphere(r=6.0)
    out = openmc.Sphere(r=11.0, boundary_type="vacuum")
    geometry = openmc.Geometry([openmc.Cell(fill=fuel, region=-ball),
                                openmc.Cell(fill=water, region=+ball & -out)])
    settings = openmc.Settings()
    settings.run_mode = run_mode
    settings.particles = PER_BATCH
    settings.batches = 6
    if run_mode == "eigenvalue":
        settings.inactive = 2
    settings.source = openmc.IndependentSource(space=openmc.stats.Point())
    return openmc.Model(geometry=geometry, settings=settings)


def digest(path):
    total, value = 0, 0xCBF29CE484222325
    with h5py.File(path) as tracks:
        for name in sorted(tracks, key=lambda n: tuple(int(x) for x in n.split("_")[1:])):
            for state in tracks[name][()]:
                total += 1
                numbers = [*state["r"].tolist(), *state["u"].tolist(), state["E"], state["time"]]
                for byte in struct.pack("<8d", *numbers):
                    value = ((value ^ byte) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return total, value


def main():
    openmc_exe, shim = (str(pathlib.Path(a).resolve()) for a in sys.argv[1:3])
    env = dict(os.environ, LD_PRELOAD=shim, OMP_NUM_THREADS="1")
    lines = []
    for run_mode, batch, pid, r, u, e in PARTICLES:
        with tempfile.TemporaryDirectory() as tmp:
            tmp = pathlib.Path(tmp)
            model(run_mode).export_to_model_xml(tmp / "model.xml")
            name = run_mode.replace(" ", "_")
            shutil.copy(tmp / "model.xml", HERE / f"model_{name}.xml")
            with h5py.File(tmp / "restart.h5", "w") as f:
                f.attrs["filetype"] = numpy.bytes_("particle restart")
                for key, value in (("current_batch", batch), ("generations_per_batch", 1),
                                   ("current_generation", 1), ("n_particles", PER_BATCH),
                                   ("id", pid), ("type", 0)):
                    f[key] = value
                f["run_mode"] = numpy.bytes_(run_mode)
                f["weight"], f["energy"], f["time"] = 1.0, e, 0.0
                f["xyz"], f["uvw"] = r, u
            run = subprocess.run([openmc_exe, "-r", "restart.h5", "-t", "-s", "1"], cwd=tmp, env=env,
                                 capture_output=True, text=True, timeout=1200)
            if run.returncode:
                sys.exit(run.stdout + run.stderr)
            states, value = digest(next(tmp.glob("track*.h5")))
            lines.append(f"{name} {batch} {pid} {e!r} {' '.join(map(repr, r))} {' '.join(map(repr, u))} "
                         f"{states} 0x{value:016x}")
    (HERE / "openmc_record.txt").write_text("\n".join(lines) + "\n")
    print("\n".join(lines))


if __name__ == "__main__":
    main()
