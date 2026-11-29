# M27 — A queue that survives a crash

| | |
|---|---|
| Weeks in the plan | v5 (D-181); no week plan |
| Started / finished | 2026-11-29 / 2026-11-29 |
| Commits | `34815ce` (experiments, D-182), `52fe147` (M27, D-183); tag `m27` on `52fe147` |
| Status | Done. Verified on both presets and Debian 12 by CI run 46202763444 on `52fe147` |

Write this document for a reader who is new to Rust and Linux internals. Plain words first, the real term next to it.

## 1. Aim

Until now every `norn run` was started by hand, and nothing decided how many ran at once or kept track of them if the shell that started them died. M27 adds a **queue**: jobs written to a file in the state folder, and a **runner**, `norn queue run`, that starts them by priority, at most K at a time, each as an ordinary `norn run`. The runner can be killed with `kill -9` at any moment; started again, it settles every job from the record and goes on, and no job is lost or run twice. It touches no part of the five except through the front door: each job is a normal execution, with its own event log, checkpoints and recovery.

## 2. Requirements

From `docs/v5-scope.md`, M27 (Q1 to Q5).

| Requirement | Met? | Evidence (command and result) |
|---|---|---|
| Q1 `norn queue add --repo --policy (--script \| --task) [--priority]`, written to `queue.db` | Yes, `nix` | `tests/queue.rs`: every test adds jobs this way; the policy and script are copied into `queue/jobs/<n>/` |
| Q2 `norn queue run [--max K]`: by priority, then age; one runner per state folder | Yes, `nix` | `at_most_k_jobs_run_at_once_highest_priority_first`: five jobs, K = 2; never more than 2 at once and the two did overlap; started 3 (priority 90), 5 (50), then 1, 2, 4. `one_runner_per_queue`: a second runner is refused while the lock is held |
| Q3 the start is recorded before the run; the run records its job in `execution.created` | Yes, `nix` | The runner chooses the execution id and records it (`started`) before it starts the child (`norn run --execution-id X --job N`). Every test checks that each job's execution names it (`"job": N`) |
| Q4 a runner that starts again settles each job from the record | Yes, `nix` | `the_runner_killed_at_any_step_loses_no_job_and_runs_none_twice`: the runner killed at each of five points during each of three jobs; with `NORN_QUEUE_KILL_RUNS=4`, 60 cells, 57 kills; every job ended `completed`, exactly one execution per job made calls, its patch is the patch of a run by hand; no process of a killed runner outlived it |
| Q5 `norn queue status`, `norn queue cancel` (queued: dropped; running: stopped at its next safe point) | Yes, `nix` | `cancel_drops_a_queued_job_and_stops_a_running_one_between_calls`: the queued job never gets an execution; the running one finishes the call under way, makes no other, and ends `cancelled` |
| Every existing test passes unchanged | Yes | `nix develop -c make test`: 301 passed, 0 failed; CI run 46202763444: Debian 12 `passed 301 failed 0` |
| CI green on both presets and Debian | Yes | CI run 46202763444 on `52fe147`: `fhs`, `fhs-apparmor`, `debian`, `release` all green |

## 3. What you need to know first

**A job and its execution.** A job is a line in the queue: what to run (repository, policy, agent, script or task) and its priority. When it runs, it becomes an execution, exactly like one started by hand, with its own folder, log and patch. The queue only adds a record of which execution belongs to which job.

**Intent before effect, again.** Design rule 3 says: write down what you are about to do, make sure it is on disk, then do it. The runner follows the same rule one level up. It chooses the execution's id, writes "job 4 started as execution X" into `queue.db`, and only then starts `norn run --execution-id X`. If it is killed at any point, the next runner reads that line and looks in the one folder it names.

**Settling from the record.** After a crash the runner does not guess. For each job recorded as started it looks at execution X: no folder means the run never began, so it is started (under the same id); a folder without `workspace.created` means it stopped during setup, before any call, so it is started again under a new id; a log without `execution.finished` means it was cut off, so it is resumed (`norn run --resume X`), which runs recovery first; `execution.finished` means it ended, and the job is marked with its status.

