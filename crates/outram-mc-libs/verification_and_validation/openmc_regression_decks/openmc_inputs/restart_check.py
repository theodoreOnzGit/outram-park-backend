"""Does OpenMC's restart from a state point reproduce its own uninterrupted run?

usage: restart_check.py <regression_tests> <libopenmc.so> <shim.so> <test> <batch>

Runs the test's deck with a state point at <batch>, restarts from it, and
compares `k` by generation, the global tallies and every tally's results of
the two final state points as bytes.
"""
import os
import pathlib
import subprocess
import sys
import tempfile
import xml.etree.ElementTree as ET

import h5py

CHILD = """
import ctypes, sys
library = ctypes.CDLL(sys.argv[1])
args = [b"openmc", b"-s", b"1"] + [a.encode() for a in sys.argv[2:]]
argv = (ctypes.c_char_p * len(args))(*args)
for name, call in (("init", lambda: library.openmc_init(len(args), argv, None)),
                   ("run", library.openmc_run), ("finalize", library.openmc_finalize)):
    status = call()
    if status != 0:
        sys.exit(f"openmc_{name}: {status}")
"""


def run(work, lib, shim, *args):
    env = dict(os.environ, LD_PRELOAD=shim, OMP_NUM_THREADS="1")
    subprocess.run([sys.executable, "-c", CHILD, lib, *args], cwd=work, env=env, check=True,
                   stdout=subprocess.DEVNULL)


def final(work):
    path = max(work.glob("statepoint.*.h5"), key=lambda p: int(p.name.split(".")[1]))
    with h5py.File(path) as f:
        out = {"batch": int(f["current_batch"][()]),
               "k_generation": f["k_generation"][()].tobytes(),
               "k_combined": f["k_combined"][()].tobytes(),
               "global_tallies": f["global_tallies"][()].tobytes()}
        for name in f["tallies"]:
            if name.startswith("tally "):
                out[name] = f["tallies"][name]["results"][()].tobytes()
    return out


def main():
    tests, lib, shim, test, batch = sys.argv[1:]
    sys.path.insert(0, str(pathlib.Path(__file__).parent))
    sys.dont_write_bytecode = True
    from gen_deck import deck_text
    lib, shim = os.path.abspath(lib), os.path.abspath(shim)
    root = ET.fromstring(deck_text(pathlib.Path(tests) / test).replace('"C0"', '"C12"'))
    settings = root.find("settings")
    old = settings.find("state_point")
    if old is not None:
        settings.remove(old)
    last = int(settings.findtext("batches"))
    batches = ET.SubElement(ET.SubElement(settings, "state_point"), "batches")
    batches.text = f"{batch} {last}"
    with tempfile.TemporaryDirectory() as tmp:
        work = pathlib.Path(tmp)
        (work / "model.xml").write_text(ET.tostring(root, encoding="unicode"))
        run(work, lib, shim)
        whole = final(work)
        saved = next(p for p in work.glob("statepoint.*.h5") if int(p.name.split(".")[1]) == int(batch))
        saved = saved.rename(work / "restart.h5")
        for p in work.glob("statepoint.*.h5"):
            p.unlink()
        run(work, lib, shim, "-r", str(saved))
        again = final(work)
    differ = [key for key in whole if whole[key] != again.get(key)]
    print(f"{test}: restart at batch {batch}, final batch {whole['batch']} / {again['batch']}, "
          f"compared {sorted(whole)}: {'identical' if not differ else 'DIFFER ' + str(differ)}")


if __name__ == "__main__":
    main()
