# M28 — Admission control and fair share

| | |
|---|---|
| Weeks in the plan | v5 (D-181); no week plan |
| Started / finished | 2026-11-29 / 2026-11-29 |
| Commits | `52fe147` (the mechanism, with M27, D-183), `3607b7a` (the evidence, D-184); tag `m28` on `3607b7a` |
| Status | Done. Verified on both presets and Debian 12 by CI run 46202964905 on `3607b7a`. Fair share measured on Ubuntu (CI) and Debian 12 (VM); not effective on the development machine's sched_ext scheduler (E3) |

Write this document for a reader who is new to Rust and Linux internals. Plain words first, the real term next to it.

## 1. Aim

With a queue, several runs share one machine. M28 decides how much of it they get. **Admission control**: at most K runs at once, and a run starts only if its memory fits in a budget. **Fair share**: when the CPU is busy, a job of higher priority gets more of it. Both use cgroups, which norn already uses for every command, one level up: a group per job under a group for all jobs.

## 2. Requirements

From `docs/v5-scope.md`, M28 (F1 to F4) and §7.

| Requirement | Met? | Evidence (command and result) |
|---|---|---|
| F1 `--max K`, `--memory-mb M`: a job starts only if its policy's `limits.memory_mb` fits in what is left | Yes, `nix` | `tests/queue.rs`: `at_most_k_jobs_run_at_once_highest_priority_first` (K = 2: never more than 2); `the_memory_budget_holds_back_jobs_that_do_not_fit` (three 400 MiB jobs in 1,000 MiB: never more than 2 at once; a 4,000 MiB job stays queued, with a note) |
| F2 each job in its own cgroup with `cpu.weight` from its priority; commands keep their per-call groups one level deeper | Yes, `nix` | `each_job_runs_in_its_own_cgroup_with_its_weight_under_the_budget`: the runs of priority 30 and 7 sit in `job-1` and `job-2` with `cpu.weight` 300 and 70; groups gone afterwards. E2 and the fix of D-182 |
| F3 the jobs' group has `memory.max` = M | Yes, `nix` | The same test: `memory.max` of `norn-queue-<pid>` is 700 MiB in bytes. E5: what the kernel does past it |
| F4 a benchmark: CPU share between priorities; runs under a budget | Yes | `docs/results/queue-share.md`: on Ubuntu (CI run 46202964905) priority 30 got 0.765, 0.751, 0.754 of one CPU against priority 10 (expected 0.75); 12 demo jobs at `--max 4 --memory-mb 2048` in 1.56 s |
| §7 higher priority gets more CPU when the machine is busy, by a measured amount | Yes on a stock kernel; no on this machine | Above; here the sched_ext scheduler `scx_lavd` gives 50:50 (E3), and the runner says so |
| CI green on both presets and Debian | Yes | CI run 46202964905 on `3607b7a`: all four jobs green |

## 3. What you need to know first

**cgroup v2 limits on a parent.** A cgroup is a folder; its limits hold for every process in it and in all its child folders together. So `memory.max` on the jobs' group caps all jobs at once, while each command still has its own `memory.max` from its policy.

**`cpu.weight`.** A number from 1 to 10,000 (default 100). When groups that are siblings all want the CPU, each gets time in proportion to its weight; when the CPU is idle, weights change nothing. norn gives a job ten times its priority, so the default priority 10 is the default weight.

**A scheduler can ignore it.** The *scheduler* is the part of the kernel that decides which process runs next. Linux can load another one written as a BPF program (*sched_ext*). Such a scheduler follows its own rules; `scx_lavd`, on the development machine, does not follow cgroup weights.

**Admission in strict order.** Jobs are taken by priority, then age. If the next one does not fit in the budget now, none after it starts in its place: a big job would otherwise wait for ever behind a stream of small ones.

## 4. Experiments

