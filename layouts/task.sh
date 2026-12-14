#!/usr/bin/env bash
# One task, one fresh Claude Code session in its own tab (or, with -r, in place of a pane: a
# relay in the same tab; with -p, as a hidden floating pane in another pane's tab: a child task):
# opens a new tab in a running Zellij session, with the same frame as the others (sidebar, bar),
# running `claude -n "<name>"` and an optional first message. A task already open is never
# opened twice: if a Claude in the session already has that name, or runs the given conversation,
# its tab is shown instead.
#
# The name reads `project: topic` (`core: tab bar`): the tab shows the topic, the sidebar
# groups by session.
#
# A new Claude opens only when the machine has room for it (room_for_claude in lib.sh: memory,
# stalls, CPU load, disk), counting the Claudes opened in the last ten minutes as still growing.
# Without room nothing opens: it says what is short and exits with 3. A relay needs no room, as
# it takes the place of the Claude it replaces. Each new Claude runs in its own systemd scope,
# with a memory ceiling (ZJ_CLAUDE_MEMORY_MAX, default 4G; swap ZJ_CLAUDE_SWAP_MAX, 512M): when
# what it runs takes too much, the kernel kills inside that scope and the Claudes beside it keep
# their memory. Without the scope all of them share the Zellij server's cgroup.
#
# Usage: layouts/task.sh [-s session] [-C folder] [-m message-file] [-o conversation-id]
#                        [-r pane | -p pane] name
#        layouts/task.sh -R [-C folder]      how many more Claudes fit now; exits 3 when none
#        layouts/task.sh -k pane [-s session] close a child task that is done
#   -s  session to open the tab in (default: the session this runs in)
#   -C  folder the Claude starts in (default: the current folder)
#   -m  file whose text is the first message (it must start with plain text, not < or [)
#   -o  a conversation id: if it runs in a tab of the session, that tab is shown instead
#   -r  a terminal pane's number (as in ZELLIJ_PANE_ID): a relay. The new Claude takes that
#       pane's place in the same tab, which keeps its name and position, and the pane is closed
#       with whatever ran in it. Its Claude's flags (permission mode, model) carry over, and so
#       does Remote Control (under the new name, even when it was turned on with /remote-control),
#       unless ZJ_CLAUDE_FLAGS is set (see start_flags in lib.sh). The person sees the same tab
#       with a fresh conversation.
#   -p  a terminal pane's number: a child task. The new Claude runs as a floating pane in that
#       pane's tab, hidden, with focus left where it was: it works in parallel while the person
#       stays on the parent. It is recorded as that pane's child (see children_dir in lib.sh),
#       which is how the bar and the sidebar find it. Flags carry over from the parent's Claude,
#       as in a relay.
#   -k  a child task's pane number: close it. Whoever opened it closes it once it has acted on
#       the child's last report and nothing waits on the child any more; children nobody closes
#       pile up and keep their memory. Only a pane recorded as a child is closed, and not while
#       it works or waits for an answer (exit 4). Its Claude ends the way /exit ends it, so its
#       SessionEnd hooks park its work card first; claude --resume reopens it.
# Environment: ZELLIJ_BIN, ZJ_LAYOUT_DIRS (see lib.sh), ZJ_CLAUDE_NEW_FLAGS (flags for a Claude
#              with no pane to take them from: a new tab, e.g. --dangerously-skip-permissions),
#              ZJ_CLAUDE_FLAGS (flags for every new Claude: a relay or a child then carries
#              nothing over, Remote Control included), ZJ_CLAUDE (the claude command),
#              ZJ_TASK_FORCE=1 (open without room: Simón's call, never an agent's)
set -euo pipefail

# shellcheck source=SCRIPTDIR/lib.sh
. "$(dirname "$(realpath "$0")")/lib.sh"
die() { echo "task: $*" >&2; exit 2; }

session="" folder="$PWD" message="" open_id="" replace="" parent="" room_only="" close=""
while getopts "s:C:m:o:r:p:Rk:" opt; do
  case "$opt" in
    s) session="$OPTARG" ;;
    C) folder="$OPTARG" ;;
    m) message="$OPTARG" ;;
    o) open_id="$OPTARG" ;;
    r) replace="${OPTARG#terminal_}" ;;
    p) parent="${OPTARG#terminal_}" ;;
    R) room_only=1 ;;
    k) close="${OPTARG#terminal_}" ;;
    *) die "usage: task.sh [-s session] [-C folder] [-m message-file] [-o conversation-id] [-r pane | -p pane] name" ;;
  esac
done
shift $((OPTIND - 1))
if [ -n "$room_only" ]; then
  room_for_claude "$folder" || exit 3
  exit 0
