#!/bin/bash
# Rebuild the ESI v2506 pimpleFoam cavity reference (cavity_esi/reference)
# with the OpenFOAM.com v2506 build at /home/user/upstream-build (pimpleFoam,
# blockMesh built from upstream src/Allwmake). The polyMesh is the committed
# gh:#1363 cavity mesh, so both references share one mesh. Nothing of OpenFOAM
# is committed here. Research, education and V&V only.
set -e
HERE=$(cd "$(dirname "$0")/.." && pwd)
W=${W:-/home/user/upstream-build/cavity_esi}
WITH=/home/user/upstream-build/scripts/with-of.sh
rm -rf $W; mkdir -p $W/constant
cp -r $HERE/cavity_esi/system $HERE/cavity_esi/0 $W/
cp $HERE/cavity_esi/constant/* $W/constant/
cp -r $HERE/cavity/constant/polyMesh $W/constant/
(cd $W && $WITH pimpleFoam > log.pimpleFoam 2>&1)
OUT=$HERE/cavity_esi/reference
{
  for t in 0.005 0.01 0.025 0.05 0.125 0.25 0.5; do
    echo "#time $t"
    awk '/^\($/{f=1;next} /^\)$/{f=0} f{gsub(/[()]/,"");print "U",$1,$2,$3}' $W/$t/U
    awk '/^\($/{f=1;next} /^\)$/{f=0} f{print "p",$1}' $W/$t/p
    awk '/^\($/{f=1;next} /^\)$/{f=0} f{print "phi",$1}' $W/$t/phi | head -760
  done
} | gzip -9n > $OUT/cavity_esi_pimpleFoam.txt.gz
awk '/^Time = /{t=$3}
     /Solving for Ux/{gsub(",","");ux=$8}
     /Solving for Uy/{gsub(",","");uy=$8}
     /Solving for p/{gsub(",","");pp[++k]=$8; if(k==2){print t,ux,uy,pp[1],pp[2]; k=0}}' $W/log.pimpleFoam > $OUT/residuals.txt
gzip -9n -c $W/log.pimpleFoam > $OUT/log.pimpleFoam.gz
