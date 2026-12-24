"""Dump upstream's committed reference results of
tests/regression_tests/deplete_no_transport (OpenMC v0.16.0, 617d35a) as text,
with the fuel's nuclide densities as OpenMC expands them.

Usage: python -I dump_reference.py <openmc checkout> <output dir>
"""
import sys
from pathlib import Path

import h5py

checkout, out = Path(sys.argv[1]), Path(sys.argv[2])
sys.path.insert(0, str(checkout))
sys.path.extend(p for p in sys.argv[3:])
import openmc

tests = checkout / "tests/regression_tests/deplete_no_transport"
for path in sorted(tests.glob("test_reference_*.h5")):
    with h5py.File(path) as f:
        nuclides = {n: f["nuclides"][n].attrs for n in f["nuclides"]}
        reactions = {r: f["reactions"][r].attrs["index"] for r in f["reactions"]}
        lines = []
        for step, (time, _) in enumerate(f["time"][:]):
            for name, a in nuclides.items():
                i = a["atom number index"]
                lines.append(f"atoms\t{step}\t{float(time)!r}\t{name}\t{float(f['number'][step, 0, 0, i])!r}")
                if "reaction rate index" in a:
                    j = a["reaction rate index"]
                    for rx, k in reactions.items():
                        value = float(f["reaction rates"][step, 0, 0, j, k])
                        lines.append(f"rate\t{step}\t{name}\t{rx}\t{value!r}")
    (out / (path.stem.removeprefix("test_reference_") + ".tsv")).write_text("\n".join(lines) + "\n")

# Element expansion depends on the nuclides the library lists. Upstream's test
# library has no O18, so its abundance goes to O16; say so with a library
# index that names the same nuclides (no data is read).
index = out / "library_index.xml"
index.write_text("<cross_sections>" + "".join(
    f'<library materials="{n}" path="{n}.h5" type="neutron"/>'
    for n in ["U234", "U235", "U236", "U238", "O16", "O17"]) + "</cross_sections>")
openmc.config["cross_sections"] = index
fuel = openmc.Material(name="uo2")
fuel.add_element("U", 1, percent_type="ao", enrichment=4.25)
fuel.add_element("O", 2)
fuel.set_density("g/cc", 10.4)
(out / "fuel_densities.tsv").write_text(
    "".join(f"{n}\t{float(d)!r}\n" for n, d in fuel.get_nuclide_atom_densities().items()))
index.unlink()
