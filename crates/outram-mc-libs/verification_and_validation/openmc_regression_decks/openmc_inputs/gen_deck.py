"""Write OpenMC regression decks as `outrammc` Rust tests (gh:#2201).

For each test name: run its `inputs_true.dat` through libopenmc (run_deck.py)
for the atom densities and the k of every generation, parse the geometry with
OpenMC's own Python API, and emit one Rust test. A deck that needs something
`outrammc` does not express is refused with the reason, never dropped.

usage: gen_deck.py <regression_tests dir> <libopenmc.so> <petir shim> \
           <output .rs> <name>...
with OPENMC_CROSS_SECTIONS set and openmc importable.
"""
import re
import math
import os
import pathlib
import subprocess
import sys
import tempfile
import xml.etree.ElementTree as ET

import h5py
import openmc

HERE = pathlib.Path(__file__).resolve().parent


class Unsupported(Exception):
    pass


def row_text(names, short):
    """One lattice row. A uniform row is `vec![u.clone(); n]`; in a big lattice
    other rows are run-length encoded too, because rustc needs tens of minutes
    for a literal of thousands of `clone()`s."""
    runs = []
    for n in names:
        if runs and runs[-1][0] == n:
            runs[-1][1] += 1
        else:
            runs.append([n, 1])
    if len(runs) == 1 and runs[0][1] > 1:
        return f"vec![{runs[0][0]}.clone(); {runs[0][1]}]"
    if short:
        return "vec![" + ", ".join(f"{n}.clone()" for n in names) + "]"
    return "[" + ", ".join(f"vec![{n}.clone(); {c}]" for n, c in runs) + "].concat()"


def universe_rows(planes):
    """A rect lattice's universes as Python writes them: top row first. `planes`
    are z low to high; each is its rows, top first. One plane is a 2-D list."""
    short = sum(len(row) for plane in planes for row in plane) <= 1000
    text = ["vec![" + ", ".join(row_text(row, short) for row in plane) + "]" for plane in planes]
    return text[0] if len(text) == 1 else "vec![" + ", ".join(text) + "]"


def num(x):
    x = float(x)
    if math.isinf(x):
        return "f64::INFINITY" if x > 0 else "f64::NEG_INFINITY"
    text = repr(x)
    return text if ("." in text or "e" in text) else text + ".0"


def cm(x):
    return f"cm({num(x)})"


def short(x):
    """Whether `x` survives `uom`'s metres (see `pyapi::as_written`)."""
    # At most 15 significant digits: `as_written` then returns the written
    # value. ~~Also any repr of 17 characters~~ (2026-12-24): a radius of
    # 7.061224489795918 came back ...919 and moved `void`'s tracks.
    mantissa = repr(float(x)).split("e")[0].lstrip("-").replace(".", "")
    return len(mantissa.strip("0")) <= 15


def bound_nuclides(table):
    """The nuclides a thermal table applies to, from the library."""
    library = openmc.data.DataLibrary.from_xml()
    entry = library.get_by_material(table, data_type="thermal")
    with h5py.File(entry["path"]) as f:
        return [n.decode() for n in f[table].attrs["nuclides"]]


def surface(s):
    bc = {"transmission": "OPEN", "vacuum": "outrammc::BoundaryType::Vacuum",
          "reflective": "outrammc::BoundaryType::Reflective", "white": "outrammc::BoundaryType::White",
          "periodic": "outrammc::BoundaryType::Periodic"}
    if s.boundary_type not in bc:
        raise Unsupported(f"{s.boundary_type} boundary")
    edge = "" if s.boundary_type == "transmission" else f".boundary_type({bc[s.boundary_type]})"
    c = s.coefficients
    g = lambda *keys: [c[k] for k in keys]
    kind = s.type
    exact = all(short(v) for v in c.values())
    if exact and kind in ("x-plane", "y-plane", "z-plane"):
        return f"outrammc::{kind[0].upper()}Plane({cm(c[kind[0] + '0'])})" + edge
    if exact and kind == "sphere":
        x, y, z, r = g("x0", "y0", "z0", "r")
        return f"outrammc::SphereAt([{cm(x)}, {cm(y)}, {cm(z)}], {cm(r)})" + edge
    if exact and kind == "z-cylinder":
        x, y, r = g("x0", "y0", "r")
        return f"outrammc::ZCylinderAt({cm(x)}, {cm(y)}, {cm(r)})" + edge
    raw = {
        "x-plane": ("XPlane", ["x0"], ["x0"]),
        "y-plane": ("YPlane", ["y0"], ["y0"]),
        "z-plane": ("ZPlane", ["z0"], ["z0"]),
        "sphere": ("Sphere", "x0 y0 z0 r".split(), "x0 y0 z0 r".split()),
        "z-cylinder": ("ZCylinder", "x0 y0 r".split(), "x0 y0 r".split()),
        "plane": ("Plane", "a b c d".split(), "a b c d".split()),
        "x-cylinder": ("XCylinder", "y0 z0 r".split(), "y0 z0 r".split()),
        "y-cylinder": ("YCylinder", "x0 z0 r".split(), "x0 z0 r".split()),
        "x-cone": ("XCone", "x0 y0 z0 r2".split(), "x0 y0 z0 r_sq".split()),
        "y-cone": ("YCone", "x0 y0 z0 r2".split(), "x0 y0 z0 r_sq".split()),
        "z-cone": ("ZCone", "x0 y0 z0 r2".split(), "x0 y0 z0 r_sq".split()),
        "quadric": ("Quadric", list("abcdefghjk"), list("abcdefghjk")),
        "x-torus": ("XTorus", "x0 y0 z0 a b c".split(), "x0 y0 z0 a b c".split()),
        "y-torus": ("YTorus", "x0 y0 z0 a b c".split(), "x0 y0 z0 a b c".split()),
        "z-torus": ("ZTorus", "x0 y0 z0 a b c".split(), "x0 y0 z0 a b c".split()),
    }
    if kind not in raw:
        raise Unsupported(f"surface {kind}")
    name, keys, fields = raw[kind]
    # `cm_exact` keeps every digit; `cm()` would go through metres.
    v = {f: f"cm_exact({num(c[k])})" for f, k in zip(fields, keys)}
    if name in ("Plane",):
        args = [num(c["a"]), num(c["b"]), num(c["c"]), v["d"]]
    elif name == "Quadric":
        args = [num(c[k]) for k in keys]
    elif name.endswith("Cone"):
        args = [v["x0"], v["y0"], v["z0"], num(c["r2"])]
    elif name == "Sphere":
        # One type for all three: `cm_exact` throughout the centre.
        name = "SphereAt"
        args = [f"[{v['x0']}, {v['y0']}, {v['z0']}]", v["r"]]
    elif name == "ZCylinder":
        name = "ZCylinderAt"
        args = [v["x0"], v["y0"], v["r"]]
    else:
        args = [v[f] for f in fields]
    return f"outrammc::{name}({', '.join(args)})" + edge


def region(r, surfaces):
    if isinstance(r, openmc.Halfspace):
        sign = "-" if r.side == "-" else "!"
        return f"{sign}&s{surfaces[r.surface.id]}"
    if isinstance(r, openmc.Intersection):
        return "(" + " & ".join(region(x, surfaces) for x in r) + ")"
    if isinstance(r, openmc.Union):
        return "(" + " | ".join(region(x, surfaces) for x in r) + ")"
    if isinstance(r, openmc.Complement):
        return f"!({region(r.node, surfaces)})"
    raise Unsupported(f"region {type(r).__name__}")


SCORES = {"flux": "Flux", "total": "Total", "fission": "Fission", "absorption": "Absorption", "(n,gamma)": "NGamma",
          "nu-fission": "NuFission", "kappa-fission": "KappaFission", "scatter": "Scatter",
          "current": "Current", "delayed-nu-fission": "DelayedNuFission", "prompt-nu-fission": "PromptNuFission",
          "inverse-velocity": "InverseVelocity", "decay-rate": "DecayRate", "fission-q-prompt": "FissionQPrompt",
          "nu-scatter": "NuScatter", "events": "Events", "fission-q-recoverable": "FissionQRecoverable",
          "elastic": "ScatterN", "(n,2n)": "Mt(16)", "(n,3n)": "Mt(17)", "(n,n1)": "Mt(51)", "(n,p)": "Mt(103)", "H1-production": "Mt(203)", "H2-production": "Mt(204)",
          "H3-production": "Mt(205)", "He3-production": "Mt(206)", "He4-production": "Mt(207)", "heating": "Mt(301)",
          "damage-energy": "Mt(444)", "ifp-time-numerator": "IfpTimeNumerator",
          "ifp-beta-numerator": "IfpBetaNumerator", "ifp-denominator": "IfpDenominator"}

