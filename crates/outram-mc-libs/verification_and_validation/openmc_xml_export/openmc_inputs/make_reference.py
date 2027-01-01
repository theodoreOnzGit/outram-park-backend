"""Write the reference model.xml files with OpenMC's own Python API.

OpenMC v0.16.0 (commit 617d35a, the workspace's `upstream/openmc`). The same
models are built with `outrammc` in `tests/openmc_xml_export.rs`, which
compares byte for byte. Run from this directory:

    PYTHONPATH=<openmc source> python make_reference.py

No nuclear data is needed: nothing is transported.
"""
import openmc


def pin_cell():
    """A UO2 pin in water on a 3x3 lattice with an outer universe."""
    openmc.reset_auto_ids()
    uo2 = openmc.Material(name='uo2')
    uo2.add_nuclide('U235', 0.00075)
    uo2.add_nuclide('U238', 0.0222)
    uo2.add_nuclide('O16', 0.046)
    uo2.set_density('g/cm3', 10.4)
    water = openmc.Material(name='water')
    water.add_nuclide('H1', 2.0)
    water.add_nuclide('O16', 1.0)
    water.set_density('g/cm3', 0.997)
    water.add_s_alpha_beta('c_H_in_H2O')
    steel = openmc.Material()
    steel.add_nuclide('Fe56', 0.0837)
    steel.volume = 12.5

    fuel_or = openmc.ZCylinder(r=0.39)
    clad_or = openmc.ZCylinder(r=0.46)
    fuel = openmc.Cell(fill=uo2, region=-fuel_or)
    clad = openmc.Cell(fill=steel, region=+fuel_or & -clad_or)
    clad.temperature = 600.0
    moderator = openmc.Cell(name='moderator', fill=water, region=+clad_or)
    pin = openmc.Universe(cells=[fuel, clad, moderator])
    empty = openmc.Universe(cells=[openmc.Cell(fill=water)])

    lattice = openmc.RectLattice()
    lattice.lower_left = (-1.89, -1.89)
    lattice.pitch = (1.26, 1.26)
    lattice.universes = [[pin, pin, pin], [pin, empty, pin], [pin, pin, pin]]
    lattice.outer = empty

    left = openmc.XPlane(-1.89, boundary_type='reflective')
    right = openmc.XPlane(1.89, boundary_type='reflective')
    front = openmc.YPlane(-1.89, boundary_type='reflective')
    back = openmc.YPlane(1.89, boundary_type='reflective')
    bottom = openmc.ZPlane(-10.0, boundary_type='vacuum')
    top = openmc.ZPlane(10.0, boundary_type='vacuum')
    core = openmc.Cell(fill=lattice, region=+left & -right & +front & -back & +bottom & -top)
    geometry = openmc.Geometry([core])

    settings = openmc.Settings()
    settings.run_mode = 'eigenvalue'
    settings.particles = 1000
    settings.batches = 10
    settings.inactive = 2
    settings.seed = 7
    settings.source = openmc.IndependentSource(
        space=openmc.stats.Box((-1.89, -1.89, -10.0), (1.89, 1.89, 10.0)),
        constraints={'fissionable': True})
    return openmc.Model(geometry=geometry, settings=settings)


