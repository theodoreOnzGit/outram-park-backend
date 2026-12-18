#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-only
#
# Run crates' test suites on an Android device or emulator (maintainer,
# 2026-12-17: petir, outram-foam-basic-lib, njoy-outram-park-fork and
# farrer-park on five platforms in the fast tests on develop, "These must
# always pass", with no fail-fast). Used by fast-tests.yml's
# `android` job; works against any device `adb` sees.
#
#   scripts/android-crate-tests.sh build <target> <crate>...   (on the host)
#   scripts/android-crate-tests.sh run                         (needs adb)
#
# WHY THE CHECKOUT LIVES AT /data/local/tmp/opb. Tests find their reference
# files through `env!("CARGO_MANIFEST_DIR")`, a path fixed at compile time.
# Building from a checkout at /data/local/tmp/opb on the host makes every
# such path /data/local/tmp/opb/..., which is also a writable folder on the
# device, so pushing the same files there makes the paths hold. `build`
# refuses to run anywhere else.
#
# WHAT IS PUSHED. The test binaries, every crate's `Cargo.toml` and `.rs`
# files (petir's `no_platform_libm` scans all of them), the tested crates'
# folders in full (their references and fixtures), `reference-data` (without
# `liggghts` and `virtual_test_bed`; the `ace` submodule is included when checked out, which only a crate that
# reads ACE tables needs), and
# the root `Cargo.toml` and `Cargo.lock`. Each binary runs from its crate's
# folder, as `cargo test` runs it. Every binary runs (no fail-fast) and each
# one's result is printed; the run fails if any binary fails.
#
# Env for `build`: CARGO_TARGET_<TARGET>_LINKER must name the NDK clang.
# Shell, not Python (root CLAUDE.md). Needs jq.

set -uo pipefail
root=/data/local/tmp/opb
stage=$root/target/android-stage

case ${1:-} in
build)
    target=${2:?usage: build <target> <crate>...}; shift 2
    [ $# -gt 0 ] || { echo "name at least one crate"; exit 2; }
    [ "$(pwd -P)" = "$root" ] || { echo "run build from $root (see the header)"; exit 2; }
    pkgs=(); for c in "$@"; do pkgs+=(-p "$c"); done
    rm -rf "$stage"; mkdir -p "$stage/bin"
    # One line per test binary: executable<TAB>crate folder (relative).
    cargo test --release --target "$target" --lib --tests --no-run "${pkgs[@]}" \
        --message-format=json-render-diagnostics >"$stage/cargo.json" || { echo "build failed"; exit 1; }
    jq -r --arg root "$root/" 'select(.reason == "compiler-artifact" and .profile.test == true and .executable != null)
        | [.executable, (.manifest_path | ltrimstr($root) | sub("/Cargo.toml$"; ""))] | @tsv' \
        "$stage/cargo.json" >"$stage/binaries.tsv"
    : >"$stage/plan.tsv"
    while IFS=$'\t' read -r exe dir; do
        cp "$exe" "$stage/bin/"
        printf '%s\t%s\n' "$(basename "$exe")" "$dir" >>"$stage/plan.tsv"
    done <"$stage/binaries.tsv"
    [ -s "$stage/plan.tsv" ] || { echo "no test binaries were built"; exit 1; }
    echo "$(wc -l <"$stage/plan.tsv") test binaries"
    # The files the tests read at run time.
    {
        git ls-files 'crates/*/Cargo.toml' 'crates/**/*.rs'
        cut -f2 "$stage/plan.tsv" | sort -u | xargs git ls-files --
        # Reference data, the ace submodule included (a gitlink, so tar takes
        # the whole folder), without the two big folders no tested crate reads.
        git ls-files reference-data | grep -vE "^reference-data/(liggghts|virtual_test_bed)/"
        echo Cargo.toml
        echo Cargo.lock
    } | sort -u >"$stage/files.txt"
    tar -cf "$stage/tree.tar" -T "$stage/files.txt"
    echo "tree: $(wc -l <"$stage/files.txt") files, $(du -h "$stage/tree.tar" | cut -f1)"
    ;;
run)
    [ -s "$stage/plan.tsv" ] || { echo "nothing staged; run build first"; exit 2; }
    adb shell "rm -rf $root && mkdir -p $root" </dev/null || exit 1
    adb push "$stage/tree.tar" "$root/tree.tar" >/dev/null </dev/null || exit 1
    adb shell "cd $root && tar -xf tree.tar && rm tree.tar" </dev/null || exit 1
    adb push "$stage/bin" "$root/" >/dev/null </dev/null || exit 1
    adb shell "chmod 755 $root/bin/*" </dev/null || exit 1
    status=0; failed=()
    while IFS=$'\t' read -r bin dir; do
        echo "::group::$dir $bin"
        # adb shell returns the remote exit code (API 24+). </dev/null keeps
        # adb from reading the rest of this loop's input.
        adb shell "cd $root/$dir && RUST_BACKTRACE=short $root/bin/$bin" </dev/null
        rc=$?
        echo "::endgroup::"
        if [ $rc -ne 0 ]; then
            echo "FAILED ($rc): $dir $bin"; failed+=("$dir $bin"); status=1
        fi
    done <"$stage/plan.tsv"
    echo "android: $(wc -l <"$stage/plan.tsv") test binaries, ${#failed[@]} failed"
    for f in "${failed[@]}"; do echo "  $f"; done
    exit $status
    ;;
*)
    echo "usage: $0 build <target> <crate>... | run"; exit 2 ;;
esac
