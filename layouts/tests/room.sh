#!/usr/bin/env bash
# Tests room_for_claude and record_launch (lib.sh): whether one more Claude fits. A throwaway
# /proc (meminfo, loadavg, pressure) and a throwaway user cgroup stand in for the machine; disk
# space is the real one under the scratch folder.
#
# Usage: layouts/tests/room.sh   (exit 0 when every case passes)
set -euo pipefail

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
export XDG_CACHE_HOME="$tmp/cache" ZJ_ROOM_PROC="$tmp/proc" ZJ_ROOM_CGROUP="$tmp/cgroup"
unset ZJ_CLAUDE_RESERVE_MIB
# shellcheck source=SCRIPTDIR/../lib.sh
. "$(dirname "$(realpath "$0")")/../lib.sh"
mkdir -p "$tmp/proc/pressure" "$tmp/cgroup"
cpus="$(nproc)"
gib=1073741824

# machine AVAILABLE_MIB LOAD MEMORY_STALL IO_STALL [CGROUP_MAX CGROUP_CURRENT INACTIVE_FILE]
machine() {
  printf 'MemTotal:       16000000 kB\nMemAvailable:   %d kB\n' $(($1 * 1024)) > "$tmp/proc/meminfo"
  echo "$2 1.00 1.00 3/900 12345" > "$tmp/proc/loadavg"
  printf 'some avg10=%s avg60=0.00 avg300=0.00 total=1\nfull avg10=%s avg60=0.00 avg300=0.00 total=1\n' \
    "$3" "$3" > "$tmp/proc/pressure/memory"
  printf 'some avg10=%s avg60=0.00 avg300=0.00 total=1\nfull avg10=%s avg60=0.00 avg300=0.00 total=1\n' \
    "$4" "$4" > "$tmp/proc/pressure/io"
  echo "${5:-max}" > "$tmp/cgroup/memory.max"
  echo "${6:-0}" > "$tmp/cgroup/memory.current"
  printf 'anon 1\ninactive_file %s\nactive_file 1\n' "${7:-0}" > "$tmp/cgroup/memory.stat"
}

fails=0
# check LABEL WANT_FITS [WANT_TEXT]: the count it prints, its exit status, and a phrase in its line.
check() {
  local label="$1" want="$2" text="${3:-}" out status=0
  out="$(room_for_claude "$tmp")" || status=$?
  if [[ "$out" == "room for $want more Claude(s):"* ]] &&
    { [ "$want" -gt 0 ] && [ "$status" -eq 0 ] || { [ "$want" -eq 0 ] && [ "$status" -eq 1 ]; }; } &&
    [[ "$out" == *"$text"* ]]; then
    echo "ok   $label"
  else
    echo "FAIL $label"
    echo "     got (exit $status): $out"
    fails=$((fails + 1))
  fi
}

machine 8192 1.00 0.00 0.00
check "8 GiB free, nothing opened lately: 5 fit" 5 "8.0 GiB of memory free"

machine 1000 1.00 0.00 0.00
check "under 1.5 GiB free: none, memory short" 0 "(short: memory)"

# The user's cgroup allows less than the machine has: its limit wins. Page cache it can drop
# (inactive_file) does not count as used.
machine 16000 1.00 0.00 0.00 $((10 * gib)) $((9 * gib)) 0
check "cgroup 9 of 10 GiB used: none" 0 "1.0 GiB of memory free"
machine 16000 1.00 0.00 0.00 $((10 * gib)) $((9 * gib)) $((3 * gib))
check "the same with 3 GiB of droppable cache: 2 fit" 2 "4.0 GiB of memory free"

# The incident of 2026-12-14: three opened in one go. Each launch takes a share for ten minutes.
machine 4096 1.00 0.00 0.00
check "4 GiB free: 2 fit" 2
record_launch
check "after one launch: 1 fits" 1 "1 opened in the last 10 min"
record_launch
check "after two: none" 0 "(short: memory)"
# Older than ten minutes: grown already, its memory is in the figures; older than an hour: dropped.
{ echo $(($(date +%s) - 700)); echo $(($(date +%s) - 4000)); } > "$launches"
check "launches over ten minutes old take no share" 2 "0 opened in the last 10 min"
record_launch
if [ "$(wc -l < "$launches")" -eq 2 ]; then
  echo "ok   record_launch drops lines over an hour old"
else
  echo "FAIL record_launch kept $(wc -l < "$launches") lines"
  fails=$((fails + 1))
fi
rm -f "$launches"

machine 8192 1.00 23.50 0.00
check "memory stalls 23%: none" 0 "(short: memory stalls)"
machine 8192 1.00 0.00 35.00
check "disk stalls 35%: none" 0 "(short: disk stalls)"
machine 8192 "$((cpus * 2)).00" 0.00 0.00
check "load at twice the CPUs: none" 0 "(short: CPU)"
machine 8192 "$cpus.00" 0.00 0.00
check "load at the CPUs: fits" 5
machine 1000 "$((cpus * 2)).00" 30.00 0.00
check "several short: all named" 0 "(short: memory, memory stalls, CPU)"

[ "$fails" -eq 0 ] || { echo "$fails failed"; exit 1; }
echo "all passed"
