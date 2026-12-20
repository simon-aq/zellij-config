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
  '
}

log="${ZELLIJ_LOG:-/tmp/zellij-$(id -u)/zellij-log/zellij.log}"
max_passes=3

# One pass: start-or-reload every attached instance; counts the sidebars it expects to load.
# (top-bar loads are not checked: their count in the log did not match the layout's.)
pass() {
  expected_sidebar=0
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
    # Zellij loads once per instance (one per tab), the reload call once per distinct configuration.
    while IFS=$'\t' read -r url conf; do
      [ -n "$url" ] || continue
      if [ -n "$conf" ]; then
        "$zellij" -s "$session" action start-or-reload-plugin "$url" --configuration "$conf"
      else
        "$zellij" -s "$session" action start-or-reload-plugin "$url"
      fi
      echo "reloaded ${url##*/} in $session${conf:+ ($conf)}"
    done < <(instances "$session" | sort -u)
    # The layout dump lists the new-tab template too: a sidebar per tab is one fewer than its lines.
    expected_sidebar=$((expected_sidebar + $(instances "$session" | grep -c "agents-sidebar" || true) - 1))
  done
}

# `start-or-reload-plugin` exits 0 even when Zellij drops the request: on some passes only 8 or
# 10 of 12 sidebars loaded (2026-12-20). The server log is the proof: one "Loaded plugin
# '.../<name>.wasm'" line per instance that really loaded.
loaded() { # <wasm name> <log offset in bytes>
  [ -f "$log" ] || { echo 0; return; }
  tail -c "+$(($2 + 1))" "$log" | grep -c "Loaded plugin '.*/$1[.]wasm'" || true
}

sessions=("$@")
[ ${#sessions[@]} -gt 0 ] || mapfile -t sessions < <("$zellij" list-sessions --short --no-formatting 2>/dev/null)
for ((attempt = 1; attempt <= max_passes; attempt++)); do
  offset=$(stat -c %s "$log" 2> /dev/null || echo 0)
  pass
  # Loads are asynchronous: wait until the counts are met, at most 10 s.
  for _ in 1 2 3 4 5 6 7 8 9 10; do
    sleep 1
    got_sidebar=$(loaded agents-sidebar "$offset")
    
    [ "$got_sidebar" -ge "$expected_sidebar" ] && break
  done
  echo "loads in the Zellij log: agents-sidebar $got_sidebar/$expected_sidebar"
  if [ "$got_sidebar" -ge "$expected_sidebar" ]; then exit 0; fi
  if [ "$attempt" -lt "$max_passes" ]; then echo "not every instance loaded: pass $((attempt + 1)) of $max_passes"; fi
done
echo "gave up: some instances did not load after $max_passes passes (see $log)" >&2
exit 1
