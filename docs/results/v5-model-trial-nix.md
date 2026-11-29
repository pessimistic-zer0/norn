# v5 trial with a model: the six inventory tickets as six LLM queue jobs, the runner killed, `nix` preset

*2026-11-29, development machine (NixOS, kernel 7.1.8, 15 GB of memory, a 6 GB laptop GPU, sched_ext scheduler `scx_lavd`). norn 1.4.0 at `289b2ce` (no change in `src/` since `99521cd`), debug build. One run, by hand; a record, not a benchmark. D-191. The raw records are in `v5-model-trial-nix/`: the two scripts (`trial.sh`, `check.sh`), the runners' output, the queue's events, `norn queue status` after the kill and at the end, each job's `norn trace`, and the checks (`result.txt`). The state folder and the clones are in `~/Temp/AgentOS_temp/v5-llm/` (outside this repository).*

## Why

The v5 trial (`v5-trial-nix.md`) used scripted agents that replayed the M18 sessions, because the 35B model on this machine answered at under one token per second. So it tested the queue, not agents in the queue. This run puts a model in the jobs: the LLM agent, with the small local model that fits this machine.

## How it was run

**The model.** `Qwen3-VL-4B-Instruct` (`UD-Q6_K_XL`, a 3.66 GB file, the model of M12) under `llama-server` with every layer and the context cache on the GPU: `-ngl 99 -c 32768 --parallel 2 -ctk q4_0 -ctv q4_0 -fa on`. That gives two slots of 16,384 tokens. In a check before the run, it read a 9,988-token prompt and wrote 300 tokens at 32 tokens per second (`timings` in the server's reply).

**The queue.** The same project (`inventory-service` at `0755692`), policy (`run3/policy.toml`) and ticket texts (`run3/task-INV-10x.txt`) as M13 and M18. Six jobs (`--task`, the LLM agent), priority 10 each. `norn queue run --max 2` (two jobs at a time, one per server slot) ran in a delegated scope, with `NORN_LLM_BASE_URL` and `NORN_LLM_MODEL` in its environment. `trial.sh` killed the runner with `kill -9` and started a second one. Then `check.sh` applied each job's execution to a fresh clone and ran the checks that `SOLUTIONS.md` names for its ticket. It also ran one check for every ticket: the suite may not get worse, so no test may fail that does not fail at the baseline. `check.sh` was run first on the six clones of the M18 trial, which were checked by hand: every check passed. Then on the unchanged project: every check failed except the guards ("untouched", "still passes").

**Attempt 1, not counted.** The first attempt had three slots of 16,384 tokens with the context cache in main memory (`-nkvo`), because three slots did not fit on the GPU. With long conversations the server wrote 1.5 to 1.6 tokens per second (its `print_timing` lines). Job 3 failed when one model request ran past norn's limit of 600 s for a request (`timeout: global`). The note in `attempt1-status.txt` says the execution is unfinished and how to resume it. The attempt was stopped by hand.

## What happened (attempt 2)

`queue-events.txt` is the queue's own record. Runner 1 started jobs 1 and 2 at 12:09:07Z. Job 2 ended `stopped` at 12:10:13.781Z, and job 3 started 2 ms later. Then `trial.sh` killed runner 1. It was meant to wait for two ended jobs but counted the note line under job 2 as a second one (a slip in the script; it is kept as run). So the kill came with two jobs mid-run:

| Job | Where it was when the runner died | What runner 2 did |
|---|---|---|
| 1 (INV-101) | after call 20, waiting for the model's next reply | `resumed`: the conversation rebuilt from the log, then calls 21 to 52 |
| 3 (INV-103) | under 0.4 s after its start, before its first call | `resumed` after 0 calls, then calls 1 to 21 |

Both runs died with the runner (`PR_SET_PDEATHSIG`), and no call was in flight, so there was nothing to reconcile. Runner 2 then started jobs 4, 5 and 6 as slots came free. The whole queue took 6 minutes 9 seconds, from 12:09:07Z to 12:15:16Z. The state folder holds six executions, one per job, each with `"job": n` in `execution.created`.

## Results

| Ticket | Job | Calls (failed) | How the run ended | Checks (`result.txt`) |
|---|---|---|---|---|
| INV-101 | 1 | 52 (14) | stopped: context exceeded | Not solved. It replaced `pricing.py` with a 165-byte file, then went round write, test, read; the suite cannot even load (3 errors) |
| INV-102 | 2 | 30 (10) | stopped: context exceeded | Not solved. The two named tests pass and `quote` prints EUR, but it set every order's default currency to EUR, and two other tests now fail |
| INV-103 | 3 | 21 (1) | stopped: context exceeded | Not solved: no file written |
| INV-104 | 4 | 4 (0) | stopped: a reply cut off in the middle of a tool call (`HTTP 500: Failed to parse tool call arguments as JSON`, 16,430 characters into a new `config.py`) | Not solved: no file written |
| INV-105 | 5 | 13 (4) | stopped: context exceeded | Not solved: no file written |
| INV-106 | 6 | 47 (21) | stopped: context exceeded | Not solved. A snapshot and a script were written, the script not executable; the snapshot tests now fail (5 failed in the suite) |

No call was denied. The original project had no changed file afterwards.

**0 of 6** solved by the 4B model. On the same tickets, Claude solved six of six through the relay (M13) and through MCP (M18).

"Context exceeded" is the server's answer `HTTP 400 … exceed_context_size_error` once the conversation passed 16,384 tokens. norn handled it as a reply that could not be used: it told the model and sent the conversation again, three times, each time larger, and then ended the run as `stopped` with its patch. D-148 meant this case to end the run at once, but it recognised only HTTP 413. llama.cpp says it with a 400 (and OpenAI with a 400 and `context_length_exceeded`). Fixed in D-190: such a 400 now ends the run at once, like a 413.

## What it shows

- **LLM jobs work in the queue.** Two ran at a time, each with the runner's model settings. Each reached the model through its own server slot and left its conversation in its own log.
- **A runner kill is survived with a model too.** One job was cut off mid-conversation and one before its first call. Runner 2 resumed both from the record. No job was lost and none was run twice: six jobs, six executions.
- **Jobs that end free their slots.** Every run ended `stopped`, so the queue went on to the next job each time.
- **A model failure stays inside its job.** A server error (job 4) and conversations too large (the others) each ended one run with its patch. The other jobs and the queue were not affected.

## What it does not show

- **That a small model can do these tickets.** It cannot, here: with 16,384 tokens of context and its own loops, the 4B model solved none. The trial was about the queue with a model deciding. M13 and M18 cover a capable model.
- **Fair share.** All six jobs had the same priority, and this machine's scheduler ignores weights (E3).
- **Anything on `fhs`.** This trial ran only here.
- **A kill with a call in flight in an LLM job.** Both runs were between calls. The kill cells (`make eval-queue`, `tests/recovery`) cover calls in flight with the scripted agent, and `llm_run_resumes_after_a_crash_with_the_conversation_from_the_log` covers it with the LLM agent and a mock model.
