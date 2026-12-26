# SPDX-License-Identifier: AGPL-3.0-only
"""OpenMC's HDF5 files for the reference ACE tables (commit 617d35a).

usage, from the repository root:
    python <this file> <output directory>
"""
import gzip
import os
import sys
import tempfile

import openmc.data

ACE = "reference-data/ace/reference-njoy/endf-b-viii.0"
for temp, name in [("900K", "Li6"), ("900K", "Li7"), ("900K", "Be9"), ("293.6K", "U236")]:
    with tempfile.TemporaryDirectory() as tmp:
        path = os.path.join(tmp, name + ".ace")
        with open(path, "wb") as f:
            f.write(gzip.open(f"{ACE}/{temp}/{name}.ace.gz").read())
        out = os.path.join(tmp, name + ".h5")
        openmc.data.IncidentNeutron.from_ace(path).export_to_hdf5(out, "w")
        with open(out, "rb") as h, open(f"{sys.argv[1]}/{name}.h5.gz", "wb") as g:
            g.write(gzip.compress(h.read(), 9, mtime=0))
