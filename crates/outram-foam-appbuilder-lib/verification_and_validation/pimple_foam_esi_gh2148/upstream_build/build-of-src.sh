#!/bin/bash
# Build ESI OpenFOAM-v2506 for the gh:#2148 differentials: wmake, upstream's
# own src/Allwmake (keep going), then blockMesh, checkMesh and pimpleFoam.
# An earlier hand-picked library list broke on upstream's build order
# (thermophysicalProperties lnInclude before specie; transportModels before
# basic), so upstream's own order is used. Research, education and V&V only.
. "$(dirname "$0")/of-env.sh"
cd "$WM_PROJECT_DIR"
start=$(date +%s)
step() { echo "STEP $1 $(date -Is) +$(( $(date +%s) - start ))s"; }
step wmake; wmake/src/Allmake   # the build tool itself (idempotent)
step src; (cd src && ./Allwmake -k -j $WM_NCOMPPROCS) || echo "src Allwmake exit=$?"
for a in utilities/mesh/generation/blockMesh utilities/mesh/manipulation/checkMesh solvers/incompressible/pimpleFoam; do
  step "$a"; (cd "$WM_PROJECT_DIR/applications/$a" && wmake) || echo "app $a FAILED"
done
step DONE