# What the analog estimator of the port computes.
ANALOG_SCORES = {"flux", "total", "scatter", "nu-scatter", "absorption", "fission", "nu-fission",
                 "prompt-nu-fission", "delayed-nu-fission", "events", "inverse-velocity", "kappa-fission",
                 "fission-q-prompt", "fission-q-recoverable", "elastic", "(n,2n)", "(n,3n)", "(n,n1)", "(n,p)", "decay-rate", "(n,gamma)"}


def estimator_of(tally):
    """`Tally::from_xml`'s choice (`src/tallies/tally.cpp`)."""
    if any(s.startswith("ifp-") for s in tally.scores):
        if any(type(f) is not openmc.DelayedGroupFilter for f in tally.filters):
            raise Unsupported("filtered IFP tally")
        return "collision"
    if (any(type(f) in (openmc.EnergyoutFilter, openmc.LegendreFilter) for f in tally.filters)
            or "nu-scatter" in tally.scores or tally.estimator == "analog"):
        return "analog"
    return tally.estimator


def tally_filter(f, materials):
    if type(f) is openmc.CellFilter:
        ids = ", ".join(str(int(b)) for b in f.bins)
        return ("match cells.cell_filter(&[" + ids + "]) { Ok(f) => f, Err(id) => panic!(\"no cell {id}\") }")
    if type(f) in (openmc.CellFromFilter, openmc.CellBornFilter):
        ids = ", ".join(str(int(b)) for b in f.bins)
        kind = "CellFrom" if type(f) is openmc.CellFromFilter else "CellBorn"
        return ("match cells.cell_filter(&[" + ids + "]) { Ok(FilterKind::Cell(c)) => "
                f"FilterKind::{kind}({kind}Filter {{ cells: c.cell_indices }}), other => panic!(\"{{other:?}}\") }}")
    if type(f) is openmc.TimeFilter:
        return f"FilterKind::Time(TimeFilter {{ bounds: vec![{', '.join(num(e) for e in f.values)}] }})"
    if type(f) in (openmc.PolarFilter, openmc.AzimuthalFilter):
        kind = "Polar" if type(f) is openmc.PolarFilter else "Azimuthal"
        return f"FilterKind::{kind}({kind}Filter {{ edges: vec![{', '.join(num(e) for e in f.values)}] }})"
    if type(f) is openmc.CollisionFilter:
        return f"FilterKind::Collision(CollisionFilter {{ bins: vec![{', '.join(str(int(b)) for b in f.bins)}] }})"
    if type(f) is openmc.SurfaceFilter:
        missing = [int(b) for b in f.bins if int(b) not in SURFACE_NAMES]
        if missing:
            raise Unsupported("surface filter over an unused surface")
        names = ", ".join(f"&{SURFACE_NAMES[int(b)]}" for b in f.bins)
        return (f"match cells.surface_filter(&[{names}]) {{ Some(f) => f, None => panic!(\"surface not in the geometry\") }}")
    if type(f) is openmc.MuSurfaceFilter:
        return f"FilterKind::MuSurface(MuSurfaceFilter {{ bins: vec![{', '.join(num(e) for e in f.values)}] }})"
    if type(f) is openmc.MaterialFilter:
        ids = [m.id for m in materials]
        return ("FilterKind::Material(MaterialFilter { material_indices: vec!["
                + ", ".join(str(ids.index(int(b))) for b in f.bins) + "] })")
    if type(f) is openmc.MaterialFromFilter:
        ids = [m.id for m in materials]
        return ("FilterKind::MaterialFrom(MaterialFromFilter { materials: vec!["
                + ", ".join(str(ids.index(int(b))) for b in f.bins) + "] })")
    if type(f) is openmc.EnergyoutFilter:
        return f"FilterKind::EnergyOut(EnergyOutFilter {{ bins: vec![{', '.join(num(e) for e in f.values)}] }})"
    if type(f) is openmc.MuFilter:
        return f"FilterKind::Mu(MuFilter {{ bounds: vec![{', '.join(num(e) for e in f.values)}] }})"
    if type(f) is openmc.LegendreFilter:
        return f"FilterKind::Legendre(LegendreFilter {{ order: {int(f.order)} }})"
    if type(f) is openmc.ParticleProductionFilter:
        if [str(p) for p in f.particles] != ["neutron"]:
            raise Unsupported("particle-production filter beyond neutrons")
        energies = ", ".join(num(e) for e in (f.energies if f.energies is not None else []))
        return ("FilterKind::ParticleProduction(ParticleProductionFilter { particles: "
                f"vec![ParticleType::Neutron], energy_bins: vec![{energies}] }})")
    if type(f) is openmc.DelayedGroupFilter:
        return f"FilterKind::DelayedGroup(DelayedGroupFilter {{ groups: vec![{', '.join(str(int(b) - 1) for b in f.bins)}] }})"
    if type(f) is openmc.UniverseFilter:
        missing = [int(b) for b in f.bins if int(b) not in UNIVERSE_NAMES]
        if missing:
            raise Unsupported("universe filter over an unused or copied universe")
        names = ", ".join(f"&{UNIVERSE_NAMES[int(b)]}" for b in f.bins)
        return f"match cells.universe_filter(&[{names}]) {{ Ok(f) => f, Err(n) => panic!(\"universe {{n}} not in the geometry\") }}"
    if type(f) is openmc.EnergyFilter:
        edges = list(f.values)
        return f"FilterKind::Energy(EnergyFilter {{ bins: vec![{', '.join(num(e) for e in edges)}] }})"
    if type(f) in (openmc.MeshFilter, openmc.MeshSurfaceFilter, openmc.MeshBornFilter):
        mesh = f.mesh
        arrays = lambda v: ", ".join(num(x) for x in v)
        grid = lambda v: f"vec![{arrays(v)}]"
        point = lambda v: f"Position::new({arrays(v)})"
        if type(mesh) is openmc.RegularMesh:
            dims = list(mesh.dimension) + [1] * (3 - len(mesh.dimension))
            lower = list(mesh.lower_left)
            upper = list(mesh.upper_right)
            # A mesh of one or two dimensions covers the rest of space in the others.
            lower += [-1.0e300] * (3 - len(lower))
            upper += [1.0e300] * (3 - len(upper))
            mesh_kind = (f"MeshKind::Regular(RegularMesh {{ lower_left: [{arrays(lower)}], "
                         f"upper_right: [{arrays(upper)}], dimension: [{', '.join(str(int(n)) for n in dims)}] }})")
        elif type(mesh) is openmc.RectilinearMesh:
            mesh_kind = (f"MeshKind::Rectilinear(RectilinearMesh {{ grid: [{grid(mesh.x_grid)}, "
                         f"{grid(mesh.y_grid)}, {grid(mesh.z_grid)}] }})")
        elif type(mesh) is openmc.CylindricalMesh:
            mesh_kind = (f"MeshKind::Cylindrical(CylindricalMesh {{ r_grid: {grid(mesh.r_grid)}, "
                         f"phi_grid: {grid(mesh.phi_grid)}, z_grid: {grid(mesh.z_grid)}, origin: {point(mesh.origin)} }})")
        elif type(mesh) is openmc.SphericalMesh:
            mesh_kind = (f"MeshKind::Spherical(SphericalMesh {{ r_grid: {grid(mesh.r_grid)}, "
                         f"theta_grid: {grid(mesh.theta_grid)}, phi_grid: {grid(mesh.phi_grid)}, origin: {point(mesh.origin)} }})")
        else:
            raise Unsupported(f"{type(mesh).__name__}")
        if type(f) is openmc.MeshSurfaceFilter:
            flat = type(mesh) is openmc.RegularMesh and len(mesh.dimension) < 3
            if f.translation is not None or f.rotation is not None:
                raise Unsupported("surface current on a moved mesh")
            axes = f".with_dimensions({len(mesh.dimension)})" if flat else ""
            return f"FilterKind::MeshSurface(match MeshSurfaceFilter::new({mesh_kind}) {{ Ok(f) => f.with_openmc_raytrace(){axes}, Err(e) => panic!(\"{{e}}\") }})"
        shift, turn = f.translation, getattr(f, "rotation", None)
        if type(f) is openmc.MeshBornFilter:
            if shift is not None or turn is not None:
                raise Unsupported("moved mesh-born filter")
            return f"FilterKind::MeshBorn(MeshBornFilter {{ mesh: {mesh_kind} }})"
        if shift is None and turn is None:
            return f"FilterKind::Mesh(MeshFilter {{ mesh: {mesh_kind} }})"
        if turn is not None and len(turn) != 3:
            raise Unsupported("mesh rotation given as a matrix")
        shift = [0.0, 0.0, 0.0] if shift is None else list(shift)
        turn = "None" if turn is None else f"Some([{arrays(turn)}])"
        return f"FilterKind::TransformedMesh(TransformedMeshFilter::new({mesh_kind}, [{arrays(shift)}], {turn}))"
    if type(f) is openmc.ReactionFilter:
        mts = [openmc.data.REACTION_MT[b] if isinstance(b, str) else int(b) for b in f.bins]
        return f"FilterKind::Reaction(ReactionFilter {{ bins: vec![{', '.join(map(str, mts))}] }})"
    if type(f) is openmc.EnergyFunctionFilter:
        kind = {"histogram": "Histogram", "linear-linear": "LinLin", "linear-log": "LinLog",
                "log-linear": "LogLin", "log-log": "LogLog", "quadratic": "Quadratic", "cubic": "Cubic"}[f.interpolation]
        values = lambda v: ", ".join(num(x) for x in v)
        return (f"match EnergyFunctionFilter::new(vec![{values(f.energy)}], vec![{values(f.y)}])"
                f".and_then(|f| f.with_interpolation(Interpolation::{kind})) "
                "{ Ok(f) => FilterKind::EnergyFunction(f), Err(e) => panic!(\"{e}\") }")
    if type(f) is openmc.DistribcellFilter:
        cell = int(f.bins[0])
        return f"match cells.distribcell_filter({cell}) {{ Some(f) => f, None => panic!(\"no cell {cell}\") }}"
    if type(f) is openmc.CellInstanceFilter:
        pairs = ", ".join(f"({int(c)}, {int(i)})" for c, i in f.bins)
        return f"match cells.cell_instance_filter(&[{pairs}]) {{ Ok(f) => f, Err(id) => panic!(\"no cell {{id}}\") }}"
    if type(f) is openmc.SphericalHarmonicsFilter:
        if f.cosine != "particle":
            raise Unsupported("scattering-cosine spherical harmonics")
        return f"FilterKind::OpenMcSphericalHarmonics(OpenMcSphericalHarmonicsFilter {{ order: {int(f.order)} }})"
    raise Unsupported(f"tally filter {type(f).__name__}")


