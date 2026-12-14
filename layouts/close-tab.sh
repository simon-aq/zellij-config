#!/usr/bin/env bash
# Ends every Claude Code running in some panes the way /exit does, and waits until they are
# gone, so their tab can be closed without losing what they were doing: each Claude runs its
# SessionEnd hooks first (in this setup mneme-park-on-exit.sh parks its work card, in a process
# of its own that outlives the pane). The top bar runs this when a tab is closed from it, then
# closes the tab itself.
#
# Claude Code takes SIGTERM like /exit: it runs its SessionEnd hooks (reason "other") and leaves
# within a second (checked 2026-12-14). A Claude is any process under one of the panes that has
# a record in $CLAUDE_CONFIG_DIR/sessions/<pid>.json; Claudes started after this one looked
# (the park hook's own headless Claude) are not waited for.
#
# Usage: layouts/close-tab.sh [-w seconds] <pid>...
#   <pid>  the process each pane runs (Zellij's pane pid); its descendants are searched
#   -w     how long to wait for them, default 30
# Prints a line per Claude found ("ended <pid>" or "running <pid>"). Exit status 0 when none is
# left, 1 when some are still running after the wait, 2 on bad arguments.
set -euo pipefail

claude_dir="${CLAUDE_CONFIG_DIR:-$HOME/.claude}"
wait_secs=30
if [ "${1:-}" = -w ]; then
  wait_secs="${2:-}"
  shift 2 || true
fi
if ! [[ "$wait_secs" =~ ^[0-9]+$ ]] || [ $# -eq 0 ]; then
  echo "usage: ${0##*/} [-w seconds] <pid>..." >&2
  exit 2
fi
for root in "$@"; do
  [[ "$root" =~ ^[1-9][0-9]*$ ]] || { echo "${0##*/}: not a pid: $root" >&2; exit 2; }
done

# Every process under the given ones, the given ones included.
descendants() {
  ps -e -o pid= -o ppid= | awk -v roots="$*" '
    BEGIN { n = split(roots, r, " "); for (i = 1; i <= n; i++) under[r[i]] = 1 }
    { parent[$1] = $2 }
    END {
      for (pid in parent) {
        p = pid
        for (depth = 0; p > 1 && depth < 64; depth++) {
          if (p in under) { print pid; break }
          p = parent[p]
        }
      }
    }'
}

claudes=()
while read -r pid; do
  [ -f "$claude_dir/sessions/$pid.json" ] && claudes+=("$pid")
done < <(descendants "$@")
[ ${#claudes[@]} -gt 0 ] || exit 0

kill -TERM "${claudes[@]}" 2> /dev/null || true

# Running: there, and not a zombie (one that left but whose parent has not collected it yet).
running() { [ -r "/proc/$1/stat" ] && [ "$(sed 's/.*) //; s/ .*//' "/proc/$1/stat" 2> /dev/null)" != Z ]; }
alive() { local pid; for pid in "${claudes[@]}"; do running "$pid" && return 0; done; return 1; }
deadline=$((SECONDS + wait_secs))
while alive && [ "$SECONDS" -lt "$deadline" ]; do sleep 0.2; done

left=0
for pid in "${claudes[@]}"; do
  if running "$pid"; then
    echo "running $pid"
    left=1
  else
    echo "ended $pid"
  fi
done
exit "$left"
