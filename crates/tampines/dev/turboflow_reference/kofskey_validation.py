# SPDX-License-Identifier: AGPL-3.0-only
"""G5 data (gh:#2051): the Kofskey measurements and TurboFlow at the same points.

Reads the digitised measurements TurboFlow ships (MIT, (c) 2024 Anderson,
Agromayor, Haglind, Nord), which were taken from public NASA reports:

* one stage: Kofskey & Nusbaum (1972), NASA TN D-6967,
  `Kofskey1972_one_stage/experimental_data/experimental_data_kofskey1972_1stage_raw.xlsx`,
  sheets "Mass flow rate", "Torque", "Total-to-static efficiency", "alpha_out";
* two stage: the same report's two-stage configuration,
  `Kofskey1972_two_stage/experimental_data/experimental_data_kofskey1972_2stage_raw.xlsx`,
  sheet "scaled" (the equivalent quantities scaled to the test inlet, the
  sheet TurboFlow's own quantify_error.py uses).

Keeps the speed lines 70, 90, 100 and 110 % (TurboFlow's choice), one
operating point per distinct (pressure ratio, speed). Runs TurboFlow's
compute_performance at every point, each speed line in increasing pressure
ratio, and records its overall result and solver status.

Run from outside the clone, as generate.py:
    venv/bin/python -I kofskey_validation.py <TurboFlow clone at cd4b28b> <reference dir>
Writes <reference dir>/kofskey_validation.json.
"""
import copy
import json
import math
import os
import sys

SPEEDS = (70, 90, 100, 105, 110)


def main():
    repo, refdir = sys.argv[1], sys.argv[2]
    sys.path.insert(0, repo)
    import pandas as pd
    import turboflow as tf

    vc = os.path.join(repo, "validation_cases", "axial_turbine")
    configs = {
        "kofskey1972_1stage": {
            "yaml": os.path.join(vc, "Kofskey1972_one_stage", "kofskey1972_1stage.yaml"),
            "xlsx": os.path.join(vc, "Kofskey1972_one_stage", "experimental_data",
                                 "experimental_data_kofskey1972_1stage_raw.xlsx"),
            "source": "Kofskey & Nusbaum (1972), NASA TN D-6967, one-stage configuration; "
                      "digitised by the TurboFlow authors (MIT)",
        },
        "kofskey1972_2stage": {
            "yaml": os.path.join(vc, "Kofskey1972_two_stage", "Kofskey1972_2stage.yaml"),
            "xlsx": os.path.join(vc, "Kofskey1972_two_stage", "experimental_data",
                                 "experimental_data_kofskey1972_2stage_raw.xlsx"),
            "source": "Kofskey & Nusbaum (1972), NASA TN D-6967, two-stage configuration; "
                      "digitised by the TurboFlow authors (MIT), sheet 'scaled'",
        },
        "kofskey1974": {
            "yaml": os.path.join(vc, "Kofskey1974", "Kofskey1974.yaml"),
            "xlsx": os.path.join(vc, "Kofskey1974", "experimental_data",
                                 "experimental_data_Kofskey1974_raw.xlsx"),
            "source": "Kofskey et al. (1974), NASA TM X-2961 (E-7776); digitised by the "
                      "TurboFlow authors (MIT), sheet 'Interpolated pr_ts': equivalent mass "
                      "flow and torque converted to the test inlet and PR_ts interpolated",
        },
    }
    only = sys.argv[3:]  # optional subset of configurations
    out = {}
    path = os.path.join(refdir, "kofskey_validation.json")
    if only and os.path.exists(path):
        out = json.load(open(path))
    for name, c in configs.items():
        if only and name not in only:
            continue
        points = {}

        def add(pr, speed, key, value):
            if speed not in SPEEDS or value is None or (isinstance(value, float) and math.isnan(value)):
                return
            k = (round(float(pr), 12), int(speed))
            points.setdefault(k, {})[key] = float(value)

        if name == "kofskey1972_1stage":
            sheets = pd.read_excel(c["xlsx"], sheet_name=None)
            for _, r in sheets["Mass flow rate"].iterrows():
                add(r["PR"], r["omega"], "mass_flow", r["m"])
            for _, r in sheets["Torque"].iterrows():
                add(r["PR"], r["omega"], "torque", r["Torque"])
            for _, r in sheets["Total-to-static efficiency"].iterrows():
                add(r["PR"], r["omega"], "efficiency_ts", r["Efficiency_ts"])
            for _, r in sheets["alpha_out"].iterrows():
                add(r["PR"], r["omega"], "alpha_out", r["alpha_out"])
        elif name == "kofskey1974":
            df = pd.read_excel(c["xlsx"], sheet_name="Interpolated pr_ts")
            for _, r in df.iterrows():
                sp = r["speed_percent"]
                if r["mass_flow_rate"] > 0:
                    add(r["pressure_ratio_ts_interp"], sp, "mass_flow", r["mass_flow_rate"])
                if r["torque"] > 0:
                    add(r["pressure_ratio_ts_interp"], sp, "torque", r["torque"])
                # TurboFlow's run_kofskey1974.py runs every row at the
                # interpolated PR_ts; the angle rows have no measured PR_ts.
                add(r["pressure_ratio_ts_interp"], sp, "alpha_out", r["alpha"])
        else:
            df = pd.read_excel(c["xlsx"], sheet_name="scaled")
            for _, r in df.iterrows():
                for key, col in (("mass_flow", "mass_flow"), ("torque", "torque"), ("alpha_out", "alpha")):
                    v = r[col]
                    if col != "alpha" and not (v > 0):
                        continue
                    add(r["pressure_ratio_ts"], r["speed_percent"], key, v)

        cfg = tf.load_config(c["yaml"], print_summary=False)
        design = copy.deepcopy(cfg["operation_points"])
        if isinstance(design, list):
            design = design[0]
        keys = sorted(points.keys(), key=lambda k: (k[1], k[0]))
        ops = []
        for pr, speed in keys:
            op = copy.deepcopy(design)
            op["p_out"] = design["p0_in"] / pr
            op["omega"] = design["omega"] * speed / 100
            ops.append(op)
        solvers = tf.compute_performance(ops, cfg, export_results=False, stop_on_failure=False)
        rows = []
        for (pr, speed), op, solver in zip(keys, ops, solvers):
            tfres = {"success": False}
            if solver is not None:
                ov = solver.problem.results["overall"]
                tfres = {
                    "success": bool(solver.success),
                    "mass_flow_rate": float(ov["mass_flow_rate"].values[0]),
                    "torque": float(ov["torque"].values[0]),
                    "efficiency_ts": float(ov["efficiency_ts"].values[0]),
                    "exit_flow_angle": float(ov["exit_flow_angle"].values[0]),
                    # TurboFlow's scaled unknowns, so its root can be checked
                    # against the port's residual (G5, multiple roots).
                    "keys": list(solver.problem.keys),
                    "x": [float(v) for v in solver.x_final],
                }
            rows.append({
                "pr_ts": pr,
                "speed_percent": speed,
                "p_out": op["p_out"],
                "omega": op["omega"],
                "experiment": points[(pr, speed)],
                "turboflow": tfres,
            })
        out[name] = {
            "source": c["source"],
            "file": os.path.relpath(c["xlsx"], repo),
            "design_operation_point": design,
            "points": rows,
        }
    with open(path, "w") as f:
        json.dump(out, f, indent=1, sort_keys=True)


if __name__ == "__main__":
    main()
