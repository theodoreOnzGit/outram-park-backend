import sys, openmc.data
lib = openmc.data.DataLibrary()
for n in ['H1','C12','O16','Na23','Mg24','Al27','Si28','Fe56']:
    nuc = openmc.data.IncidentNeutron.from_ace(f'ace/{n}/tape24')
    nuc.name = n
    nuc.export_to_hdf5(f'lib/{n}.h5', 'w')
    lib.register_file(f'lib/{n}.h5')
    print(n, list(nuc.temperatures))
lib.export_to_xml('lib/cross_sections.xml')
