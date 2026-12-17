#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-only
# Builds harness.cc against libcyclus built at the pinned commit (cyclus
# d4faab7, Release) with the same -O3 -DNDEBUG the library was built with
# (the distribution wrappers are header-inline, so they are compiled here),
# and writes out.txt. P is the install prefix of that build, B the conda env
# holding its dependencies (Boost 1.85.0 headers).
set -euo pipefail
SP=${SP:-/tmp/claude-0/-home-user-outram-park-backend/e5e52853-4fd9-57dc-be15-6cac7505470b/scratchpad}
P=${P:-$SP/pin}
B=${B:-$SP/mamba/envs/cyb}
HERE=$(cd "$(dirname "$0")" && pwd)
$B/bin/x86_64-conda-linux-gnu-c++ -std=c++17 -O3 -DNDEBUG -I$P/include -I$P/include/cyclus -I$B/include \
  -I$B/include/libxml++-4.0 -I$B/lib/libxml++-4.0/include -I$B/include/libxml2 \
  -I$B/include/glibmm-2.68 -I$B/lib/glibmm-2.68/include -I$B/include/glib-2.0 \
  -I$B/lib/glib-2.0/include -I$B/include/sigc++-3.0 -I$B/lib/sigc++-3.0/include \
  "$HERE/harness.cc" -L$P/lib -lcyclus -L$B/lib -lhdf5 -Wl,-rpath,$P/lib -Wl,-rpath,$B/lib \
  -Wl,-rpath-link,$B/lib -o "$SP/random_harness"
CYCLUS_NUC_DATA=$P/share/cyclus/cyclus_nuc_data.h5 "$SP/random_harness" \
  > "$HERE/out.txt" 2> "$SP/random_harness.err"
wc -lc "$HERE/out.txt"
