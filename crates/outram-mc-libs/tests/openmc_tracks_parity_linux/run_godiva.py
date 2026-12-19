import os
import openmc

script_dir = os.path.dirname(os.path.abspath(__file__))
out_dir = os.environ.get("OPENMC_PARITY_OUT", os.path.join(script_dir, "godiva"))
os.makedirs(out_dir, exist_ok=True)
os.chdir(out_dir)
xs = os.environ.get("OPENMC_CROSS_SECTIONS") or openmc.config.get("cross_sections")
if not xs:
    raise RuntimeError("Set OPENMC_CROSS_SECTIONS to your cross_sections.xml path")
openmc.config["cross_sections"] = xs
openmc_exec = os.environ.get("OPENMC_EXEC", "openmc")

mat = openmc.Material(name="Godiva HEU")
mat.set_density("atom/b-cm", 4.9184e-4 + 4.4994e-2 + 2.4984e-3)
mat.add_nuclide("U234", 4.9184e-4, "ao")
mat.add_nuclide("U235", 4.4994e-2, "ao")
mat.add_nuclide("U238", 2.4984e-3, "ao")
mat.temperature = 293.6

materials = openmc.Materials([mat])

sph = openmc.Sphere(r=8.7407, boundary_type="vacuum")
cell = openmc.Cell(fill=mat, region=-sph)
geometry = openmc.Geometry([cell])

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
    space=openmc.stats.Box([-8.7407, -8.7407, -8.7407], [8.7407, 8.7407, 8.7407]),
    angle=openmc.stats.Isotropic(),
    energy=openmc.stats.Discrete([2.0e6], [1.0]),
    constraints={"fissionable": True},
)
settings.track = [(1, 1, i) for i in range(1, 21)]
settings.output = {"summary": True, "tallies": False}

model = openmc.Model(geometry=geometry, materials=materials, settings=settings)
model.run(openmc_exec=openmc_exec, threads=1)

tracks = openmc.Tracks("tracks.h5")
print(f"Loaded {len(tracks)} tracks")
for ti in range(min(5, len(tracks))):
    tr = tracks[ti]
    print(f"--- Track {ti+1} (id={tr.identifier}) ---")
    for ps in tr.particle_tracks:
        states = ps.states
        print(f"  particle states: {len(states)}")
        for si, st in enumerate(states[:10]):
            r = st["r"]
            u = st["u"]
            print(
                f"    [{si}] event={st['event_mt']} r=({r[0]:.17g}, {r[1]:.17g}, {r[2]:.17g}) "
                f"u=({u[0]:.17g}, {u[1]:.17g}, {u[2]:.17g}) E={st['E']:.17g} w={st['wgt']:.17g}"
            )
