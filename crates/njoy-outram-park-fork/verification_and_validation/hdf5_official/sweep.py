# SPDX-License-Identifier: AGPL-3.0-only
"""OpenMC's official ENDF/B-VIII.0 HDF5 library against this port (gh:#2251).

Three files per nuclide and temperature, compared item by item (groups,
datasets, attributes, dtypes, shapes, bytes):

  A  the official file from OpenMC's `endfb-viii.0-hdf5.tar.xz`;
  B  OpenMC's `IncidentNeutron.from_njoy` / `ThermalScattering.from_njoy` with
     NJOY2016.80 on the official temperatures (the cross-check the issue asks
     for, so a difference from A can be told apart from a port difference);
  C  the port: for each temperature T, the deck OpenMC writes for [T] run by
     `njoy-deck --njoy2016.80-izap`, and that ACE table converted by the
     crate's `ace_to_hdf5` example.

Nothing in the port is changed to make them agree. C holds one temperature per
file, so its items for "<T>K" come from the run at T, and items with no
temperature come from the first temperature, as `from_ace(lib.tables[0])` does.

Classes of an item of A:
  identical       A == B == C
  upstream_drift  C == B != A   (official library made by other code versions)
  port            B == A != C   (the port differs from both)
  port_missing    in A and B, absent from C
  mixed           A, B and C all differ
  drift_missing   C absent and B != A, or B lacks the item

usage (openmc 617d35a, h5py, and `njoy` on PATH):
  python -I sweep.py <official dir> <neutron ENDF dir> <thermal ENDF dir> \
      <njoy-deck> <ace_to_hdf5> <results.jsonl> [--jobs N] [--only NAME ...]
`<official dir>` is the extracted `endfb-viii.0-hdf5/`; with
OUTRAM_SWEEP_SHARD=i/n every n-th official file from i is taken. With
OUTRAM_SWEEP_DIVIDE=1 both B and C take `divide_incoherent_elastic=True`, the
setting some official thermal files were made with (c_H_in_CH2 matches it;
c_H_in_CH4_solid matches False, 2027-01-02).
"""
import argparse
import importlib.util
import json
import os
import re
import shutil
import subprocess
import tempfile
import traceback
from multiprocessing import Pool
from pathlib import Path

import h5py
import numpy as np

HERE = Path(__file__).resolve().parent


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


compare = None
ace = None
DIVIDE = os.environ.get("OUTRAM_SWEEP_DIVIDE") == "1"


def helpers():
    global compare, ace
    if ace is None:
        ace = load("ace_sweep", HERE.parent / "ace_library_parity" / "ace_sweep.py")
        source = (HERE.parent / "hdf5_from_ace" / "compare.py").read_text()
        # compare.py runs on its arguments when imported; take its functions.
        namespace = {}
        exec(source.split("\na, b = walk(")[0], namespace)
        compare = namespace
    return compare, ace


# ── which ENDF tape makes which official file ───────────────────────────────

def neutron_tapes(directory):
    import openmc.data
    out = {}
    for tape in sorted(Path(directory).glob("n-*.endf")):
        out[openmc.data.endf.Evaluation(str(tape)).gnds_name] = tape
    return out


