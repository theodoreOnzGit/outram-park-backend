"""Reference for OpenMC's `deplete_with_transport` regression test (gh:#2201).

The test's model (`tests/regression_tests/deplete_with_transport`, OpenMC
v0.16.0 `617d35a`), run as the test runs it (CoupledOperator, direct reaction
rates, Predictor, three 15-day steps) on the ENDF/B-VIII.0 HDF5 library.
Writes per step: k, every depletable atom count and reaction rate, and each
statepoint's material nuclide order and densities.

usage: LD_PRELOAD=<petir shim> OMP_NUM_THREADS=1 OPENMC_CROSS_SECTIONS=...
  python dump_reference.py <openmc tests directory>
"""
import importlib.util
import math
import sys
from pathlib import Path

import h5py
import openmc
import openmc.deplete
from openmc.data import JOULE_PER_EV

tests = Path(sys.argv[1])
# Loaded by path: the test package imports pytest.
spec = importlib.util.spec_from_file_location(
    "example_geometry", tests / "regression_tests/deplete_with_transport/example_geometry.py")
example = importlib.util.module_from_spec(spec)
spec.loader.exec_module(example)
generate_problem = example.generate_problem

geometry, lower_left, upper_right = generate_problem(2, 4)
settings = openmc.Settings()
settings.particles = 100
settings.batches = 10
settings.inactive = 0
settings.source = openmc.IndependentSource(space=openmc.stats.Box(lower_left, upper_right))
settings.seed = 1
settings.verbosity = 1
model = openmc.Model(geometry=geometry, settings=settings)
model.export_to_model_xml("initial_model.xml")

op = openmc.deplete.CoupledOperator(model, tests / "chain_simple.xml")
op.round_number = True
dt = [15.0 * 24 * 60 * 60] * 3
power = 2.337e15 * 4 * JOULE_PER_EV * 1e6
openmc.deplete.pool.USE_MULTIPROCESSING = False
openmc.deplete.PredictorIntegrator(op, dt, power).integrate(write_rates=True)

results = openmc.deplete.Results("depletion_results.h5")
for n, step in enumerate(results):
    print("K", n, repr(float(step.k[0])), repr(float(step.k[1])))
    for mat, i in step.index_mat.items():
        for nuc, j in step.index_nuc.items():
            print("ATOMS", n, mat, nuc, repr(float(step.data[i, j])))
        for nuc, j in step.rates.index_nuc.items():
            for rx, k in step.rates.index_rx.items():
                print("RATE", n, mat, nuc, rx.replace(" ", ""), repr(float(step.rates[i, j, k])))
    with h5py.File(f"openmc_simulation_n{n}.h5") as statepoint:
        print("SEED", n, int(statepoint["seed"][()]))
