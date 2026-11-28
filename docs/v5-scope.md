# norn v5 — Scope

*Drafted 2026-11-29 (D-179); approved by Prince the same day (D-181). Road map: D-137 (v5 is the first part of Phase 5 of the spec: scale). Builds on the sketch of D-131.*

**Status: approved; this is the plan for v5.** All four milestones, with the recommended answer to each question of §8: no daemon, pause at the next safe point with the slot given back, a scripted and local trial, version 1.4.0. Changes after the experiments are marked with their decision (D-182 onwards).

## 1. In one paragraph

Today every `norn run` is a process of its own. Several can run at once, but nothing decides how many, in what order, or how they share the machine: start ten and they fight for the CPU and memory, and a crash of the shell that started them loses track of which ran. v5 adds the first step of scale, on one machine and without a server. A **queue** of runs that survives `kill -9` and never starts a job twice. **Admission control**: at most K runs at once, within a memory budget. **Fair share** of the CPU between running jobs by priority, with the cgroups norn already uses. And **pause and unpause** of a run. As in every earlier version, a crash must not lose a job or run its effects twice, and that is what the tests check.

## 2. Words used here

| Term | Plain meaning |
|---|---|
| Job | One run waiting in the queue: a repository, a policy, an agent with its task, a priority |
| Queue | The list of jobs, kept in a file in the state folder, with each job's state |
| Runner | `norn queue run`: the process that takes jobs from the queue and starts them, at most K at a time |
| Admission control | Deciding whether a job may start now (a free slot, enough of the memory budget) |
| Fair share | Each running job gets CPU time in proportion to its weight, when the machine is busy |
| `cpu.weight` | The cgroup v2 setting that does that: a job with weight 300 gets three times the CPU of one with 100, when both want it |
| Freezer | `cgroup.freeze`: the kernel stops every process in a cgroup until it is thawed, without them noticing anything but lost time |
| Safe point | A moment between two tool calls, when no effect is half done |

## 3. What is in v5

### M27 — A queue that survives a crash

| # | Item | Notes |
|---|---|---|
| Q1 | `norn queue add --repo R --policy P (--script S \| --task T) [--priority N]`: a job, written to `queue.db` in the state folder | SQLite, like the event log; append-only events per job |
| Q2 | `norn queue run [--max K]`: takes queued jobs by priority, then age; starts each as `norn run` | One runner per state folder, held by a lock like an execution's |
| Q3 | Before a job's run starts, its start is recorded (intent before effect, design rule 3); the run records its job id in `execution.created` | So after a crash the runner finds each job's execution by the job id, never by guessing. *D-182: the runner chooses the execution id and records it; after a crash it opens that folder. The `job` field stays, for the views* |
| Q4 | A runner that starts again reconciles: a job recorded as started whose execution is interrupted is resumed (`norn run --resume`); one whose execution finished is marked done; one with no execution was never started and is started | The same rule as for an uncertain call: settle from the record, then go on |
| Q5 | `norn queue status`, `norn queue cancel <job>` (a queued job is dropped; a running one is stopped at its next safe point) | |

### M28 — Admission control and fair share

| # | Item | Notes |
|---|---|---|
| F1 | `--max K` running jobs, and `--memory-mb M`: a job starts only if its policy's `limits.memory_mb` fits in what is left of M | The budget is the policies' own limits, which the sandbox already enforces per call |
| F2 | Each running job in its own cgroup under the runner's, with `cpu.weight` from its priority | Experiment E2 and E3. Commands inside keep their per-call cgroups, now one level deeper. *D-182: `norn run` asks systemd only about unit names, else it left the job's group; a sched_ext scheduler may ignore weights, and the runner says so* |
| F3 | The runner's cgroup gets `memory.max` = M, so the jobs together cannot exceed the budget | E5: what the kernel does when they try |
| F4 | A benchmark from the spec's list: executions sustained under a fixed budget, and how CPU time is shared between priorities | `docs/results/`; a number only if a script produces it |

### M29 — Pause and unpause

| # | Item | Notes |
|---|---|---|
| P1 | `norn pause <id>`: the run stops at its next safe point, writes `execution.paused`, and waits; `norn unpause <id>` lets it go on, after `execution.unpaused` | Question 3. Through MCP: a paused execution answers each call with "paused", like "waiting for approval" |
| P2 | Paused jobs keep their slot or give it back (the runner may start another job) | Question 3 too |
| P3 | Recovery: a paused run that is killed is an interrupted run like any other; `norn run --resume` asks whether to stay paused | Nothing is half done at a safe point, so nothing new to reconcile |

### M30 — Evidence and release

