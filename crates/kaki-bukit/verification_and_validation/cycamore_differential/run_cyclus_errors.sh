#!/bin/bash
# SPDX-License-Identifier: AGPL-3.0-only
# Companion to run_cyclus.sh for decks whose expected outcome is a CYCLUS
# failure (gh:#2012). For each inputs/<archetype>/<case>.xml it runs CYCLUS
# once more and, if the run fails, writes cyclus_output/<archetype>/<case>.error
# holding the ERROR line(s) of the log; a successful run removes any stale
# .error file. run_cyclus.sh's own outputs are untouched.
# Usage: run_cyclus_errors.sh <install-prefix> <archetype> [...]
set -eu
E=$1; shift
cd "$(dirname "$0")"
export PATH="$E/bin:$PATH"
export LD_LIBRARY_PATH="$E/lib:$E/lib/cyclus:${CYB_LIB:-}"
export CYCLUS_PATH="$E/lib/cyclus"
export CYCLUS_NUC_DATA="${CYCLUS_NUC_DATA:-$E/share/cyclus/cyclus_nuc_data.h5}"
TMP=${TMPDIR:-/tmp}/kb_cyclus_err_$$
mkdir -p "$TMP"
for a in "$@"; do
  mkdir -p "cyclus_output/$a"
  for f in inputs/$a/*.xml; do
    c=$(basename "$f" .xml)
    if cyclus -o "$TMP/$c.sqlite" "$f" > "$TMP/$c.log" 2>&1; then
      rm -f "cyclus_output/$a/$c.error"
    else
      grep -oE "(ERROR\(core *\):|terminate called|what\(\):|Invalid prototype name).*" "$TMP/$c.log" > "cyclus_output/$a/$c.error" || true
      echo "$a/$c: failed: $(cat cyclus_output/$a/$c.error)"
    fi
    rm -f "$TMP/$c.sqlite"
  done
done
rm -rf "$TMP"
