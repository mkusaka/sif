#!/usr/bin/env bash
# Drive two binaries with the same keys in tmux and compare their screens, colors included.
#
#   scripts/tmux-compare.sh [-s] <reference-fzf> <sif> [scenario-regex]
#
# -s also prints the screen of the second binary after every step. Scenarios are at the end of the file.
set -euo pipefail

show=
[[ ${1:-} != -s ]] || { show=1; shift; }
[[ $# -ge 2 ]] || { sed -n '2,7p' "$0" >&2; exit 2; }
abs() { echo "$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"; }
reference=$(abs "$1") subject=$(abs "$2") only=${3:-.}

tmp=$(mktemp -d /tmp/sif-cmp.XXXXXX)
trap 'rm -rf "$tmp"' EXIT

run_one() { # directory binary input options steps...
  local dir=$1 binary=$2 input=$3 options=$4 step=0 previous current; shift 4
  mkdir -p "$dir/bin"
  ln -s "$binary" "$dir/bin/fzf"
  # Both run the same command line from a directory of the same depth.
  local t=(env -u TMUX -u FZF_DEFAULT_OPTS -u FZF_DEFAULT_COMMAND TMUX_TMPDIR="$dir" SHELL=/bin/sh PATH="$dir/bin:$PATH" TERM=xterm-256color tmux)
  "${t[@]}" -f /dev/null new-session -d -x 80 -y 24 \
    "cd /; $input | fzf $options > $dir/out; echo exit=\$? >> $dir/out; sleep 60"
  for keys in '' "$@"; do
    # A step is a list of tmux key names, or @WxH to resize the window.
    case $keys in
      '') ;;
      @*) "${t[@]}" resize-window -x "${keys:1:$((${#keys} - 4))}" -y "${keys##*x}" ;;
      *) eval "\"\${t[@]}\" send-keys $keys" ;;
    esac
    # Wait until the screen has been the same for a while.
    previous= same=0
    for _ in $(seq 100); do
      sleep 0.05
      current=$("${t[@]}" capture-pane -p -e; "${t[@]}" display-message -p 'cursor=#{cursor_x},#{cursor_y}')
      if [[ $current == "$previous" ]]; then same=$((same + 1)); else same=0; fi
      previous=$current
      [[ $same -lt 6 ]] || break
    done
    printf '%s\n' "$current" > "$dir/step-$step"
    "${t[@]}" capture-pane -p > "$dir/plain-$step"
    step=$((step + 1))
  done
  "${t[@]}" kill-server
}

pids=() names=()
scenario() { # name input options steps...
  local name=$1; shift
  [[ $name =~ $only ]] || return 0
  (
    run_one "$tmp/$name.a" "$reference" "$@" & one=$!
    run_one "$tmp/$name.b" "$subject" "$@" & two=$!
    wait $one && wait $two
    input=$1 options=$2; shift 2
    status=0 step=0
    for keys in '(start)' "$@"; do
      if [[ -n $show ]]; then printf -- '--- %s, step %s: %s\n' "$name" "$step" "$keys"; cat "$tmp/$name.b/plain-$step"; fi
      if ! diff "$tmp/$name.a/step-$step" "$tmp/$name.b/step-$step" > "$tmp/diff"; then
        status=1
        echo "DIFFERENT $name, step $step: $keys"
        diff "$tmp/$name.a/step-$step" "$tmp/$name.b/step-$step" | cat -v | cut -c1-150 | head -6
      fi
      step=$((step + 1))
    done
    touch "$tmp/$name.a/out" "$tmp/$name.b/out"
    cmp "$tmp/$name.a/out" "$tmp/$name.b/out" || status=1
    [[ $status != 0 ]] || echo "same      $name"
    exit $status
  ) > "$tmp/$name.log" 2>&1 &
  pids+=($!) names+=("$name")
}

scenario basic 'seq 1000' '' 1 2 BSpace Up Up Enter
scenario reverse 'seq 1000' '--reverse --border --margin 1 --padding 1' 9 Down Down C-u
scenario multi 'seq 50' '--multi --cycle' Tab Tab BTab Up C-a Enter
scenario preview 'seq 200' "--preview 'seq {} 100' --preview-window right,50%,border-double" 5 Down S-Down C-u
scenario preview_top 'seq 200' "--preview 'printf \"\\033[31m%s\\033[0m line\\n\" {} {q}' --preview-window up,5" 12 Down Down
scenario header 'seq 100' "--header 'HEADER TEXT' --header-lines 3 --footer FOOT --style full" 4 Down BSpace
scenario ansi 'printf "\033[31mred\033[0m apple\n\033[1;44mblue\033[m berry\nplain\n"' '--ansi --color dark' e Down C-u
scenario light 'seq 300' '--color light --info inline-right --pointer X --marker Y -m' 3 Tab Tab
scenario wide 'printf "日本語テキスト\n한국어\nemoji 👩‍👩‍👧 family\ncafé\n"' '--wrap' 日 BSpace é BSpace Down
scenario long 'yes abcdefghijklmnopqrstuvwxyz0123456789-abcdefghijklmnopqrstuvwxyz0123456789-XYZ-tail | head -20' '--keep-right' X Y Z Down
scenario wrap 'yes "lorem ipsum dolor sit amet consectetur adipiscing elit sed do eiusmod tempor incididunt ut labore" | head -9' '--wrap=word --gap --highlight-line' d o Down Down
scenario resize 'seq 500' '--border rounded --scrollbar "|" --preview "echo {}"' @60x15 7 @80x24 @40x10 Down
scenario height 'seq 500' '--height 40% --layout reverse-list' 4 4 Down Escape
scenario actions 'seq 100' "--bind 'ctrl-t:toggle-all+change-prompt(T> ),ctrl-r:reload(seq 5),ctrl-g:change-header(new),ctrl-p:toggle-preview' -m --preview 'echo P{}'" C-t C-g C-r C-p Down
scenario edit 'printf "foo bar\nbar baz\nfoo baz\n"' '' 'foo Space bar' M-b C-k C-w C-y Left x C-e Enter
scenario jump 'seq 30' "--bind ctrl-j:jump --jump-labels abcdef" C-j c C-j e

failed=0
for i in "${!pids[@]}"; do
  wait "${pids[$i]}" || failed=$((failed + 1))
  cat "$tmp/${names[$i]}.log"
done
echo "$((${#pids[@]} - failed)) of ${#pids[@]} scenarios are the same"
[[ $failed == 0 ]]
