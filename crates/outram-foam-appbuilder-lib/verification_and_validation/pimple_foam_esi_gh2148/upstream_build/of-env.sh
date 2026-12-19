# Source this to get the OpenFOAM-v2506 (dummy Pstream, no MPI) environment.
# UPSTREAM_BUILD: the folder holding OpenFOAM-v2506 (default /home/user/upstream-build).
export FOAM_INST_DIR=${UPSTREAM_BUILD:-/home/user/upstream-build}
set +u
. ${UPSTREAM_BUILD:-/home/user/upstream-build}/OpenFOAM-v2506/etc/bashrc WM_MPLIB=dummy WM_COMPILE_OPTION=Opt WM_LABEL_SIZE=32 WM_PRECISION_OPTION=DP WM_NCOMPPROCS=4
export WM_NCOMPPROCS=4
export OMP_NUM_THREADS=1
