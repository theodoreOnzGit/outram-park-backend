"""Reference for tests/openmc_deplete_activation.rs: OpenMC's
tests/unit_tests/test_deplete_activation.py `test_activation`, with its random
radius and irradiation time fixed. Prints hex floats."""
from math import pi, log, log10
import numpy as np
import openmc
import openmc.deplete

ENERGIES = np.logspace(log10(1e-5), log10(2e7), 100)
R, DAYS = 3.0, 2.0

def model():
    openmc.reset_auto_ids()
    w = openmc.Material(name='tungsten')
    w.add_nuclide('W186', 1.0)
    w.set_density('g/cm3', 19.3)
    w.depletable = True
    w.volume = 4/3 * pi * R**3
    surf = openmc.Sphere(r=R, boundary_type='vacuum')
    m = openmc.Model(geometry=openmc.Geometry([openmc.Cell(fill=w, region=-surf)]))
    m.settings.batches = 10
    m.settings.particles = 1000
    m.settings.source = openmc.IndependentSource(
        space=openmc.stats.Point(),
        energy=openmc.stats.Discrete([1.0e6], [1.0]))
    m.settings.run_mode = 'fixed source'
    t = openmc.Tally(name='activation tally')
    t.scores = ['(n,gamma)']
    m.tallies.append(t)
    return m, w

m, w = model()
with openmc.StatePoint(m.run(output=False)) as sp:
    capture = sp.get_tally(name='activation tally').mean.flat[0]
n0 = 1e24 * w.get_nuclide_atom_densities()['W186'] * w.volume
t = DAYS * 86400
rate = n0 / (capture * t) * log(2.0)
for v in ENERGIES:
    print('ENERGY', float(v).hex())
print('CAPTURE', float(capture).hex())
print('SOURCE_RATE', float(rate).hex())
print('DENSITY', float(w.get_nuclide_atom_densities()['W186']).hex())

cases = [("direct", "direct", {}),
         ("flux", "flux", {'energies': ENERGIES}),
         ("flux_reactions", "flux", {'energies': ENERGIES, 'reactions': ['(n,gamma)']}),
         ("flux_nuclides", "flux", {'energies': ENERGIES, 'reactions': ['(n,gamma)'], 'nuclides': ['W186', 'H3']})]
for name, mode, opts in cases:
    m, w = model()
    chain = openmc.deplete.Chain()
    w186 = openmc.deplete.Nuclide('W186')
    w186.add_reaction('(n,gamma)', None, 0.0, 1.0)
    chain.add_nuclide(w186)
    op = openmc.deplete.CoupledOperator(m, chain, normalization_mode="source-rate",
                                        reaction_rate_mode=mode, reaction_rate_opts=opts)
    openmc.deplete.PredictorIntegrator(op, [t], source_rates=[rate]).integrate(output=False)
    res = openmc.deplete.Results('depletion_results.h5')
    for a in res.get_atoms(w, "W186")[1]:
        print('ATOMS', name, float(a).hex())
    # Reaction rate per atom of the first step.
    step = res[0]
    print('RATE', name, step.rates.index_mat, step.rates.index_nuc, step.rates.index_rx, [float(x).hex() for x in np.ravel(step.rates)])
