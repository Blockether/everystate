#!/bin/sh
# Fetches the reference material the gates and benchmarks run against into $EVERYSTATE_REFS
# (default: refs/ in this repository, which .gitignore excludes), every item pinned:
# git repositories by commit, jars by SHA-256, tla-ts by version.
#
# usage: scripts/fetch-refs.sh [ITEM ...]
#   ITEM: Examples tlaplus CommunityModules tlapm cursor-plugins tla-ts tla-ts-npm
#         tla2tools.jar CommunityModules-deps.jar          (default: all of them)
#
# An item that is already there in the pinned state is left alone. The exit status is the number of
# items that could not be provided.
#
# What needs what:
#   npm run gates           Examples, tlaplus, cursor-plugins; tla2tools.jar for the pcal gate only
#                           (the tlc gate reads TLC's results from test/tlc/tlc-cache.json)
#   scripts/bench/*, tlc.sh also CommunityModules, tlapm, tla-ts, tla-ts-npm and both jars
#
# tla2tools.jar: the gates are recorded against the TLC nightly build of 2026-11-06 (commit d8fb231).
# tlaplus publishes nightly builds only at rolling addresses (the v1.8.0 pre-release on GitHub,
# nightly.tlapl.us, the Maven snapshot repository), so there is no address that keeps serving this
# build. The script therefore downloads nothing by itself: put the jar at $EVERYSTATE_REFS/tla2tools.jar,
# or name an address that serves it in EVERYSTATE_TLA2TOOLS_URL; either way it is accepted only with
# the SHA-256 below.
#
# Feynman (leostera/feynman), which scripts/bench/feynman-bench.ts measures against, is deliberately
# not fetched: it has no licence.
set -u

repo=$(cd "$(dirname "$0")/.." && pwd)
refs="${EVERYSTATE_REFS:-$repo/refs}"
mkdir -p "$refs" || exit 1
refs=$(cd "$refs" && pwd)

TLA2TOOLS_SHA256=e1f11b75c4b5bc4478ba0ac5cb6ae28e40a01b0016bc33e0aa97da22dfdbcd7f
COMMUNITY_DEPS_SHA256=a3b27c40f1fb5085f30c6ead37e918457f8cfc62c1e50a1dc668ef592ad2b5fb
# the release of CommunityModules made from the commit pinned below
COMMUNITY_DEPS_URL=https://github.com/tlaplus/CommunityModules/releases/download/202611060952/CommunityModules-deps.jar
TLA_TS_VERSION=0.0.10

failed=0
fail() { echo "FAILED  $1: $2" >&2; failed=$((failed + 1)); }

sha256() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi
}

# git_ref NAME URL COMMIT: a shallow checkout of exactly that commit
git_ref() {
  name=$1; url=$2; commit=$3; dir="$refs/$name"
  if [ -d "$dir/.git" ]; then
    if [ "$(git -C "$dir" rev-parse HEAD 2>/dev/null)" = "$commit" ]; then echo "ok      $name at $commit"; return; fi
  elif [ -e "$dir" ]; then
    fail "$name" "$dir exists and is not a git checkout; move it away"; return
  else
    git init -q "$dir" && git -C "$dir" remote add origin "$url" || { fail "$name" "git init"; return; }
  fi
  # (the host sometimes answers a fetch with "429 too many requests": try again, a little later each time)
  for wait in 0 15 45; do
    sleep "$wait"
    git -C "$dir" fetch -q --depth 1 origin "$commit" && break
  done
  if git -C "$dir" -c advice.detachedHead=false checkout -q --detach FETCH_HEAD \
    && [ "$(git -C "$dir" rev-parse HEAD)" = "$commit" ]; then
    echo "fetched $name at $commit"
  else
    fail "$name" "could not fetch $commit from $url"
  fi
}

# jar_ref NAME SHA256 [URL]: accepted only with the pinned SHA-256
jar_ref() {
  name=$1; want=$2; url=${3:-}; file="$refs/$name"
  if [ -f "$file" ]; then
    got=$(sha256 "$file")
    if [ "$got" = "$want" ]; then echo "ok      $name (sha256 $want)"; else fail "$name" "$file has sha256 $got, expected $want; remove it or replace it"; fi
    return
  fi
  if [ -n "$url" ]; then
    tmp="$file.download"
    if curl -fsSL -o "$tmp" "$url"; then
      got=$(sha256 "$tmp")
      if [ "$got" = "$want" ]; then mv "$tmp" "$file"; echo "fetched $name (sha256 $want)"; return; fi
      rm -f "$tmp"; fail "$name" "$url served sha256 $got, expected $want; nothing was kept"
    else
      rm -f "$tmp"; fail "$name" "could not download $url"
    fi
  else
    fail "$name" "no address serves this build permanently (see the head of this script)"
  fi
  echo "        Put the file at $file yourself; it must have sha256 $want." >&2
}

tla_ts_npm() {
  dir="$refs/tla-ts-npm"
  if [ "$(node -p "require('$dir/node_modules/tla-ts/package.json').version" 2>/dev/null)" = "$TLA_TS_VERSION" ]; then
    echo "ok      tla-ts-npm (tla-ts $TLA_TS_VERSION)"; return
  fi
  mkdir -p "$dir" && { [ -f "$dir/package.json" ] || echo '{ "private": true }' > "$dir/package.json"; }
  if (cd "$dir" && npm install --no-audit --no-fund --silent "tla-ts@$TLA_TS_VERSION"); then echo "fetched tla-ts-npm (tla-ts $TLA_TS_VERSION)"
  else fail tla-ts-npm "npm install tla-ts@$TLA_TS_VERSION"; fi
}

item() {
  case "$1" in
    Examples) git_ref Examples https://github.com/tlaplus/Examples 334c3983a2f44ac78fce89d1d20aa79ceb3e6987 ;;
    tlaplus) git_ref tlaplus https://github.com/tlaplus/tlaplus d8fb231de4e4b5d02c1b2ed1ac759c086f694021 ;;
    CommunityModules) git_ref CommunityModules https://github.com/tlaplus/CommunityModules 057f66c9ccb4a2d1ea5798cb37116b9ab3a2f8f3 ;;
    tlapm) git_ref tlapm https://github.com/tlaplus/tlapm ff40755301b84455d368f9f8b13fe9fdb0bc9407 ;;
    cursor-plugins) git_ref cursor-plugins https://github.com/cursor/plugins ec569379616a4826b98f0f0a205dd3411b573611 ;;
    tla-ts) git_ref tla-ts https://github.com/aidenybai/tla-ts 779361f176c51430076d941dfd1cec9cd83b631e ;;
    tla-ts-npm) tla_ts_npm ;;
    tla2tools.jar) jar_ref tla2tools.jar "$TLA2TOOLS_SHA256" "${EVERYSTATE_TLA2TOOLS_URL:-}" ;;
    CommunityModules-deps.jar) jar_ref CommunityModules-deps.jar "$COMMUNITY_DEPS_SHA256" "$COMMUNITY_DEPS_URL" ;;
    *) fail "$1" "unknown item (see the head of this script)" ;;
  esac
}

[ $# -gt 0 ] || set -- Examples tlaplus CommunityModules tlapm cursor-plugins tla-ts tla-ts-npm tla2tools.jar CommunityModules-deps.jar
echo "reference material in $refs"
for i in "$@"; do item "$i"; done
[ "$failed" -eq 0 ] || echo "$failed item(s) could not be provided" >&2
exit "$failed"
