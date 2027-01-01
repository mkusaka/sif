#!/usr/bin/env bash
# Drive one named PTY workload under a sampler. See profile.sh for filter scans.
set -euo pipefail
if (($# < 1)); then
  echo "usage: $0 SCENARIO [bench-interactive.py options]" >&2
  exit 2
fi
root=$(cd "$(dirname "$0")/.." && pwd)
scenario=$1; shift
if ! python3 "$root/scripts/bench-interactive.py" --list | grep -Fxq -- "$scenario"; then
  echo "Choose one concrete scenario (see scripts/bench-interactive.py --list)." >&2
  exit 2
fi
for arg in "$@"; do
  case "$arg" in
    --scenario|--scenario=*|--runs|--runs=*|--large|--launcher|--launcher=*|--attach|--attach=*)
      echo "Unsupported profiling option: $arg" >&2; exit 2;;
  esac
done
out=${PROFILE_DIR:-"$root/target/profile"}
mkdir -p "$out"
out=$(cd "$out" && pwd)
binary=${PROFILE_BIN:-}
if [[ -z "$binary" ]]; then
  (cd "$root" && CARGO_TARGET_DIR="$out/build" cargo +"${PROFILE_TOOLCHAIN:-ohm}" build --profile bench -j2)
  binary="$out/build/release/sif"
fi
quote() { python3 -c 'import shlex, sys; print(shlex.join(sys.argv[1:]))' "$@"; }
extra=()
case ${PROFILE_SAMPLER:-samply} in
  samply)
    extra+=(--launcher "$(quote "${SAMPLY:-samply}" record --save-only --unstable-presymbolicate -o "$out/profile.json" --)")
    ;;
  xctrace)
    case "$scenario" in
      search/*|ui/*) ;;
      *) echo 'xctrace attaches to a live UI; use samply launch for startup or ingestion.' >&2; exit 2;;
    esac
    extra+=(--attach "$(quote xctrace record --no-prompt --template 'Time Profiler' --time-limit 5s --notify-tracing-started '{ready}' --output "$out/profile.trace" --attach '{pid}')")
    ;;
  *) echo 'PROFILE_SAMPLER must be samply or xctrace' >&2; exit 2;;
esac
# Default to one corpus per profile; the caller can override this size.
size=()
for arg in "$@"; do
  case "$arg" in
    --size|--size=*) size+=(given);;
  esac
done
if ((${#size[@]} == 0)); then
  if [[ $scenario == ui/toggle-all || $scenario == ui/accept-many ]]; then
    extra+=(--size 1000000)
  else
    extra+=(--size 100000)
  fi
elif ((${#size[@]} > 1)); then
  echo 'Only one corpus size can be profiled at a time.' >&2; exit 2
fi
python3 "$root/scripts/bench-interactive.py" "$binary" --scenario "$scenario" --runs 1 "${extra[@]}" "$@"
if [[ ${PROFILE_SAMPLER:-samply} == samply ]]; then
  test -s "$out/profile.json"
  printf 'Profile: %s\n' "$out/profile.json"
  if [[ -s "$out/profile.syms.json" ]]; then
    python3 "$root/scripts/profile-summary.py" "$out/profile.json" "$binary"
  fi
else
  test -d "$out/profile.trace"
  printf 'Profile: %s\n' "$out/profile.trace"
fi