fi
if [ -n "$close" ]; then
  [[ "$close" =~ ^[0-9]+$ ]] || die "-k takes a terminal pane's number"
  session="${session:-$(current_session)}"
  [ -n "$session" ] || die "name a session with -s, or run this inside one"
  session_exists "$session" || die "no running session named $session"
  session_id="$(id_of_name "$session")"
  [ -n "$session_id" ] || die "cannot find the id of session $session yet: try again in a second"
  record="$children_dir/$session_id/$close.json"
  # Never a tab's own Claude, nor a pane zj-task did not open as a child.
  [ -f "$record" ] || die "pane $close is not a child task in $session"
  child="$(jq -r '.name // "child"' "$record")"
  status="$("$zellij" -s "$session" action list-panes -a -j |
    jq -r --argjson p "$close" \
      '.[] | select((.is_plugin | not) and .id == $p) | .attention.status // "none"')"
  if [ -z "$status" ]; then
    rm -f "$record"
    echo "task: $child (pane $close) was already closed"
    exit 0
  fi
  pids=()
  while IFS=$'\t' read -r pane pid; do
    [ "$pane" = "$close" ] && pids+=("$pid")
  done < <(claude_panes "$session_id")
  # Zellij keeps the last status a pane reported: a Claude killed while it worked (the OOM
  # killer, 2026-12-14) leaves "Working" on a pane that holds only a shell. Only a live Claude
  # can still be working or waiting.
  case "$status" in
    Working | NeedsYou)
      if [ ${#pids[@]} -gt 0 ]; then
        echo "task: $child (pane $close) is $([ "$status" = Working ] && echo still working ||
          echo waiting for an answer): close it once it has reported" >&2
        exit 4
      fi ;;
  esac
  conversation=""
  if [ ${#pids[@]} -gt 0 ]; then
    conversation="$(claude_field "${pids[0]}" sessionId)"
    "$(dirname "$(realpath "$0")")/close-tab.sh" "${pids[@]}" > /dev/null ||
      die "the Claude in pane $close did not end within 30 seconds; the pane stays open"
  fi
  "$zellij" -s "$session" action close-pane -p "terminal_$close" > /dev/null
  rm -f "$record"
  echo "task: closed $child (pane $close)${conversation:+; claude --resume $conversation reopens it}"
  exit 0
fi
name="${1:-}"
[ -n "$name" ] || die "give the task a name, like 'core: tab bar'"
session="${session:-$(current_session)}"
[ -n "$session" ] || die "name a session with -s, or run this inside one"
session_exists "$session" || die "no running session named $session"
session_id="$(id_of_name "$session")"
# Zellij writes a new session's metadata a moment after it starts; without the id the child's
# record would land outside every session's folder.
[ -n "$session_id" ] || die "cannot find the id of session $session yet: try again in a second"
[ -d "$folder" ] || die "no folder $folder"
folder="$(realpath "$folder")"
[ -z "$message" ] || [ -r "$message" ] || die "cannot read $message"
[ -z "$replace" ] || [[ "$replace" =~ ^[0-9]+$ ]] || die "-r takes a terminal pane's number"
[ -z "$parent" ] || [[ "$parent" =~ ^[0-9]+$ ]] || die "-p takes a terminal pane's number"
[ -z "$replace" ] || [ -z "$parent" ] || die "-r and -p do not go together"
export ZELLIJ_SESSION_NAME="$session"

# Already open? Show its tab, and the pane itself when it floats (a child task). In a relay the
# pane being replaced does not count: it is often the very conversation the new Claude continues.
while IFS=$'\t' read -r pane pid; do
  [ -n "$pane" ] || continue
  [ "$pane" != "$replace" ] || continue
  if [ "$(claude_field "$pid" name)" = "$name" ] ||
    { [ -n "$open_id" ] && [ "$(claude_field "$pid" sessionId)" = "$open_id" ]; }; then
    read -r position tab_id floating < <("$zellij" -s "$session" action list-panes -a -j |
      jq -r --argjson p "$pane" \
        '.[] | select((.is_plugin | not) and .id == $p) | "\(.tab_position) \(.tab_id) \(.is_floating)"')
    tab="$("$zellij" -s "$session" action list-tabs -j |
      jq -r --argjson t "$position" '.[] | select(.position == $t) | .name')"
    "$zellij" -s "$session" action go-to-tab "$((position + 1))"
    if [ "$floating" = true ]; then
      "$zellij" -s "$session" action show-floating-panes -t "$tab_id" > /dev/null || true
      "$zellij" -s "$session" action focus-pane-id "terminal_$pane" > /dev/null || true
    fi
    echo "task: already open in tab $tab ($(claude_field "$pid" name)): shown"
    exit 0
  fi
done < <(claude_panes "$session_id")

if [ -z "$replace" ] && [ -z "${ZJ_TASK_FORCE:-}" ]; then
  room="$(room_for_claude "$folder")" || {
    echo "task: no room for another Claude now: ${room#room for 0 more Claude(s): }." >&2
    echo "task: wait until a Claude finishes, or close one, and try again (task.sh -R tells when)." >&2
    echo "task: ZJ_TASK_FORCE=1 opens it anyway: that is Simón's call; an agent asks him first." >&2
    exit 3
  }
fi

flags="$(start_flags "$session_id" "${replace:-$parent}" "$name")"
flags="${flags% }"

# Its own scope (see the top), when the user's systemd can make one.
scope=""
if systemd-run --user --scope --quiet --collect true > /dev/null 2>&1; then
  scope="systemd-run --user --scope --quiet --collect --description=$(printf '%q' "claude: $name")"
  scope+=" -p MemoryMax=${ZJ_CLAUDE_MEMORY_MAX:-4G} -p MemorySwapMax=${ZJ_CLAUDE_SWAP_MAX:-512M}"
  # Without this systemd stops the whole scope, the Claude too, when the kernel kills one process.
  scope+=" -p OOMPolicy=continue -- "
fi

# The command keeps the message in its file, read when the pane starts: no quoting of the text.
command="${scope}${ZJ_CLAUDE:-claude} ${flags}${flags:+ }-n $(printf '%q' "$name")"
[ -z "$message" ] || command+=" \"\$(cat $(printf '%q' "$(realpath "$message")"))\""
command+="; exec bash"
topic="${name#*: }"

if [ -n "$replace" ]; then
  [ -n "$(tab_of_pane "$session" "$replace")" ] || die "no terminal pane $replace in $session"
  # Said before the switch: when this runs inside the replaced pane, closing it ends this too.
  echo "task: $topic continues in pane $replace, same tab ($folder)"
  "$zellij" -s "$session" action new-pane --in-place --close-replaced-pane \
    --pane-id "terminal_$replace" --cwd "$folder" -- bash -ic "$command" > /dev/null
  exit 0
fi

if [ -n "$parent" ]; then
  read -r tab_id position < <("$zellij" -s "$session" action list-panes -a -j |
    jq -r --argjson p "$parent" \
      '.[] | select((.is_plugin | not) and .id == $p) | "\(.tab_id) \(.tab_position)"')
  [ -n "${tab_id:-}" ] || die "no terminal pane $parent in $session"
  tab="$("$zellij" -s "$session" action list-tabs -j |
    jq -r --argjson t "$position" '.[] | select(.position == $t) | .name')"
  visible=false
  ! "$zellij" -s "$session" action are-floating-panes-visible -t "$tab_id" > /dev/null 2>&1 ||
    visible=true
  # Clear of the sidebar (36 columns) and the bar (3 rows) on a wide screen.
  pane="$("$zellij" -s "$session" action new-pane --floating --no-focus --tab-id "$tab_id" \
    -x 20% -y 8% --width 78% --height 88% --cwd "$folder" -n "$topic" -- bash -ic "$command")"
  pane="${pane#terminal_}"
  [[ "$pane" =~ ^[0-9]+$ ]] || die "zellij did not say which pane it opened"
  # --no-focus leaves floating panes hidden in Zellij 0.46; should a version show them, hide
  # them again, unless the person had them on screen already.
  [ "$visible" = true ] ||
    "$zellij" -s "$session" action hide-floating-panes -t "$tab_id" > /dev/null || true

  # The record: one file per child, named after its pane, in a folder named after the session's
  # id (it survives a rename). Records of panes that are gone are dropped here.
  dir="$children_dir/$session_id"
  mkdir -p "$dir"
  live="$("$zellij" -s "$session" action list-panes -a -j | jq -r '.[] | select(.is_plugin | not) | .id')"
  for record in "$dir"/*.json; do
    [ -f "$record" ] || continue
    grep -qxF "$(basename "$record" .json)" <<< "$live" || rm -f "$record"
  done
  jq -n --argjson pane "$pane" --arg name "$name" --argjson parent "$parent" \
    --argjson tab "$tab_id" --arg folder "$folder" --arg card "$open_id" \
    '{pane: $pane, name: $name, parent_pane: $parent, parent_tab_id: $tab, folder: $folder,
      card: (if $card == "" then null else $card end), opened: (now | todate)}' \
    > "$dir/.$pane.json"
  mv "$dir/.$pane.json" "$dir/$pane.json"
  record_launch
  echo "task: $topic runs as a hidden floating pane $pane in tab $tab, child of pane $parent ($folder)"
  echo "task: once you have acted on its last report and nothing waits on it, close it: task.sh -k $pane (zj-task --close $pane)"
  exit 0
fi

layout="$(layout_of "$session")"
[ -f "$layout" ] || die "no layout for $session: set ZJ_LAYOUT_DIRS"

tab_kdl="$(mktemp)" new_layout="$(mktemp --suffix .kdl)"
trap 'rm -f "$tab_kdl" "$new_layout"' EXIT
printf '    tab name=%s focus=true {\n        pane command="bash" cwd=%s {\n' \
  "$(kdl "$topic")" "$(kdl "$folder")" > "$tab_kdl"
printf '            args "-ic" %s\n        }\n    }\n' "$(kdl "$command")" >> "$tab_kdl"
layout_with_tabs "$layout" "$tab_kdl" > "$new_layout" ||
  die "could not read the layout block in $layout"
"$zellij" -s "$session" action new-tab --layout "$new_layout" > /dev/null
record_launch
echo "task: opened tab $topic in $session ($folder)"
