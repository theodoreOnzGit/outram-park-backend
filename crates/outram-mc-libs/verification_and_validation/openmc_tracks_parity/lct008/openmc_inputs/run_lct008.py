import os, shutil, openmc

case_dir = "/home/antigravity/theodoreOnzGit/outram-park-backend/crates/outram-mc-libs/verification_and_validation/icsbep/leu-comp-therm-008"
out_dir = "/home/antigravity/openmc-parity/lct008"
os.chdir(out_dir)
os.environ["OPENMC_CROSS_SECTIONS"] = "/home/antigravity/openmc-data/endfb-viii.0-hdf5/cross_sections.xml"
openmc.config["cross_sections"] = os.environ["OPENMC_CROSS_SECTIONS"]

shutil.copy(f"{case_dir}/geometry.xml", f"{out_dir}/geometry.xml")
with open(f"{case_dir}/materials.xml") as f:
    mat_xml = f.read()
# Map ENDF/B-VII.0 thermal scattering name to ENDF/B-VIII.0 if needed
mat_xml = mat_xml.replace('name="HH2O"', 'name="c_H_in_H2O"').replace('name="c_H_in_H2O"', 'name="c_H_in_H2O"')
with open(f"{out_dir}/materials.xml", "w") as f:
    f.write(mat_xml)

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
    space=openmc.stats.Box([-12.2682, -12.2682, -50.0], [12.2682, 12.2682, 50.0]),
    angle=openmc.stats.Isotropic(),
    energy=openmc.stats.Discrete([2.0e6], [1.0]),
    constraints={"fissionable": True},
)
settings.track = [(1, 1, i) for i in range(1, 21)]
settings.output = {"summary": True, "tallies": False}
settings.export_to_xml(f"{out_dir}/settings.xml")

openmc.run(openmc_exec="/home/antigravity/openmc-install/bin/openmc", threads=1)

tracks = openmc.Tracks("tracks.h5")
for tr in tracks[:5]:
    print(f"=== id={list(tr.identifier)} ===")
    for si, st in enumerate(tr.particle_tracks[0].states[:8]):
        r, u = st["r"], st["u"]
        print(f"  [{si}] r=({r[0]:.17g},{r[1]:.17g},{r[2]:.17g}) u=({u[0]:.17g},{u[1]:.17g},{u[2]:.17g}) E={st['E']:.17g} w={st['wgt']:.17g} mat={st['material_id']}")
