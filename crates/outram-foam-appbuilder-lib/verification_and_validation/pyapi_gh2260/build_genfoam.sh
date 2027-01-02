#!/bin/bash
# Build the neutronics path of GeN-Foam 652b3da against the prebuilt ESI v2506
# of the upstream/openfoam-esi-fork submodule, writing only under <build dir>.
# usage: build_genfoam.sh <build dir> <GeN-Foam source tree>
# Writes <build dir>/env.sh, to be given to run_genfoam.sh as GENFOAM_ENV.
# GeN-Foam's sources are not changed; only the link lines of libraries the
# neutronics path does not use are removed from its Make/options. Nothing of
# OpenFOAM or GeN-Foam is committed here. Research, education and V&V only.
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/../../../.." && pwd)
F=$ROOT/upstream/openfoam-esi-fork
P=$F/prebuilt/linux64GccDPInt32Opt-ccr-container
B=$(realpath -m "$1")
G=$(realpath "$2")
OF=$B/OpenFOAM-v2506
mkdir -p "$OF/platforms" "$B/tmp" "$B/home" "$B/GeN-Foam-src"
cp -r "$F/bin" "$F/etc" "$F/wmake" "$F/src" "$F/META-INFO" "$OF/"
rm -rf "$OF/wmake/platforms"
ln -sfn "$P" "$OF/platforms/linux64GccDPInt32Opt"
cp -r "$G/src" "$G/GeN-Foam" "$B/GeN-Foam-src/"
cat > "$B/env.sh" <<ENV
export FOAM_INST_DIR=$B
export USER=user HOME=$B/home TMPDIR=$B/tmp
set +u
. $OF/etc/bashrc WM_MPLIB=dummy WM_COMPILE_OPTION=Opt WM_LABEL_SIZE=32 WM_PRECISION_OPTION=DP
export WM_NCOMPPROCS=4 OMP_NUM_THREADS=1
ENV
set +eu; . "$B/env.sh" > /dev/null 2>&1; set -eu
(cd "$OF/wmake/src" && make > /dev/null)
wmakeLnIncludeAll -j4 "$OF/src" > /dev/null 2>&1 || true
PRUNE='/-lfvOptions/d;/-lregionModels/d;/-lsolidSpecie/d;/-lODE/d;/-lgenericPatchFields/d;/-lcompressibleTransportModels/d;/-lfluidThermophysicalModels/d;/-lsolidThermo/d;/-lspecie/d;/-lcompressibleTurbulenceModels/d;/-lturbulenceModels/d;/-lFFSSrc2/d;/-lFFSSolvers2/d;/-lThermoMechanicsSolvers/d;/-loffbeatMain/d;/-loffbeat /d;/-lsciantix/d;/-lOFSolvers/d'
for d in common multiRegion neutronics; do
  cd "$B/GeN-Foam-src/src/classes/$d"
  sed -i "$PRUNE" Make/options
  wmakeLnInclude . > /dev/null
  wmake -j4 libso . > "$B/build-$d.log" 2>&1 || { tail -30 "$B/build-$d.log"; exit 1; }
done
cd "$B/GeN-Foam-src/GeN-Foam"
sed -i "$PRUNE" Make/options
wmake > "$B/build-exe.log" 2>&1 || { tail -30 "$B/build-exe.log"; exit 1; }
ls -l "$FOAM_USER_APPBIN/GeN-Foam"