def shapes():
    """Every surface type, unions, complements, translation, rotation, a 3-D
    lattice and both hexagonal orientations."""
    openmc.reset_auto_ids()
    mat = openmc.Material()
    mat.add_nuclide('C12', 0.08)
    mat.add_nuclide('C13', 1.0e-5, 'wo')

    ball = openmc.Sphere(r=1.0)
    off = openmc.Sphere(x0=3.0, y0=0.5, z0=-0.25, r=0.5)
    plane = openmc.Plane(a=1.0, b=1.0, c=0.0, d=2.0)
    xc = openmc.XCylinder(y0=0.1, z0=0.2, r=0.3)
    yc = openmc.YCylinder(x0=0.1, z0=0.2, r=0.3)
    zc = openmc.ZCylinder(x0=1e-5, y0=1e16, r=0.3)
    cone = openmc.ZCone(x0=0.0, y0=0.0, z0=5.0, r2=0.25)
    xcone = openmc.XCone(x0=1.0, y0=0.0, z0=0.0, r2=0.5)
    ycone = openmc.YCone(x0=0.0, y0=1.0, z0=0.0, r2=0.5)
    quad = openmc.Quadric(a=1.0, b=1.0, c=1.0, k=-4.0)
    xt = openmc.XTorus(a=3.0, b=1.0, c=0.5)
    yt = openmc.YTorus(a=3.0, b=1.0, c=0.5)
    zt = openmc.ZTorus(a=3.0, b=1.0, c=0.5)

    inner = openmc.Universe(cells=[
        openmc.Cell(fill=mat, region=-ball),
        openmc.Cell(region=+ball),
    ])
    a = openmc.Cell(fill=inner, region=-ball | -off & -plane)
    a.translation = (1.0, 0.0, -2.0)
    a.rotation = (0.0, 0.0, 30.0)
    b = openmc.Cell(fill=mat, region=~(-ball | -off) & (+xc | +yc) & +zc)
    c = openmc.Cell(fill=mat, region=(-cone & -xcone) | (-ycone & -quad) | (-xt & -yt & -zt))
    c.temperature = 900.0

    ball_u = openmc.Universe(cells=[openmc.Cell(fill=mat, region=-openmc.Sphere(r=0.4)),
                                    openmc.Cell(fill=mat)])
    other = openmc.Universe(cells=[openmc.Cell(fill=mat)])

    rect = openmc.RectLattice()
    rect.lower_left = (-1.0, -1.0, -1.0)
    rect.pitch = (1.0, 1.0, 1.0)
    rect.universes = [[[ball_u, other], [other, ball_u]], [[other, ball_u], [ball_u, other]]]

    hex_y = openmc.HexLattice()
    hex_y.center = (0.0, 0.0)
    hex_y.pitch = (1.0,)
    hex_y.universes = [[ball_u] * 11 + [other], [other] + [ball_u] * 5, [other]]
    hex_y.outer = other

    hex_x = openmc.HexLattice()
    hex_x.orientation = 'x'
    hex_x.center = (0.0, 0.0, 1.0)
    hex_x.pitch = (1.0, 2.0)
    level = [[ball_u] * 5 + [other], [other]]
    hex_x.universes = [level, level]

    d = openmc.Cell(fill=rect, region=-openmc.Sphere(x0=10.0, r=1.0))
    e = openmc.Cell(fill=hex_y, region=-openmc.Sphere(x0=20.0, r=3.0))
    f = openmc.Cell(fill=hex_x, region=-openmc.Sphere(x0=30.0, r=3.0, boundary_type='vacuum'))
    geometry = openmc.Geometry([a, b, c, d, e, f])

    settings = openmc.Settings()
    settings.run_mode = 'fixed source'
    settings.particles = 500
    settings.batches = 4
    settings.source = openmc.IndependentSource(
        space=openmc.stats.Point((0.0, 0.5, 0.0)),
        energy=openmc.stats.Discrete([2.53e-2], [1.0]))
    return openmc.Model(geometry=geometry, settings=settings)


