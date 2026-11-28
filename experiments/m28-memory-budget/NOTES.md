# E5: two jobs past a shared memory budget (v5, M28)

**Question.** With `memory.max` on the group that holds the jobs, and two jobs that together go past it, which process does the kernel kill, and what does norn record?

**How.** `run.sh <norn> [budget-mib]` inside a delegated scope: `jobs/` with `memory.max` = 300 MiB and swap off for it, two `norn run`s in `jobs/job-1` and `jobs/job-2`, each running one command that holds 200 MB for 3 s (the policy allows 512 MB per command, `policy.toml`, `alloc.toml`), then a read.

**Result** (`nix.txt`, 2026-11-29, this machine, three tries):

| Try | Job 1, call 1 | Job 2, call 1 | `jobs/memory.events` |
|---|---|---|---|
| 1 | `killed by signal 9, 0.1s` | `exit 0, 3.2s` | `oom 2 oom_kill 1` |
| 2 | `killed by signal 9, 0.1s` | `killed by signal 9, 0.1s` | `oom 3 oom_kill 2` |
| 3 | `killed by signal 9, 0.1s` | `killed by signal 9, 0.1s` | `oom 3 oom_kill 2` |

In every try the kernel killed the commands (the largest processes), never the norn runtime. Both runs went on to call 2 and completed. The kill is counted in the killed job's own `memory.events` (`oom_kill 1`), but its own `max` stays 0: the limit hit was the ancestor's.

**What it taught.**
- The budget works as a backstop, but what it kills is chosen by size, not by priority or age, and sometimes both jobs lose their command.
- norn records such a kill like any other: "killed by signal 9". The run is not harmed; the agent sees a failed command.
- So admission must keep the jobs inside the budget in the first place: a job starts only if its policy's `memory_mb` fits in what is left (F1). Each command is held to that limit by its own cgroup, so the kernel's backstop is reached only by what the limits do not count, the runtimes' own memory (D-182).
