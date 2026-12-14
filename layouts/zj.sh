#!/usr/bin/env bash
# zellij, with any server it starts in a systemd scope of its own (server_scope in lib.sh)
# instead of the terminal's: under tmux that would be the pane's capped tmux-spawn scope, shared
# by every session started from that pane. Commands that never start a server (action,
# list-sessions, kill-session, ...) run as they are, with no scope.
#
# Usage: layouts/zj.sh [zellij arguments]   (none: attach to session "main", creating it)
# Environment: ZELLIJ_BIN (zellij binary), ZJ_SERVER_MEMORY_MAX, ZJ_SERVER_SWAP_MAX (lib.sh)
set -euo pipefail

# shellcheck source=SCRIPTDIR/lib.sh
. "$(dirname "$(realpath "$0")")/lib.sh"

[ $# -gt 0 ] || set -- attach --create main

# The first word that is neither an option nor an option's value is the subcommand. With none
# (`zellij`, `zellij -s name`, `zellij --layout file`) or with attach, a server may start.
args=("$@") sub=""
for ((i = 0; i < ${#args[@]}; i++)); do
  case "${args[i]}" in
    -s | --session | -l | --layout | -n | --new-session-with-layout | -c | --config | \
      --config-dir | --data-dir | --max-panes) i=$((i + 1)) ;;
    -*) ;;
    *) sub="${args[i]}"; break ;;
  esac
done

case "$sub" in
  "" | attach | a)
    server_scope "$*"
    exec "${server_scope[@]}" "$zellij" "$@" ;;
  *) exec "$zellij" "$@" ;;
esac
