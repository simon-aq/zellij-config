#!/usr/bin/env bash
# Rebuild a running Zellij session from its layout file, and bring back every Claude Code
# conversation that runs in it, each in its tab. This is what plugins/reload.sh cannot do:
# where panes sit (the bar's height, the sidebar's width) is fixed when a session starts.
#
# In order:
#   1. Reads the session's tabs, and which Claude Code conversation runs in each pane: Claude
#      records its conversation id, status and folder in ~/.claude/sessions/<pid>.json, and
#      the process carries its pane in ZELLIJ_PANE_ID.
#   2. Writes a new layout: the layout file with its tabs replaced by the running ones. Each
#      Claude pane resumes its conversation, from its folder, with the flags it started with.
#   3. Waits until every Claude in the session is idle, then ends each one with SIGTERM, the
#      same clean exit as /exit (SessionEnd hooks run). A conversation is never open twice.
#   4. Starts the new session in the background, moves this terminal to it, closes the old
#      session and gives the new one the old name.
#
# Run it from inside the session: it detaches itself, so the Claude that started it can finish
# its turn first. Progress goes to ~/.cache/zellij-config/relayout.log.
# Not seen as busy: a Claude whose own background agents still run. Wait until they are done.
#
# Usage: layouts/relayout.sh [--dry-run] [session [layout]]
#   session    default: the session this runs in
#   layout     default: <session>.kdl in $ZJ_LAYOUT_DIRS (colon-separated folders),
#              else in ~/.config/zellij/layouts
#   --dry-run  print the new layout and the plan; change nothing
# Environment: ZELLIJ_BIN (zellij binary), RELAYOUT_WAIT (seconds to wait for idle, 900),
#              RELAYOUT_CLAUDE (command that resumes a conversation, claude)
set -euo pipefail

# shellcheck source=SCRIPTDIR/lib.sh
. "$(dirname "$(realpath "$0")")/lib.sh"
claude_cmd="${RELAYOUT_CLAUDE:-claude}"
log="$log_dir/relayout.log"
wait_secs="${RELAYOUT_WAIT:-900}"

die() { echo "relayout: $*" >&2; exit 2; }
say() { echo "$(date '+%F %T') $*"; }

dry=0 detached=0
if [ "${1:-}" = "--dry-run" ]; then dry=1; shift; fi
# Internal: the detached copy. An argument, not a variable: a variable would be inherited by
# the new session's panes, and a relayout started from one of them would never detach.
if [ "${1:-}" = "--detached" ]; then detached=1; shift; fi
session="${1:-$(current_session)}"
[ -n "$session" ] || die "name a session, or run this inside one"
session_exists "$session" || die "no running session named $session"
layout="${2:-$(layout_of "$session")}"
[ -f "$layout" ] || die "no layout for $session: give its path, or set ZJ_LAYOUT_DIRS"
layout="$(realpath "$layout")"

# Detach, so the Claude that ran this can end its turn before it is asked to exit.
if [ "$dry" = 0 ] && [ "$detached" = 0 ]; then
  mkdir -p "$log_dir"
  setsid -f nohup "$(realpath "$0")" --detached "$session" "$layout" >> "$log" 2>&1 < /dev/null
  echo "relayout: $session will be rebuilt from $layout once its Claude sessions are idle"
  echo "relayout: log in $log"
  exit 0
fi

session_id="$(id_of_name "$session")"
[ -n "$session_id" ] || die "cannot find the id of session $session in $info_root"
# Zellij sends an action to the session named in the environment; this process may carry a
# name from before a rename, so the current one is set.
export ZELLIJ_SESSION_NAME="$session"

panes_json="$("$zellij" -s "$session" action list-panes -a -j)"
tabs_json="$("$zellij" -s "$session" action list-tabs -j)"
declare -A pid_of=()
while IFS=$'\t' read -r pane pid; do
  [ -n "$pane" ] && pid_of[$pane]=$pid
done < <(claude_panes "$session_id")

