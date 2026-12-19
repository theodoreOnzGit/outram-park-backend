#!/bin/bash
# Rebuild the gh:#2148 channel references with the ESI v2506 build at
# /home/user/upstream-build: blockMesh, then pimpleFoam at dt = 0.002 (100
# steps) and dt = 0.02 (100 steps, gh:#1162). Nothing of OpenFOAM is
# committed. Research, education and V&V only.
set -e
HERE=$(cd "$(dirname "$0")/.." && pwd)
WITH=$HERE/upstream_build/with-of.sh
OUT=$HERE/channel/reference
ONLY=${1:-}  # optional: run only the case with this tag
run() {  # tag dt endTime snapshots...  (DDT=<scheme> overrides ddtSchemes)
  local tag=$1 dt=$2 end=$3; shift 3
  if [ -n "$ONLY" ] && [ "$ONLY" != "$tag" ]; then return; fi
  local W=/home/user/upstream-build/channel_$tag
  rm -rf $W; mkdir -p $W
  cp -r $HERE/channel/system $HERE/channel/0 $HERE/channel/constant $W/
  sed -i "s/^deltaT .*/deltaT          $dt;/; s/^endTime .*/endTime         $end;/" $W/system/controlDict
  if [ -n "${DDT:-}" ]; then
    sed -i "s/^ddtSchemes .*/ddtSchemes      { default $DDT; }/" $W/system/fvSchemes
  fi
  (cd $W && $WITH blockMesh > log.blockMesh 2>&1 && $WITH pimpleFoam > log.pimpleFoam 2>&1) || true
  python3 -I $HERE/scripts/extract_fields.py $W "$@" | gzip -9n > $OUT/channel_${tag}.txt.gz
  awk '/^Time = /{t=$3}
       /Solving for Ux/{gsub(",","");ux=$8}
       /Solving for Uy/{gsub(",","");uy=$8}
       /Solving for p/{gsub(",","");pp[++k]=$8; if(k==2){print t,ux,uy,pp[1],pp[2]; k=0}}' $W/log.pimpleFoam > $OUT/residuals_${tag}.txt
  gzip -9n -c $W/log.pimpleFoam > $OUT/log.pimpleFoam_${tag}.gz
}
run dt0002 0.002 0.2 0.002 0.004 0.01 0.02 0.05 0.1 0.2
# upstream diverges at this dt (Courant max 15 at t = 0.38, FPE at t = 1.12):
# the snapshots stop at t = 0.4, before the fields overflow
run dt002 0.02 2 0.02 0.04 0.1 0.2 0.3 0.4
# gh:#2148 step C2: backward ddt
DDT=backward run ch_bw_dt0002 0.002 0.2 0.002 0.004 0.01 0.02 0.05 0.1 0.2
[ -n "$ONLY" ] && exit 0
# the mesh both runs read (upstream blockMesh output)
rm -rf $HERE/channel/constant/polyMesh
cp -r /home/user/upstream-build/channel_dt0002/constant/polyMesh $HERE/channel/constant/
