# SPDX-License-Identifier: AGPL-3.0-only
"""OpenMC model of tutorial 8's Seker bed of HTR-10 (code-to-code check).

The geometry is written here from the rules (Seker & Colak 2003, as
`outram_mc_libs::model::bed` states them), NOT read from Outram Park. The
export of `--example seker_bed_export` is used only for the atom densities,
the TRISO pitch, and as the thing the ball list is compared against.

    python seker_bed.py EXPORT_DIR check   # compare balls, ask the geometry, plot
    python seker_bed.py EXPORT_DIR run     # k-eigenvalue
    python seker_bed.py EXPORT_DIR xml     # only write model.xml

LAYERS (environment, default 12) is Seker's N; the export must be of the same
N. RVS=1 switches resonance scattering (rvs) on.

LAYOUT (environment) chooses how the balls are placed. `boxes` (default) is
`create_triso_lattice`, one universe per box. `tiles` is a hexagonal lattice of
the bed's own tile, one universe per distinct pattern of balls.

Needs OPENMC_CROSS_SECTIONS. Set BATCHES / INACTIVE / PARTICLES / THREADS in
the environment to change the run size.
"""
import csv
import math
import os
import resource
import sys
import time

import numpy as np
import openmc
import openmc.model

export, mode = sys.argv[1], sys.argv[2]
LAYOUT = os.environ.get("LAYOUT", "boxes")
assert LAYOUT in ("boxes", "tiles"), LAYOUT
LAYERS = int(os.environ.get("LAYERS", 12))

# ---- the rules -------------------------------------------------------------
D = 6.0                                   # ball diameter, cm
R = D / 2
H = 2.0 * D * math.sqrt(2.0 / 3.0)        # tile height
PITCH = 2.0 * (D * math.cos(math.pi / 6) + D / 2)  # tile flat-to-flat
FUEL_FRACTION = 0.57
CORE_R, CAVITY_H = 90.0, 221.818
CONE_H, TUBE_R, TUBE_DEPTH = 36.946, 25.0, 221.236
Z_CONE = -CONE_H
Z_BOT = Z_CONE - TUBE_DEPTH
BED_TOP = LAYERS * H + D
FUEL_ZONE_R, PARTICLES, OFFSET = 2.5, 8335, (0.13, 0.37, 0.71)
TRISO_R = (0.0250, 0.0340, 0.0380, 0.0415, 0.0455)


def tile_sites():
    """The 13 balls one hexagonal tile owns, tile-local."""
    def polar(rho, deg, z):
        t = math.radians(deg)
        return (rho * math.cos(t), rho * math.sin(t), z)
    s = [(0.0, 0.0, -H / 2)] + [polar(D, 60.0 * k, -H / 2) for k in range(6)]
    s += [polar(D / math.sqrt(3), 90.0 + 120.0 * k, 0.0) for k in range(3)]
    s += [polar(2 * D / math.sqrt(3), 270.0 + 120.0 * k, 0.0) for k in range(3)]
    return s


def containment(x, y, z):
    """(ball wholly inside, centre inside) for the hopper filled to BED_TOP."""
    rho = math.hypot(x, y)
    profile = [(0.0, BED_TOP), (CORE_R, BED_TOP), (CORE_R, 0.0),
               (TUBE_R, Z_CONE), (TUBE_R, Z_BOT), (0.0, Z_BOT)]
    inside, dmin = False, math.inf
    for i, u in enumerate(profile):
        v = profile[(i + 1) % len(profile)]
        if (u[1] > z) != (v[1] > z) and rho < u[0] + (z - u[1]) / (v[1] - u[1]) * (v[0] - u[0]):
            inside = not inside
        if i + 1 < len(profile):          # the closing edge is the axis
            dx, dz = v[0] - u[0], v[1] - u[1]
            l2 = dx * dx + dz * dz
            t = min(1.0, max(0.0, ((rho - u[0]) * dx + (z - u[1]) * dz) / l2))
            dmin = min(dmin, math.hypot(rho - u[0] - t * dx, z - u[1] - t * dz))
    return inside and dmin >= R - 1e-9, inside


def frame():
    """(z of the lowest tile face, number of tile levels, tile rings)."""
    face0 = R
    m_lo = math.floor((Z_BOT - face0) / H) - 1
    m_hi = math.floor((CAVITY_H - face0) / H) + 2
    z_bottom = face0 + m_lo * H
    reach = math.sqrt(3) / 2 * PITCH
    return z_bottom, m_hi - m_lo, math.ceil(CORE_R / reach) + 1


