# SPDX-License-Identifier: AGPL-3.0-only
"""OpenMC's side of `tests/ifp_filtered_openmc.rs` (gh:#2234): IFP tallies
behind ordinary filters.

Writes `model.xml` with OpenMC's own Python API, runs it through libopenmc
with PETIR's maths shim on one thread (`run_deck.py` of the regression decks),
and prints what the test pins: the tally digests and `k` per generation.

usage: make_reference.py <libopenmc.so> <libpetir_libm_shim.so>
(OPENMC_CROSS_SECTIONS set to the ENDF/B-VIII.0 HDF5 library)
"""
import math
import os
import pathlib
import subprocess
import sys
import tempfile

import openmc

HERE = pathlib.Path(__file__).resolve().parent
RUN_DECK = HERE.parents[1] / "openmc_regression_decks" / "openmc_inputs" / "run_deck.py"


def model():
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
    geometry = openmc.Geometry([a, b])

    settings = openmc.Settings()
    settings.particles = 500
    settings.batches = 18
    settings.inactive = 12
    settings.source = openmc.IndependentSource(
        space=openmc.stats.Box((-4.0, -4.0, -4.0), (4.0, 4.0, 4.0)))

    ifp = ["ifp-time-numerator", "ifp-beta-numerator", "ifp-denominator"]
    mesh = openmc.RegularMesh()
    mesh.dimension = (2, 2, 2)
    mesh.lower_left = (-11.0, -11.0, -11.0)
    mesh.upper_right = (11.0, 11.0, 11.0)

    # Filters are made where they are first used: outrammc numbers them so.
    by_cell = openmc.Tally()
    by_cell.filters = [openmc.CellFilter([a, b])]
    by_cell.scores = ifp
    by_energy = openmc.Tally()
    by_energy.filters = [openmc.EnergyFilter([0.0, 0.625, 1.0e5, 20.0e6])]
    by_energy.scores = ifp
    by_group = openmc.Tally()
    by_group.filters = [openmc.MaterialFilter([fuel]), openmc.DelayedGroupFilter([1, 2, 3, 4, 5, 6])]
    by_group.scores = ["ifp-beta-numerator"]
    by_mesh = openmc.Tally()
    by_mesh.filters = [openmc.MeshFilter(mesh)]
    by_mesh.scores = ["ifp-denominator"]
    return openmc.Model(geometry=geometry, settings=settings,
                        tallies=openmc.Tallies([by_cell, by_energy, by_group, by_mesh]))


def main():
    library, shim = (str(pathlib.Path(a).resolve()) for a in sys.argv[1:3])
    target = HERE / "model.xml"
    model().export_to_model_xml(target)
    env = dict(os.environ, LD_PRELOAD=shim, OMP_NUM_THREADS="1",
               LD_LIBRARY_PATH=str(pathlib.Path(library).parent))
    with tempfile.TemporaryDirectory() as tmp:
        (pathlib.Path(tmp) / "deck.xml").write_text(target.read_text())
        out = subprocess.run([sys.executable, "-I", str(RUN_DECK), "deck.xml", library], cwd=tmp, env=env,
                             capture_output=True, text=True, timeout=1200)
    if out.returncode:
        sys.exit(out.stderr)
    kept = [l for l in out.stdout.splitlines() if l.split()[:1] in (["TALLY"], ["K"], ["KCOMBINED"])]
    (HERE / "openmc_record.txt").write_text("\n".join(kept) + "\n")
    print("\n".join(kept))


if __name__ == "__main__":
    main()
