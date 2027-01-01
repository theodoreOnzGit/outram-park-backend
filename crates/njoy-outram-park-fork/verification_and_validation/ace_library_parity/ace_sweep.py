# SPDX-License-Identifier: AGPL-3.0-only
"""Whole-library ACE parity: this crate against NJOY2016.80 (gh:#2249).

For each ENDF tape both `njoy` and `njoy-deck` run the SAME input deck, the
one OpenMC writes (`make_ace`: reconr, broadr, heatr twice, gaspr, purr,
acer at 293.6 K; `make_ace_thermal`: reconr, broadr, thermr, acer at the
tape's first temperature), and the ACE files are compared byte for byte.
Neutron decks ask ACER for Type 2 (card 2 `itype = 2`), so the doubles are
unrounded; NJOY2016 writes thermal tables only as Type 1.

usage (needs openmc 617d35a; `njoy` and `njoy-deck` on PATH or given):
    python -I ace_sweep.py <neutron dir> <thermal dir> <results.jsonl> [jobs]
        [--njoy PATH] [--port PATH] [--keep DIR] [--only NAME ...]

Exits 1 unless every record in <results.jsonl> is `identical`.

Both codes stamp the day's date in the table. A pair that differs in no more
than the date's eight characters is run once more, for the run that crossed
midnight; a real difference of that size fails again.

`OUTRAM_SWEEP_SHARD=i/n` takes every n-th tape starting at i. Tapes already in
<results.jsonl> are skipped. `--keep DIR` keeps the work folder of every tape
that is not identical.
"""
import argparse
import glob
import hashlib
import json
import os
import shutil
import subprocess
import tempfile
import time
from io import StringIO
from multiprocessing import Pool
from pathlib import Path

HERE = os.path.dirname(os.path.abspath(__file__))


def thermal_helpers():
    """`scatterer` and `first_temperature` from the HDF5 sweep."""
    import importlib.util
    path = os.path.join(HERE, "..", "hdf5_from_ace", "library_sweep.py")
    spec = importlib.util.spec_from_file_location("library_sweep", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


class Captured(Exception):
    pass


def openmc_deck(kind, tape, neutron_dir):
    """The deck OpenMC would run, its input tapes and its ACE unit."""
    import openmc.data
    cap = {}

    def fake(commands, tapein, tapeout, input_filename=None, **kwargs):
        cap.update(deck=commands, tapein=tapein, tapeout=tapeout)
        raise Captured

    real = openmc.data.njoy.run
    openmc.data.njoy.run = fake
    try:
        if kind == "neutron":
            openmc.data.njoy.make_ace(tape, temperatures=[293.6], output_dir=Path("."))
        else:
            helpers = thermal_helpers()
            base = helpers.scatterer(os.path.basename(tape)[:-len(".endf")])
            if base is None:
                raise ValueError("no neutron tape chosen")
            openmc.data.njoy.make_ace_thermal(
                os.path.join(neutron_dir, base + ".endf"), tape,
                temperatures=[helpers.first_temperature(tape)], output_dir=".")
    except Captured:
        pass
    finally:
        openmc.data.njoy.run = real
    deck = cap["deck"]
    if kind == "neutron":
        card = "\n1 0 1 .01 /\n"
        if deck.count(card) != 1:
            raise ValueError("ACER card 2 not found in the deck")
        deck = deck.replace(card, "\n1 0 2 .01 /\n")
    unit = next(n for n, p in cap["tapeout"].items() if Path(p).name.startswith("ace_"))
    return deck, cap["tapein"], unit


def run(command, cwd, stdin=None):
    start = time.time()
    try:
        p = subprocess.run(command, cwd=cwd, input=stdin, capture_output=True,
                           text=True, errors="replace", timeout=7200)
        code, text = p.returncode, p.stderr + p.stdout[-4000:]
    except subprocess.TimeoutExpired:
        code, text = "timeout", ""
    return code, round(time.time() - start, 1), text


def last_lines(text, words=("error", "stopped", "panicked", "STOP")):
    lines = [x.strip() for x in text.splitlines() if x.strip()]
    hits = [x for x in lines if any(w.lower() in x.lower() for w in words)]
    return " | ".join((hits or lines)[:4])[:400]


def one(job):
    result = attempt(job)
    if result["status"] == "differs" and result["differing_bytes"] <= 8:
        result = attempt(job)
    return result


def attempt(job):
    kind, tape, neutron_dir, njoy, port, keep = job
    stem = os.path.basename(tape)[:-len(".endf")]
    result = {"tape": stem, "kind": kind}
    work = Path(tempfile.mkdtemp(prefix=stem + "-"))
    try:
        deck, tapein, unit = openmc_deck(kind, tape, neutron_dir)
        files = {}
        for who in ("njoy", "port"):
            folder = work / who
            folder.mkdir()
            for number, source in tapein.items():
                shutil.copy(source, folder / f"tape{number}")
            (folder / "deck").write_text(deck)
            if who == "njoy":
                code, seconds, text = run([njoy], folder, deck)
            else:
                code, seconds, text = run([port, "--njoy2016.80-izap", "deck", "."], folder)
            result[who + "_seconds"] = seconds
            ace = folder / f"tape{unit}"
            if code != 0 or not ace.exists() or ace.stat().st_size == 0:
                result["status"] = who + " failed"
                result["message"] = f"exit {code}: {last_lines(text)}"
                return result
            files[who] = ace.read_bytes()
        result["bytes"] = len(files["njoy"])
        result["sha256"] = hashlib.sha256(files["njoy"]).hexdigest()
        if files["njoy"] == files["port"]:
            result["status"] = "identical"
        else:
            a, b = files["njoy"], files["port"]
            differing = sum(x != y for x, y in zip(a, b)) + abs(len(a) - len(b))
            result["status"] = "differs"
            result["port_bytes"] = len(b)
            result["differing_bytes"] = differing
            result["first_offset"] = next(
                (i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b)))
        return result
    except Exception as error:
        result["status"] = "harness failed"
        result["message"] = str(error)[:400]
        return result
    finally:
        if keep and result.get("status") != "identical":
            shutil.rmtree(Path(keep) / stem, ignore_errors=True)
            shutil.copytree(work, Path(keep) / stem)
        shutil.rmtree(work, ignore_errors=True)


