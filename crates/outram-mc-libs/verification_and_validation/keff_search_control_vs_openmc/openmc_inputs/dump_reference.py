"""Reference for OpenMC's `deplete_with_keff_search_control` regression test
(gh:#2201), v0.16.0 `617d35a`, on the ENDF/B-VIII.0 HDF5 library.

The test's model and its three parametrisations, run as the test runs them.
Writes every search evaluation (parameter, active batches, k - 1, sigma), the
root of each step, each step's k and atoms, and the model the run tracked.

usage: LD_PRELOAD=<petir shim> OMP_NUM_THREADS=1 OPENMC_CROSS_SECTIONS=...
  python dump_reference.py <openmc tests directory> <translation|rotation|refuel>
"""
import importlib.util
import sys
import types
from pathlib import Path

import h5py
import openmc
import openmc.deplete

tests, case = Path(sys.argv[1]), sys.argv[2]
# Loaded by path, with the test package's pytest imports stubbed.
pytest = types.ModuleType("pytest")
pytest.fixture = lambda f=None, **k: f
pytest.mark = types.SimpleNamespace(parametrize=lambda *a, **k: (lambda f: f))
sys.modules["pytest"] = pytest
for name in ("tests", "tests.regression_tests"):
    sys.modules[name] = types.ModuleType(name)
sys.modules["tests.regression_tests"].config = {"update": False}
spec = importlib.util.spec_from_file_location(
    "t", tests / "regression_tests/deplete_with_keff_search_control/test.py")
test = importlib.util.module_from_spec(spec)
spec.loader.exec_module(test)

function, x0, x1, bracket = {
    "translation": (test.translate_cell, -11, -5, (-15, 0)),
    "rotation": (test.rotate_cell, -80, -50, (-90, 0)),
    "refuel": (test.set_u235_density, 2e-4, 1e-3, (1e-4, 2e-3)),
}[case]
model = test.model()
model.settings.verbosity = 1
model.export_to_model_xml("initial_model.xml")

search = openmc.Model.keff_search


def spy(self, *args, **kwargs):
    result = search(self, *args, **kwargs)
    for x, f, s, g in zip(result.parameters, result.means, result.stdevs, result.batches):
        print("EVAL", float(x).hex(), int(g), float(f).hex(), float(s).hex())
    print("ROOT", float(result.root).hex(), flush=True)
    return result


openmc.Model.keff_search = spy
op = openmc.deplete.CoupledOperator(model, tests / "chain_simple.xml")
# The operator's own copy of the densities: what it writes into the materials
# for nuclides the chain does not burn (not the C++ library's, by a few ulp).
for mat in op.number.materials:
    for nuc in op.number.nuclides:
        print("NUMBER", mat, nuc, float(1.0e-24 * op.number.get_atom_density(mat, nuc)).hex())
integrator = openmc.deplete.PredictorIntegrator(op, [1], 174.0, timestep_units="d")
integrator.add_keff_search_control(
    function=function, x0=x0, x1=x1, bracket=bracket, output=False,
    k_tol=0.1, sigma_final=5e-2)
integrator.integrate()

results = openmc.deplete.Results("depletion_results.h5")
for n, step in enumerate(results):
    print("K", n, float(step.k[0]).hex(), float(step.k[1]).hex())
    for mat, i in step.index_mat.items():
        for nuc, j in step.index_nuc.items():
            print("ATOMS", n, mat, nuc, repr(float(step.data[i, j])))
with h5py.File("summary.h5") as summary:
    for name, group in summary["materials"].items():
        for nuc, density in zip(group["nuclides"][()], group["nuclide_densities"][()]):
            print("DENSITY", name.split()[1], nuc.decode(), float(density).hex())
