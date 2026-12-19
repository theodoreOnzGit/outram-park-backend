#!/bin/bash
# Rebuild the gh:#2148 step B pipe references (gh:#1167) with the ESI v2506
# build at /home/user/upstream-build: blockMesh on the PipeOGrid dicts, then
# pimpleFoam with 0 and 1 non-orthogonal correctors, written every step.
# Writes the field snapshots and residuals of the 5k runs, and the stage 0
# steady metric of every run. Nothing of OpenFOAM is committed.
# Research, education and V&V only.
set -e
HERE=$(cd "$(dirname "$0")/.." && pwd)
ROOT=$(cd "$HERE/../../../.." && pwd)
WITH=$HERE/upstream_build/with-of.sh
OUT=$HERE/pipe/reference
mkdir -p $OUT
dict() {  # n nr nz -> file
  local f=/home/user/upstream-build/pipe_$1_$2_$3.dict
  (cd $ROOT && cargo run -q --release -p outram-foam-mesh --example write_pipe_dict -- $f.body $1 $2 $3)
  { sed -n '1,7p' $HERE/pipe/system/controlDict
    printf 'FoamFile\n{\n    version     2.0;\n    format      ascii;\n    class       dictionary;\n    object      blockMeshDict;\n}\n'
    cat $f.body; } > $f
  echo $f
}
ONLY=${1:-}  # optional: run only the case with this tag
run() {  # tag dictfile dt endTime nNonOrth divScheme snapshots...
  local tag=$1 d=$2 dt=$3 end=$4 nno=$5 div=$6; shift 6
  if [ -n "$ONLY" ] && [ "$ONLY" != "$tag" ]; then return; fi
  local W=/home/user/upstream-build/pipe_$tag
  rm -rf $W; mkdir -p $W
  cp -r $HERE/pipe/system $HERE/pipe/0 $HERE/pipe/constant $W/
  cp $d $W/system/blockMeshDict
  # optional per-case overrides (gh:#2148 step C): LAP = laplacian scheme,
  # SOLN = an alternative fvSolution in pipe/system
  if [ -n "${SOLN:-}" ]; then cp $HERE/pipe/system/$SOLN $W/system/fvSolution; fi
  if [ -n "${DDT:-}" ]; then
    sed -i "s/^ddtSchemes .*/ddtSchemes      { default $DDT; }/" $W/system/fvSchemes
  fi
  if [ -n "${LAP:-}" ]; then
    sed -i "s/^laplacianSchemes .*/laplacianSchemes { default Gauss linear $LAP; }/" $W/system/fvSchemes
  fi
  rm -f $W/system/fvSolution.*
  sed -i "s/^deltaT .*/deltaT          $dt;/; s/^endTime .*/endTime         $end;/" $W/system/controlDict
  sed -i "s/nNonOrthogonalCorrectors .*/nNonOrthogonalCorrectors $nno;/" $W/system/fvSolution
  sed -i "s/^\(\s*div(phi,U)\s\+\).*;/\1Gauss $div;/" $W/system/fvSchemes
  (cd $W && $WITH blockMesh > log.blockMesh 2>&1 && $WITH pimpleFoam > log.pimpleFoam 2>&1) || true
  python3 -I $HERE/scripts/steady_steps.py $W $dt 0.005 0.2 > $OUT/steady_${tag}.txt
  if [ $# -gt 0 ]; then
    python3 -I $HERE/scripts/extract_fields.py $W "$@" | gzip -9n > $OUT/pipe_${tag}.txt.gz
    awk '/^Time = /{t=$3}
         /Solving for Ux/{gsub(",","");ux=$8}
         /Solving for Uy/{gsub(",","");uy=$8}
         /Solving for Uz/{gsub(",","");uz=$8}
         /Solving for p/{gsub(",","");pp[++k]=$8}
         /^ExecutionTime/{printf "%s %s %s %s", t, ux, uy, uz; for(i=1;i<=k;i++) printf " %s", pp[i]; print ""; k=0}' \
      $W/log.pimpleFoam > $OUT/residuals_${tag}.txt
    # linear-solver iteration counts per solve, in log order (gh:#2148 step C)
    awk '/^Time = /{t=$3} /Solving for (Ux|Uy|Uz|p),/{n[++k]=$NF}
         /^ExecutionTime/{printf "%s", t; for(i=1;i<=k;i++) printf " %s", n[i]; print ""; k=0}' \
      $W/log.pimpleFoam > $OUT/iterations_${tag}.txt
  fi
  gzip -9n -c $W/log.pimpleFoam > $OUT/log.pimpleFoam_${tag}.gz
  # keep only the snapshot times on disk
  for t in $(ls $W | grep -E '^[0-9.e+-]+$'); do
    case " 0 $* " in *" $t "*) ;; *) rm -rf $W/$t ;; esac
  done
}
D5=$(dict 6 4 40); D20=$(dict 8 6 80)
run 5k_nno0 $D5 2 400 0 upwind 2 4 10 20 40
run 5k_nno1 $D5 2 400 1 upwind 2 4 10 20 40
run 20k_nno0 $D20 1 600 0 upwind
run 20k_nno1 $D20 1 600 1 upwind
# linearUpwind (gh:#2148 step B), one non-orthogonal corrector
run 5k_lu_nno1 $D5 2 400 1 "linearUpwind grad(U)" 2 4 10 20 40
# gh:#2148 step C: the limited Laplacian and relTol / the Final solvers
LAP="limited 0.333" run 5k_lim0333_nno1 $D5 2 400 1 upwind 2 4 10 20 40
LAP="limited 1" run 5k_lim1_nno1 $D5 2 400 1 upwind 2 4 10 20 40
SOLN=fvSolution.relTol run 5k_rel_nno1 $D5 2 400 1 upwind 2 4 10 20 40
# gh:#2148 step C2: backward ddt
DDT=backward run 5k_bw_nno1 $D5 2 400 1 upwind 2 4 10 20 40
# gh:#2148: GAMG for p
SOLN=fvSolution.gamg run 5k_gamg_nno1 $D5 2 400 1 upwind 2 4 10 20 40
# the mesh the 5k test reads (upstream blockMesh output)
[ -n "$ONLY" ] && exit 0
rm -rf $HERE/pipe/constant/polyMesh
cp -r /home/user/upstream-build/pipe_5k_nno0/constant/polyMesh $HERE/pipe/constant/
