#!/usr/bin/env bash
# One task, one fresh Claude Code session in its own tab (or, with -r, in place of a pane: a
# relay in the same tab): opens a new tab in a running Zellij
# session, with the same frame as the others (sidebar, bar), running `claude -n "<name>"` and
# an optional first message. A task already open is never opened twice: if a Claude in the
# session already has that name, or runs the given conversation, its tab is shown instead.
#
# The name reads `project: topic` (`core: tab bar`): the tab shows the topic, the sidebar
# groups by session.
#
# Usage: layouts/task.sh [-s session] [-C folder] [-m message-file] [-o conversation-id]
#                        [-r pane] name
#   -s  session to open the tab in (default: the session this runs in)
#   -C  folder the Claude starts in (default: the current folder)
#   -m  file whose text is the first message (it must start with plain text, not < or [)
#   -o  a conversation id: if it runs in a tab of the session, that tab is shown instead
#   -r  a terminal pane's number (as in ZELLIJ_PANE_ID): a relay. The new Claude takes that
#       pane's place in the same tab, which keeps its name and position, and the pane is closed
#       with whatever ran in it. Its Claude's flags (permission mode, model) carry over, unless
#       ZJ_CLAUDE_FLAGS is set. The person sees the same tab with a fresh conversation.
# Environment: ZELLIJ_BIN, ZJ_LAYOUT_DIRS (see lib.sh), ZJ_CLAUDE_FLAGS (flags for every new
#              Claude, e.g. --dangerously-skip-permissions), ZJ_CLAUDE (the claude command)
set -euo pipefail

# shellcheck source=SCRIPTDIR/lib.sh
. "$(dirname "$(realpath "$0")")/lib.sh"
die() { echo "task: $*" >&2; exit 2; }

session="" folder="$PWD" message="" open_id="" replace=""
while getopts "s:C:m:o:r:" opt; do
  case "$opt" in
    s) session="$OPTARG" ;;
    C) folder="$OPTARG" ;;
    m) message="$OPTARG" ;;
    o) open_id="$OPTARG" ;;
    r) replace="${OPTARG#terminal_}" ;;
    *) die "usage: task.sh [-s session] [-C folder] [-m message-file] [-o conversation-id] [-r pane] name" ;;
  esac
done
shift $((OPTIND - 1))
name="${1:-}"
[ -n "$name" ] || die "give the task a name, like 'core: tab bar'"
session="${session:-$(current_session)}"
[ -n "$session" ] || die "name a session with -s, or run this inside one"
session_exists "$session" || die "no running session named $session"
session_id="$(id_of_name "$session")"
[ -d "$folder" ] || die "no folder $folder"
folder="$(realpath "$folder")"
[ -z "$message" ] || [ -r "$message" ] || die "cannot read $message"
[ -z "$replace" ] || [[ "$replace" =~ ^[0-9]+$ ]] || die "-r takes a terminal pane's number"
export ZELLIJ_SESSION_NAME="$session"

# Already open? Show its tab. In a relay the pane being replaced does not count: it is often
# the very conversation the new Claude continues.
while IFS=$'\t' read -r pane pid; do
  [ -n "$pane" ] || continue
  [ "$pane" != "$replace" ] || continue
  if [ "$(claude_field "$pid" name)" = "$name" ] ||
    { [ -n "$open_id" ] && [ "$(claude_field "$pid" sessionId)" = "$open_id" ]; }; then
    position="$("$zellij" -s "$session" action list-panes -a -j |
      jq -r --argjson p "$pane" '.[] | select((.is_plugin | not) and .id == $p) | .tab_position')"
    tab="$("$zellij" -s "$session" action list-tabs -j |
      jq -r --argjson t "$position" '.[] | select(.position == $t) | .name')"
    "$zellij" -s "$session" action go-to-tab "$((position + 1))"
    echo "task: already open in tab $tab ($(claude_field "$pid" name)): shown"
    exit 0
  fi
done < <(claude_panes "$session_id")

flags="${ZJ_CLAUDE_FLAGS:-}"
if [ -n "$replace" ] && [ -z "${ZJ_CLAUDE_FLAGS+set}" ]; then
  pid="$(claude_panes "$session_id" | awk -F'\t' -v p="$replace" '$1 == p { print $2; exit }')"
  [ -z "$pid" ] || flags="$(claude_flags "$pid" noname)"
fi
flags="${flags% }"

# The command keeps the message in its file, read when the pane starts: no quoting of the text.
command="${ZJ_CLAUDE:-claude} ${flags}${flags:+ }-n $(printf '%q' "$name")"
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
echo "task: opened tab $topic in $session ($folder)"
