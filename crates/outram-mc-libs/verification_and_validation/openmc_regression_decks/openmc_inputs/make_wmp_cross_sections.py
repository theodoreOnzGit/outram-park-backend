"""A cross_sections.xml that adds windowed-multipole data to a library, for
the decks with `temperature_multipole` (gh:#2201). OpenMC reads the WMP
entries only for those decks, so the same file serves every deck.

The WMP files are the port's own embedded set, written out by
`cargo run --release -p njoy-outram-park-fork --example wmp_core_to_h5 -- <wmp dir>`,
so both codes read the same numbers.

usage: make_wmp_cross_sections.py <cross_sections.xml> <wmp dir> <out.xml>
"""
import os
import pathlib
import sys
import xml.etree.ElementTree as ET

base, wmp, out = (pathlib.Path(a).resolve() for a in sys.argv[1:4])
tree = ET.parse(base)
root = tree.getroot()
directory = root.find("directory")
if directory is not None:
    root.remove(directory)
for library in root:
    path = library.get("path")
    if path and not os.path.isabs(path):
        library.set("path", str(base.parent / path))
for file in sorted(wmp.glob("*.h5")):
    ET.SubElement(root, "library", materials=file.stem, path=str(file), type="wmp")
tree.write(out)
