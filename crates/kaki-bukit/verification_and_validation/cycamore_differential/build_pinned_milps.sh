#!/bin/bash
# SPDX-License-Identifier: AGPL-3.0-only
# Rebuilds the pinned CYCLUS d4faab7 + CYCAMORE fee8c80 with
# -DDEFAULT_ALLOW_MILPS=TRUE (CYCLUS_HAS_COIN 1) into <prefix>: the reference
# for the managerinst/ and growthregion/ decks (gh:#2012). The default pinned
# build (build_pinned.sh) has no COIN, and there GrowthRegion's constructor
# throws "Growth Region requires that Cyclus & Cycamore be compiled with COIN
# support." -- including when it is merely listed in <archetypes>, which is why
# the deployinst/ decks do not list it.
# Run build_pinned.sh first: this reuses its <work-dir> (sources, conda env with
# coin-or-cbc 2.10, googletest, the hand-written cyclus/system.py) and copies
# the nuclear-data file from <pinned-prefix>.
# Recorded 2026-12-01, 4 cores: CYCLUS ~12 min (with its unit tests), CYCAMORE ~3 min.
# Re-run end to end 2026-12-01 in a fresh work directory after build_pinned.sh:
# 6.2 min, exit 0, CYCLUS_HAS_COIN 1; reproduces the committed managerinst/ and
# growthregion/ tables (README.md, "Reproducing the references").
# Usage: build_pinned_milps.sh <work-dir> <pinned-prefix> <milps-prefix>
#   run: CYB_LIB=$W/mamba/envs/cyb/lib SQLITE3=$W/mamba/envs/cyb/bin/sqlite3 \
#          bash run_cyclus.sh <milps-prefix> growthregion
set -eu
W=$1; PIN=$2; P=$3
B=$W/mamba/envs/cyb
export PATH=$B/bin:$PATH
export PYTHONPATH=$W/src/pypkg
M=$W/src-milps; mkdir -p "$M"
for n in cyclus cycamore; do
  [ -d "$M/$n" ] || { cp -a "$W/src/$n" "$M/$n"; rm -rf "$M/$n/build"; }
  mkdir -p "$M/$n/build/cyclus"; cp "$W/src/pypkg/cyclus/system.py" "$M/$n/build/cyclus/"
done
common=(-G Ninja -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX=$P -DDEPS_ROOT_DIR=$B
  -DUSE_TESTING=OFF -DFETCHCONTENT_SOURCE_DIR_GOOGLETEST=$W/src/googletest
  -DPython3_EXECUTABLE=$B/bin/python -DDEFAULT_ALLOW_MILPS=TRUE -DCOIN_ROOT_DIR=$B)
(cd "$M/cyclus/build" && cmake .. "${common[@]}" -DCMAKE_PREFIX_PATH=$B && ninja install)
grep -q "CYCLUS_HAS_COIN 1" "$P/include/cyclus/platform.h"
(cd "$M/cycamore/build" && cmake .. "${common[@]}" -DCMAKE_PREFIX_PATH="$P;$B" -DCYCLUS_ROOT_DIR=$P && ninja install)
cp "$PIN/share/cyclus/cyclus_nuc_data.h5" "$P/share/cyclus/"
