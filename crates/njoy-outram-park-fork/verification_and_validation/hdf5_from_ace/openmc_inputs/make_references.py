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
TABLES = (
    [("900K", n) for n in "Li6 Li7 Be9 F19 Zr090 Zr091 Zr092 Zr094 Zr096".split()]
    + [("293.6K", n) for n in "U234 U235 U236 U238".split()]
    + [("thermal", n) for n in "Al27_tsl_20K_16b_iwt2 HinH2O_283.6K_64b_iwt0 HinH2O_283.6K_64b_iwt2".split()]
)
# Small enough to commit, for a readable diff; the rest are pinned by digest.
COMMITTED = {"Li6", "Li7", "Be9", "U236"}
for directory, name in TABLES:
    with tempfile.TemporaryDirectory() as tmp:
        path = os.path.join(tmp, name + ".ace")
        with open(path, "wb") as f:
            f.write(gzip.open(f"{ACE}/{directory}/{name}.ace.gz").read())
        out = os.path.join(sys.argv[1], name + ".h5")
        kind = openmc.data.ThermalScattering if directory == "thermal" else openmc.data.IncidentNeutron
        kind.from_ace(path).export_to_hdf5(out, "w")
        if name in COMMITTED:
            with open(out, "rb") as h, open(out + ".gz", "wb") as g:
                g.write(gzip.compress(h.read(), 9, mtime=0))
