# E4: what freezing a run with `cgroup.freeze` does to it (v5, M29)

**Question.** If a whole `norn run` (runtime and command) is frozen with `cgroup.freeze` in the middle of a command, what happens to it after the thaw?

D-181 chose pause at the next safe point between calls, so this was run to record why, not to choose. Only the command case was run. The cases of a model request and of the network proxy were not run: with a safe point, no request or connection is open while paused.

**How.** `run.sh <norn> <seconds>` inside a delegated scope: the demo repository, a policy that also allows `python3 -c` with `call_timeout_s = 10` (`policy.toml`), a script whose first call sleeps 4 s (`sleep.toml`). One second in, `job-1/cgroup.freeze` is set to 1; after the given seconds, to 0.

**Result** (`nix.txt`, 2026-11-29, this machine):

| Freeze | Call 1 | Whole run |
|---|---|---|
| 2 s | `exit 0, 4.0s` | 4.1 s |
| 15 s | `timed out, 16.0s` | 16.1 s |

The freeze took effect in 0.01 s. A frozen process shows as `S` (sleeping) in `/proc/<pid>/status`.

**What it taught.** The call timeout is wall-clock time, and the frozen time counts: a freeze longer than what is left of the timeout makes the call fail as "timed out" at once after the thaw, though the command did nothing wrong. A sleeping command loses nothing (its sleep ends on time, during the freeze), but a command that was computing would lose the frozen time from its budget. Pausing at a safe point has none of this: no call is running while paused (D-182).
