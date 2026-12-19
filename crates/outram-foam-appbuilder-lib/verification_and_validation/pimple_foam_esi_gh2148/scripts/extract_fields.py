#!/usr/bin/env python3
# Extract U, p and phi (internal and every non-empty boundary patch) from an
# OpenFOAM ASCII time directory, one value per line, for the gh:#2148
# references. Usage: extract_fields.py CASE TIME [TIME ...] > out.txt
# Research, education and V&V only.
import re
import sys


def values(text):
    """Internal field and per-patch value lists (uniform expanded later)."""
    out = {}
    m = re.search(r"internalField\s+nonuniform\s+List<\w+>\s*\n?(\d+)\s*\n?\(", text)
    if m:
        n = int(m.group(1))
        out["internal"] = parse_list(text, m.end(), n)
    else:
        m = re.search(r"internalField\s+uniform\s+([^;]+);", text)
        out["internal_uniform"] = m.group(1).strip()
    bf = text[text.index("boundaryField"):]
    for pm in re.finditer(r"\n    (\w+)\n    \{(.*?)\n    \}", bf, re.S):
        name, body = pm.group(1), pm.group(2)
        if re.search(r"type\s+empty;", body):
            continue
        vm = re.search(r"value\s+nonuniform\s+List<\w+>\s*\n?(\d+)\s*\n?\(", body)
        if vm:
            out[name] = parse_list(body, vm.end(), int(vm.group(1)))
            continue
        vm = re.search(r"value\s+uniform\s+([^;]+);", body)
        out[name] = ("uniform", vm.group(1).strip() if vm else None)
    return out


def parse_list(text, start, n):
    items = []
    i = start
    while len(items) < n:
        while text[i] in " \n\t":
            i += 1
        if text[i] == "(":
            j = text.index(")", i)
            items.append(" ".join(text[i + 1:j].split()))
            i = j + 1
        else:
            j = i
            while text[j] not in " \n\t)":
                j += 1
            items.append(text[i:j])
            i = j
    return items


case, times = sys.argv[1], sys.argv[2:]
for t in times:
    print("#time", t)
    for field in ("U", "p", "phi"):
        v = values(open(f"{case}/{t}/{field}").read())
        for key, lst in v.items():
            if isinstance(lst, tuple) or key == "internal_uniform":
                print(field, key, "uniform", lst[1] if isinstance(lst, tuple) else lst)
                continue
            for x in lst:
                print(field, key, x)