# The Rust variable of each surface id of the deck being emitted.
SURFACE_NAMES = {}
# The Rust variable of each universe id written once.
UNIVERSE_NAMES = {}


def tally_list(model, references):
    """The assertable tallies, and why each other one is left out."""
    out, skipped = [], []
    for tally in model.tallies:
        try:
            out.append(one_tally(model, references, tally))
        except Unsupported as why:
            skipped.append(f"tally {tally.id}: {why}")
    return ", ".join(out), skipped


def one_tally(model, references, tally):
    if any(type(f) is openmc.DistribcellFilter for f in tally.filters):
        if any(c.fill_type == "distribmat" for c in model.geometry.get_all_cells().values()):
            raise Unsupported("distribcell tally with distributed materials")
    nuclides = [str(n) for n in tally.nuclides]
    if nuclides == ["total"]:
        nuclides = []
    present = {n for m in model.materials for n in m.get_nuclides()}
    absent = [n for n in nuclides if n != "total" and n not in present]
    if absent:
        raise Unsupported(f"tally nuclide {absent[0]} in no material")
    kind = estimator_of(tally)
    if kind not in (None, "tracklength", "collision", "analog"):
        raise Unsupported(f"{kind} estimator")
    if kind == "analog":
        odd = [s for s in tally.scores if s not in ANALOG_SCORES]
        if odd:
            raise Unsupported(f"analog {odd[0]}")
    bad = [s for s in tally.scores if s not in SCORES]
    if bad:
        raise Unsupported(f"score {bad[0]}")
    if tally.id not in references:
        raise Unsupported("tally missing from the statepoint")
    # A `ParticleFilter(['neutron'])` keeps every event of a neutron-only run
    # in one bin, so it changes neither the values nor their layout.
    kept = [f for f in tally.filters
            if not (type(f) is openmc.ParticleFilter and [str(b) for b in f.bins] == ["neutron"])]
    filters = ", ".join(tally_filter(f, model.materials) for f in kept)
    scores = ", ".join(f"ScoreType::{SCORES[s]}" for s in tally.scores)
    digest, bins = references[tally.id]
    listed_names = list(nuclides)
    d = tally.derivative
    if d is not None:
        # `Tally::from_xml` turns a differential track-length tally into a
        # collision one; the nuclide of a derivative is resolved by name once
        # loaded (`with_nuclides`, the `d/d` entry).
        ids = [m.id for m in model.materials]
        variable = {"density": "Density", "temperature": "Temperature",
                    "nuclide_density": "NuclideDensity { nuclide_idx: 0 }"}[d.variable]
        kind = kind if kind in ("analog", "collision") else "collision"
        if d.variable == "nuclide_density":
            listed_names.append(f"d/d{d.nuclide}")
    names = ", ".join(f'"{n}"' for n in listed_names)
    estimator = {"collision": ".with_estimator(TallyEstimator::Collision)",
                 "analog": ".with_estimator(TallyEstimator::Analog)"}.get(kind, "")
    if d is not None:
        estimator += (f".with_derivative(TallyDerivative {{ material_idx: {ids.index(d.material)}, "
                      f"variable: DerivativeVariable::{variable} }})")
    for trigger in tally.triggers:
        metric = {"std_dev": "StandardDeviation", "variance": "Variance", "rel_err": "RelativeError"}[trigger.trigger_type]
        listed = list(tally.scores) if "all" in trigger.scores else list(trigger.scores)
        for score in listed:
            estimator += (f".with_trigger({list(tally.scores).index(score)}, outrammc::Trigger {{ "
                          f"metric: outrammc::TriggerMetric::{metric}, threshold: {num(trigger.threshold)}, "
                          f"ignore_zeros: {str(bool(trigger.ignore_zeros)).lower()} }})")
    return (f"(Tally::new({tally.id}, \"\", vec![{filters}], vec![{scores}]){estimator}, {bins}, {digest}, &[{names}][..])")


def rust_distribution(d):
    """A univariate `openmc.stats` distribution as a Rust `Distribution`."""
    if getattr(d, "bias", None) is not None:
        raise Unsupported("biased source distribution")
    array = lambda v: ", ".join(num(x) for x in v)
    kind = type(d)
    if kind is openmc.stats.Discrete:
        return f"Distribution::discrete(&[{array(d.x)}], &[{array(d.p)}])"
    if kind is openmc.stats.Uniform:
        return f"Distribution::uniform({num(d.a)}, {num(d.b)})"
    if kind is openmc.stats.PowerLaw:
        return f"Distribution::power_law({num(d.a)}, {num(d.b)}, {num(d.n)})"
    if kind is openmc.stats.Maxwell:
        return f"Distribution::maxwell({num(d.theta)})"
    if kind is openmc.stats.Watt:
        return f"Distribution::watt({num(d.a)}, {num(d.b)})"
    if kind is openmc.stats.Tabular and d.interpolation in ("linear-linear", "histogram"):
        law = "LinLin" if d.interpolation == "linear-linear" else "Histogram"
        return f"Distribution::tabular(&[{array(d.x)}], &[{array(d.p)}], TabularInterp::{law})"
    if kind is openmc.stats.Mixture:
        pairs = ", ".join(f"({num(p)}, {rust_distribution(x)})" for p, x in zip(d.probability, d.distribution))
        return f"Distribution::mixture(vec![{pairs}])"
    raise Unsupported(f"source distribution {kind.__name__}")


