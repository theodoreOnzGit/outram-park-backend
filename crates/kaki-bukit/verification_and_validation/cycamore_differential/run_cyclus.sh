#!/bin/bash
# SPDX-License-Identifier: AGPL-3.0-only
# Runs inputs/<archetype>/<case>.xml through a CYCLUS binary and dumps, per
# case, cyclus_output/<archetype>/<case>.csv with one row per transaction:
#   time,sender_proto,receiver_proto,commodity,quantity,composition
# quantity is %.17g (binary64 round-trips; written with SQLite's '%!.17g',
# because plain '%.17g' in SQLite stops at 16 significant digits and does NOT
# round-trip, found 2026-12-01, gh:#2009); composition is the transacted
# resource's mass fractions as "nucid=frac;..." sorted by nucid, each %.17g,
# read from the Compositions table (empty for a Product).
# Also dumps cyclus_output/<archetype>/<case>.agents.csv:
#   prototype,spec,enter_time,exit_time   (exit -1 = never decommissioned)
# Usage: run_cyclus.sh <install-prefix> [archetype ...]
#   <install-prefix> holds bin/cyclus and lib/ (the pinned source build, see
#   README.md "Route"); with no archetype, every inputs/* directory runs.
set -eu
E=$1; shift
cd "$(dirname "$0")"
export PATH="$E/bin:$PATH"
export LD_LIBRARY_PATH="$E/lib:$E/lib/cyclus:${CYB_LIB:-}"
export CYCLUS_PATH="$E/lib/cyclus"
export CYCLUS_NUC_DATA="${CYCLUS_NUC_DATA:-$E/share/cyclus/cyclus_nuc_data.h5}"
SQL=${SQLITE3:-sqlite3}
TMP=${TMPDIR:-/tmp}/kb_cyclus_$$
mkdir -p "$TMP"
dirs=("$@"); [ ${#dirs[@]} -eq 0 ] && dirs=($(ls inputs))
for a in "${dirs[@]}"; do
  mkdir -p "cyclus_output/$a"
  for f in inputs/$a/*.xml; do
    c=$(basename "$f" .xml)
    db="$TMP/$a-$c.sqlite"; rm -f "$db"
    if ! cyclus -o "$db" "$f" > "$TMP/$a-$c.log" 2>&1; then
      echo "$a/$c: CYCLUS FAILED"; tail -5 "$TMP/$a-$c.log"; continue
    fi
    "$SQL" -csv "$db" \
      "SELECT t.Time, s.Prototype, r.Prototype, t.Commodity,
              printf('%!.17g', res.Quantity),
              COALESCE((SELECT group_concat(NucId || '=' || printf('%!.17g', MassFrac), ';')
                        FROM (SELECT NucId, MassFrac FROM Compositions c
                              WHERE c.QualId = res.QualId AND res.Type = 'Material'
                              ORDER BY NucId)), '')
       FROM Transactions t
       JOIN AgentEntry s ON s.AgentId=t.SenderId
       JOIN AgentEntry r ON r.AgentId=t.ReceiverId
       JOIN Resources res ON res.ResourceId=t.ResourceId
       ORDER BY t.Time, t.TransactionId" > "cyclus_output/$a/$c.csv"
    "$SQL" -csv "$db" \
      "SELECT e.Prototype, e.Spec, e.EnterTime, COALESCE(x.ExitTime, -1)
       FROM AgentEntry e LEFT JOIN AgentExit x ON x.AgentId = e.AgentId
       ORDER BY e.AgentId" > "cyclus_output/$a/$c.agents.csv" 2>/dev/null \
     || "$SQL" -csv "$db" "SELECT Prototype, Spec, EnterTime, -1 FROM AgentEntry ORDER BY AgentId" > "cyclus_output/$a/$c.agents.csv"
    echo "$a/$c: $(wc -l < cyclus_output/$a/$c.csv) transactions"
  done
done
rm -rf "$TMP"
