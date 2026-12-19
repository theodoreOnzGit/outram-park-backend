#!/usr/bin/env python3
# The gh:#1161 stage 0 steady metric on an upstream run written every step:
# max cell |U_n - U_(n-1)| / U * (L / U) / dt, per step. Prints
# "step metric" lines and, last, "steady_at N" (first step below 1e-3) or
# "steady_at none". Usage: steady_steps.py CASE DT U L
# Research, education and V&V only.
import math
import os
import re
import sys

case, dt, u, length = sys.argv[1], float(sys.argv[2]), float(sys.argv[3]), float(sys.argv[4])


def read_u(path):
    text = open(path).read()
    m = re.search(r"internalField\s+nonuniform\s+List<vector>\s*\n?(\d+)\s*\n?\(", text)
    if not m:
        return None
    n = int(m.group(1))
    body = text[m.end():]
    vals = re.findall(r"\(([^()]*)\)", body)[:n]
    return [tuple(float(x) for x in v.split()) for v in vals]


times = sorted((float(d), d) for d in os.listdir(case) if re.fullmatch(r"[0-9.e+-]+", d) and d != "0")
prev = None
steady = None
for t, d in times:
    cur = read_u(f"{case}/{d}/U")
    if cur is None:
        continue
    if prev is not None:
        du = 0.0
        for a, b in zip(prev, cur):
            x = math.sqrt(sum((p - q) ** 2 for p, q in zip(a, b)))
            du = math.nan if not math.isfinite(x) else max(du, x)
        metric = du / u * (length / u) / dt
        step = round(t / dt)
        print(step, metric)
        if steady is None and metric < 1e-3:
            steady = step
    prev = cur
print("steady_at", steady if steady is not None else "none")
