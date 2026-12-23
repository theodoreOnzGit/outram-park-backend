# SPDX-License-Identifier: AGPL-3.0-only
"""Run OpenMC on the mit-crpg/benchmarks ICSBEP models and write the pins.

The reference side of `crates/outram-mc-libs/tests/icsbep/` (usage and method
in that suite's README). Needs no Python packages: it edits the XML, runs the
`openmc` executable and reads its printed results.

    python3 run_openmc.py run  --openmc <exe> --xs <cross_sections.xml> --work <dir>
    python3 run_openmc.py emit

`run` appends to `pins.tsv` and skips models already in it. `emit` writes the
Rust test files from `pins.tsv`. Every setting except the histories, the seed,
the temperature method, resonance elastic
scattering (on, `rvs`) and natural carbon is the benchmark model's own.
"""
import argparse
import csv
import os
import re
import subprocess
import sys
import time
import xml.etree.ElementTree as ET
from pathlib import Path

ROOT = Path(__file__).resolve().parents[6]
MODELS = ROOT / "upstream" / "mit-crpg-benchmarks" / "icsbep"
SUITE = ROOT / "crates" / "outram-mc-libs" / "tests" / "icsbep"
PINS = Path(__file__).resolve().parent.parent / "pins.tsv"

PARTICLES, INACTIVE, ACTIVE, SEED = 10000, 25, 100, 1
# Benchmarks this crate already runs elsewhere (maintainer: translate only the rest).
ALREADY = {"heu-met-fast-001", "ieu-met-fast-002", "heu-sol-therm-009", "leu-comp-therm-008"}
# ENDF/B-VIII.0 has no natural-carbon evaluation: C0 is split by abundance.
CARBON = (("C12", 0.9893), ("C13", 0.0107))
FIELDS = ["model", "status", "k", "k_sigma", "k_col", "k_col_sigma", "k_trk",
          "k_trk_sigma", "k_abs", "k_abs_sigma", "leakage", "leakage_sigma", "seconds"]


def geometry_file(folder):
    """A deck's geometry: `geometry.xml`, or `geometry_orig.xml` in the one
    archived deck (`leu-comp-therm-008/openmc/case-1/original`)."""
    named = folder / "geometry.xml"
    return named if named.exists() else folder / "geometry_orig.xml"


def models():
    dirs = sorted(p.parent.relative_to(MODELS).as_posix() for p in MODELS.rglob("materials.xml"))
    return [d for d in dirs if d.split("/")[0] not in ALREADY]


def prepare(model, work):
    work.mkdir(parents=True, exist_ok=True)
    src = MODELS / model
    (work / "geometry.xml").write_bytes(geometry_file(src).read_bytes())
    materials = ET.parse(src / "materials.xml")
    for material in materials.getroot().iter("material"):
        for nuclide in list(material.findall("nuclide")):
            if nuclide.get("name") != "C0":
                continue
            total = float(nuclide.get("ao"))
            material.remove(nuclide)
            for name, fraction in CARBON:
                ET.SubElement(material, "nuclide", name=name, ao=repr(total * fraction))
    materials.write(work / "materials.xml")
    settings = ET.parse(src / "settings.xml")
    root = settings.getroot()
    for tag in ("eigenvalue", "particles", "inactive", "batches", "run_mode", "seed",
                "temperature_method", "temperature_default", "output", "entropy",
                "resonance_scattering"):
        for old in root.findall(tag):
            root.remove(old)
    for tag, value in (("run_mode", "eigenvalue"), ("particles", PARTICLES),
                       ("inactive", INACTIVE), ("batches", INACTIVE + ACTIVE), ("seed", SEED),
                       ("temperature_default", 293.6), ("temperature_method", "nearest")):
        ET.SubElement(root, tag).text = str(value)
    # outram-mc applies resonance elastic scattering by default (gh:#2197).
    resonance = ET.SubElement(root, "resonance_scattering")
    ET.SubElement(resonance, "enable").text = "true"
    ET.SubElement(resonance, "method").text = "rvs"
    settings.write(work / "settings.xml")


