#!/bin/bash
# Run a command inside the OpenFOAM-v2506 environment (dummy Pstream, no MPI).
. "$(dirname "$0")/of-env.sh"
exec "$@"