def independent_source(source):
    """One `openmc.IndependentSource` as a Rust `IndependentSource`."""
    if type(source) is not openmc.IndependentSource:
        raise Unsupported(f"{type(source).__name__}")
    if source.particle != openmc.ParticleType("neutron"):
        raise Unsupported("non-neutron source")
    if source.constraints:
        raise Unsupported("source constraints")
    array = lambda v: "[" + ", ".join(num(x) for x in v) + "]"
    point = lambda p: f"Position::new({', '.join(num(x) for x in p)})"
    origin = lambda s: array((0.0, 0.0, 0.0) if s.origin is None else s.origin)
    space = source.space
    if space is None:
        spatial = f"SpatialKind::Point(PointSource {{ r: {point((0.0, 0.0, 0.0))} }})"
    elif type(space) is openmc.stats.Point:
        spatial = f"SpatialKind::Point(PointSource {{ r: {point(space.xyz)} }})"
    elif type(space) is openmc.stats.Box and not getattr(space, "only_fissionable", False):
        spatial = (f"SpatialKind::Box(BoxSource {{ lower_left: {point(space.lower_left)}, "
                   f"upper_right: {point(space.upper_right)} }})")
    elif type(space) is openmc.stats.CartesianIndependent:
        spatial = (f"SpatialKind::Distribution(SpatialDistribution::Cartesian {{ x: {rust_distribution(space.x)}, "
                   f"y: {rust_distribution(space.y)}, z: {rust_distribution(space.z)} }})")
    elif type(space) is openmc.stats.SphericalIndependent:
        spatial = (f"SpatialKind::Distribution(SpatialDistribution::Spherical {{ r: {rust_distribution(space.r)}, "
                   f"cos_theta: {rust_distribution(space.cos_theta)}, phi: {rust_distribution(space.phi)}, "
                   f"origin: {origin(space)} }})")
    elif type(space) is openmc.stats.CylindricalIndependent:
        z_dir = getattr(space, "z_dir", None)
        r_dir = getattr(space, "r_dir", None)
        spatial = (f"SpatialKind::Distribution(match SpatialDistribution::cylindrical({rust_distribution(space.r)}, "
                   f"{rust_distribution(space.phi)}, {rust_distribution(space.z)}, {origin(space)}, "
                   f"{array((0.0, 0.0, 1.0) if z_dir is None else z_dir)}, "
                   f"{array((1.0, 0.0, 0.0) if r_dir is None else r_dir)}) {{ Ok(d) => d, Err(e) => panic!(\"{{e}}\") }})")
    else:
        raise Unsupported(f"source space {type(space).__name__}")
    direction_of = lambda u: "Direction::new(" + ", ".join(num(x) for x in u) + ")"
    unit = lambda u: [float(x) / math.sqrt(sum(float(y) * float(y) for y in u)) for x in u]
    angle = source.angle
    if angle is None or type(angle) is openmc.stats.Isotropic:
        if angle is not None and getattr(angle, "bias", None) is not None:
            raise Unsupported("biased source angle")
        direction = "AngleKind::Isotropic(IsotropicAngle)"
    elif type(angle) is openmc.stats.Monodirectional:
        # upstream normalises the reference vector (`distribution_multi.cpp`)
        direction = f"AngleKind::Monodirectional(MonodirectionalAngle {{ d: {direction_of(unit(angle.reference_uvw))} }})"
    elif type(angle) is openmc.stats.PolarAzimuthal:
        u = angle.reference_uvw
        v = getattr(angle, "reference_vwu", None)
        v = (1.0, 0.0, 0.0) if v is None else v
        direction = ("AngleKind::PolarAzimuthalDistributions(PolarAzimuthalDistributions { frame: "
                     f"match PolarAzimuthalAngle::new({direction_of(u)}, {direction_of(v)}, ScalarDist::Constant(0.0), "
                     "ScalarDist::Constant(0.0)) { Ok(f) => f, Err(e) => panic!(\"{e}\") }, "
                     f"mu: {rust_distribution(angle.mu)}, phi: {rust_distribution(angle.phi)} }})")
    else:
        raise Unsupported(f"source angle {type(angle).__name__}")
    energy = source.energy
    if energy is None:
        spectrum = "EnergyKind::Watt(WattSpectrum { a: 0.988e6, b: 2.249e-6 })"
    elif type(energy) is openmc.stats.Discrete and len(energy.x) == 1:
        spectrum = f"EnergyKind::Mono(Monoenergetic {{ e: {num(energy.x[0])} }})"
    elif type(energy) is openmc.stats.Watt and getattr(energy, "bias", None) is None:
        spectrum = f"EnergyKind::Watt(WattSpectrum {{ a: {num(energy.a)}, b: {num(energy.b)} }})"
    else:
        spectrum = f"EnergyKind::Distribution({rust_distribution(energy)})"
    time = "None" if source.time is None else f"Some({rust_distribution(source.time)})"
    return (f"IndependentSource {{ spatial: {spatial}, energy: {spectrum}, angle: {direction}, "
            f"strength: {num(source.strength)}, time: {time} }}")


def fixed_source(st):
    """The deck's one source as a Rust `IndependentSource`."""
    sources = st.source if isinstance(st.source, list) else [st.source]
    sources = [s for s in sources if s is not None]
    # No source: upstream's default, an isotropic Watt point at the origin.
    sources = sources or [openmc.IndependentSource()]
    if len(sources) != 1:
        raise Unsupported("several sources in a fixed-source run")
    if sources[0].time is not None:
        raise Unsupported("fixed-source time distribution")
    return independent_source(sources[0])


def multipole_on(settings_xml):
    return str(settings_xml.findtext("temperature_multipole") == "true").lower()


def cell_temperatures(cell):
    """`cell.temperature` as a list: empty, one value, or one per instance."""
    t = getattr(cell, "temperature", None)
    if t is None:
        return []
    return [float(x) for x in (t if hasattr(t, "__len__") else [t])]


def variance_setup(settings_xml):
    """Survival biasing and weight windows of a fixed-source deck, as a
    function of the run's `VarianceReduction`."""
    body = []
    if settings_xml.findtext("survival_biasing") == "true":
        cutoff = settings_xml.find("cutoff")
        weight = 0.25 if cutoff is None else float(cutoff.findtext("weight", "0.25"))
        average = 1.0 if cutoff is None else float(cutoff.findtext("weight_avg", "1.0"))
        body.append("v.survival_biasing = true;")
        body.append(f"v.weight_cutoff = {num(weight)};")
        body.append(f"v.weight_survive = {num(average)};")
    windows = settings_xml.findall("weight_windows")
    if windows:
        if len(windows) != 1:
            raise Unsupported("several weight window sets")
        w = windows[0]
        if w.findtext("particle_type") != "neutron" or w.find("energy_bounds") is not None:
            raise Unsupported("weight windows with energy bounds or photons")
        mesh = next(m for m in settings_xml.findall("mesh") if m.get("id") == w.findtext("mesh"))
        values = lambda e, tag: ", ".join(num(float(x)) for x in e.findtext(tag).split())
        checkpoints = settings_xml.find("weight_window_checkpoints")
        surface = "false" if checkpoints is None else checkpoints.findtext("surface", "false")
        if checkpoints is not None and checkpoints.findtext("collision", "true") != "true":
            raise Unsupported("weight windows without the collision checkpoint")
        dimension = ", ".join(mesh.findtext("dimension").split())
        body.append(
            "let mesh = RegularMesh { lower_left: [%s], upper_right: [%s], dimension: [%s] };"
            % (values(mesh, "lower_left"), values(mesh, "upper_right"), dimension))
        body.append(
            f"let mut windows = match WeightWindows::new(mesh, vec![0.0, f64::MAX], vec![{values(w, 'lower_ww_bounds')}], "
            f"vec![{values(w, 'upper_ww_bounds')}]) {{ Ok(w) => w, Err(e) => panic!(\"{{e}}\") }};")
        body.append(f"windows.survival_ratio = {num(float(w.findtext('survival_ratio')))};")
        body.append(f"windows.max_split = {int(w.findtext('max_split'))};")
        body.append(f"windows.weight_cutoff = {num(float(w.findtext('weight_cutoff')))};")
        body.append("v.weight_windows = Some(std::sync::Arc::new(windows));")
        body.append(f"v.weight_window_checkpoint_surface = {surface};")
    if not body:
        return "|_| ()"
    return "|v| {\n            " + "\n            ".join(body) + "\n        }"


def surface_record_args(st, model):
    """The write case's source and recording, as `record_surface_source`'s
    arguments after the geometry."""
    write = st.surf_source_write
    index = {sid: i for i, sid in enumerate(sorted(model.geometry.get_all_surfaces()))}
    surfaces = ", ".join(f"&s{index[i]}" for i in write["surface_ids"])
    return (f"{fixed_source(st)},\n        {st.particles},\n        {st.batches},\n        "
            f"{1 if st.seed is None else st.seed},\n        &[{surfaces}],\n        {int(write['max_particles'])}")


def emit_fixed(name, xml, st, model, lines, tally_text, tracks, lost):
    if not tally_text and not lost[0]:
        raise Unsupported("fixed source with no assertable tally")
    settings_xml = xml.find("settings")
    for tag in ("ufs_mesh", "stride"):
        if settings_xml.findtext(tag) is not None:
            raise Unsupported(f"fixed source with {tag}")
    fission = "false" if settings_xml.findtext("create_fission_neutrons") == "false" else "true"
    cutoff = settings_xml.find("cutoff")
    cutoffs = {} if cutoff is None else {c.tag: float(c.text) for c in cutoff}
    if set(cutoffs) - {"energy_neutron", "time_neutron"}:
        raise Unsupported("fixed source with a weight or photon cutoff")
    tune = variance_setup(settings_xml)
    ptables = "false" if settings_xml.findtext("ptables") == "false" else "true"
    tables = sorted({s[0] for m in model.materials for s in m._sab})
    arms = ", ".join(f'("{t}", &[{", ".join(chr(34) + n + chr(34) for n in bound_nuclides(t))}][..])' for t in tables)
    if "cells." in tally_text:
        lines.append("    let cells = root.clone();")
    source = f"FixedSource::Independent(std::sync::Arc::new({fixed_source(st)}))"
    record = ""
    if settings_xml.find("surf_source_write") is not None:
        lines.append("    let again = root.clone();")
        record = (f"\n    assert_surface_source(\n        again,\n        {surface_record_args(st, model)},\n"
                  f"        ({SURFACE_RECORD['digest'][0]}, {SURFACE_RECORD['digest'][1]}),\n    );")
    if settings_xml.find("surf_source_read") is not None:
        write = SURFACE_RECORD["model"]
        lines.append("    let again = root.clone();")
        lines.append(f"    let recorded = record_surface_source(\n        again,\n        "
                     f"{surface_record_args(write.settings, write)},\n    );")
        source = "FixedSource::Surface(std::sync::Arc::new(recorded))"
    lines.append(
        f"    compare_fixed(\n        root,\n        {source},\n        {st.particles},\n"
        f"        {st.batches},\n        {1 if st.seed is None else st.seed},\n        {ptables},\n        {multipole_on(settings_xml)},\n        {resonance_scattering(xml)},\n"
        f"        ({num(cutoffs.get('energy_neutron', 0.0))}, "
        f"{num(cutoffs['time_neutron']) if 'time_neutron' in cutoffs else 'f64::INFINITY'}),\n"
        f"        {fission},\n"
        f"        {str(settings_xml.findtext('shared_secondary_bank') == 'true').lower()},\n"
        f"        {tune},\n        &[{arms}],\n        vec![{tally_text}],\n        ({tracks[0]}, {tracks[1]}),\n        ({lost[0]}, {lost[1]}),\n    );{record}")
    return (f"#[test]\n#[ignore = \"needs the HDF5 library in OUTRAM_ICSBEP_XS\"]\n"
            f"fn {name}_matches_openmc() {{\n" + "\n".join(lines) + "\n}\n")