def bed():
    """Kept balls [(x, y, z, fuel)] and rejected centres."""
    sites = tile_sites()
    z_bottom, levels, nr = frame()
    kept, rejected = [], []
    for level in range(levels):
        for a in range(-(nr - 1), nr):
            for b in range(-(nr - 1), nr):
                if (abs(a) + abs(b) + abs(a + b)) // 2 > nr - 1:
                    continue
                for k, (lx, ly, lz) in enumerate(sites):
                    x = math.sqrt(3) / 2 * a * PITCH + lx
                    y = (b + 0.5 * a) * PITCH + ly
                    z = z_bottom + (level + 0.5) * H + lz
                    whole, centre = containment(x, y, z)
                    if whole:
                        kept.append(((level, a, b, k), x, y, z))
                    elif centre:
                        rejected.append((x, y, z))
    # fuel rule: balls above the floor by half-layer, radius^2, angle
    order = sorted(
        (b for b in kept if b[3] > 0.0),
        key=lambda b: (round((b[3] - z_bottom) / (H / 2)),
                       int((b[1] ** 2 + b[2] ** 2) * 1e6 + 0.5),
                       math.atan2(b[2], b[1]), b[0][1], b[0][2], b[0][0], b[0][3]))
    fuel = {b[0] for n, b in enumerate(order)
            if math.floor((n + 1) * FUEL_FRACTION) > math.floor(n * FUEL_FRACTION)}
    return [(x, y, z, key in fuel) for key, x, y, z in kept], rejected


# ---- materials, from the export --------------------------------------------
def read_materials():
    dens = {}
    with open(os.path.join(export, "materials.csv")) as f:
        for row in csv.DictReader(f):
            dens.setdefault(row["material"], []).append(
                (row["nuclide"], float(row["atoms_per_barn_cm"])))
    out = {}
    for name, nuclides in dens.items():
        m = openmc.Material(name=name)
        for nuc, n in nuclides:
            m.add_nuclide(nuc, n)
        m.set_density("atom/b-cm", sum(n for _, n in nuclides))
        if "graphite" in name or "carbon" in name:
            m.add_s_alpha_beta("c_Graphite_30p")
        if name == "silicon carbide":
            m.add_s_alpha_beta("c_Si_in_SiC")
            m.add_s_alpha_beta("c_C_in_SiC")
        out[name] = m
    return out


with open(os.path.join(export, "meta.csv")) as f:
    meta = {r["key"]: r["value"] for r in csv.DictReader(f)}
assert int(meta["layers"]) == LAYERS, f"the export is N = {meta['layers']}, not {LAYERS}"
P = float(meta["triso_pitch_cm"])
mats = read_materials()


# ---- geometry ----------------------------------------------------------------
def sphere_cells():
    """A TRISO particle in matrix."""
    s = [openmc.Sphere(r=r) for r in TRISO_R]
    names = ["UO2 kernel", "buffer carbon", "pyrolytic carbon", "silicon carbide",
             "pyrolytic carbon"]
    cells = [openmc.Cell(fill=mats[names[0]], region=-s[0])]
    cells += [openmc.Cell(fill=mats[names[i]], region=+s[i - 1] & -s[i]) for i in range(1, 5)]
    cells.append(openmc.Cell(fill=mats["matrix graphite"], region=+s[4]))
    return openmc.Universe(cells=cells)


def particle_lattice():
    """Simple-cubic lattice, centres at (k + offset) * P, whole particles only."""
    particle = sphere_cells()
    matrix = openmc.Universe(cells=[openmc.Cell(fill=mats["matrix graphite"])])
    lo_k = [math.floor(-FUEL_ZONE_R / P - o + 0.5) for o in OFFSET]
    hi_k = [math.ceil(FUEL_ZONE_R / P - o - 0.5) for o in OFFSET]
    n = [h - l + 1 for l, h in zip(lo_k, hi_k)]
    idx = np.indices((n[2], n[1], n[0]))  # z, y, x
    c = [(idx[2 - a] + lo_k[a] + OFFSET[a]) * P for a in range(3)]
    keep = c[0] ** 2 + c[1] ** 2 + c[2] ** 2 <= (FUEL_ZONE_R - TRISO_R[-1]) ** 2
    univ = np.full(keep.shape, matrix, dtype=object)
    univ[keep] = particle
    lat = openmc.RectLattice()
    lat.lower_left = [(lo_k[a] + OFFSET[a] - 0.5) * P for a in range(3)]
    lat.pitch = (P, P, P)
    lat.universes = univ[:, ::-1, :]      # OpenMC lists y from the top
    lat.outer = matrix
    return lat, int(keep.sum())


