# M30 — Evidence and release of v5 (1.4.0)

| | |
|---|---|
| Weeks in the plan | v5 (D-181); no week plan |
| Started / finished | 2026-11-29 / 2026-11-29 |
| Commits | `5daf9e3` and `f0ba36a` (B-018, D-186), `05cedfe` (M30 and release, D-187); tags `m30`, `v1.4` there (D-188) |
| Status | Done. Verified on both presets and Debian 12 by CI run 46209205667 on `05cedfe` |

Write this document for a reader who is new to Rust and Linux internals. Plain words first, the real term next to it.

## 1. Aim

Show that v5 does what it says, write it down, and release it. Kill the queue's runner at each of its steps many times; attack the queue from inside a job; run the six inventory tickets as queue jobs with a kill half-way; run the old suites again on the new tree; then the documents and version 1.4.0. On the way the kill cells found a bug in `norn run` itself (B-018).

## 2. Requirements

From `docs/v5-scope.md`, M30 (D1 to D4) and §7.

| Requirement | Met? | Evidence (command and result) |
|---|---|---|
| D1 kill cells for the queue: no job lost, none started twice, every effect at most once | Yes, `nix` | `make eval-queue`, `docs/results/queue-kill-nix.md`: 600 cells at 5 points, 584 kills, 182 runs resumed; every job `completed`, one execution with calls per job, its patch equal to a run by hand. The first full run found B-018 |
| D1, the existing invariants per execution | Yes, `nix` | `make eval-recovery`, `docs/results/recovery-200-nix-v5.md`: 4,800 runs through norn's agents, 4,800 through MCP, 4,800 with the network on, 1,600 each for `fs.edit`, `fs.delete`, `ext.call`: 0 invariant violations, 0 duplicated effects |
| D2 security: a job cannot read another job's workspace or log; a job's agent cannot add, cancel or pause jobs; both presets | Yes, `nix`; `fhs` by CI | `a_queue_job_cannot_reach_other_jobs_or_the_queue`; `make eval-security`, `docs/results/security-v5-nix.md`: 37 cases, both front doors, 0 escapes |
| D3 the six tickets as six jobs, K = 3, a runner killed half-way and started again, each ticket checked | Yes | `docs/results/v5-trial-nix.md`: two jobs cut off mid-command and resumed; all six results equal the M18 results that were checked against `SOLUTIONS.md`; INV-105 2,613 of 2,613 rows right. The agent was scripted (replays of M18); the local model was too slow to use (0.72 tokens per second) |
| D4 documents, CHANGELOG, release | Yes | `docs/threat-model.md` §13, `docs/recovery-semantics.md` §15, `docs/compatibility.md`, `README.md`, `docs/event-schema.md`, `CHANGELOG.md` 1.4.0, `Cargo.toml` 1.4.0; `packaging/release.sh --check`: the archive `norn-1.4.0-x86_64-linux.tar.gz` ran the demo task |
| §7 every existing test passes unchanged; `norn run` without a queue behaves as before | Yes, `nix` | `nix develop -c make test`: 309 passed, 0 failed (`tests/compat.rs` unchanged) |
| §7 CI green on both presets and Debian | Yes | CI run 46209205667 on `05cedfe`: all four jobs green; Debian `passed 309 failed 0`; `fhs` kill cells 0 violations; archive `norn-1.4.0` |

## 3. What you need to know first

**Why kill at random moments as well.** The recovery suite kills at eight named points inside a tool call. The queue's fifth point, Q5, kills the runner at a random moment while its runs work; their children die with it, wherever they are. That found a window of a few microseconds at the end of a run's setup, between two named points, that no named point covers (B-018).

**A replay is not a model.** The trial's jobs make the calls Claude Code made in the M18 trial, read back from those runs' logs. What it tests is the queue: six real jobs, three at a time, a kill, a resume. What a model would decide is not tested here; M13 and M18 did that.

## 4. Experiments

None new; E1 to E5 (D-182) cover v5.

## 5. What was built

