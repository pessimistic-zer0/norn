#!/usr/bin/env bash
# E4 of docs/v5-scope.md: freeze a whole `norn run` (its cgroup, with the
# runtime and the command in it) with cgroup.freeze for FREEZE seconds, one
# second into a 4 s command whose call timeout is 10 s. What does the call
# end as after the thaw?
#   systemd-run --user --scope -p Delegate=yes experiments/m29-freeze/run.sh <norn> <freeze-seconds>
set -u
NORN=$1 FREEZE=$2
HERE=$(cd "$(dirname "$0")" && pwd)
CG=/sys/fs/cgroup$(sed -n 's/^0:://p' /proc/self/cgroup)
mkdir -p "$CG/runner" && echo $$ > "$CG/runner/cgroup.procs"
echo "+memory +pids +cpu" > "$CG/cgroup.subtree_control"
mkdir -p "$CG/job-1"
STATE=$(mktemp -d)
( echo $BASHPID > "$CG/job-1/cgroup.procs"; NORN_IN_SCOPE=1 NORN_STATE_DIR=$STATE exec "$NORN" run --repo "$HERE/../../examples/demo-repo" --policy "$HERE/policy.toml" --agent scripted --script "$HERE/sleep.toml" ) > "$STATE/out.txt" 2>&1 &
PID=$!
sleep 1
t0=$(date +%s.%N)
echo 1 > "$CG/job-1/cgroup.freeze"
while ! grep -q 'frozen 1' "$CG/job-1/cgroup.events"; do sleep 0.01; done
echo "frozen after $(awk -v a="$(date +%s.%N)" -v b="$t0" "BEGIN{printf \"%.2f\", a-b}") s; state of norn: $(awk '/^State/{print $2}' /proc/$PID/status)"
sleep "$FREEZE"
echo 0 > "$CG/job-1/cgroup.freeze"
wait $PID; echo "norn exit $?, whole run $(awk -v a="$(date +%s.%N)" -v b="$t0" "BEGIN{printf \"%.1f\", a-b+1}") s"
grep -E '#[0-9]+ ' "$STATE/out.txt"; tail -1 "$STATE/out.txt"
rm -rf "$STATE"
