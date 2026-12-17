#!/bin/bash
# SPDX-License-Identifier: AGPL-3.0-only
# Builds CYCLUS d4faab7 and CYCAMORE fee8c80 from source into <prefix>, the
# reference every cycamore_differential case is run against. Recorded
# 2026-12-01 on a 4-core container: CYCLUS ~6 min, CYCAMORE ~3 min.
# Re-run end to end 2026-12-01 in a fresh work directory (clone, conda env,
# both builds): 6.5 min, exit 0 (README.md, "Reproducing the references").
# Usage: build_pinned.sh <work-dir> <prefix>
#   needs: micromamba on PATH (conda-forge reachable) and git (github.com).
# The workarounds below are each for a failure seen on the first attempt:
#   * googletest: CMake FetchContent downloads a GitHub archive, which this
#     container's proxy blocks; a git clone of the same tag is passed instead.
#   * cyclus/system.py: generated only when Cython is found; Python bindings
#     are not needed here, so it is written from system.py.in by hand with the
#     values cmake prints (CY_LARGE_INT 2147483647, CY_LARGE_DOUBLE 1e299,
#     CY_NEAR_ZERO 1e-08) and put where cycpp.py's sidecar looks for it.
#   * glib: libxml++'s pkg-config names glib headers that conda's libxml++
#     does not pull in.
set -eu
W=$1; P=$2
export MAMBA_ROOT_PREFIX=$W/mamba
micromamba create -y -q -n cyb -c conda-forge cmake make ninja cxx-compiler \
  boost-cpp libboost-devel hdf5 sqlite libxmlpp-4.0 libxml2-devel glib \
  coin-or-cbc coin-or-clp libblas liblapack python=3.12 pkg-config gtest
B=$W/mamba/envs/cyb
export PATH=$B/bin:$PATH
mkdir -p "$W/src" && cd "$W/src"
for p in cyclus:d4faab7ce0566ccb8febfcf50915cdeedee59db0 cycamore:fee8c80190e0b91dafccae6b1a3129dc544441e8; do
  n=${p%%:*}; s=${p#*:}
  [ -d $n ] || (git init -q $n && cd $n && git remote add origin https://github.com/cyclus/$n.git \
    && git fetch -q --depth 1 origin $s && git checkout -q FETCH_HEAD)
done
[ -d googletest ] || git clone -q --depth 1 -b v1.14.0 https://github.com/google/googletest.git
sed -e 's/@CY_LARGE_INT@/2147483647/;s/@CY_LARGE_DOUBLE@/1e299/;s/@CY_NEAR_ZERO@/1e-08/' \
  cyclus/cyclus/system.py.in > cyclus/cyclus/system.py
mkdir -p pypkg/cyclus cyclus/build/cyclus cycamore/build/cyclus
touch pypkg/cyclus/__init__.py
for d in pypkg/cyclus cyclus/build/cyclus cycamore/build/cyclus; do cp cyclus/cyclus/system.py $d/; done
export PYTHONPATH=$W/src/pypkg
CC=$B/bin/x86_64-conda-linux-gnu-cc; CXX=$B/bin/x86_64-conda-linux-gnu-c++
common=(-G Ninja -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX=$P -DDEPS_ROOT_DIR=$B
  -DUSE_TESTING=OFF -DFETCHCONTENT_SOURCE_DIR_GOOGLETEST=$W/src/googletest
  -DCMAKE_CXX_COMPILER=$CXX -DCMAKE_C_COMPILER=$CC -DPython3_EXECUTABLE=$B/bin/python)
(cd cyclus/build && cmake .. "${common[@]}" -DCMAKE_PREFIX_PATH=$B && ninja install)
export PATH=$P/bin:$PATH
(cd cycamore/build && cmake .. "${common[@]}" -DCMAKE_PREFIX_PATH="$P;$B" -DCYCLUS_ROOT_DIR=$P && ninja install)
# pyne decay/atomic-mass data, from the conda cyclus package (same file 1.6.0 ships)
[ -f $P/share/cyclus/cyclus_nuc_data.h5 ] || {
  micromamba create -y -q -n cy -c conda-forge cyclus=1.6.0
  cp $W/mamba/envs/cy/share/cyclus/cyclus_nuc_data.h5 $P/share/cyclus/; }
echo "run: CYB_LIB=$B/lib SQLITE3=$B/bin/sqlite3 bash run_cyclus.sh $P [archetype]"
