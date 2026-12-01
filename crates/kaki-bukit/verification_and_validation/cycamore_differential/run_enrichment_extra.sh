#!/bin/bash
# SPDX-License-Identifier: AGPL-3.0-only
# Companion to run_cyclus.sh for the Enrichment differential (gh:#2007).
# Re-runs inputs/enrichment/<case>.xml and dumps upstream's `Enrichments`
# table (one row per Enrich_ call) to
#   cyclus_output/enrichment/<case>.enrichments.csv
# with columns time,prototype,natural_uranium_kg,swu, both values %.17g, in
# recording order. Same environment variables as run_cyclus.sh.
# Usage: run_enrichment_extra.sh <install-prefix>
set -eu
E=$1
cd "$(dirname "$0")"
export PATH="$E/bin:$PATH"
export LD_LIBRARY_PATH="$E/lib:$E/lib/cyclus:${CYB_LIB:-}"
export CYCLUS_PATH="$E/lib/cyclus"
export CYCLUS_NUC_DATA="${CYCLUS_NUC_DATA:-$E/share/cyclus/cyclus_nuc_data.h5}"
SQL=${SQLITE3:-sqlite3}
TMP=${TMPDIR:-/tmp}/kb_enr_$$
mkdir -p "$TMP" cyclus_output/enrichment
for f in inputs/enrichment/*.xml; do
  c=$(basename "$f" .xml)
  db="$TMP/$c.sqlite"; rm -f "$db"
  if ! cyclus -o "$db" "$f" > "$TMP/$c.log" 2>&1; then
    echo "$c: CYCLUS FAILED"; tail -5 "$TMP/$c.log"; continue
  fi
  "$SQL" -csv "$db" \
    "SELECT x.Time, a.Prototype, printf('%!.17g', x.Natural_Uranium), printf('%!.17g', x.SWU)
     FROM Enrichments x JOIN AgentEntry a ON a.AgentId = x.AgentId
     ORDER BY x.rowid" > "cyclus_output/enrichment/$c.enrichments.csv" 2>/dev/null \
   || : > "cyclus_output/enrichment/$c.enrichments.csv"
  echo "$c: $(wc -l < cyclus_output/enrichment/$c.enrichments.csv) enrichments"
done
rm -rf "$TMP"