**Dying with the parent.** If the runner dies but a child `norn run` lives on, the next runner might start a second process on the same execution. Linux can send a process a signal when its parent dies: `prctl(PR_SET_PDEATHSIG, SIGKILL)`. Each child asks for that, so it dies with its runner. (And the execution's lock would refuse a second process anyway.)

**A safe point.** A moment between two tool calls, when the last call is settled and the next is not yet asked for. Nothing is half done there, so stopping there needs no recovery. `norn queue cancel` uses one: it leaves a one-word file `control` in the execution's folder, and the run reads it before it asks its agent for the next action.

## 4. Experiments

| Experiment | What it tried | What happened | What it taught |
|---|---|---|---|
| `m27-queue-kill` (E1) | A model of the runner in Python, killed at five points, 100 times each | 500 kills: 0 jobs lost, 0 started twice | Record the chosen execution id before the start; the child dies with the runner |
| `m28-cgroup-nesting` (E2) | `norn run` inside a child cgroup that a runner made | It refused (or, with self-start, escaped to a scope of its own): systemd answers `Delegate=no` for a name it does not know | Ask systemd only about unit names (D-182) |
| `m28-cpu-weight` (E3) | `cpu.weight` 100 against 300 | On this machine 50:50: the `scx_lavd` sched_ext scheduler ignores weights | Fair share depends on the scheduler; the runner says when it may not hold |
| `m29-freeze` (E4) | Freezing a whole run with `cgroup.freeze` mid-command | 15 s frozen: a 4 s command ended "timed out" | Pause at a safe point, not by freezing |
| `m28-memory-budget` (E5) | Two runs past a shared `memory.max` | The kernel killed commands, never norn; recorded as "killed by signal 9" | Admit by the policies' limits; the kernel limit is only a backstop |

## 5. What was built

| File | Purpose |
|---|---|
| `src/queue.rs` (new) | `Queue` (the file, `add`, `jobs`, `cancel`), `run` (the runner), `settle`, `exec_state`, `JobGroups` (cgroups), `render_status` |
| `src/control.rs` (new) | `ask`, `read`: a request to a run, taken at a safe point |
| `src/runtime.rs` | `RunOptions::execution_id` and `job`; `drive` checks for a request before each action |
| `src/log.rs` | `job` on `execution.created` |
| `src/workspace.rs` | `check_execution_id`, `ExecDir::control` |
| `src/sandbox/cgroup.rs` | Ask systemd only about unit names (D-182) |
| `src/main.rs` | `norn queue add/run/status/cancel`; `norn run --execution-id --job` |
| `tests/queue.rs` (new) | Six tests: K at a time and priority, memory budget, a job that cannot start, cancel, one runner, the kill cells |
| `docs/event-schema.md` | The `job` field |

```text
state/
├── queue/
│   ├── queue.db         jobs (what to run) + events (added, started, resumed, ended, failed, cancel_asked, cancelled)
│   ├── lock             held by the one runner
│   └── jobs/<n>/        policy.toml, script.toml (copied at add), out.txt (what the run printed)
└── executions/<id>/     as before; execution.created has "job": n; `control` holds a request

delegated cgroup/
├── norn-runtime/        the runner itself
└── norn-queue-<pid>/    memory.max = --memory-mb
    └── job-<n>/         cpu.weight = 10 × priority; `norn run` makes its per-call groups in here
```

## 6. The code, explained

**`Queue::open` and the two tables.** `jobs` holds what each job runs and never changes after `add`. `events` is append-only: `added`, `started` and `resumed` (with the execution id), `ended` (with the run's status), `failed` (with a reason), `cancel_asked`, `cancelled`. `Queue::jobs` reads every event in order and folds them into a `JobState`; a kind it does not know (from a later version) is skipped. The file uses WAL and `synchronous=FULL`, like the event log, and a busy timeout, because `norn queue add` and `cancel` write while a runner does.

**`Queue::add`.** Checks the repository, the priority (1 to 100) and the policy, loads the script, then in one `BEGIN IMMEDIATE` transaction inserts the job, writes `policy.toml` and `script.toml` into `queue/jobs/<n>/` (with `fsync`), and inserts `added`. If it is cut off before the commit, the job does not exist and the next job with the same number overwrites the files.

**`run`: the runner's loop.** It takes the queue's lock (`flock`; a second runner is refused), makes its cgroups, and first settles every job a runner before it left as running. Then, every 100 ms: it collects children that ended (`Child::try_wait`, which never blocks) and settles each; leaves a cancel request in any running job's folder that now exists; and starts jobs while fewer than K run and the next one fits the memory budget. Jobs already begun (to resume) come first, then queued ones by priority and age. The order is strict: if the next job does not fit now, no job after it is started in its place, so a large job is not passed over for ever. A job that could never fit (its policy's limit is above `--memory-mb`) is skipped with a note and stays queued. The runner returns when nothing is running and nothing can start.

**`settle`: the record decides.** Given the job, its execution id and, if this runner saw it, how the child ended:

```rust
if let ExecState::Finished { status } = &state { record "ended"(status) }
else if the child exited with its own error (code 1..127) { record "failed"(its last lines) }
else if the job was started MAX_STARTS times { record "failed" }
else match state {
    Missing          => start again under the same id,
    SetupUnfinished  => start again under a new id,
    Interrupted      => resume,
}
```

"Killed" (a signal, or an exit code of 128 or more, which is how norn's own signal handler exits) and "no exit seen" (the runner itself died) both mean "try again"; an ordinary error does not, because starting the same run again would fail the same way. A job whose cancel was asked and whose run never began is marked cancelled instead.

**`spawn`.** Starts `norn --state-dir S run …` with `NORN_IN_SCOPE=1` (it is already in a delegated cgroup) and without the runner's fault-injection settings. Between `fork` and `exec` (`Command::pre_exec`) the child writes `0` into its job group's `cgroup.procs`, which moves it there, then asks for `PR_SET_PDEATHSIG` and checks that its parent is still the runner: if the runner died just before, no signal would ever come, so the child exits. Only plain system calls are made there, on a path prepared before the fork: after `fork` in a program with threads, even allocating memory could hang.

**`JobGroups`.** `CgroupRoot::init` (the same code `norn run` uses) puts the runner into `norn-runtime` and enables the controllers. The runner then makes `norn-queue-<pid>` beside it, with `memory.max` set to the budget (and swap off when there is a budget, E5), and `job-<n>` per job with `cpu.weight` = 10 × priority, so the default priority 10 gives the kernel's default weight 100. Groups left by runners whose process is gone are removed; groups of live runners are never touched (several runners of different state folders may share one cgroup, as the tests do).

**`control::read` in `drive`.** At the top of the agent loop, before `next_action`:

```rust
if crate::control::read(&gw.dir) == Some(crate::control::Request::Cancel) {
    break ("cancelled".to_string(), "cancelled from outside (`norn queue cancel`) between two calls".to_string());
}
```

The run then finishes as always (patch, `execution.finished` with status `cancelled`). The file is never deleted: a run killed after reading it and resumed reads it again.

**`--execution-id` in `runtime::create`.** The id is checked (`check_execution_id`: letters, digits and `-`, as it becomes a folder name) and the folder is made with `create_dir`, not `create_dir_all`: if it exists, the run stops. So a chosen id can never make a run write into another run's execution.

**Rust features met here.** `std::os::unix::process::CommandExt::pre_exec` (code run in the child between `fork` and `exec`; `unsafe`, because of the limits above). `ExitStatusExt::signal`. `Option::is_none_or`. `rusqlite::TransactionBehavior::Immediate`. `BTreeMap` for jobs kept in number order.

## 7. Decisions made

| Entry | Decision | Discarded alternatives |
|---|---|---|
| D-182 | After the experiments: the runner chooses and records the execution id; children die with the runner; systemd asked only about unit names; pause at a safe point; admission by the policies' limits | Finding a job's run by its `job` field; freezing |

## 8. Problems hit

- **`norn run` would not stay in a job's cgroup** (E2): fixed before building on it (D-182).
- **`cpu.weight` had no effect on this machine** (E3): a sched_ext scheduler. Not a bug in norn; recorded, and said by the runner.

## 9. How to run it

```sh
nix develop -c systemd-run --user --scope -p Delegate=yes cargo test --test queue
NORN_QUEUE_KILL_RUNS=4 nix develop -c systemd-run --user --scope -p Delegate=yes cargo test --test queue the_runner_killed -- --nocapture
norn queue add --repo examples/demo-repo --policy policies/nix.toml --script examples/scripts/fix-demo.toml --priority 50
norn queue run --max 2
norn queue status
norn queue cancel 3
```

## 10. What this milestone does not do

- Fair share and the memory budget are built (they are a few lines in `JobGroups`) but measured in M28.
- Pause: M29.
- A daemon: the runner is a foreground process; it ends when nothing is left to start (D-181).

## 11. Check your understanding

1. Why does the runner choose the execution's id itself instead of letting `norn run` make one?
2. The runner is killed just after recording "started" and before starting the child. What does the next runner find, and what does it do?
3. What is the difference between an execution "stopped during setup" and one "interrupted", and why is only the second resumed?
4. Why must a child die with its runner? What would happen otherwise, and what in norn would stop the worst of it anyway?
5. Why does `norn queue cancel` not just send the run a signal?
6. Why is a job's policy copied into the queue when it is added?
7. Why was `norn run` refused inside a job's cgroup before D-182, and why is checking the folder's name enough?
