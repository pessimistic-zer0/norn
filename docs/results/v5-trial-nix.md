# v5 trial: the six inventory tickets as six queue jobs, the runner killed half-way, `nix` preset

*2026-11-29, development machine (NixOS, kernel 7.1.8, sched_ext scheduler `scx_lavd`), norn at the M29 tree (`a97f713` plus the M30 work in progress), debug build. Plan item D3 of `docs/v5-scope.md`. One run, by hand; a record, not a benchmark. The scripts, the state folder and the clones are in `~/Temp/AgentOS_temp/v5-trial/` (outside this repository).*

## How it was run

**The agent.** D-181 chose "the scripted agent and a local model". The six jobs use the scripted agent, with scripts made from the M18 trial: `to_script.py` reads the tool calls Claude Code made through `norn mcp` in each ticket's session (`run5/INV-10x`, from a copy of its state folder, since even a read-only open leaves SQLite's side files), takes the written and edited texts back from the execution's blob store, and writes them as script steps in the same order: 4, 13, 26, 22, 31 and 30 calls, refused ones included. So each job makes the real calls that solved its ticket, through the gateway, the policy and the sandbox, but no model decides anything. The local model was tried and not used (see "What it does not show").

**The queue.** The same project (`inventory-service` at `0755692`) and policy (`run3/policy.toml`) as M13 and M18. Six jobs, priority 10 each; `norn queue run --max 3` in a delegated scope; after 6 s, `kill -9` of the runner; then a second `norn queue run --max 3`. Then, for each job, its execution applied with `norn apply --to` a fresh clone, the suite run there, and the clone compared file by file (and by executable bits) with the clone of the M18 trial, which was checked against `SOLUTIONS.md` (`mcp-claude-code-trial-nix.md`). INV-105 was also compared row by row with `movements_truth.json` (`run5/truth_check.py`). Script: `v5-trial/trial.sh`.

## What happened

Runner 1 started jobs 1, 2 and 3 at once, then 4, 5 and 6 as slots came free; jobs 1 to 4 ended `completed`. It was killed with jobs 5 and 6 running: both children died with it (`PR_SET_PDEATHSIG`), and `norn queue status` showed them `running` with no runner.

Runner 2 found both recorded as started, opened their executions, found them cut off, and resumed them (`job 5 resumed`, `job 6 resumed`):

| Job | Cut off in | Recovery | Calls in all |
|---|---|---|---|
| 5 (INV-105) | call 30, a command | not applied: "a command's effects cannot be known after a crash; workspace rolled back to cp-0010" | 32 (the script asked for call 30 again) |
| 6 (INV-106) | call 29, a command | not applied, rolled back to cp-0011 | 31 |

Six executions in the state folder, one per job, each with `"job": n` in `execution.created`.

## Results

| Ticket | Job | Suite on the clone | Same as the M18 clone? |
|---|---|---|---|
| INV-101 | 1 | 2 failed, 76 passed | same |
| INV-102 | 2 | 1 failed, 77 passed | same |
| INV-103 | 3 | 3 failed, 86 passed | same |
| INV-104 | 4 | 3 failed, 82 passed | same |
| INV-105 | 5 | 3 failed, 94 passed | same; 2,613 of 2,613 rows equal the truth, 0 skipped |
| INV-106 | 6 | 3 failed, 79 passed | same |

The suite figures are those of the M18 table; the remaining failures are the other open tickets' (INV-101, INV-102). The original project had no changed file afterwards.

**Six of six** ended with the result that was checked right in M18, two of them through a kill of the runner and a resume.

## What it shows

- The queue ran six real jobs three at a time and survived `kill -9` of its runner with two jobs mid-call: no job lost, none run twice, and the two cut-off commands were rolled back and run again, as recovery does for a run by hand.
- Each job's result is the same, byte for byte, as the M18 session's that it replays, which is what a scripted run through the same tools should give.

## What it does not show

- **A model deciding.** The calls were decided by Claude Code in M18; here they were replayed. The local model on this machine was tried first: `llama-server` with `Qwen3.6-35B-A3B` (IQ4_NL, a 19.8 GB file) on 15 GB of memory and a 6 GB GPU, experts on the CPU (`--n-cpu-moe 99`), context 32,768. It loaded in 43 s, then answered a 21-token question with 200 tokens at 0.65 tokens per second for the prompt and 0.72 for the answer (its own `print_timing`), with the machine paging the model from disk (`vmstat`: about 60,000 KiB read per second). A turn of norn's agent sends the system prompt, the tool definitions and the conversation, thousands of tokens: more than an hour per turn. So the local-model part of D-181's answer was not run; a smaller model would fit, but none is on this machine, and downloading one was not part of the plan. *Later the same day, a 4B model that fits did run the six tickets as LLM queue jobs: `v5-model-trial-nix.md` (D-191).*
- Fair share: all six jobs had the same priority, and this machine's scheduler ignores weights (E3).
- Anything on `fhs`: this trial ran only here.
