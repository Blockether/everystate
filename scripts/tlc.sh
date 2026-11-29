#!/bin/sh
# Run the reference Java TLC on a spec (oracle for differential testing).  usage: tlc.sh SPEC.tla CFG [extra flags]
# The jar and the library modules come from $EVERYSTATE_REFS (default: refs/ in this repository; see fetch-refs.sh).
refs="${EVERYSTATE_REFS:-$(dirname "$0")/../refs}"; refs=$(cd "$refs" && pwd) || exit 1
spec="$1"; cfg="$2"; shift 2
dir=$(dirname "$spec"); meta=$(mktemp -d)
cd "$dir" && JAVA_TOOL_OPTIONS= java -XX:+UseParallelGC -DTLA-Library="$refs/tlapm/library:$refs/CommunityModules/modules" -cp "${TLA2TOOLS:-$refs/tla2tools.jar}:${COMMUNITY_JAR:-}" tlc2.TLC -workers 1 -lncheck final -metadir "$meta" -config "$cfg" "$@" "$(basename "$spec")" 2>&1
rm -rf "$meta"
