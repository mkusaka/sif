#!/usr/bin/env bash
# Run fzf's tmux-driven integration suite against a binary, split over parallel shards.
#
#   scripts/integration.sh <binary> [-j shards] [-f name-regex] [-o results-file]
#
# Every shard has its own tmux server, home directory and copy of the tests. Tests that fail are run
# again one shard at a time; a test that then passes is reported as flaky, not hidden.
# Needs: git, ruby 3.4+ (set RUBY to choose one), tmux, zsh. The tests of bash, fish and nu are left out,
# with a note, when the shell is missing or too old.
set -euo pipefail

FZF_COMMIT=f344eab223f217f3ab2bad8005c4eedb19a96634

usage() { sed -n '2,10p' "$0" >&2; exit 2; }
[[ $# -ge 1 ]] || usage
binary=$(cd "$(dirname "$1")" && pwd)/$(basename "$1"); shift
[[ -x $binary ]] || { echo "not executable: $binary" >&2; exit 2; }
jobs=16 filter=. results=
while getopts j:f:o: opt; do
  case $opt in
    j) jobs=$OPTARG ;;
    f) filter=$OPTARG ;;
    o) results=$OPTARG ;;
    *) usage ;;
  esac
done

root=$(cd "$(dirname "$0")/.." && pwd)
cache=$root/target/integration
src=$cache/fzf
mkdir -p "$cache"
if [[ $(git -C "$src" rev-parse HEAD 2>/dev/null || true) != "$FZF_COMMIT" ]]; then
  git init -q "$src"
  git -C "$src" fetch -q --depth 1 https://github.com/junegunn/fzf "$FZF_COMMIT"
  git -C "$src" checkout -q --force FETCH_HEAD
fi

printf "source 'https://rubygems.org'\ngem 'minitest', '5.26.1'\n" > "$cache/Gemfile"
export BUNDLE_GEMFILE=$cache/Gemfile BUNDLE_PATH=$cache/gems
[[ $jobs -le 63 ]] || { echo "at most 63 shards" >&2; exit 2; }
ruby=$("${RUBY:-ruby}" -e 'print RbConfig.ruby')
"$ruby" -e 'exit RUBY_VERSION.to_f >= 3.4' || { echo "the suite needs Ruby 3.4 or later" >&2; exit 2; }
bundle=$(dirname "$ruby")/bundle
"$ruby" "$bundle" check > /dev/null 2>&1 || "$ruby" "$bundle" install --quiet