def value(pattern, text):
    match = re.search(pattern + r"\s*=\s*([0-9.]+)\s*\+/-\s*([0-9.]+)", text)
    return (match.group(1), match.group(2)) if match else ("", "")


def run_one(model, args):
    work = Path(args.work) / model.replace("/", "__")
    prepare(model, work)
    env = dict(os.environ, OPENMC_CROSS_SECTIONS=args.xs,
               LD_LIBRARY_PATH=str(Path(args.openmc).parent))
    start = time.time()
    done = subprocess.run([args.openmc], cwd=work, env=env, capture_output=True, text=True)
    text = done.stdout
    row = {"model": model, "seconds": f"{time.time() - start:.1f}"}
    for key, pattern in (("k", r"Combined k-effective"), ("k_col", r"k-effective \(Collision\)"),
                         ("k_trk", r"k-effective \(Track-length\)"),
                         ("k_abs", r"k-effective \(Absorption\)"), ("leakage", r"Leakage Fraction")):
        row[key], row[key + "_sigma"] = value(pattern, text)
    row["status"] = "ok" if done.returncode == 0 and row["k"] else "failed"
    if row["status"] != "ok":
        print(model, "FAILED:", (done.stderr or text)[-600:], file=sys.stderr, flush=True)
    for output in work.glob("*.h5"):
        output.unlink()
    return row


def run(args):
    have = set()
    if PINS.exists():
        with PINS.open() as handle:
            have = {r["model"] for r in csv.DictReader(handle, delimiter="\t") if r["status"] == "ok"}
    new = not PINS.exists()
    with PINS.open("a", newline="") as handle:
        writer = csv.DictWriter(handle, FIELDS, delimiter="\t", lineterminator="\n")
        if new:
            writer.writeheader()
        todo = [m for m in models() if m not in have]
        for number, model in enumerate(todo, 1):
            row = run_one(model, args)
            writer.writerow(row)
            handle.flush()
            print(f"{number}/{len(todo)} {model} {row['status']} k={row['k']} "
                  f"+/- {row['k_sigma']} in {row['seconds']} s", flush=True)


def family(model):
    case = model.split("/")[0]
    fuel = case.split("-")[0]
    return {"heu": "heu", "ieu": "ieu", "leu": "leu", "pu": "pu"}.get(fuel, "other")


def test_name(model):
    return re.sub(r"[^a-z0-9]+", "_", model.lower().replace("/openmc", ""))


def emit(_args):
    with PINS.open() as handle:
        rows = {r["model"]: r for r in csv.DictReader(handle, delimiter="\t")}
    groups = {}
    for model in models():
        if rows.get(model, {}).get("status") == "ok":
            groups.setdefault(family(model), []).append(rows[model])
    for name, members in sorted(groups.items()):
        lines = [
            "// SPDX-License-Identifier: AGPL-3.0-only",
            "// GENERATED by verification_and_validation/icsbep/openmc_suite/openmc_inputs/",
            "// run_openmc.py emit. Each pin is OpenMC v0.16.0's own result; do not edit by hand.",
            "",
            "use crate::run::{check, Pin};",
        ]
        for r in members:
            pair = lambda key: f"({r[key]}, {r[key + '_sigma']})"
            lines += [
                "",
                "#[test]",
                '#[ignore = "ICSBEP suite: on demand, see the suite README"]',
                f"fn {test_name(r['model'])}() {{",
                "    check(&Pin {",
                f'        model: "{r["model"]}",',
                f"        k_combined: {pair('k')},",
                f"        k_collision: {pair('k_col')},",
                f"        k_track: {pair('k_trk')},",
                f"        k_absorption: {pair('k_abs')},",
                f"        leakage: {pair('leakage')},",
                "    });",
                "}",
            ]
        (SUITE / f"{name}.rs").write_text("\n".join(lines) + "\n")
        print(name, len(members))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    commands = parser.add_subparsers(required=True)
    runner = commands.add_parser("run")
    runner.add_argument("--openmc", required=True)
    runner.add_argument("--xs", required=True)
    runner.add_argument("--work", required=True)
    runner.set_defaults(go=run)
    commands.add_parser("emit").set_defaults(go=emit)
    arguments = parser.parse_args()
    arguments.go(arguments)
