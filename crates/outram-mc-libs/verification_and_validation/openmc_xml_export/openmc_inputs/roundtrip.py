"""Read each model.xml with OpenMC, write it again and compare the bytes.

AI-written. Usage, from anywhere:
    PYTHONPATH=<workspace>/upstream/openmc python roundtrip.py FILE [FILE ...]
Prints one line per file; exits 1 if any differs. Nothing is transported.
"""
import pathlib
import sys
import tempfile

import openmc

different = 0
for name in sys.argv[1:]:
    ours = pathlib.Path(name)
    openmc.reset_auto_ids()
    with tempfile.TemporaryDirectory() as folder:
        theirs = pathlib.Path(folder) / "model.xml"
        openmc.Model.from_model_xml(ours).export_to_model_xml(theirs)
        same = ours.read_bytes() == theirs.read_bytes()
    lines = len(ours.read_text().splitlines())
    print(f"{'identical' if same else 'DIFFERENT'} {lines} lines {ours.name}")
    different += not same
sys.exit(1 if different else 0)
