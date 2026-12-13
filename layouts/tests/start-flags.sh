#!/usr/bin/env bash
# Tests start_flags (lib.sh): the flags a new Claude starts with, in a relay, a child task or a
# new tab. No Zellij needed: fake "Claude" processes carry the Zellij variables in their
# environment and a record in a throwaway CLAUDE_CONFIG_DIR, which is all claude_panes reads.
#
# Usage: layouts/tests/start-flags.sh   (exit 0 when every case passes)
set -euo pipefail

tmp="$(mktemp -d)"
pids=()
cleanup() {
  [ ${#pids[@]} -eq 0 ] || kill "${pids[@]}" 2> /dev/null || true
  rm -rf "$tmp"
}
trap cleanup EXIT

export CLAUDE_CONFIG_DIR="$tmp/claude"
mkdir -p "$CLAUDE_CONFIG_DIR/sessions"
unset ZJ_CLAUDE_FLAGS ZJ_CLAUDE_NEW_FLAGS
# shellcheck source=SCRIPTDIR/../lib.sh
. "$(dirname "$(realpath "$0")")/../lib.sh"

printf '#!/usr/bin/env bash\nsleep 300\n' > "$tmp/claude-stub"
session=test-session

# A fake Claude in a pane: its arguments, and whether its record carries a Remote Control
# bridge (as /remote-control leaves it). Prints nothing; the pane number is the first argument.
fake_claude() {
  local pane="$1" bridge="$2" pid
  shift 2
  env -i PATH="$PATH" ZELLIJ_SESSION_ID="$session" ZELLIJ_PANE_ID="$pane" \
    bash "$tmp/claude-stub" "$@" &
  pid=$!
  pids+=("$pid")
  jq -n --argjson pid "$pid" --arg bridge "$bridge" \
    '{pid: $pid, sessionId: "s-\($pid)", name: "old"} +
     (if $bridge == "" then {} else {bridgeSessionId: $bridge} end)' \
    > "$CLAUDE_CONFIG_DIR/sessions/$pid.json"
}

fails=0
# check <case> <expected words...> -- <start_flags arguments...>
check() {
  local label="$1" out
  shift
  local -a want=() got=()
  while [ "$1" != -- ]; do want+=("$1"); shift; done
  shift
  out="$(start_flags "$@")"
  eval "got=($out)"
  if [ "${want[*]-}" = "${got[*]-}" ] && [ ${#want[@]} -eq ${#got[@]} ]; then
    echo "ok   $label"
  else
    echo "FAIL $label"
    echo "     want: $(printf '[%s] ' "${want[@]}")"
    echo "     got:  $(printf '[%s] ' "${got[@]}")"
    fails=$((fails + 1))
  fi
}

fake_claude 11 session_abc --dangerously-skip-permissions --model 'opus[1m]' -n 'x: old'
fake_claude 12 "" --dangerously-skip-permissions --model sonnet -n 'x: parent'
fake_claude 13 "" --dangerously-skip-permissions --remote-control 'x: old name' -n 'x: old name'
sleep 0.2

# The bug of 2026-12-13: the zj-task wrapper set the flags for new tabs, and that turned off
# what a relay carries over, Remote Control included.
export ZJ_CLAUDE_NEW_FLAGS=--dangerously-skip-permissions
check "relay from a Claude with /remote-control on: flags and Remote Control carry over" \
  --dangerously-skip-permissions --model 'opus[1m]' --remote-control 'x: new' -- \
  "$session" 11 'x: new'
check "relay from a Claude started with --remote-control: the new name replaces the old" \
  --dangerously-skip-permissions --remote-control 'x: new' -- "$session" 13 'x: new'
check "child of a Claude without Remote Control: its flags, no Remote Control" \
  --dangerously-skip-permissions --model sonnet -- "$session" 12 'x: child'
check "new tab: ZJ_CLAUDE_NEW_FLAGS" --dangerously-skip-permissions -- "$session" "" 'x: tab'
check "relay from a pane with no Claude: ZJ_CLAUDE_NEW_FLAGS" \
  --dangerously-skip-permissions -- "$session" 99 'x: new'
check "a pane of another session does not count" \
  --dangerously-skip-permissions -- other-session 11 'x: new'
ZJ_CLAUDE_FLAGS="--model haiku" check "ZJ_CLAUDE_FLAGS set: exactly those, nothing carried" \
  --model haiku -- "$session" 11 'x: new'
unset ZJ_CLAUDE_NEW_FLAGS
check "new tab, no ZJ_CLAUDE_NEW_FLAGS: no flags" -- "$session" "" 'x: tab'

[ "$fails" -eq 0 ] || { echo "$fails failed"; exit 1; }
echo "all passed"
