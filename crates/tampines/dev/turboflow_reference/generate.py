# SPDX-License-Identifier: AGPL-3.0-only
# Copyright (C) 2026 OUTRAM PARK contributors
"""Reference generator for the TurboFlow mean-line port (gh:#2043, #2044).

Runs TurboFlow UNMODIFIED, from a clone outside this repository, and writes
JSON reference files that `tampines::turbomachinery::meanline_axial`'s tests
read. Nothing from TurboFlow is copied into the output except numbers it
computes and the inputs it was given.

Usage (paths are arguments; run it from outside the clone):

    python -I generate.py <TurboFlow clone at cd4b28b> <output dir>

Pinned upstream: turbo-sim/TurboFlow at cd4b28b (2026-11-05), MIT licence,
(c) 2024 Lasse Borg Anderson, Roberto Agromayor, Fredrik Haglind, Lars Nord.
The environment used is recorded in every output file.
"""
import copy
import json
import os
import platform
import subprocess
import sys

PINNED_COMMIT = "cd4b28b"


def main():
    repo, out_dir = sys.argv[1], sys.argv[2]
    head = subprocess.run(["git", "-C", repo, "rev-parse", "--short=7", "HEAD"],
                          capture_output=True, text=True).stdout.strip()
    if head != PINNED_COMMIT:
        sys.exit(f"TurboFlow clone is at {head}, expected {PINNED_COMMIT}")
    sys.path.insert(0, repo)
    import numpy as np
    import scipy
    import CoolProp.CoolProp as CP
    import turboflow as tf
    from turboflow.axial_turbine import performance_analysis as pa
    from turboflow.axial_turbine import geometry_model as geom

    env = {
        "turboflow_commit": head,
        "python": platform.python_version(),
        "numpy": np.__version__,
        "scipy": scipy.__version__,
        "coolprop": CP.get_global_param_string("version"),
        "coolprop_git": CP.get_global_param_string("gitrevision"),
        "platform": platform.platform(),
    }
    os.makedirs(out_dir, exist_ok=True)
    vc = os.path.join(repo, "validation_cases", "axial_turbine")
    configs = {
        "kofskey1972_1stage": os.path.join(vc, "Kofskey1972_one_stage", "kofskey1972_1stage.yaml"),
        "kofskey1972_2stage": os.path.join(vc, "Kofskey1972_two_stage", "Kofskey1972_2stage.yaml"),
        "kofskey1974": os.path.join(vc, "Kofskey1974", "Kofskey1974.yaml"),
    }

    def clean(v):
        """JSON-safe copy: numpy to lists, NaN to None, text dropped where numeric is expected."""
        if hasattr(v, "columns") and hasattr(v, "dtypes"):  # a pandas DataFrame
            return table(v)
        if hasattr(v, "to_dict") and hasattr(v, "index"):  # a pandas Series
            return clean(v.to_dict())
        if isinstance(v, dict):
            return {str(k): clean(x) for k, x in v.items()}
        if isinstance(v, (list, tuple)):
            return [clean(x) for x in v]
        if isinstance(v, np.ndarray):
            return [clean(x) for x in v.tolist()]
        if isinstance(v, (np.floating, float)):
            f = float(v)
            return None if f != f else f
        if isinstance(v, (np.integer,)):
            return int(v)
        if isinstance(v, (np.bool_,)):
            return bool(v)
        return v

    def table(df):
        """Numeric columns of a results table; text columns (fluid name) dropped."""
        import pandas as pd
        out = {}
        for c in df.columns:
            col = pd.to_numeric(df[c], errors="coerce")
            if col.notna().any() or df[c].isna().all():
                out[c] = clean(col.to_numpy(dtype=float))
        return out

    def dump(name, payload):
        payload["environment"] = env
        with open(os.path.join(out_dir, name + ".json"), "w") as f:
            json.dump(clean(payload), f, indent=1, sort_keys=True)
        print("wrote", name)

    # 1. Geometry, every configuration (gh:#2045).
    for key, path in configs.items():
        cfg = tf.load_config(path, print_summary=False)
        g = cfg["geometry"]
        geom.validate_turbine_geometry(g)
        dump(f"geometry_{key}", {"input": g, "full": geom.calculate_full_geometry(g)})

    # 2. Converged operation points, plus the residual at the initial guess.
    def run(case, cfg_path, op_over=None, sim_over=None):
        cfg = tf.load_config(cfg_path, print_summary=False)
        op = copy.deepcopy(cfg["operation_points"])
        if isinstance(op, list):
            op = op[0]
        if op_over:
            op.update(op_over)
        sim = copy.deepcopy(cfg["simulation_options"])
        if sim_over:
            for k, v in sim_over.items():
                if isinstance(v, dict):
                    sim[k].update(v)
                else:
                    sim[k] = v
        pac = cfg["performance_analysis"]
        solver, results = pa.compute_single_operation_point(
            copy.deepcopy(op), pac["initial_guess"], cfg["geometry"], sim, pac["solver_options"])
        problem = solver.problem
        x = np.array(solver.x_final)
        resid_at_root = problem.residual(x)
        root = {
            "plane": table(problem.results["plane"]),
            "cascade": table(problem.results["cascade"]),
            "stage": clean(problem.results["stage"]),
            "overall": clean(problem.results["overall"]),
            "residuals": clean(problem.results["residuals"]),
        }
        # The residual away from the root: the solution scaled by 0.97 on every unknown.
        x_off = x * 0.97
        resid_off = problem.residual(x_off)
        off = {
            "x": clean(x_off),
            "residual": clean(resid_off),
            "plane": table(problem.results["plane"]),
            "cascade": table(problem.results["cascade"]),
        }
        dump(f"point_{case}", {
            "operation_point": op,
            "simulation_options": sim,
            "boundary_conditions": problem.boundary_conditions,
            "reference_values": problem.reference_values,
            "geometry_input": cfg["geometry"],
            "keys": list(problem.keys),
            "x": clean(x),
            "residual": clean(resid_at_root),
            "success": bool(solver.success),
            "function_evaluations": int(solver.func_count),
            "root": root,
            "off_root": off,
        })

    k1 = configs["kofskey1972_1stage"]
    # Design point and a pressure-ratio sweep at nominal speed (subsonic to choked).
    run("k1_design", k1)
    for pr in (1.6, 3.0, 4.5):
        run(f"k1_pr{pr}", k1, {"p_out": 13.8e4 / pr})
    # Model coverage at the design point.
    for loss in ("kacker_okapuu", "moustapha"):
        run(f"k1_loss_{loss}", k1, None, {"loss_model": {"model": loss}})
    for dev in ("ainley_mathieson", "zero_deviation"):
        run(f"k1_dev_{dev}", k1, None, {"deviation_model": dev})
    for chk in tf.axial_turbine.CHOKING_CRITERIONS:
        run(f"k1_choke_{chk}", k1, None, {"choking_criterion": chk})
    run("k2_design", configs["kofskey1972_2stage"])
    run("k74_design", configs["kofskey1974"])
    # Steam on the one-stage geometry: code-to-code only (no measurement held).
    run("k1_steam", k1, {"fluid_name": "water", "T0_in": 573.15, "p0_in": 10.0e5,
                         "p_out": 10.0e5 / 2.0, "omega": 1627.0})


if __name__ == "__main__":
    main()