def pebbles():
    lat, count = particle_lattice()
    zone = openmc.Sphere(r=FUEL_ZONE_R)
    fuel = openmc.Universe(cells=[
        openmc.Cell(fill=lat, region=-zone),
        openmc.Cell(fill=mats["shell graphite"], region=+zone)])
    mod = openmc.Universe(cells=[openmc.Cell(fill=mats["shell graphite"])])
    return fuel, mod, count


def box_lattice(kept, fuel, mod):
    """OpenMC's own helper: a rectangular lattice of 30 x 30 x 80 boxes."""
    balls = [openmc.model.TRISO(R, fill=fuel if f else mod, center=(x, y, z))
             for x, y, z, f in kept]
    lower = (-CORE_R, -CORE_R, Z_BOT)
    shape = (30, 30, 80)
    size = (2 * CORE_R, 2 * CORE_R, CAVITY_H - Z_BOT)
    bed_lat = openmc.model.create_triso_lattice(
        balls, lower, [s / n for s, n in zip(size, shape)], shape, mats["helium"])
    bed_lat.outer = openmc.Universe(cells=[openmc.Cell(fill=mats["helium"])])
    return bed_lat


def tile_lattice(kept, fuel, mod):
    """A hexagonal lattice of the bed's tile. A tile's universe holds every
    ball that reaches into it (its own and its neighbours'), clipped by the
    lattice element, and tiles with the same balls share one universe."""
    z_bottom, levels, nr = frame()
    rings = nr + 1
    normals = [(math.cos(math.radians(t)), math.sin(math.radians(t))) for t in (90, 30, 150)]

    def centre(level, a, b):
        return (math.sqrt(3) / 2 * a * PITCH, (b + 0.5 * a) * PITCH,
                z_bottom + (level + 0.5) * H)

    def in_lattice(level, a, b):
        return 0 <= level < levels and (abs(a) + abs(b) + abs(a + b)) // 2 <= rings - 1

    content = {}
    for x, y, z, f in kept:
        level0 = math.floor((z - z_bottom) / H)
        a0 = round(x / (math.sqrt(3) / 2 * PITCH))
        b0 = round(y / PITCH - 0.5 * a0)
        for level in range(level0 - 1, level0 + 2):
            for a in range(a0 - 1, a0 + 2):
                for b in range(b0 - 2, b0 + 3):
                    c = centre(level, a, b)
                    d = (x - c[0], y - c[1], z - c[2])
                    # A superset of the balls that reach in is harmless.
                    if abs(d[2]) >= H / 2 + R:
                        continue
                    if any(abs(n[0] * d[0] + n[1] * d[1]) >= PITCH / 2 + R for n in normals):
                        continue
                    assert in_lattice(level, a, b), (level, a, b)
                    content.setdefault((level, a, b), []).append(
                        (tuple(round(v, 9) + 0.0 for v in d), f))

    helium = openmc.Universe(cells=[openmc.Cell(fill=mats["helium"])])
    spheres, universes_by_key = {}, {}

    def universe(balls):
        key = tuple(sorted(balls))
        if key not in universes_by_key:
            cells, outside = [], []
            for d, f in key:
                if d not in spheres:
                    spheres[d] = openmc.Sphere(x0=d[0], y0=d[1], z0=d[2], r=R)
                cell = openmc.Cell(fill=fuel if f else mod, region=-spheres[d])
                cell.translation = d
                cells.append(cell)
                outside.append(+spheres[d])
            cells.append(openmc.Cell(fill=mats["helium"],
                                     region=openmc.Intersection(outside)))
            universes_by_key[key] = openmc.Universe(cells=cells)
        return universes_by_key[key]

    lat = openmc.HexLattice()
    lat.center = (0.0, 0.0, z_bottom + levels * H / 2)
    lat.pitch = (PITCH, H)
    empty = [[[helium] * max(6 * (rings - 1 - i), 1) for i in range(rings)]
             for _ in range(levels)]
    lat.universes = empty
    for (level, a, b), balls in content.items():
        idx, local = lat.find_element(centre(level, a, b))
        assert max(abs(v) for v in local) < 1e-6, local
        iz, ring, pos = lat.get_universe_index(idx)
        empty[iz][ring][pos] = universe(balls)
    lat.universes = empty
    lat.outer = helium
    print(f"TILES {len(content)} occupied, {len(universes_by_key)} distinct universes, "
          f"{len(spheres)} distinct spheres")
    return lat