# The official thermal file for each ENDF/B-VIII.0 thermal tape (`tsl-<stem>`).
THERMAL = {
    "013_Al_027": "c_Al27", "026_Fe_056": "c_Fe56", "Be-metal": "c_Be",
    "BeinBeO": "c_Be_in_BeO", "CinSiC": "c_C_in_SiC", "DinD2O": "c_D_in_D2O",
    "HinC5O2H8": "c_H_in_C5O2H8", "HinCH2": "c_H_in_CH2", "HinH2O": "c_H_in_H2O",
    "HinIceIh": "c_H_in_H2O_solid", "HinYH2": "c_H_in_YH2", "HinZrH": "c_H_in_ZrH",
    "NinUN": "c_N_in_UN", "OinBeO": "c_O_in_BeO", "OinD2O": "c_O_in_D2O",
    "OinIceIh": "c_O_in_H2O_solid", "OinUO2": "c_O_in_UO2",
    "SiO2-alpha": "c_SiO2_alpha", "SiO2-beta": "c_SiO2_beta", "SiinSiC": "c_Si_in_SiC",
    "UinUN": "c_U_in_UN", "UinUO2": "c_U_in_UO2", "YinYH2": "c_Y_in_YH2",
    "ZrinZrH": "c_Zr_in_ZrH", "benzene": "c_C6H6", "crystalline-graphite": "c_Graphite",
    "l-CH4": "c_H_in_CH4_liquid", "ortho-D": "c_ortho_D", "ortho-H": "c_ortho_H",
    "para-D": "c_para_D", "para-H": "c_para_H", "reactor-graphite-10P": "c_Graphite_10p",
    "reactor-graphite-30P": "c_Graphite_30p", "s-CH4": "c_H_in_CH4_solid",
}


def thermal_tapes(directory):
    out = {}
    for tape in sorted(Path(directory).glob("tsl-*.endf")):
        name = THERMAL.get(tape.stem[len("tsl-"):])
        if name:
            out[name] = tape
    return out


def temperatures(official):
    """The temperatures of the official file, K, as its `kTs` group names them."""
    with h5py.File(official) as f:
        group = f[list(f)[0]]
        labels = sorted(group["kTs"], key=lambda s: float(s[:-1]))
        exact = {s: float(group["kTs"][s][()]) / 8.617333262e-5 for s in labels}
    return labels, exact


def requested(label, exact):
    """The temperature to ask for: the official file's own kT, to 0.1 K (the
    group "294K" was made at 293.6 K)."""
    return round(exact[label], 1)


# ── the port at one temperature ─────────────────────────────────────────────

def port_deck(kind, tape, neutron_dir, temperature):
    """OpenMC's deck for one temperature, its input tapes and ACE unit."""
    import openmc.data
    _, sweep = helpers()
    captured = {}

    def fake(commands, tapein, tapeout, input_filename=None, **kwargs):
        captured.update(deck=commands, tapein=tapein, tapeout=tapeout)
        raise sweep.Captured

    real = openmc.data.njoy.run
    openmc.data.njoy.run = fake
    try:
        if kind == "neutron":
            openmc.data.njoy.make_ace(str(tape), temperatures=[temperature], output_dir=Path("."))
        else:
            thermal = sweep.thermal_helpers()
            base = thermal.scatterer(Path(tape).stem)
            if base is None:
                raise ValueError("no neutron tape chosen")
            openmc.data.njoy.make_ace_thermal(
                os.path.join(neutron_dir, base + ".endf"), str(tape),
                temperatures=[temperature], output_dir=".")
    except sweep.Captured:
        pass
    finally:
        openmc.data.njoy.run = real
    unit = next(n for n, p in captured["tapeout"].items() if Path(p).name.startswith("ace"))
    return captured["deck"], captured["tapein"], unit


def add_metastable_zaid(table, tape):
    """`make_ace`'s own edit after NJOY has run (openmc/data/njoy.py): a
    metastable target gets 400 added to its ZAID. The captured deck does not
    carry it, and without it the port's file is named as the ground state."""
    import openmc.data

    if openmc.data.endf.Evaluation(str(tape)).target["isomeric_state"] > 0:
        text = table.read_text()
        digit = int(text[3])
        if digit <= 2:
            table.write_text(text[:3] + str(digit + 4) + text[4:])


