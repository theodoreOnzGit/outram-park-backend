# SPDX-License-Identifier: AGPL-3.0-only
"""Re-converge each reference root with TurboFlow itself (gh:#2050, G4).

generate.py records TurboFlow's root after one `hybr` pass from its random
Latin-hypercube start. On the critical-mass-flow cases that pass stops up to
1.4e-6 short (PLAN.md, G4 amendment). This restarts TurboFlow's own solver,
with the simulation's default solver options (hybr, tolerance 1e-6), from
the stored root, and adds the result to each point file as
`root_reconverged` = {x, overall, max_abs_residual, success}. Nothing else in
the file changes.

Run from outside the clone, as generate.py:
    venv/bin/python -I reconverge_roots.py <TurboFlow clone at cd4b28b> <reference dir>
"""
import copy
import glob
import json
import os
import sys


def main():
    repo, refdir = sys.argv[1], sys.argv[2]
    sys.path.insert(0, repo)
    import numpy as np
    from turboflow.axial_turbine import performance_analysis as pa

    solver_options = {"method": "hybr", "tolerance": 1e-6, "max_iterations": 100,
                      "derivative_method": "2-point", "derivative_abs_step": 1e-6,
                      "plot_convergence": False}
    for path in sorted(glob.glob(os.path.join(refdir, "point_*.json"))):
        d = json.load(open(path))
        g = {k: np.array(v) for k, v in d["geometry_input"].items()}
        prob = pa.CascadesNonlinearSystemProblem(copy.deepcopy(g), copy.deepcopy(d["simulation_options"]))
        prob.update_boundary_conditions(copy.deepcopy(d["operation_point"]))
        start = prob.scale_values(dict(zip(d["keys"], d["x"])), to_normalized=False)
        solver, res = pa.compute_single_operation_point(
            copy.deepcopy(d["operation_point"]), start, copy.deepcopy(g),
            copy.deepcopy(d["simulation_options"]), copy.deepcopy(solver_options))
        x = np.array(solver.x_final)
        r = solver.problem.residual(x)
        ov = solver.problem.results["overall"]
        d["root_reconverged"] = {
            "keys": list(solver.problem.keys),
            "x": [float(v) for v in x],
            "overall": {k: float(ov[k].values[0]) for k in ov.columns},
            "max_abs_residual": float(np.max(np.abs(r))),
            "success": bool(solver.success),
        }
        with open(path, "w") as f:
            json.dump(d, f, indent=1, sort_keys=True)
        print(os.path.basename(path), solver.success, float(np.max(np.abs(r))))


if __name__ == "__main__":
    main()