def build(kept):
    fuel, mod, per_pebble = pebbles()
    bed_lat = (tile_lattice if LAYOUT == "tiles" else box_lattice)(kept, fuel, mod)

    z_top_cav = openmc.ZPlane(z0=CAVITY_H)
    z0, zc = openmc.ZPlane(z0=0.0), openmc.ZPlane(z0=Z_CONE)
    zb = openmc.ZPlane(z0=Z_BOT, boundary_type="vacuum")
    ztop = openmc.ZPlane(z0=CAVITY_H + 130.0, boundary_type="vacuum")
    slope = (CORE_R - TUBE_R) / CONE_H
    cone = openmc.ZCone(z0=Z_CONE - TUBE_R / slope, r2=slope ** 2)
    cyl = openmc.ZCylinder(r=CORE_R)
    tube = openmc.ZCylinder(r=TUBE_R)
    cavity = ((-cyl & +z0 & -z_top_cav) | (-cone & +zc & -z0) | (-tube & +zb & -zc))
    graphite_r = openmc.ZCylinder(r=167.793)
    outer_r = openmc.ZCylinder(r=190.0, boundary_type="vacuum")
    cells = [
        openmc.Cell(fill=bed_lat, region=cavity),
        openmc.Cell(fill=mats["reflector graphite"],
                    region=-graphite_r & +zb & -ztop & ~cavity),
        openmc.Cell(fill=mats["boronated carbon brick"],
                    region=+graphite_r & -outer_r & +zb & -ztop),
    ]
    return openmc.Geometry(cells), per_pebble


# ---- what the rules say is at a point ----------------------------------------
TRISO_NAMES = ["UO2 kernel", "buffer carbon", "pyrolytic carbon", "silicon carbide",
               "pyrolytic carbon"]


def in_cavity(x, y, z):
    rho = math.hypot(x, y)
    if 0.0 < z < CAVITY_H:
        return rho < CORE_R
    if Z_CONE < z <= 0.0:
        return rho < TUBE_R + (CORE_R - TUBE_R) * (z - Z_CONE) / CONE_H
    return Z_BOT < z <= Z_CONE and rho < TUBE_R


def expected(x, y, z, grid):
    """Material name the rules put at a point of the cavity."""
    i, j, k = (math.floor(v / D) for v in (x, y, z))
    for di in (-1, 0, 1):
        for dj in (-1, 0, 1):
            for dk in (-1, 0, 1):
                for bx, by, bz, fuel in grid.get((i + di, j + dj, k + dk), ()):
                    d = (x - bx, y - by, z - bz)
                    r2 = d[0] ** 2 + d[1] ** 2 + d[2] ** 2
                    if r2 >= R * R:
                        continue
                    if not fuel or r2 >= FUEL_ZONE_R ** 2:
                        return "shell graphite"
                    c = [(round(d[a] / P - OFFSET[a]) + OFFSET[a]) * P for a in range(3)]
                    if sum(v * v for v in c) > (FUEL_ZONE_R - TRISO_R[-1]) ** 2:
                        return "matrix graphite"
                    s = math.dist(d, c)
                    for radius, name in zip(TRISO_R, TRISO_NAMES):
                        if s < radius:
                            return name
                    return "matrix graphite"
    return "helium"


def peak_gb(who):
    return resource.getrusage(who).ru_maxrss / 1024 ** 2


# ---- drive -------------------------------------------------------------------
t0 = time.time()
kept, rejected = bed()
n_fuel = sum(b[3] for b in kept)
print(f"BALLS fuel {n_fuel} moderator {len(kept) - n_fuel} rejected {len(rejected)}")

if mode == "check":
    theirs = {"fuel": set(), "moderator": set(), "rejected": set()}
    with open(os.path.join(export, "balls.csv")) as f:
        for row in csv.DictReader(f):
            theirs[row["kind"]].add(tuple(
                round(float(row[k]), 6) + 0.0 for k in ("x_cm", "y_cm", "z_cm")))
    key = lambda p: tuple(round(v, 6) + 0.0 for v in p[:3])
    mine = {"fuel": {key(b) for b in kept if b[3]},
            "moderator": {key(b) for b in kept if not b[3]},
            "rejected": {key(b) for b in rejected}}
    for k in mine:
        print(f"SET {k}: mine {len(mine[k])} outram {len(theirs[k])} "
              f"only-mine {len(mine[k] - theirs[k])} only-outram {len(theirs[k] - mine[k])}")

geometry, per_pebble = build(kept)
print(f"PARTICLES per fuel pebble {per_pebble} total {per_pebble * n_fuel} "
      f"(outram {meta['particles']})")
