# SPDX-License-Identifier: AGPL-3.0-only
"""OpenMC (PETIR shim, one thread) transporting a uranium-water sphere from
HDF5 files written by OpenMC and by njoy, from the same ACE tables.

usage: python transport_water.py <dir of ACE tables> <dir of njoy .h5>
       <openmc-bit-parity/install/bin/openmc> <libpetir_libm_shim.so>
Run in an empty directory. The ACE tables are made by `write_ace_library`
(U234, U235, U238, H1, O16 at 293.6 K and HinH2O), njoy's files by
`ace_to_hdf5`; OpenMC's are converted here.
"""
import os, shutil, subprocess, sys
import h5py, openmc, openmc.data
ace, ours, binary, shim = [os.path.abspath(p) for p in sys.argv[1:5]]
NUCLIDES = ["U234", "U235", "U238", "H1", "O16"]
out = {}
for label in ["openmc", "njoy"]:
    d = os.path.abspath(label); os.makedirs(d, exist_ok=True)
    lib = openmc.data.DataLibrary()
    for n in NUCLIDES + ["HinH2O"]:
        target = f"{d}/{n}.h5"
        if label == "njoy":
            shutil.copy(f"{ours}/{n}.h5", target)
        else:
            kind = openmc.data.ThermalScattering if n == "HinH2O" else openmc.data.IncidentNeutron
            kind.from_ace(f"{ace}/{n}.ace").export_to_hdf5(target, "w")
        lib.register_file(target)
    lib.export_to_xml(f"{d}/cross_sections.xml")
    with h5py.File(f"{d}/HinH2O.h5") as h:
        table = next(iter(h))
    m = openmc.Material(); m.set_density("sum")
    for n, a in [("U234", 1.0e-5), ("U235", 1.0e-3), ("U238", 7.0e-5), ("H1", 6.2e-2), ("O16", 3.3e-2)]:
        m.add_nuclide(n, a)
    m.add_s_alpha_beta(table)
    mats = openmc.Materials([m]); mats.cross_sections = f"{d}/cross_sections.xml"
    s = openmc.Sphere(r=16.0, boundary_type="vacuum")
    geom = openmc.Geometry([openmc.Cell(fill=m, region=-s)])
    st = openmc.Settings(); st.particles = 5000; st.batches = 30; st.inactive = 5; st.seed = 1
    openmc.Model(geom, mats, st).export_to_model_xml(f"{d}/model.xml")
    env = dict(os.environ, LD_PRELOAD=shim)
    r = subprocess.run([binary, "-s", "1"], cwd=d, env=env, capture_output=True, text=True)
    if r.returncode:
        sys.exit(r.stdout[-3000:] + r.stderr[-3000:])
    with h5py.File(f"{d}/statepoint.30.h5") as h:
        out[label] = (h["k_generation"][()], h["k_combined"][()], h["source_bank"][()].tobytes(), h["global_tallies"][()].tobytes())
    print(label, "table", table, "k_combined =", out[label][1])
a, b = out["openmc"], out["njoy"]
print("k_generation identical:", a[0].tobytes() == b[0].tobytes(), len(a[0]), "generations")
print("k_combined identical:", a[1].tobytes() == b[1].tobytes())
print("source bank identical:", a[2] == b[2])
print("global tallies identical:", a[3] == b[3])
