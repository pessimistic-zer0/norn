# The 200-kill suite on the v5 tree, `nix` preset

*2026-11-29, development machine (NixOS, kernel 7.1.8), norn at `5daf9e3` (M27 to M29 and the B-018 fix), debug build; `nix develop -c make eval-recovery`. Run because v5 changed what a run checks between calls (the `control` file), when the agent's script is saved (B-018), and what `execution.created` holds (`job`). The raw report of the main cells: `recovery-200-nix-v5.json`.*

## Totals, as the harness printed them

- fs.delete total: 1600 runs, 1600 killed, 0 violations; harness took 63 s with 8 workers
- fs.edit total: 1600 runs, 1600 killed, 0 violations; harness took 104 s with 8 workers
- external total: 1600 runs, 0 invariant violations, 0 duplicated effects, 931/931 cut-off calls classified correctly, 307 stops with the call left uncertain; successful `norn recover` wall time (includes waiting for the service) p50 17.3 ms, p99 327.3 ms; harness took 161 s with 8 workers
- total: 4800 runs, 4790 killed, 0 invariant violations, 0 duplicated effects, 3926/3926 cut-off calls classified correctly; `norn recover` wall time p50 18.7 ms, p99 61.2 ms; harness took 539 s with 8 workers
- mcp total: 4800 runs, 4787 killed, 0 invariant violations, 0 duplicated effects, 3907/3907 cut-off calls classified correctly; restart to first answer p50 87.8 ms, p99 148.7 ms; harness took 485 s with 8 workers
- network total: 4800 runs, 4798 killed, 0 invariant violations, 0 duplicated effects, 3951/3951 cut-off calls classified correctly; `norn recover` wall time p50 18.5 ms, p99 59.3 ms; harness took 560 s with 8 workers

All of them: 0 invariant violations and 0 duplicated effects. The tables follow, copied from the harness output.

## Tables

