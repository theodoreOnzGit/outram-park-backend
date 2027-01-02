#!/bin/bash
# Run GeN-Foam 652b3da on an exported neutron-diffusion case and write the
# reference text: per step keff, power and first residual (the log's 17 digits),
# then the final flux0 per cell.
# usage: GENFOAM_ENV=<file to source> run_genfoam.sh <case dir> <out.txt.gz>
# GENFOAM_ENV sets up OpenFOAM v2506 and puts GeN-Foam on PATH
# (see build_genfoam.sh). Research, education and V&V only.
set -euo pipefail
OUT=$(realpath -m "$2")
W=$(mktemp -d)
cp -r "$1/0" "$1/system" "$1/constant" "$W/"
cd "$W"
set +eu; . "$GENFOAM_ENV" > /dev/null 2>&1; set -eu
blockMesh -region neutroRegion > log.blockMesh 2>&1 || { tail -30 log.blockMesh; exit 1; }
GeN-Foam > log.GeN-Foam 2>&1 || { tail -40 log.GeN-Foam; exit 1; }
T=$(ls | grep -E '^[0-9.]+$' | sort -g | tail -1)
mkdir -p "$(dirname "$OUT")"
{
  awk '/^keff_ = /{print "keff "$3}' log.GeN-Foam
  awk '/^power: /{print "power "$2}' log.GeN-Foam
  awk '/^neutroResidual \(neutroIter: 1\)/{print "residual "$4}' log.GeN-Foam
  awk '/^\($/{f=1;next} f && /^\)$/{exit} f{print "flux "$1}' "$T/neutroRegion/flux0"
} | gzip -9n > "$OUT"
echo "final time $T"
rm -rf "$W"
