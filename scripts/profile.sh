#!/usr/bin/env bash
# Profile collected filter scans, or drive an interactive scenario under a PTY.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
if [[ ${1:-} == --interactive ]]; then
  shift
  exec "$root/scripts/profile-pty.sh" "$@"
fi
if (($# < 1 || $# > 3)); then
  echo "usage: $0 CORPUS [QUERY [THREADS]] | --interactive SCENARIO [BENCH OPTIONS]" >&2
  exit 2
fi
input=$1
query=${2-fzm}
threads=${3-2}
out=${PROFILE_DIR:-"$root/target/profile"}
mkdir -p "$out"
binary=${PROFILE_BIN:-}
if [[ -z "$binary" ]]; then
  (cd "$root" && CARGO_TARGET_DIR="$out/build" cargo +"${PROFILE_TOOLCHAIN:-ohm}" build --profile bench -j2)
  binary="$out/build/release/sif"
fi
"${SAMPLY:-samply}" record --save-only --unstable-presymbolicate -o "$out/profile.json" -- \
  "$binary" --bench "${PROFILE_DURATION:-3s}" --threads "$threads" --filter "$query" < "$input"
python3 "$root/scripts/profile-summary.py" "$out/profile.json" "$binary"