# The new tabs, in order, with the conversation each Claude pane resumes.
tabs_kdl="$(mktemp)"
trap 'rm -f "$tabs_kdl"' EXIT
pids=()
while IFS=$'\t' read -r position name active; do
  printf '    tab name=%s%s {\n' "$(kdl "$name")" "$([ "$active" = true ] && echo ' focus=true')"
  while IFS=$'\t' read -r id cwd floating; do
    if [ "$floating" = true ]; then say "skip floating pane $id in tab $name" >&2; continue; fi
    pid="${pid_of[$id]:-}"
    if [ -n "$pid" ]; then
      conversation="$(claude_field "$pid" sessionId)"
      folder="$(claude_field "$pid" cwd)"
      command="$claude_cmd $(claude_flags "$pid")--resume $conversation; exec bash"
      printf '        pane command="bash" cwd=%s {\n            args "-ic" %s\n        }\n' \
        "$(kdl "$folder")" "$(kdl "$command")"
      pids+=("$pid")
      say "tab $name: resumes $conversation ($folder) — by hand: cd $folder && $command" >&2
    else
      printf '        pane cwd=%s\n' "$(kdl "$cwd")"
    fi
  done < <(jq -r --argjson t "$position" '.[] | select(.tab_position == $t and (.is_plugin | not)
      and (.exited | not)) | [.id, (.pane_cwd // env.HOME), .is_floating] | @tsv' <<< "$panes_json")
  printf '    }\n'
done < <(jq -r 'sort_by(.position)[] | [.position, .name, .active] | @tsv' <<< "$tabs_json") \
  > "$tabs_kdl"

# The layout file with its own tabs replaced by these.
new_layout="$log_dir/$session.relayout.kdl"
mkdir -p "$log_dir"
layout_with_tabs "$layout" "$tabs_kdl" > "$new_layout" ||
  die "could not read the layout block in $layout"

# A name never used before: a Zellij session once named like the target ignores the switch.
next="$session-relayout-$(date +%s)"

if [ "$dry" = 1 ]; then
  cat "$new_layout"
  echo "--- would end ${#pids[@]} Claude session(s) once idle, start $next, switch to it," \
    "close $session and rename $next to $session"
  exit 0
fi

say "relayout of $session from $layout: ${#pids[@]} Claude session(s)"
deadline=$((SECONDS + wait_secs))
for pid in "${pids[@]}"; do
  while [ -d "/proc/$pid" ] && [ "$(claude_field "$pid" status)" != idle ]; do
    if [ $SECONDS -ge $deadline ]; then
      say "gave up: Claude $pid still busy after ${wait_secs}s; nothing was changed"
      exit 1
    fi
    sleep 2
  done
done
for pid in "${pids[@]}"; do
  kill -TERM "$pid" 2> /dev/null || continue
  for _ in $(seq 30); do [ -d "/proc/$pid" ] || break; sleep 1; done
  if [ -d "/proc/$pid" ]; then
    say "Claude $pid did not exit in 30s: killed"
    kill -KILL "$pid" 2> /dev/null || true
  fi
done
say "Claude sessions ended"

# The new server gets a scope of its own (server_scope in lib.sh), not this script's.
server_scope "$session"
(cd "$HOME" && env -u ZELLIJ -u ZELLIJ_SESSION_NAME -u ZELLIJ_SESSION_ID -u ZELLIJ_PANE_ID \
  "${server_scope[@]}" "$zellij" --layout "$new_layout" attach --create-background "$next")
for _ in $(seq 20); do
  session_exists "$next" && break
  sleep 0.5
done
say "started $next"

clients() {
  "$zellij" -s "$1" action list-clients 2> /dev/null | tail -n +2 | grep -c . || true
}
# A session nobody is attached to has no terminal to move: it is simply replaced.
attached="$(clients "$session")"
if [ "${ZELLIJ_SESSION_ID:-}" = "$session_id" ]; then
  "$zellij" action switch-session "$next"
  for _ in $(seq 20); do [ "$(clients "$next")" -gt 0 ] && break; sleep 0.5; done
fi
if [ "$attached" -gt 0 ] && [ "$(clients "$next")" -eq 0 ]; then
  say "no terminal moved to $next: click $next under spaces in the sidebar (or" \
    "'zellij action switch-session $next'), then close $session and rename $next to $session"
  exit 1
fi
[ "$(clients "$session")" -eq 0 ] || say "another terminal was still on $session: it closes now"
"$zellij" kill-session "$session" > /dev/null 2>&1 || true
"$zellij" delete-session "$session" --force > /dev/null 2>&1 || true
sleep 1
"$zellij" -s "$next" action rename-session "$session"
say "done: $session rebuilt from $layout"