def main():
    a = argparse.ArgumentParser()
    a.add_argument("neutrons")
    a.add_argument("thermal")
    a.add_argument("results")
    a.add_argument("jobs", nargs="?", type=int, default=1)
    a.add_argument("--njoy", default=shutil.which("njoy"))
    a.add_argument("--port", default=shutil.which("njoy-deck"))
    a.add_argument("--keep")
    a.add_argument("--only", nargs="+", default=[])
    args = a.parse_args()
    done = set()
    if os.path.exists(args.results):
        with open(args.results) as f:
            done = {json.loads(x)["tape"] for x in f if x.strip()}
    work = [("neutron", t) for t in sorted(glob.glob(os.path.join(args.neutrons, "*.endf")))]
    work += [("thermal", t) for t in sorted(glob.glob(os.path.join(args.thermal, "*.endf")))]
    shard, shards = map(int, os.environ.get("OUTRAM_SWEEP_SHARD", "0/1").split("/"))
    work = work[shard::shards]
    njoy, port = os.path.abspath(args.njoy), os.path.abspath(args.port)
    keep = os.path.abspath(args.keep) if args.keep else None
    if keep:
        os.makedirs(keep, exist_ok=True)
    work = [(k, t, args.neutrons, njoy, port, keep) for k, t in work
            if os.path.basename(t)[:-5] not in done
            and (not args.only or os.path.basename(t)[:-5] in args.only)]
    with Pool(args.jobs, maxtasksperchild=4) as pool, open(args.results, "a") as f:
        for r in pool.imap_unordered(one, work):
            f.write(json.dumps(r) + "\n")
            f.flush()
            print(r["tape"], r["status"], r.get("port_seconds", ""), flush=True)
    with open(args.results) as f:
        records = [json.loads(x) for x in f if x.strip()]
    bad = [r for r in records if r["status"] != "identical"]
    print(f"{len(records)} tapes, {len(records) - len(bad)} identical, {len(bad)} not")
    for r in bad:
        print(f"  {r['tape']}: {r['status']} {r.get('differing_bytes', '')} {r.get('message', '')[:200]}")
    if bad or not records:
        raise SystemExit(1)


if __name__ == "__main__":
    main()
