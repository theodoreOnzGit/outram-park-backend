# SPDX-License-Identifier: AGPL-3.0-only
"""Whole-library ACE to HDF5 comparison against OpenMC (gh:#2248).

For each ENDF tape: NJOY2016 makes an ACE table (OpenMC's `make_ace` /
`make_ace_thermal`; 293.6 K for neutrons, the first tabulated temperature
for thermal tapes), OpenMC and this crate each convert
that one table to HDF5, and `compare.py` compares the two files. Everything
made for a tape is in its own temporary folder and is removed with it.

usage (needs openmc 617d35a, h5py, and `njoy` on PATH):
    python -I library_sweep.py <neutron dir> <thermal dir> <ace_to_hdf5 binary> \
        <results.jsonl> [jobs] [--only NAME ...]

`OUTRAM_SWEEP_SHARD=i/n` in the environment takes every n-th tape starting at
i (0-based), to split the library over n machines.
Tapes already in <results.jsonl> are skipped, so an interrupted run resumes.
Downloaded tapes are data only; nothing is run from their folders.
"""
import glob
import hashlib
import json
import os
import subprocess
import sys
import tempfile
import traceback
from io import StringIO
from pathlib import Path
from multiprocessing import Pool

HERE = os.path.dirname(os.path.abspath(__file__))

# Thermal tape -> the neutron tape of the atom that scatters.
SCATTERER = {
    "Al": "n-013_Al_027", "Be": "n-004_Be_009", "C": "n-006_C_012",
    "D": "n-001_H_002", "H": "n-001_H_001", "Fe": "n-026_Fe_056",
    "O": "n-008_O_016", "Si": "n-014_Si_028", "SiO2": "n-014_Si_028",
    "U": "n-092_U_238", "Y": "n-039_Y_089", "Zr": "n-040_Zr_090",
    "N": "n-007_N_014", "graphite": "n-006_C_012",
    "reactor-graphite": "n-006_C_012", "ortho-D": "n-001_H_002",
    "para-D": "n-001_H_002", "ortho-H": "n-001_H_001",
    "para-H": "n-001_H_001", "s-CH4": "n-001_H_001", "l-CH4": "n-001_H_001",
    "benzene": "n-001_H_001",
}


def scatterer(stem):
    name = stem[len("tsl-"):]
    # some tapes are named by the scattering nuclide itself (tsl-013_Al_027)
    if name[:3].isdigit():
        return "n-" + name
    if name == "crystalline-graphite":
        return SCATTERER["graphite"]
    for key in sorted(SCATTERER, key=len, reverse=True):
        if name == key or name.startswith(key + "in") or name.startswith(key + "-"):
            return SCATTERER[key]
    return SCATTERER.get(name.split("in")[0].split("-")[0])


def first_temperature(tape):
    """The lowest tabulated temperature of a thermal tape's MF=7/MT=4, K."""
    from openmc.data import endf
    section = StringIO(endf.Evaluation(tape).section[7, 4])
    endf.get_head_record(section)
    endf.get_list_record(section)
    endf.get_tab2_record(section)
    return endf.get_tab1_record(section)[0][0]


def first_line(error):
    lines = [x for x in str(error).strip().splitlines() if x.strip()]
    return (lines[-1] if lines else type(error).__name__)[:300]


def one(job):
    kind, tape, neutron_dir, binary = job
    import openmc.data
    stem = os.path.basename(tape)[:-len(".endf")]
    result = {"tape": stem, "kind": kind}
    stage = "njoy"
    try:
        with tempfile.TemporaryDirectory() as tmp:
            out = os.path.join(tmp, "njoy")
            os.mkdir(out)
            ace = os.path.join(out, "ace")
            if kind == "neutron":
                openmc.data.njoy.make_ace(
                    tape, temperatures=[293.6], output_dir=Path(out))
            else:
                base = scatterer(stem)
                if base is None:
                    raise ValueError("no neutron tape chosen for " + stem)
                openmc.data.njoy.make_ace_thermal(
                    os.path.join(neutron_dir, base + ".endf"), tape,
                    temperatures=[first_temperature(tape)], output_dir=out)
            table = os.path.join(tmp, stem + ".ace")
            os.rename(ace, table)
            with open(table, "rb") as f:
                result["ace_sha256"] = hashlib.sha256(f.read()).hexdigest()
            stage = "openmc"
            theirs = os.path.join(tmp, "openmc.h5")
            cls = (openmc.data.IncidentNeutron if kind == "neutron"
                   else openmc.data.ThermalScattering)
            cls.from_ace(table).export_to_hdf5(theirs, "w")
            stage = "njoy-fork"
            flags = ["--thermal"] if kind == "thermal" else []
            run = subprocess.run([binary, tmp, *flags, table],
                                 capture_output=True, text=True, timeout=1800)
            if run.returncode != 0:
                raise RuntimeError(run.stderr or f"exit {run.returncode}")
            stage = "compare"
            cmp = subprocess.run(
                [sys.executable, "-I", os.path.join(HERE, "compare.py"),
                 theirs, os.path.join(tmp, stem + ".h5")],
                capture_output=True, text=True, timeout=1800)
            tail = cmp.stdout.strip().splitlines()
            if not tail or "items in OpenMC's file" not in tail[-1]:
                raise RuntimeError(cmp.stderr or "compare gave no summary")
            words = tail[-1].split()
            result["items"] = int(words[0])
            result["differ"] = int(words[-2])
            if result["differ"]:
                result["first"] = tail[:6]
            result["status"] = "identical" if cmp.returncode == 0 else "differs"
    except Exception as error:
        result["status"] = "failed at " + stage
        result["message"] = first_line(error)
        result["trace"] = traceback.format_exc()[-800:]
    return result


def main():
    neutron_dir, thermal_dir, binary, results = sys.argv[1:5]
    rest = sys.argv[5:]
    only = rest[rest.index("--only") + 1:] if "--only" in rest else []
    jobs = int(rest[0]) if rest and rest[0] != "--only" else 1
    done = set()
    if os.path.exists(results):
        with open(results) as f:
            done = {json.loads(x)["tape"] for x in f if x.strip()}
    work = [("neutron", t) for t in sorted(glob.glob(os.path.join(neutron_dir, "*.endf")))]
    work += [("thermal", t) for t in sorted(glob.glob(os.path.join(thermal_dir, "*.endf")))]
    shard, shards = map(int, os.environ.get("OUTRAM_SWEEP_SHARD", "0/1").split("/"))
    work = work[shard::shards]
    work = [(k, t, neutron_dir, os.path.abspath(binary)) for k, t in work
            if os.path.basename(t)[:-5] not in done
            and (not only or os.path.basename(t)[:-5] in only)]
    with Pool(jobs, maxtasksperchild=4) as pool, open(results, "a") as f:
        for r in pool.imap_unordered(one, work):
            f.write(json.dumps(r) + "\n")
            f.flush()


if __name__ == "__main__":
    main()
