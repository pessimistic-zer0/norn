#!/usr/bin/env bash
# The v5 trial with a model (D-189): the six inventory tickets as six queue
# jobs with the LLM agent and the local 4B model (llama-server on :8080 with
# three slots), two at a time (two server slots; attempt 1 with three slots and the cache in main memory was too slow, see attempt1/); the runner killed with kill -9 once two jobs
# have ended and others are under way, then started again. Each result is
# applied to a fresh clone and checked with check.sh against SOLUTIONS.md.
set -u
here=$(cd "$(dirname "$0")" && pwd); base=$here/..
N=$HOME/Desktop/agentos/target/debug/norn
st=$here/state
rm -rf "$st" "$here/clones"; mkdir -p "$here/clones"
norn() { "$N" --state-dir "$st" "$@"; }
export NORN_LLM_BASE_URL=http://127.0.0.1:8080/v1 NORN_LLM_MODEL=qwen3-vl-4b
. "$base/inventory-service/.venv/bin/activate"
for t in 101 102 103 104 105 106; do
  norn queue add -q --repo "$base/inventory-service" --policy "$base/run3/policy.toml" --task "$(cat "$base/run3/task-INV-$t.txt")" > /dev/null
done
date -Is > "$here/started.txt"
echo "== runner 1, killed once two jobs have ended and one is running"
systemd-run --user --scope -q -p Delegate=yes "$N" --state-dir "$st" queue run --max 2 > "$here/runner1.txt" 2>&1 &
pid=$!
while kill -0 "$pid" 2>/dev/null; do
  s=$(norn queue status)
  ended=$(echo "$s" | awk 'NR>1 && $2 != "queued" && $2 != "running" && $2 != "paused"' | wc -l)
  running=$(echo "$s" | awk 'NR>1 && $2 == "running"' | wc -l)
  if [ "$ended" -ge 2 ] && [ "$running" -ge 1 ]; then kill -9 "$pid"; echo "killed at $(date -Is)"; break; fi
  sleep 2
done
wait "$pid" 2>/dev/null
cat "$here/runner1.txt"
norn queue status | tee "$here/status-after-kill.txt"
echo "== runner 2"
systemd-run --user --scope -q -p Delegate=yes "$N" --state-dir "$st" queue run --max 2 2>&1 | tee "$here/runner2.txt"
norn queue status | tee "$here/status.txt"
date -Is > "$here/ended.txt"
echo "== each ticket on a fresh clone"
for j in 1 2 3 4 5 6; do "$here/check.sh" "$j"; done 2>&1 | tee "$here/result.txt"
( cd "$base/inventory-service" && git status --short | wc -l | xargs echo "files changed in the original project:" ) | tee -a "$here/result.txt"
