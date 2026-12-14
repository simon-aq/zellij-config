#!/usr/bin/env bash
# A throwaway Zellij session to try the plugins and scripts in, with no screen: a client runs
# under `script`, reads its keys and mouse from a FIFO, and what it draws is rendered with pyte.
# The session has its own cache (permissions, session list) and sockets, so the running
# sessions never see it, and every plugin named in the layout is granted every permission.
#
# Usage: plugins/test-session.sh start <name> <layout.kdl> [cols rows]   (default 160 40)
#        plugins/test-session.sh click <name> <row> <col> [left|right]    (0-based, as drawn)
#        plugins/test-session.sh keys  <name> <text>                      (printf escapes work)
#        plugins/test-session.sh show  <name>                             the screen as text
#        plugins/test-session.sh cell  <name> <row> <col>                 "<char> <fg> <bg>"
#        plugins/test-session.sh zellij <name> <arguments...>             e.g. action list-panes -j
#        plugins/test-session.sh stop  <name>
# The environment of `start` is the session's (CLAUDE_CONFIG_DIR, PATH for stub programs...).
# ZELLIJ_BIN picks the Zellij binary. Needs `script` (util-linux), and pyte for show and cell
# (taken from Nix when Python has no pyte).
set -euo pipefail

zellij="${ZELLIJ_BIN:-zellij}"
command="${1:-}"
name="${2:-}"
[ -n "$command" ] && [ -n "$name" ] || { sed -n '7,13p' "$0" >&2; exit 2; }
dir="${XDG_RUNTIME_DIR:-/tmp}/zj-test/$name"
run() { XDG_CACHE_HOME="$dir/cache" ZELLIJ_SOCKET_DIR="$dir/sock" "$zellij" "$@"; }

# Runs Python with pyte: the screen of the client, from everything it has written.
render() {
  local code
  code='
import sys, pyte
cols, rows, mode = int(sys.argv[2]), int(sys.argv[3]), sys.argv[4]
class Screen(pyte.Screen):
    # Zellij asks the terminal private questions (CSI ? ... n); pyte does not take them.
    def report_device_status(self, *args, **kwargs):
        pass
screen = Screen(cols, rows)
stream = pyte.ByteStream(screen)
stream.feed(open(sys.argv[1], "rb").read())
if mode == "show":
    print("\n".join(line.rstrip() for line in screen.display))
else:
    c = screen.buffer[int(sys.argv[5])][int(sys.argv[6])]
    print(c.data, c.fg, c.bg)
'
  if python3 -c 'import pyte' 2> /dev/null; then
    python3 -c "$code" "$@"
  else
    nix-shell -p 'python3.withPackages (p: [ p.pyte ])' --run "$(printf '%q ' python3 -c "$code" "$@")"
  fi
}

case "$command" in
  start)
    layout="$(realpath "${3:?layout}")"
    cols="${4:-160}" rows="${5:-40}"
    [ ! -e "$dir" ] || { echo "$name: already running (stop it first)" >&2; exit 1; }
    mkdir -p "$dir/cache/zellij" "$dir/sock"
    echo "$cols $rows" > "$dir/size"
    # Every plugin of the layout, granted everything (a layout may have none).
    { grep -oE 'location="file:[^"]+"' "$layout" || true; } | sed 's/^location="file://; s/"$//' | sort -u |
      while read -r url; do
        printf '"%s" {\n' "${url/#\~/$HOME}"
        printf '    %s\n' ChangeApplicationState FullHdAccess InterceptInput \
          MessageAndLaunchOtherPlugins OpenFiles OpenTerminalsOrPlugins ReadApplicationState \
          ReadCliPipes ReadPaneContents ReadSessionEnvironmentVariables Reconfigure \
          RunActionsAsUser RunCommands StartWebServer WebAccess WriteToClipboard WriteToStdin
        printf '}\n'
      done > "$dir/cache/zellij/permissions.kdl"
    mkfifo "$dir/in"
    # Something must hold the FIFO open for writing, or the client reads its end at once.
    setsid sleep infinity > "$dir/in" &
    echo $! > "$dir/holder.pid"
    client="stty cols $cols rows $rows; exec $(printf '%q ' env XDG_CACHE_HOME="$dir/cache" \
      ZELLIJ_SOCKET_DIR="$dir/sock" "$zellij" --session "$name" --new-session-with-layout "$layout")"
    setsid script -qfec "$client" "$dir/out" < "$dir/in" > /dev/null 2>&1 &
    echo $! > "$dir/client.pid"
    for _ in $(seq 50); do
      run list-sessions --short --no-formatting 2> /dev/null | grep -qxF "$name" && break
      sleep 0.2
    done
    run list-sessions --short --no-formatting 2> /dev/null | grep -qxF "$name" ||
      { echo "$name: the session did not start; see $dir/out" >&2; exit 1; }
    echo "started $name ($dir)"
    ;;
  click)
    row="${3:?row}" col="${4:?col}"
    button=0
    [ "${5:-left}" = right ] && button=2
    # SGR mouse: press and release, 1-based.
    printf '\e[<%d;%d;%dM\e[<%d;%d;%dm' "$button" $((col + 1)) $((row + 1)) \
      "$button" $((col + 1)) $((row + 1)) > "$dir/in"
    ;;
  keys)
    # shellcheck disable=SC2059 # the text's escapes are meant
    printf "${3:?text}" > "$dir/in"
    ;;
  show | cell)
    read -r cols rows < "$dir/size"
    render "$dir/out" "$cols" "$rows" "$command" "${3:-0}" "${4:-0}"
    ;;
  zellij)
    shift 2
    run "$@"
    ;;
  stop)
    run kill-session "$name" 2> /dev/null || true
    for file in client holder; do
      [ ! -f "$dir/$file.pid" ] || kill "$(cat "$dir/$file.pid")" 2> /dev/null || true
    done
    run delete-session --force "$name" > /dev/null 2>&1 || true
    rm -rf "$dir"
    echo "stopped $name"
    ;;
  *)
    sed -n '7,13p' "$0" >&2
    exit 2
    ;;
esac
