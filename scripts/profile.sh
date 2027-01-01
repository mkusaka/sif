#!/usr/bin/env bash
# Record one filter workload with line tables and print its hottest leaf frames.
set -euo pipefail
if (($# < 1 || $# > 3)); then
  echo "usage: $0 CORPUS [QUERY [THREADS]]" >&2
  exit 2
fi
root=$(cd "$(dirname "$0")/.." && pwd)
input=$1
query=${2-fzm}
threads=${3-2}
out=${PROFILE_DIR:-"$root/target/profile"}
mkdir -p "$out"
out=$(cd "$out" && pwd)
binary=${PROFILE_BIN:-}
if [[ -z "$binary" ]]; then
  (cd "$root" && CARGO_TARGET_DIR="$out/build" CARGO_BUILD_BUILD_DIR="$out/build" \
    cargo +"${PROFILE_TOOLCHAIN:-ohm}" build --profile bench --locked -j2)
  binary="$out/build/release/sif"
fi
"${SAMPLY:-samply}" record --save-only --unstable-presymbolicate -o "$out/profile.json" -- \
  "$binary" --bench "${PROFILE_DURATION:-3s}" --threads "$threads" --filter "$query" < "$input"
python3 "$root/scripts/profile-summary.py" "$out/profile.json" "$binary"
