#!/usr/bin/env bash
# Compare two fzf-compatible binaries with --bench on generated corpora.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$root/target"
exec python3 "$root/benches/filter.py" "$@"
