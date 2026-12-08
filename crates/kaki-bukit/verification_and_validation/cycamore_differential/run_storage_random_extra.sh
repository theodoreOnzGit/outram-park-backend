#!/bin/bash
# SPDX-License-Identifier: AGPL-3.0-only
# For inputs/storage_random/*.xml (gh:#2016): runs each deck once more and
# dumps cyclus_output/storage_random/<case>.bpad.csv, upstream's
# BuyPolActiveDormant table in insertion order:
#   prototype,time,type,length
# and <case>.seed.csv, the Info table's Seed. Same environment as
# run_cyclus.sh. Usage: run_storage_random_extra.sh <install-prefix>
set -eu
E=$1
cd "$(dirname "$0")"
export PATH="$E/bin:$PATH"
export LD_LIBRARY_PATH="$E/lib:$E/lib/cyclus:${CYB_LIB:-}"
export CYCLUS_PATH="$E/lib/cyclus"
export CYCLUS_NUC_DATA="${CYCLUS_NUC_DATA:-$E/share/cyclus/cyclus_nuc_data.h5}"
SQL=${SQLITE3:-sqlite3}
TMP=${TMPDIR:-/tmp}/kb_cyclus_rnd_$$
mkdir -p "$TMP" cyclus_output/storage_random
for f in inputs/storage_random/*.xml; do
  c=$(basename "$f" .xml)
  db="$TMP/$c.sqlite"; rm -f "$db"
  cyclus -o "$db" "$f" > "$TMP/$c.log" 2>&1 || { echo "$c: CYCLUS FAILED"; continue; }
  "$SQL" -csv "$db" \
    "SELECT a.Prototype, b.Time, b.Type, b.Length FROM BuyPolActiveDormant b
     JOIN AgentEntry a ON a.AgentId = b.Agent ORDER BY b.rowid" \
    > "cyclus_output/storage_random/$c.bpad.csv" 2>/dev/null \
    || : > "cyclus_output/storage_random/$c.bpad.csv"
  "$SQL" -csv "$db" "SELECT Seed FROM Info" > "cyclus_output/storage_random/$c.seed.csv"
  echo "$c: $(wc -l < cyclus_output/storage_random/$c.bpad.csv) active/dormant rows, seed $(cat cyclus_output/storage_random/$c.seed.csv)"
done
rm -rf "$TMP"