def emit(name, deck_text, densities, ks, combined, banks, references, tracks, skipped, multipliers, lost):
    with tempfile.TemporaryDirectory() as tmp:
        path = pathlib.Path(tmp) / "model.xml"
        path.write_text(deck_text)
        # OpenMC's Python reader cannot read a weight window without energy
        # bounds (its C++ takes the data's limits); this copy is for parsing.
        parsed = ET.fromstring(deck_text)
        unbounded = [w for w in parsed.findall("settings/weight_windows") if w.find("energy_bounds") is None]
        for w in unbounded:
            ET.SubElement(w, "energy_bounds").text = "0.0 1e30"
        if unbounded:
            path.write_text(ET.tostring(parsed, encoding="unicode"))
        openmc.reset_auto_ids()
        model = openmc.Model.from_model_xml(path)
    xml = ET.fromstring(deck_text)
    st = model.settings
    allowed = {"particles", "batches", "inactive", "run_mode", "source", "seed", "output",
               "temperature_default", "temperature_method", "source_rejection_fraction", "track", "keff_trigger", "trigger", "verbosity", "electron_treatment",
               # output and diagnostics only; k does not depend on them
               "entropy_mesh", "mesh", "state_point", "source_point", "confidence_intervals",
               "trace", "log_grid_bins", "summary",
               "survival_biasing", "cutoff", "ufs_mesh", "weight_windows", "weight_window_checkpoints", "ptables", "stride",
               "create_fission_neutrons", "resonance_scattering", "generations_per_batch",
               "ifp_n_generation", "shared_secondary_bank",
               "temperature_multipole", "temperature_tolerance", "max_lost_particles", "collision_track", "surf_source_write"}
    # Settings that only write a file: `k`, bank, tracks and tallies are
    # compared; the file itself is not.
    written = {}
    # A fixed-source run's surface-source file is compared and replayed.
    fixed_record = st.run_mode == "fixed source"
    for child in xml.find("settings"):
        if child.tag in ("surf_source_write", "surf_source_read") and fixed_record:
            continue
        if child.tag in written:
            skipped.append((name, f"its {written[child.tag]}"))
        elif child.tag not in allowed:
            raise Unsupported(f"setting {child.tag}")
    fixed = st.run_mode == "fixed source"
    if st.run_mode not in (None, "eigenvalue", "fixed source"):
        raise Unsupported(f"run mode {st.run_mode}")
    lines = []
    default_temperature = float(xml.find("settings").findtext("temperature_default") or 293.6)
    tallied_cells = {int(b[0]) if type(f) is openmc.CellInstanceFilter else int(getattr(b, "id", b))
                     for t in model.tallies for f in t.filters
                     if type(f) in (openmc.CellFilter, openmc.CellInstanceFilter, openmc.CellFromFilter, openmc.CellBornFilter,
                                      openmc.DistribcellFilter) for b in f.bins}
    SURFACE_NAMES.clear()
    UNIVERSE_NAMES.clear()
    SURFACE_NAMES.update({sid: f"s{i}" for i, sid in enumerate(sorted(model.geometry.get_all_surfaces()))})
    # A universe written once is `u<id>`; one holding distributed materials is
    # copied per place and has no single name.
    UNIVERSE_NAMES.update({uid: f"u{uid}" for uid, u in model.geometry.get_all_universes().items()
                           if not any(c.fill_type == "distribmat" for c in u.cells.values())})
    tally_text, left_out = tally_list(model, references)
    skipped.extend((name, why) for why in left_out)

    record_ids = (xml.find("settings/collision_track") is not None
                  or xml.find("settings/surf_source_write") is not None)
    # Materials, in the deck's order.
    materials, bodies, scaled = {}, {}, {}
    for i, m in enumerate(model.materials):
        # The test library holds 294 K data; upstream's nearest-temperature
        # default takes it for 293.6 K and 294 K alike.
        temperature = m.temperature if m.temperature is not None else default_temperature
        # 300.15 K (the pebble cells, gh:#2231): 294 K is still nearest, and
        # the material keeps its own temperature for the free gas.
        if temperature not in (293.6, 294.0, 300.15):
            raise Unsupported(f"material temperature {temperature}")
        parts = densities[m.id]
        body = f'material("m{m.id}", &[{", ".join(f"({chr(34)}{n}{chr(34)}, {num(d)})" for n, d in parts)}])'
        if temperature != 293.6:
            body += f".temperature(ThermodynamicTemperature::new::<kelvin>({num(temperature)}))"
        for sab in m._sab:
            table, fraction = sab[0], sab[1]
            body += (f'.add_s_alpha_beta("{table}")' if fraction == 1.0
                     else f'.add_s_alpha_beta_fraction("{table}", {num(fraction)})')
        isotropic = [str(n) for n in getattr(m, "isotropic", None) or []]
        for n, _ in parts:
            # Natural carbon is loaded as C12 here (`run_deck.py`).
            if n in isotropic or (n == "C12" and "C0" in isotropic):
                body += f'.isotropic("{n}")'
        materials[m.id] = f"m{i}"
        bodies[m.id] = body
        # A collision-track record carries the material, cell and universe ids.
        if record_ids:
            lines.append(f"    let m{i} = {body}.id({m.id});")
        else:
            lines.append(f"    let m{i} = {body};")

    geometry = model.geometry
    all_surfaces = geometry.get_all_surfaces()
    surfaces = {}
    for i, sid in enumerate(sorted(all_surfaces)):
        surfaces[sid] = i
        lines.append(f"    let s{i} = {surface(all_surfaces[sid])};")

    # Universes and lattices, children first.
    done = {}

    copies = {}

    def material_at(mid, mult):
        """Material `mid` at `mult` times its density, OpenMC's `density_mult`."""
        if mult == 1.0:
            return materials[mid]
        if (mid, mult) not in scaled:
            var = f"{materials[mid]}_{sum(1 for k in scaled if k[0] == mid)}"
            body = bodies[mid]
            for n, d in densities[mid]:
                body = body.replace(f'("{n}", {num(d)})', f'("{n}", {num(d * mult)})', 1)
            lines.append(f"    let {var} = {body};")
            scaled[(mid, mult)] = var
        return scaled[(mid, mult)]

    def fill_of(cell, instance=0):
        if getattr(cell, "density", None) is not None and cell.id not in multipliers:
            raise Unsupported("cell density")
        if getattr(cell, "rotation", None) is not None and len(cell.rotation) != 3:
            raise Unsupported("cell rotation given as a matrix")
        if cell.fill_type in ("material", "distribmat"):
            m = cell.fill if cell.fill_type == "material" else cell.fill[instance]
            if m is None:
                return "outrammc::Fill::Void"
            mult = multipliers.get(cell.id, [1.0])
            mult = mult[0] if len(mult) == 1 else mult[instance]
            return f"&{material_at(m.id, mult)}"
        if cell.fill_type == "void":
            return "outrammc::Fill::Void"
        if cell.fill_type == "universe":
            return f"&{universe(cell.fill)}"
        if cell.fill_type == "lattice":
            return f"&{lattice(cell.fill)}"
        raise Unsupported(f"{cell.fill_type} fill")

    def universe(u):
        key = ("u", u.id)
        name, instance = f"u{u.id}", 0
        # A universe holding distributed materials is written once for every
        # place it is put, in OpenMC's instance order (the order it is walked
        # here: cells in turn, lattice tiles by flat index).
        if any(c.fill_type == "distribmat" or len(multipliers.get(c.id, [])) > 1
               or len(cell_temperatures(c)) > 1 for c in u.cells.values()):
            instance = copies.get(u.id, 0)
            copies[u.id] = instance + 1
            name, key = f"u{u.id}_{instance}", ("u", u.id, instance)
        if key not in done:
            cells = []
            for c in u.cells.values():
                fill = fill_of(c, instance)
                where = "outrammc::Region::all()" if c.region is None else region(c.region, surfaces)
                move = ""
                if c.translation is not None:
                    move = f".translation_at(Position::new({', '.join(num(x) for x in c.translation)}))"
                if getattr(c, "rotation", None) is not None:
                    move += f".rotation_degrees([{', '.join(num(x) for x in c.rotation)}])"
                temperatures = cell_temperatures(c)
                if temperatures:
                    t = temperatures[0] if len(temperatures) == 1 else temperatures[instance]
                    move += f".temperature(ThermodynamicTemperature::new::<kelvin>({num(t)}))"
                named = f".id({c.id})" if record_ids or c.id in tallied_cells else ""
                cells.append(f"Cell::new({fill}, {where}){move}{named}")
            done[key] = name
            if record_ids:
                lines.append(f"    let {name} = Universe::new(vec![{', '.join(cells)}]).id({u.id});")
            else:
                lines.append(f"    let {name} = Universe::new(vec![{', '.join(cells)}]);")
        return done[key]

    def lattice(lat):
        key = ("l", lat.id)
        if key in done:
            return done[key]
        var = f"l{lat.id}"
        # The outer universe is not an instance of its own to OpenMC: a
        # particle there has the offset of the lattice itself, the first
        # tile's instance.
        first = None if lat.outer is None else copies.get(lat.outer.id, 0)

        def outer_of():
            if lat.outer is None:
                return ""
            after = copies.get(lat.outer.id)
            if after is not None:
                copies[lat.outer.id] = first
            name = universe(lat.outer)
            if after is not None:
                copies[lat.outer.id] = max(after, copies[lat.outer.id])
            return f".outer(&{name})"
        if isinstance(lat, openmc.RectLattice):
            array = lat.universes
            planes = [array] if array.ndim == 2 else list(array)
            rows = [[[universe(u) for u in row] for row in plane] for plane in planes]
            ll, pitch = list(lat.lower_left), list(lat.pitch)
            # OpenMC gives a single 2-D array its 2-component lower_left.
            if len(ll) == 3 and len(rows) == 1:
                rows_text = "vec![" + universe_rows(rows) + "]"
            else:
                rows_text = universe_rows(rows)
            outer = outer_of()
            lines.append(
                f"    let {var} = RectLattice::from_cm([{', '.join(num(x) for x in ll)}], "
                f"[{', '.join(num(x) for x in pitch)}], {rows_text}){outer};")
        else:
            def rings(level):
                return "vec![" + ", ".join(
                    "vec![" + ", ".join(f"{universe(u)}.clone()" for u in ring) + "]"
                    for ring in level) + "]"
            orientation = "" if lat.orientation == "y" else ".orientation(outrammc::HexOrientation::X)"
            centre, pitch = list(lat.center), list(lat.pitch)
            # The tiles first, then the outer universe.
            ring_text = rings(lat.universes) if len(centre) == 2 else "vec![" + ", ".join(rings(level) for level in lat.universes) + "]"
            outer = outer_of()
            if len(centre) == 2:
                lines.append(
                    f"    let {var} = HexLattice::new([{cm(centre[0])}, {cm(centre[1])}], "
                    f"{cm(pitch[0])}, {ring_text}){orientation}{outer};")
            else:
                lines.append(
                    f"    let {var} = HexLattice::stacked([{', '.join(cm(x) for x in centre)}], "
                    f"[{cm(pitch[0])}, {cm(pitch[1])}], {ring_text}){orientation}{outer};")
        done[key] = var
        return var

    root = universe(geometry.root_universe)
    order = ", ".join([f"&m{i}" for i in range(len(materials))] + [f"&{v}" for v in scaled.values()])
    pairs, seen = "", set()
    for sid, surf in all_surfaces.items():
        if surf.boundary_type != "periodic" or sid in seen:
            continue
        partner = surf.periodic_surface
        if partner is None:   # OpenMC finds the one other unnamed periodic surface
            others = [o for o, t in all_surfaces.items()
                      if o != sid and t.boundary_type == "periodic" and t.periodic_surface is None]
            if len(others) != 1:
                raise Unsupported("periodic surface with no identifiable partner")
            partner = all_surfaces[others[0]]
        seen |= {sid, partner.id}
        pairs += f".periodic_surfaces(&s{surfaces[sid]}, &s{surfaces[partner.id]})"
    for sid, surf in model.geometry.get_all_surfaces().items():
        albedo = getattr(surf, "albedo", 1.0)
        if albedo != 1.0 and sid in surfaces:
            pairs += f".albedo(&s{surfaces[sid]}, {num(albedo)})"
    lines.append(f"    let root = Geometry::from_universe({root}).materials(&[{order}]){pairs};")

    if fixed:
        return emit_fixed(name, xml, st, model, lines, tally_text, tracks, lost)
    sources = st.source if isinstance(st.source, list) else [st.source]
    sources = [s for s in sources if s is not None]
    fissionable = "false"
    lower = upper = [0.0, 0.0, 0.0]
    external = ""
    simple = len(sources) == 1 and type(sources[0]) is openmc.IndependentSource and (
        sources[0].energy is None and sources[0].time is None
        and (sources[0].angle is None or isinstance(sources[0].angle, openmc.stats.Isotropic))
        and (sources[0].space is None or type(sources[0].space) in (openmc.stats.Box, openmc.stats.Point)))
    if sources and not simple:
        external = ("\n        external_source: vec![\n            "
                    + ",\n            ".join(independent_source(x) for x in sources) + ",\n        ],")
    elif sources:
        if len(sources) != 1:
            raise Unsupported("several sources")
        source = sources[0]
        if type(source) is not openmc.IndependentSource:
            raise Unsupported(f"{type(source).__name__}")
        if source.angle is not None and not isinstance(source.angle, openmc.stats.Isotropic):
            raise Unsupported("source angle distribution")
        if source.energy is not None or source.time is not None:
            raise Unsupported("source energy or time distribution")
        space = source.space
        if isinstance(space, openmc.stats.Box):
            lower, upper = list(space.lower_left), list(space.upper_right)
            if getattr(space, "only_fissionable", False):
                fissionable = "true"
        elif isinstance(space, openmc.stats.Point):
            lower = upper = list(space.xyz)
        elif space is not None:
            raise Unsupported(f"source space {type(space).__name__}")
        if source.constraints.get("fissionable"):
            fissionable = "true"
    inactive = st.inactive or 0
    seed = "" if st.seed is None else f"\n        .seed({st.seed})"
    extra = external
    settings_xml = xml.find("settings")
    if settings_xml.findtext("survival_biasing") == "true":
        cutoff = settings_xml.find("cutoff")
        if cutoff is not None and {c.tag for c in cutoff} - {"weight", "weight_avg"}:
            raise Unsupported("cutoffs other than weight and weight_avg")
        weight = 0.25 if cutoff is None else float(cutoff.findtext("weight", "0.25"))
        average = 1.0 if cutoff is None else float(cutoff.findtext("weight_avg", "1.0"))
        extra += ("\n        variance_reduction: VarianceReduction {\n            survival_biasing: true,\n"
                  f"            weight_cutoff: {num(weight)},\n            weight_survive: {num(average)},\n"
                  "            ..VarianceReduction::default()\n        },")
    elif settings_xml.find("cutoff") is not None:
        raise Unsupported("cutoff without survival biasing")
    if settings_xml.findtext("ufs_mesh") is not None:
        mesh = st.ufs_mesh
        arrays = lambda v: ", ".join(num(x) for x in v)
        extra += ("\n        variance_reduction: VarianceReduction {\n            ufs_mesh: Some(RegularMesh {\n"
                  f"                lower_left: [{arrays(mesh.lower_left)}],\n"
                  f"                upper_right: [{arrays(mesh.upper_right)}],\n"
                  f"                dimension: [{', '.join(str(int(n)) for n in mesh.dimension)}],\n"
                  "            }),\n            ..VarianceReduction::default()\n        },")
    active_generations = st.batches - inactive
    keff_trigger = settings_xml.find("keff_trigger")
    if settings_xml.findtext("trigger/active") == "true":
        if keff_trigger is None or sum(1 for t in model.tallies if t.triggers) > 1:
            raise Unsupported("tally triggers")
        if settings_xml.findtext("trigger/batch_interval") is None:
            interval = "predicted"
        elif settings_xml.findtext("trigger/batch_interval") != "1":
            raise Unsupported("trigger batch interval")
        metric = {"std_dev": "StandardDeviation", "variance": "Variance",
                  "rel_err": "RelativeError"}[keff_trigger.findtext("type")]
        active_generations = int(settings_xml.findtext("trigger/max_batches")) - inactive
        extra += ("\n        keff_trigger: Some(outrammc::Trigger {\n"
                  f"            metric: outrammc::TriggerMetric::{metric},\n"
                  f"            threshold: {num(keff_trigger.findtext('threshold'))},\n"
                  "            ignore_zeros: false,\n        }),\n"
                  f"        keff_trigger_min_active: {st.batches - inactive},")
    if settings_xml.findtext("ifp_n_generation"):
        extra += f"\n        ifp_n_generation: {int(settings_xml.findtext('ifp_n_generation'))},"
    if settings_xml.findtext("max_lost_particles"):
        extra += f"\n        max_lost_particles: {int(settings_xml.findtext('max_lost_particles'))},"
    per_batch = int(settings_xml.findtext("generations_per_batch") or 1)
    if per_batch > 1:
        if "keff_trigger" in extra:
            raise Unsupported("trigger with generations_per_batch")
        extra += f"\n        generations_per_batch: {per_batch},"
    ptables = "false" if settings_xml.findtext("ptables") == "false" else "true"
    point = lambda p: f"Position::new({', '.join(num(x) for x in p)})"
    lines.append(
        f"    let settings = KeffSettings {{\n        temperature_k: {num(default_temperature)},\n"
        f"        source_only_fissionable: {fissionable},{extra}\n"
        f"        ..KeffSettings::new({st.particles}, {inactive * per_batch}, {active_generations * per_batch})\n    }}{seed};")
    stride = settings_xml.findtext("stride")
    if stride is not None:
        lines.append(f"    let settings = with_stride(settings, {int(stride)});")
    tables = sorted({s[0] for m in model.materials for s in m._sab})
    arms = ", ".join(f'("{t}", &[{", ".join(chr(34) + n + chr(34) for n in bound_nuclides(t))}][..])' for t in tables)
    if "cells." in tally_text:
        lines.append("    let cells = root.clone();")
    track_check = ""
    element = xml.find("settings/collision_track")
    if element is not None:
        lines.append("    let tracked_root = root.clone();")
        track_check = (f"\n    assert_collision_track(\n        tracked_root,\n        "
                       f"SourceBox {{ lower: {point(lower)}, upper: {point(upper)} }},\n        settings.clone(),\n"
                       f"        {ptables},\n        {multipole_on(xml.find('settings'))},\n        "
                       f"{resonance_scattering(xml)},\n        &[{arms}],\n        {collision_config(element)},\n"
                       f"        ({COLLISION_RECORD['digest'][0]}, {COLLISION_RECORD['digest'][1]}),\n    );")
        lines.append("    let tracked_settings = settings.clone();")
        track_check = track_check.replace("settings.clone()", "tracked_settings")
    mesh_id = xml.findtext("settings/entropy_mesh")
    if mesh_id is not None:
        mesh = next(m for m in xml.iter("mesh") if m.get("id") == mesh_id.strip())
        values = lambda tag: ", ".join(num(x) for x in mesh.findtext(tag).split())
        dims = ", ".join(str(int(x)) for x in mesh.findtext("dimension").split())
        lines.append("    let entropy_root = root.clone();")
        lines.append("    let entropy_settings = settings.clone();")
        track_check += (f"\n    assert_entropy(\n        entropy_root,\n        "
                        f"SourceBox {{ lower: {point(lower)}, upper: {point(upper)} }},\n        entropy_settings,\n"
                        f"        {ptables},\n        {multipole_on(xml.find('settings'))},\n        "
                        f"{resonance_scattering(xml)},\n        &[{arms}],\n        "
                        f"RegularMesh {{ lower_left: [{values('lower_left')}], upper_right: [{values('upper_right')}], "
                        f"dimension: [{dims}] }},\n        &[{', '.join(ENTROPY_RECORD['values'])}],\n    );")
    write = xml.find("settings/surf_source_write")
    if write is not None:
        ids = [int(x) for x in (write.findtext("surface_ids") or "").split()]
        wanted = ", ".join(f"&s{surfaces[i]}" for i in ids)
        cell = "None"
        for tag, kind in (("cell", "Either"), ("cellfrom", "From"), ("cellto", "To")):
            if write.findtext(tag) is not None:
                cell = f"Some(({int(write.findtext(tag))}, CellCrossing::{kind}))"
        unknown = {c.tag for c in write} - {"surface_ids", "cell", "cellfrom", "cellto", "max_particles"}
        if unknown:
            raise Unsupported(f"surf_source_write {sorted(unknown)}")
        lines.append("    let recorded_root = root.clone();")
        lines.append("    let recorded_settings = settings.clone();")
        track_check += (f"\n    assert_eigen_surface_source(\n        recorded_root,\n        "
                        f"SourceBox {{ lower: {point(lower)}, upper: {point(upper)} }},\n        recorded_settings,\n"
                        f"        {ptables},\n        {multipole_on(xml.find('settings'))},\n        "
                        f"{resonance_scattering(xml)},\n        &[{arms}],\n        &[{wanted}],\n"
                        f"        {int(write.findtext('max_particles'))},\n        {cell},\n"
                        f"        ({SURFACE_RECORD['digest'][0]}, {SURFACE_RECORD['digest'][1]}),\n    );")
    at = RESTART_AT.get(name)
    if at is not None:
        lines.append("    let restart_root = root.clone();")
        lines.append("    let restart_settings = settings.clone();")
        track_check += (f"\n    assert_restart(\n        restart_root,\n        "
                        f"SourceBox {{ lower: {point(lower)}, upper: {point(upper)} }},\n        restart_settings,\n"
                        f"        {ptables},\n        {multipole_on(xml.find('settings'))},\n        "
                        f"{resonance_scattering(xml)},\n        &[{arms}],\n        {at},\n        "
                        f"&[{', '.join(ks)}],\n        ({combined[0]}, {combined[1]}),\n        vec![{tally_text}],\n    );")
    if POST_RECORD:
        lines.append("    let post_root = root.clone();")
        lines.append("    let post_settings = settings.clone();")
        digests = ", ".join(f"({n}, {d})" for n, d in POST_RECORD)
        track_check += (f"\n    assert_{name}(\n        post_root,\n        "
                        f"SourceBox {{ lower: {point(lower)}, upper: {point(upper)} }},\n        post_settings,\n"
                        f"        {ptables},\n        {multipole_on(xml.find('settings'))},\n        "
                        f"{resonance_scattering(xml)},\n        &[{arms}],\n        "
                        f"vec![{tally_text}],\n        &[{digests}],\n    );")
    lines.append(
        f"    compare(\n        root,\n        SourceBox {{ lower: {point(lower)}, upper: {point(upper)} }},\n"
        f"        settings,\n        {ptables},\n        {multipole_on(xml.find('settings'))},\n        {resonance_scattering(xml)},\n        &[{arms}],\n        &[{', '.join(ks)}],\n        ({combined[0]}, {combined[1]}),\n        &[{', '.join(banks)}],\n        vec![{tally_text}],\n        ({tracks[0]}, {tracks[1]}),\n        ({lost[0]}, {lost[1]}),\n    );{track_check}")
    return (f"#[test]\n#[ignore = \"needs the HDF5 library in OUTRAM_ICSBEP_XS\"]\n"
            f"fn {name}_matches_openmc() {{\n" + "\n".join(lines) + "\n}\n")


