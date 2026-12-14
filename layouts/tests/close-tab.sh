#!/usr/bin/env bash
# Tests close-tab.sh: given the processes of a tab's panes, it ends the Claudes under them (and
# only those), waits for them, and says which are still running. No Zellij needed: a "pane" is a
# shell whose child is a fake Claude, with a record in a throwaway CLAUDE_CONFIG_DIR.
#
# Usage: layouts/tests/close-tab.sh   (exit 0 when every case passes)
# shellcheck disable=SC2015 # `cond && ok || fail`: ok only prints, it never fails
set -euo pipefail

script="$(dirname "$(realpath "$0")")/../close-tab.sh"
tmp="$(mktemp -d)"
pids=()
cleanup() {
  [ ${#pids[@]} -eq 0 ] || kill -KILL "${pids[@]}" 2> /dev/null || true
  rm -rf "$tmp"
}
trap cleanup EXIT

export CLAUDE_CONFIG_DIR="$tmp/config"
mkdir -p "$CLAUDE_CONFIG_DIR/sessions" "$tmp/bin"
# A fake Claude leaves on SIGTERM, like the real one; a stubborn one ignores it.
printf '#!/usr/bin/env bash\nexec sleep 300\n' > "$tmp/bin/claude"
printf '#!/usr/bin/env bash\ntrap "" TERM\nexec sleep 300\n' > "$tmp/bin/stubborn"
printf '#!/usr/bin/env bash\nexec sleep 300\n' > "$tmp/bin/other"

# pane <program> [record]: a pane whose shell runs the program one level down (as
# `bash -ic "claude ...; exec bash"` does); with "record", the program gets a Claude record.
# Sets $root (the pane's process) and $child (the program's).
pane() {
  local file="$tmp/child.$RANDOM"
  bash -c 'bash -c "bash \"\$0\" & echo \$! > \"\$1\"; wait; exec sleep 300" "$0" "$1"' \
    "$tmp/bin/$1" "$file" &
  root=$!
  pids+=("$root")
  while [ ! -s "$file" ]; do sleep 0.05; done
  child="$(cat "$file")"
  pids+=("$child")
  [ "${2:-}" != record ] || echo "{\"pid\": $child}" > "$CLAUDE_CONFIG_DIR/sessions/$child.json"
}

alive() { [ -r "/proc/$1/stat" ] && [ "$(sed 's/.*) //; s/ .*//' "/proc/$1/stat")" != Z ]; }

fails=0
ok() { echo "ok   $1"; }
fail() { echo "FAIL $1"; fails=$((fails + 1)); }

# 1. Two panes with a Claude each, a pane running something else, and a Claude in another tab.
pane claude record; root_a=$root claude_a=$child
pane claude record; root_b=$root claude_b=$child
pane other; root_c=$root other_c=$child
pane claude record; claude_elsewhere=$child
set +e
out="$("$script" -w 5 "$root_a" "$root_b" "$root_c")"
status=$?
set -e
[ "$status" -eq 0 ] && ok "every Claude in the tab ended: exit 0" || fail "exit $status, want 0"
if [ "$(sort <<< "$out")" = "$(printf 'ended %s\nended %s\n' "$claude_a" "$claude_b" | sort)" ]; then
  ok "reports both Claudes as ended"
else
  fail "output: $out"
fi
! alive "$claude_a" && ! alive "$claude_b" && ok "both Claudes are gone" || fail "a Claude survived"
alive "$other_c" && ok "a program that is not Claude is left alone" || fail "killed a non-Claude"
alive "$root_a" && ok "the panes' shells are left alone" || fail "killed a pane's shell"
alive "$claude_elsewhere" && ok "a Claude in another tab is left alone" || fail "killed a Claude elsewhere"

# 2. A Claude that does not leave: reported as running after the wait, exit 1.
pane stubborn record; root_s=$root stubborn=$child
set +e
out="$("$script" -w 1 "$root_s")"
status=$?
set -e
[ "$status" -eq 1 ] && [ "$out" = "running $stubborn" ] && ok "a Claude that stays is reported: exit 1" ||
  fail "stubborn: exit $status, output: $out"

# 3. No Claude in the tab: nothing to do.
set +e
out="$("$script" -w 1 "$root_c")"
status=$?
set -e
[ "$status" -eq 0 ] && [ -z "$out" ] && ok "a tab with no Claude: exit 0, silent" || fail "no Claude: exit $status, output: $out"

# 4. Bad arguments.
for args in "" "-w" "-w x 12" "abc" "-w 1 0"; do
  set +e
  # shellcheck disable=SC2086 # split on purpose
  "$script" $args > /dev/null 2>&1
  status=$?
  set -e
  [ "$status" -eq 2 ] && ok "bad arguments '$args': exit 2" || fail "bad arguments '$args': exit $status"
done

[ "$fails" -eq 0 ] && echo "all passed" || echo "$fails failed"
[ "$fails" -eq 0 ]
