"""Convert NJOY2016 293.6 K ACE (U234/235/238) to OpenMC .h5 for the bank
parity run (gh:#2150). Usage: python3 mklib.py <dir with U23x.ace.gz>; writes lib/."""
import gzip, shutil, sys, os, openmc.data
src = sys.argv[1]; out = 'lib'
os.makedirs(out, exist_ok=True)
lib = openmc.data.DataLibrary()
for n in ['U234', 'U235', 'U238']:
    ace = f'{n}.ace'
    with gzip.open(f'{src}/{n}.ace.gz') as f, open(ace, 'wb') as g:
        shutil.copyfileobj(f, g)
    nuc = openmc.data.IncidentNeutron.from_ace(ace)
    nuc.export_to_hdf5(f'{out}/{n}.h5', 'w')
    lib.register_file(f'{out}/{n}.h5')
    print(n, list(nuc.temperatures))
lib.export_to_xml(f'{out}/cross_sections.xml')