letters=qwxzvkjy
# Short path: tests look at 80-column screens, and Unix socket paths are limited.
tmp=$(mktemp -d /tmp/sif.XXXXXX)
# Some tests leave a finder behind that is stopped when its terminal goes away, whichever binary is
# tested. Every process of a shard has the shard's directory in its environment.
reap() { # directory
  ps axeww -o pid=,command= | grep -F "TMUX_TMPDIR=$1" | grep -v grep | awk '{ print $1 }' |
    grep -vx "$$" | xargs kill -9 2> /dev/null || true
}
cleanup() {
  for dir in "$tmp"/*/; do
    env -u TMUX TMUX_TMPDIR="$dir" tmux kill-server 2> /dev/null || true
    reap "${dir%/}"
  done
  rm -rf "$tmp" /tmp/fzf-te[$letters][$letters]* "/tmp/fzf te"[$letters][$letters]
}
trap cleanup EXIT

list_tests() {
  local skip='^$'
  skip_shell() { skip+="|^$1#"; echo "Leaving out $1: needs $2" >&2; }
  bash -c '((BASH_VERSINFO[0] >= 5))' || skip_shell TestBash "bash 5"
  command -v fish > /dev/null || skip_shell TestFish fish
  command -v nu > /dev/null || skip_shell TestNushell nu
  (cd "$src" && "$ruby" -Itest -e '
    require "bundler/setup"; require "minitest"
    module Minitest; def self.autorun; end; end; Minitest.seed = 1
    Dir["test/test_*.rb"].sort.each { |f| require "./#{f}" }
    Minitest::Runnable.runnables.each { |c| c.runnable_methods.each { |m| puts "#{c}##{m}" } }
  ') | grep -E "$filter" | grep -vE "$skip" | sort -u
}

# Server tests share a fixed port, so they stay in one shard. Shell tests are the slowest: spread them
# first, then everything else.
assign() {
  awk -v n="$1" '
    /^TestServer#/ { print 0 "\t" $0; next }
    /^Test(Bash|Zsh|Fish|Nushell)#/ { print i++ % n "\t" $0; next }
    { rest[m++] = $0 }
    END { for (k = 0; k < m; k++) print i++ % n "\t" rest[k] }'
}

run_shard() { # shard-name file-with-tests
  local dir=$tmp/$1 id pattern
  # Same length as the original, since the tests compare 80-column screens. Letters that no test
  # searches for: with digits, a query such as "10" also matched the directory itself.
  id=${letters:$(($1 / 8 % 8)):1}${letters:$(($1 % 8)):1}
  mkdir -p "$dir/home"
  cp -R "$src" "$dir/fzf"
  cp "$binary" "$dir/fzf/bin/fzf"
  sed -i.bak "s#'/tmp/fzf#'$dir/fzf-#g" "$dir/fzf/test/lib/common.rb"
  sed -i.bak -e "s#/tmp/fzf-test#/tmp/fzf-te$id#g" -e "s#/tmp/fzf\\(\\\\*\\) test#/tmp/fzf\\1 te$id#g" \
    -e "s#/tmp/fzf-port#$dir/port#g" "$dir"/fzf/test/test_*.rb
  pattern=$(paste -sd'|' "$2")
  (
    cd "$dir/fzf"
    unset TMUX FZF_DEFAULT_OPTS FZF_DEFAULT_COMMAND
    export PATH=$dir/fzf/bin:$PATH HOME=$dir/home TMUX_TMPDIR=$dir TMPDIR=$dir TERM=xterm-256color SHELL=$(command -v bash) LC_ALL=${LC_ALL:-en_US.UTF-8}
    touch "$HOME/.zshrc"
    tmux -f /dev/null new-session -d -x 80 -y 24
    "$ruby" -Itest -e 'Dir["./test/test_*.rb"].sort.each { |f| require f }' -- --verbose --name "/^(${pattern})\$/" > "$dir/log" 2>&1 || true
    tmux kill-server 2> /dev/null || true
  )
  # Minitest writes the test name before running it and the timing/status
  # afterward. Child diagnostics can split these onto different lines.
  awk '
    /^Test[A-Za-z]+#test_[^ ]+ = / { name=$1; sub(/^[^ ]+ = /, "") }
    name && /^[0-9]+\.[0-9]+ s = [.SFE]$/ { print name "\t" $4 "\t" $1; name="" }
  ' "$dir/log" > "$dir/results"
}

list_tests > "$tmp/all"
total=$(wc -l < "$tmp/all" | tr -d ' ')
[[ $total -gt 0 ]] || { echo "no test matches $filter" >&2; exit 2; }
echo "Running $total tests in $jobs shards"
assign "$jobs" < "$tmp/all" > "$tmp/assigned"
for shard in $(cut -f1 "$tmp/assigned" | sort -un); do
  awk -F'\t' -v s="$shard" '$1 == s { print $2 }' "$tmp/assigned" > "$tmp/shard-$shard"
  run_shard "$shard" "$tmp/shard-$shard" &
done
wait
cat "$tmp"/*/results > "$tmp/first"

awk -F'\t' '$2 == "." || $2 == "S" { print $1 }' "$tmp/first" | sort -u > "$tmp/ok"
comm -23 "$tmp/all" "$tmp/ok" > "$tmp/failed"
: > "$tmp/flaky"
if [[ -s $tmp/failed && $(wc -l < "$tmp/failed") -le 40 ]]; then
  run_shard 63 "$tmp/failed"
  awk -F'\t' '$2 == "." { print $1 }' "$tmp/63/results" | sort -u > "$tmp/flaky"
  comm -23 "$tmp/failed" "$tmp/flaky" > "$tmp/still"
  mv "$tmp/still" "$tmp/failed"
fi

mkdir -p "$cache/logs" && rm -f "$cache"/logs/*
for log in "$tmp"/*/log; do cp "$log" "$cache/logs/$(basename "$(dirname "$log")").log"; done
if [[ -n $results ]]; then
  { sed 's/$/\tpass/' "$tmp/ok"; sed 's/$/\tflaky/' "$tmp/flaky"; sed 's/$/\tfail/' "$tmp/failed"; } | sort > "$results"
fi
[[ ! -s $tmp/flaky ]] || { echo "Flaky (passed when run again):"; sed 's/^/  /' "$tmp/flaky"; }
[[ ! -s $tmp/failed ]] || { echo "Failed:"; sed 's/^/  /' "$tmp/failed"; }
echo "$((total - $(wc -l < "$tmp/failed"))) of $total passed; logs are in target/integration/logs"
[[ ! -s $tmp/failed ]]