def port_file(kind, tape, neutron_dir, temperature, binaries, work):
    deck, tapein, unit = port_deck(kind, tape, neutron_dir, temperature)
    folder = work / f"port-{temperature}"
    folder.mkdir()
    for number, source in tapein.items():
        shutil.copy(source, folder / f"tape{number}")
    (folder / "deck").write_text(deck)
    _, sweep = helpers()
    code, _, text = sweep.run([binaries[0], "--njoy2016.80-izap", "deck", "."], folder)
    table = folder / f"tape{unit}"
    if code != 0 or not table.exists() or table.stat().st_size == 0:
        raise RuntimeError(f"njoy-deck exit {code}: {sweep.last_lines(text)}")
    named = folder / "table.ace"
    table.rename(named)
    if kind == "neutron":
        add_metastable_zaid(named, tape)
    if kind == "neutron":
        # What `from_njoy` reads beside the ACE table (gh:#2253). OpenMC's
        # deck runs HEATR twice, the local-deposition run first.
        local, heatr = (abs(int(m)) for m in re.findall(
            r"^heatr\b[^\n]*\n\s*-?\d+\s+-?\d+\s+(-?\d+)", deck, re.M))
        extra = ["--njoy"] + [str(folder / f"tape{n}") for n in (20, 21, heatr, local)]
    else:
        # `ThermalScattering.from_njoy` (gh:#2254).
        extra = (["--divide-incoherent-elastic"] if DIVIDE else []) + ["--thermal", "--endf", str(tape)]
    command = [binaries[1], str(folder)] + extra + [str(named)]
    code, _, text = sweep.run(command, folder)
    if code != 0:
        raise RuntimeError(f"ace_to_hdf5 exit {code}: {sweep.last_lines(text)}")
    return folder / "table.h5"


# ── comparison ──────────────────────────────────────────────────────────────

TEMPERATURE = re.compile(r"(?<![0-9A-Za-z_])([0-9]+K)(?![0-9A-Za-z])")


def items(path):
    """Every item of a file, keyed without its root nuclide group's name."""
    walk = helpers()[0]["walk"]
    with h5py.File(path) as f:
        root = list(f)[0]
    out = {}
    for key, value in walk(path).items():
        if key == root or key.startswith((root + " ", root + "/")):
            key = "$" + key[len(root):]
        out[key] = value
    return out, root


def pattern(key):
    return TEMPERATURE.sub("T", key)


def relative(x, y):
    """The largest relative difference of two described values, if numeric."""
    if not (isinstance(x, tuple) and isinstance(y, tuple)) or x[:2] != y[:2] or x[0] == "bytes":
        return None
    dtype = np.dtype(x[0])
    if dtype.fields or dtype.kind not in "fiu":
        return None
    a = np.frombuffer(x[2], dtype).astype(float)
    b = np.frombuffer(y[2], dtype).astype(float)
    scale = np.maximum(np.abs(a), np.abs(b))
    d = np.divide(np.abs(a - b), scale, out=np.zeros_like(a), where=scale > 0)
    return float(d.max()) if d.size else 0.0


def classify(official, reference, port):
    counts, patterns = {}, {}
    for key, a in official.items():
        b, c = reference.get(key), port.get(key)
        if c is None:
            kind = "port_missing" if b == a else "drift_missing"
        elif a == b == c:
            kind = "identical"
        elif b == c:
            kind = "upstream_drift"
        elif a == b:
            kind = "port"
        elif a == c:
            kind = "reference_only"
        else:
            kind = "mixed"
        counts[kind] = counts.get(kind, 0) + 1
        if kind != "identical":
            entry = patterns.setdefault(f"{kind} {pattern(key)}", {"n": 0, "official_vs_ref": 0.0, "ref_vs_port": 0.0, "shape": 0})
            entry["n"] += 1
            for name, x, y in (("official_vs_ref", a, b), ("ref_vs_port", b, c)):
                if x is not None and y is not None and x != y:
                    r = relative(x, y)
                    if r is None:
                        entry["shape"] += 1
                    else:
                        entry[name] = max(entry[name], r)
    extra = sorted(pattern(k) for k in set(port) - set(official))
    return counts, patterns, extra[:20], len(extra)


