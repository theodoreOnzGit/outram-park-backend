#!/bin/bash
# SPDX-License-Identifier: AGPL-3.0-only
# Companion to run_cyclus.sh for the Reactor differential (gh:#2006). Runs
# inputs/reactor/<case>.xml and dumps, per case, beside run_cyclus.sh's
# tables (whose format this script does not touch):
#   cyclus_output/reactor/<case>.events.csv  time,prototype,event,value
#       (ReactorEvents, in record order)
#   cyclus_output/reactor/<case>.power.csv   time,prototype,value(%!.17g)
#       (TimeSeriesPower, in record order)
#   cyclus_output/reactor/<case>.side.csv    time,prototype,product,value(%!.17g)
#       (ReactorSideProducts, in record order; empty without side products)
# Usage: run_cyclus_reactor_extra.sh <install-prefix>
set -eu
E=$1
cd "$(dirname "$0")"
export PATH="$E/bin:$PATH"
export LD_LIBRARY_PATH="$E/lib:$E/lib/cyclus:${CYB_LIB:-}"
export CYCLUS_PATH="$E/lib/cyclus"
export CYCLUS_NUC_DATA="${CYCLUS_NUC_DATA:-$E/share/cyclus/cyclus_nuc_data.h5}"
SQL=${SQLITE3:-sqlite3}
TMP=${TMPDIR:-/tmp}/kb_cyclus_rx_$$
mkdir -p "$TMP" cyclus_output/reactor
for f in inputs/reactor/*.xml; do
  c=$(basename "$f" .xml)
  db="$TMP/$c.sqlite"; rm -f "$db"
  if ! cyclus -o "$db" "$f" > "$TMP/$c.log" 2>&1; then
    echo "reactor/$c: CYCLUS FAILED"; tail -5 "$TMP/$c.log"; continue
  fi
  "$SQL" -csv "$db" \
    "SELECT e.Time, a.Prototype, e.Event, e.Value FROM ReactorEvents e
     JOIN AgentEntry a ON a.AgentId = e.AgentId ORDER BY e.rowid" \
    > "cyclus_output/reactor/$c.events.csv" 2>/dev/null \
    || : > "cyclus_output/reactor/$c.events.csv"  # no table: no events
  "$SQL" -csv "$db" \
    "SELECT p.Time, a.Prototype, printf('%!.17g', p.Value) FROM TimeSeriesPower p
     JOIN AgentEntry a ON a.AgentId = p.AgentId ORDER BY p.rowid" \
    > "cyclus_output/reactor/$c.power.csv" 2>/dev/null \
    || : > "cyclus_output/reactor/$c.power.csv"
  if "$SQL" "$db" "SELECT 1 FROM ReactorSideProducts LIMIT 1" > /dev/null 2>&1; then
    "$SQL" -csv "$db" \
      "SELECT s.Time, a.Prototype, s.Product, printf('%!.17g', s.Value)
       FROM ReactorSideProducts s JOIN AgentEntry a ON a.AgentId = s.AgentId
       ORDER BY s.rowid" > "cyclus_output/reactor/$c.side.csv"
  else
    : > "cyclus_output/reactor/$c.side.csv"
  fi
  echo "reactor/$c: $(wc -l < cyclus_output/reactor/$c.events.csv) events"
done
rm -rf "$TMP"
