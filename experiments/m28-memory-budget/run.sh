#!/usr/bin/env bash
# E5 of docs/v5-scope.md: a `jobs` group with memory.max = BUDGET MiB and two
# `norn run`s in jobs/job-1 and jobs/job-2, each running a command that
# holds 200 MB (the policy allows 512 MB per command). Together they go
# past the budget. Which process does the kernel kill, and what does norn
# record? Swap is switched off for the group (memory.swap.max = 0).
#   systemd-run --user --scope -p Delegate=yes experiments/m28-memory-budget/run.sh <norn> [budget-mib]
set -u
NORN=$1 BUDGET=${2:-300}
HERE=$(cd "$(dirname "$0")" && pwd)
CG=/sys/fs/cgroup$(sed -n 's/^0:://p' /proc/self/cgroup)
mkdir -p "$CG/runner" && echo $$ > "$CG/runner/cgroup.procs"
echo "+memory +pids +cpu" > "$CG/cgroup.subtree_control"
mkdir -p "$CG/jobs"
echo "+memory +pids +cpu" > "$CG/jobs/cgroup.subtree_control"
echo $((BUDGET*1024*1024)) > "$CG/jobs/memory.max"
echo 0 > "$CG/jobs/memory.swap.max" 2>/dev/null || echo "(memory.swap.max not available)"
STATE=$(mktemp -d)
for j in 1 2; do
  mkdir -p "$CG/jobs/job-$j"
  ( echo $BASHPID > "$CG/jobs/job-$j/cgroup.procs"; NORN_IN_SCOPE=1 NORN_STATE_DIR=$STATE exec "$NORN" run --repo "$HERE/../../examples/demo-repo" --policy "$HERE/policy.toml" --agent scripted --script "$HERE/alloc.toml" ) > "$STATE/out-$j.txt" 2>&1 &
  eval "P$j=\$!"
done
wait $P1; e1=$?; wait $P2; e2=$?
for j in 1 2; do eval "e=\$e$j"; echo "== job-$j: norn exit $e"; grep -E '#[0-9]+ ' "$STATE/out-$j.txt"; tail -1 "$STATE/out-$j.txt"; done
echo "== jobs/memory.events: $(tr '\n' ' ' < "$CG/jobs/memory.events")"
for j in 1 2; do echo "== job-$j/memory.events: $(tr '\n' ' ' < "$CG/jobs/job-$j/memory.events")"; done
rm -rf "$STATE"