| # | Item | Notes |
|---|---|---|
| D1 | Kill cells for the queue: the runner killed before and after recording a start, while starting the run, while jobs are running; then started again | No job lost, none started twice, every effect of every job at most once (the existing invariants, per execution) |
| D2 | Security cases: a job cannot read another job's workspace or log; a job's agent cannot add, cancel or pause jobs (the queue file is outside every sandbox, design rule 9) | Both presets |
| D3 | A trial: the six inventory tickets as six jobs with K = 3, a scripted or local agent, one runner killed half-way and started again | Each ticket checked as in M13 and M18 |
| D4 | Documents (threat model: several jobs on one machine; recovery semantics: the queue), CHANGELOG, release | Version: question 5 |

## 4. Experiments before building

| # | Question | How |
|---|---|---|
| E1 | A queue in SQLite with a start record before the run: killed with `kill -9` between every step, is a job ever lost or started twice? | A 100-line runner and a dummy job; kill at each point many times. `experiments/m27-queue-kill` |
| E2 | Can the runner make one child cgroup per job inside its delegated scope, and does `norn run` still make its per-call cgroups inside that, one level deeper? | Today `norn run` reads its cgroup from `/proc/self/cgroup` and starts itself again in a scope of its own only when that cgroup cannot be used (D-105); check that a job's child cgroup counts as usable, and that per-call cgroups work one level deeper. `experiments/m28-cgroup-nesting` |
| E3 | Does `cpu.weight` 100 against 300 give about one to three of the CPU to two busy jobs, on this machine and in CI? | Two busy loops in two child cgroups, ten seconds, read `cpu.stat`. `experiments/m28-cpu-weight` |
| E4 | What breaks if a run is frozen with `cgroup.freeze` in the middle of a command, an LLM request, an `ext.call`, or the network proxy? | Freeze for 60 s at each; watch the call timeout, the model's HTTP timeout, the proxy. Decides between freezing and safe points (question 3). `experiments/m29-freeze` |
| E5 | With `memory.max` on the runner's cgroup and two jobs that together go past it, which process does the kernel kill, and what does norn record? | Two jobs that allocate; read `memory.events`. `experiments/m28-memory-budget` |

## 5. What is not in v5

- **A daemon with an API**, and the SDKs on it (Phase 4 in the spec): question 2. The runner is an ordinary process, started and stopped by a person.
- **Remote workers**, leases, fencing, PostgreSQL, shared blob storage (spec §9.15): a distributed system of its own, later if ever.
- **Agents that talk to each other** through the runtime (spec §9.14): later.
- **Organisation-wide policies**: later.
- **Queued MCP sessions**: an MCP client starts its own session when it wants; it is not a job.
- **Limits per model server** (how many requests one local model can serve at once): parked; K is the only limit.

## 6. What changes, and what does not

- **Changes:** a queue file and its lock in the state folder; one optional field (`job`) on `execution.created`; two new events (`execution.paused`, `execution.unpaused`); new commands (`queue`, `pause`, `unpause`). Runs started by the queue sit one cgroup level deeper.
- **Unchanged:** the five parts and the ten design rules; one crate, synchronous Rust with threads (the runner waits on child processes, no async runtime); `norn run` alone works as today; every 1.x file stays readable.
- **Dependencies:** none expected.

## 7. How v5 counts as done

- Every existing test passes unchanged; `norn run` without a queue behaves as before.
- With the queue: at most K jobs run at once; none goes over the memory budget; higher priority gets more CPU when the machine is busy, by a measured amount.
- The queue kill cells pass: no job lost, none started twice, the per-execution invariants still hold.
- Pause stops a run between calls and unpause lets it go on, also through a crash.
- The trial is recorded; CI is green on both presets and Debian.

## 8. Questions only Prince can answer (answered: D-181, the recommended answer to each)

1. **Approve the scope:** all four milestones, or a smaller v5. For example M27 alone (the queue and K at a time), which is most of the use.
2. **A daemon?** No daemon in v5: the runner is a foreground process anyone can start again (recommended; synchronous Rust stays, nothing listens on a socket). Or a local daemon with an API now, which brings an async runtime (spec: Tokio), a socket to protect, and the SDKs closer; about the size of v5 again.
3. **Pause:** at the next safe point between calls (recommended; nothing is half done, and recovery needs nothing new). Or freeze at once with `cgroup.freeze`, which also stops a command mid-way but may break timeouts and connections (E4 measures that). Or both, safe point by default. And should a paused job give its slot to another job (recommended: yes)?
4. **The trial's agent:** the scripted agent and a local model (recommended: no account needed), or Claude Code through MCP as six queued sessions, which needs `norn mcp` to become a job (not in this draft).
5. **Version:** everything new is optional, so semantic versioning gives **1.4.0** (recommended).