model = openmc.Model(geometry=geometry)
model.materials = openmc.Materials(mats.values())
settings = openmc.Settings()
settings.batches = int(os.environ.get("BATCHES", 100))
settings.inactive = int(os.environ.get("INACTIVE", 20))
settings.particles = int(os.environ.get("PARTICLES", 5000))
# "nearest" (294 K data, 300.15 K cells): OutramMC's surface tracking has no
# temperature interpolation, and both codes must run the same settings.
settings.temperature = {"default": 300.15, "method": "nearest"}
settings.source = openmc.IndependentSource(
    space=openmc.stats.Box((-70, -70, 0), (70, 70, BED_TOP)),
    constraints={"fissionable": True})
settings.source_rejection_fraction = 1e-5
if os.environ.get("RVS") == "1":
    settings.resonance_scattering = {"enable": True, "method": "rvs"}
model.settings = settings
model.export_to_model_xml()
print(f"BUILD_SECONDS {time.time() - t0:.1f}")

if mode == "xml":
    pass
elif mode == "run":
    t = time.time()
    openmc.run(threads=int(os.environ.get("THREADS", os.cpu_count())))
    print(f"RUN_SECONDS {time.time() - t:.1f}")
    print(f"PEAK_GB openmc-run {peak_gb(resource.RUSAGE_CHILDREN):.2f}")
else:
    import openmc.lib
    fuel_mats = {"UO2 kernel", "buffer carbon", "pyrolytic carbon",
                 "silicon carbide", "matrix graphite"}
    names = {m.id: m.name for m in mats.values()}
    openmc.lib.init(output=False)

    def at(p):
        m = openmc.lib.find_material(p)
        return None if m is None else names[m.id]

    bad = [b for b in kept
           if at(b[:3]) not in (fuel_mats if b[3] else {"shell graphite"})]
    empty = sum(at(p) == "helium" for p in rejected)
    grid = {}
    for b in kept:
        grid.setdefault(tuple(math.floor(v / D) for v in b[:3]), []).append(b)
    rng = np.random.default_rng(1)
    wanted = int(os.environ.get("POINTS", 200000))
    # Half the points over the whole cavity, half near ball centres, so the
    # TRISO layers are hit often.
    done, wrong, seen = 0, [], {}
    while done < wanted:
        if done % 2 == 0:
            p = rng.uniform((-CORE_R, -CORE_R, Z_BOT), (CORE_R, CORE_R, CAVITY_H))
        else:
            b = kept[rng.integers(len(kept))]
            p = np.array(b[:3]) + rng.uniform(-R, R, 3)
        p = tuple(float(v) for v in p)
        if not in_cavity(*p):
            continue
        done += 1
        want, got = expected(*p, grid), at(p)
        seen[want] = seen.get(want, 0) + 1
        if want != got:
            wrong.append((p, want, got))
    openmc.lib.finalize()
    print(f"POINTS wrong {len(wrong)} of {done}; by material {seen}")
    for row in wrong[:5]:
        print("  WRONG", row)
    print(f"PEAK_GB load-and-check {peak_gb(resource.RUSAGE_SELF):.2f}")
    print(f"GEOMETRY wrong-at-kept-centre {len(bad)} of {len(kept)}; "
          f"rejected centres that are helium {empty} of {len(rejected)}")

    colors = {mats["UO2 kernel"]: (200, 40, 40), mats["matrix graphite"]: (130, 90, 170),
              mats["shell graphite"]: (150, 150, 150), mats["helium"]: (255, 255, 255),
              mats["reflector graphite"]: (90, 90, 90), mats["buffer carbon"]: (240, 180, 60),
              mats["pyrolytic carbon"]: (60, 160, 90), mats["silicon carbide"]: (40, 80, 160),
              mats["boronated carbon brick"]: (140, 100, 60)}
    plots = openmc.Plots()
    for name, basis, origin, width in [
            ("core_xz", "xz", (0, 0, 46.8), (400, 620)),
            ("bed_xy", "xy", (0, 0, 3.0), (190, 190)),
            ("pebble", "xy", (0, 0, 3.0), (6.5, 6.5)),
            ("triso", "xy", (0, 0, 3.0), (0.6, 0.6))]:
        p = openmc.Plot()
        p.filename, p.basis, p.origin, p.width = name, basis, origin, width
        p.pixels = (1200, int(1200 * width[1] / width[0]))
        p.color_by, p.colors = "material", colors
        plots.append(p)
    model.plots = plots
    model.export_to_model_xml()
    openmc.plot_geometry()