def resonance_scattering(xml):
    """`<resonance_scattering>` as the Rust `Option<Resonance>`."""
    node = xml.find("settings/resonance_scattering")
    if node is None or node.findtext("enable") != "true":
        return "None"
    method = {None: "Rvs", "rvs": "Rvs", "dbrc": "Dbrc"}[node.findtext("method")]
    names = node.findtext("nuclides")
    if names is None:
        raise Unsupported("resonance scattering on every nuclide")
    names = ", ".join(f'"{n}"' for n in names.split())
    return (f"Some(Resonance {{ method: ResonanceScatteringMethod::{method}, "
            f"e_min: {num(node.findtext('energy_min') or 0.01)}, e_max: {num(node.findtext('energy_max') or 1000.0)}, "
            f"nuclides: &[{names}] }})")


def without_mesh_surface_tallies(text):
    """The deck without its mesh-surface tallies, which are not asserted here.
    OpenMC moves a leaking particle `TINY_BIT` past the surface to score one
    and leaves it there (`Particle::cross_vacuum_bc`), so their presence
    changes the last state of a track, not the transport."""
    root = ET.fromstring(text)
    surfaces = {f.get("id") for f in root.iter("filter") if f.get("type") == "meshsurface"}
    tallies = root.find("tallies")
    if not surfaces or tallies is None:
        return text
    for tally in list(tallies.findall("tally")):
        if surfaces & set((tally.findtext("filters") or "").split()):
            tallies.remove(tally)
    return ET.tostring(root, encoding="unicode")


