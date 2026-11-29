# M29 — Pause and unpause

| | |
|---|---|
| Weeks in the plan | v5 (D-181); no week plan |
| Started / finished | 2026-11-29 / 2026-11-29 |
| Commits | `a97f713` (D-185); tag `m29` there |
| Status | Done. Verified on both presets and Debian 12 by CI run 46203402245 on `a97f713` |

Write this document for a reader who is new to Rust and Linux internals. Plain words first, the real term next to it.

## 1. Aim

Let a person stop a run for a while without losing anything, and let it go on later: `norn pause <id>`, `norn unpause <id>`. The pause happens at a safe point, between two tool calls, so nothing is half done and nothing needs recovery. A paused queue job gives its slot to another job. It touches the event log (two new events) and the agent loop, and through MCP the front door.

## 2. Requirements

From `docs/v5-scope.md`, M29 (P1 to P3) and §7.

| Requirement | Met? | Evidence (command and result) |
|---|---|---|
| P1 `norn pause` stops the run at its next safe point and writes `execution.paused`; `norn unpause` lets it go on after `execution.unpaused`; through MCP every call is answered "paused" | Yes, `nix` | `tests/pause.rs`: `pause_stops_a_run_between_calls_and_unpause_lets_it_go_on` (the call under way finishes, no other is made, the process ends with 0; after unpause and resume: paused < unpaused < resumed, 3 calls, completed); `a_paused_mcp_execution_answers_paused_and_goes_on_after_unpause` (two calls answered PAUSED, nothing written, one `execution.paused`, `unpaused` by `norn mcp`) |
| P2 a paused job gives its slot back | Yes, `nix` | `a_paused_queue_job_gives_its_slot_to_the_next`: with `--max 1`, job 2 ran while job 1 was paused (queue events: 1 started, 1 paused, 2 started, 2 ended, then 1 resumed, 1 ended) |
| P3 a paused run that is killed is an interrupted run like any other | Yes, `nix` | `a_pause_holds_through_a_crash`: killed at P4 of call 6, paused, resumed: recovery first, then paused after 6 calls; after unpause it completes with the patch of a run never stopped |
| §7 pause stops a run between calls and unpause lets it go on, also through a crash | Yes, `nix` | The four tests above |
| CI green on both presets and Debian | Yes | CI run 46203402245 on `a97f713`: all four jobs green |

## 3. What you need to know first

**A safe point** is the moment between two calls: the last call's result is in the log, the next is not asked for. Stopping there leaves nothing to reconcile. Freezing a process (`cgroup.freeze`) would stop it anywhere, even in the middle of a command, and E4 showed that the frozen time is lost from the call's timeout.

**A pause is a stop, and going on is a resume.** When a run reaches its safe point with a pause asked, it writes `execution.paused` and its process ends. Going on later is `norn run --resume`, which norn has done since v0.1 and tests thousands of times. Nothing waits while paused: no process, no memory, no queue slot.

**Who writes `execution.unpaused`.** `norn unpause` only removes the request. The event is written by what goes on with the execution, because only that holds the execution's lock: `norn run --resume`, the queue runner's resume, or `norn mcp` at the client's next call.

## 4. Experiments

| Experiment | What it tried | What happened | What it taught |
|---|---|---|---|
| `m29-freeze` (E4) | `cgroup.freeze` of a whole run, 2 s and 15 s, during a 4 s command with a 10 s timeout | 2 s: `exit 0, 4.0s`; 15 s: `timed out, 16.0s` | Pause at a safe point (D-181, D-182) |

## 5. What was built

| File | Purpose |
|---|---|
| `src/control.rs` | `Request::Pause`, `unpause` (only a pause is taken back; a cancel stays) |
| `src/log.rs` | `execution.paused { after_calls }`, `execution.unpaused { by }`, `is_paused` |
| `src/runtime.rs` | `drive` pauses at the safe point; `resume` stays paused or writes `execution.unpaused`; `pause`, `unpause` |
| `src/mcp.rs` | PAUSED answers; `execution.paused` once, `execution.unpaused` at the next call after unpause |
| `src/queue.rs` | `JobState::Paused`, the `paused` event; unpaused jobs resumed by the runner |
| `src/trace/mod.rs`, `timing.rs` | `norn status` says paused; the timeline shows the pause and the unpause |
| `src/main.rs` | `norn pause`, `norn unpause` |
| `tests/pause.rs` (new) | Four tests |
| `docs/event-schema.md` | The two events |

## 6. The code, explained

**In `drive`, before each action.**

```rust
match crate::control::read(&gw.dir) {
    Some(Request::Cancel) => break ("cancelled", …),
    Some(Request::Pause) => {
        gw.log.append(EventBody::ExecutionPaused { after_calls: calls })?;
        return Ok(RunSummary { status: "paused".into(), … });
    }
    None => {}
}
```

No `execution.finished` and no patch: the execution is unfinished, as after a kill, but with nothing to settle.

**In `resume`, first.** If the log says paused and the request is still there, it returns "paused (still)" and writes nothing. If the request is gone, it writes `execution.unpaused` just before `execution.resumed`. If a pause was asked of an execution that was killed (not paused), resume runs recovery and the agent loop pauses at its first safe point.

**In `mcp.rs`, before each call reaches the gateway.** With a pause asked, the call is answered `PAUSED: … Nothing was done. It goes on after the person runs norn unpause …`, an error result the model can read, like a call waiting for approval. `Open::paused` remembers that `execution.paused` was written, so it is written once however many calls are refused; the next call after unpause writes `execution.unpaused`.

**In the runner.** `settle` sees a run that ended with code 0 but is not finished: if its log ends paused and the request is still there, the job is recorded `paused` and its slot is free. Each tick, a paused job whose request is gone (unpaused, or replaced by a cancel, which must reach a safe point to end) is put on the list to resume. A runner left with only paused jobs ends; the next one resumes them once they are unpaused.

**`log::is_paused`.** Looks back for the last `execution.paused` or `execution.unpaused` and says which came last.

**Rust features met here.** `Iterator::find_map` from the end (`rev()`).

## 7. Decisions made

| Entry | Decision | Discarded alternatives |
|---|---|---|
| D-185 | The paused process ends; going on is a resume; `execution.unpaused` written by what goes on; MCP answers PAUSED | A process that waits, polling; `norn unpause` writing the event; freezing |

## 8. Problems hit

None beyond the design questions of D-185: the first sketch had `norn unpause` write `execution.unpaused`, which would have needed the lock `norn mcp` holds for the whole session.

## 9. How to run it

```sh
nix develop -c systemd-run --user --scope -p Delegate=yes cargo test --test pause
norn pause <id>        # the run stops before its next call
norn status <id>       # paused (`norn unpause` lets it go on)
norn unpause <id>
norn run --resume <id>
```

## 10. What this milestone does not do

- Stop a command in the middle: a pause waits for the call under way to end (up to its timeout).
- Pause on a schedule, or for a set time.
- Pause a queue job by its number (pause takes the execution's id; `norn queue status` shows it).

## 11. Check your understanding

1. Why does a paused `norn run` end its process instead of waiting?
2. Why does `norn unpause` not write `execution.unpaused` itself?
3. A pause is asked while a 50-second test command runs. When does the run stop?
4. A run is killed, then paused, then resumed. In what order do recovery and the pause happen, and why is that safe?
5. Through MCP, why is a call answered "paused" rather than held until the unpause?
6. What happens to a paused queue job if someone runs `norn queue cancel` on it?
