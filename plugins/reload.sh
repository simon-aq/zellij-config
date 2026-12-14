#!/usr/bin/env bash
# The `source` of this setup: rebuild the plugins and reload them in every running Zellij
# session, in place, in every tab. Nothing is closed and no session is restarted.
#
# Zellij reloads a running plugin only when it is named with the same configuration it was
# started with, so each instance's configuration is read back from the session's layout.
# Changes to config.kdl need nothing: Zellij watches that file. What this cannot change is
# where the panes sit (the layout itself): that needs a new session.
#
# Usage: plugins/reload.sh [--no-build] [session...]   (default: every running session)
#        ZELLIJ_BIN=/path/to/zellij to use another binary (not ZELLIJ: Zellij sets that to 0 in every pane)
set -euo pipefail
cd "$(dirname "$0")"
zellij="${ZELLIJ_BIN:-zellij}"
plugins="agents-sidebar|top-bar"

if [ "${1:-}" = "--no-build" ]; then shift; else ./build.sh; fi

# One line per running plugin instance: url <TAB> key=value,key=value
instances() {
  "$zellij" -s "$1" action dump-layout | awk -v want="($plugins)[.]wasm\"" '
    function flush() { print url "\t" conf; inside = 0 }
    /plugin location="file:/ && $0 ~ want {
      match($0, /location="[^"]+"/); url = substr($0, RSTART + 10, RLENGTH - 11); conf = ""
      if ($0 ~ /\{[ \t]*$/) inside = 1; else flush()
      next
    }
    inside && /^[ \t]*\}/ { flush(); next }
    inside && match($0, /[A-Za-z_]+ "[^"]*"/) {
      kv = substr($0, RSTART, RLENGTH); key = kv; sub(/ .*/, "", key)
      value = kv; sub(/^[^ ]+ "/, "", value); sub(/"$/, "", value)
      conf = conf (conf == "" ? "" : ",") key "=" value
    }
  ' | sort -u
}

sessions=("$@")
[ ${#sessions[@]} -gt 0 ] || mapfile -t sessions < <("$zellij" list-sessions --short --no-formatting 2>/dev/null)
for session in "${sessions[@]}"; do
  # Zellij cannot reload a plugin in a session nobody is attached to ("No connected clients,
  # cannot reload plugin"), and the attempt leaves its panes on "Loading" for good (seen
  # 2026-12-14). Such a session gets the new build when it is next started. A client's line
  # starts with its id and pane; the command after them may run over several lines.
  if ! "$zellij" -s "$session" action list-clients 2> /dev/null |
    awk '$1 ~ /^[0-9]+$/ && $2 ~ /^(terminal|plugin)_[0-9]+$/ { found = 1 } END { exit !found }'; then
    echo "skipped $session: nobody is attached to it"
    continue
  fi
  while IFS=$'\t' read -r url conf; do
    [ -n "$url" ] || continue
    if [ -n "$conf" ]; then
      "$zellij" -s "$session" action start-or-reload-plugin "$url" --configuration "$conf"
    else
      "$zellij" -s "$session" action start-or-reload-plugin "$url"
    fi
    echo "reloaded ${url##*/} in $session${conf:+ ($conf)}"
  done < <(instances "$session")
done