def reference_file(kind, tape, neutron_dir, temps, work):
    import openmc.data
    if kind == "neutron":
        data = openmc.data.IncidentNeutron.from_njoy(str(tape), temperatures=temps)
    else:
        base = helpers()[1].thermal_helpers().scatterer(Path(tape).stem)
        data = openmc.data.ThermalScattering.from_njoy(
            os.path.join(neutron_dir, base + ".endf"), str(tape), temperatures=temps,
            divide_incoherent_elastic=DIVIDE)
    out = work / "reference.h5"
    data.export_to_hdf5(out, "w")
    return out


def one(job):
    kind, official, tape, neutron_dir, binaries = job
    name = Path(official).stem
    result = {"name": name, "kind": kind, "tape": None if tape is None else Path(tape).stem}
    if tape is None:
        result["status"] = "no ENDF tape"
        return result
    work = Path(tempfile.mkdtemp(prefix=name + "-"))
    stage = "reference"
    try:
        labels, exact = temperatures(official)
        temps = [requested(label, exact) for label in labels]
        result["temperatures"] = labels
        a, root_a = items(official)
        b, root_b = items(reference_file(kind, tape, neutron_dir, temps, work))
        stage = "port"
        port, errors = {}, {}
        for label, t in zip(labels, temps):
            try:
                c, root_c = items(port_file(kind, tape, neutron_dir, t, binaries, work))
            except Exception as error:  # a temperature the port cannot make
                errors[label] = str(error)[-400:]
                continue
            result.setdefault("roots", [root_a, root_b, root_c])
            for key, value in c.items():
                # "0K" (0 K elastic) belongs to the file, not to a temperature.
                found = [t for t in TEMPERATURE.findall(key) if t != "0K"]
                if label in found:
                    port[key] = value
                elif not found:
                    port.setdefault(key, value)
        if errors:
            result["port_errors"] = errors
        counts, patterns, extra, n_extra = classify(a, b, port)
        result.update(items=len(a), counts=counts, patterns=patterns, extra=extra, n_extra=n_extra)
        result["reference_only_items"] = len(set(b) - set(a))
        identical = counts.get("identical", 0) == len(a) and n_extra == 0
        result["status"] = "identical" if identical else "differs"
    except Exception:
        result["status"] = stage + " failed"
        result["message"] = traceback.format_exc()[-800:]
    finally:
        shutil.rmtree(work, ignore_errors=True)
    return result


def main():
    parser = argparse.ArgumentParser()
    for name in ("official", "neutrons", "thermal", "deck", "convert", "results"):
        parser.add_argument(name)
    parser.add_argument("--jobs", type=int, default=2)
    parser.add_argument("--only", nargs="*")
    args = parser.parse_args()
    binaries = (os.path.abspath(args.deck), os.path.abspath(args.convert))
    official = Path(args.official).resolve()
    neutrons = os.path.abspath(args.neutrons)
    tapes = {"neutron": neutron_tapes(neutrons), "thermal": thermal_tapes(os.path.abspath(args.thermal))}
    files = [(kind, p) for kind in ("neutron", "thermal") for p in sorted((official / kind).glob("*.h5"))]
    shard = os.environ.get("OUTRAM_SWEEP_SHARD")
    if shard:
        i, n = (int(x) for x in shard.split("/"))
        files = files[i::n]
    if args.only:
        files = [(k, p) for k, p in files if p.stem in args.only]
    done = set()
    if os.path.exists(args.results):
        done = {(r["kind"], r["name"]) for r in map(json.loads, open(args.results))}
    jobs = [(k, str(p), tapes[k].get(p.stem), neutrons, binaries) for k, p in files if (k, p.stem) not in done]
    with Pool(args.jobs, maxtasksperchild=1) as pool, open(args.results, "a") as out:
        for result in pool.imap_unordered(one, jobs):
            out.write(json.dumps(result) + "\n")
            out.flush()
            print(result["name"], result["status"], result.get("counts", result.get("message", "")), flush=True)


if __name__ == "__main__":
    main()
