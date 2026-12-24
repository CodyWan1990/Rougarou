#!/usr/bin/env bash
# Measures the shell in a hidden nested session: CPU, programs started, wakeups, memory, redraws and response time.
# Usage: bench.sh [BINARY] [SECONDS]
# It reads the volume and media state of the machine it runs on, and changes nothing.
set -euo pipefail

here=$(cd "$(dirname "$0")/.." && pwd)

if [[ ${OUT-} && ${BENCH_SECONDS-} ]]; then
    # Runs inside the session, in a process namespace of its own. The session ends with it.
    trap 'kill "$PPID" 2>/dev/null || true' EXIT
    for _ in $(seq 50); do "$ROUGAROU" msg status >/dev/null 2>&1 && break; sleep 0.2; done
    shell=$(pgrep -f 'rougarou.* shell$' | head -1)
    ticks() { awk -v f="$1" '{ sub(/.*\) /, ""); print f == "self" ? $12 + $13 : $14 + $15 }' "/proc/$shell/stat"; }
    switches() { awk '/_ctxt_switches/ { n += $2 } END { print n }' "/proc/$shell/task/$shell/status"; }
    sleep 6
    if [[ ${BENCH_TRACE-} ]]; then
        commits() { grep -acE 'wl_surface.*commit' "$OUT/session.log" || true; }
        before=$(commits); sleep "$BENCH_SECONDS"
        echo "= redraws/min $(( ($(commits) - before) * 60 / BENCH_SECONDS ))"
        exit
    fi
    self=$(ticks self) helpers=$(ticks children) woken=$(switches) started=$(</proc/sys/kernel/ns_last_pid)
    sleep "$BENCH_SECONDS"
    ended=$(</proc/sys/kernel/ns_last_pid)
    echo "= cpu ms/min $(( ($(ticks self) - self) * 600 / BENCH_SECONDS ))"
    echo "= helpers' cpu ms/min $(( ($(ticks children) - helpers) * 600 / BENCH_SECONDS ))"
    # Threads count too. This script itself adds about ten.
    echo "= processes and threads started/min $(( (ended - started) * 60 / BENCH_SECONDS ))"
    echo "= wakeups/min $(( ($(switches) - woken) * 60 / BENCH_SECONDS ))"
    awk '/VmHWM|RssAnon|RssShmem/ { printf "= %s %d MB\n", $1, $2 / 1024 }' "/proc/$shell/status"
    for command in status "panel-open launcher"; do
        total=0
        for _ in $(seq 15); do
            sleep 0.1$((RANDOM % 9))
            from=$EPOCHREALTIME; "$ROUGAROU" msg $command >/dev/null; to=$EPOCHREALTIME
            total=$((total + ${to/./} - ${from/./}))
            [[ $command == status ]] || { "$ROUGAROU" msg panel-close >/dev/null; }
        done
        echo "= msg $command: $((total / 15000)).$((total / 150 % 100)) ms"
    done
    exit
fi

export ROUGAROU=${1:-$here/target/release/rougarou} BENCH_SECONDS=${2:-20}
ROUGAROU=$(realpath "$ROUGAROU")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
# With processes of its own it also needs its own /tmp: it can't see who holds the X displays there, and would take
# the one of the real session for abandoned and replace its socket.
run() {
    local home=$work/$1
    mkdir -p "$home"
    env -u WAYLAND_DISPLAY OUT="$home" XDG_CONFIG_HOME="$home" XDG_STATE_HOME="$home/state" ROUGAROU_CONFIG_HOME="$home" \
        ROUGAROU_STATE_HOME="$home/state" GSETTINGS_BACKEND=memory "${@:3}" \
        bwrap --dev-bind / / --unshare-pid --proc /proc --die-with-parent \
        --tmpfs /tmp --bind "$work" "$work" --ro-bind "$ROUGAROU" "$ROUGAROU" \
        xvfb-run -a -n "$2" -s '-screen 0 1280x800x24' \
        timeout 100 dbus-run-session -- "$ROUGAROU" --nested "$here/tools/bench.sh" >"$home/session.log" 2>&1 || true
    grep -aq '^= ' "$home/session.log" || { cat "$home/session.log" >&2; return 1; }
}
# Far apart, or both could pick the same free display.
run plain 110 & run trace 140 WAYLAND_DEBUG=1 BENCH_TRACE=1 & wait
grep -ah '^= ' "$work"/*/session.log | cut -c3-
