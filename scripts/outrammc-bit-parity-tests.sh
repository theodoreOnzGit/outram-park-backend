#!/usr/bin/env bash
# The outram-mc-libs tests that compare with OpenMC bit for bit, on the CPU, as
# `.github/workflows/outrammc-bit-parity.yml` runs them.
#
# Usage: OUTRAM_ICSBEP_XS=<endfb-viii.0-hdf5> \
#        bash scripts/outrammc-bit-parity-tests.sh [shard] [shards]
#
# Needs the reference-data/ace and upstream/openmc submodules. It FAILS if a
# test prints SKIP: a skipped comparison is not a pass.
#
# Not run here, because their inputs are not in the repository:
# collapse_rate_vs_libopenmc (a generated ACE library,
# OUTRAM_PINCELL_ACE_LIB) and xs_and_tracks_plot_parity (generated
# data/C12.ace.gz and a matplotlib interpreter).
#
# Add a new bit-parity test file to the list below. ICSBEP has its own
# workflows (icsbep-parity.yml, icsbep-full.yml).
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
shard="${1:-0}"
shards="${2:-1}"

files=(
  chain_from_endf_vs_openmc_run
  collision_kinematics_vs_openmc_code_to_code collision_track_output
  composite_surfaces_vs_openmc external_rates_vs_openmc_run
  fission_neutron_order_openmc fission_neutron_vs_openmc_code_to_code
  geometry_plot_openmc_parity htr10_full_bed_openmc htr10_ladder_openmc
  ifp_filtered_openmc independent_operator_vs_openmc_run
  internal_vs_hdf5_path_2234 internal_vs_xml_path_2234
  lattice_distance_vs_openmc_code_to_code material_composition_vs_openmc
  openmc_bank_parity_2150 openmc_bit_drift_is_petir_vs_libm openmc_corner_decks
  openmc_decks_generated openmc_deplete_activation openmc_deplete_fission_yields
  openmc_deplete_nuclide openmc_deplete_with_keff_search_control
  openmc_deplete_with_transfer_rates openmc_deplete_with_transport
  openmc_microxs_regression openmc_regression_decks
  openmc_seeding_sphere_and_fixed_source openmc_seeding_vs_openmc_code_to_code
  openmc_surface_source_mcpl openmc_tracks_bit_identity_linux
  openmc_unit_deplete openmc_unit_deplete_chain openmc_unit_deplete_microxs
  openmc_unit_deplete_rates openmc_xs_details_463 particle_restart_rerun_openmc
  secondary_samplers_vs_openmc_code_to_code seker_bed_surface_openmc
  shannon_entropy_vs_openmc source_distributions_vs_openmc_code_to_code
  statepoint_restart_openmc surface_distance_vs_openmc_code_to_code
  surface_tracking_vs_openmc tally_arithmetic_openmc tally_filters_vs_openmc
  waste_vs_openmc_1391
)

tests=()
for i in "${!files[@]}"; do
  if (( i % shards == shard )); then
    f="crates/outram-mc-libs/tests/${files[$i]}.rs"
    [[ -f "$f" ]] || { echo "no such test file: $f" >&2; exit 1; }
    tests+=(--test "${files[$i]}")
  fi
done

mkdir -p target
log="target/outrammc-bit-parity-$shard.log"
cargo test --release -p outram-mc-libs "${tests[@]}" --no-fail-fast -- \
  --include-ignored --nocapture 2>&1 | tee "$log"
if grep -nE '\bSKIP' "$log"; then
  echo "a comparison was skipped" >&2
  exit 1
fi
