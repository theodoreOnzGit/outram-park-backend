#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-only
# Builds harness.cc against libcyclus built from source at the pinned commit
# d4faab7 (install prefix P) with the conda build environment B, and writes
# out.txt beside this script.
# Usage: P=<pin prefix> B=<conda env> bash build_and_run.sh
set -euo pipefail
cd "$(dirname "$0")"
: "${P:?set P to the pinned cyclus install prefix}"
: "${B:?set B to the conda build env}"
"$B/bin/x86_64-conda-linux-gnu-c++" -std=c++17 -O2 -I"$P/include" -I"$P/include/cyclus" \
  -I"$B/include" -I"$B/include/libxml++-4.0" -I"$B/lib/libxml++-4.0/include" \
  -I"$B/include/libxml2" -I"$B/include/glibmm-2.68" -I"$B/lib/glibmm-2.68/include" \
  -I"$B/include/glib-2.0" -I"$B/lib/glib-2.0/include" -I"$B/include/sigc++-3.0" \
  -I"$B/lib/sigc++-3.0/include" harness.cc -L"$P/lib" -lcyclus -L"$B/lib" -lhdf5 \
  -Wl,-rpath,"$P/lib" -Wl,-rpath,"$B/lib" -Wl,-rpath-link,"$B/lib" -o harness
CYCLUS_NUC_DATA="$P/share/cyclus/cyclus_nuc_data.h5" ./harness > out.txt
rm -f harness
