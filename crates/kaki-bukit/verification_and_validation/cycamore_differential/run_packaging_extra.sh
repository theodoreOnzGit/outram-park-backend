#!/bin/bash
# SPDX-License-Identifier: AGPL-3.0-only
# Packaging differential (gh:#2017): runs inputs/packaging/<case>.xml through a
# CYCLUS binary and dumps cyclus_output/packaging/<case>.pkg.csv with one row
# per transaction:
#   time,sender_proto,receiver_proto,commodity,quantity,package_name
# quantity is %!.17g; package_name is Resources.PackageName of the transacted
# resource. run_cyclus.sh's <case>.csv is unchanged; this adds the column it
# lacks. A case whose run fails gets <case>.failed holding the log's tail.
# Usage: run_packaging_extra.sh <install-prefix>
set -eu
E=$1
cd "$(dirname "$0")"
export PATH="$E/bin:$PATH"
export LD_LIBRARY_PATH="$E/lib:$E/lib/cyclus:${CYB_LIB:-}"
export CYCLUS_PATH="$E/lib/cyclus"
export CYCLUS_NUC_DATA="${CYCLUS_NUC_DATA:-$E/share/cyclus/cyclus_nuc_data.h5}"
SQL=${SQLITE3:-sqlite3}
TMP=${TMPDIR:-/tmp}/kb_pkg_$$
mkdir -p "$TMP" cyclus_output/packaging
for f in inputs/packaging/*.xml; do
  c=$(basename "$f" .xml)
  db="$TMP/$c.sqlite"; rm -f "$db" "cyclus_output/packaging/$c.failed"
  if ! cyclus -o "$db" "$f" > "$TMP/$c.log" 2>&1; then
    tail -3 "$TMP/$c.log" > "cyclus_output/packaging/$c.failed"
    echo "$c: CYCLUS FAILED"; continue
  fi
  "$SQL" -csv "$db" \
    "SELECT t.Time, s.Prototype, r.Prototype, t.Commodity,
            printf('%!.17g', res.Quantity), res.PackageName
     FROM Transactions t
     JOIN AgentEntry s ON s.AgentId=t.SenderId
     JOIN AgentEntry r ON r.AgentId=t.ReceiverId
     JOIN Resources res ON res.ResourceId=t.ResourceId
     ORDER BY t.Time, t.TransactionId" > "cyclus_output/packaging/$c.pkg.csv" 2>/dev/null \
   || : > "cyclus_output/packaging/$c.pkg.csv"
  echo "$c: $(wc -l < cyclus_output/packaging/$c.pkg.csv) transactions"
done
rm -rf "$TMP"
