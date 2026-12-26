# SPDX-License-Identifier: AGPL-3.0-only
"""Compare njoy's HDF5 file with OpenMC's, object by object and bit by bit.

usage: python compare.py <openmc.h5> <njoy.h5>
Exit status 1 if anything differs. Needs h5py and numpy.
"""
import sys

import h5py
import numpy as np


def describe(value):
    a = np.asarray(value)
    kind = a.dtype.kind
    dtype = "bytes" if kind in "SO" else a.dtype.str
    data = bytes(a.ravel()[0]) if kind in "SO" and a.size == 1 else a.tobytes()
    return (dtype, a.shape, data)


def walk(path):
    out = {}
    with h5py.File(path) as f:
        def add(name, obj):
            out[name or "/"] = "dataset" if isinstance(obj, h5py.Dataset) else "group"
            if isinstance(obj, h5py.Dataset):
                out[name + " data"] = describe(obj[()])
            for k, v in obj.attrs.items():
                out[f"{name or '/'} @{k}"] = describe(v)
        add("", f)
        f.visititems(add)
    return out


a, b = walk(sys.argv[1]), walk(sys.argv[2])
differ = [k for k in sorted(set(a) | set(b)) if a.get(k) != b.get(k)]
for k in differ[:40]:
    x, y = a.get(k), b.get(k)
    print(k, "| openmc:", x if not isinstance(x, tuple) else x[:2], "| njoy:", y if not isinstance(y, tuple) else y[:2])
print(f"{len(a)} items in OpenMC's file, {len(differ)} differ")
sys.exit(bool(differ))
