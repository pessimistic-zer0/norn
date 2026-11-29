# The queue's fair share and throughput (v5, M28, F4)

*Plan item F4 of `docs/v5-scope.md`; the benchmark is `bench/queue.sh` (D-184), part of `make bench`.*

## What is measured

- **CPU share by priority.** Two queued jobs, priority 10 and 30 (`cpu.weight` 100 and 300), each a busy loop of 8 s inside the sandbox, started together by one runner pinned to one CPU (`taskset -c 0`), so they compete. Each loop writes how many turns it made; the share is the priority-30 job's count over the sum. If the scheduler follows the weights the share is 0.75; with equal shares 0.50. Three repetitions.
- **Runs under a budget.** 12 demo jobs, `--max 4 --memory-mb 2048`, each policy allowing 512 MiB: the wall time for all of them.

## Results

### Ubuntu 24.04 in CI, kernel's own scheduler

CI run 46202964905 on `3607b7a`, job `release` (`make bench`, release build, `fhs` preset); raw files in `queue-fhs-ci/` (`queue.json`, `system.txt`: Intel Xeon 6975P-C, 4 threads, Linux 7.0.0-1018-aws). `sched_ext`: disabled.

| Repetition | Priority 10 | Priority 30 | Share of priority 30 |
|---|---|---|---|
| 1 | 22,026,452 | 71,855,512 | 0.765 |
| 2 | 23,508,475 | 70,830,702 | 0.751 |
| 3 | 22,828,532 | 69,958,651 | 0.754 |

12 of 12 demo jobs completed in 1.56 s.

### The development machine, sched_ext scheduler `scx_lavd`

`bench/queue.sh` with the release build (D-184): shares of the priority-30 job 0.501, 0.494, 0.488; 12 of 12 demo jobs in 2.13 s. E3, with two plain busy loops in cgroups and no norn, gave 0.497 to 0.501 here, and 0.750 three times on Debian 12's kernel in a VM (`experiments/m28-cpu-weight/`).

## What it shows

- Where the kernel's own scheduler runs, a job of priority 30 gets three times the CPU of one of priority 10 when they compete: 0.751 to 0.765 against an expected 0.75.
- Where a sched_ext scheduler replaces it, the weights may do nothing; the runner says so when it starts (D-182).
- The budget admitted four jobs of 512 MiB in 2,048 MiB, and all twelve ran.

## What it does not show

- Shares on more than one CPU, or with more than two jobs.
- Throughput of real work: the demo jobs take well under a second each.