def boundaries():
    """Periodic pair, albedo, white, escaped names, a Watt source and an
    anti-clockwise complement."""
    openmc.reset_auto_ids()
    mat = openmc.Material(name='a<b> & "c"')
    mat.add_nuclide('Pu239', 0.02)
    mat.set_density('atom/b-cm', 0.05)

    left = openmc.XPlane(-5.0, boundary_type='periodic')
    right = openmc.XPlane(5.0, boundary_type='periodic')
    left.periodic_surface = right
    front = openmc.YPlane(-5.0, boundary_type='white')
    back = openmc.YPlane(5.0, boundary_type='reflective', albedo=0.75)
    bottom = openmc.ZPlane(-5.0, boundary_type='vacuum')
    top = openmc.ZPlane(5.0, boundary_type='vacuum')
    ball = openmc.Sphere(r=1.2345678901234567)

    box = +left & -right & +front & -back & +bottom & -top
    a = openmc.Cell(fill=mat, region=-ball)
    b = openmc.Cell(name='rest', fill=None, region=box & ~(-ball))
    geometry = openmc.Geometry([a, b])

    settings = openmc.Settings()
    settings.particles = 100
    settings.batches = 3
    settings.inactive = 1
    settings.generations_per_batch = 2
    settings.ptables = False
    settings.source = openmc.IndependentSource(
        space=openmc.stats.Box((-5.0, -5.0, -5.0), (5.0, 5.0, 5.0)),
        energy=openmc.stats.Watt(1.0e6, 2.5e-6), strength=2.5)
    settings.run_mode = 'eigenvalue'
    return openmc.Model(geometry=geometry, settings=settings)


def hex_padding():
    """Hex lattices of 2 to 5 rings, both orientations, mixed-width ids."""
    openmc.reset_auto_ids()
    mat = openmc.Material()
    mat.add_nuclide('C12', 0.08)
    wide = openmc.Universe(universe_id=100, cells=[openmc.Cell(fill=mat)])
    narrow = openmc.Universe(universe_id=7, cells=[openmc.Cell(fill=mat)])
    cells = []
    for orientation in ('y', 'x'):
        for n_rings in range(2, 6):
            lat = openmc.HexLattice()
            lat.orientation = orientation
            lat.center = (0.0, 0.0)
            lat.pitch = (1.0,)
            rings = []
            for r in range(n_rings - 1):
                size = 6 * (n_rings - 1 - r)
                rings.append([wide if k % 4 == r else narrow for k in range(size)])
            rings.append([wide])
            lat.universes = rings
            sphere = openmc.Sphere(x0=20.0 * len(cells), r=1.0)
            cells.append(openmc.Cell(fill=lat, region=-sphere))
    settings = openmc.Settings()
    settings.particles = 10
    settings.batches = 1
    settings.inactive = 0
    return openmc.Model(geometry=openmc.Geometry(cells), settings=settings)


def tallies():
    """Each tally filter and score spelling that outrammc writes."""
    openmc.reset_auto_ids()
    fuel = openmc.Material()
    fuel.add_nuclide('U235', 0.02)
    water = openmc.Material()
    water.add_nuclide('H1', 0.06)
    ball = openmc.Sphere(r=1.0)
    out = openmc.Sphere(r=5.0, boundary_type='vacuum')
    a = openmc.Cell(fill=fuel, region=-ball)
    b = openmc.Cell(fill=water, region=+ball & -out)
    geometry = openmc.Geometry([a, b])

    settings = openmc.Settings()
    settings.particles = 100
    settings.batches = 2
    settings.inactive = 0

    mesh = openmc.RegularMesh()
    mesh.dimension = (2, 3, 4)
    mesh.lower_left = (-5.0, -5.0, -5.0)
    mesh.upper_right = (5.0, 5.0, 5.0)

    # Filters are made where they are first used: outrammc numbers them so.
    cells = openmc.CellFilter([a, b])
    energy = openmc.EnergyFilter([0.0, 0.625, 20.0e6])
    first = openmc.Tally()
    first.filters = [cells, energy]
    first.scores = ['flux', 'total', 'fission', 'absorption', 'nu-fission', 'kappa-fission']
    second = openmc.Tally(name='second')
    second.filters = [openmc.MaterialFilter([water, fuel]), energy,
                      openmc.EnergyoutFilter([0.0, 1.0, 2.0e7])]
    second.scores = ['scatter', 'nu-scatter', 'events']
    second.estimator = 'analog'
    third = openmc.Tally()
    third.filters = [openmc.MeshFilter(mesh), openmc.UniverseFilter([geometry.root_universe])]
    third.scores = ['flux', '(n,gamma)', 'delayed-nu-fission', 'prompt-nu-fission',
                    'inverse-velocity', 'decay-rate', 'fission-q-prompt',
                    'fission-q-recoverable']
    third.estimator = 'collision'
    fourth = openmc.Tally()
    fourth.filters = [openmc.SurfaceFilter([out, ball]), openmc.MuFilter([-1.0, 0.0, 1.0]),
                      openmc.PolarFilter([0.0, 1.5707963267948966, 3.141592653589793]),
                      openmc.AzimuthalFilter([-3.141592653589793, 0.0, 3.141592653589793]),
                      openmc.TimeFilter([0.0, 1.0e-6, 1.0])]
    fourth.scores = ['current']
    fifth = openmc.Tally()
    fifth.nuclides = ['U235', 'total']
    fifth.scores = ['fission', '(n,2n)', '(n,n1)']
    return openmc.Model(geometry=geometry, settings=settings,
                        tallies=openmc.Tallies([first, second, third, fourth, fifth]))


