"""OpenMC v0.16.0 deck for gh:#2154: the outram-mc-libs shielded-room model
(tests/openmc_notebooks/shielded_room_weight_window.rs), run with the window
set that test builds (dumped by OUTRAM_WW_DUMP). Usage:
    python shielded_room.py <ww_file|none> <n_particles> <out_dir>
"""
import sys, os, time, numpy as np, openmc

ww_file, n_part, out = sys.argv[1], int(sys.argv[2]), sys.argv[3]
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
mesh.dimension = (31, 38, 1)
if ww_file != 'none':
    for line in open(ww_file):
        if line.startswith('dimension'):
            mesh.dimension = tuple(int(v) for v in line.split()[1:])
tally = openmc.Tally(42, name='flux tally')
tally.filters = [openmc.MeshFilter(mesh)]
tally.scores = ['flux']

st = openmc.Settings()
st.run_mode = 'fixed source'
st.particles = n_part // int(os.environ.get('OMC_BATCHES', '10'))
st.batches = int(os.environ.get('OMC_BATCHES', '10'))
st.temperature = {'default': TEMP, 'method': 'nearest', 'tolerance': 1.0}
st.source = openmc.IndependentSource(space=openmc.stats.Point((550.0, 825.0, 350.0)),
                                     energy=openmc.stats.Discrete([2.5e6], [1.0]),
                                     angle=openmc.stats.Isotropic())
if ww_file != 'none':
    hdr, rows = {}, []
    for line in open(ww_file):
        k, *v = line.split()
        if k[0].isalpha():
            hdr[k] = v
        else:
            rows.append((float(k), float(v[0])))
    lower = np.array([r[0] for r in rows]); upper = np.array([r[1] for r in rows])
    shape = tuple(mesh.dimension) + (len(hdr['energy_bounds']) - 1,)
    ww = openmc.WeightWindows(
        mesh, lower.reshape(shape, order='F'), upper_ww_bounds=upper.reshape(shape, order='F'),
        energy_bounds=[float(e) for e in hdr['energy_bounds']], particle_type='neutron',
        survival_ratio=float(hdr['survival_ratio'][0]), max_lower_bound_ratio=None,
        max_split=int(hdr['max_split'][0]), weight_cutoff=float(hdr['weight_cutoff'][0]))
    st.weight_windows = [ww]
    st.weight_windows_on = True

events = openmc.Tally(43, name='events')
events.scores = ['events']
model = openmc.Model(geom, mats, st, openmc.Tallies([tally, events]))
t0 = time.time()
model.run(cwd=out, output=False, threads=1)
print(f'OPENMC n={n_part} ww={ww_file != "none"} wall={time.time() - t0:.2f} s')
