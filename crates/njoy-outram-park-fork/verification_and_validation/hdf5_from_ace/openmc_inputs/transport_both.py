# SPDX-License-Identifier: AGPL-3.0-only
"""OpenMC (PETIR shim, one thread) transporting a bare uranium sphere from
its own HDF5 files and from njoy's.

usage: python transport_both.py <make_references.py output> <dir with njoy_U23x.h5>
       <openmc-bit-parity/install/bin/openmc>
Run in an empty directory.
"""
import os, shutil, subprocess, sys
import h5py, numpy as np, openmc, openmc.data
refs, ours, binary = sys.argv[1:4]
out = {}
for label, files in [("openmc", {n: f"{refs}/{n}.h5" for n in ["U234","U235","U238"]}),
                     ("njoy", {n: f"{ours}/njoy_{n}.h5" for n in ["U234","U235","U238"]})]:
    d = os.path.abspath(label); os.makedirs(d, exist_ok=True)
    lib = openmc.data.DataLibrary()
    for n, f in files.items():
        shutil.copy(f, f"{d}/{n}.h5"); lib.register_file(f"{d}/{n}.h5")
    lib.export_to_xml(f"{d}/cross_sections.xml")
    m = openmc.Material(); m.set_density("atom/b-cm", 0.04842)
    m.add_nuclide("U234", 0.00049); m.add_nuclide("U235", 0.04500); m.add_nuclide("U238", 0.00293)
    mats = openmc.Materials([m]); mats.cross_sections = f"{d}/cross_sections.xml"
    s = openmc.Sphere(r=8.7407, boundary_type="vacuum")
    geom = openmc.Geometry([openmc.Cell(fill=m, region=-s)])
    st = openmc.Settings(); st.particles = 5000; st.batches = 30; st.inactive = 5; st.seed = 1
    openmc.Model(geom, mats, st).export_to_model_xml(f"{d}/model.xml")
    # Built from source: `cargo build --release --manifest-path
    # reference-data/ace/openmc-bit-parity/shim/Cargo.toml --target-dir target/petir-shim`.
    shim = os.path.join(os.path.dirname(os.path.abspath(__file__)),
                        "../../../../../target/petir-shim/release/libpetir_libm_shim.so")
    env = dict(os.environ, LD_PRELOAD=os.path.normpath(shim))
    r = subprocess.run([binary, "-s", "1"], cwd=d, env=env, capture_output=True, text=True)
    if r.returncode:
        sys.exit(r.stdout[-2000:] + r.stderr[-2000:])
    with h5py.File(f"{d}/statepoint.30.h5") as h:
        out[label] = (h["k_generation"][()], h["k_combined"][()], h["source_bank"][()].tobytes(), h["global_tallies"][()].tobytes())
    print(label, "k =", out[label][1], "leakage-and-k tallies read")
a, b = out["openmc"], out["njoy"]
print("k_generation identical:", a[0].tobytes() == b[0].tobytes(), len(a[0]), "generations")
print("k_combined identical:", a[1].tobytes() == b[1].tobytes())
print("source bank identical:", a[2] == b[2])
print("global tallies identical:", a[3] == b[3])
