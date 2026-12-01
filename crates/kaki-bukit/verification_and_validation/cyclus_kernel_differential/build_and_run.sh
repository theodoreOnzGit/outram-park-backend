#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-only
# Builds harness.cc against libcyclus built at the pinned commit (cyclus
# d4faab7) and harness_gaps.cc and writes output/kernel.txt and output/gaps.txt. P is the install prefix of that
# build, B the conda env holding its dependencies (see README.md, "Route").
set -euo pipefail
SP=${SP:-/tmp/claude-0/-home-user-outram-park-backend/e5e52853-4fd9-57dc-be15-6cac7505470b/scratchpad}
P=${P:-$SP/pin}
B=${B:-$SP/mamba/envs/cyb}
HERE=$(cd "$(dirname "$0")" && pwd)
CXXFLAGS="-std=c++17 -O2 -I$P/include -I$P/include/cyclus -I$B/include \
  -I$B/include/libxml++-4.0 -I$B/lib/libxml++-4.0/include -I$B/include/libxml2 \
  -I$B/include/glibmm-2.68 -I$B/lib/glibmm-2.68/include -I$B/include/glib-2.0 \
  -I$B/lib/glib-2.0/include -I$B/include/sigc++-3.0 -I$B/lib/sigc++-3.0/include"
LDFLAGS="-L$P/lib -lcyclus -L$B/lib -lhdf5 -Wl,-rpath,$P/lib -Wl,-rpath,$B/lib -Wl,-rpath-link,$B/lib"
# harness.cc -> output/kernel.txt; harness_gaps.cc (second pass) -> output/gaps.txt
for h in harness:kernel harness_gaps:gaps; do
  src=${h%%:*}; out=${h##*:}
  $B/bin/x86_64-conda-linux-gnu-c++ $CXXFLAGS "$HERE/$src.cc" $LDFLAGS -o "$SP/kernel_$src"
  CYCLUS_NUC_DATA=$P/share/cyclus/cyclus_nuc_data.h5 "$SP/kernel_$src" \
    > "$HERE/output/$out.txt" 2> "$SP/kernel_$src.err"
  wc -l "$HERE/output/$out.txt"
done