```text
| point | tool | runs | killed | violations |
|---|---|---|---|---|
| P1 | fs.delete | 200 | 200 | 0 |
| P2 | fs.delete | 200 | 200 | 0 |
| P3 | fs.delete | 200 | 200 | 0 |
| P4 | fs.delete | 200 | 200 | 0 |
| P5 | fs.delete | 200 | 200 | 0 |
| P6 | fs.delete | 200 | 200 | 0 |
| P7 | fs.delete | 200 | 200 | 0 |
| P8 | fs.delete | 200 | 200 | 0 |
| point | tool | runs | killed | violations |
|---|---|---|---|---|
| P1 | fs.edit | 200 | 200 | 0 |
| P2 | fs.edit | 200 | 200 | 0 |
| P3 | fs.edit | 200 | 200 | 0 |
| P4 | fs.edit | 200 | 200 | 0 |
| P5 | fs.edit | 200 | 200 | 0 |
| P6 | fs.edit | 200 | 200 | 0 |
| P7 | fs.edit | 200 | 200 | 0 |
| P8 | fs.edit | 200 | 200 | 0 |
| cell | what happens | runs | as intended | killed | recovery killed | stopped uncertain | violations | duplicated effects | cut-off calls classified correctly |
|---|---|---|---|---|---|---|---|---|---|
| P1 | killed before the intent | 200 | 200 | 200 | - | 0 | 0 | 0 | 200/200 |
| P2 | killed after the intent, before the request | 200 | 200 | 200 | - | 0 | 0 | 0 | 200/200 |
| P3 | killed while the request is in flight | 200 | 188 | 188 | - | 0 | 0 | 0 | 150/150 |
| P7 | killed after the completion record | 200 | 200 | 200 | - | 0 | 0 | 0 | 0/0 |
| P8 | killed at P2 or P3, then recovery killed too | 200 | 199 | 199 | 196 | 0 | 0 | 0 | 181/181 |
| T1 | request lost (no kill) | 200 | 200 | 0 | - | 0 | 0 | 0 | 0/0 |
| T2 | answer lost (no kill) | 200 | 200 | 0 | - | 0 | 0 | 0 | 0/0 |
| T3 | no answer to any attempt (no kill) | 200 | 200 | 0 | - | 307 | 0 | 0 | 200/200 |
| point | tool | runs | killed | recovery killed (P8) | violations | duplicated effects | cut-off calls classified correctly |
|---|---|---|---|---|---|---|---|
| P1 | fs.read | 200 | 200 | - | 0 | 0 | 200/200 |
| P1 | fs.list | 200 | 200 | - | 0 | 0 | 200/200 |
| P1 | fs.write | 200 | 200 | - | 0 | 0 | 200/200 |
| P1 | exec | 200 | 200 | - | 0 | 0 | 200/200 |
| P2 | fs.read | 200 | 200 | - | 0 | 0 | 200/200 |
| P2 | fs.list | 200 | 200 | - | 0 | 0 | 200/200 |
| P2 | fs.write | 200 | 200 | - | 0 | 0 | 200/200 |
| P2 | exec | 200 | 200 | - | 0 | 0 | 200/200 |
| P3 | fs.read | 200 | 200 | - | 0 | 0 | 198/198 |
| P3 | fs.list | 200 | 200 | - | 0 | 0 | 198/198 |
| P3 | fs.write | 200 | 200 | - | 0 | 0 | 200/200 |
| P3 | exec | 200 | 192 | - | 0 | 0 | 162/162 |
| P4 | fs.write | 200 | 200 | - | 0 | 0 | 200/200 |
| P4 | exec | 200 | 200 | - | 0 | 0 | 200/200 |
| P5 | fs.write | 200 | 200 | - | 0 | 0 | 180/180 |
| P5 | exec | 200 | 200 | - | 0 | 0 | 199/199 |
| P6 | fs.write | 200 | 200 | - | 0 | 0 | 200/200 |
| P6 | exec | 200 | 200 | - | 0 | 0 | 200/200 |
| P7 | fs.read | 200 | 200 | - | 0 | 0 | 0/0 |
| P7 | fs.list | 200 | 200 | - | 0 | 0 | 0/0 |
| P7 | fs.write | 200 | 200 | - | 0 | 0 | 0/0 |
| P7 | exec | 200 | 200 | - | 0 | 0 | 0/0 |
| P8 | fs.write | 200 | 200 | 106 | 0 | 0 | 196/196 |
| P8 | exec | 200 | 198 | 190 | 0 | 0 | 193/193 |
| point | tool | runs | killed | recovery killed (P8) | violations | duplicated effects | cut-off calls classified correctly |
|---|---|---|---|---|---|---|---|
| P1 | fs.read | 200 | 200 | - | 0 | 0 | 200/200 |
| P1 | fs.list | 200 | 200 | - | 0 | 0 | 200/200 |
| P1 | fs.write | 200 | 200 | - | 0 | 0 | 200/200 |
| P1 | exec | 200 | 200 | - | 0 | 0 | 200/200 |
| P2 | fs.read | 200 | 200 | - | 0 | 0 | 200/200 |
| P2 | fs.list | 200 | 200 | - | 0 | 0 | 200/200 |
| P2 | fs.write | 200 | 200 | - | 0 | 0 | 200/200 |
| P2 | exec | 200 | 200 | - | 0 | 0 | 200/200 |
| P3 | fs.read | 200 | 200 | - | 0 | 0 | 197/197 |
| P3 | fs.list | 200 | 200 | - | 0 | 0 | 199/199 |
| P3 | fs.write | 200 | 200 | - | 0 | 0 | 200/200 |
| P3 | exec | 200 | 188 | - | 0 | 0 | 146/146 |
| P4 | fs.write | 200 | 200 | - | 0 | 0 | 200/200 |
| P4 | exec | 200 | 200 | - | 0 | 0 | 200/200 |
| P5 | fs.write | 200 | 200 | - | 0 | 0 | 182/182 |
| P5 | exec | 200 | 200 | - | 0 | 0 | 198/198 |
| P6 | fs.write | 200 | 200 | - | 0 | 0 | 200/200 |
| P6 | exec | 200 | 200 | - | 0 | 0 | 200/200 |
| P7 | fs.read | 200 | 200 | - | 0 | 0 | 0/0 |
| P7 | fs.list | 200 | 200 | - | 0 | 0 | 0/0 |
| P7 | fs.write | 200 | 200 | - | 0 | 0 | 0/0 |
| P7 | exec | 200 | 200 | - | 0 | 0 | 0/0 |
| P8 | fs.write | 200 | 200 | 121 | 0 | 0 | 196/196 |
| P8 | exec | 200 | 199 | 188 | 0 | 0 | 189/189 |
| point | tool | runs | killed | recovery killed (P8) | violations | duplicated effects | cut-off calls classified correctly |
|---|---|---|---|---|---|---|---|
| P1 | fs.read | 200 | 200 | - | 0 | 0 | 200/200 |
| P1 | fs.list | 200 | 200 | - | 0 | 0 | 200/200 |
| P1 | fs.write | 200 | 200 | - | 0 | 0 | 200/200 |
| P1 | exec | 200 | 200 | - | 0 | 0 | 200/200 |
| P2 | fs.read | 200 | 200 | - | 0 | 0 | 200/200 |
| P2 | fs.list | 200 | 200 | - | 0 | 0 | 200/200 |
| P2 | fs.write | 200 | 200 | - | 0 | 0 | 200/200 |
| P2 | exec | 200 | 200 | - | 0 | 0 | 200/200 |
| P3 | fs.read | 200 | 200 | - | 0 | 0 | 199/199 |
| P3 | fs.list | 200 | 200 | - | 0 | 0 | 199/199 |
| P3 | fs.write | 200 | 200 | - | 0 | 0 | 200/200 |
| P3 | exec | 200 | 198 | - | 0 | 0 | 185/185 |
| P4 | fs.write | 200 | 200 | - | 0 | 0 | 200/200 |
| P4 | exec | 200 | 200 | - | 0 | 0 | 200/200 |
| P5 | fs.write | 200 | 200 | - | 0 | 0 | 182/182 |
| P5 | exec | 200 | 200 | - | 0 | 0 | 199/199 |
| P6 | fs.write | 200 | 200 | - | 0 | 0 | 200/200 |
| P6 | exec | 200 | 200 | - | 0 | 0 | 200/200 |
| P7 | fs.read | 200 | 200 | - | 0 | 0 | 0/0 |
| P7 | fs.list | 200 | 200 | - | 0 | 0 | 0/0 |
| P7 | fs.write | 200 | 200 | - | 0 | 0 | 0/0 |
| P7 | exec | 200 | 200 | - | 0 | 0 | 0/0 |
| P8 | fs.write | 200 | 200 | 115 | 0 | 0 | 194/194 |
| P8 | exec | 200 | 200 | 193 | 0 | 0 | 193/193 |
```
