#!/usr/bin/env bash
# E3 of docs/v5-scope.md: two busy loops in two child cgroups with
# cpu.weight 100 and 300, both pinned to one CPU so that they compete.
# Prints each group's CPU time (usage_usec of cpu.stat) after SECONDS.
#   systemd-run --user --scope -p Delegate=yes experiments/m28-cpu-weight/run.sh [seconds] [weight-a] [weight-b]
set -u
SECS=${1:-10} WA=${2:-100} WB=${3:-300}
CG=/sys/fs/cgroup$(sed -n 's/^0:://p' /proc/self/cgroup)
mkdir -p "$CG/runner" && echo $$ > "$CG/runner/cgroup.procs"
echo "+cpu +memory +pids" > "$CG/cgroup.subtree_control"
mkdir -p "$CG/a" "$CG/b"
echo "$WA" > "$CG/a/cpu.weight"; echo "$WB" > "$CG/b/cpu.weight"
start() { ( echo $BASHPID > "$CG/$1/cgroup.procs"; exec taskset -c 0 sh -c 'while :; do :; done' ) & }
start a; PA=$!; start b; PB=$!
sleep "$SECS"
ua=$(awk '/^usage_usec/{print $2}' "$CG/a/cpu.stat"); ub=$(awk '/^usage_usec/{print $2}' "$CG/b/cpu.stat")
kill $PA $PB; wait 2>/dev/null
awk -v a="$ua" -v b="$ub" -v wa="$WA" -v wb="$WB" -v s="$SECS" 'BEGIN{printf "seconds %d  weights %d:%d  cpu a %.2f s  b %.2f s  share b/(a+b) %.3f  expected %.3f\n", s, wa, wb, a/1e6, b/1e6, b/(a+b), wb/(wa+wb)}'
rmdir "$CG/a" "$CG/b" 2>/dev/null || true
