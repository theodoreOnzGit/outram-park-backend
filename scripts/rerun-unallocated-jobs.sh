#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-only
#
# Re-run the jobs of a finished GitHub Actions run that GitHub never gave a
# runner, so a capacity shortage does not fail CI (maintainer, 2026-12-17:
# "the scripts should take care of GitHub runner allocation so it don't
# fail").
#
#   scripts/rerun-unallocated-jobs.sh <run id> [repo]
#
# Env: MAX_ATTEMPTS  highest run attempt to reach        (default 3)
#      POLL_SECONDS  wait between looks at the run        (default 120)
#      DRY_RUN=1     report what would be re-run; change nothing
#      GH_TOKEN      for `gh api`; in Actions, the workflow's token
#
# WHAT COUNTS AS UNALLOCATED. A job is unallocated only when all four hold:
# it ended `cancelled`, `failure` or `timed_out`; it has runner id 0; it ran
# no steps; and its annotations say "was not acquired by Runner", GitHub's own
# words for it. Found 2026-12-17 on run 50017595686 (njoy ACE and LEAPR
# tests, attempt 1): `macos-latest` waited 15 minutes, ended `cancelled` with
# runner id 0 and no steps, and failed the run; re-running it passed.
#
# WHAT IS NEVER RETRIED. A run that ended `cancelled` as a whole (superseded
# by a newer push, or cancelled by hand) and a run whose failures are all real
# (a job that ran steps): those are results. When a run has both an
# unallocated job and a real failure, GitHub can only re-run the failed jobs
# together, so the real failure runs again too; its first result stays in the
# run's attempt history. The loop stops at MAX_ATTEMPTS.
#
# Exit 0 when the run passed or only real failures are left; exit 1 when jobs
# are still unallocated at MAX_ATTEMPTS, so that shows as a red check.
# Shell, not Python (root CLAUDE.md). Needs gh and jq.

set -uo pipefail
run_id=${1:?usage: rerun-unallocated-jobs.sh <run id> [repo]}
repo=${2:-${GITHUB_REPOSITORY:-theodoreOnzGit/outram-park-backend}}
max=${MAX_ATTEMPTS:-3}
poll=${POLL_SECONDS:-120}
dry=${DRY_RUN:-0}

say() { echo "rerun-unallocated: $*"; }

# One line per job of the given attempt: id<TAB>conclusion<TAB>runner_id<TAB>steps<TAB>name.
jobs_of() {
    local attempt=$1 page=1 got
    while :; do
        got=$(gh api "repos/$repo/actions/runs/$run_id/attempts/$attempt/jobs?per_page=100&page=$page" \
            --jq '.jobs[] | [.id, (.conclusion // ""), (.runner_id // 0), (.steps | length), .name] | @tsv') || return 1
        [ -z "$got" ] && return 0
        printf '%s\n' "$got"
        page=$((page + 1))
    done
}

not_acquired() {  # $1 job id: GitHub's annotation for a job it never placed
    gh api "repos/$repo/check-runs/$1/annotations" --jq '.[].message' 2>/dev/null |
        grep -q 'was not acquired by Runner'
}

while :; do
    run=$(gh api "repos/$repo/actions/runs/$run_id" --jq '[.status, (.conclusion // ""), .run_attempt, .name] | @tsv') || {
        say "could not read run $run_id"; exit 1; }
    IFS=$'\t' read -r status conclusion attempt name <<<"$run"
    if [ "$status" != completed ]; then
        say "$name attempt $attempt is $status; looking again in ${poll}s"
        sleep "$poll"; continue
    fi
    case $conclusion in
        success|skipped|neutral) say "$name attempt $attempt: $conclusion"; exit 0 ;;
        cancelled) say "$name attempt $attempt was cancelled as a whole (superseded or by hand): not retried"; exit 0 ;;
    esac

    unallocated=(); real=()
    jobs=$(jobs_of "$attempt") || { say "could not list the jobs of attempt $attempt"; exit 1; }
    while IFS=$'\t' read -r id concl runner steps jname; do
        [ -z "$id" ] && continue
        case $concl in failure|cancelled|timed_out) ;; *) continue ;; esac
        if [ "$runner" = 0 ] && [ "$steps" = 0 ] && not_acquired "$id"; then
            unallocated+=("$jname")
        else
            real+=("$jname")
        fi
    done <<<"$jobs"

    say "$name attempt $attempt: $conclusion; ${#unallocated[@]} unallocated, ${#real[@]} real failure(s)"
    for j in "${unallocated[@]}"; do say "  unallocated: $j"; done
    for j in "${real[@]}"; do say "  failed:      $j"; done

    if [ ${#unallocated[@]} = 0 ]; then
        say "nothing GitHub failed to place; the failures stand"; exit 0
    fi
    if [ "$attempt" -ge "$max" ]; then
        say "still unallocated at attempt $attempt (MAX_ATTEMPTS=$max); giving up"
        echo "::error title=runner allocation::$name still has ${#unallocated[@]} job(s) GitHub never placed after $attempt attempts"
        exit 1
    fi
    if [ "$dry" = 1 ]; then
        say "DRY_RUN: would re-run the failed jobs of run $run_id"; exit 0
    fi
    gh api -X POST "repos/$repo/actions/runs/$run_id/rerun-failed-jobs" >/dev/null || {
        say "the re-run request was refused"; exit 1; }
    say "re-run requested (attempt $((attempt + 1)))"
    sleep "$poll"
done
