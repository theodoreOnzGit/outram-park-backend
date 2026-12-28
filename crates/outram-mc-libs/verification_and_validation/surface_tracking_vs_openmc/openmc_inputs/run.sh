#!/usr/bin/env bash
# Regenerate ../reference.txt. Needs OpenMC v0.16.0's installed headers
# (generated version.h, pugixml, fmt) and HDF5 headers.
#   ./run.sh   (OPENMC_PREFIX defaults to the prebuilt one in the ACE submodule)
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$(git -C "$here" rev-parse --show-toplevel)"
lib="$root/reference-data/ace/openmc-bit-parity"
work="$(mktemp -d)"
cargo build --release --manifest-path "$lib/shim/Cargo.toml" --target-dir "$root/target/petir-shim"
g++ -std=c++17 -O2 -ffp-contract=off -I"${OPENMC_PREFIX:-$lib/install}/include" -I/usr/include/hdf5/serial \
  "$here/driver.cpp" "$lib/libopenmc.so" -o "$work/driver"
LD_LIBRARY_PATH="$lib" LD_PRELOAD="$root/target/petir-shim/release/libpetir_libm_shim.so" "$work/driver" > "$here/../reference.txt"
