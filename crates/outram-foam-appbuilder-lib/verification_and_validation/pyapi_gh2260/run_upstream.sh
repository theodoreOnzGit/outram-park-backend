#!/bin/bash
# Run ESI v2506 blockMesh + pimpleFoam on an exported case and write the
# reference text (U, p, internal phi per snapshot at 17 digits).
# usage: run_upstream.sh <case dir> <out.txt.gz>
# Upstream: the prebuilt binaries of the upstream/openfoam-esi-fork submodule.
# Nothing of OpenFOAM is committed here. Research, education and V&V only.
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/../../../.." && pwd)
F=$ROOT/upstream/openfoam-esi-fork
P=$F/prebuilt/linux64GccDPInt32Opt-ccr-container
OUT=$(realpath -m "$2")
W=$(mktemp -d)
cp -r "$1/0" "$1/system" "$1/constant" "$W/"
cd "$W"
export WM_PROJECT_DIR=$F WM_PROJECT=OpenFOAM WM_PROJECT_VERSION=v2506 FOAM_ETC=$F/etc
export LD_LIBRARY_PATH=$P/lib:$P/lib/dummy
"$P/bin/blockMesh" > log.blockMesh 2>&1 || { tail -30 log.blockMesh; exit 1; }
"$P/bin/pimpleFoam" > log.pimpleFoam 2>&1 || { tail -30 log.pimpleFoam; exit 1; }
# the first list of a field file is its internalField
internal() { awk -v tag="$2" '/^\($/{f=1;next} f && /^\)$/{exit} f{gsub(/[()]/,""); print tag" "$0}' "$1"; }
mkdir -p "$(dirname "$OUT")"
for t in 0.005 0.01 0.025 0.05 0.125 0.25 0.5; do
  echo "#time $t"
  internal "$t/U" U
  internal "$t/p" p
  internal "$t/phi" phi
done | gzip -9n > "$OUT"
rm -rf "$W"
