# Shared by relayout.sh and task.sh: sessions, the Claude Code conversations running in them,
# and layouts. Sourced, not run.
#
# Environment: ZELLIJ_BIN (zellij binary), ZJ_LAYOUT_DIRS (colon-separated folders holding
# <session>.kdl, default ~/.config/zellij/layouts), CLAUDE_CONFIG_DIR.
# shellcheck shell=bash

zellij="${ZELLIJ_BIN:-zellij}"
claude_dir="${CLAUDE_CONFIG_DIR:-$HOME/.claude}"
# shellcheck disable=SC2034 # used by the scripts that source this
log_dir="${XDG_CACHE_HOME:-$HOME/.cache}/zellij-config"
# Child tasks (task.sh -p): <session id>/<pane>.json, one JSON object per child, with pane,
# name, parent_pane, parent_tab_id, folder, card and opened. A record whose pane is gone is stale.
# shellcheck disable=SC2034
children_dir="$log_dir/children"

# A session's id stays the same when it is renamed; the name its processes carry does not, so
# that name is never trusted. Zellij keeps each session's metadata in a folder named after its
# id, current name on the first line: that is how names and ids are matched.
roots=("${XDG_CACHE_HOME:-$HOME/.cache}"/zellij/contract_version_*/session_info)
info_root="${roots[-1]}"
name_of_id() { sed -n '1s/^name "\(.*\)"$/\1/p' "$info_root/$1/session-metadata.kdl" 2> /dev/null; }
id_of_name() {
  local file
  for file in "$info_root"/*/session-metadata.kdl; do
    if [ "$(sed -n '1s/^name "\(.*\)"$/\1/p' "$file")" = "$1" ]; then
      basename "$(dirname "$file")"
      return
    fi
  done
}

# The session this runs in, by its id; empty outside Zellij.
current_session() {
  [ -n "${ZELLIJ_SESSION_ID:-}" ] && name_of_id "$ZELLIJ_SESSION_ID"
}

# Not `zellij ... | grep -q`: grep leaving at the first match can kill the writer with SIGPIPE,
# and with pipefail the pipeline then fails though the line was found.
session_exists() {
  grep -qxF "$1" <<< "$("$zellij" list-sessions --short --no-formatting 2> /dev/null)"
}

# The layout file of a session: <session>.kdl in the first folder of ZJ_LAYOUT_DIRS that has it.
layout_of() {
  local dir dirs
  IFS=: read -r -a dirs <<< "${ZJ_LAYOUT_DIRS:-$HOME/.config/zellij/layouts}"
  for dir in "${dirs[@]}"; do
    if [ -f "$dir/$1.kdl" ]; then realpath "$dir/$1.kdl"; return; fi
  done
}

# Claude Code processes of a session, given its id: pane id <TAB> pid. Claude records each
# process in ~/.claude/sessions/<pid>.json (conversation id, name, status, folder); the
# process's environment says which Zellij session and pane it runs in.
claude_panes() {
  local file pid env
  for file in "$claude_dir"/sessions/*.json; do
    [ -f "$file" ] || continue
    pid="$(jq -r '.pid // empty' "$file")"
    [ -n "$pid" ] || continue
    # Unreadable even when -r says yes: a process that is gone, or one that is not dumpable
    # (claude -p run by a timer is one).
    env="$(tr '\0' '\n' 2> /dev/null < "/proc/$pid/environ")" || continue
    grep -qxF "ZELLIJ_SESSION_ID=$1" <<< "$env" || continue
    printf '%s\t%s\n' "$(sed -n 's/^ZELLIJ_PANE_ID=//p' <<< "$env")" "$pid"
  done
}

# The name of the tab holding a terminal pane, given the session and the pane's number (as in
# ZELLIJ_PANE_ID); empty when the pane is not there.
tab_of_pane() {
  local position
  position="$("$zellij" -s "$1" action list-panes -a -j |
    jq -r --argjson p "$2" '.[] | select((.is_plugin | not) and .id == $p) | .tab_position')"
  [ -n "$position" ] || return 0
  "$zellij" -s "$1" action list-tabs -j |
    jq -r --argjson t "$position" '.[] | select(.position == $t) | .name'
}

# A field of a running Claude's record (sessionId, name, status, cwd, bridgeSessionId).
claude_field() { jq -r ".$2 // empty" "$claude_dir/sessions/$1.json" 2> /dev/null; }

# Whether a running Claude has Remote Control on: started with --remote-control, or turned on
# later with /remote-control, which records the bridge session in its record.
claude_remote() {
  [ -n "$(claude_field "$1" bridgeSessionId)" ] ||
    grep -qE '^--remote-control(=|$)' <<< "$(tr '\0' '\n' < "/proc/$1/cmdline" 2> /dev/null)"
}

# The flags a Claude was started with, shell-quoted, minus the conversation it opened and any
# prompt: what it needs to be started again the same way. With a second argument `noname` its
# name is left out too, and --remote-control with the name it may carry, for a new Claude that is
# named by whoever starts it (see claude_remote).
claude_flags() {
  local -a argv out=()
  local i arg
  mapfile -d '' -t argv < "/proc/$1/cmdline"
  for ((i = 1; i < ${#argv[@]}; i++)); do
    arg="${argv[i]}"
    case "$arg" in
      --resume | -r | --session-id) i=$((i + 1)) ;;
      --resume=* | --session-id=* | --continue | -c | --fork-session) ;;
      --name | -n)
        [ "${2:-}" = noname ] || out+=("$arg" "${argv[i + 1]:-}")
        i=$((i + 1)) ;;
      --name=*) [ "${2:-}" = noname ] || out+=("$arg") ;;
      --model | --permission-mode | --add-dir | --agent | --settings | --mcp-config | \
        --effort | --fallback-model | --append-system-prompt | --allowedTools | \
        --disallowedTools | --remote-control-session-name-prefix)
        out+=("$arg" "${argv[i + 1]:-}"); i=$((i + 1)) ;;
      --remote-control) # its name is optional
        [ "${2:-}" = noname ] || out+=("$arg")
        if [ -n "${argv[i + 1]:-}" ] && [ "${argv[i + 1]:0:1}" != - ]; then
          [ "${2:-}" = noname ] || out+=("${argv[i + 1]}")
          i=$((i + 1))
        fi ;;
      --remote-control=*) [ "${2:-}" = noname ] || out+=("$arg") ;;
      -*) out+=("$arg") ;;
      *) ;; # a prompt or a script path: never sent again
    esac
  done
  [ ${#out[@]} -eq 0 ] || printf '%q ' "${out[@]}"
}

# The flags a new Claude starts with, shell-quoted, given the session's id, the pane it takes
# them from (a relay's or a child's; empty for a new tab) and the new Claude's name:
#   - ZJ_CLAUDE_FLAGS when set: the same flags for every new Claude, nothing carried over;
#   - else the flags of the Claude running in that pane (permission mode, model...), plus
#     --remote-control under the new name when that Claude has Remote Control on;
#   - else (a new tab, or no Claude in that pane) ZJ_CLAUDE_NEW_FLAGS.
start_flags() {
  local pid=""
  if [ -n "${ZJ_CLAUDE_FLAGS+set}" ]; then
    printf '%s' "$ZJ_CLAUDE_FLAGS"
    return
  fi
  # awk reads to the end: leaving early would kill claude_panes with SIGPIPE, and pipefail this.
  [ -z "$2" ] ||
    pid="$(claude_panes "$1" | awk -F'\t' -v p="$2" '$1 == p && !n++ { print $2 }')"
  if [ -z "$pid" ]; then
    printf '%s' "${ZJ_CLAUDE_NEW_FLAGS:-}"
    return
  fi
  claude_flags "$pid" noname
  ! claude_remote "$pid" || printf -- '--remote-control %q' "$3"
}

# A KDL string.
kdl() { local s="${1//\\/\\\\}"; printf '"%s"' "${s//\"/\\\"}"; }

# A layout file with its own tabs replaced by the tabs in a file (KDL), on stdout. Its templates
# stay, so every tab keeps the frame (sidebar and bar). Braces in quoted text do not count.
layout_with_tabs() {
  awk -v tabs="$2" '
    {
      line = $0; change = 0; quoted = 0
      for (i = 1; i <= length(line); i++) {
        c = substr(line, i, 1)
        if (quoted) { if (c == "\\") i++; else if (c == "\"") quoted = 0; continue }
        if (c == "\"") quoted = 1
        else if (c == "/" && substr(line, i + 1, 1) == "/") break
        else if (c == "{") change++
        else if (c == "}") change--
      }
      if (!skipping && depth == 1 && line ~ /^[ \t]*tab([ \t{]|$)/) skipping = 1
      if (!skipping && depth == 1 && depth + change == 0) {
        while ((getline tab < tabs) > 0) print tab
        inserted = 1
      }
      if (!skipping) print line
      depth += change
      if (skipping && depth <= 1) skipping = 0
    }
    END { if (!inserted) exit 1 }
  ' "$1"
}

# Room for one more Claude: task.sh asks before it opens one. On 2026-12-14 a Claude opened
# three others in the same second; each ran npm ci and a test suite, and six minutes later the
# kernel was killing processes, the Claude that opened them among them. A Claude at work needs
# about 1.5 GiB at its peak: itself (~250 MB) and what it runs (npm ci or a test suite, up to
# ~1 GB). One opened less than ten minutes ago has not reached its peak yet, so its share still
# counts as taken.
#
# room_for_claude [folder]: prints the figures on one line, and how many more Claudes fit;
# returns 1 when there is no room. Short means any of:
#   - memory: the smaller of the machine's available memory and what the user's cgroup still
#     allows (its limit less its working set; page cache it can drop does not count);
#   - stalls (PSI, share of the last 10 s in which every task waited): memory over 10%, disk
#     I/O over 20%;
#   - CPU: load over 1.5 per CPU;
#   - disk: under 5 GiB free where the Claude starts.
# Environment: ZJ_CLAUDE_RESERVE_MIB (default 1536); ZJ_ROOM_PROC (/proc) and ZJ_ROOM_CGROUP
# (the user's slice) for tests.
launches="$log_dir/launches"   # one line per Claude opened by task.sh: its epoch second
room_for_claude() {
  local folder="${1:-$PWD}" proc="${ZJ_ROOM_PROC:-/proc}" reserve="${ZJ_CLAUDE_RESERVE_MIB:-1536}"
  local cg="${ZJ_ROOM_CGROUP:-/sys/fs/cgroup/user.slice/user-$(id -u).slice}"
  local now young=0 avail max used cpus load mem_stall io_stall disk fits short=""
  now="$(date +%s)"
  [ ! -f "$launches" ] || young="$(awk -v t=$((now - 600)) '$1 > t { n++ } END { print n + 0 }' "$launches")"
  avail="$(awk '/^MemAvailable:/ { print int($2 / 1024) }' "$proc/meminfo")"
  max="$(cat "$cg/memory.max" 2> /dev/null || echo max)"
  if [[ "$max" =~ ^[0-9]+$ ]]; then
    used="$(awk -v cur="$(cat "$cg/memory.current")" '$1 == "inactive_file" { cur -= $2 }
      END { print int(cur / 1048576) }' "$cg/memory.stat")"
    (( max / 1048576 - used >= avail )) || avail=$(( max / 1048576 - used ))
  fi
  cpus="$(nproc)"
  load="$(cut -d' ' -f1 "$proc/loadavg")"
  mem_stall="$(awk '/^full/ { sub("avg10=", "", $2); print int($2) }' "$proc/pressure/memory")"
  io_stall="$(awk '/^full/ { sub("avg10=", "", $2); print int($2) }' "$proc/pressure/io")"
  disk="$(df -Pk "$folder" | awk 'NR == 2 { print int($4 / 1048576) }')"

  fits=$(( avail / reserve - young ))
  (( fits > 0 )) || { fits=0; short+=", memory"; }
  (( mem_stall <= 10 )) || { fits=0; short+=", memory stalls"; }
  (( io_stall <= 20 )) || { fits=0; short+=", disk stalls"; }
  awk -v l="$load" -v c="$cpus" 'BEGIN { exit !(l > 1.5 * c) }' && { fits=0; short+=", CPU"; }
  (( disk >= 5 )) || { fits=0; short+=", disk space"; }

  printf 'room for %d more Claude(s): %s GiB of memory free, %s GiB per Claude, %d opened in the last 10 min; load %s on %d CPUs; stalls: memory %d%%, disk %d%%; %d GiB of disk free%s\n' \
    "$fits" "$(awk -v m="$avail" 'BEGIN { printf "%.1f", m / 1024 }')" \
    "$(awk -v m="$reserve" 'BEGIN { printf "%.1f", m / 1024 }')" "$young" "$load" "$cpus" \
    "$mem_stall" "$io_stall" "$disk" "${short:+ (short: ${short#, })}"
  (( fits > 0 ))
}

# Notes a Claude opened now, for room_for_claude; lines older than an hour are dropped.
record_launch() {
  local now
  now="$(date +%s)"
  mkdir -p "$log_dir"
  { [ ! -f "$launches" ] || awk -v t=$((now - 3600)) '$1 > t' "$launches"; echo "$now"; } \
    > "$launches.$$"
  mv "$launches.$$" "$launches"
}

# Zellij starts a session's server from the client that asks for it, so the server lands in the
# client's cgroup. Under tmux that is the pane's tmux-spawn scope, which server caps at 4G, and
# every server started from that pane then shares the cap with everything its panes run. On
# 2026-12-14 that shared cap OOM-killed Claudes twice.
# server_scope DESCRIPTION sets the array server_scope to a prefix that runs the client in a
# systemd scope of its own, so a server it starts stays there: memory cap ZJ_SERVER_MEMORY_MAX
# (default 8G), swap ZJ_SERVER_SWAP_MAX (512M), and OOMPolicy=continue (the kernel killing one
# process leaves the rest running). The scope is named zellij-<date>-<pid>, so
# `systemctl --user list-units 'zellij-*'` lists them. Empty when the user's systemd cannot make
# a scope: the client then runs as before.
# shellcheck disable=SC2034 # read by the scripts that source this
server_scope() {
  server_scope=()
  systemd-run --user --scope --quiet --collect true > /dev/null 2>&1 || return 0
  server_scope=(systemd-run --user --scope --quiet --collect
    --unit="zellij-$(date +%Y%m%d-%H%M%S)-$$" --description="zellij: $1"
    -p MemoryMax="${ZJ_SERVER_MEMORY_MAX:-8G}" -p MemorySwapMax="${ZJ_SERVER_SWAP_MAX:-512M}"
    -p OOMPolicy=continue --)
}
