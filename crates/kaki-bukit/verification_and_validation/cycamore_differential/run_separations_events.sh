#!/bin/bash
# SPDX-License-Identifier: AGPL-3.0-only
# Companion to run_cyclus.sh for the Separations differential (gh:#2009).
# Runs inputs/separations/<case>.xml and dumps, per case,
#   cyclus_output/separations/<case>.events.csv
# one row per SeparationEvents record (cycamore separations.cc, Record()):
#   prototype,time,event,value(%.17g),type
# ordered by (agent id, insertion order). "Separating"/"feed" is the feed mass
# popped in Tick; "Separated"/<stream> the mass pushed into each stream. These
# expose the Tick arithmetic directly, which the transaction table only shows
# after trading. A case whose CYCLUS run fails writes
#   cyclus_output/separations/<case>.failed
# holding the last progress time step and the error message instead.
# Usage: run_separations_events.sh <install-prefix>
set -eu
E=$1
cd "$(dirname "$0")"
export LD_LIBRARY_PATH="$E/lib:$E/lib/cyclus:${CYB_LIB:-}"
export CYCLUS_PATH="$E/lib/cyclus"
export CYCLUS_NUC_DATA="${CYCLUS_NUC_DATA:-$E/share/cyclus/cyclus_nuc_data.h5}"
SQL=${SQLITE3:-sqlite3}
TMP=${TMPDIR:-/tmp}/kb_sep_$$
mkdir -p "$TMP" cyclus_output/separations
for f in inputs/separations/*.xml; do
  c=$(basename "$f" .xml)
  db="$TMP/$c.sqlite"; rm -f "$db" "cyclus_output/separations/$c.failed"
  if ! "$E/bin/cyclus" -o "$db" "$f" > "$TMP/$c.log" 2>&1; then
    tr '\r' '\n' < "$TMP/$c.log" | grep -a -E '^\[=|what\(\)|ERROR|together|CompMap|capacity limit|^ +[0-9]' \
      | sed -E 's/^\[[=> ]+\] +[0-9]+% +//' | tail -3 > "cyclus_output/separations/$c.failed"
    echo "$c: CYCLUS FAILED: $(tail -1 cyclus_output/separations/$c.failed)"
    continue
  fi
  "$SQL" -csv "$db" \
    "SELECT a.Prototype, e.Time, e.Event, printf('%!.17g', e.Value), e.Type
     FROM SeparationEvents e JOIN AgentEntry a ON a.AgentId = e.AgentId
     ORDER BY e.AgentId, e.rowid" > "cyclus_output/separations/$c.events.csv"
  echo "$c: $(wc -l < cyclus_output/separations/$c.events.csv) events"
done
rm -rf "$TMP"
