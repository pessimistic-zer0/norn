# E3: does `cpu.weight` share the CPU between two busy jobs? (v5, M28)

**Question.** Two busy loops in two child cgroups with `cpu.weight` 100 and 300, competing for one CPU: do they get about one quarter and three quarters?

**How.** `run.sh [seconds] [weight-a] [weight-b]` inside `systemd-run --user --scope -p Delegate=yes`: two groups `a` and `b`, one `while :; do :; done` in each, both pinned to CPU 0 with `taskset -c 0` (on a machine with free CPUs, two loops would not compete at all). After the given seconds it reads `usage_usec` from each group's `cpu.stat`.

**Result on the development machine** (`nix.txt`, 2026-11-29, 12 CPUs, kernel 7.1.8):

| Try | a (100) | b (300) | b's share | expected |
|---|---|---|---|---|
| 1 | 5.01 s | 4.94 s | 0.497 | 0.750 |
| 2 | 4.94 s | 4.94 s | 0.500 | 0.750 |
| 3 | 4.94 s | 4.96 s | 0.501 | 0.750 |

The weights made no difference. The reason: this machine runs a **sched_ext** scheduler, `scx_lavd` (`/sys/kernel/sched_ext/state` = `enabled`, `/sys/kernel/sched_ext/root/ops` = `lavd_1.1.2_x86_64_unknown_linux_gnu`). sched_ext lets a BPF program replace the kernel's own CPU scheduler; `scx_lavd` is built for games and interactive use and follows its own rules, not cgroup weights. The kernel's own scheduler (EEVDF) is what `cpu.weight` is written for.

**Result on a stock kernel** (`debian12.txt`, 2026-11-29): Debian 12 in the virtual machine of `ci/debian-vm.sh` (kernel 6.1.0-56, 4 CPUs, no sched_ext), run with `VM_COMMAND`:

| Try | a (100) | b (300) | b's share | expected |
|---|---|---|---|---|
| 1 | 2.50 s | 7.48 s | 0.750 | 0.750 |
| 2 | 2.50 s | 7.50 s | 0.750 | 0.750 |
| 3 | 2.50 s | 7.49 s | 0.750 | 0.750 |

The kernel's own scheduler follows the weights exactly. (The queue benchmark measured the same through norn on Ubuntu in CI: `docs/results/queue-share.md`.)

**What it taught.** `cpu.weight` is a request to the scheduler, not a guarantee. On a machine with a sched_ext scheduler it may do nothing. norn cannot change the scheduler (that needs root) and should not try; `norn queue run` says so when one is running, and the benchmark records which scheduler it ran under (D-182).
