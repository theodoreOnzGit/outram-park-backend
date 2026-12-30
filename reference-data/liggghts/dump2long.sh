#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-only
# `dump custom id <columns>` -> one row per particle per frame,
# `step,id,<columns>`, fields as printed. For runs whose particle count
# changes (insertion).  ./dump2long.sh out.csv dump [dump ...]  (frames are
# appended in the order the dumps are given)
set -eu
out=$1; shift
awk '
  /^ITEM: TIMESTEP/   { mode="step"; next }
  /^ITEM: ATOMS/      { mode="atom"
                        if (!head) { h="step"; for (i=3;i<=NF;i++) h=h","$i; print h; head=1 }
                        next }
  /^ITEM:/            { mode=""; next }
  mode=="step" { step=$1; mode=""; next }
  mode=="atom" { line=step; for (i=1;i<=NF;i++) line=line","$i; print line }
' "$@" > "$out"
