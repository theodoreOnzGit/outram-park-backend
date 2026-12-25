# SPDX-License-Identifier: AGPL-3.0-only
"""One height's three runs side by side: final combined `k`, times, and how many
banks and generation lines match OpenMC with PETIR's maths.

    python3 seker_compare.py RECORDS_DIR

`RECORDS_DIR` holds `openmc_petir_shim.txt`, `openmc_system_libm.txt` and
`outrammc.txt`. Prints a Markdown table. `gen` lines are compared without
their seconds.
"""
import sys
from pathlib import Path

RUNS = ("openmc_petir_shim", "openmc_system_libm", "outrammc")


def read(path):
    lines = path.read_text().splitlines()
    banks = [l for l in lines if l.startswith(("source", "fission", "next"))]
    gens = [l.rsplit(" ", 1)[0] for l in lines if l.startswith("gen ")]
    last = [l.split() for l in lines if l.startswith("gen ")][-1]
    seconds = next((l.split()[1] for l in lines if l.startswith("transport_seconds")), "-")
    return banks, gens, last, seconds


def same(a, b):
    return f"{sum(x == y for x, y in zip(a, b))}/{max(len(a), len(b))}"


records = {r: read(Path(sys.argv[1]) / f"{r}.txt") for r in RUNS
           if (Path(sys.argv[1]) / f"{r}.txt").exists()}
reference = records.get(RUNS[0])
print("| run | combined k | std | transport s | banks identical | generation lines identical |")
print("|---|---|---|---|---|---|")
for name, (banks, gens, last, seconds) in records.items():
    match = (same(banks, reference[0]), same(gens, reference[1])) if reference else ("-", "-")
    print(f"| {name} | {last[-3]} | {last[-2]} | {seconds} | {match[0]} | {match[1]} |")