# The `surface_source` test: the OpenMC digest of the file the write case
# recorded, and the write case's model, which the read case replays.
# The restart tests: the batch OpenMC restarts from (`test.py` of each).
RESTART_AT = {"statepoint_restart": 7, "trigger_statepoint_restart": 15}
POST_CASES = ("tally_aggregation", "tally_arithmetic")
POST_RECORD = []
SURFACE_RECORD = {}
COLLISION_RECORD = {}
ENTROPY_RECORD = {}


def collision_config(element):
    """`<collision_track>` as the port's `CollisionTrackConfig`."""
    fields, reactions = [], []
    for child in element:
        words = (child.text or "").split()
        if child.tag in ("cell_ids", "universe_ids", "material_ids"):
            fields.append(f"{child.tag}: vec![{', '.join(words)}]")
        elif child.tag == "nuclides":
            fields.append("nuclides: vec![" + ", ".join(f'"{w}".to_string()' for w in words) + "]")
        elif child.tag == "max_collisions":
            fields.append(f"max_collisions: {int(words[0])}")
        elif child.tag == "deposited_E_threshold":
            fields.append(f"deposited_energy_threshold: {num(words[0])}")
        elif child.tag == "reactions":
            reactions = words
        else:
            raise Unsupported(f"collision_track {child.tag}")
    config = "CollisionTrackConfig { " + "".join(f + ", " for f in fields) + "..Default::default() }"
    if reactions:
        names = ", ".join(f'"{r}"' for r in reactions)
        config = (f"match ({config}).with_reactions(&[{names}]) {{\n            Ok(c) => c,\n"
                  f"            Err(e) => panic!(\"{{e}}\"),\n        }}")
    return config


