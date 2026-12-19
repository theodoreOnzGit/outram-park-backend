import os, openmc

script_dir = os.path.dirname(os.path.abspath(__file__))
out_dir = os.environ.get("OPENMC_PARITY_OUT", os.path.join(script_dir, "jemima"))
os.makedirs(out_dir, exist_ok=True)
os.chdir(out_dir)
xs = os.environ.get("OPENMC_CROSS_SECTIONS") or openmc.config.get("cross_sections")
if not xs:
    raise RuntimeError("Set OPENMC_CROSS_SECTIONS to your cross_sections.xml path")
openmc.config["cross_sections"] = xs
openmc_exec = os.environ.get("OPENMC_EXEC", "openmc")

core = openmc.Material(name="oralloy core")
core.set_density("atom/b-cm", 8.4430e-05 + 7.7777e-03 + 3.9671e-02)
core.add_nuclide("U234", 8.4430e-05, "ao")
core.add_nuclide("U235", 7.7777e-03, "ao")
core.add_nuclide("U238", 3.9671e-02, "ao")
core.temperature = 293.6

refl = openmc.Material(name="natural uranium reflector")
refl.set_density("atom/b-cm", 2.6433e-06 + 3.4603e-04 + 4.7711e-02)
refl.add_nuclide("U234", 2.6433e-06, "ao")
refl.add_nuclide("U235", 3.4603e-04, "ao")
refl.add_nuclide("U238", 4.7711e-02, "ao")
refl.temperature = 293.6

materials = openmc.Materials([core, refl])

z_bot = openmc.ZPlane(z0=0.0, boundary_type="vacuum")
z_core_lo = openmc.ZPlane(z0=7.62)
z_core_hi = openmc.ZPlane(z0=39.571)
z_top = openmc.ZPlane(z0=47.0894, boundary_type="vacuum")
r_core = openmc.ZCylinder(r=19.05)
r_out = openmc.ZCylinder(r=26.6446, boundary_type="vacuum")

cells = [
    openmc.Cell(fill=refl, region=+z_bot & -z_core_lo & -r_out),
    openmc.Cell(fill=core, region=+z_core_lo & -z_core_hi & -r_core),
    openmc.Cell(fill=refl, region=+z_core_lo & -z_core_hi & +r_core & -r_out),
    openmc.Cell(fill=refl, region=+z_core_hi & -z_top & -r_out),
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
    space=openmc.stats.Box([-19.05, -19.05, 7.62], [19.05, 19.05, 39.571]),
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
