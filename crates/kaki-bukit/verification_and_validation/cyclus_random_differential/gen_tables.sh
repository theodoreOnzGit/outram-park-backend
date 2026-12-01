#!/bin/bash
# Extracts Boost.Random's tables into a Rust source file (data only).
set -eu
H=$1   # boost/random include dir
O=$2   # output .rs
ext(){ sed -n "/$2/,/};/p" "$H/$1" | sed '1d;$d' | tr ',' '\n' | sed 's/[[:space:]]//g' | grep -v '^$' | sed -E 's/^([0-9]+)$/\1.0/' ; }
{
cat <<'EOF'
// PROVENANCE
//   Upstream project: Boost.Random <https://www.boost.org>
//   Upstream files:   boost/random/normal_distribution.hpp (normal_table),
//                     boost/random/exponential_distribution.hpp
//                     (exponential_table), boost/random/poisson_distribution.hpp
//                     (poisson_table), boost/random/binomial_distribution.hpp
//                     (binomial_table)
//   Upstream version: Boost 1.85.0 (BOOST_VERSION 108500), the headers the
//                     pinned CYCLUS d4faab7 build compiled against
//   Upstream licence: Boost Software License 1.0
//   Copyright Jens Maurer 2000-2001, Steven Watanabe 2010-2011,
//   Jason Rhinelander 2016.
//
//   Data only: the decimal literals below were extracted from those headers
//   with sed (verification_and_validation/cyclus_random_differential/
//   gen_tables.sh), not re-typed. Rust and GCC both round a decimal literal to
//   the nearest binary64; `tests/cyclus_random_differential.rs` checks every
//   entry's bit pattern against the values the C++ harness printed from the
//   headers themselves.
//   (C) 2026 Theodore Ong and the outram-park contributors, AGPL-3.0-only.

//! Ziggurat and correction tables of Boost.Random's distributions.

EOF
for spec in "normal_distribution.hpp normal_table<RealType>::table_x NORMAL_X 129" \
            "normal_distribution.hpp normal_table<RealType>::table_y NORMAL_Y 129" \
            "exponential_distribution.hpp exponential_table<RealType>::table_x EXP_X 257" \
            "exponential_distribution.hpp exponential_table<RealType>::table_y EXP_Y 257" \
            "poisson_distribution.hpp poisson_table<RealType>::value POISSON_LOG_FACTORIAL 10" \
            "binomial_distribution.hpp binomial_table<RealType>::table BINOMIAL_FC 10"; do
  set -- $spec
  pat=$(echo "$2" | sed 's/\[/\\[/g;s/\]/\\]/g')
  echo "/// \`$2\` (\`$1\`)."
  echo "#[allow(clippy::excessive_precision, clippy::unreadable_literal)]"
  echo "pub const $3: [f64; $4] = ["
  ext "$1" "$pat\[$4\] = {" | sed 's/^/    /;s/$/,/'
  echo "];"
  echo
done
} > "$O"
