# The queue runner killed at each of its steps, `nix` preset

*2026-11-29, development machine (NixOS, kernel 7.1.8), norn at `5daf9e3` (B-018 fixed), debug build. Plan item D1 of `docs/v5-scope.md`. Command: `nix develop -c make eval-queue` (`QUEUE_RUNS=40`), the test `the_runner_killed_at_any_step_loses_no_job_and_runs_none_twice` in `tests/queue.rs`.*

## What one cell does

A fresh state folder with three jobs (the demo fix, `examples/scripts/fix-demo.toml`), `norn queue run --max 2` with `NORN_CRASH_AT` set to one of the runner's crash points for one of the three jobs; the runner sends itself SIGKILL there. The test then waits until no process with that state folder on its command line is left (the runs die with their runner, or the cell fails after 5 s), starts `norn queue run --max 2` again, and checks every job:

- its state is `completed`;
- exactly one execution that names the job made tool calls (so none ran twice);
- that execution's patch equals the patch of the same script run by hand.

| Point | Where the runner dies |
|---|---|
| Q1 | A job chosen to start, nothing written for it yet |
| Q2 | `started` (or `resumed`) recorded, the run not started |
| Q3 | The run just started |
| Q4 | The run ended, its end not recorded |
| Q5 | At a random moment up to 0.8 s after the job's run started (`NORN_CRASH_DELAY_US=800000`): while runs are making calls |

## Result

40 runs for each point and each of the three jobs: 120 cells per point.

| Point | Cells | Runner killed | Runs resumed after the restart | Jobs lost | Jobs run twice | Patches wrong |
|---|---|---|---|---|---|---|
| Q1 | 120 | 120 | 14 | 0 | 0 | 0 |
| Q2 | 120 | 120 | 4 | 0 | 0 | 0 |
| Q3 | 120 | 120 | 9 | 0 | 0 | 0 |
| Q4 | 120 | 120 | 23 | 0 | 0 | 0 |
| Q5 | 120 | 104 | 132 | 0 | 0 | 0 |

600 cells, 584 kills (in 16 Q5 cells the job's run ended before the random delay), 182 runs cut off and resumed, 0 failures, in 811 s. No process outlived its runner in any cell.

## The run before this one

The first full run, on `a97f713`, failed in one cell (Q5, job 2): the job ended `failed` with `Error: reading script …/script.toml … No such file or directory`. A random kill had landed between `workspace.created` and the saving of the run's script, a window in `norn run` itself that any run started by hand also had. That is B-018 (`docs/bugs.md`), fixed in `5daf9e3` (D-186); this run is on the fixed tree.

## What it does not show

- Power loss: the process is killed, the machine keeps running.
- Several runners on one queue: the second is refused by the lock (`one_runner_per_queue`), so it is not a case.
- `fhs`: `make test` runs the same test with one run per cell in CI.
