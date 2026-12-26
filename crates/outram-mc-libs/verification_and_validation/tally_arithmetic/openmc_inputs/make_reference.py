# SPDX-License-Identifier: AGPL-3.0-only
"""OpenMC's side of `tests/tally_arithmetic_openmc.rs` (gh:#2234).

Runs four tallies of an HEU ball in water with OpenMC (PETIR's maths shim, one
thread), does `openmc.Tally` arithmetic on their results, and records for each
result its size and the FNV-1a digest of its (mean, std_dev) pairs.

usage: make_reference.py <openmc> <libpetir_libm_shim.so>
(OPENMC_CROSS_SECTIONS set to the ENDF/B-VIII.0 HDF5 library, LD_LIBRARY_PATH
to libopenmc's folder)

The script runs itself again with the shim preloaded and NumPy's AVX-512
loops off (NumPy 2.5 names them X86_V4 and up), so that NumPy calls the
maths library for `log` and `power`, which is then PETIR.
"""
import os
import pathlib
import struct
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent


def model(openmc):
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
    a = openmc.Cell(fill=fuel, region=-ball)
    b = openmc.Cell(fill=water, region=+ball & -out)
    settings = openmc.Settings()
    settings.particles = 500
    settings.batches = 12
    settings.inactive = 2
    settings.source = openmc.IndependentSource(space=openmc.stats.Point())
    cells = openmc.CellFilter([a, b])
    groups = openmc.EnergyFilter([0.0, 0.625, 1.0e5, 20.0e6])
    fine = openmc.EnergyFilter([0.0] + [10.0 ** (k / 2.0) for k in range(-6, 14)] + [20.0e6])
    t1, t2, t3, t4 = (openmc.Tally(tally_id=i) for i in (1, 2, 3, 4))
    t1.filters, t1.scores = [cells, groups], ["flux", "fission", "absorption"]
    t2.filters, t2.scores, t2.nuclides = [groups], ["fission", "absorption"], ["U235", "U238"]
    t3.filters, t3.scores = [groups], ["flux", "fission", "absorption"]
    t4.filters, t4.scores = [fine], ["flux"]
    return openmc.Model(geometry=openmc.Geometry([a, b]), settings=settings,
                        tallies=openmc.Tallies([t1, t2, t3, t4]))


def digest(tally):
    value, n = 0xCBF29CE484222325, 0
    for m, s in zip(tally.mean.ravel(), tally.std_dev.ravel()):
        n += 1
        for byte in struct.pack("<2d", float(m), float(s)):
            value = ((value ^ byte) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return n, value


def arithmetic(openmc, t1, t2, t3, t4):
    cell, energy = openmc.CellFilter, openmc.EnergyFilter
    two = [(0.0, 0.625), (0.625, 1.0e5)]
    return {
        "t1": t1, "t2": t2, "t3": t3, "t4": t4,
        "t1+t3": t1 + t3, "t3+t1": t3 + t1, "t1-t3": t1 - t3, "t1*t3": t1 * t3, "t1/t3": t1 / t3,
        "t3*t2": t3 * t2, "t2/t3": t2 / t3, "t2-t2": t2 - t2, "t3^t3": t3 ** t3,
        "t3^2": t3 ** 2.0, "t3^0.5": t3 ** 0.5, "t3^3": t3 ** 3.0, "t3^-1": t3 ** -1.0,
        "t3*2.5": t3 * 2.5, "t3/3": t3 / 3.0, "t3+1.5": t3 + 1.5, "t3-0.5": t3 - 0.5,
        "-t3": -t3, "abs(t3-1)": abs(t3 - 1.0),
        "sum_fine": t4.summation(filter_type=energy), "avg_fine": t4.average(filter_type=energy),
        "sum_cell": t1.summation(filter_type=cell), "avg_cell": t1.average(filter_type=cell),
        "sum_energy": t1.summation(filter_type=energy), "avg_energy": t1.average(filter_type=energy),
        "sum_nuclides": t2.summation(nuclides=["U235", "U238"]),
        "avg_nuclides": t2.average(nuclides=["U235", "U238"]),
        "sum_scores": t1.summation(scores=["flux", "fission", "absorption"]),
        "avg_scores": t1.average(scores=["fission", "absorption"]),
        "slice_scores": t1.get_slice(scores=["fission", "flux"]),
        "slice_bins": t1.get_slice(filters=[energy], filter_bins=[tuple(two)]),
        "slice_nuclide": t2.get_slice(nuclides=["U238"]),
        "diag_default": t3.diagonalize_filter(openmc.EnergyoutFilter([0.0, 0.625, 1.0e5, 20.0e6])),
        "diag_two": t1.diagonalize_filter(openmc.EnergyoutFilter([0.0, 0.625, 1.0e5, 20.0e6]), 2),
    }


def main():
    openmc_exe, shim = (str(pathlib.Path(a).resolve()) for a in sys.argv[1:3])
    if os.environ.get("LD_PRELOAD") != shim:
        env = dict(os.environ, LD_PRELOAD=shim, OMP_NUM_THREADS="1",
                   NPY_DISABLE_CPU_FEATURES="X86_V4 AVX512_ICL AVX512_SPR")
        sys.exit(subprocess.run([sys.executable, __file__, openmc_exe, shim], env=env).returncode)
    import openmc

    with tempfile.TemporaryDirectory() as tmp:
        tmp = pathlib.Path(tmp)
        built = model(openmc)
        built.export_to_model_xml(tmp / "model.xml")
        (HERE / "model.xml").write_text((tmp / "model.xml").read_text())
        run = subprocess.run([openmc_exe, "-s", "1"], cwd=tmp, capture_output=True, text=True, timeout=1200)
        if run.returncode:
            sys.exit(run.stdout + run.stderr)
        with openmc.StatePoint(tmp / "statepoint.12.h5", autolink=False) as statepoint:
            tallies = [statepoint.tallies[i] for i in (1, 2, 3, 4)]
            lines = []
            for name, tally in arithmetic(openmc, *tallies).items():
                n, value = digest(tally)
                lines.append(f"{name} {n} 0x{value:016x}")
    (HERE / "openmc_record.txt").write_text("\n".join(lines) + "\n")
    print("\n".join(lines))


if __name__ == "__main__":
    main()
