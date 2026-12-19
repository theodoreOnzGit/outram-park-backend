import os, openmc

script_dir = os.path.dirname(os.path.abspath(__file__))
out_dir = os.environ.get("OPENMC_PARITY_OUT", os.path.join(script_dir, "hst009"))
os.makedirs(out_dir, exist_ok=True)
os.chdir(out_dir)
xs = os.environ.get("OPENMC_CROSS_SECTIONS") or openmc.config.get("cross_sections")
if not xs:
    raise RuntimeError("Set OPENMC_CROSS_SECTIONS to your cross_sections.xml path")
openmc.config["cross_sections"] = xs
openmc_exec = os.environ.get("OPENMC_EXEC", "openmc")

sol = openmc.Material(name="uranium oxyfluoride solution")
sol_comps = [
    ("U234", 1.7561e-05),
    ("U235", 1.6626e-03),
    ("U236", 8.8837e-06),
    ("U238", 9.4079e-05),
    ("F19", 3.5663e-03),
    ("O16", 3.334735656e-02 + 1.264344e-05),
    ("H1", 5.9587e-02),
]
sol.set_density("atom/b-cm", sum(d for _, d in sol_comps))
for n, d in sol_comps:
    sol.add_nuclide(n, d, "ao")
sol.add_s_alpha_beta("c_H_in_H2O")
sol.temperature = 293.6

tank = openmc.Material(name="1100 aluminium tank")
tank_comps = [
    ("Al27", 5.9699e-02),
    ("Si28", 5.09126279536e-04),
    ("Si29", 2.5851979832e-05),
    ("Si30", 1.7041740632e-05),
    ("Mn55", 1.4853e-05),
]
tank.set_density("atom/b-cm", sum(d for _, d in tank_comps))
for n, d in tank_comps:
    tank.add_nuclide(n, d, "ao")
tank.temperature = 293.6

water = openmc.Material(name="water reflector")
water_comps = [
    ("H1", 6.6659e-02),
    ("O16", 3.3316368309e-02 + 1.2631691e-05),
]
water.set_density("atom/b-cm", sum(d for _, d in water_comps))
for n, d in water_comps:
    water.add_nuclide(n, d, "ao")
water.add_s_alpha_beta("c_H_in_H2O")
water.temperature = 293.6

materials = openmc.Materials([sol, tank, water])

s1 = openmc.Sphere(r=11.5177)
s2 = openmc.Sphere(r=11.6764)
s3 = openmc.Sphere(r=35.0, boundary_type="vacuum")
cells = [
    openmc.Cell(fill=sol, region=-s1),
    openmc.Cell(fill=tank, region=+s1 & -s2),
    openmc.Cell(fill=water, region=+s2 & -s3),
]
geometry = openmc.Geometry(cells)

settings = openmc.Settings()
settings.run_mode = "eigenvalue"
settings.seed = 1
settings.particles = 50
settings.batches = 5
settings.inactive = 2
settings.generations_per_batch = 1
settings.temperature = {"default": 293.6, "method": "nearest"}
settings.ptables = True
settings.survival_biasing = False
settings.source = openmc.IndependentSource(
    space=openmc.stats.Box([-11.5177, -11.5177, -11.5177], [11.5177, 11.5177, 11.5177]),
    angle=openmc.stats.Isotropic(),
    energy=openmc.stats.Discrete([2.0e6], [1.0]),
    constraints={"fissionable": True},
)
settings.track = [(1, 1, i) for i in range(1, 21)]
settings.output = {"summary": True, "tallies": False}

model = openmc.Model(geometry=geometry, materials=materials, settings=settings)
model.run(openmc_exec=openmc_exec, threads=1)

tracks = openmc.Tracks("tracks.h5")
for tr in tracks[:5]:
    print(f"=== id={list(tr.identifier)} ===")
    for si, st in enumerate(tr.particle_tracks[0].states[:8]):
        r, u = st["r"], st["u"]
        print(f"  [{si}] r=({r[0]:.17g},{r[1]:.17g},{r[2]:.17g}) u=({u[0]:.17g},{u[1]:.17g},{u[2]:.17g}) E={st['E']:.17g} w={st['wgt']:.17g} mat={st['material_id']}")
