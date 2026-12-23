# SPDX-License-Identifier: AGPL-3.0-only
"""OpenMC model of tutorial 8's Seker bed of HTR-10 (code-to-code check).

The geometry is written here from the rules (Seker & Colak 2003, as
`outram_mc_libs::model::bed` states them), NOT read from Outram Park. The
export of `--example seker_bed_export` is used only for the atom densities,
the TRISO pitch, and as the thing the ball list is compared against.

    python seker_bed.py EXPORT_DIR check   # compare balls, ask the geometry, plot
    python seker_bed.py EXPORT_DIR run     # k-eigenvalue

Needs OPENMC_CROSS_SECTIONS. Set BATCHES / INACTIVE / PARTICLES / THREADS in
the environment to change the run size.
"""
import csv
import math
import os
import sys
import time

import numpy as np
import openmc
import openmc.model

export, mode = sys.argv[1], sys.argv[2]
LAYERS = 12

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


def bed():
    """Kept balls [(x, y, z, fuel)] and rejected centres."""
    sites = tile_sites()
    face0 = R
    m_lo = math.floor((Z_BOT - face0) / H) - 1
    m_hi = math.floor((CAVITY_H - face0) / H) + 2
    z_bottom = face0 + m_lo * H
    reach = math.sqrt(3) / 2 * PITCH
    nr = math.ceil(CORE_R / reach) + 1
    kept, rejected = [], []
    for level in range(m_hi - m_lo):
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


def build(kept):
    fuel, mod, per_pebble = pebbles()
    balls = [openmc.model.TRISO(R, fill=fuel if f else mod, center=(x, y, z))
             for x, y, z, f in kept]
    lower = (-CORE_R, -CORE_R, Z_BOT)
    shape = (30, 30, 80)
    size = (2 * CORE_R, 2 * CORE_R, CAVITY_H - Z_BOT)
    bed_lat = openmc.model.create_triso_lattice(
        balls, lower, [s / n for s, n in zip(size, shape)], shape, mats["helium"])
    bed_lat.outer = openmc.Universe(cells=[openmc.Cell(fill=mats["helium"])])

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
settings.temperature = {"default": 300.15, "method": "interpolation"}
settings.source = openmc.IndependentSource(
    space=openmc.stats.Box((-70, -70, 0), (70, 70, BED_TOP)),
    constraints={"fissionable": True})
settings.source_rejection_fraction = 1e-5
model.settings = settings
model.export_to_model_xml()
print(f"BUILD_SECONDS {time.time() - t0:.1f}")

if mode == "run":
    t = time.time()
    openmc.run(threads=int(os.environ.get("THREADS", os.cpu_count())))
    print(f"RUN_SECONDS {time.time() - t:.1f}")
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
    openmc.lib.finalize()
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