def source_distributions():
    model = pin_cell()
    s = openmc.stats
    model.settings.source = [
        openmc.IndependentSource(
            space=s.CartesianIndependent(s.Uniform(-1.0, 1.0), s.Uniform(-0.5, 0.5), s.Uniform(0.0, 2.0)),
            angle=s.Monodirectional((0.0, 0.6, 0.8)),
            energy=s.Uniform(1.0e5, 2.0e6), time=s.Uniform(0.0, 1.0e-6)),
        openmc.IndependentSource(
            space=s.CylindricalIndependent(s.Uniform(0.0, 0.3), s.Uniform(0.0, 6.283185307179586),
                                           s.Uniform(-1.0, 1.0), origin=(0.1, 0.2, 0.3)),
            energy=s.Maxwell(1.3e6), strength=0.5),
        openmc.IndependentSource(
            space=s.SphericalIndependent(s.Uniform(0.0, 0.3), s.Uniform(-1.0, 1.0),
                                         s.Uniform(0.0, 6.283185307179586)),
            energy=s.Watt(0.965e6, 2.29e-6), strength=0.25),
    ]
    return model


def source_more():
    model = pin_cell()
    s = openmc.stats
    model.settings.source = [
        openmc.IndependentSource(
            space=s.PointCloud([(0.0, 0.0, 0.0), (0.1, -0.2, 0.3)], [1.0, 3.0]),
            angle=s.PolarAzimuthal(s.Uniform(0.0, 1.0), s.Uniform(0.0, 6.283185307179586),
                                   reference_uvw=(0.0, 3.0, 4.0), reference_vwu=(1.0, 1.0, 0.0)),
            energy=s.Discrete([1.0e6, 2.0e6], [0.25, 0.75], bias=[0.5, 0.5]),
            time=s.PowerLaw(1.0e-9, 1.0e-6, 2.5)),
        openmc.IndependentSource(
            space=s.PointCloud([(0.0, 0.0, 0.0), (0.1, -0.2, 0.3)], [2.0, 1.0], bias=[1.0, 1.0]),
            energy=s.Tabular([1.0e3, 1.0e5, 2.0e6], [1.0, 2.0, 0.5], 'log-log'),
            time=s.Normal(1.0e-6, 1.0e-7, lower=0.0)),
        openmc.IndependentSource(
            space=s.Point((0.0, 0.0, 0.0)),
            energy=s.Mixture([0.4, 0.6], [s.Discrete([1.0e6], [1.0]),
                                          s.Uniform(1.0e5, 2.0e5, bias=s.PowerLaw(1.0e5, 2.0e5, 1.0))],
                             bias=[0.5, 0.5]),
            time=s.Normal(0.0, 1.0e-7)),
        openmc.IndependentSource(
            space=s.Point((0.0, 0.0, 0.0)),
            energy=s.Watt(0.965e6, 2.29e-6, bias=s.Maxwell(1.3e6)),
            time=s.Discrete([0.0, 1.0e-6], [0.5, 0.5])),
    ]
    return model


