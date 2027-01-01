#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-only
# Build LIGGGHTS-PUBLIC 3d5c00f2 (serial, MPI stubs, the two-line precision
# patch) and PETIR's libm shim, for references that hold the maths library
# fixed (gh:#2241).
#   ./build_liggghts_petir.sh <LIGGGHTS-PUBLIC checkout> <new work dir>
# Then: LD_PRELOAD=<shim> <work dir>/src/lmp_serial -in in.<deck>
set -eu
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
src=$(cd "$1" && pwd)
[ "$(git -C "$src" rev-parse --short=8 HEAD)" = 3d5c00f2 ] || { echo "not at 3d5c00f2" >&2; exit 1; }
mkdir "$2"
cp -r "$src/src" "$2/src"
cd "$2/src"
sed -i -e 's/format_default = new char\[3\*size_one+1\];/format_default = new char[8*size_one+1];/' \
       -e 's/strcat(format_default,"%g ")/strcat(format_default,"%.17g ")/' dump_custom.cpp
grep -q '%.17g ' dump_custom.cpp
(cd STUBS && make)
make -j"$(nproc)" serial
cargo build --release --manifest-path "$repo/reference-data/ace/openmc-bit-parity/shim/Cargo.toml" \
  --target-dir "$repo/target/petir-shim"
echo "lmp:  $PWD/lmp_serial"
echo "shim: $repo/target/petir-shim/release/libpetir_libm_shim.so"
