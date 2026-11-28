#!/bin/sh
# Benchmark 4 (v5, M28, F4): the queue.
#  a) CPU share by priority: two jobs, priority 10 and 30 (cpu.weight 100
#     and 300), each running a busy loop for 8 s, started together by one
#     runner pinned to one CPU so that they compete. Each loop counts its
#     turns and writes the count into its workspace; the share is the
#     priority-30 job's count over the sum. Three repetitions.
#  b) Runs sustained under a budget: 12 demo jobs, --max 4, --memory-mb 2048
#     (each policy allows 512 MiB): wall time for all of them.
# Usage: bench/queue.sh <bin-dir> <out-dir> <preset> <scratch>   (called by bench/run.sh)
set -eu
bin=$1 out=$2 preset=$3 scratch=$4
norn=$bin/norn
policy=$scratch/queue-policy.toml
sed 's/^  \["pytest"\],/  ["pytest"],\n  ["python3", "-c"],/' "policies/$preset.toml" > "$policy"
grep -q '"python3", "-c"' "$policy" || { echo "the preset's exec list changed; update bench/queue.sh" >&2; exit 1; }
cat > "$scratch/busy.toml" <<'TOML'
task = "busy for 8 s, then write the count"
[[step]]
tool = "exec"
argv = ["python3", "-c", "import time\nn = 0\nend = time.monotonic() + 8\nwhile time.monotonic() < end:\n    n += 1\nopen('src/count.txt', 'w').write(str(n))"]
TOML
sched=$(cat /sys/kernel/sched_ext/state 2>/dev/null || echo "not present")
ops=$(cat /sys/kernel/sched_ext/root/ops 2>/dev/null || true)
count() { cat "$1/executions/$("$norn" --state-dir "$1" queue status | awk -v j="$2" '$1 == j {print $5}')/work/src/count.txt"; }
{
  echo "{"
  echo "  \"sched_ext\": \"$sched${ops:+ ($ops)}\","
  echo "  \"share\": ["
  for rep in 1 2 3; do
    st=$scratch/share-$rep
    "$norn" --state-dir "$st" queue add -q --repo examples/demo-repo --policy "$policy" --script "$scratch/busy.toml" --priority 10 > /dev/null
    "$norn" --state-dir "$st" queue add -q --repo examples/demo-repo --policy "$policy" --script "$scratch/busy.toml" --priority 30 > /dev/null
    taskset -c 0 "$norn" --state-dir "$st" queue run --max 2 -q 2> /dev/null
    a=$(count "$st" 1) b=$(count "$st" 2)
    sep=","; [ "$rep" = 3 ] && sep=""
    echo "    {\"priority_10\": $a, \"priority_30\": $b}$sep"
  done
  echo "  ],"
  st=$scratch/throughput
  i=0; while [ $i -lt 12 ]; do
    "$norn" --state-dir "$st" queue add -q --repo examples/demo-repo --policy "policies/$preset.toml" --script examples/scripts/fix-demo.toml > /dev/null
    i=$((i + 1))
  done
  t0=$(date +%s.%N)
  "$norn" --state-dir "$st" queue run --max 4 --memory-mb 2048 -q 2> /dev/null
  t1=$(date +%s.%N)
  done_jobs=$("$norn" --state-dir "$st" queue status | awk '$2 == "completed"' | wc -l)
  echo "  \"throughput\": {\"jobs\": 12, \"max\": 4, \"memory_mb\": 2048, \"completed\": $done_jobs, \"seconds\": $(awk -v a="$t1" -v b="$t0" 'BEGIN{printf "%.2f", a-b}')}"
  echo "}"
} > "$out/queue.json"
cat "$out/queue.json"
