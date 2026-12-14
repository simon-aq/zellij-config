#!/usr/bin/env bash
# Tests zj.sh: a zellij command that may start a server runs in a systemd scope of its own, with
# its memory cap, and a server it leaves behind stays in that scope after the client exits;
# other commands run with no scope. A fake zellij prints its arguments and cgroup and leaves a
# "server" (a sleep) behind. Needs the user's systemd (systemd-run --user --scope).
#
# Usage: layouts/tests/zj.sh   (exit 0 when every case passes)
# shellcheck disable=SC2015 # `cond && ok || fail`: ok only prints, it never fails
set -euo pipefail

script="$(dirname "$(realpath "$0")")/../zj.sh"
tmp="$(mktemp -d)"
# shellcheck disable=SC2329 # run by the EXIT trap
cleanup() {
  [ ! -f "$tmp/server.pid" ] || kill "$(cat "$tmp/server.pid")" 2> /dev/null || true
  rm -rf "$tmp"
}
trap cleanup EXIT

if ! systemd-run --user --scope --quiet --collect true > /dev/null 2>&1; then
  echo "skip: the user's systemd cannot make a scope here"
  exit 0
fi

mkdir -p "$tmp/bin" "$tmp/nosystemd"
cat > "$tmp/bin/zellij" << EOF
#!/usr/bin/env bash
cg="\$(sed -n 's/^0:://p' /proc/self/cgroup)"
echo "args=\$*"
echo "cgroup=\$cg"
echo "max=\$(cat "/sys/fs/cgroup\$cg/memory.max")"
setsid sleep 60 < /dev/null > /dev/null 2>&1 &
echo \$! > "$tmp/server.pid"
EOF
printf '#!/usr/bin/env bash\nexit 1\n' > "$tmp/nosystemd/systemd-run"
chmod +x "$tmp/bin/zellij" "$tmp/nosystemd/systemd-run"
export ZELLIJ_BIN="$tmp/bin/zellij"

failed=0
ok() { echo "ok   $1"; }
fail() { echo "FAIL $1"; failed=1; }
field() { sed -n "s/^$1=//p" <<< "$out"; }
server_gone() {
  [ ! -f "$tmp/server.pid" ] || kill "$(cat "$tmp/server.pid")" 2> /dev/null || true
  rm -f "$tmp/server.pid"
}

out="$(unset ZJ_SERVER_MEMORY_MAX; "$script")"
[ "$(field args)" = "attach --create main" ] && ok "no arguments: attach --create main" ||
  fail "no arguments: got '$(field args)'"
[[ "$(field cgroup)" == */zellij-*.scope ]] && ok "attach runs in a zellij-* scope" ||
  fail "attach: cgroup $(field cgroup)"
[ "$(field max)" = 8589934592 ] && ok "default cap 8G" || fail "default cap: $(field max)"
scope="$(basename "$(field cgroup)")"
pid="$(cat "$tmp/server.pid")"
sleep 0.5
grep -qx "0::$(field cgroup)" "/proc/$pid/cgroup" && ok "the server stays in the scope after the client exits" ||
  fail "server cgroup: $(cat "/proc/$pid/cgroup")"
systemctl --user is-active --quiet "$scope" && ok "the scope lives on with the server" ||
  fail "scope $scope not active"
server_gone

out="$(ZJ_SERVER_MEMORY_MAX=1G "$script" --layout some.kdl)"
[[ "$(field cgroup)" == */zellij-*.scope ]] && [ "$(field max)" = 1073741824 ] &&
  ok "--layout (new session) runs in a scope with ZJ_SERVER_MEMORY_MAX" ||
  fail "--layout: cgroup $(field cgroup), max $(field max)"
server_gone

for cmd in "-s ACME action list-panes -a -j" "list-sessions -n" "kill-session x"; do
  # shellcheck disable=SC2086 # the words are the arguments
  out="$("$script" $cmd)"
  [[ "$(field cgroup)" != */zellij-*.scope ]] && ok "'$cmd' runs with no scope" ||
    fail "'$cmd' ran in $(field cgroup)"
  server_gone
done

out="$(PATH="$tmp/nosystemd:$PATH" "$script" attach x)"
[ "$(field args)" = "attach x" ] && [[ "$(field cgroup)" != */zellij-*.scope ]] &&
  ok "without a usable systemd-run, attach still runs, with no scope" ||
  fail "no systemd: args '$(field args)', cgroup $(field cgroup)"
server_gone

exit "$failed"
