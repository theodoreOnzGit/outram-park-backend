# SPDX-License-Identifier: AGPL-3.0-only
"""TurboFlow's own noise floor at the reference points (gh:#2050, gate G3).

For each reference point, evaluates TurboFlow's residual system at the
reference unknowns x (root and off-root) and at x * (1 + k 1e-12), k = 1..5:
a change far below anything physical, but large enough to change the path of
CoolProp's flash iterations. (A first probe at 1e-14 under-sampled: the flash
takes the same iterations, so its closure error barely moves; on k74_design
off-root it gave 5.8e-8 for L*_1 where 1e-12 gives 2.3e-6. README, G3.) The largest change of each residual,
each cascade's dh_s and each overall quantity is TurboFlow's own noise floor
there: how precisely upstream itself determines that number (CoolProp's flash
closure, amplified by cancellation and finite differences).

Run from outside the clone, as generate.py:
    venv/bin/python -I noise_floor.py <TurboFlow clone at cd4b28b> <reference dir>
Writes <reference dir>/noise_floor.json.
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

    out = {}
    for path in sorted(glob.glob(os.path.join(refdir, "point_*.json"))):
        case = os.path.basename(path)[len("point_"):-len(".json")]
        d = json.load(open(path))
        g = {k: np.array(v) for k, v in d["geometry_input"].items()}
        prob = pa.CascadesNonlinearSystemProblem(g, copy.deepcopy(d["simulation_options"]))
        prob.update_boundary_conditions(copy.deepcopy(d["operation_point"]))
        prob.keys = d["keys"]
        out[case] = {}
        for label, xx in (("root", d["x"]), ("off_root", d["off_root"]["x"])):
            x = np.array(xx)

            def snapshot(xv):
                r = prob.residual(xv)
                res = prob.results
                q = {f"residual.{n}": float(v) for n, v in zip(res["residuals"].keys(), r)}
                for i, v in enumerate(res["cascade"]["dh_s"].values):
                    q[f"cascade.dh_s[{i}]"] = float(v)
                for k in res["overall"].columns:
                    q[f"overall.{k}"] = float(res["overall"][k].values[0])
                return q

            base = snapshot(x)
            spread = {k: 0.0 for k in base}
            for k in range(1, 6):
                q = snapshot(x * (1 + k * 1e-12))
                for n in base:
                    spread[n] = max(spread[n], abs(q[n] - base[n]))
            out[case][label] = spread
    with open(os.path.join(refdir, "noise_floor.json"), "w") as f:
        json.dump(out, f, indent=1, sort_keys=True)


if __name__ == "__main__":
    main()
