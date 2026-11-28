#!/usr/bin/env bash
# E2 of docs/v5-scope.md: can a runner make one child cgroup per job inside
# its delegated scope, and does `norn run` work from inside such a child?
# Run inside a delegated scope:
#   systemd-run --user --scope -p Delegate=yes experiments/m28-cgroup-nesting/run.sh <norn> <repo> <policy> <script>
set -u
NORN=$1 REPO=$2 POLICY=$3 SCRIPT=$4
CG=/sys/fs/cgroup$(sed -n 's/^0:://p' /proc/self/cgroup)
echo "scope: $CG"
mkdir -p "$CG/runner"
echo $$ > "$CG/runner/cgroup.procs"
echo "+memory +pids +cpu" > "$CG/cgroup.subtree_control" && echo "controllers on for the scope's children"

echo "--- 1. can the delegated scope's own limit files be written?"
for kv in memory.max=1000000000 cpu.weight=100; do
  f=${kv%%=*} v=${kv#*=}
  if echo "$v" > "$CG/$f" 2>/dev/null; then echo "$f on the scope: written ($(cat "$CG/$f"))"; else echo "$f on the scope: refused (owner $(stat -c %U "$CG/$f" 2>/dev/null))"; fi
done

echo "--- 2. an intermediate 'jobs' group with memory.max, and job-1 under it"
mkdir -p "$CG/jobs/job-1"
echo "+memory +pids +cpu" > "$CG/jobs/cgroup.subtree_control" && echo "controllers on for jobs' children"
echo $((512*1024*1024)) > "$CG/jobs/memory.max" && echo "jobs/memory.max = $(cat "$CG/jobs/memory.max")"
echo 300 > "$CG/jobs/job-1/cpu.weight" && echo "job-1/cpu.weight = $(cat "$CG/jobs/job-1/cpu.weight")"
echo "job-1 controllers: $(cat "$CG/jobs/job-1/cgroup.controllers")"

echo "--- 3. norn run started inside job-1, self-start allowed (NORN_IN_SCOPE unset)"
STATE=$(mktemp -d)
( echo $BASHPID > "$CG/jobs/job-1/cgroup.procs"; unset NORN_IN_SCOPE; NORN_STATE_DIR=$STATE exec "$NORN" run --repo "$REPO" --policy "$POLICY" --agent scripted --script "$SCRIPT" ) > "$STATE/out.txt" 2>&1 &
PID=$!
sleep 1
echo "norn's cgroup while running: $(sed -n 's/^0:://p' /proc/$PID/cgroup 2>/dev/null || echo '(already ended)')"
wait $PID; echo "exit $?"; tail -2 "$STATE/out.txt"
ls "$CG/jobs/job-1"/ | grep -E '^norn' || echo "(no norn-* child in job-1: norn left it for a scope of its own)"

echo "--- 4. the same with NORN_IN_SCOPE=1 (no self-start)"
STATE2=$(mktemp -d)
( echo $BASHPID > "$CG/jobs/job-1/cgroup.procs"; NORN_IN_SCOPE=1 NORN_STATE_DIR=$STATE2 exec "$NORN" run --repo "$REPO" --policy "$POLICY" --agent scripted --script "$SCRIPT" ) > "$STATE2/out.txt" 2>&1
echo "exit $?"; tail -3 "$STATE2/out.txt"
ls "$CG/jobs/job-1"/ | grep -E '^norn' || echo "(no norn-* child in job-1)"
rm -rf "$STATE" "$STATE2"
