"""OpenMC v0.16.0, gh:#2154: the test's shielded-room model run with the
openmc-notebooks (bb39f25) shielded_room_weight_window.ipynb protocol:
500x500x1 mesh; 6000 particles x 5 batches analog; update_magic; then
weight_windows_on with 300 particles x 5 batches. Usage: python shielded_room_notebook.py <out>
"""

import sys, os, time, numpy as np, openmc

out = sys.argv[1]
os.makedirs(out, exist_ok=True)
TEMP = 293.6
AVOGADRO = 6.02214076e23
MASS = {'H1': 1.008, 'C12': 12.011, 'O16': 15.999, 'Na23': 22.99, 'Mg24': 24.305,
        'Al27': 26.982, 'Si28': 28.085, 'Fe56': 55.845}

def material(mid, name, rho, elements):
    # The same atom densities as the test: N_i = rho*N_A/M_bar*x_i*1e-24.
    m_bar = sum(f * MASS[i] for i, f in elements)
    n_total = rho * AVOGADRO / m_bar * 1e-24
    m = openmc.Material(mid, name=name, temperature=TEMP)
    for iso, f in elements:
        m.add_nuclide(iso, n_total * f, 'ao')
    m.set_density('sum')
    return m

air = material(1, 'air', 0.001205, [('O16', 0.784431 + 0.210748 + 0.0046)])
concrete = material(2, 'concrete', 2.3, [
    ('H1', 0.168759), ('C12', 0.001416), ('O16', 0.562524), ('Na23', 0.011838),
    ('Mg24', 0.0014), ('Al27', 0.021354), ('Si28', 0.204115 + 0.005656 + 0.018674),
    ('Fe56', 0.00426)])
mats = openmc.Materials([air, concrete])

X = [0.0, 100.0, 300.0, 800.0, 1050.0, 1250.0, 1450.0, 1550.0]
Y = [0.0, 100.0, 300.0, 1000.0, 1600.0, 1800.0, 1900.0]
Z = [0.0, 100.0, 600.0, 700.0]
def planes(cls, vals):
    return [cls(v, boundary_type='vacuum' if i in (0, len(vals) - 1) else 'transmission')
            for i, v in enumerate(vals)]
xs, ys, zs = planes(openmc.XPlane, X), planes(openmc.YPlane, Y), planes(openmc.ZPlane, Z)
def box(xl, xh, yl, yh, zl, zh):
    return +xs[xl] & -xs[xh] & +ys[yl] & -ys[yh] & +zs[zl] & -zs[zh]
spec = [("outside_bottom", 0, 7, 0, 1, 0, 3, air), ("outside_top", 0, 7, 5, 6, 0, 3, air),
        ("outside_left", 0, 1, 1, 5, 0, 3, air), ("outside_right", 6, 7, 1, 5, 0, 3, air),
        ("wall_left", 1, 2, 2, 4, 1, 2, concrete), ("wall_right", 5, 6, 2, 5, 1, 2, concrete),
        ("wall_top", 1, 4, 4, 5, 1, 2, concrete), ("wall_bottom", 1, 6, 1, 2, 1, 2, concrete),
        ("wall_middle", 3, 4, 3, 4, 1, 2, concrete), ("room", 2, 3, 2, 4, 1, 2, air),
        ("gap", 3, 4, 2, 3, 1, 2, air), ("corridor", 4, 5, 2, 5, 1, 2, air),
        ("roof", 1, 6, 1, 5, 0, 1, concrete), ("floor", 1, 6, 1, 5, 2, 3, concrete)]
cells = [openmc.Cell(i + 1, name=n, region=box(a, b, c, d, e, f), fill=m)
         for i, (n, a, b, c, d, e, f, m) in enumerate(spec)]
geom = openmc.Geometry(openmc.Universe(cells=cells))

mesh = openmc.RegularMesh()
mesh.lower_left = (0.0, 0.0, 0.0); mesh.upper_right = (1550.0, 1900.0, 700.0)
mesh.dimension = (500, 500, 1)  # the notebook's mesh
tally = openmc.Tally(42, name='flux tally')
tally.filters = [openmc.MeshFilter(mesh)]
tally.scores = ['flux']


st = openmc.Settings()
st.run_mode = 'fixed source'
st.particles = 6000
st.batches = 5
st.output = {'tallies': False}
st.temperature = {'default': TEMP, 'method': 'nearest', 'tolerance': 1.0}
st.source = openmc.IndependentSource(space=openmc.stats.Point((550.0, 825.0, 350.0)),
                                     energy=openmc.stats.Discrete([2.5e6], [1.0]),
                                     angle=openmc.stats.Isotropic())
model = openmc.Model(geom, mats, st, openmc.Tallies([tally]))
model.export_to_model_xml(os.path.join(out, 'model.xml'))
import openmc.lib
os.chdir(out)
openmc.lib.init(args=['-s', '1'])
t = openmc.lib.tallies[42]
wws = openmc.lib.WeightWindows.from_tally(t)
t0 = time.time(); openmc.lib.run(); t_gen = time.time() - t0
wws.update_magic(t)
lb = wws.bounds[0]
print(f'NB generate 6000x5 analog: {t_gen:.1f} s; windows in {int((lb > 0).sum())}/{lb.size} cells')
openmc.lib.settings.weight_windows_on = True
openmc.lib.settings.particles = 300
t0 = time.time(); openmc.lib.run(); t_ww = time.time() - t0
print(f'NB window run 300x5: {t_ww:.1f} s')
openmc.lib.finalize()
