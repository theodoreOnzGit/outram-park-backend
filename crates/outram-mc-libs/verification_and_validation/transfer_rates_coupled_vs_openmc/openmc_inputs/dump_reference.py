"""Reference for OpenMC's `deplete_with_transfer_rates` regression test
(gh:#2201), v0.16.0 `617d35a`, on the ENDF/B-VIII.0 HDF5 library.

All twelve parametrisations, run as the test runs them. Each writes the
operator's initial atoms, each step's k, atoms and reaction rates.

usage: LD_PRELOAD=<petir shim> OMP_NUM_THREADS=1 OPENMC_CROSS_SECTIONS=...
  python dump_reference.py <openmc tests directory> <case>
"""
import importlib.util
import sys
import types
from pathlib import Path

import openmc
import openmc.deplete

tests, case = Path(sys.argv[1]), sys.argv[2]
pytest = types.ModuleType("pytest")
pytest.fixture = lambda f=None, **k: f
pytest.mark = types.SimpleNamespace(parametrize=lambda *a, **k: (lambda f: f))
sys.modules["pytest"] = pytest
for name in ("tests", "tests.regression_tests"):
    sys.modules[name] = types.ModuleType(name)
r = sys.modules["tests.regression_tests"]
r.config = {"update": False}
r.assert_atoms_equal = r.assert_reaction_rates_equal = None
spec = importlib.util.spec_from_file_location(
    "t", tests / "regression_tests/deplete_with_transfer_rates/test.py")
test = importlib.util.module_from_spec(spec)
spec.loader.exec_module(test)

# name: (transfer rate, destination, power, external source rate, U235 rate)
CASES = {
    "no_depletion_only_removal": (1e-5, None, 0.0),
    "no_depletion_only_feed": (-1e-5, None, 0.0),
    "depletion_with_removal": (1e-5, None, 174.0),
    "depletion_with_feed": (-1e-5, None, 174.0),
    "no_depletion_with_transfer": (-1e-5, "w", 0.0),
    "depletion_with_transfer": (1e-5, "w", 174.0),
    "depletion_with_redox": (0.0, None, 174.0),
    "depletion_with_removal_and_redox": (1e-5, None, 174.0),
    "depletion_with_transfer_and_redox": (1e-5, "w", 174.0),
    "no_depletion_with_ext_source": (0.0, None, 0.0),
    "depletion_with_ext_source": (0.0, None, 174.0),
    "depletion_with_ext_source_and_transfer": (0.0, None, 174.0),
}
rate, dest, power = CASES[case]
model = test.model()
model.settings.verbosity = 1
model.export_to_model_xml("initial_model.xml")
op = openmc.deplete.CoupledOperator(model, tests / "chain_simple.xml")
op.round_number = True
for mat in op.number.materials:
    print("VOLUME", mat, float(op.number.volume[op.number.index_mat[mat]]).hex())
    for nuc in op.number.nuclides:
        print("NUMBER", mat, nuc, float(op.number[mat, nuc]).hex())
integrator = openmc.deplete.PredictorIntegrator(op, [1], power, timestep_units="d")
if rate != 0.0:
    integrator.add_transfer_rate("f", ["Xe"], rate, destination_material=dest)
if "redox" in case.split("_"):
    integrator.add_redox("f", {"Gd157": 1}, {"I": -1, "Xe": 0, "Cs": 1, "Gd": 3, "U": 4})
if "ext_source" in case:
    integrator.add_external_source_rate("f", {"U": 1}, 1e-1)
    for nuclide in ("U234", "U235", "U238"):
        print("MASS", nuclide, float(openmc.data.atomic_mass(nuclide)).hex())
if case.endswith("source_and_transfer"):
    integrator.add_transfer_rate("f", ["U235"], 1e-1, destination_material="w")
integrator.integrate(write_rates=True)

results = openmc.deplete.Results("depletion_results.h5")
for n, step in enumerate(results):
    print("K", n, float(step.k[0]).hex())
    for mat, i in step.index_mat.items():
        for nuc, j in step.index_nuc.items():
            print("ATOMS", n, mat, nuc, float(step.data[i, j]).hex())
    for mat, i in step.rates.index_mat.items():
        for nuc, j in step.rates.index_nuc.items():
            for rx, k in step.rates.index_rx.items():
                print("RATE", n, mat, nuc, rx.replace(",", ";"), float(step.rates[i, j, k]).hex())