| Experiment | What it tried | What happened | What it taught |
|---|---|---|---|
| `m28-cgroup-nesting` (E2) | `norn run` in a child group a runner made | Refused, or left for its own scope, until D-182 | Ask systemd only about unit names |
| `m28-cpu-weight` (E3) | Weights 100 against 300 on one CPU | 50:50 here (sched_ext); 3:1 measured later on Ubuntu by the benchmark | Record the scheduler with every CPU number |
| `m28-memory-budget` (E5) | Two runs past a shared `memory.max` | The kernel killed commands by size, never norn | Admit by the policies' limits; the kernel limit is a backstop |

## 5. What was built

| File | Purpose |
|---|---|
| `src/queue.rs` | `JobGroups` (the groups, weight, budget, cleanup), admission in `run`, `sched_ext()` (built with M27, D-183) |
| `src/sandbox/cgroup.rs` | `is_systemd_unit` (D-182) |
| `bench/queue.sh` (new), `bench/run.sh`, `bench/summarize.py` | Benchmark 4 and its summary section (D-184) |
| `tests/queue.rs` | The cgroup test |
| `docs/results/queue-share.md`, `queue-fhs-ci/` | The numbers |

## 6. The code, explained

**`JobGroups::new`.** Calls `CgroupRoot::init` (which moves the runner into `norn-runtime` and enables the controllers), removes groups of runners whose process is gone, makes `norn-queue-<pid>`, enables `memory pids cpu` for its children, writes `memory.max` (the budget in bytes, or `max`) and, with a budget, `memory.swap.max = 0`, so the budget means memory and not memory plus swap.

**`JobGroups::make`.** `job-<n>` with `cpu.weight` = 10 × priority. The child moves itself into it before `exec` (M27, `spawn`).

**Admission in `run`.** `fits(mb, used)` is true without a budget, or if `used + mb ≤ M`. A job that does not fit even when nothing runs is skipped with a note; otherwise the loop stops at the first job that does not fit now.

**`bench/queue.sh`.** Two jobs whose only call is `python3 -c` counting loop turns for 8 s and writing the count to `src/count.txt`; `taskset -c 0` on the runner, which its children inherit; the counts read from the executions' workspaces. Then twelve demo jobs timed with `date`. JSON out; `summarize.py` writes the table.

**Rust features met here.** None new.

## 7. Decisions made

| Entry | Decision | Discarded alternatives |
|---|---|---|
| D-182 | systemd asked only about unit names; admission by limits with the kernel limit as backstop; say when sched_ext runs | Relying on the kernel limit alone; promising fair share everywhere |
| D-184 | A test of what norn writes; a benchmark of what the kernel does, recording the scheduler | A test asserting 3:1 (would fail for a reason outside norn) |

## 8. Problems hit

- **Weights did nothing on the development machine** (E3): a sched_ext scheduler. Measured on Ubuntu instead; the runner warns.
- **A second stock-kernel measurement** (`ci/debian-vm.sh` with `VM_COMMAND`, D-182) waited for QEMU, which is not in the dev shell and took about 20 minutes to download; then E3 gave 0.750 three times on Debian 12's kernel.

## 9. How to run it

```sh
nix develop -c systemd-run --user --scope -p Delegate=yes cargo test --test queue each_job
nix develop -c make bench          # section 4 of docs/results/bench-<preset>/summary.md
norn queue run --max 3 --memory-mb 2048
```

## 10. What this milestone does not do

- Change the scheduler (needs root) or pin jobs to CPUs.
- Count the runtimes' own memory in admission: only the policies' limits are counted; the kernel's limit catches the rest (E5).

## 11. Check your understanding

1. Why does a `memory.max` on the jobs' group not replace the per-command `memory.max`?
2. Two jobs of priority 10 and 30 run on an idle machine with many CPUs. How much CPU does each get, and why?
3. Why does the benchmark pin the runner to one CPU?
4. Why is the share measured inside the sandbox, by the commands themselves, and not from `cpu.stat`?
5. Why does admission stop at the first job that does not fit, instead of starting a smaller one behind it?
6. Why is there no test that asserts the 3:1 split?
