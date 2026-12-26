"""Atom densities from OpenMC v0.16.0's `openmc.Material`, for
`tests/material_composition_vs_openmc.rs`. Run with no cross_sections.xml
configured (OPENMC_CROSS_SECTIONS unset):  python reference.py > ../reference.txt
"""
import openmc

def case(name, m):
    print(f"case {name}")
    for nuclide, value in m.get_nuclide_atom_densities().items():
        print(f"{nuclide} {float(value)!r}")

m = openmc.Material(); m.add_element('U', 1.0, enrichment=17.0); m.add_element('O', 2.0)
m.set_density('g/cm3', 10.4); case('uo2_enriched', m)
m = openmc.Material(); m.add_element('Zr', 0.98, 'wo'); m.add_element('Sn', 0.015, 'wo'); m.add_element('Fe', 0.005, 'wo')
m.set_density('g/cc', 6.55); case('zircaloy_wo', m)
m = openmc.Material(); m.add_element('H', 2.0); m.add_element('O', 1.0)
m.set_density('kg/m3', 997.0); case('water', m)
m = openmc.Material(); m.add_element('B', 1.0, enrichment=90.0, enrichment_target='B10', enrichment_type='ao'); m.add_element('C', 0.25)
m.set_density('atom/b-cm', 0.11); case('b4c_b10_ao', m)
m = openmc.Material(); m.add_element('Li', 1.0, enrichment=7.0, enrichment_target='Li6', enrichment_type='wo'); m.add_element('F', 1.0, 'ao')
m.set_density('atom/cm3', 6.0e22); case('lif_li6_wo', m)
m = openmc.Material(); m.add_nuclide('C12', 0.9893); m.add_nuclide('C13', 0.0107); m.add_element('Si', 1.0)
case('sum_units', m)
m = openmc.Material(); m.add_nuclide('U235', 4.0, 'wo'); m.add_nuclide('U238', 96.0, 'wo')
case('sum_wo', m)
m = openmc.Material()
for el, x in [('Fe', 0.68), ('Cr', 0.17), ('Ni', 0.12), ('Mo', 0.025), ('Mn', 0.005)]:
    m.add_element(el, x, 'wo')
m.set_density('g/cm3', 8.0); case('steel_316', m)
