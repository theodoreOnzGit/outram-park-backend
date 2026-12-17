#!/bin/bash
# SPDX-License-Identifier: AGPL-3.0-only
# Runs every ../cycamore_differential/inputs/*/*.xml twice in CYCLUS built
# with Coin-OR (greedy as written; then with <solver><config><coin-or/>
# inserted into <control>) and writes results.csv:
#   dir,case,status,greedy_rows,milp_rows,identical,greedy_mass,milp_mass,steps_differing,greedy_s,milp_s
# status: ok | greedy_failed | milp_failed | both_failed
# Usage: run_compare.sh <coin-or install prefix> <cyb env prefix>
set -u
P=$1; B=$2
cd "$(dirname "$0")"
export PATH="$P/bin:$PATH" LD_LIBRARY_PATH="$P/lib:$P/lib/cyclus:$B/lib" CYCLUS_PATH="$P/lib/cyclus"
export CYCLUS_NUC_DATA="$P/share/cyclus/cyclus_nuc_data.h5"
[ -f "$CYCLUS_NUC_DATA" ] || export CYCLUS_NUC_DATA="${CYCLUS_NUC_DATA_FALLBACK:?set CYCLUS_NUC_DATA_FALLBACK}"
SQL="$B/bin/sqlite3"
T=${TMPDIR:-/tmp}/kb_gvm_$$; mkdir -p "$T"
dump() { "$SQL" -csv "$1" "SELECT t.Time, s.Prototype, r.Prototype, t.Commodity, printf('%!.17g', res.Quantity)
  FROM Transactions t JOIN AgentEntry s ON s.AgentId=t.SenderId JOIN AgentEntry r ON r.AgentId=t.ReceiverId
  JOIN Resources res ON res.ResourceId=t.ResourceId" 2>/dev/null | tr -d '\r' | sort; }
run() { # deck db -> prints seconds, returns cyclus status
  local s=$(date +%s.%N); cyclus -o "$2" "$1" > "$2.log" 2>&1; local rc=$?
  echo "$(echo "$(date +%s.%N) - $s" | bc)"; return $rc; }
echo "dir,case,status,greedy_rows,milp_rows,identical,greedy_mass,milp_mass,steps_differing,greedy_s,milp_s" > results.csv
for f in ../cycamore_differential/inputs/*/*.xml; do
  d=$(basename "$(dirname "$f")"); c=$(basename "$f" .xml)
  g="$T/$d-$c-g.sqlite"; m="$T/$d-$c-m.sqlite"; mx="$T/$d-$c-m.xml"
  sed 's#</control>#<solver><config><coin-or/></config></solver></control>#' "$f" > "$mx"
  gs=$(run "$f" "$g"); grc=$?; ms=$(run "$mx" "$m"); mrc=$?
  st=ok; [ $grc -ne 0 ] && st=greedy_failed; [ $mrc -ne 0 ] && { [ $st = ok ] && st=milp_failed || st=both_failed; }
  dump "$g" > "$T/g.csv"; dump "$m" > "$T/m.csv"
  gr=$(wc -l < "$T/g.csv"); mr=$(wc -l < "$T/m.csv")
  cmp -s "$T/g.csv" "$T/m.csv" && same=yes || same=no
  gm=$(awk -F, '{s+=$5} END {printf "%.17g", s+0}' "$T/g.csv"); mm=$(awk -F, '{s+=$5} END {printf "%.17g", s+0}' "$T/m.csv")
  sd=$(join -a1 -a2 -e0 -o 0,1.2,2.2 -t, <(awk -F, '{a[$1]+=$5} END {for (k in a) printf "%s,%.17g\n", k, a[k]}' "$T/g.csv" | sort) \
       <(awk -F, '{a[$1]+=$5} END {for (k in a) printf "%s,%.17g\n", k, a[k]}' "$T/m.csv" | sort) | awk -F, '$2!=$3' | wc -l)
  echo "$d,$c,$st,$gr,$mr,$same,$gm,$mm,$sd,$gs,$ms" >> results.csv
  if [ "$same" = no ] || [ $st != ok ]; then mkdir -p diffs; cp "$T/g.csv" "diffs/$d-$c.greedy.csv"; cp "$T/m.csv" "diffs/$d-$c.milp.csv"; tail -3 "$m.log" > "diffs/$d-$c.milp.log"; fi
  rm -f "$g" "$m" "$g.log" "$m.log"
done
rm -rf "$T"
