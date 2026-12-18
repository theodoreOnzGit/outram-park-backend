#!/usr/bin/env bash
# Bring every submodule to the commit the superproject now records. Called by
# post-merge (git pull with merge), post-rewrite (git pull --rebase) and
# post-checkout (branch switch). Never blocks the git command, and skips any
# submodule with uncommitted work so local edits are never touched.
#
# ~~Never initialises a submodule nobody asked for (the literature submodule
# is large).~~ CHANGED 2026-12-18 (maintainer: "when i pull ... and there are
# submodules not initiated, it should automatically pull those in as well"):
# a submodule that is not initialised yet is initialised and fetched too.
# The first pull after this can take a while (the literature and GeN-Foam
# reference submodules are large). To keep the old behaviour in one clone:
#
#     git config opb.submoduleInit false
set -u
ROOT="$(git rev-parse --show-toplevel 2>/dev/null)" || exit 0
cd "$ROOT" || exit 0
[ -f .gitmodules ] || exit 0
init="$(git config --get opb.submoduleInit || echo true)"
git submodule status 2>/dev/null | while read -r line; do
  path="$(echo "$line" | awk '{print $2}')"
  case "$line" in
    -*)                          # not initialised
      if [ "$init" = false ]; then continue; fi
      echo "submodule-sync: initialising $path ..."
      git submodule update --init --quiet -- "$path" \
        && echo "submodule-sync: $path -> $(git -C "$path" rev-parse --short HEAD)" \
        || echo "submodule-sync: initialising $path failed; run 'git submodule update --init $path'." >&2
      continue ;;
    +*) ;;                       # checked out at a different commit: sync it
    *) continue ;;               # already at the recorded commit
  esac
  if [ -n "$(git -C "$path" status --porcelain 2>/dev/null)" ]; then
    echo "submodule-sync: $path has uncommitted changes; not updated." >&2
    continue
  fi
  git submodule update --quiet -- "$path" \
    && echo "submodule-sync: $path -> $(git -C "$path" rev-parse --short HEAD)" \
    || echo "submodule-sync: updating $path failed; run 'git submodule update $path'." >&2
done
exit 0