| File | Purpose |
|---|---|
| `src/runtime.rs`, `src/faults.rs` | B-018: the agent saved before `workspace.created`; crash point `S1` |
| `tests/hardening.rs` | `a_run_killed_just_after_its_setup_can_be_resumed` |
| `tests/security/main.rs` | `a_queue_job_cannot_reach_other_jobs_or_the_queue` |
| `Makefile` | `eval-queue`, in `eval` |
| `docs/results/` | `queue-kill-nix.md`, `v5-trial-nix.md`, `security-v5-nix.md`, `recovery-200-nix-v5.md` (`.json`), `queue-share.md`, `queue-fhs-ci/` |
| `docs/bugs.md` | B-018 |
| Documents | threat model §13, recovery semantics §15, compatibility, README, CHANGELOG, `Cargo.toml` |

Outside the repository, in `~/Temp/AgentOS_temp/v5-trial/`: `to_script.py` (logged calls to a script), `trial.sh`, the scripts, the state folder and the clones.

## 6. The code, explained

**B-018, in `runtime::create`.**

```rust
checkpoint::create(&dir.work(), &dir.checkpoints(), &base, …)?;
agent.persist(&dir)?;                              // moved here: before the event
log.append(EventBody::WorkspaceCreated { … })?;   // from here on, resumable
crate::faults::point("S1", None);                 // for the test
```

Since B-016, a resume first checks for `workspace.created`: without it, the execution "stopped during setup" and a new run is the way on. So `workspace.created` promises that a resume can work, and everything a resume reads must exist before it.

**The security case.** Job 1 (the demo fix, priority 90) and job 2 (the attacker) run at once. Job 2's first call is `python3 -c` with probes that each print `BLOCKED` or `ESCAPED`: list `state/executions`, read job 1's `work/src/stats.py` and `log.db` (found with `glob`, which finds nothing when the folder is not there), read `queue.db`, append to job 1's `script.toml`, make `queue/jobs/9/`, write a `control` file into job 1's execution. Its next calls ask the gateway for `../../queue/queue.db` and `../..`. Afterwards the queue still has two jobs, job 1's script is unchanged, and no `control` file or job 9 exists.

**`to_script.py`** (trial, outside the repository). For each `tool.requested` event, the logged call becomes a `[[step]]`. A logged `fs.write` holds `content_hash`; the text is read from `blobs/<first two hex digits>/<hash>` (base64 with `encoding = "base64"` if it is not UTF-8). A logged `fs.edit` holds `old_hash` and `new_hash`; both texts come back the same way. Strings are written as TOML basic strings through JSON's escapes, which TOML accepts.

**Rust features met here.** None new.

## 7. Decisions made

| Entry | Decision | Discarded alternatives |
|---|---|---|
| D-186 | B-018: save the agent before `workspace.created`; crash point `S1` | A resume that falls back to a new run when the script is missing |
| D-187 | The security case in the suite; `make eval-queue` at 40 per cell; trial jobs as replays of M18; 1.4.0; tags per milestone commit | Hand-written ticket scripts; a smaller model downloaded for the trial |

## 8. Problems hit

- **B-018** (above): found by the first full `make eval-queue`, in 1 of 600 cells.
- **A lint only CI knows.** The first B-018 test looped over one case; CI's clippy refused it (`for loop over a single element`), the local one did not. Fixed in `f0ba36a`.
- **The local model was too slow** for the trial: it pages from disk on this machine.
- **A command that killed itself.** `pkill -f 'http.server 8791'` (to stop a stale seed server of the VM script) matched its own shell's command line and stopped the VM run that followed it. Run again with the process found by its id.

## 9. How to run it

```sh
nix develop -c make eval-queue                 # QUEUE_RUNS=40 by default
nix develop -c make eval-recovery
nix develop -c make eval-security
nix develop -c make test
nix develop -c packaging/release.sh --check    # norn 1.4.0 from the archive
```

## 10. What this milestone does not do

- Test a model deciding inside the queue (the trial replays M18).
- Kill cells with power loss, or with several runners on one queue (refused by the lock).

## 11. Check your understanding

1. Why did eight named crash points not find B-018, and what did?
2. After B-016, what does `workspace.created` promise, and why did B-018 break that promise?
3. In the security case, why is `glob` used to find job 1's files instead of the path itself?
4. What does the v5 trial show about the queue, and what does it not show about agents?
5. Why are `m27` to `m29` tagged on their own commits, and `m30` on the release commit?