def benchmark_material(name, rows):
    m = openmc.Material(name=name)
    for nuclide, density in rows:
        m.add_nuclide(nuclide, density)
    m.set_density('sum')
    return m


def benchmark_settings(model, lo, hi):
    model.settings.particles = 1000
    model.settings.batches = 10
    model.settings.inactive = 2
    model.settings.source = openmc.IndependentSource(
        space=openmc.stats.Box(lo, hi))
    return model


def godiva():
    """HEU-MET-FAST-001 as `outram_mc_libs::vv::godiva` holds it."""
    openmc.reset_auto_ids()
    heu = benchmark_material('HEU', [('U234', 4.9184e-4), ('U235', 4.4994e-2),
                                     ('U238', 2.4984e-3)])
    surface = openmc.Sphere(r=8.7407, boundary_type='vacuum')
    cell = openmc.Cell(fill=heu, region=-surface)
    cell.temperature = 293.6
    model = openmc.Model(geometry=openmc.Geometry([cell]))
    return benchmark_settings(model, (-8.7407,) * 3, (8.7407,) * 3)


def jemima():
    """IEU-MET-FAST-002 as `outram_mc_libs::vv::jemima` holds it."""
    openmc.reset_auto_ids()
    core = benchmark_material('oralloy core', [
        ('U234', 8.4430e-05), ('U235', 7.7777e-03), ('U238', 3.9671e-02)])
    reflector = benchmark_material('natural uranium reflector', [
        ('U234', 2.6433e-06), ('U235', 3.4603e-04), ('U238', 4.7711e-02)])
    bottom = openmc.ZPlane(0.0, boundary_type='vacuum')
    core_floor = openmc.ZPlane(7.62)
    core_ceiling = openmc.ZPlane(39.571)
    top = openmc.ZPlane(47.0894, boundary_type='vacuum')
    core_side = openmc.ZCylinder(r=19.05)
    outer = openmc.ZCylinder(r=26.6446, boundary_type='vacuum')

    def cell(material, region):
        c = openmc.Cell(fill=material, region=region)
        c.temperature = 293.6
        return c

    model = openmc.Model(geometry=openmc.Geometry([
        cell(reflector, +bottom & -core_floor & -outer),
        cell(core, +core_floor & -core_ceiling & -core_side),
        cell(reflector, +core_floor & -core_ceiling & +core_side & -outer),
        cell(reflector, +core_ceiling & -top & -outer),
    ]))
    model.materials = openmc.Materials([core, reflector])
    return benchmark_settings(model, (-19.05, -19.05, 7.62), (19.05, 19.05, 39.571))


if __name__ == '__main__':
    for name, build in [('pin_cell', pin_cell), ('shapes', shapes),
                        ('boundaries', boundaries), ('hex_padding', hex_padding),
                        ('tallies', tallies),
                        ('source_distributions', source_distributions),
                        ('source_more', source_more), ('godiva', godiva),
                        ('jemima', jemima)]:
        model = build()
        model.export_to_model_xml(f'{name}.xml')
        print('wrote', f'{name}.xml')
    model = pin_cell()
    openmc.Materials(model.geometry.get_all_materials().values()).export_to_xml(
        'pin_cell_materials.xml')
    model.geometry.export_to_xml('pin_cell_geometry.xml')
    model.settings.export_to_xml('pin_cell_settings.xml')
    openmc.reset_auto_ids()
    tallies().tallies.export_to_xml('tallies_separate.xml')
