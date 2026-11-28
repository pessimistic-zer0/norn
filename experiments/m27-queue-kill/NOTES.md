# E1: a queue in SQLite, the runner killed at every step (v5, M27)

**Question.** With a start record written before each run, can `kill -9` of the runner at any step lose a job or start it twice?

**What it is.** `queue.py` is a model of the runner in Python, not norn: `queue.db` (SQLite, WAL, `synchronous=full`) with `jobs(id, state)` and `starts(job, execution)`. For each job the runner picks the execution id itself, writes it in the start record together with the state `started` (one transaction), and only then starts the child. The child stands in for `norn run`: it writes `executions/<id>/created`, waits up to 20 ms, then makes its effect `effects/<id>` with a rename (there or not). Started on an execution that exists, it only finishes what is missing, as `norn run --resume` does. The child is started with `PR_SET_PDEATHSIG = SIGKILL`, and checks its parent afterwards, so a dead runner leaves no child behind that is still about to start. A runner that starts again settles each `started` job from the record of *its* execution: finished → done; interrupted or never begun → started under the recorded id.

Crash points: R1 job chosen, nothing written; R2 start recorded, child not started; R3 child started; R4 child running; R5 child ended, `done` not written.

**How to run.** `python3 check.py 100 5` (100 runs per point, 5 jobs each, the crash during a random job, then a runner without a crash).

**Result** (`result.txt`, 2026-11-29, this machine):

| Point | Runs | Killed | Jobs lost | Jobs started twice |
|---|---|---|---|---|
| R1 | 100 | 100 | 0 | 0 |
| R2 | 100 | 100 | 0 | 0 |
| R3 | 100 | 100 | 0 | 0 |
| R4 | 100 | 100 | 0 | 0 |
| R5 | 100 | 100 | 0 | 0 |

**What it taught.**
- The runner choosing the execution id and recording it before the start means a restart never searches for "the execution of job 7": it opens the one folder the record names. A `job` field in `execution.created` is still written, for the views and as a check, but reconciling does not depend on finding it (D-182).
- The dangerous moment is a child still alive after its runner died: the next runner would resume the same execution beside it. In norn the execution's lock would refuse the second process, so the runner would have to wait; `PR_SET_PDEATHSIG` makes the orphan die with the runner, which releases the lock. The model's effects are made with a rename, so it would not have shown a second process on one execution; this point rests on reasoning and on the lock that already exists.
- Not shown: power loss (only the process is killed), several runners at once (the real runner holds a lock on the queue).