def surface_source_write_model(folder, lib, shim):
    """Run the write case, returning its `surface_source.h5` bytes."""
    text = (folder / "inputs_true_write_h5.dat").read_text()
    with tempfile.TemporaryDirectory() as tmp:
        (pathlib.Path(tmp) / "model.xml").write_text(text)
        (pathlib.Path(tmp) / "deck.xml").write_text(text)
        env = dict(os.environ, LD_PRELOAD=shim, OMP_NUM_THREADS="1",
                   LD_LIBRARY_PATH=str(pathlib.Path(lib).parent))
        subprocess.run([sys.executable, "-I", str(HERE / "run_deck.py"), "deck.xml", lib],
                       cwd=tmp, env=env, capture_output=True, check=True, timeout=1200)
        SURFACE_RECORD["model"] = openmc.Model.from_model_xml(pathlib.Path(tmp) / "model.xml")
        return (pathlib.Path(tmp) / "surface_source.h5").read_bytes()


def reference(deck_path, lib, shim, given=None):
    with tempfile.TemporaryDirectory() as tmp:
        if given:
            (pathlib.Path(tmp) / given[0]).write_bytes(given[1])
        env = dict(os.environ, LD_PRELOAD=shim, OMP_NUM_THREADS="1",
                   LD_LIBRARY_PATH=str(pathlib.Path(lib).parent))
        out = subprocess.run([sys.executable, "-I", str(HERE / "run_deck.py"), str(deck_path), lib],
                             cwd=tmp, env=env, capture_output=True, text=True, timeout=1200)
    if out.returncode:
        raise Unsupported("OpenMC did not run: " + (out.stderr.strip().splitlines() or ["?"])[-1][:200])
    densities, ks, banks, tallies, tracks = {}, [], [], {}, None
    combined = None
    multipliers = {}
    lost = (0, "0xcbf29ce484222325")
    for line in out.stdout.splitlines():
        f = line.split()
        if f[:1] == ["MULT"]:
            multipliers[int(f[1])] = [float(d) for d in f[2:]]
        elif f[:1] == ["MATERIAL"]:
            densities[int(f[2])] = [
                (p.split("=")[0], float(p.split("=")[1])) for p in f[3:]]
        elif f[:1] == ["K"]:
            ks.append(f[1])
        elif f[:1] == ["KCOMBINED"]:
            combined = (f[1], f[2])
        elif f[:1] == ["TALLY"]:
            tallies[int(f[1])] = (f[2], int(f[3]))
        elif f[:1] == ["BANK"]:
            banks.append(f[1])
        elif f[:1] == ["ENTROPY"]:
            ENTROPY_RECORD.setdefault("values", []).append(f[1])
        elif f[:1] == ["CTRACK"]:
            COLLISION_RECORD["digest"] = (int(f[1]), f[2])
        elif f[:1] == ["SSOURCE"]:
            SURFACE_RECORD["digest"] = (int(f[1]), f[2])
        elif f[:1] == ["LOST"]:
            lost = (int(f[1]), f[2])
        elif f[:1] == ["TRACKS"]:
            tracks = (int(f[1]), f[2])
    if tracks is None:
        raise Unsupported("OpenMC wrote no track digest")
    return densities, ks, banks, tallies, tracks, combined, multipliers, lost


def deck_text(folder, case=None):
    """The test's deck as one model.xml: its `inputs_true.dat`, or its separate
    XML files put together by OpenMC."""
    if case:
        return (folder / f"inputs_true_{case}_h5.dat").read_text()
    if (folder / "model.xml").exists():
        return (folder / "model.xml").read_text()
    single = folder / "inputs_true.dat"
    if single.exists() and single.read_text().lstrip().startswith("<?xml") and "<model>" in single.read_text():
        return single.read_text()
    if not (folder / "geometry.xml").exists():
        raise Unsupported("no single deck (sub-cases, or built by test.py)")
    openmc.reset_auto_ids()
    model = openmc.Model.from_xml(*(folder / f"{n}.xml" for n in ("geometry", "materials", "settings")))
    if (folder / "tallies.xml").exists():
        model.tallies = openmc.Tallies.from_xml(folder / "tallies.xml")
    with tempfile.TemporaryDirectory() as tmp:
        path = pathlib.Path(tmp) / "model.xml"
        model.export_to_model_xml(path)
        text = path.read_text()
    # The export drops surfaces no cell uses, which may carry the deck's only
    # boundary condition (`particle_restart_*`): then the files as they are.
    files = {n: ET.parse(folder / f"{n}.xml").getroot() for n in ("materials", "geometry", "settings")}
    if len(ET.fromstring(text).findall("geometry/surface")) < len(files["geometry"].findall("surface")):
        root = ET.Element("model")
        root.extend(files.values())
        return ET.tostring(root, encoding="unicode")
    return text


def main():
    tests, lib, shim, output, *names = sys.argv[1:]
    bodies, refused, unasserted = [], [], []
    for name in names:
        try:
            # `surface_source-read` is one case of the `surface_source` test.
            folder, _, case = name.partition("-") if name.startswith("surface_source-") else (name, "", "")
            text = deck_text(pathlib.Path(tests) / folder, case or None).replace('"C0"', '"C12"')
            SURFACE_RECORD.clear()
            COLLISION_RECORD.clear()
            ENTROPY_RECORD.clear()
            given = None
            if case == "read":
                given = ("surface_source_true.h5", surface_source_write_model(pathlib.Path(tests) / folder, lib, shim))
            mode = ET.fromstring(text).findtext("settings/run_mode")
            if mode not in (None, "eigenvalue", "fixed source"):
                raise Unsupported(f"run mode {mode}")
            with tempfile.TemporaryDirectory() as tmp:
                deck_path = pathlib.Path(tmp) / "deck.xml"
                deck_path.write_text(without_mesh_surface_tallies(text))
                densities, ks, banks, tallies, tracks, combined, multipliers, lost = reference(deck_path, lib, shim, given)
                if deck_path.read_text() != text:
                    # The tallies left out above, from a run with them in:
                    # only their tracks differ, not `k` or the other scores.
                    deck_path.write_text(text)
                    tallies = reference(deck_path, lib, shim)[3]
                POST_RECORD.clear()
                if name in POST_CASES:
                    out = subprocess.run(
                        [sys.executable, str(HERE / "post_ref.py"), str(deck_path), lib, shim, name],
                        capture_output=True, text=True, timeout=1200, check=True)
                    POST_RECORD.extend((int(f[1]), f[2]) for f in map(str.split, out.stdout.splitlines())
                                       if f[:1] == ["DIGEST"])
            bodies.append(emit(re.sub(r"[^a-z0-9_]", "_", name.lower()), text, densities, ks, combined, banks, tallies, tracks, unasserted, multipliers, lost))
            print("OK", name)
        except Unsupported as why:
            refused.append((name, str(why)))
            print("REFUSED", name, why)
        except Exception as why:
            refused.append((name, f"generator error: {type(why).__name__}: {why}"[:200]))
            print("ERROR", name, type(why).__name__, str(why)[:200])
    header = (HERE / "deck_header.rs").read_text()
    notes = "".join(f"//! | `{n}` | {w} |\n" for n, w in refused)
    if unasserted:
        notes += "//!\n//! Tallies not asserted (their deck's `k` and bank still are):\n//!\n"
        notes += "//! | deck | tally |\n//! |---|---|\n"
        notes += "".join(f"//! | `{n}` | {w} |\n" for n, w in unasserted)
    pathlib.Path(output).write_text(header.replace("//! REFUSED\n", notes) + "\n".join(bodies))


if __name__ == "__main__":
    main()
